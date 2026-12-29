# Changelog

Notable changes to Pley for Android: phones, tablets, Android TV and Fire TV, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `release-<date>`; [docs/RELEASING.md](../../docs/RELEASING.md)
describes how they are made.

## [Unreleased]

## [0.1.34] - 2026-12-29

### Added

- The version of a movie or an episode you pick is remembered, and a
  movie's default version is marked in the Version list.
- Browse movies and TV shows together in a mixed library. On a phone,
  administrators can make one and choose each folder's type.

### Fixed

- Playing on after a pause shows at once in the dashboard and on your other
  devices.
- Old videos with MP3 sound, such as AVI files, play when the server
  converts them.
- A video file that was cut short plays as far as it goes.
- Playback details still name the decoder after a change of quality and in
  the next episode.

## [0.1.33] - 2026-12-23

### Added

- Live TV has Recordings, beside Guide and Channels, once something is
  recorded: shows and films play from there, resuming where you stopped.

### Fixed

- Lists no longer stay out of date when several things change at once, such
  as recordings deleted together.

On Android TV:
- Focus stays in sight when the title it is on moves along its row.
- A profile with a PIN asks for it when you come back to a video or a
  channel after the system closed the app.
- A video left open plays on from where it was after the system closed the
  app.
- A video left paused is still paused when you come back to it.

On phones and tablets:
- A video no longer starts playing when you turn the screen off as it opens.
- Playing something while another video is in picture in picture opens the new
  one, instead of the old one's last picture.

## [0.1.32] - 2026-12-22

### Fixed

On Android TV:

- Along a season's episodes, the metadata line at the top follows the
  episode focus is on: its air date, runtime and rating, not the page's.
- Back from Switch profile goes back to the page you were on instead of
  leaving the app.
- A profile with a PIN asks for it when you come back after the system
  closed the app.
- "Who's watching?" always starts on the profile in use.
- On "Who's watching?", the focus ring no longer crosses a profile's lock,
  nor is it cut off while the profile opens.

## [0.1.31] - 2026-12-20

### Fixed

On Android TV:

- Pressing OK on Live TV's search box always opens the keyboard, and only OK
  opens it.

## [0.1.30] - 2026-12-19

### Changed

- Search lists the title you typed first.

## [0.1.29] - 2026-12-17

### Changed

- An error about TMDB's key points to Settings → Metadata on the web.

## [0.1.28] - 2026-12-12

### Added

- Japanese (日本語).
- Korean (한국어).

### Fixed

- The month a birthday age limit ends is written as the language writes it,
  "2030年12月" in Chinese and Japanese, "2030년 12월" in Korean, as on the
  web.
- An error shown alone in Chinese, and the phone's notice that it was signed
  out, end with "。", not ".".
- In Chinese, the dashboard's note that the server can't be reached and a
  request's note on the TV follow "。" with no space.
- In Chinese, an audiobook's writers and readers are listed with "、" ("A、B、C"),
  not "A, B 和 C".
- In Chinese, the hint under an age limit set by birthday and the libraries'
  note on their order follow "。" with no space.

## [0.1.27] - 2026-12-10

### Added

- Turkish (Türkçe).

### Fixed

- Live TV's group search finds a name with a dotted İ ("türkiye" finds
  "TÜRKİYE").

## [0.1.26] - 2026-12-09

### Fixed

- Play resumes a movie or episode stopped part way through a rewatch, and
  its tile shows how far it got.

On phones and tablets:

- In Simplified and Traditional Chinese, a title's Cast row is named for its actors.

## [0.1.25] - 2026-12-06

### Added

- German (Deutsch).
- A Date format and a Time format in Settings, apart from the language;
  Automatic follows the server's defaults.

## [0.1.24] - 2026-12-04

### Added

- Choose Polish (Polski) as the app's language, for your account or on
  this device.

## [0.1.23] - 2026-12-03

### Changed

- In the car, a book's Speed button goes through 1×, 1.25× and 1.5×, with
  a clearer icon. On the phone and TV, 1.25× replaces 1.2×.

## [0.1.22] - 2026-12-01

### Changed

- On TVs, the player's Previous, Play/Pause and Next show no name under
  them when focused: their icons say what they do. The other buttons
  keep theirs.

## [0.1.21] - 2026-11-28

### Added

- Themes: Settings → Appearance on phones and TVs picks one of the nine
  themes and an accent over it, kept for each profile on this phone or
  TV.

### Changed

- Up Next's card shows the next title's name without its picture, so it
  covers less of the credits, and its countdown fills smoothly instead of
  a step each second. On TVs the countdown is in Play now as on phones,
  "Play now (7)" with a sweep across the button, in place of a ring.
- Skip Intro and Skip Credits show by themselves for 8 seconds, then only
  with the player's controls, instead of over the whole intro or credits.
  On TVs, OK and the arrows act on the video again once Skip has gone.
- A profile's avatar is in its own color in every theme, the TV's side
  menu included, with its initial while its picture loads or when it
  doesn't.

### Removed

- On TVs, the player's controls no longer say "Ends at" with a time under
  the clock while paused: the time left stays by the scrubber.
- The sleep timer is gone, from videos, music and audiobooks.

### Fixed

- Up Next's countdown stays in Play now when the episode ends during it.

## [0.1.20] - 2026-11-27

### Added

- Live TV plays a channel as its provider sends it when the device
  decodes it, and the live player has Playback details.

### Changed

- Playback details name Rockchip MPP when a Rockchip server's video
  engines made the transcode.

### Fixed

- A title whose size isn't known yet shows none, not "0 B".

## [0.1.19] - 2026-11-25

### Added

- Audiobooks on phones and TVs: book libraries, Continue Listening on
  Home, books in search and history, and a page for each book with who
  wrote and reads it, how far you are, Play where you left off on any
  device, and its parts or chapters. Now Playing has back 15 seconds,
  forward 30 seconds and Speed for a book, and Previous and Next go
  through the chapters of a book in one file.
- Music repeats: Repeat in Now Playing, on phones and TVs, and in the
  phone's media controls repeats the queue, then the track playing, then
  nothing.
- Music's notification and the phone's media controls have Shuffle and
  Repeat buttons, with a dot under the one that is on.
- Now Playing moves from one track to the next: the cover stays until the
  next one fades in and the title slides to the next track's, on TVs
  too, and the scrubber glides.
- Music picks up where it was, shuffled as it was, when Android has ended
  the app meanwhile: Play on a headset, on a car's steering wheel over
  Bluetooth or in the phone's media controls plays the queue again.

With Android Auto:

