import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { EngineListener, EngineSource } from "pley-tv/player/engine";
import type { AvplayBuffer } from "../src/buffer";
import { AvplayEngine, SEEK_SETTLE_MS } from "../src/engine";
import { tizenPlatform } from "../src/platform";

/**
 * A pretend AVPlay: it records the calls that reach it, and the test says
 * how each seek ends (its success or error callback, a throw, or never)
 * and where the player is. A file's start place, told before it prepares,
 * is kept apart from the seeks (`told`), and the test says what AVPlay does
 * with it (`early`).
 */
function fakeAvplay() {
  const calls: string[] = [];
  const player = {
    state: "NONE" as "NONE" | "IDLE" | "READY" | "PLAYING" | "PAUSED",
    time: 0,
    /** How the next seek ends: "ok" and "error" wait for the test's `endSeek`. */
    seek: "ok" as "ok" | "error" | "throw",
    pendingSeek: null as null | { ok: () => void; err: (e: unknown) => void },
    /**
     * What a start place told before it prepares does: "taken" prepares at
     * the keyframe a second before it, "ignored" says yes and prepares at the
     * beginning, "error" and "throw" say no.
     */
    early: "ignored" as "taken" | "ignored" | "error" | "throw",
    told: [] as number[],
    /** The buffer amounts AVPlay was told, with its state then; `refusesBuffer`: it throws at them. */
    buffers: [] as string[],
    refusesBuffer: false,
    prepared: null as null | (() => void),
    refused: null as null | ((e: unknown) => void),
    listener: null as null | AvplayListener,
    tracks: [] as AvplayTrack[],
  };
  const avplay = {
    open: () => {
      player.state = "IDLE";
      calls.push("open");
    },
    close: () => {
      player.state = "NONE";
    },
    stop: () => {
      player.state = "IDLE";
    },
    setListener: (l: AvplayListener) => {
      player.listener = l;
    },
    setDisplayRect: () => undefined,
    setDisplayMethod: () => undefined,
    setStreamingProperty: () => undefined,
    setBufferingParam: (option: string, unit: string, amount: number) => {
      if (player.refusesBuffer) throw Object.assign(new Error("no"), { name: "InvalidValuesError" });
      player.buffers.push(`${player.state} ${option} ${unit} ${amount}`);
    },
    getStreamingProperty: () => "0",
    setSilentSubtitle: () => undefined,
    prepareAsync: (ok: () => void, err: (e: unknown) => void) => {
      player.refused = err;
      player.prepared = () => {
        player.state = "READY";
        const place = player.told.at(-1);
        if (player.early === "taken" && place !== undefined) player.time = place - 1_000;
        ok();
      };
    },
    getState: () => player.state,
    play: () => {
      player.state = "PLAYING";
      calls.push("play");
    },
    pause: () => {
      player.state = "PAUSED";
      calls.push("pause");
    },
    getCurrentTime: () => player.time,
    getDuration: () => 7_200_000,
    seekTo: (ms: number, ok: () => void, err: (e: unknown) => void) => {
      if (player.state === "IDLE") {
        player.told.push(ms);
        if (player.early === "throw") throw Object.assign(new Error("not now"), { name: "InvalidStateError" });
        if (player.early === "error") err({ name: "PLAYER_ERROR_INVALID_STATE" });
        else ok();
        return;
      }
      calls.push(`seekTo ${ms}`);
      if (player.seek === "throw") throw Object.assign(new Error("not now"), { name: "InvalidStateError" });
      player.pendingSeek = { ok, err };
    },
    getTotalTrackInfo: (): AvplayTrack[] => {
      if (player.state === "NONE" || player.state === "IDLE") throw Object.assign(new Error("not now"), { name: "InvalidStateError" });
      return player.tracks;
    },
    setSelectTrack: (type: string, index: number) => {
      if (player.state !== "PLAYING" && player.state !== "PAUSED") throw Object.assign(new Error("not now"), { name: "InvalidStateError" });
      calls.push(`setSelectTrack ${type} ${index}`);
    },
    getCurrentStreamInfo: (): AvplayTrack[] => [],
  };
  /** Ends the seek in flight as `player.seek` says. */
  const endSeek = () => {
    const p = player.pendingSeek;
    player.pendingSeek = null;
    if (player.seek === "error") p?.err({ name: "PLAYER_ERROR_SEEK_FAILED" });
    else p?.ok();
  };
  return { avplay, player, calls, endSeek };
}

function source(startMs: number): EngineSource {
  return { url: "http://nas/f.mkv", hls: false, mime: "video/x-matroska", startMs, durationHintMs: null, video: null, audioCodec: null };
}

let fake: ReturnType<typeof fakeAvplay>;
let heard: string[];
let failed: number[];
/** The seeks the session heard of as slow (still loading), not refused. */
let slow: number[];
/** How each seek the session heard of failed, as the server's log will say. */
let hows: (string | undefined)[];
let engine: AvplayEngine;
/** What the session does once the engine lists the source's tracks. */
let opened: (() => void) | null;

/** The engine of a set before 2020 (Tizen 5), whose AVPlay starts streams at their first segment, or of a later one. */
function makeEngine(before2020: boolean, buffer: AvplayBuffer | null = null) {
  engine = new AvplayEngine(document.createElement("div"), false, before2020, buffer);
  const listener: EngineListener = {
    status: (s) => heard.push(s),
    firstFrame: () => heard.push("firstFrame"),
    error: (e) => heard.push(`error ${e.kind}`),
    tracks: () => opened?.(),
    seekFailed: (ms, s, how) => {
      failed.push(ms);
      if (s) slow.push(ms);
      hows.push(how);
    },
  };
  engine.setListener(listener);
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(console, "info").mockImplementation(() => undefined);
  fake = fakeAvplay();
  vi.stubGlobal("webapis", { avplay: fake.avplay });
  heard = [];
  failed = [];
  slow = [];
  hows = [];
  opened = null;
  makeEngine(true);
});

