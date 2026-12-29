import type { ClientCaps, ItemDetail, MediaFile, MediaStream, PlaybackInfo, PlaybackMode, PlaybackRequest } from "../api/types";
import { bestFile, decide, rangeOf, videoOf, type CapsDecision } from "../caps/policy";
import type { QualityPreset } from "./quality";

/**
 * How a playback is asked for: which file, from where, with which tracks,
 * and what goes in the body of POST /api/playback (the Android app's
 * PlaybackPlan). Track indexes go to the server only when it has to act on
 * them: `audio_index` for a track picked, else the server chooses the one
 * this TV plays best, again for each session (a stream has the one it
 * copies); `subtitle_index` only to burn pictures into HLS, and never when
 * the TV draws them from the server's .mks.
 */

/** What starts a playback. */
export interface PlayRequest {
  itemId: number;
  fileId?: number | null;
  startMs?: number | null;
  fromStart?: boolean;
  /** Tracks for this play only, in place of the saved ones; one the file doesn't have leaves them to those. */
  audioIndex?: number | null;
  /** `-1`: none. */
  subtitleIndex?: number | null;
  queue?: { kind: "playlist" | "collection"; id: number } | { kind: "merged"; ids: number[] } | null;
}

export function audioStreams(file: MediaFile | null): MediaStream[] {
  return (file?.streams ?? []).filter((s) => s.kind === "audio");
}

/**
 * Audio a file can hold that a Samsung TV's player leaves out of its tracks: a 2024 set lists a film's
 * AC-3 and not its DTS or TrueHD, so the player's first track is the file's second.
 */
export const PLAYER_LEAVES_OUT = ["truehd", "dts"];

/**
 * Where the TV's player lists the audio `chosen`, among the `listed` tracks it has: the file's order,
 * without those it leaves out. When that is the one chosen, the first other in its language plays in
 * its place; `null` without one. `sure`: that explains how many it lists. If not (it lists none, or
 * fewer for a reason of its own), it is the file's order, to be checked by the track's language.
 */
export function listedAudio(streams: MediaStream[], chosen: MediaStream, listed: number): { ordinal: number; sure: boolean } | null {
  if (listed > 0) {
    for (const out of [[], PLAYER_LEAVES_OUT, ...PLAYER_LEAVES_OUT.map((codec) => [codec])]) {
      const kept = streams.filter((s) => out.indexOf(s.codec.toLowerCase()) < 0);
      if (kept.length !== listed) continue;
      const place = kept.indexOf(chosen);
      const ordinal = place < 0 ? kept.map((s) => s.language).indexOf(chosen.language) : place;
      return ordinal < 0 ? null : { ordinal, sure: true };
    }
  }
  return { ordinal: streams.indexOf(chosen), sure: false };
}

export function subtitleStreams(file: MediaFile | null): MediaStream[] {
  return (file?.streams ?? []).filter((s) => s.kind === "subtitle");
}

/**
 * The version a profile prefers: the one it picked last, else the movie's
 * default; null when neither is one of the item's files.
 */
export function preferredFile(item: ItemDetail): MediaFile | null {
  const id = item.picked_file_id ?? item.default_file_id;
  return id == null ? null : item.files.filter((f) => f.id === id)[0] ?? null;
}

/**
 * The file to play: the one asked for; else the one that plays best here,
 * of the preferred version's cut when there is one (`bestFile`); else, while
 * the TV's capabilities aren't known, the preferred one, else the first.
 */
export function chooseFile(item: ItemDetail, requested: number | null | undefined, caps: ClientCaps | null): MediaFile | null {
  if (requested != null) {
    const asked = item.files.filter((f) => f.id === requested)[0];
    if (asked) return asked;
  }
  const preferred = preferredFile(item);
  const best = caps ? bestFile(item, caps, preferred) : null;
  return best ?? preferred ?? item.files[0] ?? null;
}

