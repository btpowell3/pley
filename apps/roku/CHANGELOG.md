# Changelog

Notable changes to Pley for Roku, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `release-<date>`; [docs/RELEASING.md](../../docs/RELEASING.md)
describes how they are made.

## [Unreleased]

## [0.1.27] - 2026-12-29

### Added

- Mixed libraries list their movies and TV shows together under Titles.

### Changed

- The version of a movie or an episode you pick is remembered, and a
  movie's default version is marked in the Version list.
- In the player's Quality menu, Original shows the video's resolution and
  bitrate.

### Fixed

- In Chinese, a collection's or playlist's size counts videos (部影片), not
  headings.

## [0.1.26] - 2026-12-23

### Added

- Live TV has Recordings, beside Guide and Channels, while there are some:
  recorded shows and films play from there, resuming where you stopped.

## [0.1.25] - 2026-12-22

### Fixed

- Along a season's episodes, the line at the top of the details follows
  the episode focus is on: its air date and rating, not the page's.

## [0.1.24] - 2026-12-19

### Changed

- Search lists the title you typed first.

## [0.1.23] - 2026-12-17

### Changed

- Errors about TMDB's key or subtitle search point to Settings → Metadata
  on the web.

## [0.1.22] - 2026-12-16

### Added

- Pley plays the title, or tunes the Live TV channel, that a Roku deep
  link names.

### Changed

- Needs Roku OS 15 or newer.

### Fixed

- Videos whose only audio is 5.1 AAC play with sound, and their audio track
  is listed.

## [0.1.21] - 2026-12-12

### Added

- The app is in Japanese too, in your profile's language or the one picked
  with the globe, with dates, numbers and counts written the Japanese way.
  Titles, names and channels from your server show in Japanese with every
  kana and the common kanji (JIS level 1), and with the curly quotes,
  dashes, accented letters (Ł, ğ, ő), Greek and Cyrillic English shows, in
  one weight of type.
- The app is in Korean too, in your profile's language or the one picked
  with the globe, with dates, numbers and counts written the Korean way.
  Titles, people, channels and profile names from the server show in
  Korean in full, not as empty boxes, with the curly quotes, dashes,
  accented letters (Ł, ğ, ő), Greek and Cyrillic English shows, in one
  weight of type: Korean titles aren't bold.

### Fixed

- On a 12-hour clock, Chinese writes no space after 下午 or 上午 ("下午9:05"), as
  the other apps do.
- A message about requests in Chinese ends in "。", not ".".
- In Chinese, why a video can't play and what you may still ask for follow
  "。" with no space.
- A forced subtitle track whose name says so in Chinese or Japanese ("中文（强制）")
  isn't called forced a second time.

## [0.1.20] - 2026-12-10

### Added

- The app is in Turkish too, in your profile's language or the one picked
  with the globe, with dates, numbers and counts written the Turkish way.

### Fixed

- Live TV's group search finds a name with a dotted İ ("türkiye" finds
  "TÜRKİYE").
- Home's hero no longer shows time left for a track heard to its end and
  played again part way; it plays from the start.

## [0.1.19] - 2026-12-09

### Fixed

- Play resumes a movie or episode stopped part way through a rewatch, and
  its tile shows how far it got.

## [0.1.18] - 2026-12-06

### Added

- German, with dates, numbers and counts written the German way.
- A Date format and a Time format in Settings, apart from the language;
  Automatic follows the server's defaults.

## [0.1.17] - 2026-12-04

### Added

- The app is in Polish too, in your profile's language or the one picked
  with the globe, with dates, numbers and counts written the Polish way.
- An album's page marks the track playing.
- Live TV's guide shows each channel's number and name beside its logo,
  with a star for a favorite.

### Changed

- Home's tiles sit closer under their row's title, the first row shows
  whole under the hero, and See all has an arrow.
- A TMDB title's page shows its certification and rating as a library
  title's page does, and Which seasons? ticks a box filled with the accent.
- An episode's page shows "S1 E2 · Pilot" under the show's name and the
  time left; a title's page lists Extras before Cast & crew, puts its
  credits under the summary unless Cast & crew is right under its buttons,
  and separates genres with dots.
- A person's page has a larger photo, and a collection drawn from several
  libraries names each library on its button.
- The rail keeps Settings at its foot and holds still as the app starts;
  open, it names the profile and widens for long library names, and
  Discover's icon shows how many requests wait.
- Side panels dim the rail along with the page.
- Signing in, choosing a server, a server out of reach, Which seasons? and
  the pages of text start at the same margin as the other pages.
- Signing in ends on a check, and the language picker is a side panel.
- Who's watching? gives names more room, bold on the focused profile, and
  shows problems in red.
- A library's sort and filters are chips, its tabs fit their words, the
  Filter panel shows each filter's value, and a filtered library counts
  "3 of 175 movies".
