"""Cuts Noto Sans SC, TC, JP and KR to the characters Pley for Roku writes.

Roboto and the Roku's own font have no Chinese, Japanese or Korean
characters, so the Roku app draws Chinese in Noto Sans SC and TC, Japanese
in Noto Sans JP and Korean in Noto Sans KR (OFL-1.1, google/fonts
ofl/notosanssc, ofl/notosanstc, ofl/notosansjp and ofl/notosanskr), each in
its own region's forms, cut to what it needs: each font gets its own
language's words (apps/roku/locales/zh-CN, zh-TW, ja, ko), the characters
the code writes itself, the Chinese and Japanese languages' names, the
music notes subtitles draw in Noto Sans SC, and printable ASCII and
Latin-1, as static weights 400, 500 and 700 (Roboto's
regular, medium and bold). Only the KR font takes Hangul: the language list
draws 한국어 in it in every language. Noto Sans TC, JP and KR lack the 简
of 简体中文, which the language list shows in every language: a font takes
a character it lacks from the SC font of its weight, the same design.

Japanese draws everything in Noto Sans JP, the server's words too: titles,
people and channels. Its cut also has what Japanese text is written with
(japanese_text): every kana, half-width ones among them, the 2,965 kanji of
JIS X 0208's first level, JIS X 0208's symbols, CJK punctuation and the
full-width forms. A rarer kanji in a title still shows as an empty box.
And it has what the server's titles and names hold beyond ASCII and
Latin-1, which English draws in Roboto (world_text): curly quotes and
dashes, the letters of the Latin alphabets of Europe and Vietnam, Greek,
Cyrillic, and signs such as € ™ №. Noto Sans JP lacks most of those
letters (Ł, ğ, ő, ș): the cut takes them from Roboto Medium, scaled to its
units, as English shows them. That cut is about 1.2 MB a weight, 0.7 MB in
the package.

Korean draws everything in Noto Sans KR too, profiles' names as well. Its
cut also has the 2,350 Hangul syllables and 51 Hangul letters of KS X 1001
(ks_x_1001_hangul: the EUC-KR set, which holds what Korean text is written
with), and world_text, as Japanese's: the letters Noto Sans KR lacks come
from Roboto Medium the same way. The Chinese fonts keep to the app's own
words, and a Chinese title outside them shows empty boxes.

Roku takes a package of up to 4 MB: Japanese and Korean have one weight
each, 500 (Medium), which the app draws regular, medium and bold Japanese
and Korean in, and keep only the features a shaper applies to horizontal
text, not the alternates (vertical, JIS78, full-, half- and
proportional-width forms) that would add to their glyphs.

  pip install fonttools
  python scripts/subset-roku-cjk.py <dir with NotoSansSC[wght].ttf, NotoSansTC[wght].ttf, NotoSansJP[wght].ttf and NotoSansKR[wght].ttf>

Roboto comes from the app's own apps/roku/fonts/roboto-500.ttf.

Run it again when the Chinese, Japanese or Korean words change; the Roku
app's tests (apps/roku/scripts/font-check.mjs) say when a font lacks a
character.
"""
import copy
import glob
import json
import os
import sys

from fontTools import subset
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
app = os.path.join(root, 'apps', 'roku')
out = os.path.join(app, 'fonts')
fonts = sys.argv[1]
os.makedirs(out, exist_ok=True)


def strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for v in value.values():
            yield from strings(v)
    elif isinstance(value, list):
        for v in value:
            yield from strings(v)


def chars_of(language):
    text = set()
    for path in glob.glob(os.path.join(app, 'locales', language, '*.json')):
        with open(path, encoding='utf-8') as f:
            for s in strings(json.load(f)):
                text.update(s)
    return text


def hangul(c):
    """Whether c is Korean's: its letters (jamo) or its syllables."""
    at = ord(c)
    return 0x1100 <= at <= 0x11FF or 0x3130 <= at <= 0x318F or 0xA960 <= at <= 0xA97F or 0xAC00 <= at <= 0xD7FF


code = set()
for path in glob.glob(os.path.join(app, 'components', '**', '*.brs'), recursive=True):
    with open(path, encoding='utf-8') as f:
        code.update(c for c in f.read() if ord(c) > 0x2E7F)
