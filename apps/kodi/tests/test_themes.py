import json
import os
import re
import shutil
import tempfile
import unittest

import support  # noqa: F401
from pley import layout as L
from pley import themes, window
from test_window import Control, FakeWindow

ROOT = os.path.join(os.path.dirname(__file__), "..", "..", "..")
SPEC = os.path.join(ROOT, "packages", "themes", "themes.json")
AVATAR = os.path.join(ROOT, "packages", "tv", "test", "fixtures", "avatar.json")
MEDIA = os.path.join(os.path.dirname(__file__), "..", "plugin.video.pley", "resources", "skins", "default", "media")
SKIN = os.path.join(os.path.dirname(__file__), "..", "plugin.video.pley", "resources", "skins", "default", "1080i")


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def kodi(css):
    """The JSON's color as Kodi writes it, worked out here on its own."""
    if css.startswith("#"):
        return "FF" + css[1:].upper()
    r, g, b, a = re.match(r"rgb\((\d+) (\d+) (\d+) / ([\d.]+)\)", css).groups()
    return "%02X%02X%02X%02X" % (round(float(a) * 255), int(r), int(g), int(b))


class Kept(unittest.TestCase):
    """Each test with an empty data folder and no Home properties."""

    def setUp(self):
        self.folder = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.folder, True)
        settings = window.kodi.xbmcaddon.settings
        settings["_profile"] = self.folder
        self.addCleanup(settings.pop, "_profile", None)
        saved = dict(window.xbmcgui.Window.properties)
        window.xbmcgui.Window.properties.clear()
        self.addCleanup(lambda: (window.xbmcgui.Window.properties.clear(), window.xbmcgui.Window.properties.update(saved)))


class ColorsTest(unittest.TestCase):
    def test_the_add_on_carries_every_apps_themes(self):
        # apps/kodi/skin.py copies it; --check fails while the copy differs.
        self.assertEqual(json.loads(read(themes.SPEC)), json.loads(read(SPEC)))

    def test_every_theme_under_every_accent_is_the_files(self):
        spec = json.loads(read(SPEC))
        accents = {a["id"]: a for a in spec["accents"]}
        self.assertEqual(themes.theme_ids(), [t["id"] for t in spec["themes"]])
        self.assertEqual(themes.accent_ids(), [a["id"] for a in spec["accents"]])
        for theme in spec["themes"]:
            for accent in [""] + list(accents):
                picked = accents[accent][theme["kind"]] if accent else {}
                palette = themes.palette(theme["id"], accent)
                for token, css in theme["colors"].items():
                    want = picked.get(token, css) if token in theme["follows"] else css
                    self.assertEqual(palette[token], kodi(want), "%s under %s: %s" % (theme["id"], accent or "its own", token))

    def test_midnight_is_pleys_own(self):
        midnight = themes.palette("midnight")
        self.assertEqual((midnight["bg"], midnight["fg"], midnight["accent"], midnight["accent-fg"]), ("FF0B0D10", "FFE9EBEF", "FF38BDF8", "FF03131F"))
        # The colors made of them, as the Android TV app makes them.
        self.assertEqual(midnight["fg-85"], "D9E9EBEF")
        self.assertEqual(midnight["on-art"], "CC0B0D10")
        self.assertEqual(midnight["control"], midnight["subtle"])
        # A light theme's shade keeps its own strength, faded again.
        self.assertEqual(themes.palette("midday")["shade"], "6B101A2C")

    def test_an_id_it_doesnt_know_is_midnight_in_its_own_accent(self):
        self.assertEqual((themes.theme_shown("neon"), themes.theme_shown(None)), ("midnight", "midnight"))
        self.assertEqual((themes.accent_shown("teal"), themes.accent_shown(None)), ("", ""))
        self.assertEqual(themes.palette("neon", "teal"), themes.palette("midnight"))

    def test_every_color_the_windows_name_is_one_the_add_on_fills(self):
        names = set(themes.palette("midnight"))
        for path in (os.path.join(SKIN, L.WINDOW), os.path.join(SKIN, L.SIGNIN_WINDOW)):
            for name in re.findall(r"pley\.color\.([a-z0-9-]+)", read(path)):
                self.assertIn(name, names, path)

    def test_the_sign_in_window_is_midnights(self):
        # It shows outside a profile, whatever the profile picked.
        signin = read(os.path.join(SKIN, L.SIGNIN_WINDOW))
        self.assertNotIn("pley.color.", signin)
        self.assertIn("FF0B0D10", signin)

    def test_pleys_window_draws_only_the_themes_colors(self):
        # Only what sits on a picture keeps a color of its own: black.
        main = read(os.path.join(SKIN, L.WINDOW))
        fixed = set(re.findall(r'colordiffuse="([0-9A-Fa-f]{8})"', main)) | set(re.findall(r"color>([0-9A-Fa-f]{8})<", main))
        self.assertEqual(fixed, {"99000000"})

    def test_each_backdrop_is_a_picture_of_the_skins(self):
        pictures = sorted(name for name in os.listdir(MEDIA) if name.startswith(("backdrop-", "sidebar-")))
        self.assertEqual(pictures, sorted(["backdrop-%s.png" % t for t in themes.BACKDROPS] + ["sidebar-%s.png" % t for t in themes.SIDEBARS]))
        self.assertEqual((themes.backdrop("twilight"), themes.backdrop("midnight")), ("backdrop-twilight.png", ""))
        self.assertEqual((themes.sidebar("sunshine"), themes.sidebar("twilight")), ("sidebar-sunshine.png", ""))

    def test_a_profiles_avatar_is_its_own_in_every_theme(self):
        fixture = json.loads(read(AVATAR))
        self.assertEqual(themes.AVATAR_COLORS, tuple(kodi(c) for c in fixture["colors"]))
        self.assertEqual((themes.INK_DARK, themes.INK_LIGHT), (kodi(fixture["ink"]["dark"]), kodi(fixture["ink"]["light"])))
        for case in fixture["cases"]:
            self.assertEqual(themes.avatar(case["name"], case["avatar_color"]), (kodi(case["color"]), case["initial"], kodi(case["ink"])), case)


