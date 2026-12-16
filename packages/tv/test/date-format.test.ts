import { afterEach, describe, expect, it, vi } from "vitest";
import { setLanguage, type Language } from "../src/i18n";
import {
  DATE_FORMATS,
  dateFormatOf,
  englishOrder,
  inherited,
  regionOf,
  setDateTimeFormats,
  setRegion,
  setServerFormats,
  TIME_FORMATS,
  timeFormatOf,
  uses24Hours,
  writeDate,
  writeTime,
  type DateForm,
  type DateFormat,
  type TimeFormat,
} from "../src/i18n/dates";
// Shared with every app's tests, which must offer the same choices and write the same dates and times.
import fixture from "./fixtures/date-format.json";

const FORMS: DateForm[] = ["full", "long", "short", "weekday"];

/** "2026-12-05" as a local date, at noon. */
function day(iso: string): Date {
  const [y, m, d] = iso.split("-").map(Number);
  return new Date(y!, m! - 1, d!, 12);
}

afterEach(() => {
  setLanguage("en");
  setRegion(() => null);
  setDateTimeFormats("auto", "auto");
  setServerFormats(null, null);
});

describe("the server's default formats, as the shared fixture has them", () => {
  it("are taken while the TV's are Automatic, and only those this app knows", () => {
    for (const c of fixture.serverDefault) {
      const out =
        c.kind === "date" ? inherited(dateFormatOf(c.device), dateFormatOf(c.server)) : inherited(timeFormatOf(c.device), timeFormatOf(c.server));
      expect(out, JSON.stringify(c)).toBe(c.out);
    }
  });

  it("write the dates and times of Automatic", () => {
    const date = day("2026-12-05");
    const evening = new Date(2026, 11, 5, 21, 5);
    setServerFormats("dmy-dots", "24");
    expect(writeDate(date, "full")).toBe("05.12.2026");
    expect(uses24Hours(false)).toBe(true);
    expect(writeTime(evening, uses24Hours(false))).toBe("21:05");
    // What the TV picks still wins.
    setDateTimeFormats("ymd", "12");
    expect(writeDate(date, "full")).toBe("2026-12-05");
    expect(uses24Hours(true)).toBe(false);
    // A format this app doesn't know is Automatic's own rule.
    setDateTimeFormats("auto", "auto");
    setServerFormats("dd.mm.yyyy", "24h");
    expect(writeDate(date, "full")).toBe("Dec 5, 2026");
    expect(uses24Hours(false)).toBe(false);
  });
});

describe("date and time formats, as the shared fixture has them", () => {
  it("offers the choices in the fixture's order", () => {
    expect([...DATE_FORMATS]).toEqual(fixture.dateFormats);
    expect([...TIME_FORMATS]).toEqual(fixture.timeFormats);
  });

  it("finds a tag's region", () => {
    for (const c of fixture.regionOf) expect([c.tag, regionOf(c.tag)]).toEqual([c.tag, c.out]);
  });

  it("orders English by the region", () => {
    for (const c of fixture.englishOrder) expect([c.region, englishOrder(c.region)]).toEqual([c.region, c.out]);
  });

  it("writes each date format", () => {
    for (const c of fixture.dates) {
      setLanguage(c.language as Language);
      for (const form of FORMS) {
        const want = (c as Record<string, string | undefined>)[form];
        if (want === undefined) continue;
        expect([c.language, c.format, c.date, form, writeDate(day(c.date), form, c.format as DateFormat)]).toEqual([c.language, c.format, c.date, form, want]);
      }
    }
  });

  it("writes English's Automatic in the region's order", () => {
    setLanguage("en");
    for (const c of fixture.automaticEnglish) {
      setRegion(() => c.region);
      for (const form of FORMS) {
        expect([c.region, form, writeDate(day(c.date), form, "auto")]).toEqual([c.region, form, (c as Record<string, string | null>)[form]]);
      }
    }
  });

  it("writes Japanese's Automatic with the year first", () => {
    setLanguage("ja");
    for (const c of fixture.automaticJapanese) {
      for (const form of FORMS) {
        expect([c.date, form, writeDate(day(c.date), form, "auto")]).toEqual([c.date, form, (c as Record<string, string>)[form]]);
      }
    }
  });

  it("writes times on the clock picked, else the device's", () => {
    for (const c of fixture.times as { language?: string; format: string; device24: boolean; time: string; out: string }[]) {
      setLanguage((c.language ?? "en") as Language);
      const [h, m] = c.time.split(":").map(Number);
      const at = new Date(2026, 11, 5, h, m);
      const written = writeTime(at, uses24Hours(c.device24, c.format as TimeFormat));
      expect([c.language, c.format, c.device24, c.time, written]).toEqual([c.language, c.format, c.device24, c.time, c.out]);
    }
  });

  it("writes a 12-hour time in Chinese and Japanese with their own words first", () => {
    for (const c of fixture.twelveHourWords) {
      setLanguage(c.language as Language);
      const [h, m] = c.time.split(":").map(Number);
      expect([c.language, c.time, writeTime(new Date(2026, 11, 5, h, m), false)]).toEqual([c.language, c.time, c.out]);
    }
  });

  it("puts Chinese's word for the half of the day first, as Korean does", () => {
    const evening = new Date(2026, 11, 5, 21, 5);
    const morning = new Date(2026, 11, 5, 9, 5);
    setLanguage("zh-CN");
    expect([writeTime(morning, false), writeTime(evening, false), writeTime(evening, true)]).toEqual(["上午9:05", "下午9:05", "21:05"]);
    setLanguage("zh-TW");
    expect(writeTime(evening, false)).toBe("下午9:05");
    setLanguage("ko");
    expect([writeTime(morning, false), writeTime(evening, false)]).toEqual(["오전 9:05", "오후 9:05"]);
    setLanguage("fr");
    expect(writeTime(evening, false)).toBe("9:05 PM");
  });
});

