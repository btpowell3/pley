# Changelog

Notable changes to Pley for LG TV (webOS), newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `release-<date>`; [docs/RELEASING.md](../../docs/RELEASING.md)
describes how they are made.

## [Unreleased]

### Fixed

- A movie or an episode stopped late in a longer version shows as started, and
  a shorter version starts over instead of ending at once.
- Videos show their picture on webOS 4 TVs.

## [0.2.0] - 2026-12-29

### Added

- The version of a movie or an episode you pick is remembered, and a movie's
  default version is marked in the Version list.
- Audiobooks: book libraries, Continue Listening on Home, books in search
  and history, and a page for each book with how far you are, Play where
  you left off on any device, and its parts or chapters.
- A mixed library shows its movies and TV shows together under Titles, and has
  an icon of its own.
- Show frame rate, in Settings → Diagnostics.
- Dolby Vision FEL and TrueHD, an experiment in Settings → Playback on newer
  LG OLEDs: UHD Blu-ray copies play with their full Dolby Vision layer, and
  TrueHD Atmos reaches an eARC receiver as it is.
- Home banner, in Settings → Subtitles and display: what to watch next, as
  now, featured titles that take turns, or no banner.
- Repeat in Now Playing: the queue, the track, or off.
- An episode's page marks its own episode among its season's. OK on it plays
  it, and Back from another episode opened there goes to the show.
- A show whose seasons have posters of their own shows them as a row of
  posters. OK on one goes down into its episodes, and holding OK opens the
  season's actions.

### Changed

- Settings → Audio is gone: Pley goes by what the TV says its receiver takes.
- A title's page starts higher and gives its title and description more room.
  What follows its buttons (a show's seasons or episodes, a movie's cast) is
  no longer cut off at the screen's bottom edge.
- Moving along a show's seasons shows each one's episodes sooner, and moving
  along its episodes shows each one's details at once.
- A show with more than 12 seasons lists them newest first, Specials last.
- A show you haven't started, or have watched to its end, opens on the first
  season listed.
- The video or channel you were watching opens again where it was if the TV
  closed the app while it was hidden, within 4 hours.
- The Subtitles panel offers size, background, font and position only for
  text subtitles.
- Skip Intro no longer covers the chapters' cards.
- Playback details over the picture show the TV's network speed too.
- Shuffle's button shows when it is on.
- Home's backdrop and title follow the tile you move to at once.
- A library opens on Recommended the first time.
- In Now Playing, the cover and the title change smoothly from one track to
  the next.
- A track that can't be played says so for 5 seconds, then the next one
  plays.
- Music that was playing when the TV closed the app waits in Now Playing,
  paused where it was.

### Fixed

- When a track can't be played, the one before it no longer plays on.
- A track the server converts resumes where you left it, and seeks without
  loading again.
- A track that loses the server for a moment comes back where it was, paused
  if it was, however often that happens.
- Live TV's search field is no longer cut off at its top.
- Try again, once a USB drive is plugged back in, plays the video with its
  subtitles and chapters.
- A page left before it loaded no longer makes the next one load slower or
  fail.
- Home shows at once the first time the app starts after signing in.
- Signing in as someone else no longer shows the last profile's Home for a
  moment.
- Home's rows no longer miss a change made while they load, such as a title
  taken off My List right after it was added.
- Now Playing's buttons are level with Play.
- Someone in a cast without a photo shows their initials.
- A title without details no longer shows an empty Details heading.
- Pointing at a row under a title's description no longer draws over the
  description.
- Settings → Appearance: the ring around a theme is clear of the heading over
  it.
- A list that almost fits the screen no longer cuts off its last line.
- Discover's badges are no longer cut short in German, Turkish, Japanese and
  Korean.
- The tabs in Requests stay clear of the screen's edge in Polish.
- In Chinese, a collection's size counts videos (部影片), not headings.
- Playing on after a pause shows at once in the dashboard and on your other
  devices.

## [0.1.28] - 2026-12-23

