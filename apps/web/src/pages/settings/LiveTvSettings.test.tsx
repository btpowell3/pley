import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import type { LiveSettings } from "@/api/livetv";
import { makeRecording } from "@/test/fixtures";
import { apiError, mockApi, renderWithProviders } from "@/test/render";
import { LiveTvSettings } from "./LiveTvSettings";

const SETTINGS = {
  access: "admins",
  age_limited: false,
  deinterlace: true,
  max_height: null,
  timeshift_minutes: 5,
  refresh_hours: 24,
  guide_days: 7,
  hide_offline: true,
  allowed_users: [],
  denied_users: [],
  recording: "admins",
  recordings_seen_by: "home",
  recordings_padding_before: 60,
  recordings_padding_after: 180,
  recordings_min_free_auto: true,
  recordings_min_free_gb: 10,
  recording_enabled: false,
  recordings_folder: null,
  recordings_max_gb: 0,
  recordings_keep_days: 0,
  recordings_make_room: false,
} satisfies LiveSettings;

const check = (path: string, more: object) => ({
  path,
  exists: true,
  will_create: false,
  writable: false,
  free_bytes: null,
  total_bytes: null,
  in_data_folder: false,
  problem: null,
  hint: null,
  ...more,
});

describe("Live TV's settings", () => {
  afterEach(() => {
    Reflect.deleteProperty(Element.prototype, "scrollIntoView");
  });

  it("changes tab, and closes, in a browser whose scrollIntoView answers a promise", async () => {
    const user = userEvent.setup();
    // As Chrome's does since 159; jsdom has none.
    Object.defineProperty(Element.prototype, "scrollIntoView", { configurable: true, value: () => Promise.resolve() });
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("sources"));
    mockApi({
      "GET /api/live": () => ({ allowed: true, available: false }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => SETTINGS,
      "GET /api/users": () => [],
    });
    const { unmount } = renderWithProviders(<LiveTvSettings />);
    await user.click(await screen.findByRole("tab", { name: /Recording/ }));
    expect(await screen.findByRole("switch", { name: "Record Live TV" })).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Options" }));
    expect(await screen.findByLabelText("Open to")).toBeInTheDocument();
    expect(() => unmount()).not.toThrow();
  });
});

