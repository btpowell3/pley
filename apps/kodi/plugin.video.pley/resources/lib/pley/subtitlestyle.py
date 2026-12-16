"""Subtitle style (docs/KODI.md): how Kodi draws text subtitles, chosen on a
page of Pley's with a preview, as on Pley's other apps: Size, Background,
Position and Brightness.

Kodi draws subtitles itself, with its own settings (Settings → Player →
Subtitles, at its Expert level), for everything it plays: the page shows
those settings as Pley's choices and writes them, so a choice holds for
every later video and shows in Kodi's settings, and a change there shows
here. It reads them each time it opens and writes one only when the person
picks another choice: a size or color of their own that matches none of
Pley's stays theirs until they do. Picture subtitles (PGS, VobSub) are
pictures, which these settings don't change.

Kodi has no font of Pley's, so Font isn't offered: Kodi's own setting
chooses it.
"""

from __future__ import annotations

import json
import math
import os

import xbmc
import xbmcgui

from . import kodi, themes
from . import layout as L
from .window import text_width

# The sample line's words in each language and how wide their picture is,
# which apps/kodi/sample.py draws.
SAMPLE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "sample.json")

# Kodi's settings (Kodi 20 and newer), as JSON-RPC's Settings names them:
# a row whose setting this Kodi doesn't have isn't offered.
SIZE = "subtitles.fontsize"
FONT_STYLE = "subtitles.style"
COLOR = "subtitles.colorpick"
OPACITY = "subtitles.opacity"
BORDER = "subtitles.bordersize"
BORDER_COLOR = "subtitles.bordercolorpick"
BACKGROUND = "subtitles.backgroundtype"
BOX_COLOR = "subtitles.bgcolorpick"
BOX_OPACITY = "subtitles.bgopacity"
SHADOW_COLOR = "subtitles.shadowcolor"
SHADOW_OPACITY = "subtitles.shadowopacity"
SHADOW_SIZE = "subtitles.shadowsize"
MARGIN = "subtitles.marginvertical"
ALIGN = "subtitles.align"
OVERRIDE = "subtitles.overridestyles"
READ = (SIZE, FONT_STYLE, COLOR, OPACITY, BORDER, BORDER_COLOR, BACKGROUND, BOX_COLOR, BOX_OPACITY, SHADOW_COLOR, SHADOW_OPACITY, SHADOW_SIZE, MARGIN, ALIGN, OVERRIDE)

# Kodi's size is a line of its font (the ascent and the descent, as libass
# reads them) in 720ths of the picture's height: its 42 draws an em of
# Kodi's own font, DejaVu Sans (1.164 em to a line), 54 px tall on a
# 1080-line screen. Pley's sizes are ems of 3.8, 4.8, 6 and 7.6 % of the
# height (the Android app's), so these, in Kodi's steps of 2: Kodi's 42
# is Normal.
SIZES = (32, 40, 50, 64)
LINE_PIXELS = 1.5
SIZE_WORDS = ("size_small", "size_normal", "size_large", "size_huge")

# Kodi's backgrounds: an outline (0), a shadow (1), a box (2) and a square
# box (3). Pley's None is either of the first two, its Dark box the others.
NO_BOX, SHADOWED, BOX, SQUARE_BOX = 0, 1, 2, 3
BACKGROUNDS = (NO_BOX, BOX)
BACKGROUND_WORDS = ("background_none", "background_box")

# Kodi's vertical margin: a point of it raises the line by 1.5 % of the
# picture's height. Bottom is Kodi's own 4.95; Raised, Higher and Highest
# are 5, 10 and 15 % of the height above it, in Kodi's steps of 0.05.
MARGINS = (4.95, 8.3, 11.6, 14.95)
MARGIN_PIXELS = 1.5 / 100 * 1080
FOOT = 1  # and the line's foot is this much under it
POSITION_WORDS = ("position_bottom", "position_raised", "position_higher", "position_highest")
# The outline and the shadow are percentages of 15 px, whatever the size:
# 25 and 15 % unless changed, 3.75 and 2.25 px.
PERCENT_PIXELS = 0.15
BORDER_USED, SHADOW_USED = 25, 15
# A box reaches this far past the line, at the sides and above and below; a
# square box, which keeps the outline, by the outline too.
BOX_ROOM = (4, 6)