- Playlists are square covers, five across, and Delete is a trash can.
- Sort libraries has the rail and the side panels' rows.
- An album's page has larger art and the artist on a line of its own; its
  tracks and Now Playing's Up next fill the focused row with the accent.
- Now Playing's scrubber matches the video player's, and Now playing
  buttons use the rail's Now Playing icon.
- Live TV's channel cards are three across, clear of the keys' hint, and
  the guide names its day in the app's language.
- Live TV's guide shows two hours at Android TV's scale and keeps the
  program in focus in view; Play takes the focus back to what's on now.
- Live TV's guide writes its times in the app's clock, the day over the
  channels and the time now in a pill over the now line, as on Android TV.
- The live player's channel list fills the focused row with the accent;
  its banner fades in, reads "Next 10:00 AM · Title" and has a matching
  Live badge.
- Skip Intro and Skip Credits are a rounded button with chevrons.
- Dialogs are Pley's own, as on Android TV, in the app's type and theme,
  with words and PINs typed inside them, and Back closes them.
- Sunshine is rounder, as on the web: tiles and their focus ring, buttons,
  chips, cards and the player's controls have larger corners.

### Fixed

- Back from one of Home's lower rows brings the first row back under the
  hero.
- Home's info block no longer stays on the last title while See all has
  the focus.
- "Details and pictures from TMDB." reads in every theme and is no longer
  cut off.
- The ready-to-watch card no longer shows the page through it.
- In a light theme, the keyboards and the PIN pad are dark, as the players
  are, without black lines between their keys; Settings marks the
  category in use, a title's watched tick sits on the page's color and
  Now Playing's focused track stands out.
- Appearance shows the focus on the accent in use.
- A title's page no longer shifts its rows as the focus moves along its
  buttons, nor a collection's page its posters.
- Going down the rows of a title's page, a person's page or Collections
  shows the focused row whole.
- A show's Episodes page checks the season it shows.
- Try again after the server was out of reach brings back the profile:
  its avatar, Discover, the requests and its theme.
- When another device answers at a saved server's address, as a server
  set up anew does, the app says so and how to connect to it again.
- In the live player's channel list, a channel with nothing on has its
  name in the middle of its row.
- The start of a focused row in Settings, Sort libraries or Live TV's
  categories is no longer shaded by the rail.
- With the rail open over Settings, the category shown keeps its fill.
- Live TV's guide no longer offers Rewind and fast forward for earlier
  and later times.
- In Traditional Chinese, 简体中文 in the language list no longer starts
  with an empty box.
- A poster's time left is no longer cut short in French, Spanish and
  Chinese: it reads "Quedan 1 h 30".
- A picture subtitle no longer runs under Up Next's card: it rises above
  the card while the card shows.
- In light themes, Live TV's guide no longer has a black time bar or a dark
  fade under its rows.
- Live TV's time bar no longer cuts the time now or its last time at its
  ends ("2:05 AM" at 12:05).
- The focus shows on the category reached past Regions or More groups in
  Live TV and the live player, and on the track reached past a disc's
  heading on an album.
- A title's page no longer goes blank once a side panel over it closes.
- In Spanish, a playlist's trash button is no longer under its entries.
- After the language changes, Live TV's guide no longer shows an episode's
  code or New in the language before.
- A playlist's line under its cover fits in Chinese.
- A profile's PIN can have up to 8 digits, as on the other apps.
- A long message from the server ends at a word, with an ellipsis, rather
  than in the middle of one.

## [0.1.16] - 2026-11-28

### Added

- Themes and accents in Settings → Appearance, as on the web, kept for each
  profile on this TV.

### Changed

- The profile's avatar on the rail, in Settings and in "Who's watching?" is
  its picture, or its initial on its own color, the same color as on the
  other apps, whatever the theme.
- Up Next's card shows the next title's name without its picture, so it
  covers less of the credits.
- Skip Intro and Skip Credits show on their own for 8 seconds, then only
  with the player's controls, so they no longer sit over the whole intro
  or credits and hold the remote's OK.

### Removed

- The player's controls no longer say "Ends at" with a time under the
  clock while paused: the time left stays by the scrubber.
- The sleep timer is gone, from videos and music.

### Fixed

- Home chosen on the rail after the language changed comes in the new
  language.

## [0.1.15] - 2026-11-27

### Added

- Live TV has Playback details on the Replay key, and its banner shows
  how the channel plays, as the player does for a film.
- A transcode's Playback details name its encoder.

### Fixed

- A title whose size isn't known yet shows none, not "0 B".

## [0.1.14] - 2026-11-25

### Fixed

- The player's Playback details scroll with Up and Down, as on Android TV:
  lines below the panel's foot couldn't be reached. While a conversion's
  figures change every 2 seconds, they stay where they are scrolled to and
  only the figures that changed are drawn again, where the whole panel was
  laid out anew each time.

## [0.1.13] - 2026-11-24

### Changed

- Movies, shows and music without a picture show Pley's mark instead of
  their title, which the line under it shows. The mark's glyph says the
  kind of library: a clapperboard for movies, a TV for shows, notes for
  music.
