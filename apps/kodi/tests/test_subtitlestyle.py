"""Subtitle style: Kodi's own subtitle settings as Pley's choices, the page
that writes them, and where it opens from."""

import json
import os
import shutil
import struct
import tempfile
import unittest
import xml.etree.ElementTree as ET

import support  # noqa: F401
import xbmc
import xbmcaddon
from pley import i18n, kodi, plugin, subtitlestyle as style, themes
from pley import layout as L

HERE = os.path.dirname(os.path.abspath(__file__))
ADDON = os.path.join(HERE, "..", "plugin.video.pley")

# Kodi 21's own values, as a Kodi nobody has changed answers them.
KODI_DEFAULTS = {
    style.SIZE: 42,
    style.FONT_STYLE: 0,
    style.COLOR: "FFFFFFFF",
    style.OPACITY: 100,
    style.BORDER: 25,
    style.BORDER_COLOR: "FF000000",
    style.BACKGROUND: 0,
    style.BOX_COLOR: "FF000000",
    style.BOX_OPACITY: 80,
    style.SHADOW_COLOR: "FF000000",
    style.SHADOW_OPACITY: 100,
    style.SHADOW_SIZE: 15,
    style.MARGIN: 4.95,
    style.ALIGN: 2,
    style.OVERRIDE: 0,
}


def kodi_with(**changed):
    values = dict(KODI_DEFAULTS)
    for name, value in changed.items():
        values["subtitles." + name] = value
    return values


# The English line's picture is this wide.
ENGLISH = 1095


class ChoicesTest(unittest.TestCase):
    def test_an_untouched_kodi_reads_as_pleys_defaults(self):
        values = kodi_with()
        self.assertEqual(style.offered(values), ["size", "background", "position", "brightness"])
        # Kodi's 42 is Normal; no box, at the bottom, at full brightness.
        self.assertEqual([style.chosen(values, row) for row in style.ROWS], [1, 0, 0, 0])

    def test_sizes_are_pleys_ems_in_kodis_units(self):
        # Kodi's size is a line of DejaVu Sans (1.164 em) in 720ths of the
        # height: the ems are Android's 3.8, 4.8, 6 and 7.6 %.
        for size, share in zip(style.SIZES, (0.038, 0.048, 0.06, 0.076)):
            self.assertAlmostEqual(size / 720 / 1.164, share, delta=0.0015)
            self.assertEqual(size % 2, 0, "Kodi's step is 2")
            self.assertTrue(12 <= size <= 74, "Kodi's range")
        self.assertEqual(style.chosen(kodi_with(fontsize=28), "size"), 0)
        self.assertEqual(style.chosen(kodi_with(fontsize=74), "size"), 3)
        # Something Kodi never stores reads as Normal.
        self.assertEqual(style.chosen(kodi_with(fontsize="big"), "size"), 1)

    def test_a_choice_writes_only_what_it_changes(self):
        values = kodi_with()
        self.assertEqual(style.changes(values, "size", 2), {style.SIZE: 50})
        # Normal already stands for Kodi's 42, which is kept.
        self.assertEqual(style.changes(values, "size", 1), {})
        self.assertEqual(style.changes(kodi_with(fontsize=46), "size", 1), {style.SIZE: 40})

    def test_each_row_has_a_chip_for_each_choice(self):
        # No more: focus would go through a hidden one, and around.
        found = tuple(len(style.choice_words(row, str, str)) for row in style.ROWS)
        self.assertEqual(L.STYLE_CHOICES, found)

    def test_backgrounds(self):
        # Kodi's shadow is Pley's None, its square box a Dark box: kept as they are.
        self.assertEqual(style.chosen(kodi_with(backgroundtype=1), "background"), 0)
        self.assertEqual(style.chosen(kodi_with(backgroundtype=3), "background"), 1)
        self.assertEqual(style.changes(kodi_with(backgroundtype=1), "background", 0), {})
        self.assertEqual(style.changes(kodi_with(backgroundtype=3), "background", 1), {})
        self.assertEqual(style.changes(kodi_with(backgroundtype=1), "background", 1), {style.BACKGROUND: 2})
        self.assertEqual(style.changes(kodi_with(backgroundtype=3), "background", 0), {style.BACKGROUND: 0})

    def test_positions_raise_the_line_by_five_percent_of_the_height(self):
        for i, margin in enumerate(style.MARGINS):
            self.assertAlmostEqual((margin - style.MARGINS[0]) * style.MARGIN_PIXELS, i * 0.05 * 1080, delta=1.5)
            self.assertAlmostEqual(margin * 20, round(margin * 20), msg="Kodi's step is 0.05")
            self.assertEqual(style.chosen(kodi_with(marginvertical=margin, overridestyles=1), "position"), i)
        # A line Kodi keeps at the top is at none of them; a pick brings it
        # back to the foot.
        top = kodi_with(align=3, overridestyles=1)
        self.assertIsNone(style.chosen(top, "position"))
        self.assertEqual(style.changes(top, "position", 0), {style.MARGIN: 4.95, style.ALIGN: 2})
        self.assertEqual(style.chosen(kodi_with(align=1, marginvertical=12, overridestyles=3), "position"), 2)

    def test_a_position_has_kodi_place_webvtt_by_the_margin(self):
        # Pley's text subtitles reach Kodi as WebVTT, which Kodi keeps at the
        # foot unless it overrides their positions: they are at Bottom.
        raised = kodi_with(marginvertical=14.95)
        self.assertEqual(style.chosen(raised, "position"), 0)
        self.assertEqual(style.changes(kodi_with(), "position", 3), {style.MARGIN: 14.95, style.OVERRIDE: 1})
        self.assertEqual(style.changes(kodi_with(overridestyles=2), "position", 1), {style.MARGIN: 8.3, style.OVERRIDE: 3})
        self.assertEqual(style.changes(kodi_with(overridestyles=1), "position", 2), {style.MARGIN: 11.6})
        # Bottom needs no override, and leaves one as it is.
        self.assertEqual(style.changes(kodi_with(overridestyles=1, marginvertical=8.3), "position", 0), {style.MARGIN: 4.95})
        self.assertEqual(style.changes(kodi_with(), "position", 0), {})


