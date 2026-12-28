"""pley's items as Kodi list items: their artwork, info and resume points."""

from __future__ import annotations

import xbmc
import xbmcgui

from .api import path_in

# What plays, and what opens a listing.
PLAYABLE = ("movie", "episode", "track", "extra", "part")
MEDIA_TYPES = {
    "movie": "movie",
    "show": "tvshow",
    "season": "season",
    "episode": "episode",
    "extra": "video",
    "artist": "artist",
    "album": "album",
    "track": "song",
    # Kodi's music has no books: a book is an album of its parts.
    "audiobook": "album",
    "part": "song",
}
MUSIC = ("artist", "album", "track")
# An audiobook, and its parts (its files, in order), which play in Kodi's
# music player as tracks do.
BOOKS = ("audiobook", "part")
# What Kodi's music player plays, and its music info describes.
AUDIO = MUSIC + BOOKS
# Kodi's container content for a listing of each kind.
CONTENT = {
    "movie": "movies",
    "show": "tvshows",
    "season": "seasons",
    "episode": "episodes",
    "extra": "videos",
    "artist": "artists",
    "album": "albums",
    "track": "songs",
    "audiobook": "albums",
    "part": "songs",
}


def library_kind(library: dict):
    """What a library's words and icon go by: "mixed" for movies and shows
    together, whose own kind doesn't say what is in it, else its kind."""
    return "mixed" if library.get("mixed") else library.get("kind")


def image(base: str, url, width: int):
    """The proxy's address of an image at `width` pixels, or None."""
    if not url:
        return None
    return path_in(base, url + ("&" if "?" in url else "?") + "w=%d" % width)


def label(item: dict, with_show: bool = False) -> str:
    """An item's name in a listing. Episodes away from their season (Home's
    rows, search, playlists) say their show: "Show · S1 · E4 · Title"."""
    if item["kind"] == "episode" and with_show and item.get("grandparent_title"):
        if item.get("parent_index") is not None and item.get("index") is not None:
            return "%s · S%d · E%d · %s" % (item["grandparent_title"], item["parent_index"], item["index"], item["title"])
        return "%s · %s" % (item["grandparent_title"], item["title"])
    if item["kind"] == "episode" and item.get("index") is not None:
        return "%d. %s" % (item["index"], item["title"])
    if item["kind"] in ("track", "part") and item.get("index") is not None:
        return "%d. %s" % (item["index"], item["title"])
    return item["title"]


def art(base: str, item: dict, posters: bool = False) -> dict:
    """`posters`: an episode's show's poster as its own too, for a row of
    films and episodes. Kodi's own episodes have none, and skins show one in
    place of the episode's still when there is."""
    poster = image(base, item.get("poster_url"), 500)
    backdrop_url = item.get("backdrop_url")
    if not backdrop_url and item["kind"] in ("movie", "show") and item.get("id") is not None:
        # Library listings leave backdrops out (grids show posters); skins
        # show one behind the list. Same version as the poster's.
        version = (item.get("poster_url") or "").partition("?")[2]
        backdrop_url = "/api/items/%d/images/backdrop%s" % (item["id"], "?" + version if version else "")
    backdrop = image(base, backdrop_url, 1280)
    still = image(base, item.get("thumb_url"), 640)
    found = {}
    if item["kind"] == "episode":
        # An episode's poster is its show's (the server's fallback).
        found["thumb"] = still or poster
        found["tvshow.poster"] = poster
        if posters:
            found["poster"] = poster
    elif item["kind"] in AUDIO:
        if not poster and item["kind"] == "part" and item.get("parent_id") is not None:
            # A part's cover is its book's.
            poster = image(base, "/api/items/%d/images/poster" % item["parent_id"], 500)
        found["thumb"] = poster
    else:
        found["poster"] = poster
        # A Live TV recording has its still alone.
        found["thumb"] = poster or still
    if backdrop:
        found["fanart"] = backdrop
    return {k: v for k, v in found.items() if v}


