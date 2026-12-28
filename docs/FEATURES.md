# Features

Everything Pley does. The [README](../README.md) has the short version.

## Libraries

- Movies, TV shows, music and audiobooks, scanned incrementally as files
  change: a change has only the folder of the title it's in scanned
  again, and the periodic scan goes through the whole library. A drive
  that goes offline isn't treated as deleted, while a library folder
  whose videos were deleted, all of them, loses their titles (on Windows,
  outside Docker, a library folder left empty keeps its titles).
- The same holds for a drive mounted in a library folder, beside other
  media, once a scan has found media on it. Settings → Troubleshooting
  shows the drives that are away, and removes the titles of one that
  won't come back. A pool of disks (mergerfs, say) that goes on without
  one of them isn't covered: what disappears from it is taken for deleted.
- Files renamed or moved within a library, folders and all, keep what
  people did with their titles: progress, watched, ratings, history, My
  List, playlists, collections and added subtitles. A movie or episode
  replaced by a copy named differently, or deleted and added again within
  180 days, gets its progress, watched state, ratings and history back
  once it's matched to the same title; until then they're kept out of
  sight.
- Libraries can share a folder, or have one inside another's, such as Kids
  inside Movies. A film in both is a title in each, with its own progress,
  watched state, ratings, labels and added subtitles.
- The usual naming schemes: `Movie (2019)`, release names, `{tmdb-123}`,
  editions, `S01E02`, `1x02`, date-based and anime episodes, extras, and
  looser episode names like `04 - Title` in a `Season 1` folder
  ([example layout](../deploy/docker/media/README.md)).
- A show spread over a library's folders, a season on each drive, is one
  show. Different shows whose folders have the same name are told apart by
  the ids in their folders' names (`{tvdb-123}`) or `tvshow.nfo` files.
- Copies of a movie matched to the same TMDB title become one movie with
  several versions, even when their file names differ. Fix Match splits
  them again.
