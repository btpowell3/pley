/**
 * The languages the web app is in, with i18next.
 *
 * Each language's words are in `locales/<language>/<namespace>.json`.
 * English is in the main bundle, but for the namespaces of pages that load
 * on demand (`LazyResources`), which come with those pages
 * ({@link loadNamespaces}). The other languages load when first shown, all
 * the namespaces wanted so far at once. English is also the fallback for a
 * word missing elsewhere.
 *
 * The language shown is the account's own choice, else this device's (one
 * picked with the globe before signing in, else the first of the browser's
 * languages that Pley has), else the server language (Settings → General),
 * else English ({@link pickLanguage}). The last one shown is remembered on
 * the device, so the next visit starts in it before the server has
 * answered.
 */
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import { en, type LazyNamespace } from "./resources";

export const LANGUAGES = ["en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko"] as const;
export type Language = (typeof LANGUAGES)[number];

const STORAGE_KEY = "pley.language";
/** A language picked on this device (the globe of the pages before signing in). */
const DEVICE_KEY = "pley.deviceLanguage";

/** Every catalog the main bundle doesn't carry, to load when wanted. */
const catalogs = import.meta.glob<{ default: Record<string, unknown> }>([
  "./locales/*/*.json",
  "!./locales/en/common.json",
  "!./locales/en/components.json",
  "!./locales/en/item.json",
  "!./locales/en/pages.json",
  "!./locales/en/player.json",
  "!./locales/en/requests.json",
]);

/** The globe's mark for a language: its letters ("FR"), or for Chinese its script ("简", "繁"). */
export function languageMark(language: Language): string {
  return language === "zh-CN" ? "简" : language === "zh-TW" ? "繁" : language.toUpperCase();
}

/** The language Pley has for a tag ("fr-CA" → "fr", "zh-Hant" → "zh-TW"), if any. */
export function supportedLanguage(tag: string | null | undefined): Language | undefined {
  const [base, ...rest] = (tag ?? "").trim().toLowerCase().split(/[-_]/);
  // Chinese is two languages: Traditional by its script or a region that writes it.
  if (base === "zh") return rest.some((part) => ["hant", "tw", "hk", "mo"].includes(part)) ? "zh-TW" : "zh-CN";
  return LANGUAGES.find((language) => language === base);
}

/** The browser's (or the desktop's) languages, the one it prefers first. */
export function deviceTags(): readonly string[] {
  if (typeof navigator === "undefined") return [];
  return navigator.languages?.length ? navigator.languages : navigator.language ? [navigator.language] : [];
}

/** The first of the browser's (or the desktop's) languages that Pley has. */
export function deviceLanguage(): Language | undefined {
  for (const tag of deviceTags()) {
    const language = supportedLanguage(tag);
    if (language) return language;
  }
  return undefined;
}

let deviceChoice: Language | undefined = (() => {
  try {
    return supportedLanguage(localStorage.getItem(DEVICE_KEY));
  } catch {
    return undefined;
  }
})();
const deviceChoiceListeners = new Set<() => void>();

/** The language picked on this device, if one was. */
export function deviceChoiceLanguage(): Language | undefined {
  return deviceChoice;
}

/** Picks this device's language (`null`: the browser's again), remembered on the device. */
export function setDeviceLanguage(language: Language | null): void {
  deviceChoice = language ?? undefined;
  try {
    if (language) localStorage.setItem(DEVICE_KEY, language);
    else localStorage.removeItem(DEVICE_KEY);
  } catch {
    // Private windows may refuse: the choice lasts until the page closes.
  }
  deviceChoiceListeners.forEach((listener) => listener());
}

/** Hears the device's choice change (for `useSyncExternalStore`). */
export function onDeviceLanguage(listener: () => void): () => void {
  deviceChoiceListeners.add(listener);
  return () => void deviceChoiceListeners.delete(listener);
}

/** What "Automatic" stands for here: this device's choice, else {@link browserLanguage}. */
export function automaticLanguage(server: string | null | undefined): Language {
  return deviceChoice ?? browserLanguage(server);
}

/** The browser's language where Pley has it, else the server language, else English. */
export function browserLanguage(server: string | null | undefined): Language {
  return deviceLanguage() ?? supportedLanguage(server) ?? "en";
}

/** The language to show: the account's, else {@link automaticLanguage}. */
export function pickLanguage(account: string | null | undefined, server: string | null | undefined): Language {
  return supportedLanguage(account) ?? automaticLanguage(server);
}

function remembered(): Language | undefined {
  try {
    return supportedLanguage(localStorage.getItem(STORAGE_KEY));
  } catch {
    return undefined;
  }
}

