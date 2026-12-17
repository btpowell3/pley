import type { TileKind } from "../kit/tile";

/** The kinds of the libraries' titles that search shows, each in a row of its own. */
export type ResultKind = "movie" | "show" | "season" | "episode" | "artist" | "album" | "track";

/** The tile each kind's row draws: episodes as stills, music as squares, the rest as posters. */
export const LIBRARY_TILES: Record<ResultKind, TileKind> = {
  movie: "poster",
  show: "poster",
  season: "poster",
  episode: "landscape",
  artist: "square",
  album: "square",
  track: "square",
};

/**
 * The libraries' rows, in the order their kind first comes among the
 * server's results (its `items`, best first: the titles whose name was
 * typed, then those found by the words of their summary), so the row with
 * the title named leads. Kinds search doesn't show (extras) have no row.
 */
export function libraryGroups(kinds: readonly string[]): ResultKind[] {
  const groups: ResultKind[] = [];
  for (const kind of kinds) {
    if (Object.prototype.hasOwnProperty.call(LIBRARY_TILES, kind) && !groups.includes(kind as ResultKind)) groups.push(kind as ResultKind);
  }
  return groups;
}
