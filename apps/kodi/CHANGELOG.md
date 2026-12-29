# Changelog

Notable changes to Pley for Kodi, the add-on `plugin.video.pley`, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `release-<date>`; [docs/RELEASING.md](../../docs/RELEASING.md)
describes how they are made.

## [Unreleased]

## [0.1.24] - 2026-12-29

### Added

- A mixed library has an icon of its own, counts titles, and calls its
  Library tab Titles.

### Changed

- A movie plays the version that plays best on Kodi, of the cut you picked
  last in another app, else of its default version.

### Fixed

- A library no longer jumps back to its first title as more of them load.
- When a library's tab doesn't load, you can try it again, and the titles
  still shown open.
- Kodi freezes far less often when Stop comes right after Back from a video.
- On a title's page, focus goes to the button that takes the place of Mark
  watched or Add to My List once you press it.
- A focused button with an icon, such as Play or Filter, is the accent color
  all the way across.
- A damaged file that Kodi finds nothing to play in says so.
- Playlists and Collections stay lit in the sidebar when they have nothing
  to show yet.

## [0.1.23] - 2026-12-23

### Added

- Live TV has Recordings, above its categories, while there are some:
  recorded shows and films play from there, resuming where you stopped.

### Fixed

- Kodi no longer freezes for a minute when you stop a video, when its Live
  TV channel is taken over, or when the server stops what it plays.

## [0.1.22] - 2026-12-22

### Fixed

- On "Who's watching?", the focus ring no longer crosses a profile's lock.

## [0.1.21] - 2026-12-19

### Changed

- Search lists the title you typed first.

## [0.1.20] - 2026-12-17

### Changed

- Errors about TMDB's key or subtitle search point to Settings → Metadata
  on the web.

## [0.1.19] - 2026-12-12

### Added

- Japanese, with dates, numbers and counts written the Japanese way
  ("2026年12月5日", "3本"). Kodi shows Japanese with its "Arial based"
  skin fonts.
- Korean, with dates, times, numbers and counts written the Korean way
  ("2026년 12월 5일", "오후 9:05" on a 12-hour clock). On
  Kodi's default skin, set Settings → Interface → Skin → Fonts to Arial
  based to read it.

### Fixed

- A message in Chinese that the add-on ends with a full stop ends in "。", not
  ".".
- Two sentences in Chinese about a request, such as why it was declined and
  when you can ask again, follow one another with no space after "。".
- On a 12-hour clock in a Chinese region, the Live TV guide writes "下午9:05",
  as the other apps do, not "9:05 下午".
- In Chinese, an audiobook's writers and readers are listed with "、" ("A、B、C"),
  not "A, B 和 C".
- In Chinese, the notice that a show's seasons are ready to watch puts the
  show's name in its quotes, not the seasons'.

## [0.1.18] - 2026-12-10

### Added

- Turkish, with dates, numbers and counts written the Turkish way, and
  capitals with Turkish's dotted İ.

## [0.1.17] - 2026-12-09

### Fixed

- Play resumes a movie or episode stopped part way through a rewatch, and
  its tile shows how far it got.

## [0.1.16] - 2026-12-06

### Added

- German, with dates, numbers and counts written the German way.

### Changed

- Times and English dates follow Kodi's Regional settings.

## [0.1.15] - 2026-12-04

### Added

- Themes: Appearance, in your profile's menu and in the add-on's settings
  (Screens), picks one of the nine themes and an accent over it, kept for
  each profile on this Kodi, as on the other TVs.
- Audiobooks: book libraries in the rail, Continue Listening on Home,
  books in search, and a page for each book with who wrote and reads it,
  how far you are, Play where you left off on any device, From the start,
  Mark as finished, and its parts or chapters. Books play in Kodi's music
  player, part after part, and in Kodi's lists too.
- The add-on is in Polish too, in your profile's language or the one
  chosen in Screens → Language, with dates, numbers and counts written the
  Polish way.

### Changed

- A profile's avatar is in its own color in every theme, in the rail and
  on "Who's watching?", with its initial.
- Home opens on its rows, as on Android TV. Settings → Screens → Home
  banner puts a banner of featured titles over them: the newest movies and
  shows you haven't watched, with a top rated one every third.
