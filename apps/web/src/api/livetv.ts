// Live TV (docs/API.md, "Live TV"): types and React Query hooks.

import { queryOptions, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { StreamCaps } from "@/lib/caps";
import { deviceFields } from "@/lib/castReceiver";
import { ending, reportsHeld } from "@/lib/progress";
import { t } from "@/i18n";
import { api, errorMessage, isApiError, qs } from "./client";
import type { Control, Id, Timestamp } from "./types";

export interface LiveSummary {
  /** Live TV is open to this account and has channels. */
  available: boolean;
  /** Open to this account (it may have no channels yet). */
  allowed: boolean;
  channels: number;
  /** Sources set up (administrators only; 0 for others). */
  sources: number;
  /** The channels watched last, newest first. */
  recent: Id[];
  /** This account may record, and recording is on. */
  can_record: boolean;
  /** This account has recordings, even with recording off (administrators: anyone's). */
  has_recordings: boolean;
  /** Why it can't record, to say so: recording is off (administrators alone are told), or it isn't open to this account. */
  why_not_record: "off" | "not_allowed" | null;
}

export interface Program {
  channel_id: Id;
  start: Timestamp;
  stop: Timestamp;
  title: string;
  subtitle: string | null;
  description: string | null;
  categories: string[];
  /** Same-origin picture URL, when the guide has one. */
  image: string | null;
  season: number | null;
  episode: number | null;
  is_new: boolean;
  is_live: boolean;
  rating: string | null;
  /** This account's recording of it; `waiting`: under way, but with no connection yet. */
  recording: "scheduled" | "recording" | "waiting" | "conflict" | null;
  /** One of this account's series records its title on this channel. */
  series_rule: boolean;
}

export interface Channel {
  id: Id;
  source_id: Id;
  /** Its source's short id, which its address carries: `/live/{source_uid}/{id}`. */
  source_uid: string;
  name: string;
  number: string | null;
  group: string;
  /** Same-origin logo URL, when the channel has one. */
  logo: string | null;
  favorite: boolean;
  /** The guide has programs for it. */
  has_guide: boolean;
  now: Program | null;
  next: Program | null;
}

export interface Guide {
  from: Timestamp;
  to: Timestamp;
  /** Programs by channel id. */
  programs: Record<string, Program[]>;
}

/** A group of channels as the provider names it. */
export interface LiveGroup {
  name: string;
  /** The region its name begins with ("UK" of "UK| Sport"). */
  region: string | null;
  /** The name without its region ("Sport"). */
  label: string;
  count: number;
}

export interface LiveGroups {
  /** Channels shown in all. */
  total: number;
  favorites: number;
  recent: number;
  groups: LiveGroup[];
}

/** Which channels a list has. */
export type LiveCategory = { kind: "all" } | { kind: "favorites" } | { kind: "recent" } | { kind: "group"; group: string };

export interface ChannelPage {
  /** Channels in the whole list. */
  total: number;
  offset: number;
  channels: Channel[];
}

/** Channels asked for at once. */
export const CHANNEL_PAGE = 100;

/** "all", "favorites", "recent" or "group:<name>": in URLs and storage. */
export function categoryKey(c: LiveCategory): string {
  return c.kind === "group" ? `group:${c.group}` : c.kind;
}

export function parseCategory(key: string | null | undefined): LiveCategory {
  if (key === "favorites" || key === "recent") return { kind: key };
  if (key?.startsWith("group:")) return { kind: "group", group: key.slice(6) };
  return { kind: "all" };
}

function browseParams(category: LiveCategory, search: string) {
  return {
    category: category.kind,
    group: category.kind === "group" ? category.group : undefined,
    q: search.trim() || undefined,
  };
}

export interface Watching {
  session_id: string;
  /** The live HLS playlist. */
  url: string;
  kind: "hls" | "stream";
  channel: Channel;
}

// ---------------------------------------------------------------- recordings

/** `deleted`: its file is gone, `reason` says why; `missing`: its file isn't where it was. */
export type RecordingState = "scheduled" | "recording" | "done" | "failed" | "deleted" | "missing";

export type RecordingReason =
  | "no_tuner"
  | "channel_gone"
  | "disk_full"
  | "over_limit"
  | "write_failed"
  | "no_folder"
  | "not_moved"
  | "interrupted"
  | "stopped"
  | "recording_off"
  | "expired"
  | "made_room"
  | "removed"
  | "series_kept";

export interface Recording {
  id: Id;
  /** Null once the channel is gone. */
  channel_id: Id | null;
  channel_name: string;
  title: string;
  subtitle: string | null;
  description: string | null;
  categories: string[];
  season: number | null;
  episode: number | null;
  start: Timestamp;
  stop: Timestamp;
  padding_before: number;
  padding_after: number;
  state: RecordingState;
  /** Why it failed, or was cut short. */
  reason: RecordingReason | null;
  /** The connections are taken by recordings before it. */
  conflict: boolean;
  /** Under way, but not recording for now: refused a connection, by the server or the provider, or its channel is gone. */
  waiting: boolean;
  bytes: number;
  /** Its item once done, to play it. */
  item_id: Id | null;
  /** Where this account stopped watching it, and whether it watched it. */
  position_ms: number;
  watched: boolean;
  /** How long it plays, once done. */
  duration_ms: number | null;
  /** This account asked for it, or keeps it (others see it as the settings say, administrators everyone's). */
  mine: boolean;
  /** One of this account's series did. */
  series: boolean;
  /** This account keeps it: it isn't deleted for its age or for room. */
  keep: boolean;
  /** When it is deleted for its age, unless someone keeps it. */
  expires_at: Timestamp | null;
  /** The guide names it a film. */
  film: boolean;
  /** Recordings of one show share it: its title, folded. */
  group: string;
  /** Who asked for it: administrators only. */
  owners?: { user_id: Id; username: string; series: boolean; keep: boolean }[];
}

/**
 * A title as the server matches series by: its letters and digits, each
 * then lowercase on its own, as Rust's `char::is_alphanumeric` and
 * `char::to_lowercase` have them (a Hindi vowel sign kept, a Greek final Σ
 * as σ).
 */
export function foldTitle(title: string): string {
  return Array.from(title.matchAll(/[\p{Alphabetic}\p{N}]/gu), (m) => m[0].toLowerCase()).join("");
}

/** What recording, its series or deleting its file said when it didn't go, in the language shown. */
export function recordingError(err: unknown): string {
  const code = isApiError(err) ? RECORDING_ERRORS.find((known) => known === err.code) : undefined;
  return code ? t(`recordings.errors.${code}`, { ns: "livetv" }) : errorMessage(err);
}

/** The codes of the server's answers about recordings that the app says in its own words. */
const RECORDING_ERRORS = [
  "no_recording_access",
  "recording_off",
  "too_many_recordings",
  "too_many_scheduled",
  "too_many_series",
  "not_deleted",
  "state_changed",
  "not_yours",
  "recordings_folder",
] as const;

/** Where a recording that isn't over stands: to come, or under way. */
export type OpenState = Extract<RecordingState, "scheduled" | "recording">;

/** This account's recording of a program, to come or under way. */
export function recordingOf(recordings: Recording[] | undefined, channelId: Id, start: Timestamp): (Recording & { state: OpenState }) | undefined {
  return recordings
    ?.filter((r): r is Recording & { state: OpenState } => r.state === "scheduled" || r.state === "recording")
    .find((r) => r.mine && r.channel_id === channelId && r.start === start);
}

/** This account's series that records `title` on channel `channelId`. */
export function ruleOf(rules: RecordingRule[] | undefined, title: string, channelId: Id): RecordingRule | undefined {
  const key = foldTitle(title);
  return rules?.find((r) => foldTitle(r.title) === key && (r.channel_id == null || r.channel_id === channelId));
}

/**
 * This account's recordings done that its series `rule` lets go of at once when it keeps only its `latest` (0: all of
 * them), oldest last: those kept don't count, as on the server. None when it kept no more than that already.
 */
export function pastLatest(recordings: Recording[] | undefined, rule: RecordingRule, latest: number): Recording[] {
  if (!recordings || !latest || (rule.keep_latest && latest >= rule.keep_latest)) return [];
  const group = foldTitle(rule.title);
  // Recordings don't name their series: a channel gone since is known by its name.
  const onItsChannel = (r: Recording) =>
    rule.channel_id == null || (r.channel_id == null ? r.channel_name === rule.channel_name : r.channel_id === rule.channel_id);
  return recordings
    .filter((r) => r.state === "done" && r.mine && r.series && !r.keep && r.group === group && onItsChannel(r))
    .sort((a, b) => b.start - a.start || b.id - a.id)
    .slice(latest);
}

export interface RecordingRule {
  id: Id;
  title: string;
  /** Null: every channel. */
  channel_id: Id | null;
  channel_name: string | null;
  new_only: boolean;
  padding_before: number;
  padding_after: number;
  /** Its latest recordings done that are kept; 0: all of them. */
  keep_latest: number;
  /** Its recordings to come. */
  scheduled: number;
}

// ---------------------------------------------------------------- admin

export type LiveAccess = "everyone" | "home" | "admins";

/** Who sees the recordings others asked for (administrators see them all, age-limited profiles only their own). */
export type RecordingsSeenBy = "owners" | "home" | "everyone";

export interface LiveSettings {
  access: LiveAccess;
  /** Profiles with an age limit see Live TV too. */
  age_limited: boolean;
  deinterlace: boolean;
  /** The most lines a transcoded channel has; null: as many as it has. */
  max_height: number | null;
  timeshift_minutes: number;
  refresh_hours: number;
  guide_days: number;
  /** Channels that didn't play, and a provider's divider rows, are left out. */
  hide_offline: boolean;
  /** People who watch Live TV whatever `access` says, and people who don't (administrators always do). */
  allowed_users: Id[];
  denied_users: Id[];
  /** Who may record, of those who watch (administrators always do). */
  recording: LiveAccess;
  /** Who sees the recordings others asked for. */
  recordings_seen_by: RecordingsSeenBy;
  /** Seconds recorded before a program and after it, unless whoever records it says otherwise. */
  recordings_padding_before: number;
  recordings_padding_after: number;
  /** What a recording leaves free on its disk is 5% of it, between 10 and 100 GB. */
  recordings_min_free_auto: boolean;
  /** Otherwise, a recording doesn't start, and stops, with less free on its disk (GB). */
  recordings_min_free_gb: number;
  /** Recording is on (a beta: off until an administrator turns it on). */
  recording_enabled: boolean;
  /** The folder recordings go in; null: Pley's own, `recordings` in its data folder. */
  recordings_folder: string | null;
  /** The most recordings take, in GB; 0: Automatic, as much as the disks have beyond what they keep free. */
  recordings_max_gb: number;
  /** Recordings are deleted this many days after they're recorded, unless kept; 0: never. */
  recordings_keep_days: number;
  /** The oldest recordings, not kept, are deleted to make room for new ones. */
  recordings_make_room: boolean;
}

/** Whether a folder takes recordings: `POST /api/live/settings/recordings/check`. */
export interface FolderCheck {
  path: string;
  exists: boolean;
  /** Not there yet: it is made when saved. */
  will_create: boolean;
  writable: boolean;
  free_bytes: number | null;
  total_bytes: number | null;
  /** In Pley's data folder: backups of it take recordings too. */
  in_data_folder: boolean;
  problem: FolderProblem | null;
  /** How the server runs, for a problem its setup decides. */
  hint: "docker" | "unraid" | "systemd" | "synology" | "windows" | null;
}

export type FolderProblem =
  | "not_absolute"
  | "too_long"
  | "missing"
  | "not_a_folder"
  | "system_folder"
  | "in_data_folder"
  | "not_mounted"
  | "library_folder"
  | "read_only"
  | "denied"
  | "no_space"
  | "write_failed";

/** The space recordings take and have: `GET /api/live/recordings/space`. */
export interface RecordingsSpace {
  used_bytes: number;
  recordings: number;
  /** The most recordings may take; null: Automatic. */
  max_bytes: number | null;
  /** What they could take now, when that's Automatic; null when a disk can't say. */
  could_take_bytes: number | null;
  /** Free space is Automatic. */
  min_free_auto: boolean;
  /** What a disk of no known size keeps free. */
  min_free_bytes: number;
  keep_days: number;
  make_room: boolean;
  /**
   * Where recordings go now, whether it's there (not: a disk away), what its disk keeps free, and whether it's the
   * data folder's disk (Automatic leaves half of it); free and total null when the disk can't say.
   */
  folders: {
    path: string;
    free_bytes: number | null;
    total_bytes: number | null;
    min_free_bytes: number;
    found: boolean;
    on_data_disk: boolean;
  }[];
}

export type SourceKind = "m3u" | "xtream" | "hdhomerun";

/** What an HDHomeRun tuner says it is. */
export interface HdhomerunDevice {
  id: string;
  name: string;
  model: string;
  tuners: number;
}

export interface XtreamAccount {
  status: string;
  expires_at: Timestamp | null;
  max_connections: number | null;
  active_connections: number | null;
  trial: boolean;
}

export interface LiveSource {
  id: Id;
  /** Its short id, which its channels' addresses carry. */
  uid: string;
  name: string;
  kind: SourceKind;
  url: string;
  username: string;
  password_set: boolean;
  guide_url: string;
  user_agent: string;
  /** 0: no limit. */
  max_connections: number;
  enabled: boolean;
  /** Its groups listed A to Z, not in the provider's order. */
  sort_groups: boolean;
  /** Its channels play on another source with this too, which has the same channel, when it's full. */
  failover: boolean;
  created_at: Timestamp;
  channels_at: Timestamp | null;
  channels_error: string | null;
  guide_at: Timestamp | null;
  guide_error: string | null;
  account: XtreamAccount | null;
  device: HdhomerunDevice | null;
  channel_count: number;
  hidden_count: number;
  guided_count: number;
  connections_in_use: number;
  refreshing: boolean;
}

export interface SourceInput {
  name: string;
  kind: SourceKind;
  url: string;
  username: string;
  /** Omitted: the saved one is kept. */
  password?: string;
  guide_url: string;
  user_agent: string;
  max_connections: number;
  enabled: boolean;
  sort_groups: boolean;
  failover: boolean;
}

export interface SourceTest {
  channels: number;
  groups: number;
  guide_url: string | null;
  account: XtreamAccount | null;
  device: HdhomerunDevice | null;
}

export interface LineupChannel {
  id: Id;
  source_id: Id;
  name: string;
  number: string | null;
  group: string;
  logo: string | null;
  guide_id: string;
  hidden: boolean;
  source_name: string;
  source_number: string | null;
  source_guide_id: string;
  matched_guide_id: string | null;
  custom_name: string | null;
  custom_number: string | null;
  custom_guide_id: string | null;
  has_guide: boolean;
  /** It didn't play when last tried, or it is a provider's divider row. */
  offline: boolean;
  offline_since: Timestamp | null;
}

export interface LineupGroup extends LiveGroup {
  /** Its channels hidden. */
  hidden: number;
  /** Its channels that don't play (or are divider rows). */
  offline: number;
}

/** Which of the lineup's channels administrators list. */
export type LineupState = "all" | "shown" | "hidden" | "no-guide" | "offline";

/** The lineup's channels to list or change. */
export interface LineupFilter {
  source_id?: Id;
  group?: string;
  state?: LineupState;
  /** A name, or a number's beginning. */
  q?: string;
}

export interface LineupPage {
  total: number;
  /** Of `total`, how many are hidden. */
  hidden: number;
  offset: number;
  channels: LineupChannel[];
}

export interface LineupPatch {
  ids: Id[];
  /** Every channel this filter keeps too. */
  filter?: LineupFilter;
  /** Every channel of these groups too. */
  groups?: string[];
  hidden?: boolean;
  /** "" goes back to the source's. */
  name?: string;
  number?: string;
  guide_id?: string;
}

/** What a channel is (the provider's video and sound, by ffprobe's names) and what the transcoder makes of it. */
export interface LivePlan {
  video_codec: string | null;
  width: number | null;
  height: number | null;
  frame_rate: number | null;
  interlaced: boolean;
  /** The provider's video: 8, 10, 12 (an older server says nothing: taken as 8). */
  bit_depth?: number | null;
  audio_codec: string | null;
  audio_channels: number | null;
  /** "copy", "none" (a radio channel), or the encoder transcoding it. */
  video: string;
  /** "copy", "aac" (made AAC stereo) or "none". */
  audio: string;
  /** A transcode's lines, and its video's kbit/s; null when copied. */
  out_height?: number | null;
  video_kbps?: number | null;
}

/** A watch session's plan: with the server's Deinterlace setting, and what the provider sends now. */
export interface SessionPlan extends LivePlan {
  /** Settings → Live TV's Deinterlace (an older server says nothing: on). */
  deinterlace?: boolean;
  /** What the provider sends now, kbit/s. */
  kbps?: number;
}

export interface TunerStatus {
  channel_id: Id;
  channel_name: string;
  source_id: Id;
  source_name: string;
  started_at: Timestamp;
  connected: boolean;
  error: string | null;
  bytes_in: number;
  kbps: number;
  viewers: { session_id: string; user_id: Id; username: string; kind: "hls" | "stream"; started_at: Timestamp }[];
  /** Recordings holding it: stopping it stops them. */
  recordings?: number;
  idle: boolean;
  plan: LivePlan | null;
  /** An HLS player asked for it: the transcoder makes it now. Until then players read it as the provider sends it. */
  transcoding?: boolean;
}

// ---------------------------------------------------------------- queries

export const liveKeys = {
  all: ["live"] as const,
  summary: ["live", "summary"] as const,
  channels: ["live", "channels"] as const,
  channel: (id: Id) => ["live", "channels", id] as const,
  plan: (sessionId: string) => ["live", "sessions", sessionId, "plan"] as const,
  groups: ["live", "groups"] as const,
  browse: ["live", "browse"] as const,
  page: (category: LiveCategory, search: string, page: number) =>
    ["live", "browse", categoryKey(category), search.trim(), page] as const,
  around: (category: LiveCategory, id: Id) => ["live", "browse", categoryKey(category), "", "around", id] as const,
  guide: (from: Timestamp, to: Timestamp, ids?: string) => ["live", "guide", from, to, ids ?? "all"] as const,
  recordings: ["live", "recordings"] as const,
  rules: ["live", "rules"] as const,
  // Administrators'.
  settings: ["live", "admin", "settings"] as const,
  sources: ["live", "admin", "sources"] as const,
  lineup: ["live", "admin", "lineup"] as const,
  lineupGroups: ["live", "admin", "lineup", "groups"] as const,
  lineupPage: (filter: LineupFilter, page: number) => ["live", "admin", "lineup", "page", JSON.stringify(filter), page] as const,
  tuners: ["live", "admin", "tuners"] as const,
  space: ["live", "admin", "space"] as const,
};

export const liveQueries = {
  summary: () => queryOptions({ queryKey: liveKeys.summary, queryFn: () => api.get<LiveSummary>("/api/live") }),
  channel: (id: Id) =>
    queryOptions({
      queryKey: liveKeys.channel(id),
      queryFn: ({ signal }) => api.get<Channel>(`/api/live/channels/${id}`, { signal }),
    }),
  groups: () =>
    queryOptions({
      queryKey: liveKeys.groups,
      queryFn: ({ signal }) => api.get<LiveGroups>("/api/live/groups", { signal }),
      staleTime: 60_000,
    }),
  /** Page `page` (CHANNEL_PAGE channels) of a category's channels matching `search`. */
  page: (category: LiveCategory, search: string, page: number) =>
    queryOptions({
      queryKey: liveKeys.page(category, search, page),
      queryFn: ({ signal }) =>
        api.get<ChannelPage>(
          `/api/live/browse${qs({ ...browseParams(category, search), offset: page * CHANNEL_PAGE, limit: CHANNEL_PAGE })}`,
          { signal },
        ),
      staleTime: 30_000,
      // What's on now changes as time passes.
      refetchInterval: 60_000,
      refetchIntervalInBackground: false,
    }),
  /** The page of a category with channel `id` in it. */
  around: (category: LiveCategory, id: Id) =>
    queryOptions({
      queryKey: liveKeys.around(category, id),
      queryFn: ({ signal }) =>
        api.get<ChannelPage>(`/api/live/browse${qs({ ...browseParams(category, ""), around: id, limit: CHANNEL_PAGE })}`, {
          signal,
        }),
      staleTime: 30_000,
      refetchInterval: 60_000,
      refetchIntervalInBackground: false,
    }),
  /** The guide of channels `ids` (comma-separated; every channel without). */
  guide: (from: Timestamp, to: Timestamp, ids?: string) =>
    queryOptions({
      queryKey: liveKeys.guide(from, to, ids),
      queryFn: ({ signal }) => api.get<Guide>(`/api/live/guide${qs({ from, to, ids })}`, { signal }),
      staleTime: 5 * 60_000,
    }),
  recordings: () =>
    queryOptions({
      queryKey: liveKeys.recordings,
      queryFn: ({ signal }) => api.get<Recording[]>("/api/live/recordings", { signal }),
      staleTime: 30_000,
    }),
  rules: () =>
    queryOptions({ queryKey: liveKeys.rules, queryFn: ({ signal }) => api.get<RecordingRule[]>("/api/live/rules", { signal }) }),
  settings: () => queryOptions({ queryKey: liveKeys.settings, queryFn: () => api.get<LiveSettings>("/api/live/settings") }),
  sources: () => queryOptions({ queryKey: liveKeys.sources, queryFn: () => api.get<LiveSource[]>("/api/live/sources") }),
  lineupGroups: () =>
    queryOptions({ queryKey: liveKeys.lineupGroups, queryFn: () => api.get<LineupGroup[]>("/api/live/lineup/groups") }),
  /** Page `page` (CHANNEL_PAGE channels) of the lineup `filter` keeps. */
  lineupPage: (filter: LineupFilter, page: number) =>
    queryOptions({
      queryKey: liveKeys.lineupPage(filter, page),
      queryFn: ({ signal }) =>
        api.get<LineupPage>(
          `/api/live/lineup/page${qs({ ...filter, q: filter.q?.trim() || undefined, offset: page * CHANNEL_PAGE, limit: CHANNEL_PAGE })}`,
          { signal },
        ),
    }),
  tuners: () => queryOptions({ queryKey: liveKeys.tuners, queryFn: () => api.get<TunerStatus[]>("/api/live/tuners") }),
};

export function useLiveSummary(enabled = true) {
  return useQuery({ ...liveQueries.summary(), enabled });
}

export function useGuide(from: Timestamp, to: Timestamp) {
  return useQuery(liveQueries.guide(from, to));
}

export function useLiveGroups(enabled = true) {
  return useQuery({ ...liveQueries.groups(), enabled });
}

export function useSetFavorite() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, favorite }: { id: Id; favorite: boolean }) =>
      favorite ? api.put<void>(`/api/live/channels/${id}/favorite`) : api.del<void>(`/api/live/channels/${id}/favorite`),
    onMutate: async ({ id, favorite }) => {
      await qc.cancelQueries({ queryKey: liveKeys.channels });
      await qc.cancelQueries({ queryKey: liveKeys.browse });
      const mark = (c: Channel) => (c.id === id ? { ...c, favorite } : c);
      qc.setQueriesData<ChannelPage>({ queryKey: liveKeys.browse }, (page) => page && { ...page, channels: page.channels.map(mark) });
      qc.setQueryData<Channel>(liveKeys.channel(id), (c) => c && { ...c, favorite });
      qc.setQueryData<LiveGroups>(liveKeys.groups, (g) => g && { ...g, favorites: Math.max(0, g.favorites + (favorite ? 1 : -1)) });
    },
    onSettled: () =>
      Promise.all([
        qc.invalidateQueries({ queryKey: liveKeys.channels }),
        qc.invalidateQueries({ queryKey: liveKeys.browse }),
        qc.invalidateQueries({ queryKey: liveKeys.groups }),
      ]),
  });
}

