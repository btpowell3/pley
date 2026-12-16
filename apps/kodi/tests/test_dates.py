"""Dates and times as Kodi's Regional settings have them (dates.py), written
as every Pley app writes the same styles
(packages/tv/test/fixtures/date-format.json)."""

import datetime
import json
import os
import unittest

import support
from pley import dates, i18n, kodi

FIXTURE = os.path.join(support.HERE, "..", "..", "..", "packages", "tv", "test", "fixtures", "date-format.json")

with open(FIXTURE, encoding="utf-8") as f:
    CASES = json.load(f)

ENGLISH = i18n.Words("en")
# Kodi's long date formats that put the day, or the month, first.
LONG = {"dmy": "%A, %d %B %Y", "mdy": "%A, %B %d, %Y"}
# The add-on writes no date with the month's whole name: Kodi's lists and
# windows show the year, or the day, with the short one.
FORMS = ("full", "short", "weekday")


def written(order, text, form):
    found = datetime.date.fromisoformat(text)
    return dates.write_date(
        order,
        found.year,
        found.month,
        found.day,
        found.weekday(),
        form,
        lambda n: ENGLISH.text(kodi.MONTHS[n - 1]),
        lambda n: ENGLISH.text(kodi.WEEKDAYS[n]),
    )


class FixtureTest(unittest.TestCase):
    def test_english_named_dates(self):
        cases = [c for c in CASES["dates"] if c["language"] == "en" and c["format"] in ("dmy", "mdy")]
        self.assertTrue(cases)
        for case in cases:
            for form in FORMS:
                with self.subTest(date=case["date"], format=case["format"], form=form):
                    self.assertEqual(written(dates.order_of(LONG[case["format"]]), case["date"], form), case[form])

    def test_english_takes_the_order_of_kodis_long_date(self):
        # Kodi's long date format standing for the device's region: one that
        # puts the day first is a region that does; none, no region.
        for case in CASES["automaticEnglish"]:
            datelong = "" if case["region"] is None else LONG["mdy" if case["region"] == "US" else "dmy"]
            for form in FORMS:
                with self.subTest(region=case["region"], form=form):
                    self.assertEqual(written(dates.order_of(datelong), case["date"], form), case[form])

    def test_times_with_kodis_clock_for_the_devices(self):
        clocks = {True: "%H:%M:%S", False: "%I:%M:%S %p"}
        # A 12-hour clock's words are Kodi's region's (meridiem_of), not the language's: a time with no
        # language is English's, AM and PM; a Korean region's are 오전 and 오후.
        regions = {"en": "", "ko": "오전/오후"}
        for case in CASES["times"]:
            hour, minute = (int(part) for part in case["time"].split(":"))
            hours_24 = dates.hours24(clocks[case["device24"]]) if case["format"] == "auto" else case["format"] == "24"
            marks = dates.meridiem_of(regions[case.get("language", "en")])
            with self.subTest(case=case):
                self.assertEqual(dates.write_time(hour, minute, hours_24, marks), case["out"])

    def test_chinese_and_japanese_twelve_hour_times(self):
        # Kodi's region in each language gives its words for morning and afternoon.
        meridiem = {"ja": "午前/午後", "zh-CN": "上午/下午", "zh-TW": "上午/下午"}
        for case in CASES["twelveHourWords"]:
            hour, minute = (int(part) for part in case["time"].split(":"))
            marks = dates.meridiem_of(meridiem[case["language"]])
            with self.subTest(case=case):
                self.assertEqual(dates.write_time(hour, minute, False, marks), case["out"])


class KodiRegionTest(unittest.TestCase):
    def test_the_order_of_long_dates(self):
        self.assertEqual(dates.order_of("%A, %d %B %Y"), "dmy")
        self.assertEqual(dates.order_of("%A, %d. %B %Y"), "dmy")
        self.assertEqual(dates.order_of("%A, %-d %B %Y"), "dmy")
        self.assertEqual(dates.order_of("%A, %B %d, %Y"), "mdy")
        self.assertEqual(dates.order_of("%Y年%B%d日"), "mdy")
        self.assertEqual(dates.order_of("%A"), "mdy", "month first when it can't tell")
        self.assertEqual(dates.order_of(""), "mdy")
        self.assertEqual(dates.order_of(None), "mdy")

    def test_kodis_clock(self):
        self.assertTrue(dates.hours24("%H:%M:%S"))
        self.assertTrue(dates.hours24("%H:%M"))
        self.assertTrue(dates.hours24(""), "a 24-hour clock when Kodi doesn't say")
        self.assertFalse(dates.hours24("%I:%M:%S %p"))
        self.assertFalse(dates.hours24("%I:%M:%S"))
        self.assertFalse(dates.hours24("%H:%M %p"))
        self.assertEqual(dates.meridiem_of("AM/PM"), ("AM", "PM"))
        self.assertEqual(dates.meridiem_of("a.m./p.m."), ("a.m.", "p.m."))
        self.assertEqual(dates.meridiem_of("/"), ("AM", "PM"))
        self.assertEqual(dates.write_time(9, 5, False, ("a.m.", "p.m.")), "9:05 a.m.")
        self.assertEqual(dates.write_time(0, 5, True), "00:05")
        self.assertEqual(dates.write_time(21, 5, False, ("AM", "PM")), "9:05 PM", "Kodi's own words where they're English")
        # The region's words decide how the hours count, whatever the add-on's language.
        self.assertEqual(dates.write_time(12, 5, False, ("午前", "午後")), "午後0:05", "Japanese's words count from 0")
        self.assertEqual(dates.write_time(0, 5, False, ("午前", "午後")), "午前0:05")
        self.assertEqual(dates.write_time(12, 5, False, ("上午", "下午")), "下午12:05", "Chinese's count from 12")
        self.assertEqual(dates.write_time(0, 5, False, ("上午", "下午")), "上午12:05")
        self.assertEqual(dates.write_time(21, 5, False, ("오전", "오후")), "오후 9:05", "Korean's first, with a space")
        self.assertEqual(dates.write_time(12, 0, False, ("오전", "오후")), "오후 12:00", "Korean's count from 12")
        self.assertEqual(dates.write_time(0, 30, False, ("오전", "오후")), "오전 12:30")


if __name__ == "__main__":
    unittest.main()
