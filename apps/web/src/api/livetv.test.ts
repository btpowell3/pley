import { describe, expect, it } from "vitest";
import type { StreamCaps } from "@/lib/caps";
import { makeRecording, makeRecordingRule } from "@/test/fixtures";
import { ApiError } from "./client";
import { foldTitle, notAsSent, pastLatest, playsAsSent, recordingError, recordingOf, ruleOf, type Recording, type RecordingRule, type SessionPlan } from "./livetv";

/** A 1080p HEVC channel with AAC sound, as the server plans it: its video transcoded. */
const hevc = (plan: Partial<SessionPlan> = {}): SessionPlan => ({
  video_codec: "hevc",
  width: 1920,
  height: 1080,
  frame_rate: 50,
  interlaced: false,
  bit_depth: 8,
  audio_codec: "aac",
  audio_channels: 2,
  video: "h264_nvenc",
  audio: "copy",
  out_height: 1080,
  video_kbps: 8000,
  kbps: 6000,
  ...plan,
});

/** A browser that decodes HEVC up to `depth` bits, and AAC. */
const decodesHevc = (depth: number): StreamCaps => ({
  video: [
    { codec: "h264", max_bit_depth: 8 },
    { codec: "hevc", max_bit_depth: depth },
  ],
  audio_codecs: ["aac"],
});
const h264Only: StreamCaps = { video: [{ codec: "h264", max_bit_depth: 8 }], audio_codecs: ["aac"] };

describe("playsAsSent", () => {
  it("plays a channel sent as it is, whatever the device", () => {
    const copied = hevc({ video_codec: "h264", video: "copy" });
    expect(playsAsSent(copied)).toBe(true);
    expect(playsAsSent(copied, null)).toBe(true);
    expect(playsAsSent(copied, { video: [], audio_codecs: [] })).toBe(true);
    // Radio, and a channel without sound.
    expect(playsAsSent(hevc({ video_codec: null, video: "none" }))).toBe(true);
    expect(playsAsSent(hevc({ video_codec: "h264", video: "copy", audio_codec: null, audio: "none" }))).toBe(true);
    // Nothing in it at all.
    expect(playsAsSent(hevc({ video: "none", audio: "none" }), decodesHevc(10))).toBe(false);
  });

  it("plays HEVC where the device decodes it, at its bit depth", () => {
    expect(playsAsSent(hevc(), decodesHevc(8))).toBe(true);
    expect(playsAsSent(hevc({ bit_depth: 10 }), decodesHevc(10))).toBe(true);
    expect(playsAsSent(hevc({ bit_depth: 10 }), decodesHevc(8))).toBe(false);
    expect(playsAsSent(hevc({ bit_depth: 12 }), decodesHevc(10))).toBe(false);
    expect(playsAsSent(hevc(), h264Only)).toBe(false);
    expect(notAsSent(hevc({ bit_depth: 10 }), decodesHevc(8))).toEqual({ why: "video", codec: "hevc" });
  });

  it("takes video whose bit depth the server doesn't say as 8-bit", () => {
    expect(playsAsSent(hevc({ bit_depth: null }), decodesHevc(8))).toBe(true);
    expect(playsAsSent(hevc({ bit_depth: undefined }), decodesHevc(8))).toBe(true);
  });

  it("keeps only the rule for channels sent as they are without the device's decoders", () => {
    expect(playsAsSent(hevc())).toBe(false);
    expect(playsAsSent(hevc(), null)).toBe(false);
  });

  it("leaves interlaced video to the transcoder while it deinterlaces, unless copied", () => {
    const interlaced = hevc({ video_codec: "h264", interlaced: true });
    expect(playsAsSent(interlaced, decodesHevc(10))).toBe(false);
    expect(notAsSent(interlaced, decodesHevc(10))).toEqual({ why: "interlaced" });
    // Deinterlace is off on the server: it copies the channel.
    expect(playsAsSent({ ...interlaced, video: "copy" }, decodesHevc(10))).toBe(true);
    // Deinterlace off: the transcoder would send it as interlaced as it is.
    expect(playsAsSent({ ...interlaced, deinterlace: false }, decodesHevc(10))).toBe(true);
  });

  it("plays an older server's channels too, taking a bit depth it doesn't say as 8", () => {
    // What an older server sends: none of the new fields.
    const old = { video_codec: "hevc", width: 1920, height: 1080, frame_rate: 50, interlaced: false, audio_codec: "aac", audio_channels: 2 };
    expect(playsAsSent({ ...old, video: "h264_nvenc", audio: "copy" }, decodesHevc(8))).toBe(true);
    expect(playsAsSent({ ...old, video: "h264_nvenc", audio: "copy" }, h264Only)).toBe(false);
    expect(playsAsSent({ ...old, video_codec: "h264", video: "copy", audio: "copy" }, decodesHevc(10))).toBe(true);
  });

  it("needs the sound decoded too", () => {
    const ac3 = hevc({ audio_codec: "ac3", audio_channels: 6, audio: "aac" });
    expect(playsAsSent(ac3, decodesHevc(10))).toBe(false);
    expect(notAsSent(ac3, decodesHevc(10))).toEqual({ why: "audio", codec: "ac3" });
    expect(playsAsSent(ac3, { ...decodesHevc(10), audio_codecs: ["aac", "ac3"] })).toBe(true);
    // Copied video with sound the transcoder converts.
    const h264 = { ...ac3, video_codec: "h264", video: "copy" };
    expect(playsAsSent(h264, h264Only)).toBe(false);
    expect(playsAsSent(h264, { ...h264Only, audio_codecs: ["aac", "ac3"] })).toBe(true);
    // Sound the server couldn't name.
    expect(notAsSent(hevc({ audio_codec: null, audio: "aac" }), decodesHevc(10))).toEqual({ why: "audio", codec: null });
  });

  it("doesn't play video the server couldn't name", () => {
    expect(notAsSent(hevc({ video_codec: null }), decodesHevc(10))).toEqual({ why: "video", codec: null });
  });
});

