# Privacy

Pley is a media server that you run on your own computer, and the apps
that play from it. This policy covers the Pley server and every Pley app:
the web and desktop apps, Pley for Android (phones, tablets, Android TV,
Google TV and Fire TV, published on Google Play and the Amazon Appstore by
Form and Element), the Apple, Samsung, LG, Xbox and Roku apps, and the Kodi
add-on.

Updated 22 December 2026.

## In short

- Pley's developers collect nothing. They run no service that Pley needs,
  and Pley has no analytics, advertising, tracking or crash reporting.
- A Pley app sends what it needs to the Pley server you sign in to.
- A Pley server keeps its accounts, its libraries and what people watch
  on the computer it runs on, in the hands of whoever runs it: its
  administrator.
- A server reaches services on the internet only for what its
  administrator sets up, such as the metadata that describes its
  libraries.

## Who holds your data

Each Pley server is run by its administrator, often someone in your
household. Pley's developers have no access to it. If you use a server that someone else runs, that person holds your
account's data: ask them what the server keeps, or to delete your account.

## What an app sends to its server

To sign in, show the libraries and play them, an app sends the server you
choose:

- **Your sign-in**, on the server's own page in the browser, or as a code
  that you approve on that page. The app keeps only the tokens the server
  gives it, encrypted, on the device.
- **The device**: its name, its kind, the app and its version, its
  language, and what it can play (formats, screen, HDR, surround sound).
- **What you do in the app**: what you play and how far you get, what
  you add to My List and playlists, what you search for and request, and
  the settings you change.
- **The device's network address**, as any connection does.

Pley's phone, tablet and TV apps send sign-ins and tokens over plain HTTP
only to addresses on a home network: a server on the internet needs
HTTPS.

On the device, an app keeps your settings, a copy of the pages and
pictures it has shown so it opens quickly and, on phones and tablets, the
downloads you make. Uninstalling the app removes them.

## What the server keeps

A Pley server keeps, in its data folder on the computer it runs on
([docs/STORAGE.md](docs/STORAGE.md)):

- **Accounts and profiles**: names, pictures, passwords and PINs (stored
  only as Argon2id hashes), languages, age limits and settings. Accounts
  have no email address.
- **What each profile watches and listens to**: progress, history, My
  List, playlists and requests.
- **The devices and apps signed in**: their names, network addresses and
  when they were last seen, and what plays now, for the dashboard.
- **Logs** of what the server does, its requests and errors, and, until it
  restarts, the last 30 plays asked for. Administrators read them in
  Settings → Troubleshooting, and can make a report from there to give
  someone who helps them: Pley sends it nowhere itself.
- **Its libraries**: the files' names and details, their metadata,
  pictures and previews.

Each day it also writes a backup of its database in that folder.

## What the server sends elsewhere

A server reaches beyond the computer it runs on only for what its
administrator sets up. The services below see the server's network
address and what it asks, under their own privacy policies.

- **Metadata**: to recognize and describe what is in its libraries, the
  server sends titles, years and IDs, read from the files' names and
  folders, to the providers it uses: TMDB, TheTVDB, TVmaze, MusicBrainz
  and the Cover Art Archive, fanart.tv, Open Library, Audnexus (Audible's
  catalog) and OpenSubtitles. Some of them need the administrator's own
  key or account. None of it says who in the household watches what.
- **Discover**: what someone searches for in Discover goes to TMDB,
  without their name, and its pictures come to the apps through the
  server.
- **Requests**: an approved request goes to the Radarr or Sonarr its
  administrator connects.
- **Live TV**: the server reads channels, their streams and guides from
  the IPTV providers and guide addresses its administrator adds.
- **Moving from Plex**: the server signs in to plex.tv, reads the Plex
  server it is pointed at, and takes each Plex user's picture from Plex or
  Gravatar.
- **Other apps and tools** its administrator lets in, through the
  Jellyfin-compatible and compatibility APIs (Tautulli, Kometa and the
  like), read what those APIs give them; Tautulli, the server's watch
  history.
- **The home network**: the server and its apps find each other, and cast
  devices, with announcements that stay on that network.

When an administrator chooses a picture or a match in the web app, the
candidates' pictures load in the browser straight from TMDB, Open Library
or Audible.

## The device's own features

On some devices Pley hands things to the device's own features, which
keep them under the platform's privacy policy:

- **Android TV and Google TV**: the Watch Next row on the home screen
  shows the profile's Continue Watching, with titles, pictures and
  progress.
- **Android Auto and the Google app** browse the music and see what
  plays. The system's media controls, and the watches and headphones
  that use them, show what plays.
- **Fire TV**: Alexa plays, pauses and seeks.
- **Phones** sign in in the browser, in a private tab where the browser
  offers one and the app's settings allow it.

## Android permissions

- **Network, local network and nearby devices**: to find servers on the
  home network and reach them. Never for location.
- **Notifications**: the progress of downloads, and the music's controls.
- **Videos (storage on older Android versions)**, on TVs: to play videos
  from a USB drive, asked for when its page opens. They are read on the
  TV only.
- **Alexa's media controls**, on Fire TV.

## Children

Pley isn't directed at children. A household's administrator may make
profiles for children, with age limits and PINs; what those profiles do
stays on the server like anyone else's, and never reaches Pley's
developers.

## Deleting your data

- Signing out of an app ends its sign-in on the server; uninstalling it
  removes what it kept on the device. Account → Devices and Apps sign
  out your other devices and apps.
- An administrator deletes an account in Settings → Users, on the web or
  on a phone. That removes its profiles, what they watched, their lists
  and their sign-ins from the server; the server's logs and backups keep
  what they recorded until they are replaced.
- Whoever runs a server removes everything it holds by deleting its data
  folder.

## Changes and contact

This file is Pley's privacy policy, and its history on GitHub shows every
change. Ask about it in an
[issue](https://github.com/pley-media-server/pley/issues), or write to the
address on the app's store listing. Report a security problem privately,
as [SECURITY.md](SECURITY.md) says.
