import { useSignal } from "@preact/signals";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Library, RequestSummary, User } from "../../api/types";
import { t } from "../../i18n";
import { hasRequests, mayAsk, requestsCount, requestsTitle } from "../../requests";
import { useUi } from "../context";
import { nudge } from "../focus";
import { ProfileAvatar } from "../kit/avatar";
import { F, G } from "../kit/focusable";
import { Icon, type IconName } from "../kit/icons";
import { libraryIcon } from "../screens/library-data";
import type { PageKey } from "./navigator";

export interface RailEntry {
  id: string;
  label: string;
  icon: IconName;
  key: PageKey;
  /** A number beside the icon (what waits in requests), in the danger color with `danger`. */
  badge?: { count: number; danger: boolean };
}

/** At most this many libraries in the rail; with more, Libraries lists them all. */
const MAX_LIBRARIES = 6;

/**
 * The rail's geometry on the 960×540 canvas (theme.css): entries 40 tall
 * and 4 apart, from y 67 under the avatar to Settings at y 473, so nine
 * show at once; the rest scroll.
 */
export const RAIL_ENTRY = 40;
export const RAIL_GAP = 4;
const RAIL_PITCH = RAIL_ENTRY + RAIL_GAP;
export const RAIL_FIRST = 67;
export const RAIL_SETTINGS = 473;
/** The entries' view: from the first entry's place to the gap above Settings. */
const RAIL_VIEW = RAIL_SETTINGS - RAIL_GAP - RAIL_FIRST;
/** Whole entries in the view, the last one's gap aside: nine. */
const RAIL_FITS = Math.floor((RAIL_VIEW + RAIL_GAP) / RAIL_PITCH);
/** The entries shown above the focused one while they scroll under it. */
const RAIL_PIVOT = 3;

/** The furthest the entries scroll: by whole entries, until the last nine show. */
const railEnd = (count: number) => Math.max(0, count - RAIL_FITS) * RAIL_PITCH;

/**
 * How far the rail's entries are scrolled while entry `focused` of `count`
 * has focus: by whole entries, so none is ever cut in half at either end.
 * Going down, focus moves until it is the fourth entry shown, then stays
 * there while the entries move under it an entry a press, until the last
 * ones are all in view and focus goes on to the last; going up is the same
 * backwards. Where an entry shows depends on it alone, never on the way
 * focus came or on `scroll`, as the app's lists keep their focused row in
 * one place. With no entry focused (the avatar, Settings: -1 or `count`),
 * `scroll` is kept, within the ends.
 */
export function railScroll(scroll: number, focused: number, count: number): number {
  const max = railEnd(count);
  const s = focused >= 0 && focused < count ? (focused - RAIL_PIVOT) * RAIL_PITCH : scroll;
  return Math.max(0, Math.min(max, s));
}

export interface RailEntries {
  top: RailEntry[];
  settings: RailEntry;
}

/**
 * The rail's way to requests, after Home: Discover where the profile may
 * ask, else its requests ("Requests" for managers) where it has any to
 * see; none without requests. It carries the requests' one number.
 */
export function requestsEntry(s: RequestSummary | null): RailEntry | null {
  const { count, danger } = requestsCount(s);
  const badge = count > 0 ? { count, danger } : undefined;
  if (mayAsk(s)) return { id: "discover", label: t("shell.rail.discover"), icon: "compass", key: { name: "discover" }, badge };
  if (hasRequests(s)) return { id: "requests", label: requestsTitle(s), icon: "inbox", key: { name: "requests" }, badge };
  return null;
}

/**
 * The rail's entries (the Android app's RailItems): Search, Home,
 * Discover (or the requests), Live TV where the server has channels for
 * this profile, up to six libraries, then Libraries when there are more,
 * Playlists, and Collections when there are six or fewer; Settings at
 * the foot. While music has a queue, Now Playing comes last. Every entry
 * is listed: those that don't fit scroll (`railScroll`). Their labels are
 * in the language shown when it is called.
 */
