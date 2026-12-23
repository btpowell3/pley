# Pley in Docker

Pley and its transcoder in one container, set up with Docker Compose on a
Linux computer at home, locked down, behind a reverse proxy that handles
HTTPS. Everything is in this folder. On Unraid, use
[the Unraid template](../unraid/README.md) instead.

## Quick start

You need Docker Engine with the Compose plugin (or Docker Desktop).

1. Get Pley and run the setup script:

   ```sh
   git clone https://github.com/pley-media-server/pley.git
   cd pley/deploy/docker
   ./setup.sh
   ```

   On its first run it writes `.env` (Pley runs as you, with hardware
   transcoding on the GPUs Docker can use), builds the image (several
   minutes the first time) and starts Pley.

2. Open the link it prints, which carries a one-time setup code, and create
   the administrator account.

3. Setup asks about your server, then whether to bring over a Plex server
   or add your libraries ([First start](../../docs/CONFIGURATION.md#first-start);
   later, in **Settings → Libraries**). Libraries are folders under
   `/media`, such as `/media/Movies`. Media goes in `media/` here unless
   `.env` says otherwise; [media/README.md](media/README.md) shows how to
   name it.

Pley is now on `http://127.0.0.1:7539`, on this computer only: point your
reverse proxy at it ([below](#behind-a-reverse-proxy)).

**Without the script** (or on Windows):

```sh
cp .env.example .env        # then edit it: media folder, user, port
docker compose up -d
docker compose logs pley    # the setup link
```

## Settings

All in `.env`; [.env.example](.env.example) explains each one.

| Setting | Default | What |
|---|---|---|
| `PLEY_CONFIG_DIR` | `./config` | Database, artwork and caches |
| `PLEY_MEDIA_DIR` | `./media` | Your media, read-only at `/media` |
| `PLEY_UID`, `PLEY_GID` | `1000` | The user Pley runs as: owns the config folder, reads the media |
| `PLEY_LISTEN` | `127.0.0.1:7539` | Where the web port is published |
| `COMPOSE_FILE` | `compose.yaml` | The add-ons turned on (below) |
| `PLEY_RENDER_GID` | | Intel / AMD: the GPU render node's group |
| `PLEY_RENDER_DEVICE` | `/dev/dri/renderD128` | Intel / AMD: which GPU |
| `PLEY_ROCKCHIP_GID` | | Rockchip: the group of MPP's device |
| `PLEY_ROCKCHIP_EXTRA_GID` | | `compose.rockchip.extra.yaml`: the group of RGA's device |
| `PLEY_MALI_LIBRARY` | `/usr/lib/aarch64-linux-gnu/libmali.so.1` | `compose.mali.yaml`: the Mali driver (libmali) Pley loads, any copy on the host |
| `PLEY_MALI_GID` | `PLEY_GID` | `compose.mali.yaml`: the group of `/dev/mali0`, where Pley doesn't have it already |
| `PLEY_PROXY_NETWORK` | `proxy` | `compose.proxy.yaml`: the proxy's Docker network |
| `PLEY_PLEX_LISTEN` | `127.0.0.1:32400` | `compose.plex.yaml`: where the Plex-compatible API is published |
| `PLEY_JELLYFIN_LISTEN` | `127.0.0.1:8096` | `compose.jellyfin.yaml`: where the Jellyfin-compatible API is published |
| `PLEY_IMAGE` | `pley:local` | The image; a release is `ghcr.io/pley-media-server/pley:<version>` |
| `PLEY_PULL_POLICY` | `build` | `build` from this checkout, or `missing` for a release |
| `PLEY_SHM_SIZE` | `2gb` | `/dev/shm`, for transcoding in memory |
| `PLEY_LOG` | `info` | Log detail (`debug` to look into a problem) |

**Add-ons** are compose files listed in `COMPOSE_FILE`, separated by `:`
(`;` on Windows), for example
`COMPOSE_FILE=compose.yaml:compose.vaapi.yaml:compose.jellyfin.yaml`:

| File | What |
|---|---|
| `compose.vaapi.yaml` | Intel or AMD hardware transcoding |
| `compose.nvidia.yaml` | NVIDIA hardware transcoding |
| `compose.rockchip.yaml` | Rockchip hardware transcoding (arm64) |
| `compose.rockchip.apparmor.yaml` | With `compose.rockchip.yaml`, on a host with AppArmor: Rockchip's HEVC, VP9 and AV1 |
| `compose.rockchip.extra.yaml` | With `compose.rockchip.yaml`, where RGA's device has a group of its own: Rockchip's decoding |
| `compose.mali.yaml` | With `compose.rockchip.yaml`: HDR tone mapped on Rockchip's Mali GPU, with a Mali driver from the host ([read Security first](#security)) |
| `compose.proxy.yaml` | A reverse proxy in Docker: no published port |
| `compose.plex.yaml` | The [Plex-compatible API](../../docs/COMPATIBILITY.md) on port 32400 (without it, it answers on Pley's port) |
| `compose.jellyfin.yaml` | The [Jellyfin-compatible API](../../docs/COMPATIBILITY.md) on port 8096 (without it, it answers on Pley's port) |

Your own changes go in `compose.override.yaml` next to `compose.yaml` (git
ignores it). Compose reads it by itself unless `COMPOSE_FILE` is set; then
add it to the list.

What changes while Pley runs is in its web app: the TMDB key in **Settings →
Server**; hardware acceleration, tone mapping and transcode limits in
**Settings → Transcoder**.

**More media folders:** `PLEY_MEDIA_DIR` can be a folder holding all your
disks (`/mnt`). Or mount each extra folder at a path of its own, outside
`/media`, in `compose.override.yaml`, always read-only:

```yaml
services:
  pley:
    volumes:
      - /mnt/archive/Movies:/archive/Movies:ro
```

## Hardware transcoding

`setup.sh` turns it on at its first run for the GPUs Docker can use, and on
later runs points out one Pley doesn't use yet.

| GPU | What Pley uses | By hand |
|---|---|---|
| Intel, AMD | VAAPI, Quick Sync (Intel 11th generation and newer), Vulkan tone mapping | Add `compose.vaapi.yaml`, and set `PLEY_RENDER_GID` to `stat -c %g /dev/dri/renderD128`. With several GPUs, `PLEY_RENDER_DEVICE` picks one (`ls -l /dev/dri/by-path` names them) |
| NVIDIA | NVENC, NVDEC, CUDA scaling, Vulkan tone mapping | Install the driver and the [NVIDIA Container Toolkit](https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html), then add `compose.nvidia.yaml` |
| Rockchip (RK3588, RK3568 and the like) | MPP decoding and encoding, RGA scaling | On Rockchip's kernel, add `compose.rockchip.yaml`, and set `PLEY_ROCKCHIP_GID` to `stat -c %g /dev/mpp_service`; where RGA's device has another group, add `compose.rockchip.extra.yaml` with `PLEY_ROCKCHIP_EXTRA_GID` (below). On a host with AppArmor, add `compose.rockchip.apparmor.yaml` after it |
| Rockchip's Mali GPU (RK3588 and the like) | HDR tone mapping (OpenCL), with a Mali driver from the host | Never turned on by `setup.sh`: it accepts flaws in the Mali GPU's kernel driver that Rockchip's kernels so far don't fix ([Security](#security)). With the Mali GPU's vendor driver (`/dev/mali0`) and libmali (below) on the host, add `compose.mali.yaml` beside `compose.rockchip.yaml`; set `PLEY_MALI_LIBRARY` where `libmali.so.1` isn't `/usr/lib/aarch64-linux-gnu/libmali.so.1`, and `PLEY_MALI_GID` to `stat -c %g /dev/mali0` where it is none of `PLEY_GID`, `PLEY_ROCKCHIP_GID` and `PLEY_ROCKCHIP_EXTRA_GID` |

- Intel's drivers are in the amd64 image only, and work from the 5th
  generation (Broadwell) on.
- HDR is tone mapped on the GPU when it has Vulkan (on Rockchip, OpenCL
  on the Mali GPU with `compose.mali.yaml`), else on the CPU.
- The image carries no Mali driver: Arm's user-space driver, libmali, has
  to match the kernel's, so `compose.mali.yaml` mounts one from the host
  read-only, and OpenCL in the container loads it alone
  (`OCL_ICD_VENDORS`). Where the system has none, it comes from the
  packages of
  [libmali-rockchip](https://github.com/tsukumijima/libmali-rockchip/releases),
  a community mirror of Rockchip's libmali
  ([JeffyCN/mirrors](https://github.com/JeffyCN/mirrors/tree/libmali)),
  paired with kernels as in
  [Jellyfin's guide](https://jellyfin.org/docs/general/post-install/transcoding/hardware-acceleration/rockchip/):
  `libmali-valhall-g610-g24p0-gbm` for the 6.1 kernels of Armbian and
  Ubuntu-Rockchip and for Rockchip's 5.10, `libmali-valhall-g610-g13p0-gbm`
  (in an earlier release than the latest) for other vendors' 6.1 kernels.
  A libmali built for GBM (`-gbm`) links only libraries the image has;
  one built for X11 or Wayland may need more.
- `PLEY_MALI_LIBRARY` can name any copy of `libmali.so.1` on the host, in
  a folder of its own if need be: Pley mounts it read-only, so it need not
  be the one the system itself uses.
- The Mali GPU also needs its firmware, which has to match the kernel's
  Mali driver and normally comes with the kernel. Newer Rockchip kernels
  build it into their Mali driver (the kernel log says "use 'driver
  built-in firmware'"); others load it from the host's `/lib/firmware`, as
  `mali_csffw.bin` or named after the driver's release
  (`<release>.mali_csffw.bin`). libmali-rockchip's G610 packages, whatever
  their version, all install the same `/lib/firmware/mali_csffw.bin`,
  made for g24p0's driver: on a kernel with an older driver that loads
  that file, they can replace the firmware it needs with one that doesn't
  match it.
- Other arm64 boards, and Rockchip without Rockchip's kernel, transcode on
  the CPU.
- On Rockchip, Pley's user must be able to read and write MPP's device
  (`/dev/mpp_service`) and RGA's (`/dev/rga`). Pley sends every frame MPP
  decodes through RGA: without RGA's device, the CPU decodes while the chip
  still encodes. `setup.sh` checks both. At its first run it adds
  `compose.rockchip.extra.yaml` with `PLEY_ROCKCHIP_EXTRA_GID` where RGA's
  device has a group other than MPP's, and on every run it says which
  device Pley may not open and what to set, with the udev rules for one
  only root may open ([Troubleshooting](#troubleshooting)). If
  `/dev/dma_heap` has another group than `/dev/mpp_service`, add it under
  `group_add` in `compose.override.yaml`.
- Rockchip's MPP knows which chip it runs on, and so which codecs it has,
  only from the device tree, which Docker hides. `compose.rockchip.yaml`
  shows it (`security_opt: systempaths=unconfined`; Podman:
  `unmask=/sys/firmware` instead); without it, MPP knows H.264 and none of
  HEVC, VP9 or AV1, and Settings → Transcoder says so.
- On a host with AppArmor (`docker info` lists `apparmor` among its
  security options, as on Ubuntu), Docker's AppArmor profile denies
  reading the device tree as well. `compose.rockchip.apparmor.yaml` runs
  Pley without that profile (`security_opt: apparmor=unconfined`), since
  Docker can't lift one rule of it; [Security](#security) says what that
  gives up. `setup.sh` adds it with `compose.rockchip.yaml` at its first
  run and says so; on later runs it says when it is missing.
- **Docker Desktop on Windows** can't hand Pley the GPU in a way it can use
  for HDR: install [Pley for Windows](../windows/README.md) instead.

To check: the log lists the encoders Pley found
(`docker compose logs pley | grep detected`), and **Settings → Dashboard**
shows each stream as GPU, hybrid or CPU.

## Behind a reverse proxy

Pley serves plain HTTP; the proxy adds HTTPS.
[Apps and reverse proxies](../README.md#apps-and-reverse-proxies) says what
it must pass on, with Caddy and nginx examples. Set Pley up before the proxy
makes it reachable from the internet.

- **A proxy on this computer:** point it at `http://127.0.0.1:7539`.
- **A proxy in Docker** (Caddy, Traefik, Nginx Proxy Manager): add
  `compose.proxy.yaml`. Pley joins the proxy's network, publishes no port,
  and the proxy reaches it at `http://pley:7539`. Create the network once
  (`docker network create proxy`) and attach the proxy to it, or set
  `PLEY_PROXY_NETWORK` to the proxy's own. For Traefik, label Pley in
  `compose.override.yaml`:

  ```yaml
  services:
    pley:
      labels:
        traefik.enable: "true"
        traefik.http.routers.pley.rule: Host(`pley.example.com`)
        traefik.http.routers.pley.entrypoints: websecure
        traefik.http.routers.pley.tls.certresolver: letsencrypt
        traefik.http.services.pley.loadbalancer.server.port: "7539"
  ```

- **A proxy on another computer:** publish Pley on this computer's LAN
  address (`PLEY_LISTEN=192.168.1.10:7539`) and let only the proxy reach it.
  Docker's port rules go around ufw and firewalld, so filter in the
  `DOCKER-USER` chain:
  `iptables -I DOCKER-USER -p tcp --dport 7539 ! -s <proxy address> -j DROP`.

## Recording Live TV

Turn on **Record Live TV** in **Settings → Live TV → Recording**.
Recordings go in `/config/recordings`, on the config volume, and show in
Live TV's Recordings, not in your libraries. An hour of HD takes about
8 GB, so where the config volume is on a small disk, give recordings a
volume of their own: make the folder, owned by the user Pley runs as
(`PUID`/`PGID`), uncomment the `/recordings` volume in `compose.yaml` (or
set `PLEY_RECORDINGS_DIR` to put it elsewhere), and run `./setup.sh`
again. Then set **Recordings folder** to `/recordings`: **Check** says
whether Pley can write there, and how much is free. It can't be inside
your media's folders.

A folder inside the container but on no volume is refused: recordings
there would go with the container.

## Everyday use

From this folder:

| To | Run |
|---|---|
| See the log | `docker compose logs -f pley` |
| Update | `git pull && ./setup.sh` |
| Stop, start | `docker compose stop`, `docker compose start` |
| Remove the container (data stays) | `docker compose down` |
| Set a lost password | `docker compose exec pley pley reset-password <user>` |
| Back up | `docker compose stop && tar -czf pley-config-$(date +%F).tar.gz -C config . && docker compose start` |

Pley also keeps its last 3 daily database copies in `config/backups`. A full
backup is the whole config folder: the database alone can't decrypt
two-step sign-in without `secret.key`.

**A published image** instead of building: set
`PLEY_IMAGE=ghcr.io/pley-media-server/pley:<version>` and `PLEY_PULL_POLICY=missing`,
and update with `docker compose pull && docker compose up -d`.

## Other ways to run the image

Started with `user:` as above, Pley runs as that user. NAS systems such as
Synology and TrueNAS start containers as root instead; Pley then runs as
`PUID`:`PGID` (1000 unless set), gives that user the config folder on its
first start, and joins the groups of the GPUs passed in. The image's
[`pley.sh`](pley.sh) does this, and logs what it changed.

```sh
docker run -d --name pley -p 7539:7539 --shm-size 2g \
  -e PUID=1000 -e PGID=1000 \
  -v /srv/pley:/config -v /srv/media:/media:ro \
  --device /dev/dri \
  ghcr.io/pley-media-server/pley:latest
```

For NVIDIA, use `--gpus all` instead of `--device /dev/dri`; for Rockchip,
add `--device` for `/dev/mpp_service`, `/dev/rga` and `/dev/dma_heap`, and
`--security-opt systempaths=unconfined`, with
`--security-opt apparmor=unconfined` on a host with AppArmor
([above](#hardware-transcoding); never with `PUID=0`, see
[Security](#security)). Rockchip's Mali GPU, as `compose.mali.yaml` hands
it over ([Security](#security) first): `--device /dev/mali0`,
`--mount type=bind,source=/usr/lib/aarch64-linux-gnu/libmali.so.1,target=/usr/lib/pley/mali/libmali.so.1,readonly`
(which, unlike `-v`, stops rather than make a folder where the file
isn't) and `-e OCL_ICD_VENDORS=/usr/lib/pley/mali/libmali.so.1`. For
the Plex-compatible API on Plex's port, add
`-p 32400:32400 -e PLEY_PLEX_BIND=0.0.0.0:32400`; it answers on Pley's port
without them.

## Security

The container starts locked down; nothing here needs changing for Pley to
work.

- **One port, on this computer only** (`127.0.0.1`), so the reverse proxy,
  with its HTTPS and access rules, is the only way in. Network discovery
  (the apps' broadcast and Bonjour) is off, since neither reaches a
  container on Docker's own network; with host networking, remove
  `PLEY_NO_DISCOVERY`, and turn Bonjour on in Settings → Network for
  Apple's devices. The transcoder listens inside the
  container only.
- **Not root, no privileges.** Pley runs as your user, with every Linux
  capability dropped and `no-new-privileges`; the image has no setuid
  programs.
- **Read-only everywhere but its data.** The image is read-only, `/tmp` can't
  run programs, and media is read-only. The config folder, the only writable
  one, is private (`chmod 700`): it holds the database and the key that
  encrypts two-step sign-in secrets.
- **Only the GPU, not the machine.** The Intel/AMD add-on hands over one
  render node; NVIDIA's goes through the toolkit; Rockchip's hands over
  its video engines' devices and `/dev/dri`, and shows the hidden system
  files, the device tree among them, which a user without capabilities
  can read but not change. On a host with AppArmor,
  `compose.rockchip.apparmor.yaml` also takes Docker's whole AppArmor
  profile off Pley, not only its rule for the device tree: the profile
  keeps a container from mounting and from writing the kernel's settings.
  Pley is still not root, has no capabilities and can gain none, so it
  can do neither, and its image stays read-only. The profile is also the
  layer that would still hold if Pley ran as root, and root could change
  the host's kernel settings: with Rockchip, never run Pley as root
  (`PLEY_UID=0` or `PUID=0`) outside rootless Docker. The image warns in
  its log when it starts as the host's root where Docker hasn't mounted
  the kernel's settings read-only, as it hasn't in a privileged container
  either.
- **The Mali GPU only if you choose it.** `compose.mali.yaml` hands Pley
  `/dev/mali0`, through which it talks to the Mali GPU's kernel driver,
  whose flaws attackers have used to take a device over from a process
  without privileges: CVE-2022-38181, CVE-2023-4211 and CVE-2024-4610,
  for example, are on CISA's list of Known Exploited Vulnerabilities. A
  flaw in Pley could reach that driver too, so `setup.sh` never turns it
  on. Turn it on only with a kernel whose Mali driver has all of Arm's
  security fixes, and keep it up to date; without it, HDR is tone mapped
  on the CPU. Arm's
  [bulletin of September 2026](https://support.arm.com/documentation/111552/1-0/)
  lists flaws in the Valhall kernel driver, the Mali-G610's, fixed only in
  r56p0 and later: r54p0 to r55p0 have CVE-2026-7476, for example, and
  CVE-2026-9040 goes back to r19p0. Rockchip numbers its releases 25 below
  Arm's, and as of December 2026 none of its kernels has r56p0's driver:
  the newest, g29p1, is Arm's r54p1. Unless a kernel's vendor says its
  older Mali driver carries those fixes, turning `compose.mali.yaml` on
  accepts those flaws. `sudo dmesg | grep 'Kernel DDK version'` shows the
  version of the kernel's Mali driver.
- **Bounded.** Processes are capped and Docker's log is rotated. On a machine
  that does other work, also cap memory and CPU in `compose.override.yaml`
  (`mem_limit: 8g`, `cpus: 6`; each transcode takes about 1 GB).
- **Provenance.** Each release's image has build provenance:
  `gh attestation verify oci://ghcr.io/pley-media-server/pley:<version> --repo pley-media-server/pley`.

On Pley's side ([SECURITY.md](../../SECURITY.md)): set Pley up before it can
be reached from the internet, turn on two-step sign-in for administrators,
and keep it up to date (`setup.sh` also fetches newer base images, with
Debian's security fixes).

## Troubleshooting

| What you see | What to do |
|---|---|
| `Permission denied` for `/config` | The config folder isn't `PLEY_UID`'s: `sudo chown -R <PLEY_UID>:<PLEY_GID> config`, or set `PLEY_UID`/`PLEY_GID` to its owner (`ls -ln`) |
| A library stays empty, or "cannot open /media/…" | `PLEY_UID` can't read the media. If a group can (`ls -ln`), put its id in `PLEY_GID` |
| `bind source path does not exist` | A folder in `.env` is missing. Create it: Compose doesn't, as it would belong to root. With `compose.mali.yaml`, no `libmali.so.1` is where `PLEY_MALI_LIBRARY` says: `ls /usr/lib/aarch64-linux-gnu/libmali*` finds an installed one, and [Hardware transcoding](#hardware-transcoding) says where to get one |
| `group_add items at 0 and 1 are equal` (or other numbers) | Two settings give Pley the same group, which Compose before 5.5.1 refuses (`grep GID .env` lists them): leave out `PLEY_MALI_GID` where it repeats `PLEY_ROCKCHIP_GID` or `PLEY_ROCKCHIP_EXTRA_GID`, and `PLEY_ROCKCHIP_EXTRA_GID` where it repeats `PLEY_ROCKCHIP_GID`. Where `PLEY_GID` is `PLEY_ROCKCHIP_GID`, `compose.mali.yaml` needs Compose 5.5.1 or newer |
| `port is already allocated` | Something else uses 7539: change `PLEY_LISTEN` (`127.0.0.1:7600`) and your proxy |
| Transcodes stay on the CPU | The log's `detected` line lists the encoders found. Intel/AMD: `docker compose exec pley ls -l /dev/dri` should list `renderD128`. NVIDIA: `docker compose exec pley nvidia-smi` should list the GPU. Rockchip: `docker compose exec pley ls -l /dev/mpp_service /dev/rga` should list both (missing on the host: not Rockchip's kernel) |
| The log says "a Mali GPU (/dev/mali0) is here, but OpenCL doesn't work with it" | The Mali driver didn't load in the container. `docker compose exec pley ls -l /dev/mali0 /usr/lib/pley/mali/libmali.so.1` should list both (`PLEY_MALI_LIBRARY` names the host's libmali), and `docker compose exec pley ldd /usr/lib/pley/mali/libmali.so.1` says "not found" for a library the image lacks: a libmali built for GBM needs none. `/dev/mali0`'s group must be `PLEY_MALI_GID`, `PLEY_GID`, `PLEY_ROCKCHIP_GID` or `PLEY_ROCKCHIP_EXTRA_GID`. libmali must fit the kernel's driver (g24p0 or g13p0, [Hardware transcoding](#hardware-transcoding)), and where `sudo dmesg \| grep 'firmware image'` says "Failed to load firmware image", the kernel's Mali driver didn't find its firmware |
| The log says "Pley may not open /dev/rga" (or `/dev/mpp_service`) | Pley's user may not open one of Rockchip's devices: without RGA's, the CPU decodes while the chip still encodes; without MPP's, nothing runs on the chip. Run `./setup.sh` again: it names each device Pley may not open and what to set. By hand, `ls -ln /dev/mpp_service /dev/rga` shows each one's group and mode: RGA's group, where it isn't `PLEY_ROCKCHIP_GID`, goes in `PLEY_ROCKCHIP_EXTRA_GID`, with `compose.rockchip.extra.yaml` in `COMPOSE_FILE`. A device only root may open needs a group on the host: a udev rule such as `KERNEL=="rga", GROUP="video", MODE="0660"` in `/etc/udev/rules.d/99-pley-rockchip.rules` (the group `stat -c %G /dev/mpp_service` names), then `sudo udevadm control --reload && sudo udevadm trigger` and `docker compose up -d --force-recreate`. A test by hand as root (`sudo` on the host, `docker exec -u 0`) opens devices Pley's user can't; `docker compose exec pley` runs as Pley's user |
| Rockchip transcodes H.264 on the chip, but not HEVC, VP9 or AV1 | MPP can't read the device tree (the log warns "Rockchip's MPP can't read the device tree"): the container needs `security_opt: systempaths=unconfined`, which `compose.rockchip.yaml` has, and on a host with AppArmor `compose.rockchip.apparmor.yaml` too ([Hardware transcoding](#hardware-transcoding)) |
| Rootless Docker | `PLEY_UID=0` and `PLEY_GID=0` (what `setup.sh` picks): root in the container is you. The host's render group doesn't carry over, so Intel and AMD transcoding stays off |