/**
 * `item` with `fileId` picked in its Version list, as the server keeps it:
 * picking a movie's default forgets the pick; without one, any is kept.
 */
export function withVersion(item: ItemDetail, fileId: number): ItemDetail {
  return { ...item, picked_file_id: item.default_file_id === fileId ? undefined : fileId };
}

/** Where to start: as asked, else from the start when asked, else the resume point (a rewatch's too). */
export function startMs(item: ItemDetail, req: PlayRequest): number {
  if (req.startMs != null) return Math.max(0, req.startMs);
  if (req.fromStart) return 0;
  return Math.max(0, item.user_state.position_ms);
}

/**
 * The audio to start with: the track asked for; else none, and the server
 * chooses, of the profile's language, the track this TV plays best (as it
 * is rather than converted, its receiver's channels, lossless, Atmos
 * passed through), which the session names (`playingAudio`).
 */
export function initialAudio(file: MediaFile | null, requested: number | null | undefined): MediaStream | null {
  if (requested == null) return null;
  return audioStreams(file).filter((s) => s.index === requested)[0] ?? null;
}

/** The audio a session plays: the server's `audio_index`, else the file's default, else the first. */
export function playingAudio(file: MediaFile | null, info: PlaybackInfo): MediaStream | null {
  const audio = audioStreams(file);
  return audio.filter((s) => s.index === info.audio_index)[0] ?? audio.filter((s) => s.default)[0] ?? audio[0] ?? null;
}

/**
 * Whether `audio` is the track a player starts the file with by itself:
 * the one flagged default, else the first; none plays when there is none.
 */
export function startsWith(file: MediaFile | null, audio: MediaStream | null): boolean {
  if (!audio) return true;
  const all = audioStreams(file);
  const first = all.filter((s) => s.default)[0] ?? all[0];
  return !first || first.index === audio.index;
}

/**
 * The subtitles to start with: as asked (`-1`: none, as a cast asks), else
 * the profile's choice; `null` is off, whatever the file flags.
 */
export function initialSubtitle(file: MediaFile | null, requested: number | null | undefined): MediaStream | null {
  if (requested === -1) return null;
  const subs = subtitleStreams(file);
  return (requested != null ? subs.filter((s) => s.index === requested)[0] : undefined) ?? subs.filter((s) => s.index === file?.selected_subtitle)[0] ?? null;
}

/**
 * `item` as the server answers once `audio` and `subtitle` (`null`: off)
 * were picked for its file `fileId`. An audio of `null` is Automatic (no
 * track picked); left out (`undefined`), the audio stays as it was.
 */
export function withTracks(item: ItemDetail, fileId: number, audio: number | null | undefined, subtitle: number | null): ItemDetail {
  const tracks = (f: MediaFile): MediaFile =>
    audio === undefined ? { ...f, selected_subtitle: subtitle } : { ...f, selected_audio: audio, audio_picked: audio !== null, selected_subtitle: subtitle };
  return { ...item, files: item.files.map((f) => (f.id === fileId ? tracks(f) : f)) };
}

/** Subtitles shown as pictures (PGS, VobSub, DVB): a stream burns them in unless the TV draws them. */
export function isPicture(s: MediaStream | null | undefined): boolean {
  return !!s && s.text_based === false;
}

export function picturePath(fileId: number, index: number): string {
  return `/api/files/${fileId}/subtitles/${index}.mks`;
}

/**
 * `url` asked for from where the player is (`atMs` of the file): a track the server hasn't copied out of its file yet
 * comes from there first. At the start too: a copy under way from elsewhere answers with the pictures there to a
 * player that doesn't say.
 */
export function pictureUrlAt(url: string, atMs: number): string {
  const at = Math.max(0, Math.round(atMs)) || 0;
  return `${url}${url.indexOf("?") >= 0 ? "&" : "?"}at=${at}`;
}