- The hero puts a movie or a show on My List, as on the other TV apps,
  where it offered Mark as watched.

### Fixed

- A track sent to Kodi from another device with a place to start at
  starts there.

## [0.1.14] - 2026-11-28

### Changed

- Skip Intro and Skip Credits show for 8 seconds from when they appear,
  instead of 10, and come back when the video enters an intro or credits
  again, such as after seeking back into one.

## [0.1.13] - 2026-11-27

### Fixed

- A title whose size and bitrate aren't known yet shows nothing under its
  poster, not "Bitrate unknown".

## [0.1.12] - 2026-11-24

### Changed

- Movies, shows and music without a picture show Pley's mark on their
  placeholder instead of their title, which the caption under it shows.
  The mark's glyph says the kind of library: a clapperboard for movies, a
  TV for shows, notes for music.

### Fixed

- Up Next no longer comes during credits that something follows (an
  after-credits scene, a show's last minutes); it comes at the end instead.

## [0.1.11] - 2026-11-22

### Fixed

- Traditional Chinese uses the words people use in Taiwan, such as 影集 for
  a show, 單集 for an episode, 藝人 for an artist, 類型 for a genre and 項目
  for an item, and quotes with 「」.

## [0.1.10] - 2026-11-20

### Added

- Simplified and Traditional Chinese.

### Changed

- English is spelled the American way (color, favorite).

## [0.1.9] - 2026-11-18

### Added

- A library's collections are grouped by category, with a Category
  filter; a collection's page says its category; a Home row of collections
  of one title from several libraries opens them together, and a row's See
  all opens its collection.

## [0.1.8] - 2026-11-12

### Added

- When the server has video transcoding turned off, Automatic plays the
  Original and the remote offers only Original.

## [0.1.7] - 2026-11-06

### Added

- The add-on is in French and Spanish too: in your profile's language,
  else the one chosen in the add-on's settings (Screens → Language), else
  Kodi's, else the server's. Profile language, in the profile's menu and
  the add-on's settings, sets it for your profile on all your devices; on
  a server from before languages it is kept on this device. Dates,
  numbers and counts are written in the language shown, and what the
  server writes itself, such as Home's rows, comes in it.
- Sent from a device on another profile of your household, Kodi switches
  to that profile first, and plays it as that profile. Needs a server from
  the same release.

### Changed

- Pley's window opens straight on Home as the profile Kodi was left on
  when it has no PIN, where a household of several profiles was asked
  "Who's watching?" each time Kodi started. A profile with a PIN still
  asks first, and Switch profile still shows every profile.
- What your phone, the web or another device does to a film or episode
  playing on Kodi shows for a moment as a quiet Kodi notification:
  "Paused", "Playing", "+30 s", "Jumped to 12:34", or the audio,
  subtitles or quality picked.

## [0.1.6] - 2026-11-05

### Added

- Your phone, the web and your other devices control what Kodi plays:
  play, pause, seek and skip, the next title in Kodi's queue or the next
  episode, the next or previous track, and channel up and down on Live TV.
  Remotes list Kodi with your TVs, by the device name it was given in
  Kodi's settings. Needs a server from the same release.
- Your phone, the web and your other devices change the audio and subtitles
  of what Kodi plays, and see which ones play. A pick is saved for the show
  or movie, as one made in Kodi's player is.
- Your phone, the web and your other devices play things on Kodi: a film,
  an episode, a show's next episode, music, a playlist or a Live TV
  channel, in place of what plays. Kodi says which device sent it.
- Your phone, the web and your other devices change the quality of a film
  or episode playing on Kodi: the Quality setting changes, as picking it
  there does, and the title plays again where it was. They see which
  quality is picked. A film or episode they send plays with the audio and
  subtitles picked on its page.
- Live TV stopped from another device, or by the server's administrator,
  says so, with their message.
- Stopping a Live TV channel, or Kodi, frees its connection at once, so
  another channel or device can use it straight away.

### Changed

- Requests: a sign-in from before the app could ask says "Sign in again to ask for movies
  and shows" without a second line, and its button reads Sign in.

## [0.1.5] - 2026-11-04

### Changed

- The add-on's fanart shows Pley's mark and name centred, the name closer
  to the mark.

## [0.1.4] - 2026-11-03

### Added

- Libraries filter by resolution and dynamic range, in the Filter menu
  after Year, where their titles differ in them. The Filter chip says
  what is chosen, and Save as… keeps them. Needs a server from the same
  release.
- Library posters show "4K" and their dynamic range ("DV", "HDR+",
  "HDR", "HLG") while the library is sorted by bitrate or filtered by
  resolution or dynamic range.
- Libraries sort by your rating and by bitrate, as on the other apps;
  sorted by bitrate, the line under each poster is its bitrate and size.

### Changed

- Search shows movies, shows and episodes first, then music, then Live
  TV, then people, the closest matches first in each.
- A Live TV channel whose connection someone else takes over stops at
  once and says who or why under "Live TV stopped", with Watch again,
  where it said only "The server stopped this stream."
- Search finds up to 200 titles, people and Live TV channels each, where
  it stopped at 100 titles, 12 people and 12 channels. People and
  channels past 12 need a server from the same release.
- The rail's entries are smaller, as on the other TV apps, and it lists
  five libraries (four beside Live TV) instead of three before Libraries
  takes Collections' place.
- A library's sorts are the other apps' for its kind: shows no longer
  sort by duration, and music sorts by title, date added, your rating and
  last played.

## [0.1.3] - 2026-11-02

### Changed

- Starting a stream with VobSub or DVB subtitles no longer has the server
  copy them out of the film for nothing: Kodi has them drawn onto the
  video, and on a network share the copy could read the whole film.
  Needs a server from the same release.

### Fixed

- Stopping a show or movie no longer turns its subtitles off for the next
  time: Kodi turns them off as it stops, and that could be saved as the
  choice. A track changed in Kodi's player is saved once it has held 2
  seconds, so one changed just before stopping isn't.
- Changing the audio no longer turns a show's or movie's subtitles off for
  the next time when Kodi couldn't show them (PGS whose file didn't load):
  the add-on turns them off then, and that was saved with the audio.

