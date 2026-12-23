import { render, type ComponentChildren } from "preact";
import { act } from "preact/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, decodeRecording } from "../../src/api/client";
import type { LiveChannel, LiveRecording, LiveSummary, ServerEvent, User } from "../../src/api/types";
import type { KeyValue } from "../../src/auth/tokens";
import type { Platform } from "../../src/platform";
import { AppState } from "../../src/state";
import { UiContext, type Ui } from "../../src/ui/context";
import { FocusManager } from "../../src/ui/focus";
import { Input } from "../../src/ui/input";
import type { Key } from "../../src/ui/keys";
import { AppContext } from "../../src/ui/screens/common";
import { RecordedShowScreen } from "../../src/ui/screens/live-recordings";
import { LiveTvScreen } from "../../src/ui/screens/livetv";
import type { Entry, PageKey } from "../../src/ui/shell/navigator";
import fixture from "../fixtures/recordings.json";

/**
 * Live TV's Recordings on the TV: the view beside Guide and Channels, or
 * alone without channels, and a show's page. The fake server lists the
 * first case of test/fixtures/recordings.json.
 */

const SERVER = "http://pley.test";
const VIEW_KEY = "pley.live.view";
/** Done and part watched (2), done and watched (1), a film (3), a show of one (4), and some that don't play. */
const RECORDINGS: LiveRecording[] = fixture.cases[0]!.recordings.map((r) => decodeRecording(r)!);

const CHANNELS: LiveChannel[] = [1, 2].map((id) => ({
  id,
  source_id: 1,
  name: `Ch ${id}`,
  number: String(id),
  group: "",
  logo: null,
  favorite: false,
  has_guide: false,
  now: null,
  next: null,
}));

const WITH_CHANNELS: LiveSummary = { available: true, allowed: true, channels: 2, sources: 1, recent: [], has_recordings: true };
const NO_RECORDINGS: LiveSummary = { ...WITH_CHANNELS, has_recordings: false };
const RECORDINGS_ONLY: LiveSummary = { available: false, allowed: true, channels: 0, sources: 0, recent: [], has_recordings: true };

function memoryStore(): KeyValue {
  const kept = new Map<string, string>();
  return { get: (k) => kept.get(k) ?? null, set: (k, v) => void kept.set(k, v), remove: (k) => void kept.delete(k) };
}

let detach: (() => void) | null = null;
let root: HTMLElement | null = null;

/** The tabs drawn, in their order. */
const tabs = () => Array.from(document.querySelectorAll(".library-tabs .tab")).map((e) => e.getAttribute("data-fid"));

interface Setup {
  summary: LiveSummary;
  channels?: LiveChannel[];
  recordings?: () => Promise<LiveRecording[]>;
  store?: KeyValue;
}