- Pley plays music on the car's screen: Recent (what you heard last
  first, kept up to date as you play, then what was added, each album
  once), Artists and
  Playlists tabs with album covers, artists' pictures in circles and
  playlists' mosaics of their covers (an artist
  without one shows their newest album's cover; what has no picture at
  all shows a disc, a person, a list or a book, or Pley's mark;
  an album or playlist opens to its
  tracks, and plays at once only with a single one; an artist's page
  is a grid of Shuffle and their albums by year, and an album numbers its tracks, by
  disc when it has several), search (the closest kind of match first, a few of each),
  the whole queue under the album's, playlist's or artist's name, Shuffle
  and Repeat on Now Playing, and "Hey Google, play … on
  Pley", which finds music playlists by name ("my … playlist" too),
  plays the album, artist or song asked for as such ("play the album …")
  and says so when it finds nothing. Signed out, the car says to open Pley on the phone.
- Audiobooks play in the car: a Books tab (being heard, added last, every
  book) with how far you are in each, kept up to date as you listen,
  the books being heard first in Recent, search and "Hey Google, play … on Pley". A book goes on where
  you left it on any device, with back 15 seconds, forward 30 seconds
  and a Speed button. Previous and Next go through the chapters of a
  book in one file, and the car shows the chapter playing.
- Tabs with nothing in them aren't shown; with five, Playlists goes into
  the artists' tab, named Music.
- Live TV's channels play as radio: a Live TV tab with favorites,
  channels watched lately and groups, each channel by its name alone
  with its region beside what's on and its logo on a plate that sets it
  off, channel search, and "Hey Google, play … on Pley" by channel name.
- As the car connects, what played last waits in its Now Playing, paused
  where it was, and the car's Play plays it; with nothing kept on the
  phone, the book or album you heard last waits, or the album added last. "Hey
  Google, stop" pauses and keeps the queue for the next drive.
- Lists and covers seen before show at once, also on a slow network:
  they're kept on the phone for each profile, and a list updates once the
  server answers with something different.
- Parked, the sideloaded app plays videos and Live TV on the car's screen
  (Android 15 and later, in cars that allow video apps), every page and
  control sized for the car, titles larger than the words under them,
  with 10-second skip buttons, and pauses as
  soon as the car moves off.

### Changed

- Music goes from one track into the next without a gap or a wait to
  load, on the phone, on a TV and in the car.
- Next, Previous and a pick from the queue start the track sooner on a
  slow network.
- Music reads further ahead, and plays on through longer gaps in the
  signal.
- An artist's, album's or playlist's page puts the cover beside the
  title on a phone on its side and on tablets, with Play in view, and
  keeps Play and Shuffle side by side above the bar of what plays.
- The rail beside the page on a phone on its side or a tablet shows its
  tabs' icons alone, in a column centered on its height.
- A track that can't be played says so for 5 seconds, then the next one
  plays by itself; Play tries it again.
- Changing tabs fades from one to the next, Now Playing comes up from
  the bar of what plays, and that bar rises in as music starts.
- Now Playing's sleep timer opens its choices in a sheet, as the queue
  and a book's speed do.

### Fixed

- Pause pressed while a track is starting keeps it paused once it loads.
- The scrubber no longer shows the last track's position while the next
  one loads, nor jumps back for a moment after a seek, and it moves when
  seeking while paused, also from the notification or the remote.
- Previous pressed again while a track is still loading goes one more
  track back.
- A track that failed to start no longer starts where the track before
  it was when Play is pressed.
- Play/Pause no longer shows Pause for a track that will wait paused, or
  while a paused track loads after a seek.
- "Loading…" no longer blinks under the title at every change of track.
- The home page's banner fits a phone turned on its side, its title and
  Play in view, also above the bar of what plays.
- The next episode's Play now button shows its countdown whole in French
  and Spanish, with Cancel under it when they don't fit side by side.
- Play and Shuffle on an artist's or album's page are the same height.
- Now Playing fits a phone turned on its side, with the cover beside
  the title and every control in view.
- A Live TV channel played as it is plays on after a few seconds when its
  provider's stream starts over.
- A track cast to a phone or TV through the API with a place to start at
  (`start_ms`) starts there.

## [0.1.18] - 2026-11-24

### Changed

- Movies, shows and music without a picture show Pley's mark on their
  placeholder instead of their title, which the caption under it shows.
  The mark has a glyph for the title's kind of library: a clapperboard
  for movies, a TV for shows, notes for music.

### Fixed

- Music playing on the phone pauses once Play on… sends something to
  another device, rather than playing in both places.
- Up Next no longer comes during credits that something follows (an
  after-credits scene, a show's last minutes); it comes at the end
  instead, so its countdown no longer skips them.

## [0.1.17] - 2026-11-22

### Fixed

- A video whose audio the device can't decode (Dolby Atmos in E-AC-3 on
  some phones) plays with the audio converted by the server, or another
  track, instead of failing after a transcode.
- The recommended folder layouts in Chinese put the year in (年份) and
  call the season folder Season 01.
- Traditional Chinese uses the words people use in Taiwan, such as 影集 for
  a show, 單集 for an episode, 藝人 for an artist, 類型 for a genre, 項目
  for an item and 設定檔 for a Dolby Vision profile, and quotes with 「」.
- Simplified Chinese calls an artist 艺人 everywhere.

On Android TV:

- Music pauses when you go Home, open another app or leave with Back, and
  plays on when you come back from Home or another app.

## [0.1.16] - 2026-11-20

### Added

- Simplified and Traditional Chinese.
- Manage server → Libraries can turn off a movie library's collections
  from TMDB.

### Changed

- English is spelled the American way (color, favorite).

## [0.1.15] - 2026-11-18

### Added

- Play on… lists Google Cast and AirPlay devices for Live TV channels too.
- A library's Collections are grouped by category, and can be narrowed
  to one category; a collection's page shows its category.
- A row's See all opens the collection it shows, and a Home row of
  collections of the same title in several libraries opens them together.

### Changed

- The home banner's More info button reads Más info in Spanish.
- Recommended no longer ends with a row of every collection: it shows
  the rows administrators chose.

## [0.1.14] - 2026-11-16

### Added

- Administrators manage the server's dashboard, libraries, users and
  invitations from a phone or tablet, in Me → Manage server, once they
  tick Manage the server as the phone signs in. A phone signed in before,
  or without it ticked, asks to sign in again for it in the browser; one
  with no browser says it needs one, as a code never allows it. Another
  administrator's account is only shown there: the web app changes it.
  Disabling an account and removing a PIN ask first; the dashboard says
  when its numbers stopped updating, and a page says so when the phone can
  no longer manage the server.
