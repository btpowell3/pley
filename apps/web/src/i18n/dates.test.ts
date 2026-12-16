import { afterEach, describe, expect, it } from "vitest";
import { FORMATS_CHANGED, i18n, setLanguage, type Language } from ".";
// Read as text: the server's image builds the web app without packages/tv.
import raw from "../../../../packages/tv/test/fixtures/date-format.json?raw";
import {
  DATE_FORMATS,
  dateFormatOf,
  deviceClock24,
  deviceRegion,
  englishOrder,
  inherited,
  pickedDateFormat,
  regionOf,
  setDateFormat,
  setServerFormats,
  setTimeFormat,
  TIME_FORMATS,
  timeFormatOf,
  uses24Hours,
  writeDate,
  writeDateTime,
  writeHour,
  writeTime,
  type DateForm,
  type DateFormat,
  type TimeFormat,
} from "./dates";

interface Fixture {
  dateFormats: string[];
  timeFormats: string[];
  regionOf: { tag: string | null; out: string | null }[];
  englishOrder: { region: string | null; out: string }[];
  dates: ({ language: string; date: string; format: string } & Partial<Record<DateForm, string>>)[];
  automaticEnglish: ({ region: string | null; date: string } & Record<DateForm, string>)[];
  times: { language?: string; format: string; device24: boolean; time: string; out: string }[];
  automaticJapanese: ({ date: string } & Record<DateForm, string>)[];
  twelveHourWords: { language: string; time: string; out: string }[];
  serverDefault: { kind: "date" | "time"; device: string; server: string | null; out: string }[];
}
const fixture = JSON.parse(raw) as Fixture;

const FORMS: DateForm[] = ["full", "long", "short", "weekday"];

/** "2026-12-05" as a local date, at noon. */
function day(iso: string): Date {
  const [y, m, d] = iso.split("-").map(Number);
  return new Date(y!, m! - 1, d, 12);
}

/** The browser's languages, as `navigator.languages` gives them. */
function browserLanguages(tags: string[]) {
  Object.defineProperty(navigator, "languages", { value: tags, configurable: true });
}

afterEach(async () => {
  await setLanguage("en");
  delete (navigator as { languages?: unknown }).languages;
  setDateFormat("auto");
  setTimeFormat("auto");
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

  it("writes each date format", async () => {
    for (const c of fixture.dates) {
      await setLanguage(c.language as Language);
      for (const form of FORMS) {
        const want = c[form];
        if (want === undefined) continue;
        const got = writeDate(day(c.date), form, c.format as DateFormat);
        expect([c.language, c.format, c.date, form, got]).toEqual([c.language, c.format, c.date, form, want]);
      }
    }
  });

  it("writes English's Automatic in the region's order", () => {
    for (const c of fixture.automaticEnglish) {
      browserLanguages(c.region ? [`en-${c.region}`] : ["en"]);
      for (const form of FORMS) {
        expect([c.region, form, writeDate(day(c.date), form, "auto")]).toEqual([c.region, form, c[form]]);
      }
    }
  });

  it("writes times on the clock picked, else the browser's", async () => {
    for (const c of fixture.times) {
      await setLanguage((c.language ?? "en") as Language);
      const [h, m] = c.time.split(":").map(Number);
      const at = new Date(2026, 11, 5, h, m);
      const got = writeTime(at, uses24Hours(c.device24, c.format as TimeFormat));
      expect([c.language, c.format, c.device24, c.time, got]).toEqual([c.language, c.format, c.device24, c.time, c.out]);
    }
  });

  it("writes Japanese's Automatic with the year first", async () => {
    await setLanguage("ja");
    for (const c of fixture.automaticJapanese) {
      for (const form of FORMS) expect([c.date, form, writeDate(day(c.date), form, "auto")]).toEqual([c.date, form, c[form]]);
    }
  });

  it("writes a 12-hour time in Chinese and Japanese with their own words first", async () => {
    for (const c of fixture.twelveHourWords) {
      await setLanguage(c.language as Language);
      const [h, m] = c.time.split(":").map(Number);
      expect([c.language, c.time, writeTime(new Date(2026, 11, 5, h, m), false)]).toEqual([c.language, c.time, c.out]);
    }
  });
});

