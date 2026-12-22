# Running Pley

Pick the guide for where Pley will run:

| Where | How | Guide |
|---|---|---|
| A Linux server or NAS, with Docker | `./setup.sh`, then a reverse proxy | [docker/README.md](docker/README.md) |
| Unraid | A template from Docker → Add Container | [unraid/README.md](unraid/README.md) |
| Synology | A package, from Package Center's Manual Install | [synology/README.md](synology/README.md) |
| Windows | The installer: a service, or in the notification area | [windows/README.md](windows/README.md) |
| macOS | PleyServer, an app in the menu bar, or Homebrew | [macos/README.md](macos/README.md) |
| Linux without Docker | The release archive and a systemd unit | [linux/README.md](linux/README.md) |

Whichever you pick, Pley prints a link with a one-time setup code when it
first starts. Open it and create the administrator account; setup then asks
about your server, and whether to bring over a Plex server or add your
libraries ([First start](../docs/CONFIGURATION.md#first-start)). Until the
account exists, anyone with the code can claim the server.

## What Pley needs

- **One port, TCP 7539**, for the web app, the apps and the
  [Plex- and Jellyfin-compatible APIs](../docs/COMPATIBILITY.md).
- **A data folder** for the database, artwork and caches. Change it with
  `--data-dir` or `PLEY_DATA_DIR`; back it up
  ([docs/STORAGE.md](../docs/STORAGE.md)).

  | OS | Default |
  |---|---|
  | Linux | `~/.local/share/pley` (`/var/lib/pley` with the systemd unit) |
  | macOS | `~/Library/Application Support/pley` |
  | Windows | `%LOCALAPPDATA%\pley` (`%ProgramData%\pley` for the service) |
  | Docker | `/config` in the container |

- **FFmpeg and ffprobe**, version 9 recommended. The Docker image, the
  Windows installer and archive and the Mac app for Apple silicon bring
  FFmpeg 9, and the Synology package uses
  SynoCommunity's; elsewhere Pley takes them from `PATH`, or `--ffmpeg` and
  `--ffprobe`. The FFmpeg build decides what Pley can do with a GPU.

Release archives (Linux x86_64 and arm64, Windows x86_64, macOS on Apple
silicon) hold `pley` and `pley-transcoder`, which must stay in the same
folder. Windows on Arm runs the x86_64 ones; an Intel Mac runs Pley in
Docker or built from source ([DEVELOPMENT.md](../docs/DEVELOPMENT.md)).
`pley --help` and [`pley.example.toml`](../pley.example.toml) list every
option. The `linux-x86_64-static` archive is built against musl: it runs on
a Linux whose glibc is too old for the other one, such as DSM.

## Docker

The image is `ghcr.io/pley-media-server/pley` (amd64 and arm64; `:latest`, or a
version such as `:0.0.1`). It holds Pley, its transcoder, FFmpeg 9 and the
GPU drivers for Intel, AMD, NVIDIA and Rockchip (MPP/RGA).
[docker/README.md](docker/README.md) sets it up with Docker Compose, locked
down, behind a reverse proxy. Without Compose:

```sh
docker run -d --name pley --restart unless-stopped --stop-timeout 30 \
  -p 7539:7539 --shm-size 2g \
  -v /srv/pley:/config -v /srv/media:/media:ro \
  ghcr.io/pley-media-server/pley:latest
docker logs pley    # the setup link
```

- **Intel or AMD GPU:** add `--device /dev/dri`. **NVIDIA:** add
  `--gpus all` (needs the NVIDIA Container Toolkit). **Rockchip:** add
  `--device` for `/dev/dri`, `/dev/mpp_service`, `/dev/rga` and
  `/dev/dma_heap`, and `--security-opt systempaths=unconfined`, which
  shows MPP the device tree it names the chip by, with
  `--security-opt apparmor=unconfined` on a host with AppArmor, which
  denies reading it; never with `PUID=0`, as root could then change the
  host's kernel settings (the log warns of it). HDR tone mapping on
  Rockchip's Mali GPU is opt-in, with a Mali driver from the host (libmali,
  [where to get it](docker/README.md#hardware-transcoding); `source` can be
  any copy of `libmali.so.1`): `--device /dev/mali0`,
  `--mount type=bind,source=/usr/lib/aarch64-linux-gnu/libmali.so.1,target=/usr/lib/pley/mali/libmali.so.1,readonly`
  (which, unlike `-v`, stops rather than make a folder where the file
  isn't) and `-e OCL_ICD_VENDORS=/usr/lib/pley/mali/libmali.so.1`; read
  [why it is opt-in](docker/README.md#security) first.
- **Intel's Quick Sync** works in the image on 11th-generation Core
  (Tiger Lake) and later, Arc and the N100 family: Debian 13 has only
  Intel's current runtime (`libmfx-gen1.2`). Older Intel graphics transcode
  with VAAPI instead, the same video engine through another driver
  interface.
- **Rockchip** (RK3588, RK3568 and the like) needs Rockchip's kernel, which
  has `/dev/mpp_service` (board makers' images, Armbian's vendor ones).
  Without it, as on a Raspberry Pi, Pley transcodes on the CPU.
- Pley runs as user and group 1000 (`-e PUID=… -e PGID=…` change them) and
  gives that user the config folder on its first start. Libraries are
  folders under `/media`.
- `docker exec -it pley pley reset-password <user>` sets a lost password.

## Synology

`pley-server-<version>-synology-x86_64.spk` installs Pley on a Synology NAS
with an Intel processor (DSM 7.0 or newer) from Package Center's
**Manual Install**, running as a user of its own, with FFmpeg from
SynoCommunity's package and Quick Sync on models that have it:
[synology/README.md](synology/README.md).

## Windows

`pley-server-<version>-windows-<arch>-setup.exe` installs Pley with FFmpeg
and a firewall rule, as a locked-down service or in the notification area:
[windows/README.md](windows/README.md). Or extract the archive and run
`pley.exe`. Both carry pley-ffmpeg's Windows build, FFmpeg 9 with NVENC,
Quick Sync, AMF and Vulkan tone mapping and the Docker image's patches for
Intel GPUs; the archive's is in `ffmpeg\`, which Pley runs unless
`--ffmpeg` and `--ffprobe` name another.

## macOS

`pley-server-<version>-macos-arm64.dmg` holds PleyServer, an app in the menu
bar for Macs with Apple silicon, with FFmpeg and hardware transcoding on the
Mac's GPU. Homebrew installs Pley too, without the menu bar icon, and the
`.tar.gz` holds the same programs, to run with launchd:
[macos/README.md](macos/README.md).

## Linux

`pley-server-<version>-linux-<arch>.tar.gz` holds Pley and a systemd unit
that runs it as a locked-down service, as a user of its own, with the FFmpeg
you install: [linux/README.md](linux/README.md) has the steps, and what
Intel, AMD, NVIDIA and Rockchip GPUs need.

## Checking hardware transcoding

Pley logs the encoders it found when it starts (look for `detected`), and
checks again when the GPUs change. **Settings → Transcoder** picks the
encoder (Automatic takes the GPU's), and **Settings → Dashboard** shows each
stream as GPU, hybrid or CPU.

## The tray icon

On a desktop (Windows, macOS, or Linux with a StatusNotifier host such as
KDE, or GNOME with the AppIndicator extension), Pley shows an icon while it
runs. Click it to open the web app; its menu scans the libraries, shows the
logs, turns **Start Pley at login** on or off, and quits. Services,
containers and SSH sessions never show it; `--no-tray` turns it off.

## Firewall and remote access

- **TCP 7539** is the only port that must be reachable. The Plex- and
  Jellyfin-compatible APIs answer there too, unless you give one a port of
  its own (Plex's is 32400, Jellyfin's 8096; `--plex-bind 0.0.0.0:32400`,
  `--jellyfin-bind 0.0.0.0:8096`, or **Settings → Network**, which also
  turns them off). A port of its own needs letting in too: [Ports and firewalls](../docs/COMPATIBILITY.md#ports-and-firewalls)
  says how for Docker, Unraid, Synology and the rest.
- **UDP 7539** lets the apps find servers on the local network, and
  **UDP 5353** (mDNS) lets Apple's find them by Bonjour, once it's turned
  on in **Settings → Network**, which also chooses the networks it
  announces Pley on. Allow them, or type the server's address in the app.
  A container is found only on the host's network (`--network host`, or
  Unraid's `br0`).
- **Google Cast devices** (Chromecasts, Google TVs), once casting to them
  is turned on in **Settings → Network**, are found by mDNS too, and the
  server connects to them on **TCP 8009**, and once to each on
  **TCP 8008** to learn its model; they fetch the stream from the web
  port, so Pley lists them, and looks for them, only while that port
  listens on the local network, not on this computer alone behind a
  reverse proxy. A container
  sees them only on the host's network, as above, and not while discovery
  is off.
- **AirPlay devices** (Apple TVs, TVs with AirPlay 2) are found the same
  way. The server connects to them on the port they announce (**TCP
  7000** on an Apple TV) and on the port each names for its events, and the
  device asks the server's clock over **UDP**, on a port the server
  picks for each cast: a firewall on the server must let the local
  network reach it.
- **From outside your network**, put Pley behind a reverse proxy with TLS
  (Caddy, nginx, Traefik). Docker publishes ports around host firewalls:
  with a proxy on the same computer, publish Pley on `127.0.0.1` only.

## Apps and reverse proxies

Apps sign in on Pley's own page (OAuth 2.1), and Pley names itself after the
address each request came to: if the name it gives differs from the address
an app used, the app refuses the server. So a reverse proxy must:

- pass the original `Host` header, and set `X-Forwarded-Proto` (replacing
  what the client sent);
- pass on only Pley's own names: Pley would name itself after any other
  `Host` too, and prove itself to apps under a name it no longer has.
  Caddy, Traefik and Nginx Proxy Manager answer only the names they are
  given; nginx sends other names to its first server unless another one is
  the `default_server`;
- add the client's address to `X-Forwarded-For`. Pley trusts it only from a
  proxy on the same computer, the local network or a Docker network;
- not buffer responses (live updates are server-sent events, and video
  streams as it is read);
- wait more than 3 minutes for an answer: a cast to a Google Cast or
  AirPlay device answers once the device plays, which can take that long,
  and nginx's default of 60 seconds answers `504` first;
- accept uploads of up to 25 MB (artwork);
- keep the capitals in header names (`Content-Length`, `Content-Range`) in
  its HTTP/1.1 answers: older Samsung TVs can't seek in a file sent without
  them, so a skip or a resume there becomes a stream, its sound often
  converted. Caddy, nginx, Traefik and Apache do. HAProxy writes names in
  lowercase unless it is told each one's capitals (`h1-case-adjust`, with
  `option h1-case-adjust-bogus-client`), and so does Envoy unless its
  `header_key_format` says otherwise.

**Caddy** does all of it by default:

```caddyfile
pley.example.com {
	reverse_proxy 127.0.0.1:7539
}
```

**nginx:**

```nginx
# Other names never reach Pley.
server {
    listen 443 ssl default_server;
    ssl_reject_handshake on;
}

server {
    listen 443 ssl;
    http2 on;
    server_name pley.example.com;
    # ssl_certificate, ssl_certificate_key ...

    client_max_body_size 25m;

    location / {
        proxy_pass http://127.0.0.1:7539;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_buffering off;
        proxy_read_timeout 240s;
    }
}
```

`$http_host` keeps the port the client used; `$host` drops it. A proxy that
drops the port (Nginx Proxy Manager does by default) works when the public
address uses its scheme's default port (`https://media.example.com`). On
another port (`https://media.example.com:9999`), add the address in
**Settings → Network → Reached through a reverse proxy**, and Pley puts the
port back.

Pley's own apps can always sign in. Apps by other publishers are off until an
administrator turns them on in **Settings → Server → Apps**.

Docker-specific setups (a proxy in Docker, Traefik labels, a proxy on another
computer) are in [docker/README.md](docker/README.md#behind-a-reverse-proxy).