/** Whether this TV decodes `stream`'s audio or sends it as it is to the receiver. */
export function audioPlaysHere(stream: MediaStream | null, caps: ClientCaps | null): boolean {
  if (!stream || !caps) return true;
  return audioListed(stream.codec, caps);
}

/** Whether `caps` list the audio `codec` (the server's name), decoded or sent on. */
export function audioListed(codec: string, caps: ClientCaps): boolean {
  const c = codec.toLowerCase();
  return caps.audio_codecs.concat(caps.audio_decode, caps.audio_passthrough).some((x) => x.toLowerCase() === c);
}

/**
 * `caps` without the audio `codecs` (the server's names), decoded or sent
 * on: the TV failed to play them, so the server picks another track or
 * converts them.
 */
export function withoutAudio(caps: ClientCaps | null, codecs: readonly string[]): ClientCaps | null {
  if (!caps || !codecs.length) return caps;
  const kept = (list: string[]) => list.filter((c) => codecs.indexOf(c.toLowerCase()) < 0);
  return { ...caps, audio_codecs: kept(caps.audio_codecs), audio_decode: kept(caps.audio_decode), audio_passthrough: kept(caps.audio_passthrough) };
}

/** Whether this TV opens `file`'s container as it is. */
export function containerPlaysHere(file: MediaFile | null, caps: ClientCaps | null): boolean {
  const container = (file?.container ?? "").toLowerCase();
  if (!container || !caps) return true;
  const list = caps.containers.map((c) => c.toLowerCase());
  return list.indexOf(container) >= 0 || (container === "mkv" && list.indexOf("matroska") >= 0) || (container === "matroska" && list.indexOf("mkv") >= 0);
}

/**
 * The capabilities a stream is asked for with: only the audio the player
 * plays in a stream's segments, when it says (`hls.audio`), so the server
 * converts the rest. `hls.audio_channels` bounds the AAC the server makes:
 * with AC-3 or E-AC-3 still to pick, it makes surround in that, so the
 * output's own channels stand. The fields stay the player's own.
 */
export function streamingCaps(caps: ClientCaps): ClientCaps {
  const { audio, audio_channels: channels, ...hls } = caps.hls;
  if (!audio && channels == null) return caps;
  const plays = (list: string[]) => (audio ? list.filter((c) => audio.indexOf(c) >= 0) : list);
  const dolby = plays(caps.audio_decode.concat(caps.audio_passthrough)).some((c) => c === "ac3" || c === "eac3");
  return {
    ...caps,
    audio_codecs: plays(caps.audio_codecs),
    audio_decode: plays(caps.audio_decode),
    audio_passthrough: plays(caps.audio_passthrough),
    audio_channels: channels != null && !dolby ? Math.min(caps.audio_channels, channels) : caps.audio_channels,
    hls,
  };
}

/** Whether the session will surely stream (HLS), before asking. */
export function willStream(mode: PlaybackMode, decision: CapsDecision | null, file: MediaFile | null, audio: MediaStream | null, caps: ClientCaps | null): boolean {
  return (
    mode === "remux" || mode === "transcode" || (decision !== null && decision.kind !== "direct") || !containerPlaysHere(file, caps) || !audioPlaysHere(audio, caps)
  );
}

export interface Choices {
  file: MediaFile;
  startMs: number;
  audio: MediaStream | null;
  subtitle: MediaStream | null;
  quality: QualityPreset;
  mode: PlaybackMode;
  /** The session will stream (HLS): the server needs the track indexes. */
  streaming: boolean;
  /** Pictures are drawn by the TV from the server's .mks: none to burn in. */
  sideload: boolean;
}

