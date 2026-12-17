"""Tiles as pley's window draws them (ArtworkTileModel.kt): what a tile's
two caption lines say, its picture, progress, watched tick or unwatched
count, as list items for the window's rows and grids."""

from __future__ import annotations

import xbmcgui

from . import kodi
from . import layout as L
from . import words
from .listing import image

# What a tile asks the server for, at the size it is drawn (and a little
# more for the focused one's growth): smaller pictures load and decode
# faster, and hold less of a box's memory.
WIDTHS = {"poster": 320, "grid": 320, "square": 320, "landscape": 480, "episode": 480, "wide": 480, "person": 240}
BACKDROP_WIDTH = 1280

PLAYABLE = ("movie", "episode", "extra", "track")
VIDEO = ("movie", "show", "season", "episode")
BOOKS = ("audiobook", "part")

# The glyph cut out of Pley's mark on a tile's placeholder, by the item's
# kind (the API's): its library's, else DEFAULT_GLYPH. Every app draws the
# mark from packages/placeholder/placeholder.json, which the skin's pictures
# (media/mark-<glyph>.png) are rendered from; test_tiles holds these to it.
GLYPHS = {
    "movie": "movies",
    "show": "shows",
    "season": "shows",
    "episode": "shows",
    "artist": "music",
    "album": "music",
    "track": "music",
    "audiobook": "audiobooks",
    "part": "audiobooks",
}
DEFAULT_GLYPH = "play"


def picture(base: str, item: dict, shape: str):
    """The picture a tile of `shape` shows of `item` (ArtworkCandidates):
    wide tiles a 16:9 still (a movie's backdrop, as its thumb is a frame
    grab; an episode's still, else its show's backdrop), the rest a poster
    (its own, else its season's or show's)."""
    width = WIDTHS[shape]
    kind = item.get("kind")
    if shape in ("landscape", "episode", "wide"):
        if kind == "movie":
            url = item.get("backdrop_url") or item.get("thumb_url")
        elif kind == "episode":
            url = item.get("thumb_url") or (item.get("grandparent_id") and "/api/items/%d/images/backdrop" % item["grandparent_id"])
        else:
            url = item.get("thumb_url") or item.get("backdrop_url")
        url = url or item.get("poster_url")
        if not url and kind == "part" and item.get("parent_id"):
            # A book's part shows its book's cover.
            url = "/api/items/%d/images/poster" % item["parent_id"]
    else:
        url = item.get("poster_url")
        for parent in ("parent_id", "grandparent_id"):
            if not url and item.get(parent):
                url = "/api/items/%d/images/poster" % item[parent]
    return image(base, url, width)


def backdrop(base: str, item: dict):
    """An item's backdrop: its own, else its show's (the server falls back)."""
    url = item.get("backdrop_url")
    if not url and item.get("id") is not None and item.get("kind") in VIDEO + ("extra",):
        version = (item.get("poster_url") or item.get("thumb_url") or "").partition("?")[2]
        url = "/api/items/%d/images/backdrop%s" % (item["id"], "?" + version if version else "")
    return image(base, url, BACKDROP_WIDTH)


def captions(item: dict, shape: str) -> tuple:
    """(title, subtitle): an episode tile numbers its title and says its
    runtime or what is left; a wide tile of an episode says its show, its
    number and what is left; the rest their title and card line."""
    left = words.time_left(words.state(item).get("position_ms"), item.get("duration_ms")) if words.in_progress(item) else ""
    title = item.get("title") or ""
    if shape in ("episode", "wide") and item.get("kind") == "episode":
        numbered = "%d. %s" % (item["index"], title) if item.get("index") is not None else title
        return numbered, left or words.runtime(item.get("duration_ms"))
    if shape == "episode" and item.get("kind") == "track":
        # An album's tracks, numbered, with their length (the web's track list).
        numbered = "%d. %s" % (item["index"], title) if item.get("index") is not None else title
        return numbered, words.clock(item.get("duration_ms"))
    if shape == "episode" and item.get("kind") == "part":
        # A book's parts, numbered, with their length and how far each is
        # heard (BookView's part rows).
        numbered = "%d. %s" % (item["index"], title) if item.get("index") is not None else title
        heard = kodi.text("book_heard") if words.state(item).get("watched") else left
        return numbered, " · ".join(p for p in (words.clock(item.get("duration_ms")), heard) if p)
    if shape == "landscape" and item.get("kind") == "episode":
        show = item.get("grandparent_title") or title
        second = left or (title if show != title else "")
        return show, " · ".join(p for p in (words.episode_label(item.get("parent_index"), item.get("index")), second) if p)
    return title, left or words.card_subtitle(item)


