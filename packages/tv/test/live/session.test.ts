import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, SessionStoppedError } from "../../src/api/client";
import type { Control, LiveChannel, LiveWatching, ServerEvent, SessionPlan } from "../../src/api/types";
import { busyConnections, holders, LiveController, troubleOf, type LiveServer } from "../../src/live/session";
import type { EngineListener, EngineSource, PlayerEngine } from "../../src/player/engine";

function channel(id: number): LiveChannel {
  return { id, source_id: 1, name: `Ch ${id}`, number: String(100 + id), group: "", logo: null, favorite: false, has_guide: false, now: null, next: null };
}

/** The TV's player, as the controller drives it: what it was asked, and a way to answer as the player would. */
class FakeEngine implements PlayerEngine {
  readonly name = "fake";
  listener: EngineListener | null = null;
  sources: EngineSource[] = [];
  calls: string[] = [];
  position = 0;
  width = 1280;
  /** What the player says of a picture: it has one, has sound alone (false), or can't say (null). */
  video: boolean | null = true;
  setListener(l: EngineListener) {
    this.listener = l;
  }
  prepare(source: EngineSource) {
    this.sources.push(source);
    this.calls.push("prepare");
  }
  play() {
    this.calls.push("play");
  }
  pause() {
    this.calls.push("pause");
  }
  seekTo(ms: number) {
    this.calls.push(`seek ${ms}`);
    this.position = ms;
  }
  stop() {
    this.calls.push("stop");
  }
  release() {
    this.calls.push("release");
  }
  positionMs() {
    return this.position;
  }
  durationMs() {
    return 0;
  }
  bufferedMs() {
    return this.position;
  }
  status() {
    return "ready" as const;
  }
  playing() {
    return true;
  }
  audioTracks() {
    return [];
  }
  selectAudio() {
    return false;
  }
  frameCounts() {
    return null;
  }
  stats() {
    return this.width ? { width: this.width, height: 720 } : {};
  }
  hasVideo() {
    return this.video;
  }
}

/** The server: each watch answered by `answer` (a session and a keyed address unless it says otherwise). */
function fakeServer(answer?: (id: number, n: number) => Promise<LiveWatching>) {
  const asked: string[] = [];
  /** Why the server says a session ended, by session ("" when it gave no words). */
  const ended: Record<string, string> = {};
  /** Sessions whose playlist answers `410`. */
  const gone = new Set<string>();
  /** The remote's commands each watch said the player obeys. */
  const declared: (Control[] | undefined)[] = [];
  /** What the server makes of a session's channel, by session: not known (null) unless a test says. */
  const plans: Record<string, SessionPlan> = {};
  let n = 0;
  const server: LiveServer = {
    watchChannel: (id, client, _cancel, takeOver, controls) => {
      asked.push(`watch ${id} ${client}${takeOver !== undefined ? ` taking ${takeOver}` : ""}`);
      declared.push(controls);
      n++;
      return answer ? answer(id, n) : Promise.resolve({ session_id: `s${n}`, url: `/api/live/media/pley_mk_${n}/index.m3u8`, kind: "hls", channel: channel(id) });
    },
    leaveChannel: (session) => {
      asked.push(`leave ${session}`);
      return Promise.resolve();
    },
    media: (method, url) => {
      asked.push(`${method} ${url.replace("http://tv.test", "")}`);
      const session = /pley_mk_(\d+)/.exec(url)?.[1];
      // A keyed address only says the session has gone, not why.
      if (session && gone.has(`s${session}`)) return Promise.reject(new ApiError(410, "gone", "the server refused (HTTP 410)"));
      return Promise.resolve("#EXTM3U");
    },
    whyLiveEnded: (session) => Promise.resolve(ended[session] ?? null),
    livePlan: (session) => {
      asked.push(`plan ${session}`);
      return Promise.resolve(plans[session] ?? null);
    },
    url: (path) => `http://tv.test${path}`,
  };
  return { server, asked, ended, gone, declared, plans };
}

/** The server's event stream: who listens, and the server's sending. */
function fakeEvents() {
  const listeners: ((e: ServerEvent) => void)[] = [];
  const events = (l: (e: ServerEvent) => void) => {
    listeners.push(l);
    return () => {
      listeners.splice(listeners.indexOf(l), 1);
    };
  };
  const send = (e: ServerEvent) => listeners.slice().forEach((l) => l(e));
  return { events, send, listeners };
}

