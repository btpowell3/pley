/**
 * Dates and times as the Account page's Date format and Time format write
 * them, apart from the language: "5 Dec 2026" or "05.12.2026" in English,
 * a 24-hour clock in a browser set to 12 hours. Every app writes them the
 * same way (packages/tv/test/fixtures/date-format.json,
 * docs/TV_PLATFORMS.md#dates-and-times).
 *
 * Both are kept in this browser, each Automatic until one is picked.
 * Automatic takes the server's default where an administrator chose one
 * (`GET /api/server`'s `date_format` and `time_format`). Else it writes a
 * date as the language shown does, except English,
 * whose order is the region's: month first in the United States and the
 * few regions that write it so, day first everywhere else. Automatic's
 * clock is the browser's: the hour cycle of its first language. Month and
 * weekday names are always the language shown's.
 */
import { currentLanguage, currentLocale, deviceTags, FORMATS_CHANGED, i18n } from "./index";

export const DATE_FORMATS = ["auto", "dmy", "mdy", "dmy-dots", "dmy-slashes", "mdy-slashes", "ymd"] as const;
export type DateFormat = (typeof DATE_FORMATS)[number];
export const TIME_FORMATS = ["auto", "24", "12"] as const;
export type TimeFormat = (typeof TIME_FORMATS)[number];

/**
 * How much of a date is written: "full" with the year ("5 Dec 2026"),
 * "long" with the month's whole name ("5 December 2026"), "short" without
 * the year ("5 Dec"), "weekday" with the day of the week and no year
 * ("Sat 5 Dec").
 */
export type DateForm = "full" | "long" | "short" | "weekday";

/** The regions that write the month before the day in English (CLDR's en-US, en-CA, en-PH and the US's territories). */
const MONTH_FIRST = ["US", "CA", "PH", "PR", "GU", "VI", "AS", "MP", "UM", "FM", "MH", "PW"];

const DATE_KEY = "pley.dateFormat";
const TIME_KEY = "pley.timeFormat";
/** The server's default formats as it last said them: the next visit writes in them before it answers. */
const SERVER_KEY = "pley.serverFormats";

function kept(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

let dateFormat: DateFormat = dateFormatOf(kept(DATE_KEY));
let timeFormat: TimeFormat = timeFormatOf(kept(TIME_KEY));
let serverDate: DateFormat = "auto";
let serverTime: TimeFormat = "auto";

function keptServerFormats(): void {
  try {
    const server = JSON.parse(kept(SERVER_KEY) ?? "null") as { date?: unknown; time?: unknown } | null;
    serverDate = dateFormatOf(server?.date);
    serverTime = timeFormatOf(server?.time);
  } catch {
    // Damaged: Automatic's own until the server says.
    serverDate = "auto";
    serverTime = "auto";
  }
}
keptServerFormats();

// A pick in another tab of this browser shows here too, and so does the server's default another tab heard.
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key !== null && e.key !== DATE_KEY && e.key !== TIME_KEY && e.key !== SERVER_KEY) return;
    dateFormat = dateFormatOf(kept(DATE_KEY));
    timeFormat = timeFormatOf(kept(TIME_KEY));
    keptServerFormats();
    i18n.emit(FORMATS_CHANGED);
  });
}

/** A date format from what was kept; Automatic for anything else. */
export function dateFormatOf(value: unknown): DateFormat {
  return DATE_FORMATS.find((f) => f === value) ?? "auto";
}

/** A time format from what was kept; Automatic for anything else. */
export function timeFormatOf(value: unknown): TimeFormat {
  return TIME_FORMATS.find((f) => f === value) ?? "auto";
}

/** The date format picked in this browser. */
export function pickedDateFormat(): DateFormat {
  return dateFormat;
}

/** The time format picked in this browser. */
export function pickedTimeFormat(): TimeFormat {
  return timeFormat;
}

function keep(key: string, value: string): void {
  try {
    if (value === "auto") localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Private windows may refuse: the choice lasts until the page closes.
  }
  i18n.emit(FORMATS_CHANGED);
}

/** Picks how dates are written in this browser; everything that writes one draws again. */
export function setDateFormat(format: DateFormat): void {
  dateFormat = format;
  keep(DATE_KEY, format);
}

/** Picks a 24- or 12-hour clock in this browser (Automatic: the browser's); everything that writes a time draws again. */
export function setTimeFormat(format: TimeFormat): void {
  timeFormat = format;
  keep(TIME_KEY, format);
}

/**
 * The server's default formats, as `GET /api/server` names them, which
 * Automatic takes (Automatic for one this app doesn't know, or none, from
 * a server before them); everything that writes a date draws again.
 */
