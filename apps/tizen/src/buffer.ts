import type { KeyValue } from "pley-tv/auth/tokens";
import type { EngineSource } from "pley-tv/player/engine";

/**
 * How much AVPlay buffers before it plays, and before it plays on after a
 * seek or a stall. Left alone, it waits for up to 10 s of video. With
 * Settings › Playback › Automatic buffer it waits for the least Samsung
 * allows (`SHORT_BUFFER_S`), and for its own amount again where that proved
 * too little: AVPlay takes a new amount only as a source opens, so it is the
 * next one that waits longer (docs/TV_PLATFORMS.md).
 */
export interface AvplayBuffer {
  /** Seconds AVPlay is to buffer for `source`, about to open; `null`: its own amount. */
  seconds(source: EngineSource): number | null;
  /** `source`, opened on the seconds given, ran out of video while it played. */
  stalled(source: EngineSource): void;
}

/** The least AVPlay's `setBufferingParam` takes, as Samsung documents it. */
export const SHORT_BUFFER_S = 4;
/** This many stalls within `STALLS_WITHIN_MS` and the short buffer is too little: one can be a disk waking up. */
export const STALLS_TRUSTED = 2;
export const STALLS_WITHIN_MS = 5 * 60_000;
/** AVPlay's own amount is kept to this long, as the server keeps what a slow network carries (docs/QUALITY.md, "Memory"). */
export const OWN_BUFFER_MS = 24 * 3600_000;
/** Where the TV keeps the connections the short buffer was too little on, and since when. */
export const BUFFER_KEY = "pley.ownBuffer";

/**
 * What a stall is counted by: the server's address, how the TV is connected
 * (Wi-Fi or Ethernet), and whether it is a stream, which can wait for the
 * server to convert it rather than for the network.
 */
function connectionOf(source: EngineSource, connection: () => number | null): string {
  const server = /^[a-z]+:\/\/[^/?#]+/i.exec(source.url)?.[0] ?? "";
  return `${server} ${connection() ?? "?"} ${source.hls ? "stream" : "file"}`;
}

/** `enabled` is the setting, read as each source opens; turned off, what was learned is forgotten. */
export function automaticBuffer(
  store: KeyValue,
  enabled: () => boolean,
  connection: () => number | null,
  now: () => number = () => Date.now(),
): AvplayBuffer {
  const stalls: Record<string, number[]> = {};
  /** The connections remembered, those too old left out. */
  const read = (): Record<string, number> => {
    const out: Record<string, number> = {};
    try {
      const kept = JSON.parse(store.get(BUFFER_KEY) ?? "{}") as Record<string, unknown> | null;
      for (const k of Object.keys(kept ?? {})) {
        const at = kept![k];
        if (typeof at === "number" && now() - at < OWN_BUFFER_MS) out[k] = at;
      }
    } catch {
      // Not ours, or storage blocked: nothing learned.
    }
    return out;
  };
  return {
    seconds(source) {
      if (!enabled()) {
        for (const k of Object.keys(stalls)) delete stalls[k];
        store.remove(BUFFER_KEY);
        return null;
      }
      // A channel comes as it airs: a longer wait is only a later picture.
      if (source.live) return SHORT_BUFFER_S;
      return connectionOf(source, connection) in read() ? null : SHORT_BUFFER_S;
    },
    stalled(source) {
      // A channel's stalls are as often its provider's as the network's.
      if (source.live) return;
      const key = connectionOf(source, connection);
      const recent = (stalls[key] ?? []).filter((t) => now() - t < STALLS_WITHIN_MS).concat(now());
      stalls[key] = recent;
      if (recent.length < STALLS_TRUSTED) return;
      delete stalls[key];
      store.set(BUFFER_KEY, JSON.stringify({ ...read(), [key]: now() }));
    },
  };
}
