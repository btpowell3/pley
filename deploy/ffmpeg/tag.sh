#!/bin/sh
# The pley-ffmpeg image's tag: FFmpeg's version and the hash of its recipe,
# the Dockerfile and the patches it applies in their order (Rockchip's in
# rockchip/ too), so a changed recipe is always a new image. `tag.sh
# windows` gives the Windows build's (Dockerfile.windows, the patches and
# windows/), `tag.sh macos` the macOS build's (the Dockerfile, whose
# FFmpeg it builds, the patches and macos/).
set -eu
# windows/'s and macos/'s files in the same order whatever the shell's language.
export LC_ALL=C
cd "$(dirname "$0")"
platform=${1:-linux}
dockerfile=Dockerfile
[ "$platform" = windows ] && dockerfile=Dockerfile.windows
version=$(sed -n 's/^ARG FFMPEG_VERSION=//p' "$dockerfile")
hash=$({
    cat "$dockerfile" patches/series
    while read -r patch; do cat "patches/$patch"; done < patches/series
    case "$platform" in
        (windows) for f in windows/*; do cat "$f"; done ;;
        (macos) for f in macos/*; do cat "$f"; done ;;
        (*)
            cat rockchip/series
            while read -r patch; do cat "rockchip/$patch"; done < rockchip/series
            ;;
    esac
} | sha256sum | cut -c1-12)
echo "$version-$hash"
