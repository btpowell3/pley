"""Writes the native Samsung app's fonts, src/Pley.Tv.Tizen/shared/res/fonts/roboto-<weight>.ttf:
Roboto (OFL-1.1), the face the Android app's type uses, from the @fontsource/roboto package the
web TV app ships it from, weights 400, 500 and 700, and its license beside them.

Each weight is one TrueType file holding the package's Latin and Latin Extended subsets, merged:
NUI picks a font by its family and weight, so a second file of the same face wouldn't be reached
for the letters the first lacks (Polish's ą, ł, ż). The Latin glyphs are kept as they are.

  pip install fonttools
  python apps/tizen-native/scripts/fonts.py

Run it again when @fontsource/roboto changes; the output is committed.
"""
import os
import shutil

from fontTools.merge import Merger
from fontTools.ttLib import TTFont

root = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".."))
roboto = os.path.join(root, "node_modules", "@fontsource", "roboto")
out = os.path.join(root, "apps", "tizen-native", "src", "Pley.Tv.Tizen", "shared", "res", "fonts")
work = os.path.join(out, ".work")

shutil.rmtree(out, ignore_errors=True)
os.makedirs(work)
for weight in (400, 500, 700):
    parts = []
    for subset in ("latin", "latin-ext"):
        font = TTFont(os.path.join(roboto, "files", f"roboto-{subset}-{weight}-normal.woff"))
        font.flavor = None
        part = os.path.join(work, f"{subset}-{weight}.ttf")
        font.save(part)
        parts.append(part)
    Merger().merge(parts).save(os.path.join(out, f"roboto-{weight}.ttf"))
shutil.rmtree(work)
shutil.copyfile(os.path.join(roboto, "LICENSE"), os.path.join(out, "LICENSE.txt"))
print(f"Roboto 400, 500 and 700, Latin and Latin Extended, in {out}")