- Play on… lists Google Cast and AirPlay devices for movies and episodes.
  An AirPlay device asks once for the code it shows; on an Apple TV the
  code goes as its fourth digit is typed.
- The remote has a volume slider for a Google Cast device.
- Live TV goes into picture in picture on phones and tablets, as videos
  do, with Channel down and Channel up in its small window.

### Fixed

- Sign in again, offered where the app's sign-in didn't allow something
  (managing the server, asking for movies and shows), opens the server's
  sign-in page instead of going back to Home.
- Live TV goes quiet while another app plays, a call included, instead of
  playing over it or taking the sound back. Its sound comes back once the
  other app is done, or with the next channel after music or a video.
- A movie or episode with several versions plays the same version from
  its page as from Home and Continue Watching: the one downloaded, else
  the one this device plays best, unless you pick another. The page's
  badges and tracks are that version's.

## [0.1.13] - 2026-11-14

### Changed

- On phones and tablets, Download on a movie's or an episode's page is
  one of the actions under Play, beside Playlist, instead of a wide
  button. Its ring fills as the download comes, and its label says how
  far it is or what it waits for.
- The actions under Play share one label size. With the system's largest
  text they go on two or three rows instead of breaking words in two.
- With the system's largest text, labels under icons and titles under
  posters get smaller rather than break inside a word, and a hyphenated
  word ("Bande-annonce") can go on two lines at its hyphen.

## [0.1.12] - 2026-11-12

### Added

- When the server has video transcoding turned off, the Quality menu
  offers only Original.

### Changed

On Android TV:

- Home's banner of featured titles is off unless turned on in Settings →
  Subtitles and display.

## [0.1.11] - 2026-11-10

### Fixed

- Dolby Vision the server repackages (a file that also carries HDR10+,
  profile 7 made 8.1, one whose sound or container is changed) shows as
  Dolby Vision. Since 0.1.10 it went to the Dolby Vision decoder, but
  without its Dolby Vision metadata, so the screen still showed HDR10.

## [0.1.10] - 2026-11-10

### Added

On Android TV:

- A show whose seasons have posters of their own shows them as a row of
  posters over its episodes, each with the season's name and episode
  count under it, as the web app does. A season without one shows the
  show's poster. Resting on a season shows its episodes, Down from the
  buttons comes to the seasons, and Select on a season goes down into
  its episodes, on the one to watch.
- Home's banner shows a dash for each title it turns through, at the top
  right: the one on is longer and fills as its time runs. Up from the
  banner's buttons reaches the dashes, where Left and Right turn to the
  title before or after.
- An episode's page marks its own episode in its season's row, with a
  thin ring and its title in bold, so it is found among the others
  before focus is on it.

### Changed

- Home's banner mixes in top rated titles you haven't watched: one in
  three, among the newest, with "Top rated in Movies" over its name. They
  are the same all day and others the next day.
- A show with more than 12 seasons lists them newest first, with Specials
  last, so the seasons still coming out are the first ones.
- A show you haven't started, or have watched to its end, opens on the
  first season listed: the newest of a show with more than 12, which
  opened on Season 1, at the far end of its seasons. A show you are
  part-way through still opens on the season of the next episode.
- A title's page that is already held in memory (seen before, or asked
  for ahead) opens whole at once, where it showed an empty outline for a
  moment first.
- The seasons beside the one shown have their episodes loaded ahead, so
  moving along a show's seasons keeps up.

On Android TV:

- A title's page starts higher and gives its title and its description
  more of the screen's width, a long title up to three lines. What
  follows the buttons shows whole where the screen's edge cut it: a
  show's season posters with their names and episode counts, its
  episodes with their titles, a movie's Cast & Crew with their names. For
  that the room under the buttons closes up first, then the description
  gives up a line, and the line of who made it goes before the
  description's second. A movie's page leaves "Directed by" and
  "Starring" to that row.
- Who made a title and its facts (director, writers, release, studio or
  network) sit under the cast, each a small label over its value, where
  they were in Details at the end of the page.
- The title and the picture behind the page change as soon as focus
  moves to another tile, on Home, Discover and a show's episodes, where
  they waited for focus to rest. Under a held key they change where it
  lands. The words at the top of a show's page no longer show an episode
  of another season, or the show's description, while focus is on the
  seasons.
- Home's banner sits higher and is shorter: the line over its title (New
  in Movies) is level with the dashes at the top right, and Continue
  Watching shows whole under it, its pictures and the titles under them,
  where the screen's edge cut them. A title and its description have
  more of the screen's width there too, so a long title seldom takes two
  lines; when one does, the description keeps two of its three lines,
  where it kept one. The banner's words fade in as it turns to the next
  title.
- Coming down from Home's banner to the rows, the words at the top are
  the focused title's at once. They used to stay the banner's title for a
  moment first. Going back up, and each time the banner turns, its
  picture changes with its words, where the last picture stayed under
  them for a moment.
- Right on the last button of Home's banner (My List) stays there. It
  used to turn to the next title, which the dashes at the top right and
  the banner's own time still do.
- A library opens on Recommended the first time; after that, on the tab
  it was left on, as before. A library left on its Library tab before
  this version, with no sort or filter of its own, opens on Recommended
  once more.
- Buttons are a little smaller, those of Home's banner smaller again.
  Chips and tabs are smaller too, as tall as the buttons: a show's
  season tabs, the tabs at the top of a library (Recommended, Library,
  Collections), of Live TV and of Requests, and the chips over a
  library's grid (the sort, Filter, Unwatched, Genre, Year), Discover's
  and Search's. The player's Skip and Play now, History's Remove and the
  music player's Play are smaller with them.
- Posters in a row are a little larger: seven fill the row to the
  screen's edge, where a sliver of an eighth showed beside them.
- The rail's icons sit in the middle of its dark strip, with the same
  room at either side, where they stood nearer the page. Open, the
  current entry and the focused one are as wide as each other and as far
  from the panel's edge as from the screen's, and the panel is narrower,
  widening only for a name that needs it. The focused entry grows from
  its icon, so the icons stay in line, and it no longer reaches the edge
  of the screen or of the panel. The dark under the closed rail thins
  out softly into the page, where it ended in a hard edge.
- A show's seasons open at the one shown, wherever it is in the row.
  Resting on a season shows its episodes sooner, and the episodes sit
  further below the season tabs, so the focused episode no longer crowds
  them.
- Search's empty page no longer explains how to type.

### Fixed

- Dolby Vision the server repackages stays Dolby Vision: a file that also
  carries HDR10+, profile 7 made 8.1, a file that doesn't name its Dolby
  Vision or overstates its level, or one whose sound or container is
  changed. On a Dolby Vision screen these played as their HDR10 or HLG
  base layer, and profile 5, which has none, in wrong colours; only files
  played as they are came out as Dolby Vision.

