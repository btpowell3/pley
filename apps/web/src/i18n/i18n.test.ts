import { describe, expect, it } from "vitest";
import { formatBytes, formatDate } from "@/lib/format";
import {
  currentLocale,
  endSentence,
  joinPhrases,
  joinSentences,
  i18n,
  LANGUAGES,
  languageMark,
  pickLanguage,
  setDeviceLanguage,
  setLanguage,
  supportedLanguage,
  writtenInCjk,
} from ".";

const files = import.meta.glob<{ default: unknown }>("./locales/*/*.json", { eager: true });

type Words = Record<string, string>;

/** `{"a": {"b": "x"}}` → `{"a.b": "x"}`. */
function flatten(value: unknown, prefix = "", into: Words = {}): Words {
  if (typeof value === "string") into[prefix] = value;
  else if (value && typeof value === "object") {
    for (const [key, inner] of Object.entries(value)) flatten(inner, prefix ? `${prefix}.${key}` : key, into);
  }
  return into;
}

function catalog(language: string, namespace: string): Words | undefined {
  const file = files[`./locales/${language}/${namespace}.json`];
  return file ? flatten(file.default) : undefined;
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
  // Every English namespace, those that load with their pages too.
  const namespaces = Object.keys(files)
    .filter((path) => path.startsWith("./locales/en/"))
    .map((path) => path.slice("./locales/en/".length, -".json".length));
  for (const namespace of namespaces) {
    const english = catalog("en", namespace) ?? {};

    for (const language of LANGUAGES.filter((l) => l !== "en")) {
      it(`${language}/${namespace}.json has every word English has, with the same values`, () => {
        const words = catalog(language, namespace);
        expect(words, `locales/${language}/${namespace}.json is missing`).toBeDefined();
        expect(Object.keys(words ?? {}).sort()).toEqual(expectedKeys(language, english));
        for (const [key, text] of Object.entries(words ?? {})) {
          expect(text.trim(), `${language}:${namespace}:${key} is empty`).not.toBe("");
          const source = english[key] ?? english[key.replace(PLURAL, "_other")] ?? "";
          // A form for one may leave the count out ("un film").
          const expected = values(source).filter((v) => !(v === "count" && /_one$/.test(key)));
          expect(values(text).filter((v) => !(v === "count" && /_one$/.test(key))), `${language}:${namespace}:${key}`).toEqual(expected);
        }
      });
    }

    it(`en/${namespace}.json counts with _one and _other together`, () => {
      for (const key of Object.keys(english).filter((k) => PLURAL.test(k))) {
        const base = key.replace(PLURAL, "");
        expect(english[`${base}_one`], `${namespace}:${base}_one`).toBeDefined();
        expect(english[`${base}_other`], `${namespace}:${base}_other`).toBeDefined();
      }
    });
  }

  it("Korean puts no particle right after a value", () => {
    // 은/는, 이/가, 을/를, 과/와 and (으)로 follow a word's last sound, which a
    // value's isn't known, and so does "to be" (이라는/라는, 이고, 이나,
    // 이에요/예요): the sentence says it another way. Every app's check has this pattern.
    const particle = /\}\}[”’]?(?:이|라는|라고|예요|(?:은|는|가|을|를|과|와|으로|로)(?![가-힣]))/;
    for (const namespace of namespaces) {
      for (const [key, text] of Object.entries(catalog("ko", namespace) ?? {})) {
        expect(particle.test(text), `ko:${namespace}:${key} puts a particle on a value: ${text}`).toBe(false);
      }
    }
  });

  it("every language has the same namespaces", () => {
    const namespaces = (language: string) =>
      Object.keys(files)
        .filter((path) => path.startsWith(`./locales/${language}/`))
        .map((path) => path.split("/").pop())
        .sort();
    for (const language of LANGUAGES) expect(namespaces(language)).toEqual(namespaces("en"));
  });
});

