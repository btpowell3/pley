import { afterEach, describe, expect, it, vi } from "vitest";
import { CATALOGS, deviceLanguage, isSaid, LANGUAGES, say, supportedLanguage, t } from "./i18n";

type Words = Record<string, string>;

/** `{"a": {"b": "x"}}` → `{"a.b": "x"}`. */
function flatten(value: unknown, prefix = "", into: Words = {}): Words {
  if (typeof value === "string") into[prefix] = value;
  else if (value && typeof value === "object") {
    for (const [key, inner] of Object.entries(value)) flatten(inner, prefix ? `${prefix}.${key}` : key, into);
  }
  return into;
}

const PLURAL = /_(zero|one|two|few|many|other)$/;

/** The words' `{{values}}`, sorted. */
function values(text: string): string[] {
  return [...text.matchAll(/\{\{\s*([^,}\s]+)[^}]*\}\}/g)].map((m) => m[1] ?? "").sort();
}

/**
 * What each language needs for English's words: the same keys, and for a
 * key counted with `_one`/`_other` in English, every form the language
 * counts in (French and Spanish have `_many` too, for a million and up).
 */
function expectedKeys(language: string, english: Words): string[] {
  const forms = new Intl.PluralRules(language).resolvedOptions().pluralCategories;
  const keys = new Set<string>();
  for (const key of Object.keys(english)) {
    if (PLURAL.test(key)) for (const form of forms) keys.add(key.replace(PLURAL, `_${form}`));
    else keys.add(key);
  }
  return [...keys].sort();
}

describe("the languages' words", () => {
  const english = flatten(CATALOGS.en);

  for (const language of LANGUAGES.filter((l) => l !== "en")) {
    it(`locales/${language}.json has every word English has, with the same values`, () => {
      const words = flatten(CATALOGS[language]);
      expect(Object.keys(words).sort()).toEqual(expectedKeys(language, english));
      for (const [key, text] of Object.entries(words)) {
        expect(text.trim(), `${language}:${key} is empty`).not.toBe("");
        const source = english[key] ?? english[key.replace(PLURAL, "_other")] ?? "";
        // A form for one may leave the count out ("un film").
        const expected = values(source).filter((v) => !(v === "count" && /_one$/.test(key)));
        expect(values(text).filter((v) => !(v === "count" && /_one$/.test(key))), `${language}:${key}`).toEqual(expected);
      }
    });
  }

  it("locales/en.json counts with _one and _other together", () => {
    for (const key of Object.keys(english).filter((k) => PLURAL.test(k))) {
      const base = key.replace(PLURAL, "");
      expect(english[`${base}_one`], `${base}_one`).toBeDefined();
      expect(english[`${base}_other`], `${base}_other`).toBeDefined();
    }
  });

  it("are counted in Polish with its own forms", () => {
    const seasons = (count: number, list: string) => t("notices.seasonList", { lng: "pl", count, list });
    expect(seasons(1, "2")).toBe("Sezon 2");
    expect(seasons(3, "1–3")).toBe("Sezony 1–3");
    expect(seasons(12, "1–12")).toBe("Sezony 1–12");
    expect(seasons(22, "1–22")).toBe("Sezony 1–22");
  });

  it("are counted in Turkish as in English, the noun staying singular after a number", () => {
    const news = (count: number) => t("notices.news", { lng: "tr", count });
    expect(news(1)).toBe("1 isteğinizde yenilik var.");
    expect(news(3)).toBe("3 isteğinizde yenilik var.");
    expect(t("notices.seasonList", { lng: "tr", count: 3, list: "1–3" })).toBe("Sezon 1–3");
  });

  it("are counted in Japanese in one form, with a counter after the number", () => {
    const news = (count: number) => t("notices.news", { lng: "ja", count });
    expect(news(1)).toBe("1件のリクエストに新しい動きがあります。");
    expect(news(3)).toBe("3件のリクエストに新しい動きがあります。");
    expect(t("notices.seasonList", { lng: "ja", count: 1, list: "2" })).toBe("シーズン2");
    expect(t("notices.ready", { lng: "ja", title: t("notices.quoted", { lng: "ja", title: "Heat" }) })).toBe(
      "「Heat」を視聴できるようになりました。",
    );
  });

  it("are counted in Korean in one form, the counter after the number", () => {
    const news = (count: number) => t("notices.news", { lng: "ko", count });
    expect(news(1)).toBe("요청 1개에 새 소식이 있습니다.");
    expect(news(3)).toBe("요청 3개에 새 소식이 있습니다.");
    expect(t("notices.seasonList", { lng: "ko", count: 1, list: "2" })).toBe("시즌 2");
  });
});

describe("the desktop's language", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is the first of its languages that Pley has, else none", () => {
    vi.stubGlobal("navigator", { language: "it-IT", languages: ["it-IT", "es-MX", "fr-FR"] });
    expect(deviceLanguage()).toBe("es");
    vi.stubGlobal("navigator", { language: "fr-CA", languages: [] });
    expect(deviceLanguage()).toBe("fr");
    vi.stubGlobal("navigator", { language: "it-IT", languages: ["it-IT"] });
    expect(deviceLanguage()).toBeUndefined();
  });

  it("matches tags by their language", () => {
    expect(supportedLanguage("fr-CA")).toBe("fr");
    expect(supportedLanguage("ES_es")).toBe("es");
    expect(supportedLanguage("zh-CN")).toBe("zh-CN");
    expect(supportedLanguage("zh-TW")).toBe("zh-TW");
    expect(supportedLanguage("zh-Hans")).toBe("zh-CN");
    expect(supportedLanguage("zh_Hant")).toBe("zh-TW");
    expect(supportedLanguage("zh")).toBe("zh-CN");
    expect(supportedLanguage("pl")).toBe("pl");
    expect(supportedLanguage("pl-PL")).toBe("pl");
    expect(supportedLanguage("pl_PL")).toBe("pl");
    expect(supportedLanguage("de")).toBe("de");
    expect(supportedLanguage("de-AT")).toBe("de");
    expect(supportedLanguage("de_CH")).toBe("de");
    expect(supportedLanguage("tr")).toBe("tr");
    expect(supportedLanguage("tr-TR")).toBe("tr");
    expect(supportedLanguage("TR_cy")).toBe("tr");
    expect(supportedLanguage("ja")).toBe("ja");
    expect(supportedLanguage("ja-JP")).toBe("ja");
    expect(supportedLanguage("JA_jp")).toBe("ja");
    expect(supportedLanguage("ko")).toBe("ko");
    expect(supportedLanguage("ko-KR")).toBe("ko");
    expect(supportedLanguage("KO_kr")).toBe("ko");
    expect(supportedLanguage("it")).toBeUndefined();
    expect(supportedLanguage(null)).toBeUndefined();
  });
});

describe("what the Rust side says", () => {
  it("is told by its key, with its values", () => {
    const said: unknown = { key: "answeredHttp", status: 502 };
    expect(isSaid(said) && say(said)).toBe("it answered HTTP 502");
    expect(isSaid({ key: "toString" })).toBe(false);
    expect(isSaid("nothing answers there")).toBe(false);
    expect(isSaid(null)).toBe(false);
  });
});
