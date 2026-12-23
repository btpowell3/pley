import { useEffect } from "react";
import { Route, Routes, useLocation } from "react-router";
import { act, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ServerEvent } from "@/api/types";
import { RequireAuth, useAuth } from "@/auth";
import { castOf, receiverId, receiverQuery } from "@/lib/castReceiver";
import { endSession } from "@/lib/progress";
import { playUrl } from "@/lib/usePlayItem";
import { itemUrl } from "@/lib/urls";
import { makeItem } from "@/test/fixtures";
import { apiError, LocationDisplay, mockApi, renderWithProviders, testUser, type FakeRequest } from "@/test/render";
import { CastReceiver } from "./CastReceiver";

// The stream's events, sent by the tests; what the receiver asks of it, recorded.
const events = vi.hoisted(() => ({ listeners: new Set<(ev: ServerEvent) => void>(), receiver: vi.fn<(q: string | null) => void>() }));
vi.mock("@/api/events", async (original) => ({
  ...(await original<typeof import("@/api/events")>()),
  onServerEvent: (listener: (ev: ServerEvent) => void) => {
    events.listeners.add(listener);
    return () => events.listeners.delete(listener);
  },
  setReceiver: events.receiver,
}));

const send = (ev: ServerEvent) => act(() => events.listeners.forEach((l) => l(ev)));
const desktop = (on: boolean) => {
  (window as { __PLEY_APP__?: string }).__PLEY_APP__ = on ? "desktop" : undefined;
};

function cast(overrides: Partial<Extract<ServerEvent, { type: "cast" }>>): ServerEvent {
  return {
    type: "cast",
    receiver_id: receiverId(),
    item_id: null,
    playlist_id: null,
    channel_id: null,
    start_ms: null,
    shuffle: false,
    audio_index: null,
    subtitle_index: null,
    from: "Phone",
    ...overrides,
  };
}

/** A film the user is a minute and a half into, a channel, an album with a track, and a show with nothing next. */
function serve(live = false) {
  return mockApi(handlers(live));
}

function handlers(live = false): Parameters<typeof mockApi>[0] {
  const film = { ...makeItem({ id: 5, kind: "movie", title: "Test Film" }), files: [], user_state: { position_ms: 90_000, watched: false, play_count: 0 } };
  return {
    "GET /api/live": () => ({ available: live, allowed: live, channels: live ? 1 : 0, sources: 0, recent: [] }),
    "GET /api/items/5": () => film,
    "GET /api/items/7": () => ({ ...makeItem({ id: 7, kind: "album", title: "Test Album" }), files: [] }),
    "GET /api/items/7/children": () => ({ items: [makeItem({ id: 8, kind: "track", title: "Test Track", parent_id: 7 })] }),
    "GET /api/items/9": () => ({ ...makeItem({ id: 9, kind: "show", title: "Test Show" }), files: [] }),
    "GET /api/items/9/on-deck": () => ({ item: null }),
    "GET /api/live/channels/3": () => ({ id: 3, source_id: 1, source_uid: "abc", name: "One", number: "1", group: "", logo: null, favorite: false, has_guide: false, now: null, next: null }),
  };
}

/** Whether the page was opened by a cast (`castState`). */
function CastShown() {
  return <div data-testid="cast">{castOf(useLocation().state) === null ? "no" : "yes"}</div>;
}

function show(route = "/") {
  return renderWithProviders(
    <>
      <CastReceiver />
      <LocationDisplay />
      <CastShown />
    </>,
    { route },
  );
}

const settle = () => act(() => new Promise((r) => setTimeout(r, 20)));

beforeEach(() => {
  events.listeners.clear();
  events.receiver.mockClear();
});
afterEach(() => {
  desktop(false);
  vi.unstubAllGlobals();
});