describe("recordings", () => {
  it("knows which recordings a series lets go of when it keeps fewer", () => {
    const done = (id: number, more: Partial<Recording> = {}) => makeRecording({ id, start: id * 1000, state: "done", series: true, ...more });
    const ids = (list: Recording[]) => list.map((r) => r.id);
    const list = [done(1), done(4), done(2), done(3), done(5, { keep: true }), done(6, { mine: false })];
    const all = makeRecordingRule({ title: "Quiz Night!" });
    expect(ids(pastLatest(list, all, 2))).toEqual([2, 1]);
    expect(pastLatest(list, all, 0)).toEqual([]);
    expect(pastLatest(undefined, all, 1)).toEqual([]);
    // It kept no more than that already.
    expect(pastLatest(list, { ...all, keep_latest: 2 }, 3)).toEqual([]);
    expect(ids(pastLatest(list, { ...all, keep_latest: 3 }, 2))).toEqual([2, 1]);
    // On its channel alone, by its name once it's gone.
    const channels = [done(1), done(2, { channel_id: 2, channel_name: "Films" }), done(3, { channel_id: null }), done(4)];
    expect(ids(pastLatest(channels, { ...all, channel_id: 1, channel_name: "News" }, 1))).toEqual([3, 1]);
  });

  const rec = (over: Partial<Recording>): Recording => ({
    id: 1,
    channel_id: 3,
    channel_name: "News",
    title: "Quiz Night",
    subtitle: null,
    description: null,
    categories: [],
    season: null,
    episode: null,
    start: 1000,
    stop: 2800,
    padding_before: 60,
    padding_after: 180,
    state: "scheduled",
    reason: null,
    conflict: false,
    waiting: false,
    film: false,
    group: "quiznight",
    bytes: 0,
    item_id: null,
    position_ms: 0,
    watched: false,
    duration_ms: null,
    mine: true,
    series: false,
    keep: false,
    expires_at: null,
    ...over,
  });

  it("folds titles as the server matches series", () => {
    expect(foldTitle("Law & Order: SVU")).toBe("lawordersvu");
    expect(foldTitle("Ça, c'est Paris!")).toBe("çacestparis");
    expect(foldTitle("?!")).toBe("");
    // As the server folds them: marks of letters kept, each letter lowercase alone.
    expect(foldTitle("नमस्ते")).toBe("नमस\u0924\u0947");
    expect(foldTitle("ΟΔΟΣ")).toBe("οδοσ");
    expect(foldTitle("İstanbul")).toBe("i\u0307stanbul");
  });

  it("finds this account's recording of a program, and its series", () => {
    const list = [rec({ id: 1, state: "done" }), rec({ id: 2, mine: false }), rec({ id: 3, start: 1000 })];
    expect(recordingOf(list, 3, 1000)?.id).toBe(3);
    expect(recordingOf(list, 4, 1000)).toBeUndefined();
    const rule = (id: number, title: string, channel_id: number | null): RecordingRule => ({
      id,
      title,
      channel_id,
      channel_name: null,
      new_only: true,
      padding_before: 60,
      padding_after: 180,
      keep_latest: 0,
      scheduled: 0,
    });
    const rules = [rule(1, "quiz night", 9), rule(2, "QUIZ NIGHT!", null)];
    expect(ruleOf(rules, "Quiz Night", 3)?.id).toBe(2);
    expect(ruleOf(rules, "Quiz Night", 9)?.id).toBe(1);
    expect(ruleOf(rules, "Other", 9)).toBeUndefined();
  });

  it("says why recording didn't go in the app's words, and the server's otherwise", () => {
    expect(recordingError(new ApiError(409, "too_many_series", "an account records at most 500 series"))).toBe(
      "Your account records as many series as it can: stop one first.",
    );
    expect(recordingError(new ApiError(403, "no_recording_access", "recording Live TV isn't open to this account"))).toBe(
      "Recording isn't open to your account.",
    );
    expect(recordingError(new ApiError(409, "state_changed", "the recording is done"))).toBe("Nothing was done: the recording changed meanwhile.");
    expect(recordingError(new ApiError(404, "not_found", "no such program in the guide"))).toBe("No such program in the guide");
  });
});