class PicksTest(Kept):
    def test_a_pick_is_kept_for_each_profile_of_each_server(self):
        themes.keep("server-a", 1, "twilight", "gold")
        themes.keep("server-b", 1, "midday", "")
        self.assertEqual(themes.pick_of("server-a", 1), ("twilight", "gold"))
        self.assertEqual(themes.pick_of("server-b", 1), ("midday", ""))
        # One that picked none here: Midnight in its own accent.
        self.assertEqual(themes.pick_of("server-a", 2), ("midnight", ""))

    def test_applying_fills_the_properties_the_windows_read(self):
        self.assertTrue(themes.apply("twilight", "mint"))
        get = window.kodi.get_property
        self.assertEqual(get("pley.color.accent"), themes.palette("twilight", "mint")["accent"])
        self.assertEqual(get("pley.color.bg"), "FF140E22")
        self.assertEqual((get(themes.BACKDROP), get(themes.SIDEBAR)), ("backdrop-twilight.png", ""))
        self.assertEqual(themes.shown(), ("twilight", "mint"))
        self.assertEqual(themes.color("bg"), "FF140E22")
        # The same again changes nothing.
        self.assertFalse(themes.apply("twilight", "mint"))

    def test_the_window_opens_in_the_pick_shown_last(self):
        themes.keep("server-a", 1, "sunshine", "")
        window.xbmcgui.Window.properties.clear()
        themes.show_last()
        self.assertEqual(themes.shown(), ("sunshine", ""))
        self.assertEqual(window.kodi.get_property(themes.SIDEBAR), "sidebar-sunshine.png")
        # Outside a profile, Midnight is shown, and is then the last.
        themes.show_outside()
        window.xbmcgui.Window.properties.clear()
        themes.show_last()
        self.assertEqual(themes.shown(), ("midnight", ""))

    def test_colors_an_update_adds_are_set_though_the_theme_is_the_same(self):
        themes.apply("twilight", "")
        window.xbmcgui.Window.properties.pop("pley.color.fg-30")
        window.xbmcgui.Window.properties[themes.NAMES] = "bg,fg"
        self.assertTrue(themes.apply("twilight", ""))
        self.assertEqual(window.kodi.get_property("pley.color.fg-30"), themes.palette("twilight")["fg-30"])

    def test_request_stages_keep_their_colors_in_kodis_lists(self):
        from pley import requests

        for color in (requests.AMBER, requests.BLUE, requests.GREEN, requests.RED, requests.GRAY):
            self.assertRegex(color, r"^[0-9A-F]{8}$")
            self.assertIn(requests.STAGE_TOKENS[color], themes.palette("midnight"))

    def test_before_anything_is_applied_its_colors_are_midnights(self):
        self.assertEqual(themes.color("fg"), "FFE9EBEF")


