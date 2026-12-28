import { beforeEach, describe, expect, it } from "vitest";
import type { KeyValue } from "pley-tv/auth/tokens";
import type { EngineSource } from "pley-tv/player/engine";
import { automaticBuffer, BUFFER_KEY, OWN_BUFFER_MS, SHORT_BUFFER_S, STALLS_WITHIN_MS } from "../src/buffer";

const WIFI = 1;
const ETHERNET = 3;

let kept: Map<string, string>;
let store: KeyValue;
let on: boolean;
let connection: number | null;
let now: number;

const make = () => automaticBuffer(store, () => on, () => connection, () => now);

function source(url = "http://nas:7539/a.mkv", more: Partial<EngineSource> = {}): EngineSource {
  return { url, hls: false, mime: null, startMs: 0, durationHintMs: null, video: null, audioCodec: null, ...more };
}

beforeEach(() => {
  kept = new Map();
  store = { get: (k) => kept.get(k) ?? null, set: (k, v) => void kept.set(k, v), remove: (k) => void kept.delete(k) };
  on = true;
  connection = ETHERNET;
  now = 1_000_000;
});

describe("AVPlay's automatic buffer", () => {
  it("is AVPlay's own while the setting is off", () => {
    on = false;
    expect(make().seconds(source())).toBeNull();
    expect(make().seconds(source("http://nas:7539/live.m3u8", { hls: true, live: true }))).toBeNull();
  });

  it("is short until two stalls close together, then AVPlay's own for a day", () => {
    const buffer = make();
    expect(buffer.seconds(source())).toBe(SHORT_BUFFER_S);
    buffer.stalled(source());
    expect(buffer.seconds(source())).toBe(SHORT_BUFFER_S);
    now += STALLS_WITHIN_MS - 1;
    buffer.stalled(source("http://nas:7539/another.mkv"));
    expect(buffer.seconds(source())).toBeNull();
    // Kept on the TV, for the next time the player opens.
    expect(make().seconds(source())).toBeNull();
    now += OWN_BUFFER_MS;
    expect(make().seconds(source())).toBe(SHORT_BUFFER_S);
  });

  it("forgives stalls far apart", () => {
    const buffer = make();
    for (let i = 0; i < 4; i++) {
      buffer.stalled(source());
      now += STALLS_WITHIN_MS;
    }
    expect(buffer.seconds(source())).toBe(SHORT_BUFFER_S);
  });

  it("learns each server, connection and way of playing apart", () => {
    const buffer = make();
    connection = WIFI;
    buffer.stalled(source());
    buffer.stalled(source());
    expect(buffer.seconds(source())).toBeNull();
    expect(buffer.seconds(source("https://pley.example.com/a.mkv"))).toBe(SHORT_BUFFER_S);
    expect(buffer.seconds(source("http://nas:7539/a.m3u8", { hls: true }))).toBe(SHORT_BUFFER_S);
    connection = ETHERNET;
    expect(buffer.seconds(source())).toBe(SHORT_BUFFER_S);
  });

  it("stays short for a live channel, whose stalls teach nothing", () => {
    const buffer = make();
    const channel = source("http://nas:7539/live.m3u8", { hls: true, live: true });
    buffer.stalled(channel);
    buffer.stalled(channel);
    expect(buffer.seconds(channel)).toBe(SHORT_BUFFER_S);
    expect(buffer.seconds(source("http://nas:7539/a.m3u8", { hls: true }))).toBe(SHORT_BUFFER_S);
  });

  it("starts afresh when turned off and on again", () => {
    const buffer = make();
    buffer.stalled(source());
    buffer.stalled(source());
    on = false;
    buffer.seconds(source());
    on = true;
    expect(buffer.seconds(source())).toBe(SHORT_BUFFER_S);
  });

  it("reads what isn't its own, or a TV that names no connection, as nothing learned", () => {
    for (const text of ["", "null", "[]", '"x"', '{"a":"b"}', "{"]) {
      kept.set(BUFFER_KEY, text);
      expect(make().seconds(source())).toBe(SHORT_BUFFER_S);
    }
    connection = null;
    const buffer = make();
    buffer.stalled(source());
    buffer.stalled(source());
    expect(buffer.seconds(source())).toBeNull();
  });
});