// ---------------------------------------------------------------- recording hooks

export function useRecordings(enabled = true) {
  return useQuery({ ...liveQueries.recordings(), enabled });
}

/** The space recordings take and have: administrators only. */
export function useRecordingsSpace(enabled = true) {
  return useQuery({
    queryKey: liveKeys.space,
    queryFn: () => api.get<RecordingsSpace>("/api/live/recordings/space"),
    enabled,
    refetchInterval: 60_000,
  });
}

/** Whether recordings can be written in `path`, or in Pley's own folder when it's empty. */
export function useCheckRecordingsFolder() {
  return useMutation({
    mutationFn: (body: { path: string }) => api.post<FolderCheck>("/api/live/settings/recordings/check", body),
  });
}

/**
 * Says why a change to recordings didn't go. The hooks below call it as the server answers: the callbacks of `mutate`
 * wait for what shows recordings to be fetched again, and never come once the dialog that asked is closed.
 */
type SayError = (err: unknown) => void;

/** Keeps a recording, or lets it go. */
export function useKeepRecording(onError?: SayError) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, keep }: { id: Id; keep: boolean }) => api.put<Recording>(`/api/live/recordings/${id}`, { keep }),
    onError,
    onSettled: () => invalidateRecordings(qc),
  });
}

export function useRecordingRules(enabled = true) {
  return useQuery({ ...liveQueries.rules(), enabled });
}

