import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { render } from "preact";
import { afterEach, describe, expect, it } from "vitest";
import { catalogs } from "../src/i18n/catalogs";
import {
  capitalFirst,
  currentLanguage,
  currentLocale,
  endSentence,
  formatDate,
  formatNumber,
  joinSentences,
  LANGUAGES,
  navigatorLanguages,
  pickLanguage,
  pluralForm,
  setDeviceLanguages,
  setLanguage,
  smallFirst,
  supportedLanguage,
  t,
  Trans,
  type Key,
} from "../src/i18n";
import { sentence } from "../src/ui/screens/common";
// Shared with the native Samsung app's tests, which must answer the same.
import fixture from "./fixtures/language.json";

const LOCALES = join(dirname(fileURLToPath(import.meta.url)), "../src/i18n/locales");

type Words = Record<string, string>;

/** `{"a": {"b": "x"}}` → `{"a.b": "x"}`. */
function flatten(value: unknown, prefix = "", into: Words = {}): Words {
  if (typeof value === "string") into[prefix] = value;
  else if (value && typeof value === "object") {
    for (const [key, inner] of Object.entries(value)) flatten(inner, prefix ? `${prefix}.${key}` : key, into);
  }
  return into;
}

function areas(language: string): string[] {
  return readdirSync(join(LOCALES, language))
    .filter((name) => name.endsWith(".json"))
    .map((name) => name.slice(0, -".json".length))
    .sort();
}

function file(language: string, area: string): unknown {
  return JSON.parse(readFileSync(join(LOCALES, language, `${area}.json`), "utf8"));
}

const PLURAL = /_(zero|one|two|few|many|other)$/;

