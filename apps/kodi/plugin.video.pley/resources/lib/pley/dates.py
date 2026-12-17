"""Dates and times as Kodi's Regional settings have them (Settings →
Interface → Regional), written the way every Pley app writes the same
styles (packages/tv/test/fixtures/date-format.json).

The add-on keeps no Date format or Time format of its own: Kodi's region is
where its users already set them. Times follow Kodi's time format, 12 or 24
hours, and its words for morning and afternoon, in every language. Dates keep the month's name: English takes its
order (5 Dec 2026 or Dec 5, 2026) from Kodi's long date format, the other
languages write a date their own way (strings.po). Kodi offers none of the
numeric styles (05.12.2026, 2026-12-05): its short date format is numeric
in every region, and following it would turn every date into numbers.
Month and weekday names are always Pley's, in the language shown: the
caller gives them, from the strings.po files, never strftime's, which are
the C library's.

No Kodi here: words.py and livetv.py read Kodi's region and the names."""

from __future__ import annotations

import re

# A field of Kodi's formats, in strftime's terms as getRegion gives them:
# "%d", or "%-d" and "%#d" without the zero.
_FIELD = re.compile(r"%[-#_0^]?([A-Za-z])")
_STRFTIME = {"d": "d", "e": "d", "m": "m", "b": "M", "B": "M", "h": "M", "Y": "y", "y": "y", "A": "w", "a": "w"}


def _fields(pattern) -> list:
    """The fields of `pattern`, in order, as (kind, letter): a day (d), a
    month (m), a month's name (M), a year (y), a weekday (w), or another
    field (?), with its strftime letter."""
    text = pattern if isinstance(pattern, str) else ""
    return [(_STRFTIME.get(letter, "?"), letter) for letter in _FIELD.findall(text)]


def order_of(datelong) -> str:
    """Day or month first, as Kodi's long date format writes it ("%A, %d %B
    %Y" → "dmy", "%A, %B %d, %Y" → "mdy"); month first when it doesn't say,
    as English writes a date with no region."""
    kinds = [kind for kind, _ in _fields(datelong) if kind in ("d", "m", "M")]
    return "dmy" if "d" in kinds and len(kinds) > 1 and kinds[0] == "d" else "mdy"


def hours24(time_format) -> bool:
    """Whether Kodi's time format ("%H:%M:%S", "%I:%M:%S %p") is a 24-hour
    clock: not when it has a 12-hour hour or a morning and afternoon. A
    24-hour clock when Kodi doesn't say."""
    return not any(letter in "IlpP" for _, letter in _fields(time_format))


def meridiem_of(text) -> tuple:
    """Kodi's words for morning and afternoon ("AM/PM", as getRegion gives
    them); AM and PM when it has none."""
    found = [part.strip() for part in (text or "").split("/")]
    return (found[0], found[1]) if len(found) == 2 and all(found) else ("AM", "PM")


def _wide(mark: str) -> bool:
    """Whether `mark` is Chinese or Japanese writing (CJK punctuation, kana, a
    CJK character or a full-width form), as the add-on's sentences test it."""
    return any(0x3000 <= ord(c) <= 0x30FF or 0x3400 <= ord(c) <= 0x9FFF or 0xFF00 <= ord(c) <= 0xFFEF for c in mark)


def _hangul(mark: str) -> bool:
    """Whether `mark` is Korean writing: Hangul syllables or letters."""
    return any(0xAC00 <= ord(c) <= 0xD7A3 or 0x1100 <= ord(c) <= 0x11FF or 0x3130 <= ord(c) <= 0x318F for c in mark)


def write_time(hour: int, minute: int, hours_24: bool, meridiem=("AM", "PM")) -> str:
    """A time of day: "21:05", "09:05" on a 24-hour clock; "9:05 PM",
    "12:30 AM" on a 12-hour one. Chinese and Japanese words for morning and
    afternoon (a region in either language) go first, with no space, as
    every Pley app writes them: "下午9:05", "午後9:05". Japanese's words,
    午前 and 午後, count the hours from 0, as CLDR does: "午後0:00" at
    noon, where Chinese writes "下午12:00". Korean's, 오전 and 오후, go
    first too, with a space, and count from 1 to 12: "오후 9:05", "오전
    12:30". The words decide, not the add-on's language: they are the
    region's, and its hours go with them."""
    if hours_24:
        return "%02d:%02d" % (hour, minute)
    mark = meridiem[0 if hour < 12 else 1]
    if _wide(mark):
        shown = hour % 12 if mark in ("午前", "午後") else hour % 12 or 12
        return "%s%d:%02d" % (mark, shown, minute)
    if _hangul(mark):
        return "%s %d:%02d" % (mark, hour % 12 or 12, minute)
    return "%d:%02d %s" % (hour % 12 or 12, minute, mark)


def write_date(order: str, year: int, month: int, day: int, weekday: int, form: str, month_name, weekday_name) -> str:
    """A date with the month's name, day first ("dmy") or month first
    ("mdy"), in a form: "full" with the year ("5 Dec 2026", "Dec 5, 2026"),
    "short" without it ("5 Dec", "Dec 5"), "weekday" with the day of the
    week ("Sat 5 Dec", "Sat, Dec 5"). `weekday` counts from Monday, 0, as
    Python's dates do; `month_name(month)` and `weekday_name(weekday)` give
    the language shown's short names."""
    name = month_name(month)
    if order == "dmy":
        if form == "full":
            return "%d %s %d" % (day, name, year)
        return "%s %d %s" % (weekday_name(weekday), day, name) if form == "weekday" else "%d %s" % (day, name)
    if form == "full":
        return "%s %d, %d" % (name, day, year)
    return "%s, %s %d" % (weekday_name(weekday), name, day) if form == "weekday" else "%s %d" % (name, day)