- Discover says what the poster in focus is: over its rows, the title's
  name, its year, kind, rating and badge, and the start of its overview,
  with its backdrop behind, as on Home. The hero went off the screen
  there, and nothing said what a poster was.
- Rows of posters scroll with less work: a tile lays itself out again
  only when its size or shape changes, and a title's page only when its
  words do. A title's page adds More Like This and its collections under
  its rows as they come, without drawing the others again.
- A title's page keeps the title, its line and two lines of the summary
  at the top while the focus is in the rows under it, as Android TV's
  info block does: on an episode, its name and its own summary. The
  title's words went off the top of the screen.
- Dialogs' and notices' buttons are the pages' pills: each inside its
  edge, the focused one in the accent, where Roku's showed the others as
  bare words (Which seasons?, subtitle sync, the sleep timer, Up next,
  a title ready to watch, Can't reach the server, sign-in, Sort
  libraries and the rest).
- The side panels share one look: a title's menus and the language list
  have the player's, a library's and Settings' rows and title.
- The rail starts at the top of the screen and shows every entry,
  Settings at the foot, its entries a little shorter when there are many.
- The rail no longer has the requests: they open from Discover's button,
  which shows what waits there.
- A library opens on Recommended. The Library tab keeps the sort and
  filters it was left with.
- A library's sort shows as its name and its order's arrow ("Title" and
  the rising bars) in place of "Title, A to Z", and the sort's panel
  marks the current one with that arrow, without the line under it.
- The backdrop of Home, Discover, a title's page and a collection fades
  from one picture to the next: it went blank until the next one came.
- The focus moves at once in every list, grid and row of posters, a menu
  and a side panel alike: Roku's lists glided to each item, so a press
  felt slow and the highlight went dark until it arrived. Holding a key
  still scrolls.
- The player's buttons keep their size when focused, and Previous,
  Play/Pause and Next show no name under them, their icons saying it.
- A focused button or tab keeps its size: Resume and the other buttons
  on a page no longer grow.
- The player has its own controls, drawn as Android TV's: the title, how
  it plays and the clock at the top, a scrubber with the time played and
  left, and a row of buttons (Chapters, Sleep timer, Previous, Play/Pause,
  Next, Subtitles, Audio, Quality, Info) whose panels slide in at the right.
  Left and Right seek 10 s a press, held they scrub, with the server's
  seek previews over the scrubber; Down's menu is gone, and Options opens
  Subtitles.
- The app draws its player in Roboto, with Lucide's icons, as the Android
  app does.
- Home, the title pages and every tile look as on Android TV: an icon rail
  that opens with the focus (the profile at its top), backdrops over the
  whole screen with no hard edges, a line of facts with the rating and
  quality in boxes, Play as a pill beside round icon buttons, and tiles
  with round corners that grow with the accent's ring when focused. Every
  screen's text is in Roboto.
- The rail is at the left of every page, not only Home, as on Android TV:
  Left opens it from a page's edge, and an entry chosen there switches
  pages. Libraries show seven posters a row.
- Settings looks as on Android TV: categories at the left (Profile,
  Playback, Server, Diagnostics, About, Sign out) and the focused one's
  rows at the right, with an icon and the current value under the label,
  a switch for the next episode, and choices in a side panel. Profile has
  your picture and name on top, and Manage your account on the web shows
  where and what.
- Discover's hero looks as Home's: its backdrop over the whole screen, its
  facts in a line with the star, Request or Open as a pill and Details as
  a round button. Rows of posters leave room under their titles, which are
  in the bold of Android TV's sections.
- A show's page has its episodes under its seasons, as on Android TV: the
  season focus rests on shows its episodes, and OK on a season goes down
  to the episode to watch.
- A show's Episodes screen has the rail, and Play as a pill.
- An album's, an artist's and a playlist's buttons are Android TV's: Play
  a pill, Shuffle and the rest round icons, named while focused.
- The focus in menus and side panels moves at once, the words clear of
  its edges: it slid behind the remote, and Roku's lists put their words
  against its left edge.
- Now Playing's buttons are round icons, named while focused, and the
  sleep timer running says what is left.
- The remote's Play key plays the movie or episode in focus on Home, a
  library, a collection or a title's rows, from where it was left, as on
  Roku's own screens.
- Lists' rows (episodes, tracks, requests, channels, profiles) are in
  Roboto too: they kept Roku's own font.
- Side panels hide the page behind them: a library's and the requests'
  are the player's 720 px panel now, and none lets the page show through.
- Search's rows run to the screen's edge, a music library's tiles show
  both lines under them, Watch history's rows are as wide as the page, and
  a request page's and a collection's words stay clear of their picture.
- Round buttons are circles, as on Android TV, and Live TV's guide shows
  its focus in the accent, its program's words on one line.
- A collection's and a request page's buttons are the pill and round
  icons the title pages have.
