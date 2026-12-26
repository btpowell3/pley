# The store screenshots' library

A made-up library for the [store screenshots](../../deploy/stores/README.md),
so no real title's artwork appears: twelve films and four shows with their
own posters, backdrops, stills, plots, genres and ratings. Each title is a
video of its picture (1080p, silent 5.1), quick to make.

```sh
bun scripts/store-library/art.mjs <dir>           # the pictures, through a headless Chrome
bun scripts/store-library/media.mjs <dir>         # Movies/ and Shows/, and the videos to make
tr '\n' '\0' < <dir>/jobs.txt | xargs -0 -P 6 -I{} bash scripts/store-library/encode.sh "{}"
```

Then start a server of its own, with a new data folder and no internet, so
the metadata providers can't match the made-up titles to real ones: set
`HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` to a closed port, and
`NO_PROXY=127.0.0.1,localhost`. Set it up with the code from its log:

```sh
pley serve --data-dir <dir>/data --bind 127.0.0.1:17560 --no-discovery --no-tray
bun scripts/store-library/setup.mjs http://127.0.0.1:17560 <setup code> <dir>
```

`setup.mjs` makes the account (Alex; the password is in `<dir>/admin.json`),
the libraries and their metadata, something to resume, things watched, and
My List.

- Emulators reach the server at `10.0.2.2:17560`.
- Take phone screenshots at 1080 × 1920 (`adb shell wm size 1080x1920`):
  Google Play takes nothing longer than 2:1.
- The Xbox app's are the LG simulator's, with `--xbox` (in `apps/webos`):
  `cargo run -p pley-lg -- --xbox --size 1920x1080 --server <server> --route
  library:1 --keys "wait:4000" --screenshot library.png`. It draws no video:
  the player's (`--route player:<episode>`, `--screenshot-after 2500` while
  the controls show) goes over the episode's picture at that moment, as the
  console lays the app over its video: `ffmpeg -ss 26:26 -i <episode> -i
  player.png -filter_complex "[0:v]scale=1920:1080[v];[v][1:v]overlay"
  -frames:v 1 out.png`.
- `bun scripts/store-library/devices.mjs <tv.png> <phone.png>` draws the
  README's picture (`docs/images/apps.webp`) from screenshots of the TV and
  phone apps on Home, the phone at `pley_test`'s own 1080 × 2280. It needs
  `ffmpeg` on `PATH`.