def signed_in(win, profile=7, server="server-a"):
    window.kodi.xbmcaddon.settings["server_id"] = server
    win.me = {"id": profile, "name": "Ida"}
    win.pick = themes.pick_of(*win.profile_key())


class WindowTest(Kept):
    def setUp(self):
        super().setUp()
        self.addCleanup(window.kodi.xbmcaddon.settings.pop, "server_id", None)

    def test_outside_a_profile_the_window_is_midnight(self):
        themes.keep("server-a", 7, "twilight", "gold")
        win = FakeWindow()
        signed_in(win)
        win.style(window.Notice(win, "", ""))
        self.assertEqual(themes.shown(), ("twilight", "gold"))
        # "Who's watching?": Midnight, and the pick again once inside.
        win.style(window.Profiles(win, []))
        self.assertEqual(themes.shown(), ("midnight", ""))
        win.style(window.Notice(win, "", ""))
        self.assertEqual(themes.shown(), ("twilight", "gold"))
        # Before the server said who is signed in.
        win.me = {}
        win.style(window.Notice(win, "", ""))
        self.assertEqual(themes.shown(), ("midnight", ""))

    def test_another_profile_shows_its_own_pick(self):
        themes.keep("server-a", 7, "twilight", "")
        themes.keep("server-a", 8, "midday", "violet")
        win = FakeWindow()
        signed_in(win, 7)
        win.style(window.Notice(win, "", ""))
        win.heard({"id": 8})
        win.me = {"id": 8}
        win.style(window.Notice(win, "", ""))
        self.assertEqual(themes.shown(), ("midday", "violet"))

    def test_a_page_drawn_in_another_theme_draws_again(self):
        win = FakeWindow()
        signed_in(win)
        drawn = []

        class Page(window.Screen):
            name = "notice"

            def show(self, filled):
                drawn.append(filled)

        page = Page(win)
        win.show(page)
        win.show(page, back=True)
        win.choose_style("twilight", "")
        win.show(page, back=True)
        self.assertEqual(drawn, [False, True, False])

    def appearance(self):
        win = FakeWindow()
        signed_in(win)
        page = window.Appearance(win)
        win.style(page)
        page.show(False)
        return win, page

    def test_appearance_lists_the_themes_as_previews_in_the_accent_shown(self):
        themes.keep("server-a", 7, "nightshade", "gold")
        win, page = self.appearance()
        cards = win.made[L.APPEARANCE_THEMES]
        self.assertEqual([c.label for c in cards.items], [window.T("theme_" + t) for t in themes.theme_ids()])
        self.assertEqual(cards.items[0].label2, "Lights off, popcorn on")
        # Each preview in the accent shown, as the page would be.
        twilight = cards.items[themes.theme_ids().index("twilight")]
        self.assertEqual(twilight.properties["c.accent"], themes.palette("twilight", "gold")["accent"])
        self.assertEqual(twilight.properties["glow"], "backdrop-twilight.png")
        # The one in use is marked and has focus.
        self.assertEqual([c.properties["picked"] for c in cards.items].index("1"), themes.theme_ids().index("nightshade"))
        self.assertEqual(cards.selected, themes.theme_ids().index("nightshade"))
        self.assertEqual(win.focused, L.APPEARANCE_THEMES)

    def test_the_accents_are_chips_as_wide_as_their_names(self):
        themes.keep("server-a", 7, "midnight", "violet")
        win, page = self.appearance()
        names = [win.made[L.accent_chip(i)[1]].label for i in range(L.APPEARANCE_CHIPS)]
        self.assertEqual(names, ["Default", "Sky", "Violet", "Miami", "Gold", "Mint", "Amber"])
        default, violet = L.accent_chip(0), L.accent_chip(2)
        self.assertGreater(win.made[default[0]].width, win.made[L.accent_chip(1)[0]].width)
        # Each swatch the accent it would give the theme shown; the one in use filled and checked.
        self.assertEqual(win.made[default[5]].diffuse, themes.palette("midnight")["accent"])
        self.assertEqual((win.made[violet[2]].visible, win.made[violet[5]].visible, win.made[violet[8]].visible), (True, False, True))
        self.assertEqual((win.made[default[2]].visible, win.made[default[5]].visible), (False, True))

    def test_down_and_up_land_on_what_is_in_use(self):
        themes.keep("server-a", 7, "moonlight", "mint")
        win, page = self.appearance()
        page.focused(L.accent_chip(0)[1])
        self.assertEqual(win.focused, L.accent_chip(1 + themes.accent_ids().index("mint"))[1])
        win.made[L.APPEARANCE_THEMES].selected = 0
        page.focused(L.APPEARANCE_THEMES)
        self.assertEqual(win.made[L.APPEARANCE_THEMES].selected, themes.theme_ids().index("moonlight"))

    def test_a_pick_shows_at_once_and_is_kept(self):
        win, page = self.appearance()
        cards = win.made[L.APPEARANCE_THEMES]
        cards.selected = themes.theme_ids().index("starlight")
        page.click(L.APPEARANCE_THEMES)
        self.assertEqual(themes.shown(), ("starlight", ""))
        self.assertEqual(themes.pick_of("server-a", 7), ("starlight", ""))
        self.assertEqual(window.kodi.get_property("pley.color.bg"), themes.palette("starlight")["bg"])
        # The page itself shows it, focus where it was.
        self.assertEqual(cards.items[cards.selected].properties["picked"], "1")
        self.assertEqual(win.focused, L.APPEARANCE_THEMES)
        page.click(L.accent_chip(1 + themes.accent_ids().index("amber"))[1])
        self.assertEqual(themes.pick_of("server-a", 7), ("starlight", "amber"))
        self.assertEqual(window.kodi.get_property("pley.color.accent"), themes.palette("starlight", "amber")["accent"])

    def test_the_profiles_menu_opens_appearance(self):
        win = FakeWindow()
        signed_in(win)
        win.screen = window.Notice(win, "", "")
        win.appearance()
        self.assertIsInstance(win.opened[0], window.Appearance)

    def test_appearance_from_the_settings_waits_for_whos_watching(self):
        win = FakeWindow()
        signed_in(win)
        monitor = window.Monitor(win)
        # Over "Who's watching?" as Kodi starts: not past its PIN, but once it is answered.
        win.screen = window.Profiles(win, [], gate=True)
        monitor.onNotification(window.kodi.ADDON_ID, "Other." + window.APPEARANCE, "")
        self.assertEqual(win.opened, [])
        self.assertEqual(win.first, "appearance")
        # Over a page of the profile's: at once.
        win.first = None
        win.screen = window.Notice(win, "", "")
        monitor.onNotification(window.kodi.ADDON_ID, "Other." + window.APPEARANCE, "")
        self.assertIsInstance(win.opened[0], window.Appearance)