- A title's rows start under its words and buttons rather than near the
  screen's foot, and a person without a photo shows their initials.
- An album's, a playlist's and a show's episodes page keep their line
  and buttons right under the title, whether it takes one line or two.
- Requests' rows leave room for the hint under them, and the mark of news
  sits before a title instead of pushing it along.
- The live player's banner and channel list, and the server list's hint,
  end inside Roku's title-safe area.
- Now Playing's buttons are under its scrubber, beside the cover, with Up
  next below them; a button's name no longer runs past the screen's edge.
- "Who's watching?" shows round profiles with the accent's ring, as the
  rail's.
- Media info and the player's Playback details lay out as Android TV's:
  a bold heading over each block, each label in gray beside its value,
  and Media info scrolls smoothly with a bar showing where.
- Now Playing's "Up next" is a section's heading, as on the title pages.
- A collection's page and a request's title page have the backdrop over
  the whole screen with no hard edge, as the title pages.
- A collection's posters start under its buttons, their names in view,
  instead of at the screen's foot.
- Playlists' New playlist is a pill with a plus, as a page's buttons are.
- A title's page scrolls at 60 fps, its rows and its Media info alike (40
  before): what a panel covers isn't drawn, and under the rows the
  backdrop alone is dimmed.
- Discover's rows scroll at 60 fps (35 before): under them the backdrop
  alone is dimmed, as on a title's page.
- The player panel's hint ends inside the title-safe area on two lines.
- A movie or episode started and not finished says what is left on its
  tile ("1 h 14 min left", "S1 E3 · 18 min left") instead of its year, as
  on Android TV.
- Now Playing is laid out as on Android TV: the rail at its left, a large
  cover, and beside it the title over the artist and album, the scrubber,
  the buttons, and Up next in rows of two lines, the track playing marked
  with a waveform.
- Live TV's guide ends at the right margin, and its list of categories
  above the title-safe area's foot.
- A collection's "Collection" has Android TV's layers before it, and its
  badges are outlined as a title's rating is.
- Menus are square: the side panels, the focus in their lists and in the
  rail. Buttons, the player's controls and pictures keep round corners.

### Fixed