/**
 * Recordings changed: they, the series and the guide's marks are fetched again, and the summary, which says whether
 * there are any: Live TV's Recordings tab, and Live TV itself without channels, come and go with them.
 */
export function invalidateRecordings(qc: ReturnType<typeof useQueryClient>) {
  return Promise.all([
    qc.invalidateQueries({ queryKey: liveKeys.summary }),
    qc.invalidateQueries({ queryKey: liveKeys.recordings }),
    qc.invalidateQueries({ queryKey: liveKeys.rules }),
    qc.invalidateQueries({ queryKey: ["live", "guide"] }),
    qc.invalidateQueries({ queryKey: liveKeys.browse }),
    qc.invalidateQueries({ queryKey: liveKeys.channels }),
    qc.invalidateQueries({ queryKey: liveKeys.space }),
  ]);
}

/** Records a program of the guide (`start`), or what's on now (`now`). */
export function useRecord(onError?: SayError) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (body: { channel_id: Id; start?: Timestamp; now?: boolean }) => api.post<Recording>("/api/live/recordings", body),
    onError,
    onSettled: () => invalidateRecordings(qc),
  });
}

/**
 * Lets a recording go: one to come is canceled and one under way stopped once nobody wants it; one done is deleted
 * once everyone who asked for it let go of it. `state`, sent to stop or cancel one, is where the page shows it: the
 * server does nothing (`409 state_changed`) when it isn't there any more, so Stop never deletes one that just ended.
 */
