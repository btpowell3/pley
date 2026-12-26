"""Live TV's Recordings: the rows every app shows them in, Live TV with
recordings and without channels, Pley's window and Kodi's lists."""

import unittest
import urllib.parse
from unittest import mock

import support
import test_window
import xbmc
import xbmcgui
import xbmcplugin
from pley import api, events, kodi, livetv, plugin, recordings, window
from pley import layout as L

NOW = 20000


def made(id_, state, item_id, title, start, film, group, position_ms=0, watched=False, season=None, episode=None, subtitle=None):
    return {
        "id": id_, "state": state, "item_id": item_id, "title": title, "subtitle": subtitle, "season": season, "episode": episode,
        "start": start, "film": film, "group": group, "position_ms": position_ms, "watched": watched,
        "duration_ms": 1800000 if item_id is not None else None,
    }


# The cases of packages/tv/test/fixtures/recordings.json, which pins the
# rule in every app, ported as they are: the add-on doesn't read the
# repository's files as it runs.
CASES = [
    {
        "name": "only what plays: done, with an item; newest first; shows grouped, films apart",
        "recordings": [
            made(1, "done", 1001, "Quiz Night", 1000, False, "quiznight", watched=True, season=1, episode=1, subtitle="Pilot"),
            made(2, "done", 1002, "Quiz Night", 5000, False, "quiznight", position_ms=600000, season=1, episode=2),
            made(3, "done", 1003, "The Long Film", 3000, True, "thelongfilm"),
            made(4, "done", 1004, "Evening News", 4000, False, "eveningnews"),
            made(5, "recording", None, "Quiz Night", 9000, False, "quiznight", season=1, episode=3),
            made(6, "failed", None, "Old Film", 2000, True, "oldfilm"),
            made(7, "scheduled", None, "Morning Show", 6000, False, "morningshow"),
            made(8, "missing", 1008, "Lost Show", 500, False, "lostshow"),
        ],
        "out": {
            "recent": [2, 4, 3, 1],
            "shows": [
                {"group": "quiznight", "title": "Quiz Night", "count": 2, "unwatched": 1, "latest": 2, "episodes": [2, 1]},
                {"group": "eveningnews", "title": "Evening News", "count": 1, "unwatched": 1, "latest": 4, "episodes": [4]},
            ],
            "films": [3],
            "start_ms": {1: 0, 2: 600000, 3: 0, 4: 0},
            "empty": False,
        },
    },
    {
        "name": "nothing plays yet: under way, to come and failed recordings leave every row empty",
        "recordings": [
            made(5, "recording", None, "Quiz Night", 9000, False, "quiznight", season=1, episode=3),
            made(6, "failed", None, "Old Film", 2000, True, "oldfilm"),
            made(7, "scheduled", None, "Morning Show", 6000, False, "morningshow"),
        ],
        "out": {"recent": [], "shows": [], "films": [], "start_ms": {}, "empty": True},
    },
    {
        "name": "recently recorded shows the newest 20; the show has every episode",
        "recordings": [made(i, "done", 1000 + i, "Daily", 10000 + (i - 100) * 100, False, "daily") for i in range(100, 122)],
        "out": {
            "recent": list(range(121, 101, -1)),
            "shows": [{"group": "daily", "title": "Daily", "count": 22, "unwatched": 22, "latest": 121, "episodes": list(range(121, 99, -1))}],
            "films": [],
            "start_ms": {i: 0 for i in range(100, 122)},
            "empty": False,
        },
    },
    {
        "name": "the same start: the later id first; a show takes its newest recording's title",
        "recordings": [
            made(31, "done", 1031, "news at ten", 7000, False, "newsatten"),
            made(32, "done", 1032, "News at Ten", 7000, False, "newsatten", position_ms=5000, watched=True),
        ],
        "out": {
            "recent": [32, 31],
            "shows": [{"group": "newsatten", "title": "News at Ten", "count": 2, "unwatched": 1, "latest": 32, "episodes": [32, 31]}],
            "films": [],
            "start_ms": {31: 0, 32: 0},
            "empty": False,
        },
    },
]

# The fixture's "live" cases: when Live TV shows, its views, and what it opens on.
LIVE = [
    ({"available": True, "has_recordings": True}, True, ["guide", "channels", "recordings"], "kept"),
    ({"available": True, "has_recordings": False}, True, ["guide", "channels"], "kept"),
    ({"available": False, "has_recordings": True}, True, ["recordings"], "recordings"),
    ({"available": False, "has_recordings": False}, False, [], None),
]


