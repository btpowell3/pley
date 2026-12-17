import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { EngineListener, EngineSource } from "../../src/player/engine";
import { t } from "../../src/i18n";
import { mediaError, SEEK_LAND_NEAR_MS, SEEK_SETTLE_MS, SEEK_WATCHDOG_MS, VideoEngine } from "../../src/player/video-engine";

function source(over: Partial<EngineSource> = {}): EngineSource {
  return {
    url: "http://nas:7539/api/media/pley_mk_KEY/file.mkv",
    hls: false,
    mime: "video/x-matroska",
    startMs: 0,
    durationHintMs: 7_200_000,
    video: { codec: "hevc", width: 1920, height: 1080, frameRate: 24, range: "sdr", dvProfile: null, bitDepth: 8 },
    audioCodec: "eac3",
    ...over,
  };
}

/** What the engine told the session, in order. */
function listen(engine: VideoEngine) {
  const heard: string[] = [];
  const listener: EngineListener = {
    status: (s) => heard.push(`status ${s}`),
    firstFrame: () => heard.push("firstFrame"),
    error: (e) => heard.push(`error ${e.kind}`),
    tracks: () => heard.push("tracks"),
    seekFailed: (t) => heard.push(`seekFailed ${t}`),
  };
  engine.setListener(listener);
  return heard;
}

/** jsdom's <video> loads nothing: the test says how far it got and fires its events. */
function element(host: HTMLElement) {
  const video = host.querySelector("video")!;
  let readyState = 0;
  Object.defineProperty(video, "readyState", { get: () => readyState, configurable: true });
  let time = 0;
  Object.defineProperty(video, "currentTime", {
    get: () => time,
    set: (v: number) => {
      time = v;
    },
    configurable: true,
  });
  let error: { code: number; message: string } | null = null;
  Object.defineProperty(video, "error", { get: () => error, configurable: true });
  let seeking = false;
  Object.defineProperty(video, "seeking", { get: () => seeking, configurable: true });
  // A two-hour file, its length known with the metadata, unless the test says otherwise.
  let duration = 7200;
  Object.defineProperty(video, "duration", { get: () => duration, configurable: true });
  let paused = true;
  Object.defineProperty(video, "paused", { get: () => paused, configurable: true });
  return {
    video,
    /** The element plays on, so the time it plays while a seek waits counts. */
    plays() {
      paused = false;
    },
    /** The length the element knows: NaN before the TV's player said it. */
    long(seconds: number) {
      duration = seconds;
    },
    get time() {
      return time;
    },
    /** Where the element's own clock is, without a seek asked. */
    at(seconds: number) {
      time = seconds;
    },
    ready(state: number) {
      readyState = state;
    },
    fire(type: string) {
      if (type === "seeking") seeking = true;
      if (type === "seeked") seeking = false;
      video.dispatchEvent(new Event(type));
    },
    fail(code: number, message = "") {
      error = { code, message };
      video.dispatchEvent(new Event("error"));
    },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(() => Promise.resolve());
});

afterEach(() => {
  vi.useRealTimers();
  document.body.innerHTML = "";
});

function setup() {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const engine = new VideoEngine(host);
  const heard = listen(engine);
  const el = element(host);
  return { host, engine, heard, el };
}

