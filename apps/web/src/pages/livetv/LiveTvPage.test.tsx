import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { recordingsUrl } from "@/lib/urls";
import { LocationDisplay, mockApi, renderWithProviders, testUser } from "@/test/render";
import { LiveTvPage } from "./LiveTvPage";

function live() {
  mockApi({
    "GET /api/live": () => ({ allowed: true, available: true }),
    "GET /api/live/groups": () => ({ favorites: 0, recent: 0, total: 0, groups: [] }),
    "GET /api/live/browse": () => ({ channels: [], total: 0, offset: 0 }),
    "GET /api/live/guide": () => ({ channels: [], programs: [] }),
  });
}

describe("LiveTvPage", () => {
  it("puts the categories away for a wider guide, and remembers it", async () => {
    const user = userEvent.setup();
    localStorage.clear();
    live();
    const first = renderWithProviders(<LiveTvPage />);
    const hide = await screen.findByRole("button", { name: "Hide categories" });
    expect(hide).toHaveAttribute("aria-expanded", "true");
    const rail = document.getElementById("live-categories");
    expect(rail).toHaveClass("lg:block");
    // The category is picked from the button above the guide, on every screen.
    const picker = screen.getAllByRole("button").find((b) => !b.closest("nav") && b.textContent?.startsWith("All channels"));
    expect(picker).toHaveClass("lg:hidden");

    await user.click(hide);
    const show = screen.getByRole("button", { name: "Show categories" });
    expect(show).toHaveAttribute("aria-expanded", "false");
    expect(rail).not.toHaveClass("lg:block");
    expect(picker).not.toHaveClass("lg:hidden");
    await waitFor(() => expect(localStorage.getItem("pley.live.railHidden")).toBe("true"));

    // Opened again, it is still put away.
    first.unmount();
    live();
    renderWithProviders(<LiveTvPage />);
    expect(await screen.findByRole("button", { name: "Show categories" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Show categories" }));
    expect(document.getElementById("live-categories")).toHaveClass("lg:block");
  });

  it("lists recordings to come with their conflicts, the series, and those done", async () => {
    const user = userEvent.setup();
    localStorage.clear();
    const recording = (id: number, title: string, state: string, more: object = {}) => ({
      id,
      channel_id: 1,
      channel_name: "News",
      title,
      subtitle: null,
      description: null,
      categories: [],
      season: null,
      episode: null,
      start: 2_000_000_000 + id * 3600,
      stop: 2_000_000_000 + id * 3600 + 1800,
      padding_before: 60,
      padding_after: 180,
      state,
      reason: null,
      conflict: false,
      waiting: false,
      film: false,
      group: "quiznight",
      bytes: 0,
      item_id: null,
      position_ms: 0,
      watched: false,
      duration_ms: null,
      mine: true,
      series: false,
      ...more,
    });
    const requests = mockApi({
      "GET /api/live": () => ({ allowed: true, available: true, can_record: true }),
      "GET /api/live/groups": () => ({ favorites: 0, recent: 0, total: 0, groups: [] }),
      "GET /api/live/browse": () => ({ channels: [], total: 0, offset: 0 }),
      "GET /api/live/recordings": () => [
        recording(1, "Evening News", "scheduled", { conflict: true }),
        recording(2, "Old Film", "done", { bytes: 2_000_000, item_id: 7, reason: "interrupted" }),
        recording(3, "Half Watched", "done", { bytes: 2_000_000, item_id: 8, position_ms: 600_000 }),
        recording(4, "Late Night", "recording", { waiting: true }),
        recording(5, "Kept Film", "done", { mine: false, keep: false, owners: [{ user_id: 77, username: "sam", series: false, keep: true }] }),
      ],
      "GET /api/live/rules": () => [
        { id: 4, title: "Quiz Night", channel_id: null, channel_name: null, new_only: true, padding_before: 60, padding_after: 180, keep_latest: 0, scheduled: 3 },
      ],
      "PUT /api/live/rules/4": (req) => ({ id: 4, ...(req.body as object) }),
    });
    renderWithProviders(<LiveTvPage />);
    await user.click(await screen.findByRole("tab", { name: "Recordings" }));
    expect(await screen.findByText("Evening News")).toBeInTheDocument();
    expect(screen.getByText("Conflict")).toBeInTheDocument();
    expect(screen.getByText("Quiz Night")).toBeInTheDocument();
    expect(screen.getByText("Any channel · 3 to come")).toBeInTheDocument();
    expect(screen.getByText("Parts are missing: the connection was lost, or the server restarted.")).toBeInTheDocument();
    // Under way, but refused a connection.
    expect(screen.getByText("Waiting for its channel")).toBeInTheDocument();
    expect(screen.getByText(/It records as soon as it can/)).toBeInTheDocument();
    // Recordings play in the player, from where this account stopped.
    expect(screen.getByRole("link", { name: "Play" })).toHaveAttribute("href", expect.stringMatching(/^\/play\/[^?]+$/));
    expect(screen.getByRole("link", { name: "Resume" })).toHaveAttribute("href", expect.stringMatching(/^\/play\/.+\?t=600000$/));
    // An administrator lets go, for everyone, of what others keep.
    expect(screen.getByRole("button", { name: "Don't keep" })).toBeInTheDocument();
    // A series keeps its latest few.
    await user.click(screen.getByRole("button", { name: "Options" }));
    await user.selectOptions(screen.getByLabelText("Keep"), "3");
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ keep_latest: 3 }));
  });

  it("lists many recordings as a table to search, and asks before deleting one", async () => {
    const user = userEvent.setup();
    localStorage.clear();
    const done = (id: number, title: string, more: object = {}) => ({
      id,
      channel_id: 1,
      channel_name: id % 2 ? "News" : "Sport",
      title,
      subtitle: null,
      description: null,
      categories: [],
      season: null,
      episode: null,
      start: 1_900_000_000 + id * 3600,
      stop: 1_900_000_000 + id * 3600 + 1800,
      padding_before: 60,
      padding_after: 180,
      state: "done",
      reason: null,
      conflict: false,
      waiting: false,
      film: false,
      group: "quiznight",
      bytes: 1_000_000,
      item_id: 100 + id,
      position_ms: 0,
      watched: false,
      duration_ms: 1_800_000,
      mine: true,
      series: false,
      keep: false,
      expires_at: null,
      ...more,
    });
    const requests = mockApi({
      "GET /api/live": () => ({ allowed: true, available: true, can_record: true }),
      "GET /api/live/groups": () => ({ favorites: 0, recent: 0, total: 0, groups: [] }),
      "GET /api/live/browse": () => ({ channels: [], total: 0, offset: 0 }),
      "GET /api/live/recordings": () => [
        ...Array.from({ length: 8 }, (_, i) => done(i + 1, `Évening Néws ${i + 1}`)),
        done(9, "Cup Final"),
        // Someone else's, seen as the settings share it: kept to make it this account's too, not deleted.
        done(10, "Their Film", { mine: false }),
      ],
      "GET /api/live/rules": () => [],
      "DELETE /api/live/recordings/9": () => undefined,
    });
    renderWithProviders(<LiveTvPage />, { user: { ...testUser, is_admin: false } });
    await user.click(await screen.findByRole("tab", { name: "Recordings" }));
    const table = await screen.findByRole("table");
    expect(within(table).getAllByRole("row")).toHaveLength(11);
    // Found without its accents, or by channel.
    await user.type(screen.getByRole("searchbox"), "evening news 3");
    expect(within(table).getAllByRole("row")).toHaveLength(2);
    expect(screen.getByText("1 of 10 recordings")).toBeInTheDocument();
    await user.clear(screen.getByRole("searchbox"));
    await user.type(screen.getByRole("searchbox"), "nothing like it");
    expect(screen.getByText("No recording matches “nothing like it”.")).toBeInTheDocument();
    await user.clear(screen.getByRole("searchbox"));

    const theirs = screen.getByText("Their Film").closest("tr")!;
    expect(within(theirs).getByRole("button", { name: "Keep" })).toBeInTheDocument();
    expect(within(theirs).queryByRole("button", { name: "Delete" })).toBeNull();

    const final = screen.getByText("Cup Final").closest("tr")!;
    await user.click(within(final).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText(/“Cup Final” leaves your recordings/)).toBeInTheDocument();
    expect(requests.some((r) => r.method === "DELETE")).toBe(false);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(requests.find((r) => r.method === "DELETE")?.path).toBe("/api/live/recordings/9"));
  });

  it("shows recordings with recording off, keeps one, and says which are deleted or missing", async () => {
    const user = userEvent.setup();
    localStorage.clear();
    const recording = (id: number, title: string, state: string, more: object = {}) => ({
      id,
      channel_id: 1,
      channel_name: "News",
      title,
      subtitle: null,
      description: null,
      categories: [],
      season: null,
      episode: null,
      start: 1_900_000_000 + id * 3600,
      stop: 1_900_000_000 + id * 3600 + 1800,
      padding_before: 60,
      padding_after: 180,
      state,
      reason: null,
      conflict: false,
      waiting: false,
      film: false,
      group: "quiznight",
      bytes: 1_000_000,
      item_id: null,
      mine: true,
      series: false,
      keep: false,
      expires_at: null,
      ...more,
    });
    const requests = mockApi({
      // Recording is off: the tab shows for those who have recordings.
      "GET /api/live": () => ({ allowed: true, available: true, can_record: false, has_recordings: true }),
      "GET /api/live/groups": () => ({ favorites: 0, recent: 0, total: 0, groups: [] }),
      "GET /api/live/browse": () => ({ channels: [], total: 0, offset: 0 }),
      "GET /api/live/recordings": () => [
        recording(4, "Late Show", "failed", { reason: "disk_full", stop: 2_100_000_000 }),
        recording(1, "Big Match", "done", { expires_at: 2_000_000_000 }),
        recording(2, "Old Film", "deleted", { reason: "made_room" }),
        recording(3, "Far Away", "missing"),
      ],
      "GET /api/live/rules": () => [],
      "GET /api/live/recordings/space": () => ({
        used_bytes: 400e9,
        recordings: 3,
        max_bytes: 500e9,
        could_take_bytes: null,
        min_free_auto: true,
        min_free_bytes: 10e9,
        keep_days: 30,
        make_room: true,
        folders: [{ path: "/recordings", free_bytes: null, total_bytes: null, min_free_bytes: 10e9, found: true, on_data_disk: false }],
      }),
      "PUT /api/live/recordings/1": (req) => recording(1, "Big Match", "done", { keep: (req.body as { keep: boolean }).keep }),
    });
    renderWithProviders(<LiveTvPage />);
    await user.click(await screen.findByRole("tab", { name: "Recordings" }));
    expect(await screen.findByText("Big Match")).toBeInTheDocument();
    expect(screen.getByText(/Deletes on .* unless kept/)).toBeInTheDocument();
    expect(screen.getByText("Deleted")).toBeInTheDocument();
    expect(screen.getByText("Deleted to make room for a new recording.")).toBeInTheDocument();
    expect(screen.getByText("Missing")).toBeInTheDocument();
    // The last recording failed for want of room: administrators get to the settings.
    expect(screen.getByRole("alert")).toHaveTextContent("New recordings are failing: their disk is too full.");
    expect(within(screen.getByRole("alert")).getByRole("link", { name: "Recording settings" })).toHaveAttribute("href", "/settings/livetv?tab=recording");
    // Recording is off, which is said beside it.
    expect(screen.getByText("Recording is turned off.")).toBeInTheDocument();
    // Administrators see the space: the most recordings take, and a disk that doesn't say.
    expect(await screen.findByText(/Recordings take .* of /)).toBeInTheDocument();
    expect(screen.getByText(/Free space unknown/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Keep" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ keep: true }));
  });

  it("shows the recordings alone when there are no channels any more", async () => {
    const requests = mockApi({
      "GET /api/live": () => ({ allowed: true, available: false, can_record: false, has_recordings: true }),
      "GET /api/live/recordings": () => [],
      "GET /api/live/rules": () => [],
    });
    renderWithProviders(<LiveTvPage />);
    expect(await screen.findByRole("heading", { name: "Live TV" })).toBeInTheDocument();
    await waitFor(() => expect(requests.some((r) => r.path.startsWith("/api/live/recordings"))).toBe(true));
    expect(screen.queryByText("Set up Live TV")).not.toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "Guide" })).not.toBeInTheDocument();
    expect(requests.some((r) => r.path.startsWith("/api/live/groups"))).toBe(false);
  });

  it("opens the recordings where the address asks for them, until a view is chosen", async () => {
    const user = userEvent.setup();
    mockApi({
      "GET /api/live": () => ({ allowed: true, available: true, can_record: true, has_recordings: true }),
      "GET /api/live/groups": () => ({ favorites: 0, recent: 0, total: 0, groups: [] }),
      "GET /api/live/browse": () => ({ channels: [], total: 0, offset: 0 }),
      "GET /api/live/guide": () => ({ channels: [], programs: [] }),
      "GET /api/live/recordings": () => [],
      "GET /api/live/rules": () => [],
    });
    renderWithProviders(
      <>
        <LiveTvPage />
        <LocationDisplay />
      </>,
      { route: recordingsUrl },
    );
    expect(await screen.findByRole("tab", { name: "Recordings" })).toHaveAttribute("aria-selected", "true");
    await user.click(screen.getByRole("tab", { name: "Channels" }));
    expect(screen.getByRole("tab", { name: "Channels" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/live$/);
  });

  it("says why a series of new episodes has nothing to come", async () => {
    const user = userEvent.setup();
    const rule = (id: number, title: string, more = {}) => ({
      id,
      title,
      channel_id: null,
      channel_name: null,
      new_only: true,
      padding_before: 60,
      padding_after: 180,
      keep_latest: 0,
      scheduled: 0,
      ...more,
    });
    mockApi({
      "GET /api/live": () => ({ allowed: true, available: true, can_record: true, has_recordings: false }),
      "GET /api/live/groups": () => ({ favorites: 0, recent: 0, total: 0, groups: [] }),
      "GET /api/live/browse": () => ({ channels: [], total: 0, offset: 0 }),
      "GET /api/live/recordings": () => [],
      "GET /api/live/rules": () => [rule(1, "Quiz Night"), rule(2, "Late Show", { scheduled: 2 }), rule(3, "Reruns", { new_only: false })],
    });
    renderWithProviders(<LiveTvPage />);
    await user.click(await screen.findByRole("tab", { name: "Recordings" }));
    expect(await screen.findByText("Quiz Night")).toBeInTheDocument();
    expect(screen.getAllByText(/The guide has nothing new of it yet/)).toHaveLength(1);
  });
});
