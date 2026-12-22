// Settings → Troubleshooting (docs/API.md, "System"): types and React Query hooks.

import { keepPreviousData, queryOptions, useInfiniteQuery, useMutation, useQuery, useQueryClient, type InfiniteData } from "@tanstack/react-query";
import { api, qs } from "./client";
import type { DeviceKind, Id, PlaybackMethod, Timestamp } from "./types";

export type CheckStatus = "error" | "warning" | "note" | "unknown" | "ok";

export interface Check {
  id: string;
  status: CheckStatus;
  /** With `id`, what there are words for. */
  reason: string;
  /** What those words name: a size, a folder, a version. */
  values: Record<string, string | number>;
  /** The error itself, in English. */
  detail: string | null;
}

export interface Diagnostics {
  checked_at: Timestamp;
  /** Whether the library folders were looked into for this. */
  folders_checked: boolean;
  /** The worst first. */
  checks: Check[];
  server: {
    version: string;
    commit: string;
    os: string;
    arch: string;
    container: boolean;
    uptime_secs: number;
    transcoder_managed: boolean;
    transcoder_version: string | null;
    ffmpeg_version: string | null;
  };
}

/** Someone asked to play something: how it was answered. */
export interface Play {
  id: Id;
  at: Timestamp;
  item_id: Id;
  title: string | null;
  user: string;
  device: string | null;
  device_kind: DeviceKind | null;
  api: "pley" | "plex" | "jellyfin";
  /** The file, as people know it: "MKV · HEVC 3840×2160 HDR10 · AC3 5.1". */
  media: string | null;
  /** Null when it didn't begin. */
  method: PlaybackMethod | null;
  reasons: string[];
  encoder: string | null;
  decoder: string | null;
  /** The bitrate the player asked to stay under, in kbps. */
  max_bitrate: number | null;
  answered_ms: number;
  /** `left`: the player went away before it was answered. */
  failure: { code: string; message: string } | null;
  /** The player asks again after its last session failed: why, and its own name for the error. */
  after: "unplayable" | "audio_unplayable" | "not_smooth" | "seek_refused" | null;
  player_error: string | null;
  /** How fast its transcode goes, or went when the play ended: 1 is as fast as it plays. */
  speed: number | null;
  /** What FFmpeg failed on, when its transcode doesn't go on. */
  transcode_error: string | null;
}

export type LogLevel = "error" | "warn" | "info" | "debug" | "trace";

export interface LogEntry {
  /** RFC 3339, UTC. */
  at: string;
  level: LogLevel;
  message: string;
}

export interface DebugLog {
  /** This server writes a log file. */
  available: boolean;
  until: Timestamp | null;
}

export interface LogPage {
  /** Newest first. */
  entries: LogEntry[];
  /** Where the next page goes on, with entries in this one or not; null at the log's start. */
  before: string | null;
  /** The log went on without what `before` named: this page is its newest again. */
  restarted: boolean;
  files: { index: number; name: string; bytes: number; modified_at: Timestamp }[];
  debug: DebugLog;
}

/** Apart from `keys.system`, which every saved setting asks for again. */
const root = "troubleshooting";
const DIAGNOSTICS = [root, "diagnostics"];
const LOG = [root, "log"];

export const diagnosticsQuery = () =>
  queryOptions({ queryKey: DIAGNOSTICS, queryFn: () => api.get<Diagnostics>("/api/system/diagnostics") });

/** What is wrong with the server, never asked for again on its own. */
export function useDiagnostics() {
  return useQuery(diagnosticsQuery());
}

/** Looks again now, into the library folders too. */
export function useCheckAgain() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: () => api.post<Diagnostics>("/api/system/diagnostics", {}),
    onSuccess: (found) => qc.setQueryData(DIAGNOSTICS, found),
  });
}

/** Forgets a drive that is away from a library's folders: a scan then removes its titles. */
export function useForgetDrive() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ library, folder }: { library: Id; folder: string }) =>
      api.post(`/api/libraries/${library}/drives/forget`, { path: folder }),
    // Not waited for: the check asking for this goes once it is answered.
    onSuccess: () => void qc.invalidateQueries({ queryKey: DIAGNOSTICS }),
  });
}

/** The last plays, every 10 s: they come in while a device is tried. */
export function useLastPlays() {
  return useQuery({
    queryKey: [root, "plays"],
    queryFn: () => api.get<Play[]>("/api/system/plays"),
    staleTime: 0,
    refetchInterval: 10_000,
    refetchIntervalInBackground: false,
  });
}

/** The log from its newest entry back, a page at a time, as it was when it was opened or refreshed. */
export function useLog({ level, search }: { level: LogLevel | ""; search: string }) {
  const qc = useQueryClient();
  const queryKey = [...LOG, level, search];
  const log = useInfiniteQuery({
    queryKey,
    queryFn: ({ pageParam, signal }) =>
      api.get<LogPage>(`/api/system/logs${qs({ level: level || undefined, q: search || undefined, before: pageParam })}`, { signal }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.before ?? undefined,
    placeholderData: keepPreviousData,
    // Opened again, it begins at the newest page rather than asking for all it had.
    gcTime: 0,
    staleTime: Infinity,
  });
  const refresh = () => {
    qc.setQueryData<InfiniteData<LogPage, string | undefined>>(
      queryKey,
      (held) => held && { pages: held.pages.slice(0, 1), pageParams: held.pageParams.slice(0, 1) },
    );
    return log.refetch();
  };
  return { ...log, refresh };
}

/** Turns the debug log on for 30 minutes, or off. */
export function useSetDebugLog() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (on: boolean) => api.put<DebugLog>("/api/system/logs/debug", { on }),
    onSuccess: (debug) =>
      qc.setQueriesData<InfiniteData<LogPage>>(
        { queryKey: LOG },
        (held) => held && { ...held, pages: held.pages.map((page) => ({ ...page, debug })) },
      ),
  });
}

/** This server in a page of Markdown, with the log's last warnings and errors if `log`. */
export function useReport(log: boolean, enabled: boolean) {
  return useQuery({
    queryKey: [root, "report", log],
    queryFn: () => api.get<{ text: string }>(`/api/system/report${qs({ log: log ? 1 : undefined })}`),
    enabled,
    staleTime: 0,
    gcTime: 0,
  });
}