export function railEntries(libraries: Library[] | null, nowPlaying = false, live = false, requests: RailEntry | null = null): RailEntries {
  const libs = libraries ?? [];
  const top: RailEntry[] = [
    { id: "search", label: t("shell.rail.search"), icon: "search", key: { name: "search" } },
    { id: "home", label: t("shell.rail.home"), icon: "house", key: { name: "home" } },
  ];
  if (requests) top.push(requests);
  if (live) top.push({ id: "live", label: t("shell.rail.live"), icon: "tv-minimal", key: { name: "live" } });
  for (const l of libs.slice(0, MAX_LIBRARIES)) top.push({ id: `library:${l.id}`, label: l.name, icon: libraryIcon(l), key: { name: "library", id: l.id } });
  if (libs.length > MAX_LIBRARIES) top.push({ id: "libraries", label: t("shell.rail.libraries"), icon: "layers", key: { name: "libraries" } });
  top.push({ id: "playlists", label: t("shell.rail.playlists"), icon: "list-music", key: { name: "playlists" } });
  if (libs.length > 0 && libs.length <= MAX_LIBRARIES) {
    const first = libs.filter((l) => l.kind !== "music")[0] ?? libs[0]!;
    top.push({ id: "collections", label: t("shell.rail.collections"), icon: "layers", key: { name: "collections", libraryId: first.id } });
  }
  if (nowPlaying) top.push({ id: "now-playing", label: t("shell.rail.nowPlaying"), icon: "audio-lines", key: { name: "nowPlaying" } });
  return { top, settings: { id: "settings", label: t("shell.rail.settings"), icon: "settings", key: { name: "settings" } } };
}

/**
 * The rail's entry for the page at the root of the stack (railCurrent):
 * the entry that opened it, Libraries for a library not in the rail, or
 * `null` (sign-in, or a page the rail has no entry for).
 */
export function currentEntry(root: PageKey | null, entries: RailEntries): string | null {
  if (!root) return null;
  const { top } = entries;
  switch (root.name) {
    case "library":
      return (top.find((e) => e.key.name === "library" && e.key.id === root.id) ?? top.find((e) => e.id === "libraries"))?.id ?? null;
    case "collections":
      if (top.some((e) => e.id === "collections")) return "collections";
      return root.libraryId === undefined ? null : currentEntry({ name: "library", id: root.libraryId }, entries);
    case "settings":
      return "settings";
    case "profiles":
      return "profile";
    // Discover's pages, and the requests reached from it, under whichever of the two the rail has.
    case "discover":
    case "discoverList":
    case "title":
    case "requests":
      return (top.find((e) => e.key.name === root.name) ?? top.find((e) => e.id === "discover" || e.id === "requests"))?.id ?? null;
    default:
      return top.find((e) => e.key.name === root.name)?.id ?? null;
  }
}

/**
 * The rail at the left edge: icons alone, and labels on a panel while it
 * has focus (it is open exactly then). Left from a page's first column
 * comes here, to the current entry; Right goes back to where focus was.
 * `offline`: the avatar wears the server-off mark (once the shell's
 * notice has had its 6 s).
 */