describe("the server's default formats", () => {
  afterEach(() => setServerFormats(null, null));

  it("are taken while the browser's are Automatic, and only those this app knows", () => {
    for (const c of fixture.serverDefault) {
      const out =
        c.kind === "date" ? inherited(dateFormatOf(c.device), dateFormatOf(c.server)) : inherited(timeFormatOf(c.device), timeFormatOf(c.server));
      expect(out, JSON.stringify(c)).toBe(c.out);
    }
  });

  it("write Automatic's dates and times, are kept for the next visit, and tell the pages", () => {
    let told = 0;
    const hear = () => told++;
    i18n.on(FORMATS_CHANGED, hear);
    try {
      setServerFormats("dmy-dots", "24");
      expect(told).toBe(1);
      expect(writeDate(day("2026-12-05"), "full")).toBe("05.12.2026");
      expect(uses24Hours(false)).toBe(true);
      expect(JSON.parse(localStorage.getItem("pley.serverFormats")!)).toEqual({ date: "dmy-dots", time: "24" });
      // The same again tells no one.
      setServerFormats("dmy-dots", "24");
      expect(told).toBe(1);
      // What the browser picks still wins.
      setDateFormat("ymd");
      setTimeFormat("12");
      expect(writeDate(day("2026-12-05"), "full")).toBe("2026-12-05");
      expect(uses24Hours(true)).toBe(false);
    } finally {
      i18n.off(FORMATS_CHANGED, hear);
      setDateFormat("auto");
      setTimeFormat("auto");
    }
    // One this app doesn't know is Automatic's own rule.
    setServerFormats("dd.mm.yyyy", "24h");
    expect(uses24Hours(false)).toBe(false);
  });
});

describe("date and time formats kept in the browser", () => {
  it("reads back what was kept, Automatic for anything else", () => {
    expect(dateFormatOf("dmy-dots")).toBe("dmy-dots");
    expect(dateFormatOf("d/m/y")).toBe("auto");
    expect(dateFormatOf(null)).toBe("auto");
    expect(timeFormatOf("24")).toBe("24");
    expect(timeFormatOf(24)).toBe("auto");
  });

  it("keeps a pick, writes with it, and tells the pages", () => {
    let told = 0;
    const listener = () => told++;
    i18n.on(FORMATS_CHANGED, listener);
    try {
      setDateFormat("ymd");
      setTimeFormat("24");
    } finally {
      i18n.off(FORMATS_CHANGED, listener);
    }
    expect(told).toBe(2);
    expect(pickedDateFormat()).toBe("ymd");
    expect(localStorage.getItem("pley.dateFormat")).toBe("ymd");
    expect(writeDate(day("2026-12-05"), "full")).toBe("2026-12-05");
    expect(uses24Hours(false)).toBe(true);
    expect(writeDateTime(new Date(2026, 11, 5, 21, 5))).toBe("2026-12-05, 21:05");
    setDateFormat("auto");
    expect(localStorage.getItem("pley.dateFormat")).toBeNull();
  });

  it("takes the region and the clock from the browser's first language", () => {
    browserLanguages(["en-GB", "en-US"]);
    expect(deviceRegion()).toBe("GB");
    expect(deviceClock24()).toBe(true);
    browserLanguages(["en-US"]);
    expect(deviceRegion()).toBe("US");
    expect(deviceClock24()).toBe(false);
  });

  it("writes an hour alone on either clock", () => {
    expect(writeHour(new Date(2026, 11, 5, 21), true)).toBe("21");
    expect(writeHour(new Date(2026, 11, 5, 0), false)).toBe("12 AM");
    expect(writeTime(new Date(2026, 11, 5, 21, 5, 9), false, { seconds: true })).toBe("9:05:09 PM");
    expect(writeTime(new Date(2026, 11, 5, 9, 5, 9), true, { seconds: true })).toBe("09:05:09");
  });
});