/** The words' `{{values}}`, sorted. */
function values(text: string): string[] {
  return (text.match(/\{\{\s*[^,}\s]+/g) ?? []).map((m) => m.replace(/^\{\{\s*/, "")).sort();
}

/** The words' markup, `<name>` and `</name>`, sorted. */
function tags(text: string): string[] {
  return (text.match(/<\/?[a-z][a-z0-9]*>/g) ?? []).sort();
}

/**
 * What a language needs for English's words: the same keys, and for a key
 * counted with `_one`/`_other` in English every form the language counts
 * in (French and Spanish have `_many` too, for whole millions).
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

afterEach(() => {
  setLanguage("en");
  setDeviceLanguages(navigatorLanguages);
});

describe("the languages' words", () => {
  it("every language has English's areas, each one in the app", () => {
    for (const language of LANGUAGES) {
      expect(areas(language), `locales/${language}`).toEqual(areas("en"));
      expect(Object.keys(catalogs[language]).sort(), `catalogs.ts, ${language}`).toEqual(areas("en"));
      for (const area of areas(language)) {
        expect((catalogs[language] as Record<string, unknown>)[area], `catalogs.ts takes ${language}/${area}.json`).toEqual(file(language, area));
      }
    }
  });

  for (const area of areas("en")) {
    const english = flatten(file("en", area));

    it(`en/${area}.json counts with _one and _other together, and writes something for each`, () => {
      for (const [key, text] of Object.entries(english)) {
        expect(text.trim(), `en:${area}:${key} is empty`).not.toBe("");
        if (!PLURAL.test(key)) continue;
        const base = key.replace(PLURAL, "");
        expect(english[`${base}_one`], `${area}:${base}_one`).toBeDefined();
        expect(english[`${base}_other`], `${area}:${base}_other`).toBeDefined();
      }
    });

    for (const language of LANGUAGES.filter((l) => l !== "en")) {
      it(`${language}/${area}.json has every word English has, with the same values and markup`, () => {
        const words = flatten(file(language, area));
        expect(Object.keys(words).sort()).toEqual(expectedKeys(language, english));
        for (const [key, text] of Object.entries(words)) {
          expect(text.trim(), `${language}:${area}:${key} is empty`).not.toBe("");
          const source = english[key] ?? english[key.replace(PLURAL, "_other")] ?? "";
          // A form for one may leave the count out ("un film").
          const counted = (v: string) => !(v === "count" && /_one$/.test(key));
          expect(values(text).filter(counted), `${language}:${area}:${key}`).toEqual(values(source).filter(counted));
          expect(tags(text), `${language}:${area}:${key}`).toEqual(tags(source));
        }
      });
    }

    it(`fr/${area}.json writes French's apostrophes and no-break spaces`, () => {
      for (const [key, text] of Object.entries(flatten(file("fr", area)))) {
        expect(text, `fr:${area}:${key}: ’, not '`).not.toMatch(/'/);
        expect(text, `fr:${area}:${key}: a no-break space before : ; ? ! »`).not.toMatch(/ [:;?!»]/);
        expect(text, `fr:${area}:${key}: a no-break space after «`).not.toMatch(/« /);
      }
    });

    it(`es/${area}.json opens its questions and exclamations`, () => {
      for (const [key, text] of Object.entries(flatten(file("es", area)))) {
        expect((text.match(/¿/g) ?? []).length, `es:${area}:${key}`).toBe((text.match(/\?/g) ?? []).length);
        expect((text.match(/¡/g) ?? []).length, `es:${area}:${key}`).toBe((text.match(/!/g) ?? []).length);
      }
    });

    it(`pl/${area}.json writes Polish quotation marks and ellipses`, () => {
      for (const [key, text] of Object.entries(flatten(file("pl", area)))) {
        expect(text, `pl:${area}:${key}: „…”, not "…" or “…”`).not.toMatch(/["“]/);
        expect(text, `pl:${area}:${key}: …, not ...`).not.toMatch(/\.\.\./);
      }
    });

    it(`de/${area}.json writes German quotation marks and ellipses`, () => {
      for (const [key, text] of Object.entries(flatten(file("de", area)))) {
        expect(text, `de:${area}:${key}: „…“, not "…" or ”`).not.toMatch(/["”]/);
        expect((text.match(/„/g) ?? []).length, `de:${area}:${key}: „ closed by “`).toBe((text.match(/“/g) ?? []).length);
        expect(text, `de:${area}:${key}: …, not ...`).not.toMatch(/\.\.\./);
      }
    });

    it(`ko/${area}.json puts no particle that depends on the value's last sound after it, and writes ellipses`, () => {
      for (const [key, text] of Object.entries(flatten(file("ko", area)))) {
        // 은/는, 이/가, 을/를, 과/와 and (으)로 follow the word's last sound, which a value can't tell, and so does
        // "to be" (이라는/라는, 이고, 이나, 이에요/예요): reworded. Every app's check has this pattern.
        expect(text, `ko:${area}:${key}: no particle or 이라는/라는/이고/이나/이에요 after {{value}}`).not.toMatch(
          /\}\}[”’]?(?:이|라는|라고|예요|(?:은|는|가|을|를|과|와|으로|로)(?![가-힣]))/,
        );
        expect(text, `ko:${area}:${key}: “…”, not "…"`).not.toMatch(/"/);
        expect(text, `ko:${area}:${key}: …, not ...`).not.toMatch(/\.\.\./);
      }
    });

    it(`tr/${area}.json puts no suffix on a value, and writes ellipses`, () => {
      for (const [key, text] of Object.entries(flatten(file("tr", area)))) {
        // A suffix follows the word's vowels, which a value's words can't tell: "{{name}}'de" is wrong for some.
        expect(text, `tr:${area}:${key}: no suffix after {{value}}`).not.toMatch(/\}\}['’]?[a-zçğıöşü]/);
        expect(text, `tr:${area}:${key}: …, not ...`).not.toMatch(/\.\.\./);
      }
    });

    it(`ja/${area}.json writes Japanese quotation marks, stops and ellipses`, () => {
      for (const [key, text] of Object.entries(flatten(file("ja", area)))) {
        expect(text, `ja:${area}:${key}: 「…」, not "…" or “…”`).not.toMatch(/["“”]/);
        expect((text.match(/「/g) ?? []).length, `ja:${area}:${key}: 「 closed by 」`).toBe((text.match(/」/g) ?? []).length);
        expect(text, `ja:${area}:${key}: 。 after Japanese, not .`).not.toMatch(/[\u3040-\u30ff\u4e00-\u9fff]\.(\s|$)/);
        expect(text, `ja:${area}:${key}: ？ after Japanese, not ?`).not.toMatch(/[\u3040-\u30ff\u4e00-\u9fff]\?/);
        expect(text, `ja:${area}:${key}: …, not ...`).not.toMatch(/\.\.\./);
      }
    });
  }
});

describe("t", () => {
  it("writes the language shown, English to start with", () => {
    expect(t("onboarding.servers.title")).toBe("Choose your server");
    setLanguage("fr");
    expect(currentLanguage()).toBe("fr");
    expect(document.documentElement.lang).toBe("fr");
    expect(t("onboarding.servers.title")).toBe("Choisissez votre serveur");
    setLanguage("es");
    expect(t("onboarding.servers.title")).toBe("Elige tu servidor");
  });

  it("fills in the values", () => {
    expect(t("onboarding.servers.forgetTitle", { name: "Den" })).toBe("Forget Den?");
    setLanguage("fr");
    expect(t("onboarding.servers.forgetTitle", { name: "Den" })).toBe("Oublier Den ?");
    // A value is written as it is, whatever it holds.
    expect(t("onboarding.link.signedInAs", { name: "{{name}} <b>" })).toBe("Connecté en tant que {{name}} <b>");
  });

  it("counts in each language's forms", () => {
    const digits = (n: number) => t("onboarding.profiles.digits", { count: n });
    expect([0, 1, 2].map(digits)).toEqual(["0 digits entered", "1 digit entered", "2 digits entered"]);
    setLanguage("fr");
    expect([0, 1, 2].map(digits)).toEqual(["0 chiffre saisi", "1 chiffre saisi", "2 chiffres saisis"]);
    setLanguage("es");
    expect([0, 1, 2].map(digits)).toEqual(["0 dígitos introducidos", "1 dígito introducido", "2 dígitos introducidos"]);
    setLanguage("de");
    expect([0, 1, 2].map(digits)).toEqual(["0 Ziffern eingegeben", "1 Ziffer eingegeben", "2 Ziffern eingegeben"]);
    expect(t("format.counts.movies", { count: 12345 })).toBe("12.345 Filme");
    // Turkish counts as English does, and a noun after a number stays singular.
    setLanguage("tr");
    expect([0, 1, 2].map(digits)).toEqual(["0 rakam girildi", "1 rakam girildi", "2 rakam girildi"]);
    expect(t("format.counts.movies", { count: 12345 })).toBe("12.345 film");
    expect(t("requests.download.progress", { percent: 50 })).toBe("İndiriliyor: %50");
    // Japanese has one form, the count before its counter.
    setLanguage("ja");
    expect([0, 1, 2].map(digits)).toEqual(["0桁入力済み", "1桁入力済み", "2桁入力済み"]);
    expect(t("format.counts.movies", { count: 12345 })).toBe("12,345本の映画");
    expect(t("format.counts.episodes", { count: 1 })).toBe("1話");
    // Korean counts nothing: one form, the counter after the number.
    setLanguage("ko");
    expect([0, 1, 2].map(digits)).toEqual(["0자리 입력됨", "1자리 입력됨", "2자리 입력됨"]);
    expect(t("format.counts.movies", { count: 12345 })).toBe("영화 12,345편");
    expect(t("format.counts.tracks", { count: 1 })).toBe("1곡");
  });

  it("counts in Polish's four forms", () => {
    setLanguage("pl");
    const movies = (n: number) => t("format.counts.movies", { count: n });
    expect([1, 2, 5, 12, 22, 25].map(movies)).toEqual(["1 film", "2 filmy", "5 filmów", "12 filmów", "22 filmy", "25 filmów"]);
    expect(movies(1.5)).toBe("1,5 filmu");
    expect(movies(12345)).toBe("12\u00a0345 filmów");
  });

  it("leaves the markup out of plain words", () => {
    expect(t("onboarding.link.goTo", { address: "pley.local/link" })).toBe("or go to pley.local/link");
  });

  it("answers the key itself for a key it doesn't have", () => {
    expect(t("onboarding.servers.nothing" as Key)).toBe("onboarding.servers.nothing");
  });

  it("writes English where a language lacks a word", () => {
    const actions = catalogs.es.common as { actions: Record<string, string> };
    const kept = actions.actions.retry;
    delete actions.actions.retry;
    try {
      setLanguage("es");
      expect(t("common.actions.retry")).toBe("Retry");
      expect(t("common.actions.cancel")).toBe("Cancelar");
    } finally {
      actions.actions.retry = kept!;
    }
  });
});

describe("Trans", () => {
  it("draws the markup in the words, the values as text", () => {
    const root = document.createElement("div");
    const draw = (address: string) =>
      render(<Trans k="onboarding.link.goTo" values={{ address }} tags={{ address: (text) => <span class="link-address">{text}</span> }} />, root);
    draw("pley.local/link");
    expect(root.innerHTML).toBe('or go to <span class="link-address">pley.local/link</span>');
    draw("<b>x</b>");
    expect(root.querySelector("b")).toBeNull();
    expect(root.textContent).toBe("or go to <b>x</b>");
    setLanguage("fr");
    draw("pley.local/link");
    expect(root.innerHTML).toBe('ou allez sur <span class="link-address">pley.local/link</span>');
    render(null, root);
  });
});

describe("plural forms", () => {
  it("are CLDR's, as the engines that have Intl.PluralRules say", () => {
    const numbers = [0, 0.5, 1, 1.5, 2, 3, 5, 11, 12, 14, 21, 22, 25, 100, 102, 112, 999_999, 1_000_000, 1_000_001, 1_500_000, 2_000_000, 1e9, -1, -2];
    for (const language of LANGUAGES) {
      const rules = new Intl.PluralRules(language);
      for (const n of numbers) expect([language, n, pluralForm(language, n)]).toEqual([language, n, rules.select(n)]);
    }
  });

  it("are only the other form in Chinese, Japanese and Korean", () => {
    for (const language of ["zh-CN", "zh-TW", "ja", "ko"]) {
      for (const n of [0, 1, 2, 1_000_000]) expect([language, n, pluralForm(language as "zh-CN", n)]).toEqual([language, n, "other"]);
    }
  });

  it("are four in Polish: one for 1, few for 2 to 4 but not 12 to 14, many for other whole numbers, other with a fraction", () => {
    const forms = (numbers: number[]) => numbers.map((n) => pluralForm("pl", n));
    expect(forms([1, 2, 5, 12, 22, 25])).toEqual(["one", "few", "many", "many", "few", "many"]);
    expect(forms([0, 4, 13, 14, 24, 102, 112, 1.5])).toEqual(["many", "few", "many", "many", "few", "few", "many", "other"]);
  });
});

describe("the language shown", () => {
  it("is the account's, else the TV's, else the server's, else English, as the shared fixture has it", () => {
    for (const c of fixture.pickLanguage) {
      expect([c, pickLanguage(c.account, c.server, c.device)]).toEqual([c, c.out]);
    }
  });

  it("is the one picked on the TV after the account's, and before the TV's own, as the shared fixture has it", () => {
    for (const c of fixture.pickLanguageWithChoice) {
      expect([c, pickLanguage(c.account, c.server, c.device, c.choice)]).toEqual([c, c.out]);
    }
  });

  it("matches tags by their language", () => {
    expect(supportedLanguage("fr-CA")).toBe("fr");
    expect(supportedLanguage("ES_es")).toBe("es");
    expect(supportedLanguage("zh-CN")).toBe("zh-CN");
    expect(supportedLanguage("zh_TW")).toBe("zh-TW");
    expect(supportedLanguage("zh-Hans")).toBe("zh-CN");
    expect(supportedLanguage("zh_Hant")).toBe("zh-TW");
    expect(supportedLanguage("zh-HK")).toBe("zh-TW");
    expect(supportedLanguage("zh")).toBe("zh-CN");
    expect(supportedLanguage("pl")).toBe("pl");
    expect(supportedLanguage("pl-PL")).toBe("pl");
    expect(supportedLanguage("pl_PL")).toBe("pl");
    expect(supportedLanguage("de")).toBe("de");
    expect(supportedLanguage("de-AT")).toBe("de");
    expect(supportedLanguage("de_CH")).toBe("de");
    expect(supportedLanguage("tr")).toBe("tr");
    expect(supportedLanguage("tr-TR")).toBe("tr");
    expect(supportedLanguage("TR_tr")).toBe("tr");
    expect(supportedLanguage("ja")).toBe("ja");
    expect(supportedLanguage("ja-JP")).toBe("ja");
    expect(supportedLanguage("JA_jp")).toBe("ja");
    expect(supportedLanguage("ko")).toBe("ko");
    expect(supportedLanguage("ko-KR")).toBe("ko");
    expect(supportedLanguage("KO_kr")).toBe("ko");
    expect(supportedLanguage("ko-Kore-KR")).toBe("ko");
    expect(supportedLanguage("it")).toBeUndefined();
    expect(supportedLanguage(null)).toBeUndefined();
    expect(supportedLanguage("")).toBeUndefined();
  });

  it("writes dates and numbers the TV's way when it is in the language shown", () => {
    setDeviceLanguages(() => ["en-GB", "fr_CA"]);
    expect(currentLocale()).toBe("en-GB");
    expect(formatDate(new Date(2023, 3, 1), { day: "numeric", month: "short", year: "numeric" })).toBe("1 Apr 2023");
    setLanguage("fr");
    expect(currentLocale()).toBe("fr-CA");
    expect(formatNumber(1234567)).toBe(new Intl.NumberFormat("fr-CA").format(1234567));
    setLanguage("es");
    expect(currentLocale()).toBe("es");
    expect(formatNumber(1234.5)).toBe(new Intl.NumberFormat("es").format(1234.5));
  });

  it("writes numbers and dates as Polish does", () => {
    setDeviceLanguages(() => ["pl-PL"]);
    setLanguage("pl");
    expect(currentLocale()).toBe("pl-PL");
    // A decimal comma, and groups of three with a no-break space from five digits.
    expect([formatNumber(7.4), formatNumber(1234), formatNumber(12345), formatNumber(1234567)]).toEqual(["7,4", "1234", "12\u00a0345", "1\u00a0234\u00a0567"]);
    expect(formatDate(new Date(2026, 4, 13), { day: "numeric", month: "long", year: "numeric" })).toBe("13 maja 2026");
    expect(formatDate(new Date(2026, 4, 13, 18, 5), { hour: "numeric", minute: "2-digit" })).toBe("18:05");
  });

  it("writes numbers and dates as German does, in the TV's region", () => {
    setDeviceLanguages(() => ["de-AT"]);
    setLanguage("de");
    expect(currentLocale()).toBe("de-AT");
    setDeviceLanguages(() => ["de-DE"]);
    setLanguage("de");
    expect(currentLocale()).toBe("de-DE");
    // A decimal comma, and groups of three with a dot from four digits.
    expect([formatNumber(7.4), formatNumber(1234), formatNumber(1234567)]).toEqual(["7,4", "1.234", "1.234.567"]);
    expect(formatDate(new Date(2026, 4, 13), { day: "numeric", month: "long", year: "numeric" })).toBe("13. Mai 2026");
    expect(formatDate(new Date(2026, 4, 13, 18, 5), { hour: "numeric", minute: "2-digit" })).toBe("18:05");
  });

  it("writes numbers and dates as Turkish does", () => {
    setDeviceLanguages(() => ["tr-TR"]);
    setLanguage("tr");
    expect(currentLocale()).toBe("tr-TR");
    // A decimal comma, groups of three with a dot from four digits, and the percent sign first.
    expect([formatNumber(7.4), formatNumber(1234), formatNumber(1234567)]).toEqual(["7,4", "1.234", "1.234.567"]);
    expect(formatNumber(0.5, { style: "percent" })).toBe("%50");
    expect(formatDate(new Date(2026, 4, 13), { day: "numeric", month: "long", year: "numeric" })).toBe("13 Mayıs 2026");
    expect(formatDate(new Date(2026, 4, 13, 18, 5), { hour: "numeric", minute: "2-digit" })).toBe("18:05");
  });

  it("writes numbers and dates as Japanese does", () => {
    setDeviceLanguages(() => ["ja-JP"]);
    setLanguage("ja");
    expect(currentLocale()).toBe("ja-JP");
    expect(document.documentElement.lang).toBe("ja");
    // A decimal point, and groups of three with a comma.
    expect([formatNumber(7.4), formatNumber(1234), formatNumber(1234567)]).toEqual(["7.4", "1,234", "1,234,567"]);
    expect(formatDate(new Date(2026, 4, 13), { day: "numeric", month: "long", year: "numeric" })).toBe("2026年5月13日");
    expect(formatDate(new Date(2026, 4, 13, 18, 5), { hour: "numeric", minute: "2-digit" })).toBe("18:05");
  });

  it("writes numbers and dates as Korean does", () => {
    setDeviceLanguages(() => ["ko-KR"]);
    setLanguage("ko");
    expect(currentLocale()).toBe("ko-KR");
    expect(document.documentElement.lang).toBe("ko");
    // A decimal point and groups of three with a comma, as English has them.
    expect([formatNumber(7.4), formatNumber(1234), formatNumber(1234567)]).toEqual(["7.4", "1,234", "1,234,567"]);
    expect(formatNumber(0.5, { style: "percent" })).toBe("50%");
    expect(formatDate(new Date(2026, 4, 13), { day: "numeric", month: "long", year: "numeric" })).toBe("2026년 5월 13일");
    expect(formatDate(new Date(2026, 4, 13), { weekday: "short", day: "numeric", month: "short" })).toBe("5월 13일 (수)");
  });
});

describe("capitals", () => {
  it("are the language shown's: Turkish's i is İ in capitals, and its I is ı in small letters", () => {
    expect([capitalFirst("info"), smallFirst("Info")]).toEqual(["Info", "info"]);
    setLanguage("tr");
    expect([capitalFirst("istek reddedildi"), capitalFirst("ılık"), smallFirst("Işık"), smallFirst("İstek")]).toEqual(["İstek reddedildi", "Ilık", "ışık", "istek"]);
    expect(sentence("istek reddedildi")).toBe("İstek reddedildi.");
  });
});

describe("sentences one after another", () => {
  it("take no space after Chinese's and Japanese's full stops", () => {
    expect(joinSentences("ディスクがいっぱいです。", "2時間後に再試行します")).toBe("ディスクがいっぱいです。2時間後に再試行します");
    expect(joinSentences("磁盘已满！", null, "", "稍后再试。")).toBe("磁盘已满！稍后再试。");
    expect(joinSentences("Disk full.", undefined, "Trying again in 2 hours")).toBe("Disk full. Trying again in 2 hours");
    // A server's English message keeps its space before Japanese words.
    expect(joinSentences("Disk full.", "2時間後に再試行します")).toBe("Disk full. 2時間後に再試行します");
    expect(joinSentences(null, false)).toBe("");
  });
});

describe("a sentence's stop", () => {
  it("is 。 after Chinese or Japanese writing, . after the rest, and none after a stop", () => {
    expect(endSentence("サーバーに接続できません")).toBe("サーバーに接続できません。");
    expect(endSentence("无法连接服务器")).toBe("无法连接服务器。");
    expect(endSentence("保存しました。")).toBe("保存しました。");
    expect(endSentence("再試行しますか？")).toBe("再試行しますか？");
    expect(endSentence("No answer")).toBe("No answer.");
    expect(endSentence("No answer…")).toBe("No answer…");
    // Korean, written with spaces, ends with a dot.
    expect(endSentence("응답이 없습니다")).toBe("응답이 없습니다.");
    setLanguage("ja");
    expect(sentence("チャンネルを開始できませんでした")).toBe("チャンネルを開始できませんでした。");
    // A server's message in English keeps its own stop.
    expect(sentence("the request was declined")).toBe("The request was declined.");
  });
});
