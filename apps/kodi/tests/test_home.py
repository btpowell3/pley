"""Home and its banner: off by default, Home opens on its rows; turned on in
the settings, the titles it features take turns over the rows."""

import os
import sys
import unittest

import support  # noqa: F401
import xbmcaddon
import xbmcgui
from pley import layout as L
from pley import tiles, window
from test_window import FakeWindow

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import skin  # noqa: E402

LIBRARIES = [{"id": 1, "name": "Movies", "kind": "movies"}, {"id": 2, "name": "Shows", "kind": "shows"}, {"id": 3, "name": "Music", "kind": "music"}]


def movie(id_, watched=False, backdrop=True, library=1, kind="movie"):
    return {
        "id": id_,
        "kind": kind,
        "title": "Title %d" % id_,
        "library_id": library,
        "backdrop_url": "/api/items/%d/images/backdrop" % id_ if backdrop else None,
        "user_state": {"watched": watched},
    }


def show(id_, **kwargs):
    return movie(id_, library=2, kind="show", **kwargs)


def ids(picks):
    return [p["item"]["id"] for p in picks]


class FeaturedTest(unittest.TestCase):
    def test_the_newest_unwatched_a_library_at_a_time_then_my_list(self):
        rows = [
            {"key": "continue_watching", "items": [movie(90)]},
            {"key": "my_list", "items": [movie(50), movie(11, watched=True), show(51, backdrop=False), movie(10)]},
            {"key": "recently_added:1", "items": [movie(10), movie(11, watched=True), movie(12, backdrop=False), movie(13)]},
            {"key": "recently_added:2", "items": [show(20), {"id": 21, "kind": "episode", "backdrop_url": "/b"}, show(22)]},
            {"key": "recently_added:3", "items": [{"id": 30, "kind": "album", "backdrop_url": "/b"}]},
        ]
        picks = tiles.featured_of(rows)
        self.assertEqual(ids(picks), [10, 20, 13, 22, 50])
        self.assertEqual([p["from_list"] for p in picks], [False, False, False, False, True])
        # At most six.
        many = [{"key": "recently_added:1", "items": [movie(i) for i in range(100, 120)]}]
        self.assertEqual(ids(tiles.featured_of(many)), list(range(100, 106)))

    def test_everything_watched_features_the_newest_all_the_same(self):
        rows = [{"key": "recently_added:1", "items": [movie(10, watched=True), movie(11, watched=True)]}]
        self.assertEqual(ids(tiles.featured_of(rows)), [10, 11])
        self.assertEqual(tiles.featured_of([{"key": "recently_added:1", "items": [movie(10, backdrop=False)]}]), [])

    def test_every_third_is_a_top_rated_one_the_same_all_day(self):
        rows = [{"key": "recently_added:1", "items": [movie(i) for i in range(10, 16)]}]
        rated = [movie(i) for i in range(200, 210)] + [movie(10), movie(300, watched=True), movie(301, backdrop=False), movie(200)]
        picks = tiles.featured_of(rows, rated, day=20000)
        self.assertEqual([p["top_rated"] for p in picks], [False, False, True, False, False, True])
        # The first two are always the newest, and the newest keep their order.
        self.assertEqual(ids(picks)[:2], [10, 11])
        self.assertEqual([i for i in ids(picks) if i < 100], [10, 11, 12, 13])
        best = [i for i in ids(picks) if i >= 200]
        # Never one already featured, watched, without a backdrop, or twice.
        self.assertTrue(all(200 <= i < 210 for i in best))
        # The same all day; which ones hangs on the day alone, not on the others there.
        self.assertEqual(ids(tiles.featured_of(rows, rated, day=20000)), ids(picks))
        order = sorted(range(200, 210), key=lambda i: tiles.day_order(i, 20000))
        self.assertEqual(best, order[:2])
        fewer = [m for m in rated if m["id"] != order[0]]
        self.assertEqual([i for i in ids(tiles.featured_of(rows, fewer, day=20000)) if i >= 200], order[1:3])
        days = {tuple(i for i in ids(tiles.featured_of(rows, rated, day=d)) if i >= 200) for d in range(20000, 20010)}
        self.assertGreater(len(days), 1)

    def test_top_rated_fill_what_the_newest_leave(self):
        rated = [movie(i) for i in range(200, 210)]
        rows = [{"key": "recently_added:1", "items": [movie(10)]}]
        picks = tiles.featured_of(rows, rated, day=3)
        self.assertEqual(ids(picks)[0], 10)
        self.assertEqual([p["top_rated"] for p in picks], [False] + [True] * 5)
        self.assertEqual(len(tiles.featured_of([], rated, day=3)), 6)

    def test_the_day_order_mixes_as_splitmix64_does(self):
        # A Long's bits, compared signed as the Android app compares them.
        self.assertEqual(tiles.day_order(0, 0), 0)
        for i, day in ((1, 0), (7, 20000), (123456, 20500)):
            found = tiles.day_order(i, day)
            self.assertTrue(-(1 << 63) <= found < (1 << 63))
        self.assertNotEqual(tiles.day_order(1, 0), tiles.day_order(1, 1))

    def test_why_a_title_is_there(self):
        self.assertEqual(window.featured_label({"item": movie(1), "from_list": False, "top_rated": False}, LIBRARIES), "New in Movies")
        self.assertEqual(window.featured_label({"item": show(1), "from_list": False, "top_rated": True}, LIBRARIES), "Top rated in Shows")
        self.assertEqual(window.featured_label({"item": movie(1), "from_list": True, "top_rated": False}, LIBRARIES), "On your list")
        self.assertEqual(window.featured_label({"item": movie(1, library=9), "from_list": False, "top_rated": False}, LIBRARIES), "New")
        self.assertEqual(window.featured_label({"item": movie(1, library=9), "from_list": False, "top_rated": True}, LIBRARIES), "Top rated")


