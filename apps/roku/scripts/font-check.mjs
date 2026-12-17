// Checks the Chinese, Japanese and Korean fonts against the words. The app
// draws Chinese in Noto Sans SC and TC, Japanese in Noto Sans JP and Korean
// in Noto Sans KR, cut to its characters (scripts/subset-roku-cjk.py at the
// repository root), and a character its font lacks shows on the Roku as an
// empty box: each font (fonts/noto-sc-*.ttf for zh-CN, noto-tc-* for zh-TW,
// noto-jp-* for ja, noto-kr-* for ko) has every character of its language's
// words and every Chinese or Japanese character the code writes, as the
// language list's 简体中文, 繁體中文 and 日本語. Japanese, which draws the
// server's titles, names and channels in its one weight (noto-jp-500), also
// has what Japanese text is written with: every kana, the 2,965 kanji of JIS
// X 0208's first level and its symbols, CJK punctuation and the full-width
// forms; and every character of worldText that English's Roboto draws, so a
// title with “”, –, Ł, ğ or Ж shows them in Japanese as it does in English.
// The Korean font has the Hangul the code writes too, as 한국어, which the
// list draws in it in every language, and KS X 1001's 2,350 Hangul
// syllables and 51 letters, for the server's titles, people, channels and
// profiles, which Korean draws in it too, in its one weight (noto-kr-500);
// and, as Japanese's, every character of worldText that Roboto draws.
// scripts/test.mjs runs it before the unit tests.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const FONTS = { "zh-CN": "noto-sc", "zh-TW": "noto-tc", ja: "noto-jp", ko: "noto-kr" };
const WEIGHTS = { "zh-CN": [400, 500, 700], "zh-TW": [400, 500, 700], ja: [500], ko: [500] };

/**
 * What Japanese text is written with, beyond the app's words (as
 * subset-roku-cjk.py's japanese_text): the kana, half-width katakana among
 * them, JIS X 0208's first-level kanji (rows 16 to 47) and symbols (rows 1
 * and 2), CJK punctuation and the full-width forms.
 */
export function japaneseText() {
  const chars = new Set();
  const ranges = [
    [0x3000, 0x303f],
    [0x3041, 0x3096],
    [0x3099, 0x309f],
    [0x30a0, 0x30ff],
    [0x31f0, 0x31ff],
    [0xff01, 0xff9f],
    [0xffe0, 0xffe6],
  ];
  for (const [lo, hi] of ranges) {
    for (let c = lo; c <= hi; c++) chars.add(String.fromCodePoint(c));
  }
  const eucJp = new TextDecoder("euc-jp");
  for (const first of [0xa1, 0xa2, ...Array.from({ length: 32 }, (_, i) => 0xb0 + i)]) {
    for (let second = 0xa1; second < 0xff; second++) {
      const c = eucJp.decode(Uint8Array.of(first, second));
      if (c.length === 1 && c !== "\ufffd") chars.add(c);
    }
  }
  // Noto Sans JP draws every one but ≒.
  chars.delete("≒");
  return chars;
}

/**
 * What the server's titles and names are written with beyond ASCII, Latin-1,
 * Japanese and Korean (as subset-roku-cjk.py's world_text): General Punctuation's
 * dashes, quotes and bullets, Latin Extended-A and B and Latin Extended
 * Additional, the combining accents, Greek, Cyrillic, and the currency and
 * letterlike signs.
 */
export function worldText() {
  const chars = new Set();
  const ranges = [
    [0x0100, 0x024f],
    [0x0300, 0x036f],
    [0x0370, 0x03ff],
    [0x0400, 0x04ff],
    [0x1e00, 0x1eff],
    [0x2010, 0x2027],
    [0x2030, 0x203a],
    [0x20a0, 0x20bf],
    [0x2100, 0x214f],
  ];
  for (const [lo, hi] of ranges) {
    for (let c = lo; c <= hi; c++) chars.add(String.fromCodePoint(c));
  }
  return chars;
}

