import { describe, expect, it } from "vitest";
import { decodeRecording } from "../../src/api/client";
import type { LiveRecording } from "../../src/api/types";
import {
  liveShown,
  liveViews,
  openingView,
  parseKeptView,
  RECENT_LIMIT,
  recordingLine,
  recordingProgress,
  recordingRows,
  recordingStartMs,
  whenRecorded,
} from "../../src/live/recordings";
import fixture from "../fixtures/recordings.json";

/** Live TV's Recordings, pinned by test/fixtures/recordings.json for both Samsung apps and the LG app. */

const ids = (list: LiveRecording[]) => list.map((r) => r.id);

describe("the Recordings view's rows", () => {
  it("shows Recently recorded as the fixture's limit", () => {
    expect(RECENT_LIMIT).toBe(fixture.recent_limit);
  });

  for (const c of fixture.cases) {
    it(c.name, () => {
      const list = c.recordings.map((r) => decodeRecording(r)!);
      const rows = recordingRows(list);
      expect(ids(rows.recent)).toEqual(c.out.recent);
      expect(
        rows.shows.map((s) => ({ group: s.group, title: s.title, count: s.count, unwatched: s.unwatched, latest: s.latest.id, episodes: ids(s.episodes) })),
      ).toEqual(c.out.shows);
      expect(ids(rows.films)).toEqual(c.out.films);
      expect(rows.empty).toBe(c.out.empty);
      // Where each recording that plays starts; those that don't play aren't in any row.
      const playing = [...rows.recent, ...rows.shows.flatMap((s) => s.episodes), ...rows.films];
      const starts: Record<string, number> = {};
      for (const r of playing) starts[String(r.id)] = recordingStartMs(r);
      expect(starts).toEqual(c.out.start_ms);
    });
  }
});

describe("a show's group", () => {
  it("is a name like any other, one an object has of its own too", () => {
    const base = decodeRecording(fixture.cases[0]!.recordings[0])!;
    const named = ["constructor", "tostring", "__proto__", "hasOwnProperty"].map((group, i) => ({ ...base, id: i + 1, item_id: 1000 + i, start: 100 - i, title: group, group }));
    const rows = recordingRows(named);
    expect(rows.shows.map((s) => [s.group, s.title, s.count, ids(s.episodes)])).toEqual(named.map((r) => [r.group, r.title, 1, [r.id]]));
  });
});

describe("when Live TV shows, and on which view", () => {
  for (const c of fixture.live) {
    it(c.name, () => {
      const summary = { available: c.available, has_recordings: c.has_recordings };
      expect(liveShown(summary)).toBe(c.out.shown);
      expect(liveViews(summary)).toEqual(c.out.views);
      // "kept": the view kept before, Guide or Channels, whichever it is.
      for (const kept of ["guide", "channels"] as const) {
        expect(openingView(summary, kept)).toBe(c.out.opens === "kept" ? kept : c.out.opens);
      }
    });
  }

  it("shows without channels only when the server says there are recordings", () => {
    // What a build before recordings kept has no `has_recordings`: channels decide alone.
    expect(liveShown({ available: true })).toBe(true);
    expect(liveShown({ available: false })).toBe(false);
    expect(liveShown(null)).toBe(false);
    expect(liveViews(null)).toEqual([]);
  });

  it("keeps Guide or Channels as it always has, never Recordings", () => {
    expect(parseKeptView("channels")).toBe("channels");
    expect(parseKeptView("guide")).toBe("guide");
    expect(parseKeptView("recordings")).toBe("guide");
    expect(parseKeptView(null)).toBe("guide");
  });
});

describe("a recording's tile", () => {
  const base = decodeRecording(fixture.cases[0]!.recordings[0])!;
  // Noon on the TV's clock: the same day wherever the tests run.
  const at = new Date(2026, 11, 5, 12, 0).getTime() / 1000;

  it("says an episode's number and subtitle, else the subtitle, else the channel, the day and the time", () => {
    expect(recordingLine({ ...base, season: 1, episode: 4, subtitle: "Pilot" }, true)).toEqual(["S1 · E4 · Pilot", ""]);
    expect(recordingLine({ ...base, season: null, episode: 4, subtitle: null }, true)).toEqual(["E4", ""]);
    expect(recordingLine({ ...base, season: null, episode: null, subtitle: "Pilot" }, true)).toEqual(["Pilot", ""]);
    const news = { ...base, season: null, episode: null, subtitle: null, channel_name: "Pley One", start: at };
    const now = new Date(2026, 11, 20).getTime();
    // The day and the time stay whole where a long channel's name is cut.
    expect(recordingLine(news, true, now)).toEqual(["Pley One", " · Dec 5 · 12:00"]);
    expect(recordingLine(news, false, now)).toEqual(["Pley One", " · Dec 5 · 12:00 PM"]);
    expect(recordingLine({ ...news, channel_name: "" }, true, now)).toEqual(["Dec 5 · 12:00", ""]);
    expect(whenRecorded(news, true, now)).toBe("Pley One · Dec 5 · 12:00");
    // An episode says which it is: the day is enough.
    expect(whenRecorded({ ...news, episode: 4 }, true, now)).toBe("Pley One · Dec 5");
    expect(whenRecorded({ ...news, subtitle: "Pilot" }, true, now)).toBe("Pley One · Dec 5");
  });

  it("has a resume line part way through, none once watched", () => {
    expect(recordingProgress({ ...base, position_ms: 450_000, duration_ms: 1_800_000, watched: false })).toBe(0.25);
    expect(recordingProgress({ ...base, position_ms: 450_000, duration_ms: 1_800_000, watched: true })).toBe(0);
    expect(recordingProgress({ ...base, position_ms: 0, duration_ms: 1_800_000, watched: false })).toBe(0);
    expect(recordingProgress({ ...base, position_ms: 450_000, duration_ms: null, watched: false })).toBe(0);
  });
});

describe("a recording as the server sends it", () => {
  it("is read field by field, what the TV doesn't use left out", () => {
    const raw = {
      ...fixture.cases[0]!.recordings[1],
      channel_id: 7,
      channel_name: "Pley One",
      description: "The second one.",
      keep: true,
      reason: null,
      something_new: { nested: true },
    };
    expect(decodeRecording(raw)).toEqual({
      id: 2,
      state: "done",
      item_id: 1002,
      title: "Quiz Night",
      subtitle: null,
      season: 1,
      episode: 2,
      start: 5000,
      channel_name: "Pley One",
      film: false,
      group: "quiznight",
      position_ms: 600_000,
      watched: false,
      duration_ms: 1_800_000,
    });
  });

  it("reads what is missing or of another type as nothing, and what isn't a recording as none", () => {
    expect(decodeRecording({ id: 9, state: "done" })).toEqual({
      id: 9,
      state: "done",
      item_id: null,
      title: "",
      subtitle: null,
      season: null,
      episode: null,
      start: 0,
      channel_name: "",
      film: false,
      group: "",
      position_ms: 0,
      watched: false,
      duration_ms: null,
    });
    expect(decodeRecording({ id: 9, state: "done", item_id: "12", film: "yes", watched: 1, position_ms: -5 })).toMatchObject({ item_id: null, film: false, watched: false, position_ms: 0 });
    expect(decodeRecording({ id: 9, state: "paused" })).toBeNull();
    expect(decodeRecording({ state: "done" })).toBeNull();
    expect(decodeRecording(null)).toBeNull();
    expect(decodeRecording("done")).toBeNull();
  });
});
