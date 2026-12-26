import type { ComponentChildren } from "preact";
import { markGlyph } from "pley-placeholder";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { isApiError } from "../../api/client";
import type { LiveRecording } from "../../api/types";
import { episodeLabel, formatRuntime, formatTimeLeft } from "../../format/format";
import { currentLanguage, t } from "../../i18n";
import { recordingLine, recordingProgress, recordingRows, recordingStartMs, whenRecorded, type RecordedShow } from "../../live/recordings";
import type { Cancel } from "../../net/transport";
import { useUi, type Ui } from "../context";
import { nudge } from "../focus";
import { Art } from "../kit/art";
import { F, G, railOnLeft } from "../kit/focusable";
import { Icon } from "../kit/icons";
import { Row, rowHeight, SectionPage, type Section } from "../kit/row";
import { ModelTile, type TileModel } from "../kit/tile";
import type { Entry } from "../shell/navigator";
import { ColumnMessage, failedTitle, problem, useApp, useLoad } from "./common";
import { openPlayer } from "./item-actions";
import { RowsSkeleton } from "./library";

/** The rows' top, under Live TV's title and tabs (a library's Recommended rows'). */
const ROWS_TOP = 80;

/** A recording's picture: the guide's, kept as its item's still, else a frame of it. */
function pictureOf(r: LiveRecording): string[] {
  return r.item_id !== null ? [`/api/items/${r.item_id}/images/thumb`] : [];
}

/** The recordings, asked again when they change on the server; a server without them has none. */
function useRecordings() {
  const app = useApp();
  const ui = useUi();
  return useLoad(
    (c: Cancel) => ui.api.liveRecordings(c).catch((e: unknown) => (isApiError(e, 404) ? [] : Promise.reject(e))),
    [app.recordingChanges.value],
  );
}

/** Plays a recording where it was stopped, through the player as a title plays: never its item page. */
function playRecording(ui: Ui, r: LiveRecording): void {
  if (r.item_id === null) return;
  openPlayer(ui, { itemId: r.item_id, startMs: recordingStartMs(r) });
}

function recordingTile(r: LiveRecording, hours24: boolean): TileModel {
  const [subtitle, kept] = recordingLine(r, hours24);
  return { title: r.title, subtitle, kept, progress: recordingProgress(r), unwatched: 0, watched: r.watched, badges: [] };
}

function showTile(s: RecordedShow): TileModel {
  return {
    title: s.title,
    subtitle: t("livetv.recordings.episodeCount", { count: s.count }),
    progress: 0,
    unwatched: s.unwatched,
    watched: s.unwatched === 0,
    badges: [],
  };
}

/** The rows, each tile with the words and marks it shows. */
function tileRows(list: LiveRecording[], hours24: boolean) {
  const rows = recordingRows(list);
  const recording = (r: LiveRecording) => ({ r, model: recordingTile(r, hours24) });
  return {
    recent: rows.recent.map(recording),
    shows: rows.shows.map((s) => ({ s, model: showTile(s) })),
    films: rows.films.map(recording),
    empty: rows.empty,
  };
}

/**
 * Live TV's Recordings: what has been recorded and plays, in rows of wide
 * tiles as Home draws its rows: Recently recorded, Shows (one tile a
 * show, its unwatched count on it, opening its episodes) and Films. OK
 * plays a recording from where it was stopped. Recording, keeping and
 * deleting are done in Pley on the web.
 */
