"""Pley's themes and accents on Kodi (docs/THEMES.md): which one Pley's
window shows, and the colors it is drawn in.

The colors are packages/themes/themes.json's, copied beside this file by
apps/kodi/skin.py (its --check fails while the copy differs). The window's
XML takes every color from a Home window property, `pley.color.<name>`,
which apply() fills: the themes' tokens, and the few colors made of them
that the Android TV app draws too (PleyPalette.kt). Kodi reads a color's
$INFO again as it draws, so a pick shows everywhere at once.

A pick is kept on this Kodi for each server and profile (remembered.json);
the server keeps none. Outside a profile ("Who's watching?", a start that
couldn't reach the server) the window is Midnight in its own accent.
"""

from __future__ import annotations

import json
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = os.path.join(HERE, "themes.json")

MIDNIGHT = "midnight"
# The themes whose page has a backdrop (the web's --glow), and the one whose
# open rail has a picture over it (--sidebar): pictures in the skin's media
# (scripts/render-kodi-skin.mjs), backdrop-<id>.png and sidebar-<id>.png.
BACKDROPS = ("twilight", "moonlight", "nightshade", "sunshine")
SIDEBARS = ("sunshine",)

# The Home properties the window's XML reads.
COLOR = "pley.color.%s"
SHOWN = "pley.theme"
BACKDROP = "pley.theme.backdrop"
SIDEBAR = "pley.theme.sidebar"
NAMES = "pley.theme.names"

# What this Kodi keeps (remembered.json): each profile's pick by its server
# and id ("twilight gold", the accent "" for the theme's own), and the pick
# shown last, its profile's or Midnight, which Pley's window opens in
# before the server has said who is signed in.
PICK = "appearance.%s.%s"
LAST = "appearance.shown"

# The colors made of the tokens, as the Android TV app makes them: name,
# token, opacity.
MADE = (
    ("fg-85", "fg", 0.85),  # summaries
    ("fg-80", "fg", 0.80),  # a theme preview's heading; Home's dash in use
    ("fg-75", "fg", 0.75),  # a library card's second line
    ("fg-50", "fg", 0.50),  # Home's dashes, focused
    ("fg-30", "fg", 0.30),  # Home's dashes
    ("fg-20", "fg", 0.20),  # tracks under progress, a swatch's edge
    ("fg-15", "fg", 0.15),  # a theme preview's lines of text
    ("fg-12", "fg", 0.12),  # a library card's icon box
    ("fg-10", "fg", 0.10),  # a theme preview's edge
    ("fg-6", "fg", 0.06),  # the hairline in a tile's well
    ("accent-fg-75", "accent-fg", 0.75),
    ("accent-fg-20", "accent-fg", 0.20),
    ("accent-fg-12", "accent-fg", 0.12),
    ("muted-50", "muted", 0.50),  # a theme preview's line of text
    ("accent-6", "accent", 0.06),  # the theme in use's card
    ("on-art", "bg", 0.80),  # badges, round buttons and the watched tick on pictures
    ("dim", "bg", 0.60),  # the page under the open rail
    ("rail", "surface", 0.96),  # the open rail
)
# The control edge (PleyPalette.control): the theme's subtle.
CONTROL = ("control", "subtle")


_spec = {}


def _kodi():
    # Kodi's modules only where Kodi runs the add-on: apps/kodi/skin.py
    # reads the colors without them.
    from . import kodi

    return kodi


def spec() -> dict:
    """The themes and accents, as themes.json has them, read once."""
    if not _spec:
        with open(SPEC, encoding="utf-8") as f:
            found = json.load(f)
        _spec["themes"] = {t["id"]: t for t in found["themes"]}
        _spec["accents"] = {a["id"]: a for a in found["accents"]}
        _spec["theme_ids"] = [t["id"] for t in found["themes"]]
        _spec["accent_ids"] = [a["id"] for a in found["accents"]]
    return _spec


def theme_ids() -> list:
    """The themes, in the picker's order."""
    return list(spec()["theme_ids"])


def accent_ids() -> list:
    """The accents, in the picker's order (the theme's own before them)."""
    return list(spec()["accent_ids"])


def theme_shown(theme) -> str:
    """The theme shown for an id kept: Midnight for none, or one this
    add-on doesn't know."""
    return theme if isinstance(theme, str) and theme in spec()["themes"] else MIDNIGHT


def accent_shown(accent) -> str:
    """The accent shown for an id kept: "" (the theme's own) for none, or
    one this add-on doesn't know."""
    return accent if isinstance(accent, str) and accent in spec()["accents"] else ""


def is_light(theme: str) -> bool:
    return spec()["themes"][theme_shown(theme)]["kind"] == "light"


def css_colors(theme: str, accent: str = "") -> dict:
    """The tokens of `theme` under `accent` ("" for its own), as the JSON
    writes them: a token takes the accent's color, from its set for the
    theme's kind, where the theme follows it, and the theme's own otherwise
    (colorOf in apps/web/src/theme/spec.ts)."""
    own = spec()["themes"][theme_shown(theme)]
    picked = spec()["accents"][accent][own["kind"]] if accent_shown(accent) else {}
    return {token: picked.get(token, color) if token in own["follows"] else color for token, color in own["colors"].items()}


RGB = re.compile(r"^rgb\(\s*(\d+)\s+(\d+)\s+(\d+)\s*/\s*([\d.]+)\s*\)$")


def kodi_color(css: str) -> str:
    """A color of the JSON's ("#0b0d10", "rgb(16 26 44 / 0.42)") as Kodi
    writes one: AARRGGBB."""
    if re.match(r"^#[0-9a-fA-F]{6}$", css):
        return "FF" + css[1:].upper()
    found = RGB.match(css)
    if not found:
        raise ValueError("a color the add-on can't read: %s" % css)
    r, g, b, a = found.groups()
    return "%02X%02X%02X%02X" % (round(float(a) * 255), int(r), int(g), int(b))