### Added

- Live TV has Recordings, beside Guide and Channels: recorded shows and
  films play from there, resuming where you stopped.

### Fixed

- Coming back to a page whose selected tile has gone selects the one now in its
  place, not the page's first.

## [0.1.27] - 2026-12-22

### Security

- Libraries the app is built with are updated for their security fixes.

### Fixed

- Along a season's episodes, the metadata line at the top follows the
  episode focus is on: its air date, runtime and rating, not the page's.
- Back from Switch profile goes back to the page you were on, instead of
  leaving the app.
- On "Who's watching?", the focus ring no longer crosses a profile's lock.

## [0.1.26] - 2026-12-19

### Changed

- Search lists the title you typed first.

## [0.1.25] - 2026-12-17

### Changed

- An error about TMDB's key points to Settings → Metadata on the web.

### Fixed

- Skip Intro and Skip Credits act as soon as they're pressed, and the time
  no longer jumps back after a seek.

## [0.1.24] - 2026-12-12

### Added

- Japanese (日本語), for your account or on this TV.
- Korean (한국어), for your account or on this TV.

### Fixed

- On a 12-hour clock, Chinese writes 下午 or 上午 before the time ("下午9:05"), as
  the other apps do.
- A request's note in Chinese, such as why it couldn't be sent and when it is
  tried again, has no space after "。".
- Audio Guidance in Chinese pauses between what it reads with "。", not ". "
  after it.

## [0.1.23] - 2026-12-10

### Added

- Turkish (Türkçe), for your account or on this TV.

## [0.1.22] - 2026-12-09

### Fixed

- Play resumes a movie or episode stopped part way through a rewatch, and
  its tile shows how far it got.
- Live TV no longer shows Sound only over a channel's picture when the
  TV's player doesn't say how big the picture is.

## [0.1.21] - 2026-12-08

### Fixed

- The app no longer stays on its launch picture on a newly set up 2026 TV.
- Dolby Vision MKVs, Dolby Vision with HDR10+ included, play in Dolby Vision
  on webOS 5 to 24, where they showed as HDR10.
- Playback details shows how far ahead the video is buffered, where it
  said 0 s, and a wait with plenty buffered is no longer taken for the
  network running dry.
- Playback details shows long lines whole, the server's reasons included,
  rather than cutting them off, and says what a converted video and its
  sound are converted to.
- The loading ring turns while a Live TV channel starts.
- Subtitles wait for the picture as a video starts and after a seek, rather
  than showing over a black screen.
- A single press of an arrow moves focus one step, rather than sometimes
  jumping over the next tile or button.
- Down from a show's buttons goes to its season tabs, and the tabs line up
  with the buttons and episodes. Down from a season goes to the episode you
  were last on in it, else the one to watch, else the first.

On webOS 11:

- Opening Pley while it runs goes back to where you were, rather than
  starting it over.

### Changed

- Holding Left or Right in the player scrubs smoothly, and Left and Right
  seek as soon as they are let go rather than waiting for OK.
- Leaving Now Playing stops the music.
- Side panels have square corners, and the menu's entries and its fade into
  the page match the Android TV app's.
- The shades over artwork and video fade out softly, with no visible edge.
- A show's episodes sit further below its season tabs, as on Android TV.
- The app's icon shows the name Pley under its logo, as the Samsung app's
  does.

## [0.1.20] - 2026-12-06

### Added

- German (Deutsch).
- A Date format and a Time format in Settings, apart from the language;
  Automatic follows the server's defaults.

## [0.1.19] - 2026-12-04

### Added

- Choose Polish (Polski) as the app's language, for your account or on this
  TV.

## [0.1.18] - 2026-12-01

### Changed

- The player's Previous, Play/Pause and Next show no name under them when
  focused: their icons say what they do. The other buttons keep theirs.

## [0.1.17] - 2026-11-28

### Added

- Settings → Appearance picks a theme and an accent, as on the web, kept for
  each profile on this TV.

