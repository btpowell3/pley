import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Check, Diagnostics, LogPage, Play } from "@/api/troubleshooting";
import { apiError, mockApi, renderWithProviders } from "@/test/render";
import { TroubleshootingSettings } from "./TroubleshootingSettings";

const now = Math.floor(Date.now() / 1000);

const check = (id: string, status: Check["status"], reason: string, values: Check["values"] = {}, detail: string | null = null): Check => ({
  id,
  status,
  reason,
  values,
  detail,
});

const found: Diagnostics = {
  checked_at: now - 120,
  folders_checked: false,
  checks: [
    check("libraries", "error", "offline", { library: "Films", folder: "/media/films", at: now - 7200 }),
    check("backups", "warning", "old", { at: now - 20 * 86400 }),
    check("transcoder", "ok", "ok", { version: "0.1.32" }),
    check("disk", "ok", "ok", { place: "data", path: "/config", free: 200 * 1024 ** 3, total: 500 * 1024 ** 3 }),
  ],
  server: {
    version: "0.1.32",
    commit: "1a2b3c4d5",
    os: "linux",
    arch: "x86_64",
    container: true,
    uptime_secs: 7500,
    transcoder_managed: true,
    transcoder_version: "0.1.32",
    ffmpeg_version: "9.0.2",
  },
};

const play: Play = {
  id: 2,
  at: now - 60,
  item_id: 7,
  title: "Heat (1995)",
  user: "sam",
  device: "Den TV",
  device_kind: "tv",
  api: "pley",
  media: "MKV · HEVC 3840×2160 HDR10 · AC3 5.1",
  method: "transcode",
  reasons: ["The player doesn't play HEVC."],
  encoder: "h264_qsv",
  decoder: null,
  max_bitrate: 8000,
  answered_ms: 1240,
  failure: null,
  after: "unplayable",
  player_error: "MEDIA_ERR_DECODE",
  speed: 0.6,
  transcode_error: null,
};

const page: LogPage = {
  entries: [
    { at: "2026-12-21T10:00:02.000001Z", level: "error", message: "second" },
    { at: "2026-12-21T10:00:01.000001Z", level: "info", message: "first" },
  ],
  before: null,
  restarted: false,
  files: [{ index: 0, name: "pley.log", bytes: 2048, modified_at: now }],
  debug: { available: true, until: null },
};

const serve = (more: Parameters<typeof mockApi>[0] = {}) =>
  mockApi({
    "GET /api/system/diagnostics": () => found,
    "GET /api/system/plays": () => [play],
    "GET /api/system/logs": () => page,
    ...more,
  });

const section = (name: string) => screen.getByRole("heading", { name }).closest("section")!;