describe("date and time formats kept on the TV", () => {
  it("reads back what was kept, Automatic for anything else", () => {
    expect(dateFormatOf("dmy-dots")).toBe("dmy-dots");
    expect(dateFormatOf("d/m/y")).toBe("auto");
    expect(dateFormatOf(undefined)).toBe("auto");
    expect(timeFormatOf("24")).toBe("24");
    expect(timeFormatOf(24)).toBe("auto");
  });

  it("writes with the formats picked when none is given", () => {
    setDateTimeFormats("ymd", "24");
    expect(writeDate(day("2026-12-05"), "full")).toBe("2026-12-05");
    expect(uses24Hours(false)).toBe(true);
  });

  it("writes French's Automatic as French does", () => {
    setLanguage("fr");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toMatch(/^5 déc\.? 2026$/);
  });

  it("writes German's Automatic as German does, with a period after the day", () => {
    setLanguage("de");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("5. Dez. 2026");
    expect(writeDate(day("2026-12-05"), "weekday", "auto")).toBe("Sa., 5. Dez.");
    // A pick keeps the shared rule, in German's month names.
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 Dezember 2026");
  });

  it("names the month as a date says it in the other languages", () => {
    setLanguage("fr");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 décembre 2026");
    setLanguage("pl");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 grudnia 2026");
    setLanguage("es");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 diciembre 2026");
    setLanguage("tr");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 Aralık 2026");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("5 Ara 2026");
    setLanguage("zh-CN");
    expect(writeDate(day("2026-12-05"), "short", "mdy")).toBe("12月 5");
    // Its whole month's name is another ("十二月"): a date writes the number either way.
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 12月 2026");
    // Japanese names a month by its number, as Chinese does.
    setLanguage("ja");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 12月 2026");
    expect(writeDate(day("2026-12-05"), "full", "mdy")).toBe("12月 5, 2026");
    expect(writeDate(day("2026-12-05"), "weekday", "dmy-dots")).toBe("土 05.12.");
    // Korean writes the month as its number, as Chinese does, and its own order on Automatic.
    setLanguage("ko");
    expect(writeDate(day("2026-12-05"), "short", "mdy")).toBe("12월 5");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 12월 2026");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("2026년 12월 5일");
    expect(writeDate(day("2026-12-05"), "long", "auto")).toBe("2026년 12월 5일");
    expect(writeDate(day("2026-12-05"), "short", "auto")).toBe("12월 5일");
    expect(writeDate(day("2026-12-05"), "weekday", "auto")).toBe("12월 5일 (토)");
  });

  it("names Chinese's, Japanese's and Korean's months by their number on an engine without their data", async () => {
    const real = Intl.DateTimeFormat;
    // An engine that writes English for Japanese, as one without its data does; fresh modules, whose
    // formats aren't kept from the tests before.
    Intl.DateTimeFormat = function (_locales?: string | string[], options?: Intl.DateTimeFormatOptions) {
      return new real("en", options);
    } as unknown as typeof Intl.DateTimeFormat;
    vi.resetModules();
    try {
      const i18n = await import("../src/i18n");
      const dates = await import("../src/i18n/dates");
      i18n.setLanguage("ja");
      expect(dates.writeDate(day("2026-03-05"), "long", "dmy")).toBe("5 3月 2026");
      i18n.setLanguage("zh-TW");
      expect(dates.writeDate(day("2026-03-05"), "short", "mdy")).toBe("3月 5");
      i18n.setLanguage("ko");
      expect(dates.writeDate(day("2026-03-05"), "long", "dmy")).toBe("5 3월 2026");
    } finally {
      Intl.DateTimeFormat = real;
    }
  });

  it("writes Japanese's Automatic as Japanese does: the year first, then the month and the day", () => {
    setLanguage("ja");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("2026年12月5日");
    expect(writeDate(day("2026-12-05"), "long", "auto")).toBe("2026年12月5日");
    expect(writeDate(day("2026-12-05"), "short", "auto")).toBe("12月5日");
    expect(writeDate(day("2026-12-05"), "weekday", "auto")).toBe("12月5日(土)");
  });
});