afterEach(() => {
  engine.release();
  vi.useRealTimers();
});

/** A source opened at `startMs` and playing, its resume seek (if any) ended as the fake says. */
function playing(startMs = 0) {
  engine.prepare(source(startMs), true);
  fake.player.prepared!();
  if (startMs >= 1000) fake.endSeek();
  fake.player.time = startMs + 1;
}

describe("a file AVPlay can't open", () => {
  it("is one the TV doesn't support, by whichever way AVPlay says so", () => {
    engine.prepare(source(0), true);
    fake.player.listener!.onerror!("InvalidAccessError");
    fake.player.refused!({ name: "InvalidAccessError" });
    expect(heard.filter((h) => h.startsWith("error"))).toEqual(["error unsupported", "error unsupported"]);
    // Once it is open, the same name is the player's own trouble.
    playing();
    fake.player.listener!.onerror!("InvalidAccessError");
    expect(heard.at(-1)).toBe("error other");
  });
});

describe("AVPlay's audio tracks", () => {
  const track = (index: number, language: string): AvplayTrack => ({ index, type: "AUDIO", extra_info: JSON.stringify({ language }) });

  beforeEach(() => {
    fake.player.tracks = [track(1, "eng"), track(2, "jpn")];
    opened = () => void engine.selectAudio(1, "jpn");
  });

  it("switches to the one chosen as the file starts, when its tracks are known", () => {
    engine.prepare(source(0), true);
    // Still opening: no track to switch to yet, and the session is told so.
    expect(engine.selectAudio(1, "jpn")).toBe(false);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play", "setSelectTrack AUDIO 2"]);
  });

  it("switches once it plays, for a file opened paused", () => {
    engine.prepare(source(0), false);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open"]);
    engine.play();
    expect(fake.calls).toEqual(["open", "play", "setSelectTrack AUDIO 2"]);
    // Once: played again after a pause, the track is the one it plays already.
    engine.pause();
    engine.play();
    expect(fake.calls.slice(3)).toEqual(["pause", "play"]);
  });

  it("knows a language by either of its codes: AVPlay says \"de\" where the file says \"ger\"", () => {
    fake.player.tracks = [track(1, "en"), track(2, "de"), track(3, "zh"), track(4, "xx")];
    const chosen: [number, string][] = [[1, "ger"], [2, "chi"], [3, "xxx"], [0, "deu"]];
    for (const [ordinal, language] of chosen) {
      opened = () => expect(engine.selectAudio(ordinal, language)).toBe(true);
      engine.prepare(source(0), true);
      fake.player.prepared!();
    }
    // The last is found by its language, where the ordinal is another's.
    expect(fake.calls.filter((c) => c.startsWith("setSelectTrack"))).toEqual([2, 3, 4, 2].map((i) => `setSelectTrack AUDIO ${i}`));
    opened = () => expect(engine.selectAudio(0, "fre")).toBe(false);
    engine.prepare(source(0), true);
    fake.player.prepared!();
  });

  it("knows a 2019 set's names, the first letters of the file's code: \"jp\" where the file says \"jpn\"", () => {
    fake.player.tracks = ["en", "jp", "po", "cz", "gr", "sw", "du", "tu"].map((language, i) => track(i + 1, language));
    ["jpn", "por", "cze", "gre", "swe", "dut", "tur"].forEach((language, i) => {
      opened = () => expect(engine.selectAudio(i + 1, language)).toBe(true);
      engine.prepare(source(0), true);
      fake.player.prepared!();
      expect(fake.calls.filter((c) => c.startsWith("setSelectTrack")).pop()).toBe(`setSelectTrack AUDIO ${i + 2}`);
    });
  });

  it("finds a language by its own name before a shortened one: Russian is \"ru\", and so is a 2019 set's Romanian", () => {
    fake.player.tracks = [track(1, "en"), track(2, "ru"), track(3, "ro")];
    for (const [language, index] of [["rum", 3], ["rus", 2]] as const) {
      opened = () => expect(engine.selectAudio(0, language)).toBe(true);
      engine.prepare(source(0), true);
      fake.player.prepared!();
      expect(fake.calls.filter((c) => c.startsWith("setSelectTrack")).pop()).toBe(`setSelectTrack AUDIO ${index}`);
    }
  });

  it("takes the place it is sure of when AVPlay has a name of its own for the language: Finnish is a 2019 set's \"fr\"", () => {
    fake.player.tracks = ["en", "fr", "fr", "po", "po"].map((language, i) => track(i + 1, language));
    const picked = (ordinal: number, language: string, sure: boolean) => {
      fake.calls.length = 0;
      return engine.selectAudio(ordinal, language, sure) ? fake.calls[0] : false;
    };
    opened = null;
    engine.prepare(source(0), true);
    fake.player.prepared!();
    expect(picked(2, "fin", true)).toBe("setSelectTrack AUDIO 3");
    expect(picked(2, "fin", false)).toBe(false);
    expect(picked(4, "por", true)).toBe("setSelectTrack AUDIO 5");
    // Not sure, and another's place: Polish and Portuguese are both "po".
    expect(picked(0, "por", false)).toBe(false);
    // Sure, but another track is in the language by its own name: that one.
    expect(picked(0, "fre", true)).toBe("setSelectTrack AUDIO 2");
  });

  it("leaves the one a file starts with as it is, when AVPlay says so", () => {
    fake.avplay.getCurrentStreamInfo = () => [track(1, "eng")];
    opened = () => expect(engine.selectAudio(0, "eng")).toBe(true);
    engine.prepare(source(0), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play"]);
    engine.prepare(source(0), false);
    fake.player.prepared!();
    engine.play();
    expect(fake.calls).not.toContain("setSelectTrack AUDIO 1");
    // Another one, it switches to; and one picked later always, whatever AVPlay still says it plays.
    opened = () => expect(engine.selectAudio(1, "jpn")).toBe(true);
    engine.prepare(source(0), true);
    fake.player.prepared!();
    engine.selectAudio(0, "eng");
    expect(fake.calls.filter((c) => c.startsWith("setSelectTrack"))).toEqual(["setSelectTrack AUDIO 2", "setSelectTrack AUDIO 1"]);
  });

  it("leaves a file's only one as it is", () => {
    fake.player.tracks = [track(1, "eng")];
    opened = () => expect(engine.selectAudio(0, "eng")).toBe(true);
    engine.prepare(source(0), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play"]);
  });
});

describe("AVPlay's seeks", () => {
  it("tells the session of a seek AVPlay refuses, and stops waiting for it", () => {
    playing();
    fake.player.time = 60_000;
    fake.player.seek = "error";
    engine.seekTo(1_200_000);
    expect(engine.status()).toBe("buffering");
    fake.endSeek();
    expect(failed).toEqual([1_200_000]);
    expect(hows).toEqual(["SEEK_ERROR_PLAYER_ERROR_SEEK_FAILED"]);
    expect(engine.status()).toBe("ready");
    // Where it really is, not where it was asked to go.
    expect(engine.positionMs()).toBe(60_000);
  });

  it("tells the session of a seek AVPlay says it made but that never moved it, once it played a while", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.endSeek();
    // AVPlay waits for the stream: nothing is decided meanwhile, however long.
    fake.player.listener!.onbufferingstart!();
    vi.advanceTimersByTime(10_000);
    expect(failed).toEqual([]);
    fake.player.listener!.onbufferingcomplete!();
    vi.advanceTimersByTime(3_500);
    expect(failed).toEqual([1_200_000]);
    expect(hows).toEqual(["SEEK_NOT_LANDED"]);
  });

  it("says nothing of a seek that landed", () => {
    playing();
    engine.seekTo(1_200_000);
    fake.player.time = 1_200_400;
    fake.endSeek();
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("gives up waiting for a stream that never shows where it went", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.endSeek();
    fake.player.listener!.onbufferingstart!();
    vi.advanceTimersByTime(16_000);
    expect(failed).toEqual([1_200_000]);
    // Still loading: a slow network, not a refusal to remember for the kind of file.
    expect(slow).toEqual([1_200_000]);
    expect(hows).toEqual(["SEEK_STILL_LOADING"]);
  });

  it("tells the session of a seek that played on from where it was as refused, not slow", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.endSeek();
    fake.player.time = 63_000;
    vi.advanceTimersByTime(3_500);
    expect(failed).toEqual([1_200_000]);
    expect(slow).toEqual([]);
  });

  it("doesn't judge a seek made while paused until it plays: paused, AVPlay's time doesn't move", () => {
    playing();
    fake.player.time = 1_200_000;
    engine.pause();
    engine.seekTo(1_210_000);
    fake.endSeek();
    // AVPlay ignored it, and stays where it was while paused.
    vi.advanceTimersByTime(60_000);
    expect(failed).toEqual([]);
    engine.play();
    fake.player.time = 1_203_000;
    vi.advanceTimersByTime(3_500);
    expect(failed).toEqual([1_210_000]);
  });

  it("takes a seek made while paused as landed once it plays on from there", () => {
    playing();
    fake.player.time = 1_200_000;
    engine.pause();
    engine.seekTo(1_210_000);
    fake.player.time = 1_210_000;
    fake.endSeek();
    vi.advanceTimersByTime(60_000);
    engine.play();
    fake.player.time = 1_213_000;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("counts only the time it played toward a seek's check, not a pause in between", () => {
    playing();
    fake.player.time = 1_200_000;
    engine.seekTo(1_210_000);
    fake.endSeek();
    vi.advanceTimersByTime(1_000);
    engine.pause();
    vi.advanceTimersByTime(30_000);
    engine.play();
    // AVPlay ignored it: 1 s played before the pause, 3 s after, from where it was.
    fake.player.time = 1_204_000;
    vi.advanceTimersByTime(3_000);
    expect(failed).toEqual([1_210_000]);
  });

  it("survives a seek that throws: the session hears of it, and later calls still reach AVPlay", () => {
    playing();
    fake.player.seek = "throw";
    engine.seekTo(1_000_000);
    expect(failed).toEqual([1_000_000]);
    expect(hows).toEqual(["SEEK_ERROR_InvalidStateError"]);
    expect(engine.status()).toBe("ready");
    fake.player.seek = "ok";
    fake.calls.length = 0;
    engine.pause();
    engine.seekTo(2_000_000);
    fake.endSeek();
    engine.play();
    expect(fake.calls).toEqual(["pause", "seekTo 2000000", "play"]);
  });

  it("stops waiting for a seek AVPlay never answers", () => {
    playing();
    engine.seekTo(1_200_000);
    engine.pause();
    expect(fake.calls).not.toContain("pause");
    vi.advanceTimersByTime(10_000);
    expect(engine.status()).toBe("ready");
    expect(fake.calls).toContain("pause");
  });

  it("tells the session of a seek AVPlay never answered that left it where it was", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    vi.advanceTimersByTime(10_000);
    expect(failed).toEqual([]);
    fake.player.time = 63_000;
    vi.advanceTimersByTime(3_500);
    expect(failed).toEqual([1_200_000]);
    expect(hows).toEqual(["SEEK_UNANSWERED"]);
  });

  it("holds the position it was asked for while the seek is made, not AVPlay's stale time", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    expect(engine.positionMs()).toBe(1_200_000);
    fake.player.listener!.oncurrentplaytime!(60_500);
    expect(engine.positionMs()).toBe(1_200_000);
    fake.endSeek();
    // Just after: AVPlay's time catches up.
    expect(engine.positionMs()).toBe(1_200_000);
    fake.player.time = 1_201_000;
    expect(engine.positionMs()).toBe(1_201_000);
  });
});

describe("AVPlay while it makes a seek", () => {
  /** Every call that reaches AVPlay from now on, by name. */
  function watch(): string[] {
    const asked: string[] = [];
    const avplay = fake.avplay as unknown as Record<string, (...a: unknown[]) => unknown>;
    for (const name of Object.keys(avplay)) {
      const real = avplay[name]!;
      avplay[name] = (...a: unknown[]) => {
        asked.push(name);
        return real(...a);
      };
    }
    return asked;
  }

  it("is asked nothing until the seek's callback: Samsung allows no other call meanwhile", () => {
    playing();
    fake.player.time = 42_000;
    expect(engine.durationMs()).toBe(7_200_000);
    engine.seekTo(1_200_000);
    const asked = watch();
    // What the session reads on its clock while the seek runs.
    expect(engine.positionMs()).toBe(1_200_000);
    expect(engine.durationMs()).toBe(7_200_000);
    expect(engine.bufferedMs()).toBe(1_200_000);
    expect(engine.playing()).toBe(true);
    expect(engine.stats()).toBeNull();
    expect(engine.hasVideo()).toBeNull();
    expect(engine.bandwidthKbps()).toBeNull();
    expect(engine.audioTracks()).toEqual([]);
    engine.setArea({ left: 0, top: 0, width: 480, height: 270 });
    engine.pause();
    engine.seekTo(1_230_000);
    expect(asked).toEqual([]);
    // Answered: the calls that waited reach it, the newer seek among them.
    fake.endSeek();
    expect(asked).toContain("setDisplayRect");
    expect(asked).toContain("pause");
    expect(asked.filter((name) => name === "seekTo")).toHaveLength(1);
  });

  it("says where AVPlay is once it refused the seek, not where the seek went", () => {
    playing();
    fake.player.time = 42_000;
    fake.player.seek = "error";
    engine.seekTo(1_200_000);
    expect(engine.positionMs()).toBe(1_200_000);
    fake.endSeek();
    expect(failed).toEqual([1_200_000]);
    expect(engine.positionMs()).toBe(42_000);
  });

  it("is asked nothing while it makes the seek to a file's resume point", () => {
    engine.prepare(source(600_000), true);
    fake.player.prepared?.();
    const asked = watch();
    expect(engine.positionMs()).toBe(600_000);
    expect(engine.playing()).toBe(false);
    expect(engine.durationMs()).toBe(0);
    expect(asked).toEqual([]);
    fake.endSeek();
    expect(asked).toContain("play");
  });
});

describe("AVPlay's resume", () => {
  it("seeks there once prepared on a set before 2020, and tells the session at once when refused", () => {
    fake.player.seek = "error";
    engine.prepare(source(3_600_000), true);
    expect(fake.player.told).toEqual([]);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "seekTo 3600000"]);
    fake.endSeek();
    expect(fake.calls).toEqual(["open", "seekTo 3600000", "play"]);
    expect(failed).toEqual([3_600_000]);
    expect(hows).toEqual(["SEEK_ERROR_PLAYER_ERROR_SEEK_FAILED"]);
    expect(heard).not.toContain("error other");
  });

  it("plays when the resume seek throws", () => {
    fake.player.seek = "throw";
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "seekTo 3600000", "play"]);
    fake.player.listener!.oncurrentplaytime!(1_500);
    expect(failed).toEqual([3_600_000]);
  });

  it("tells the session of a resume AVPlay says it made but that starts at the beginning", () => {
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    fake.endSeek();
    fake.player.time = 3_000;
    vi.advanceTimersByTime(3_500);
    expect(failed).toEqual([3_600_000]);
  });

  it("shows the resume point until AVPlay says where it is", () => {
    engine.prepare(source(3_600_000), true);
    expect(engine.positionMs()).toBe(3_600_000);
    fake.player.prepared!();
    expect(engine.positionMs()).toBe(3_600_000);
    fake.endSeek();
    fake.player.time = 3_600_200;
    expect(engine.positionMs()).toBe(3_600_200);
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("doesn't seek to a start under a second", () => {
    engine.prepare(source(500), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play"]);
    expect(failed).toEqual([]);
  });
});

describe("AVPlay told a file's resume point before it prepares (2020 and later sets)", () => {
  beforeEach(() => {
    engine.release();
    makeEngine(false);
  });

  /** AVPlay says its time, as it does twice a second once asked to play. */
  const tick = (ms: number) => {
    fake.player.time = ms;
    fake.player.listener!.oncurrentplaytime!(ms);
  };

  it("starts there with no seek after, when AVPlay prepares at the place", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), true);
    expect(fake.player.told).toEqual([3_600_000]);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play"]);
    // The keyframe before the place, once AVPlay says where it is.
    expect(engine.positionMs()).toBe(3_599_000);
    tick(3_599_500);
    fake.player.time = 3_602_000;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("isn't ready, and shows no picture, while AVPlay still buffers the place it prepared at", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    // Prepared, asked to play, and repeating the time it prepared at: it doesn't play yet.
    tick(3_599_000);
    tick(3_599_000);
    expect(engine.status()).toBe("buffering");
    expect(heard).not.toContain("firstFrame");
    tick(3_599_400);
    expect(engine.status()).toBe("ready");
    expect(heard.filter((h) => h === "firstFrame")).toEqual(["firstFrame"]);
  });

  it("is ready once AVPlay says its buffering of the place is over", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    tick(3_599_000);
    expect(heard).not.toContain("firstFrame");
    fake.player.listener!.onbufferingcomplete!();
    expect(engine.status()).toBe("ready");
    expect(heard.filter((h) => h === "firstFrame")).toEqual(["firstFrame"]);
    tick(3_599_400);
    expect(heard.filter((h) => h === "firstFrame")).toEqual(["firstFrame"]);
  });

  it("is ready at the place when opened paused: nothing more comes until it plays", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), false);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open"]);
    expect(engine.status()).toBe("ready");
    expect(heard).toContain("firstFrame");
    expect(engine.positionMs()).toBe(3_599_000);
  });

  it("tells the session when AVPlay prepared at the place but plays on from the beginning", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    tick(0);
    fake.player.time = 3_000;
    vi.advanceTimersByTime(3_500);
    expect(failed).toEqual([3_600_000]);
    expect(hows).toEqual(["SEEK_NOT_LANDED"]);
  });

  it("seeks there once prepared, when AVPlay prepared at the beginning all the same", () => {
    engine.prepare(source(3_600_000), true);
    expect(fake.player.told).toEqual([3_600_000]);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "seekTo 3600000"]);
    fake.endSeek();
    fake.player.time = 3_600_200;
    expect(fake.calls).toEqual(["open", "seekTo 3600000", "play"]);
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("plays from where AVPlay is when it refuses the resume point, and tells the session", () => {
    fake.player.seek = "error";
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "seekTo 3600000"]);
    fake.endSeek();
    expect(fake.calls).toEqual(["open", "seekTo 3600000", "play"]);
    // AVPlay took the place before it prepared: where it plays says whether it is there after all.
    expect(failed).toEqual([]);
    fake.player.listener!.oncurrentplaytime!(0);
    expect(failed).toEqual([]);
    fake.player.time = 2_000;
    fake.player.listener!.oncurrentplaytime!(2_000);
    expect(failed).toEqual([3_600_000]);
    expect(hows).toEqual(["SEEK_ERROR_PLAYER_ERROR_SEEK_FAILED"]);
    expect(heard).not.toContain("error other");
    // Its real place, not the resume point it never reached.
    expect(engine.positionMs()).toBe(2_000);
  });

  it("says nothing of a seek refused once prepared when it plays from the place after all", () => {
    fake.player.seek = "error";
    engine.prepare(source(3_600_000), true);
    fake.player.prepared!();
    fake.endSeek();
    fake.player.listener!.oncurrentplaytime!(0);
    fake.player.time = 3_599_500;
    fake.player.listener!.oncurrentplaytime!(3_599_500);
    fake.player.listener!.oncurrentplaytime!(3_600_500);
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
    expect(engine.positionMs()).toBe(3_599_500);
  });

  for (const early of ["error", "throw"] as const) {
    it(`tells the session at once of a seek refused once prepared, when AVPlay wouldn't be told the place (${early})`, () => {
      fake.player.early = early;
      fake.player.seek = "error";
      engine.prepare(source(3_600_000), true);
      fake.player.prepared!();
      expect(fake.calls).toEqual(["open", "seekTo 3600000"]);
      fake.endSeek();
      expect(fake.calls).toEqual(["open", "seekTo 3600000", "play"]);
      expect(failed).toEqual([3_600_000]);
      expect(hows).toEqual(["SEEK_ERROR_PLAYER_ERROR_SEEK_FAILED"]);
    });
  }

  it("seeks to a place asked for while it opened, though it prepared at the resume point", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), true);
    engine.seekTo(3_000_000);
    fake.player.prepared!();
    // Nearer the resume point than the beginning, but not where it was last asked to start.
    expect(fake.calls).toEqual(["open", "seekTo 3000000"]);
    fake.endSeek();
    expect(fake.calls).toEqual(["open", "seekTo 3000000", "play"]);
  });

  it("seeks back to the start asked for while it opened: AVPlay is at the resume point", () => {
    fake.player.early = "taken";
    engine.prepare(source(3_600_000), true);
    engine.seekTo(0);
    fake.player.prepared!();
    // Not to 0, which AVPlay refuses.
    expect(fake.calls).toEqual(["open", "seekTo 100"]);
    fake.endSeek();
    fake.player.time = 300;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("makes no seek for the start asked for while it opened, when AVPlay is at the beginning", () => {
    engine.prepare(source(3_600_000), true);
    engine.seekTo(0);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play"]);
  });

  it("tells it of no place under a second, and of none in a stream", () => {
    engine.prepare(source(500), true);
    fake.player.prepared!();
    engine.prepare({ ...source(3_600_000), url: "http://nas/master.m3u8", hls: true, mime: null }, true);
    fake.player.prepared!();
    expect(fake.player.told).toEqual([]);
  });
});