### Changed

- Up Next's card shows the next title's name without its picture, so it
  covers less of the credits. Its countdown is in Play now: "Play now (7)"
  with a sweep that fills the button.
- Skip Intro and Skip Credits show on their own for 8 seconds, then only
  with the player's controls, so they don't sit over the whole intro or
  credits and hold the remote's OK.

### Removed

- The player's controls no longer say "Ends at" with a time under the
  clock while paused: the time left stays by the scrubber.
- The sleep timer is gone, from videos and music.

### Fixed

- The avatar at the top of the side menu is in the profile's own color, as
  on "Who's watching?" and the web, in every theme, instead of a gray circle
  for a profile without a six-digit color.

## [0.1.16] - 2026-11-27

### Added

- Live TV plays HEVC and 10-bit channels as sent where the TV decodes
  them, and shows how a channel plays as a video does.

### Changed

- Playback details name Rockchip MPP when a Rockchip server's video
  engines made the transcode.

### Fixed

- A title whose size isn't known yet shows none, not "0 B".
- Chinese says 隔行扫描 / 隔行掃描 for interlaced video.

## [0.1.15] - 2026-11-25

### Fixed

- A Live TV channel played as it is plays on after a few seconds when its
  provider's stream starts over.

## [0.1.14] - 2026-11-24

### Changed

- Movies, shows and music without a picture show Pley's mark on their
  placeholder instead of their title, which the caption under it shows.
  The mark carries a sign of the title's kind of library: a clapperboard
  for movies, a TV for shows, notes for music, play for anything else.

### Fixed

- Up Next no longer comes during credits that something follows (an
  after-credits scene, a show's last minutes); it comes at the end instead.

## [0.1.13] - 2026-11-22

### Fixed

- A video whose audio the TV can't decode plays with the audio converted
  by the server, or another track, instead of failing after a transcode.
- Traditional Chinese uses the words people use in Taiwan, such as 影集 for
  a show, 單集 for an episode, 藝人 for an artist, 類型 for a genre, 項目
  for an item and 設定檔 for a Dolby Vision profile, and quotes with 「」.
- Simplified Chinese calls an artist 艺人 everywhere.

## [0.1.12] - 2026-11-20

### Added

- Simplified and Traditional Chinese.

### Changed

- English is spelled the American way (color, favorite).

## [0.1.11] - 2026-11-18

### Added

- A library's Collections tab groups collections by category and filters
  them by category, and a collection's page shows its category.
- See all on a row of Home or Recommended opens its collection; a Home
  row of collections from several libraries opens them together.

### Changed

- A library's Recommended tab no longer ends with a row of all its
  collections.

### Fixed

- For TVs where pressing Play failed at once with "the TV's player gave
  up (Message status unknown.)", the app talks to the TV's media pipeline
  the way LG's own media apps do.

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

### Fixed

- Watch history, opened while the server is out of reach, shows the plays
  saved from last time with focus on the newest, without "Can't reach your
  server" showing for a moment first and leaving focus on a play further
  down.
- Marking a title watched no longer goes back to unwatched for a moment
  when the page was being refreshed as you marked it.
- Use the server's order in Sort libraries no longer puts your own order
  back when the libraries were being refreshed as you chose it, and an
  order saved on another device while they were being refreshed shows.

## [0.1.7] - 2026-11-06

### Added

- Pley in French and Spanish: the app shows your profile's language, else
  the one picked on this TV, else the TV's, else the server's, and starts
  in the last one it showed. A globe at the bottom right of Choose your
  server and the address screen, and at the top right of the sign-in code,
  picks the TV's language before anyone signs in: Automatic (the TV's
  own), English, Français or Español. Settings → Profile → Language
  chooses it for your profile on every device, or Automatic; on a server
  from before languages, the row keeps your choice on this TV.
- Someone on another profile of the household plays something on the TV
  from their phone or browser: the TV switches to their profile first
  (their own device asked for its PIN), then plays it. A switch that fails
  says so and plays nothing.
