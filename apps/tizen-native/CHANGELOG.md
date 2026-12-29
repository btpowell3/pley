# Changelog

Notable changes to Pley for Samsung TV, native (Tizen .NET), newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `release-<date>`; [docs/RELEASING.md](../../docs/RELEASING.md)
describes how they are made.

## [Unreleased]

## [0.1.27] - 2026-12-29

### Added

- The version of a movie or an episode you pick is remembered, and a
  movie's default version is marked in the Version list.
- Browse a mixed library's movies and TV shows together, under Titles and in
  collections.

### Fixed

- A film goes on by itself when the TV interrupts it as it opens, as 2024 TVs
  can, instead of ending in "Can't play this item".
- Playing on after a pause shows at once in the dashboard and on your other
  devices.
- Settings → Playback details shows them over the video.
- A file of a kind the TV doesn't know, such as an old AVI, plays converted by
  the server.
- Back from playing a title, its page's Details keep their distance from the
  buttons.
- In a film with DTS, the audio track that plays is the one shown as chosen,
  not the one beside it.
- Audio in German, Chinese or Finnish can be picked on 2024 TVs.

## [0.1.26] - 2026-12-23

### Added

- Live TV has Recordings, beside Guide and Channels, while there are some:
  recorded shows and films play from there, resuming where you stopped.

## [0.1.25] - 2026-12-22

### Fixed

- Along a season's episodes, the metadata line at the top follows the
  episode focus is on: its air date, runtime and rating, not the page's.
- Back from Switch profile goes back to the page you were on, instead of
  leaving the app.

## [0.1.24] - 2026-12-19

### Changed

- Search lists the title you typed first.

## [0.1.23] - 2026-12-17

### Changed

- Errors about TMDB's key or subtitle search point to Settings → Metadata
  on the web.

## [0.1.22] - 2026-12-12

### Added

- Japanese (日本語).
- Korean (한국어).

### Fixed

- A message in Chinese that the app ends with a full stop ends in "。"
  rather than ".".
- A request's note in Chinese, such as why it couldn't be sent and when it is
  tried again, has no space after "。".
- In Chinese, a date in the Date format picked names its month "12月" even on a
  TV that has no Chinese names for months, rather than in English.

## [0.1.21] - 2026-12-10

### Added

- Turkish (Türkçe).

### Fixed

- Live TV's group search finds a name with a dotless ı ("IŞIK" finds
  "Işıklar"), as it already found one with a dotted İ.

## [0.1.20] - 2026-12-09

### Fixed

- Play resumes a movie or episode stopped part way through a rewatch, and
  its tile shows how far it got.
- Live TV no longer covers a channel's picture with the radio card when
  the TV's player doesn't say how big the picture is.

## [0.1.19] - 2026-12-06

### Added

- German (Deutsch).
- A Date format and a Time format in Settings, apart from the language;
  Automatic follows the server's defaults.

## [0.1.18] - 2026-12-04

### Added

- Pley is also in Polish, picked with the globe before signing in or under
  Settings → Profile → Language.

## [0.1.17] - 2026-12-01

### Changed

- The player's Previous, Play/Pause and Next show no name under them when
  focused: their icons say what they do. The other buttons keep theirs.

## [0.1.16] - 2026-11-28

### Added

- The themes and accents, picked under Settings → Appearance and kept for each
  profile on this TV.

### Changed

- The profile's avatar at the top of the rail shows its picture, as
  Settings and Who's watching? do, and every avatar keeps the profile's
  color under any theme.
- Up Next's card shows the next title's name without its picture, so it
  covers less of the credits. Its countdown is in Play now: "Play now (7)"
  with a sweep that fills the button.
- Skip Intro and Skip Credits show on their own for 8 seconds as an intro
  or the credits begin, then only with the controls, so they don't sit
  over the picture for the whole segment. Once they go, OK and the arrows
  work as with nothing on screen.

### Removed

- The player's controls no longer say "Ends at" with a time under the
  clock while paused: the time left stays by the scrubber.
- The sleep timer is gone, from videos and music.

## [0.1.15] - 2026-11-27

### Added