- `.strm` files, as in Kodi, Jellyfin and Emby. Off by default
  ([.strm files](CONFIGURATION.md#strm-files)).
- Filter movies and shows by resolution and HDR type, on every app.
- Each profile can reorder its libraries.
- Import from Plex: libraries, Home users, labels, dates added and watch
  history ([MOVING_FROM_PLEX.md](MOVING_FROM_PLEX.md)).

### Audiobooks

In the web and desktop apps, on Android, LG TV, Xbox and Kodi, and on
iPhone, iPad and Mac.

- Books are found the way Audiobookshelf finds them: a folder of audio
  files, an `.m4b`, or several `.m4b` files of one book, in
  `Author/Series/Book` layouts.
- Titles, authors, narrators and series come from tags first, then folder
  names, then Open Library and Audnexus.
- Administrators can edit a book's details, authors, narrators and series,
  fix its match (an Open Library work, or an Audible recording by its
  ASIN) and choose its cover, as for movies and shows.
- `.m4b` chapters, resume across parts, and Continue Listening on Home.
- Skip back 15 s and forward 30 s, and 0.75× to 3× speed (0.8× to 2× on
  Android, LG TV and Xbox). Kodi has its own skip steps and no speed setting.
- A library sorts by author, each author's books by series (on the server;
  Pley for iPhone, iPad and Mac offers it).

## Metadata

- Movies from TMDB (free API key); TV from TMDB, or from TheTVDB or TVmaze
  without a key; music from MusicBrainz, with artists' pictures from
  fanart.tv (free API key); audiobooks from Open Library and Audnexus
  ([Metadata sources](CONFIGURATION.md#metadata-sources)).
- NFO files from Kodi, Jellyfin, Radarr, Sonarr and others decide the
  match and override online sources
  ([NFO files](CONFIGURATION.md#nfo-files)).
- Local artwork and your own edits always win.

## Playback

- Direct play, remux or transcode, chosen per device, with the reason
  shown ([QUALITY.md](QUALITY.md)).
- Automatic quality adjusts to your connection while you watch, stepping
  down when playback stalls and back up when it recovers.
- Hardware transcoding (NVENC, Quick Sync, AMF, VAAPI, VideoToolbox,
  Rockchip MPP) and GPU tone mapping for HDR10, HLG and Dolby Vision.
- Image subtitles (PGS, VobSub, DVB) drawn by the apps instead of burned
  in, and subtitle timing adjustment on every player.
- Find subtitles on OpenSubtitles from the player, with an API key of the
  server's own, or upload a file in the web app.
- Audio and subtitle defaults per profile, carried over to the next
  episode.
- Resume, Up Next, Skip Intro, Skip Credits and seek-bar previews. Intros
  and credits are found from a file's chapters and the sound a season's
  episodes share, credits also from their text on black, and both from
  TheIntroDB once it's turned on in Settings → Metadata.
- Picture in picture in the web app and on Android phones and tablets.
- Android Auto plays music, audiobooks and Live TV's channels as radio
  ([ANDROID.md](ANDROID.md#android-auto)).
- Android TV, Fire TV, Samsung, LG and Xbox play videos from a USB drive,
  with no server ([TV_PLATFORMS.md](TV_PLATFORMS.md#videos-on-a-usb-drive)).

## Remote and casting

- Control what plays on your other devices from the web or desktop app:
  play, pause, seek, skip, change tracks and quality, or stop
  ([API.md](API.md#remote-control)).
- Play on… sends a title, music, a playlist or a Live TV channel to another
  device ([API.md](API.md#casting)).
- Cast to Chromecast, Google TV, Apple TV and AirPlay 2 TVs, in 4K and HDR
  where supported. Off by default; turn it on in Settings → Network.
- [Pley for Home Assistant](https://github.com/pley-media-server/pley-homeassistant)
  signs in with a code, shows what's playing, controls it, and sends
  titles to your TVs.

## Live TV

- IPTV from M3U playlists and Xtream Codes, and HDHomeRun tuners on the
  home network, with XMLTV guides, on every app. An HDHomeRun's channels
  come from the device itself, as many at once as it has tuners, and its
  guide from SiliconDust unless another is given.
- A channel its source's guide lacks can take a guide of its own by its
  address, such as epg.pw's, or a country's from IPTV-EPG.org with the
  channel named after `#`.
- One connection per channel however many people watch, within the
  provider's limit. A channel several sources carry can play on another's
  connection when its own source's are all in use.
- Channels play straight from the provider when the device decodes them
  (HEVC, 10-bit, MPEG-2 and others), through the transcoder when it
  can't; the transcode starts only for a player that needs it. Playback
  details on the Live TV player say which, the codecs and the bitrate.
- Groups in the provider's order, or A to Z for a provider that lists them
  in none.
- Recording, as a DVR does: a program from the guide or what's on now,
  or every new episode of a series, each episode once. Recordings live
  under Live TV, in a folder of Pley's own, and play from its Recordings
  tab, resuming where you stopped; they never show in your libraries.
  Recordings keep their connection, conflicts are shown before they
  happen, and one under way when the server restarts records the rest. A
  beta, off until an administrator turns it on. Administrators choose who
  may record, who sees others' recordings, the recordings folder (checked
  for writing), extra time before and after, the most space recordings
  take, the free space they leave, the days they're kept, and whether
  watched and old ones are deleted to make room. Each person keeps the
  recordings they want and deletes theirs, and a series can keep only its
  latest. Every app plays recordings; recording, keeping and deleting
  them are the web and desktop apps' for now.

## Watching

- Progress, history, ratings, Continue Watching and Next Up, per user.
- Recently Added, Recently Released, Top Rated and More Like This.
- Search across titles, people and channels that handles typos and words
  in any order, ignores accents ("coeur" finds "Cœur"), and finds movies
  and shows by their tagline and summary.
- Collections from TMDB, hand-picked or smart, grouped into categories,
  with administrators choosing which appear on Home.
- Playlists, ordered or smart.

## Look and language

- Nine themes, dark and light, and six accents over any of them, on every
  app. Each profile picks its own on each device ([THEMES.md](THEMES.md)).
- Every app and the server in English, French, Spanish, German, Polish,
  Turkish, Simplified and Traditional Chinese, Japanese and Korean: the
  account's language, or the device's.
- A date format and a time format apart from the language, on every app but
  Kodi, which has its own.

## Requests

- Discover what's trending, popular and upcoming on TMDB.
- Request movies or missing seasons; administrators approve or decline,
  or let some accounts auto-approve, with weekly limits.
- Approved requests go to Radarr and Sonarr, with download progress and a
  notification once it's ready.

## Accounts

- Administrators, users and managed profiles for kids, each with their
  own libraries.
- Age limits by rating (29 countries), by age, or by birthday.
- Profile PINs, invite links, and remote sign-out of devices.
- Two-step sign-in, optional or required for everyone.
- Apps sign in through Pley and only get what you allow; TVs sign in with
  a code ([API.md](API.md#apps-oauth-21)).
- Separate tokens for tools that use the compatibility APIs
  ([COMPATIBILITY.md](COMPATIBILITY.md#tokens-for-other-apps)).

## Administration

- Edit metadata, lock fields, fix matches and choose artwork.
- A live dashboard (the processors, memory and network over the last five
  minutes, and who Pley is sending to how fast), a Test button for every
  service, and daily database backups ([STORAGE.md](STORAGE.md)).
- A troubleshooting page: what is wrong with the server and where to set it
  right, why the last plays were converted or failed, the log, and a report
  to share with someone who can help.
- Turn video transcoding off, or limit how many streams transcode at once.
- Manage libraries, users and invites, and see the dashboard, from an
  Android phone, an iPhone or an iPad ([ANDROID.md](ANDROID.md),
  [APPLE.md](APPLE.md#managing-the-server)).

## Compatibility APIs

- A Plex-compatible API for tools like Kometa, Tautulli and
  `python-plexapi`.
- A Jellyfin-compatible API for Jellyfin clients, with playback, subtitles,
  skip intro and watch state ([COMPATIBILITY.md](COMPATIBILITY.md)).
- Sonarr, Radarr and tools like HolyArrs can have Pley scan what they just
  imported.

## Offline

- Everything works on your home network without internet access.
- The Android and desktop apps download files to play while away.

## Performance

Single binaries, SQLite in WAL mode, listings filtered and paged in SQL,
compressed responses, images resized once and cached, and transcodes
throttled to about twice real time.