describe("AVPlay's seeks, one after another and after they land", () => {
  it("lets a seek asked while another is made decide the outcome (made)", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(600_000);
    engine.seekTo(1_200_000);
    expect(fake.calls.filter((c) => c.startsWith("seekTo"))).toEqual(["seekTo 600000"]);
    fake.endSeek();
    // The second goes to AVPlay now; the first's outcome is moot.
    expect(fake.calls.filter((c) => c.startsWith("seekTo"))).toEqual(["seekTo 600000", "seekTo 1200000"]);
    expect(engine.status()).toBe("buffering");
    expect(engine.positionMs()).toBe(1_200_000);
    vi.advanceTimersByTime(5_000);
    expect(failed).toEqual([]);
    fake.player.time = 1_200_300;
    fake.endSeek();
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("lets a seek asked while another is made decide the outcome (refused)", () => {
    playing();
    fake.player.time = 60_000;
    fake.player.seek = "error";
    engine.seekTo(600_000);
    engine.seekTo(1_200_000);
    fake.endSeek();
    expect(failed).toEqual([]);
    expect(engine.status()).toBe("buffering");
    expect(engine.positionMs()).toBe(1_200_000);
    fake.endSeek();
    expect(failed).toEqual([1_200_000]);
  });

  it("lets go of the place it held once the seek landed a little past it", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.player.time = 1_203_000;
    fake.endSeek();
    for (let i = 1; i <= 5; i++) {
      vi.advanceTimersByTime(1_000);
      fake.player.time = 1_203_000 + i * 1_000;
    }
    expect(engine.positionMs()).toBe(1_208_000);
    expect(failed).toEqual([]);
  });

  it("takes a landing on a keyframe well before the target as landed", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.player.time = 1_190_000;
    fake.endSeek();
    fake.player.time = 1_193_000;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("takes a short skip landing on the keyframe before where it came from as made (a long-GOP file)", () => {
    playing();
    fake.player.time = 1_200_000;
    engine.seekTo(1_210_000);
    fake.endSeek();
    // On the keyframe 2 s before where it came from, played 3 s by the check.
    fake.player.time = 1_201_000;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("tells the session of a short skip AVPlay says it made but that played on from where it was", () => {
    playing();
    fake.player.time = 1_200_000;
    engine.seekTo(1_210_000);
    fake.endSeek();
    // Where it came from, played 3 s by the check.
    fake.player.time = 1_203_000;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([1_210_000]);
  });

  it("takes a landing a little past the target, played a while, as landed", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.endSeek();
    fake.player.time = 1_206_000;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
  });

  it("takes a landing on a stream that keeps waiting as landed once it played on from there", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(1_200_000);
    fake.endSeek();
    let t = 1_200_000;
    for (let i = 0; i < 3; i++) {
      vi.advanceTimersByTime(2_500);
      t += 2_500;
      fake.player.time = t;
      fake.player.listener!.onbufferingstart!();
      vi.advanceTimersByTime(2_000);
      fake.player.listener!.onbufferingcomplete!();
    }
    vi.advanceTimersByTime(5_000);
    expect(failed).toEqual([]);
  });

  it("says nothing of a seek once the stream ended", () => {
    playing();
    fake.player.time = 60_000;
    engine.seekTo(7_198_000);
    fake.player.time = 7_198_100;
    fake.endSeek();
    fake.player.listener!.onbufferingstart!();
    fake.player.time = 7_200_000;
    fake.player.listener!.onstreamcompleted!();
    fake.player.time = 0;
    vi.advanceTimersByTime(20_000);
    expect(failed).toEqual([]);
    expect(engine.positionMs()).not.toBe(0);
  });

  it("starts at a place asked for while the source opens, not the resume point", () => {
    engine.prepare(source(3_600_000), true);
    engine.seekTo(1_000_000);
    expect(fake.calls).toEqual(["open"]);
    expect(engine.positionMs()).toBe(1_000_000);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "seekTo 1000000"]);
    fake.endSeek();
    expect(fake.calls).toEqual(["open", "seekTo 1000000", "play"]);
  });
});