class BrightnessTest(unittest.TestCase):
    def test_the_words_are_white_times_the_level(self):
        self.assertEqual([style.gray(level) for level in style.LEVELS], ["FFFFFFFF", "FFD9D9D9", "FFB3B3B3", "FF8C8C8C"])

    def test_it_round_trips_through_kodis_color(self):
        values = kodi_with()
        for i, level in enumerate(style.LEVELS):
            written = style.changes(values, "brightness", i)
            values.update(written)
            self.assertEqual(style.chosen(values, "brightness"), i)
            self.assertEqual(style.level_of(values[style.COLOR]), int(level * 255 + 0.5) / 255.0)
        # Back to 100 %: white again.
        values.update(style.changes(values, "brightness", 0))
        self.assertEqual(values[style.COLOR], "FFFFFFFF")

    def test_a_color_of_ones_own_keeps_its_hue_and_alpha(self):
        # Kodi's yellow at 85 %, and a see-through white dimmed.
        self.assertEqual(style.changes(kodi_with(colorpick="FFFFFF00"), "brightness", 1), {style.COLOR: "FFD9D900"})
        self.assertEqual(style.dimmed("80FFFFFF", 0.55), "808C8C8C")
        # Black words have no hue: dimmed, they are gray.
        self.assertEqual(style.dimmed("FF000000", 0.7), "FFB3B3B3")

    def test_unknown_values_fall_back(self):
        # The nearest level, and white for what isn't a color.
        self.assertEqual(style.chosen(kodi_with(colorpick="FFC0C0C0"), "brightness"), 2)
        self.assertEqual(style.chosen(kodi_with(colorpick="FF999999"), "brightness"), 3)
        self.assertEqual(style.chosen(kodi_with(colorpick="nonsense"), "brightness"), 0)
        self.assertEqual(style.argb("#ffffff"), "FFFFFFFF")
        self.assertEqual(style.argb(None), "FFFFFFFF")

    def test_the_line_is_drawn_in_it(self):
        look = style.preview(kodi_with(colorpick="FF8C8C8C"), ENGLISH)
        self.assertEqual(look["fill"], "FF8C8C8C")
        # The outline stays black; with Kodi's opacity the words see through.
        self.assertEqual(look["outline_color"], "FF000000")
        self.assertEqual(style.preview(kodi_with(opacity=50), ENGLISH)["fill"], "80FFFFFF")

    def test_its_words_in_each_language(self):
        profile = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, profile)
        xbmcaddon.settings["_profile"] = profile
        self.addCleanup(xbmcaddon.settings.pop, "_profile", None)
        self.addCleanup(xbmcaddon.settings.pop, "language", None)
        self.addCleanup(kodi.begin)
        kodi.begin()
        found = {}
        for language in ("en", "fr", "de", "pl", "zh-CN"):
            xbmcaddon.settings["language"] = language
            kodi.forget_language()
            found[language] = style.choice_words("brightness", kodi.text, style.percent)
        self.assertEqual(found["en"], ["100%", "85%", "70%", "55%"])
        self.assertEqual(found["fr"][1], "85 %")
        self.assertEqual(found["de"][1], "85 %")
        self.assertEqual(found["pl"][1], "85%")
        self.assertEqual(found["zh-CN"][3], "55%")