def faded(argb: str, opacity: float) -> str:
    """`argb` at `opacity` of its own strength."""
    alpha = round(int(argb[:2], 16) * opacity)
    return "%02X%s" % (alpha, argb[2:])


def palette(theme: str, accent: str = "") -> dict:
    """Every color Pley's window draws in `theme` under `accent`, by the
    name its property has: the tokens, then MADE and CONTROL."""
    colors = {token: kodi_color(css) for token, css in css_colors(theme, accent).items()}
    for name, token, opacity in MADE:
        colors[name] = faded(colors[token], opacity)
    colors[CONTROL[0]] = colors[CONTROL[1]]
    return colors


def backdrop(theme: str) -> str:
    """The picture behind `theme`'s pages ("" for none)."""
    theme = theme_shown(theme)
    return "backdrop-%s.png" % theme if theme in BACKDROPS else ""


def sidebar(theme: str) -> str:
    """The picture over `theme`'s open rail ("" for none)."""
    theme = theme_shown(theme)
    return "sidebar-%s.png" % theme if theme in SIDEBARS else ""


def apply(theme: str, accent: str = "") -> bool:
    """Draws Pley's window in `theme` under `accent`: whether that changed
    what it is drawn in."""
    theme, accent = theme_shown(theme), accent_shown(accent)
    key = "%s %s" % (theme, accent)
    colors = palette(theme, accent)
    # Home's properties outlive an update of the add-on, which may name
    # colors the one before didn't: those are set too.
    names = ",".join(sorted(colors))
    if _kodi().get_property(SHOWN) == key and _kodi().get_property(NAMES) == names:
        return False
    for name, value in colors.items():
        _kodi().set_property(COLOR % name, value)
    _kodi().set_property(NAMES, names)
    _kodi().set_property(BACKDROP, backdrop(theme))
    _kodi().set_property(SIDEBAR, sidebar(theme))
    _kodi().set_property(SHOWN, key)
    return True


def shown() -> tuple:
    """The theme and accent Pley's window is drawn in now."""
    theme, _, accent = (_kodi().get_property(SHOWN) or MIDNIGHT).partition(" ")
    return theme_shown(theme), accent_shown(accent)


def color(name: str) -> str:
    """The color named `name` (a token, or one of MADE) in what Pley's
    window is drawn in now, for words the add-on colors itself ([COLOR])."""
    return _kodi().get_property(COLOR % name) or palette(MIDNIGHT)[name]


# ----------------------------------------------------- profile colors

# A profile's avatar is drawn alike in every theme (docs/THEMES.md, "Profile
# colors"; packages/tv/test/fixtures/avatar.json): its color, else one of
# these picked from its name, with its initial in whichever ink reads best.
AVATAR_COLORS = ("FF38BDF8", "FFA78BFA", "FFF472B6", "FFFB923C", "FFFACC15", "FF4ADE80", "FF2DD4BF", "FFF87171")
INK_DARK, INK_LIGHT = "FF0B0D10", "FFFFFFFF"


def luminance(argb: str) -> float:
    """WCAG's relative luminance of a color."""

    def linear(c: float) -> float:
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

    r, g, b = (linear(int(argb[i : i + 2], 16) / 255) for i in (2, 4, 6))
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a: str, b: str) -> float:
    la, lb = sorted((luminance(a), luminance(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


def avatar(name, avatar_color) -> tuple:
    """A profile's circle without its picture: (its color, its initial,
    the initial's color)."""
    found = re.match(r"^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$", avatar_color or "") if isinstance(avatar_color, str) else None
    if found:
        digits = found.group(1)
        circle = "FF" + (digits if len(digits) == 6 else "".join(d * 2 for d in digits)).upper()
    else:
        h = 0
        for ch in name or "":
            h = (h * 31 + ord(ch)) % 2**32
        circle = AVATAR_COLORS[h % len(AVATAR_COLORS)]
    trimmed = (name or "").strip()
    initial = trimmed[:1].upper() if trimmed else "?"
    ink = INK_DARK if contrast(circle, INK_DARK) >= contrast(circle, INK_LIGHT) else INK_LIGHT
    return circle, initial, ink


# ------------------------------------------------------- the picks kept


def parse(kept: str) -> tuple:
    theme, _, accent = (kept or "").partition(" ")
    return theme_shown(theme), accent_shown(accent)


def pick_of(server: str, profile) -> tuple:
    """A profile's pick on this Kodi: Midnight in its own accent until it
    picks one here."""
    return parse(_kodi().remembered(PICK % (server or "", profile)))


def keep(server: str, profile, theme: str, accent: str) -> None:
    """Keeps a profile's pick, and shows it."""
    theme, accent = theme_shown(theme), accent_shown(accent)
    _kodi().remember(PICK % (server or "", profile), "%s %s" % (theme, accent))
    show(theme, accent)


def show(theme: str, accent: str = "") -> bool:
    """Draws the window in a pick, and keeps it as the one shown last."""
    theme, accent = theme_shown(theme), accent_shown(accent)
    _kodi().remember(LAST, "%s %s" % (theme, accent))
    return apply(theme, accent)


def show_profile(server: str, profile) -> bool:
    """Inside a profile: its pick."""
    return show(*pick_of(server, profile))


def show_outside() -> bool:
    """Outside a profile: Midnight in its own accent."""
    return show(MIDNIGHT, "")


def show_last() -> bool:
    """As Pley's window opens: the pick shown last, so a start straight
    into a profile is in its pick from the first frame."""
    return apply(*parse(_kodi().remembered(LAST)))