- What your phone or browser does to the film or episode on the TV is
  said there for 2 s at the top right ("Paused", "+30 s", "Jumped to
  12:34", "Audio: French"), without bringing up the player's controls; a
  pause sent from it doesn't keep them up either.

### Changed

- Choose your server's logo is the size of the sign-in code's, the word
  closer to the mark, as on the other TVs.
- The TV starts straight into Home as the profile it was left on when it
  has no PIN, where a household of several profiles was asked "Who's
  watching?" each time. A profile with a PIN still asks first, and Switch
  profile still shows every profile. Settings' Always start as
  calls this Profile used last, where it said Ask who's watching.

### Fixed

- OK on a film or episode left untouched for a few seconds brings up the
  player's controls for 5 s; they went again at once.
- Your phone or browser changes Live TV's channel, or stops it, while the
  channel is still starting on the TV, as it does once it plays.
- Leaving Live TV, or the TV hiding the app, just as a channel starts lets
  its connection go at once, not 45 s later.
- On Requests, the first card is as far from the second as the others are
  from each other, so its focus ring shows whole rather than under the
  second card, and the last card of a long list scrolls up clear of the
  screen's bottom edge.

## [0.1.6] - 2026-11-05

### Added

- Your phone or browser changes the quality of the film or episode on
  the TV, as the player's Quality menu does (the pick is kept for the
  next ones), and shows which is picked. A film or episode sent from a
  title's page plays with the audio and subtitles picked there.
- Your phone or browser plays a film, an episode, a show, an album, an
  artist, a track, a playlist or a Live TV channel on the TV ("Play on…"):
  it starts as the TV's own Play would, in place of what plays, and the
  TV says "Playing from" the device it came from.
- Your phone or browser controls what plays on the TV: a film or episode
  plays, pauses, seeks and skips, and goes on to the next one; music does
  the same, and goes back a track; Live TV changes channel. Live TV
  stopped from another device, or by the server's administrator, stops
  on the TV and says who, with their message.
- Your phone or browser changes the audio and subtitles of the film or
  episode on the TV, as the player's own menu does, and shows which
  play.

### Changed

- Requests: a sign-in from before the app could ask says "Sign in again to ask for movies
  and shows" without a second line, and its button reads Sign in.
- When the server can't be reached, the app says "Pley is offline", where
  it said "Showing what Pley had saved. Reconnecting…". It still shows
  what it saved and reconnects by itself.
- A movie or show in Discover, its See all and Search's Discover row that
  a library has whole opens its library page, where it plays, not a page
  with only Open on it. A show partly there still opens its Discover page,
  with Request more seasons.
- A programme's details in Live TV have Watch and the favourite side by
  side, the favourite a star as in the live player, where Remove from
  favourites was a wide button under Watch. In the live player, the star
  no longer shows its words under it, which ran under Channels; Audio
  Guidance still reads them.

### Fixed

- Live TV's channel up or down, still finding the next channel when
  another is picked from the list, Watch again is pressed or the app is
  hidden, no longer changes channel a moment later.

## [0.1.5] - 2026-11-04

### Fixed

- A library opens in the sort and filters it was left in, and Live TV in
  the view it was left in, also while the server is slow to answer or
  right after they were changed.

## [0.1.4] - 2026-11-03

### Added

- Videos on a USB drive plugged into the TV play in Pley's player, as in
  the Samsung app: the rail's USB drive lists the drive's folders and
  videos, each saying where it resumes, and a video plays as it is with
  its own tracks, chapters and subtitles and the subtitle files beside it.
  The page's title is the drive's make and model when it says them, the
  line under it the folder's path ("/Films/2019"), and an empty page says
  so in the middle under an icon, with the rail closed. A video that can
  no longer be read, the drive pulled out, says so with Try again, as the
  Android app does, also when it stands still after playing; one whose
  drive was pulled out while the TV showed Home says so and leaves.
  Subtitle files saved as UTF-16 or UTF-32 ("Unicode"), or in Windows'
  Western code page with its curly quotes and euro, read right, and a link
  that leads off the drive isn't listed, played or read.