class Server:
    """GET answers by path, each path asked noted."""

    def __init__(self, answers):
        self.answers = answers
        self.asked = []
        self.posts = []

    def get(self, path, **query):
        self.asked.append(path)
        if path not in self.answers and path.startswith("/api/items/"):
            return {"id": int(path.rsplit("/", 1)[1])}
        return self.answers[path]

    def put(self, path, body=None):
        self.posts.append(("PUT", path))

    def delete(self, path):
        self.posts.append(("DELETE", path))


class Timers:
    """threading.Timer for window.py: kept, and fired by hand."""

    def __init__(self):
        self.made = []
        outer = self

        class Timer:
            def __init__(self, seconds, then):
                self.seconds, self.then, self.cancelled, self.daemon = seconds, then, False, False
                outer.made.append(self)

            def start(self):
                pass

            def cancel(self):
                self.cancelled = True

        self.Timer = Timer

    def running(self):
        return [t for t in self.made if not t.cancelled and not getattr(t, "fired", False)]

    def fire(self):
        """The one timer running, its time up."""
        (timer,) = self.running()
        timer.fired = True
        timer.then()


class BannerWindow(FakeWindow):
    def __init__(self):
        super().__init__()
        self.props = {}
        self.posted_work = []

    def setProperty(self, name, value):
        self.props[name] = value

    def getProperty(self, name):
        return self.props.get(name, "")

    def post(self, work):
        work()


HUBS = {
    "hubs": [
        {"key": "continue_watching", "title": "Continue Watching", "items": [dict(movie(90), kind="episode", backdrop_url=None, index=2, parent_index=1, grandparent_title="Driftline")]},
        {"key": "recently_added:1", "title": "Recently Added in Movies", "library_id": 1, "items": [movie(10), movie(11)]},
        {"key": "recently_added:2", "title": "Recently Added in Shows", "library_id": 2, "items": [show(20)]},
    ]
}
TOP_RATED = {
    "/api/libraries/1/hubs": {"hubs": [{"key": "recently_added:1", "items": []}, {"key": "top_rated:1", "items": [movie(200), movie(201)]}]},
    "/api/libraries/2/hubs": {"hubs": [{"key": "top_rated:2", "items": [show(202)]}]},
}