- Live TV plays a channel as the provider sends it when the TV decodes it,
  and Info in the live player's controls opens Playback details.

### Changed

- Playback details name Rockchip MPP when a Rockchip server's video
  engines made the transcode.

### Fixed

- A title whose size isn't known yet shows none, not "0 B".

## [0.1.14] - 2026-11-24

### Changed

- Movies, shows and music without a picture show Pley's mark on their
  placeholder instead of their title, which the caption under it shows.
  The mark has a glyph for the title's library: a clapperboard for movies,
  a TV for shows, notes for music, and the logo's play for the rest.

### Fixed

- Up Next no longer comes during credits that something follows (an
  after-credits scene, a show's last minutes); it comes at the end instead.

## [0.1.13] - 2026-11-22

### Fixed

- A video whose audio the TV can't play plays with the audio converted by
  the server, or another track, instead of failing after a transcode.
- Traditional Chinese uses the words people use in Taiwan, such as 影集 for
  a show, 單集 for an episode, 藝人 for an artist, 類型 for a genre, 項目
  for an item and 設定檔 for a Dolby Vision profile, and quotes with 「」.

## [0.1.12] - 2026-11-20

### Added

- Simplified and Traditional Chinese.

## [0.1.11] - 2026-11-18

### Added

- A library's Collections are grouped by category, and can be narrowed
  to one category; a collection's page shows its category.
- A row's See all opens the collection it shows, and a Home row of
  collections of the same title in several libraries opens them together.

### Changed

- Recommended no longer ends with a row of every collection: it shows
  the rows administrators chose.

## [0.1.10] - 2026-11-16

### Fixed

- A movie or episode with several versions plays the same version from
  its page as from Home and Continue Watching: the one this TV plays
  best, unless you pick another. The page's badges and tracks are that
  version's.

## [0.1.9] - 2026-11-12

### Added

- When the server has video transcoding turned off, the Quality menu
  offers only Original.

## [0.1.8] - 2026-11-08

### Added

- Home's hero features the newest movies and shows you haven't watched,
  as the web and Android do, each with why it's there, Play, Info and My
  List. Right from its last button goes to the next title, and it turns
  to the next by itself every few seconds while you aren't pressing
  anything. Continue Watching is the first row under it.

## [0.1.7] - 2026-11-06

### Added

- Pley in French and Spanish: the app shows your profile's language, else
  the TV's, else the server's, and starts in the last one it showed. Settings
  → Profile → Language chooses it for your profile on every device, or
  Automatic. On a server from before languages, which can't keep your
  account's, the Language row keeps your choice on this TV.
- A globe at the bottom right of Choose your server and the address
  screen, and at the top right of the sign-in code, picks the TV's language before anyone signs in:
  Automatic (the TV's own), English, Français or Español. The TV keeps the
  choice, and a profile set to Automatic uses it.
- Someone else in your household can cast to the TV from their phone or
  browser while it is on your profile: the TV switches to their profile
  (their phone or browser asks their PIN, not the TV) and plays what they
  sent. A switch that fails says so and plays nothing.

### Changed

- The TV starts straight into Home as the profile it was left on when it
  has no PIN, where a household of several profiles was asked "Who's
  watching?" each time. A profile with a PIN still asks first, and Switch
  profile still shows every profile. Settings' Always start as
  calls this Profile used last, where it said Ask who's watching.
- Your phone or browser's play, pause, seek, skip, audio, subtitles or
  quality on a film or episode playing on the TV says what it did for 2 s
  at the top right ("Paused", "+30 s", "Jumped to 12:34", "Audio: …"),
  without the player's controls; a pause from there doesn't keep the
  controls on screen until you press a key on the TV.
- A programme's details in Live TV have Watch and the favourite side by
  side, the favourite a star as in the live player, filled for a
  favourite, where Remove from favourites was a wide button under Watch.
  In the live player, the star no longer shows its words under it, which
  ran under Channels.

## [0.1.6] - 2026-11-05

### Changed

- Requests: a sign-in from before the app could ask says "Sign in again to ask for movies
  and shows" without a second line, and its button reads Sign in.
- The icon shows Pley's name under the mark, as the other apps in the
  TV's apps bar show theirs, in the Android app's icon's colours.
- Picture subtitles show within a second of a film's picture and of a
  seek: the app reads the pictures around the film, then those ahead as
  it plays, rather than the whole track (20 MB for a film's PGS) each
  time the film opens.
- Back from a film, Home and the film's page answer sooner and don't
  blink: Home updates its tiles in place, the film's page draws its
  updates once, and what didn't change stays as it is.
- A seek plays again in under a second, where it took about two; a film
  resumed part-way buffers 1.5 s before it plays, so its sound doesn't
  break off in its first second.
- A film opening or seeking shows one spinner until its picture moves,
  where it went and came back over the black.
- Holding Left or Right in the chapters glides through the cards.
- A film the TV's player says has ended part-way plays on from there, and
  a seek before where a resumed film's stream begins opens it there under
  the black, where the TV's menu showed.
- A film resumed part-way starts sooner: the TV's player begins at the
  resume point rather than fetching the film's start and seeking, its
  playlists are asked for while the player is set up, and the screen and
  its spinner keep moving while the film opens.
- The native app's icon, and its debug build's, are square, as the TV's
  menu draws the other apps, where they were wider than the rest.
- Picture subtitles (PGS, VobSub, DVB) show within a few seconds of a
  playback starting or a seek, where they could take up to a minute: the
  TV tells the server where it plays, and the server reads those around it
  first.
- Search shows movies, shows and episodes first, then music, then
  people, the closest matches first in each.
- A Live TV channel whose connection someone else takes over stops at
  once and says why, under "Live TV stopped", with Watch again, where it
  said so only once its picture had stopped, after a video's "Playback was
  stopped by the server's administrator." "Live TV stopped" stays when the
  app is hidden and shown again, until Watch again.
- The native app's rail has smaller entries and lists up to six
  libraries, where four or more went behind Libraries; nothing leaves the
  rail to make room for Live TV, Now Playing or a USB drive any more, and
  the entries scroll between the avatar and Settings when they don't all
  fit, keeping the focused entry fourth from the top, as the app's lists
  keep theirs.
- The native app's search rows hold every result, up to 200 titles, 200
  people and 200 Live TV channels, where they stopped at 60 titles and 12
  people and channels. A row makes its tiles as focus comes near them, so
  a long one shows as quickly as a short one.

### Added

- Pley's releases have the app's package, `pley-samsung-native-<version>.tpk`,
  to sign with your own Samsung certificate and install on a TV in Developer
  Mode, without building the app. The package carries Pley's licence and
  the full licences of the libraries in it (`NOTICES.txt`).
- Your phone or browser changes the quality of a film or episode playing
  on the TV, as the player's own Quality does, and sees which is picked.
- A film or an episode sent from your phone or browser plays with the
  audio and subtitles picked on its page there.
- Your phone or browser plays a film, an episode, a show, an album, an
  artist, a track, a playlist or a Live TV channel on the TV ("Play on…"):
  it starts as the TV's own Play would, in place of what plays, and the
  TV says "Playing from" the device it came from.
- Your phone or browser changes the audio and subtitles of a film or
  episode playing on the TV, as the player's own Audio and Subtitles do,
  and sees which play.
- Your phone or browser controls what plays on the TV: a film or episode
  plays, pauses, seeks and skips, and goes on to the next one; music does
  the same, and goes back a track; Live TV changes channel. Live TV
  stopped from another device, or by the server's administrator, stops
  on the TV and says who, with their message.
- Discover and requests, as on Android TV: Discover in the rail for a
  profile that may ask (else Your requests, Requests for administrators)
  with its number; TMDB's rows, a hero and a title's page with Request,
  Tell me too and Which seasons?, though a title a library has whole
  opens its library page, where it plays; a row's See all; the requests with
  their tabs, filters and actions; Discover's row in Search; a library
  title's request and Request more seasons; and a pop-up when something
  asked for is ready to watch. Sign-in asks for requests and approvals
  where the server offers them, and Settings → About credits TMDB.
- The profiling build traces the network, the Wi-Fi link and the TV's CPUs
  once a second, times each step of opening, seeking and closing a film,
  and takes commands to measure the network (`speed`, `wifi`) and to try
  other buffering (`buffer`, `rebuffer`, `trim`).
- A profiling build of the native app is an app of its own, "Pley (debug)",
  with the app's icon under a yellow DEBUG ribbon, set in from the corner so
  the TV's rounded corners leave the word whole, and it installs beside the
  app rather than in its place. The metrics
  listener takes its screenshots and presses the remote's keys for it, so
  the app can be driven from the computer. A command reaches the TV at
  once, where the app asked for one every second. It records an animation
  frame by frame, slowed down, for a pull request to show
  (`scripts/mark-animation.mjs`).
- A native app for Samsung TVs with Tizen 9, beside the web app: so far the
  Android TV app's "Choose your server" screen, with servers found on the
  network, an address typed on the TV's keyboard and forgetting a server; its
  sign-in with a code and a QR code, the tokens kept sealed by the TV's key
  manager; Who's watching? with PINs; and Home, with the hero, the
  server's rows and the rail; item pages, with seasons and episodes, Extras,
  Cast, More Like This and the side panels; in Roboto as on Android, driven
  by the remote, a held key sliding a row along under a still highlight;
  pictures load as rows come near the screen, and a tile without one shows
  its title on a gradient of its own, as on Android.
- Library pages in the native app: the name and tabs, the chips (Sort,
  Filter, Unwatched, Genre, Year) and their side panels, the grid of
  posters with the A to Z jump, Recommended and Collections; and the
  Libraries page, where the profile can sort them. The rail's libraries open
  them.
- A tile's actions in the native app: OK held or the Menu key on a tile on
  Home or a library page opens them in a side panel (Play, the watched
  marks, Continue Watching, My List and the pages they lead to).
- Playlists in the native app: the rail's Playlists opens their covers, and
  a playlist's page plays or shuffles it; holding OK or More on an entry
  plays from it, goes to it, moves it up and down or removes it, and the
  playlist can be renamed or deleted.
- Adding to playlists in the native app: "Add to playlist" on an item or a
  tile's actions opens a side panel to add it to one of your playlists or
  name a new one; New playlist makes an empty one for movies and TV or
  music, and a library's "Save as…" saves its filters as a smart playlist.
- Item pages in the native app end with Details: who made it and the
  facts, the versions (OK chooses which plays) and Media info, which OK
  opens: each file and every stream in full.
- Rows with more than they show end with See all, which opens the library
  sorted and filtered as the row is (Recommended's collections: the
  Collections tab).
- Playing in the native app: a session on the server with the TV's
  capabilities, as the web Samsung app reports them, on the TV's own
  player; Left and Right seek 10 s, presses adding up and a held key
  scrubbing; the title, clock, scrubber and Play/Pause over a scrim; where
  it stopped goes to the server.
- Search in the native app, from the rail: OK on the field opens the TV's
  keyboard, results come as you type, in rows (People, Movies, Shows,
  Seasons, Episodes, Artists, Albums, Tracks), and the last 10 searches
  show as chips before you type.
- People's pages in the native app, from Cast on an item's page or from
  search: the photo, the name and what of theirs is in your libraries,
  then a row per role (Acting, Directing…) with the year and the part
  under each title.
- Collections in the native app: the rail's Collections lists every movie
  and show library's collections, a row each; a collection's page has its
  backdrop, TMDB or Smart badge, what it holds, Play and Shuffle, and its
  titles in a grid that scrolls up over the backdrop.
- Watch history in the native app: the profile's plays, newest first, with
  when and on which device; OK opens one, the cross or OK held removes it,
  and Show more loads the next 15. It opens from Settings' Profile.
- Settings in the native app, from the rail, as on Android TV: Profile
  (switching profile, the audio and subtitle defaults, Watch history,
  sorting libraries, always starting as a profile, and the account on the
  web, with its address and QR code), Playback (quality, the next episode
  by itself, playback details), Audio (passing surround sound through per
  format, which the TV now tells the server when it plays), Subtitles and
  display, Server (switching server), the TV's facts, About with the
  licences, and Sign out, which asks first. Choices open in a side panel.
- Diagnostics in the native app, from Settings: the app's version and the
  TV's facts, then what it tells the server it plays (HDR, the decoders and
  their limits, the sound it decodes and sends to a receiver, the streams
  it reads), a line each, with Check again if the check fails.
- Live TV in the native app, in the rail after Home while the profile has
  channels: the categories under the search (Favourites, Recently watched,
  All channels, the provider's groups and regions), and the guide, which
  moves through time with Left and Right and pages with Channel up and
  down, or the channels as tiles; OK held, Menu or Info opens what's on
  with Watch and the favourite. It opens as it was left, at the channel
  last watched.
- Watching Live TV in the native app: the channel full screen on the TV's
  own player; Up, Down and Channel up and down change channel, number keys
  tune one; OK shows what's on with the channel list and the favourite,
  Info shows what's on for a moment, Menu or Guide opens the channel list,
  where another group or a search can be chosen. A channel that doesn't
  start says why, with Try again or, every connection being in use, Watch
  here instead. The channel lets go of its connection while the app is
  hidden and tunes again when it comes back.
- The native app's player plays as Android TV's does: it chooses how the
  file plays with the TV's capabilities, recovers by itself from a stall
  or a format the TV refuses, waits for a server out of reach
  ("Reconnecting…") and plays on where it was, and says why it can't play,
  with Try again and Back. It pauses when the app goes to the background.
- Subtitles in the native app's player: text subtitles over the video in
  Settings' size, background, font and position, gliding up above the
  controls while they show; the remote's CAPTIONS key turns them off and
  back on. Skip Intro and Skip Credits, Up Next with its countdown (the
  next episode, or the next video of a playlist or collection), seek
  previews while scrubbing, chapters on the scrubber with Previous and
  Next, how it plays beside the clock, and messages at the top right. A
  playback the server stops says why and leaves after 20 seconds.
- The native app's player has Android TV's control row and side panels:
  Subtitles (the track, Sync, and the subtitles' size, background, font
  and position), Audio, Quality (with Play original after it switched by
  itself), Sleep timer, Speed where the TV plays other speeds, and Info,
  the playback's details, read again each second; Chapters opens the
  chapters' cards over the scrubber. The sleep timer says "Pausing in
  30 s" with Keep watching before it pauses.
- Music's pages in the native app, from a music library, Home or search:
  an artist's page with their picture, Play and Shuffle for every track of
  theirs and their albums, newest first; an album's page with its art, the
  artist (which opens their page), its rating and its tracks by disc, where
  OK plays the album from a track or pauses the one playing. Music plays on
  behind the other pages, and pauses for a film or a channel.
- Now Playing in the native app, in the rail while music plays: the album
  art, the track, the scrubber (Left and Right seek 10 s), Shuffle,
  Previous, Play/Pause, Next and the sleep timer, and the queue, where OK
  plays a track. It dims after two minutes without a key. The remote's
  media keys play, pause and skip the music from any page; it pauses while
  the app is hidden and plays on when it comes back.
- Picture subtitles (Blu-ray PGS, DVD VobSub and DVB) in the native app's
  player, drawn by the app as the web app draws them: a film plays on as it
  is when one is chosen, and Sync moves them like text. A server too old to
  send them has them burned into the video instead.
- In the native app's player, OK with the controls hidden shows them on
  the scrubber, as Up does, rather than pausing; OK on the scrubber plays
  and pauses. Seeking with Left and Right waits for OK, as YouTube's TV app
  does: the preview shows where it goes, OK goes there, Back lets it go,
  and it goes by itself 5 s after the last key; a held key runs faster the
  longer it's held. While a seek waits, Up opens the film's chapters as a
  row of cards in the preview's place and size (each one's picture, name
  and start), the video playing on: Left and Right go through them,
  moving the scrubber to each one's start, and OK goes there. Chapters named only for where they start
  ("00:06:19.212") are numbered instead. The scrubber is blue up to its
  thumb while seeking. Skip Intro and Skip Credits show over the scrubber
  as on Android TV, where Up reaches them, and give way to a seek's preview
  and the chapters. As each item begins playing (the next episode by
  itself too), its title shows at the top for a few seconds.
- Back on the native app's first screen asks "Exit Pley?" (Cancel, Exit) as
  the web Samsung app does, rather than leaving at once.
- The native app's Home no longer pauses to draw its rows again when the
  server's answer is the same as what it shows.
- The native app's rows (Home, libraries, item pages) show sooner: the
  tiles past the screen's edge are made just after, and the app no longer
  pauses to save what is already saved.
- The native app's tiles draw their badges as the Android app's do: a
  quality badge that doesn't fit the tile is left out rather than running
  past its edge, the unwatched count sits on the accent and the watched
  tick is an accent check, both with square corners.
- A library's posters in the native app show 4K and the dynamic range (DV,
  HDR10) when it is sorted by bitrate or filtered by resolution or dynamic
  range, as the other apps do, and otherwise no quality badges: no codec
  and no lower resolution.
- Library pages in the native app filter movies and shows by resolution
  (4K, 1080p, 720p, SD) and dynamic range (Any HDR, HDR including Dolby
  Vision and HDR+, Dolby Vision, HDR+, HLG, SDR), where the server offers more than one of them: in the
  Filter panel after Year, with a chip saying the one chosen. Clear
  filters and Save as… take them in, and the library opens with them as it
  was left.
- Live TV in the native app starts a channel in about 2 seconds, from its
  stream as the provider sends it, where it waited for the server's first
  segments before; channels with surround sound the TV decodes (AC3) play
  that way too. A channel the TV can't play this way falls back to the
  server's HLS by itself.
- Changing channel in the native app no longer flashes the TV's menu; a
  channel buffers as on Android and shows its picture as soon as it moves.
- In the native app's live player, the controls go once a channel is
  picked from the list they opened, and Back no longer leaves the channel
  while they seem to show.
- OK on the native app's live player opens the channel list at once;
  holding OK shows the controls (the list, the favourite), as OK did.
- The native app's seek previews and chapter cards show a widescreen
  film's frames letterboxed, as the film plays, rather than stretched to
  fill their box.
- In the native app's libraries, focus stays on the chip after a sort or
  filter is chosen, where it was lost and no key moved it; anywhere a page
  draws a row again under focus, the next key brings focus back to it.
- The native app's cast and crew circles no longer sit on dark squares.
- The native app no longer stops answering, or closes, after a film's
  chapters were looked through or its picture subtitles were on: it holds
  only the chapter pictures near the one shown, lets them go as the player
  goes, and reads a film's subtitle pictures once rather than every few
  seconds while the server makes them.
- Picture subtitles chosen in the native app wait up to a minute, as
  Android's do, for a server that hasn't made them yet, rather than saying
  after 10 s that they couldn't be loaded.
- Films start about half a second sooner in the native app: the player
  starts once it has as much as Android's does, and asks for the film
  while its screen is being made.
- Back in the native app's Live TV guide goes to the categories, then the
  rail, rather than straight to the rail.
- The native app's "Exit Pley?" is a narrower dialog.
- The native player's Info says "TV network speed", how fast the video
  reaches the TV, beside the server's Speed: a video that stalls with the
  server keeping up has a network that can't carry it.
- The native app's search finds Live TV channels, as Android TV's does: by
  name, number or what's on, in a Live TV row after the titles and before
  People, each tile with the channel's logo, number and what's on. OK
  plays the channel, changing channel among every channel.
- Signing in to the native app with a code says when the server requires
  two-step sign-in: the phone that approves the code sets it up for
  whoever hasn't.
- The native app's rail opens and closes as Android TV's does: it widens
  with its labels fading in, the page behind it dims, and its entries grow
  and shrink as focus moves; with Reduce motion, it opens in place.
- Coming back from a film in the native app, posters already shown stay
  as they were rather than flashing to their titles and fading in again.
- Holding Up or Down in the native app's libraries slides the posters
  under a highlight that stays still, as rows do for Left and Right.
- The native app's seek preview keeps its picture inside its rounded
  edge, where the picture's square corners showed past it and its sides
  covered the edge, so it seemed wider than its box.
- A channel's number and favourite star in the native app's Live TV
  cards stay on top of its logo, which covered them once it loaded.
- Posters in the native app no longer stay empty, until the app starts
  again, after a library's sort or filter changes while they load.
- In the native app's player, the seek preview and the chapters' cards
  show their pictures as soon as the server has made them, where a card
  asked before then stayed an empty box; a chapter whose own picture the
  server lacks shows the preview at its start.
- What the native app stops stays stopped: Up Next no longer moves on
  after it was stopped, a sign-in code no longer changes while it is
  read, and the subtitles and the reports to the server no longer do
  more work after each seek or pause.
- Signing out of the native app goes back to signing in each time, also
  after signing in again to the same server.
- The native app follows the server's events while it shows, as the other
  apps do: its pages change with what changes on the server and on other
  devices, and Home and the libraries show their scans. Back from a film,
  its page has the new resume point and watched mark.
- Held keys and a held OK keep working in the native app on a TV that has
  been on for more than 106 days.
- Choosing a profile in the native app no longer leaves Who's watching?
  stuck when the server fails to send the profile's libraries after the
  switch: the app goes on as that profile, and the pages offer Retry.
- Exiting the native app while music plays ends the music's session on
  the server, with where it stopped.
- The native app's Info no longer closes the app during a film: it reads
  the TV player's stream details once, and again when the picture changes,
  rather than every second; it opens with them, where it said "Asking the
  server…" for a moment first.
- Switching to a Japanese (or other) audio track in the native app works
  where the file names its language in three letters and the TV in two
  ("jpn", "ja"); the player no longer starts again at each try.
- The native app's animations (a tile's focus, a film's title as it
  begins, pictures fading in) are held while they run, where one could be
  collected mid-way and close the app.
