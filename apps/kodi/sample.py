"""Draws Subtitle style's sample line (resources/lib/pley/subtitlestyle.py) in
each language as Kodi draws subtitles: in Kodi's own subtitle font, which
comes with Kodi and which no skin gives its windows, through the library
Kodi draws them with, libass.

    python apps/kodi/sample.py <Kodi's folder>/media/Fonts/arial.ttf

Run it after the line's words change (#30906 in a strings.po), or the tests
fail. It needs an ffmpeg with libass on PATH. Each picture
(resources/skins/default/media/sample-<language>.png) is exactly the line's
place, white for Kodi to tint; sample.json, beside subtitlestyle.py, has its
words and its width.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ADDON = os.path.join(HERE, "plugin.video.pley")
sys.path.insert(0, os.path.join(ADDON, "resources", "lib"))

from pley import i18n  # noqa: E402
from pley import layout as L  # noqa: E402

MEDIA = os.path.join(ADDON, "resources", "skins", "default", "media")
OUT = os.path.join(ADDON, "resources", "lib", "pley", "sample.json")
WORDS = 30906
FONT = "DejaVu Sans"  # arial.ttf's own name
# The height of the pictures, a line at Huge, and room for the longest.
HEIGHT = L.STYLE_SAMPLE_HEIGHT
ROOM = 3000

SCRIPT = """[Script Info]
ScriptType: v4.00+
PlayResX: %(room)d
PlayResY: %(height)d
WrapStyle: 2
ScaledBorderAndShadow: yes
YCbCr Matrix: None

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,%(font)s,%(height)d,&H00FFFFFF,&H00FFFFFF,&H00FFFFFF,&H00FFFFFF,0,0,0,0,100,100,0,0,%(border)d,0,0,7,0,0,0,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.00,0:00:10.00,Default,,0,0,0,,%(text)s
"""


def drawn(folder: str, text: str, border: int) -> bytes:
    """`text` from the top left of ROOM by HEIGHT, a byte a pixel, white on
    black; with `border` 4, libass's box of exactly the line's place."""
    with open(os.path.join(folder, "line.ass"), "w", encoding="utf-8") as f:
        f.write(SCRIPT % {"room": ROOM, "height": HEIGHT, "font": FONT, "border": border, "text": text})
    # Relative names: a path's colon would need escaping in the filter.
    graph = "color=black:s=%dx%d,format=rgb24,ass=line.ass:fontsdir=fonts" % (ROOM, HEIGHT)
    command = ["ffmpeg", "-v", "error", "-f", "lavfi", "-i", graph, "-frames:v", "1", "-f", "rawvideo", "-"]
    # White on black: one channel is all three.
    return subprocess.run(command, cwd=folder, check=True, stdout=subprocess.PIPE).stdout[::3]


def write(path: str, line: bytes, width: int) -> None:
    """The line's first `width` columns as a picture: white, the line its alpha."""
    size = "%dx%d" % (width, HEIGHT)
    cut = b"".join(line[y * ROOM : y * ROOM + width] for y in range(HEIGHT))
    command = ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", size, "-i", "-"]
    command += ["-filter_complex", "color=white:s=%s,format=rgba[w];[w][0]alphamerge" % size]
    command += ["-frames:v", "1", "-update", "1", "-pred", "mixed", "-compression_level", "100", path]
    subprocess.run(command, check=True, input=cut)


def main(argv) -> int:
    if len(argv) != 1:
        print(__doc__)
        return 2
    folder = tempfile.mkdtemp(prefix="pley-sample-")
    try:
        os.mkdir(os.path.join(folder, "fonts"))
        shutil.copy(argv[0], os.path.join(folder, "fonts"))
        lines = {}
        for language in i18n.LANGUAGES:
            text = i18n.Words(language).text(WORDS)
            place = drawn(folder, text, 4)[:ROOM]
            width = place.rindex(b"\xff") + 1
            write(os.path.join(MEDIA, L.STYLE_SAMPLE % language.lower()), drawn(folder, text, 1), width)
            lines[language] = {"text": text, "width": width}
            print(language, width)
    finally:
        shutil.rmtree(folder)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        json.dump(lines, f, ensure_ascii=False, indent=2)
        f.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
