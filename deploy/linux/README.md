# Pley Media Server on Linux

The release archive holds Pley and a systemd unit that runs it as a service,
as a user of its own. To run Pley in Docker instead, with FFmpeg and the GPU
drivers included, use the [Docker image](../docker/README.md).

## Install

1. Download `pley-server-<version>-linux-x86_64.tar.gz` (or `linux-arm64`)
   from the [releases page](https://github.com/pley-media-server/pley/releases)
   and extract it. The `linux-x86_64-static` archive is for a Linux whose
   glibc is too old for the other one.
2. Install [FFmpeg](#ffmpeg).
3. In the extracted folder, install Pley and its unit
   ([pley.service](../systemd/pley.service)):

   ```sh
   sudo useradd --system --user-group --home-dir /var/lib/pley --shell /usr/sbin/nologin pley
   sudo install -m755 pley pley-transcoder /usr/local/bin/
   sudo cp pley.service /etc/systemd/system/
   sudo systemctl enable --now pley
   sudo journalctl -fu pley    # the setup link, and the log (Ctrl+C to leave)
   ```

4. Give the `pley` user read access to your media, and to the folders above
   it. If you add it to a group (`sudo usermod -aG <group> pley`), run
   `sudo systemctl restart pley` after.
5. Open the setup link to create the administrator account. From another
   computer, put the server's address in place of `localhost`; after a
   restart, use the newest link. Setup then asks about your server and your
   libraries, or brings over a Plex server
   ([First start](../../docs/CONFIGURATION.md#first-start)).

Pley is now at `http://<your server>:7539`. In the apps, type that address
when they ask for a server.

Pley keeps its data in `/var/lib/pley`, the only folder the unit lets it
write in ([recordings](#recording-live-tv) can go elsewhere). After a change to the unit, run `sudo systemctl daemon-reload` and
`sudo systemctl restart pley`.

On a desktop, you can run Pley as yourself instead of as a service: skip
steps 3 and 4, and run `./pley` from the extracted folder. The browser opens
on setup, Pley shows [an icon in the tray](../README.md#the-tray-icon), and
its data goes in `~/.local/share/pley`. While the service runs, `./pley` only
opens it in the browser.

## Updating and uninstalling

**To update**, extract the new version's archive and, in its folder:

```sh
sudo install -m755 pley pley-transcoder /usr/local/bin/
sudo systemctl restart pley
```

This keeps your unit. When the new `pley.service` differs from
`/etc/systemd/system/pley.service`, copy it over, make your changes again,
and run `sudo systemctl daemon-reload` before the restart.

**To uninstall**, stop Pley and remove its files. Your data stays in
`/var/lib/pley`, and the `pley` user stays too, until you delete them.

```sh
sudo systemctl disable --now pley
sudo rm /etc/systemd/system/pley.service /usr/local/bin/pley /usr/local/bin/pley-transcoder
sudo systemctl daemon-reload
```

## Recording Live TV

Recordings go in `recordings` in the data folder, where the unit lets Pley
write. To put them on another disk, choose the **Recordings folder** in
**Settings → Live TV → Recording**, give the `pley` user write access to it,
and let the service write there with a drop-in (`sudo systemctl edit pley`):

```ini
[Service]
ReadWritePaths=-/srv/recordings
```

Then run `sudo systemctl restart pley`. The `-` lets Pley start while that
disk is away: only recordings fail then, and say why. **Check**, beside the
folder in Settings, says whether Pley can write there. Recordings take the
permissions of the folder they're written in, so other apps that can read it
can read them too.

## FFmpeg

FFmpeg 9 is recommended. 8 works too; 7.1 (Debian 13's) works without a few
speed-ups. Pley's own, pley-ffmpeg, comes with the Docker image, which needs
nothing more. For one not on `PATH`, such as
[jellyfin-ffmpeg](https://repo.jellyfin.org), set `Environment=PLEY_FFMPEG=…`
and `PLEY_FFPROBE=…` in the unit: in the extracted folder's `pley.service`
before you install it, or in `/etc/systemd/system/pley.service` after.

## Hardware transcoding

- **Intel and AMD:** install the VAAPI driver (`intel-media-va-driver-non-free`
  or `mesa-va-drivers`) and `mesa-vulkan-drivers` (for HDR tone mapping),
  then uncomment `SupplementaryGroups=render video` in the unit. With several
  GPUs Pley takes the first Intel or AMD one (Quick Sync the first Intel
  one); `Environment=PLEY_VAAPI_DEVICE=/dev/dri/renderD129` picks another.
  Quick Sync also needs Intel's runtime: `libmfx-gen1.2` for 11th-generation
  Core and later, `libmfx1` (where the distribution still has it) for older.
- **NVIDIA:** the proprietary driver is enough. If NVENC works by hand but
  not from the service, load `nvidia-uvm` at boot.
- **Rockchip:** Rockchip's kernel, and jellyfin-ffmpeg's arm64 package
  (above) as `PLEY_FFMPEG` and `PLEY_FFPROBE`. Uncomment
  `SupplementaryGroups=render video`, plus `/dev/mpp_service`'s group if it
  isn't `video`. HDR is tone mapped on the Mali GPU (OpenCL) where its
  vendor driver is there (`/dev/mali0`) with Arm's user-space driver,
  libmali ([where to get it](../docker/README.md#hardware-transcoding)), and
  `ocl-icd-libopencl1`: add `/dev/mali0`'s group to `SupplementaryGroups`
  if it isn't `video`, and, where libmali lists itself in no file in
  `/etc/OpenCL/vendors`,
  `Environment=OCL_ICD_VENDORS=/usr/lib/aarch64-linux-gnu/libmali.so.1`.
  Its kernel driver has had flaws attackers used, and Rockchip's kernels
  so far lack Arm's fixes for some
  ([Security](../docker/README.md#security)): use the Mali GPU only with a
  kernel that has them, and keep it up to date.

[Checking hardware transcoding](../README.md#checking-hardware-transcoding)
says how to see what Pley found.