class HomeTest(unittest.TestCase):
    def setUp(self):
        self.timers = Timers()
        real = window.threading.Timer
        window.threading.Timer = self.timers.Timer
        self.addCleanup(setattr, window.threading, "Timer", real)
        self.addCleanup(xbmcaddon.settings.pop, "home_banner", None)
        self.addCleanup(setattr, xbmcgui, "current_dialog", 9999)

    def home(self, hubs=HUBS, answers=None, banner=False):
        xbmcaddon.settings["home_banner"] = banner
        win = BannerWindow()
        win.libraries = LIBRARIES
        win.window_id = xbmcgui.current_window
        win.session.client = Server(dict({"/api/hubs/home": hubs}, **(answers or {})))
        win.session.details, win.session.lock = {}, window.threading.Lock()
        self.later = []
        win.later = lambda work, then, failed=None: self.later.append((work, then))
        home = window.Home(win)
        win.screen = home
        home.load()
        home.show(False)
        return win, home

    def answer(self):
        """What the window asked for in the background, answered."""
        later, self.later = self.later, []
        for work, then in later:
            then(work())

    def test_off_home_opens_on_its_rows(self):
        win, home = self.home()
        self.assertIsNone(home.hero)
        self.assertFalse(win.made[L.HOME_HERO].visible)
        first = L.slot_list(L.HOME_ROWS, 0, "landscape")
        self.assertEqual(win.focused, first)
        self.assertEqual(home.first(), first)
        # The first row's header where a focused row's comes, under the info block about its first tile.
        self.assertEqual(win.made[L.slot(L.HOME_ROWS, 0)].position, (0, L.FOCUSED_ROW_Y))
        self.assertEqual(win.made[L.HOME_INFO_TITLE].label, "Driftline")
        self.assertEqual(win.props["pley.mode"], "rows")
        # Nothing featured is asked for: the first tile's details alone.
        self.answer()
        self.assertEqual(win.session.client.asked, ["/api/hubs/home", "/api/items/90"])
        self.assertEqual(self.timers.running(), [])
        # Up from the first row goes nowhere; Back goes to the rail.
        home.moved(first, window.UP)
        self.assertFalse(win.made[L.HOME_HERO].visible)
        self.assertEqual(win.props["pley.mode"], "rows")
        self.assertFalse(home.back())
        # Kodi's first focus, on the hidden hero's Play, changes nothing.
        home.focused(L.HOME_PLAY)
        self.assertEqual(win.props["pley.mode"], "rows")

    def test_on_the_banner_features_titles_and_turns(self):
        win, home = self.home(answers=TOP_RATED, banner=True)
        self.assertEqual(ids(home.featured), [10, 20, 11])
        self.assertTrue(win.made[L.HOME_HERO].visible)
        self.assertEqual(win.focused, L.HOME_PLAY)
        self.assertEqual(win.made[L.HOME_LABEL].label, "NEW IN MOVIES")
        self.assertEqual(win.made[L.HOME_TITLE].label, "Title 10")
        # Under its label, the buttons where they stay as it turns.
        self.assertEqual(win.made[L.HOME_TITLE].position, (L.GUTTER, L.HOME_FEATURED_TITLE_Y))
        self.assertEqual(win.made[L.HOME_BUTTONS_BOX].position, (L.GUTTER, L.HOME_FEATURED_BUTTONS_Y))
        # A movie goes on My List, where an episode is marked watched.
        self.assertTrue(win.made[L.button_box(L.HOME_ADD_TO_LIST)].visible)
        self.assertFalse(win.made[L.button_box(L.HOME_WATCHED)].visible)
        # A dash a title, the one on longer, ending at the same place.
        self.assertTrue(win.made[L.HOME_DASHES_BOX].visible)
        self.assertEqual([win.made[L.HOME_DASH_TRACK + i].width for i in range(3)], [L.DASH_LONG, L.DASH_SHORT, L.DASH_SHORT])
        self.assertFalse(win.made[L.HOME_DASH + 3].visible)
        last = win.made[L.HOME_DASH + 2].position[0] + L.DASH_SHORT
        self.assertEqual(last, L.DASHES_END)
        self.assertEqual(win.props["pley.dash.on"], "0")
        clock = win.props["pley.dash.clock"]
        self.assertEqual(len(self.timers.running()), 1)
        self.assertEqual(self.timers.running()[0].seconds, window.TURN)

        # Nine seconds with no key: the next title, focus back on Play.
        win.focused = L.HOME_INFO
        self.timers.fire()
        self.assertEqual(home.turn, 1)
        self.assertEqual(win.made[L.HOME_TITLE].label, "Title 20")
        self.assertEqual(win.made[L.HOME_LABEL].label, "NEW IN SHOWS")
        self.assertEqual(win.focused, L.HOME_PLAY)
        self.assertEqual(win.props["pley.dash.on"], "1")
        self.assertEqual([win.made[L.HOME_DASH_TRACK + i].width for i in range(3)], [L.DASH_SHORT, L.DASH_LONG, L.DASH_SHORT])
        self.assertNotEqual(win.props["pley.dash.clock"], clock)
        self.assertEqual(len(self.timers.running()), 1)

        # A key starts the time over, and the dash with it.
        timer, clock = self.timers.running()[0], win.props["pley.dash.clock"]
        home.pressed()
        self.assertTrue(timer.cancelled)
        self.assertNotEqual(win.props["pley.dash.clock"], clock)
        self.assertEqual(len(self.timers.running()), 1)

        # Under a dialog it waits, and turns once Home is seen again.
        xbmcgui.current_dialog = 10106
        self.timers.fire()
        self.assertEqual(home.turn, 1)
        xbmcgui.current_dialog = 9999
        self.timers.fire()
        self.assertEqual(home.turn, 2)

        # On the dashes, Left and Right turn round the ends, Select to the next; focus stays there.
        win.focused = L.HOME_DASHES
        home.moved(L.HOME_DASHES, window.RIGHT)
        self.assertEqual(home.turn, 0)
        home.moved(L.HOME_DASHES, window.LEFT)
        self.assertEqual(home.turn, 2)
        home.click(L.HOME_DASHES)
        self.assertEqual(home.turn, 0)
        self.assertEqual(win.focused, L.HOME_DASHES)

        # In the rows it doesn't turn; back on the hero it does again.
        rows = L.slot_list(L.HOME_ROWS, 1, "poster")
        win.focused = rows
        home.focused(rows)
        self.assertEqual(self.timers.running(), [])
        home.pressed()
        self.assertEqual(self.timers.running(), [])
        self.assertTrue(home.back())
        self.assertEqual(len(self.timers.running()), 1)

    def test_the_top_rated_come_after_and_the_title_on_stays(self):
        win, home = self.home(answers=TOP_RATED, banner=True)
        home.turn_by(1)
        self.assertEqual(home.hero["id"], 20)
        self.answer()
        asked = win.session.client.asked
        self.assertIn("/api/libraries/1/hubs", asked)
        self.assertIn("/api/libraries/2/hubs", asked)
        # Music has no Top Rated for the banner.
        self.assertNotIn("/api/libraries/3/hubs", asked)
        self.assertEqual([f["item"]["id"] for f in home.featured][:2], [10, 20])
        self.assertTrue(home.featured[2]["label"].startswith("Top rated in "))
        self.assertEqual(len(home.featured), 6)
        self.assertEqual(home.hero["id"], 20)
        self.assertEqual(win.props["pley.dash.on"], "1")
        self.assertTrue(win.made[L.HOME_DASH + 5].visible)
        # Kept for the next Home, which shows the mix at once.
        self.assertEqual(len(win.top_rated), 3)
        again = window.Home(win)
        win.screen = again
        again.load()
        self.assertEqual(len(again.featured), 6)

    def test_one_new_title_turns_once_the_top_rated_come(self):
        hubs = {"hubs": [{"key": "recently_added:1", "title": "New", "library_id": 1, "items": [movie(10)]}]}
        win, home = self.home(hubs=hubs, answers=TOP_RATED, banner=True)
        self.assertEqual(ids(home.featured), [10])
        self.assertFalse(win.made[L.HOME_DASHES_BOX].visible)
        self.assertEqual(self.timers.running(), [])
        self.answer()
        self.assertEqual(len(home.featured), 4)
        self.assertEqual(home.hero["id"], 10)
        self.assertTrue(win.made[L.HOME_DASHES_BOX].visible)
        self.assertEqual(len(self.timers.running()), 1)

    def test_with_nothing_to_feature_the_hero_is_what_to_watch_next(self):
        hubs = {"hubs": [HUBS["hubs"][0], {"key": "recently_added:1", "title": "New", "library_id": 1, "items": [movie(10, backdrop=False)]}]}
        win, home = self.home(hubs=hubs, banner=True)
        self.assertEqual(home.featured, [])
        self.assertEqual(home.hero["id"], 90)
        self.assertFalse(win.made[L.HOME_LABEL].visible)
        self.assertFalse(win.made[L.HOME_DASHES_BOX].visible)
        self.assertEqual(self.timers.running(), [])
        # An episode is marked watched.
        self.assertTrue(win.made[L.button_box(L.HOME_WATCHED)].visible)
        self.assertFalse(win.made[L.button_box(L.HOME_ADD_TO_LIST)].visible)

    def test_my_list_on_the_hero(self):
        win, home = self.home(banner=True, answers={"/api/items/10": dict(movie(10), in_watchlist=True)})
        win.session.details[10] = dict(movie(10), in_watchlist=True)
        home.draw_hero()
        self.assertTrue(win.made[L.button_box(L.HOME_IN_LIST)].visible)
        self.assertFalse(win.made[L.button_box(L.HOME_ADD_TO_LIST)].visible)
        changed = []
        win.changed = lambda: changed.append(1)
        home.click(L.HOME_IN_LIST)
        self.assertEqual(win.session.client.posts, [("DELETE", "/api/watchlist/10")])
        self.assertEqual(changed, [1])

    def test_turning_it_on_or_off_shows_at_once(self):
        win, home = self.home()
        self.assertIsNone(home.hero)
        # Turned on in the settings, which the rail's Settings opens: focus stays in the rail.
        win.focused = L.RAIL_SETTINGS
        xbmcaddon.settings["home_banner"] = True
        win.settings_changed()
        self.assertTrue(home.banner)
        self.assertEqual(home.hero["id"], 10)
        self.assertTrue(win.made[L.HOME_HERO].visible)
        self.assertEqual(win.props["pley.mode"], "hero")
        self.assertEqual(win.focused, L.RAIL_SETTINGS)
        # And off again.
        xbmcaddon.settings["home_banner"] = False
        win.settings_changed()
        self.assertIsNone(home.hero)
        self.assertFalse(win.made[L.HOME_HERO].visible)
        self.assertEqual(win.props["pley.mode"], "rows")
        self.assertEqual(win.focused, L.RAIL_SETTINGS)
        self.assertEqual(self.timers.running(), [])

    def test_a_home_under_another_page_follows_the_setting_when_it_shows_again(self):
        win, home = self.home()
        home.leave()
        xbmcaddon.settings["home_banner"] = True
        # Saved while an item's page covers Home: Home redraws as it comes back.
        win.screen = object()
        win.settings_changed()
        self.assertIsNone(home.hero)
        win.screen = home
        home.show(True)
        self.assertEqual(home.hero["id"], 10)
        self.assertEqual(win.focused, L.HOME_PLAY)


