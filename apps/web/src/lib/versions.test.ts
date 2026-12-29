import { describe, expect, it } from "vitest";
import type { ClientCaps, DynamicRange, ItemDetail, MediaFile } from "@/api/types";
import { makeItem, makeStream } from "@/test/fixtures";
import { startingFile } from "./versions";

function version(id: number, height: number, codec: string, container: string, extra: Partial<MediaFile> = {}, range: DynamicRange = "sdr"): MediaFile {
  return {
    id,
    path: `/m/Film/${id}.${container}`,
    size: 0,
    container,
    duration_ms: null,
    bitrate: null,
    width: null,
    height,
    video_codec: codec,
    audio_codec: "aac",
    streams: [makeStream({ index: 0, kind: "video", codec, height, dynamic_range: range }), makeStream({ index: 1, kind: "audio", codec: "aac" })],
    edition: null,
    selected_audio: null,
    selected_subtitle: null,
    chapters: [],
    ...extra,
  };
}

function film(files: MediaFile[], preference: Partial<ItemDetail> = {}): ItemDetail {
  return { ...makeItem({ kind: "movie" }), files, ...preference } as ItemDetail;
}

/** A browser that decodes neither HEVC nor HDR (Firefox), and one that does (Chrome on a Mac). */
const noHevc: ClientCaps = { containers: ["mp4", "webm"], video_codecs: ["h264", "vp9", "av1"], audio_codecs: ["aac"], hdr: false };
const hevcHdr: ClientCaps = { containers: ["mp4", "mkv"], video_codecs: ["h264", "hevc", "vp9", "av1"], audio_codecs: ["aac"], hdr: true };

const uhd = version(1, 2160, "hevc", "mkv", {}, "hdr10");
const hd = version(2, 1080, "h264", "mp4");

describe("startingFile", () => {
  it("plays, with Automatic, the version that plays best in this browser", () => {
    const item = film([uhd, hd]);
    expect(startingFile(item, hevcHdr, 2160)?.id).toBe(1);
    expect(startingFile(item, noHevc, 2160)?.id).toBe(2);
    expect(startingFile(item, hevcHdr, 1080)?.id).toBe(2);
    expect(startingFile(item, hevcHdr, null)?.id).toBe(1);
  });

  it("plays a copy that streams before one converted, and the tallest of those converted", () => {
    const mkv = version(3, 1080, "h264", "mkv");
    expect(startingFile(film([uhd, mkv]), noHevc, 2160)?.id).toBe(3);
    expect(startingFile(film([uhd, version(4, 1080, "hevc", "mkv")]), noHevc, 2160)?.id).toBe(1);
  });

  it("counts audio this browser doesn't decode as a copy streamed", () => {
    const truehd = { ...uhd, streams: uhd.streams.map((s) => (s.kind === "audio" ? { ...s, codec: "truehd" } : s)) };
    expect(startingFile(film([truehd, hd]), hevcHdr, 2160)?.id).toBe(2);
    expect(startingFile(film([uhd, hd]), hevcHdr, 2160)?.id).toBe(1);
  });

  it("keeps the preferred cut, and lets the browser choose its copy", () => {
    const finalUhd = { ...uhd, id: 21, edition: "Final Cut" };
    const finalHd = { ...hd, id: 22, edition: "Final Cut" };
    const theatrical = { ...hd, id: 23, edition: "Theatrical" };
    const files = [finalUhd, finalHd, theatrical];
    expect(startingFile(film(files, { default_file_id: 21 }), hevcHdr, 2160)?.id).toBe(21);
    expect(startingFile(film(files, { default_file_id: 21 }), hevcHdr, 1080)?.id).toBe(22);
    expect(startingFile(film(files, { default_file_id: 21 }), noHevc, 2160)?.id).toBe(22);
    expect(startingFile(film(files, { default_file_id: 21, picked_file_id: 23 }), noHevc, 1080)?.id).toBe(23);
    // A pick that plays here plays, though a taller copy of its cut would too.
    expect(startingFile(film(files, { picked_file_id: 22 }), hevcHdr, 2160)?.id).toBe(22);
  });
});