- The native app's black bars meet a letterboxed film's picture exactly,
  whatever its shape, where a sliver of the TV's menu could show between
  them.
- Picture subtitles (PGS, VobSub, DVB) in the native app no longer close
  the app as a track still being made comes again: the same picture is
  kept, and an old one's texture goes a second after it leaves the screen.
- Videos on a USB drive play in the native app: the rail's USB drive,
  while one is plugged in, lists its folders and videos; a video plays in
  Pley's player from where it stopped, with its audio tracks, chapters,
  HDR, its own subtitles and the subtitle files beside it (UTF-8, UTF-16 or
  UTF-32, or Windows' Western code page, as in the Android app; 2 MB at
  most).

### Fixed

- Live TV's channel up or down, still finding the next channel when another
  is picked from the list or the app goes to the background, no longer
  changes channel a moment later.
- A single press of a direction moves focus once: a held key starts
  moving focus by itself after 400 ms, as on Android TV, where it started
  after 180 ms and a slow press moved focus twice.
- On a Discover title's page, a round button's label (Overview, Details)
  shows under the button, where it was drawn over the line under the
  buttons ("Someone asked for it already").
- The rail's entries scroll between the profile and Settings, where those
  past the ninth were drawn over Settings, and those scrolled past the top
  over the profile.