export function setServerFormats(date: unknown, time: unknown): void {
  const [nextDate, nextTime] = [dateFormatOf(date), timeFormatOf(time)];
  if (nextDate === serverDate && nextTime === serverTime) return;
  serverDate = nextDate;
  serverTime = nextTime;
  try {
    localStorage.setItem(SERVER_KEY, JSON.stringify({ date: nextDate, time: nextTime }));
  } catch {
    // Private windows may refuse: the next visit waits for the server.
  }
  i18n.emit(FORMATS_CHANGED);
}

/**
 * The format written with: the one picked in this browser, else the
 * server's default, Automatic's own rule ("auto") when it has none either.
 */
export function inherited<F extends DateFormat | TimeFormat>(picked: F, server: F): F {
  return picked === "auto" ? server : picked;
}

/** The server's default formats, as one value (for `useSyncExternalStore`). */
export function serverFormats(): string {
  return `${serverDate} ${serverTime}`;
}

/** Hears a format picked (for `useSyncExternalStore`). */
export function onFormats(listener: () => void): () => void {
  i18n.on(FORMATS_CHANGED, listener);
  return () => i18n.off(FORMATS_CHANGED, listener);
}

/** The region of a language tag ("de-DE", "en_GB", "zh-Hant-TW" → "DE", "GB", "TW"), if it has one. */
export function regionOf(tag: string | null | undefined): string | null {
  const parts = (tag ?? "").trim().replace(/\..*$/, "").split(/[-_]/);
  for (let i = 1; i < parts.length; i++) {
    const part = parts[i]!;
    if (/^[A-Za-z]{2}$/.test(part) || /^\d{3}$/.test(part)) return part.toUpperCase();
  }
  return null;
}

/** English's order in a region: "mdy" in the United States and the regions that write it so (and with none), else "dmy". */
export function englishOrder(region: string | null | undefined): "dmy" | "mdy" {
  return !region || MONTH_FIRST.includes(region.toUpperCase()) ? "mdy" : "dmy";
}

/** The browser's region: a browser has no setting of its own, so its first language's ("en-GB" → GB). */
export function deviceRegion(): string | null {
  return regionOf(deviceTags()[0]);
}

/**
 * Whether the browser keeps a 24-hour clock: the hour cycle of the locale
 * times were written in before Time format ("en-GB" yes, "en-US" no; a
 * French account on an en-US browser keeps French's 24 hours).
 */
export function deviceClock24(): boolean {
  try {
    const cycle = intl({ hour: "numeric" }).resolvedOptions().hourCycle;
    return cycle === "h23" || cycle === "h24";
  } catch {
    return false;
  }
}

/** Whether times are written on a 24-hour clock: the format picked, else the server's, else the browser's (`device24`). */
export function uses24Hours(device24?: boolean, format: TimeFormat = timeFormat): boolean {
  const written = inherited(format, serverTime);
  return written === "auto" ? (device24 ?? deviceClock24()) : written === "24";
}

/** The Intl formats made so far, by locale and options: the guide writes thousands of times. */
const formats = new Map<string, Intl.DateTimeFormat>();

function intl(options: Intl.DateTimeFormatOptions, locale = currentLocale()): Intl.DateTimeFormat {
  const key = `${locale} ${JSON.stringify(options)}`;
  let format = formats.get(key);
  if (!format) {
    format = new Intl.DateTimeFormat(locale, options);
    formats.set(key, format);
  }
  return format;
}

/**
 * A time of day: "21:05" on a 24-hour clock, "9:05 PM" on a 12-hour one
 * (`seconds`: "21:05:09"). On 12 hours the other languages keep their own
 * words for the morning and the afternoon ("下午9:05"), and Japanese counts
 * its hours from 0, as its clocks do ("午後0:05").
 */
export function writeTime(date: Date, hours24 = uses24Hours(), { seconds = false } = {}): string {
  const h = date.getHours();
  const rest = `${pad2(date.getMinutes())}${seconds ? `:${pad2(date.getSeconds())}` : ""}`;
  if (hours24) return `${pad2(h)}:${rest}`;
  if (currentLanguage() === "en") return `${h % 12 === 0 ? 12 : h % 12}:${rest} ${h < 12 ? "AM" : "PM"}`;
  return intl({ hour: "numeric", minute: "2-digit", second: seconds ? "2-digit" : undefined, hourCycle: twelveHourCycle() }).format(date);
}

/** The 12-hour clock's count: from 1 to 12, Japanese's from 0 to 11 (CLDR's, as every app writes it). */
function twelveHourCycle(): "h11" | "h12" {
  return currentLanguage() === "ja" ? "h11" : "h12";
}

/** An hour alone, as a chart's scale writes it: "21" ("21 h" in French) on a 24-hour clock, "9 PM" on a 12-hour one. */
export function writeHour(date: Date, hours24 = uses24Hours()): string {
  const h = date.getHours();
  if (hours24) return currentLanguage() === "en" ? pad2(h) : intl({ hour: "numeric", hourCycle: "h23" }).format(date);
  if (currentLanguage() === "en") return `${h % 12 === 0 ? 12 : h % 12} ${h < 12 ? "AM" : "PM"}`;
  return intl({ hour: "numeric", hourCycle: twelveHourCycle() }).format(date);
}