### Security

- Before the token goes to the server's address, the server proves it is
  the one Kodi signed in to, at that address: the access token waits for a
  proof made on this network within the half hour, the refresh token, a
  profile's PIN and signing out for one made then. Another device at the
  address on another network gets nothing, nor does one passing the
  challenge on to the server from elsewhere; Pley says another device
  answers at the server's address. One that takes the address on Kodi's own
  network may get an access token (an hour's) within the half hour, never
  the refresh token. A sign-in from before starts checking within the hour,
  as its token is renewed.
- After Change server, a request still waiting on the server left behind
  is never sent there again with the new server's token: when that server
  refuses its token, it gets nothing more and the request ends signed out.
- The server left behind can't sign the add-on out of the new one either,
  by refusing late a token renewal it held.

## [0.1.2] - 2026-11-02

### Fixed

- A wrong PIN, or too many, asks again with the reason in the dialog's
  heading, and the profile in use shows its lock on "Who's watching?".
  Switch profile in the settings asks the PIN of a profile that got one
  after the list was loaded.

## [0.1.1] - 2026-11-01

### Added

- Requests: ask for movies and shows the server doesn't have yet. Discover
  searches TMDB and lists Trending this week, Popular movies, Popular
  shows, Coming to cinemas and Popular anime, each title with its badge
  ("In library", "Requested", "Declined"); OK does its one main action
  (Request, Open, Tell me too…) and the rest is in its context menu. A
  show's seasons each say their state, and Which seasons? picks the ones
  to ask for. Needs a server with requests turned on; for a sign-in from
  before, Discover offers "Sign in again".
- Your requests: each request's stage ("Waiting for approval",
  "Downloading 42% · in 20 min", "Ready to watch"…), what it says and when
  it was asked for, with Withdraw and Stop following. Administrators get
  Requests, opening on Needs attention, with filters (Yours for their
  own), Approve, Decline, Decline with a reason… (typed on Kodi's
  keyboard), Mark as added by hand and Delete. The entry carries the
  number of what is new or waits.
- Search shows On TMDB after the libraries' results, and a library show's
  menu has Request more seasons. In Pley's look, the profile's menu opens
  Discover and Your requests in Kodi's lists, search has an On TMDB row,
  and a show's More has Request more seasons.