# Kodi's alignments that keep the line at the foot, where the margin raises
# it (inside or outside the picture), and the one it starts with.
BOTTOM_ALIGNS = (1, 2)
BOTTOM_ALIGN = 2
# Kodi places WebVTT, which Pley's text subtitles reach it as, by WebVTT's
# own rules, at the foot whatever the margin, unless its Override styles
# covers positions: Disabled and Styles become Positions and Styles and
# positions with a position chosen. Kodi takes it as it opens subtitles.
WITH_POSITIONS = {0: 1, 2: 3}
WEBVTT_PIXELS = 75  # how high the line's foot is by WebVTT's rules

# The words' brightness: white times the level (85 % is D9D9D9). Brighter
# words glare on HDR screens and in dark rooms.
LEVELS = (1.0, 0.85, 0.7, 0.55)

ROWS = L.STYLE_ROWS
SETTINGS = {"size": (SIZE,), "background": (BACKGROUND,), "position": (MARGIN,), "brightness": (COLOR,)}


# ------------------------------------------------------------ the rules


def number(value):
    """A setting's value as a number, None when it isn't one."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return value
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def nearest(choices, value, default: int = 0) -> int:
    """The choice nearest `value`; `default` when it isn't a number."""
    value = number(value)
    if value is None:
        return default
    return min(range(len(choices)), key=lambda i: abs(choices[i] - value))


def argb(value, default: str = "FFFFFFFF") -> str:
    """One of Kodi's colors (AARRGGBB), `default` when it isn't one."""
    text = str(value or "").strip().lstrip("#").upper()
    if len(text) == 6:
        text = "FF" + text
    try:
        int(text, 16)
    except ValueError:
        return default
    return text if len(text) == 8 else default


def channels(color: str) -> tuple:
    color = argb(color)
    return tuple(int(color[i : i + 2], 16) for i in (0, 2, 4, 6))


def level_of(color) -> float:
    """How bright a color's words are: its brightest channel, 0 to 1."""
    _, r, g, b = channels(color)
    return max(r, g, b) / 255.0


def dimmed(color, level: float) -> str:
    """`color` at `level` of full brightness, its hue and alpha kept: white
    at 0.85 is D9D9D9. Black, which has no hue to keep, becomes gray."""
    a, r, g, b = channels(color)
    top = max(r, g, b)
    if not top:
        r = g = b = top = 255

    def scaled(c: int) -> int:
        return min(255, int(c * 255 * level / top + 0.5))

    return "%02X%02X%02X%02X" % (a, scaled(r), scaled(g), scaled(b))


def gray(level: float) -> str:
    """White at `level` (a chip's swatch)."""
    return dimmed("FFFFFFFF", level)


def with_opacity(color, percent) -> str:
    """`color` with its alpha at `percent` (Kodi keeps opacity apart)."""
    percent = number(percent)
    if percent is None:
        percent = 100
    alpha = int(max(0, min(100, percent)) * 255 / 100.0 + 0.5)
    return "%02X%s" % (alpha, argb(color)[2:])


def by_webvtt(values: dict) -> bool:
    """Whether Kodi places Pley's subtitles by WebVTT's rules, at Bottom,
    rather than by its margin (WITH_POSITIONS)."""
    return number(values.get(OVERRIDE)) in WITH_POSITIONS


def offered(values: dict) -> list:
    """The rows this Kodi has the settings for, in order."""
    return [row for row in ROWS if all(values.get(name) is not None for name in SETTINGS[row])]


