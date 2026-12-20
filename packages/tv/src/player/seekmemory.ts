import type { MediaFile } from "../api/types";

/**
 * Files this TV's player refused to seek in, played as they are, by their
 * container and video codec ("mkv/hevc"). A seek it refuses costs a try
 * (up to the engine's watchdog) before the remux that gets there, so once
 * it refused seeks in that kind of file on `SEEK_REFUSALS_TRUSTED` items, a
 * seek in another skips it: it goes to the TV's other player (Samsung's
 * <video>), which keeps the file's own audio, unless that one failed such
 * files at a seek on as many items too (`otherPlayerKind`), and then
 * straight to the remux. One file alone (an index it can't read) doesn't
 * decide for the others. Watching without a seek still plays the file as
 * it is; a refused resume point isn't counted here.
 */
export interface SeekMemory {
  /** The TV's player refused a seek in item `itemId`, a file of `kind`. */
  refused(kind: string, itemId: number): void;
  /** Seeks in files of `kind` are refused here: the player isn't asked for one. */
  known(kind: string): boolean;
}

export const SEEK_REFUSALS_TRUSTED = 2;
/**
 * Where the TV keeps what it learned (`storedSeekMemory`). What a TV learned
 * under rules since changed is dropped with the key it was kept under
 * (`RETIRED_SEEK_MEMORY_KEYS`): before the other player took HDR files at a
 * refused seek, and before a seek was asked again once the video played
 * (both 2026-12). Two refusals from then would keep such files' seeks off a
 * player that may make them now, for up to 30 days.
 */
export const SEEK_MEMORY_KEY = "pley.seekRefusals.3";
export const RETIRED_SEEK_MEMORY_KEYS = ["pley.seekRefusals", "pley.seekRefusals.2"];
/** Where this TV's audio seek steps are kept (`AudioSeekMemory`). */
export const AUDIO_SEEKS_KEY = "pley.audioSeeks";
/** The version each server had when it last answered, by its address (`forgetOlderServer`). */
export const SEEK_MEMORY_SERVER_KEY = "pley.seekRefusals.server";
/** What it learned is forgotten this long after: a firmware update or files made again may seek after all. */
export const SEEK_MEMORY_MS = 30 * 24 * 3600_000;

/**
 * Drops what the TV learned of seeks, in videos and in music, when the
 * server at `server` answers with another `version` than the last time.
 * Whether a TV seeks in a file goes by how the server sends it too: older
 * sets refuse every seek in one whose HTTP header names are in lowercase,
 * as servers once sent them (docs/TV_PLATFORMS.md).
 */
export function forgetOlderServer(
  store: { get(key: string): string | null; set(key: string, value: string): void; remove(key: string): void },
  server: string,
  version: string,
): void {
  const key = `${SEEK_MEMORY_SERVER_KEY}.${server}`;
  if (store.get(key) === version) return;
  store.remove(SEEK_MEMORY_KEY);
  store.remove(AUDIO_SEEKS_KEY);
  store.set(key, version);
}

/** "mkv/hevc": what a refusal is remembered by; `null` when the file doesn't say. */
export function seekKind(file: MediaFile | null): string | null {
  if (!file?.container || !file.video_codec) return null;
  const container = file.container.toLowerCase().replace("matroska", "mkv").split(",")[0]!;
  return `${container}/${file.video_codec.toLowerCase()}`;
}

/**
 * What the TV's other player failing a file at a seek the first refused is
 * remembered by (`SeekMemory.refused`, `known`): the kind, and whether the
 * picture is above 1080p, so 4K files it can't open keep no 1080p file of
 * the same kind off it.
 */
export function otherPlayerKind(file: MediaFile | null): string | null {
  const kind = seekKind(file);
  if (!kind || !file) return null;
  const above = (file.width ?? 0) > 1920 || (file.height ?? 0) > 1080;
  return `${kind}@other/${above ? "above 1080p" : "1080p"}`;
}

/** Each kind's items refused, and when the last of them was. */
type Refusals = Record<string, { items: number[]; at: number }>;

