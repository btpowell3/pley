import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Collection, ItemSummary, Library, LibraryKind, User } from "../../src/api/types";
import type { KeyValue } from "../../src/auth/tokens";
import { t as words } from "../../src/i18n";
import type { Platform } from "../../src/platform";
import { AppState } from "../../src/state";
import { UiContext, type Ui } from "../../src/ui/context";
import { FocusManager } from "../../src/ui/focus";
import { Input } from "../../src/ui/input";
import { CollectionScreen } from "../../src/ui/screens/collections";
import { AppContext } from "../../src/ui/screens/common";
import { collectionCount, LibraryScreen, tabLabel } from "../../src/ui/screens/library";
import { categoryOf, countLabel, libraryIcon } from "../../src/ui/screens/library-data";
import type { Entry, LibraryTab, PageKey } from "../../src/ui/shell/navigator";
import fixture from "../fixtures/library.json";

/** A mixed library's words and icon, its page, and Play on its collections. */

const MIXED = { id: 1, name: "Documentaries", kind: "shows", mixed: true, item_count: 5, scanning: false } as Library;
const SERVER = "http://pley.test";

const title = (id: number, kind: ItemSummary["kind"]): ItemSummary =>
  ({ id, kind, title: `Title ${id}`, sort_title: `Title ${id}`, year: 2001, images: {}, user_state: { watched: false, position_ms: 0 } }) as unknown as ItemSummary;

function memoryStore(): KeyValue {
  const kept = new Map<string, string>();
  return { get: (k) => kept.get(k) ?? null, set: (k, v) => void kept.set(k, v), remove: (k) => void kept.delete(k) };
}

let detach: (() => void) | null = null;
let root: HTMLElement | null = null;

/** The library's page on `tab`, or the page of a collection of `collection`. */
function setup(o: { tab?: LibraryTab; collection?: ItemSummary[] } = {}) {
  document.body.innerHTML = "";
  root = document.createElement("div");
  document.body.appendChild(root);
  const platform = { name: "tizen", clientId: "test", storage: memoryStore() } as unknown as Platform;
  const app = new AppState(platform, () => Promise.reject(new Error("no network in tests")));
  const opened: PageKey[] = [];
  const api = {
    server: SERVER,
    libraryItems: () => Promise.resolve({ total: 2, items: [title(1, "movie"), title(2, "show")] }),
    libraryFilters: () => Promise.resolve({ genres: [], years: [] }),
    collections: () => Promise.resolve({ collections: [] }),
    collectionCategories: () => Promise.resolve({ categories: [] }),
    collection: () => Promise.resolve({ id: 9, library_id: MIXED.id, title: "Coast", item_count: o.collection?.length, poster_url: "", backdrop_url: "", items: o.collection } as unknown as Collection),
    onDeck: (id: number) => Promise.resolve({ item: title(id * 100, "episode") }),
    prefetch: () => Promise.resolve(),
    item: () => Promise.reject(new Error("not asked in tests")),
  };
  (app.api as { value: unknown }).value = api;
  app.server.value = SERVER;
  app.me.value = { id: 1 } as User;
  app.libraries.value = [MIXED];
  const focus = new FocusManager();
  focus.setPage(root);
  const input = new Input(focus);
  detach = input.attach(document);
  const ui = {
    focus,
    input,
    nav: { open: (k: PageKey) => void opened.push(k), pop: () => true },
    api,
    images: { url: (u: string) => u, ready: () => null, isMissing: () => false, is: () => false, load: () => () => undefined },
    toast: () => undefined,
    claim: () => undefined,
    toRail: () => false,
    scale: 1,
    tier: "high",
    reducedMotion: false,
  } as unknown as Ui;
  const entry: Entry = { key: { name: "library", id: MIXED.id, tab: o.tab }, id: 1, memory: null, state: {} };
  act(() =>
    render(
      <AppContext.Provider value={app}>
        <UiContext.Provider value={ui}>{o.collection ? <CollectionScreen entry={entry} id={9} /> : <LibraryScreen entry={entry} id={MIXED.id} tab={o.tab} />}</UiContext.Provider>
      </AppContext.Provider>,
      root!,
    ),
  );
  const settle = () =>
    act(async () => {
      for (let i = 0; i < 12; i++) await Promise.resolve();
      vi.advanceTimersByTime(20);
    });
  const press = async (fid: string) => {
    act(() => void focus.focus(root!.querySelector<HTMLElement>(`[data-fid="${fid}"]`)!));
    act(() => input.dispatch("ok", "down", false));
    act(() => input.dispatch("ok", "up", false));
    await settle();
  };
  const played = () => opened.map((k) => (k as { request: { itemId: number; queue?: unknown } }).request);
  return { settle, press, played };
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

describe("a library's icon and words", () => {
  for (const c of fixture.libraries) {
    it(`${c.kind}, mixed ${c.mixed}`, () => {
      const library = c as { kind: LibraryKind; mixed?: boolean };
      const category = categoryOf(library);
      expect(libraryIcon(library)).toBe(c.icon);
      expect(countLabel(12, category)).toBe(words(`format.counts.${c.titles as "titles"}`, { count: 12 }));
      expect(countLabel(3, category, 12)).toBe(words(`browse.library.countOf.${c.titles as "titles"}`, { shown: 3, count: 12 }));
      if (c.collection) expect(collectionCount({ item_count: 3 } as Collection, category)).toBe(words(`format.counts.${c.collection as "titles"}`, { count: 3 }));
      expect(tabLabel("library", category)).toBe(words(`browse.library.tabs.${c.tab as "library"}`));
    });
  }
});

describe("a mixed library", () => {
  it("has the tabs of other libraries, its Library tab named Titles, and counts titles", async () => {
    const t = setup();
    await t.settle();
    expect(Array.from(root!.querySelectorAll(".library-tabs .tab")).map((x) => x.textContent)).toEqual(["Recommended", "Titles", "Collections"]);
    expect(root!.querySelector(".chips-count")?.textContent).toBe("2 titles");
  });

  it("says how collections come to be, as a movie library does", async () => {
    const t = setup({ tab: "collections" });
    await t.settle();
    expect(root!.textContent).toContain("Movies of the same TMDB collection are grouped here");
  });
});

describe("a mixed library's collection", () => {
  it("plays its movies, a show first or not, and counts titles", async () => {
    const t = setup({ collection: [title(1, "show"), title(2, "movie"), title(3, "movie")] });
    await t.settle();
    expect(root!.textContent).toContain("3 titles");
    await t.press("play");
    expect(t.played()).toEqual([{ itemId: 2, queue: { kind: "collection", id: 9 } }]);
  });

  it("never shuffles into a show while it has movies", async () => {
    const random = vi.spyOn(Math, "random");
    const t = setup({ collection: [title(1, "movie"), title(2, "show"), title(3, "movie")] });
    await t.settle();
    for (const r of [0, 0.4, 0.6, 0.99]) {
      random.mockReturnValue(r);
      await t.press("shuffle");
    }
    random.mockRestore();
    expect(t.played().map((r) => r.itemId)).toEqual([1, 1, 3, 3]);
  });

  it("plays a show's next episode when it holds only shows", async () => {
    const t = setup({ collection: [title(4, "show"), title(5, "show")] });
    await t.settle();
    await t.press("play");
    expect(t.played()).toEqual([{ itemId: 400 }]);
  });
});