describe("AVPlay's seeks in a stream the server makes", () => {
  function hls(startMs: number): EngineSource {
    return { ...source(startMs), url: "http://nas/master.m3u8", hls: true, mime: null };
  }

  it("plays a stream resumed part-way first, and seeks to the resume point once it plays", () => {
    // Tizen's player prepares a stream from its first segment and doesn't answer a seek before it plays.
    engine.prepare(hls(600_000), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "play"]);
    expect(engine.positionMs()).toBe(600_000);
    fake.player.time = 40;
    fake.player.listener!.oncurrentplaytime!(40);
    expect(fake.calls).toEqual(["open", "play", "seekTo 600000"]);
    // The resume point shows meanwhile, not the stream's start.
    expect(engine.positionMs()).toBe(600_000);
    vi.advanceTimersByTime(12_000);
    fake.player.time = 600_100;
    fake.endSeek();
    vi.advanceTimersByTime(20_000);
    fake.player.time = 620_000;
    expect(failed).toEqual([]);
    // Once only: later times don't seek again.
    fake.player.listener!.oncurrentplaytime!(620_000);
    expect(fake.calls.filter((c) => c.startsWith("seekTo"))).toEqual(["seekTo 600000"]);
  });

  it("says so to the session, which then has the server start a stream at its first segment too", () => {
    expect(engine.hlsFromFirstSegment).toBe(true);
  });

  it("seeks a stream to its resume point before it plays on 2020 and later sets", () => {
    engine.release();
    engine = new AvplayEngine(document.createElement("div"), false, false);
    engine.setListener({ status: () => undefined, firstFrame: () => undefined, error: () => undefined, tracks: () => undefined, seekFailed: (ms) => failed.push(ms) });
    expect(engine.hlsFromFirstSegment).toBe(false);
    engine.prepare(hls(600_000), true);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open", "seekTo 600000"]);
    fake.endSeek();
    expect(fake.calls).toEqual(["open", "seekTo 600000", "play"]);
  });

  it("drops the resume point for a seek to the start asked before the stream plays", () => {
    engine.prepare(hls(600_000), true);
    fake.player.prepared!();
    engine.seekTo(0);
    fake.player.time = 40;
    fake.player.listener!.oncurrentplaytime!(40);
    expect(fake.calls.filter((c) => c.startsWith("seekTo"))).toEqual([]);
    expect(engine.positionMs()).toBe(40);
  });

  it("seeks a stream opened paused to its resume point once it plays", () => {
    engine.prepare(hls(600_000), false);
    fake.player.prepared!();
    expect(fake.calls).toEqual(["open"]);
    engine.play();
    fake.player.time = 40;
    fake.player.listener!.oncurrentplaytime!(40);
    expect(fake.calls).toEqual(["open", "play", "seekTo 600000"]);
  });

  it("tells the session when a stream resumed part-way can't get to the resume point", () => {
    engine.prepare(hls(600_000), true);
    fake.player.prepared!();
    fake.player.seek = "error";
    fake.player.time = 40;
    fake.player.listener!.oncurrentplaytime!(40);
    fake.endSeek();
    expect(failed).toEqual([600_000]);
  });

  it("doesn't judge a seek AVPlay never answered by its time from before it", () => {
    engine.prepare(hls(0), true);
    fake.player.prepared!();
    fake.player.time = 60_000;
    engine.seekTo(1_800_000);
    vi.advanceTimersByTime(60_000);
    expect(failed).toEqual([]);
  });

  it("takes a seek the stream is still waiting for when the check is due as made", () => {
    engine.prepare(hls(0), true);
    fake.player.prepared!();
    fake.player.time = 60_000;
    engine.seekTo(1_800_000);
    fake.endSeek();
    fake.player.listener!.onbufferingstart!();
    vi.advanceTimersByTime(16_000);
    expect(failed).toEqual([]);
  });
});