class PreviewTest(unittest.TestCase):
    """Where Kodi 21.3 draws the English line on a 1080-line screen, measured
    on its screenshots, whose foot is the stage's."""

    def look(self, **changed):
        return style.preview(kodi_with(**changed), ENGLISH)

    def test_the_line_is_as_big_and_as_high_as_kodi_draws_it(self):
        # Its foot 79 px up, as tall as the size in 720ths, centered.
        for size, width in ((32, 548), (42, 719), (50, 855), (64, 1095)):
            left, top, wide, tall = self.look(fontsize=size, overridestyles=1)["words"]
            self.assertAlmostEqual(wide, width, delta=1)
            self.assertAlmostEqual(tall, size * 1.5, delta=1)
            self.assertAlmostEqual(left + wide / 2, 960, delta=1)
            self.assertEqual(L.STYLE_STAGE - top - tall, 79)
        bottom, highest = (self.look(marginvertical=margin, overridestyles=1)["words"] for margin in (4.95, 14.95))
        self.assertEqual(bottom[1] - highest[1], 162)
        # By WebVTT's rules a little lower, whatever the margin.
        for margin in (4.95, 14.95):
            self.assertEqual(self.look(marginvertical=margin)["words"][1], bottom[1] + 4)

    def test_it_stays_on_the_stage(self):
        for kind in (0, 2, 3):
            tallest = self.look(fontsize=74, marginvertical=50, overridestyles=1, backgroundtype=kind)
            self.assertGreaterEqual((tallest["box"] or tallest["words"])[1], 0)
        # Huge at Highest has the room, box and all, in every language.
        for language in i18n.LANGUAGES:
            found = style.preview(kodi_with(fontsize=64, marginvertical=14.95, overridestyles=1, backgroundtype=2), style.sample(language)[1])
            self.assertGreater(found["box"][1], 40, language)
            self.assertGreater(found["box"][0], L.SAFE_X, language)
            self.assertEqual(L.STYLE_STAGE - found["words"][1] - found["words"][3], 241)

    def test_the_outline_is_as_thick_at_every_size(self):
        # Kodi's 25 % is 3.75 px, small words or big.
        for size in style.SIZES:
            steps = self.look(fontsize=size)["outline"]
            self.assertEqual((max(x for x, _ in steps), min(y for _, y in steps)), (4, -4))
        self.assertEqual(self.look(bordersize=0)["outline"], ())
        # A thick one is filled in, with the pictures there are.
        thick = self.look(bordersize=100, backgroundtype=1)
        self.assertEqual(max(thick["outline"]), (15, 0))
        self.assertIn((8, 0), thick["outline"])
        self.assertEqual((len(thick["outline"]), len(thick["shadow"])), (len(L.STYLE_OUTLINE), len(L.STYLE_SHADOW)))

    def test_a_box_takes_the_outlines_place(self):
        plain = self.look()
        self.assertEqual((plain["box"], plain["box_shadow"], plain["shadow"]), (None, None, ()))
        boxed = self.look(backgroundtype=2)
        self.assertEqual(boxed["outline"], ())
        self.assertEqual(boxed["box"], (597, 256, 726, 75))
        # However thick the outline it stands in for.
        self.assertEqual(self.look(backgroundtype=2, bordersize=100)["box"], boxed["box"])
        # At 80 %, over its shadow, as large as it, 2 px off.
        self.assertEqual((boxed["box_color"], boxed["shadow_color"]), ("CC000000", "FF000000"))
        self.assertEqual(boxed["box_shadow"], (599, 258, 726, 75))
        # Kodi hides what another setting puts out of use: its own values stand in.
        hidden = kodi_with(backgroundtype=2)
        for name in (style.BORDER, style.BOX_OPACITY, style.SHADOW_SIZE, style.SHADOW_OPACITY):
            hidden[name] = None
        self.assertEqual(style.preview(hidden, ENGLISH), boxed)
        # A square box keeps the outline and has no shadow.
        square = self.look(backgroundtype=3)
        self.assertEqual((square["outline"], square["box_shadow"]), (plain["outline"], None))
        self.assertEqual(square["box"], (593, 252, 734, 83))
        self.assertEqual(self.look(backgroundtype=3, bordersize=100)["box"], (582, 241, 756, 105))

    def test_kodis_shadow_and_bold(self):
        shadowed = self.look(backgroundtype=1)
        self.assertEqual(shadowed["shadow"], tuple((x + 2, y + 2) for x, y in shadowed["outline"]))
        self.assertEqual(self.look(backgroundtype=1, bordersize=0)["shadow"], ((2, 2),))
        self.assertFalse(self.look()["bold"])
        self.assertTrue(self.look(style=1)["bold"])