/** Kept in the app's storage under `key` (per TV); storage that fails forgets, and seeks are tried again. */
export function storedSeekMemory(
  store: { get(key: string): string | null; set(key: string, value: string): void },
  key: string,
  now: () => number = () => Date.now(),
): SeekMemory {
  const read = (): Refusals => {
    try {
      const v = JSON.parse(store.get(key) ?? "{}") as unknown;
      return v && typeof v === "object" ? (v as Refusals) : {};
    } catch {
      return {};
    }
  };
  /** The kind's refusals still remembered, or none. */
  const current = (all: Refusals, kind: string): number[] => {
    const r = all[kind];
    return r && Array.isArray(r.items) && typeof r.at === "number" && now() - r.at < SEEK_MEMORY_MS ? r.items : [];
  };
  return {
    refused(kind, itemId) {
      const all = read();
      const items = current(all, kind);
      if (items.indexOf(itemId) >= 0 || items.length >= SEEK_REFUSALS_TRUSTED) return;
      all[kind] = { items: items.concat(itemId), at: now() };
      try {
        store.set(key, JSON.stringify(all));
      } catch {
        // Storage full or blocked: the next item tries its seek first.
      }
    },
    known(kind) {
      return current(read(), kind).length >= SEEK_REFUSALS_TRUSTED;
    },
  };
}

/**
 * How music reaches a place in a file the TV plays as it is: 1 moves the
 * <audio> element (`currentTime`), 2 loads the file again from the place
 * (`#t=`), 3 converts it from there on the server for the rest of the
 * track. Tizen 5's <audio> takes no move in a FLAC file it fetches by
 * range, and plays on where it was.
 */
export type AudioSeekStep = 1 | 2 | 3;

/**
 * Which step reached the place, by kind of audio file ("flac"), on this
 * TV: a seek in that kind starts there, the steps that failed skipped. A
 * plain move that lands forgets the kind.
 */
export interface AudioSeekMemory {
  /** Where a seek in a file of `kind` starts: 1 unless a later step is remembered. */
  step(kind: string): AudioSeekStep;
  /** Step `step` reached the place in a file of `kind`. */
  landed(kind: string, step: AudioSeekStep): void;
}

/** Where an audio kind is kept, apart from the video's refusals. */
const AUDIO = "audio:";

/** "flac": the audio file's extension in its address, which names what the TV plays; `null` when it has none. */
export function audioKind(url: string): string | null {
  const m = /\.([a-z0-9]{1,8})(?:[?#].*)?$/i.exec(url);
  return m ? m[1]!.toLowerCase() : null;
}

type AudioSteps = Record<string, { step: number; at: number }>;

/** Kept in the app's storage under `key` (per TV) for `SEEK_MEMORY_MS`; storage that fails forgets, and every step is tried. */
export function storedAudioSeekMemory(
  store: { get(key: string): string | null; set(key: string, value: string): void } | null | undefined,
  key: string,
  now: () => number = () => Date.now(),
): AudioSeekMemory {
  const read = (): AudioSteps => {
    try {
      const v = JSON.parse(store?.get(key) ?? "{}") as unknown;
      return v && typeof v === "object" && !Array.isArray(v) ? (v as AudioSteps) : {};
    } catch {
      return {};
    }
  };
  const write = (all: AudioSteps): void => {
    try {
      store?.set(key, JSON.stringify(all));
    } catch {
      // Storage full or blocked: the next seek tries every step again.
    }
  };
  return {
    step(kind) {
      const r = read()[AUDIO + kind];
      if (!r || typeof r.at !== "number" || now() - r.at >= SEEK_MEMORY_MS) return 1;
      return r.step === 2 || r.step === 3 ? r.step : 1;
    },
    landed(kind, step) {
      const all = read();
      let changed = false;
      // Kept by the step that worked, and dropped once a plain move works; kinds forgotten by now go with it.
      for (const k of Object.keys(all)) {
        const r = all[k];
        if (!r || typeof r.at !== "number" || now() - r.at >= SEEK_MEMORY_MS) {
          delete all[k];
          changed = true;
        }
      }
      if (step !== 1) {
        all[AUDIO + kind] = { step, at: now() };
        changed = true;
      } else if (AUDIO + kind in all) {
        delete all[AUDIO + kind];
        changed = true;
      }
      if (changed) write(all);
    },
  };
}