describe("AVPlay plays on by itself", () => {
  function hls(startMs: number): EngineSource {
    return { ...source(startMs), url: "http://nas/master.m3u8", hls: true, mime: null };
  }
  /** Each status the session hears, with AVPlay's state then: the session reads `playing()` as it hears "ready". */
  function watchState(): string[] {
    const seen: string[] = [];
    engine.setListener({
      status: (s) => seen.push(`${s}:${fake.player.state}`),
      firstFrame: () => undefined,
      error: () => undefined,
      tracks: () => undefined,
      seekFailed: (ms) => failed.push(ms),
    });
    return seen;
  }
  /** The next seek leaves AVPlay paused, as Tizen 5's player can after a seek in a stream. */
  function seeksPause(): void {
    const seekTo = fake.avplay.seekTo;
    fake.avplay.seekTo = (ms, ok, err) => {
      fake.player.state = "PAUSED";
      seekTo(ms, ok, err);
    };
  }

  it("says a stream started part-way (a jump's new session) is ready only once AVPlay plays", () => {
    const seen = watchState();
    engine.prepare(hls(1_200_000), true);
    fake.player.prepared!();
    expect(seen.filter((s) => s.startsWith("ready"))).toEqual(["ready:PLAYING"]);
  });

  it("says a file is ready only once AVPlay plays", () => {
    const seen = watchState();
    engine.prepare(source(0), true);
    fake.player.prepared!();
    expect(seen.filter((s) => s.startsWith("ready"))).toEqual(["ready:PLAYING"]);
  });

  it("says a file resumed part-way is ready only once AVPlay plays", () => {
    const seen = watchState();
    engine.prepare(source(600_000), true);
    fake.player.prepared!();
    fake.player.time = 600_000;
    fake.endSeek();
    expect(seen.filter((s) => s.startsWith("ready"))).toEqual(["ready:PLAYING"]);
  });

  it("isn't ready while it prepares: AVPlay's buffering then is before it plays", () => {
    const seen = watchState();
    engine.prepare(source(0), true);
    fake.player.listener!.onbufferingcomplete!();
    expect(seen.filter((s) => s.startsWith("ready"))).toEqual([]);
  });

  it("isn't ready while it seeks to a file's resume point, before it plays", () => {
    const seen = watchState();
    engine.prepare(source(600_000), true);
    fake.player.prepared!();
    fake.player.listener!.onbufferingcomplete!();
    fake.player.time = 600_000;
    fake.endSeek();
    expect(seen.filter((s) => s.startsWith("ready"))).toEqual(["ready:PLAYING"]);
  });

  it("plays on after a seek in a stream that left AVPlay paused", () => {
    engine.prepare(hls(1_200_000), true);
    fake.player.prepared!();
    seeksPause();
    fake.player.time = 40;
    fake.player.listener!.oncurrentplaytime!(40);
    fake.player.time = 1_200_100;
    fake.endSeek();
    expect(fake.player.state).toBe("PLAYING");
  });

  it("plays on after a seek that left AVPlay paused while playing", () => {
    playing();
    seeksPause();
    engine.seekTo(1_200_000);
    fake.endSeek();
    expect(fake.player.state).toBe("PLAYING");
  });

  it("stays paused after a seek asked while paused", () => {
    playing();
    engine.pause();
    fake.calls.length = 0;
    engine.seekTo(1_200_000);
    fake.endSeek();
    expect(fake.calls).toEqual(["seekTo 1200000"]);
    expect(fake.player.state).toBe("PAUSED");
  });
});

