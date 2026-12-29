# Changelog

Notable changes to Pley for iPhone, iPad, Mac and Apple TV, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Browse a mixed library's movies and TV shows together, under Titles and in collections. On
  iPhone and iPad, administrators can add one and set each folder's type.
- Manage server on iPhone and iPad, under Me, for an administrator: the dashboard (what
  plays, with Stop, the server's load and network, the transcoder, everyone's plays and
  storage), the libraries, accounts and profiles, and invitations.
- Themes: Settings → Appearance picks one of the nine themes and an accent over it, kept for
  each profile on this device.
- Audiobooks on iPhone, iPad and Mac: Listen's Audiobooks with Continue Listening, a book's page
  with its parts or chapters, and a player with chapter skips, 15 and 30 second skips, speeds
  from 0.75× to 3×, the chapter on the lock screen, and AirPlay. Books download to listen
  offline. Listen's Audiobooks has a search, today's listening time and your streak,
  each book's time left in Continue Listening, and your downloaded books; an audiobook
  library sorts by author.
- Shows and seasons have a Shuffle button after Watched, which plays their episodes in a random
  order, each once, and Shuffle on… in Play on…; the player's Episodes menu has Previous, Next,
  Shuffle and the season's episodes or the queue to jump to.
- Make a Mix, in a music library and on iPhone in Listen, picks up to five artists and
  makes a playlist of their songs and those of the artists most like them, on a server
  that makes mixes.
- A music library's Library tab lists its albums as well as its artists: Artists or Albums,
  above the grid.
- Home opens on a banner of new and top rated titles, with Play, My List and Details, and on
  iPhone, iPad and Mac its rows have larger titles and rounder pictures. On Apple TV, left and
  right turn the banner, and it gives way to the title you rest on once you move down to the
  rows.
- Search, before anything is typed, shows a library's genres to browse, and on iPhone, iPad
  and Mac your recent searches as chips and Discover as a card.
- A library's title is a menu that switches to another library, and Filter has a dot while a
  filter is on.
- Movie and show libraries filter by resolution (4K, 1080p, 720p, SD) and dynamic range (Any
  HDR, HDR including Dolby Vision and HDR+, Dolby Vision, HDR+, HLG, SDR) where they have more
  than one, and posters carry their quality badges ("4K", "DV") while filtered by either or
  sorted by bitrate.
- A library's collections are grouped by category, with a filter by
  category, and a collection's page shows its category. A row's See
  all, and on iPhone, iPad and Mac its title, opens its collection, and
  a Home row of same-titled collections from several libraries opens
  them together.
- Play on… lists Google Cast and AirPlay devices for movies, episodes and
  Live TV channels, and says "Starting on…" until the device plays. An
  AirPlay device asks once for the code it shows; on an Apple TV the code
  goes as its fourth digit is typed.
- The remote has a volume slider for a Google Cast device.
- The remote offers Skip Intro and Skip Credits while what a device plays
  is in an intro or the credits, and its back button goes 30 seconds, as far
  as forward.
- Pley in French, Spanish, German, Polish, Turkish, Simplified and
  Traditional Chinese, Japanese and Korean, as well as English: your account's language from Settings → Language,
  else the one picked with the globe before you sign in, else your
  device's, else your server's. Every screen on iPhone, iPad, Mac and Apple
  TV is in it, and so are dates, times, counts, the names of audio and
  subtitle languages, and errors. It changes at once, without starting
  again.
- Settings has a Date format (5 Dec 2026, 05.12.2026, 2026-12-05 and more)
  and a Time format (24 or 12 hours), apart from the language; Automatic
  writes English dates in the region's order, and follows the server's
  default date and time formats when it has them.
- Finds Pley servers on your network, keeps the ones you opened, and adds
  one by its address.
- Sign in with your browser on iPhone, iPad and Mac, or with a code and its
  QR code on Apple TV, iPhone and iPad. Your sign-in stays in the Keychain
  on this device only.
- Choose who's watching from the household's profiles, with the profile's
  PIN when it has one.
- A tab bar on iPhone, a sidebar on iPad and Mac, and a rail down the left on
  Apple TV; your profile, servers and sign-out are under Me.
- Home shows your rows with their posters, moved through with the remote
  on Apple TV.
- Browse your libraries: sort, filter, jump by letter, and put libraries
  in your own order. Home has See all, and long press or right-click for a
  title's actions. Screens update when something changes on the server.
- Full title pages: seasons and episodes, cast and crew, extras and
  trailers, More Like This, media info, your rating, watched marks and My
  List; people's pages; artist and album pages.
- Collections and playlists: play or shuffle them, add titles to playlists,
  make, rename, reorder and delete playlists, and save a library's filters
  as a smart playlist.
