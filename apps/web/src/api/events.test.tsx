import type { ReactNode } from "react";
import { QueryClientProvider, type InfiniteData, type QueryClient } from "@tanstack/react-query";
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { connectionLost, eventsLive } from "@/lib/connection";
import { makeRecording } from "@/test/fixtures";
import { apiError, mockApi, testQueryClient } from "@/test/render";
import { makeDetail, makeRequest, makeRequestList, makeShowDetail, makeSummary, makeTitle } from "@/test/requests";
import { LOST_AFTER_MS, onServerEvent, READING_REFRESH_MS, setReceiver, useServerEvents } from "./events";
import { keys, useActivity } from "./hooks";
import { listKeys } from "./lists";
import { liveKeys } from "./livetv";
import { EVERY_REQUEST, requestKeys, type DiscoverPage, type DiscoverTitle } from "./requests";
import type { Activity, Library, ServerEvent } from "./types";

/** Stands in for the browser's EventSource; tests drive it. */
class FakeEventSource {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;
  static all: FakeEventSource[] = [];

  readyState = FakeEventSource.CONNECTING;
  onopen: (() => void) | null = null;
  onmessage: ((msg: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;

  readonly url: string;

  constructor(url: string) {
    this.url = url;
    FakeEventSource.all.push(this);
  }

  close() {
    this.readyState = FakeEventSource.CLOSED;
  }

  open() {
    this.readyState = FakeEventSource.OPEN;
    this.onopen?.();
  }

  send(event: ServerEvent | string) {
    this.onmessage?.({ data: typeof event === "string" ? event : JSON.stringify(event) });
  }

  /** The server went away: the browser gives up on this connection. */
  fail() {
    this.readyState = FakeEventSource.CLOSED;
    this.onerror?.();
  }
}

const library = (id: number, scanning = false): Library => ({
  id,
  name: `Library ${id}`,
  kind: "movies",
  paths: [],
  item_count: 0,
  created_at: 0,
  scanned_at: null,
  scanning,
});

/** The events of account 1 (`null`: signed out). */
function setup(userId: number | null = 1) {
  const client = testQueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  const hook = renderHook(({ user }) => useServerEvents(user), { wrapper, initialProps: { user: userId } });
  return { client, ...hook, source: () => FakeEventSource.all.at(-1) as FakeEventSource };
}

function invalidated(client: QueryClient, key: readonly unknown[]): boolean {
  return client.getQueryState(key)?.isInvalidated ?? false;
}

beforeEach(() => {
  FakeEventSource.all = [];
  vi.stubGlobal("EventSource", FakeEventSource);
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("useServerEvents", () => {
  it("connects only while signed in, and closes when done", () => {
    const { rerender, unmount, source } = setup(null);
    expect(FakeEventSource.all).toHaveLength(0);

    rerender({ user: 1 });
    expect(source().url).toBe("/api/events");
    unmount();
    expect(source().readyState).toBe(FakeEventSource.CLOSED);
  });

  it("opens another stream for another profile, closing the last one's", () => {
    const { rerender, source } = setup();
    const first = source();
    rerender({ user: 1 });
    expect(FakeEventSource.all).toHaveLength(1);

    rerender({ user: 2 });
    expect(first.readyState).toBe(FakeEventSource.CLOSED);
    expect(FakeEventSource.all).toHaveLength(2);
    expect(source().readyState).toBe(FakeEventSource.CONNECTING);
  });

  it("follows scans", () => {
    const { client, source } = setup();
    client.setQueryData(keys.libraries, [library(1), library(2)]);
    client.setQueryData<Activity>(keys.activity, { scans: [], sessions: [] });

    act(() => source().send({ type: "scan_started", library_id: 1 }));
    expect(client.getQueryData<Library[]>(keys.libraries)?.map((l) => l.scanning)).toEqual([true, false]);
    expect(invalidated(client, keys.activity)).toBe(true);

    act(() => source().send({ type: "scan_progress", library_id: 1, phase: "probing", processed: 3, total: 10 }));
    act(() => source().send({ type: "scan_progress", library_id: 1, phase: "metadata", processed: 7, total: 10 }));
    expect(client.getQueryData<Activity>(keys.activity)?.scans).toEqual([
      expect.objectContaining({ library_id: 1, library_name: "Library 1", phase: "metadata", processed: 7, total: 10 }),
    ]);

    act(() => source().send({ type: "scan_finished", library_id: 1, added: 2, updated: 0, removed: 0 }));
    expect(client.getQueryData<Library[]>(keys.libraries)?.[0]?.scanning).toBe(false);
  });

  it("leaves the activity as fetched, for Home to fetch again once it's due", () => {
    const { client, source } = setup();
    // Nothing fetched it: no scan is made up from what an event says.
    act(() => source().send({ type: "scan_progress", library_id: 1, phase: "probing", processed: 3, total: 10 }));
    expect(client.getQueryData<Activity>(keys.activity)).toBeUndefined();

    // Fetched a while ago, with the first scan of library 1: the events
    // keep what they don't say, and when it was fetched.
    const scan = { library_id: 1, library_name: "Library 1", phase: "probing" as const, processed: 3, total: 10, started_at: 0, first: true, left_secs: 70 };
    client.setQueryData<Activity>(keys.activity, { scans: [scan], sessions: [] }, { updatedAt: 1_000 });
    act(() => source().send({ type: "scan_progress", library_id: 1, phase: "probing", processed: 5, total: 10 }));
    expect(client.getQueryData<Activity>(keys.activity)?.scans).toEqual([{ ...scan, processed: 5 }]);
    // The time left was for reading files, not for fetching details.
    act(() => source().send({ type: "scan_progress", library_id: 1, phase: "metadata", processed: 0, total: 4 }));
    expect(client.getQueryData<Activity>(keys.activity)?.scans).toEqual([{ ...scan, phase: "metadata", processed: 0, total: 4, left_secs: null }]);
    expect(client.getQueryState(keys.activity)?.dataUpdatedAt).toBe(1_000);
    expect(invalidated(client, keys.activity)).toBe(false);

    // A scan it hadn't heard of: the server is asked what it is.
    act(() => source().send({ type: "scan_progress", library_id: 2, phase: "queued", processed: 0, total: 0 }));
    expect(invalidated(client, keys.activity)).toBe(true);
  });

  it("still fetches the activity while a scan's events keep coming, for what they don't say", async () => {
    // Its time left, told once the server has measured the pace.
    let fetches = 0;
    const scan = { library_id: 1, library_name: "Library 1", phase: "probing" as const, processed: 3, total: 100, started_at: 0, first: true };
    mockApi({ "GET /api/activity": (): Activity => ({ scans: [{ ...scan, left_secs: ++fetches > 1 ? 70 : null }], sessions: [] }) });
    const client = testQueryClient();
    const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
    renderHook(
      () => {
        useServerEvents(1);
        return useActivity();
      },
      { wrapper },
    );
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(fetches).toBe(1);
    // An event every 400 ms, for six seconds.
    for (let n = 1; n <= 15; n++) {
      act(() => (FakeEventSource.all.at(-1) as FakeEventSource).send({ type: "scan_progress", library_id: 1, phase: "probing", processed: 3 + n, total: 100 }));
      await act(() => vi.advanceTimersByTimeAsync(400));
    }
    expect(fetches).toBeGreaterThan(1);
    expect(client.getQueryData<Activity>(keys.activity)?.scans[0]?.left_secs).toBe(70);
  });

  it("fetches Home and the library again now and then while its files are read, as their titles go in", () => {
    const { client, source } = setup();
    const fetched = () => {
      client.setQueryData(keys.library(1), library(1, true));
      client.setQueryData(keys.homeHubs, { hubs: [] });
      client.setQueryData(keys.item(5), {});
    };
    fetched();
    const read = (processed: number) => act(() => source().send({ type: "scan_progress", library_id: 1, phase: "probing", processed, total: 100 }));
    read(0);
    read(10);
    expect(invalidated(client, keys.homeHubs)).toBe(false);
    act(() => {
      vi.advanceTimersByTime(READING_REFRESH_MS);
    });
    read(20);
    expect(invalidated(client, keys.homeHubs)).toBe(true);
    expect(invalidated(client, keys.library(1))).toBe(true);
    // Not what a library change refreshes besides.
    expect(invalidated(client, keys.item(5))).toBe(false);

    // Not again until it's due.
    fetched();
    read(30);
    expect(invalidated(client, keys.homeHubs)).toBe(false);
    // Nor for a scan's other phases.
    act(() => {
      vi.advanceTimersByTime(READING_REFRESH_MS);
    });
    act(() => source().send({ type: "scan_progress", library_id: 1, phase: "metadata", processed: 1, total: 100 }));
    expect(invalidated(client, keys.homeHubs)).toBe(false);
  });

  it("refreshes a changed library once per burst", () => {
    const { client, source } = setup();
    client.setQueryData(keys.library(1), library(1));
    client.setQueryData(keys.homeHubs, { hubs: [] });

    act(() => {
      for (let i = 0; i < 20; i++) source().send({ type: "library_changed", library_id: 1 });
    });
    expect(invalidated(client, keys.library(1))).toBe(false);

    act(() => {
      vi.advanceTimersByTime(1500);
    });
    expect(invalidated(client, keys.library(1))).toBe(true);
    expect(invalidated(client, keys.homeHubs)).toBe(true);
  });

  it("refreshes collections, their categories and Home's rows when the libraries changed", () => {
    const { client, source } = setup();
    client.setQueryData(listKeys.categories, { categories: [] });
    client.setQueryData(listKeys.collections(1), { collections: [] });
    client.setQueryData(listKeys.collection(4), { id: 4 });
    client.setQueryData(listKeys.merged([4, 9]), { title: "Christmas" });
    client.setQueryData(listKeys.homeRows, { rows: [] });

    act(() => source().send({ type: "libraries_changed" }));
    expect(invalidated(client, listKeys.categories)).toBe(true);
    expect(invalidated(client, listKeys.collections(1))).toBe(true);
    expect(invalidated(client, listKeys.collection(4))).toBe(true);
    expect(invalidated(client, listKeys.merged([4, 9]))).toBe(true);
    expect(invalidated(client, listKeys.homeRows)).toBe(true);
  });

  it("refreshes a changed library's collection pages and Home's rows with it", () => {
    const { client, source } = setup();
    client.setQueryData(listKeys.collection(4), { id: 4 });
    client.setQueryData(listKeys.merged([4, 9]), { title: "Christmas" });
    client.setQueryData(listKeys.homeRows, { rows: [] });

    act(() => source().send({ type: "library_changed", library_id: 1 }));
    act(() => {
      vi.advanceTimersByTime(1500);
    });
    expect(invalidated(client, listKeys.collection(4))).toBe(true);
    expect(invalidated(client, listKeys.merged([4, 9]))).toBe(true);
    expect(invalidated(client, listKeys.homeRows)).toBe(true);
  });

  it("refreshes everything after a reconnect, not on the first connection", () => {
    const { client, source } = setup();
    client.setQueryData(keys.item(5), { id: 5 });

    act(() => source().open());
    expect(invalidated(client, keys.item(5))).toBe(false);

    act(() => source().open());
    expect(invalidated(client, keys.item(5))).toBe(true);
  });

  it("says the server is out of reach when it stays away, and stops once it is back", async () => {
    const health = vi.fn(() => Promise.reject(new TypeError("Failed to fetch")));
    vi.stubGlobal("fetch", health);
    const { source } = setup();
    act(() => source().open());

    act(() => source().fail());
    act(() => {
      vi.advanceTimersByTime(LOST_AFTER_MS - 1);
    });
    expect(connectionLost()).toBe(false);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    await vi.waitFor(() => expect(connectionLost()).toBe(true));
    expect(health).toHaveBeenCalledWith("/api/health", expect.anything());

    act(() => {
      vi.advanceTimersByTime(30_000);
    });
    act(() => source().open());
    expect(connectionLost()).toBe(false);
  });

  it("doesn't say so for a stream the server refuses while it answers", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response("ok"))));
    const { source } = setup();

    act(() => source().fail());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(LOST_AFTER_MS);
    });
    expect(connectionLost()).toBe(false);
  });

  it("reconnects after the server goes away, waiting longer each time", () => {
    const { source } = setup();

    act(() => source().fail());
    act(() => {
      vi.advanceTimersByTime(1_999);
    });
    expect(FakeEventSource.all).toHaveLength(1);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(FakeEventSource.all).toHaveLength(2);

    act(() => source().fail());
    act(() => {
      vi.advanceTimersByTime(3_999);
    });
    expect(FakeEventSource.all).toHaveLength(2);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(FakeEventSource.all).toHaveLength(3);
  });

  it("closes the stream as the page is left, and opens it again, caught up, if the page is shown again", () => {
    const { client, source } = setup();
    client.setQueryData(keys.item(5), { id: 5 });
    const first = source();
    act(() => first.open());

    // The browser may keep the page, to show again on Back.
    act(() => {
      window.dispatchEvent(new Event("pagehide"));
    });
    expect(first.readyState).toBe(FakeEventSource.CLOSED);
    expect(FakeEventSource.all).toHaveLength(1);
    // Without its stream, a page asks again now and then.
    expect(eventsLive()).toBe(false);

    act(() => {
      window.dispatchEvent(new Event("pageshow"));
    });
    expect(FakeEventSource.all).toHaveLength(2);
    expect(source().url).toBe("/api/events");
    expect(invalidated(client, keys.item(5))).toBe(false);
    act(() => source().open());
    expect(invalidated(client, keys.item(5))).toBe(true);
    expect(eventsLive()).toBe(true);
  });

  it("catches up a page that was left before its stream first opened", () => {
    const { client, source } = setup();
    client.setQueryData(keys.item(5), { id: 5 });

    act(() => {
      window.dispatchEvent(new Event("pagehide"));
      window.dispatchEvent(new Event("pageshow"));
    });
    act(() => source().open());
    expect(invalidated(client, keys.item(5))).toBe(true);
  });

  it("opens one stream when the page is shown while a reconnect is waiting", () => {
    const { source } = setup();
    act(() => source().fail());
    expect(FakeEventSource.all).toHaveLength(1);

    act(() => {
      window.dispatchEvent(new Event("pageshow"));
    });
    expect(FakeEventSource.all).toHaveLength(2);
    act(() => {
      vi.advanceTimersByTime(30_000);
    });
    expect(FakeEventSource.all).toHaveLength(2);
  });

  it("says the server is out of reach on a page shown again while it is away", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new TypeError("Failed to fetch"))));
    const { source } = setup();
    act(() => source().open());
    // Left a moment after the stream dropped, before the page said so.
    act(() => source().fail());
    act(() => {
      window.dispatchEvent(new Event("pagehide"));
      window.dispatchEvent(new Event("pageshow"));
    });

    act(() => source().fail());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(LOST_AFTER_MS);
    });
    await vi.waitFor(() => expect(connectionLost()).toBe(true));
  });

  it("opens again as a receiver of casts on a page shown again", () => {
    const { source } = setup();
    act(() => source().open());
    act(() => setReceiver("receiver=desktop-1&casts=item"));

    act(() => {
      window.dispatchEvent(new Event("pagehide"));
    });
    expect(source().readyState).toBe(FakeEventSource.CLOSED);
    // Taking casts or no longer while it is away opens nothing.
    const count = FakeEventSource.all.length;
    act(() => setReceiver("receiver=desktop-1&casts=item,live"));
    expect(FakeEventSource.all).toHaveLength(count);

    act(() => {
      window.dispatchEvent(new Event("pageshow"));
    });
    expect(source().url).toBe("/api/events?receiver=desktop-1&casts=item,live");
    act(() => setReceiver(null));
  });

  it("keeps the one stream when the page is first shown", () => {
    const { source } = setup();
    act(() => source().open());

    act(() => {
      window.dispatchEvent(new Event("pageshow"));
    });
    expect(FakeEventSource.all).toHaveLength(1);
    expect(source().readyState).toBe(FakeEventSource.OPEN);
  });

  it("neither reconnects nor says the server is out of reach from a page that was left", async () => {
    const health = vi.fn(() => Promise.reject(new TypeError("Failed to fetch")));
    vi.stubGlobal("fetch", health);
    const { source, unmount } = setup();
    act(() => source().open());
    act(() => source().fail());

    act(() => {
      window.dispatchEvent(new Event("pagehide"));
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(FakeEventSource.all).toHaveLength(1);
    expect(health).not.toHaveBeenCalled();
    expect(connectionLost()).toBe(false);

    // Signed out since: a page shown again opens nothing.
    unmount();
    act(() => {
      window.dispatchEvent(new Event("pageshow"));
    });
    expect(FakeEventSource.all).toHaveLength(1);
  });

  it("refreshes the user's own sessions and devices, for the remote, as sessions change or stop", () => {
    const { client, source } = setup();
    client.setQueryData(keys.sessions, []);
    client.setQueryData(keys.remoteDevices, []);
    client.setQueryData(keys.activity, { scans: [], sessions: [] });

    // A device that takes casts coming or going says so too.
    act(() => source().send({ type: "sessions_changed" }));
    expect(invalidated(client, keys.sessions)).toBe(true);
    expect(invalidated(client, keys.remoteDevices)).toBe(true);
    expect(invalidated(client, keys.activity)).toBe(true);

    client.setQueryData(keys.sessions, []);
    act(() => source().send({ type: "session_stopped", session_id: "s1", message: null, by_admin: false }));
    expect(invalidated(client, keys.sessions)).toBe(true);

    // A command is for the player: nothing to fetch.
    client.setQueryData(keys.sessions, []);
    act(() =>
      source().send({ type: "player_command", session_id: "s1", command: "pause", position_ms: null, offset_ms: null, stream_index: null }),
    );
    expect(invalidated(client, keys.sessions)).toBe(false);
  });

  it("refreshes My List when it changed on another device", () => {
    const { client, source } = setup();
    client.setQueryData(keys.watchlist, { items: [] });
    client.setQueryData(keys.homeHubs, { hubs: [] });
    client.setQueryData(keys.item(5), { id: 5 });

    act(() => source().send({ type: "watchlist_changed" }));
    expect(invalidated(client, keys.watchlist)).toBe(true);
    expect(invalidated(client, keys.homeHubs)).toBe(true);
    expect(invalidated(client, keys.item(5))).toBe(true);
  });

  it("refreshes Home and the items when watch state changed, after a moment", () => {
    const { client, source } = setup();
    client.setQueryData(keys.homeHubs, { hubs: [] });
    client.setQueryData(keys.libraryHubs(1), { hubs: [] });
    client.setQueryData(keys.watchlist, { items: [] });
    client.setQueryData(keys.item(5), { id: 5 });
    client.setQueryData(keys.children(4), { items: [] });
    client.setQueryData(keys.item(9), { id: 9 });

    act(() => source().send({ type: "user_state_changed", item_ids: [5, 4, 3], children: false }));
    act(() => {
      vi.advanceTimersByTime(299);
    });
    expect(invalidated(client, keys.homeHubs)).toBe(false);

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(invalidated(client, keys.homeHubs)).toBe(true);
    expect(invalidated(client, keys.libraryHubs(1))).toBe(true);
    expect(invalidated(client, keys.watchlist)).toBe(true);
    expect(invalidated(client, keys.item(5))).toBe(true);
    // The season's episodes.
    expect(invalidated(client, keys.children(4))).toBe(true);
    expect(invalidated(client, keys.item(9))).toBe(false);
  });

  it("refreshes every item when what is under one changed", () => {
    const { client, source } = setup();
    client.setQueryData(keys.item(9), { id: 9 });

    act(() => source().send({ type: "user_state_changed", item_ids: [3], children: true }));
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(invalidated(client, keys.item(9))).toBe(true);
  });

  it("refreshes Live TV's recordings when one of them was watched", () => {
    const { client, source } = setup();
    client.setQueryData(liveKeys.recordings, [makeRecording({ state: "done", item_id: 12 }), makeRecording({ id: 2 })]);
    client.setQueryData(liveKeys.rules, []);

    act(() => source().send({ type: "user_state_changed", item_ids: [5], children: false }));
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(invalidated(client, liveKeys.recordings)).toBe(false);

    // On a TV, say, and heard with its library's change, as when a play ends.
    act(() => {
      source().send({ type: "user_state_changed", item_ids: [12], children: false });
      source().send({ type: "library_changed", library_id: 9 });
    });
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(invalidated(client, liveKeys.recordings)).toBe(true);
    expect(invalidated(client, liveKeys.rules)).toBe(false);
  });

  it("leaves alone what was fetched since the change was heard", () => {
    const { client, source } = setup();
    client.setQueryData(keys.homeHubs, { hubs: [] });
    client.setQueryData(keys.item(5), { id: 5 });

    act(() => source().send({ type: "user_state_changed", item_ids: [5], children: false }));
    act(() => {
      vi.advanceTimersByTime(100);
    });
    // This page made the change and fetched Home again already.
    client.setQueryData(keys.homeHubs, { hubs: [] });
    act(() => {
      vi.advanceTimersByTime(200);
    });
    expect(invalidated(client, keys.homeHubs)).toBe(false);
    expect(invalidated(client, keys.item(5))).toBe(true);
  });

  it("refreshes the recordings, and whether there are any, when they changed", () => {
    const { client, source } = setup();
    client.setQueryData(liveKeys.summary, { has_recordings: false });
    client.setQueryData(liveKeys.recordings, []);
    client.setQueryData(liveKeys.groups, { groups: [] });

    act(() => source().send({ type: "live_recordings_changed" }));
    expect(invalidated(client, liveKeys.summary)).toBe(true);
    expect(invalidated(client, liveKeys.recordings)).toBe(true);
    expect(invalidated(client, liveKeys.groups)).toBe(false);
  });

  it("refreshes a library change heard with a watch state change once, at once", () => {
    const { client, source } = setup();
    client.setQueryData(keys.library(1), library(1));
    client.setQueryData(keys.homeHubs, { hubs: [] });

    // A play that ends: its watch state, and its library's change.
    act(() => {
      source().send({ type: "user_state_changed", item_ids: [5], children: false });
      source().send({ type: "library_changed", library_id: 1 });
    });
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(invalidated(client, keys.library(1))).toBe(true);
    expect(invalidated(client, keys.homeHubs)).toBe(true);

    // Fetched again: the library's flush doesn't come a second time.
    client.setQueryData(keys.library(1), library(1));
    client.setQueryData(keys.homeHubs, { hubs: [] });
    act(() => {
      vi.advanceTimersByTime(1500);
    });
    expect(invalidated(client, keys.library(1))).toBe(false);
    expect(invalidated(client, keys.homeHubs)).toBe(false);
  });

  describe("requests", () => {
    const list = requestKeys.list(EVERY_REQUEST, 50);
    const row = (titles: DiscoverTitle[]): InfiniteData<DiscoverPage> => ({
      pages: [{ page: 1, total_pages: 1, results: titles }],
      pageParams: [1],
    });
    const rowTitle = (client: QueryClient, tmdbId: number) =>
      client.getQueryData<InfiniteData<DiscoverPage>>(requestKeys.discover("trending"))?.pages[0]?.results.find((t) => t.tmdb_id === tmdbId);

    it("refreshes the count once a burst is over, and what shows the request a moment after", () => {
      mockApi({});
      const { client, source } = setup();
      client.setQueryData(requestKeys.summary, makeSummary());
      client.setQueryData(requestKeys.title("movie", 603), makeDetail());
      client.setQueryData(requestKeys.title("movie", 604), makeDetail({ tmdb_id: 604 }));
      client.setQueryData(list, { pages: [makeRequestList([])], pageParams: [0] });
      client.setQueryData(requestKeys.discover("trending"), row([makeTitle({ tmdb_id: 604 })]));

      act(() => {
        for (let i = 0; i < 5; i++) source().send({ type: "requests_changed", request_id: 7, kind: "movie", tmdb_id: 603 });
      });
      act(() => {
        vi.advanceTimersByTime(300);
      });
      expect(invalidated(client, requestKeys.title("movie", 603))).toBe(true);
      expect(invalidated(client, list)).toBe(true);
      expect(invalidated(client, requestKeys.title("movie", 604))).toBe(false);
      // TMDB's rows are never fetched again for it.
      expect(invalidated(client, requestKeys.discover("trending"))).toBe(false);
      expect(invalidated(client, requestKeys.summary)).toBe(false);

      act(() => {
        vi.advanceTimersByTime(700);
      });
      expect(invalidated(client, requestKeys.summary)).toBe(true);
    });

    it("changes the badge of a title shown in a row from its request as it is now", async () => {
      const requests = mockApi({
        "GET /api/requests/7": () => makeRequest({ id: 7, status: "declined", mine: true }),
        "GET /api/requests/8": () => apiError(404, "not_found", "no such request"),
        "GET /api/discover/movie/604": () => makeDetail({ tmdb_id: 604 }),
      });
      const { client, source } = setup();
      client.setQueryData(
        requestKeys.discover("trending"),
        row([makeTitle({ tmdb_id: 603, status: "requested", request_id: 7 }), makeTitle({ tmdb_id: 604, status: "requested", request_id: 8 })]),
      );

      act(() => {
        source().send({ type: "requests_changed", request_id: 7, kind: "movie", tmdb_id: 603 });
        source().send({ type: "requests_changed", request_id: 8, kind: "movie", tmdb_id: 604 });
        // Not shown: nothing to ask about.
        source().send({ type: "requests_changed", request_id: 9, kind: "movie", tmdb_id: 605 });
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      await vi.waitFor(() => expect(rowTitle(client, 603)?.status).toBe("declined"));
      // One it no longer sees: its title's details say how it stands.
      await vi.waitFor(() => expect(rowTitle(client, 604)).toMatchObject({ status: "none", request_id: null }));
      expect(requests.map((r) => r.path)).toEqual(["/api/requests/7", "/api/requests/8", "/api/discover/movie/604"]);
    });

    it("keeps a title requested when a request it no longer follows stands for others", async () => {
      mockApi({
        "GET /api/requests/8": () => apiError(404, "not_found", "no such request"),
        "GET /api/discover/movie/604": () => makeDetail({ tmdb_id: 604, status: "requested", request_id: null }),
      });
      const { client, source } = setup();
      client.setQueryData(requestKeys.discover("trending"), row([makeTitle({ tmdb_id: 604, status: "requested", request_id: 8 })]));
      act(() => source().send({ type: "requests_changed", request_id: 8, kind: "movie", tmdb_id: 604 }));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      await vi.waitFor(() => expect(rowTitle(client, 604)).toMatchObject({ status: "requested", request_id: null }));
    });

    it("puts a show whose request is ready in the library only where all of it is", async () => {
      const ready = makeRequest({ id: 7, kind: "show", tmdb_id: 1399, seasons: [1], status: "available", stage: "available", item_id: 12 });
      const requests = mockApi({
        "GET /api/requests/7": () => ready,
        // Season 2 aired, and no one asked for it.
        "GET /api/discover/show/1399": () => makeShowDetail({ status: "partial", item_id: 12 }),
      });
      const { client, source } = setup();
      const show = makeTitle({ kind: "show", tmdb_id: 1399, status: "requested", request_id: 7 });
      client.setQueryData(requestKeys.discover("trending"), row([show]));
      act(() =>
        source().send({
          type: "request_available",
          request_id: 7,
          title: "Dark",
          kind: "show",
          tmdb_id: 1399,
          item_id: 12,
          poster_url: null,
          seasons: [1],
          complete: true,
        }),
      );
      expect(rowTitle(client, 1399)?.status).toBe("requested");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      await vi.waitFor(() => expect(requests.map((r) => r.path)).toContain("/api/discover/show/1399"));
      await vi.waitFor(() => expect(rowTitle(client, 1399)).toMatchObject({ status: "partial", item_id: 12, request_id: null }));
    });

    it("puts a title that became available in the library at once", () => {
      mockApi({});
      const { client, source } = setup();
      client.setQueryData(requestKeys.discover("trending"), row([makeTitle({ tmdb_id: 603, status: "requested", request_id: 7 })]));
      act(() =>
        source().send({
          type: "request_available",
          request_id: 7,
          title: "The Matrix",
          kind: "movie",
          tmdb_id: 603,
          item_id: 12,
          poster_url: null,
          seasons: null,
          complete: true,
        }),
      );
      expect(rowTitle(client, 603)).toMatchObject({ status: "library", item_id: 12 });
    });

    it("refreshes every list and page when many changed, and Discover's rows only when next shown", () => {
      const { client, source } = setup();
      client.setQueryData(requestKeys.title("movie", 603), makeDetail());
      client.setQueryData(requestKeys.discover("trending"), row([makeTitle()]));
      act(() => source().send({ type: "requests_changed", request_id: null, kind: null, tmdb_id: null }));
      act(() => {
        vi.advanceTimersByTime(300);
      });
      expect(invalidated(client, requestKeys.title("movie", 603))).toBe(true);
      expect(invalidated(client, requestKeys.discover("trending"))).toBe(true);
    });

    it("refreshes what each page offers when the settings changed", () => {
      const { client, source } = setup();
      client.setQueryData(requestKeys.summary, makeSummary());
      client.setQueryData(requestKeys.title("movie", 603), makeDetail());
      client.setQueryData(requestKeys.options, { radarr: null, sonarr: null });
      act(() => source().send({ type: "requests_settings_changed" }));
      expect(invalidated(client, requestKeys.title("movie", 603))).toBe(true);
      expect(invalidated(client, requestKeys.options)).toBe(true);
      act(() => {
        vi.advanceTimersByTime(1000);
      });
      expect(invalidated(client, requestKeys.summary)).toBe(true);
    });

    it("refreshes requests after a reconnect, leaving Discover's rows for when they're next shown", () => {
      const { client, source } = setup();
      act(() => source().open());
      client.setQueryData(requestKeys.summary, makeSummary());
      client.setQueryData(requestKeys.discover("trending"), row([makeTitle()]));
      act(() => source().open());
      expect(invalidated(client, requestKeys.summary)).toBe(true);
      expect(invalidated(client, requestKeys.discover("trending"))).toBe(true);
    });

    it("says whether the stream is open, so what shows requests knows to ask again by itself", () => {
      const { client, source } = setup();
      client.setQueryData(requestKeys.summary, makeSummary());
      act(() => source().open());
      expect(eventsLive()).toBe(true);
      act(() => source().fail());
      expect(eventsLive()).toBe(false);
      expect(invalidated(client, requestKeys.summary)).toBe(true);
    });
  });

  it("passes events on to whoever listens", () => {
    const { source } = setup();
    const heard: ServerEvent[] = [];
    const stop = onServerEvent((ev) => heard.push(ev));
    const stopped: ServerEvent = { type: "session_stopped", session_id: "s1", message: "Bye", by_admin: true };

    act(() => source().send(stopped));
    stop();
    act(() => source().send({ type: "sessions_changed" }));
    expect(heard).toEqual([stopped]);
  });

  it("opens again as a receiver of casts, and as a plain stream once it takes none", () => {
    const { source } = setup();
    act(() => source().open());
    expect(source().url).toBe("/api/events");
    const plain = source();

    act(() => setReceiver("receiver=desktop-1&casts=item"));
    expect(plain.readyState).toBe(FakeEventSource.CLOSED);
    expect(source().url).toBe("/api/events?receiver=desktop-1&casts=item");
    // The same again opens nothing.
    const count = FakeEventSource.all.length;
    act(() => setReceiver("receiver=desktop-1&casts=item"));
    expect(FakeEventSource.all).toHaveLength(count);

    act(() => setReceiver(null));
    expect(source().url).toBe("/api/events");
  });

  it("ignores events it can't read", () => {
    const { client, source } = setup();
    client.setQueryData(keys.libraries, [library(1)]);
    act(() => source().send("{not json"));
    act(() => source().send(JSON.stringify({ type: "something_new" })));
    expect(client.getQueryData<Library[]>(keys.libraries)).toEqual([library(1)]);
  });
});