On Android TV:

- A show with more seasons than fit across the screen showed its later
  season tabs squeezed into a thin column that pushed the episodes'
  lengths off the bottom, and the seasons after it couldn't be chosen.
  The tabs now keep their size and slide along as focus moves, so every
  season can be chosen.
- Back from an episode's page returns to the episode it was opened from,
  in its season. Focus used to land on the season's first episode, or
  the one to watch.
- On an episode's page, Select on that episode in its season's row plays
  it, where it did nothing and took a second Back to leave; Select on
  another episode shows that one in the page's place, so Back still
  returns to the show.
- The line over a title in Home's banner (New in Movies) reached the top
  of the screen when the title took two lines. It now keeps its place
  and the title grows down.

## [0.1.9] - 2026-11-08

### Added

- Home opens on the newest movies and shows you haven't watched, as the
  web does: on phones a banner under a clear top bar, with the title's
  plot, Play, More info and My List, swiped between; on Android TV and
  Fire TV the hero, where Right from its last button goes to the next
  title. Both turn to the next by themselves every few seconds, holding
  still while you use them. Continue Watching is the first row under them.

## [0.1.8] - 2026-11-06

### Added

- Pley is in English, French and Spanish: your account's language, else
  this device's, else your server's, and Settings has a Language row on
  phones and TVs that sets it for your account on every device. Before you
  sign in, a globe on the screens that choose a server and sign in (at the
  top left on phones, in a corner on TVs) picks this device's language.
  Every screen on phones, tablets and TVs is in it; dates, times,
  runtimes, counts, the names of audio and subtitle languages and
  connection errors follow it, and a download that failed says why in it. On Android 13 and later the system's settings list
  Pley's languages, and one picked there is your account's, as in
  Settings, or before you sign in this device's, as with the globe. On a
  server from before languages, which can't keep your account's, the
  Language row keeps your choice on this device.
- The phone's remote offers Skip Intro and Skip Credits while what a TV
  plays is in an intro or the credits, as the TV's own player does.