export function useDeleteRecording(onError?: SayError) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, state }: { id: Id; state?: OpenState }) => api.del<void>(`/api/live/recordings/${id}${qs({ state })}`),
    onError,
    onSettled: () => invalidateRecordings(qc),
  });
}

export function useAddRule(onError?: SayError) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (body: { title: string; channel_id?: Id | null; new_only?: boolean; keep_latest?: number }) =>
      api.post<RecordingRule>("/api/live/rules", body),
    onError,
    onSettled: () => invalidateRecordings(qc),
  });
}

export function useUpdateRule(onError?: SayError) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({
      id,
      ...body
    }: {
      id: Id;
      new_only?: boolean;
      padding_before?: number;
      padding_after?: number;
      keep_latest?: number;
    }) =>
      api.put<RecordingRule>(`/api/live/rules/${id}`, body),
    onError,
    onSettled: () => invalidateRecordings(qc),
  });
}

export function useDeleteRule(onError?: SayError) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: Id) => api.del<void>(`/api/live/rules/${id}`),
    onError,
    onSettled: () => invalidateRecordings(qc),
  });
}

// ---------------------------------------------------------------- admin hooks

export function useLiveSettings() {
  return useQuery(liveQueries.settings());
}

export function useSaveLiveSettings() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (settings: LiveSettings) => api.put<LiveSettings>("/api/live/settings", settings),
    onSuccess: (data) => {
      qc.setQueryData(liveKeys.settings, data);
      void qc.invalidateQueries({ queryKey: liveKeys.summary });
      void qc.invalidateQueries({ queryKey: liveKeys.space });
    },
  });
}