- Search, titles first, then Live TV and people, with recent searches;
  Settings for quality, the next episode, subtitle style and grid size;
  History, Diagnostics and About. On Apple TV, choose who's watching at
  start (a profile with a PIN asks for it, even the one used last) or
  always start as one profile.
- On the Mac: File and View menus with shortcuts, Settings (⌘,), About
  Pley, hover and right-click. On Apple TV, a row puts the focus back on
  the tile you left it on.
- Sign out of a server, or forget it.
- Your token goes only to the server you signed in to: before it goes, the
  server proves it holds your sign-in's key, again after half an hour, on
  another network, or when the server didn't answer. When another device
  answers at its address, the token stays here and Pley shows what it saved,
  as it does for a server that's offline.
- Play movies and episodes: Play or Resume on an item's page, the system
  player on each device (its own window on the Mac, with keyboard
  shortcuts), and each file sent as this device plays it best, in HDR and
  Dolby Vision where the screen shows them.
- A Quality menu with Original, Automatic and each quality; Automatic
  lowers the quality when the video doesn't play smoothly and goes back up
  when it can.
- Resume where you left off, Skip Intro and Skip Credits, Up Next for the
  next episode, chapters, and an audio track choice the server remembers
  for the whole show.
- Subtitles, text and picture (PGS, VobSub, DVB) alike, drawn over the
  video in your caption style, with a sync control, and text subtitles'
  style in the player's menu too; picture subtitles never force a
  conversion, and a heavy one never holds up the screen or the remote.
  Find Subtitles… in the player searches online through your server and
  adds the subtitles you choose, which show at once.
- Playback speed from 0.5× to 2×.
- Picture in Picture on iPhone, iPad, Apple TV and Mac: from the player's
  button, and by itself when you leave the app on iPhone and iPad; its ✕
  ends the playback.
- Live TV on iPhone, iPad, Mac and Apple TV: the categories, the guide and
  the channel cards, favorites and recently watched, a program's
  details, and the live player with channel up and down, a channel number
  typed or on Apple TV's number pad, AirPlay, and Watch here instead when
  every connection is in use. Search shows the channels it finds. Live TV
  stopped from another device, or its connection taken, stops at once and
  says why. Details say how a channel plays.
- Music: Play and Shuffle on albums, artists and music playlists, a track
  plays its album from there, and it plays on in the background and with
  the screen locked. A mini player and Now Playing (a window on the Mac,
  a tab on Apple TV) with Up next, Shuffle and AirPlay; the lock screen,
  Control Center, headphones and the Mac's media keys play, pause and
  skip music and videos.
- Download movies, episodes and whole seasons on iPhone, iPad and Mac to
  watch without your server: as they are, or smaller (Settings →
  Downloads), in the background, on Wi-Fi unless you allow mobile data.
  They're in Me → Downloads, and play with their subtitles, Resume and Up
  Next while the server is away; what you watched reaches the server once
  it is back.
- When the server doesn't answer, the app opens on what it saved of your
  screens under "Pley is offline", with Downloads on iPhone, iPad and Mac,
  and reconnects by itself (Apple TV too).
- A video that loses the server plays what it has loaded and keeps trying
  to reach the server for 90 seconds, then plays on where it stood.
- Continue Watching on Apple TV's Top Shelf: with Pley in the top row,
  your titles in progress show with their pictures and progress, and one
  opens its page or plays.
- Pley's icon on iPhone, iPad, Mac and Apple TV. On Apple TV it moves in
  layers as it's focused, and the Top Shelf shows Pley's icon and name
  until there's something to continue.