- The player's Info says the TV's network speed under How it plays,
  beside the server's Speed, as in the Samsung app: a video that stalls
  while the server keeps up is on a network that can't carry it.
- Live TV plays a channel from its own MPEG-TS stream, as the Samsung app
  does, when the server sends it as it is or with sound the TV decodes
  (AC-3, E-AC-3, MP2): it starts sooner than the server's HLS, which
  plays it otherwise and whenever the stream fails.
- In Live TV's guide, ◀◀ and ▶▶, Previous and Next, move it two hours
  back or on, while music plays too, as in the Android TV app.
- In the Live TV player, Next and Previous change channel as CH+ and CH−
  do, once a press, as in the Android TV app.
- A library of movies or shows filters by resolution (4K, 1080p, 720p,
  SD) and dynamic range (Any HDR, HDR including Dolby Vision and HDR+,
  Dolby Vision, HDR+, HLG, SDR),
  from the Filter panel's Resolution and Dynamic range, where its titles
  have more than one. A chip names the choice while one is chosen; Clear
  filters, the count, the kept view and Save as… treat them as Genre and
  Year. With most filters chosen, the chips slide to keep the focused one
  in view, as in the Samsung and Android TV apps, and the count shows
  only where it fits whole.

### Changed

- Pley for LG TV is a native app now, in place of the web app: it starts
  and moves faster, and looks and works as the Android TV app does. It
  installs over the web app, in Developer Mode or on a rooted TV; what the
  web app kept doesn't carry over, so choose the server and sign in again.
- The server lists this TV's sign-in as Pley for LG TV, with its webOS and
  model, with a server from the same release.
- With the TV's Audio Guidance on, the app reads each page's name, what
  has focus, dialogs and messages aloud, in the TV's own voice.
- Requests work in the native app as they did in the web app: Discover,
  a title's page with its season picker, Your requests (Requests for
  administrators), the "On TMDB" row in Search, a library title's request
  on its page, and what is ready to watch popping up once.
- Each frame takes less of the TV's processor to put its text and shapes
  together, leaving more room for scrolling and animations to stay smooth.
- Live TV's guide moves through time as the Samsung app's does: on a
  channel without programmes each Left or Right moves it a half hour, Left
  goes back through a long programme before it leaves the guide, and a
  held Left stops at the guide's start. Back in the guide or the channel
  tiles goes to the categories before the rail, and Info on a tile opens
  what's on.
- OK on a live channel opens the channel list at once, while it tunes too;
  holding OK shows the controls.
- The remote's media keys work the music from every page, not only the
  music pages, and Stop pauses it. Music that was playing when the TV
  hid the app plays on from there when the app is back.
- The player's keys work as in the Samsung app: OK with the controls
  hidden shows them rather than pausing, Down shows them on Play/Pause,
  and Left and Right show them with the seek's preview and wait for OK
  (5 s at most) before seeking, which Back cancels. A held key scrubs
  smoothly faster the longer it is held, and waits for OK when let go.
- As each title or episode begins playing, its name shows at the top of
  the picture for a few seconds, clear of Playback details when they are
  on, as in the Android TV app.
- Chapters show as a row of cards over the scrubber, each with its picture,
  name and start, in place of the Chapters panel: the Chapters button opens
  them, and so does Up while a seek waits for OK.
- A video the TV's Home interrupted comes back paused where it was, with
  the controls showing, as in the Samsung and Android apps, rather than
  playing on by itself.
- A held arrow key moves focus as in the Samsung app: from 180 ms on, about
  22 times a second at an even pace, rather than every other one of the
  TV's uneven repeats.
- Under a held arrow key, rows, pages, lists and poster grids glide
  smoothly from tile to tile instead of jumping, and each tile grows and
  shrinks with focus at the same pace rather than popping. A row slides
  under one still ring at its start, as in the Samsung app, and so do the
  rows of a library, Collections, playlists and a collection's page; the
  pictures load once the key is let go.