describe("CastReceiver", () => {
  it("in a browser, takes no casts", async () => {
    serve();
    show();
    send(cast({ item_id: 5 }));
    await settle();
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/$/);
    expect(events.receiver).not.toHaveBeenCalled();
  });

  it("in the desktop app, is a receiver, of channels while the user has Live TV", async () => {
    desktop(true);
    serve(true);
    const { unmount } = show();
    await waitFor(() => expect(events.receiver).toHaveBeenLastCalledWith(receiverQuery(true)));
    unmount();
    expect(events.receiver).toHaveBeenLastCalledWith(null);
  });

  it("plays a film where the remote said, with the tracks picked there, and says where it came from", async () => {
    desktop(true);
    serve();
    show();
    send(cast({ item_id: 5, start_ms: 60_000, audio_index: 2, subtitle_index: -1 }));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(playUrl(5, { startMs: 60_000, audio: 2, sub: -1 })));
    expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
    // So the player starts again there, though it plays that film already.
    expect(screen.getByTestId("cast")).toHaveTextContent("yes");
  });

  it("leaves a player for music, which would play under its video", async () => {
    desktop(true);
    serve();
    show(playUrl(5));
    send(cast({ item_id: 7 }));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(itemUrl(7)));
    expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
  });

  it("plays music where it is on other pages", async () => {
    desktop(true);
    serve();
    show("/search");
    send(cast({ item_id: 7 }));
    expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/search$/);
  });

  it("says why nothing plays, and not where it came from", async () => {
    desktop(true);
    serve();
    show();
    send(cast({ item_id: 9 }));
    expect(await screen.findByText("Nothing to play yet")).toBeInTheDocument();
    await settle();
    expect(screen.queryByText("Playing from Phone")).not.toBeInTheDocument();
  });

  it("plays a film from where its own Play would, without a place", async () => {
    desktop(true);
    serve();
    show();
    send(cast({ item_id: 5, from: null }));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(playUrl(5, { startMs: 90_000 })));
    expect(await screen.findByText("Playing from another device")).toBeInTheDocument();
  });

  it("tunes a channel", async () => {
    desktop(true);
    serve(true);
    show();
    send(cast({ channel_id: 3 }));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/live/abc/3"));
  });

  it("leaves another device's casts, and any while a profile is chosen", async () => {
    desktop(true);
    serve();
    show("/profiles");
    send(cast({ item_id: 5 }));
    send(cast({ item_id: 5, receiver_id: "tv-1" }));
    send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));
    await settle();
    expect(screen.getByTestId("location")).toHaveTextContent("/profiles");
  });

  describe("from another profile of the household", () => {
    const server = { name: "pley", version: "1.0.0", setup_required: false };
    const sam = { ...testUser, id: 2, name: "Sam" };

    /**
     * The app as it runs at `route`: signed in as `testUser`, the profile switching to Sam's with a ticket
     * `switchAnswer` takes; `more`, the server's other answers.
     */
    function app(switchAnswer: (req: FakeRequest) => unknown = () => ({ user: sam }), route = "/", more: Parameters<typeof mockApi>[0] = {}) {
      let me = testUser;
      const requests = mockApi({
        ...handlers(),
        "GET /api/server": () => server,
        "GET /api/auth/me": () => me,
        "POST /api/auth/switch": (req) => {
          const answer = switchAnswer(req);
          if (!(answer instanceof Response)) me = sam;
          return answer;
        },
        ...more,
      });
      renderWithProviders(
        <>
          <Routes>
            <Route element={<RequireAuth />}>
              <Route path="play/:id" element={<Player />} />
              <Route path="*" element={<Signed />} />
            </Route>
          </Routes>
          <LocationDisplay />
        </>,
        { route },
      );
      return requests;
    }

    /** Who the app is signed in as. */
    function Signed() {
      return <p>Signed in as {useAuth().name}</p>;
    }

    /** A film's player, which ends its session as it closes, as the app's players do. */
    function Player() {
      const name = useAuth().name;
      useEffect(
        () => () => {
          void endSession(5, { session_id: "s1", duration_ms: 600_000 }, 30_000, true);
        },
        [],
      );
      return <p>Playing as {name}</p>;
    }

    beforeEach(() => {
      // No event stream: the tests send the events.
      vi.stubGlobal("EventSource", undefined);
      desktop(true);
      // The music player's element, closed before a switch.
      vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
      vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
    });
    afterEach(() => {
      vi.restoreAllMocks();
    });

    it("switches to the caster's profile with the cast's ticket, then plays it, once", async () => {
      const requests = app();
      await screen.findByText("Signed in as Admin");
      send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));

      // Shown for a moment: the player takes its place as soon as the film is fetched.
      await screen.findByText("Signed in as Sam");
      await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(playUrl(5, { startMs: 90_000 })));
      expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
      await settle();
      expect(requests.filter((r) => r.path === "/api/auth/switch").map((r) => r.body)).toEqual([{ user_id: 2, ticket: "t1" }]);
      // Fetched as Sam, after the switch, and played the once.
      const switched = requests.findIndex((r) => r.path === "/api/auth/switch");
      expect(requests.map((r, i) => [r.path, i > switched])).toContainEqual(["/api/items/5", true]);
      expect(requests.filter((r) => r.path === "/api/items/5")).toHaveLength(1);
      expect(screen.getAllByText("Playing from Phone")).toHaveLength(1);
    });

    it("says so when the switch didn't go through, and plays nothing", async () => {
      const requests = app(() => apiError(403, "ticket_spent", "this cast's switch has expired or was used: cast again"));
      await screen.findByText("Signed in as Admin");
      send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));

      expect(await screen.findByText("Couldn't switch to the remote's profile")).toBeInTheDocument();
      await settle();
      expect(screen.getByText("Signed in as Admin")).toBeInTheDocument();
      expect(screen.getByTestId("location")).toHaveTextContent(/^\/$/);
      expect(requests.filter((r) => r.path === "/api/items/5")).toHaveLength(0);
    });

    it("closes the player first, and switches once its last report, as the profile that played, is answered", async () => {
      let answer: (value: void) => void = () => undefined;
      const answered = new Promise<void>((resolve) => (answer = resolve));
      const requests = app(undefined, playUrl(5), {
        "POST /api/items/5/progress": () => answered,
        "DELETE /api/playback/s1": () => undefined,
      });
      await screen.findByText("Playing as Admin");
      send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));

      await waitFor(() => expect(requests.map((r) => r.path)).toContain("/api/items/5/progress"));
      await settle();
      // Sent, not answered yet: no switch.
      expect(requests.filter((r) => r.path === "/api/auth/switch")).toHaveLength(0);
      expect(requests.find((r) => r.path === "/api/items/5/progress")?.body).toMatchObject({ state: "stopped", session_id: "s1" });

      act(() => answer());
      expect(await screen.findByText("Playing as Sam")).toBeInTheDocument();
      const paths = requests.map((r) => r.path);
      expect(paths.indexOf("/api/items/5/progress")).toBeLessThan(paths.indexOf("/api/auth/switch"));
      expect(paths.indexOf("/api/playback/s1")).toBeLessThan(paths.indexOf("/api/auth/switch"));
      expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
    });

    it("drops the casts heard while what played ends, which would play as the profile it leaves", async () => {
      let answer: (value: void) => void = () => undefined;
      const answered = new Promise<void>((resolve) => (answer = resolve));
      const requests = app(undefined, playUrl(5), {
        "POST /api/items/5/progress": () => answered,
        "DELETE /api/playback/s1": () => undefined,
      });
      await screen.findByText("Playing as Admin");
      send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));
      await waitFor(() => expect(requests.map((r) => r.path)).toContain("/api/items/5/progress"));

      send(cast({ item_id: 9, profile_id: testUser.id }));
      send(cast({ item_id: 9, profile_id: 2, switch_ticket: "t2" }));
      await settle();
      expect(requests.filter((r) => r.path.startsWith("/api/items/9"))).toHaveLength(0);
      expect(screen.getByTestId("location")).toHaveTextContent(/^\/$/);

      act(() => answer());
      expect(await screen.findByText("Playing as Sam")).toBeInTheDocument();
      expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
      await settle();
      expect(requests.filter((r) => r.path === "/api/auth/switch").map((r) => r.body)).toEqual([{ user_id: 2, ticket: "t1" }]);
      expect(requests.filter((r) => r.path.startsWith("/api/items/9"))).toHaveLength(0);
    });

    it("drops every other cast until the switch is done, with one switch at a time, then takes casts as usual", async () => {
      let answer: (value: void) => void = () => undefined;
      const answered = new Promise<void>((resolve) => (answer = resolve));
      const requests = app(() => answered.then(() => ({ user: sam })));
      await screen.findByText("Signed in as Admin");
      send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));
      await waitFor(() => expect(requests.map((r) => r.path)).toContain("/api/auth/switch"));

      send(cast({ item_id: 9, profile_id: testUser.id }));
      send(cast({ item_id: 9, profile_id: 2, switch_ticket: "t2" }));
      send(cast({ item_id: 9, profile_id: 3, switch_ticket: "t3" }));
      await settle();
      expect(requests.filter((r) => r.path === "/api/auth/switch")).toHaveLength(1);
      expect(requests.filter((r) => r.path.startsWith("/api/items/9"))).toHaveLength(0);

      act(() => answer());
      await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(playUrl(5, { startMs: 90_000 })));
      expect(await screen.findByText("Playing as Sam")).toBeInTheDocument();
      expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
      expect(requests.filter((r) => r.path === "/api/auth/switch").map((r) => r.body)).toEqual([{ user_id: 2, ticket: "t1" }]);

      // Switched, a cast from the profile it is on now plays as any would.
      send(cast({ item_id: 9, profile_id: sam.id }));
      expect(await screen.findByText("Nothing to play yet")).toBeInTheDocument();
      expect(requests.filter((r) => r.path === "/api/auth/switch")).toHaveLength(1);
    });

    it("switches after 5 seconds without the last reports, and drops what would go after, as the new profile", async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      let answer: (value: void) => void = () => undefined;
      const unanswered = new Promise<void>((resolve) => (answer = resolve));
      try {
        const requests = app(
          () => {
            // A report a player sends while the switch is under way: held back, not sent.
            void endSession(5, { session_id: "s2", duration_ms: 600_000 }, 1_000);
            return { user: sam };
          },
          playUrl(5),
          {
            "POST /api/items/5/progress": () => unanswered,
            "DELETE /api/playback/s1": () => unanswered,
            "DELETE /api/playback/s2": () => undefined,
          },
        );
        await screen.findByText("Playing as Admin");
        send(cast({ item_id: 5, profile_id: 2, switch_ticket: "t1" }));
        await waitFor(() => expect(requests.map((r) => r.path)).toContain("/api/items/5/progress"));

        await act(() => vi.advanceTimersByTimeAsync(4_500));
        expect(requests.filter((r) => r.path === "/api/auth/switch")).toHaveLength(0);

        await act(() => vi.advanceTimersByTimeAsync(600));
        expect(await screen.findByText("Playing as Sam")).toBeInTheDocument();
        expect(await screen.findByText("Playing from Phone")).toBeInTheDocument();
        expect(requests.filter((r) => r.path === "/api/auth/switch")).toHaveLength(1);
        const late = requests.filter((r) => r.path === "/api/playback/s2" || (r.body as { session_id?: string } | undefined)?.session_id === "s2");
        expect(late).toEqual([]);
      } finally {
        act(() => answer());
        vi.useRealTimers();
      }
    });

    it("leaves one it has no ticket for, and plays one from the profile it is on without switching", async () => {
      const requests = app();
      await screen.findByText("Signed in as Admin");
      send(cast({ item_id: 5, profile_id: 2 }));
      await settle();
      expect(screen.getByTestId("location")).toHaveTextContent(/^\/$/);

      send(cast({ item_id: 5, profile_id: testUser.id, switch_ticket: "t1" }));
      await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(playUrl(5, { startMs: 90_000 })));
      expect(requests.filter((r) => r.path === "/api/auth/switch")).toHaveLength(0);
    });
  });
});
