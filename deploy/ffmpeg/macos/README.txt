pley-ffmpeg for macOS
=====================

ffmpeg and ffprobe for Macs with Apple silicon, the FFmpeg that Pley's
transcoder runs: FFmpeg built from its release source with patches from
jellyfin-ffmpeg that decode, scale, tone map HDR and lay subtitles on with
VideoToolbox and Metal, without frames leaving the GPU, and tone map HDR
faster on the CPU, and eleven of Pley's own. Its libraries are built in: it
needs nothing but macOS 12 or later.
`ffmpeg -version` gives the version and the options it was configured with.

License
-------

FFmpeg is free software, from https://ffmpeg.org. This build is under the
GNU General Public License, version 2 or later (LICENSE.txt): it is
configured with --enable-gpl, and has x264, x265 and other libraries under
the GPL built in. It is a separate program from Pley, which runs it and
links none of it.

Source
------

The source folder has what these programs were built from:

  ffmpeg-<version>.tar.xz  FFmpeg's release source, from
                           https://ffmpeg.org/releases
  recipe.tar.xz            the recipe: Dockerfile, which names FFmpeg's
                           version and hash, patches, the patches applied
                           to it in the order of their series file, and
                           macos/build.sh, which builds it all on a Mac
                           with Apple silicon: macos/build.sh <out folder>
  configuration.txt        the options FFmpeg was configured with
  the other archives       the release sources of the libraries built in
                           (x264, x265, SVT-AV1, libvpx, dav1d, LAME,
                           Opus, FreeType, FriBidi, HarfBuzz, libass,
                           zimg, Chromaprint),
                           each under its own license, which its archive
                           holds

The FFmpeg patches are jellyfin-ffmpeg's
(https://github.com/jellyfin/jellyfin-ffmpeg) and, the eleven numbered from
1001, Pley's own, all under FFmpeg's license.

The recipe is kept with Pley's source, in deploy/ffmpeg:
https://github.com/pley-media-server/pley