function setup(s: Setup) {
  document.body.innerHTML = "";
  root = document.createElement("div");
  document.body.appendChild(root);
  const store = s.store ?? memoryStore();
  const channels = s.channels ?? CHANNELS;
  const platform = { name: "tizen", clientId: "test", storage: store } as unknown as Platform;
  const app = new AppState(platform, () => Promise.reject(new Error("no network in tests")));
  const asked: Record<string, number> = { liveSummary: 0, liveGroups: 0, liveBrowse: 0, liveGuide: 0, liveRecordings: 0 };
  const count = <T,>(name: string, answer: () => Promise<T>) => () => {
    asked[name]!++;
    return answer();
  };
  const api = {
    server: SERVER,
    liveSummary: count("liveSummary", () => Promise.resolve(s.summary)),
    liveGroups: count("liveGroups", () => Promise.resolve({ total: channels.length, favorites: 0, recent: 0, groups: [] })),
    liveBrowse: count("liveBrowse", () => Promise.resolve({ total: channels.length, offset: 0, channels })),
    liveGuide: count("liveGuide", () => Promise.resolve({ from: 0, to: 0, programs: {} })),
    liveRecordings: count("liveRecordings", s.recordings ?? (() => Promise.resolve(RECORDINGS))),
  };
  (app.api as { value: unknown }).value = api;
  app.server.value = SERVER;
  app.me.value = { id: 1 } as User;
  app.live.value = s.summary;
  const focus = new FocusManager();
  focus.setPage(root);
  const input = new Input(focus);
  detach = input.attach(document);
  const opened: PageKey[] = [];
  /** How many pages closed themselves. */
  const closed = { count: 0 };
  /** The pictures asked for, at their width. */
  const pictures: string[] = [];
  /** The pictures looked up as tiles draw, one a tile drawn. */
  const drawn: string[] = [];
  const ui = {
    focus,
    input,
    nav: { open: (k: PageKey) => void opened.push(k), pop: () => ++closed.count > 0 },
    api,
    images: {
      url: (u: string, px: number) => `${u}?width=${px}`,
      ready: (u: string) => {
        drawn.push(u);
        return null;
      },
      isMissing: () => false,
      is: () => false,
      load: (u: string) => {
        pictures.push(u);
        return () => undefined;
      },
    },
    toast: () => undefined,
    claim: (el: HTMLElement, _fid: string | null, initial: boolean) => {
      const current = focus.current;
      if (initial && focus.inScope(el) && !(current && current.isConnected && focus.inScope(current))) focus.focus(el);
    },
    toRail: () => false,
    scale: 1,
    tier: "high",
    reducedMotion: false,
  } as unknown as Ui;
  const show = (page: ComponentChildren) =>
    act(() =>
      render(
        <AppContext.Provider value={app}>
          <UiContext.Provider value={ui}>{page}</UiContext.Provider>
        </AppContext.Provider>,
        root!,
      ),
    );
  /** Live TV opened anew from the rail, or (with `state`) its page come back to. */
  const open = (state: Record<string, unknown> = {}) => {
    act(() => render(null, root!));
    focus.setPage(root!);
    const entry: Entry = { key: { name: "live" }, id: 1, memory: null, state };
    show(<LiveTvScreen entry={entry} />);
    return entry;
  };
  const settle = () =>
    act(async () => {
      for (let i = 0; i < 10; i++) await Promise.resolve();
    });
  const el = (fid: string) => root!.querySelector<HTMLElement>(`[data-fid="${fid}"]`);
  const press = (target: HTMLElement) => {
    act(() => void focus.focus(target));
    act(() => input.dispatch("ok", "down", false));
    act(() => input.dispatch("ok", "up", false));
  };
  const key = (k: Key) => {
    act(() => input.dispatch(k, "down", false));
    act(() => input.dispatch(k, "up", false));
  };
  const focused = () => {
    const current = focus.current;
    return current && current.isConnected ? current.getAttribute("data-fid") : null;
  };
  const text = () => root!.textContent ?? "";
  const hear = (e: ServerEvent) => (app as unknown as { handleEvent(e: ServerEvent): void }).handleEvent(e);
  return { app, focus, store, asked, opened, closed, pictures, drawn, show, open, settle, el, press, key, focused, text, hear };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  detach?.();
  detach = null;
  if (root) act(() => render(null, root!));
  root = null;
  vi.useRealTimers();
});