- Requests on iPhone, iPad and Mac: discover movies and shows in Discover
  or from Search, ask for them (picking a show's seasons), follow your
  requests, and hear when they're ready. Administrators approve and
  decline under Me, with a count on Me's tab.
- Requests on Apple TV, as on Android TV: a Discover tab (Your requests,
  or Requests for administrators, where you can't ask) with its count,
  posters to browse and ask for, Which seasons? and each request's actions
  in a panel down the side, Discover's titles in Search, and a pop-up when
  something you asked for is ready to watch.
- In Discover and Search's Discover titles, a movie or show a library has
  whole opens its library page, where it plays.
- A remote for your other devices on iPhone, iPad and Mac: a bar above
  the tabs, or a toolbar button on the Mac, shows what plays on them, and
  plays, pauses, seeks, skips, goes to the next or previous track (or
  channel) and stops it. Every Apple device, Apple TV included, obeys
  your remotes, the web's too, while Pley is open or music plays, and
  music paused here stays on them.
- Your remotes can change the audio and subtitles of a movie or an episode
  playing on an Apple device, and see which ones it plays.
- The remote lists all your other devices that are on, playing or ready
  to play, each with its kind: choose one for its controls, with Audio and
  Subtitles, and Next wherever there is one.
- Play on… sends a title, a show, an album, an artist, a track or a
  playlist (Watch on…, a Live TV channel) to another of your devices.
  Every Apple device, Apple TV included, plays what you send it as its own
  Play would, and says where it came from; on Apple TV the player's other
  notices show too.
- Your remotes can change the quality of a movie or an episode playing on
  an Apple device, as its Quality menu does, and see which one it plays.
- Play on… sends the audio and subtitles picked on a movie's or an
  episode's page, and the device plays it with them. A channel sent to a
  device already watching Live TV changes channel there, and what you send
  to an iPhone, iPad or Apple TV no longer waits behind a sheet open on it.
- The remote on iPhone, iPad and Mac: Audio, Subtitles and a new Quality
  are symbols beside Stop, which now asks first. Live TV shows how far
  along the program is, its times and what's next, with a channel
  rocker in place of the seek bar and skips. A device playing nothing says
  "Send something here with Play on…"
- When the server has video transcoding turned off, the Quality menu
  offers only Original.
- On Apple TV:
  - Home shows the backdrop of the title you rest on behind the page.
- Live TV has Recordings, beside Guide and Channels: recorded shows and films play from there, resuming
  where you stopped.
- The version of a movie or an episode you pick is remembered, and a
  movie's default version is marked in the Version list.

### Changed

- Search puts the group with the title you typed first, before titles found by their summary.
- The remote bar says what plays first, then "Playing on" or "Paused on" the device.
- The Playlists tab on iPhone and Apple TV is now Listen: recently played albums, your
  playlists (video ones marked), artists and your music libraries.
- Skip Intro and Skip Credits show by themselves for 8 seconds as an intro
  or the credits begin, then only with the player's controls, so they no
  longer sit over the picture, or hold Apple TV's focus, for the whole
  segment. Seeking back into one shows Skip again for 8 seconds.
- Up Next's card shows the next episode's name without its picture, so it
  covers less of the credits.
- Movies, shows and music without a picture, or whose picture doesn't
  load, show their title's colors with Pley's mark, as the other apps do,
  in place of a gray box, on tiles, an item's page, playlists and
  history, where their name is beside or under the picture. The mark
  shows what they are: a clapperboard for movies, a TV for shows, notes
  for music.
- English words are spelled the American way: color, favorite, program.
- A library's Recommended tab no longer ends with a row of every collection.
- Requests: a sign-in from before the app could ask says "Sign in again to ask for movies
  and shows" without a second line, and its button reads Sign in.
- A title's page on iPhone, iPad and Mac: Resume and From start share the
  row, with how far you got and the time left inside Resume; a line of
  facts no longer ends in a dot where it wraps, nor repeats the edition the
  Version picker shows; Version names the edition, with the picture, codec
  and size in its menu; and Audio and Subtitles show their choice on one
  line.
- On iPhone: Library takes the place of the Libraries tab. A tap opens a menu of your
  libraries and Live TV, and the tab takes the name of the one you chose.
- On Apple TV:
  - It looks as the other TV apps do: a rail down the left in place of the tab bar, with
    the first six libraries and Libraries for more, an accent ring around the tile you're
    on, Play filled and the other buttons outlined squares, and the rating and quality
    boxed. A library's title switches to another, or puts them in order with Edit order.
  - A library's page has more room: its top scrolls away with the titles, the letters run
    down the right of the screen, and the posters fill its width.
  - Who's watching has Sign out, so a profile that needs its password can be signed in to
    with a code, and its profiles sit in the middle of the screen as round pictures that
    grow with the focus.
  - Pages leave less empty space at their sides.
  - In Settings, Switch profile, History, Servers, Sign out, Diagnostics and About are
    rows like the settings under them, each with its symbol, and Sign out is in red.

### Fixed

- Messages in Chinese end with "。" rather than an English full stop.
- Coming back to Pley always brings its screens up to date.
- Play resumes a movie or episode stopped part way through a rewatch, and
  its tile shows how far it got.
- A video playing on a TV through AirPlay goes on when you leave Pley or
  lock the iPhone or iPad.
- Music playing here pauses once Play on… sends something to another
  device, rather than playing in both places.
- Up Next no longer comes during credits that something follows (an
  after-credits scene, a show's last minutes); it comes at the end
  instead.
- Traditional Chinese uses the words people use in Taiwan, such as 影集 for
  a show, 單集 for an episode, 藝人 for an artist, 類型 for a genre, 項目
  for an item and 設定檔 for a Dolby Vision profile, and quotes with 「」.
- Simplified Chinese calls an artist 艺人 everywhere.
- In Simplified and Traditional Chinese, a title's Cast row is named for its
  actors, and a crew member without a named role is called 工作人员/工作人員.
- Live TV's group search finds a name with a dotted İ ("türkiye" finds
  "TÜRKİYE").
- On a 12-hour clock, Chinese writes the time as the other apps do, "下午9:05",
  not "晚上9:05".