def tile(base: str, item: dict, shape: str, quality: bool = False, bitrate: bool = False) -> xbmcgui.ListItem:
    """`quality`: the poster carries its quality badges ("4K", "DV");
    `bitrate`: its second line is its file's bitrate and size."""
    title, subtitle = captions(item, shape)
    if bitrate:
        subtitle = words.media_line(item.get("media"))
    li = xbmcgui.ListItem(title, subtitle, offscreen=True)
    found = picture(base, item, shape)
    if found:
        li.setArt({"tile": found})
    placeholder(li, title, item.get("kind"))
    li.setProperty("id", str(item["id"]))
    li.setProperty("kind", item.get("kind") or "")
    count = words.unwatched(item)
    if count:
        li.setProperty("count", str(count))
        li.setProperty("countsize", str(min(len(str(count)), 3)))
    elif words.state(item).get("watched") and not words.in_progress(item):
        # A rewatch stopped part way shows its bar, not the tick.
        li.setProperty("state", "watched")
    if quality:
        for key, _ in badges(item.get("media")):
            li.setProperty("resolution" if key == "4k" else "range", key)
    if words.in_progress(item):
        # ListItem.IsResumable and .PercentPlayed draw the progress bar.
        tag = li.getVideoInfoTag()
        tag.setResumePoint(words.state(item)["position_ms"] / 1000.0, item["duration_ms"] / 1000.0)
    return li


def placeholder(li: xbmcgui.ListItem, seed: str, kind=None) -> None:
    """A tile's placeholder, under its picture: the gradient for `seed` (its
    title) and Pley's mark with the glyph for `kind`."""
    li.setProperty("ph", words.placeholder(seed))
    li.setProperty("mark", "mark-%s.png" % GLYPHS.get(kind, DEFAULT_GLYPH))


def badges(media) -> list:
    """A poster's quality badges (words.media_badges) as (key, word): the
    skin draws each by its key (layout.BADGES), the server's token, as its
    conditions can't name "HDR+" (Kodi reads + as "and")."""
    return [(key, L.BADGES[key][0]) for key in words.media_badge_keys(media) if key in L.BADGES]


def person(base: str, credit: dict) -> xbmcgui.ListItem:
    """A face of Cast & Crew: the name, and the part played or the job."""
    li = xbmcgui.ListItem(credit.get("name") or "", credit.get("character") or credit.get("job") or "", offscreen=True)
    found = image(base, credit.get("photo_url"), WIDTHS["person"])
    if found:
        li.setArt({"tile": found})
    # A person's round well has no mark: the gradient alone.
    li.setProperty("ph", words.placeholder(credit.get("name") or ""))
    li.setProperty("id", str(credit.get("id")))
    li.setProperty("kind", "person")
    return li


def discover(base: str, title: dict, subtitle: str) -> xbmcgui.ListItem:
    """A title found on TMDB (search's Discover row): its poster, through the
    server as library artwork is, its title and `subtitle` (its badge, or
    its year and kind)."""
    name = title.get("title") or ""
    li = xbmcgui.ListItem(name, subtitle, offscreen=True)
    found = image(base, title.get("poster_url"), WIDTHS["poster"])
    if found:
        li.setArt({"tile": found})
    # Its kind is the API's, "movie" or "show".
    placeholder(li, name, title.get("kind"))
    li.setProperty("kind", "tmdb")
    return li


def see_all(text: str) -> xbmcgui.ListItem:
    """The tile at the end of a library's row that opens the library (or of
    search's Discover row, that opens Discover's results for the words, or asks
    TMDB again)."""
    li = xbmcgui.ListItem(text, offscreen=True)
    li.setProperty("seeall", "1")
    li.setProperty("kind", "seeall")
    return li


def row_shape(hub: dict, library_kind=None) -> str:
    """A row's tiles, as the web's hubAspect: Continue Watching as stills,
    music and audiobooks (Continue Listening too) as squares, the rest by
    their first item."""
    key = hub.get("key", "")
    first = (hub.get("items") or [{}])[0].get("kind")
    if key.startswith("continue_listening") or library_kind in ("music", "audiobooks") or first in BOOKS:
        return "square"
    if key.startswith("continue"):
        return "landscape"
    if first == "episode":
        return "landscape"
    if first in ("artist", "album", "track"):
        return "square"
    return "poster"