base = {chr(c) for c in range(0x20, 0x7F)} | {chr(c) for c in range(0xA0, 0x100)}
base |= set('简体中文繁體中文日本語') | set('，。、：；！？「」『』（）《》〈〉…—·％　・〜')
# The music notes of songs' subtitle lines, which Roboto lacks: the player
# draws such a line in Noto Sans SC (SubtitleCues.brs's subHasNotes).
base |= set('♪♫')


def japanese_text():
    """What Japanese text is written with, beyond the app's own words: the
    kana (hiragana, katakana and its phonetic extensions, half-width
    katakana), JIS X 0208's first-level kanji (rows 16 to 47, 2,965) and its
    symbols (rows 1 and 2), CJK punctuation and the full-width forms. A
    symbol JIS X 0208's two common mappings read differently (〜 and ～, ‖
    and ∥) is taken both ways: EUC-JP's as Python reads it, and Shift_JIS's
    as Windows and the WHATWG Encoding Standard do."""
    chars = set()
    for lo, hi in [(0x3000, 0x303F), (0x3041, 0x3096), (0x3099, 0x309F), (0x30A0, 0x30FF), (0x31F0, 0x31FF),
                   (0xFF01, 0xFF9F), (0xFFE0, 0xFFE6)]:
        chars.update(chr(c) for c in range(lo, hi + 1))
    for row in list(range(1, 3)) + list(range(16, 48)):
        for cell in range(1, 95):
            euc = bytes([row + 0xA0, cell + 0xA0])
            # The same character in Shift_JIS.
            j1, j2 = row + 0x20, cell + 0x20
            s1 = ((j1 + 1) >> 1) + (0x70 if j1 <= 0x5E else 0xB0)
            s2 = j2 + (0x1F + (j2 >= 0x60) if j1 % 2 else 0x7E)
            for data, codec in [(euc, 'euc_jp'), (bytes([s1, s2]), 'cp932')]:
                try:
                    chars.add(data.decode(codec))
                except UnicodeDecodeError:
                    pass
    # Noto Sans JP draws every one but ≒.
    return chars - {'≒'}


def ks_x_1001_hangul():
    """KS X 1001's Hangul: its 51 letters (row 0xA4) and 2,350 syllables
    (rows 0xB0 to 0xC8), read through EUC-KR."""
    letters = {bytes([0xA4, c]).decode('euc_kr') for c in range(0xA1, 0xD4)}
    syllables = {bytes([r, c]).decode('euc_kr') for r in range(0xB0, 0xC9) for c in range(0xA1, 0xFF)}
    assert len(letters) == 51 and len(syllables) == 2350
    return letters | syllables


def world_text():
    """What the server's titles, people and channels are written with beyond
    ASCII, Latin-1, Japanese and Korean, which English draws in Roboto: General
    Punctuation's dashes, quotes, bullets and primes (U+2010 to U+2027, U+2030
    to U+203A), Latin Extended-A and B and Latin Extended Additional (the
    letters of Polish, Turkish, Czech, Hungarian, Romanian, Vietnamese and
    the rest), the combining accents, Greek, Cyrillic, and the currency and
    letterlike signs (€, ₽, ™, №). For a font that draws everything."""
    chars = set()
    for lo, hi in [(0x0100, 0x024F), (0x0300, 0x036F), (0x0370, 0x03FF), (0x0400, 0x04FF), (0x1E00, 0x1EFF),
                   (0x2010, 0x2027), (0x2030, 0x203A), (0x20A0, 0x20BF), (0x2100, 0x214F)]:
        chars.update(chr(c) for c in range(lo, hi + 1))
    return chars


def borrow(font, donor, chars):
    """Gives font the glyphs of the characters it lacks that donor draws (a
    font of the same design, weight and units); returns those characters."""
    mine = font.getBestCmap()
    theirs = donor.getBestCmap()
    lacking = sorted(c for c in chars if ord(c) not in mine and ord(c) in theirs)
    order = list(font.getGlyphOrder())
    for c in lacking:
        source = theirs[ord(c)]
        glyph = donor['glyf'][source]
        name = f'uni{ord(c):04X}'
        if glyph.isComposite() or name in order:
            raise SystemExit(f'{c}: its glyph can\'t be copied')
        font['glyf'][name] = copy.deepcopy(glyph)
        font['hmtx'][name] = donor['hmtx'][source]
        font['vmtx'][name] = donor['vmtx'][source]
        for table in font['cmap'].tables:
            if table.format in (4, 12) and table.isUnicode():
                table.cmap[ord(c)] = name
        order.append(name)
    font.setGlyphOrder(order)
    return lacking