describe("Troubleshooting's health", () => {
  it("shows what is wrong first, with where to set it right", async () => {
    serve();
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText("Films: the last scan couldn't reach /media/films (2 hours ago).")).toBeInTheDocument();
    expect(screen.getByText("The last one was made 3 weeks ago. New ones aren't being made.")).toBeInTheDocument();
    expect(screen.getByText("Pley 0.1.32 (1a2b3c4d5) · linux x86_64 · in a container · up 2h 5m · FFmpeg 9.0.2")).toBeInTheDocument();
    const health = within(section("Health"));
    expect(health.getByRole("link", { name: "Libraries" })).toHaveAttribute("href", "/settings/libraries");
    expect(health.queryByText("No problems found")).not.toBeInTheDocument();
    expect(health.getByText("Fine (2)")).toBeInTheDocument();
    expect(health.getByText("200 GB free of 500 GB, for Pley's data.")).toBeInTheDocument();
  });

  it("looks into the library folders only when asked", async () => {
    const user = userEvent.setup();
    const again = { ...found, folders_checked: true, checks: [check("libraries", "ok", "ok", { count: 2 })] };
    const requests = serve({ "POST /api/system/diagnostics": () => again });
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText(/Check again also looks into the library folders/)).toBeInTheDocument();
    expect(requests.some((r) => r.method === "POST")).toBe(false);
    await user.click(screen.getByRole("button", { name: "Check again" }));
    expect(await screen.findByText("No problems found")).toBeInTheDocument();
    expect(screen.getByText(/^Pley can open every library folder/)).toBeInTheDocument();
    expect(screen.queryByText(/Check again also looks/)).not.toBeInTheDocument();
  });

  it("removes the titles of a drive that won't come back, once told to", async () => {
    const user = userEvent.setup();
    const folder = "/media/films/usb";
    const away = check("libraries", "error", "offline", { library: "Films", library_id: 3, folder, at: now - 7200 });
    let checks = [...found.checks, away];
    let there = true;
    const requests = serve({
      "GET /api/system/diagnostics": () => ({ ...found, checks }),
      "POST /api/libraries/3/drives/forget": () => {
        if (there) return apiError(409, "conflict", "the drive is there");
        checks = found.checks;
        return undefined;
      },
    });
    renderWithProviders(<TroubleshootingSettings />);
    // A library folder that is away has no such button.
    await user.click(await screen.findByRole("button", { name: "Remove titles" }));
    const dialog = within(await screen.findByRole("dialog"));
    expect(dialog.getByText(folder).closest("div")).toHaveTextContent(
      "The titles in /media/films/usb will be removed from Films and from everyone's lists. Files on the drive are not touched.",
    );
    expect(requests.some((r) => r.method === "POST")).toBe(false);
    await user.click(dialog.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("The drive is there")).toBeInTheDocument();
    there = false;
    await user.click(dialog.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("Removing the titles in /media/films/usb")).toBeInTheDocument();
    expect(requests.find((r) => r.method === "POST")?.body).toEqual({ path: folder });
    await waitFor(() => expect(screen.queryByRole("button", { name: "Remove titles" })).not.toBeInTheDocument());
  });

  it("says what it can't tell yet, and what may help", async () => {
    const checks = [
      check("metadata", "warning", "key_refused", { name: "TMDB" }),
      check("hardware", "note", "none_in_container"),
      check("libraries", "unknown", "unseen"),
    ];
    serve({ "GET /api/system/diagnostics": () => ({ ...found, checks }) });
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText("TMDB refused the key: no new details come from it.")).toBeInTheDocument();
    expect(screen.getByText(/A container sees one only when it is given to it/)).toBeInTheDocument();
    expect(screen.getByText(/Not every library has been scanned since Pley started/)).toBeInTheDocument();
  });

  it("notices a proxy that leaves the port out, which the server can't", async () => {
    serve({ "GET /.well-known/oauth-authorization-server": () => ({ issuer: "http://pley.example" }) });
    vi.stubGlobal("location", { ...window.location, origin: "http://pley.example:9999" });
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText(/A reverse proxy leaves the port out/)).toBeInTheDocument();
  });

  it("goes on when one section can't load", async () => {
    const user = userEvent.setup();
    let broken = true;
    serve({ "GET /api/system/diagnostics": () => (broken ? apiError(403, "forbidden", "not now") : found) });
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText("Heat (1995)")).toBeInTheDocument();
    const alert = await within(section("Health")).findByRole("alert");
    expect(alert).toHaveTextContent("Not now");
    broken = false;
    await user.click(within(alert).getByRole("button", { name: "Retry" }));
    expect(await screen.findByText(/the last scan couldn't reach/)).toBeInTheDocument();
  });
});

describe("Troubleshooting's recent plays", () => {
  it("says how each went and why", async () => {
    const failed: Play = {
      ...play,
      id: 3,
      title: "Ronin (1998)",
      method: null,
      failure: { code: "unavailable", message: "the transcoder isn't running" },
      after: null,
      player_error: null,
      speed: null,
      reasons: [],
    };
    const left: Play = { ...failed, id: 4, title: "Thief (1981)", failure: { code: "left", message: "" } };
    serve({ "GET /api/system/plays": () => [left, failed, play] });
    renderWithProviders(<TroubleshootingSettings />);
    const row = async (title: string) => within((await screen.findByRole("link", { name: title })).closest("li")!);
    const heat = await row("Heat (1995)");
    expect(heat.getByText("Transcode")).toBeInTheDocument();
    expect(heat.getByText("MKV · HEVC 3840×2160 HDR10 · AC3 5.1 · h264_qsv · 0.6× speed · limited to 8.0 Mbps · answered in 1.2 s")).toBeInTheDocument();
    expect(heat.getByText("Asked for again: the player couldn't play it · MEDIA_ERR_DECODE")).toBeInTheDocument();
    expect(heat.getByText(/converts more slowly than it plays/)).toBeInTheDocument();
    const ronin = await row("Ronin (1998)");
    expect(ronin.getByText("Didn't start")).toBeInTheDocument();
    expect(ronin.getByText("the transcoder isn't running")).toBeInTheDocument();
    expect((await row("Thief (1981)")).getByText("The player left before it got an answer.")).toBeInTheDocument();
  });
});

