"""Live TV's Recordings (docs/API.md, "Recordings"): the recordings the
server made from the guide, in the rows every app shows them in, and where
each plays from. Recording, keeping and deleting are the web app's: the
add-on lists recordings and plays them.

A recording done is an item of its own (its `item_id`), which plays as any
title does; its item page isn't one to open, so a recording always plays.
"""

from __future__ import annotations

import time

from . import api, kodi, livetv, words
from .listing import image

PATH = "/api/live/recordings"
# Recently recorded holds this many, the newest.
RECENT = 20
# The picture of a recording: the guide's, or a frame of it.
THUMB = "/api/items/%d/images/thumb"
# A recording's item is a movie to the server: it plays as one (no Next
# episode after it), whatever the guide calls it.
KIND = "movie"


def fetch(client) -> list:
    """GET /api/live/recordings: the recordings the profile sees, those
    that aren't what is expected left out; none from a server from before
    recordings."""
    try:
        found = client.get(PATH)
    except api.ApiError as e:
        if e.status == 404:
            return []
        raise
    return [r for r in found if isinstance(r, dict) and r.get("id") is not None] if isinstance(found, list) else []


def plays(recording: dict) -> bool:
    """Only a recording done, with its item, plays."""
    return recording.get("state") == "done" and recording.get("item_id") is not None


def start_ms(recording: dict) -> int:
    """Where it plays from: where it was stopped, unless it was watched."""
    if recording.get("watched"):
        return 0
    return int(recording.get("position_ms") or 0)


def newest(recording: dict) -> tuple:
    """Newest first by start, the later id first on the same start."""
    return (recording.get("start") or 0, recording.get("id") or 0)


def rows(found: list) -> dict:
    """The Recordings view's rows, as every app has them (the rule
    packages/tv/test/fixtures/recordings.json pins): `recent`, the newest
    RECENT; `shows`, what isn't a film by its `group`, each {group, title,
    count, unwatched, latest, episodes} titled as its newest and its
    episodes newest first, the shows ordered by their newest; `films`,
    newest first; `empty` when nothing plays."""
    playing = sorted((r for r in found if plays(r)), key=newest, reverse=True)
    groups = {}
    for recording in playing:
        if not recording.get("film"):
            groups.setdefault(recording.get("group") or "", []).append(recording)
    shows = [
        {
            "group": group,
            "title": episodes[0].get("title") or "",
            "count": len(episodes),
            "unwatched": sum(1 for r in episodes if not r.get("watched")),
            "latest": episodes[0],
            "episodes": episodes,
        }
        for group, episodes in groups.items()
    ]
    shows.sort(key=lambda show: newest(show["latest"]), reverse=True)
    return {
        "recent": playing[:RECENT],
        "shows": shows,
        "films": [r for r in playing if r.get("film")],
        "empty": not playing,
    }


def show_of(found: list, group: str):
    """The show of `group` among `found`'s rows, or None once it has gone."""
    return next((show for show in rows(found)["shows"] if show["group"] == group), None)


# ------------------------------------------------------------ what it says


def numbered(recording: dict) -> str:
    """An episode's number and its own title: "S1 · E2 · Pilot". A season
    the guide gives without an episode numbers nothing."""
    episode = recording.get("episode")
    number = words.episode_label(recording.get("season"), episode) if episode is not None else ""
    return " · ".join(p for p in (number, recording.get("subtitle") or "") if p)


def _aired(recording: dict, now) -> list:
    start = recording.get("start")
    day = livetv.day(start, time.time() if now is None else now) if start else ""
    clock = livetv.clock(start) if start and not numbered(recording) else ""
    return [recording.get("channel_name") or "", day, clock]


def aired(recording: dict, now=None) -> str:
    """The channel and the day it was recorded: "Pley News · Yesterday".
    With neither a number nor a title of its own, the time too: "Pley News ·
    Yesterday · 1:19 PM", or two of one day would read the same."""
    return " · ".join(p for p in _aired(recording, now) if p)


def line(recording: dict, now=None) -> str:
    """What a tile says under the title: an episode's number and its own
    title, else its own title, else the day, the time and the channel, last:
    a long line is cut at its end, and the time tells two of one day apart."""
    channel, *when = _aired(recording, now)
    return numbered(recording) or " · ".join(p for p in (*when, channel) if p)


def picture(base: str, recording: dict, width: int):
    return image(base, THUMB % recording["item_id"], width) if recording.get("item_id") is not None else None


def resumes(recording: dict) -> bool:
    """Whether its tile shows how far it was watched."""
    return start_ms(recording) > 0 and bool(recording.get("duration_ms"))


def episodes(count: int) -> str:
    """"12 episodes", in the language shown."""
    return kodi.count("episodes", count)