def list_item(base: str, item: dict, with_show: bool = False, posters: bool = False) -> xbmcgui.ListItem:
    kind = item["kind"]
    li = xbmcgui.ListItem(label(item, with_show), offscreen=True)
    li.setArt(art(base, item, posters))
    state = item.get("user_state") or {}
    seconds = (item.get("duration_ms") or 0) // 1000
    if kind in AUDIO:
        tag = li.getMusicInfoTag()
        tag.setMediaType(MEDIA_TYPES[kind])
        tag.setTitle(item["title"])
        if kind == "track":
            tag.setArtist(item.get("grandparent_title") or "")
            tag.setAlbum(item.get("parent_title") or "")
            tag.setTrack(item.get("index") or 0)
            tag.setDisc(item.get("parent_index") or 0)
            tag.setDuration(seconds)
        elif kind == "album":
            tag.setArtist(item.get("parent_title") or "")
            tag.setAlbum(item["title"])
        elif kind == "audiobook":
            # Its writers, as the line under its cover names them.
            tag.setArtist(", ".join(item.get("authors") or []))
            tag.setAlbum(item["title"])
            if item.get("summary"):
                tag.setComment(item["summary"])
        elif kind == "part":
            # Kodi's player shows the book with the part.
            tag.setAlbum(item.get("parent_title") or "")
            tag.setTrack(item.get("index") or 0)
            tag.setDuration(seconds)
        if item.get("year"):
            tag.setYear(item["year"])
        tag.setPlayCount(state.get("play_count") or 0)
    else:
        tag = li.getVideoInfoTag()
        tag.setMediaType(MEDIA_TYPES.get(kind, "video"))
        tag.setTitle(item["title"])
        tag.setSortTitle(item.get("sort_title") or item["title"])
        if item.get("year"):
            tag.setYear(item["year"])
        if item.get("summary"):
            tag.setPlot(item["summary"])
        if item.get("release_date"):
            tag.setPremiered(item["release_date"])
        if item.get("rating") is not None:
            tag.setRating(float(item["rating"]))
        if seconds:
            tag.setDuration(seconds)
        if kind == "episode":
            tag.setTvShowTitle(item.get("grandparent_title") or "")
            tag.setSeason(item.get("parent_index") or 0)
            tag.setEpisode(item.get("index") or 0)
        elif kind == "season":
            tag.setTvShowTitle(item.get("parent_title") or "")
            tag.setSeason(item.get("index") or 0)
        tag.setPlaycount(1 if state.get("watched") else 0)
        if kind in PLAYABLE:
            # Said even when there is none: Kodi otherwise offers a resume
            # point of its own, kept for this address from a playback before.
            tag.setResumePoint((state.get("position_ms") or 0) / 1000.0, float(seconds))
        if kind in ("show", "season") and item.get("leaf_count") is not None:
            total = item["leaf_count"]
            watched = item.get("viewed_leaf_count") or 0
            li.setProperty("TotalEpisodes", str(total))
            li.setProperty("WatchedEpisodes", str(watched))
            li.setProperty("UnWatchedEpisodes", str(max(total - watched, 0)))
        if kind == "show" and item.get("child_count") is not None:
            li.setProperty("TotalSeasons", str(item["child_count"]))
    if kind in PLAYABLE:
        li.setProperty("IsPlayable", "true")
    return li


def video_details(li: xbmcgui.ListItem, detail: dict, base: str) -> None:
    """What only an item's details have: genres, studio, rating, cast."""
    if detail["kind"] in AUDIO:
        return
    tag = li.getVideoInfoTag()
    if detail.get("genres"):
        tag.setGenres(detail["genres"])
    if detail.get("studio"):
        tag.setStudios([detail["studio"]])
    if detail.get("content_rating"):
        tag.setMpaa(detail["content_rating"])
    if detail.get("tagline"):
        tag.setTagLine(detail["tagline"])
    if detail.get("original_title"):
        tag.setOriginalTitle(detail["original_title"])
    ids = {}
    if detail.get("tmdb_id"):
        ids["tmdb"] = str(detail["tmdb_id"])
    if detail.get("imdb_id"):
        ids["imdb"] = detail["imdb_id"]
    if ids:
        tag.setUniqueIDs(ids, "tmdb" if "tmdb" in ids else "imdb")
    cast = [
        xbmc.Actor(c["name"], c.get("character") or "", i, image(base, c.get("photo_url"), 300) or "")
        for i, c in enumerate(detail.get("cast") or [])
    ]
    if cast:
        tag.setCast(cast)
    crew = detail.get("crew") or []
    directors = [c["name"] for c in crew if c.get("role") == "director"]
    writers = [c["name"] for c in crew if c.get("role") == "writer"]
    if directors:
        tag.setDirectors(directors)
    if writers:
        tag.setWriters(writers)