describe("Live TV's recording options", () => {
  it("turns recording on, shows Pley's own folder, checks another, and saves who sees, extra time and the limits", async () => {
    const user = userEvent.setup();
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("recording"));
    const requests = mockApi({
      "GET /api/live": () => ({ allowed: true, available: true }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => SETTINGS,
      "GET /api/users": () => [],
      "POST /api/live/settings/recordings/check": (req) => {
        const path = (req.body as { path: string }).path;
        // An empty path asks about Pley's own folder.
        return path === ""
          ? check("/data/recordings", { writable: true, in_data_folder: true, free_bytes: 80 * 2 ** 30, total_bytes: 200 * 2 ** 30 })
          : path === "/media/rec"
            ? check(path, { problem: "read_only", hint: "docker" })
            : check(path, { writable: true, will_create: true, free_bytes: 2e12, total_bytes: 4e12 });
      },
      "PUT /api/live/settings": (req) => req.body,
    });
    renderWithProviders(<LiveTvSettings />);
    const on = await screen.findByRole("switch", { name: "Record Live TV" });
    // The tab says it's a beta.
    expect(screen.getByRole("tab", { name: /Recording/ })).toHaveTextContent("Beta");
    expect(on).not.toBeChecked();
    expect(screen.getByLabelText("Who may record")).toBeDisabled();
    await user.click(on);

    const folder = screen.getByLabelText("Recordings folder");
    // Empty: Pley's own, its space in hours of recording (Automatic: half of the 80 GB free on the data folder's
    // disk, at 8 GB an hour).
    await waitFor(() => expect(folder).toHaveAttribute("placeholder", "/data/recordings"));
    expect(screen.getByText(/about 5 hours of recording/)).toBeInTheDocument();
    expect(screen.getByText(/This is Pley's own folder/)).toBeInTheDocument();
    // More kept free than there is: nothing could record, said before it's saved.
    await user.selectOptions(screen.getByLabelText("Keep free"), "100");
    expect(screen.getByText(/Nothing can record now: 80(\.0)? GB is free, and 100(\.0)? GB is kept free/)).toBeInTheDocument();
    expect(screen.queryByText(/hours of recording/)).not.toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText("Keep free"), "auto");
    await user.type(folder, "/media/rec");
    await user.click(screen.getByRole("button", { name: "Check" }));
    expect(await screen.findByText(/This folder is read-only/)).toBeInTheDocument();
    expect(screen.getByText(/take :ro or read_only off its volume/)).toBeInTheDocument();

    await user.clear(folder);
    await user.type(folder, "/recordings");
    await user.click(screen.getByRole("button", { name: "Check" }));
    expect(await screen.findByText(/Made when saved/)).toBeInTheDocument();
    expect(screen.getByText(/free of/)).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText("Who sees recordings"), "everyone");
    await user.selectOptions(screen.getByLabelText("Start early"), "5");
    await user.selectOptions(screen.getByLabelText("Most space for recordings"), "500");
    await user.selectOptions(screen.getByLabelText("Delete recordings after"), "30");
    await user.click(screen.getByRole("switch", { name: "Make room for new recordings" }));
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(requests.find((r) => r.method === "PUT")?.body).toMatchObject({
        recording_enabled: true,
        recordings_folder: "/recordings",
        recordings_seen_by: "everyone",
        recordings_padding_before: 300,
        recordings_padding_after: 180,
        recordings_max_gb: 500,
        recordings_keep_days: 30,
        recordings_make_room: true,
      }),
    );
  });

  it.each([
    ["C:\\ProgramData\\Pley\\recordings", "such as D:\\recordings."],
    ["/data/recordings", "such as /recordings."],
  ])("names a folder as the server writes them: its own is %s", async (own, example) => {
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("recording"));
    mockApi({
      "GET /api/live": () => ({ allowed: true, available: true }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => SETTINGS,
      "GET /api/users": () => [],
      "POST /api/live/settings/recordings/check": () => check(own, { writable: true }),
    });
    renderWithProviders(<LiveTvSettings />);
    expect(await screen.findByText((text) => text.endsWith(example))).toBeInTheDocument();
  });

  it("says how long recordings can be within the most they may take, not only what the disk has", async () => {
    const user = userEvent.setup();
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("recording"));
    const gb = 2 ** 30;
    // Pley's own folder's disk, 400 GB free of 1,000 (50 kept free), and a larger one.
    const disk = { writable: true, free_bytes: 400 * gb, total_bytes: 1000 * gb };
    mockApi({
      "GET /api/live": () => ({ allowed: true, available: true }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => ({ ...SETTINGS, recording_enabled: true }),
      "GET /api/users": () => [],
      "GET /api/live/recordings": () => [],
      "GET /api/live/recordings/space": () => ({
        used_bytes: 40 * gb,
        recordings: 5,
        max_bytes: null,
        could_take_bytes: 220 * gb,
        min_free_auto: true,
        min_free_bytes: 10 * gb,
        keep_days: 0,
        make_room: false,
        folders: [{ path: "/data/recordings", free_bytes: 400 * gb, total_bytes: 1000 * gb, min_free_bytes: 50 * gb, found: true, on_data_disk: true }],
      }),
      "POST /api/live/settings/recordings/check": (req) => {
        const path = (req.body as { path: string }).path;
        if (path === "") return check("/data/recordings", { ...disk, in_data_folder: true });
        return check(path, path === "/tv" ? { writable: true, free_bytes: 2050 * gb, total_bytes: 4000 * gb } : disk);
      },
    });
    renderWithProviders(<LiveTvSettings />);
    // Automatic, on the data folder's disk: half of 440 GB, 40 of them taken already.
    expect(await screen.findByText(/about 22 hours of recording/)).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText("Most space for recordings"), "100");
    expect(screen.getByText(/about 7 hours of recording/)).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText("Most space for recordings"), "0");

    const folder = screen.getByLabelText("Recordings folder");
    const checked = async (path: string) => {
      await user.clear(folder);
      await user.type(folder, path);
      await user.click(screen.getByRole("button", { name: "Check" }));
    };
    // Another folder on the same disk is held to the same half; one on another disk isn't.
    await checked("/srv/tv");
    expect(await screen.findByText(/about 22 hours of recording/)).toBeInTheDocument();
    await checked("/tv");
    expect(await screen.findByText(/about 243 hours of recording/)).toBeInTheDocument();
  });

  it("says in its own words why a folder was refused when it is saved, under its field", async () => {
    const user = userEvent.setup();
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("recording"));
    mockApi({
      "GET /api/live": () => ({ allowed: true, available: true }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => ({ ...SETTINGS, recording_enabled: true }),
      "GET /api/users": () => [],
      "POST /api/live/settings/recordings/check": (req) => {
        const path = (req.body as { path: string }).path;
        return path === "" ? check("/data/recordings", { writable: true }) : check(path, { exists: false, problem: "not_absolute" });
      },
      "PUT /api/live/settings": () => apiError(400, "bad_request", "recordings_folder must be an absolute path"),
    });
    renderWithProviders(<LiveTvSettings />);
    await user.type(await screen.findByLabelText("Recordings folder"), "nonsense");
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Recordings can't be written there");
    expect(await screen.findByText(/Enter a full path, from the root/)).toBeInTheDocument();
    expect(screen.queryByText(/must be an absolute path/)).not.toBeInTheDocument();
  });

  it.each([
    ["recording", "Delete old recordings now?", /take 30(\.0)?\sGB more than the most space set\. Something is recording now/, "Save and delete"],
    ["scheduled", "Make room for new recordings?", /when the next one starts/, "Save"],
  ] as const)("says when making room deletes recordings, with one %s", async (state, title, message, button) => {
    const user = userEvent.setup();
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("recording"));
    const requests = mockApi({
      "GET /api/live": () => ({ allowed: true, available: true }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => ({ ...SETTINGS, recording_enabled: true, recordings_max_gb: 50 }),
      "GET /api/users": () => [],
      "GET /api/live/recordings": () => [makeRecording({ state })],
      "GET /api/live/recordings/space": () => ({
        used_bytes: 80 * 2 ** 30,
        recordings: 40,
        max_bytes: 50 * 2 ** 30,
        could_take_bytes: null,
        min_free_auto: true,
        min_free_bytes: 10 * 2 ** 30,
        keep_days: 0,
        make_room: false,
        folders: [],
      }),
      "PUT /api/live/settings": (req) => req.body,
    });
    renderWithProviders(<LiveTvSettings />);
    await user.click(await screen.findByRole("switch", { name: "Make room for new recordings" }));
    await waitFor(() => expect(requests.some((r) => r.path === "/api/live/recordings/space")).toBe(true));
    await user.click(screen.getByRole("button", { name: "Save" }));
    const question = await screen.findByRole("dialog", { name: title });
    expect(question).toHaveTextContent(message);
    expect(requests.some((r) => r.method === "PUT")).toBe(false);
    await user.click(within(question).getByRole("button", { name: button }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toMatchObject({ recordings_make_room: true }));
  });

  it("keeps free space automatic until a size is chosen, and warns before old recordings go", async () => {
    const user = userEvent.setup();
    localStorage.setItem("pley.settings.live.tab", JSON.stringify("recording"));
    const day = 86_400;
    const ended = (days: number) => Math.floor(Date.now() / 1000) - days * day;
    const done = (id: number, days: number, more: object = {}) => ({
      id,
      title: `Show ${id}`,
      state: "done",
      stop: ended(days),
      padding_after: 0,
      bytes: 2 * 2 ** 30,
      keep: false,
      expires_at: null,
      ...more,
    });
    const requests = mockApi({
      "GET /api/live": () => ({ allowed: true, available: true }),
      "GET /api/live/sources": () => [],
      "GET /api/live/settings": () => ({ ...SETTINGS, recording_enabled: true }),
      "GET /api/users": () => [],
      // Two recordings are older than a week; one of them is kept.
      "GET /api/live/recordings": () => [done(1, 20), done(2, 10, { keep: true }), done(3, 2)],
      "GET /api/live/recordings/space": () => ({
        used_bytes: 6 * 2 ** 30,
        recordings: 3,
        max_bytes: null,
        could_take_bytes: 300 * 2 ** 30,
        min_free_auto: true,
        min_free_bytes: 10 * 2 ** 30,
        keep_days: 0,
        make_room: false,
        folders: [
          { path: "/srv/recordings", free_bytes: 400 * 2 ** 30, total_bytes: 1000 * 2 ** 30, min_free_bytes: 50 * 2 ** 30, found: true, on_data_disk: false },
        ],
      }),
      "PUT /api/live/settings": (req) => req.body,
    });
    renderWithProviders(<LiveTvSettings />);
    // Automatic says what it keeps on this disk (5% of 1,000 GB) and what recordings could take.
    const free = await screen.findByLabelText("Keep free");
    expect(await screen.findByRole("option", { name: /^Automatic \(50(\.0)?\sGB on this disk\)$/ })).toBeInTheDocument();
    expect(free).toHaveValue("auto");
    expect(screen.getByRole("option", { name: /^Automatic \(up to 300\sGB now\)$/ })).toBeInTheDocument();
    await user.selectOptions(free, "20");

    await user.selectOptions(screen.getByLabelText("Delete recordings after"), "7");
    await user.click(screen.getByRole("button", { name: "Save" }));
    // One recording nobody keeps is older than a week: it's said before saving.
    expect(await screen.findByText(/1 recording nobody keeps \(2(\.0)?\sGB\) is older than this/)).toBeInTheDocument();
    expect(requests.some((r) => r.method === "PUT")).toBe(false);
    await user.click(screen.getByRole("button", { name: "Save and delete" }));
    await waitFor(() =>
      expect(requests.find((r) => r.method === "PUT")?.body).toMatchObject({
        recordings_min_free_auto: false,
        recordings_min_free_gb: 20,
        recordings_keep_days: 7,
      }),
    );
  });
});
