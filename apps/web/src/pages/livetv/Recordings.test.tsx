import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { liveKeys, type Recording } from "@/api/livetv";
import { setLanguage } from "@/i18n";
import { makeRecording, makeRecordingRule } from "@/test/fixtures";
import { apiError, mockApi, renderWithProviders, testUser } from "@/test/render";
import { Recordings } from "./Recordings";

const summary = { allowed: true, available: true, can_record: true, has_recordings: true, why_not_record: null };
const viewer = { ...testUser, id: 2, is_admin: false };

/** The server with these recordings; `more` answers the rest. */
function serve(recordings: () => Recording[], more: Parameters<typeof mockApi>[0] = {}) {
  return mockApi({
    "GET /api/live": () => summary,
    "GET /api/live/recordings": recordings,
    "GET /api/live/rules": () => [],
    ...more,
  });
}

const deletes = (requests: ReturnType<typeof mockApi>) => requests.filter((r) => r.method === "DELETE").map((r) => r.path);

describe("Recordings", () => {
  it("says which state Stop and Cancel mean, and what happened when the recording changed meanwhile", async () => {
    const user = userEvent.setup();
    let list = [makeRecording({ id: 1, title: "Late Night", state: "recording" }), makeRecording({ id: 2, title: "Cup Final" })];
    const requests = serve(() => list, {
      "DELETE /api/live/recordings/1": () => {
        // It ended as the page showed it under way: stopping it mustn't delete it.
        list = [makeRecording({ id: 1, title: "Late Night", state: "done", item_id: 5 })];
        return apiError(409, "state_changed", "the recording is done");
      },
      "DELETE /api/live/recordings/2": () => undefined,
    });
    renderWithProviders(<Recordings />, { user: viewer });
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(deletes(requests)).toEqual(["/api/live/recordings/2?state=scheduled"]));

    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Nothing was done: the recording changed meanwhile.");
    expect(deletes(requests)[1]).toBe("/api/live/recordings/1?state=recording");
    // Asked for again: it's done, and deleting it asks first.
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("its file is deleted");
    expect(deletes(requests)).toHaveLength(2);
  });

  it("asks an administrator before stopping another's recording, and stops asking once it was refused", async () => {
    const user = userEvent.setup();
    const requests = serve(
      () => [makeRecording({ id: 1, state: "recording", mine: false, owners: [{ user_id: 9, username: "sam", series: false, keep: false }] })],
      { "DELETE /api/live/recordings/1": () => apiError(409, "state_changed", "the recording is done") },
    );
    renderWithProviders(<Recordings />);
    await user.click(await screen.findByRole("button", { name: "Stop" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("Stop this recording for everyone?");
    expect(deletes(requests)).toEqual([]);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Stop recording" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("the recording changed meanwhile");
    expect(deletes(requests)).toEqual(["/api/live/recordings/1?state=recording"]);
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("asks before a series keeps fewer of its latest, when that deletes some now", async () => {
    const user = userEvent.setup();
    const gb = 2 ** 30;
    const quiz = (id: number, more: Partial<Recording> = {}) => makeRecording({ id, start: id * 100_000, state: "done", series: true, bytes: gb, ...more });
    let keep_latest = 0;
    const requests = serve(
      () => [
        quiz(1, { bytes: 3 * gb }),
        quiz(2, { bytes: 2 * gb }),
        quiz(3),
        quiz(4),
        // None of the series' latest: one kept, one asked for by hand, one to come, another show's.
        quiz(9, { keep: true }),
        quiz(8, { series: false }),
        quiz(7, { state: "scheduled" }),
        quiz(6, { title: "Late Night", group: "latenight" }),
      ],
      {
        "GET /api/live/rules": () => [makeRecordingRule({ id: 3, keep_latest })],
        "PUT /api/live/rules/3": (req) => {
          keep_latest = (req.body as { keep_latest: number }).keep_latest;
          return makeRecordingRule({ id: 3, keep_latest });
        },
      },
    );
    renderWithProviders(<Recordings />, { user: viewer });
    await user.click(await screen.findByRole("button", { name: "Options" }));
    const keep = screen.getByRole("combobox", { name: "Keep" });
    const sent = () => requests.filter((r) => r.method === "PUT").map((r) => r.body);

    await user.selectOptions(keep, "2");
    expect(screen.getByRole("dialog")).toHaveTextContent("2 older recordings of “Quiz Night” (5.0 GB) leave your recordings");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Cancel" }));
    expect(sent()).toEqual([]);
    expect(keep).toHaveValue("0");

    await user.selectOptions(keep, "2");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(sent()).toEqual([{ keep_latest: 2 }]));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await waitFor(() => expect(keep).toHaveValue("2"));

    // Keeping more deletes nothing: nothing to ask.
    await user.selectOptions(keep, "3");
    await waitFor(() => expect(sent()).toHaveLength(2));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it.each(["en", "tr"] as const)("finds a title by any of its letters i, in %s", async (language) => {
    await setLanguage(language);
    try {
      const titles = ["Interstellar", "İstanbul", "Işık", "One", "Two", "Three", "Four", "Five", "Six"];
      serve(() => titles.map((title, i) => makeRecording({ id: i + 1, title, state: "done" })));
      renderWithProviders(<Recordings />, { user: viewer });
      const box = await screen.findByRole("searchbox");
      const found = () => screen.getAllByRole("row").slice(1).map((row) => titles.find((title) => within(row).queryByText(title)));
      const searches = { inter: "Interstellar", INTER: "Interstellar", istanbul: "İstanbul", İSTANBUL: "İstanbul", isik: "Işık", ışık: "Işık" };
      for (const [typed, title] of Object.entries(searches)) {
        fireEvent.change(box, { target: { value: typed } });
        expect(found()).toEqual([title]);
      }
    } finally {
      await setLanguage("en");
    }
  });

  it("keeps the list when asking for it again fails", async () => {
    let down = false;
    const requests = serve(() => [], {
      "GET /api/live/recordings": () => (down ? apiError(502, "bad_gateway", "no answer") : [makeRecording()]),
    });
    const { client } = renderWithProviders(<Recordings />);
    expect(await screen.findByText("Quiz Night")).toBeInTheDocument();
    down = true;
    await act(() => client.invalidateQueries({ queryKey: liveKeys.recordings }));
    expect(requests.filter((r) => r.path === "/api/live/recordings")).toHaveLength(2);
    expect(client.getQueryState(liveKeys.recordings)?.status).toBe("error");
    expect(screen.getByText("Quiz Night")).toBeInTheDocument();
  });

  it("says that recording is off, what waits for it, and leaves the series' options alone meanwhile", async () => {
    const user = userEvent.setup();
    const off = { ...summary, can_record: false };
    const series = () => [makeRecordingRule()];
    serve(() => [makeRecording({ conflict: true })], {
      "GET /api/live": () => ({ ...off, why_not_record: "off" }),
      "GET /api/live/rules": series,
    });
    const administrator = renderWithProviders(<Recordings />);
    expect(await screen.findByText("Recording is turned off.")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Recording settings" })).toHaveAttribute("href", "/settings/livetv?tab=recording");
    expect(screen.getByText("On hold")).toBeInTheDocument();
    expect(screen.queryByText("Conflict")).not.toBeInTheDocument();
    expect(screen.queryByText(/nothing new of it yet/)).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Options" }));
    expect(screen.getByRole("switch", { name: "New episodes only" })).toBeDisabled();
    for (const select of screen.getAllByRole("combobox")) expect(select).toBeDisabled();
    // Letting go still works.
    expect(screen.getByRole("button", { name: "Stop series" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeEnabled();
    administrator.unmount();

    // Others aren't told why (the server says nothing), but that it is off.
    serve(() => [makeRecording()], { "GET /api/live": () => off, "GET /api/live/rules": series });
    const own = renderWithProviders(<Recordings />, { user: viewer });
    expect(await screen.findByText("Recording is turned off.")).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Recording settings" })).not.toBeInTheDocument();
    own.unmount();

    serve(() => [makeRecording({ state: "done", mine: false })], { "GET /api/live": () => ({ ...off, why_not_record: "not_allowed" }) });
    renderWithProviders(<Recordings />, { user: viewer });
    expect(await screen.findByText("Quiz Night")).toBeInTheDocument();
    expect(screen.queryByText(/turned off|isn't open/)).not.toBeInTheDocument();
  });

  it("shows many recordings as rows where a table would hide Play, still searched", async () => {
    // A phone's page.
    const measured = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(358);
    try {
      serve(() => Array.from({ length: 9 }, (_, i) => makeRecording({ id: i + 1, title: `Quiz ${i + 1}`, state: "done", item_id: i + 1 })));
      renderWithProviders(<Recordings />, { user: viewer });
      expect(await screen.findByText("Quiz 9")).toBeInTheDocument();
      expect(screen.queryByRole("table")).not.toBeInTheDocument();
      expect(screen.getAllByRole("link", { name: "Play" })).toHaveLength(9);
      fireEvent.change(screen.getByRole("searchbox"), { target: { value: "quiz 3" } });
      expect(screen.getAllByRole("listitem")).toHaveLength(1);
    } finally {
      measured.mockRestore();
    }
  });

  it("finds an episode as people type it, and ß by ss", async () => {
    serve(() => [
      ...Array.from({ length: 8 }, (_, i) => makeRecording({ id: i + 1, title: `Quiz ${i + 1}`, state: "done", season: 2, episode: i + 10 })),
      makeRecording({ id: 9, title: "Straße der Lichter", state: "done", season: 2, episode: 3 }),
    ]);
    renderWithProviders(<Recordings />, { user: viewer });
    const box = await screen.findByRole("searchbox");
    for (const typed of ["s2 e3", "S2E3", "S02E03", "strasse", "STRASSE", "Straße"]) {
      fireEvent.change(box, { target: { value: typed } });
      expect(screen.getAllByRole("row")).toHaveLength(2);
      expect(screen.getByText("Straße der Lichter")).toBeInTheDocument();
    }
  });

  it("shows the next few to come, then all of them when asked", async () => {
    const user = userEvent.setup();
    serve(() => Array.from({ length: 12 }, (_, i) => makeRecording({ id: i + 1, title: `Bulletin ${i + 1}`, start: 1_900_000_000 + i * 3600 })));
    renderWithProviders(<Recordings />, { user: viewer });
    expect(await screen.findByText("Bulletin 1")).toBeInTheDocument();
    expect(screen.getAllByRole("listitem")).toHaveLength(5);
    expect(screen.getByText("Bulletin 5")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Show all 12" }));
    expect(screen.getAllByRole("listitem")).toHaveLength(12);
    await user.click(screen.getByRole("button", { name: "Show less" }));
    expect(screen.getAllByRole("listitem")).toHaveLength(5);
  });

  it("says that a recording deleted stays in the list while others have it", async () => {
    const user = userEvent.setup();
    let mine = true;
    const owners = [
      { user_id: testUser.id, username: testUser.username, series: false, keep: false },
      { user_id: 9, username: "sam", series: false, keep: false },
    ];
    const film = (more: Partial<Recording> = {}) => serve(() => [makeRecording({ state: "done", mine, ...more })], {
      "DELETE /api/live/recordings/1": () => {
        mine = false;
        return undefined;
      },
    });
    const confirm = async () => {
      await user.click(await screen.findByRole("button", { name: "Delete" }));
      await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    };
    // Who else has it is said to administrators alone: others hear it once it's done.
    film();
    const own = renderWithProviders(<Recordings />, { user: viewer });
    await confirm();
    expect(await screen.findByText("“Quiz Night” stays in the list: others still have it.")).toBeInTheDocument();
    own.unmount();

    mine = true;
    film({ owners });
    renderWithProviders(<Recordings />);
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("leaves your recordings. It stays for sam.");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.queryByText(/stays in the list/)).not.toBeInTheDocument();
  });

  it("asks before deleting a recording that wasn't moved into its folder, for its owner and for everyone", async () => {
    const user = userEvent.setup();
    const waiting = { state: "failed", reason: "not_moved" } as const;
    const requests = serve(
      () => [
        makeRecording({ id: 1, title: "Cup Final", ...waiting }),
        makeRecording({ id: 2, title: "Their Film", ...waiting, mine: false, owners: [{ user_id: 9, username: "sam", series: false, keep: false }] }),
        makeRecording({ id: 3, title: "No Room", state: "failed", reason: "disk_full" }),
      ],
      { "DELETE /api/live/recordings/1": () => undefined },
    );
    renderWithProviders(<Recordings />);
    const row = async (title: string) => within((await screen.findByText(title)).closest("li")!);

    await user.click((await row("Their Film")).getByRole("button", { name: "Delete" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("Its file is deleted for each of them.");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Cancel" }));

    await user.click((await row("Cup Final")).getByRole("button", { name: "Delete" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("its file is deleted");
    expect(deletes(requests)).toEqual([]);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(deletes(requests)).toEqual(["/api/live/recordings/1"]));

    // One that recorded nothing has no file to lose: it only leaves the list.
    expect((await row("No Room")).getByRole("button", { name: "Remove from my list" })).toBeInTheDocument();
  });
});