describe("a <video> engine", () => {
  it("plays the file's address as it is, and starts at the resume point once the element knows the duration", () => {
    const { engine, el } = setup();
    engine.prepare(source({ startMs: 600_000 }), true);
    // The place is in the address too, as a media fragment: a pipeline that honors it opens the file there.
    expect(el.video.getAttribute("src")).toBe("http://nas:7539/api/media/pley_mk_KEY/file.mkv#t=600.000");
    // Not before the metadata: an element without it drops the position.
    expect(el.time).toBe(0);
    el.ready(1);
    el.fire("loadedmetadata");
    expect(el.time).toBe(600);
    engine.release();
  });

  it("gives a file from its start, a stream and a live channel their address alone", () => {
    const { engine, el } = setup();
    engine.prepare(source(), true);
    expect(el.video.getAttribute("src")).toBe("http://nas:7539/api/media/pley_mk_KEY/file.mkv");
    engine.prepare(source({ url: "http://nas:7539/api/media/pley_mk_KEY/master.m3u8", hls: true, startMs: 600_000 }), true);
    expect(el.video.getAttribute("src")).toBe("http://nas:7539/api/media/pley_mk_KEY/master.m3u8");
    engine.prepare(source({ live: true, startMs: 600_000 }), true);
    expect(el.video.getAttribute("src")).toBe("http://nas:7539/api/media/pley_mk_KEY/file.mkv");
    engine.release();
  });

  it("asks for no seek when the pipeline opened the file at the resume point (the address's #t=)", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source({ startMs: 600_000 }), true);
    const set = vi.spyOn(el.video, "currentTime", "set");
    el.at(600);
    el.ready(1);
    el.fire("loadedmetadata");
    expect(set).not.toHaveBeenCalled();
    el.fire("playing");
    expect(heard).toContain("firstFrame");
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("asks for the place once the file plays, when the pipeline said it opened there and plays from the start", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source({ startMs: 600_000 }), true);
    el.at(600);
    el.ready(1);
    el.fire("loadedmetadata");
    // The pipeline's own seek there, answered before the file plays: no proof of where it plays from.
    el.fire("seeked");
    el.ready(4);
    el.at(0.2);
    el.fire("playing");
    expect(el.time).toBe(600);
    expect(el.video.muted).toBe(true);
    expect(heard).not.toContain("firstFrame");
    el.fire("seeking");
    el.fire("seeked");
    expect(el.video.muted).toBe(false);
    expect(heard).toContain("firstFrame");
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  describe("a resume point while the element knows no length yet (Samsung's engine cuts a seek to the length it knows)", () => {
    function noLength() {
      const w = setup();
      w.el.long(NaN);
      w.engine.prepare(source({ startMs: 600_000 }), true);
      w.el.ready(1);
      w.el.fire("loadedmetadata");
      return w;
    }

    it("isn't asked for at the metadata, and is as soon as the length holds it", () => {
      const { engine, el, heard } = noLength();
      expect(el.time).toBe(0);
      // The place shown meanwhile is the resume point.
      expect(engine.positionMs()).toBe(600_000);
      el.long(7200);
      el.fire("durationchange");
      expect(el.time).toBe(600);
      el.fire("seeking");
      el.fire("seeked");
      el.ready(4);
      el.fire("playing");
      expect(heard).toContain("firstFrame");
      vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
      expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
      engine.release();
    });

    it("is asked for once the file plays when no length came, the picture and sound held back", () => {
      const { engine, el, heard } = noLength();
      el.ready(4);
      el.at(0.2);
      el.fire("playing");
      expect(el.time).toBe(600);
      expect(el.video.muted).toBe(true);
      expect(heard).not.toContain("firstFrame");
      el.fire("seeking");
      el.fire("seeked");
      expect(el.video.muted).toBe(false);
      expect(heard).toContain("firstFrame");
      engine.release();
    });

    it("names the failure when it never got there without a length", () => {
      const { engine, el, host } = noLength();
      const how: (string | null | undefined)[] = [];
      engine.setListener({ status: () => undefined, firstFrame: () => undefined, error: () => undefined, tracks: () => undefined, seekFailed: (_t, _slow, name) => how.push(name) });
      el.ready(4);
      el.at(0.2);
      el.fire("playing");
      // Asked at the play, and once more after the wait: it plays on from its start.
      for (let i = 0; i < 2; i++) {
        el.at(0.4 + i * 2);
        el.fire("seeked");
        el.at(2.4 + i * 2);
        vi.advanceTimersByTime(SEEK_SETTLE_MS);
      }
      expect(how).toEqual(["SEEK_NOT_LANDED_NO_LENGTH"]);
      expect(host.querySelector("video")!.muted).toBe(false);
      engine.release();
    });
  });

  it("makes a seek to the start asked before the metadata, though the address opened the file at the resume point", () => {
    const { engine, el } = setup();
    engine.prepare(source({ startMs: 600_000 }), true);
    engine.seekTo(0);
    el.at(600);
    el.ready(1);
    el.fire("loadedmetadata");
    expect(el.time).toBe(0);
    engine.release();
  });

  it("seeks by setting the element's time (the TV fetches from there by HTTP range)", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    engine.seekTo(1_200_000);
    expect(el.time).toBe(1200);
    el.fire("seeking");
    el.fire("seeked");
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("keeps a seek asked before the metadata for when it comes", () => {
    const { engine, el } = setup();
    engine.prepare(source({ startMs: 600_000 }), true);
    engine.seekTo(1_500_000);
    el.ready(1);
    el.fire("loadedmetadata");
    expect(el.time).toBe(1500);
    engine.release();
  });

  it("says a seek failed when the element drops it: not seeking, never there, still where it was", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    el.at(42);
    engine.seekTo(1_200_000);
    // The element let the seek go: its time is back where it played.
    el.at(43);
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS + SEEK_SETTLE_MS);
    // Unanswered and still there once it had time to play on: asked once more.
    expect(heard).not.toContain("seekFailed 1200000");
    expect(el.time).toBe(1200);
    el.at(46);
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS + SEEK_SETTLE_MS - 1);
    expect(heard).not.toContain("seekFailed 1200000");
    vi.advanceTimersByTime(1);
    expect(heard).toContain("seekFailed 1200000");
    engine.release();
  });

  it("leaves a seek still fetching over a slow network to the session: no refusal while the element is seeking", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    engine.seekTo(1_200_000);
    el.fire("seeking");
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    // It gets there late: still judged, and made.
    el.at(1199);
    el.fire("seeked");
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("takes a keyframe 4 s before the target as the seek made", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    engine.seekTo(1_200_000);
    el.fire("seeking");
    el.at(1196);
    el.fire("seeked");
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("takes a long-GOP keyframe 6-8 s before the target, far from where it was, as the seek made", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    el.at(60);
    engine.seekTo(3_600_000);
    el.fire("seeking");
    el.at(3593);
    el.fire("seeked");
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("takes a resume point landing on a keyframe 7 s early as made", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source({ startMs: 3_600_000 }), true);
    el.ready(1);
    el.fire("loadedmetadata");
    el.at(3593);
    el.fire("seeked");
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("says a seek failed when the element says it got there and plays on far from it", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    el.at(42);
    engine.seekTo(1_200_000);
    el.at(42);
    el.fire("seeked");
    // Not failed at once: a pipeline can say `seeked` before its time shows the place.
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    el.at(44);
    vi.advanceTimersByTime(SEEK_SETTLE_MS);
    // Played on from where it was: asked once more, now that it plays.
    expect(el.time).toBe(1200);
    el.at(44);
    el.fire("seeked");
    el.at(46);
    vi.advanceTimersByTime(SEEK_SETTLE_MS - 1);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    vi.advanceTimersByTime(1);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual(["seekFailed 1200000"]);
    engine.release();
  });

  it("takes a seek as made when the element's time shows the place only after it said seeked", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    el.at(42);
    engine.seekTo(1_200_000);
    // The pipeline answers before its time moves.
    el.at(42);
    el.fire("seeked");
    expect(engine.positionMs()).toBe(1_200_000);
    el.at(1201.5);
    const set = vi.spyOn(el.video, "currentTime", "set");
    vi.advanceTimersByTime(SEEK_SETTLE_MS + SEEK_WATCHDOG_MS * 2);
    expect(set).not.toHaveBeenCalled();
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    expect(engine.positionMs()).toBe(1_201_500);
    engine.release();
  });

  it("makes a seek the element dropped at its second asking, without telling the session", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    el.at(42);
    engine.seekTo(1_200_000);
    el.at(42);
    el.fire("seeked");
    el.at(44);
    vi.advanceTimersByTime(SEEK_SETTLE_MS);
    expect(el.time).toBe(1200);
    el.fire("seeking");
    el.fire("seeked");
    vi.advanceTimersByTime(SEEK_SETTLE_MS + SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("takes a keyframe near the target as the seek made", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    engine.seekTo(1_200_000);
    el.at(1200 - (SEEK_LAND_NEAR_MS - 500) / 1000);
    el.fire("seeked");
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  it("judges only the newest of seeks asked one after the other", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    el.fire("playing");
    engine.seekTo(1_200_000);
    engine.seekTo(1_300_000);
    el.fire("seeked");
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
    engine.release();
  });

  describe("a resume point the element answers without making (a 2019 Samsung set, asked before it plays)", () => {
    /** The file opened and asked for 10:00; the element says `seeked` and is still at its start. */
    function answeredAtStart() {
      const w = setup();
      w.engine.prepare(source({ startMs: 600_000 }), true);
      w.el.ready(1);
      w.el.fire("loadedmetadata");
      expect(w.el.time).toBe(600);
      w.el.at(0);
      w.el.fire("seeked");
      return w;
    }

    it("isn't failed before the element plays, however long that takes", () => {
      const { engine, heard } = answeredAtStart();
      vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 3);
      expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
      // The place shown meanwhile is the resume point, not the element's 0.
      expect(engine.positionMs()).toBe(600_000);
      engine.release();
    });

    it("is asked again once it plays, picture and sound held back, and the session hears of the first picture there", () => {
      const { engine, el, heard } = answeredAtStart();
      el.ready(4);
      el.fire("canplay");
      el.at(0.2);
      el.fire("playing");
      // It plays from the start: asked for the place again, and not shown to the session yet.
      expect(el.time).toBe(600);
      expect(el.video.muted).toBe(true);
      expect(el.video.style.visibility).toBe("hidden");
      expect(heard).not.toContain("firstFrame");
      expect(heard).not.toContain("status ready");
      el.fire("seeking");
      el.fire("seeked");
      expect(el.video.muted).toBe(false);
      expect(el.video.style.visibility).toBe("");
      expect(heard).toContain("status ready");
      expect(heard).toContain("firstFrame");
      vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
      expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
      engine.release();
    });

    it("is made when the element plays from the place after all", () => {
      const { engine, el, heard } = answeredAtStart();
      el.ready(4);
      el.at(600.3);
      const set = vi.spyOn(el.video, "currentTime", "set");
      el.fire("playing");
      expect(set).not.toHaveBeenCalled();
      expect(heard).toContain("firstFrame");
      expect(el.video.muted).toBe(false);
      engine.release();
    });

    it("failed when the second asking plays on from the start too: the session hears, and sees what plays", () => {
      const { engine, el, heard } = answeredAtStart();
      el.ready(4);
      el.at(0.2);
      el.fire("playing");
      el.at(0.4);
      el.fire("seeked");
      expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
      el.at(2.4);
      vi.advanceTimersByTime(SEEK_SETTLE_MS);
      expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual(["seekFailed 600000"]);
      expect(heard.indexOf("firstFrame")).toBeLessThan(heard.indexOf("seekFailed 600000"));
      expect(el.video.muted).toBe(false);
      expect(el.video.style.visibility).toBe("");
      expect(engine.positionMs()).toBe(2_400);
      engine.release();
    });

    it("is judged where it stands when paused before it plays: it waits for no play", () => {
      const { engine, el, heard } = answeredAtStart();
      el.ready(4);
      engine.pause();
      // Still at its start after the wait: asked again, paused as it is.
      vi.advanceTimersByTime(SEEK_SETTLE_MS);
      expect(el.time).toBe(600);
      el.fire("seeking");
      el.fire("seeked");
      expect(heard).toContain("status ready");
      expect(heard).toContain("firstFrame");
      expect(el.video.muted).toBe(false);
      vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
      expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
      engine.release();
    });

    it("lets go of the held picture and sound when the source is stopped meanwhile", () => {
      const { engine, el } = answeredAtStart();
      el.ready(4);
      el.at(0.2);
      el.fire("playing");
      expect(el.video.muted).toBe(true);
      engine.stop();
      expect(el.video.muted).toBe(false);
      expect(el.video.style.visibility).toBe("");
      engine.release();
    });
  });

  it("takes a seek asked while the start's is still out as the start's: shown once it is there", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source({ startMs: 600_000 }), true);
    el.ready(1);
    el.fire("loadedmetadata");
    // Skip Intro, pressed before the file plays.
    engine.seekTo(690_000);
    expect(el.time).toBe(690);
    el.at(0);
    el.fire("seeked");
    el.ready(4);
    el.at(0.2);
    el.fire("playing");
    expect(el.time).toBe(690);
    expect(heard).not.toContain("firstFrame");
    el.fire("seeked");
    expect(heard).toContain("firstFrame");
    engine.release();
  });

  it("asks for no seek of its own in a file (nothing the server makes)", () => {
    const { engine, el } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    engine.seekTo(1_200_000);
    expect(engine.seekPending?.() ?? false).toBe(false);
    engine.release();
  });

  it("stops judging a seek once the source is stopped", () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.ready(4);
    el.fire("loadedmetadata");
    engine.seekTo(1_200_000);
    engine.stop();
    vi.advanceTimersByTime(SEEK_WATCHDOG_MS * 2);
    expect(heard.filter((h) => h.startsWith("seekFailed"))).toEqual([]);
  });

  it("tells the session of the element's error, as the recovery reads it", async () => {
    const { engine, el, heard } = setup();
    engine.prepare(source(), true);
    el.fail(3, "MEDIA_ERR_DECODE");
    expect(heard).toContain("error unsupported");
    engine.release();
  });

  describe("a file it says it can't play (MEDIA_ERR_SRC_NOT_SUPPORTED)", () => {
    afterEach(() => vi.unstubAllGlobals());
    /** The element fails with code 4 as the file's address answers `answer` (a status, or nothing). */
    async function failsWith(answer: number | "unreachable" | "silent") {
      const asked: string[] = [];
      vi.stubGlobal("fetch", (url: string, init: RequestInit) => {
        asked.push(`${init.method} ${url}`);
        if (answer === "unreachable") return Promise.reject(new TypeError("Failed to fetch"));
        if (answer === "silent") return new Promise(() => undefined);
        return Promise.resolve({ status: answer });
      });
      const { engine, el, heard } = setup();
      engine.prepare(source(), true);
      el.fail(4, "MEDIA_ERR_SRC_NOT_SUPPORTED");
      await vi.advanceTimersByTimeAsync(answer === "silent" ? 5_000 : 0);
      engine.release();
      return { asked, errors: heard.filter((h) => h.startsWith("error")) };
    }

    it("asks the file's address, and takes it as the file's fault when the address answers", async () => {
      const { asked, errors } = await failsWith(206);
      expect(asked).toEqual(["HEAD http://nas:7539/api/media/pley_mk_KEY/file.mkv"]);
      expect(errors).toEqual(["error unsupported"]);
    });

    it("takes a failed address (404, or 410 once the server stopped the session) as the session's to look into", async () => {
      expect((await failsWith(404)).errors).toEqual(["error http"]);
      expect((await failsWith(410)).errors).toEqual(["error http"]);
    });

    it("takes an address nothing answers as the network's", async () => {
      expect((await failsWith("unreachable")).errors).toEqual(["error network"]);
    });

    it("takes it as the file's when the address doesn't answer in time", async () => {
      expect((await failsWith("silent")).errors).toEqual(["error unsupported"]);
    });

    it("says nothing of it once another source was asked for", async () => {
      vi.stubGlobal("fetch", () => Promise.resolve({ status: 404 }));
      const { engine, el, heard } = setup();
      engine.prepare(source(), true);
      el.fail(4, "MEDIA_ERR_SRC_NOT_SUPPORTED");
      engine.prepare(source({ url: "http://nas:7539/api/media/pley_mk_KEY/other.mkv" }), true);
      await vi.advanceTimersByTimeAsync(0);
      expect(heard.filter((h) => h.startsWith("error"))).toEqual([]);
      engine.release();
    });
  });

  it("names itself in the language shown, for Playback info", () => {
    const { engine } = setup();
    expect(engine.name).toBe(t("player.info.videoElement"));
    expect(engine.name).not.toBe("player.info.videoElement");
    engine.release();
  });

  it("leaves the host empty once released", () => {
    const { host, engine } = setup();
    engine.prepare(source(), true);
    engine.release();
    expect(host.querySelector("video")).toBeNull();
  });

  it("places the element in an area of the canvas, or over all of it", () => {
    const { engine, el } = setup();
    engine.setArea?.({ left: 480, top: 0, width: 480, height: 270 });
    expect([el.video.style.left, el.video.style.top, el.video.style.width, el.video.style.height]).toEqual(["480px", "0px", "480px", "270px"]);
    engine.setArea?.(null);
    expect(el.video.style.width).toBe("");
    engine.release();
  });

  it("says whether the source has a picture once it knows the source's streams", () => {
    const { engine, el } = setup();
    let width = 0;
    Object.defineProperty(el.video, "videoWidth", { get: () => width, configurable: true });
    engine.prepare(source({ hls: true }), true);
    // Not before the metadata: the element has no size yet either way.
    expect(engine.hasVideo()).toBeNull();
    el.ready(1);
    expect(engine.hasVideo()).toBe(false);
    width = 1920;
    expect(engine.hasVideo()).toBe(true);
    engine.release();
  });
});