/** The body of POST /api/playback for `choices`. */
export function playbackRequest(itemId: number, c: Choices, clientId: string, caps: ClientCaps | null, keyed: boolean): PlaybackRequest {
  const req: PlaybackRequest = {
    item_id: itemId,
    file_id: c.file.id,
    start_ms: Math.round(c.startMs),
    mode: c.mode,
    client_id: clientId,
    caps: caps ?? emptyCaps(),
  };
  if (c.audio) req.audio_index = c.audio.index;
  if (c.subtitle && c.streaming && isPicture(c.subtitle) && !c.sideload) req.subtitle_index = c.subtitle.index;
  if (c.quality.maxBitrateKbps != null) req.max_bitrate = c.quality.maxBitrateKbps;
  if (c.quality.maxHeight != null) req.max_height = c.quality.maxHeight;
  if (keyed) req.keyed_urls = true;
  return req;
}

/** A report for when the TV couldn't be probed: the version 1 fields, empty. */
export function emptyCaps(): ClientCaps {
  return {
    containers: [],
    video_codecs: [],
    audio_codecs: [],
    hdr: false,
    dolby_vision: false,
  } as unknown as ClientCaps;
}

/**
 * Whether `info`'s session must be asked for again with the subtitle
 * index: it streams, though it wasn't expected to, and the subtitles
 * chosen are pictures to burn in.
 */
export function needsIndexes(info: PlaybackInfo, sent: PlaybackRequest, c: Choices): boolean {
  return info.hls && isPicture(c.subtitle) && sent.subtitle_index == null && !c.sideload;
}

/** The container's MIME type, for players that can't tell from the address. */
export function mimeTypeOf(container: string | null | undefined): string | null {
  switch ((container ?? "").toLowerCase()) {
    case "mkv":
    case "matroska":
    case "mka":
      return "video/x-matroska";
    case "mp4":
    case "m4v":
    case "mov":
      return "video/mp4";
    case "webm":
      return "video/webm";
    case "avi":
      return "video/x-msvideo";
    case "ts":
    case "m2ts":
    case "mpegts":
      return "video/mp2t";
    default:
      return null;
  }
}

/**
 * The Dolby Vision guards (the Android app's DvGuards): a session that
 * would show wrong colors is asked for again another way. A remux of
 * profile 5 loses its signaling in MPEG-TS on a TV that doesn't read the
 * master playlist's Dolby Vision codecs: transcode it. Direct play of
 * profile 7 on a TV that doesn't decode it: its HDR10 base layer.
 */
export function dvRetryMode(info: PlaybackInfo, file: MediaFile | null, caps: ClientCaps | null): PlaybackMode | null {
  const video = videoOf(file);
  if (!video || rangeOf(video) !== "dolby_vision") return null;
  if (video.dv_profile === 5) {
    return info.method === "remux" && !(caps?.hls.master_playlist && caps.hdr_types.indexOf("dolby_vision") >= 0) ? "transcode" : null;
  }
  if (video.dv_profile === 7) {
    const decodesP7 = (caps?.dolby_vision_profiles ?? []).some((p) => p.profile === 7);
    if (info.method !== "direct" || decodesP7) return null;
    return (caps?.hdr_types ?? []).indexOf("hdr10") >= 0 || caps?.hdr ? "remux" : "transcode";
  }
  return null;
}

/**
 * A Dolby Vision file in a container the TV shows Dolby Vision only from
 * others (LG before webOS 25: not Matroska): played as it is, it would
 * show its base layer, so it is asked for as a remux, which keeps it.
 */
export function dvContainerMode(file: MediaFile | null, caps: ClientCaps | null, dvContainers: string[] | null | undefined): PlaybackMode | null {
  if (!file || !caps || !dvContainers) return null;
  const video = videoOf(file);
  if (!video || rangeOf(video) !== "dolby_vision" || caps.hdr_types.indexOf("dolby_vision") < 0) return null;
  if (!caps.dolby_vision_profiles.some((p) => p.profile === video.dv_profile)) return null;
  const container = (file.container ?? "").toLowerCase().replace("matroska", "mkv").split(",")[0]!;
  return container && dvContainers.indexOf(container) < 0 ? "remux" : null;
}

export { decide };