class SampleTest(unittest.TestCase):
    def test_each_languages_picture_is_of_its_words(self):
        with open(style.SAMPLE, encoding="utf-8") as f:
            made = json.load(f)
        self.assertEqual(set(made), set(i18n.LANGUAGES))
        for language, line in made.items():
            self.assertEqual(line["text"], i18n.Words(language).text(kodi.TEXT["subtitle_sample"]), "python apps/kodi/sample.py")
            name, width = style.sample(language)
            with open(os.path.join(ADDON, "resources", "skins", "default", "media", name), "rb") as f:
                self.assertEqual(struct.unpack(">II", f.read(24)[16:]), (width, L.STYLE_SAMPLE_HEIGHT), language)


class Control:
    def __init__(self):
        self.label = ""
        self.color = None
        self.visible = True
        self.position = None
        self.width = None
        self.height = None
        self.diffuse = None

    def setLabel(self, label, textColor=None, focusedColor=None):
        self.label = label
        self.color = textColor

    def setVisible(self, visible):
        self.visible = visible

    def setPosition(self, x, y):
        self.position = (x, y)

    def setWidth(self, width):
        self.width = width

    def setHeight(self, height):
        self.height = height

    def setColorDiffuse(self, color):
        self.diffuse = color


class Action:
    def __init__(self, code):
        self.code = code

    def getId(self):
        return self.code


class FakePage(style.Page):
    def __init__(self):
        super().__init__()
        self.made = {}
        self.focus = None
        self.closed = False

    def getControl(self, id_):
        return self.made.setdefault(id_, Control())

    def setFocusId(self, id_):
        self.focus = id_

    def getFocusId(self):
        return self.focus

    def close(self):
        self.closed = True


def chip(row, i):
    return L.style_chip(L.STYLE_ROWS.index(row), i)


