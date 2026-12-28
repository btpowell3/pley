import { setLanguage } from "pley-tv/i18n";
import { afterEach, describe, expect, it, vi } from "vitest";
import { streamsAc3, tierOf, tizenCaps } from "../src/caps";
import type { EngineSource } from "pley-tv/player/engine";
import { avplayError, statusOf } from "../src/engine";
import { yearOfTizen, type TizenFacts } from "../src/facts";
import { streamingCaps, withoutAudio } from "pley-tv/player/plan";
import { keyMap, localeTag, REGISTERED, tizenPlatform } from "../src/platform";

function tv(over: Partial<TizenFacts>): TizenFacts {
  return {
    tizen: 6,
    year: 2021,
    chromium: 76,
    model: "QN65QN90AAFXZA",
    firmware: "T-NKMAKUC-1600.5",
    uhd: true,
    uhd8k: false,
    hdr: true,
    av1: true,
    truehd: false,
    ac4: true,
    outputMode: "PCM",
    ...over,
  };
}

/** Real sets, as Samsung's APIs describe them (docs/TV_PLATFORMS.md). */
const SETS: Record<string, TizenFacts> = {
  "2018 NU8000, Tizen 4.0, TV speakers": tv({ tizen: 4, year: 2018, chromium: 56, model: "UN55NU8000FXZA", av1: null, truehd: null, ac4: null }),
  "2019 Q90R, Tizen 5.0, Dolby Digital Plus to a receiver": tv({
    tizen: 5,
    year: 2019,
    chromium: 63,
    model: "QN65Q90RAFXZA",
    av1: null,
    truehd: null,
    ac4: null,
    outputMode: "DOLBY_DIGITAL_PLUS",
  }),
  "2019 Q900R 8K, Tizen 5.0": tv({ tizen: 5, year: 2019, chromium: 63, model: "QN65Q900RBFXZA", uhd8k: true, av1: null, truehd: null, ac4: null }),
  "2020 TU7000, Tizen 5.5": tv({ tizen: 5.5, year: 2020, chromium: 69, model: "UN50TU7000FXZA", av1: null, truehd: null, ac4: null }),
  "2021 QN90A, Tizen 6.0, Dolby Digital Plus to a receiver": tv({ outputMode: "DOLBY_DIGITAL_PLUS" }),
  "2023 S95C OLED, Tizen 7.0": tv({ tizen: 7, year: 2023, chromium: 94, model: "QN65S95CAFXZA" }),
  "2025 QN90F, Tizen 9.0": tv({ tizen: 9, year: 2025, chromium: 120, model: "QN65QN90FAFXZA" }),
  "2020 HD set T5300, Tizen 5.5, no HDR": tv({ tizen: 5.5, year: 2020, chromium: 69, model: "UN43T5300AFXZA", uhd: false, hdr: false, av1: null, truehd: null, ac4: null }),
};

describe("Samsung capabilities, per set", () => {
  for (const [name, facts] of Object.entries(SETS)) {
    it(name, () => {
      expect(tizenCaps(facts).caps).toMatchSnapshot();
    });
  }
});