export function RecordingsView(p: { entry: Entry; initial: boolean; focusTabs: () => boolean }) {
  const ui = useUi();
  const hours24 = useApp().clock24();
  const loaded = useRecordings();
  // Made once for a list: the page draws again on every move, and a tile only when its model is another one (kit/memo.ts).
  const rows = useMemo(() => (loaded.data ? tileRows(loaded.data, hours24) : null), [loaded.data, currentLanguage(), hours24]);
  const root = useRef<HTMLDivElement>(null);
  const rowIndex = (p.entry.state.recordingsIndex as Record<string, number> | undefined) ?? {};
  p.entry.state.recordingsIndex = rowIndex;
  // What had focus was deleted, and its row with it, or while its page or the player was open over this one: the tile
  // now in its place takes focus, in the row above once its row is gone.
  useLayoutEffect(() => {
    if (!rows || rows.empty || ui.focus.current?.isConnected) return;
    const fids: [string, string[]][] = [
      ["recent", rows.recent.map(({ r }) => `recent/${r.id}`)],
      ["shows", rows.shows.map(({ s }) => `shows/${s.group}`)],
      ["films", rows.films.map(({ r }) => `films/${r.id}`)],
    ];
    const was = fids.findIndex(([key]) => key === p.entry.state.recordingsSection);
    const [key, row] = fids.filter(([, r], i) => r.length > 0 && i <= was).pop() ?? fids.filter(([, r]) => r.length > 0)[0]!;
    const fid = row[Math.min(rowIndex[key] ?? 0, row.length - 1)]!;
    const all = Array.from(root.current?.querySelectorAll<HTMLElement>("[data-fid]") ?? []);
    const el = all.filter((e) => e.getAttribute("data-fid") === fid)[0];
    if (el) ui.claim(el, fid, true);
  }, [rows]);
  if (!rows) {
    if (loaded.error) {
      return (
        <ColumnMessage
          top={ROWS_TOP}
          title={failedTitle(loaded.error, t("livetv.recordings.didntLoad"))}
          body={problem(loaded.error)}
          action={{ label: t("common.actions.retry"), icon: "refresh-cw", onSelect: loaded.reload }}
        />
      );
    }
    return <RowsSkeleton top={ROWS_TOP} kind="landscape" />;
  }
  if (rows.empty) {
    return (
      <ColumnMessage top={ROWS_TOP} title={t("livetv.recordings.emptyTitle")} body={t("livetv.recordings.emptyHint")} focusInstead={p.focusTabs} takeFocus={p.initial} />
    );
  }
  let first = true;
  const section = <T,>(key: string, title: string, items: T[], keyOf: (x: T) => string | number, tile: (x: T, place: { initial: boolean; onFocus: (el: HTMLElement) => void; priority: number }) => ComponentChildren): Section | null => {
    if (!items.length) return null;
    const lead = first;
    first = false;
    return {
      key,
      height: rowHeight("landscape"),
      anchor: ROWS_TOP,
      render: (onFocus) => (
        <Row
          title={title}
          kind="landscape"
          items={items}
          keyOf={keyOf}
          enterAt={rowIndex[key]}
          onLeftEdge={ui.toRail}
          onFocusIndex={(i) => {
            rowIndex[key] = i;
            onFocus();
          }}
          tile={(x, i, place) => tile(x, { initial: p.initial && lead && i === 0, onFocus: place.onFocus, priority: place.priority })}
        />
      ),
    };
  };
  const one = (row: string) => ({ r, model }: { r: LiveRecording; model: TileModel }, place: { initial: boolean; onFocus: (el: HTMLElement) => void; priority: number }) => (
    <ModelTile
      model={model}
      kind="landscape"
      candidates={pictureOf(r)}
      artTitle={r.title}
      mark={markGlyph(r.film ? "movie" : "episode")}
      fid={`${row}/${r.id}`}
      initial={place.initial}
      priority={place.priority}
      onFocus={place.onFocus}
      onSelect={() => playRecording(ui, r)}
    />
  );
  const sections = [
    section("recent", t("livetv.recordings.recent"), rows.recent, ({ r }) => r.id, one("recent")),
    section("shows", t("livetv.recordings.shows"), rows.shows, ({ s }) => s.group, ({ s, model }, place) => (
      <ModelTile
        model={model}
        kind="landscape"
        candidates={pictureOf(s.latest)}
        artTitle={s.title}
        mark={markGlyph("show")}
        fid={`shows/${s.group}`}
        initial={place.initial}
        priority={place.priority}
        onFocus={place.onFocus}
        onSelect={() => ui.nav.open({ name: "liveShow", group: s.group, title: s.title })}
      />
    )),
    section("films", t("livetv.recordings.films"), rows.films, ({ r }) => r.id, one("films")),
  ].filter((s): s is Section => s !== null);
  return (
    <div class="live-recordings" ref={root}>
      <SectionPage
        sections={sections}
        top={ROWS_TOP}
        clipAbove={ROWS_TOP - 12}
        focusedKey={p.entry.state.recordingsSection as string | undefined}
        onFocusSection={(k) => (p.entry.state.recordingsSection = k)}
      />
      <div class="rail-fade" />
    </div>
  );
}

// ---- a show's recordings

/** The list's top, under the show's title and count. */
const LIST_TOP = 112;
/** An episode's row: its 90 px still, 8 above and below (a playlist's entry). */
const ROW_H = 106;
const VIEW_H = 540 - LIST_TOP;
/** Rows that fit whole in the list's box. */
const ROWS_SHOWN = Math.floor(VIEW_H / ROW_H);

/** An episode's two lines: its number and subtitle (else its title), then when and where it was recorded. */
export function episodeLines(r: LiveRecording, hours24: boolean): [string, string] {
  const number = r.episode !== null ? episodeLabel(r.season, r.episode) : "";
  return [[number, r.subtitle ?? ""].filter(Boolean).join(" · ") || r.title, whenRecorded(r, hours24)];
}

/**
 * A show's recordings (Recordings' Shows): its title and how many, then
 * its episodes newest first, a wide row each as a playlist lists its
 * entries: the still with its resume line or watched tick, the episode,
 * when and where it was recorded, and its length or the time left. OK
 * plays it from where it was stopped. Its last recording deleted (on the
 * web), the page closes, back to Recordings.
 */