class RuleTest(unittest.TestCase):
    def test_the_rows_as_every_app_has_them(self):
        self.assertEqual(recordings.RECENT, 20)
        for case in CASES:
            with self.subTest(case["name"]):
                found = recordings.rows(case["recordings"])
                out = case["out"]
                self.assertEqual([r["id"] for r in found["recent"]], out["recent"])
                self.assertEqual(
                    [dict(s, latest=s["latest"]["id"], episodes=[r["id"] for r in s["episodes"]]) for s in found["shows"]], out["shows"]
                )
                self.assertEqual([r["id"] for r in found["films"]], out["films"])
                self.assertEqual({r["id"]: recordings.start_ms(r) for r in case["recordings"] if recordings.plays(r)}, out["start_ms"])
                self.assertEqual(found["empty"], out["empty"])

    def test_when_live_tv_shows_and_what_it_opens(self):
        for summary, shown, views, opens in LIVE:
            with self.subTest(summary):
                self.assertEqual(livetv.shown(summary), shown)
                self.assertEqual(livetv.views(summary), views)
                self.assertEqual(livetv.opens(summary), opens)
                # What available says is as it was: channels to watch.
                self.assertEqual(livetv.available(summary), summary["available"])

    def test_the_summary_says_whether_there_are_recordings(self):
        class Server:
            def get(self, path):
                return {"available": False, "allowed": True, "channels": 0, "has_recordings": True, "something_new": 1}

        found = livetv.summary(Server())
        self.assertTrue(livetv.shown(found))
        self.assertFalse(livetv.available(found))
        # From a server before recordings: as before.
        self.assertFalse(livetv.shown({"available": False}))
        self.assertTrue(livetv.shown({"available": True}))
        self.assertFalse(livetv.shown({}))

    def test_the_list_is_read_leniently(self):
        class Server:
            def get(self, path):
                return [{"id": 1, "state": "done", "item_id": 9, "start": 1, "unknown": True}, "junk", {"no_id": 1}]

        found = recordings.fetch(Server())
        self.assertEqual([r["id"] for r in found], [1])
        self.assertEqual(recordings.rows(found)["shows"][0]["title"], "")

        class Odd:
            def get(self, path):
                return {"error": "not a list"}

        self.assertEqual(recordings.fetch(Odd()), [])

    def test_a_server_without_recordings_has_none(self):
        class Refusing:
            def __init__(self, status):
                self.status = status

            def get(self, path):
                raise api.ApiError(self.status, "not_found" if self.status == 404 else "internal", "no")

        self.assertEqual(recordings.fetch(Refusing(404)), [])
        with self.assertRaises(api.ApiError):
            recordings.fetch(Refusing(500))

    def test_what_a_tile_says(self):
        episode, film, plain = support.RECORDINGS[1], support.RECORDINGS[2], support.recording(9, "Morning", NOW - 100)
        self.assertEqual(recordings.line(episode, NOW), "S1 · E2 · Finals")
        self.assertEqual(recordings.line(dict(episode, season=None, episode=None), NOW), "Finals")
        # A season without an episode numbers nothing.
        self.assertEqual(recordings.line(dict(episode, episode=None), NOW), "Finals")
        self.assertEqual(recordings.line(dict(plain, season=2), NOW), "Today · %s · Pley News HD" % livetv.clock(plain["start"]))
        self.assertEqual(recordings.line(dict(plain, episode=4), NOW), "E4")
        self.assertEqual(recordings.line(film, NOW), "%s · %s · Cinema 1" % (livetv.day(film["start"], NOW), livetv.clock(film["start"])))
        # Two of one day are told apart by their time, on a show's page too,
        # which has the channel and the day of the others.
        later = dict(plain, start=plain["start"] + 720)
        self.assertEqual(recordings.line(plain, NOW), "Today · %s · Pley News HD" % livetv.clock(plain["start"]))
        self.assertEqual(recordings.aired(later, NOW), "Pley News HD · Today · %s" % livetv.clock(later["start"]))
        self.assertNotEqual(recordings.line(plain, NOW), recordings.line(later, NOW))
        self.assertEqual(recordings.aired(dict(plain, episode=4), NOW), "Pley News HD · Today")
        self.assertEqual(recordings.aired(dict(plain, subtitle="Finals"), NOW), "Pley News HD · Today")

    def test_the_event_refreshes_what_shows(self):
        self.assertIn("live_recordings_changed", events.CHANGES)


class Server:
    """The server, as far as the window asks it: Live TV's summary and
    recordings, and the lineup where `channels` says there are some."""

    def __init__(self, recordings=None, channels=False):
        self.recordings = list(support.RECORDINGS if recordings is None else recordings)
        self.channels = channels
        self.asked = []
        self.failing = None

    def get(self, path, **query):
        self.asked.append(path)
        if path == "/api/live/recordings" and self.failing:
            raise api.ApiError(500, "internal", self.failing)
        if path == "/api/live/recordings":
            return self.recordings
        if path == "/api/live/groups" and self.channels:
            return {"total": 1, "favorites": 0, "recent": 0, "groups": []}
        if path == "/api/live/browse" and self.channels:
            return {"total": 1, "offset": 0, "channels": [{"id": 1, "name": "Pley News HD", "number": "101", "favorite": False, "has_guide": False}]}
        raise AssertionError(path)