export function Rail(p: { entries: RailEntries; me: User | null; current: string | null; offline?: boolean; railRef: (api: RailApi) => void }) {
  const ui = useUi();
  const open = useSignal(false);
  const root = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  /** A page chosen here takes focus from the rail as soon as it has something to focus (handOver). */
  const handing = useRef(false);
  /** The pointer has been on the open rail: moving out of it closes it (a rail opened by keys stays). */
  const pointedIn = useRef(false);
  const { top, settings } = p.entries;
  /** How far the entries between the avatar and Settings are scrolled (`railScroll`). */
  const [scroll, setScroll] = useState(0);
  const entriesRef = useRef<HTMLDivElement>(null);
  const count = useRef(top.length);
  count.current = top.length;
  /** The page's entry's index; -1 when it has none among the entries (Settings, Who's watching?). */
  const page = useRef(-1);
  page.current = top.findIndex((e) => e.id === p.current);
  /** The focused element's place: an entry's index, -1 the avatar, `count` Settings; null outside the rail. */
  const placeOf = (el: HTMLElement): number | null => {
    const r = root.current;
    if (!r || !r.contains(el)) return null;
    const entries = entriesRef.current;
    if (entries && entries.contains(el)) return Array.prototype.indexOf.call(entries.children, el) as number;
    return el.classList.contains("avatar") ? -1 : count.current;
  };
  /**
   * The entries scrolled for focus on `el` (`railScroll`): to its entry, or,
   * with focus outside the rail, to the page's, so the rail opens on it
   * without moving. The pointer only brings a cut-off entry in whole, no
   * further: entries moving under a still pointer would move focus.
   */
  const follow = (el: HTMLElement | null) => {
    const n = count.current;
    const at = el ? placeOf(el) : null;
    if (at === null) setScroll((s) => railScroll(s, page.current, n));
    else if (ui.focus.byPointer && at >= 0 && at < n) setScroll((s) => nudge(s, at * RAIL_PITCH, at * RAIL_PITCH + RAIL_ENTRY, 0, RAIL_VIEW, 0, railEnd(n)));
    else setScroll((s) => railScroll(s, at, n));
  };

  /**
   * Focus back to the page: to where it was (Right), else to nothing in
   * particular (a page chosen here takes it). Right with nothing to go back
   * to goes into the page, and a page with nothing to focus leaves it here,
   * the rail open, as Android's drawer does (backToContent).
   */
  const leave = (restore: boolean) => {
    const el = root.current;
    if (!el) return;
    if (ui.focus.root === el) ui.focus.release(el, restore);
    const still = ui.focus.current;
    if (restore && still && el.contains(still) && !ui.focus.move("right")) {
      ui.focus.trap(el);
      return;
    }
    handing.current = false;
    pointedIn.current = false;
    open.value = false;
  };

  // A rail that goes (onto a page without it) takes its hold on focus with it.
  useLayoutEffect(() => {
    const el = root.current;
    return () => {
      if (el && ui.focus.root === el) ui.focus.release(el, false);
    };
  }, []);

  useEffect(() => {
    const api: RailApi = {
      focusCurrent: () => {
        const el = root.current;
        if (!el) return false;
        const marker = el.querySelector(`[data-rail="${p.current ?? "home"}"]`) ?? el.querySelector('[data-rail="home"]');
        const current = marker ? (marker.closest("[data-f]") as HTMLElement | null) : null;
        if (!current) return false;
        if (ui.focus.root !== el) {
          opener.current = ui.focus.current;
          ui.focus.trap(el);
        }
        ui.focus.focus(current);
        open.value = true;
        return true;
      },
      hasFocus: () => !!root.current && ui.focus.root === root.current,
      backToContent: () => leave(true),
      handOver: () => {
        if (!handing.current || !root.current || ui.focus.root !== root.current) return false;
        leave(false);
        return true;
      },
      pointTo: (target) => {
        const el = root.current;
        if (!el || !el.contains(target)) return;
        if (ui.focus.root !== el) {
          opener.current = ui.focus.current;
          ui.focus.trap(el);
        }
        ui.focus.focus(target, true);
        open.value = true;
      },
    };
    p.railRef(api);
  });

  useEffect(
    () =>
      ui.focus.onChange((el) => {
        const r = root.current;
        // Moving along the rail: the person is choosing again, and a page that loads keeps its hands off.
        if (r && el && r.contains(el)) {
          handing.current = false;
          if (ui.focus.byPointer) pointedIn.current = true;
        }
        follow(el);
        if (r && el && !r.contains(el) && open.value) {
          open.value = false;
          handing.current = false;
          pointedIn.current = false;
          if (ui.focus.root === r) ui.focus.release(r, false);
        }
      }),
    [],
  );

  // Entries made again (Now Playing came, a library went) or another page's entry: the focused entry, else the page's,
  // placed again by the same rule; on the avatar or Settings, the scroll kept within its ends.
  const ids = top.map((e) => e.id).join(" ");
  useLayoutEffect(() => follow(ui.focus.current), [ids, p.current]);

  const select = (entry: RailEntry) => {
    const nav = ui.nav;
    const s = nav.stack.value;
    if (s.length === 1 && JSON.stringify(s[0]!.key) === JSON.stringify(entry.key)) {
      // The page shown already: back to where focus was on it.
      leave(false);
      if (opener.current && opener.current.isConnected) ui.focus.focus(opener.current);
      return;
    }
    // The rail keeps focus, open, until the new page has something to focus (handOver).
    handing.current = true;
    nav.restart(entry.key);
  };

  const item = (entry: RailEntry) => (
    <F
      key={entry.id}
      class={`rail-item${p.current === entry.id ? " current" : ""}`}
      label={entry.badge ? `${entry.label}, ${entry.badge.count}` : entry.label}
      onSelect={() => select(entry)}
      onKey={(key) => {
        if (key === "right") {
          leave(true);
          return true;
        }
        return key === "left";
      }}
    >
      <span data-rail={entry.id} style="display:contents" />
      <Pill />
      <Icon name={entry.icon} size={20} />
      {entry.badge && (
        <span class={`rail-badge${entry.badge.danger ? " danger" : ""}`} aria-hidden="true">
          {entry.badge.count > 99 ? "99+" : String(entry.badge.count)}
        </span>
      )}
      <span class="label t-label one-line">{entry.label}</span>
    </F>
  );

  const me = p.me;
  return (
    <>
      {/* The pointer moving out of the rail over the page, or clicking the page, closes it: focus goes back to the page. */}
      <div
        class={`rail-scrim${open.value ? " in" : ""}`}
        onMouseMove={() => {
          if (open.value && pointedIn.current && ui.input.pointerMoved) leave(true);
        }}
        onClick={() => {
          if (open.value) leave(true);
        }}
      />
      <div ref={root} class={`rail${open.value ? " open" : ""}`}>
        <div class="rail-panel" />
        <div class="rail-edge" />
        <G kind="col" class="rail-items">
          <F
            class={`rail-item avatar${p.current === "profile" ? " current" : ""}`}
            label={p.offline ? `${t("shell.rail.switchProfile")}. ${t("shell.offline")}` : t("shell.rail.switchProfile")}
            onSelect={() => select({ id: "profile", label: t("shell.rail.profiles"), icon: "users", key: { name: "profiles" } })}
            onKey={(key) => {
              if (key === "right") {
                leave(true);
                return true;
              }
              return key === "left";
            }}
          >
            <span data-rail="profile" style="display:contents" />
            <Pill />
            <div class="rail-avatar">
              <ProfileAvatar name={me?.name ?? ""} color={me?.avatar_color ?? null} picture={me?.avatar_url ?? null} size={32} />
            </div>
            {p.offline && (
              <div class="offline-mark" aria-hidden="true">
                <Icon name="server-off" size={9} color="var(--fg)" />
              </div>
            )}
            <span class="label" style="top:6px">
              <div class="t-label one-line">{me?.name ?? ""}</div>
              <div class="t-caption one-line" style="opacity:0.8">
                {t("shell.rail.switchProfile")}
              </div>
            </span>
          </F>
          {/* Between the avatar and Settings, clipped there: the entries scroll when there are more than fit. */}
          <div class="rail-view">
            <div ref={entriesRef} class="rail-scroll" style={scroll ? `transform:translateY(${-scroll}px)` : undefined}>
              {top.map(item)}
            </div>
          </div>
          <div class="rail-spacer" />
          {item(settings)}
        </G>
      </div>
    </>
  );
}

/** An entry's fill, which grows with the opening rail (theme.css). */
function Pill() {
  return (
    <span class="rail-pill" aria-hidden="true">
      <i class="l" />
      <i class="m" />
      <i class="r" />
    </span>
  );
}

export interface RailApi {
  /** Focus to the current entry (opening the rail); false when the rail isn't shown. */
  focusCurrent(): boolean;
  hasFocus(): boolean;
  backToContent(): void;
  /** A page chosen in the rail has something to focus: the rail lets go, true when it held focus for it. */
  handOver(): boolean;
  /** The pointer moved onto `el`: an entry of the rail opens it, focused there. */
  pointTo(el: HTMLElement): void;
}