function setup(answer?: (id: number, n: number) => Promise<LiveWatching>, step?: (by: 1 | -1) => void) {
  const engine = new FakeEngine();
  const { server, asked, ended, gone, declared, plans } = fakeServer(answer);
  const { events, send, listeners } = fakeEvents();
  const c = new LiveController(channel(1), { server, engine: () => engine, clientId: "tizen-tv", events, step });
  return { c, engine, asked, ended, gone, declared, plans, send, listeners };
}

/** What the server sends each viewer of channel `id` that another's watch ended. */
function takenOver(id: number, session: string, message: string | null): ServerEvent {
  return { type: "live_taken_over", session_id: session, channel_id: id, message };
}

const watches = (asked: string[]) => asked.filter((a) => a.indexOf("watch") === 0);
const plansAsked = (asked: string[]) => asked.filter((a) => a.indexOf("plan") === 0);

/** A channel's plan as the server says it: H.264 and AAC copied, unless `over` says otherwise. */
function plan(over: Partial<SessionPlan> = {}): SessionPlan {
  return {
    video_codec: "h264",
    width: 1920,
    height: 1080,
    frame_rate: 25,
    interlaced: false,
    bit_depth: 8,
    audio_codec: "aac",
    audio_channels: 2,
    video: "copy",
    audio: "copy",
    out_height: null,
    video_kbps: null,
    kbps: 0,
    ...over,
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("a live channel on the TV's player", () => {
  it("watches with this TV's id, waits for the playlist, then plays its keyed address from the live edge", async () => {
    const { c, engine, asked } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(asked).toEqual(["watch 1 tizen-tv", "GET /api/live/media/pley_mk_1/index.m3u8"]);
    expect(engine.sources[0]).toMatchObject({ url: "http://tv.test/api/live/media/pley_mk_1/index.m3u8", hls: true, live: true, startMs: 0 });
    expect(c.state.value.phase).toBe("tuning");
    engine.listener!.firstFrame();
    expect(c.state.value).toMatchObject({ phase: "playing", shown: true, audioOnly: false });
  });

  it("changing channels lets the last one go first, and holds one session", async () => {
    const { c, engine, asked } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    c.tune(channel(2));
    await vi.advanceTimersByTimeAsync(0);
    // Its plan was asked as the first channel showed, for the badge.
    expect(asked.slice(2)).toEqual(["plan s1", "leave s1", "watch 2 tizen-tv", "GET /api/live/media/pley_mk_2/index.m3u8"]);
    expect(engine.calls).toContain("stop");
    expect(c.state.value).toMatchObject({ phase: "tuning", shown: false, tunes: 2 });
    expect(c.state.value.channel.id).toBe(2);
  });

  it("counts the time to its first frame and its stalls, as a film's details do, anew for another channel", async () => {
    const { c, engine } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(1200);
    expect(c.state.value.firstFrameMs).toBeNull();
    engine.listener!.firstFrame();
    expect(c.state.value.firstFrameMs).toBe(1200);
    // A stall once it played; the buffering said again while it waits is the same one.
    engine.listener!.status("buffering");
    engine.listener!.status("buffering");
    engine.listener!.status("ready");
    engine.listener!.status("buffering");
    engine.listener!.status("ready");
    // A second picture (after a recovery, say) keeps the first's time.
    engine.listener!.firstFrame();
    expect(c.state.value).toMatchObject({ stalls: 2, firstFrameMs: 1200 });
    c.tune(channel(2));
    await vi.advanceTimersByTimeAsync(300);
    expect(c.state.value).toMatchObject({ stalls: 0, firstFrameMs: null });
    engine.listener!.firstFrame();
    expect(c.state.value.firstFrameMs).toBe(300);
  });

  it("says the server's own words when every connection is in use, and tries again when asked", async () => {
    let busy = true;
    const { c, asked } = setup((id, n) =>
      busy
        ? Promise.reject(new ApiError(409, "conflict", "The one connection of Provider is in use, watching News."))
        : Promise.resolve({ session_id: `s${n}`, url: "/api/live/media/pley_mk_x/index.m3u8", kind: "hls", channel: channel(id) }),
    );
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.phase).toBe("error");
    expect(c.state.value.trouble).toMatchObject({ kind: "busy", title: "All connections are in use", message: "The one connection of Provider is in use, watching News.", canRetry: true });
    busy = false;
    c.retry();
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.phase).toBe("tuning");
    expect(asked.filter((a) => a.indexOf("watch") === 0)).toHaveLength(2);
  });

  it("lists what holds each connection, and takes one over where it may", async () => {
    const connections = [
      { channel_id: 7, channel_name: "Sport", watchers: [], people: 1, yours: true, recording: false, can_take_over: true },
      { channel_id: 8, channel_name: "Films", watchers: ["ana", "bo"], people: 2, yours: false, recording: false, can_take_over: false },
    ];
    const { c, asked } = setup((id, n) =>
      n === 1
        ? Promise.reject(new ApiError(409, "conflict", "Provider allows 2 connections at once.", { code: "conflict", message: "", connections }))
        : Promise.resolve({ session_id: `s${n}`, url: "/api/live/media/pley_mk_x/index.m3u8", kind: "hls", channel: channel(id) }),
    );
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble?.connections).toEqual(connections);
    expect(c.state.value.trouble?.connections?.map(holders)).toEqual(["You, on another device", "ana, bo"]);
    c.takeOver(7);
    await vi.advanceTimersByTimeAsync(0);
    expect(asked.filter((a) => a.indexOf("watch") === 0)).toEqual(["watch 1 tizen-tv", "watch 1 tizen-tv taking 7"]);
    expect(c.state.value.phase).toBe("tuning");
  });

  it("says a recording holds a connection, with who watches it too, and never offers to take it over", () => {
    const base = { channel_id: 7, channel_name: "Sport", watchers: [] as string[], people: 0, yours: false, can_take_over: false };
    const sent: unknown[] = [
      { ...base, recording: true },
      { ...base, recording: true, people: 1, yours: true, can_take_over: true },
      { ...base, recording: true, people: 2, watchers: ["ana", "bo"] },
      { ...base, recording: true, people: 1 },
      { ...base, recording: true, people: 3 },
      // A server before recordings, or one that says something else: someone watches.
      { ...base, people: 1, yours: true, can_take_over: true },
      { ...base, recording: null, people: 1 },
    ];
    const read = busyConnections(new ApiError(409, "conflict", "All in use.", { connections: sent }));
    expect(read.map(holders)).toEqual([
      "Recording",
      "Recording · You, on another device",
      "Recording · ana, bo",
      "Recording · Someone else",
      "Recording · 3 people",
      "You, on another device",
      "Someone else",
    ]);
    expect(read.map((c) => c.recording)).toEqual([true, true, true, true, true, false, false]);
    expect(read.map((c) => c.can_take_over)).toEqual([false, false, false, false, false, true, false]);
  });

  it("asks a server without keyed addresses to be updated, rather than failing in the player", async () => {
    const { c, engine } = setup((id) => Promise.resolve({ session_id: "old", url: "/api/live/sessions/old/index.m3u8", kind: "hls", channel: channel(id) }));
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble?.kind).toBe("older");
    expect(engine.sources).toHaveLength(0);
  });

  it("watches anew when the player fails, twice, then says so", async () => {
    const { c, engine, asked } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    engine.listener!.error({ kind: "network", detail: "gone" });
    await vi.advanceTimersByTimeAsync(1_000);
    engine.listener!.error({ kind: "network", detail: "gone" });
    await vi.advanceTimersByTimeAsync(3_000);
    expect(asked.filter((a) => a.indexOf("watch") === 0)).toHaveLength(3);
    engine.listener!.error({ kind: "network", detail: "gone" });
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.phase).toBe("error");
    expect(c.state.value.trouble).toMatchObject({ title: "Ch 1 stopped", canRetry: true });
    // A session that ends with an error is let go.
    expect(asked[asked.length - 1]).toBe("leave s3");
  });

  it("says when the server stopped it", async () => {
    const { c, engine } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.error({ kind: "stopped", message: "Stopped by the administrator." });
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", title: "Live TV stopped", message: "Stopped by the administrator." });
  });

  it("says who took the connection over, as the server tells it, rather than watching again", async () => {
    const { c, engine, asked, ended } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    ended.s1 = "Sam is watching Films now, on the connection this channel used.";
    engine.listener!.error({ kind: "network", detail: "the playlist went" });
    await vi.advanceTimersByTimeAsync(5_000);
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", title: "Live TV stopped", message: "Sam is watching Films now, on the connection this channel used." });
    expect(watches(asked)).toHaveLength(1);
    // Its session is gone already: nothing to leave.
    expect(asked).not.toContain("leave s1");
  });

  it("says the channel isn't being watched any more when the server ended it without words", async () => {
    const { c, engine, ended } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    ended.s1 = "";
    engine.listener!.error({ kind: "network", detail: "the playlist went" });
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", title: "Live TV stopped", message: "This channel isn't being watched any more.", canRetry: true });
    // A `410` the playlist answered with no words says the same.
    expect(troubleOf(new SessionStoppedError(null), "Ch 1").message).toBe("This channel isn't being watched any more.");
    expect(troubleOf(new SessionStoppedError("Watching moved to Films on another device."), "Ch 1").message).toBe("Watching moved to Films on another device.");
  });

  it("asks why when the playlist has gone before it plays: the keyed address doesn't say", async () => {
    const { c, engine, asked, ended, gone } = setup();
    gone.add("s1");
    ended.s1 = "Someone else needed this channel's connection to watch another channel.";
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", message: "Someone else needed this channel's connection to watch another channel." });
    expect(engine.sources).toHaveLength(0);
    expect(asked).not.toContain("leave s1");
  });
});