describe("endSentence", () => {
  it("ends Chinese and Japanese with their own full stop, everything else with a dot", () => {
    expect(endSentence("サーバーに接続できません")).toBe("サーバーに接続できません。");
    expect(endSentence("无法连接服务器")).toBe("无法连接服务器。");
    expect(endSentence("接続できません。")).toBe("接続できません。");
    expect(endSentence("Pleyが「HTTP 500」")).toBe("Pleyが「HTTP 500」。");
    // Korean writes a dot, as do the Latin words a server sends.
    expect(endSentence("서버에 연결할 수 없습니다")).toBe("서버에 연결할 수 없습니다.");
    expect(endSentence("Not found")).toBe("Not found.");
    expect(endSentence("Done!")).toBe("Done!");
  });
});

describe("joinSentences", () => {
  it("puts no space after Chinese's and Japanese's full stops", () => {
    expect(joinSentences("リクエストはオフです。", "このサーバーはリクエストを受け付けていません。")).toBe(
      "リクエストはオフです。このサーバーはリクエストを受け付けていません。",
    );
    expect(joinSentences("请求已关闭！", "稍后再试。")).toBe("请求已关闭！稍后再试。");
    expect(joinSentences("Requests are off.", null, "", "Try later.")).toBe("Requests are off. Try later.");
    // A server's English message keeps its space before Japanese words.
    expect(joinSentences("Disk full.", "後でもう一度お試しください。")).toBe("Disk full. 後でもう一度お試しください。");
    // Korean ends a sentence with ".", and keeps the space after it.
    expect(joinSentences("요청이 꺼져 있습니다.", "나중에 다시 시도하세요.")).toBe("요청이 꺼져 있습니다. 나중에 다시 시도하세요.");
    expect(joinSentences()).toBe("");
  });
});

describe("joinPhrases", () => {
  it("lists with 、 after Chinese and Japanese, with commas after the rest", () => {
    expect(joinPhrases(["映画が3日後", "シーズンが明日"])).toBe("映画が3日後、シーズンが明日");
    expect(joinPhrases(["3天后 再请求电影", "明天 再请求剧季"])).toBe("3天后 再请求电影、明天 再请求剧季");
    // Korean lists with commas, as English does.
    expect(joinPhrases(["3일 후 영화", "내일 시즌"])).toBe("3일 후 영화, 내일 시즌");
    expect(joinPhrases(["more movies in 3 days", null, "more seasons tomorrow"])).toBe(
      "more movies in 3 days, more seasons tomorrow",
    );
    expect(joinPhrases([])).toBe("");
  });
});

describe("writtenInCjk", () => {
  it("finds Chinese and Japanese writing", () => {
    expect(writtenInCjk("と")).toBe(true);
    expect(writtenInCjk("和")).toBe(true);
    expect(writtenInCjk("and")).toBe(false);
    expect(writtenInCjk("및")).toBe(false);
  });
});