- A held arrow key stops at the end of a list instead of leaving it, as in
  the Samsung app: a held Left no longer opens the rail (a press does), and
  a held Up or Right stays in a library's grid, the Collections tab and
  Live TV's categories, guide and cards. Down on a grid's last row stays.
- The rail opens as in the Samsung app: its panel widens out of the closed
  rail as it fades in, and the labels slide in beside the icons.
- Search shows movies, shows and episodes first, then music, then Live
  TV, then people, as the other apps do.
- A tile's actions (OK held, or the menu key) open in a side panel over
  the page, as in the Android TV and Samsung apps, rather than on a page
  of their own. A choice closes the panel and focus is back on the tile
  first, so Back from what it opened comes to the tile, and a tile the
  choice takes away hands focus to its neighbour.
- Settings draws the Android TV app's icons: a pulse for Diagnostics, a
  speaker for each pass-through format, and their own icons for Subtitle
  background, Subtitle position, Reduce motion and Manage your account on
  the web.
- On webOS 6 and later, Back in the rail asks "Exit Pley?", as LG asks of
  apps and as the Samsung app does: Exit closes Pley, Cancel or Back
  stays. On webOS 4 and 5 it still shows the TV's Home.
- A person's round picture, in rows and on their page, sits on a plain
  grey circle while it loads or when there is none, as in the Android and
  Samsung apps, rather than on a coloured gradient.
- A video's first picture fades in from black, as in the Android TV and
  Samsung apps, rather than cutting in (at once with Reduce motion).
- An empty requests list says why in the Android TV app's words: "Nothing
  asked for yet" with where to find titles, "Nothing needs you" in Needs
  attention, "No requests match" for a status or a filter. A Discover
  search with no results says "Nothing on TMDB matches" it.
- A season partly in the library says how much of it is, "4 of 10
  episodes in library", as in the Android TV app, under its name on a
  Discover title's page.
- A Live TV channel whose connection someone else takes over stops at
  once and says why, under "Live TV stopped", with Watch again, where it
  said so only once its picture had stopped. "Live TV stopped" stays when
  the app is hidden and shown again, until Watch again.
- The posters of a library's grid wear their quality badges ("4K", "DV",
  "HDR") when it is filtered by resolution or dynamic range, as when it
  is sorted by bitrate; otherwise posters carry none.
- The rail's entries are smaller and it lists up to six libraries before
  Libraries takes over. Nothing leaves the rail to make room any more:
  when its entries don't fit, they scroll between the avatar and
  Settings, which stay in place, keeping the focused entry fourth from the
  top, as the app's lists keep theirs and as in the Samsung and Android TV
  apps. Opening the rail moves nothing.
- Search shows up to 200 titles, 200 people and 200 Live TV channels,
  where it stopped at 60 titles and 12 people and channels; each row
  holds all it found and scrolls sideways.

### Removed

- The player's Back 10 seconds and Forward 10 seconds buttons, as in the
  Samsung and Android TV apps. Left and Right still seek.

### Fixed

- A Live TV channel played from its own stream no longer falls back to
  the server's HLS when something else on the TV holds connections to the
  player's relay open without asking for a stream, and a network watch
  that keeps failing as soon as it answers waits longer each time rather
  than asking again every 5 seconds.
- A programme's details in Live TV keep its description above Watch and
  the favourite, and the guide no longer lays out the whole of a long
  description each time focus moves onto a programme.
- While a seek is on its way, the scrubber's blue and its times follow
  the thumb, and seek previews and chapter pictures are letterboxed
  rather than cropped, so a wide film's preview keeps its sides.
- A chapter named only by where it starts ("00:06:19.212", as mkvmerge
  names them) is called "Chapter 3" in the player.
- An audio track whose language the file and the TV write differently
  ("vie" and "vi", "ind" and "id") switches in place instead of starting
  the stream again, and on the track asked for.
