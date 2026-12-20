import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { ServiceTestResult, Settings } from "@/api/types";
import { mockApi, renderWithProviders } from "@/test/render";
import { MetadataSettings } from "./MetadataSettings";

const SETTINGS = {
  server_name: "Den",
  language: "",
  date_format: "",
  time_format: "",
  tmdb_api_key: "",
  metadata_language: "en-US",
  country: "",
  tv_metadata: "auto",
  tvdb_api_key: "",
  tvdb_pin: "",
  music_metadata: true,
  fanart_api_key: "",
  book_metadata: true,
  hwaccel: "auto",
  hardware_decoding: true,
  tonemapping: "auto",
  transcode_video: true,
  max_video_transcodes: 4,
  max_transcodes: 4,
  transcode_preset: "veryfast",
  throttle_transcodes: true,
  transcode_in_memory: true,
  scan_interval_minutes: 360,
  watch_libraries: true,
  detect_markers: true,
  introdb: false,
  introdb_api_key: "",
  seek_previews: true,
  previews_in_background: true,
  third_party_apps: false,
} satisfies Settings;

/** A section of the page, by its title (a group's card holds its title and its rows). */
function section(title: string): HTMLElement {
  return screen.getByRole("heading", { name: title }).parentElement!.parentElement!;
}