const AUTOMATIC: Record<DateForm, Intl.DateTimeFormatOptions> = {
  full: { day: "numeric", month: "short", year: "numeric" },
  long: { day: "numeric", month: "long", year: "numeric" },
  short: { day: "numeric", month: "short" },
  weekday: { weekday: "short", day: "numeric", month: "short" },
};

/** `date` as the date format picked (else the server's) writes it, in the language shown. */
export function writeDate(date: Date, form: DateForm, format: DateFormat = dateFormat): string {
  const english = currentLanguage() === "en";
  const written = inherited(format, serverDate);
  const style = written === "auto" && english ? englishOrder(deviceRegion()) : written;
  if (style === "auto" && form === "weekday" && currentLanguage() === "de") return germanWeekday(date);
  // The browser's own locale when it is in the language shown: "fr-CA" keeps its ways.
  if (style === "auto") return intl(AUTOMATIC[form]).format(date);
  return dateIn(style, date, form, english ? ENGLISH : localWords);
}

/**
 * German's weekday and date as every app writes them, "Sa., 5. Dez.": ICU
 * versions disagree on the comma written together, not on the parts.
 */
function germanWeekday(date: Date): string {
  const weekday = intl({ weekday: "short" }).format(date).replace(/\.$/, "");
  return `${weekday}., ${intl({ day: "numeric", month: "short" }).format(date)}`;
}

/** A date and its time of day: "Dec 5, 2026, 9:05 PM". */
export function writeDateTime(date: Date): string {
  return i18n.t("format.dateTime", { date: writeDate(date, "full"), time: writeTime(date) });
}

/** The words a date is written with: the month's name (short or whole) and the weekday's short name. */
interface DateWords {
  month(date: Date, long: boolean): string;
  weekday(date: Date): string;
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

// English's own, so a browser's English ("Sept" in en-GB) doesn't change them.
const ENGLISH: DateWords = {
  month: (date, long) => (long ? MONTHS[date.getMonth()]! : MONTHS[date.getMonth()]!.slice(0, 3)),
  weekday: (date) => DAYS[date.getDay()]!,
};

/*
 * The other languages' names come from Intl. A month's name is taken from
 * the day and month written together: that keeps Polish's "grudnia", the
 * month's name as a date says it, where the month alone is "grudzień", and
 * leaves out Spanish's "de" ("5 de diciembre"). Chinese and Japanese name a
 * month by its number, "12月", and Korean "12월", as Android and Apple write
 * it: not as Intl does, whose parts give it without its 月, whose whole name
 * may be another ("十二月"), and which writes English ("Dec") on a browser
 * without their data. Another language that names it by its number takes
 * the month alone, short, as Intl writes it.
 */
const localWords: DateWords = {
  month(date, long) {
    const lang = currentLanguage();
    if (lang === "ja" || lang.startsWith("zh")) return `${date.getMonth() + 1}月`;
    if (lang === "ko") return `${date.getMonth() + 1}월`;
    const alone = intl({ month: "short" }).format(date);
    if (/\d/.test(alone)) return alone;
    const parts = intl({ day: "numeric", month: long ? "long" : "short" }).formatToParts(date);
    return parts.find((part) => part.type === "month")?.value ?? "";
  },
  weekday: (date) => intl({ weekday: "short" }).format(date),
};

function dateIn(style: Exclude<DateFormat, "auto">, date: Date, form: DateForm, words: DateWords): string {
  const d = date.getDate();
  const y = date.getFullYear();
  const dd = pad2(d);
  const mm = pad2(date.getMonth() + 1);
  const whole = form === "full" || form === "long";
  const day = form === "weekday" ? `${words.weekday(date)} ` : "";
  switch (style) {
    case "dmy": {
      const month = words.month(date, form === "long");
      return whole ? `${d} ${month} ${y}` : `${day}${d} ${month}`;
    }
    case "mdy": {
      const month = words.month(date, form === "long");
      if (whole) return `${month} ${d}, ${y}`;
      return form === "weekday" ? `${words.weekday(date)}, ${month} ${d}` : `${month} ${d}`;
    }
    case "dmy-dots":
      return whole ? `${dd}.${mm}.${y}` : `${day}${dd}.${mm}.`;
    case "dmy-slashes":
      return whole ? `${dd}/${mm}/${y}` : `${day}${dd}/${mm}`;
    case "mdy-slashes":
      return whole ? `${mm}/${dd}/${y}` : `${day}${mm}/${dd}`;
    case "ymd":
      return whole ? `${y}-${mm}-${dd}` : `${day}${mm}-${dd}`;
  }
}

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}