- In the player, Skip Intro and a click on the bar no longer come undone
  a few seconds later by a seek still waiting for OK.
- While the player shows an error, the media keys other than Stop do
  nothing, as in the Android TV and Samsung apps, rather than seeking,
  changing a track or playing the next episode under it.
- The Play/Pause key no longer makes a seek that waits for OK at once, as
  in the Samsung app: it only plays or pauses, and the seek lands by
  itself. OK still makes it at once.
- On a Live TV channel with sound only, the logo, "Sound only" and what's
  on rise above the bar at the foot while it shows, rather than sitting
  among its words.
- A server that keeps refusing the sign-in's events, or a proxy asking for
  its own login, no longer has Pley refresh the sign-in over and over.
- A Live TV channel that plays as HLS lets go of its stream.ts at once, as
  in the Samsung app, so the provider's connection isn't held for up to 45
  s.

### Security

- The native app sends its token to the server's address only once the
  server has proved there that it is the one the TV signed in to, as the
  web app did: the access token waits for a proof made on this network
  within the half hour, the refresh token, a profile's PIN and signing out
  for one made then. Coming back to the app, the TV's connection changing
  and a request that gets no answer ask for a new one. Another device at
  the address gets nothing, and the TV says "Another device answers
  there."

## [0.1.3] - 2026-11-02

### Changed

- Picture subtitles (PGS, VobSub, DVB) show within a few seconds of a
  playback starting or a seek, where they could take up to a minute: the
  TV tells the server where it plays, and the server reads those around it
  first.

### Fixed

- Settings' Always start as no longer starts the TV as a profile with a
  PIN without it: the start opens on that profile's PIN pad, and Back shows
  the other profiles. While the TV doesn't know whether the profile it was
  left on has a PIN, the start asks "Who's watching?".

### Security

- Before the token goes to the server's address, the server proves it is
  the one the TV signed in to, at that address: the access token waits for
  a proof made on this network within the half hour, the refresh token and
  a profile's PIN for one made then. Another device at the address on
  another network gets nothing, nor does one passing the challenge on to
  the server from elsewhere; the TV says "Another device answers there."
  One that takes the address on the TV's own network may get an access
  token (an hour's) within the half hour, never the refresh token. A
  sign-in from before starts checking within the hour, as its token is
  renewed.

## [0.1.2] - 2026-11-02

### Changed

- A library's posters show 4K and the dynamic range (DV, HDR10) whatever
  the sort, where they showed only when sorted by bitrate, and no longer a
  lower resolution (1080p, 720p).
- "Enter an address" opens the TV's keyboard at once, on an empty field,
  in place of the number pad, so a server's name or a whole https address
  is as easy to type as an IP. The remote's digit keys still type once the
  keyboard is closed.

### Fixed

- A profile that got a PIN after "Who's watching?" was loaded opens the
  PIN pad, and one whose PIN is locked or asked too often says so on it,
  as on Android TV; a refusal of another profile's switch no longer goes
  on as the profile in use.
- "Who's watching?" as the app starts asks the PIN of the profile it was
  left on when that profile has one, as on Android TV, and shows its lock.

## [0.1.1] - 2026-11-01

### Added

- Requests, on a server that has them turned on. Discover, in the rail,
  shows what is trending and popular on TMDB, coming to cinemas, and
  anime, each title marked with what the libraries have, and searches
  TMDB. A title's page asks for a movie, or for a show's seasons picked
  in a panel beside it, and says where its request is. Your requests
  follows them, and a notice pops up once one is ready to watch;
  administrators get Requests, opening on those that need attention, to
  approve, decline (with a reason typed on the TV's keyboard), mark as
  added by hand or delete. A number on the rail counts what needs
  attention or has news. Search lists what TMDB has under On TMDB, and a
  movie's or show's page in a library shows its request's stage, with
  Request more seasons for a show missing some.
- Signing in with a code says when the server requires two-step sign-in:
  the phone that approves the code sets it up for whoever hasn't.

### Changed

- Pley for LG TV is free software under the GNU Affero General Public
  License, version 3 (`AGPL-3.0-only`, `LICENSE`).

### Fixed

- Live TV's guide says Today, Tomorrow and Yesterday on the days daylight
  saving starts or ends too: a programme just after midnight tomorrow
  showed its date, or the day after tomorrow showed as Tomorrow.
- A server answering that it can't do something right now (the
  transcoder isn't running, a file can't be read) has its own message
  shown, instead of "Can't reach your server", and the TV doesn't go
  offline for it. Mid-film, the player waits for the transcoder as it
  does for the server, 90 s at most, then shows the server's message.
- The search field no longer shows a small cross at its end while you
  type, one the remote's arrows can't reach.
- Dolby Vision details call a profile 8 with the Blu-ray's base layer
  "Profile 8", as its label does, not "Profile 8.6".

## [0.1.0] - 2026-10-30

### Security

- The token goes only to the server's own origin, never to an address
  elsewhere that the server hands out.

### Added

- Live TV, where the server has IPTV channels for the profile, by
  category: Favourites, Recently watched, All
  channels, the regions in alphabetical order, each opening to its
  groups, and the other groups; one search, with the TV's keyboard, of
  every channel by name, number or what's on and of the groups; a guide that
  moves through time and channel cards with what's on and next, a page at
  a time, so a lineup of tens of thousands opens at once. The player plays
  a channel through LG's media pipeline from its live edge, live only (no
  pause, rewind or skip), with what's on, a Live badge, the channel list
  beside the picture, and CH+ and CH−, Up and Down within the
  category, or a channel's number to change channels; Back lands on the
  channel watched. When every connection is in use, the player lists what
  each watches and who, with "Watch here instead" where one may be taken
  over; a connection taken from the TV says who took it. The app's search
  finds channels too, in a Live TV row. Needs a server that gives the
  TV's player keyed live addresses.

