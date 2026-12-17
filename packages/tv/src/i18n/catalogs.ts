/**
 * Every language's words, by area: one file per area and language in
 * `locales/`, so the screens' words are edited apart. English is the
 * reference for the keys' types (`Key` in ./index.ts). An area is added
 * here and as a file in every language's folder; the test
 * (test/i18n.test.ts) fails on one left out.
 *
 * All ten languages are in the app's script, a TV app's files being on
 * the TV; the build writes them as strings for JSON.parse
 * (build/build-app.mjs), which the TVs' engines read faster than code.
 */
import deBrowse from "./locales/de/browse.json";
import deCommon from "./locales/de/common.json";
import deFormat from "./locales/de/format.json";
import deLivetv from "./locales/de/livetv.json";
import deOnboarding from "./locales/de/onboarding.json";
import dePlayer from "./locales/de/player.json";
import deRequests from "./locales/de/requests.json";
import deSettings from "./locales/de/settings.json";
import deShell from "./locales/de/shell.json";
import enBrowse from "./locales/en/browse.json";
import enCommon from "./locales/en/common.json";
import enFormat from "./locales/en/format.json";
import enLivetv from "./locales/en/livetv.json";
import enOnboarding from "./locales/en/onboarding.json";
import enPlayer from "./locales/en/player.json";
import enRequests from "./locales/en/requests.json";
import enSettings from "./locales/en/settings.json";
import enShell from "./locales/en/shell.json";
import esBrowse from "./locales/es/browse.json";
import esCommon from "./locales/es/common.json";
import esFormat from "./locales/es/format.json";
import esLivetv from "./locales/es/livetv.json";
import esOnboarding from "./locales/es/onboarding.json";
import esPlayer from "./locales/es/player.json";
import esRequests from "./locales/es/requests.json";
import esSettings from "./locales/es/settings.json";
import esShell from "./locales/es/shell.json";
import frBrowse from "./locales/fr/browse.json";
import frCommon from "./locales/fr/common.json";
import frFormat from "./locales/fr/format.json";
import frLivetv from "./locales/fr/livetv.json";
import frOnboarding from "./locales/fr/onboarding.json";
import frPlayer from "./locales/fr/player.json";
import frRequests from "./locales/fr/requests.json";
import frSettings from "./locales/fr/settings.json";
import frShell from "./locales/fr/shell.json";
import jaBrowse from "./locales/ja/browse.json";
import jaCommon from "./locales/ja/common.json";
import jaFormat from "./locales/ja/format.json";
import jaLivetv from "./locales/ja/livetv.json";
import jaOnboarding from "./locales/ja/onboarding.json";
import jaPlayer from "./locales/ja/player.json";
import jaRequests from "./locales/ja/requests.json";
import jaSettings from "./locales/ja/settings.json";
import jaShell from "./locales/ja/shell.json";
import koBrowse from "./locales/ko/browse.json";
import koCommon from "./locales/ko/common.json";
import koFormat from "./locales/ko/format.json";
import koLivetv from "./locales/ko/livetv.json";
import koOnboarding from "./locales/ko/onboarding.json";
import koPlayer from "./locales/ko/player.json";
import koRequests from "./locales/ko/requests.json";
import koSettings from "./locales/ko/settings.json";
import koShell from "./locales/ko/shell.json";
import plBrowse from "./locales/pl/browse.json";
import plCommon from "./locales/pl/common.json";
import plFormat from "./locales/pl/format.json";
import plLivetv from "./locales/pl/livetv.json";
import plOnboarding from "./locales/pl/onboarding.json";
import plPlayer from "./locales/pl/player.json";
import plRequests from "./locales/pl/requests.json";
import plSettings from "./locales/pl/settings.json";
import plShell from "./locales/pl/shell.json";
import trBrowse from "./locales/tr/browse.json";
import trCommon from "./locales/tr/common.json";
import trFormat from "./locales/tr/format.json";
import trLivetv from "./locales/tr/livetv.json";
import trOnboarding from "./locales/tr/onboarding.json";
import trPlayer from "./locales/tr/player.json";
import trRequests from "./locales/tr/requests.json";
import trSettings from "./locales/tr/settings.json";
import trShell from "./locales/tr/shell.json";
import zhCNBrowse from "./locales/zh-CN/browse.json";
import zhCNCommon from "./locales/zh-CN/common.json";
import zhCNFormat from "./locales/zh-CN/format.json";
import zhCNLivetv from "./locales/zh-CN/livetv.json";
import zhCNOnboarding from "./locales/zh-CN/onboarding.json";
import zhCNPlayer from "./locales/zh-CN/player.json";
import zhCNRequests from "./locales/zh-CN/requests.json";
import zhCNSettings from "./locales/zh-CN/settings.json";
import zhCNShell from "./locales/zh-CN/shell.json";
import zhTWBrowse from "./locales/zh-TW/browse.json";
import zhTWCommon from "./locales/zh-TW/common.json";
import zhTWFormat from "./locales/zh-TW/format.json";
import zhTWLivetv from "./locales/zh-TW/livetv.json";
import zhTWOnboarding from "./locales/zh-TW/onboarding.json";
import zhTWPlayer from "./locales/zh-TW/player.json";
import zhTWRequests from "./locales/zh-TW/requests.json";
import zhTWSettings from "./locales/zh-TW/settings.json";
import zhTWShell from "./locales/zh-TW/shell.json";