describe("pickLanguage", () => {
  it("takes the account's, then this device's, then the server language, then English", () => {
    const languages = Object.getOwnPropertyDescriptor(Navigator.prototype, "languages");
    Object.defineProperty(navigator, "languages", { value: ["it-IT", "es-MX"], configurable: true });
    try {
      expect(pickLanguage("fr", "es")).toBe("fr");
      // The browser's first language Pley has, before the server language.
      expect(pickLanguage(null, "fr")).toBe("es");
      // A language picked on this device, before the browser's.
      setDeviceLanguage("fr");
      expect(pickLanguage(null, "en")).toBe("fr");
      expect(pickLanguage("en", "es")).toBe("en");
      setDeviceLanguage(null);
      Object.defineProperty(navigator, "languages", { value: ["it-IT"], configurable: true });
      expect(pickLanguage(undefined, "fr")).toBe("fr");
      expect(pickLanguage(undefined, "")).toBe("en");
    } finally {
      setDeviceLanguage(null);
      delete (navigator as { languages?: unknown }).languages;
      if (languages) Object.defineProperty(Navigator.prototype, "languages", languages);
    }
  });

  it("tells the two Chinese languages apart by their tag", () => {
    expect(supportedLanguage("zh-CN")).toBe("zh-CN");
    expect(supportedLanguage("zh-TW")).toBe("zh-TW");
    expect(supportedLanguage("zh-Hans")).toBe("zh-CN");
    expect(supportedLanguage("zh_Hant")).toBe("zh-TW");
    expect(supportedLanguage("zh-HK")).toBe("zh-TW");
    expect(supportedLanguage("zh")).toBe("zh-CN");
  });

  it("writes dates and numbers the browser's way when it is in the language shown", async () => {
    Object.defineProperty(navigator, "languages", { value: ["en-GB", "fr-CA"], configurable: true });
    try {
      expect(currentLocale()).toBe("en-GB");
      expect(formatDate("2023-04-01")).toBe("1 Apr 2023");
      await setLanguage("fr");
      expect(currentLocale()).toBe("fr-CA");
      await setLanguage("es");
      expect(currentLocale()).toBe("es");
    } finally {
      await setLanguage("en");
      delete (navigator as { languages?: unknown }).languages;
    }
  });

  it("writes dates and numbers the Polish way in Polish", async () => {
    Object.defineProperty(navigator, "languages", { value: ["pl-PL"], configurable: true });
    try {
      await setLanguage("pl");
      expect(currentLocale()).toBe("pl-PL");
      expect(formatDate("2023-04-01")).toBe("1 kwi 2023");
      // A decimal comma, and thousands grouped by a no-break space from five digits only.
      expect(formatBytes(1.5 * 1024 * 1024)).toBe("1,5 MB");
      expect((12345).toLocaleString(currentLocale())).toBe("12\u00a0345");
      expect((1234).toLocaleString(currentLocale())).toBe("1234");
    } finally {
      await setLanguage("en");
      delete (navigator as { languages?: unknown }).languages;
    }
  });

  it("writes dates and numbers the German way in German, with the browser's region", async () => {
    Object.defineProperty(navigator, "languages", { value: ["de-AT", "en-US"], configurable: true });
    try {
      await setLanguage("de");
      expect(currentLocale()).toBe("de-AT");
      await setLanguage("en");
      Object.defineProperty(navigator, "languages", { value: ["en-US"], configurable: true });
      await setLanguage("de");
      expect(currentLocale()).toBe("de");
      expect(formatDate("2023-04-01")).toBe("1. Apr. 2023");
      // A decimal comma, and thousands grouped by a dot from four digits.
      expect(formatBytes(1.5 * 1024 * 1024)).toBe("1,5 MB");
      expect((1234).toLocaleString(currentLocale())).toBe("1.234");
    } finally {
      await setLanguage("en");
      delete (navigator as { languages?: unknown }).languages;
    }
  });

  it("writes dates and numbers the Turkish way in Turkish, the percent sign first", async () => {
    Object.defineProperty(navigator, "languages", { value: ["tr-TR", "en-US"], configurable: true });
    try {
      await setLanguage("tr");
      expect(currentLocale()).toBe("tr-TR");
      expect(document.documentElement.lang).toBe("tr");
      expect(formatDate("2023-04-01")).toBe("1 Nis 2023");
      // A decimal comma, thousands grouped by a dot, and "%50".
      expect(formatBytes(1.5 * 1024 * 1024)).toBe("1,5 MB");
      expect((1234).toLocaleString(currentLocale())).toBe("1.234");
      expect(i18n.t("requests.download.progress", { percent: 50 })).toBe("İndiriliyor: %50");
      expect(i18n.t("format.episodes", { count: 1 })).toBe("1 bölüm");
      expect(i18n.t("format.episodes", { count: 5 })).toBe("5 bölüm");
    } finally {
      await setLanguage("en");
      delete (navigator as { languages?: unknown }).languages;
    }
  });

  it("writes dates and numbers the Japanese way in Japanese, with one form for every count", async () => {
    Object.defineProperty(navigator, "languages", { value: ["ja-JP", "en-US"], configurable: true });
    try {
      await setLanguage("ja");
      expect(currentLocale()).toBe("ja-JP");
      expect(document.documentElement.lang).toBe("ja");
      expect(formatDate("2023-04-01")).toBe("2023年4月1日");
      expect(formatBytes(1.5 * 1024 * 1024)).toBe("1.5 MB");
      expect((1234).toLocaleString(currentLocale())).toBe("1,234");
      expect(i18n.t("requests.download.progress", { percent: 50 })).toBe("ダウンロード中 50%");
      // A counter after the number, the same for one and for many.
      expect(i18n.t("format.episodes", { count: 1 })).toBe("1話");
      expect(i18n.t("format.episodes", { count: 5 })).toBe("5話");
      expect(i18n.t("format.seasons", { count: 1234 })).toBe("1,234シーズン");
    } finally {
      await setLanguage("en");
      delete (navigator as { languages?: unknown }).languages;
    }
  });

  it("writes dates and numbers the Korean way in Korean, and counts in one form", async () => {
    Object.defineProperty(navigator, "languages", { value: ["ko-KR", "en-US"], configurable: true });
    try {
      await setLanguage("ko");
      expect(currentLocale()).toBe("ko-KR");
      expect(document.documentElement.lang).toBe("ko");
      expect(formatDate("2023-04-01")).toBe("2023년 4월 1일");
      // A decimal point, and thousands grouped by a comma.
      expect(formatBytes(1.5 * 1024 * 1024)).toBe("1.5 MB");
      expect((1234).toLocaleString(currentLocale())).toBe("1,234");
      expect(i18n.t("requests.download.progress", { percent: 50 })).toBe("다운로드 중 50%");
      expect(i18n.t("format.episodes", { count: 1 })).toBe("에피소드 1개");
      expect(i18n.t("format.episodes", { count: 5 })).toBe("에피소드 5개");
    } finally {
      await setLanguage("en");
      delete (navigator as { languages?: unknown }).languages;
    }
  });

  it("loads the words pages bring with them in a language shown later too", async () => {
    // The test setup asked for them, as the settings' route does; French doesn't have them yet.
    i18n.removeResourceBundle("fr", "settings");
    i18n.removeResourceBundle("fr", "livetv");
    try {
      await setLanguage("fr");
      expect(i18n.hasResourceBundle("fr", "settings")).toBe(true);
      expect(i18n.hasResourceBundle("fr", "livetv")).toBe(true);
    } finally {
      await setLanguage("en");
    }
  });

  it("matches tags by their language", () => {
    expect(supportedLanguage("fr-CA")).toBe("fr");
    expect(supportedLanguage("ES_es")).toBe("es");
    expect(supportedLanguage("pl-PL")).toBe("pl");
    expect(supportedLanguage("pl_PL")).toBe("pl");
    expect(languageMark("pl")).toBe("PL");
    expect(supportedLanguage("de-AT")).toBe("de");
    expect(supportedLanguage("de_CH")).toBe("de");
    expect(languageMark("de")).toBe("DE");
    expect(supportedLanguage("tr-TR")).toBe("tr");
    expect(supportedLanguage("TR_cy")).toBe("tr");
    expect(languageMark("tr")).toBe("TR");
    expect(supportedLanguage("ja")).toBe("ja");
    expect(supportedLanguage("ja-JP")).toBe("ja");
    expect(supportedLanguage("JA_jp")).toBe("ja");
    expect(languageMark("ja")).toBe("JA");
    expect(supportedLanguage("ko")).toBe("ko");
    expect(supportedLanguage("ko-KR")).toBe("ko");
    expect(supportedLanguage("KO_kr")).toBe("ko");
    expect(languageMark("ko")).toBe("KO");
    expect(supportedLanguage("it")).toBeUndefined();
    expect(supportedLanguage(null)).toBeUndefined();
  });
});