class WindowTest(unittest.TestCase):
    """Recordings in Pley's window."""

    def setUp(self):
        clock_patch = mock.patch("time.time", return_value=NOW)
        clock_patch.start()
        self.addCleanup(clock_patch.stop)
        del xbmc.played[:]
        self.win = test_window.FakeWindow()
        self.win.me = {"id": 3, "is_admin": False}
        self.win.live = {"available": False, "allowed": True, "has_recordings": True}
        self.win.libraries = [{"id": 1, "name": "Movies", "kind": "movies"}]
        self.server = Server()
        self.win.session.client = self.server
        self.prepared = []

        def prepare(client, base, item_id, start_ms, detail=None, restart=None, kind=None, given=None):
            self.prepared.append((item_id, start_ms, kind))
            return xbmcgui.ListItem(path=base + "/api/playback/s1/stream")

        patch = mock.patch.object(window.playback, "prepare", prepare)
        patch.start()
        self.addCleanup(patch.stop)

    def recordings_page(self):
        page = window.Recordings(self.win)
        page.load()
        self.win.screen = page
        page.show(False)
        return page

    def row(self, i):
        return self.win.made[L.slot_list(L.RECORDINGS_ROWS, i, "landscape")]

    def test_without_channels_live_tv_is_its_recordings_alone(self):
        live = window.Live(self.win)
        live.load()
        page = live.instead()
        self.assertIsInstance(page, window.Recordings)
        self.assertEqual((page.name, page.rail), ("recordings", "live"))
        # No guide, no channels: only the recordings were asked for.
        self.assertEqual(self.server.asked, ["/api/live/recordings"])
        self.assertEqual([s["title"] for s in page.model["shows"]], ["Quiz Night"])
        # Number keys do nothing there.
        page.number(1)
        self.assertEqual(self.win.toasts, [])
        # The rail has Live TV, and it opens them.
        self.win.setup_rail()
        self.assertTrue(self.win.made[L.rail_group(L.RAIL_LIVE)].visible)
        self.assertEqual(self.win.rail_entry("live"), L.RAIL_LIVE)

    def test_without_libraries_or_channels_home_is_the_recordings(self):
        self.win.libraries = []
        home = window.Home(self.win)
        home.model = []
        self.assertIsInstance(home.instead(), window.Recordings)

    def test_home_doesnt_say_nothing_is_recorded_when_the_server_goes(self):
        def away(path, **query):
            raise api.ApiError(0, "unreachable", "no answer")

        self.win.libraries = []
        self.server.get = away
        home = window.Home(self.win)
        home.model = []
        self.assertIsInstance(home.instead(), window.Notice)
        # Nor does Live TV itself: the window says it can't reach the server.
        live = window.Live(self.win)
        with self.assertRaises(api.ApiError):
            live.load()
        self.assertIsNone(live.alone)

    def test_with_channels_live_tv_opens_as_it_was_left_with_recordings_atop(self):
        self.win.live = {"available": True, "allowed": True, "has_recordings": True}
        self.server.channels = True
        stored = {}
        orig = (window.kodi.remember, window.kodi.remembered, window.kodi.setting)
        window.kodi.remember = lambda key, value: stored.update({key: value})
        window.kodi.remembered = lambda key, default: stored.get(key, default)
        window.kodi.setting = lambda name: "srv" if name == "server_id" else ""
        self.addCleanup(lambda: (setattr(window.kodi, "remember", orig[0]), setattr(window.kodi, "remembered", orig[1]), setattr(window.kodi, "setting", orig[2])))
        stored["live_tab/srv/3"] = "favorites"
        live = window.Live(self.win)
        self.win.later = lambda work, then, failed=None: then(work())
        live.load()
        self.assertIsNone(live.instead())
        self.assertEqual(live.category, ("all", None), "the kept category, where it still has channels")
        self.assertNotIn("/api/live/recordings", self.server.asked)
        self.win.screen = live
        live.show(False)
        entries = self.win.made[L.LIVE_CATEGORIES].items
        self.assertEqual([e.label for e in entries][:3], ["Recordings", "Search channels", "All channels"])
        # Chosen, Recordings opens over Live TV, and isn't what is kept.
        self.win.made[L.LIVE_CATEGORIES].selected = 0
        live.click(L.LIVE_CATEGORIES)
        self.assertIsInstance(self.win.opened[-1], window.Recordings)
        self.assertEqual(stored, {"live_tab/srv/3": "favorites"})
        self.assertEqual(live.category, ("all", None))
        # Focus resting on it changes nothing either.
        self.win.rest = lambda then: then()
        self.win.focused = L.LIVE_CATEGORIES
        live.moved(L.LIVE_CATEGORIES, window.DOWN)
        self.assertEqual(live.category, ("all", None))

    def live_page(self, has_recordings):
        """Live TV with a channel, showing."""
        self.win.live = {"available": True, "allowed": True, "has_recordings": has_recordings}
        self.server.channels = True
        live = window.Live(self.win)
        live.load()
        self.win.screen = live
        self.win.show(live)
        self.addCleanup(lambda: live.timer and live.timer.cancel())
        return live

    def changed(self, **live):
        """live_recordings_changed, as the service hands it to the window,
        the server's summary saying `live` from then on."""
        self.win.session.get = lambda path, **query: self.win.libraries
        self.win.session.details, self.win.session.lock = {}, window.threading.Lock()
        summary = dict(self.win.live, **live)
        with mock.patch.object(window.livetv, "summary", lambda client: summary):
            self.win.changed()

    def categories(self):
        made = self.win.made[L.LIVE_CATEGORIES]
        return [e.label for e in made.items], made.selected

    def test_the_category_comes_with_the_first_recording_and_goes_with_the_last(self):
        self.live_page(False)
        self.assertEqual(self.categories(), (["Search channels", "All channels"], 1))
        self.win.focused = L.LIVE_CATEGORIES
        self.changed(has_recordings=True)
        # Focus stays on All channels, one further down.
        self.assertEqual(self.categories(), (["Recordings", "Search channels", "All channels"], 2))
        self.changed(has_recordings=True)
        self.assertEqual(self.categories(), (["Recordings", "Search channels", "All channels"], 2))
        self.changed(has_recordings=False)
        self.assertEqual(self.categories(), (["Search channels", "All channels"], 1))
        # Gone from under focus: it goes to the category shown.
        self.changed(has_recordings=True)
        self.win.made[L.LIVE_CATEGORIES].selected = 0
        self.changed(has_recordings=False)
        self.assertEqual(self.categories(), (["Search channels", "All channels"], 1))
        self.assertEqual(self.win.focused, L.LIVE_CATEGORIES)

    def over_live(self):
        """Recordings opened from Live TV's categories, showing."""
        live = self.live_page(True)
        self.win.focused = L.LIVE_CATEGORIES
        self.win.made[L.LIVE_CATEGORIES].selected = 0
        live.leave()
        self.win.stack = [live]
        page = window.Recordings(self.win)
        page.load()
        self.win.screen = page
        self.win.show(page)
        return live, page

    def test_the_last_recording_gone_recordings_gives_way_to_the_channels(self):
        live, _ = self.over_live()
        self.server.recordings = []
        self.changed(has_recordings=False)
        self.assertIs(self.win.screen, live)
        self.assertEqual(self.win.stack, [])
        self.assertEqual(self.categories(), (["Search channels", "All channels"], 1))
        self.assertEqual(self.win.focused, L.LIVE_CATEGORIES)

    def test_a_shows_page_gives_way_too(self):
        live, page = self.over_live()
        self.win.later = lambda work, then, failed=None: test_window.at_once(work, then, failed)
        page.leave()
        show = window.RecordedShow(self.win, page.model["shows"][0])
        show.load()
        self.win.stack, self.win.screen = [live, page], show
        self.win.show(show)
        self.server.recordings = []
        self.changed(has_recordings=False)
        self.assertIs(self.win.screen, live)
        self.assertEqual(self.win.stack, [])
        self.assertEqual(self.win.focused, L.LIVE_CATEGORIES)

    def test_under_another_page_recordings_goes_from_the_way_back(self):
        live, page = self.over_live()
        page.leave()
        over = window.Notice(self.win, "Something else", "")
        self.win.stack, self.win.screen = [live, page], over
        self.win.show(over)
        self.changed(has_recordings=False)
        self.assertIs(self.win.screen, over)
        self.assertEqual(self.win.stack, [live])
        # Back: Live TV, without the category.
        self.win.back()
        self.assertIs(self.win.screen, live)
        self.assertEqual(self.categories(), (["Search channels", "All channels"], 1))

    def test_someone_in_the_rail_stays_there_as_recordings_goes(self):
        live, _ = self.over_live()
        self.win.focused = L.RAIL_LIVE
        self.changed(has_recordings=False)
        self.assertIs(self.win.screen, live)
        self.assertEqual(self.win.focused, L.RAIL_LIVE)

    def test_recordings_none_of_which_plays_yet_keeps_its_page(self):
        _, page = self.over_live()
        self.server.recordings = [support.RECORDINGS[0]]
        self.changed(has_recordings=True)
        self.assertIs(self.win.screen, page)
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_TITLE].label, "Nothing recorded yet")

    def test_without_channels_the_last_recording_gone_there_are_no_channels(self):
        page = self.recordings_page()
        self.server.recordings = []
        self.changed(has_recordings=False)
        self.assertIsInstance(self.win.screen, window.Notice)
        self.assertEqual(self.win.made[L.NOTICE_TITLE].label, "No channels yet")
        self.assertEqual(self.win.stack, [])
        self.assertFalse(self.win.made[L.SCREENS[page.name]].visible)

    def test_without_channels_a_shows_page_gives_way_to_the_same(self):
        page = self.recordings_page()
        page.leave()
        show = window.RecordedShow(self.win, page.model["shows"][0])
        show.load()
        self.win.stack, self.win.screen = [page], show
        self.win.show(show)
        self.server.recordings = []
        self.changed(has_recordings=False)
        self.assertIsInstance(self.win.screen, window.Notice)
        self.assertEqual(self.win.made[L.NOTICE_TITLE].label, "No channels yet")
        self.assertEqual(self.win.stack, [])

    def test_the_channels_gone_recordings_take_their_place(self):
        live = self.live_page(True)
        self.win.focused = L.LIVE_LIST
        self.server.channels = False
        self.changed(available=False)
        page = self.win.screen
        self.assertIsInstance(page, window.Recordings)
        self.assertEqual(self.win.stack, [])
        self.assertFalse(self.win.made[L.SCREENS[live.name]].visible)
        self.assertEqual(len(self.row(0).items), 3)
        self.assertEqual(self.win.focused, L.slot_list(L.RECORDINGS_ROWS, 0, "landscape"))
        self.assertIsNone(live.timer)
        # The channels back: Recordings stays, as in every app.
        self.server.channels = True
        self.changed(available=True)
        self.assertIs(self.win.screen, page)

    def test_the_channels_gone_from_under_recordings(self):
        _, page = self.over_live()
        self.server.channels = False
        self.changed(available=False)
        self.assertIs(self.win.screen, page)
        self.assertEqual(self.win.stack, [])

    def test_the_channels_gone_under_another_page(self):
        live = self.live_page(True)
        live.leave()
        over = window.Notice(self.win, "Something else", "")
        self.win.stack, self.win.screen = [live], over
        self.win.show(over)
        self.server.channels = False
        self.changed(available=False)
        self.assertIs(self.win.screen, over)
        # Back: the recordings, which weren't drawn yet.
        self.win.back()
        self.assertIsInstance(self.win.screen, window.Recordings)
        self.assertEqual(len(self.row(0).items), 3)

    def test_someone_in_the_rail_stays_there_as_the_channels_go(self):
        self.live_page(True)
        self.win.focused = L.RAIL_LIVE
        self.server.channels = False
        self.changed(available=False)
        self.assertIsInstance(self.win.screen, window.Recordings)
        self.assertEqual(self.win.focused, L.RAIL_LIVE)

    def test_the_server_away_as_the_channels_go_the_page_stays(self):
        live = self.live_page(True)
        with mock.patch.object(self.server, "get", side_effect=api.ApiError(0, "unreachable", "no answer")):
            self.changed(available=False)
        self.assertIs(self.win.screen, live)

    def test_the_rows_and_their_tiles(self):
        self.recordings_page()
        self.assertEqual(self.win.made[L.RECORDINGS_TITLE].label, "Recordings")
        self.assertEqual([self.win.made[L.slot_header(L.RECORDINGS_ROWS, i)].label for i in range(3)], ["Recently recorded", "Shows", "Films"])
        recent = self.row(0).items
        self.assertEqual([(t.label, t.label2) for t in recent], [
            ("Quiz Night", "S1 · E2 · Finals"),
            ("The Long Film", "%s · %s · Cinema 1" % (livetv.day(3000, NOW), livetv.clock(3000))),
            ("Quiz Night", "S1 · E1 · Pilot"),
        ])
        self.assertEqual(recent[0].art["tile"], test_window.BASE + "/api/items/1002/images/thumb?w=480")
        # Stopped part way: the progress bar; watched: the tick.
        self.assertEqual(recent[0].video.values["setResumePoint"], (600.0, 1800.0))
        self.assertNotIn("state", recent[0].properties)
        self.assertEqual(recent[2].properties["state"], "watched")
        self.assertNotIn("setResumePoint", recent[2].video.values)
        self.assertEqual(recent[1].properties["mark"], "mark-movies.png")
        show = self.row(1).items[0]
        self.assertEqual((show.label, show.label2), ("Quiz Night", "2 episodes"))
        self.assertEqual((show.properties["count"], show.properties["countsize"]), ("1", "1"))
        self.assertNotIn("state", show.properties)
        self.assertEqual(show.art["tile"], test_window.BASE + "/api/items/1002/images/thumb?w=480")
        self.assertEqual([t.label for t in self.row(2).items], ["The Long Film"])
        self.assertEqual(self.win.focused, L.slot_list(L.RECORDINGS_ROWS, 0, "landscape"))
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_TITLE].label, "")
        self.assertFalse(self.win.made[L.RECORDINGS_RETRY].visible)

    def test_a_show_watched_whole_has_the_tick(self):
        self.server.recordings = [dict(r, watched=True) for r in support.RECORDINGS]
        self.recordings_page()
        show = self.row(1).items[0]
        self.assertEqual(show.properties["state"], "watched")
        self.assertNotIn("count", show.properties)

    def test_an_empty_row_isnt_drawn(self):
        self.server.recordings = [r for r in support.RECORDINGS if not r["film"]]
        self.recordings_page()
        self.assertEqual([self.win.made[L.slot_header(L.RECORDINGS_ROWS, i)].label for i in range(2)], ["Recently recorded", "Shows"])
        self.assertFalse(self.win.made[L.slot(L.RECORDINGS_ROWS, 2)].visible)

    def test_a_recording_plays_from_where_it_was_stopped_never_its_page(self):
        self.recordings_page()
        list_id = L.slot_list(L.RECORDINGS_ROWS, 0, "landscape")
        self.win.made[list_id].selected = 0
        window.Recordings.click(self.win.screen, list_id)
        self.assertEqual(self.prepared, [(1002, 600000, "movie")])
        path, li, _ = xbmc.played[-1]
        self.assertEqual(path, test_window.BASE + "/api/playback/s1/stream")
        self.assertEqual(li.properties["StartOffset"], "600.000")
        # A watched one plays from its start.
        self.win.made[list_id].selected = 2
        self.win.screen.click(list_id)
        self.assertEqual(self.prepared[-1], (1001, 0, "movie"))
        self.assertNotIn("StartOffset", xbmc.played[-1][1].properties)
        # Nothing was opened, and no item page asked for.
        self.assertEqual(self.win.opened, [])
        self.assertFalse([p for p in self.server.asked if p.startswith("/api/items/")])

    def test_a_show_opens_its_episodes_newest_first(self):
        self.recordings_page()
        list_id = L.slot_list(L.RECORDINGS_ROWS, 1, "landscape")
        self.win.made[list_id].selected = 0
        self.win.screen.click(list_id)
        show = self.win.opened[-1]
        self.assertIsInstance(show, window.RecordedShow)
        self.assertEqual(show.rail, "live")
        show.load()
        show.show(False)
        self.assertEqual(self.win.made[L.GRID_TITLE].label, "Quiz Night")
        self.assertEqual(self.win.made[L.GRID_SUBTITLE].label, "2 episodes")
        grid = L.grid_list(L.GRID_LISTS, "wide")
        tiles = self.win.made[grid].items
        self.assertEqual([(t.label, t.label2) for t in tiles], [
            ("S1 · E2 · Finals", "Pley News HD · %s" % livetv.day(5000, NOW)),
            ("S1 · E1 · Pilot", "Pley News HD · %s" % livetv.day(1000, NOW)),
        ])
        self.assertEqual(self.win.focused, grid)
        # One chosen plays.
        self.win.made[grid].selected = 1
        show.click(grid)
        self.assertEqual(self.prepared, [(1001, 0, "movie")])

    def show_page(self):
        """Quiz Night's page over Recordings, focus on its older episode."""
        self.win.later = lambda work, then, failed=None: test_window.at_once(work, then, failed)
        page = self.recordings_page()
        self.win.show(page)
        page.leave()
        show = window.RecordedShow(self.win, page.model["shows"][0])
        show.load()
        self.win.stack, self.win.screen = [page], show
        self.win.show(show)
        self.win.made[L.grid_list(L.GRID_LISTS, "wide")].selected = 1
        return page, show

    def test_a_shows_page_closes_with_its_last_recording(self):
        page, show = self.show_page()
        # One deleted (on the web): focus stays in its place, or on the last.
        self.server.recordings = [r for r in support.RECORDINGS if r["id"] != 1]
        self.changed()
        grid = L.grid_list(L.GRID_LISTS, "wide")
        self.assertIs(self.win.screen, show)
        self.assertEqual((self.win.focused, self.win.made[grid].selected), (grid, 0))
        # The list not answering leaves the page as it is.
        self.server.failing = "database is locked"
        self.changed()
        self.assertIs(self.win.screen, show)
        self.server.failing = None
        # The last one deleted: Recordings, with what else there is.
        self.server.recordings = [support.RECORDINGS[2]]
        self.changed()
        self.assertIs(self.win.screen, page)
        self.assertEqual(self.win.stack, [])
        self.assertEqual([t.label for t in self.row(0).items], ["The Long Film"])
        self.assertEqual(self.win.focused, L.slot_list(L.RECORDINGS_ROWS, 0, "landscape"))

    def test_a_show_deleted_as_it_opens_goes_back_to_recordings(self):
        page, _ = self.show_page()
        gone = window.RecordedShow(self.win, {"group": "gone", "title": "Late Show", "count": 1})
        self.win.stack, self.win.screen = [], page
        window.Window.open(self.win, gone)
        self.assertIs(self.win.screen, page)
        self.assertEqual(self.win.stack, [])

    def test_someone_in_the_rail_stays_there_as_a_shows_page_closes(self):
        page, _ = self.show_page()
        self.win.focused = L.RAIL_HOME
        self.server.recordings = [support.RECORDINGS[2]]
        self.changed()
        self.assertIs(self.win.screen, page)
        self.assertEqual(self.win.focused, L.RAIL_HOME)

    def test_the_event_reloads_the_page_focus_kept(self):
        page = self.recordings_page()
        list_id = L.slot_list(L.RECORDINGS_ROWS, 0, "landscape")
        self.win.focused = list_id
        self.win.made[list_id].selected = 1
        asked = len(self.server.asked)
        self.server.recordings = [support.recording(40, "Late Show", 9500)] + support.RECORDINGS

        class Summary:
            def get(inner, path, **query):
                if path == "/api/libraries":
                    return self.win.libraries
                return dict(self.win.live)

        # live_recordings_changed, as the service hands it to the window.
        self.win.session.get = Summary().get
        self.win.session.details, self.win.session.lock = {}, window.threading.Lock()
        with mock.patch.object(window.livetv, "summary", lambda client: dict(self.win.live)):
            self.win.changed()
        self.assertGreater(len(self.server.asked), asked)
        self.assertEqual([t.label for t in self.row(0).items][:2], ["Late Show", "Quiz Night"])
        # On The Long Film as before, one place further with Late Show before it.
        self.assertEqual((self.win.focused, self.win.made[list_id].selected), (list_id, 2))
        self.assertIs(self.win.screen, page)

    def test_focus_stays_on_its_recording_or_goes_to_its_neighbor(self):
        page = self.recordings_page()
        recent, shows = (L.slot_list(L.RECORDINGS_ROWS, i, "landscape") for i in (0, 1))
        # A show is kept by its group, as its newest recording changes.
        self.server.recordings = [support.recording(40, "Late Show", 9500), support.recording(41, "Quiz Night", 9000)] + support.RECORDINGS
        self.win.focused = shows
        self.win.made[shows].selected = 0
        page.refresh()
        self.assertEqual([t.label for t in self.row(1).items], ["Late Show", "Quiz Night"])
        self.assertEqual((self.win.focused, self.win.made[shows].selected), (shows, 1))
        # The last recording went: the one now last.
        self.win.focused = recent
        self.win.made[recent].selected = len(self.row(0).items) - 1
        self.server.recordings = [r for r in self.server.recordings if r["id"] != 1]
        page.refresh()
        self.assertEqual((self.win.focused, self.win.made[recent].selected), (recent, len(self.row(0).items) - 1))

    def test_a_shows_page_keeps_focus_on_its_episode(self):
        show = window.RecordedShow(self.win, recordings.rows(support.RECORDINGS)["shows"][0])
        show.load()
        show.show(False)
        grid = L.grid_list(L.GRID_LISTS, "wide")
        self.win.made[grid].selected = 1
        self.server.recordings = [support.recording(41, "Quiz Night", 9000, season=1, episode=4)] + support.RECORDINGS
        show.refresh()
        self.assertEqual([t.label for t in self.win.made[grid].items], ["S1 · E4", "S1 · E2 · Finals", "S1 · E1 · Pilot"])
        self.assertEqual((self.win.focused, self.win.made[grid].selected), (grid, 2))

    def test_back_from_a_show_reads_the_recordings_again(self):
        self.win.later = lambda work, then, failed=None: test_window.at_once(work, then, failed)
        page = self.recordings_page()
        recent, shows = (L.slot_list(L.RECORDINGS_ROWS, i, "landscape") for i in (0, 1))
        self.win.focused = shows
        page.leave()
        # Its first episode was watched there, part way.
        self.server.recordings = [dict(r, position_ms=900000) if r["id"] == 2 else r for r in support.RECORDINGS]
        page.show(True)
        self.assertEqual(self.win.focused, shows)
        self.win.made[recent].selected = 0
        page.click(recent)
        self.assertEqual(self.prepared, [(1002, 900000, "movie")])
        # The server doesn't answer, or fails: the rows stay as they were.
        for failure in (api.ApiError(0, "unreachable", "no answer"), api.ApiError(500, "internal", "database is locked")):
            with mock.patch.object(self.server, "get", side_effect=failure):
                page.show(True)
            self.assertEqual(len(self.row(0).items), 3)
            self.assertEqual(self.win.focused, shows)
            self.assertFalse(self.win.made[L.RECORDINGS_RETRY].visible)

    def test_an_answer_from_before_the_last_change_is_left_out(self):
        page = self.recordings_page()
        answers = []
        self.win.later = lambda work, then, failed=None: answers.append((work(), then))
        page.leave()
        page.show(True)
        # They change before the answer comes.
        self.server.recordings = [support.recording(40, "Late Show", 9500)]
        page.refresh()
        found, then = answers.pop()
        then(found)
        self.assertEqual([t.label for t in self.row(0).items], ["Late Show"])

    def test_a_failure_keeps_the_rows_listed(self):
        page = self.recordings_page()
        self.server.failing = "database is locked"
        page.refresh()
        self.assertEqual(len(self.row(0).items), 3)
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_TITLE].label, "")
        self.assertFalse(self.win.made[L.RECORDINGS_RETRY].visible)

    def test_nothing_recorded_yet(self):
        self.server.recordings = [support.RECORDINGS[0], support.RECORDINGS[4]]
        self.win.setup_rail()
        self.recordings_page()
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_TITLE].label, "Nothing recorded yet")
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_BODY].label, "Programs recorded from the guide in Pley's web app show here.")
        self.assertFalse(self.win.made[L.RECORDINGS_RETRY].visible)
        self.assertFalse(self.win.made[L.slot(L.RECORDINGS_ROWS, 0)].visible)
        self.assertEqual(self.win.focused, L.RAIL_LIVE)

    def test_a_list_that_didnt_load_says_so_with_try_again(self):
        self.server.failing = "database is locked"
        page = self.recordings_page()
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_TITLE].label, "The recordings didn't load")
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_BODY].label, "database is locked")
        self.assertTrue(self.win.made[L.RECORDINGS_RETRY].visible)
        self.assertEqual(self.win.made[L.RECORDINGS_RETRY].label, "Try again")
        self.assertEqual(self.win.focused, L.RECORDINGS_RETRY)
        # Try again with the server gone: it is said, and the button stays.
        with mock.patch.object(self.server, "get", side_effect=api.ApiError(0, "unreachable", "no answer")):
            page.click(L.RECORDINGS_RETRY)
        self.assertEqual(len(self.win.toasts), 1)
        self.assertIn("no answer", self.win.toasts[0])
        self.assertTrue(self.win.made[L.RECORDINGS_RETRY].visible)
        # Try again, and they come.
        self.server.failing = None
        page.click(L.RECORDINGS_RETRY)
        self.assertEqual(self.win.made[L.RECORDINGS_EMPTY_TITLE].label, "")
        self.assertFalse(self.win.made[L.RECORDINGS_RETRY].visible)
        self.assertEqual(len(self.row(0).items), 3)
        self.assertEqual(self.win.focused, L.slot_list(L.RECORDINGS_ROWS, 0, "landscape"))

    def test_out_of_reach_is_the_windows_own_notice(self):
        def away(path, **query):
            raise api.ApiError(0, "unreachable", "no answer")

        self.server.get = away
        with self.assertRaises(api.ApiError):
            window.Recordings(self.win).load()


