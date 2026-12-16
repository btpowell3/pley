#!/bin/sh
# pley-ffmpeg for macOS on Apple silicon: FFmpeg with the patches in
# ../patches, its libraries built in from the release sources pinned below,
# so that ffmpeg and ffprobe need nothing but macOS's own libraries. It
# decodes, scales, tone maps (tonemap_videotoolbox, in Metal) and lays
# subtitles on (subtitles_videotoolbox, overlay_videotoolbox) without frames
# leaving the GPU, and encodes with VideoToolbox. The macOS app and archive carry it
# (scripts/build.sh --ffmpeg); README.md says how it is published.
#
#   deploy/ffmpeg/macos/build.sh <out folder> [<work folder>]
#
# It needs Xcode's command line tools with the Metal toolchain
# (xcodebuild -downloadComponent MetalToolchain), and nasm, pkg-config,
# meson, ninja, cmake, autoconf, automake and libtool (Homebrew's). JOBS
# limits the compilers run at once. It runs from deploy/ffmpeg/macos, or
# from the recipe in a build's source/recipe.tar.xz, unpacked.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
recipe=$(dirname "$here")

[ $# -ge 1 ] || { echo "usage: $0 <out folder> [<work folder>]" >&2; exit 2; }
[ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || { echo "pley-ffmpeg for macOS is built on a Mac with Apple silicon" >&2; exit 2; }
xcrun metal --version > /dev/null 2>&1 || {
    echo "Xcode's Metal toolchain is missing: xcodebuild -downloadComponent MetalToolchain" >&2
    exit 2
}
for tool in nasm pkg-config meson ninja cmake autoreconf automake make curl shasum; do
    command -v "$tool" > /dev/null 2>&1 || { echo "$tool is missing" >&2; exit 2; }
done
# GNU libtool, for zimg's autogen.sh: glibtoolize where Apple's libtool is first.
command -v glibtoolize > /dev/null 2>&1 || command -v libtoolize > /dev/null 2>&1 \
    || { echo "GNU libtool is missing" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
work=${2:-$(mktemp -d)}
mkdir -p "$work"
work=$(cd "$work" && pwd)

# The same FFmpeg as the Docker image's: its version and hash are read from
# the Dockerfile.
FFMPEG_VERSION=$(sed -n 's/^ARG FFMPEG_VERSION=//p' "$recipe/Dockerfile")
FFMPEG_SHA256=$(sed -n 's/^ARG FFMPEG_SHA256=//p' "$recipe/Dockerfile")

# The libraries, at releases (x264 has none: a commit of its stable
# branch), each checked against its hash.
X264_COMMIT=b35605ace3ddf7c1a5d67a2eb553f034aef41d55
X264_SHA256=6eeb82934e69fd51e043bd8c5b0d152839638d1ce7aa4eea65a3fedcf83ff224
X265_VERSION=4.2
X265_SHA256=40b1ea0453e0309f0eba934e0ddf533f8f6295966679e8894e8f1c1c8d5e1210
SVTAV1_VERSION=3.1.2
SVTAV1_SHA256=802e9bb2b14f66e8c638f54857ccb84d3536144b0ae18b9f568bbf2314d2de88
LIBVPX_VERSION=1.15.2
LIBVPX_SHA256=26fcd3db88045dee380e581862a6ef106f49b74b6396ee95c2993a260b4636aa
DAV1D_VERSION=1.5.1
DAV1D_SHA256=401813f1f89fa8fd4295805aa5284d9aed9bc7fc1fdbe554af4292f64cbabe21
LAME_VERSION=3.100
LAME_SHA256=ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e
OPUS_VERSION=1.5.2
OPUS_SHA256=65c1d2f78b9f2fb20082c38cbe47c951ad5839345876e46941612ee87f9a7ce1
FREETYPE_VERSION=2.13.3
FREETYPE_SHA256=0550350666d427c74daeb85d5ac7bb353acba5f76956395995311a9c6f063289
FRIBIDI_VERSION=1.0.16
FRIBIDI_SHA256=1b1cde5b235d40479e91be2f0e88a309e3214c8ab470ec8a2744d82a5a9ea05c
HARFBUZZ_VERSION=11.2.1
HARFBUZZ_SHA256=093714c8548a285094685f0bdc999e202d666b59eeb3df2ff921ab68b8336a49
LIBASS_VERSION=0.17.4
LIBASS_SHA256=78f1179b838d025e9c26e8fef33f8092f65611444ffa1bfc0cfac6a33511a05a
ZIMG_VERSION=3.0.6
ZIMG_SHA256=be89390f13a5c9b2388ce0f44a5e89364a20c1c57ce46d382b1fcc3967057577
CHROMAPRINT_VERSION=1.5.1
CHROMAPRINT_SHA256=a1aad8fa3b8b18b78d3755b3767faff9abb67242e01b478ec9a64e190f335e1c

# macOS 12 and later, as jellyfin-ffmpeg's build for the Mac.
export MACOSX_DEPLOYMENT_TARGET=12.0
prefix="$work/prefix"
src="$work/src"
sources="$work/sources"
mkdir -p "$prefix" "$src" "$sources"
# The archives this build fetched, for source/: not others a reused work
# folder may hold.
fetched="$work/fetched"
: > "$fetched"
jobs=${JOBS:-$(sysctl -n hw.ncpu)}
export CFLAGS="-O2 -mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET"
export CXXFLAGS="$CFLAGS"
export LDFLAGS="-mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET"
# Only these libraries: never Homebrew's, which would tie the programs to
# the machine that built them. The compilers find them through CPATH and
# LIBRARY_PATH, not options FFmpeg records, so that the build's folder
# doesn't show in `ffmpeg -version`.
export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"
export CPATH="$prefix/include"
export LIBRARY_PATH="$prefix/lib"
export PATH="$prefix/bin:$PATH"

# fetch <url> <sha256> [<name>]: into sources/ (as <name> where the URL's
# own says nothing of what it is), checked, and unpacked into src/.
fetch() {
    file="$sources/${3:-$(basename "$1")}"
    [ -f "$file" ] || curl -fsSL --retry 5 --retry-all-errors --retry-delay 10 -o "$file" "$1"
    echo "$2  $file" | shasum -a 256 -c - > /dev/null || { echo "$file doesn't have the hash in the recipe" >&2; exit 1; }
    echo "$file" >> "$fetched"
    tar -xf "$file" -C "$src"
}

meson_static() {
    dir=$1
    shift
    meson setup "$dir/build" "$dir" --prefix="$prefix" --libdir=lib --buildtype=release \
        --default-library=static "$@"
    ninja -C "$dir/build" -j "$jobs" install
}

fetch "https://code.videolan.org/videolan/x264/-/archive/$X264_COMMIT/x264-$X264_COMMIT.tar.bz2" "$X264_SHA256"
(cd "$src/x264-$X264_COMMIT" \
    && ./configure --prefix="$prefix" --enable-static --enable-pic --disable-cli --disable-lavf --disable-swscale \
    && make -j "$jobs" install)

# x265 in 8, 10 and 12 bits, in one library, as FFmpeg's libx265 encodes
# all three.
fetch "https://bitbucket.org/multicoreware/x265_git/downloads/x265_$X265_VERSION.tar.gz" "$X265_SHA256"
x265="$src/x265_$X265_VERSION"
x265_cmake() {
    cmake -S "$x265/source" -B "$x265/$1" -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" \
        -DCMAKE_POLICY_VERSION_MINIMUM=3.5 -DCMAKE_OSX_DEPLOYMENT_TARGET="$MACOSX_DEPLOYMENT_TARGET" \
        -DENABLE_SHARED=OFF -DENABLE_CLI=OFF "$@"
}
x265_cmake 12bit -DHIGH_BIT_DEPTH=ON -DMAIN12=ON -DEXPORT_C_API=OFF
ninja -C "$x265/12bit" -j "$jobs"
mv "$x265/12bit/libx265.a" "$x265/12bit/libx265_main12.a"
x265_cmake 10bit -DHIGH_BIT_DEPTH=ON -DEXPORT_C_API=OFF
ninja -C "$x265/10bit" -j "$jobs"
mv "$x265/10bit/libx265.a" "$x265/10bit/libx265_main10.a"
x265_cmake 8bit -DEXTRA_LIB="$x265/10bit/libx265_main10.a;$x265/12bit/libx265_main12.a" \
    -DLINKED_10BIT=ON -DLINKED_12BIT=ON
ninja -C "$x265/8bit" -j "$jobs" install
libtool -static -o "$prefix/lib/libx265.a" "$x265/8bit/libx265.a" \
    "$x265/10bit/libx265_main10.a" "$x265/12bit/libx265_main12.a"

# SVT-AV1 and libvpx: AV1 and VP9, which the transcoder's start-up tests
# encode to find what the GPU decodes.
fetch "https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v$SVTAV1_VERSION/SVT-AV1-v$SVTAV1_VERSION.tar.bz2" "$SVTAV1_SHA256"
cmake -S "$src/SVT-AV1-v$SVTAV1_VERSION" -B "$src/SVT-AV1-v$SVTAV1_VERSION/build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_OSX_DEPLOYMENT_TARGET="$MACOSX_DEPLOYMENT_TARGET" -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF \
    -DBUILD_TESTING=OFF
ninja -C "$src/SVT-AV1-v$SVTAV1_VERSION/build" -j "$jobs" install

fetch "https://github.com/webmproject/libvpx/archive/refs/tags/v$LIBVPX_VERSION.tar.gz" "$LIBVPX_SHA256" \
    "libvpx-$LIBVPX_VERSION.tar.gz"
(cd "$src/libvpx-$LIBVPX_VERSION" \
    && ./configure --prefix="$prefix" --target=arm64-darwin23-gcc --enable-static --disable-shared --enable-pic \
        --enable-vp9-highbitdepth --disable-examples --disable-tools --disable-docs --disable-unit-tests \
    && make -j "$jobs" install)

fetch "https://downloads.videolan.org/pub/videolan/dav1d/$DAV1D_VERSION/dav1d-$DAV1D_VERSION.tar.xz" "$DAV1D_SHA256"
meson_static "$src/dav1d-$DAV1D_VERSION" -Denable_tools=false -Denable_tests=false

fetch "https://downloads.sourceforge.net/project/lame/lame/$LAME_VERSION/lame-$LAME_VERSION.tar.gz" "$LAME_SHA256"
# lame's symbol list names one it doesn't have, which Apple's linker refuses.
sed -i '' '/lame_init_old/d' "$src/lame-$LAME_VERSION/include/libmp3lame.sym"
(cd "$src/lame-$LAME_VERSION" \
    && ./configure --prefix="$prefix" --enable-static --disable-shared --disable-frontend --disable-decoder \
    && make -j "$jobs" install)

fetch "https://downloads.xiph.org/releases/opus/opus-$OPUS_VERSION.tar.gz" "$OPUS_SHA256"
(cd "$src/opus-$OPUS_VERSION" \
    && ./configure --prefix="$prefix" --enable-static --disable-shared --disable-doc --disable-extra-programs \
    && make -j "$jobs" install)

fetch "https://download.savannah.gnu.org/releases/freetype/freetype-$FREETYPE_VERSION.tar.xz" "$FREETYPE_SHA256"
meson_static "$src/freetype-$FREETYPE_VERSION" -Dbrotli=disabled -Dbzip2=disabled -Dharfbuzz=disabled \
    -Dpng=disabled -Dzlib=disabled -Dtests=disabled

fetch "https://github.com/fribidi/fribidi/releases/download/v$FRIBIDI_VERSION/fribidi-$FRIBIDI_VERSION.tar.xz" "$FRIBIDI_SHA256"
meson_static "$src/fribidi-$FRIBIDI_VERSION" -Ddocs=false -Dbin=false -Dtests=false

fetch "https://github.com/harfbuzz/harfbuzz/releases/download/$HARFBUZZ_VERSION/harfbuzz-$HARFBUZZ_VERSION.tar.xz" "$HARFBUZZ_SHA256"
meson_static "$src/harfbuzz-$HARFBUZZ_VERSION" -Dfreetype=enabled -Dglib=disabled -Dgobject=disabled \
    -Dcairo=disabled -Dchafa=disabled -Dicu=disabled -Dgraphite2=disabled -Dtests=disabled -Ddocs=disabled \
    -Dutilities=disabled -Dintrospection=disabled

# libass finds fonts through Core Text, macOS's own.
fetch "https://github.com/libass/libass/releases/download/$LIBASS_VERSION/libass-$LIBASS_VERSION.tar.xz" "$LIBASS_SHA256"
(cd "$src/libass-$LIBASS_VERSION" \
    && ./configure --prefix="$prefix" --enable-static --disable-shared --disable-fontconfig --enable-coretext \
        --disable-libunibreak --disable-require-system-font-provider \
    && make -j "$jobs" install)

fetch "https://github.com/sekrit-twc/zimg/archive/refs/tags/release-$ZIMG_VERSION.tar.gz" "$ZIMG_SHA256" \
    "zimg-release-$ZIMG_VERSION.tar.gz"
(cd "$src/zimg-release-$ZIMG_VERSION" \
    && ./autogen.sh \
    && ./configure --prefix="$prefix" --enable-static --disable-shared \
    && make -j "$jobs" install)

# Chromaprint with Apple's FFT (vDSP), for FFmpeg's chromaprint muxer.
fetch "https://github.com/acoustid/chromaprint/releases/download/v$CHROMAPRINT_VERSION/chromaprint-$CHROMAPRINT_VERSION.tar.gz" "$CHROMAPRINT_SHA256"
cmake -S "$src/chromaprint-$CHROMAPRINT_VERSION" -B "$src/chromaprint-$CHROMAPRINT_VERSION/build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DCMAKE_OSX_DEPLOYMENT_TARGET="$MACOSX_DEPLOYMENT_TARGET" -DBUILD_SHARED_LIBS=OFF -DBUILD_TOOLS=OFF \
    -DFFT_LIB=vdsp
ninja -C "$src/chromaprint-$CHROMAPRINT_VERSION/build" -j "$jobs" install
# Its pkg-config file names neither the C++ library nor Accelerate, which a
# static libchromaprint needs.
sed -i '' 's|^Libs: \(.*\)|Libs: \1 -lc++ -framework Accelerate|' "$prefix/lib/pkgconfig/libchromaprint.pc"

# FFmpeg, with the patches in their order; the build stops at one that
# doesn't apply exactly. Nothing is found by itself (--disable-autodetect):
# what it is built with is named here, macOS's own frameworks included.
fetch "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz" "$FFMPEG_SHA256"
ff="$src/ffmpeg-$FFMPEG_VERSION"
while read -r patch; do
    patch -d "$ff" -p1 --no-backup-if-mismatch -F0 -i "$recipe/patches/$patch" > /dev/null \
        || { echo "patches/$patch doesn't apply" >&2; exit 1; }
done < "$recipe/patches/series"
(cd "$ff" \
    && ./configure --prefix=/usr/local --extra-version=pley --pkg-config-flags=--static --extra-libs=-lc++ \
        --disable-debug --disable-doc --disable-ffplay --disable-autodetect \
        --enable-gpl \
        --enable-zlib --enable-bzlib --enable-iconv \
        --enable-videotoolbox --enable-audiotoolbox --enable-metal --enable-coreimage \
        --enable-libx264 --enable-libx265 --enable-libsvtav1 --enable-libvpx --enable-libdav1d \
        --enable-libmp3lame --enable-libopus \
        --enable-libass --enable-libfreetype --enable-libfribidi --enable-libharfbuzz \
        --enable-libzimg --enable-chromaprint \
    && make -j "$jobs")

# Nothing but macOS's own libraries, or the programs wouldn't run elsewhere.
for exe in ffmpeg ffprobe; do
    if otool -L "$ff/$exe" | tail -n +2 | awk '{ print $1 }' | grep -Ev '^/(usr/lib|System/Library)/'; then
        echo "$exe links a library macOS doesn't have" >&2
        exit 1
    fi
done
for filter in tonemap_videotoolbox overlay_videotoolbox subtitles_videotoolbox scale_vt bwdif_videotoolbox subtitles tonemap_lut tonemapx zscale; do
    "$ff/ffmpeg" -hide_banner -filters 2> /dev/null | awk '{ print $2 }' | grep -qx "$filter" \
        || { echo "ffmpeg has no $filter" >&2; exit 1; }
done

# The folder, as the Windows build's: bin, FFmpeg's license, a README and
# source, what it was built from (the sources, the recipe: the Dockerfile
# that names FFmpeg's version, the patches and this script, and FFmpeg's
# configuration), which the GPL asks to go with it.
rm -rf "$out/bin" "$out/source"
mkdir -p "$out/bin" "$out/source"
cp "$ff/ffmpeg" "$ff/ffprobe" "$out/bin/"
strip -x "$out/bin/ffmpeg" "$out/bin/ffprobe"
# Stripping drops the linker's signature, which Apple silicon needs to run them.
codesign --force --sign - "$out/bin/ffmpeg" "$out/bin/ffprobe"
cp "$ff/COPYING.GPLv2" "$out/LICENSE.txt"
cp "$here/README.txt" "$out/README.txt"
while read -r file; do cp "$file" "$out/source/"; done < "$fetched"
(cd "$recipe" && tar --uid 0 --gid 0 --exclude .DS_Store -cJf "$out/source/recipe.tar.xz" Dockerfile patches macos)
sed -n 's/^#define FFMPEG_CONFIGURATION "\(.*\)"$/\1/p' "$ff/config.h" > "$out/source/configuration.txt"
test -s "$out/source/configuration.txt"
"$out/bin/ffmpeg" -hide_banner -version | head -1
echo "pley-ffmpeg for macOS is in $out"
