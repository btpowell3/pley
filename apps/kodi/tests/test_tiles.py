import json
import os
import unittest

import support  # noqa: F401
from pley import tiles, words

HERE = os.path.dirname(os.path.abspath(__file__))
MEDIA = os.path.join(HERE, "..", "plugin.video.pley", "resources", "skins", "default", "media")
# Pley's placeholder mark, as every app draws it.
MARKS = os.path.join(HERE, "..", "..", "..", "packages", "placeholder", "placeholder.json")

BASE = "http://127.0.0.1:5000/s"
EPISODE = {
    "id": 31,
    "kind": "episode",
    "title": "Pilot",
    "index": 1,
    "parent_index": 2,
    "parent_id": 30,
    "grandparent_id": 29,
    "grandparent_title": "The Show",
    "duration_ms": 1_800_000,
    "thumb_url": "/api/items/31/images/thumb?v=9",
    "user_state": {"position_ms": 600_000, "watched": False},
}
MOVIE = {
    "id": 5,
    "kind": "movie",
    "title": "Saltwind",
    "year": 1995,
    "duration_ms": 170 * 60_000,
    "poster_url": "/api/items/5/images/poster?v=1",
    "backdrop_url": "/api/items/5/images/backdrop?v=1",
    "thumb_url": "/api/items/5/images/thumb?v=1",
    "user_state": {"position_ms": 0, "watched": True},
}