def draw_in(font, donor, chars):
    """Gives font the glyphs of the characters it lacks that donor draws, a
    font of another design and units: drawn again at font's units, the
    composite ones whole; returns those characters."""
    mine = font.getBestCmap()
    theirs = donor.getBestCmap()
    lacking = sorted(c for c in chars if ord(c) not in mine and ord(c) in theirs)
    scale = font['head'].unitsPerEm / donor['head'].unitsPerEm
    glyphs = donor.getGlyphSet()
    order = list(font.getGlyphOrder())
    for c in lacking:
        source = theirs[ord(c)]
        name = f'uni{ord(c):04X}'
        if name in order:
            raise SystemExit(f'{c}: its glyph can\'t be drawn in')
        drawing = DecomposingRecordingPen(glyphs)
        glyphs[source].draw(drawing)
        pen = TTGlyphPen(None)
        drawing.replay(TransformPen(pen, (scale, 0, 0, scale, 0, 0)))
        glyph = pen.glyph()
        font['glyf'][name] = glyph
        glyph.recalcBounds(font['glyf'])
        top = getattr(glyph, 'yMax', 0)
        font['hmtx'][name] = (round(donor['hmtx'][source][0] * scale), getattr(glyph, 'xMin', 0))
        # Vertical text, which the app doesn't write: a square, from the ascender.
        font['vmtx'][name] = (font['head'].unitsPerEm, font['OS/2'].sTypoAscender - top)
        for table in font['cmap'].tables:
            if table.format in (4, 12) and table.isUnicode():
                table.cmap[ord(c)] = name
        order.append(name)
    font.setGlyphOrder(order)
    return lacking


# The features HarfBuzz applies to horizontal text by default.
HORIZONTAL = ['ccmp', 'locl', 'mark', 'mkmk', 'rlig', 'calt', 'clig', 'liga', 'rclt', 'kern', 'curs', 'dist']

# SC first: TC, JP and KR borrow from the SC font of their weight.
for script, language in [('SC', 'zh-CN'), ('TC', 'zh-TW'), ('JP', 'ja'), ('KR', 'ko')]:
    chars = base | code | chars_of(language)
    weights = (400, 500, 700)
    if script == 'JP':
        chars |= japanese_text() | world_text()
        weights = (500,)
    if script == 'KR':
        chars |= ks_x_1001_hangul() | world_text()
        weights = (500,)
    else:
        chars = {c for c in chars if not hangul(c)}
    source = os.path.join(fonts, f'NotoSans{script}[wght].ttf')
    for weight in weights:
        font = TTFont(source)
        # Named for its weight ("Noto Sans SC Bold", the bold bits set), not
        # all for the variable font's default (Thin): a renderer that finds
        # a face by its name, as brs-node does, would draw every weight
        # alike.
        static = instancer.instantiateVariableFont(font, {'wght': weight}, updateFontNames=True)
        options = subset.Options()
        options.layout_features = HORIZONTAL if script in ('JP', 'KR') else ['*']
        options.name_IDs = ['*']
        options.notdef_outline = True
        subsetter = subset.Subsetter(options)
        subsetter.populate(text=''.join(sorted(chars)))
        subsetter.subset(static)
        borrowed = []
        if script != 'SC':
            borrowed = borrow(static, TTFont(os.path.join(out, f'noto-sc-{weight}.ttf')), chars)
        drawn = []
        if script in ('JP', 'KR'):
            drawn = draw_in(static, TTFont(os.path.join(out, f'roboto-{weight}.ttf')), chars)
        target = os.path.join(out, f'noto-{script.lower()}-{weight}.ttf')
        # The source's date, not today's: the same fonts each run.
        static.recalcTimestamp = False
        static.save(target)
        print(target, len(chars), 'characters', os.path.getsize(target) // 1024, 'KB', ''.join(borrowed),
              f'{len(drawn)} from Roboto' if drawn else '')