class SkinTest(unittest.TestCase):
    def test_an_iconed_pill_is_a_cap_and_its_label_over_it(self):
        main = read(os.path.join(SKIN, L.WINDOW))
        # Play: the cap with its icon, then the button back over its last 40 px and the 20 between.
        found = re.search(r'<control type="button" id="%d">\s*<left>(-?\d+)</left>' % L.HOME_PLAY, main)
        self.assertEqual(int(found.group(1)), -60)
        self.assertIn("<visible>Control.IsVisible(%d)</visible>" % L.HOME_PLAY, main)

    def test_a_focused_button_is_the_accent_all_through(self):
        # Its picture is white: untinted, an iconed pill was the accent
        # under its icon and white under its word.
        focused = re.findall(r"<texturefocus([^>]*)>([^<]+)</texturefocus>", read(os.path.join(SKIN, L.WINDOW)))
        self.assertEqual({name for _, name in focused}, {"round12.png", "body.png"})
        for attributes, name in focused:
            self.assertIn('colordiffuse="%s"' % L.ACCENT, attributes, name)

    def test_the_pictures_have_no_color_of_their_own(self):
        # Tinted by Kodi: what had its colors drawn in is gone.
        for name in ("button-play-focus.png", "pill-play-focus.png", "chip-check.png", "tick.png", "field.png", "badge.png"):
            self.assertFalse(os.path.exists(os.path.join(MEDIA, name)), name)


if __name__ == "__main__":
    unittest.main()