describe("dates in the other languages", () => {
  it("writes French's Automatic as French does", async () => {
    await setLanguage("fr");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toMatch(/^5 déc\.? 2026$/);
  });

  it("writes German's Automatic as German does, with a period after the day", async () => {
    await setLanguage("de");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("5. Dez. 2026");
    expect(writeDate(day("2026-12-05"), "long", "auto")).toBe("5. Dezember 2026");
    expect(writeDate(day("2026-12-05"), "weekday", "auto")).toBe("Sa., 5. Dez.");
  });

  it("writes Turkish's Automatic as Turkish does, day first", async () => {
    await setLanguage("tr");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("5 Ara 2026");
    expect(writeDate(day("2026-12-05"), "long", "auto")).toBe("5 Aralık 2026");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 Aralık 2026");
    expect(writeTime(new Date(2026, 11, 5, 21, 5), true)).toBe("21:05");
  });

  it("writes Japanese's Automatic as Japanese does, year first, and its month as a number", async () => {
    await setLanguage("ja");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("2026年12月5日");
    expect(writeDate(day("2026-12-05"), "short", "auto")).toBe("12月5日");
    expect(writeDate(day("2026-12-05"), "weekday", "auto")).toBe("12月5日(土)");
    // A format picked writes the month as Japanese names it: "12月", not Intl's bare "12".
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 12月 2026");
    expect(writeDate(day("2026-12-05"), "full", "ymd")).toBe("2026-12-05");
    expect(writeTime(new Date(2026, 11, 5, 21, 5), false)).toBe("午後9:05");
    expect(writeTime(new Date(2026, 11, 5, 21, 5), true)).toBe("21:05");
  });

  it("names Chinese's, Japanese's and Korean's months by their number in a browser without their data", async () => {
    const real = Intl.DateTimeFormat;
    // A browser that writes English for Japanese, as one without its data does; a locale of its own, whose
    // formats aren't kept from the tests before.
    Intl.DateTimeFormat = function (_locales?: string | string[], options?: Intl.DateTimeFormatOptions) {
      return new real("en", options);
    } as unknown as typeof Intl.DateTimeFormat;
    try {
      browserLanguages(["ja-u-ca-gregory", "zh-TW-u-ca-gregory", "ko-u-ca-gregory"]);
      await setLanguage("ja");
      expect(writeDate(day("2026-03-05"), "long", "dmy")).toBe("5 3月 2026");
      await setLanguage("zh-TW");
      expect(writeDate(day("2026-03-05"), "short", "mdy")).toBe("3月 5");
      await setLanguage("ko");
      expect(writeDate(day("2026-03-05"), "long", "dmy")).toBe("5 3월 2026");
    } finally {
      Intl.DateTimeFormat = real;
    }
  });

  it("writes Korean's Automatic as Korean does, the year first and the weekday after", async () => {
    await setLanguage("ko");
    expect(writeDate(day("2026-12-05"), "full", "auto")).toBe("2026년 12월 5일");
    expect(writeDate(day("2026-12-05"), "short", "auto")).toBe("12월 5일");
    expect(writeDate(day("2026-12-05"), "weekday", "auto")).toBe("12월 5일 (토)");
    // On 12 hours, 오전 or 오후 comes before the time.
    expect(writeTime(new Date(2026, 11, 5, 21, 5), false)).toBe("오후 9:05");
    expect(writeTime(new Date(2026, 11, 5, 21, 5), true)).toBe("21:05");
  });

  it("names the month as a date says it", async () => {
    await setLanguage("fr");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 décembre 2026");
    await setLanguage("pl");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 grudnia 2026");
    await setLanguage("es");
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 diciembre 2026");
    await setLanguage("zh-CN");
    expect(writeDate(day("2026-12-05"), "short", "mdy")).toBe("12月 5");
    // Its whole month's name is another ("十二月"): a date writes the number either way.
    expect(writeDate(day("2026-12-05"), "long", "dmy")).toBe("5 12月 2026");
  });

  it("keeps each language's words for the morning and the afternoon on 12 hours", async () => {
    await setLanguage("zh-CN");
    expect(writeTime(new Date(2026, 11, 5, 21, 5), false)).toContain("9:05");
    expect(writeTime(new Date(2026, 11, 5, 21, 5), true)).toBe("21:05");
  });
});