- Up Next no longer comes during credits that something follows (an
  after-credits scene, a show's last minutes); it comes at the end instead.
  Without credits, it comes at the end too, rather than 30 s before it.
- A Discover or requests page that can't load, with nothing to say under
  its title (TMDB isn't answering), has its button under the title: an
  empty line held it further down.
- A show's page opens on the next episode's season even when the
  seasons come before the server says which episode is next, and a
  season stays chosen as the page's rows come in.
- Home chosen in the rail puts the focus back on what had it, shown: it
  went to the page itself, and the next key only brought it back.
- What is meant to be bold is: episode, request and channel titles, the
  status pills, an artist's Albums and Search's recent searches heading
  showed in Roboto's regular weight.
- Media info and the player's Playback details end at a whole line, and
  scroll a line at a time, where a line was cut in half at the foot.
- Choosing a language the server is too old to keep says to update Pley
  on the server, in place of the server's own message.
- Chinese shows: Roboto and the Roku's own font have no Chinese
  characters, so its words were empty boxes. The app draws Chinese in Noto
  Sans SC and TC, and the language list shows 简体中文 and 繁體中文.
- Spacing on several pages: a library's rows sit as far under its tabs as
  its grid, the requests' list no longer touches its tabs, Live TV's guide
  clears its hint and its categories sit on the pages' edge, a show's
  Seasons row isn't cut at the foot of the screen, a TMDB title's rows
  sit under its buttons, and Search's rows, the Playlists grid and a
  collection's posters keep the other pages' gaps. Wide tiles are a
  little smaller, so four fit whole in a row.
- On Discover, the requests' button and TMDB's credit line up with the
  page's name.
- A focused poster's outline sits against its picture: it stood off it,
  and on a wide tile reached the next one and was cut at the row's left.
- The focused poster at the right end of a row keeps its whole outline:
  the row reached the screen's edge, which cut it off.
- In a library's Recommended and Collections rows, and on Discover, the
  focused row stays at the top: below it, its highlight was cut off at
  the foot of the screen.
- Channel and program names with letters Roboto lacks ("ᴿᴬᵂ", "ʜᴅ") show
  them as plain letters instead of empty boxes.
- An artist's and a person's picture is round with no square corners
  behind it: a mask cuts pictures, not the ground under them.
- After the language changed, the rail marked Settings over Home, scrolled
  to its foot.
- A page chosen in the rail closes it on its own entry: Settings, under a
  long list of libraries, left the rail showing its top with no entry
  marked.
- People's pictures in circles, and stills of another shape than their
  tile, are cropped, not squeezed: Roku OS 16 drew them stretched.
- Search's groups line up under their titles, a channel's cards as the
  titles' tiles, the same room under each title.
- Search's recent searches line up with their heading and with the
  results' row titles.
- On Roku OS 16, Search showed Discover's titles as Live TV channels, and
  a channel chosen in Search, or the channel playing in the live player's
  list, wasn't found: Roku's own ContentNode now has a channelId field,
  which kept the app's channel numbers out.
- Cast and crew, and the people Search finds, are circles with their names
  and roles in view, as on Android TV: their tall pictures left the names
  below the screen.
- Request more seasons shows its words, not a picture left from another
  tile.
- Back from the player, a title's page has the focus on its buttons again:
  it was left with none, and the remote did nothing there.
- The first video played after the app starts plays as it should: its
  stream failed at once, so a file that plays as it is was converted, and
  a conversion flashed "Can't play this item" before it played.

## [0.1.12] - 2026-11-22

### Fixed

- Dates in Chinese read 3月5日 and 2026年3月5日.
- Traditional Chinese uses the words people use in Taiwan, such as 影集 for
  a show, 單集 for an episode, 藝人 for an artist, 類型 for a genre, 項目
  for an item and 設定檔 for a Dolby Vision profile, and quotes with 「」.

## [0.1.11] - 2026-11-20

### Added

- Simplified and Traditional Chinese.

### Changed

- English is spelled the American way (color, favorite).

## [0.1.10] - 2026-11-18

### Added

- A library's Collections tab groups collections by category, with a
  Category filter; a collection's page shows its category; and a
  Home row of collections from several libraries opens them together,
  each row's See all opening its collections.

## [0.1.9] - 2026-11-14

### Fixed

- The remote works on the screen that opens, such as a show's Episodes,
  where on some Rokus it kept moving the page underneath.
- On some Rokus, lists no longer skip presses, such as Down through a
  season's episodes, and pages no longer stall on Loading or say the
  server can't be reached while it can.
- Home's rows scroll to the row you move to, and on some Rokus the title
  you're on in a row is highlighted again.

## [0.1.8] - 2026-11-12

### Added

- When the server has video transcoding turned off, the Quality menu
  offers only Original.

## [0.1.7] - 2026-11-06

### Added

- Pley for Roku is in French and Spanish as well as English: your
  account's language, else the one picked on the Roku, else the Roku's,
  else the server's. Settings → Language picks your account's, on all
  your devices, or Automatic; on a server from before languages, which
  can't keep your account's, it keeps your choice on this Roku. Dates,
  times, numbers and counts follow the language, and the app starts in
  the one it showed last.
- A globe at the bottom right of Choose your server, and at the top right
  of the sign-in code, picks the Roku's language before anyone signs in:
  Automatic (the Roku's own), English, Français or Español.
- "Play on…" from someone else's profile in your household plays on the
  Roku as their profile: the Roku switches to it first, without asking
  its PIN (the phone or browser did). What was playing stops first, and
  where it got to is saved for the profile that was watching. When the
  switch can't be made, the Roku says so and plays nothing.

### Changed

- The Roku starts straight into Home as the profile it was left on when it
  has no PIN, where a household of several profiles was asked "Who's
  watching?" each time. A profile with a PIN still asks first, and Switch
  profile still shows every profile. Settings' Always start as
  calls this Profile used last, where it said Ask who's watching.
- A pause from your phone or browser no longer brings up Roku's controls
  on the TV: the player says what the remote did for a moment at the top
  ("Paused", "Playing", "+30 s", "Jumped to 12:34", the audio, subtitles
  or quality picked). Your own key brings the controls back.

## [0.1.6] - 2026-11-05

### Added

- Your phone or browser changes the quality of a film or episode playing
  on the Roku, as the player's Quality menu does (the pick is kept as the
  Roku's), and sees which is picked. A film or episode sent with "Play
  on…" plays with the audio and subtitles picked on its page.
- Your phone or browser plays a film, an episode, a show, an album, an
  artist, a track, a playlist or a Live TV channel on the Roku ("Play
  on…"): it starts as the Roku's own Play would, in place of what plays,
  and the Roku says "Playing from" the device it came from. It needs an
  `http://` server, as the rest of the remote does.
- Your phone or browser changes the audio and subtitles of a film or
  episode playing on the Roku, as the player's own menu does (a pick is
  saved for the show or movie), and sees which play. Like the rest of the
  remote, it needs an `http://` server.
- Your phone or browser controls what plays on the Roku: a film or
  episode plays, pauses, seeks and skips, and goes on to the next one;
  music does the same, and goes back a track; Live TV changes channel.
  Remotes list the Roku by the name it has in Roku's settings, and need
  an `http://` server: with `https://`, they offer only Stop. Music
  stopped from another device or by the server's administrator now stops
  too, and Live TV stopped that way says who stopped it, with their
  message.
- The player's menu (Down) has Subtitles and Audio, listing every track of
  the file, picture subtitles too, as the other apps' players do. A pick is
  saved for the show or movie.
- The player shows the title at the top for a few seconds as each item
  begins.
- When the server is out of reach for a moment, the player says
  "Reconnecting…" and goes on where it was, its queue kept, for up to
  90 s, where it used to leave for a screen saying the server can't be
  reached.
- Home has a hero for the first of Continue Watching, with Resume, From
  start, Info and the watched mark, and in its rows an info block about
  the title focus rests on, the backdrop following it, as on the other TVs.
- Collections, in Home's menu, shows every library's collections, a row
  each.
- A title's page says who made it and who is in it ("Directed by …
  · Starring …"), and its More has Details: the whole summary, the crew,
  the original title, the release date, the studio or network and how
  many times it was played.
- An album's page has Go to artist, and Now playing while music plays;
  Now Playing's scrubber, Up from its buttons, moves 10 s with Left and
  Right.
- A playlist entry's Options key goes to its title's page.
- The live player's Options key adds the channel playing to the
  favourites or takes it out.
- The live player's channel list shows another category or a search, and
  a channel chosen there makes channel up and down go through that one.
- The Options key on a programme in Live TV's guide, or on a card, shows
  its details.
- The requests' tabs say how many each holds, and Discover's way to the
  requests how many wait there, in red while some couldn't be sent.
- A Discover grid whose next page fails ends in a tile to try again.

### Changed

- Requests: a sign-in from before the app could ask says "Sign in again to ask for movies
  and shows" without a second line, and its button reads Sign in.
- Up Next waits at the end of an episode once cancelled, or when the next
  episode doesn't play by itself, where the player used to leave.
- A video that stands still for 12 s is converted or opened again, and the
  player says when the server can't convert it fast enough.
- A title the server refuses to play offers Try again where asking again
  may help.
- Playback details stay up to date while they show.
- Home's menu is in the other TVs' order: Search, Home, Discover and the
  requests, Live TV, the libraries, Playlists, Collections, Now Playing,
  then Settings.
- Home with nothing to show says why: no libraries yet, a scan under way,
  or nothing in them yet.
- Live TV opens at the last channel watched, after a restart too.
- Back in Live TV's guide goes back to now first, and from a search to the
  category before, then to the categories; Clear in the search goes back
  to the category before too.
- A Live TV channel that fails is tuned again after 1 s and then 3 s
  before the player says why.
- A page of channels or a part of the guide that didn't load is asked for
  again; with nothing to show, Live TV offers Try again.
- What's on in Live TV and in the live player moves on as programmes end.
- When every connection is in use and none can be taken over, the notice
  says what can be done instead.
- When trending has nothing the profile may ask for, Discover's hero is
  the first title of the next row that has one.
- Search's Discover row looks through up to 3 of TMDB's pages for up to
  20 titles the libraries lack, so it no longer goes missing when TMDB's
  first page is all in the libraries.
- Without the event stream, the requests and Discover's Your requests are
  asked again every 30 s.
- Ready-to-watch news shows in a card at the bottom right with the
  title's poster, Open and Close, once the remote rests, as on the other
  TVs. It gives the focus back when closed, goes by itself after 10 s,
  and never shows on the requests.
- A movie or show in Discover or Search's Discover row that a library has
  whole opens its library page, where it plays, not a page with only Open
  on it.

### Fixed

- Live TV's Up or Down, still finding the next channel when another is
  picked from the list, no longer changes channel a moment later.
- A video resumed past the end of what its file holds is converted or
  opened again, instead of being counted as watched.
- The server hears of a seek at once, so the title resumes from there on
  other devices.
- Chapters are offered in the player's menu only for a file with two or
  more.
- Choosing a Live TV category or searching takes the focus to its
  channels.

## [0.1.5] - 2026-11-04

### Changed

- The channel's tile on the home screen shows Pley's mark above its name,
  centred.

## [0.1.4] - 2026-11-03

### Added

- A library of movies or shows filters by resolution (4K, 1080p, 720p, SD)
  and dynamic range (Any HDR, HDR including Dolby Vision and HDR+, Dolby
  Vision, HDR+, HLG, SDR) in its
  Filter panel, offering those its titles have. Clear filters clears them,
  the library keeps them, and Save as… saves them.
- A library sorted by bitrate, or filtered by resolution or dynamic range,
  badges its posters with "4K" and their dynamic range ("DV", "HDR+",
  "HDR", "HLG"), as the other apps do. Sorted by bitrate, each poster
  shows its bitrate and size under it ("42 Mbps · 23.4 GB").

### Changed

- Search shows movies, shows and episodes first, then music, then Live
  TV, then people, the closest matches first in each.
- A Live TV channel whose connection someone else takes over stops at
  once and says why, under "Live TV stopped", with Watch again, where it
  said so only once its stream had broken, with no way to watch again
  but Other channels.
- Search shows every title, person and Live TV channel it finds, up to 200
  of each, where it stopped at 40 titles and 12 people and channels.

## [0.1.3] - 2026-11-02

### Changed

- PGS subtitles are drawn by the app over the video instead of being burned
  in by the server, so a file with them plays as it is and keeps its HDR,
  and subtitle sync moves them without the video stopping. A server too old
  to make their pictures still burns them in, and so does every server for
  VobSub and DVB.

### Fixed

- Settings' Always start as no longer starts the Roku as a profile with a
  PIN without it: the start opens on that profile's PIN pad, and Cancel
  shows the other profiles. While the Roku doesn't know whether the
  profile it was left on has a PIN, as at the first start after this
  update, the start asks "Who's watching?".

### Security

- Before the token goes to the server's address, the server proves it is
  the one the Roku signed in to, at that address: the access token, which
  the player and the pictures use too, waits for a proof made on this
  network within the half hour, the refresh token and a profile's PIN for
  one made then. Another device at the address on another network gets
  nothing, nor does one passing the challenge on to the server from
  elsewhere; the Roku says "Another device answers there." One that takes
  the address on the Roku's own network may get an access token (an
  hour's) within the half hour, never the refresh token. A sign-in from
  before starts checking within the hour, as its token is renewed.
- Changing servers no longer lets the event stream connect to the server
  chosen with the token of the one before, before either proved anything:
  that token is withdrawn before the address changes.

## [0.1.2] - 2026-11-02

### Added

- Seek previews: fast forward and rewind show pictures of where they go, in
  Roku's own bar, once the server has made the file's previews. Needs a
  server from the same release.
- A title's page rates it: No rating, or 1 to 5 stars, as on the other
  apps; once given, More says it (Your rating: 4 stars).
- A title's page has More…, as on the other TVs: the rating, Go to show
  and Add to playlist, in a panel at the right, which keeps the column of
  buttons short.
- A movie's or an episode's page has Audio and subtitles: the audio
  (Automatic, named by its language, or a track) and the subtitles (Off or
  a track) to play, saved for the movie or show before it plays.
- A title with several files plays the version chosen in Audio and
  subtitles, one line each (4K · HEVC · DV P8.1 · TrueHD Atmos 7.1 · 62.0
  GB).
- More… → Media info: each file of a movie or an episode and every one of
  its streams in full, as on the other apps.
- A title with a trailer among its extras has Trailer on its page, which
  plays it from the start.
- An episode's More… and the Options key on its tile have Go to season,
  its season's episodes; Go to show opens the show's page, as on the
  other apps.
- A playlist's entries move: the Options key's Move lifts one, Up and Down
  carry it, OK puts it there and Back puts it back.
- Settings has Always start as, for a household of several profiles: the
  app starts without asking who's watching.
- The player's menu has a sleep timer: 15 to 90 minutes or the end of
  what plays, then the video pauses; in its last 30 s, Keep watching adds
  the same time again.
- Settings says where to manage your account on the web: name, picture,
  password, PIN, two-step sign-in, devices and apps.
- Find subtitles… looks in another language too: Language, above the
  results, picks it.
- Settings has Diagnostics, what this Roku tells the server it plays, and
  the open-source licences, as the other TV apps do.
- A collection has a page of its own, as on the other TVs: its backdrop,
  TMDB or Smart, what it holds and its summary, Play and Shuffle, then its
  posters. Play plays a collection of movies in its order, Up Next
  bringing on each next; a collection of shows plays a show's next
  episode.
- A person's page has their round photo and how many of their movies and
  shows are in the libraries, then a row for each thing they did (Acting,
  Directing, Creating, Writing, Producing), each title with its year and
  the part.
- An artist's page has Play and Shuffle, which play every track of theirs
  with the music player, and Now playing while music plays; their albums
  are newest first, each with its year.
- Playlists has New playlist: Movies & TV or Music, then a name typed on
  the Roku's keyboard; the new playlist opens.
- Now Playing lists Up next, the queue with the track playing in bold, as
  the other apps do; OK on one plays it.
- Now Playing has Shuffle, and Stop shuffling puts the album's or
  playlist's order back. An album or a music playlist played from a track
  plays whole, so Previous goes back past where it started.
- Music has a sleep timer, on Now Playing: each OK steps through 15 to 90
  minutes and the end of the track, the button saying what is left; in
  its last 30 s, Keep listening adds the same time again; then the music
  pauses until Play.
- An album of several discs lists its tracks under Disc 1, Disc 2 and so
  on, as the other apps do.
- A library sorted by title has an A to Z beside its grid: Up and Down pick
  a letter (those no title starts with are dimmed) and OK goes to its first
  title, however far down.
- Save as… in a library's Filter panel saves the filters and the order as
  a smart playlist, named on the keyboard, which keeps up with the library.
- See all ends Home's Recently Added rows, and a library's Recently Added,
  Recently Released and Top Rated rows: the library's titles in the row's
  order.
- Search shows its results in rows by kind, as the other apps do: People,
  Live TV, Movies, Shows, Seasons, Episodes, Artists, Albums and Tracks,
  then Discover.
- Search lists your recent searches before anything is typed: OK searches
  one again, Clear forgets them.

### Changed

- Entering a server's address says that port 7539 is used by default.

### Fixed

- Too many wrong PINs keep the PIN pad, saying how long to wait, and a
  profile that got a PIN after "Who's watching?" was loaded asks it
  without calling it wrong.
- "Who's watching?" as the app starts asks the PIN of the profile it was
  left on when that profile has one, as on the other TVs, and shows "PIN"
  under it.
- A paused video or track goes on telling the server where it is, every
  30 s, as the other apps do, so a long pause no longer drops the server's
  session: it stays on the dashboard's Now playing and plays on at once.
- A library's Continue Watching row has wide pictures, as Home's, and the
  Options key on it offers Remove from Continue Watching.

## [0.1.1] - 2026-11-01

### Added

- Requests: where the server has them on, people ask for movies and shows
  found on TMDB, and administrators approve them. Discover, in the menu,
  has a hero for the first trending title and rows (Trending this week, Popular
  movies, Popular shows, Coming to cinemas, Popular anime, Your requests)
  of posters marked "In library", "Requested" or "Declined", each loading
  as it comes into view, and its own search.
- A TMDB title's page: its one main action (Request, Request more seasons,
  Open, Tell me too) or why there is none, its request's stage, and its
  seasons, each saying how it stands; Which seasons? picks those to ask
  for.
- Your requests: tabs by status and a card per request with its stage
  (downloading with a bar and the time left), the reason or note; OK opens
  the title, the Options key offers Watch, Withdraw, Remove, Stop following
  or Request again.
- Administrators' Requests open on Needs attention and filter by movies or
  shows, person and title; the Options key offers Approve, Try again,
  Decline, Decline with a reason… (typed on the Roku's keyboard), Mark as
  added by hand and Delete. The menu's number counts what waits, red while
  some failed.
- A requested title that arrives is told of ("… is ready to watch." with
  Open), never over playing video.
- Search shows titles "On TMDB" after the libraries' own, for those who
  may ask. A library title that was asked for shows its request's stage
  under the poster, and a show with seasons left to ask for ends its
  seasons with Request more seasons.
- Signing in asks for requests and approvals where the server offers them.
  Settings carries TMDB's notice.
- Signing in with a code says when the server requires two-step sign-in:
  the phone that approves the code sets it up for whoever hasn't.

### Changed

- Pley for Roku is free software under the GNU Affero General Public
  License, version 3 (`AGPL-3.0-only`, `LICENSE`).

### Fixed

- Home's menu shows or drops Live TV as soon as it is set up or its last
  source removed, as it does for libraries.

## [0.1.0] - 2026-10-30

### Added

- Live TV, where the server has channels, by category:
  Search pinned at the top (every channel, and the groups whose names
  match; Replay opens it from anywhere), Favourites,
  Recently watched, All channels, the regions in alphabetical order and
  then the other groups down the left, and the category's channels as a
  guide (Roku's TimeGrid, the programme in focus described above it) or
  as cards, 50 at a time, so lineups of tens of thousands of channels
  open at once. The live player changes channel with up and down within
  the category, lists it at the left, shows what's on with a Live chip
  when asked (OK, Right or the Options key), plays live only (no pause,
  rewind or skip), and when every connection is in use says what holds
  each, with Watch here instead where one may be taken over. Search
  finds Live TV channels too, in a row of their own. The Options key adds a channel to the favourites or takes it
  out; back from the player, the guide is at the channel watched.

### Changed

- The sign-in page names this app by its address on
  `pley-media-server.github.io`. It needs a server from the same release,
  which keeps it signed in.
- "Can't reach" offers Try again, as the other apps do, and the skip
  buttons read "Skip intro" and "Skip credits". Sign out asks "You'll be
  signed out of <server>."

### Fixed

- Automatic quality no longer leaves the original for a wait the server
  caused (a slow disk, a remux catching up): a wait of 2 s or more counts
  only on a network its segments showed below 1.5 times the file's
  bitrate in the last 2 minutes, or, where none came (a direct play), the
  second such wait within 5 minutes.

## [0.0.1] - 2026-10-29

### Added

- First release with a version of its own (builds before it carried 0.2.0,
  the version every app shared).

[Unreleased]: https://github.com/pley-media-server/pley/compare/release-2026-12-29...HEAD
[0.1.27]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-29
[0.1.26]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-23
[0.1.25]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-22
[0.1.24]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-19
[0.1.23]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-17
[0.1.22]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-16
[0.1.21]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-12
[0.1.20]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-10
[0.1.19]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-09
[0.1.18]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-06
[0.1.17]: https://github.com/pley-media-server/pley/releases/tag/release-2026-12-04
[0.1.16]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-28
[0.1.15]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-27
[0.1.14]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-25
[0.1.13]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-24
[0.1.12]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-22
[0.1.11]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-20
[0.1.10]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-18
[0.1.9]: https://github.com/pley-media-server/pley/releases/tag/release-2026-11-14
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
