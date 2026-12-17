"""Audiobooks: what the add-on asks for, a book's page, what Play plays and
where, the service's part, Kodi's lists and casts."""

import json
import shutil
import tempfile
import unittest
import urllib.parse
from unittest import mock

import support
import test_window
import xbmc
import xbmcaddon
import xbmcgui
import xbmcplugin
from pley import api, books, casting, kodi, listing, playback, plugin, tiles, window, words
from pley import layout as L
from pley.service import Reports
from test_service import KodiPlayer

BASE = "http://127.0.0.1:5000/s"
HOUR = 3_600_000


def part(n, position=0, watched=False, duration=HOUR):
    """Part n of the book, 70."""
    return {
        "id": 70 + n,
        "kind": "part",
        "title": "Part %d" % n,
        "index": n,
        "parent_id": 70,
        "parent_title": "The Long Road",
        "duration_ms": duration,
        "user_state": {"position_ms": position, "watched": watched},
    }


BOOK = {
    "id": 70,
    "kind": "audiobook",
    "title": "The Long Road",
    "year": 2019,
    "duration_ms": 3 * HOUR,
    "summary": "Two walkers cross a country.",
    "genres": ["Fiction"],
    "authors": ["Ana Moss", "Ben Lee"],
    "book": {"authors": ["Ana Moss", "Ben Lee"], "narrators": ["Cal Ray"], "series": "Roads", "series_index": 2},
    "user_state": {"position_ms": 0, "watched": False},
    "files": [],
}
# Part way through: the first heard, the second half heard.
PARTS = [part(1, watched=True), part(2, position=HOUR // 2), part(3)]


def route(**params):
    return "plugin://plugin.video.pley/?" + urllib.parse.urlencode(params)


def queued():
    """Kodi's music queue as played last: its entries' addresses, and where it starts."""
    item, _, start = xbmc.played[-1]
    return [url for url, _ in xbmc.PlayList.entries.get(item.kind, [])], start


class Server:
    """The server through the proxy: GETs answered by path."""

    def __init__(self, answers):
        self.answers = answers

    def get(self, path, **query):
        if path not in self.answers:
            raise api.ApiError(404, "not_found", "not found")
        return self.answers[path]


def answers(parts=PARTS, deck=PARTS[1]):
    return {"/api/items/70": BOOK, "/api/items/70/children": {"items": parts}, "/api/items/70/on-deck": {"item": deck}}


class Clean(unittest.TestCase):
    def setUp(self):
        for kept in (xbmc.PlayList.entries, xbmc.PlayList.positions, xbmc.PlayList.shuffled):
            kept.clear()
        del xbmc.played[:]
        del xbmc.asked[:]
        self.addCleanup(setattr, xbmc, "playing_audio", False)


class AskingTest(unittest.TestCase):
    def test_every_request_says_the_add_on_shows_audiobooks(self):
        server = support.FakeServer(lambda request: support.answer(200, {"libraries": []}))
        self.addCleanup(server.close)
        api.Client(server.url, "pleyKodi/test").get("/api/libraries")
        self.assertEqual(server.requests[-1].headers["x-pley-features"], "audiobooks")


class WordsTest(unittest.TestCase):
    """What a book's page says (the web's BookView)."""

    def test_names_as_people_say_them(self):
        self.assertEqual(books.join_names(["Ana Moss"]), "Ana Moss")
        self.assertEqual(books.join_names(["Ana Moss", "Ben Lee"]), "Ana Moss and Ben Lee")
        self.assertEqual(books.join_names(["A", "B", "C"]), "A, B and C")
        self.assertEqual(books.join_names([]), "")
        # Chinese and Japanese list names with 、, without spaces or "and".
        with mock.patch.object(books, "T", lambda key: "と"):
            self.assertEqual(books.join_names(["A", "B", "C"]), "A、B、C")
        with mock.patch.object(books, "T", lambda key: "和"):
            self.assertEqual(books.join_names(["A", "B"]), "A、B")
        # Korean, written with spaces, lists as English does, with its own "and".
        with mock.patch.object(books, "T", lambda key: "및"):
            self.assertEqual(books.join_names(["A", "B", "C"]), "A, B 및 C")
        self.assertEqual(books.byline(BOOK), "By Ana Moss and Ben Lee")
        self.assertEqual(books.read_by(BOOK), "Read by Cal Ray")
        self.assertEqual(books.credits(BOOK), "By Ana Moss and Ben Lee · Read by Cal Ray")
        self.assertEqual(books.read_by(dict(BOOK, book=dict(BOOK["book"], narrators=[]))), "")

    def test_its_series_and_place_in_it(self):
        self.assertEqual(books.kicker(BOOK), "Roads, book 2")
        self.assertEqual(books.kicker(dict(BOOK, book=dict(BOOK["book"], series_index=2.5))), "Roads, book 2.5")
        self.assertEqual(books.kicker(dict(BOOK, book=dict(BOOK["book"], series_index=None))), "Roads")
        self.assertEqual(books.kicker(dict(BOOK, book=dict(BOOK["book"], series=None))), "Audiobook")

    def test_how_far_the_profile_is(self):
        # A part heard, half the next: half the book.
        self.assertEqual(books.heard_ms(PARTS), HOUR + HOUR // 2)
        self.assertTrue(books.started(BOOK, PARTS))
        self.assertEqual(books.progress(BOOK, PARTS, PARTS[1]), "50% heard · 1h 30m left · Up to Part 2")
        self.assertEqual(books.fraction(BOOK, PARTS), 0.5)
        self.assertEqual(books.play_label(BOOK, PARTS), "Resume")
        # Never 100 % before the end.
        almost = [part(1, watched=True), part(2, watched=True), part(3, position=HOUR - 1000)]
        self.assertEqual(books.progress(BOOK, almost).split(" · ")[0], "99% heard")
        # Not started, and finished.
        fresh = [part(1), part(2), part(3)]
        self.assertEqual((books.progress(BOOK, fresh), books.play_label(BOOK, fresh)), ("", "Play"))
        done = [part(n, watched=True) for n in (1, 2, 3)]
        self.assertEqual((books.started(BOOK, done), books.play_label(BOOK, done)), (False, "Listen again"))
        # One part: no "Up to".
        self.assertEqual(books.progress(BOOK, [part(1, position=HOUR // 2)], part(1)), "16% heard · 2h 30m left")

    def test_the_line_of_facts(self):
        self.assertEqual(books.meta(BOOK, PARTS), [("lead", "Roads, book 2"), ("text", "2019"), ("text", "3h"), ("text", "3 parts")])
        self.assertEqual(books.meta(dict(BOOK, year=None, book={}), PARTS[:1])[0:2], [("lead", "Audiobook"), ("text", "3h")])

    def test_the_chapters_of_a_book_in_one_file(self):
        file = {"chapters": [{"start_ms": 1000, "end_ms": 2000, "title": "Two"}, {"start_ms": 0, "end_ms": 1000, "title": " "}, {"start_ms": 2000, "end_ms": 2000}]}
        found = books.playable_chapters(file)
        self.assertEqual([c["start_ms"] for c in found], [0, 1000], "by start, those with a length")
        self.assertEqual([books.chapter_title(c, i) for i, c in enumerate(found)], ["Chapter 1", "Two"])
        self.assertEqual(books.playable_chapters({"chapters": found[:1]}), [], "one is no chapters")
        self.assertEqual([books.chapter_at(found, ms) for ms in (0, 999, 1000, 5000)], [0, 0, 1, 1])
        self.assertEqual(books.chapter_at([], 0), -1)

    def test_tiles_and_rows(self):
        summary = {"id": 70, "kind": "audiobook", "title": "The Long Road", "authors": ["Ana Moss", "Ben Lee"]}
        self.assertEqual(tiles.captions(summary, "square"), ("The Long Road", "Ana Moss, Ben Lee"))
        self.assertEqual(tiles.captions(PARTS[0], "episode"), ("1. Part 1", "1:00:00 · Finished"))
        self.assertEqual(tiles.captions(PARTS[1], "episode"), ("2. Part 2", "1:00:00 · 30 min left"))
        self.assertEqual(tiles.captions(PARTS[2], "episode"), ("3. Part 3", "1:00:00"))
        # Continue Listening and a book library's rows are squares, as on the web.
        self.assertEqual(tiles.row_shape({"key": "continue_listening", "items": [summary]}), "square")
        self.assertEqual(tiles.row_shape({"key": "recently_added:9", "items": [summary]}, "audiobooks"), "square")
        self.assertEqual(tiles.row_shape({"key": "continue_watching", "items": [{"kind": "episode"}]}), "landscape")
        # Home's hero is never a book.
        movie = {"id": 5, "kind": "movie", "added_at": 10}
        rows = [{"key": "continue_listening", "items": [summary]}, {"key": "recently_added:1", "items": [movie]}]
        self.assertIs(tiles.hero_of(rows), movie)
        # A part's picture is its book's cover.
        self.assertEqual(tiles.picture(BASE, PARTS[0], "episode"), BASE + "/api/items/70/images/poster?w=480")


class PlayTest(Clean):
    """What Play plays, and where (the web's usePlayItem)."""

    def test_where_a_book_goes_on(self):
        self.assertEqual(playback.book_place(PARTS, PARTS[1]), (1, HOUR // 2))
        self.assertEqual(playback.book_place(PARTS, PARTS[1], from_start=True), (0, 0))
        self.assertEqual(playback.book_place(PARTS, {"id": 999}), (0, 0), "a part the server names that isn't the book's")
        self.assertEqual(playback.book_place(PARTS, PARTS[0]), (0, 0), "a part heard to its end goes on from its start")
        self.assertEqual(playback.book_place([], None), (0, 0))

    def test_a_book_plays_its_parts_from_where_it_was_left(self):
        server = Server(answers())
        parts, at, start = playback.book_queue(server, BOOK)
        playback.play_book(BASE, parts, at, start, xbmc.Player())
        self.assertEqual(queued(), ([route(route="play", id=71), route(route="play", id=72, start=HOUR // 2, queued=1), route(route="play", id=73)], 1))
        self.assertFalse(xbmc.PlayList.shuffled[xbmc.PLAYLIST_MUSIC], "a book never shuffles")
        parts, at, start = playback.book_queue(server, BOOK, from_start=True)
        self.assertEqual((at, start), (0, 0))
        # A part: the book from it, where it was left in it, or a place given.
        self.assertEqual(playback.book_queue(server, PARTS[1])[1:], (1, HOUR // 2))
        self.assertEqual(playback.book_queue(server, PARTS[2], start_ms=5000)[1:], (2, 5000))
        self.assertEqual(playback.book_queue(Server(answers(parts=[])), BOOK)[0], [])

    def test_a_part_tells_the_service_where_to_start(self):
        profile = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, profile, True)
        saved = dict(xbmcaddon.settings)
        self.addCleanup(lambda: (xbmcaddon.settings.clear(), xbmcaddon.settings.update(saved)))
        xbmcaddon.settings.update({"_profile": profile, "video_quality": "original"})
        self.addCleanup(kodi.clear_property, kodi.PLAYING)

        class Client:
            def __init__(self):
                self.asked = []

            def post(self, path, body=None):
                self.asked.append(body)
                return {"url": "/api/files/9/stream", "session_id": "s1", "file_id": 9, "method": "direct", "duration_ms": HOUR}

        client = Client()
        detail = dict(PARTS[1], files=[{"id": 9, "container": "m4b", "streams": [{"kind": "audio", "index": 0}]}])
        li = playback.prepare(client, BASE, 72, HOUR // 2, detail)
        playing = json.loads(kodi.get_property(kodi.PLAYING))
        self.assertEqual((playing["kind"], playing["start_ms"]), ("part", HOUR // 2))
        self.assertNotIn("tracks", playing)
        self.assertNotIn("qualities", playing)
        self.assertEqual(client.asked[0]["start_ms"], HOUR // 2)
        self.assertEqual(client.asked[0]["controls"], ["play", "pause", "seek", "skip", "next", "previous"])
        self.assertEqual(li.mime, "audio/mp4")
        self.assertEqual(li.music.values["setMediaType"], "song")
        self.assertEqual(li.music.values["setAlbum"], "The Long Road")
        # From its start: nothing to say.
        playback.prepare(client, BASE, 72, 0, detail)
        self.assertNotIn("start_ms", json.loads(kodi.get_property(kodi.PLAYING)))


class ServiceTest(Clean):
    """The service's part: where a part starts, and when it is heard."""

    def test_a_part_is_heard_only_in_its_last_30_seconds(self):
        sent = []
        long = {"item_id": 81, "session_id": "s", "duration_ms": 10 * HOUR, "kind": "part"}
        reports = Reports(long, lambda path, body: sent.append(body["position_ms"]), lambda path: None)
        # A book in one file broke off at 95 %: half an hour from its end.
        reports.at(int(9.5 * HOUR))
        reports.finish(ended=True)
        reports = Reports(long, lambda path, body: sent.append(body["position_ms"]), lambda path: None)
        reports.at(10 * HOUR - 20_000)
        reports.finish(ended=True)
        short = dict(long, duration_ms=100_000)
        reports = Reports(short, lambda path, body: sent.append(body["position_ms"]), lambda path: None)
        reports.at(91_000)
        reports.finish(ended=True)
        self.assertEqual(sent[1::2], [int(9.5 * HOUR), 10 * HOUR, 100_000])

    def test_music_starts_where_it_was_asked_to(self):
        self.addCleanup(kodi.clear_property, kodi.PLAYING)
        seeks = []

        class Player(KodiPlayer):
            def seekTime(self, seconds):
                seeks.append(seconds)

        player = Player()
        playing = {"item_id": 72, "session_id": "s", "duration_ms": HOUR, "path": "http://proxy/72", "kind": "part", "start_ms": HOUR // 2}
        kodi.set_property(kodi.PLAYING, json.dumps(playing))
        player.file = playing["path"]
        player.seconds = 0.2
        player.onAVStarted()
        self.assertEqual(seeks, [1800.0])
        self.assertEqual(player.sent, [("playing", HOUR // 2)], "the first report says where it goes on")
        # Started there already: left as it is.
        kodi.set_property(kodi.PLAYING, json.dumps(dict(playing, session_id="t")))
        player.seconds = 1800.5
        player.onAVStarted()
        self.assertEqual(seeks, [1800.0])


class BookControl(test_window.Control):
    def setPercent(self, percent):
        self.percent = percent


class Window(test_window.FakeWindow):
    def __init__(self, answers_):
        super().__init__()
        self.session.client = test_window.Client(answers_)
        self.session.get = self.session.client.get
        self.session.details, self.session.lock = {}, window.threading.Lock()

    def getControl(self, control_id):
        return self.made.setdefault(control_id, BookControl())


class PageTest(Clean):
    """A book's page: an item page in Pley's window (TvBookScreen)."""

    def page(self, answers_):
        win = Window(answers_)
        page = window.Item(win, 70, {"id": 70, "kind": "audiobook"})
        page.load()
        page.show(False)
        return win, page

    def test_what_it_says(self):
        win, page = self.page(answers())
        self.assertEqual([row["key"] for row in page.model], ["parts"])
        parts = win.made[L.slot_list(L.ITEM_ROWS, 0, "episode")]
        self.assertEqual([(li.label, li.label2) for li in parts.items], [
            ("1. Part 1", "1:00:00 · Finished"),
            ("2. Part 2", "1:00:00 · 30 min left"),
            ("3. Part 3", "1:00:00"),
        ])
        # On the part Play goes on in.
        self.assertEqual(parts.selected, 1)
        self.assertEqual(win.made[L.ITEM_TITLE].label, "The Long Road")
        self.assertEqual(win.made[L.ITEM_CONTEXT].label, "By Ana Moss and Ben Lee")
        self.assertEqual(win.made[L.ITEM_CREDITS].label, "Read by Cal Ray")
        self.assertEqual(win.made[L.ITEM_LEFT].label, "50% heard · 1h 30m left · Up to Part 2")
        self.assertTrue(win.made[L.ITEM_BAR].visible)
        self.assertEqual(win.made[L.ITEM_BAR].percent, 50.0)
        self.assertEqual(page.meta_line()[0], ("lead", "Roads, book 2"))
        self.assertEqual(win.made[L.ITEM_PLAY].label, "Resume")
        # From the start and Mark as finished; no shuffle, list, playlist or rating.
        shown = {b: win.made[L.button_box(b)].visible for b in (L.ITEM_FROM_START, L.ITEM_WATCHED, L.ITEM_UNWATCHED, L.ITEM_SHUFFLE, L.ITEM_ADD_TO_LIST, L.ITEM_ADD_TO_PLAYLIST)}
        self.assertEqual(shown, {L.ITEM_FROM_START: True, L.ITEM_WATCHED: True, L.ITEM_UNWATCHED: False, L.ITEM_SHUFFLE: False, L.ITEM_ADD_TO_LIST: False, L.ITEM_ADD_TO_PLAYLIST: False})
        self.assertEqual(win.made[L.button_label(L.ITEM_WATCHED)].label, "Mark as finished")
        self.assertNotIn(window.T("your_rating"), [name for name, _ in page.more_actions()])
        # A film's page has no bar, and its buttons say watched.
        film = window.Item(win, 5, {"id": 5, "kind": "movie"})
        film.detail = {"id": 5, "kind": "movie", "title": "A film", "user_state": {}}
        film.draw()
        self.assertFalse(win.made[L.ITEM_BAR].visible)
        self.assertEqual(win.made[L.button_label(L.ITEM_WATCHED)].label, window.T("mark_watched"))

    def test_finished_and_not_started(self):
        win, page = self.page(answers(parts=[part(n, watched=True) for n in (1, 2, 3)], deck=part(1, watched=True)))
        self.assertEqual(win.made[L.ITEM_PLAY].label, "Listen again")
        self.assertFalse(win.made[L.button_box(L.ITEM_WATCHED)].visible)
        self.assertTrue(win.made[L.button_box(L.ITEM_UNWATCHED)].visible)
        self.assertEqual(win.made[L.button_label(L.ITEM_UNWATCHED)].label, "Mark as not finished")
        self.assertFalse(win.made[L.ITEM_BAR].visible)
        win, page = self.page(answers(parts=[part(1), part(2)], deck=part(1)))
        self.assertEqual(win.made[L.ITEM_PLAY].label, "Play")
        self.assertFalse(win.made[L.button_box(L.ITEM_FROM_START)].visible)

    def test_play_part_and_from_the_start(self):
        win, page = self.page(answers())
        page.click(L.ITEM_PLAY)
        self.assertEqual(queued(), ([route(route="play", id=71), route(route="play", id=72, start=HOUR // 2, queued=1), route(route="play", id=73)], 1))
        page.click(L.ITEM_FROM_START)
        self.assertEqual(queued(), ([route(route="play", id=71), route(route="play", id=72), route(route="play", id=73)], 0))
        # A part: the book from it, where it was left in it.
        rows = L.slot_list(L.ITEM_ROWS, 0, "episode")
        win.made[rows].selected = 2
        page.click(rows)
        self.assertEqual(queued()[1], 2)
        win.made[rows].selected = 1
        page.click(rows)
        self.assertEqual(queued(), ([route(route="play", id=71), route(route="play", id=72, start=HOUR // 2, queued=1), route(route="play", id=73)], 1))

    def test_while_kodi_plays_it_play_pauses(self):
        win, page = self.page(answers())
        playback.queue(BASE, PARTS, 1)
        xbmc.PlayList.positions[xbmc.PLAYLIST_MUSIC] = 1
        xbmc.playing_audio = True
        self.assertIs(page.playing_part(), PARTS[1])
        page.draw()
        self.assertEqual(win.made[L.ITEM_PLAY].label, "Pause")
        page.click(L.ITEM_PLAY)
        self.assertEqual(xbmc.asked, [("pause",)])
        self.assertEqual(win.made[L.ITEM_PLAY].label, "Resume")
        # The part playing pauses too, and Play says so; another plays the book from it.
        rows = L.slot_list(L.ITEM_ROWS, 0, "episode")
        win.made[rows].selected = 1
        win.made[L.ITEM_PLAY].label = "Pause"
        page.click(rows)
        self.assertEqual(xbmc.asked, [("pause",), ("pause",)])
        self.assertEqual(win.made[L.ITEM_PLAY].label, "Resume")
        del xbmc.played[:]
        win.made[rows].selected = 2
        page.click(rows)
        self.assertEqual(queued()[1], 2)
        # Other music: the page's Play plays the book.
        xbmc.playing_audio = False
        self.assertIsNone(page.playing_part())

    def test_a_book_in_one_file_by_its_chapters(self):
        chapters = [{"start_ms": 0, "end_ms": 1_000_000, "title": "Opening"}, {"start_ms": 1_000_000, "end_ms": HOUR, "title": ""}]
        one = part(1, position=2_000_000)
        found = answers(parts=[one], deck=one)
        found["/api/items/71"] = dict(one, files=[{"id": 9, "chapters": chapters}])
        win, page = self.page(found)
        self.assertEqual([row["key"] for row in page.model], ["chapters"])
        rows = win.made[L.slot_list(L.ITEM_ROWS, 0, "episode")]
        self.assertEqual([(li.label, li.label2) for li in rows.items], [("1. Opening", "0:00"), ("2. Chapter 2", "16:40")])
        self.assertEqual(rows.selected, 1, "the chapter the profile is in")
        self.assertEqual(page.meta_line()[1:], [("text", "2019"), ("text", "3h")], "one part: no count")
        rows.selected = 0
        page.click(L.slot_list(L.ITEM_ROWS, 0, "episode"))
        self.assertEqual(queued(), ([route(route="play", id=71)], 0))
        rows.selected = 1
        page.click(L.slot_list(L.ITEM_ROWS, 0, "episode"))
        self.assertEqual(queued(), ([route(route="play", id=71, start=1_000_000, queued=1)], 0))
        # Kodi plays it: the chapter is sought.
        xbmc.PlayList.positions[xbmc.PLAYLIST_MUSIC] = 0
        xbmc.playing_audio = True
        seeks = []
        with mock.patch.object(window.xbmc.Player, "seekTime", lambda self, s: seeks.append(s), create=True):
            page.click(L.slot_list(L.ITEM_ROWS, 0, "episode"))
        self.assertEqual(seeks, [1000.0])

    def test_nothing_to_play(self):
        win = Window(answers(parts=[]))
        win.play(BOOK)
        self.assertEqual(win.toasts, [window.T("book_nothing_to_play")])

    def test_a_part_opens_its_book(self):
        win = Window({})
        win.open_item(PARTS[1])
        self.assertEqual((type(win.opened[-1]).__name__, win.opened[-1].item_id), ("Item", 70))


class LibraryTest(Clean):
    def test_a_book_library_sorts_its_squares(self):
        books_ = {"id": 9, "kind": "audiobooks", "name": "Books", "item_count": 2}
        summary = {"id": 70, "kind": "audiobook", "title": "The Long Road", "authors": ["Ana Moss"]}
        win = Window({"/api/libraries/9/items": {"items": [summary, dict(summary, id=71)], "total": 2}})
        win.me = {}
        library = window.Library(win, books_, "lib0")
        self.assertEqual(library.tabs(), ("recommended", "all"))
        self.assertEqual((library.shape, library.sorts()), ("square", ("title", "year", "added")))
        self.assertEqual(window.library_count(books_), "2 books")
        self.assertEqual(window.LIBRARY_ICONS["audiobooks"], "icon-book-headphones.png")
        library.load()
        library.show(False)
        # Sorted, never filtered: no filter chips.
        for chip in (L.LIBRARY_FILTER, L.LIBRARY_UNWATCHED, L.LIBRARY_GENRE, L.LIBRARY_YEAR):
            self.assertFalse(win.made[chip].visible, chip)
        grid = win.made[L.grid_list(L.LIBRARY_GRID, "square")]
        self.assertEqual([(li.label, li.label2) for li in grid.items], [("The Long Road", "Ana Moss")] * 2)

    def test_search_finds_books_in_a_row_of_their_own(self):
        test_window.requests_off(self)
        found = {"items": [{"id": 5, "kind": "movie", "title": "Road"}, {"id": 70, "kind": "audiobook", "title": "The Long Road"}]}
        win = Window({"/api/search": found})
        search = window.Search(win)
        search.search("road")
        self.assertEqual([(row["title"], row["shape"]) for row in search.found], [("Movies", "poster"), ("Audiobooks", "square")])


class ListsTest(Clean):
    """Kodi's lists: a book's parts, under what its Play does."""

    def setUp(self):
        super().setUp()
        kodi.set_property(kodi.PROXY, BASE)
        self.addCleanup(kodi.clear_property, kodi.PROXY)
        del xbmcplugin.calls[:]

    def run_route(self, query, found):
        server = Server(found)
        with mock.patch.object(plugin.Plugin, "client", lambda self, timeout=60: (setattr(self, "proxy_base", BASE), server)[1]):
            plugin.Plugin(["plugin://plugin.video.pley/", "1", "?" + query]).run()

    def test_a_books_parts(self):
        self.run_route("route=item&id=70", answers())
        items = [(url, li, folder) for kind, url, li, folder in (c for c in xbmcplugin.calls if c[0] == "item")]
        url, first, folder = items[0]
        self.assertEqual((url, first.label, first.label2, folder), ("plugin://plugin.video.pley/?route=play_book&id=70", "Resume", "50% heard · 1h 30m left", False))
        self.assertEqual([url for url, _, _ in items[1:]], [
            "plugin://plugin.video.pley/?route=play&id=71&pos=0&kind=part",
            "plugin://plugin.video.pley/?route=play&id=72&pos=1800000&kind=part",
            "plugin://plugin.video.pley/?route=play&id=73&pos=0&kind=part",
        ])
        second = items[2][1]
        self.assertEqual((second.label, second.properties["IsPlayable"], second.music.values["setMediaType"]), ("2. Part 2", "true", "song"))
        self.assertEqual(second.art["thumb"], BASE + "/api/items/70/images/poster?w=500")
        self.assertEqual(second.menu, [], "a part is neither watched nor finished on its own")
        self.assertIn(("content", "songs"), xbmcplugin.calls)

    def test_play_in_kodis_lists(self):
        self.run_route("route=play_book&id=70", answers())
        self.assertEqual(queued()[1], 1)

    def test_a_book_is_finished(self):
        menu = plugin.Plugin(["plugin://plugin.video.pley/", "1", ""]).menu(dict(BOOK, user_state={"watched": True}))
        self.assertEqual(menu[0][0], "Mark as not finished")
        self.assertEqual(listing.list_item(BASE, BOOK).music.values["setArtist"], "Ana Moss, Ben Lee")

    def test_a_part_starts_where_it_was_left(self):
        started = []

        def prepare(client, base, item_id, start_ms, detail=None, kind=None, given=None):
            started.append(start_ms)
            return xbmcgui.ListItem()

        with mock.patch.object(plugin.playback, "prepare", side_effect=prepare):
            plugin.Plugin(["plugin://plugin.video.pley/", "1", "?route=play&id=72&pos=1800000&kind=part", "resume:false"]).run()
            plugin.Plugin(["plugin://plugin.video.pley/", "1", "?route=play&id=72&pos=1800000&kind=track", "resume:false"]).run()
        self.assertEqual(started, [HOUR // 2, 0])


class CastTest(Clean):
    def test_a_book_cast_here_plays_as_its_play(self):
        found = dict(answers(), **{"/api/items/73": PARTS[2]})
        item = {"act": "item", "item_id": 70, "start_ms": None, "shuffle": False}
        self.assertEqual(casting.plays("audiobook"), "book")
        self.assertEqual(casting.play(Server(found), BASE, item, xbmc.Player()), casting.PLAYED)
        self.assertEqual(queued()[1], 1)
        # A part, from where it was sent.
        self.assertEqual(casting.play(Server(found), BASE, dict(item, item_id=73, start_ms=5000), xbmc.Player()), casting.PLAYED)
        self.assertEqual(queued(), ([route(route="play", id=71), route(route="play", id=72), route(route="play", id=73, start=5000, queued=1)], 2))
        self.assertEqual(casting.play(Server(answers(parts=[])), BASE, item, xbmc.Player()), casting.NOTHING)
        self.assertEqual(casting.play(Server(found), BASE, item, xbmc.Player(), current=lambda: False), casting.DROPPED)


if __name__ == "__main__":
    unittest.main()