describe("Live TV with recordings and no channels", () => {
  it("opens on Recordings alone and asks nothing of the channels", async () => {
    const t = setup({ summary: RECORDINGS_ONLY });
    t.open();
    await t.settle();
    expect(t.el("tab/guide")).toBeNull();
    expect(t.el("tab/channels")).toBeNull();
    expect(t.el("tab/recordings")).toBeNull();
    expect(t.el("chip/category")).toBeNull();
    // The rows, in their order, each a wide tile per recording.
    const headings = Array.from(document.querySelectorAll(".row-header")).map((h) => h.textContent);
    expect(headings).toEqual(["Recently recorded", "Shows", "Films"]);
    expect(t.focused()).toBe("recent/2");
    expect(t.asked).toMatchObject({ liveGroups: 0, liveBrowse: 0, liveGuide: 0, liveRecordings: 1 });
    // A number typed goes nowhere: there are no channels to go to.
    t.key("digit1" as Key);
    t.key("digit2" as Key);
    act(() => void vi.advanceTimersByTime(3_000));
    await t.settle();
    expect(t.asked.liveBrowse).toBe(0);
    expect(document.querySelector(".live-digits")).toBeNull();
    expect(t.opened).toEqual([]);
  });

  it("draws each tile's picture, lines, resume line, watched mark and the show's unwatched count", async () => {
    const t = setup({ summary: RECORDINGS_ONLY });
    t.open();
    await t.settle();
    const tile = (fid: string) => t.el(fid)!;
    // Part watched: S1 · E2, its resume line, no tick.
    expect(tile("recent/2").getAttribute("aria-label")).toBe("Quiz Night, S1 · E2");
    expect(tile("recent/2").querySelector<HTMLElement>(".tile-progress > div")!.style.width).toBe("33.33%");
    expect(tile("recent/2").querySelector(".tile-tick")).toBeNull();
    // Watched: the tick, no resume line.
    expect(tile("recent/1").getAttribute("aria-label")).toBe("Quiz Night, S1 · E1 · Pilot");
    expect(tile("recent/1").querySelector(".tile-tick")).not.toBeNull();
    expect(tile("recent/1").querySelector(".tile-progress")).toBeNull();
    // No episode and no subtitle: the channel and the day.
    expect(tile("films/3").getAttribute("aria-label")).toMatch(/^The Long Film, /);
    // Its picture: the recording's item's still, through the app's images at the tile's width; a show's, its newest's.
    expect(t.pictures).toContain("/api/items/1002/images/thumb?width=204");
    expect(t.pictures).toContain("/api/items/1003/images/thumb?width=204");
    expect(t.pictures.filter((u) => u === "/api/items/1002/images/thumb?width=204").length).toBe(2);
    // A show: its newest's title, how many, and how many aren't watched.
    expect(tile("shows/quiznight").getAttribute("aria-label")).toBe("Quiz Night, 2 episodes");
    expect(tile("shows/quiznight").querySelector(".tile-count")?.textContent).toBe("1");
    expect(tile("shows/eveningnews").getAttribute("aria-label")).toBe("Evening News, 1 episode");
  });

  it("plays a recording where it was stopped, and from the start once watched, never through its item page", async () => {
    const watchedPartWay = RECORDINGS.map((r) => (r.id === 1 ? { ...r, position_ms: 5_000 } : r));
    const t = setup({ summary: RECORDINGS_ONLY, recordings: () => Promise.resolve(watchedPartWay) });
    t.open();
    await t.settle();
    t.press(t.el("recent/2")!);
    t.press(t.el("recent/1")!);
    t.press(t.el("films/3")!);
    const plays = t.opened.map((k) => (k.name === "player" ? [k.request.itemId, k.request.startMs] : k.name));
    expect(plays).toEqual([
      [1002, 600_000],
      [1001, 0],
      [1003, 0],
    ]);
  });

  it("opens a show's page, its episodes newest first, each played where it was stopped", async () => {
    const t = setup({ summary: RECORDINGS_ONLY });
    t.open();
    await t.settle();
    t.press(t.el("shows/quiznight")!);
    expect(t.opened).toEqual([{ name: "liveShow", group: "quiznight", title: "Quiz Night" }]);
    const entry: Entry = { key: t.opened[0]!, id: 2, memory: null, state: {} };
    t.opened.length = 0;
    act(() => render(null, root!));
    t.show(<RecordedShowScreen entry={entry} group="quiznight" title="Quiz Night" />);
    await t.settle();
    expect(document.querySelector(".live-show-header")!.textContent).toBe("Quiz Night2 episodes");
    const rows = Array.from(document.querySelectorAll<HTMLElement>(".live-episode")).map((e) => e.getAttribute("data-fid"));
    expect(rows).toEqual(["episode/2", "episode/1"]);
    expect(t.focused()).toBe("episode/2");
    // Its lines: the episode, then the channel and the day; the time left, else its length.
    const second = t.el("episode/2")!;
    expect(second.querySelector(".t-title")!.textContent).toBe("S1 · E2");
    expect(second.querySelector(".entry-duration")!.textContent).toBe("20 min left");
    expect(t.el("episode/1")!.querySelector(".tile-tick")).not.toBeNull();
    t.press(t.el("episode/1")!);
    t.press(t.el("episode/2")!);
    expect(t.opened.map((k) => (k.name === "player" ? [k.request.itemId, k.request.startMs] : k.name))).toEqual([
      [1001, 0],
      [1002, 600_000],
    ]);
    // Back from the player: the episode played last.
    expect(entry.state.index).toBe(0);
  });

  it("closes a show's page once its last recording is gone, and not before the list has come", async () => {
    let list = RECORDINGS;
    const t = setup({ summary: RECORDINGS_ONLY, recordings: () => Promise.resolve(list) });
    const entry: Entry = { key: { name: "liveShow", group: "quiznight", title: "Quiz Night" }, id: 2, memory: null, state: {} };
    t.show(<RecordedShowScreen entry={entry} group="quiznight" title="Quiz Night" />);
    expect(t.closed.count).toBe(0);
    await t.settle();
    list = RECORDINGS.filter((r) => r.id !== 2);
    act(() => t.hear({ type: "live_recordings_changed" }));
    await t.settle();
    expect(t.el("episode/1")).not.toBeNull();
    expect(t.closed.count).toBe(0);
    list = RECORDINGS.filter((r) => r.title !== "Quiz Night");
    act(() => t.hear({ type: "live_recordings_changed" }));
    await t.settle();
    expect(t.closed.count).toBe(1);
    // Closed once, whatever comes after.
    act(() => t.hear({ type: "live_recordings_changed" }));
    await t.settle();
    expect(t.closed.count).toBe(1);
  });

  it("moves focus to what is left when the last of a list goes, on the page and on a show's", async () => {
    let list = RECORDINGS;
    const t = setup({ summary: RECORDINGS_ONLY, recordings: () => Promise.resolve(list) });
    const without = async (id: number) => {
      list = list.filter((r) => r.id !== id);
      act(() => t.hear({ type: "live_recordings_changed" }));
      await t.settle();
    };
    t.open();
    await t.settle();
    // The only film: its row goes with it, and the row above takes focus.
    act(() => void t.focus.focus(t.el("films/3")));
    await without(3);
    expect(t.focused()).toBe("shows/quiznight");
    const entry: Entry = { key: { name: "liveShow", group: "quiznight", title: "Quiz Night" }, id: 2, memory: null, state: {} };
    act(() => render(null, root!));
    t.show(<RecordedShowScreen entry={entry} group="quiznight" title="Quiz Night" />);
    await t.settle();
    act(() => void t.focus.focus(t.el("episode/1")));
    await without(1);
    expect(t.focused()).toBe("episode/2");
  });

  it("focuses the tile now in its place when what was opened is gone on Back", async () => {
    let list = RECORDINGS;
    const t = setup({ summary: WITH_CHANNELS, recordings: () => Promise.resolve(list) });
    const entry = t.open();
    await t.settle();
    t.press(t.el("tab/recordings")!);
    await t.settle();
    act(() => void t.focus.focus(t.el("shows/eveningnews")));
    // Its page closed itself, its last recording deleted.
    act(() => render(null, root!));
    t.focus.blur();
    list = RECORDINGS.filter((r) => r.title !== "Evening News");
    t.show(<LiveTvScreen entry={entry} />);
    await t.settle();
    expect(t.focused()).toBe("shows/quiznight");
  });

  it("reads the recordings again when they change on the server", async () => {
    let list = RECORDINGS;
    const t = setup({ summary: RECORDINGS_ONLY, recordings: () => Promise.resolve(list) });
    t.open();
    await t.settle();
    expect(t.el("films/3")).not.toBeNull();
    list = RECORDINGS.filter((r) => r.id !== 3);
    act(() => t.hear({ type: "live_recordings_changed" }));
    await t.settle();
    expect(t.asked.liveRecordings).toBe(2);
    expect(t.asked.liveSummary).toBeGreaterThanOrEqual(2);
    expect(t.el("films/3")).toBeNull();
    expect(Array.from(document.querySelectorAll(".row-header")).map((h) => h.textContent)).toEqual(["Recently recorded", "Shows"]);
  });

  it("draws no tile again as focus moves, and shows what changed once the list comes again", async () => {
    let list = RECORDINGS;
    const t = setup({ summary: RECORDINGS_ONLY, recordings: () => Promise.resolve(list) });
    t.open();
    await t.settle();
    expect(t.drawn.length).toBeGreaterThan(0);
    t.drawn.length = 0;
    t.key("right");
    expect(t.focused()).toBe("recent/4");
    t.key("down");
    expect(t.focused()).toMatch(/^shows\//);
    expect(t.drawn).toEqual([]);
    // Watched on another device: the tile shows it.
    list = RECORDINGS.map((r) => (r.id === 3 ? { ...r, watched: true } : r));
    act(() => t.hear({ type: "live_recordings_changed" }));
    await t.settle();
    expect(t.el("films/3")!.querySelector(".tile-tick")).not.toBeNull();
  });

  it("says nothing is recorded yet when nothing plays", async () => {
    const nothing = fixture.cases[1]!.recordings.map((r) => decodeRecording(r)!);
    const t = setup({ summary: RECORDINGS_ONLY, recordings: () => Promise.resolve(nothing) });
    t.open();
    await t.settle();
    expect(t.text()).toContain("Nothing recorded yet");
    expect(t.text()).toContain("Programs recorded from the guide in Pley's web app show here.");
    expect(document.querySelector(".row")).toBeNull();
  });

  it("says the recordings didn't load, and tries again", async () => {
    let fail = true;
    const t = setup({
      summary: RECORDINGS_ONLY,
      recordings: () => (fail ? Promise.reject(new ApiError(500, "internal", "It broke.")) : Promise.resolve(RECORDINGS)),
    });
    t.open();
    await t.settle();
    expect(t.text()).toContain("The recordings didn't load");
    // Retry takes focus.
    expect(root!.querySelector(".pill")!.hasAttribute("data-focused")).toBe(true);
    fail = false;
    t.press(root!.querySelector<HTMLElement>(".pill")!);
    await t.settle();
    expect(t.asked.liveRecordings).toBe(2);
    expect(t.el("recent/2")).not.toBeNull();
  });
});

describe("Live TV with channels", () => {
  it("opens on the kept view, Guide at first, and asks nothing of the recordings there", async () => {
    const t = setup({ summary: WITH_CHANNELS });
    t.open();
    await t.settle();
    const tabs = Array.from(document.querySelectorAll(".library-tabs .tab")).map((e) => [e.getAttribute("data-fid"), e.classList.contains("shown")]);
    expect(tabs).toEqual([
      ["tab/guide", true],
      ["tab/channels", false],
      ["tab/recordings", false],
    ]);
    expect(t.el("chip/category")).not.toBeNull();
    expect(t.asked.liveBrowse).toBeGreaterThan(0);
    expect(t.asked.liveRecordings).toBe(0);
  });

  it("keeps Guide or Channels, never Recordings, and opens on the kept one again", async () => {
    const store = memoryStore();
    const t = setup({ summary: WITH_CHANNELS, store });
    t.open();
    await t.settle();
    const groups = t.asked.liveGroups;
    t.press(t.el("tab/channels")!);
    await t.settle();
    expect(store.get(VIEW_KEY)).toBe("channels");
    expect(document.querySelector(".live-cards")).not.toBeNull();
    // From Guide to Channels, the category and its channels stay as they were: nothing is asked again.
    expect(t.asked.liveGroups).toBe(groups);
    t.press(t.el("tab/recordings")!);
    await t.settle();
    expect(store.get(VIEW_KEY)).toBe("channels");
    expect(t.el("recent/2")).not.toBeNull();
    // Shown by its tab: focus stays on the tab.
    expect(t.focused()).toBe("tab/recordings");
    expect(t.el("tab/recordings")!.classList.contains("shown")).toBe(true);
    // Opened again from the rail: the kept view, Channels.
    t.open();
    await t.settle();
    expect(t.el("tab/channels")!.classList.contains("shown")).toBe(true);
    expect(document.querySelector(".live-cards")).not.toBeNull();
    // Back from the player to the same page: the view it was on.
    t.open({ view: "recordings" });
    await t.settle();
    expect(t.el("tab/recordings")!.classList.contains("shown")).toBe(true);
    expect(t.el("recent/2")).not.toBeNull();
  });

  it("goes down from the Recordings tab into its rows", async () => {
    const t = setup({ summary: WITH_CHANNELS });
    t.open();
    await t.settle();
    t.press(t.el("tab/recordings")!);
    await t.settle();
    t.key("down");
    expect(t.focused()).toBe("recent/2");
  });

  it("takes focus in Recordings when what had it went with the channels", async () => {
    const t = setup({ summary: WITH_CHANNELS });
    const channelsGo = async () => {
      act(() => void (t.app.live.value = RECORDINGS_ONLY));
      await t.settle();
      expect(t.el("tab/guide")).toBeNull();
      expect(t.el("recent/2")).not.toBeNull();
    };
    const channelsComeBack = () => act(() => void (t.app.live.value = WITH_CHANNELS));
    // On a tab as they go, from the guide.
    t.open();
    await t.settle();
    act(() => void t.focus.focus(t.el("tab/guide")!));
    await channelsGo();
    expect(t.focused()).toBe("recent/2");
    // On the Recordings tab, its rows showing already.
    channelsComeBack();
    t.open();
    await t.settle();
    t.press(t.el("tab/recordings")!);
    await t.settle();
    expect(t.focused()).toBe("tab/recordings");
    await channelsGo();
    expect(t.focused()).toBe("recent/2");
    // On a recording: it stays there.
    channelsComeBack();
    t.open();
    await t.settle();
    t.press(t.el("tab/recordings")!);
    await t.settle();
    act(() => void t.focus.focus(t.el("recent/4")!));
    await channelsGo();
    expect(t.focused()).toBe("recent/4");
    // In the rail: it keeps it.
    channelsComeBack();
    t.open();
    await t.settle();
    const rail = document.createElement("div");
    rail.innerHTML = '<div data-f="" data-fid="rail/live"></div>';
    document.body.appendChild(rail);
    act(() => t.focus.trap(rail));
    act(() => void t.focus.focus(rail.firstElementChild as HTMLElement));
    await channelsGo();
    expect(t.focused()).toBe("rail/live");
  });

  it("has no Recordings tab until there is one, and leaves the page where it is as it comes", async () => {
    const t = setup({ summary: NO_RECORDINGS });
    t.open();
    await t.settle();
    expect(tabs()).toEqual(["tab/guide", "tab/channels"]);
    act(() => void t.focus.focus(t.el("tab/channels")!));
    act(() => void (t.app.live.value = WITH_CHANNELS));
    await t.settle();
    expect(tabs()).toEqual(["tab/guide", "tab/channels", "tab/recordings"]);
    expect(t.el("tab/guide")!.classList.contains("shown")).toBe(true);
    expect(t.focused()).toBe("tab/channels");
    expect(t.asked.liveRecordings).toBe(0);
  });

  it("goes back to the kept view when the last recording goes while Recordings shows", async () => {
    const store = memoryStore();
    store.set(VIEW_KEY, "channels");
    const t = setup({ summary: WITH_CHANNELS, store });
    const lastGoes = async () => {
      act(() => void (t.app.live.value = NO_RECORDINGS));
      await t.settle();
      expect(tabs()).toEqual(["tab/guide", "tab/channels"]);
      expect(t.el("tab/channels")!.classList.contains("shown")).toBe(true);
      expect(document.querySelector(".live-cards")).not.toBeNull();
      expect(document.querySelector(".live-recordings")).toBeNull();
    };
    const openRecordings = async () => {
      act(() => void (t.app.live.value = WITH_CHANNELS));
      const entry = t.open();
      await t.settle();
      t.press(t.el("tab/recordings")!);
      await t.settle();
      return entry;
    };
    // On its tab, and on a recording: the tab that shows takes focus.
    const entry = await openRecordings();
    expect(t.focused()).toBe("tab/recordings");
    await lastGoes();
    expect(t.focused()).toBe("tab/channels");
    // Recordings again: the tab comes back, the page stays.
    act(() => void (t.app.live.value = WITH_CHANNELS));
    await t.settle();
    expect(t.el("tab/recordings")).not.toBeNull();
    expect(t.el("tab/channels")!.classList.contains("shown")).toBe(true);
    expect(entry.state.view).toBe("channels");
    await openRecordings();
    act(() => void t.focus.focus(t.el("recent/4")!));
    await lastGoes();
    expect(t.focused()).toBe("tab/channels");
    // Back from a player to Recordings that went meanwhile: the kept view.
    t.open({ view: "recordings" });
    await t.settle();
    expect(t.el("tab/channels")!.classList.contains("shown")).toBe(true);
    // In the rail: it keeps focus.
    await openRecordings();
    const rail = document.createElement("div");
    rail.innerHTML = '<div data-f="" data-fid="rail/live"></div>';
    document.body.appendChild(rail);
    act(() => t.focus.trap(rail));
    act(() => void t.focus.focus(rail.firstElementChild as HTMLElement));
    await lastGoes();
    expect(t.focused()).toBe("rail/live");
  });

  it("moves focus to the tab that shows when it was on the Recordings tab, not opened, as it goes", async () => {
    const t = setup({ summary: WITH_CHANNELS });
    t.open();
    await t.settle();
    act(() => void t.focus.focus(t.el("tab/recordings")!));
    act(() => void (t.app.live.value = NO_RECORDINGS));
    await t.settle();
    expect(t.focused()).toBe("tab/guide");
  });

  it("says there are no channels when the last recording goes without any", async () => {
    const t = setup({ summary: RECORDINGS_ONLY, channels: [] });
    t.open();
    await t.settle();
    expect(t.focused()).toBe("recent/2");
    act(() => void (t.app.live.value = { ...RECORDINGS_ONLY, has_recordings: false }));
    await t.settle();
    expect(tabs()).toEqual(["tab/guide", "tab/channels"]);
    expect(t.text()).toContain("No channels yet");
    expect(t.focused()).toBe("tab/guide");
  });

  it("goes to the channel whose number is typed, for OK to watch it", async () => {
    const store = memoryStore();
    store.set(VIEW_KEY, "channels");
    const channels = Array.from({ length: 12 }, (_, i) => ({ ...CHANNELS[0]!, id: i + 1, name: `Ch ${i + 1}`, number: String(i + 1) }));
    const t = setup({ summary: WITH_CHANNELS, store, channels });
    t.open();
    await t.settle();
    act(() => void t.focus.focus(t.el("card/1")!));
    t.key("digit7");
    await act(async () => void (await vi.advanceTimersByTimeAsync(3_000)));
    await t.settle();
    expect(t.focused()).toBe("card/7");
    t.key("ok");
    expect(t.opened).toMatchObject([{ name: "livePlayer", channelId: 7 }]);
  });

  it("shows Recordings, empty, when none plays yet", async () => {
    const t = setup({ summary: WITH_CHANNELS, recordings: () => Promise.resolve([]) });
    t.open();
    await t.settle();
    expect(t.el("tab/recordings")).not.toBeNull();
    t.press(t.el("tab/recordings")!);
    await t.settle();
    expect(t.text()).toContain("Nothing recorded yet");
  });
});
