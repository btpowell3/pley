# Pley Media Server on macOS

On a Mac, the Pley server is PleyServer, an app in the menu bar. You can also install
Pley with [Homebrew](#homebrew). Both run on Macs with Apple silicon.
PleyServer brings its own FFmpeg: pley-ffmpeg's macOS build
([../ffmpeg/README.md](../ffmpeg/README.md)), which decodes, tone maps HDR
and encodes on the Mac's GPU. An Intel Mac runs Pley in
[Docker](../docker/README.md) or built from source
([DEVELOPMENT.md](../../docs/DEVELOPMENT.md)).

## Install

1. Download `pley-server-<version>-macos-arm64.dmg` from the
   [releases page](https://github.com/pley-media-server/pley/releases), open
   it, and drag PleyServer to Applications.
2. Open PleyServer. It isn't signed yet, so macOS refuses it at first:
   click **Done**, then **Open Anyway** in **System Settings → Privacy &
   Security** (on macOS 14 and older, Control-click it and choose
   **Open**). macOS asks again after each update.
3. The browser opens on setup: create the administrator account; setup then
   asks about your server and your libraries, or brings over a Plex server
   ([First start](../../docs/CONFIGURATION.md#first-start)).
4. Allow PleyServer when macOS asks to find devices on your local network:
   that's how Pley finds Google Cast and AirPlay devices, and Pley's apps
   find the server.

The menu bar icon opens Pley, scans the libraries, shows the logs and quits,
and **Start Pley at Login** adds PleyServer to **System Settings → General →
Login Items**.

PleyServer runs as you and keeps its data in
`~/Library/Application Support/pley`.

## Updating and uninstalling

**To update**, quit PleyServer and drag the new one to Applications.

**To uninstall**, untick **Start Pley at Login**, quit, and move PleyServer
to the Trash (and the data folder, to remove your data).

## Homebrew

On Macs with Apple silicon, Pley installs from
[its own tap](https://github.com/pley-media-server/homebrew-tap). If you use
PleyServer, untick **Start Pley at Login** and quit it first: only one can
run at a time. Your data stays.

```sh
brew install pley-media-server/tap/pley
brew services start pley
```

Pley runs in the background and starts when you log in. It has no menu bar
icon. Don't use `sudo` here: Pley would run as root.

To set up a new server, open the link this prints:

```sh
grep -o 'http://.*/setup?code=[^ ]*' ~/Library/Application\ Support/pley/logs/pley.log | tail -1
```

To update Pley and restart it:

```sh
brew update && brew upgrade pley
brew services restart pley
```

## From the archive (launchd)

The `.tar.gz` holds the same programs, for a Mac you set up yourself
([pley.plist](../launchd/pley.plist)), with pley-ffmpeg's `ffmpeg` and
`ffprobe` (their license and sources in `pley-ffmpeg`). They go in a folder
of their own: the transcoder runs the FFmpeg beside it, except in
`/usr/local/bin` or `/opt/homebrew/bin`, where Homebrew's would be.

Until releases are signed, macOS may block downloaded programs. If it does,
run this in the extracted folder first:

```sh
xattr -d com.apple.quarantine pley pley-transcoder ffmpeg ffprobe
```

Then:

```sh
sudo mkdir -p /usr/local/pley
sudo cp -R pley pley-transcoder ffmpeg ffprobe pley-ffmpeg /usr/local/pley/
mkdir -p ~/Library/LaunchAgents
sed 's|/usr/local/bin/pley|/usr/local/pley/pley|' pley.plist > ~/Library/LaunchAgents/pley.server.plist
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/pley.server.plist
```

**To move to PleyServer**, stop the archive's `pley` before you open the
app; the data stays:

```sh
launchctl bootout gui/$(id -u)/pley.server
rm ~/Library/LaunchAgents/pley.server.plist
```

## Building the app

On a Mac, `scripts/build.sh --archive` builds the archive and PleyServer's
disk image; `scripts/build-app.sh` builds the disk image alone, from a
release folder ([DEVELOPMENT.md](../../docs/DEVELOPMENT.md)). Add
`--ffmpeg <folder>` to `build.sh` to carry pley-ffmpeg
([../ffmpeg/README.md](../ffmpeg/README.md)); without it, the app uses
Homebrew's, or the one on `PATH`.