/** The namespaces every language shown needs: the main bundle's, and the lazy ones asked for so far. */
const wanted = new Set<string>(Object.keys(en));

/** Loads `language`'s words of `namespaces` it doesn't have yet. */
async function load(language: Language, namespaces: Iterable<string> = wanted): Promise<void> {
  await Promise.all(
    [...namespaces]
      .filter((namespace) => !i18next.hasResourceBundle(language, namespace))
      .map(async (namespace) => {
        const importer = catalogs[`./locales/${language}/${namespace}.json`];
        if (importer) i18next.addResourceBundle(language, namespace, (await importer()).default, true, true);
      }),
  );
}

/**
 * The words of pages whose code loads on demand, in English and the
 * language shown: their route waits for them with the code, so they show
 * complete. A language shown later loads them too.
 */
export async function loadNamespaces(namespaces: readonly LazyNamespace[]): Promise<void> {
  namespaces.forEach((namespace) => wanted.add(namespace));
  await Promise.all([...new Set<Language>(["en", currentLanguage()])].map((language) => load(language, namespaces)));
}

/**
 * Told when a Date format or Time format is picked (./dates): every
 * `useTranslation` draws again for it as for a new language, so the pages
 * that write dates and times show the new ones at once.
 */
export const FORMATS_CHANGED = "formatsChanged";

void i18next.use(initReactI18next).init({
  resources: { en },
  lng: "en",
  fallbackLng: "en",
  supportedLngs: [...LANGUAGES],
  ns: Object.keys(en),
  defaultNS: "common",
  // React escapes what it renders.
  interpolation: { escapeValue: false },
  returnNull: false,
  initAsync: false,
  react: { bindI18n: `languageChanged ${FORMATS_CHANGED}` },
});

/**
 * Shows the app in `language`: its words loaded first, so nothing shows in
 * English on the way. Remembered for the next visit.
 */
export async function setLanguage(language: Language): Promise<void> {
  await load(language);
  if (i18next.language !== language) await i18next.changeLanguage(language);
  document.documentElement.lang = language;
  try {
    localStorage.setItem(STORAGE_KEY, language);
  } catch {
    // Private windows may refuse: the next visit starts from the browser's language.
  }
}

/** Before the first page: the language of the last visit, else the browser's. */
export function startLanguage(): Promise<void> {
  return setLanguage(remembered() ?? deviceChoice ?? deviceLanguage() ?? "en").catch(() => setLanguage("en"));
}

/** The language shown. */
export function currentLanguage(): Language {
  return supportedLanguage(i18next.language) ?? "en";
}

/**
 * The locale dates and numbers are written in: the browser's own when it is
 * in the language shown, so "en-GB" keeps its day before the month and its
 * 24-hour clock, "fr-CA" its own ways; else the language.
 */
export function currentLocale(): string {
  const language = currentLanguage();
  for (const tag of deviceTags()) {
    if (supportedLanguage(tag) !== language) continue;
    try {
      return Intl.getCanonicalLocales(tag)[0] ?? language;
    } catch {
      return language;
    }
  }
  return language;
}

/**
 * `text` with a full stop at its end, unless it ends one already: "。" after
 * Chinese or Japanese writing (CJK punctuation such as 」, kana, a CJK
 * character or a full-width form), "." after the rest, Korean among them.
 * The TV apps' `endSentence` does the same.
 */
export function endSentence(text: string): string {
  if (/[.…!?。！？]$/.test(text)) return text;
  return /[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]$/.test(text) ? `${text}。` : `${text}.`;
}

/** Whether `text` holds Chinese or Japanese writing, the characters {@link endSentence} ends with "。". */
export function writtenInCjk(text: string): boolean {
  return /[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]/.test(text);
}

/**
 * Phrases listed one after another, the empty ones left out: ", " between
 * them, but "、" after Chinese or Japanese writing, which lists with it and
 * no space ("映画が3日後、シーズンが明日").
 */
export function joinPhrases(parts: (string | null | undefined | false)[]): string {
  let out = "";
  for (const part of parts) {
    if (!part) continue;
    out += !out ? part : /[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]$/.test(out) ? `、${part}` : `, ${part}`;
  }
  return out;
}

/**
 * Sentences one after another, the empty ones left out: a space between
 * them, but none after Chinese's or Japanese's "。", "！" or "？", which those
 * languages write with no space after them. The TV apps' `joinSentences`
 * does the same.
 */
export function joinSentences(...parts: (string | null | undefined | false)[]): string {
  let out = "";
  for (const part of parts) {
    if (!part) continue;
    out += !out || /[。！？]$/.test(out) ? part : ` ${part}`;
  }
  return out;
}

export const i18n = i18next;
export const t = i18next.t.bind(i18next);