export function RecordedShowScreen(p: { entry: Entry; group: string; title: string }) {
  const ui = useUi();
  const loaded = useRecordings();
  const show = loaded.data ? recordingRows(loaded.data).shows.filter((s) => s.group === p.group)[0] ?? null : null;
  const title = show?.title ?? p.title;
  const gone = loaded.data !== null && !show;
  useEffect(() => {
    if (gone) ui.nav.pop();
  }, [gone]);
  let body = null;
  if (!loaded.data) {
    body = loaded.error ? (
      <ColumnMessage
        top={LIST_TOP}
        title={failedTitle(loaded.error, t("livetv.recordings.didntLoad"))}
        body={problem(loaded.error)}
        action={{ label: t("common.actions.retry"), icon: "refresh-cw", onSelect: loaded.reload }}
      />
    ) : null;
  } else if (show) {
    body = <EpisodeList entry={p.entry} episodes={show.episodes} onPlay={(r) => playRecording(ui, r)} />;
  }
  return (
    <div class="live-show-page">
      <div class="live-show-header">
        <div class="t-page c-fg one-line">{title}</div>
        <div class="t-label c-muted one-line live-show-count">{show ? t("livetv.recordings.episodeCount", { count: show.count }) : ""}</div>
      </div>
      {body}
      <div class="rail-fade" />
    </div>
  );
}

function EpisodeList(p: { entry: Entry; episodes: LiveRecording[]; onPlay: (r: LiveRecording) => void }) {
  const ui = useUi();
  const count = p.episodes.length;
  /** The focused episode, kept for Back from the player. */
  const [at, setAt] = useState(() => Math.min((p.entry.state.index as number | undefined) ?? 0, Math.max(0, count - 1)));
  /** Where the pointer left the list, until a key moves focus in it. */
  const [held, setHeld] = useState<number | null>(null);
  // The focused row keeps one above it in view, and the list never scrolls past its last row.
  const max = Math.max(0, (count - ROWS_SHOWN) * ROW_H);
  const shift = held ?? Math.max(0, Math.min(max, (Math.min(at, count - 1) - 1) * ROW_H));
  const shown = useRef(shift);
  shown.current = shift;
  const first = Math.max(0, Math.floor(shift / ROW_H) - 2);
  const last = Math.min(count, first + ROWS_SHOWN + 5);
  const rows = [];
  for (let i = first; i < last; i++) {
    const r = p.episodes[i]!;
    rows.push(
      <EpisodeRow
        key={r.id}
        r={r}
        index={i}
        initial={i === Math.min(at, count - 1)}
        onFocus={() => {
          setAt(i);
          p.entry.state.index = i;
          setHeld(ui.focus.byPointer ? nudge(shown.current, i * ROW_H, (i + 1) * ROW_H, 0, VIEW_H, 0, max) : null);
        }}
        onPlay={() => p.onPlay(r)}
      />,
    );
  }
  return (
    <div class="live-episodes" style={`top:${LIST_TOP}px`}>
      <G kind="col" restore class="live-episodes-list" style={`height:${count * ROW_H}px;transform:translateY(${-shift}px)`} onEdge={railOnLeft(ui.toRail)}>
        {rows}
      </G>
    </div>
  );
}

function EpisodeRow(p: { r: LiveRecording; index: number; initial: boolean; onFocus: () => void; onPlay: () => void }) {
  const r = p.r;
  const [title, sub] = episodeLines(r, useApp().clock24());
  const progress = recordingProgress(r);
  const length = progress > 0 ? formatTimeLeft(r.position_ms, r.duration_ms) : formatRuntime(r.duration_ms);
  return (
    <div class="entry-row" style={`top:${p.index * ROW_H}px`}>
      <F class="entry live-episode" fid={`episode/${r.id}`} initial={p.initial} label={[title, sub, length].filter(Boolean).join(", ")} onFocus={p.onFocus} onSelect={p.onPlay}>
        <div class="entry-still">
          <Art candidates={pictureOf(r)} width={160} title={r.title} mark={markGlyph("episode")} class="tile-clip" />
          {progress > 0 && (
            <div class="tile-progress">
              <div style={`width:${(progress * 100).toFixed(2)}%`} />
            </div>
          )}
          {r.watched && (
            <div class="tile-tick">
              <Icon name="check" size={12} />
            </div>
          )}
        </div>
        <div class="entry-text">
          <div class="t-title one-line">{title}</div>
          {sub && <div class="t-caption one-line entry-sub">{sub}</div>}
        </div>
        {length && <div class="t-caption entry-sub entry-duration">{length}</div>}
      </F>
    </div>
  );
}
