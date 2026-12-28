# Development

How Pley is built, tested and released.

## Architecture

<p align="center">
  <img src="images/architecture.svg" alt="Pley's architecture: Pley's apps, Home Assistant, Jellyfin clients, and tools built on Plex's API talk to the Pley server over HTTP; the server casts to Chromecast and AirPlay devices, and starts the transcoder and talks to it over HTTP and JSON; the transcoder runs FFmpeg, on the GPU where there is one; the server reads metadata sources, IPTV providers and HDHomeRun tuners, sends requests to Radarr and Sonarr, and scans your media folders, which the transcoder reads too." width="1000">
</p>

The transcoder is a separate program, the only one that runs FFmpeg, and the
server talks to it only over HTTP ([TRANSCODER.md](TRANSCODER.md)).

| Path | What |
|---|---|
| `apps/server` | The media server (crate `pley-server`, binary `pley`); `apps/server/openapi` describes its API as OpenAPI |
| `apps/transcoder` | The FFmpeg engine (crate and binary `pley-transcoder`) |
| `apps/web` | The web app (React, TypeScript, Vite, Tailwind), embedded into the server |
| `apps/desktop` | Pley for Windows, macOS and Linux (Tauri) |
| `apps/android` | Pley for Android phones, tablets and TVs (Kotlin, Compose, Media3) |
| `apps/apple` | Pley for iPhone, iPad, Mac and Apple TV (Swift, SwiftUI), in development |
| `apps/kodi` | Pley for Kodi, an add-on (Python, GPL-2.0-or-later) |
| `apps/roku` | Pley for Roku (BrightScript, SceneGraph) |
| `apps/tizen` | Pley for Samsung TV, a web app for Tizen |
| `apps/tizen-native` | Pley for Samsung TV, native (C#, Tizen .NET, NUI), built beside the web app |
| `apps/webos` | Pley for LG TV, a native webOS app (Rust, a Cargo workspace of its own) |
| `apps/xbox` | Pley for Xbox, a native UWP app (Rust, a Cargo workspace of its own that uses the LG app's crates) |
| `packages/tv` | The Samsung TV app's screens, player and API client (TypeScript, Preact) |
| `packages/placeholder` | The placeholder of a picture that hasn't come, as every app draws it: the title's gradient, and Pley's mark with a glyph for each kind of library |
| `packages/transcoder-api` | Protocol types shared by server and transcoder |
| `deploy/` | Docker, Unraid, Synology, systemd and launchd setups, the Windows installer, the Mac app, pley-ffmpeg, store listings |
| `docs/` | Documentation |
| `scripts/` | Versions and releases (`version.mjs`, `release.mjs`), release builds, the license checks, the OpenAPI description (`openapi.mjs`), the apps' icons and store pictures (`render-icons.mjs`), the placeholder mark's pictures (`render-placeholder-marks.mjs`), marking a pull request's screenshots and animations (`mark-screenshot.mjs`, `mark-animation.mjs`), recording the Android app's animations (`record-android.mjs`) |

## Requirements

- Rust 1.95 or newer.
- Optionally, [mr boxington](https://github.com/jdx/mr-boxington) (`mbx`),
  a build cache for Rust: worktrees and checkouts share compiled crates,
  and `target` folders stay within a disk budget. Install it with
  `cargo install mbx --locked` and `mbx setup`; `mbx adopt --recursive
  <folder>` takes in the `target` folders already there. CI's Linux x86_64
  Rust job builds through it.
- [Bun](https://bun.sh) 1.4 or newer (`package.json` pins 1.4.4) to build the
  web app and the other JavaScript apps. Bun installs packages from
  `bun.lock` and runs their scripts and tools (each package's `bunfig.toml`
  says so).
- Node.js 22 or newer, for the Roku app's tools only.
- The .NET 8 SDK, for the native Samsung app only.
- For the LG app's TV build, Linux with the webOS toolchain, or Docker
  ([LG.md](LG.md#the-tv-build)); its tests and simulator need only Rust.
- For the Xbox app, Windows with the MSVC build tools and the Windows SDK
  ([XBOX.md](XBOX.md)).
- FFmpeg and ffprobe on `PATH` or configured, version 9 recommended (6.1
  or newer throttles transcodes). Prefer pley-ffmpeg, the FFmpeg Pley
  ships in the Docker image, on Windows and in the Mac app for Apple
  silicon: FFmpeg 9 with the hardware encoders and patches for Intel's and
  NVIDIA's GPUs and Macs, which
  [deploy/ffmpeg](../deploy/ffmpeg/README.md) builds.
  `scripts/pley-ffmpeg.ps1 -Platform windows -Destination <folder>` puts
  its Windows build in a folder, whose `bin` goes on `PATH`, and
  `-Platform macos` its macOS build (`deploy/ffmpeg/macos/build.sh` builds
  it on a Mac); its Linux build (`-Platform linux`) runs on Debian 13
  only. On macOS the transcoder runs the `ffmpeg` beside it first, then
  Homebrew's `ffmpeg-full`, then the one on `PATH`. Elsewhere, a build
  with NVENC, QSV, AMF or VAAPI and libplacebo: jellyfin-ffmpeg or the
  distribution's on Linux ([deploy/linux](../deploy/linux/README.md#ffmpeg)).

## Running from source

```powershell
bun install; bun run build                       # build the web app (embedded into the server)
cargo build                                      # build pley and pley-transcoder
.\target\debug\pley.exe --data-dir .\data        # http://localhost:7539
```

Then follow [First start](CONFIGURATION.md#first-start).

## Building and testing

| Command | What |
|---|---|
| `bun run dev` | The web app with hot reload on `http://localhost:5173`, proxying `/api` to the server on port 7539. Debug builds of the server read `apps/web/dist` from disk, so `bun run build` shows up without recompiling |
| `bun install --frozen-lockfile` | Installs exactly what `bun.lock` holds, as CI and the Docker build do |
| `cargo test --workspace` | The Rust tests, including end-to-end tests of both APIs; [`cargo nextest run --workspace`](https://nexte.st) runs them as CI does, every test program at once |
| `cargo test -p pley-server --test integration providers:: -- --ignored` | Also checks the real TVmaze, MusicBrainz and TheTVDB (with Pley's key, or `PLEY_TEST_TVDB_KEY` and, if needed, `PLEY_TEST_TVDB_PIN`) |
| `cargo clippy --workspace --all-targets`, `cargo fmt --all` | Lint and format the Rust code |
| `bun scripts/openapi.mjs --check` | Checks the API's OpenAPI description (`apps/server/openapi`) against the server's routes and scopes; `bun scripts/openapi.mjs openapi.json` writes it joined, and the server's tests hold real answers to it ([API.md](API.md)) |
| `scripts/check-licenses.ps1` | Checks that no copyleft-only crate is in the server, the transcoder or the LG, Xbox and desktop apps ([LICENSING.md](../LICENSING.md)) |
| `bun run check` | The web app's and desktop app's type check, ESLint and tests (Vitest) |
| `bun run desktop` | Runs the desktop app (on Linux needs WebKitGTK, `libwebkit2gtk-4.1-dev`, and GStreamer's plugins to play: `gstreamer1.0-plugins-good`, `gstreamer1.0-plugins-bad`, `gstreamer1.0-libav`); `bun run --cwd apps/desktop build` makes its installers |
| `bun run tv:check` | Type-checks and tests the Samsung app; `bun run tizen` packages it ([TV_PLATFORMS.md](TV_PLATFORMS.md)) |
| `dotnet test apps/tizen-native/test/Pley.Tv.Core.Tests` | Tests the native Samsung app's logic; `bun run tizen-native` packages it ([TV_PLATFORMS.md](TV_PLATFORMS.md#the-native-samsung-app)) |
| `cargo test --workspace` in `apps/webos` | Tests the LG app; `cargo clippy --workspace --all-targets` and `cargo fmt --all` there lint and format it, `cargo run -- --fixtures` starts its simulator, and `cargo xtask` builds and packs it for the TV ([LG.md](LG.md#building-and-testing)) |
| `cargo test --workspace` in `apps/xbox` | Tests the Xbox app; `cargo clippy --workspace --all-targets` and `cargo fmt --all` there lint and format it, and `cargo xtask` builds, checks and packs it ([XBOX.md](XBOX.md#building-and-testing)) |
| `bun install && bun run check` in `apps/roku` | Compiles, lints and tests the Roku app ([ROKU.md](ROKU.md)) |
| `python -m unittest discover -s tests` in `apps/kodi` | Tests the Kodi add-on ([KODI.md](KODI.md)) |
| `swift test --package-path apps/apple/PleyKit` | Tests the Apple apps' packages on a Mac; [APPLE.md](APPLE.md#building-and-testing) has the simulator tests and the apps' `xcodebuild` builds |
| `scripts/build.ps1` (or `build.sh`) | Builds the server's release archive locally; on a Mac, `build.sh --archive` makes PleyServer.app's disk image too |
| `scripts/build-spk.sh` | Builds the Synology package from the static Linux archive ([deploy/synology](../deploy/synology/README.md)) |
| `scripts/build-app.sh` | Builds PleyServer.app and its disk image from a macOS release folder, on a Mac ([deploy/macos](../deploy/macos/README.md)) |

Rust tests that open a database, start a server or run FFmpeg make their
temporary folders with `testing::tempdir()` (`common::tempdir()` in the
server's integration tests), not `tempfile::tempdir()`. On Windows those
files are still open when a test's `TempDir` is dropped, so its folder would
stay behind in the temporary folder; these are removed once the test's
thread ends. The LG app's tests do the same with
`pley_core::device::scratch_dir()`, which `FakeDevice::new` uses too.

The server's integration tests are one test program, `integration`
(`apps/server/tests/main.rs`), with each file of `apps/server/tests` a module
of it: a program of their own each would link the whole server again, about
120 MB of disk apiece. A new file goes in `tests/main.rs`'s list, which a
test checks. `cargo test -p pley-server --test integration live_tv::` runs the
tests whose names contain `live_tv::`, here one file's (`api::` also matches
`plex_api::`). `lifecycle.rs`, `logging.rs` and `shutdown.rs` are programs of
their own, as they change what their whole process shares: the servers that
`lifecycle.rs` starts keep Ctrl+C and SIGTERM from ending it.

A server these tests start (`common::start`) doesn't watch its library
folders. The file system may report files written just before a library was
added as changed, and Pley would scan it again ten seconds later, in the
middle of a test that takes as long on a busy machine. A test that needs a
scan asks for one.

`apps/server/clippy.toml` and `apps/transcoder/clippy.toml` name what the
server and the transcoder mustn't call themselves, and why: an HTTP client
with reqwest's defaults, no time limit and redirects followed anywhere
(`reqwest::get`, `reqwest::Client::new`), rather than one built with its
limits for what it fetches; an answer read whole however big
(`reqwest::Response`'s `bytes`, `text` and `json`; `util::read_body` reads
one to a limit); and a program the transcoder starts other than with
`util::command`, which makes it die with the transcoder. Clippy fails on
them in the programs' code, not in their tests; a place that must call one
says why in an `#[allow(clippy::disallowed_methods)]`.

The transcoder's tests that run FFmpeg need `ffmpeg` and `ffprobe` on
`PATH`, with libx264, libx265 and libass. Without one of them a test is
skipped, saying so, unless `PLEY_TEST_FFMPEG=1`: then it fails, as in CI,
which tests them with pley-ffmpeg ([RELEASING.md](RELEASING.md#ci)). What
only some builds or versions have is skipped either way: libx265 with
HDR10+ (Debian and Ubuntu build it without, pley-ffmpeg's Linux build
among them), and the `dovi_rpu` filter of FFmpeg 7.1 and later.

The code that reads what comes from outside (file and folder names, NFO
files, Matroska, MP4 and MPEG-TS, Dolby Vision and HDR10+ metadata) is also
tested on arbitrary input, in the tests whose names start with `any_`. Each
runs a few thousand inputs made from a fixed seed, valid ones changed and
random ones (`fuzz::check`, in `src/fuzz.rs` of the server and of the
transcoder), and fails on one that makes the code panic, run longer than
10 seconds or hold more memory than its bounds allow, showing that input.
`PLEY_FUZZ_CASES=<n>` runs `n` of them each, and `PLEY_FUZZ_SEED=<n>` others,
to look further: `PLEY_FUZZ_CASES=50000 cargo test -p pley-transcoder any_`.
An input that finds something becomes a test of its own beside the fix.

The Android app builds with the Android SDK and JDK 17 or newer (on Windows,
Android Studio's: `JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`).
In `apps/android`:

```sh
./gradlew testDebugUnitTest lintDebug assembleDebug assembleStoreRelease   # as CI does
pwsh ../../scripts/check-android.ps1                                      # the release's libraries, native code and size
adb install app/build/outputs/apk/store/debug/app-store-debug.apk         # the debug app
```

Builds come in two flavors, `store` and `direct`; [ANDROID.md](ANDROID.md)
has the modules and the rest.

[GitHub Actions](../.github/workflows) runs these checks on every push and
pull request, each app's workflow only when that app (or what it is built
from) changes. The server's runs on Linux, macOS and Windows, with a build on
the oldest supported Rust, the license check and the Docker build
([RELEASING.md](RELEASING.md#ci)).

### Disk space

Tested, linted, built and edited a few times, the server's `target` folder
takes about 14 GB, most of it Cargo's state for incremental builds, and each
rebuild of the tests after an edit writes about 5 GB. Less is needed when:

- A checkout you build once, such as a worktree for a review, is built with
  `CARGO_INCREMENTAL=0`: it takes half the space, writes a third less and
  builds as fast. Where you edit, leave incremental builds on: without them a
  rebuild takes seven times the processor time.
- Rust is 1.100 or newer. From 1.92 to 1.99 it keeps the incremental state
  of each crate twice.
- A worktree's `target` folder goes when the worktree does, also one that
  `CARGO_TARGET_DIR` puts elsewhere: Cargo never deletes old files from it.
  Don't share one between worktrees, which would each compile Pley's crates
  over the other's. `mbx` deletes the folders of worktrees that are gone.

Dependencies are compiled without debug info, so a backtrace names their
functions but not the lines. To see those, set `debug` to
`"line-tables-only"` under `[profile.dev.package."*"]` in `Cargo.toml` for
as long as you need them.

### Casting to Google Cast without a device

Android's Google TV emulator is a Cast device: its system image (`google-tv`,
in Android Studio's device manager or `sdkmanager`) runs Google's own Cast
receiver once signed in to a Google account and updated from the Play Store.
The server can't find it by mDNS through the emulator's network, so a debug
build takes it from two environment variables:

```sh
adb forward tcp:8009 tcp:8009
adb forward tcp:8008 tcp:8008
PLEY_CAST_DEVICE=127.0.0.1:8009 PLEY_CAST_SERVER=http://10.0.2.2:7539 ./target/debug/pley
```

`PLEY_CAST_DEVICE` is where the server connects to the device, and
`PLEY_CAST_SERVER` where the device reaches the server (`10.0.2.2` is the
computer, from the emulator). With Google Cast and AirPlay devices
turned on (Settings → Network), home members' remotes then list "Cast
emulator". The server asks the device's setup API, which picks what it
streams, at the device's address on port 8008 (forwarded above), or at
`PLEY_CAST_SETUP`. Release builds ignore all three. `tests/cast_devices.rs` plays against
a fake device instead.

The README's picture (`docs/images/apps.webp`) shows the TV and phone apps
with a demo library of made-up titles
([scripts/store-library](../scripts/store-library/README.md)):
`bun scripts/store-library/devices.mjs <tv screenshot> <phone screenshot>`
draws it from a screenshot of each, with `ffmpeg` on `PATH`.

## Versions and releases

Each app (the server with its transcoder and web app, desktop, Android,
Samsung, LG, Xbox, Kodi and Roku) has its own version and `CHANGELOG.md`. A release
takes the apps whose versions went up, under one tag (`release-2026-11-02`):
the Prepare release workflow bumps them in a pull request, and merging it
builds and publishes them. Every app shows the commit it was built from
beside its version, as "0.0.1 (1a2b3c4d5)". [RELEASING.md](RELEASING.md) has
the details.

## Screenshots for a pull request

A pull request that changes what people see shows it: the same screen
before and after, through the same steps, before on the base branch and
after on the pull request's. Each app is captured its own way:

| App | Screenshot |
|---|---|
| Web and desktop | The browser's or the system's own |
| Android, phone and TV | `adb exec-out screencap -p > shot.png` |
| Native Samsung app | Its debug build takes them from the computer: `metrics.mjs shot` ([TV_PLATFORMS.md](TV_PLATFORMS.md), "Profiling"); a video's picture comes out black |
| Kodi | Kodi's own (the `screenshot` action); [KODI.md](KODI.md) has the setting that keeps the whole screen drawn |
| Roku | The developer page's Utilities → Screenshot, of a sideloaded app; a video's picture doesn't come out |
| LG | The simulator writes the frame as PNG: `cargo run -- --fixtures --keys "<keys>" --screenshot shot.png` in `apps/webos`, with `--screenshot-after <ms>` for a playing video ([LG.md](LG.md#the-simulator)); the simulator's player draws no picture, so a video's place stays empty |
| Xbox | `cargo xtask install --debug -- --fixtures --keys "<keys>" --screenshot shot.png` in `apps/xbox`, then start Pley: it writes the frame into its `LocalState` folder ([XBOX.md](XBOX.md#on-a-computer)); the LG simulator with `--xbox` draws the same screens |
| Samsung web app | A photo of the screen |

`scripts/mark-screenshot.mjs` marks where to look, in the screenshot's own
pixels, and writes a PNG; it takes a phone's JPEG too:

```sh
bun scripts/mark-screenshot.mjs before.png before-marked.png --box 176,40,550,370 --arrow 1000,560,740,410
bun scripts/mark-screenshot.mjs before.png corner.png --zoom 84,416,160,100 --box 88,454,20,60   # 5× there, pixel for pixel
```

A change that moves (an animation, a transition) is shown moving. The native
Samsung app's debug build records one frame by frame (`metrics.mjs record`,
[TV_PLATFORMS.md](TV_PLATFORMS.md), "Profiling"), and
`scripts/record-android.mjs` records the Android app, phone or TV, through
adb ([ANDROID.md](ANDROID.md#recording-an-animation));
`scripts/mark-animation.mjs` marks the frames as `mark-screenshot.mjs` marks
a screenshot and writes an animated PNG, slower than it was where the change
is too quick to see, which the caption says. GitHub takes pictures up to
10 MB: a smaller `--scale`, a longer `--step` or a quicker `--speed` makes one
smaller, which counts where the whole screen moves, as in a crossfade.

```sh
bun scripts/mark-animation.mjs apps/tizen-native/out/rec-<time>-<model> after.png --speed 0.2 --box 4,28,164,1024 --arrow 480,740,184,740
```

The pictures are attached to the pull request, never committed:
`gh pr create --attach ./after.png` (gh 2.102 or later) uploads each one and
points `![alt](./after.png)` in the description at it.

## Contributing

- Run the checks for what you changed ([Building and testing](#building-and-testing));
  CI runs them too.
- Commit messages start with the area they touch, as in the history:
  `transcoder: …`, `kodi, roku: …`, `docs: …`.
- Add a line under `## [Unreleased]` in the changed app's `CHANGELOG.md`
  ([RELEASING.md](RELEASING.md#releasing)).
- Report security issues as [SECURITY.md](../SECURITY.md) describes, not in a
  public issue.