describe("the element's errors", () => {
  it("map to what the recovery does with them", () => {
    expect(mediaError(2, "", source())).toMatchObject({ kind: "network" });
    expect(mediaError(3, "", source())).toMatchObject({ kind: "unsupported", container: false });
    expect(mediaError(4, "", source())).toMatchObject({ kind: "unsupported" });
    expect(mediaError(4, "", source({ hls: true }))).toMatchObject({ kind: "playlist" });
    expect(mediaError(1, "", source())).toMatchObject({ kind: "other" });
  });
});

describe("a skip the element says it made while it plays on from where it was (a 2019 Samsung set)", () => {
  const failures = (heard: string[]) => heard.filter((h) => h.startsWith("seekFailed"));

  /** Playing at `from` s, a skip to `to` answered at once and not made, then asked once more. */
  function askedAgain(from: number, to: number) {
    const w = setup();
    w.el.plays();
    w.engine.prepare(source(), true);
    w.el.ready(4);
    w.el.fire("loadedmetadata");
    w.el.fire("playing");
    w.el.at(from);
    w.engine.seekTo(to * 1000);
    w.el.at(from + 0.1);
    w.el.fire("seeked");
    w.el.at(from + 2.1);
    vi.advanceTimersByTime(SEEK_SETTLE_MS);
    expect(w.el.time).toBe(to);
    return w;
  }

  for (const [what, from, to] of [
    ["10 s on", 8, 18],
    ["10 s back", 100, 90],
    ["40 s on", 8, 48],
  ] as const) {
    it(`failed when it plays on after the second asking too: ${what}`, () => {
      const { engine, el, heard } = askedAgain(from, to);
      el.at(from + 2.2);
      el.fire("seeked");
      expect(failures(heard)).toEqual([]);
      el.at(from + 4.2);
      vi.advanceTimersByTime(SEEK_SETTLE_MS);
      expect(failures(heard)).toEqual([`seekFailed ${to * 1000}`]);
      expect(engine.positionMs()).toBe((from + 4.2) * 1000);
      engine.release();
    });
  }

  it("is made when the second asking gets there, or to a keyframe on the way", () => {
    for (const at of [18, 12.1]) {
      const { engine, el, heard } = askedAgain(8, 18);
      el.at(at);
      el.fire("seeked");
      vi.advanceTimersByTime(SEEK_SETTLE_MS + SEEK_WATCHDOG_MS * 2);
      expect(failures(heard)).toEqual([]);
      engine.release();
    }
  });

  it("failed at a resume point under 30 s too", () => {
    const { engine, el, heard } = setup();
    el.plays();
    engine.prepare(source({ startMs: 20_000 }), true);
    el.ready(1);
    el.fire("loadedmetadata");
    el.at(0);
    el.fire("seeked");
    el.ready(4);
    el.at(0.7);
    el.fire("playing");
    expect(el.time).toBe(20);
    el.at(1.2);
    el.fire("seeked");
    el.at(3.2);
    vi.advanceTimersByTime(SEEK_SETTLE_MS);
    expect(failures(heard)).toEqual(["seekFailed 20000"]);
    expect(el.video.muted).toBe(false);
    engine.release();
  });
});