describe("MetadataSettings", () => {
  it("puts movies and shows, music and audiobooks in sections of their own", async () => {
    mockApi({ "GET /api/settings": () => ({ ...SETTINGS, read_nfo: true }) });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByLabelText("TMDB API key")).toBeInTheDocument();
    const video = section("Movies and TV shows");
    expect(within(video).getByLabelText("TheTVDB PIN")).toBeInTheDocument();
    expect(within(video).getByLabelText("Titles and summaries")).toBeInTheDocument();
    expect(within(video).getByRole("switch", { name: "Read NFO files" })).toBeInTheDocument();
    expect(within(section("Music")).getByLabelText("fanart.tv API key")).toBeInTheDocument();
    expect(within(section("Audiobooks")).getByRole("switch", { name: "Audiobook metadata from Open Library and Audnexus" })).toBeInTheDocument();
    expect(within(section("Subtitles")).getByLabelText("OpenSubtitles API key")).toBeInTheDocument();
  });

  it("goes back to Automatic for TV shows once TMDB's key is gone, and saves both", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => ({ ...SETTINGS, tmdb_api_key: "key", tv_metadata: "tmdb" }),
      "PUT /api/settings": (req) => ({ ...SETTINGS, ...(req.body as Partial<Settings>) }),
    });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByLabelText("TV shows")).toHaveValue("tmdb");
    await user.clear(screen.getByLabelText("TMDB API key"));
    expect(screen.getByLabelText("TV shows")).toHaveValue("auto");

    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ tmdb_api_key: "", tv_metadata: "auto" }));
  });

  it("offers TheTVDB with Pley's key, asking only for a subscriber's PIN", async () => {
    mockApi({ "GET /api/settings": () => SETTINGS });
    renderWithProviders(<MetadataSettings />);
    const source = await screen.findByLabelText("TV shows");
    expect(within(source).getByRole("option", { name: "Automatic (TheTVDB)" })).toBeInTheDocument();
    expect(within(source).getByRole("option", { name: "TheTVDB" })).toBeEnabled();
    expect(screen.getByLabelText("TheTVDB PIN")).toBeInTheDocument();
    expect(screen.queryByLabelText("TheTVDB API key")).not.toBeInTheDocument();
  });

  it("keeps a TheTVDB key saved before where it can be cleared", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => ({ ...SETTINGS, tvdb_api_key: "mine" }),
      "PUT /api/settings": (req) => ({ ...SETTINGS, ...(req.body as Partial<Settings>) }),
    });
    renderWithProviders(<MetadataSettings />);
    await user.clear(await screen.findByLabelText("TheTVDB API key"));
    expect(screen.getByLabelText("TheTVDB API key")).toHaveAttribute("placeholder", "Pley's key");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ tvdb_api_key: "" }));
    await waitFor(() => expect(screen.queryByLabelText("TheTVDB API key")).not.toBeInTheDocument());
  });

  it("has no Audiobooks section on a server before audiobooks", async () => {
    const before: Partial<Settings> = { ...SETTINGS };
    delete before.book_metadata;
    mockApi({ "GET /api/settings": () => before });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByLabelText("TMDB API key")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Audiobooks" })).not.toBeInTheDocument();
  });

  it("turns reading NFO files off", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => ({ ...SETTINGS, read_nfo: true }),
      "PUT /api/settings": (req) => ({ ...SETTINGS, read_nfo: true, ...(req.body as Partial<Settings>) }),
    });
    renderWithProviders(<MetadataSettings />);
    const toggle = await screen.findByRole("switch", { name: "Read NFO files" });
    expect(toggle).toBeChecked();

    await user.click(toggle);
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ read_nfo: false }));
    expect(screen.getByRole("switch", { name: "Read NFO files" })).not.toBeChecked();
  });

  it("saves a fanart.tv key for artists' pictures and tests it as typed, on a server that has it", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => SETTINGS,
      "POST /api/settings/test": (): ServiceTestResult => ({ ok: true, message: "fanart.tv accepted the key.", refused: false, ms: 80 }),
      "PUT /api/settings": (req) => ({ ...SETTINGS, ...(req.body as Partial<Settings>) }),
    });
    renderWithProviders(<MetadataSettings />);
    const key = await screen.findByLabelText("fanart.tv API key");
    await user.type(key, "my-key");
    await user.click(screen.getByRole("button", { name: "Test the fanart.tv key" }));
    expect(await screen.findByText("fanart.tv accepted the key.")).toBeInTheDocument();
    expect(requests.find((r) => r.method === "POST")?.body).toEqual({ service: "fanart", api_key: "my-key" });

    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ fanart_api_key: "my-key" }));
  });

  it("has no fanart.tv key on a server before artists' pictures", async () => {
    const before: Partial<Settings> = { ...SETTINGS };
    delete before.fanart_api_key;
    mockApi({ "GET /api/settings": () => before });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByLabelText("TMDB API key")).toBeInTheDocument();
    expect(screen.queryByLabelText("fanart.tv API key")).not.toBeInTheDocument();
  });

  it("has no NFO switch for a server that doesn't read NFO files", async () => {
    mockApi({ "GET /api/settings": () => SETTINGS });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByLabelText("TMDB API key")).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: "Read NFO files" })).not.toBeInTheDocument();
  });


  it("sets up subtitle search, sending the password only when it changes", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => ({ ...SETTINGS, opensubtitles_api_key: "key", opensubtitles_username: "ana", opensubtitles_password_set: true }),
      "PUT /api/settings": (req) => ({ ...SETTINGS, ...(req.body as Partial<Settings>), opensubtitles_password: undefined, opensubtitles_password_set: true }),
      "POST /api/settings/test": (): ServiceTestResult => ({ ok: true, message: "OpenSubtitles accepted the key and signed the account in.", refused: false, ms: 240 }),
    });
    renderWithProviders(<MetadataSettings />);
    const password = await screen.findByLabelText("OpenSubtitles password");
    expect(password).toHaveValue("");
    expect(password).toHaveAttribute("placeholder", "Saved");
    expect(screen.getByLabelText("OpenSubtitles username")).toHaveValue("ana");
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();

    // The saved password is tested when none is typed.
    await user.click(screen.getByRole("button", { name: "Test OpenSubtitles" }));
    expect(await screen.findByText("OpenSubtitles accepted the key and signed the account in.")).toBeInTheDocument();
    expect(requests.find((r) => r.method === "POST")?.body).toEqual({ service: "opensubtitles", api_key: "key", username: "ana" });

    await user.type(password, "s3cret");
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Settings saved")).toBeInTheDocument();
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ opensubtitles_password: "s3cret" }));
    expect(screen.getByLabelText("OpenSubtitles password")).toHaveValue("");

    // Another account: its password is asked for again.
    const username = screen.getByLabelText("OpenSubtitles username");
    await user.clear(username);
    await user.type(username, "bo");
    expect(screen.getByLabelText("OpenSubtitles password")).toHaveAttribute("placeholder", "Password");
  });

  it("leaves TheIntroDB off, says no key is set, and saves it turned on with a key", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => SETTINGS,
      "PUT /api/settings": (req) => ({ ...SETTINGS, ...(req.body as Partial<Settings>) }),
    });
    renderWithProviders(<MetadataSettings />);
    const toggle = await screen.findByRole("switch", { name: "Use TheIntroDB" });
    expect(toggle).not.toBeChecked();
    expect(within(section("Intros and credits via TheIntroDB")).getByText(/^No key set,/)).toBeInTheDocument();

    await user.click(toggle);
    await user.type(screen.getByLabelText("API key"), "intro-key");
    expect(screen.queryByText(/^No key set,/)).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ introdb: true, introdb_api_key: "intro-key" }));
  });

  it("grays out TheIntroDB while intro detection is off, and points to the Server page", async () => {
    mockApi({ "GET /api/settings": () => ({ ...SETTINGS, detect_markers: false }) });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByRole("switch", { name: "Use TheIntroDB" })).toBeDisabled();
    expect(screen.getByRole("link", { name: "Settings → Server" })).toHaveAttribute("href", "/settings/server");
  });

  it("lets TheIntroDB be turned off while intro detection is off", async () => {
    const user = userEvent.setup();
    const requests = mockApi({
      "GET /api/settings": () => ({ ...SETTINGS, detect_markers: false, introdb: true }),
      "PUT /api/settings": (req) => ({ ...SETTINGS, detect_markers: false, ...(req.body as Partial<Settings>) }),
    });
    renderWithProviders(<MetadataSettings />);
    const toggle = await screen.findByRole("switch", { name: "Use TheIntroDB" });
    expect(toggle).toBeEnabled();
    await user.click(toggle);
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(requests.find((r) => r.method === "PUT")?.body).toEqual({ introdb: false }));
  });

  it("has no Intros and credits section on a server before TheIntroDB", async () => {
    const before: Partial<Settings> = { ...SETTINGS };
    delete before.introdb;
    delete before.introdb_api_key;
    mockApi({ "GET /api/settings": () => before });
    renderWithProviders(<MetadataSettings />);
    expect(await screen.findByLabelText("TMDB API key")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Intros and credits via TheIntroDB" })).not.toBeInTheDocument();
  });
});
