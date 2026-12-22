import type { Check, Diagnostics } from "@/api/troubleshooting";
import { t } from "@/i18n";
import { formatBytes, formatPercent, formatRelative } from "@/lib/format";

/** What there are words for (`troubleshooting.checks`): a check and how it is. */
const WORDED = [
  "database.ok",
  "database.damaged",
  "database.checking",
  "transcoder.ok",
  "transcoder.down",
  "transcoder.starting",
  "transcoder.no_ffmpeg",
  "transcoder.other_api",
  "transcoder.other_version",
  "hardware.ok",
  "hardware.software",
  "hardware.none_found",
  "hardware.none_in_container",
  "hardware.unavailable",
  "hardware.video_off",
  "disk.data",
  "disk.transcodes",
  "transcode_folder.unusable",
  "libraries.ok",
  "libraries.looked",
  "libraries.unseen",
  "libraries.none",
  "libraries.unlisted",
  "libraries.scan_failed",
  "libraries.missing",
  "libraries.unreadable",
  "libraries.empty",
  "libraries.stuck",
  "libraries.asleep",
  "libraries.offline",
  "libraries.partly_unreadable",
  "watching.ok",
  "watching.off",
  "watching.failed",
  "metadata.no_tmdb_key",
  "metadata.key_refused",
  "live_tv.ok",
  "live_tv.channels",
  "live_tv.guide",
  "backups.ok",
  "backups.old",
  "backups.none",
  "network.ok",
  "network.not_listening",
  "network.this_computer_only",
  "network.container_network",
  "network.port_left_out",
  "memory.ok",
  "memory.full",
  "secret_key.ok",
  "secret_key.unusable",
] as const;

type Worded = (typeof WORDED)[number];
type CheckId = Worded extends `${infer Id}.${string}` ? Id : never;

/** The page where each is set right. */
const PAGES = {
  transcoder: "transcoder",
  hardware: "transcoder",
  disk: "dashboard",
  database: "dashboard",
  backups: "dashboard",
  libraries: "libraries",
  watching: "server",
  metadata: "metadata",
  live_tv: "livetv",
  network: "network",
} as const satisfies Partial<Record<CheckId, string>>;

export type Page = (typeof PAGES)[keyof typeof PAGES];

const isWorded = (key: string): key is Worded => (WORDED as readonly string[]).includes(key);
const isCheckId = (id: string): id is CheckId => WORDED.some((key) => key.startsWith(`${id}.`));

export const checkTitle = (check: Check): string =>
  isCheckId(check.id) ? t(`troubleshooting.titles.${check.id}`, { ns: "settings" }) : check.id;

export const checkPage = (check: Check): Page | undefined => (PAGES as Partial<Record<string, Page>>)[check.id];

/** How a check went, in a sentence. */
export function checkWords(check: Check, found: Pick<Diagnostics, "folders_checked">): string {
  if (check.reason === "unanswered") return t("troubleshooting.checks.unanswered", { ns: "settings" });
  let reason = check.reason;
  // Its status says whether that's enough.
  if (check.id === "disk") reason = String(check.values.place);
  if (check.id === "libraries" && reason === "ok" && found.folders_checked) reason = "looked";
  const key = `${check.id}.${reason}`;
  if (!isWorded(key)) return check.reason;
  const { at, free, total, percent, ...names } = check.values;
  return t(`troubleshooting.checks.${key}`, {
    ns: "settings",
    ...names,
    when: formatRelative(Number(at)),
    free: formatBytes(Number(free)),
    total: formatBytes(Number(total)),
    percent: formatPercent(Number(percent)),
  });
}