- The phone's remote and Play on… list the devices of everyone in your
  household too, each saying whose profile it is on ("On Sam's
  profile"), never what it plays. Sending something there ends what
  plays on that phone or TV, its place kept for its own profile, and
  switches it to your profile before it plays, after your PIN when your
  profile has one; one that can't says "Couldn't switch to the remote's
  profile" and plays nothing. A phone or TV showing "Who's watching?"
  ignores what is sent to it meanwhile: whoever is there is choosing.

### Changed

- On phones the player's Downloaded badge is green, as on TVs: the file
  plays as it is.
- After Play on…, one bar above the tabs says it is starting on the
  device, then what plays there, where a toast and the remote's sheet came
  and went over each other. The remote's back button goes 30 seconds, as
  far as forward.
- The phone's remote opens from a button in Home's top bar, beside your
  picture, while another of your devices is on. The bar above the tabs
  shows only while the phone controls what one plays (it sent it a
  command, or something with Play on…), says where and what, Playing or
  Paused, and opens its controls. A command shows at once what it asks
  (the place a seek goes, playing or paused, the track picked), and what
  plays stays while a next starts the one after. A device ready to play is
  only listed, without controls to open.
- A command from your remote doesn't bring up the video player's controls
  on the device it plays on: a toast says for a moment what it did
  ("Paused", "Playing", "+30 s", "Jumped to 12:34", "Audio: …",
  "Subtitles off", "Quality: …"). Controls already up as the remote pauses
  hide as they do while it plays, until you press a key or touch the
  screen there.
- Android TV and Fire TV start straight into Home as the profile they were
  left on when it has no PIN, where a household of several profiles was
  asked "Who's watching?" each time. A profile with a PIN still asks
  first, and Switch profile still shows every profile. Settings' Always
  start as calls this Profile used last, where it said Ask who's watching.

### Fixed

- On phones and tablets, the player's controls are at the screen's edges
  again: since 0.1.7 the top row sat a status bar's height down the screen
  and the buttons along the bottom a navigation bar's height up it, though
  the player hides both bars.
- On Android TV and Fire TV, a seek's preview in French or Spanish shows
  a chapter called "Chapitre 3" or "Capítulo 3" once, not as "Chapitre 3 ·
  Chapitre 3".
- On Android TV and Fire TV, letting go of Left or Right held to scrub
  while the player was busy (starting, or switching the TV's mode) no
  longer leaves the seek waiting for OK for good: it goes by itself, as
  after any scrub.

## [0.1.7] - 2026-11-05

### Added

- The phone is a remote for your other devices: while something plays on
  one of them, a bar above the tabs says where and what, and opens a
  remote with what plays on each, how far, and the controls its player
  obeys (play and pause, back 10 s and forward 30 s, next and previous,
  channel up and down, a slider to seek), and Stop. A device that doesn't
  act on a command within a few seconds is said not to have answered.
  TVs show no remote.
- The players obey the remote on your other devices, on phones and TVs:
  videos play, pause, seek, skip and go to the next episode; music does
  all that and goes back a track; Live TV changes channel, and stops with
  a word when stopped from elsewhere. Music playing with the screen off
  still hears it, until it has been paused for a minute and a half. Remotes show the device by its name in Android's
  settings.
- The video players change their audio and subtitles when your remote on
  another device asks, as their own track menus do, and tell your remotes
  which tracks they play.
- The phone's remote lists your devices: every other device that is on,
  playing or ready to play, those that play first, each with an icon for
  its kind. Choosing one shows its controls, now with Next for every
  episode, track and channel (dimmed where it can't go on), and Audio and
  Subtitles menus that change what it plays.
- Phones, tablets and TVs play what your remotes send them while Pley is
  open: a title, a show's next episode, music, a playlist or a Live TV
  channel plays as Play would play it there, and says for a few seconds
  which device it came from.
- Play on… sends a title, a show, a season, music or a playlist from the
  phone to another of your devices, and Watch on… a Live TV channel:
  beside Play on their pages, in an item's actions and in the live
  player. Choose the device (an album, an artist or a playlist can go
  shuffled), and the remote opens on it.
- The video players change their quality when your remote on another
  device asks, as their own Quality menu does, and tell your remotes
  which quality they play. Phones and TVs play a title cast to them with
  the audio and subtitles picked on the remote's page, for that play
  only.
- The phone's remote has a Quality menu beside Audio and Subtitles, all
  three as icons, and Stop asks first. A Live TV channel shows its
  programme, how far it is, its times and what's next, with a channel
  rocker in place of the seek bar and the skips. Play on… on a title's
  page is a square button as tall as Play, and sends the audio and
  subtitles picked on the page.
- Diagnostics can show the frame rate (on TVs, Settings → Diagnostics):
  while something moves, a small box at the top gives the frames
  drawn a second, the longest frame and how many were late, and the same
  goes to the device's log.

### Changed

- Requests: a sign-in from before the app could ask says "Sign in again to ask for movies
  and shows" without a second line, and its button reads Sign in.
- On Android TV and Fire TV, a key held through a library's grid, along
  Home's rows or down through them scrolls more smoothly: tiles cost far
  less to bring in and to draw, rows are made ahead of the screen, and a
  held step waits a frame or two for its row rather than stall the
  picture. A show's page and the guide make their next rows ahead too.
- On Android TV and Fire TV, a held direction key stops at the end of
  the list it moves along, on every page: Up held through Home's rows
  stops on the first row rather than going on to the hero, Down held
  through a library stops on its last row. A press of its own goes on.
- When the server can't be reached, the app says "Pley is offline", with
  Downloads beside it on phones and tablets, where it said "Showing what
  Pley had saved. Reconnecting…". It still shows what it saved and
  reconnects by itself.
- A movie or show in Discover or Search's Discover row that a library
  has whole opens its library page, where it plays, not a page with only
  Open on it. A show partly there still opens its Discover page, for
  Request more seasons.

### Fixed

- On Fire TV, Amazon's keyboard shows what you type: its box kept the
  words it opened with (nothing for a new playlist, the old name for a
  rename) while each key reached the field. Its Back closes it and keeps
  the words, as Gboard's does, where it acted as Done: it saved the
  name, made the playlist or ran the search.
- In Discover, a show whose request is ready but that still lacks
  seasons nobody asked for says Partly in library, not In library.
- On Android TV and Fire TV, a press of a direction key that lasts a
  little long (200 or 300 ms) moves focus once, not twice: a held key
  starts moving by itself after 400 ms, as the system's own repeats do,
  rather than 180.
- On Android TV and Fire TV, OK held on a tile opens its actions and leaves
  them open: the key, still held as they came, went on to choose the first
  of them (Resume or Play) as it came up.
- On Android TV and Fire TV, screen readers say each card on Playlists,
  its title and what it holds; they said nothing.
- On phones and tablets, the player's controls are in their place as it
  opens, rather than moving a moment later: the buttons along the bottom
  show once the server has answered, and the controls keep clear of the
  status and navigation bars whether they show or not.
- On Android TV and Fire TV, a programme's details in Live TV have Watch
  and the favourite side by side, the favourite a star as in the live
  player, where Remove from favourites was a wide button under Watch. In
  the live player, the star no longer shows its words under it, which ran
  under Channels.

## [0.1.6] - 2026-11-04

### Changed

- The banner on Android TV and Google TV's home screen shows Pley's mark
  and name centred, larger, the name closer to the mark.

### Fixed

- Search no longer closes the app when a recent search is "discover" or
  "header" on a phone, or "pley.clear" on a TV.

## [0.1.5] - 2026-11-03

### Added

- Requests on Android TV and Fire TV, as on the Samsung and LG apps: the
  rail's Discover after Home (Your requests where the profile may not
  ask, Requests for administrators) with the number that waits there, in
  red while a request couldn't be sent; Discover's hero, rows and See all
  grids; a title's page with Which seasons? in a side panel; and the
  requests, with their tabs, the administrators' filters and a side panel
  of what may be done to each. What became ready to watch pops up at the
  bottom right once the remote rests, with Open and Close.
- On Android TV and Fire TV, Search shows Discover after the libraries'
  results, up to 20 of TMDB's titles the libraries lack, and a library's
  movie or show from a request shows its stage, with Request more seasons
  for a show missing some.
- On Android TV and Fire TV, Settings → About credits TMDB.
- On TVs, the title shows at the top for a few seconds as each item
  begins, the next episode too, while the player's controls are hidden
  and Playback details aren't over the video.
- Android TV and Fire TV play videos from a USB drive, with no server: while
  one is plugged in, the rail has USB drive after Now Playing. Its page,
  titled with the drive's make and model when it says them, gives the
  folder's path and lists the drive's folders and videos, sorted as a
  person sorts names, with where each video resumes, and a video plays in
  Pley's player with the subtitle files beside it (UTF-8, UTF-16 or
  UTF-32, or Windows' Western code page, its curly quotes and euro
  included), from where it stopped. A video whose picture never starts
  says the TV doesn't play it; one that played and then stands still,
  that the drive may have been pulled out. An empty folder or no drive
  says so under an icon, with focus on the page, so the rail closes over
  it. The page asks for leave to read the drive as it opens.
- Movie and show libraries filter by resolution (4K, 1080p, 720p, SD) and
  dynamic range (Any HDR, HDR including Dolby Vision and HDR+, Dolby
  Vision, HDR+, HLG, SDR) where they
  have more than one: chips beside Genre and Year on phones, rows of the
  Filter panel on TVs with a chip for the one chosen. Clear filters clears
  them, Save as… keeps them, and the library opens with them next time.

### Changed

- Library posters carry their quality badges ("4K", "DV") while filtered
  by resolution or dynamic range, as they do sorted by bitrate, and
  nowhere else.
- On TVs, the rail lists up to six libraries before Libraries, and no
  entry leaves it to make room for another: its entries are a little
  smaller, and scroll between the avatar and Settings when they don't all
  fit, keeping the focused entry fourth from the top, as the app's lists
  keep theirs.
- Search shows every title, person and Live TV channel the server finds,
  up to 200 of each, where it stopped at 60 titles and 12 people and
  channels.
- On phones, the first scrolls after an install or an update are smoother:
  the app comes compiled ahead for the phone's screens too, not only the
  TV's.
- Chapters named only by where they start ("00:06:19.212", as mkvmerge
  names them) show as "Chapter 3" on phones and TVs, as untitled ones do.
- On TVs, a held Left or Right scrubs on a smooth curve, twice as fast
  every 1.5 s, up to a whole video in 10 s, as in the native Samsung app.
- While a seek is coming on TVs, the scrubber's played part and both its
  times stand where it goes, with the thumb, rather than at the playhead.
- On TVs, Left and Right show the controls with the preview and wait for
  OK before they seek, as YouTube's TV app does: OK goes there, it goes by
  itself 5 s after the last key, the controls going with it, and Back
  lets it go. A held key let go waits there too, and Previous, Next or
  Skip take the place of a seek waiting. Fast forward and rewind seek as
  before.
- On TVs, OK with the player's controls hidden shows them on the scrubber
  instead of pausing; OK there plays and pauses.
- On TVs, Play/Pause, the player's button or the remote's key, plays and
  pauses even just after a seek, and a seek waiting still goes; only OK on
  the scrubber goes there at once, as in the native Samsung app.
- On TVs, Down with the player's controls hidden shows them on Play/Pause,
  in the middle of the row, rather than on Subtitles.
- On TVs, the chapters show as a row of cards over the scrubber, with
  their pictures, as in YouTube's TV app, in place of the Chapters panel:
  Up while a seek waits opens them on the chapter it was going to, the
  Chapters button on the one playing; OK goes to one, and Down, Back or a
  media key's seek (Previous, Next, fast forward or rewind) closes them.
- Seek previews keep the video's shape, letterboxed on black, on phones
  and TVs, rather than cropped to fill their box: a wide film's no longer
  loses its sides.
- On TVs, a video's first picture fades in from black, as the player's
  controls do, rather than appearing at once (at once with reduced motion).
- In the TV live player, OK opens the channel list, as in the native
  Samsung app; holding OK shows the controls (the channel list and the
  favourite).
- Previous and Next change channel in the TV live player, as Channel up
  and down do.
- The live player shows the channel's logo, name and what's on as it
  opens from Live TV or search, where it was black until the server had
  answered for the channel.
- A live channel whose player fails is tuned again twice, after 1 s and
  then 3 s, before the player says why, as on Samsung TVs; not when the
  server refused it.
- Live channels start a round trip sooner: the player reads the
  channel's stream as it asks the server for the channel, rather than once
  the server has answered, as in the native Samsung app.
- A live channel with AC3 or E-AC3 sound starts sooner where the device
  decodes that sound or sends it to a receiver: it plays from the
  channel's own stream, as in the native Samsung app, rather than from the
  HLS the server makes with the sound converted.
- In the TV guide, Left goes back through a programme that began before
  the guide, a screen at a time, before it leaves for the categories; on a
  channel without a guide, Left and Right move the guide a half hour at a
  time, as on Samsung TVs.
- In the TV guide, rewind and fast forward (or Previous and Next) move it
  two hours, as in the Samsung and LG web apps, and the time now shows in a
  pill over the now line.
- Back on Live TV's page on TVs goes up a step at a time, as in the native
  Samsung app: the guide back to now, a search back to the category
  before, the guide or the tiles to the categories, and only then the
  rail.
- On Live TV's page on TVs, a held Left stops at the start of the guide
  or the first column of tiles, and a held Up at the top, rather than
  running on to the categories, the rail or the tabs; a press of its own
  goes on, and in the guide not within half a second of Left moving.
- The TV live player's channel list moves as the app's other lists do
  under a held key: at an even pace, without asking for every logo it
  passes, its focused row a third of the way down.
- Info on a channel's tile on Live TV's page on TVs opens its details, as
  it does in the guide and on Samsung TVs.
- A programme with a long description no longer holds each move along a
  row of the TV guide: what shows over the grid is cut to its two lines.
- The TV guide keeps up with the remote on slower TVs: moving along a
  row or down the channels no longer stutters.
- Under a held Up or Down the TV guide's channels keep up with focus, a
  row at a time, where each repeat began their scroll again; it opens on
  the channel last watched without scrolling there.
- When the TV guide's programmes come in for a screen of channels, the
  channel with focus shows them at once and the others over the next few
  frames, nearest first, as on Samsung TVs, rather than all in one long
  frame.
- On phones and tablets, the posters of search results, a person's page, a
  collection and a library's Collections tab load ahead of the scroll, as
  Home's rows and a library's grid already did.
- On phones and tablets, a video's first picture fades in from black,
  rather than appearing at once.
- On phones and tablets, the next episode, or a queue's next, shows the
  controls with its title as it begins, as the first does.
- On Android TV and Fire TV, a held direction key starts moving after
  180 ms rather than half a second, and moves about 22 times a second at
  an even pace, as on the native Samsung app.
- On Android TV and Fire TV, a held Left or Right slides a row on evenly
  under a ring that stays still, its tiles at rest, rather than jumping a
  tile at a time; focus lands on the tile under the ring when the key
  comes up, as on the native Samsung app. A season's episodes move as
  every other row does, and a press moves a row over 150 ms, eased out.
- On Android TV and Fire TV, a held Up or Down glides a page of rows or a
  library grid on without stopping, rather than jumping a row at a time;
  in a grid the posters stay at rest under one ring until the key comes
  up. A press moves pages and grids over 150 ms, eased out, as on the
  native Samsung app.
- On Android TV and Fire TV, a held Left stops at a row's first tile
  rather than opening the rail, and a held Right or Up stays in a
  library's grid rather than running on to the A to Z jump, the chips and
  the tabs; a press of its own still reaches them, as on the native
  Samsung app.
- On Android TV and Fire TV, pictures wait while a direction key is held:
  the posters a row or page passes ask for nothing, and those where the
  key comes up load then, so a weak TV spends nothing on what flies by.
  Pictures already in memory still show at once. The rows of item pages,
  search, people, collections and Recommended now load their pictures
  ahead of the scroll, as Home's do, and a list stops loading pictures it
  has moved past.
- On Android TV and Fire TV, Search's recent searches stay put while the
  chip you move to shows, and move only when it would pass the edge,
  gliding as rows do, rather than bringing each chip to a third of the
  way across.
- On Android TV and Fire TV, a tile's focus look comes in and goes with
  the native Samsung app's curves (150 ms eased out, 120 ms eased in), the
  tile a held key stops on takes its look the same way, and Up from Home's
  rows glides back to the hero over 150 ms rather than springing there.
- On Android TV and Fire TV, an item page glides to its episodes and rows,
  and back to its buttons, as Home does: over 150 ms, eased out, for a
  press, and on without a stop under a held Up or Down.
- On Android TV and Fire TV, a title's actions (holding Select, or Menu)
  open in a panel over Home, a library, search, a collection, a person's
  or an artist's page, as they do on an item's page, rather than on a
  page of their own: the page stays as it was, and focus comes back to
  the title.
- On Android TV and Fire TV, Back to the page the rail opened (Home, a
  library, search) shows it at once as it was left, focus included, rather
  than building it again with its pictures.
- On Android TV and Fire TV, the rail and the side panels move as in the
  native Samsung app: they open quickly and settle, the rail's names sliding
  in as they appear, the rail's entries grow on focus the same way and
  shrink back slow to start, and panels leave the same way.
- Search shows movies, shows and episodes first, then music, then Live
  TV, then people, the closest matches first in each.

### Fixed

- When someone takes the connection of the Live TV channel you watch, the
  player stops at once and says why ("Live TV stopped", the person and
  their channel only when you are both in the home), with Watch again,
  where it played on until the stream ran out.
- On Android TV, the rail's grey panel fades into the dark under its
  entries over the last of its slide closed, where it went at once at the
  end.
- On TVs, Back from a title or from a tile's actions, and Right from the
  rail, land on the library grid's tile focus left, in its first row too,
  the grid as it was, where they went to the first tile or to the Sort
  chip.
- On TVs, a held Up in a library grid keeps its column and its focus, as
  a held Down does, where it could jump to the end of the row above, end
  on another column or leave no tile focused.
- On TVs, Up from a show's episodes goes to the tab of the season shown,
  where it could go to the next season's tab and show that season.
- Discover's hero is the first title of the next row when the trending
  row has nothing the profile may ask for, where it stayed a grey
  placeholder.
- Back leaves the TV guide on a channel without guide data, or a row
  still loading, where it went on bringing the guide back to now.
- The progress bar of a programme on now in the TV guide ends at the now
  line; for one begun before the guide, it ran past it.
- A programme's details on TVs keep Watch and the favourite whole, one
  under the other, and cut what the guide says to the lines left above
  them, as on Samsung TVs; with a picture and a long title the buttons
  were squeezed, and the favourite's label wrapped.
- A page of Live TV channels that didn't load is asked for again once
  10 s have passed, as the list moves, where its rows stayed blank until
  another category was chosen.
- Moving through Home's rows stays smooth on coming back from a title,
  and on Android TV and Fire TV moving along a row no longer stutters.
- On Android TV and Fire TV, a library's Genre and Year panels open with
  focus on the genre or year chosen, however far down the list it is,
  where focus was left behind the panel.
- Pictures seen before come back at once when a page shows them again:
  no title in their place while they load, and no fade.
- With Reduce motion on (or the system's Remove animations), pictures
  appear without fading in, as the setting says they will.
- On Android TV and Fire TV, Reduce motion (in Settings, or the system's
  Remove animations) stills the rail too: it opens and closes in place.
- On Android TV and Fire TV, Up, Down or Right pressed while nothing on
  the page has focus, as when what had it went away, brings focus
  back to the page, where the key did nothing.
- Paused music stays in the server's Now playing, and a converted track
  plays on at once after a long pause, where it started over. A video or
  a live channel ends the music's session as well as pausing it, and Play
  starts the music again where it was.
- A remote's Stop key pauses music and keeps its queue, where it ended
  the music and took Now Playing out of the TV's rail.
- A track that stops for a reason the player can't name (the server
  answering an error, say) no longer ends at once as "This track can't be
  played": the app asks the server, and plays it again as a conversion or
  in a new session, or says the server stopped it.
- On TVs, Now Playing dims and wakes with a short fade (none with reduced
  motion), and Down from its controls lands on the track playing.
- On TVs, the player's Info shows the playback's details as soon as the
  server sends them, rather than "Asking the server…" for up to a second.
- While the TV player shows an error, the remote's media keys and CAPTIONS
  do nothing, rather than seeking, changing the subtitles or playing the
  next episode under it; Stop still leaves.
- On TVs, the sleep timer's notice keeps its width as the count goes under
  10 s, so Keep watching no longer moves under the focus.
- On phones and tablets, the seek bar, the volume and the brightness keep
  up with a finger dragging them, without stutters.
- On phones and tablets, the sleep timer's notice keeps its width as the
  count goes under 10 s, so Keep watching no longer moves under the finger.
- On phones and tablets, seek previews that arrive while a finger rests on
  the seek bar show at once, rather than when the finger moves again.
- On Android TV and Fire TV, Search's Live TV channels move as the other
  rows do: the channel focused glides to the row's left edge, and a held
  Left or Right slides the row under a still ring, as in the native
  Samsung app.
- On TVs, Up from a collection's titles to its buttons glides the page
  back to its top over 150 ms, as Home does, and with Reduce motion goes
  there at once.
- A reason for declining a request cut to the server's 500 characters no
  longer ends in "?" where the cut fell inside an emoji.

### Removed

- The player's −10 s and +10 s buttons, on phones and on TV. Double-tapping
  the sides of the picture (phones) and Left and Right (TV) still seek.

### Fixed

- The player offers the subtitle style (Subtitle style on phones, the
  size, background, font and position under the tracks on TV) only while
  text subtitles show, where it changes something: picture subtitles (PGS,
  VobSub, DVB) keep their own look, and subtitles off have nothing to
  style.

## [0.1.4] - 2026-11-02

### Changed

- Picture subtitles (PGS, VobSub, DVB) drawn beside a stream show within
  a few seconds of a playback starting or a seek, where they could take up
  to a minute: the app tells the server where it plays, and the server
  reads those around it first.

### Fixed

- Settings' Always start as no longer starts the TV as a profile with a
  PIN without it: the start opens on that profile's PIN pad, and Back shows
  the other profiles. While the TV doesn't know whether the profile it was
  left on has a PIN, the start asks "Who's watching?".

### Security

- Before the token goes to the server's address, the server proves it is
  the one the app signed in to, at that address: the access token waits
  for a proof made on this network within the half hour, the refresh token
  and a profile's PIN for one made then. Another device at the address on
  another network gets nothing, nor does one passing the challenge on to
  the server from elsewhere; the app says "Another device answers there."
  One that takes the address on the device's own network may get an
  access token (an hour's) within the half hour, never the refresh token.
  A sign-in from before starts checking within the hour, as its token is
  renewed.

## [0.1.3] - 2026-11-02

### Changed

- A library's posters show 4K and the dynamic range (DV, HDR10) whatever
  the sort, where they showed only when sorted by bitrate, and no longer
  the codec (H.264, HEVC) or a lower resolution (1080p, 720p).
- On Android TV and Fire TV, "Enter an address" opens the TV's keyboard at
  once, on an empty field, in place of the number pad, so a server's name
  or a whole https address is as easy to type as an IP. The remote's digit
  keys still type once the keyboard is closed.

### Fixed

- Too many wrong PINs for the profile a TV starts as say how long to wait,
  as a switch does, rather than "a few minutes".

## [0.1.2] - 2026-11-01

### Changed

- Playback speed works with sound that goes to a receiver as it is: the
  device decodes it while the speed isn't Normal, or the server converts
  it when nothing on the device can, and it goes to the receiver as it is
  again back at Normal. Where the server can't convert it either, the
  speed stays at Normal and says why, and the title plays on. Speed and
  audio delay also work where tunneled playback is on, which they turn
  off while they're used.

## [0.1.1] - 2026-11-01

### Added

- Requests on phones and tablets, where the server takes them: Discover
  (from Search and Me) shows what TMDB has, with trending and popular rows
  and TMDB's search, each title marked In library, Requested or Declined.
  A title's page asks for a movie, or for the seasons picked of a show,
  and shows its seasons, its cast and how far its request is, with the
  download's progress kept up to date.
- Your requests, under Me: each request's stage, the download's progress,
  why one was declined, and Watch once it's ready, with Withdraw, Remove
  and Stop following. Pull to read them again.
- Administrators get Requests, opening on Needs attention: Approve,
  Approve… with the quality profile, folder and seasons, Decline with an
  optional reason, Try again, Mark as added by hand and Delete. Me's tab
  shows how many wait, in red while one couldn't be sent.
- Search shows what TMDB has and the libraries don't, after the libraries'
  results ("On TMDB", with See all on Discover), and when the libraries
  have nothing.
- A library's movie or show shows its request's stage and download, and a
  show partly there offers Request more seasons.
- News of requests (ready to watch, approved, declined; for administrators
  new requests and ones that couldn't be sent) shows in a toast with Open,
  never over the player. About credits TMDB.
- Signing in says when the server requires two-step sign-in: on a phone,
  you set it up on the server's page as you sign in; on a TV, the phone
  that approves the code sets it up for whoever hasn't.

### Changed

- Pley for Android is free software under the GNU Affero General Public
  License, version 3 (`AGPL-3.0-only`, `LICENSE`).

### Fixed

- Live TV's guide says Today, Tomorrow and Yesterday on the days daylight
  saving starts or ends too: a programme just after midnight tomorrow
  showed its date, or the day after tomorrow showed as Tomorrow.
- Each video is promised Dolby Vision only where the display mode it plays
  in shows it: a trailer, or a film once frame rate matching has given up,
  stays in the mode in use. Dolby Vision turned off in the system's
  settings is remembered once a mode shows it off. Those videos played as
  HDR10 while their details said Dolby Vision.
- Dolby Vision the screen shows starts with its own decoder even before
  the TV has switched to the video's mode, instead of as HDR10.
- With a server from the same release, the player's details say why
  Dolby Vision plays as its base layer, telling a screen that doesn't show
  it from a device that doesn't decode it.
- The player's Decoded line says HEVC and HDR10 for Dolby Vision played
  as its base layer, not Dolby Vision.
- Dolby Vision details call a profile 8 with the Blu-ray's base layer
  "Profile 8", as its label does, not "Profile 8.6".

## [0.1.0] - 2026-10-30

### Added

- Live TV, where the server has channels: from the Libraries tab on
  phones and the rail on TVs. Favourites, Recently watched, All channels
  and the provider's groups are a picker on phones
  and a column beside the guide on TVs. The guide scrolls through time
  with now marked, or the channels show as cards; both load a page of
  channels at a time, ask for the programmes of the rows in view only,
  and open back at the channel last watched. In a group, names leave out
  the region the group says. A programme's details come with Watch and
  the favourite.
- The live player: channel up and down within the group it was opened
  from, a channel list, a typed number, what's on and next when asked
  for (Info on a TV, a tap on a phone), Live as it airs (no pause, no
  going back, no picture in picture, as on the web), every connection in
  use listed with what holds it and Watch here instead where it may be
  taken over, the channel's logo for radio, and a spinner only once a
  stall lasts. Channels show in the app's search too.
  Leaving lets the provider's connection go. A channel the server sends
  as it is plays straight from its MPEG-TS, sooner than its HLS.
- Live TV opens as it was left, after a restart too: the category, the
  guide or the cards, and the channel last watched, for each server and
  profile. Its groups read as Regions (alphabetical, each opening to its
  groups), then More groups in the provider's order.
- One search across every channel, whatever category is open, naming
  the groups it matches; on TVs it is at the top of the categories, with
  the system keyboard. The live player's channel list searches every
  channel too, and its heading lists another group: a channel tuned from
  there makes channel up and down follow that group.

### Security

- No other app on a TV can make Pley play a title through a Watch Next
  link: links carry this installation's signature.
- A stream's subtitles are never read from a file on the device that the
  server names.

### Changed

- The sign-in page names this app by its address on
  `pley-media-server.github.io`. It needs a server from the same release,
  which keeps it signed in.

### Fixed

- Picture subtitles in a file next to the media show over the video, from
  the server's copy of them.
- Automatic quality keeps the original (direct play or remux) unless the
  picture stops for want of data for 2 s or more. Short waits and slow
  delivery moved it to a transcode though the network carried the file:
  a big file's buffer holds only seconds of it. From a stream in several
  sizes it now steps back up after calm minutes too, to the original when
  the network carries 1.6 times it.
- Automatic quality no longer leaves the original for a wait the server
  caused (a slow disk, a remux catching up): a wait of 2 s or more counts
  only on a network shown below 1.5 times the file's bitrate in the last
  2 minutes (where nothing showed it, the second such wait within 5
  minutes), and the server converting slower than the video plays doesn't
  count at the original. A title that starts lower for what was
  remembered of the network goes back up after 20 s calm, as high as the
  network carries, the original included.

## [0.0.1] - 2026-10-29

### Added

- First release with a version of its own (builds before it carried 0.2.0,
  the version every app shared).

[Unreleased]: https://github.com/pley-media-server/pley/compare/release-2026-12-29...HEAD
[0.1.34]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-29
[0.1.33]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-23
[0.1.32]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-22
[0.1.31]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-20
[0.1.30]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-19
[0.1.29]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-17
[0.1.28]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-12
[0.1.27]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-10
[0.1.26]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-09
[0.1.25]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-06
[0.1.24]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-04
[0.1.23]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-03
[0.1.22]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-01
[0.1.21]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-28
[0.1.20]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-27
[0.1.19]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-25
[0.1.18]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-24
[0.1.17]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-22
[0.1.16]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-20
[0.1.15]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-18
[0.1.14]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-16
[0.1.13]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-14
[0.1.12]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-12
[0.1.11]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-10.2
[0.1.10]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-10
[0.1.9]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-08
[0.1.8]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-06
[0.1.7]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-05
[0.1.6]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-04
[0.1.5]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-03
[0.1.4]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02.2
[0.1.3]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-02
[0.1.2]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-01.2
[0.1.1]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-01
[0.1.0]: https://github.com/pley-media-server/pley/tree/94985f768f39f4a230060cb47af9498ee8779ddf
[0.0.1]: https://github.com/pley-media-server/pley/tree/7e14bb9d498d054a73b2176cd8949b6864ffacd9