export function useLiveSources() {
  return useQuery({
    ...liveQueries.sources(),
    // A source being read says so until it is done.
    refetchInterval: (q) => (q.state.data?.some((s) => s.refreshing) ? 2000 : false),
  });
}

function useInvalidateLive() {
  const qc = useQueryClient();
  return () => qc.invalidateQueries({ queryKey: liveKeys.all });
}

export function useAddSource() {
  const invalidate = useInvalidateLive();
  return useMutation({
    mutationFn: (input: SourceInput) => api.post<LiveSource>("/api/live/sources", input),
    onSuccess: invalidate,
  });
}

export function useUpdateSource() {
  const invalidate = useInvalidateLive();
  return useMutation({
    mutationFn: ({ id, input }: { id: Id; input: SourceInput }) => api.put<LiveSource>(`/api/live/sources/${id}`, input),
    onSuccess: invalidate,
  });
}

export function useDeleteSource() {
  const invalidate = useInvalidateLive();
  return useMutation({ mutationFn: (id: Id) => api.del<void>(`/api/live/sources/${id}`), onSuccess: invalidate });
}

export function useRefreshSource() {
  const invalidate = useInvalidateLive();
  return useMutation({ mutationFn: (id: Id) => api.post<void>(`/api/live/sources/${id}/refresh`), onSuccess: invalidate });
}