describe("Samsung capabilities, rules", () => {
  it("never claims Dolby Vision: no Samsung TV shows it", () => {
    for (const facts of Object.values(SETS)) {
      const caps = tizenCaps(facts).caps;
      expect(caps.dolby_vision).toBe(false);
      expect(caps.hdr_types).not.toContain("dolby_vision");
      expect(caps.dolby_vision_profiles).toEqual([]);
    }
  });

  it("shows HDR10+ from 2017, HLG from 2018, on HDR panels only", () => {
    expect(tizenCaps(tv({ year: 2017, tizen: 3 })).caps.hdr_types).toEqual(["hdr10", "hdr10plus"]);
    expect(tizenCaps(tv({ year: 2018, tizen: 4 })).caps.hdr_types).toEqual(["hdr10", "hdr10plus", "hlg"]);
    expect(tizenCaps(tv({ hdr: false })).caps.hdr_types).toEqual([]);
  });

  it("decodes DTS only until 2017 and AV1 from 2020", () => {
    expect(tizenCaps(tv({ year: 2017, tizen: 3 })).caps.audio_decode).toContain("dts");
    expect(tizenCaps(tv({ year: 2018, tizen: 4 })).caps.audio_decode).not.toContain("dts");
    expect(tizenCaps(tv({ year: 2019, tizen: 5, av1: null })).caps.video_codecs).not.toContain("av1");
    expect(tizenCaps(tv({ year: 2020, tizen: 5.5, av1: null })).caps.video_codecs).toContain("av1");
    expect(tizenCaps(tv({ av1: false })).caps.video_codecs).not.toContain("av1");
  });

  it("sends Dolby to a receiver as the TV's sound output is set", () => {
    expect(tizenCaps(tv({ outputMode: "DOLBY_DIGITAL_PLUS" })).caps.audio_passthrough).toEqual(["ac3", "eac3"]);
    expect(tizenCaps(tv({ outputMode: "DOLBY" })).caps.audio_passthrough).toEqual(["ac3"]);
    expect(tizenCaps(tv({ outputMode: "PCM" })).caps.audio_passthrough).toEqual([]);
    expect(tizenCaps(tv({ outputMode: null })).caps.audio_passthrough).toEqual([]);
  });

  it("sends TrueHD and DTS only when Settings asks", () => {
    expect(tizenCaps(tv({}), { truehd: true, dts: true, streamSurround: true }).caps.audio_passthrough).toEqual(["truehd", "dts"]);
  });

  it("asks for one size per stream: AVPlay may go black moving between sizes", () => {
    for (const facts of Object.values(SETS)) expect(tizenCaps(facts).caps.hls.variants).toBeUndefined();
  });

  it("keeps fMP4 HLS for 2020 sets and later", () => {
    expect(tizenCaps(tv({ year: 2019, tizen: 5 })).caps.hls.segments).toEqual(["ts"]);
    expect(tizenCaps(tv({ year: 2020, tizen: 5.5 })).caps.hls.segments).toEqual(["ts", "fmp4"]);
  });

  it("leaves E-AC-3 out of streams before 2020, and AC-3 too on 2018 sets", () => {
    expect(tizenCaps(tv({ year: 2018, tizen: 4 })).caps.hls).toMatchObject({ audio: ["aac", "mp3"], audio_channels: 2 });
    expect(tizenCaps(tv({ year: 2019, tizen: 5 })).caps.hls).toMatchObject({ audio: ["ac3", "aac", "mp3"], audio_channels: 2 });
    expect(tizenCaps(tv({ year: 2020, tizen: 5.5 })).caps.hls.audio).toBeUndefined();
  });

  it("asks for streams in AAC stereo once Settings turns surround sound in them off, and changes nothing else", () => {
    const off = { truehd: false, dts: false, streamSurround: false };
    const asIs = tizenCaps(tv({ year: 2019, tizen: 5 })).caps;
    const { caps } = tizenCaps(tv({ year: 2019, tizen: 5 }), off);
    expect(caps).toEqual({ ...asIs, hls: { ...asIs.hls, audio: ["aac", "mp3"] } });
    const stream = streamingCaps(caps);
    expect([stream.audio_decode, stream.audio_passthrough, stream.audio_channels]).toEqual([["aac", "mp3"], [], 2]);
    // The sets Settings doesn't ask on take no notice.
    for (const [tizen, year] of [[4, 2018], [5.5, 2020], [8, 2024]] as const) {
      expect(streamsAc3(tv({ year, tizen }))).toBe(false);
      expect(tizenCaps(tv({ year, tizen }), off).caps).toEqual(tizenCaps(tv({ year, tizen })).caps);
    }
    expect(streamsAc3(tv({ year: 2019, tizen: 5 }))).toBe(true);
  });

  it("asks for a 2019 set's streams in AC-3 5.1, and in AAC stereo once AC-3 has failed", () => {
    const { caps } = tizenCaps(tv({ year: 2019, tizen: 5, outputMode: "DOLBY_DIGITAL_PLUS" }));
    const stream = streamingCaps(caps);
    expect([stream.audio_decode, stream.audio_passthrough]).toEqual([["aac", "ac3", "mp3"], ["ac3"]]);
    expect(stream.audio_channels).toBeGreaterThanOrEqual(6);
    const without = streamingCaps(withoutAudio(caps, ["ac3"])!);
    expect([without.audio_decode, without.audio_passthrough, without.audio_channels]).toEqual([["aac", "mp3"], [], 2]);
  });

  it("rates sets by year", () => {
    expect(tierOf(tv({ year: 2018 }))).toBe("low");
    expect(tierOf(tv({ year: 2020 }))).toBe("mid");
    expect(tierOf(tv({ year: 2023 }))).toBe("high");
  });

  it("knows each Tizen version's year", () => {
    expect([4, 5, 5.5, 6, 6.5, 7, 8, 9, 10].map(yearOfTizen)).toEqual([2018, 2019, 2020, 2021, 2022, 2023, 2024, 2025, 2026]);
  });
});

describe("Samsung's Diagnostics lines", () => {
  afterEach(() => setLanguage("en"));

  it("say what the TV is and plays", () => {
    const lines = tizenCaps(tv({ outputMode: "DOLBY" })).lines;
    expect(lines.filter((_, i) => i !== 4 && i !== 5)).toEqual([
      "TV: QN65QN90AAFXZA (firmware T-NKMAKUC-1600.5)",
      "Tizen 6.0 (2021 models) · Chromium 76",
      "Panel: 4K",
      "HDR: HDR10, HDR10+, HLG · no Samsung TV shows Dolby Vision",
      "Sent to the receiver: ac3 (sound output DOLBY)",
      "Streams: HLS ts, fmp4",
    ]);
    expect(lines[5]).toMatch(/^Audio decoded: aac, ac3, eac3/);
    const plain = tizenCaps(tv({ firmware: null, chromium: null, uhd: false, hdr: false, outputMode: null })).lines;
    expect([plain[0], plain[1], plain[2], plain[3], plain[6]]).toEqual([
      "TV: QN65QN90AAFXZA",
      "Tizen 6.0 (2021 models)",
      "Panel: HD",
      "HDR: none · no Samsung TV shows Dolby Vision",
      "Sent to the receiver: nothing",
    ]);
  });

  it("are in the language shown when Diagnostics reads them", () => {
    const report = tizenCaps(tv({ outputMode: "DOLBY" }));
    setLanguage("fr");
    expect(report.lines[1]).toBe("Tizen 6.0 (modèles 2021) · Chromium 76");
    expect(report.lines[6]).toBe("Envoyé à l’ampli : ac3 (sortie son DOLBY)");
    setLanguage("es");
    expect(report.lines[3]).toBe("HDR: HDR10, HDR10+, HLG · ninguna TV Samsung muestra Dolby Vision");
  });
});