def chosen(values: dict, row: str):
    """The choice in use in `row`: the nearest to what Kodi has, or None
    when Kodi's setting means something else (a line kept at the top)."""
    if row == "size":
        return nearest(SIZES, values.get(SIZE), 1)
    if row == "background":
        kind = number(values.get(BACKGROUND))
        return 1 if kind in (BOX, SQUARE_BOX) else 0
    if row == "position":
        align = number(values.get(ALIGN))
        if align is not None and align not in BOTTOM_ALIGNS:
            return None
        return 0 if by_webvtt(values) else nearest(MARGINS, values.get(MARGIN))
    if row == "brightness":
        return nearest(LEVELS, level_of(values.get(COLOR)))
    raise ValueError(row)


def changes(values: dict, row: str, i: int) -> dict:
    """Kodi's settings to write for choice `i` of `row`: none when it is the
    choice in use already, so a value of the person's own that it stands
    for is kept."""
    if chosen(values, row) == i:
        return {}
    if row == "size":
        return {SIZE: SIZES[i]}
    if row == "background":
        return {BACKGROUND: BACKGROUNDS[i]}
    if row == "position":
        found = {MARGIN: MARGINS[i]}
        align = number(values.get(ALIGN))
        if align is not None and align not in BOTTOM_ALIGNS:
            # A line kept at the top, or where Kodi's calibration puts it:
            # a position raises it from the foot again.
            found[ALIGN] = BOTTOM_ALIGN
        override = number(values.get(OVERRIDE))
        if i and override in WITH_POSITIONS:
            found[OVERRIDE] = WITH_POSITIONS[override]
        return found
    if row == "brightness":
        return {COLOR: dimmed(values.get(COLOR), LEVELS[i])}
    raise ValueError(row)


def choice_words(row: str, text, percent) -> list:
    """The chips' words in `row`: `text(name)` gives a word, `percent(n)` a
    whole percentage as the language writes it."""
    if row == "size":
        return [text(w) for w in SIZE_WORDS]
    if row == "background":
        return [text(w) for w in BACKGROUND_WORDS]
    if row == "position":
        return [text(w) for w in POSITION_WORDS]
    if row == "brightness":
        return [percent(int(round(level * 100))) for level in LEVELS]
    raise ValueError(row)


def percentage(values: dict, name: str, default: float) -> float:
    """A setting of 0 or more; Kodi's own value for one it doesn't tell (it
    hides those another setting puts out of use)."""
    found = number(values.get(name))
    return default if found is None else max(0, found)


def rect(x: float, y: float, width: float, height: float) -> tuple:
    """Whole pixels, the edges rounded rather than the width and height."""
    left, top = int(round(x)), int(round(y))
    return left, top, int(round(x + width)) - left, int(round(y + height)) - top


def around(step: float) -> tuple:
    """Where the words are drawn again to surround them by `step` pixels:
    in a circle, or for an outline wider than a letter's strokes, two, so
    that nothing shows through between them."""

    def circle(radius: float, n: int) -> tuple:
        turns = [2 * math.pi * i / n for i in range(n)]
        return tuple((int(round(radius * math.cos(t))), int(round(radius * math.sin(t)))) for t in turns)

    return circle(step, 12) if step <= 5 else circle(step, 16) + circle(step / 2, 8)