describe("a live channel taken over by another viewer", () => {
  it("stops at once on the server's event, says its words, and doesn't watch again by itself", async () => {
    const { c, engine, asked, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(takenOver(1, "s1", "Sam is watching Two now, on the connection this channel used."));
    expect(c.state.value.phase).toBe("error");
    expect(c.state.value.trouble).toEqual({ kind: "stopped", title: "Live TV stopped", message: "Sam is watching Two now, on the connection this channel used.", canRetry: true });
    expect(engine.calls[engine.calls.length - 1]).toBe("stop");
    // The stream breaking off after changes nothing: no retry, no other words.
    engine.listener!.error({ kind: "network", detail: "the stream ended" });
    engine.listener!.status("ended");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(watches(asked)).toHaveLength(1);
    expect(c.state.value.trouble?.message).toBe("Sam is watching Two now, on the connection this channel used.");
    // Its session is gone on the server: nothing to leave.
    expect(asked).not.toContain("leave s1");
  });

  it("matches the channel, not the session: a stream's reader doesn't know its own", async () => {
    const { c, engine, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(takenOver(1, "a session of another device", "Watching moved to Two on another device."));
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", message: "Watching moved to Two on another device." });
  });

  it("leaves another channel's take-over alone", async () => {
    const { c, engine, asked, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    const before = asked.length;
    send(takenOver(2, "s9", "Sam is watching Two now, on the connection this channel used."));
    expect(c.state.value.phase).toBe("playing");
    expect(c.state.value.trouble).toBeNull();
    expect(asked).toHaveLength(before);
  });

  it("shows one alert however many of the channel's viewers the server ended", async () => {
    const { c, engine, asked, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(takenOver(1, "s1", "Sam is watching Two now, on the connection this channel used."));
    const shown = c.state.value;
    send(takenOver(1, "a stream's reader", "Sam is watching Two now, on the connection this channel used."));
    expect(c.state.value).toBe(shown);
    expect(engine.calls.filter((call) => call === "stop")).toHaveLength(1);
    expect(watches(asked)).toHaveLength(1);
  });

  it("takes the event's words over a 410 that came first without any", async () => {
    const { c, engine, ended, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    ended.s1 = "";
    engine.listener!.error({ kind: "network", detail: "the playlist went" });
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble?.message).toBe("This channel isn't being watched any more.");
    send(takenOver(1, "s1", "Watching moved to Two on another device."));
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", message: "Watching moved to Two on another device." });
  });

  it("keeps the words of a stop that came first when a take-over's event comes after", async () => {
    const { c, engine, ended, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    ended.s1 = "The channel was stopped.";
    engine.listener!.error({ kind: "network", detail: "the playlist went" });
    await vi.advanceTimersByTimeAsync(0);
    const shown = c.state.value;
    expect(shown.trouble).toMatchObject({ kind: "stopped", message: "The channel was stopped." });
    // Later, the same account's phone watches the channel and is taken over.
    send(takenOver(1, "s7", "Watching moved to Two on another device."));
    expect(c.state.value).toBe(shown);
  });

  it("keeps its card when the TV hides the app and shows it again, watching nothing until Watch again", async () => {
    const { c, engine, asked, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(takenOver(1, "s1", "Watching moved to Two on another device."));
    const shown = c.state.value;
    c.suspend();
    c.resume();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(c.state.value).toBe(shown);
    expect(watches(asked)).toHaveLength(1);
    c.retry();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(asked)).toHaveLength(2);
  });

  it("isn't watched again when the event comes in the second before a failure's retry", async () => {
    const { c, engine, asked, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    // The stream broke off first; the server didn't say yet that watching ended.
    engine.listener!.error({ kind: "network", detail: "the stream ended" });
    await vi.advanceTimersByTimeAsync(500);
    expect(watches(asked)).toHaveLength(1);
    send(takenOver(1, "s1", "Someone else needed this channel's connection to watch another channel."));
    await vi.advanceTimersByTimeAsync(10_000);
    expect(watches(asked)).toHaveLength(1);
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", message: "Someone else needed this channel's connection to watch another channel." });
  });

  it("stops a channel still tuning, whose watch the take-over ended", async () => {
    let answer: ((w: LiveWatching) => void) | null = null;
    const { c, engine, asked, send } = setup(() => new Promise((resolve) => (answer = resolve)));
    c.tune(channel(1));
    send(takenOver(1, "s1", "Watching moved to Two on another device."));
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped" });
    answer!({ session_id: "late", url: "/api/live/media/pley_mk_late/index.m3u8", kind: "hls", channel: channel(1) });
    await vi.advanceTimersByTimeAsync(0);
    // The watch that answers after is let go, never played.
    expect(engine.sources).toHaveLength(0);
    expect(asked).toEqual(["watch 1 tizen-tv", "leave late"]);
  });

  it("watches again only when asked, as any watch: never taking a connection over by itself", async () => {
    const connections = [{ channel_id: 2, channel_name: "Two", watchers: ["sam"], people: 1, yours: false, can_take_over: false }];
    const { c, engine, asked, send } = setup((id, n) =>
      n === 1
        ? Promise.resolve({ session_id: "s1", url: "/api/live/media/pley_mk_1/index.m3u8", kind: "hls", channel: channel(id) })
        : Promise.reject(new ApiError(409, "conflict", "Provider allows one connection at once, and it is in use: watching Two.", { code: "conflict", message: "", connections })),
    );
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(takenOver(1, "s1", "Sam is watching Two now, on the connection this channel used."));
    c.retry();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(asked)).toEqual(["watch 1 tizen-tv", "watch 1 tizen-tv"]);
    expect(c.state.value.trouble).toMatchObject({ kind: "busy", connections });
  });

  it("stops listening when the player closes", async () => {
    const { c, listeners } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(listeners).toHaveLength(1);
    c.close();
    expect(listeners).toHaveLength(0);
  });

});

describe("a live channel that stalls or fails", () => {
  it("asks the server why a stall lasts, the TV's player saying nothing of a playlist gone", async () => {
    const { c, engine, asked, ended } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    engine.listener!.status("buffering");
    await vi.advanceTimersByTimeAsync(5_000);
    // Still watching on the server: it waits on.
    expect(c.state.value.phase).toBe("buffering");
    engine.listener!.status("ready");
    engine.listener!.status("buffering");
    ended.s1 = "Watching moved to Films on another device.";
    await vi.advanceTimersByTimeAsync(5_000);
    expect(c.state.value.trouble).toMatchObject({ kind: "stopped", message: "Watching moved to Films on another device." });
    expect(asked.filter((a) => a.indexOf("watch") === 0)).toHaveLength(1);
  });

  it("watches anew after a stall of 20 s", async () => {
    const { c, engine, asked } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    engine.listener!.status("buffering");
    await vi.advanceTimersByTimeAsync(21_000);
    expect(asked.filter((a) => a.indexOf("watch") === 0)).toHaveLength(2);
  });

  it("gives up on a channel whose picture never comes", async () => {
    const { c } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(30_000);
    // The first try failing is tried again, as any failure.
    expect(c.state.value.phase).toBe("tuning");
  });

  it("knows a channel with sound and no picture", async () => {
    const { c, engine } = setup();
    engine.width = 0;
    engine.video = false;
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(true);
  });

  it("keeps the picture of a channel whose player gives no size, or can't say what it plays", async () => {
    const { c, engine } = setup();
    // A 1080p channel whose player lists its video without a size.
    engine.width = 0;
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(false);
    // Nor when it lists nothing at all.
    engine.video = null;
    c.tune(channel(2));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(false);
  });

  it("keeps the picture of a channel the server says has video, whatever the player says", async () => {
    const { c, engine, plans } = setup();
    engine.width = 0;
    engine.video = false;
    plans.s1 = plan();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(false);
  });

  it("takes the radio card down when the server, answering late, names the channel's video", async () => {
    const { c, engine, plans } = setup();
    engine.width = 0;
    engine.video = false;
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(true);
    // The details ask again, and the server knows the channel by now.
    plans.s1 = plan();
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.audioOnly).toBe(false);
  });

  it("knows a radio channel from the server's plan when the player can't say what it plays", async () => {
    const { c, engine, plans } = setup();
    engine.width = 0;
    engine.video = null;
    plans.s1 = plan({ video_codec: null, width: null, height: null, frame_rate: null, video: "none" });
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(true);
  });

  it("asks the player when the server's plan doesn't say what it makes of the video", async () => {
    const { c, engine, plans } = setup();
    engine.width = 0;
    engine.video = false;
    // An older server's plan, without `video`.
    const { video: _, ...older } = plan({ video_codec: null });
    plans.s1 = older as SessionPlan;
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(true);
    engine.video = null;
    c.tune(channel(2));
    plans.s2 = older as SessionPlan;
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(1_500);
    expect(c.state.value.audioOnly).toBe(false);
  });

  it("plays from the live edge and nothing else: no pause, no seek, nothing asked of the server while it plays", async () => {
    const { c, engine, asked } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    expect(c.state.value.phase).toBe("playing");
    expect(engine.sources[0]?.startMs).toBe(0);
    const before = asked.length;
    await vi.advanceTimersByTimeAsync(120_000);
    expect(asked).toHaveLength(before);
    expect(engine.calls.filter((call) => call === "pause" || call.startsWith("seek"))).toEqual([]);
  });

  it("lets go of the session when the TV hides the app, and watches again when it shows", async () => {
    const { c, asked } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    c.suspend();
    expect(asked[asked.length - 1]).toBe("leave s1");
    c.resume();
    await vi.advanceTimersByTimeAsync(0);
    expect(asked.slice(-2)).toEqual(["watch 1 tizen-tv", "GET /api/live/media/pley_mk_2/index.m3u8"]);
  });

  it("tells the server at once when the player closes, and drops a watch that answers after", async () => {
    let answer: ((w: LiveWatching) => void) | null = null;
    const { c, engine, asked } = setup(() => new Promise((resolve) => (answer = resolve)));
    c.tune(channel(1));
    c.close();
    answer!({ session_id: "late", url: "/api/live/media/pley_mk_late/index.m3u8", kind: "hls", channel: channel(1) });
    await vi.advanceTimersByTimeAsync(0);
    expect(asked).toEqual(["watch 1 tizen-tv", "leave late"]);
    expect(engine.sources).toHaveLength(0);
  });
});

describe("a live channel's details", () => {
  it("ask the plan once as the channel shows, for the badge, and no more until they open", async () => {
    const { c, engine, asked, plans } = setup();
    plans.s1 = plan();
    c.tune(channel(1));
    // Nothing while it tunes.
    await vi.advanceTimersByTimeAsync(1_000);
    expect(plansAsked(asked)).toEqual([]);
    expect(c.state.value.plan).toBeNull();
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(plansAsked(asked)).toEqual(["plan s1"]);
    expect(c.state.value.plan?.video).toBe("copy");
  });

  it("ask once: a channel the server doesn't know by then has no plan until they open", async () => {
    const { c, engine, asked, plans } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(plansAsked(asked)).toEqual(["plan s1"]);
    expect(c.state.value.plan).toBeNull();
    plans.s1 = plan();
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.plan?.video).toBe("copy");
  });

  it("ask the next channel's plan as it shows, the one before forgotten as it tunes", async () => {
    const { c, engine, asked, plans } = setup();
    plans.s1 = plan();
    plans.s2 = plan({ video: "libx264" });
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.plan?.video).toBe("copy");
    c.tune(channel(2));
    expect(c.state.value.plan).toBeNull();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(plansAsked(asked)).toEqual(["plan s1"]);
    engine.listener!.firstFrame();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(plansAsked(asked)).toEqual(["plan s1", "plan s2"]);
    expect(c.state.value.plan?.video).toBe("libx264");
  });

  it("ask the plan as they open, and again 2.5 s after each answer, for the provider's bitrate as it is now", async () => {
    const { c, engine, asked, plans } = setup();
    plans.s1 = plan();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(plansAsked(asked)).toEqual(["plan s1"]);
    expect(c.state.value.plan).toMatchObject({ video: "copy", kbps: 0 });
    plans.s1 = plan({ kbps: 6200 });
    await vi.advanceTimersByTimeAsync(2_400);
    expect(plansAsked(asked)).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(100);
    expect(plansAsked(asked)).toHaveLength(2);
    expect(c.state.value.plan?.kbps).toBe(6200);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(plansAsked(asked)).toHaveLength(4);
  });

  it("stop asking when they close, and keep what the server said, for the badge", async () => {
    const { c, engine, asked, plans } = setup();
    plans.s1 = plan();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(2_500);
    expect(plansAsked(asked)).toHaveLength(2);
    c.setDetailsOpen(false);
    expect(c.state.value.plan?.video).toBe("copy");
    await vi.advanceTimersByTimeAsync(30_000);
    expect(plansAsked(asked)).toHaveLength(2);
    // Open again: asked at once, for the bitrate as it is now.
    plans.s1 = plan({ kbps: 6200 });
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(plansAsked(asked)).toHaveLength(3);
    expect(c.state.value.plan?.kbps).toBe(6200);
  });

  it("keep the answer under way as they close, for the badge, and ask no more", async () => {
    const { c, engine, asked, plans } = setup();
    plans.s1 = plan();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    c.setDetailsOpen(true);
    // Closed before the server's answer is heard.
    c.setDetailsOpen(false);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(c.state.value.plan?.video).toBe("copy");
    expect(plansAsked(asked)).toEqual(["plan s1"]);
  });

  it("say the new channel's once the channel changes, and ask no more of the one before", async () => {
    const { c, engine, asked, plans } = setup();
    plans.s1 = plan();
    plans.s2 = plan({ video_codec: "hevc", video: "h264_nvenc", out_height: 1080, video_kbps: 8000 });
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.plan?.video).toBe("copy");
    c.tune(channel(2));
    // The channel before isn't said under the new one's name while that tunes.
    expect(c.state.value.plan).toBeNull();
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.plan?.video).toBe("h264_nvenc");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(plansAsked(asked).filter((a) => a === "plan s1")).toHaveLength(1);
    expect(plansAsked(asked).filter((a) => a === "plan s2")).toHaveLength(5);
  });

  it("keep what the server said when it then says nothing", async () => {
    const { c, engine, asked, plans } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    // Not known yet: the transcoder is still looking at the channel.
    expect(c.state.value.plan).toBeNull();
    plans.s1 = plan({ kbps: 4000 });
    await vi.advanceTimersByTimeAsync(2_500);
    expect(c.state.value.plan?.kbps).toBe(4000);
    delete plans.s1;
    await vi.advanceTimersByTimeAsync(2_500);
    expect(c.state.value.plan?.kbps).toBe(4000);
    expect(plansAsked(asked)).toHaveLength(3);
  });

  it("ask nothing once watching has ended, or the player has closed", async () => {
    const stoppedHere = setup();
    stoppedHere.plans.s1 = plan();
    stoppedHere.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    stoppedHere.engine.listener!.firstFrame();
    stoppedHere.c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    stoppedHere.send(takenOver(1, "s1", "Watching moved to another device."));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(plansAsked(stoppedHere.asked)).toEqual(["plan s1"]);

    const closed = setup();
    closed.plans.s1 = plan();
    closed.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    closed.engine.listener!.firstFrame();
    closed.c.setDetailsOpen(true);
    await vi.advanceTimersByTimeAsync(0);
    closed.c.close();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(plansAsked(closed.asked)).toEqual(["plan s1"]);
  });
});