describe("AVPlay", () => {
  it("reads its errors as the recovery ladder does", () => {
    expect(avplayError("PLAYER_ERROR_NOT_SUPPORTED_FILE", null, null)).toMatchObject({ kind: "unsupported", container: true, vague: true });
    expect(avplayError("PLAYER_ERROR_NOT_SUPPORTED_FORMAT", null, null)).toMatchObject({ kind: "unsupported", audio: false, container: false, vague: true });
    expect(avplayError("PLAYER_ERROR_NOT_SUPPORTED_FORMAT audio", null, null)).toMatchObject({ kind: "unsupported", audio: true, vague: true });
    expect(avplayError("PLAYER_ERROR_CONNECTION_FAILED", null, null)).toMatchObject({ kind: "network" });
    expect(avplayError("PLAYER_ERROR_CONNECTION_FAILED", null, 410)).toMatchObject({ kind: "stopped" });
    expect(avplayError("PLAYER_ERROR_CONNECTION_FAILED", null, 404)).toMatchObject({ kind: "http", status: 404 });
    expect(avplayError("PLAYER_ERROR_GENEREIC", null, null)).toMatchObject({ kind: "other" });
    // As it opens an empty or damaged file: one it can't open. While it plays, the name says nothing of the file.
    expect(avplayError("InvalidAccessError", null, null, true)).toMatchObject({ kind: "unsupported", audio: false, container: true, vague: true });
    expect(avplayError("InvalidAccessError", null, null)).toMatchObject({ kind: "other" });
    // Nor of a stream the server makes, which can be asked for again.
    const made: EngineSource = { url: "http://nas/s1/index.m3u8", hls: true, mime: "application/x-mpegURL", startMs: 0, durationHintMs: null, video: null, audioCodec: null };
    expect(avplayError("InvalidAccessError", made, null, true)).toMatchObject({ kind: "other" });
  });

  it("finds the HTTP status in its error messages", () => {
    expect(statusOf('{"http_response_header":"HTTP/1.1 410 Gone\\r\\n"}')).toBe(410);
    expect(statusOf('{"connect_error":{"curl":-23}}')).toBeNull();
  });
});

describe("Samsung's remote", () => {
  it("maps keys by the names the TV gives, else Samsung's documented codes", () => {
    const map = keyMap([
      { name: "MediaPlayPause", code: 10252 },
      { name: "ColorF0Red", code: 403 },
      { name: "Caption", code: 10221 },
      { name: "Info", code: 457 },
    ]);
    expect(map[10252]).toBe("playPause");
    expect(map[10009]).toBe("back");
    expect(map[10221]).toBe("captions");
    expect(keyMap(null)[415]).toBe("play");
  });

  it("has Live TV's channel keys, by name or by Samsung's codes", () => {
    const map = keyMap([
      { name: "ChannelUp", code: 427 },
      { name: "ChannelDown", code: 428 },
      { name: "ChannelList", code: 10073 },
    ]);
    expect([map[427], map[428], map[10073]]).toEqual(["channelUp", "channelDown", "channelList"]);
    expect(keyMap(null)[458]).toBe("guide");
    expect(REGISTERED).toEqual(expect.arrayContaining(["ChannelUp", "ChannelDown", "ChannelList", "Guide"]));
  });
});

describe("Samsung's language", () => {
  it("reads Tizen's LOCALE as a language tag", () => {
    expect(localeTag("fr_FR")).toBe("fr-FR");
    expect(localeTag("es_US.UTF-8")).toBe("es-US");
    expect(localeTag("en")).toBe("en");
    expect(localeTag("")).toBeNull();
    expect(localeTag(null)).toBeNull();
    expect(localeTag("not a locale")).toBeNull();
  });

  it("puts the TV's own language before the web engine's", () => {
    const asked: string[] = [];
    vi.stubGlobal("tizen", {
      systeminfo: {
        getPropertyValue: (property: string, ok: (l: { language: string; country: string }) => void) => {
          asked.push(property);
          ok({ language: "es_MX", country: "es_MX" });
        },
      },
    });
    const platform = tizenPlatform();
    expect(asked).toEqual(["LOCALE"]);
    expect(platform.languages!()).toEqual(["es-MX"].concat(navigator.languages));
  });

  it("goes by the web engine's languages where Tizen doesn't say", () => {
    expect(tizenPlatform().languages!()).toEqual(navigator.languages.slice());
  });
});