- A film the TV can't play falls back one step at a time, to a conversion
  of its audio before one of the whole film: the TV's player says a failure
  twice, and the second skipped a step and started a second session.
- The rail's grey panel fades into the dark under its entries over the
  last of its slide closed, where it went at once at the end.
- Blu-ray subtitles that show two pictures at once, the first one forced,
  show both, and a picture the disc crops shows cropped.
- On an item page in the native app, Details moves as on Android TV: a
  version or Media info moves it up only as far as keeps that row on the
  screen, nothing of it shows under the title and summary, Down reads on
  through open Media info a step at a time to its end, where a file's
  streams taller than the screen were cut off, and it comes back down
  under More Like This when focus goes up, where it had stayed over the
  row's titles.
- An item page's "Details" and "Versions" headings show in the native app,
  where the rail covered them.
- An empty USB drive's page keeps focus, so the rail closes rather than
  covering its message, which shows under a folder icon; at the drive's top,
  the line under the title is the folder's path ("/Films/2019"), and "/"
  at the drive's top beside how full it is. The page's title is the drive's
  make and model ("Kingston DataTraveler 3.0").
- The rail marks the page a rail entry opened, not Home, when the page has
  nothing to focus yet, as the first page opened after Who's watching?.
- The native app's rail keeps focus on its entry when its entries change
  (a library scan, Live TV's channels, Now Playing, a USB drive), or puts
  it on the entry now in its place, where nothing showed focus and Down
  went to the avatar.
- Diagnostics, Remove from My List and Settings' audio and subtitle rows
  show their icons.
- The native app carries none of the profiling build's code: its marks, the
  listener, screenshots and remote keys were compiled into it, unused.
- A film's audio track, chosen or saved, plays from the start: it was asked
  for before the TV's player was ready, and the first track played. Beside a
  TrueHD track the TV leaves out, the right track is chosen, and Info shows
  the track playing.
- Live TV no longer pauses for a quarter of a second as it opens and as a
  channel is left, with a provider's hundreds of categories, and moving
  through the guide is smoother: a row's programmes are painted again
  rather than made again as focus moves, and a long description is cut to
  what the panel shows.
- Settings' Always start as no longer starts the TV as a profile with a
  PIN without it: the start opens on that profile's PIN pad, and Back shows
  the other profiles. While the TV doesn't know whether the profile it was
  left on has a PIN, the start asks "Who's watching?".
- The app no longer closes now and then as a screen is left (a disc's
  titles, the Live TV guide, a film): a view tidied up after it had gone
  stopped an animation that had gone with it.
- Too many wrong PINs for the profile the TV starts as say how long to
  wait, as a switch does, rather than "a few minutes".
- The player's Subtitles panel lists the subtitles' size, background, font
  and position only while text subtitles show, where they change
  something: picture subtitles keep their own look, and subtitles off have
  nothing to style.

### Security

- A crafted file's picture subtitles (PGS, DVB, VobSub) can no longer keep
  the app busy: decoding one moment of them stops after a set amount of
  work, far more than real subtitles take, and that moment isn't shown.
- A crafted file's picture subtitles can no longer run the app out of
  memory, as in the Samsung web app: a track is read up to 100,000
  samples and 512 MiB, a moment's pictures are a 4K screen's pixels at
  most (2 pictures for PGS, 32 for DVB), and the frames kept decoded hold
  128 MiB besides the one showing. Real subtitles show as before.
- Pictures leaving the screen, whose copies and textures go a second
  later, hold 128 MiB at most: past that, a crafted file's subtitles
  changing every moment wait for some to go before the next show.
- Before the token goes to the server's address, the server proves it is
  the one the TV signed in to, at that address, as in the Samsung web app
  and on Android: the access token waits for a proof made on this network
  within the half hour, the refresh token and a profile's PIN for one made
  then. Another device at the address on another network gets nothing, nor
  does one passing the challenge on to the server from elsewhere; the TV
  says "Another device answers there." One that takes the address on the
  TV's own network may get an access token (an hour's) within the half
  hour, never the refresh token. A sign-in from before starts checking
  within the hour, as its token is renewed.

## [0.0.1] - 2026-10-31

### Added

- The version of the builds made by hand before the app had releases.

[Unreleased]: https://github.com/pley-media-server/pley/compare/release-2026-12-29...HEAD
[0.1.27]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-29
[0.1.26]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-23
[0.1.25]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-22
[0.1.24]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-19
[0.1.23]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-17
[0.1.22]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-12
[0.1.21]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-10
[0.1.20]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-09
[0.1.19]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-06
[0.1.18]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-04
[0.1.17]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-01
[0.1.16]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-28
[0.1.15]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-27
[0.1.14]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-24
[0.1.13]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-22
[0.1.12]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-20
[0.1.11]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-18
[0.1.10]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-16
[0.1.9]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-12
[0.1.8]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-08
[0.1.7]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-06
[0.1.6]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-05
[0.0.1]: https://github.com/pley-media-server/pley/tree/5f6405a7af22a8102cb0ebfa414c66492e161102