describe("a live channel and the user's remote, on another device", () => {
  const command = (session: string, what: Control): ServerEvent => ({ type: "player_command", session_id: session, command: what, position_ms: null, offset_ms: null });
  const stopped = (session: string, message: string | null, byAdmin: boolean): ServerEvent => ({ type: "session_stopped", session_id: session, message, by_admin: byAdmin });

  it("is told the player changes channel, when it has an order to go through, and nothing else", async () => {
    const zaps: number[] = [];
    const ordered = setup(undefined, (by) => zaps.push(by));
    ordered.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(ordered.declared).toEqual([["next", "previous"]]);
    const alone = setup();
    alone.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(alone.declared).toEqual([[]]);
  });

  it("goes up and down the channels for its own session's next and previous, and nothing else", async () => {
    const zaps: number[] = [];
    const { c, engine, send } = setup(undefined, (by) => zaps.push(by));
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(command("s1", "next"));
    send(command("s1", "previous"));
    send(command("s1", "pause"));
    send(command("s9", "next"));
    expect(zaps).toEqual([1, -1]);
    expect(engine.calls).not.toContain("pause");
  });

  it("stops when its session is stopped from another device, saying so with the message", async () => {
    const { c, engine, asked, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(stopped("s1", " Dinner's ready ", false));
    expect(c.state.value.trouble).toEqual({ kind: "stopped", title: "Live TV stopped", message: "Live TV was stopped from another device.\nDinner's ready", canRetry: true });
    expect(engine.calls[engine.calls.length - 1]).toBe("stop");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(watches(asked)).toHaveLength(1);
    // Its session is gone on the server: nothing to leave.
    expect(asked).not.toContain("leave s1");
  });

  it("says when the server's administrator stopped it, and leaves another session's stop alone", async () => {
    const { c, engine, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(stopped("s9", null, true));
    expect(c.state.value.phase).toBe("playing");
    send(stopped("s1", null, true));
    expect(c.state.value.trouble?.message).toBe("Live TV was stopped by the server's administrator.");
  });

  it("says who stopped it when the event comes after a 410 without words", async () => {
    const { c, engine, ended, send } = setup();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    ended.s1 = "";
    engine.listener!.error({ kind: "network", detail: "the playlist went" });
    await vi.advanceTimersByTimeAsync(0);
    expect(c.state.value.trouble?.message).toBe("This channel isn't being watched any more.");
    send(stopped("s1", null, false));
    expect(c.state.value.trouble?.message).toBe("Live TV was stopped from another device.");
  });

  it("obeys nothing once it has stopped", async () => {
    const zaps: number[] = [];
    const { c, engine, send } = setup(undefined, (by) => zaps.push(by));
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(stopped("s1", null, false));
    send(command("s1", "next"));
    expect(zaps).toEqual([]);
  });

  /**
   * A player with the screen's channel step (CH+ and CH−, and the remote's
   * next and previous), whose neighbor, the channel `by` from the one
   * playing, is found only when `found()` is called.
   */
  function stepping() {
    const pending: (() => void)[] = [];
    let c: LiveController | null = null;
    const step = (by: 1 | -1, remote: boolean) => {
      const current = c!.stepStarts(remote);
      const to = c!.state.value.channel.id + by;
      pending.push(() => current() && c!.tune(channel(to)));
    };
    const w = setup(undefined, (by) => step(by, true));
    c = w.c;
    const found = () => pending.splice(0).forEach((f) => f());
    return { ...w, step, found };
  }

  it("leaves a channel picked while the remote's step looked for its neighbor playing", async () => {
    const { c, engine, asked, send, found } = stepping();
    c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    engine.listener!.firstFrame();
    send(command("s1", "next"));
    // Picked from the channel list before the step's answer came.
    c.tune(channel(7));
    await vi.advanceTimersByTimeAsync(0);
    found();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(asked)).toEqual(["watch 1 tizen-tv", "watch 7 tizen-tv"]);
    expect(c.state.value.channel.id).toBe(7);
  });

  it("watches nothing for a step whose neighbor came once the app was hidden, or the session stopped", async () => {
    const hidden = stepping();
    hidden.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    hidden.engine.listener!.firstFrame();
    hidden.send(command("s1", "next"));
    hidden.c.suspend();
    hidden.found();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(hidden.asked)).toEqual(["watch 1 tizen-tv"]);

    const stoppedHere = stepping();
    stoppedHere.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    stoppedHere.engine.listener!.firstFrame();
    stoppedHere.send(command("s1", "next"));
    stoppedHere.send(stopped("s1", null, false));
    stoppedHere.found();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(stoppedHere.asked)).toEqual(["watch 1 tizen-tv"]);
    expect(stoppedHere.c.state.value.trouble?.kind).toBe("stopped");
  });

  it("still changes channel for CH+ on the TV pressed as the session stopped, and for a step once the app shows again", async () => {
    const tv = stepping();
    tv.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    tv.engine.listener!.firstFrame();
    tv.step(1, false);
    tv.send(stopped("s1", null, false));
    tv.found();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(tv.asked)).toEqual(["watch 1 tizen-tv", "watch 2 tizen-tv"]);

    const shown = stepping();
    shown.c.tune(channel(1));
    await vi.advanceTimersByTimeAsync(0);
    shown.engine.listener!.firstFrame();
    shown.c.suspend();
    shown.c.resume();
    await vi.advanceTimersByTimeAsync(0);
    shown.engine.listener!.firstFrame();
    shown.send(command("s2", "next"));
    shown.found();
    await vi.advanceTimersByTimeAsync(0);
    expect(watches(shown.asked)).toEqual(["watch 1 tizen-tv", "watch 1 tizen-tv", "watch 2 tizen-tv"]);
  });
});