def preview(values: dict, width: int) -> dict:
    """How the sample line is drawn on the stage, as Kodi draws subtitles at
    the foot of a 1080-line screen; `width` is its picture's. The places are
    (left, top, width, height) on the stage: `words`, and `box`, None for
    none, over a shadow of its own. `outline` and `shadow` are where the
    words are drawn again behind themselves, () for none. Colors are
    AARRGGBB."""
    size = number(values.get(SIZE)) or SIZES[1]
    kind = number(values.get(BACKGROUND)) or NO_BOX
    foot = WEBVTT_PIXELS if by_webvtt(values) else percentage(values, MARGIN, MARGINS[0]) * MARGIN_PIXELS - FOOT
    border = percentage(values, BORDER, BORDER_USED) * PERCENT_PIXELS
    cast = percentage(values, SHADOW_SIZE, SHADOW_USED) * PERCENT_PIXELS
    tall = size * LINE_PIXELS
    wide = width * tall / L.STYLE_SAMPLE_HEIGHT
    beside, above = (room + (border if kind == SQUARE_BOX else 0) for room in BOX_ROOM)
    # A line too high for the stage stays at its top.
    top = max(above, L.STYLE_STAGE - foot - tall)
    left = (L.WIDTH - wide) / 2.0
    box = rect(left - beside, top - above, wide + 2 * beside, tall + 2 * above) if kind in (BOX, SQUARE_BOX) else None
    edge = around(border) if border and kind != BOX else ()
    # The shadow's own inner circle is under the outline.
    under = edge[: len(L.STYLE_SHADOW)] or ((0, 0),)
    offset = int(round(cast))
    return {
        "words": rect(left, top, wide, tall),
        "fill": with_opacity(argb(values.get(COLOR)), values.get(OPACITY)),
        "bold": number(values.get(FONT_STYLE)) in (1, 3),
        "outline": edge,
        "outline_color": argb(values.get(BORDER_COLOR), "FF000000"),
        "shadow": tuple((x + offset, y + offset) for x, y in under) if kind == SHADOWED else (),
        "shadow_color": with_opacity(argb(values.get(SHADOW_COLOR), "FF000000"), values.get(SHADOW_OPACITY)),
        "box": box,
        "box_color": with_opacity(argb(values.get(BOX_COLOR), "FF000000"), percentage(values, BOX_OPACITY, 80)),
        "box_shadow": (box[0] + offset, box[1] + offset) + box[2:] if kind == BOX else None,
    }


def sample(language: str) -> tuple:
    """The sample line's picture in `language`, and its width."""
    with open(SAMPLE, encoding="utf-8") as f:
        return L.STYLE_SAMPLE % language.lower(), json.load(f)[language]["width"]


# ------------------------------------------------------------ Kodi's side


def read() -> dict:
    """Kodi's subtitle settings as they are: None for one it doesn't have."""
    return {name: kodi.setting_value(name) for name in READ}


def write(found: dict) -> bool:
    """Writes Kodi's settings: whether Kodi took each."""
    ok = True
    for name, value in found.items():
        if kodi.rpc("Settings.SetSettingValue", {"setting": name, "value": value}) is not True:
            kodi.log("Kodi didn't take %s = %r" % (name, value))
            ok = False
    return ok


def reopen_subtitles() -> None:
    """The subtitles showing in a video playing, opened again so that Kodi
    takes its Override styles: off, then on once Kodi has them off (it
    switches a moment after it is asked), too soon for the service to take
    it for a change of track (tracks.SETTLE)."""

    def showing():
        found = kodi.rpc("Player.GetProperties", {"playerid": 1, "properties": ["currentsubtitle", "subtitleenabled"]}) or {}
        return (found.get("currentsubtitle") or {}).get("index") if found.get("subtitleenabled") else None

    index = showing()
    if index is None:
        return
    kodi.rpc("Player.SetSubtitle", {"playerid": 1, "subtitle": "off"})
    for _ in range(20):
        if showing() is None:
            break
        xbmc.sleep(50)
    kodi.rpc("Player.SetSubtitle", {"playerid": 1, "subtitle": index, "enable": True})


def percent(n: int) -> str:
    """A whole percentage as the language shown writes it: "85%", "85 %"."""
    return kodi.text("percent") % kodi.number(n)


# Kodi's actions: up and down, and those that close a dialog.
UP, DOWN = 3, 4
DISMISS = (9, 10, 92)