def see_all_of(hub: dict):
    """Where a row's "See all" goes (the web's hubLink): its collections
    ({"collection_ids": […]}, one, or several of the same title on Home),
    else the library of a music or audiobook library's newest (its id), or
    None."""
    if hub.get("collection_ids"):
        return {"collection_ids": list(hub["collection_ids"])}
    if hub.get("library_id") is None:
        return None
    if any(hub.get("key", "").startswith(p) for p in ("recently_added", "recently_released", "top_rated")):
        return hub["library_id"]
    return None


# Home's banner (featuredOf in the Android app's HomeState.kt): how many
# titles it takes turns showing, and one place in this many of them is a
# library's top rated (the third and the sixth of six).
FEATURED_COUNT = 6
TOP_RATED_EVERY = 3
LISTABLE = ("movie", "show")
_MASK = (1 << 64) - 1


def featured_of(rows: list, top_rated=(), day: int = 0, count: int = FEATURED_COUNT) -> list:
    """The titles Home's banner features, as the Android app and the web pick
    them: the newest unwatched movies and shows with a backdrop, taken in
    turn from each library's Recently Added (so movies and shows alternate),
    then from My List when that is too few; when everything has been
    watched, the newest all the same. In every third place comes one of the
    libraries' top rated not yet watched (`top_rated`) while there are some,
    in an order that depends on `day` alone: the same titles all day, and a
    title watched or added moves no other. The first two places are always
    the newest. Each pick: {"item", "from_list", "top_rated"}."""
    newest = _pick_featured(rows, count, lambda item: _has_art(item) and not words.state(item).get("watched"))
    if not newest:
        newest = _pick_featured(rows, count, _has_art)
    taken = {pick["item"].get("id") for pick in newest}
    rated, seen = [], set()
    for item in top_rated:
        if _has_art(item) and not words.state(item).get("watched") and item.get("id") not in taken and item.get("id") not in seen:
            seen.add(item.get("id"))
            rated.append(item)
    if not rated:
        return newest
    rated.sort(key=lambda item: day_order(item.get("id") or 0, day))
    picked, fresh, best = [], 0, 0
    while len(picked) < count and (fresh < len(newest) or best < len(rated)):
        its_place = len(picked) % TOP_RATED_EVERY == TOP_RATED_EVERY - 1
        if best < len(rated) and (its_place or fresh >= len(newest)):
            picked.append({"item": rated[best], "from_list": False, "top_rated": True})
            best += 1
        else:
            picked.append(newest[fresh])
            fresh += 1
    return picked


def day_order(item_id: int, day: int) -> int:
    """Where `item_id` comes among the top rated on `day`: an order that
    looks shuffled, is the same all day, and in which a title's place
    doesn't hang on which others there are (SplitMix64's mixing, as the
    Android app's dayOrder, so both feature the same titles)."""
    x = (item_id * 0x9E3779B97F4A7C15 + day * 0xB4B82F3A5181F3B5) & _MASK
    x = ((x ^ (x >> 30)) * 0xBF58476D1CE4E5B9) & _MASK
    x = ((x ^ (x >> 27)) * 0x94D049BB133111EB) & _MASK
    x ^= x >> 31
    # Compared as the Android app compares its Long.
    return x - (1 << 64) if x >> 63 else x


def _has_art(item: dict) -> bool:
    return item.get("kind") in LISTABLE and bool(item.get("backdrop_url"))


def _pick_featured(rows: list, count: int, featurable) -> list:
    sources = [[item for item in row["items"] if featurable(item)] for row in rows if row["key"].startswith("recently_added")]
    picked, seen = [], set()

    def take(item, from_list):
        if len(picked) < count and item.get("id") not in seen:
            seen.add(item.get("id"))
            picked.append({"item": item, "from_list": from_list, "top_rated": False})

    i = 0
    while len(picked) < count and any(i < len(source) for source in sources):
        for source in sources:
            if i < len(source):
                take(source[i], False)
        i += 1
    for row in rows:
        if row["key"] == "my_list":
            for item in row["items"]:
                if featurable(item):
                    take(item, True)
            break
    return picked


def hero_of(rows: list):
    """The item Home's hero shows: the first of Continue Watching, else the
    newest video in the rows, else the newest item. Continue Listening's
    books are listened to from their rows, as on the other TV apps."""
    for row in rows:
        if row["key"].startswith("continue") and row["items"] and row["items"][0].get("kind") not in BOOKS:
            return row["items"][0]
    every = [item for row in rows for item in row["items"]]
    videos = [item for item in every if item.get("kind") in VIDEO]
    pool = videos or every
    return max(pool, key=lambda item: item.get("added_at") or 0) if pool else None
