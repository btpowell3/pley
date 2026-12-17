"""An audiobook's page, as the web's BookView and the Android app's
BookPages say it: who wrote and reads it, its series, how far the profile
is in it, what Play does, and its parts, or the chapters of a book in one
file. Books play in Kodi's music player (playback.book_queue)."""

from __future__ import annotations

import math

from . import kodi, words

T = kodi.text


def join_names(names) -> str:
    """A list of names as people say it: "A", "A and B", "A, B and C".
    Chinese and Japanese, whose "and" (和, と) is in their own writing, list
    names with "、" and no spaces: "A、B、C"."""
    names = [n for n in names or [] if isinstance(n, str) and n.strip()]
    if len(names) <= 1:
        return names[0] if names else ""
    word = T("book_and")
    if any(0x3000 <= ord(c) <= 0x30FF or 0x3400 <= ord(c) <= 0x9FFF or 0xFF00 <= ord(c) <= 0xFFEF for c in word):
        return "、".join(names)
    return "%s %s %s" % (", ".join(names[:-1]), word, names[-1])


def series_number(value) -> str:
    """A book's place in its series as the language shown writes it: 2,
    2.5 ("2,5" in French), two decimals at most."""
    if float(value) == int(value):
        return kodi.number(int(value))
    found = kodi.decimal(value, 2)
    return found.rstrip("0").rstrip(".,")


def kicker(detail: dict) -> str:
    """The line before the book's facts: "Series X, book 2", "Series X", or
    "Audiobook"."""
    book = detail.get("book") or {}
    series = (book.get("series") or "").strip()
    place = book.get("series_index")
    if series and isinstance(place, (int, float)) and not isinstance(place, bool):
        return T("book_series_place") % (series, series_number(place))
    return series or T("audiobook")


def authors(detail: dict) -> list:
    """Who wrote it: the book's own names, else the listing's."""
    return (detail.get("book") or {}).get("authors") or detail.get("authors") or []


def byline(detail: dict) -> str:
    """"By A and B"; "" when nobody is named."""
    names = join_names(authors(detail))
    return T("book_by") % names if names else ""


def read_by(detail: dict) -> str:
    """"Read by C"; "" when nobody is named."""
    names = join_names((detail.get("book") or {}).get("narrators"))
    return T("book_read_by") % names if names else ""


def heard_ms(parts: list) -> int:
    """How much of a book has been heard: its parts heard to their end, and
    where it is in the others."""
    heard = 0
    for part in parts:
        length = max(part.get("duration_ms") or 0, 0)
        state = words.state(part)
        if state.get("watched"):
            heard += length
        else:
            position = max(state.get("position_ms") or 0, 0)
            heard += min(position, length) if length else position
    return heard


def total_ms(detail: dict, parts: list) -> int:
    """The book's length: its own, else its parts' together."""
    return detail.get("duration_ms") or sum(p.get("duration_ms") or 0 for p in parts)


def finished(parts: list) -> bool:
    """Every part heard to its end: Play says Listen again."""
    return bool(parts) and all(words.state(p).get("watched") for p in parts)


def started(detail: dict, parts: list) -> bool:
    """Part way through: Play says Resume, and From the start is offered."""
    return not finished(parts) and heard_ms(parts) > 0 and total_ms(detail, parts) > 0


def percent(fraction: float) -> str:
    """"37"; never 100 before the end, as on the web."""
    return kodi.number(min(99, int(math.floor(fraction * 100))))


def progress(detail: dict, parts: list, deck=None) -> str:
    """How far the profile is: "37% heard · 7h 2m left", and the part Play
    goes on from with several ("Up to Part 4"); "" when not started."""
    if not started(detail, parts):
        return ""
    total, heard = total_ms(detail, parts), heard_ms(parts)
    found = [T("book_percent_heard") % percent(heard / float(total)), words.time_left(heard, total)]
    if deck and len(parts) > 1 and deck.get("title"):
        found.append(T("book_up_to") % deck["title"])
    return " · ".join(p for p in found if p)


def fraction(detail: dict, parts: list) -> float:
    """How far the profile is, 0 to 1."""
    total = total_ms(detail, parts)
    return min(max(heard_ms(parts) / float(total), 0.0), 1.0) if total else 0.0


def play_label(detail: dict, parts: list) -> str:
    """Resume part way through, Listen again once finished, else Play."""
    if started(detail, parts):
        return T("resume")
    if finished(parts):
        return T("listen_again")
    return T("listen")


def meta(detail: dict, parts: list) -> list:
    """The page's line: the series (or Audiobook), the year, the length,
    and "12 parts" with several. As the item page's (kind, text) pieces."""
    found = [("lead", kicker(detail))]
    if detail.get("year"):
        found.append(("text", str(detail["year"])))
    length = words.duration(total_ms(detail, parts))
    if length:
        found.append(("text", length))
    if len(parts) > 1:
        found.append(("text", kodi.count("parts", len(parts))))
    return found


def credits(detail: dict) -> str:
    """"By A and B · Read by C"."""
    return " · ".join(p for p in (byline(detail), read_by(detail)) if p)


def playable_chapters(file) -> list:
    """The chapters a book's one file is gone through by: those with a
    length, by start; none with fewer than two."""
    found = []
    for chapter in (file or {}).get("chapters") or []:
        start, end = chapter.get("start_ms"), chapter.get("end_ms")
        if isinstance(start, (int, float)) and isinstance(end, (int, float)) and end > start:
            found.append(chapter)
    found.sort(key=lambda c: c["start_ms"])
    return found if len(found) >= 2 else []


def chapter_title(chapter: dict, at: int) -> str:
    """A chapter's own name, else "Chapter 3"."""
    return (chapter.get("title") or "").strip() or T("book_chapter") % (at + 1)


def chapter_at(chapters: list, ms) -> int:
    """The chapter `ms` is in (-1: before the first, or none)."""
    found = -1
    for at, chapter in enumerate(chapters):
        if chapter["start_ms"] > ms:
            break
        found = at
    return found