class PageTest(unittest.TestCase):
    def setUp(self):
        self.addCleanup(xbmc.setting_values.clear)
        self.addCleanup(xbmc.settings_set.clear)
        self.addCleanup(kodi.clear_property, L.STYLE_PICTURE)
        xbmc.setting_values.update(KODI_DEFAULTS)

    def opened(self):
        page = FakePage()
        page.onInit()
        return page

    def test_it_opens_on_what_kodi_has(self):
        page = self.opened()
        # Focus on the size in use, Normal; each row's in use filled.
        self.assertEqual(page.focus, chip("size", 1)[1])
        for row, at in (("size", 1), ("background", 0), ("position", 0), ("brightness", 0)):
            _, name, fill, edge, *_ = chip(row, at)
            self.assertTrue(page.made[fill].visible, row)
            self.assertFalse(page.made[edge].visible, "the fill has no edge")
            self.assertEqual(page.made[name].color, themes.color("accent-fg"))
        _, name, fill, edge, *_ = chip("brightness", 1)
        self.assertEqual((page.made[fill].visible, page.made[edge].visible), (False, True))
        self.assertEqual((page.made[name].label, page.made[name].color), ("85%", themes.color("fg")))
        self.assertEqual(page.made[chip("brightness", 3)[5]].diffuse, "FF8C8C8C")
        self.assertEqual(kodi.get_property(L.STYLE_PICTURE), "sample-en.png")
        fill = page.made[L.STYLE_FILL]
        self.assertEqual((fill.visible, fill.diffuse, fill.position, fill.width, fill.height), (True, "FFFFFFFF", (601, 262), 718, 63))
        self.assertEqual(page.made[L.STYLE_OUTLINE[0]].position, (605, 262))
        self.assertEqual(page.made[L.STYLE_OUTLINE[0]].diffuse, "FF000000")
        for hidden in (L.STYLE_BOX, L.STYLE_BOX_SHADOW, L.STYLE_SHADOW[0], L.STYLE_BOLD):
            self.assertFalse(page.made[hidden].visible)
        self.assertEqual(xbmc.settings_set, [], "opening changes nothing")

    def test_a_pick_is_saved_in_kodi_and_the_page_stays(self):
        page = self.opened()
        for row, i in (("size", 2), ("background", 1), ("brightness", 3)):
            page.setFocusId(chip(row, i)[1])
            page.onClick(chip(row, i)[1])
        self.assertEqual(xbmc.settings_set, [(style.SIZE, 50), (style.BACKGROUND, 2), (style.COLOR, "FF8C8C8C")])
        self.assertFalse(page.closed)
        # The page shows what Kodi kept, the line too.
        self.assertTrue(page.made[chip("brightness", 3)[2]].visible)
        self.assertFalse(page.made[chip("brightness", 0)[2]].visible)
        self.assertEqual(page.made[L.STYLE_FILL].diffuse, "FF8C8C8C")
        self.assertTrue(page.made[L.STYLE_BOX].visible)
        self.assertFalse(page.made[L.STYLE_OUTLINE[0]].visible)
        # The one in use again changes nothing.
        page.onClick(chip("size", 2)[1])
        self.assertEqual(len(xbmc.settings_set), 3)

    def test_up_and_down_land_on_what_is_in_use(self):
        xbmc.setting_values.update({style.MARGIN: 11.6, style.OVERRIDE: 1})
        page = self.opened()
        page.setFocusId(chip("size", 3)[1])
        page.onAction(Action(style.DOWN))
        self.assertEqual(page.focus, chip("background", 0)[1])
        page.onAction(Action(style.DOWN))
        self.assertEqual(page.focus, chip("position", 2)[1])
        page.onAction(Action(style.UP))
        page.onAction(Action(style.UP))
        page.onAction(Action(style.UP))
        self.assertEqual(page.focus, chip("size", 1)[1])
        page.onAction(Action(92))
        self.assertTrue(page.closed)

    def test_a_first_position_opens_the_subtitles_playing_again(self):
        asked = []
        real = kodi.rpc

        shown = [True]

        def rpc(method, params):
            asked.append((method, params.get("subtitle")))
            if method == "Player.SetSubtitle":
                shown[0] = params["subtitle"] != "off"
            if method == "Player.GetProperties":
                return {"currentsubtitle": {"index": 2}, "subtitleenabled": shown[0]}
            return real(method, params)

        kodi.rpc = rpc
        self.addCleanup(setattr, kodi, "rpc", real)
        page = self.opened()
        page.onClick(chip("position", 1)[1])
        self.assertEqual(xbmc.settings_set, [(style.MARGIN, 8.3), (style.OVERRIDE, 1)])
        # Off and on again, at once: Kodi takes its Override styles.
        self.assertEqual([a for a in asked if a[0].startswith("Player.")], [
            ("Player.GetProperties", None), ("Player.SetSubtitle", "off"), ("Player.GetProperties", None), ("Player.SetSubtitle", 2),
        ])
        self.assertTrue(page.made[chip("position", 1)[2]].visible)
        # Another position needs nothing more.
        del asked[:]
        page.onClick(chip("position", 3)[1])
        self.assertEqual([a for a in asked if a[0].startswith("Player.")], [])

    def test_a_row_shows_only_where_kodi_has_its_setting(self):
        del xbmc.setting_values[style.COLOR]
        page = self.opened()
        self.assertEqual(page.rows, ["size", "background", "position"])
        self.assertFalse(page.made[L.style_row(3)[0]].visible)
        page.setFocusId(chip("position", 0)[1])
        page.onAction(Action(style.DOWN))
        self.assertEqual(page.focus, chip("position", 0)[1])


class EntriesTest(unittest.TestCase):
    def test_it_opens_from_the_add_ons_settings(self):
        root = ET.parse(os.path.join(ADDON, "resources", "settings.xml")).getroot()
        playback = root.find(".//category[@id='playback']")
        entries = [s.get("id") for s in playback.iter("setting")]
        # Under Audio and subtitles.
        self.assertEqual(entries[entries.index("tracks") + 1], "subtitle_style")
        found = playback.find(".//setting[@id='subtitle_style']")
        self.assertEqual(found.findtext("data"), "RunPlugin(plugin://plugin.video.pley/?route=subtitle_style)")
        self.assertIn("subtitle_style", plugin.ACTIONS)

    def test_the_route_opens_the_page(self):
        opened = []
        real = style.open_page
        style.open_page = lambda: opened.append(True)
        self.addCleanup(setattr, style, "open_page", real)
        plugin.Plugin.route_subtitle_style(object.__new__(plugin.Plugin))
        self.assertEqual(opened, [True])


if __name__ == "__main__":
    unittest.main()
