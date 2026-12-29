import type { ClientCaps, ItemDetail, MediaFile } from "@/api/types";
import { t } from "@/i18n";
import { videoCaps } from "./caps";
import { codecLabel, formatBytes, resolutionLabel } from "./format";

/** How a version plays in this browser, best first: as it is, its video copied into a stream, its video converted. */
const AS_IT_IS = 0;
const COPIED = 1;
const CONVERTED = 2;

function howItPlays(f: MediaFile, caps: ClientCaps): number {
  const video = f.streams.find((s) => s.kind === "video");
  const said = (video?.codec ?? f.video_codec ?? "").toLowerCase();
  // Not known to have video (never analyzed): nothing tells one apart.
  if (!said) return AS_IT_IS;
  const codec = said === "dvhe" || said === "dvh1" ? "hevc" : said;
  const range = video?.dynamic_range ?? "sdr";
  // Dolby Vision profile 8 carries HDR10 (or HLG) underneath, which a browser without Dolby Vision shows.
  const shown =
    range === "sdr" || (range === "dolby_vision" ? !!caps.dolby_vision || (video?.dv_profile === 8 && !!caps.hdr) : !!caps.hdr);
  if (!shown || !caps.video_codecs.includes(codec)) return CONVERTED;
  // The audio that plays without a track asked for, as the server's choice weighs it: one this
  // browser doesn't decode is converted, and the video copied into a stream with it.
  const audio = f.streams.find((s) => s.kind === "audio" && s.default) ?? f.streams.find((s) => s.kind === "audio");
  const audioPlays = !audio?.codec || caps.audio_codecs.includes(audio.codec.toLowerCase());
  return audioPlays && f.container && caps.containers.includes(f.container.toLowerCase()) ? AS_IT_IS : COPIED;
}

/** The lines of this screen, in device pixels; null when the browser doesn't say. */
function screenLines(): number | null {
  const lines = Math.min(window.screen?.width ?? 0, window.screen?.height ?? 0) * (window.devicePixelRatio || 1);
  return lines > 0 ? Math.round(lines) : null;
}

/**
 * The version that plays when none is named on the page: the one that plays
 * best in this browser, as the server and the TV apps choose it. Best is the
 * one that plays as it is, then one no taller than the screen, then the
 * tallest, then the highest bitrate; of equals, the first listed (the
 * movie's default).
 *
 * The user's last pick, else the movie's default, picks the cut and the
 * browser the copy: it plays when it plays as it is and fits the screen,
 * else the best of the copies of its edition. Without either (Automatic),
 * the best of all.
 */
export function startingFile(item: ItemDetail, caps: ClientCaps = videoCaps(), screen = screenLines()): MediaFile | undefined {
  const id = item.picked_file_id ?? item.default_file_id;
  const preferred = id == null ? undefined : item.files.find((f) => f.id === id);
  const height = (f: MediaFile) => f.height ?? 0;
  const fits = (f: MediaFile) => screen === null || height(f) <= screen;
  if (preferred && fits(preferred) && howItPlays(preferred, caps) === AS_IT_IS) return preferred;
  // Files without an edition are a cut of their own.
  const files = preferred ? item.files.filter((f) => (f.edition ?? null) === (preferred.edition ?? null)) : item.files;
  const ranked = files.map((file, order) => ({ file, order, plays: howItPlays(file, caps) }));
  ranked.sort(
    (a, b) =>
      a.plays - b.plays ||
      Number(!fits(a.file)) - Number(!fits(b.file)) ||
      height(b.file) - height(a.file) ||
      (b.file.bitrate ?? 0) - (a.file.bitrate ?? 0) ||
      a.order - b.order,
  );
  return ranked[0]?.file;
}

/** What a version is besides its edition: "4K · HEVC · MKV · 58.2 GB"; empty when nothing is known. */
export function versionDetails(f: MediaFile): string {
  return [resolutionLabel(f.width, f.height), codecLabel(f.video_codec), f.container?.toUpperCase(), f.size ? formatBytes(f.size) : ""]
    .filter(Boolean)
    .join(" · ");
}

/** A version's label: "Final Cut · 4K · HEVC · MKV · 58.2 GB", else "Version N" for the `i`th. */
export function versionLabel(f: MediaFile, i: number): string {
  const parts = [f.edition, versionDetails(f)].filter(Boolean);
  return parts.length ? parts.join(" · ") : t("versionNumber", { ns: "item", number: i + 1 });
}

/** A version's label in a list of the item's versions, the movie's default marked. */
export function versionChoiceLabel(item: ItemDetail, f: MediaFile, i: number): string {
  const label = versionLabel(f, i);
  return f.id === item.default_file_id ? t("video.versionDefault", { ns: "item", label }) : label;
}