### Changed

- The sign-in page names this app by its address on
  `pley-media-server.github.io`. It needs a server from the same release,
  which keeps it signed in.

### Fixed

- Picture subtitles the server is still copying out of a big file show
  as far as they are, without a picture cut in two.
- Switching to another server no longer shows the last server's Home,
  libraries or titles, and asks "Who's watching?" as that server's
  household needs.
- Automatic quality no longer leaves the original for a wait the server
  caused (a slow disk, a remux catching up): a wait of 2 s or more counts
  only on a network the TV measured below 1.5 times the file's bitrate in
  the last 2 minutes, or, where it measured nothing, the second such wait
  within 5 minutes.

## [0.0.1] - 2026-10-29

### Added

- First release with a version of its own (builds before it carried 0.2.0,
  the version every app shared).

[Unreleased]: https://github.com/pley-media-server/pley/compare/release-2026-12-29...HEAD
[0.2.0]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-29
[0.1.28]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-23
[0.1.27]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-22
[0.1.26]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-19
[0.1.25]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-17
[0.1.24]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-12
[0.1.23]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-10
[0.1.22]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-09
[0.1.21]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-08
[0.1.20]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-06
[0.1.19]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-04
[0.1.18]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-01
[0.1.17]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-28
[0.1.16]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-27
[0.1.15]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-25
[0.1.14]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-24
[0.1.13]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-22
[0.1.12]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-20
[0.1.11]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-18
[0.1.10]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-16
[0.1.9]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-12
[0.1.8]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-08
[0.1.7]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-06
[0.1.6]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-05
[0.1.5]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-04
[0.1.4]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-03
[0.1.3]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02.2
[0.1.2]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02
[0.1.1]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-01
[0.1.0]: https://github.com/pley-media-server/pley/tree/94985f768f39f4a230060cb47af9498ee8779ddf
[0.0.1]: https://github.com/pley-media-server/pley/tree/7e14bb9d498d054a73b2176cd8949b6864ffacd9