describe("AVPlay's seek still being made", () => {
  it("says a seek in a stream is still being made, until AVPlay answers it", () => {
    engine.prepare({ ...source(0), url: "http://nas/master.m3u8", hls: true, mime: null }, true);
    fake.player.prepared!();
    expect(engine.seekPending()).toBe(false);
    engine.seekTo(1_200_000);
    expect(engine.seekPending()).toBe(true);
    fake.endSeek();
    expect(engine.seekPending()).toBe(false);
  });

  it("is already being made when the session hears it wait for it: the wait is the seek's, not a stall", () => {
    const pendingAtBuffering: boolean[] = [];
    engine.setListener({
      status: (s) => s === "buffering" && pendingAtBuffering.push(engine.seekPending()),
      firstFrame: () => undefined,
      error: () => undefined,
      tracks: () => undefined,
    });
    // A stream resumed part-way: its own seek to the resume point, once it plays.
    engine.prepare({ ...source(600_000), url: "http://nas/master.m3u8", hls: true, mime: null }, true);
    fake.player.prepared!();
    pendingAtBuffering.length = 0;
    fake.player.time = 40;
    fake.player.listener!.oncurrentplaytime!(40);
    expect(fake.calls.at(-1)).toBe("seekTo 600000");
    expect(pendingAtBuffering).toEqual([true]);
  });

  it("says nothing of a seek in a file: AVPlay answers those itself", () => {
    playing();
    engine.seekTo(1_200_000);
    expect(engine.seekPending()).toBe(false);
  });
});