class Page(xbmcgui.WindowXMLDialog):
    """The page: the stage with the sample line, then a row of chips per
    setting this Kodi has. A pick is written to Kodi at once and the page
    reads Kodi again, so it shows what Kodi kept; it stays open, and a
    video playing behind it changes too. Up and Down land on the chip in
    use in the row above or below."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.values = {}
        self.rows = []
        self.chips = {}
        self.width = 0

    def onInit(self) -> None:
        self.getControl(L.STYLE_TITLE).setLabel(kodi.text("subtitle_style"))
        self.getControl(L.STYLE_HINT).setLabel(kodi.text("style_hint"))
        self.getControl(L.STYLE_NOTE).setLabel(kodi.text("style_note"))
        picture, self.width = sample(kodi.language())
        kodi.set_property(L.STYLE_PICTURE, picture)
        self.values = read()
        self.rows = offered(self.values)
        for r, row in enumerate(ROWS):
            box, name, _ = L.style_row(r)
            shown = row in self.rows
            self.getControl(box).setVisible(shown)
            if shown:
                self.getControl(box).setPosition(0, L.STYLE_ROWS_TOP + self.rows.index(row) * L.STYLE_ROW_PITCH)
                self.getControl(name).setLabel(kodi.text(row))
        self.draw()
        if self.rows:
            self.setFocusId(self.chip_in_use(self.rows[0]))

    def chip_in_use(self, row: str) -> int:
        at = chosen(self.values, row)
        return L.style_chip(ROWS.index(row), at or 0)[1]

    def draw(self) -> None:
        for row in self.rows:
            r = ROWS.index(row)
            at = chosen(self.values, row)
            swatch = row == "brightness"
            for i, words in enumerate(choice_words(row, kodi.text, percent)):
                box, name, fill, edge, ring, dot, _ = L.style_chip(r, i)
                self.chips[name] = (row, i)
                width = L.style_chip_width(text_width(words, 30), swatch)
                for control in (box, name, fill, edge):
                    self.getControl(control).setWidth(width)
                self.getControl(ring).setWidth(width + 24)
                # The one in use: filled with the accent, its words on it.
                picked = i == at
                color = themes.color("accent-fg" if picked else "fg")
                self.getControl(name).setLabel(words, textColor=color, focusedColor=color)
                self.getControl(fill).setVisible(picked)
                self.getControl(edge).setVisible(not picked)
                if swatch:
                    self.getControl(dot).setColorDiffuse(gray(LEVELS[i]))
        self.draw_line()

    def draw_line(self) -> None:
        look = preview(self.values, self.width)
        self.put(L.STYLE_BOX_SHADOW, look["box_shadow"], look["shadow_color"])
        self.put(L.STYLE_BOX, look["box"], look["box_color"])
        x, y, width, height = look["words"]
        for ids, steps, color in (
            (L.STYLE_SHADOW, look["shadow"], look["shadow_color"]),
            (L.STYLE_OUTLINE, look["outline"], look["outline_color"]),
            # Bold, as libass makes it of a font without one: an em's 64th
            # more to the right and up.
            ((L.STYLE_FILL, L.STYLE_BOLD), ((0, 0), (1, -1))[: 1 + look["bold"]], look["fill"]),
        ):
            for i, id_ in enumerate(ids):
                place = (x + steps[i][0], y + steps[i][1], width, height) if i < len(steps) else None
                self.put(id_, place, color)

    def put(self, control_id: int, place, color: str) -> None:
        """A picture of the line at `place` (none: it's hidden), in `color`."""
        control = self.getControl(control_id)
        control.setVisible(place is not None)
        if place is not None:
            control.setPosition(*place[:2])
            control.setWidth(place[2])
            control.setHeight(place[3])
            control.setColorDiffuse(color)

    def onClick(self, control_id: int) -> None:
        found = self.chips.get(control_id)
        if found is None:
            return
        wanted = changes(self.values, *found)
        if wanted:
            write(wanted)
            if OVERRIDE in wanted:
                reopen_subtitles()
            self.values = read()
            self.draw()

    def onAction(self, action) -> None:
        code = action.getId()
        if code in DISMISS:
            return self.close()
        found = self.chips.get(self.getFocusId())
        if code not in (UP, DOWN) or found is None:
            return
        at = self.rows.index(found[0]) + (1 if code == DOWN else -1)
        if 0 <= at < len(self.rows):
            self.setFocusId(self.chip_in_use(self.rows[at]))


def open_page() -> None:
    """Subtitle style, over whatever is on screen, until it is closed."""
    page = Page(L.STYLE_WINDOW, kodi.addon_dir(), "default", "1080i")
    page.doModal()
    del page
