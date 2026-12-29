import { expect, it } from "vitest";
import type { MediaStream } from "../../src/api/types";
import { listedAudio } from "../../src/player/plan";
// Shared with the native Samsung app's tests, which must answer the same.
import fixture from "../fixtures/audio-tracks.json";

function audio(codec: string, i: number, language = "eng"): MediaStream {
  return { index: i + 1, kind: "audio", codec, language, title: null, default: i === 0, forced: false };
}

it("finds a track where the TV's player lists it, without those it leaves out", () => {
  for (const { in: q, out } of fixture.places) {
    const streams = q.codecs.map((codec, i) => audio(codec, i, q.languages?.[i]));
    expect([q, listedAudio(streams, streams[q.chosen]!, q.listed)?.ordinal ?? null]).toEqual([q, out]);
  }
});

it("is sure of the place only where what it leaves out explains how many it lists", () => {
  const streams = ["ac3", "opus", "aac"].map((codec, i) => audio(codec, i));
  expect(listedAudio(streams, streams[2]!, 3)).toEqual({ ordinal: 2, sure: true });
  expect(listedAudio(streams, streams[2]!, 2)).toEqual({ ordinal: 2, sure: false });
  expect(listedAudio(streams, streams[2]!, 0)).toEqual({ ordinal: 2, sure: false });
});