describe("AVPlay's picture", () => {
  const track = (index: number, type: "VIDEO" | "AUDIO", extra: Record<string, string>) => ({ index, type, extra_info: JSON.stringify(extra) });

  it("says a stream has a picture when AVPlay lists its video without a size", () => {
    playing();
    fake.avplay.getCurrentStreamInfo = () => [track(0, "VIDEO", { fourCC: "H264" }), track(1, "AUDIO", { fourCC: "mp4a" })];
    expect(engine.stats()?.width).toBeUndefined();
    expect(engine.hasVideo()).toBe(true);
  });

  it("says so from the whole list when the stream now playing can't be read", () => {
    playing();
    fake.avplay.getCurrentStreamInfo = () => {
      throw new Error("not now");
    };
    fake.avplay.getTotalTrackInfo = () => [track(0, "VIDEO", {}), track(1, "AUDIO", {})];
    expect(engine.stats()).toBeNull();
    expect(engine.hasVideo()).toBe(true);
  });

  it("says a stream with sound alone has none, and nothing when AVPlay lists nothing", () => {
    playing();
    fake.avplay.getCurrentStreamInfo = () => [track(0, "AUDIO", { fourCC: "mp4a" })];
    expect(engine.hasVideo()).toBe(false);
    fake.avplay.getCurrentStreamInfo = () => [];
    expect(engine.hasVideo()).toBeNull();
  });
});