export function useTestSource() {
  return useMutation({
    mutationFn: (body: SourceInput & { source_id?: Id }) => api.post<SourceTest>("/api/live/sources/test", body),
  });
}

export function useLineupGroups(enabled = true) {
  return useQuery({ ...liveQueries.lineupGroups(), enabled });
}

export function usePatchLineup() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (patch: LineupPatch) => api.patch<void>("/api/live/lineup", patch),
    onMutate: async (patch) => {
      if (patch.hidden === undefined) return;
      await qc.cancelQueries({ queryKey: liveKeys.lineup });
      const ids = new Set(patch.ids);
      const mark = (c: LineupChannel) => (ids.has(c.id) ? { ...c, hidden: patch.hidden! } : c);
      qc.setQueriesData<LineupPage>({ queryKey: [...liveKeys.lineup, "page"] }, (page) => page && { ...page, channels: page.channels.map(mark) });
    },
    onSettled: () => qc.invalidateQueries({ queryKey: liveKeys.all }),
  });
}

export function useTuners(enabled = true) {
  return useQuery({ ...liveQueries.tuners(), enabled, refetchInterval: 5000, refetchIntervalInBackground: false });
}

export function useStopTuner() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (channelId: Id) => api.del<void>(`/api/live/tuners/${channelId}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: liveKeys.tuners }),
  });
}

/** A connection of a source whose connections are all in use (a `409`'s `connections`). */
export interface BusyConnection {
  channel_id: Id;
  channel_name: string;
  /** Who watches it: named to administrators only. */
  watchers: string[];
  people: number;
  /** Only you watch it (on another device). */
  yours: boolean;
  /** You may take it over: it's yours, or you're an administrator and nobody watching it is. */
  can_take_over: boolean;
  /** A recording holds it: nobody takes it over. */
  recording?: boolean;
}

/** The connections a `409` from watching says are in use. */
export function busyConnections(err: unknown): BusyConnection[] {
  const body = (err as { body?: { connections?: BusyConnection[] } } | null)?.body;
  return Array.isArray(body?.connections) ? body.connections : [];
}

/**
 * Starts watching a channel on this device; `takeOver`: the channel whose
 * connection to take; `controls`: the remote's commands its player obeys.
 */
export function watchChannel(id: Id, clientId: string, takeOver?: Id, controls?: Control[]): Promise<Watching> {
  return api.post<Watching>(`/api/live/channels/${id}/watch`, {
    client_id: clientId,
    take_over: takeOver,
    controls,
    ...deviceFields(),
  });
}

/**
 * What the channel a session watches is made into, once the transcoder has
 * looked at it (null when that takes too long).
 */
export function livePlan(sessionId: string): Promise<SessionPlan | null> {
  return api.get<SessionPlan | null>(`/api/live/sessions/${encodeURIComponent(sessionId)}/plan`);
}

/**
 * The session's player can't show the channel's picture as big as it is
 * made: `true` when its playlist, read again, has a smaller one (1080p).
 */
export async function askSmaller(sessionId: string): Promise<boolean> {
  const answer = await api.post<{ smaller: boolean }>(`/api/live/sessions/${encodeURIComponent(sessionId)}/smaller`, {});
  return answer.smaller;
}

/** How often an open Playback details asks the plan again, ms: for what the provider sends now. */
const PLAN_EVERY = 2500;

/** A watch session's plan, asked again every few seconds while `open` (the server answers one it knows at once). */
export function useSessionPlan(sessionId: string | null, open: boolean) {
  return useQuery({
    queryKey: liveKeys.plan(sessionId ?? ""),
    queryFn: () => livePlan(sessionId ?? ""),
    enabled: open && !!sessionId,
    refetchInterval: PLAN_EVERY,
    // Asked again soon anyway.
    retry: false,
  });
}

/** Left as it is by the transcoder: copied, or not there. */
export const asIs = (made: string) => made === "copy" || made === "none";

/**
 * Why a channel isn't played from its stream: its video is interlaced (the
 * transcoder makes it progressive), or this device doesn't play its video
 * or its sound (`codec`: null when the server doesn't know it).
 */
export type NotAsSent =
  | { why: "interlaced" | "nothing" }
  | { why: "video" | "audio"; codec: string | null };

/**
 * Why a player that reads MPEG-TS doesn't play a channel from `stream.ts`;
 * null when it does. It plays one sent as it is (H.264, AAC, or either
 * alone), and one whose progressive video (at its bit depth) and sound
 * `caps` say this device plays as the provider sends them. Without `caps`,
 * only the first.
 */
export function notAsSent(plan: SessionPlan, caps?: StreamCaps | null): NotAsSent | null {
  if (plan.video === "none" && plan.audio === "none") return { why: "nothing" };
  if (asIs(plan.video) && asIs(plan.audio)) return null;
  if (!asIs(plan.video)) {
    // Interlaced video is the transcoder's while it makes it progressive.
    if (plan.interlaced && plan.deinterlace !== false) return { why: "interlaced" };
    const depth = plan.bit_depth ?? 8;
    if (!caps?.video.some((v) => v.codec === plan.video_codec && v.max_bit_depth >= depth)) {
      return { why: "video", codec: plan.video_codec };
    }
  }
  if (!asIs(plan.audio) && !(plan.audio_codec && caps?.audio_codecs.includes(plan.audio_codec))) {
    return { why: "audio", codec: plan.audio_codec };
  }
  return null;
}

/** A channel a player that reads MPEG-TS plays from `stream.ts` ({@link notAsSent} has the rule). */
export function playsAsSent(plan: SessionPlan, caps?: StreamCaps | null): boolean {
  return notAsSent(plan, caps) === null;
}

/** The channel's MPEG-TS as the provider sends it, for this device. */
export function streamUrl(channelId: Id, clientId: string): string {
  return `/api/live/channels/${channelId}/stream.ts${qs({ client_id: clientId })}`;
}

/**
 * Stops watching (keepalive: also as the page goes away), as a profile
 * switch waits for (`sessionsEnded`); dropped while it holds reports (`reportsHeld`).
 */
export function leaveChannel(sessionId: string, keepalive = false): Promise<void> {
  if (reportsHeld()) return Promise.resolve();
  return ending(api.del<void>(`/api/live/sessions/${encodeURIComponent(sessionId)}`, { keepalive }).catch(() => undefined));
}

// ---------------------------------------------------------------- helpers

/** The program's place between its start and stop at `now` (0–1). */
export function programProgress(p: Pick<Program, "start" | "stop">, now: number): number {
  return Math.max(0, Math.min(1, (now - p.start) / Math.max(1, p.stop - p.start)));
}