class TilesTest(unittest.TestCase):
    """As the Android app's tiles (ArtworkTileModel.kt, ArtworkCandidates)."""

    def test_captions_by_shape(self):
        self.assertEqual(tiles.captions(EPISODE, "episode"), ("1. Pilot", "20 min left"))
        self.assertEqual(tiles.captions(EPISODE, "landscape"), ("The Show", "S2 · E1 · 20 min left"))
        self.assertEqual(tiles.captions(MOVIE, "poster"), ("Saltwind", "1995"))
        done = dict(EPISODE, user_state={"position_ms": 0, "watched": True})
        self.assertEqual(tiles.captions(done, "landscape"), ("The Show", "S2 · E1 · Pilot"))

    def test_pictures_by_shape(self):
        # A movie's still is its backdrop (its thumb is a frame grab).
        self.assertEqual(tiles.picture(BASE, MOVIE, "landscape"), BASE + "/api/items/5/images/backdrop?v=1&w=480")
        self.assertEqual(tiles.picture(BASE, MOVIE, "poster"), BASE + "/api/items/5/images/poster?v=1&w=320")
        self.assertEqual(tiles.picture(BASE, EPISODE, "episode"), BASE + "/api/items/31/images/thumb?v=9&w=480")
        # Without a still, an episode shows its show's backdrop; without a
        # poster, its season's.
        bare = dict(EPISODE, thumb_url=None)
        self.assertEqual(tiles.picture(BASE, bare, "landscape"), BASE + "/api/items/29/images/backdrop?w=480")
        self.assertEqual(tiles.picture(BASE, EPISODE, "poster"), BASE + "/api/items/30/images/poster?w=320")

    def test_a_tiles_marks(self):
        li = tiles.tile(BASE, EPISODE, "landscape")
        self.assertEqual((li.label, li.label2), ("The Show", "S2 · E1 · 20 min left"))
        self.assertEqual(li.video.values["setResumePoint"], (600.0, 1800.0))
        self.assertEqual(li.properties["id"], "31")
        self.assertNotIn("state", li.properties)
        watched = tiles.tile(BASE, MOVIE, "poster")
        self.assertEqual(watched.properties["state"], "watched")
        self.assertNotIn("setResumePoint", watched.video.values)
        rewatch = tiles.tile(BASE, dict(MOVIE, user_state={"position_ms": 600_000, "watched": True}), "poster")
        self.assertNotIn("state", rewatch.properties)
        self.assertIn("setResumePoint", rewatch.video.values)
        show = {"id": 30, "kind": "show", "title": "The Show", "leaf_count": 120, "viewed_leaf_count": 3, "user_state": {"watched": False}}
        counted = tiles.tile(BASE, show, "poster")
        self.assertEqual((counted.properties["count"], counted.properties["countsize"]), ("117", "3"))
        self.assertTrue(counted.properties["ph"].startswith("ph-"))

    def test_the_marks_glyph_is_the_librarys_as_the_placeholder_file_has_it(self):
        with open(MARKS, encoding="utf-8") as f:
            marks = json.load(f)
        self.assertEqual(tiles.GLYPHS, marks["kinds"])
        self.assertEqual(tiles.DEFAULT_GLYPH, marks["default"])
        # The skin draws the picture the property names: one for each glyph.
        media = set(os.listdir(MEDIA))
        for glyph in marks["glyphs"]:
            self.assertIn("mark-%s.png" % glyph, media)
        self.assertEqual(tiles.tile(BASE, MOVIE, "poster").properties["mark"], "mark-movies.png")
        self.assertEqual(tiles.tile(BASE, EPISODE, "landscape").properties["mark"], "mark-shows.png")
        self.assertEqual(tiles.tile(BASE, dict(MOVIE, kind="extra"), "landscape").properties["mark"], "mark-play.png")
        self.assertEqual(tiles.discover(BASE, {"title": "Saltwind", "kind": "show"}, "").properties["mark"], "mark-shows.png")
        self.assertNotIn("mark", tiles.person(BASE, {"id": 7, "name": "Ada"}).properties)
        # See all keeps its words, without a mark.
        self.assertNotIn("mark", tiles.see_all("See all").properties)

    def test_quality_badges_and_the_bitrate_line(self):
        media = {"bitrate": 42_000_000, "size": 25_125_558_682, "width": 3840, "height": 2160, "dynamic_range": "hdr10plus"}
        movie = dict(MOVIE, media=media)
        # Unless asked, a tile says nothing of its file, though its listing has it.
        plain = tiles.tile(BASE, movie, "grid")
        self.assertEqual(plain.label2, "1995")
        self.assertNotIn("resolution", plain.properties)
        self.assertNotIn("range", plain.properties)
        # The badges by the server's tokens: the skin's conditions can't name "HDR+".
        badged = tiles.tile(BASE, movie, "grid", quality=True)
        self.assertEqual((badged.properties["resolution"], badged.properties["range"], badged.label2), ("4k", "hdr10plus", "1995"))
        self.assertEqual(tiles.badges(dict(media, width=1920, dynamic_range="dolby_vision", height=800)), [("dolby_vision", "DV")])
        # Every badge word the posters may wear has a pill in the skin.
        for range_ in words.RANGE_BADGES:
            self.assertEqual(tiles.badges(dict(media, dynamic_range=range_))[-1], (range_, words.RANGE_BADGES[range_]))
        self.assertEqual(tiles.tile(BASE, movie, "grid", bitrate=True).label2, "42 Mbps · 23.4 GB")
        # A listing from an older server, without a summary: nothing.
        self.assertEqual(tiles.tile(BASE, MOVIE, "grid", quality=True, bitrate=True).label2, "")
        self.assertNotIn("range", tiles.tile(BASE, MOVIE, "grid", quality=True).properties)

    def test_rows(self):
        self.assertEqual(tiles.row_shape({"key": "continue_watching", "items": [MOVIE]}), "landscape")
        self.assertEqual(tiles.row_shape({"key": "recently_added:2", "items": [EPISODE]}), "landscape")
        self.assertEqual(tiles.row_shape({"key": "recently_added:1", "items": [MOVIE]}), "poster")
        self.assertEqual(tiles.row_shape({"key": "recently_added:3", "items": [MOVIE]}, "music"), "square")
        self.assertEqual(tiles.see_all_of({"key": "recently_added:1", "library_id": 1}), 1)
        self.assertIsNone(tiles.see_all_of({"key": "my_list", "library_id": None}))
        rows = [
            {"key": "my_list", "items": [dict(MOVIE, added_at=5)]},
            {"key": "continue_watching", "items": [EPISODE]},
        ]
        self.assertIs(tiles.hero_of(rows), EPISODE)
        self.assertEqual(tiles.hero_of(rows[:1])["id"], 5)
        self.assertIsNone(tiles.hero_of([]))
        li = tiles.see_all("See all")
        self.assertEqual((li.label, li.properties["seeall"]), ("See all", "1"))


if __name__ == "__main__":
    unittest.main()