class RoutesTest(unittest.TestCase):
    """Recordings in Kodi's lists, against a stand-in server."""

    def setUp(self):
        clock_patch = mock.patch("time.time", return_value=NOW)
        clock_patch.start()
        self.addCleanup(clock_patch.stop)
        self.recordings = list(support.RECORDINGS)
        self.failing = False
        self.missing = False
        self.server = support.FakeServer(self.handle)
        self.addCleanup(self.server.close)
        kodi.set_property(kodi.PROXY, self.server.url + "/s3cret")
        self.addCleanup(kodi.clear_property, kodi.PROXY)
        del xbmcplugin.calls[:], xbmcplugin.sorts[:]

    def handle(self, request):
        path = request.path[len("/s3cret") :].partition("?")[0]
        if path == "/api/live/recordings" and self.failing:
            return support.answer(500, {"code": "internal", "message": "database is locked"})
        if path == "/api/live/recordings" and self.missing:
            return support.answer(404, {"code": "not_found", "message": "There is nothing at this address."})
        found = support.recordings_answer(path, self.recordings)
        if found is not None:
            return support.answer(200, found)
        if path == "/status":
            return support.answer(200, {"signed_in": True, "server": "http://pley.test:7539"})
        if path == "/api/hubs/home":
            return support.answer(200, {"hubs": []})
        if path == "/api/libraries":
            return support.answer(200, [])
        if path == "/api/requests/summary":
            return support.answer(404, {"code": "not_found", "message": "no"})
        raise AssertionError(path)

    def run_route(self, query):
        plugin.Plugin(["plugin://plugin.video.pley/", "1", "?" + query]).run()
        return [c for c in xbmcplugin.calls if c[0] == "item"]

    def test_without_channels_live_tv_is_its_recordings(self):
        kodi.xbmcaddon.settings["server_url"] = "http://pley.test:7539"
        self.addCleanup(kodi.xbmcaddon.settings.pop, "server_url", None)
        # Kodi's lists, not Pley's window.
        with mock.patch.object(plugin.kodi, "setting_int", lambda name: 1):
            items = self.run_route("")
        live = [c for c in items if c[2].label == "Live TV"]
        self.assertEqual([c[1] for c in live], ["plugin://plugin.video.pley/?route=live_recordings"])

    def test_the_rows_as_folders(self):
        items = self.run_route("route=live_recordings")
        self.assertEqual([(c[2].label, c[3]) for c in items], [("Recently recorded", True), ("Shows", True), ("Films", True)])
        self.assertEqual(items[1][1], "plugin://plugin.video.pley/?route=live_recordings&row=shows")

    def test_a_row_plays_each_from_where_it_was_stopped(self):
        items = self.run_route("route=live_recordings&row=recent")
        # The number and its own title in the label, which the sort has Kodi
        # write: it puts the length in place of label2.
        self.assertEqual([c[2].label for c in items], ["Quiz Night · S1 · E2 · Finals", "The Long Film", "Quiz Night · S1 · E1 · Pilot"])
        self.assertEqual(xbmcplugin.sorts, [(xbmcplugin.SORT_METHOD_UNSORTED, "%L", "")])
        url, li, folder = items[0][1:]
        self.assertFalse(folder)
        self.assertEqual(url, "plugin://plugin.video.pley/?route=play&id=1002&pos=600000&kind=movie")
        self.assertEqual(items[2][1], "plugin://plugin.video.pley/?route=play&id=1001&pos=0&kind=movie")
        self.assertEqual(li.properties["IsPlayable"], "true")
        # Kodi's own "Mark as watched" isn't told to the server.
        mark = "RunPlugin(plugin://plugin.video.pley/?route=watched&id=%d&value=%d)"
        self.assertEqual([c[2].menu for c in items[::2]], [[("Mark as watched", mark % (1002, 1))], [("Mark as unwatched", mark % (1001, 0))]])
        self.assertEqual(li.label2, "S1 · E2 · Finals")
        self.assertEqual(li.art["thumb"], self.server.url + "/s3cret/api/items/1002/images/thumb?w=640")
        self.assertEqual(li.video.values["setResumePoint"], (600.0, 1800.0))
        self.assertEqual(li.video.values["setTvShowTitle"], "Quiz Night")
        self.assertEqual(items[2][2].video.values["setPlaycount"], 1)
        self.assertEqual(items[1][2].video.values["setMediaType"], "movie")
        self.assertIn(("content", "videos"), xbmcplugin.calls)

    def test_shows_are_folders_of_their_episodes(self):
        items = self.run_route("route=live_recordings&row=shows")
        self.assertEqual([(c[2].label, c[2].label2, c[3]) for c in items], [("Quiz Night", "2 episodes", True)])
        self.assertEqual(items[0][2].properties["UnWatchedEpisodes"], "1")
        query = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(items[0][1]).query))
        del xbmcplugin.calls[:]
        items = self.run_route(urllib.parse.urlencode(query))
        self.assertEqual([c[2].label for c in items], ["S1 · E2 · Finals", "S1 · E1 · Pilot"])
        self.assertEqual([c[1] for c in items], [
            "plugin://plugin.video.pley/?route=play&id=1002&pos=600000&kind=movie",
            "plugin://plugin.video.pley/?route=play&id=1001&pos=0&kind=movie",
        ])
        self.assertIn(("content", "episodes"), xbmcplugin.calls)

    def test_a_show_whose_title_has_no_letters_opens_too(self):
        self.recordings = [support.recording(50, "???", 5000, group="", season=1, episode=1)]
        items = self.run_route("route=live_recordings&row=shows")
        query = urllib.parse.urlsplit(items[0][1]).query
        del xbmcplugin.calls[:]
        items = self.run_route(query)
        self.assertEqual([c[1] for c in items], ["plugin://plugin.video.pley/?route=play&id=1050&pos=0&kind=movie"])

    def test_a_server_without_recordings_has_none(self):
        self.missing = True
        items = self.run_route("route=live_recordings")
        self.assertEqual([c[2].label for c in items], ["Nothing recorded yet"])

    def test_nothing_recorded_yet(self):
        self.recordings = [support.RECORDINGS[0]]
        items = self.run_route("route=live_recordings")
        self.assertEqual([(c[2].label, c[1]) for c in items], [("Nothing recorded yet", "plugin://plugin.video.pley/?route=retry")])
        self.assertIn("web app", items[0][2].video.values["setPlot"])

    def test_a_list_that_didnt_load_says_so(self):
        self.failing = True
        items = self.run_route("route=live_recordings")
        self.assertEqual([(c[2].label, c[1]) for c in items], [("The recordings didn't load", "plugin://plugin.video.pley/?route=retry")])
        self.assertEqual(items[0][2].video.values["setPlot"], "database is locked")
        self.assertIn(("end", True), xbmcplugin.calls)


if __name__ == "__main__":
    unittest.main()
