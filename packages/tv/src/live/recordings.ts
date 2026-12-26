import type { LiveRecording, LiveSummary } from "../api/types";
import { episodeLabel, shortDate } from "../format/format";
import { formatTime } from "./data";

/**
 * Live TV's Recordings view, the same in every app: which recordings it
 * shows and in which rows, where each plays from, and when Live TV shows
 * at all. `test/fixtures/recordings.json` pins these rules for both
 * Samsung apps and the LG app; the others port its cases.
 */

/** How many recordings Recently recorded shows. */
export const RECENT_LIMIT = 20;

/** A show's recordings, as the Shows row has it. */
export interface RecordedShow {
  group: string;
  /** Its newest recording's title. */
  title: string;
  count: number;
  unwatched: number;
  /** Its newest recording: its picture is the show's. */
  latest: LiveRecording;
  /** Newest first. */
  episodes: LiveRecording[];
}

/** The view's rows; `empty` when nothing plays at all. */
export interface RecordingRows {
  recent: LiveRecording[];
  shows: RecordedShow[];
  films: LiveRecording[];
  empty: boolean;
}

/** Only a recording done, with its item, plays. */
export function playable(r: LiveRecording): boolean {
  return r.state === "done" && r.item_id !== null;
}

/** The newer start first; on the same start, the later id. */
function newestFirst(a: LiveRecording, b: LiveRecording): number {
  return b.start - a.start || b.id - a.id;
}

/**
 * The rows, from the recordings the server lists: Recently recorded (the
 * newest `recentLimit`), Shows (what isn't a film, grouped by its show, the
 * show with the newest recording first) and Films, newest first; only what
 * plays.
 */
export function recordingRows(list: LiveRecording[], recentLimit = RECENT_LIMIT): RecordingRows {
  const done = list.filter(playable).sort(newestFirst);
  const shows: RecordedShow[] = [];
  // Nothing in it but the shows: a group is a title's letters, "constructor" for one.
  const byGroup: Record<string, RecordedShow> = Object.create(null);
  const films: LiveRecording[] = [];
  for (const r of done) {
    if (r.film) {
      films.push(r);
      continue;
    }
    // Newest first already: a show's first recording is its newest, so the shows come in their newest's order.
    let show = byGroup[r.group];
    if (!show) {
      show = { group: r.group, title: r.title, count: 0, unwatched: 0, latest: r, episodes: [] };
      byGroup[r.group] = show;
      shows.push(show);
    }
    show.episodes.push(r);
    show.count++;
    if (!r.watched) show.unwatched++;
  }
  return { recent: done.slice(0, recentLimit), shows, films, empty: done.length === 0 };
}

/** Where a recording plays from: where it was stopped, unless it was watched. */
export function recordingStartMs(r: LiveRecording): number {
  return r.watched ? 0 : Math.max(0, r.position_ms);
}

/** The resume line's fill: part way through and not watched; 0 otherwise. */
export function recordingProgress(r: LiveRecording): number {
  if (r.watched || r.position_ms <= 0 || !r.duration_ms || r.duration_ms <= 0) return 0;
  return Math.min(1, r.position_ms / r.duration_ms);
}

/**
 * A tile's line under the title, and its end, which stays where the line
 * is cut: an episode's number with its subtitle ("S2 · E5 · The Pilot"),
 * else the subtitle, else the channel, then the day and the time, which
 * tell apart two of the news recorded that day.
 */
export function recordingLine(r: LiveRecording, hours24: boolean, now = Date.now()): [string, string] {
  if (r.episode !== null) return [[episodeLabel(r.season, r.episode), r.subtitle ?? ""].filter(Boolean).join(" · "), ""];
  if (r.subtitle) return [r.subtitle, ""];
  const when = whenRecorded({ ...r, channel_name: "" }, hours24, now);
  return r.channel_name ? [r.channel_name, ` · ${when}`] : [when, ""];
}

/**
 * "BBC One · Dec 5": the channel it was recorded from and the day. With
 * neither an episode's number nor a subtitle, the time too ("BBC One · Dec 5
 * · 9:00 PM"): nothing else tells apart two of the news recorded that day.
 */
export function whenRecorded(r: LiveRecording, hours24: boolean, now = Date.now()): string {
  const time = r.episode === null && !r.subtitle ? formatTime(r.start, hours24) : "";
  return [r.channel_name, shortDate(r.start, now), time].filter(Boolean).join(" · ");
}

// ---- Live TV's views

export type LiveView = "guide" | "channels" | "recordings";
/** The view Live TV keeps for the profile: never Recordings. */
export type KeptView = "guide" | "channels";

type Shown = Pick<LiveSummary, "available"> & { has_recordings?: boolean };

/** Live TV shows with channels, or with recordings to play without them. */
export function liveShown(s: Shown | null | undefined): boolean {
  return !!s && (s.available || s.has_recordings === true);
}

/** Its views: Guide and Channels with channels, Recordings while there are some (recording is off until an administrator turns it on). */
export function liveViews(s: Shown | null | undefined): LiveView[] {
  if (!s) return [];
  const views: LiveView[] = s.available ? ["guide", "channels"] : [];
  return s.has_recordings === true ? views.concat("recordings") : views;
}

/** The view Live TV opens on: the kept one, or Recordings when it is all there is; `null` when Live TV doesn't show. */
export function openingView(s: Shown | null | undefined, kept: KeptView): LiveView | null {
  const views = liveViews(s);
  return views.indexOf(kept) >= 0 ? kept : views[0] ?? null;
}

/** The kept view, as the TV stored it: Channels, else the guide. */
export function parseKeptView(stored: string | null | undefined): KeptView {
  return stored === "channels" ? "channels" : "guide";
}