class SkinTest(unittest.TestCase):
    def test_the_hero_has_its_label_dashes_and_my_list(self):
        import xml.etree.ElementTree as ET

        root = ET.parse(os.path.join(skin.SKIN, L.WINDOW)).getroot()
        controls = {int(c.get("id")): c for c in root.iter("control") if c.get("id")}
        wanted = {L.HOME_LABEL, L.HOME_DASHES, L.HOME_DASHES_BOX, L.HOME_CHEVRON_LEFT, L.HOME_CHEVRON_RIGHT}
        for i in range(L.HOME_DASH_SLOTS):
            wanted |= {L.HOME_DASH + i, L.HOME_DASH_TRACK + i, L.HOME_DASH_TRACK_LIT + i}
        for button in (L.HOME_ADD_TO_LIST, L.HOME_IN_LIST):
            wanted |= {button, L.button_box(button)}
        self.assertEqual(sorted(wanted - set(controls)), [])
        # The dashes: Down to Play, and no neighbors to the sides, which turn the titles.
        dashes = controls[L.HOME_DASHES]
        self.assertEqual(dashes.findtext("ondown"), str(L.HOME_PLAY))
        self.assertIsNone(dashes.findtext("onleft"))
        self.assertIsNone(dashes.findtext("onright"))
        # Up from the hero's buttons reaches them.
        self.assertEqual(controls[L.HOME_BUTTONS].findtext("onup"), str(L.HOME_DASHES))
        self.assertEqual(controls[L.HOME_INFO].findtext("onup"), str(L.HOME_DASHES))
        # Each dash fills over the time a title stays, from either clock.
        for i in range(L.HOME_DASH_SLOTS):
            fills = [
                c for c in controls[L.HOME_DASH + i].iter("control")
                if "pley.dash.on),%d)" % i in (c.findtext("visible") or "")
            ]
            self.assertEqual(len(fills), 4)
            for fill in fills:
                grow = fill.find("animation")
                self.assertEqual((grow.text, grow.get("effect"), grow.get("time")), ("Visible", "zoom", str(int(window.TURN * 1000))))
        # The dashes fit their box beside the chevrons, six of them too.
        span = L.DASH_LONG + (L.HOME_DASH_SLOTS - 1) * (L.DASH_SHORT + L.DASH_GAP)
        self.assertGreaterEqual(L.DASHES_END - span - L.DASH_GAP - 2 * L.CHEVRON, 0)
        # Their middle is the label's.
        self.assertEqual(L.DASHES_BOX[1] + L.DASHES_BOX[3] // 2, L.HOME_LABEL_Y + 18)


if __name__ == "__main__":
    unittest.main()