describe("AVPlay's buffer", () => {
  let seconds: number | null;
  let stalled: string[];
  beforeEach(() => {
    engine.release();
    seconds = 4;
    stalled = [];
    makeEngine(false, { seconds: () => seconds, stalled: (s) => stalled.push(s.url) });
  });
  /** Playing, its first picture shown. */
  const shown = () => {
    playing();
    fake.player.listener!.oncurrentplaytime!(500);
  };

  it("is told between opening and preparing, for the start and for seeks and stalls", () => {
    engine.prepare(source(0), true);
    expect(fake.player.buffers).toEqual([
      "IDLE PLAYER_BUFFER_FOR_PLAY PLAYER_BUFFER_SIZE_IN_SECOND 4",
      "IDLE PLAYER_BUFFER_FOR_RESUME PLAYER_BUFFER_SIZE_IN_SECOND 4",
    ]);
  });

  it("is left alone when it is to be AVPlay's own, and its stalls say nothing", () => {
    seconds = null;
    shown();
    fake.player.listener!.onbufferingstart!();
    expect(fake.player.buffers).toEqual([]);
    expect(stalled).toEqual([]);
  });

  it("plays on a set that refuses it", () => {
    fake.player.refusesBuffer = true;
    shown();
    expect(engine.status()).toBe("ready");
    fake.player.listener!.onbufferingstart!();
    expect(stalled).toEqual([]);
  });

  it("hears of a stall once, and not of the start's wait, a seek's or a pause's", () => {
    engine.prepare(source(0), true);
    fake.player.listener!.onbufferingstart!();
    fake.player.prepared!();
    fake.player.listener!.onbufferingcomplete!();
    fake.player.time = 500;
    fake.player.listener!.oncurrentplaytime!(500);
    engine.seekTo(60_000);
    fake.player.listener!.onbufferingstart!();
    fake.player.listener!.onbufferingcomplete!();
    fake.endSeek();
    engine.pause();
    fake.player.listener!.onbufferingstart!();
    fake.player.listener!.onbufferingcomplete!();
    expect(stalled).toEqual([]);
    engine.play();
    vi.advanceTimersByTime(SEEK_SETTLE_MS + 1);
    fake.player.listener!.onbufferingstart!();
    fake.player.listener!.onbufferingstart!();
    expect(stalled).toEqual(["http://nas/f.mkv"]);
  });

  it("takes a wait right after a seek as the seek's, made or refused, and one later as a stall", () => {
    shown();
    for (const how of ["ok", "error"] as const) {
      fake.player.seek = how;
      engine.seekTo(1_200_000);
      fake.endSeek();
      fake.player.time = 1_200_000;
      vi.advanceTimersByTime(300);
      fake.player.listener!.onbufferingstart!();
      fake.player.listener!.onbufferingcomplete!();
      expect(stalled).toEqual([]);
    }
    vi.advanceTimersByTime(SEEK_SETTLE_MS);
    fake.player.listener!.onbufferingstart!();
    expect(stalled).toEqual(["http://nas/f.mkv"]);
  });
});

describe("the setting for AVPlay's buffer", () => {
  let on: boolean;
  /** The player opened as the app opens it, a file playing until it stalls once, then closed. */
  const stallOnce = () => {
    const made = tizenPlatform().createEngine;
    return () => {
      const player = made(document.createElement("div"), { player: () => "avplay", automaticBuffer: () => on });
      player.setListener({ status: () => undefined, firstFrame: () => undefined, error: () => undefined, tracks: () => undefined });
      fake.player.buffers = [];
      player.prepare(source(0), true);
      fake.player.prepared!();
      fake.player.time = 500;
      fake.player.listener!.oncurrentplaytime!(500);
      fake.player.listener!.onbufferingstart!();
      player.release();
      return fake.player.buffers.length;
    };
  };
  beforeEach(() => {
    localStorage.clear();
  });

  it("leaves AVPlay as it was while it is off", () => {
    on = false;
    const play = stallOnce();
    expect([play(), play(), play()]).toEqual([0, 0, 0]);
    expect(localStorage.length).toBe(0);
  });

  it("counts two stalls together though the player was closed between them", () => {
    on = true;
    const play = stallOnce();
    expect([play(), play(), play()]).toEqual([2, 2, 0]);
  });
});