/** The characters a TrueType font draws, by its Unicode cmap (formats 4 and 12). */
export function fontCharacters(file) {
  const bytes = readFileSync(file);
  const chars = new Set();
  let cmap = -1;
  for (let i = 0; i < bytes.readUInt16BE(4); i++) {
    if (bytes.toString("latin1", 12 + i * 16, 16 + i * 16) === "cmap") cmap = bytes.readUInt32BE(20 + i * 16);
  }
  if (cmap < 0) return chars;
  for (let i = 0; i < bytes.readUInt16BE(cmap + 2); i++) {
    const platform = bytes.readUInt16BE(cmap + 4 + i * 8);
    const encoding = bytes.readUInt16BE(cmap + 6 + i * 8);
    if (platform !== 0 && !(platform === 3 && (encoding === 1 || encoding === 10))) continue;
    const at = cmap + bytes.readUInt32BE(cmap + 8 + i * 8);
    const format = bytes.readUInt16BE(at);
    if (format === 12) {
      for (let g = 0; g < bytes.readUInt32BE(at + 12); g++) {
        const group = at + 16 + g * 12;
        for (let c = bytes.readUInt32BE(group); c <= bytes.readUInt32BE(group + 4); c++) chars.add(c);
      }
    } else if (format === 4) {
      const segments = bytes.readUInt16BE(at + 6) / 2;
      const ends = at + 14;
      const starts = ends + 2 * segments + 2;
      const deltas = starts + 2 * segments;
      const offsets = deltas + 2 * segments;
      for (let s = 0; s < segments; s++) {
        const delta = bytes.readUInt16BE(deltas + 2 * s);
        const offset = bytes.readUInt16BE(offsets + 2 * s);
        const start = bytes.readUInt16BE(starts + 2 * s);
        for (let c = start; c <= bytes.readUInt16BE(ends + 2 * s) && c < 0xffff; c++) {
          // Glyph 0 is the empty box: a character mapped to it is missing.
          let glyph = c;
          if (offset !== 0) glyph = bytes.readUInt16BE(offsets + 2 * s + offset + 2 * (c - start));
          if (offset !== 0 && glyph === 0) continue;
          if ((glyph + delta) % 0x10000 !== 0) chars.add(c);
        }
      }
    }
  }
  return chars;
}

function files(dir, test) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...files(path, test));
    else if (test(name)) out.push(path);
  }
  return out;
}

function strings(value, out) {
  if (typeof value === "string") out.push(value);
  else if (value !== null && typeof value === "object") for (const v of Object.values(value)) strings(v, out);
  return out;
}

/** Whether a character is Korean's: its syllables or its letters (jamo). */
const isHangul = (at) => (at >= 0xac00 && at <= 0xd7ff) || (at >= 0x1100 && at <= 0x11ff) || (at >= 0x3130 && at <= 0x318f);

/** KS X 1001's Hangul, the EUC-KR set: its 51 letters (row 0xA4) and 2,350 syllables (rows 0xB0 to 0xC8). */
export function ksX1001Hangul() {
  const euc = new TextDecoder("euc-kr");
  const out = [];
  for (let c = 0xa1; c <= 0xd3; c++) out.push(euc.decode(Uint8Array.of(0xa4, c)));
  for (let r = 0xb0; r <= 0xc8; r++) for (let c = 0xa1; c <= 0xfe; c++) out.push(euc.decode(Uint8Array.of(r, c)));
  return out;
}

/** What each Chinese, Japanese and Korean font lacks, as problems ([] when they have it all). */
export function checkFonts(root) {
  // The code's Chinese and Japanese in components/**/*.brs: CJK's
  // characters, kana and punctuation (U+2E80 to U+9FFF) and its
  // compatibility and full-width forms (U+F900 on). Not the small capitals
  // between, as Live.brs's ꜰ and ꜱ, which the app reads in channels' names
  // but never writes. Its Hangul apart: only the Korean font has it.
  const code = new Set();
  const hangul = new Set();
  for (const file of files(join(root, "components"), (name) => name.endsWith(".brs"))) {
    for (const c of readFileSync(file, "utf8")) {
      const at = c.codePointAt(0);
      if ((at >= 0x2e80 && at <= 0x9fff) || at >= 0xf900) code.add(c);
      if (isHangul(at)) hangul.add(c);
    }
  }
  const problems = [];
  for (const [language, family] of Object.entries(FONTS)) {
    const wanted = new Set(language === "ko" ? [...code, ...hangul, ...ksX1001Hangul()] : code);
    if (language === "ja") for (const c of japaneseText()) wanted.add(c);
    if (language === "ja" || language === "ko") {
      // Japanese and Korean draw the server's titles: what English draws of them, they do.
      const roboto = fontCharacters(join(root, "fonts", "roboto-500.ttf"));
      for (const c of worldText()) if (roboto.has(c.codePointAt(0))) wanted.add(c);
    }
    for (const file of files(join(root, "locales", language), (name) => name.endsWith(".json"))) {
      for (const text of strings(JSON.parse(readFileSync(file, "utf8")), [])) {
        for (const c of text) if (c >= " ") wanted.add(c);
      }
    }
    for (const weight of WEIGHTS[language]) {
      const name = `${family}-${weight}.ttf`;
      const has = fontCharacters(join(root, "fonts", name));
      const lacking = [...wanted].filter((c) => !has.has(c.codePointAt(0))).sort();
      if (lacking.length > 0) {
        problems.push(`fonts/${name} lacks ${lacking.join(" ")} (${language}): run scripts/subset-roku-cjk.py again`);
      }
    }
  }
  return problems;
}