describe("Troubleshooting's log", () => {
  it("filters, searches and goes back a page at a time", async () => {
    const user = userEvent.setup();
    const older: LogPage = { ...page, entries: [{ at: "2026-12-21T09:00:00.000001Z", level: "warn", message: "older" }] };
    const requests = serve({
      "GET /api/system/logs": (req) => (req.path.includes("before=") ? older : { ...page, before: "abc.10" }),
    });
    renderWithProviders(<TroubleshootingSettings />);
    const log = within(await screen.findByRole("list", { name: "Log" }));
    expect(log.getAllByRole("listitem")).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: "Load older" }));
    expect(await log.findByText("older")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Entries shown: 3");
    expect(screen.queryByRole("button", { name: "Load older" })).not.toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText("Level"), "Errors");
    await user.type(screen.getByLabelText("Search the log"), "a & b");
    await waitFor(() => expect(requests.some((r) => r.path === "/api/system/logs?level=error&q=a+%26+b")).toBe(true));
  });

  it("says when there may be more further back", async () => {
    serve({ "GET /api/system/logs": () => ({ ...page, entries: [], before: "abc.10" }) });
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText(/Nothing in the newest part of the log/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Load older" })).toBeInTheDocument();
  });

  it("starts over when the log went on without its page", async () => {
    const user = userEvent.setup();
    const fresh: LogPage = { ...page, restarted: true, entries: [{ at: "2026-12-21T11:00:00.000001Z", level: "info", message: "newest" }] };
    serve({ "GET /api/system/logs": (req) => (req.path.includes("before=") ? fresh : { ...page, before: "abc.10" }) });
    renderWithProviders(<TroubleshootingSettings />);
    await user.click(await screen.findByRole("button", { name: "Load older" }));
    expect(await screen.findByText("newest")).toBeInTheDocument();
    expect(screen.queryByText("first")).not.toBeInTheDocument();
  });

  it("turns the debug log on, and off where there is no file", async () => {
    const user = userEvent.setup();
    const requests = serve({ "PUT /api/system/logs/debug": () => ({ available: true, until: now + 1800 }) });
    const { unmount } = renderWithProviders(<TroubleshootingSettings />);
    await user.click(await screen.findByRole("switch", { name: "Debug log" }));
    expect(await screen.findByText(/^On until /)).toBeInTheDocument();
    expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ on: true });
    unmount();

    serve({ "GET /api/system/logs": () => ({ ...page, entries: [], files: [], debug: { available: false, until: null } }) });
    renderWithProviders(<TroubleshootingSettings />);
    expect(await screen.findByText("This server writes no log file.")).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "Debug log" })).toBeDisabled();
  });
});

describe("Troubleshooting's report", () => {
  it("shows exactly what is copied, with the log only when asked", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    const requests = serve({
      "GET /api/system/report": (req) => ({ text: `- Pley 0.1.32\n${req.path.includes("log=1") ? "\n**Log**\n" : ""}` }),
    });
    renderWithProviders(<TroubleshootingSettings />);
    expect(requests.some((r) => r.path.startsWith("/api/system/report"))).toBe(false);
    await user.click(screen.getByRole("button", { name: "Create report" }));
    const dialog = within(screen.getByRole("dialog", { name: "Report" }));
    const shown = await dialog.findByLabelText("Report");
    expect(shown).toHaveTextContent("- Pley 0.1.32");
    expect(shown).toHaveTextContent("**This browser**");
    expect(shown).not.toHaveTextContent("**Log**");
    await user.type(dialog.getByLabelText("What happened?"), "It stopped.");
    await user.click(dialog.getByRole("switch"));
    await waitFor(() => expect(dialog.getByLabelText("Report")).toHaveTextContent("**Log**"));
    await user.click(dialog.getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith(dialog.getByLabelText("Report").textContent);
    expect(writeText.mock.calls[0]?.[0]).toMatch(/^It stopped\.\n\n- Pley 0\.1\.32\n/);
  });
});