const en = {
  browse: enBrowse,
  common: enCommon,
  format: enFormat,
  livetv: enLivetv,
  onboarding: enOnboarding,
  player: enPlayer,
  requests: enRequests,
  settings: enSettings,
  shell: enShell,
};

export type Catalog = typeof en;
export type Area = keyof Catalog;

type Words = { [K in Area]: object };

const fr: Words = {
  browse: frBrowse,
  common: frCommon,
  format: frFormat,
  livetv: frLivetv,
  onboarding: frOnboarding,
  player: frPlayer,
  requests: frRequests,
  settings: frSettings,
  shell: frShell,
};

const es: Words = {
  browse: esBrowse,
  common: esCommon,
  format: esFormat,
  livetv: esLivetv,
  onboarding: esOnboarding,
  player: esPlayer,
  requests: esRequests,
  settings: esSettings,
  shell: esShell,
};

const zhCN: Words = {
  browse: zhCNBrowse,
  common: zhCNCommon,
  format: zhCNFormat,
  livetv: zhCNLivetv,
  onboarding: zhCNOnboarding,
  player: zhCNPlayer,
  requests: zhCNRequests,
  settings: zhCNSettings,
  shell: zhCNShell,
};

const zhTW: Words = {
  browse: zhTWBrowse,
  common: zhTWCommon,
  format: zhTWFormat,
  livetv: zhTWLivetv,
  onboarding: zhTWOnboarding,
  player: zhTWPlayer,
  requests: zhTWRequests,
  settings: zhTWSettings,
  shell: zhTWShell,
};

const pl: Words = {
  browse: plBrowse,
  common: plCommon,
  format: plFormat,
  livetv: plLivetv,
  onboarding: plOnboarding,
  player: plPlayer,
  requests: plRequests,
  settings: plSettings,
  shell: plShell,
};

const de: Words = {
  browse: deBrowse,
  common: deCommon,
  format: deFormat,
  livetv: deLivetv,
  onboarding: deOnboarding,
  player: dePlayer,
  requests: deRequests,
  settings: deSettings,
  shell: deShell,
};

const tr: Words = {
  browse: trBrowse,
  common: trCommon,
  format: trFormat,
  livetv: trLivetv,
  onboarding: trOnboarding,
  player: trPlayer,
  requests: trRequests,
  settings: trSettings,
  shell: trShell,
};

const ja: Words = {
  browse: jaBrowse,
  common: jaCommon,
  format: jaFormat,
  livetv: jaLivetv,
  onboarding: jaOnboarding,
  player: jaPlayer,
  requests: jaRequests,
  settings: jaSettings,
  shell: jaShell,
};

const ko: Words = {
  browse: koBrowse,
  common: koCommon,
  format: koFormat,
  livetv: koLivetv,
  onboarding: koOnboarding,
  player: koPlayer,
  requests: koRequests,
  settings: koSettings,
  shell: koShell,
};

export const catalogs: { en: Catalog; fr: Words; es: Words; de: Words; pl: Words; tr: Words; "zh-CN": Words; "zh-TW": Words; ja: Words; ko: Words } = {
  en,
  fr,
  es,
  de,
  pl,
  tr,
  "zh-CN": zhCN,
  "zh-TW": zhTW,
  ja,
  ko,
};
