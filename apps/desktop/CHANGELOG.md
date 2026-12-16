# Changelog

Notable changes to Pley Desktop, the app for Windows, macOS and Linux, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `release-<date>`; [docs/RELEASING.md](../../docs/RELEASING.md)
describes how they are made.

## [Unreleased]

### Added

- The player's Subtitles menu has a Style view with a preview of the
  subtitles at their size, and a Brightness choice that dims their text.
  Account → Appearance has the same choices.

### Changed

- When the server has no subtitle search set up, the player's Subtitles menu
  leaves out "Find subtitles…". An administrator still has it, saying so.

### Fixed

- Video plays on Linux: the .deb and .rpm packages install GStreamer's
  plugins.
- The dark box behind subtitles follows each line, and subtitles stay as
  bright as chosen while the controls show.

## [0.1.16] - 2026-12-12

### Added

- Japanese, for the server picker, downloads and notifications.
- Korean, for the server picker, downloads and notifications.

### Fixed

- A notification in Chinese that gives the server's reason ends in "。", not
  ".".

## [0.1.15] - 2026-12-10

### Added

- Turkish, for the server picker, downloads and notifications.

## [0.1.14] - 2026-12-06

### Added

- German, for the server picker, downloads and notifications.

## [0.1.13] - 2026-12-04

### Added

- Polish for the server picker, the downloads and the request
  notifications, in the language of the computer or the server's pages.

## [0.1.12] - 2026-12-01

### Fixed

- macOS no longer says Pley is damaged when it is opened after it is
  downloaded; it asks once, under Privacy & Security, to open it anyway.

## [0.1.11] - 2026-11-28

### Added

- The window's title bar and icon follow the theme and accent the server's
  web app shows, and are Midnight's on the list of servers.

### Removed

- The sleep timer is gone, from videos and audiobooks.

## [0.1.10] - 2026-11-27

### Added

- Live TV plays HEVC and 10-bit channels as the provider sends them when
  the computer decodes them, and has Playback details.
- The sidebar can be narrowed to its icons by the button at its foot,
  beside Settings, and stays as it was left. Narrowed, its icons show their
  names in a tip on hover, as the remote's button and Sort libraries now do.

### Fixed

- A title whose size isn't known yet shows none, not "0 B".

## [0.1.9] - 2026-11-25

### Changed

- Where Dolby Vision needs another FFmpeg, the transcoder settings name
  Pley's own first: the one its Windows installer and Docker image bring.

### Fixed

- Live TV channels played as they are no longer stall every few seconds, and
  play on after a few seconds when their provider's stream starts over.

## [0.1.8] - 2026-11-24

### Changed

- Movies, shows, music and audiobooks without a picture show Pley's mark
  on their placeholder instead of their title, which the caption under
  it shows, with a clapperboard, a TV, notes or a book in it for their
  kind of library. Where nothing beside a picture names it, the title
  stays.

### Fixed

- Music playing in the app pauses once Play on… sends something to
  another device, rather than playing in both places.

## [0.1.7] - 2026-11-22

### Fixed

- Traditional Chinese uses the words people use in Taiwan, and quotes with
  「」.

## [0.1.6] - 2026-11-20

### Added

- Simplified and Traditional Chinese.

## [0.1.5] - 2026-11-14

### Added

- Notifications about requests are in French and Spanish too, in the
  language the server's pages are in.

### Fixed

- A notification that a show's specials are ready says they "are" ready.

On a Mac:

- A download from a server with video transcoding turned off comes as the
  original file, for a player such as IINA or VLC.

## [0.1.4] - 2026-11-06

### Added

- The app's own pages, choosing a server and the downloads it keeps, are in
  French and Spanish as well as English, in the computer's language: their
  messages too, such as why a server didn't answer or a download failed.

## [0.1.3] - 2026-11-05

### Added

- The app takes casts: your phone's or browser's Play on… lists it as
  "Pley for Windows", "Pley for Mac" or "Pley for Linux", and a title,
  music, a playlist or a Live TV channel sent to it plays there, with the
  audio and subtitles picked on the page, and says where it came from. Its
  remote leaves itself out.

## [0.1.2] - 2026-11-02

### Security

- Before the app opens a server, and before its notifications and
  downloads use the window's session there, the server proves it is the
  one the window signed in to, at that address. Another device at the
  address (on another network, or after the router hands it out again)
  can't open, and the app says another device answers there. When the
  computer's way to the server changes, or it wakes from sleep, a window
  showing a plain-http server leaves it within a second and opens it again
  only once the server proves itself; a page may still send a request in
  that second. A sign-in from before starts checking the next time the app
  opens the server. Needs a server from the same release.
- Forgetting a server signs the window out of it, so a device answering at
  its address later gets nothing. Opening a new server at another port of
  a server's address signs out first too, as the window's sign-in goes to
  every port of an address.
- A plain-http address beyond the home network is no longer opened, even
  after a warning: open the server by its https address.

## [0.1.1] - 2026-11-01

### Added

- The system's notifications tell of requests while the window isn't in
  front: a movie or show asked for is ready to watch (or some of its
  seasons are), or was approved or declined; administrators hear when
  someone asks for one, and when one couldn't be sent to Radarr or Sonarr.
  After the computer slept or the network went, what became ready to
  watch or was declined meanwhile comes in one notification.

### Changed

- Pley Desktop is free software under the GNU Affero General Public
  License, version 3 (`AGPL-3.0-only`, `LICENSE`).

## [0.1.0] - 2026-10-30

### Changed

- Its links point at `github.com/pley-media-server/pley`.
- Pley Desktop is Restricted, its licence terms to be determined (`LICENSE`).

### Fixed

- Searching the network finds servers on Windows computers that also have
  virtual network adapters (Hyper-V, VirtualBox, VPNs), and no longer stops
  short when no server runs on the computer itself.

## [0.0.1] - 2026-10-29

### Added

- First release with a version of its own (builds before it carried 0.2.0,
  the version every app shared).

[Unreleased]: https://github.com/pley-media-server/pley/compare/release-2026-12-12...HEAD
[0.1.16]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-12
[0.1.15]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-10
[0.1.14]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-06
[0.1.13]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-04
[0.1.12]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-01
[0.1.11]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-28
[0.1.10]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-27
[0.1.9]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-25
[0.1.8]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-24
[0.1.7]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-22
[0.1.6]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-20
[0.1.5]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-14
[0.1.4]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-06
[0.1.3]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-05
[0.1.2]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02.2
[0.1.1]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-01
[0.1.0]: https://github.com/pley-media-server/pley/tree/94985f768f39f4a230060cb47af9498ee8779ddf
[0.0.1]: https://github.com/pley-media-server/pley/tree/7e14bb9d498d054a73b2176cd8949b6864ffacd9