- "“Heat” is ready to watch." pops up with the poster as soon as it is
  ("Season 2 of “X” is ready to watch." for a show), and as Kodi starts
  for news that came while it was off; never over a playing video, where
  the last three wait for it to stop.
- Signing in with a code says when the server requires two-step sign-in:
  the phone that approves the code sets it up for whoever hasn't.

### Fixed

- Dolby Vision the server repackages (with HDR10+, or profile 7 outside
  CoreELEC) plays as its HDR10 or HDR10+ base layer, as the server says,
  instead of being sent as Dolby Vision that Kodi showed as HDR10.
- On CoreELEC, Dolby Vision with HDR10+ plays as Dolby Vision, as it is,
  rather than as its HDR10+ base layer (with a server from the same
  release).
- The rail of Pley's window shows or drops Live TV as soon as it is set up
  or its last source removed, without reopening the window.
- Live TV's guide says Today, Tomorrow and Yesterday on the days daylight
  saving starts or ends too: a programme just after midnight tomorrow
  showed its date, or the day after tomorrow showed as Tomorrow.

## [0.1.0] - 2026-10-30

### Added

- Live TV, where the server has channels: in
  the rail after Home, the categories (Search, Favourites, Recently
  watched, All channels, then the groups, a region's gathered under it),
  the channels of the one shown by number with what's on now and how far
  into it, a page at a time, and the focused one's programme and what
  comes next beside them; a channel's schedule; number keys to go to a
  channel. Kodi's lists have the same categories. A channel plays in
  Kodi's own player as the provider sends it (Kodi deinterlaces; surround
  sound passes through), Next and Previous change channel within its
  category, and every connection in use says what holds each, with Watch
  here instead where it may be taken over. Search finds channels too. A
  channel has no pause, back or forward, as in every app. Lineups of tens
  of thousands of channels open at once. Needs a server with Live TV.

### Security

- Plain http goes only to addresses on the home network, checked on the
  connection: sign-in codes and tokens never cross the internet
  unencrypted. Use the server's https address from elsewhere.
- The proxy refuses a negative or unreadable Content-Length, and checks
  its secret in constant time.

### Changed

- The sign-in page names this app by its address on
  `pley-media-server.github.io`. It needs a server from the same release,
  which keeps it signed in.
- Its links point at `github.com/pley-media-server/pley`.
- PGS subtitles come to Kodi as a `.sup` file beside a converted stream,
  or for a `.sup` file next to the media, rather than burned in: the
  picture keeps its quality and HDR. Needs a server that makes them.
- Buttons and rows read in sentence case, as in the other apps: "Skip intro",
  "Skip credits", "More like this", "Cast & crew", "Guest stars". Sign out
  asks "You'll be signed out of <server>."

### Fixed

- Automatic quality no longer leaves the original for a wait the server
  caused (a slow disk, a remux catching up): a wait of 2 s or more counts
  only on a network the proxy measured below 1.5 times the file's bitrate
  in the last 2 minutes, or, where it measured nothing (a direct play),
  the second such wait within 5 minutes.

## [0.0.1] - 2026-10-29

### Added

- First release with a version of its own (builds before it carried 0.2.0,
  the version every app shared).

[Unreleased]: https://github.com/pley-media-server/pley/compare/release-2026-12-29...HEAD
[0.1.24]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-29
[0.1.23]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-23
[0.1.22]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-22
[0.1.21]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-19
[0.1.20]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-17
[0.1.19]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-12
[0.1.18]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-10
[0.1.17]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-09
[0.1.16]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-06
[0.1.15]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-04
[0.1.14]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-28
[0.1.13]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-27
[0.1.12]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-24
[0.1.11]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-22
[0.1.10]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-20
[0.1.9]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-18
[0.1.8]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-12
[0.1.7]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-06
[0.1.6]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-05
[0.1.5]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-04
[0.1.4]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-03
[0.1.3]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02.2
[0.1.2]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02
[0.1.1]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-01
[0.1.0]: https://github.com/pley-media-server/pley/tree/94985f768f39f4a230060cb47af9498ee8779ddf
[0.0.1]: https://github.com/pley-media-server/pley/tree/7e14bb9d498d054a73b2176cd8949b6864ffacd9
