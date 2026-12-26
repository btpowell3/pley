import { memo, useState } from "react";
import { Link } from "react-router";
import {
  Check,
  ChevronDown,
  ChevronUp,
  CircleDot,
  Clapperboard,
  HardDrive,
  ListVideo,
  Pin,
  PinOff,
  Play,
  RefreshCw,
  Repeat,
  Search,
  SlidersHorizontal,
  Trash2,
  TriangleAlert,
  X,
} from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { errorMessage } from "@/api/client";
import { currentLocale } from "@/i18n";
import {
  liveKeys,
  pastLatest,
  recordingError,
  useDeleteRecording,
  useKeepRecording,
  useLiveSummary,
  useRecordingRules,
  useRecordings,
  useRecordingsSpace,
  useUpdateRule,
  type Recording,
  type RecordingRule,
} from "@/api/livetv";
import type { Id } from "@/api/types";
import { useAuth } from "@/auth";
import { ConfirmModal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Badge, Button, buttonClass, EmptyState, Select, Skeleton, Toggle } from "@/components/ui";
import { cn } from "@/lib/cn";
import { useElementWidth } from "@/lib/hooks";
import { formatBytes, formatDay } from "@/lib/format";
import { playUrl } from "@/lib/usePlayItem";
import { formatGuideDay, formatSpan, useNow } from "./common";
import { StopSeries } from "./StopSeries";
import { WhyNotRecord } from "./WhyNotRecord";

/** How many recordings to come are shown at first: a program on every hour has a hundred. */
const COMING_FIRST = 5;

/** Live TV's recordings: under way, to come (conflicts said), series, and those done or failed. */
export function Recordings() {
  const { t } = useTranslation(["livetv", "common"]);
  const user = useAuth();
  const recordings = useRecordings();
  const rules = useRecordingRules();
  const summary = useLiveSummary().data;
  const canRecord = summary?.can_record ?? false;
  // The rows, a thousand at most, name their days by it: they are drawn again when it changes, not at every tick.
  const today = new Date(useNow(30_000) * 1000).setHours(0, 0, 0, 0) / 1000;
  const [allComing, setAllComing] = useState(false);
  // One asked for again that failed leaves what is shown.
  const failed = recordings.isLoadingError ? recordings : rules.isLoadingError ? rules : null;
  if (failed) {
    return (
      <EmptyState
        icon={<CircleDot />}
        title={t("recordings.didntLoad")}
        description={errorMessage(failed.error)}
        action={
          <Button icon={<RefreshCw className="size-4" />} onClick={() => void failed.refetch()}>
            {t("common:actions.tryAgain")}
          </Button>
        }
      />
    );
  }
  if (!recordings.data || !rules.data) return <Skeleton className="h-80 w-full rounded-lg" />;
  const list = recordings.data;
  const running = list.filter((r) => r.state === "recording");
  const coming = list.filter((r) => r.state === "scheduled");
  const done = list.filter((r) => r.state !== "recording" && r.state !== "scheduled");
  // For those whose recordings it stops; someone who only watches others' was never offered any.
  const stopped = summary && !canRecord && (user.is_admin || rules.data.length > 0 || list.some((r) => r.mine));
  const why = stopped ? <WhyNotRecord why={summary.why_not_record ?? "off"} className="text-sm text-muted" /> : null;
  if (!list.length && !rules.data.length) {
    return (
      <>
        {why}
        <EmptyState icon={<CircleDot />} title={t("recordings.emptyTitle")} description={canRecord ? t("recordings.emptyHint") : undefined} />
      </>
    );
  }
  return (
    <div className="space-y-8">
      {why}
      <Failing recordings={list} admin={user.is_admin} />
      {user.is_admin ? <Space /> : null}
      {running.length ? (
        <Section title={t("recordings.now")}>
          {running.map((r) => (
            <RecordingRow key={r.id} recording={r} today={today} canRecord={canRecord} />
          ))}
        </Section>
      ) : null}
      <Section
        title={t("recordings.coming")}
        empty={t("recordings.nothingComing")}
        more={
          coming.length > COMING_FIRST ? (
            <Button variant="ghost" size="sm" onClick={() => setAllComing((all) => !all)} className="mt-2">
              {allComing ? t("common:actions.showLess") : t("recordings.showAll", { n: coming.length })}
            </Button>
          ) : null
        }
      >
        {(allComing ? coming : coming.slice(0, COMING_FIRST)).map((r) => (
          <RecordingRow key={r.id} recording={r} today={today} canRecord={canRecord} />
        ))}
      </Section>
      {rules.data.length ? (
        <Section title={t("recordings.series")}>
          {rules.data.map((rule) => (
            <RuleRow key={rule.id} rule={rule} recordings={list} canRecord={canRecord} />
          ))}
        </Section>
      ) : null}
      {done.length >= TABLE_FROM ? (
        <section>
          <h2 className="mb-2 text-xs font-semibold uppercase tracking-wider text-subtle">{t("recordings.recorded")}</h2>
          <RecordedTable recordings={done} today={today} canRecord={canRecord} />
        </section>
      ) : done.length ? (
        <Section title={t("recordings.recorded")}>
          {done.map((r) => (
            <RecordingRow key={r.id} recording={r} today={today} canRecord={canRecord} />
          ))}
        </Section>
      ) : null}
    </div>
  );
}

/** For administrators: what recordings take, against the most they may, and the free space where they go. */
function Space() {
  const { t } = useTranslation("livetv");
  const space = useRecordingsSpace().data;
  if (!space || (!space.recordings && !space.folders.length)) return null;
  const known = space.folders.filter((f): f is typeof f & { free_bytes: number } => f.free_bytes != null);
  const least = known.length ? Math.min(...known.map((f) => f.free_bytes)) : null;
  // Within 10 GB of what a disk keeps free, recordings are about to stop.
  const low = known.some((f) => f.free_bytes < f.min_free_bytes + 10 * 2 ** 30);
  const full = space.max_bytes != null && space.used_bytes >= space.max_bytes * 0.9;
  return (
    <p className={cn("flex items-start gap-2 text-xs tabular-nums", low || full || space.folders.some((f) => !f.found) ? "text-warning" : "text-muted")}>
      <HardDrive className="mt-px size-3.5 shrink-0" />
      <span>
        {[
          space.max_bytes
            ? t("settings.options.usedOf", { used: formatBytes(space.used_bytes), most: formatBytes(space.max_bytes) })
            : t("settings.options.used", { used: formatBytes(space.used_bytes) }),
          space.folders.some((f) => !f.found)
            ? t("settings.options.folderAway")
            : space.folders.length
              ? least != null
                ? t("settings.options.freeOnly", { free: formatBytes(least) })
                : t("settings.options.freeUnknown")
              : null,
          space.keep_days ? t("recordings.keptDays", { count: space.keep_days }) : null,
        ]
          .filter(Boolean)
          .join(" · ")}
      </span>
    </p>
  );
}

/** The reasons new recordings keep failing for until someone changes something. */
const FAILING = ["disk_full", "over_limit", "no_folder"] as const;

/**
 * Says so when the last recording to end failed for want of room or of
 * its folder, or one couldn't be moved into it: administrators get to the
 * settings, others are told whom to ask.
 */
function Failing({ recordings, admin }: { recordings: Recording[]; admin: boolean }) {
  const { t } = useTranslation("livetv");
  // Administrators see the folders: one back since is no longer said to be away.
  const space = useRecordingsSpace(admin).data;
  const ended = recordings.filter((r) => r.state === "done" || r.state === "failed").sort((a, b) => b.stop - a.stop);
  const last = ended[0];
  const why = recordings.some((r) => r.state === "failed" && r.reason === "not_moved")
    ? "not_moved"
    : last?.state === "failed"
      ? FAILING.find((reason) => reason === last.reason)
      : undefined;
  if (!why || (why === "no_folder" && space && space.folders.every((f) => f.found))) return null;
  return (
    <div role="alert" className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border border-warning/40 bg-warning/10 px-4 py-3 text-sm">
      <TriangleAlert className="size-4 shrink-0 text-warning" />
      <span className="min-w-0 flex-1">{t(`recordings.banner.${why}`)}</span>
      {admin ? (
        <Link to="/settings/livetv?tab=recording" className={buttonClass("outline", "sm")}>
          {t("recordings.settingsLink")}
        </Link>
      ) : (
        <span className="text-muted">{t("recordings.ask")}</span>
      )}
    </div>
  );
}

/** Recordings, or series, one under the other. */
const LIST = "divide-y divide-border/60 overflow-hidden rounded-lg border border-border bg-surface/40";

/** `more` goes under the list. */
function Section({ title, empty, more, children }: { title: string; empty?: string; more?: React.ReactNode; children: React.ReactNode[] }) {
  return (
    <section>
      <h2 className="mb-2 text-xs font-semibold uppercase tracking-wider text-subtle">{title}</h2>
      {children.length ? (
        <ul className={LIST}>{children}</ul>
      ) : (
        <p className="rounded-lg border border-dashed border-border px-4 py-6 text-center text-sm text-subtle">{empty}</p>
      )}
      {more}
    </section>
  );
}

/** What a recording's episode is called: "S1 E2", or "E2". */
function useEpisode(r: Recording): string | null {
  const { t } = useTranslation("livetv");
  return r.season != null && r.episode != null
    ? t("program.episode", { season: r.season, episode: r.episode })
    : r.episode != null
      ? t("program.episodeOnly", { episode: r.episode })
      : null;
}

/** Who asked for a recording, for administrators. */
function ownersOf(r: Recording): string[] {
  return r.owners?.filter((o) => o.username).map((o) => o.username) ?? [];
}

/** Who else asked for it or keeps it, for administrators. */
function othersOf(r: Recording, userId: Id): string[] {
  return r.owners?.filter((o) => o.user_id !== userId && o.username).map((o) => o.username) ?? [];
}

/** Someone keeps it: the asker, or, for administrators, anyone. */
function keptBy(r: Recording): boolean {
  return r.keep || (r.owners?.some((o) => o.keep) ?? false);
}

/** Where a recording stands: under way, on hold, in conflict, failed, deleted, missing, kept, and from a series. */
function RecordingBadges({ recording: r, canRecord }: { recording: Recording; canRecord: boolean }) {
  const { t } = useTranslation("livetv");
  return (
    <>
      {r.state === "recording" && r.waiting ? (
        <Badge tone="warning">
          <TriangleAlert className="size-3" /> {t("recordings.waiting")}
        </Badge>
      ) : r.state === "recording" ? (
        <Badge tone="danger">
          <CircleDot className="size-3" /> {t("recordings.recordingNow")}
        </Badge>
      ) : null}
      {r.state === "scheduled" && !canRecord ? (
        <Badge>{t("recordings.onHold")}</Badge>
      ) : r.conflict && r.state === "scheduled" ? (
        <Badge tone="warning">
          <TriangleAlert className="size-3" /> {t("recordings.conflict")}
        </Badge>
      ) : null}
      {r.state === "failed" ? <Badge tone="danger">{t("recordings.failed")}</Badge> : null}
      {r.state === "deleted" ? <Badge>{t("recordings.deleted")}</Badge> : null}
      {r.state === "missing" ? <Badge tone="warning">{t("recordings.missing")}</Badge> : null}
      {keptBy(r) && r.state === "done" ? (
        <Badge tone="accent">
          <Pin className="size-3" /> {t("recordings.kept")}
        </Badge>
      ) : null}
      {r.watched && r.state === "done" ? (
        <Badge>
          <Check className="size-3" /> {t("recordings.watched")}
        </Badge>
      ) : null}
      {r.series ? (
        <Badge>
          <Repeat className="size-3" /> {t("recordings.seriesBadge")}
        </Badge>
      ) : null}
    </>
  );
}

/** Why it failed or was cut short, or where its file went. */
function RecordingNotes({ recording: r, canRecord }: { recording: Recording; canRecord: boolean }) {
  const { t } = useTranslation("livetv");
  return (
    <>
      {r.conflict && r.state === "scheduled" && canRecord ? <p className="mt-1 text-xs text-subtle">{t("recordings.conflictHint")}</p> : null}
      {r.state === "recording" && r.waiting ? <p className="mt-1 text-xs text-subtle">{t("recordings.waitingHint")}</p> : null}
      {r.reason ? <p className="mt-1 text-xs text-subtle">{t(`recordings.reasons.${r.reason}`)}</p> : null}
      {r.state === "missing" ? <p className="mt-1 text-xs text-subtle">{t("recordings.missingHint")}</p> : null}
    </>
  );
}

/** Where a recording done plays from: where this account stopped, unless it watched it to the end. */
function playFrom(r: Recording): number {
  return r.watched ? 0 : r.position_ms;
}

/** What letting go of a recording does, which its button says: by where it stands. */
type LettingGo = "stop" | "cancel" | "delete" | "remove";

function lettingGo(r: Recording): LettingGo {
  if (r.state === "recording") return "stop";
  if (r.state === "scheduled") return "cancel";
  // One recorded but not moved into its folder goes with its file, as one done does.
  return r.state === "done" || (r.state === "failed" && r.reason === "not_moved") ? "delete" : "remove";
}

/** An administrator who doesn't own a recording acts for everyone who does. */
const actsForEveryone = (r: Recording, admin: boolean) => admin && !r.mine;

const joinNames = (list: string[]) => new Intl.ListFormat(currentLocale(), { type: "conjunction" }).format(list);

/**
 * Play, Keep and Delete, with what they ask first. Whoever asked for a
 * recording, or keeps it, owns it: Delete lets go of it, and its file goes
 * once every owner has. Someone who may record and sees another's keeps
 * it to make it theirs too; an administrator who doesn't own it cancels,
 * stops or deletes it for everyone. In a table (`compact`), all but Play
 * are icons with their names for screen readers.
 */
function RecordingActions({ recording: r, canRecord, compact = false }: { recording: Recording; canRecord: boolean; compact?: boolean }) {
  const { t } = useTranslation("livetv");
  const user = useAuth();
  const toast = useToast();
  const qc = useQueryClient();
  const sayError = (err: unknown) => toast.error(recordingError(err));
  const remove = useDeleteRecording(sayError);
  const keep = useKeepRecording(sayError);
  const [asking, setAsking] = useState(false);
  const done = r.state === "done";
  const kept = keptBy(r);
  // Kept or let go by an owner; let go of for everyone by an administrator,
  // of what others keep; kept by someone who may record, to make it theirs.
  const keepTo = !done ? null : r.mine ? !r.keep : user.is_admin && kept ? false : canRecord ? true : null;
  // Nothing to do here for someone who sees another's recording and isn't an administrator.
  const removable = r.mine || user.is_admin;
  const does = lettingGo(r);
  const removeLabel = does === "remove" && r.mine ? t("recordings.removeFromList") : t(`recordings.${does}`);
  // What is asked first: whatever deletes a file, and whatever an
  // administrator does for everyone.
  const asks = does === "delete" || (actsForEveryone(r, user.is_admin) && ownersOf(r).length > 0);
  const letGo = () =>
    remove.mutate(
      // Stop and Cancel say which state they mean, so that neither deletes a recording that ended since.
      { id: r.id, state: r.state === "recording" || r.state === "scheduled" ? r.state : undefined },
      {
        onSuccess: () => {
          // Still listed, as someone else's: it would look as if nothing was done. Only administrators' lists say
          // beforehand who else has it, which the question then tells them.
          const listed = qc.getQueryData<Recording[]>(liveKeys.recordings)?.find((o) => o.id === r.id);
          if (r.mine && listed && !listed.mine && !(asks && othersOf(r, user.id).length)) toast.success(t("recordings.othersHaveIt", { title: r.title }));
        },
        onSettled: () => setAsking(false),
      },
    );
  const keepLabel = keepTo ? t("recordings.keep") : t("recordings.letGo");
  const keepHint = keepTo
    ? r.mine
      ? t("recordings.keepHint")
      : t("recordings.keepToOwnHint")
    : !r.mine
      ? t("recordings.letGoForEveryoneHint")
      : (r.owners?.some((o) => o.keep && o.user_id !== user.id) ?? false)
        ? undefined
        : t("recordings.letGoHint");
  const resume = playFrom(r) > 0;
  return (
    <div className={cn("flex items-center", compact ? "justify-end gap-1" : "flex-wrap gap-2 sm:shrink-0 sm:flex-nowrap")}>
      {done && r.item_id != null ? (
        <Link to={playUrl(r.item_id, { startMs: playFrom(r) })} className={buttonClass("primary", "sm")}>
          <Play className="size-4 fill-current" /> {resume ? t("recordings.resume") : t("recordings.play")}
        </Link>
      ) : null}
      {keepTo != null ? (
        <Button
          variant="ghost"
          size="sm"
          icon={keepTo ? <Pin className="size-4" /> : <PinOff className="size-4" />}
          loading={keep.isPending}
          onClick={() => keep.mutate({ id: r.id, keep: keepTo })}
          aria-label={compact ? keepLabel : undefined}
          title={compact ? [keepLabel, keepHint].filter(Boolean).join(": ") : keepHint}
        >
          {compact ? null : keepLabel}
        </Button>
      ) : null}
      {removable ? (
        <Button
          variant="ghost"
          size="sm"
          icon={does === "delete" ? <Trash2 className="size-4" /> : <X className="size-4" />}
          loading={remove.isPending && !asking}
          onClick={() => (asks ? setAsking(true) : letGo())}
          aria-label={compact ? removeLabel : undefined}
          title={compact ? removeLabel : undefined}
        >
          {compact ? null : removeLabel}
        </Button>
      ) : null}
      {asking ? <AskFirst recording={r} loading={remove.isPending} onClose={() => setAsking(false)} onConfirm={letGo} /> : null}
    </div>
  );
}

/** Asks before a recording is let go of: whether its file goes, and who else has it. */
function AskFirst({ recording: r, loading, onClose, onConfirm }: { recording: Recording; loading: boolean; onClose: () => void; onConfirm: () => void }) {
  const { t } = useTranslation("livetv");
  const user = useAuth();
  const does = lettingGo(r);
  const forEveryone = actsForEveryone(r, user.is_admin);
  const owners = ownersOf(r);
  const others = othersOf(r, user.id);
  const title =
    does === "stop"
      ? t("recordings.stopForEveryoneTitle")
      : does === "cancel"
        ? t("recordings.cancelForEveryoneTitle")
        : does === "remove"
          ? t("recordings.removeForEveryoneTitle")
          : forEveryone
            ? t("recordings.deleteForEveryoneTitle")
            : t("recordings.deleteTitle");
  const message =
    does !== "delete"
      ? t(does === "remove" ? "recordings.removeForEveryoneMessage" : "recordings.forEveryoneMessage", { title: r.title, names: joinNames(owners) })
      : forEveryone
        ? owners.length
          ? t("recordings.deleteForEveryoneMessage", { title: r.title, names: joinNames(owners) })
          : t("recordings.deleteNobodysMessage", { title: r.title })
        : others.length
          ? t("recordings.deleteSharedMessage", { title: r.title, names: joinNames(others) })
          : t("recordings.deleteMessage", { title: r.title });
  const confirmLabel = does === "stop" ? t("recordings.stopRecording") : does === "cancel" ? t("recordings.cancelRecording") : t(`recordings.${does}`);
  return <ConfirmModal open onClose={onClose} onConfirm={onConfirm} title={title} message={message} confirmLabel={confirmLabel} danger loading={loading} />;
}

interface RowProps {
  recording: Recording;
  /** When today started, to name its day. */
  today: number;
  canRecord: boolean;
}

const RecordingRow = memo(function RecordingRow({ recording: r, today, canRecord }: RowProps) {
  const { t } = useTranslation("livetv");
  const user = useAuth();
  const about = [useEpisode(r), r.subtitle].filter(Boolean).join(" · ");
  const owners = ownersOf(r);
  return (
    <li className="flex flex-col gap-3 px-4 py-3 sm:flex-row sm:items-center">
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <RecordingBadges recording={r} canRecord={canRecord} />
          <span className={cn("truncate font-medium", r.state === "scheduled" && !canRecord && "text-muted")}>{r.title}</span>
        </div>
        {/* When and where have a line of their own, which wraps, but on wide screens: the channel is last. */}
        <div className="mt-0.5 text-sm text-muted xl:truncate">
          {about ? (
            <>
              <span className="block truncate xl:inline">{about}</span>
              <span className="hidden xl:inline"> · </span>
            </>
          ) : null}
          <span className="block xl:inline">
            <span className="tabular-nums">
              {formatGuideDay(r.start, today)} · {formatSpan(r)}
            </span>
            {" · "}
            {r.channel_name}
          </span>
        </div>
        <RecordingNotes recording={r} canRecord={canRecord} />
        {r.state === "done" && (r.bytes || r.expires_at) ? (
          <p className="mt-1 text-xs tabular-nums text-subtle">
            {[r.bytes ? formatBytes(r.bytes) : null, r.expires_at ? t("recordings.expires", { date: formatDay(r.expires_at) }) : null]
              .filter(Boolean)
              .join(" · ")}
          </p>
        ) : null}
        {owners.length && user.is_admin ? <p className="mt-1 text-xs text-subtle">{t("recordings.askedBy", { names: joinNames(owners) })}</p> : null}
      </div>
      <RecordingActions recording={r} canRecord={canRecord} />
    </li>
  );
});

/** From this many recordings done, they can be searched, and are a table that sorts them where it has room. */
const TABLE_FROM = 9;

/** Less wide than this, a table would leave its titles too little room, or its buttons off its edge. */
const TABLE_WIDTH = 960;

type SortKey = "title" | "channel" | "aired" | "size";

/**
 * Letters to find a recording by: lowercase without accents, ß as ss, and Turkish's four i's (I, ı, İ, i) alike, so
 * that a title is found whatever its language and the one shown. (Lowercase as Turkish has it would tell them apart.)
 */
function foldText(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replaceAll("ı", "i").replaceAll("ß", "ss");
}

/** An episode as people type it: "s2 e3", "s2e3" or "s02e03". */
function episodeWords(r: Recording): string {
  const of = (digits: number) => [r.season != null ? `s${String(r.season).padStart(digits, "0")}` : "", r.episode != null ? `e${String(r.episode).padStart(digits, "0")}` : ""];
  return [of(1).join(" "), of(1).join(""), of(2).join("")].join(" ");
}

/**
 * Recordings done, failed or deleted, searched by title, episode, channel or who asked: a table sorted by a column,
 * or rows as elsewhere on a phone or small tablet.
 */
function RecordedTable({ recordings, today, canRecord }: { recordings: Recording[]; today: number; canRecord: boolean }) {
  const { t } = useTranslation(["livetv", "common"]);
  const [box, width] = useElementWidth<HTMLDivElement>();
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<{ key: SortKey; down: boolean }>({ key: "aired", down: true });
  const words = foldText(search.trim()).split(/\s+/).filter(Boolean);
  const collator = new Intl.Collator(currentLocale(), { numeric: true, sensitivity: "base" });
  const shown = recordings
    .filter((r) => {
      if (!words.length) return true;
      const text = foldText([r.title, r.subtitle, r.channel_name, ...ownersOf(r), episodeWords(r)].filter(Boolean).join(" "));
      return words.every((w) => text.includes(w));
    })
    .sort((a, b) => {
      const by =
        sort.key === "title"
          ? collator.compare(a.title, b.title) || (a.season ?? 0) - (b.season ?? 0) || (a.episode ?? 0) - (b.episode ?? 0)
          : sort.key === "channel"
            ? collator.compare(a.channel_name, b.channel_name)
            : sort.key === "size"
              ? a.bytes - b.bytes
              : a.start - b.start;
      return (sort.down ? -by : by) || b.start - a.start;
    });
  const header = (key: SortKey, label: string, className?: string) => (
    <th scope="col" aria-sort={sort.key === key ? (sort.down ? "descending" : "ascending") : "none"} className={cn("px-3 py-2 font-semibold", className)}>
      <button
        type="button"
        onClick={() => setSort((s) => (s.key === key ? { key, down: !s.down } : { key, down: key === "aired" || key === "size" }))}
        className={cn("inline-flex items-center gap-1 hover:text-fg", sort.key === key && "text-fg")}
      >
        {label}
        {sort.key === key ? sort.down ? <ChevronDown className="size-3.5" /> : <ChevronUp className="size-3.5" /> : null}
      </button>
    </th>
  );
  return (
    <div ref={box} className="space-y-3">
      <div className="relative sm:max-w-sm">
        <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-subtle" />
        <input
          type="search"
          value={search}
          maxLength={200}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") setSearch("");
          }}
          placeholder={t("recordings.table.search")}
          aria-label={t("recordings.table.searchLabel")}
          className="h-9 w-full rounded-full border border-border bg-surface-2 pl-9 pr-8 text-sm text-fg placeholder:text-subtle transition-colors focus:border-accent/70 focus:bg-surface-3 focus:outline-none [&::-webkit-search-cancel-button]:hidden"
        />
        {search ? (
          <button
            type="button"
            aria-label={t("common:actions.clear")}
            onClick={() => setSearch("")}
            className="absolute right-2.5 top-1/2 -translate-y-1/2 rounded-full p-1 text-subtle hover:text-fg"
          >
            <X className="size-3.5" />
          </button>
        ) : null}
      </div>
      {shown.length && width > 0 && width < TABLE_WIDTH ? (
        <ul className={LIST}>
          {shown.map((r) => (
            <RecordingRow key={r.id} recording={r} today={today} canRecord={canRecord} />
          ))}
        </ul>
      ) : shown.length ? (
        // `relative`: its words for screen readers are placed in it, not on the page, which they would widen.
        <div className="relative overflow-x-auto rounded-lg border border-border">
          <table className="w-full text-left text-sm">
            <caption className="sr-only">{t("recordings.recorded")}</caption>
            <thead className="bg-surface-2 text-xs text-subtle">
              <tr>
                {header("title", t("recordings.table.title"))}
                {header("channel", t("recordings.table.channel"))}
                {header("aired", t("recordings.table.aired"))}
                {header("size", t("recordings.table.size"), "text-right")}
                <th scope="col" className="px-3 py-2 font-semibold">
                  {t("recordings.table.deletedOn")}
                </th>
                <th scope="col" className="px-3 py-2">
                  <span className="sr-only">{t("recordings.table.actions")}</span>
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border/60 bg-surface/40">
              {shown.map((r) => (
                <RecordedTableRow key={r.id} recording={r} today={today} canRecord={canRecord} />
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="rounded-lg border border-dashed border-border px-4 py-6 text-center text-sm text-subtle">{t("recordings.table.noMatch", { search: search.trim() })}</p>
      )}
      <p className="text-xs tabular-nums text-subtle">{t("recordings.table.shown", { count: recordings.length, shown: shown.length })}</p>
    </div>
  );
}

const RecordedTableRow = memo(function RecordedTableRow({ recording: r, today, canRecord }: RowProps) {
  const { t } = useTranslation("livetv");
  const admin = useAuth().is_admin;
  const episode = useEpisode(r);
  const owners = ownersOf(r);
  return (
    <tr className="align-top">
      {/* Takes what the others leave, and cuts a long title off to it, so that the buttons stay in sight. */}
      <td className="w-full max-w-0 px-3 py-2.5">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <RecordingBadges recording={r} canRecord={canRecord} />
          <span className="truncate font-medium" title={r.title}>
            {r.title}
          </span>
        </div>
        {episode || r.subtitle ? <div className="mt-0.5 truncate text-xs text-muted">{[episode, r.subtitle].filter(Boolean).join(" · ")}</div> : null}
        <RecordingNotes recording={r} canRecord={canRecord} />
        {owners.length && admin ? <p className="mt-1 text-xs text-subtle">{t("recordings.askedBy", { names: joinNames(owners) })}</p> : null}
      </td>
      <td className="whitespace-nowrap px-3 py-2.5 text-muted">{r.channel_name}</td>
      <td className="whitespace-nowrap px-3 py-2.5 tabular-nums text-muted">
        {formatGuideDay(r.start, today)}
        <div className="text-xs text-subtle">{formatSpan(r)}</div>
      </td>
      <td className="whitespace-nowrap px-3 py-2.5 text-right tabular-nums text-muted">{r.state === "done" && r.bytes ? formatBytes(r.bytes) : "—"}</td>
      <td className="whitespace-nowrap px-3 py-2.5 tabular-nums text-muted">{r.state === "done" && r.expires_at ? formatDay(r.expires_at) : "—"}</td>
      <td className="px-3 py-2">
        <RecordingActions recording={r} canRecord={canRecord} compact />
      </td>
    </tr>
  );
});

/** How many of a series' latest recordings it keeps: 0 for all of them. */
const KEEP_LATEST = [0, 1, 2, 3, 5, 10, 20] as const;

/** Minutes a series records before and after each program. */
const PADDING_MINUTES = [0, 1, 2, 5, 10, 15, 30] as const;

/** A series, with its options, which wait while it can't record. Keeping fewer of its latest asks first when that deletes some at once. */
function RuleRow({ rule, recordings, canRecord }: { rule: RecordingRule; recordings: Recording[]; canRecord: boolean }) {
  const { t } = useTranslation(["livetv", "common"]);
  const toast = useToast();
  const sayError = (err: unknown) => toast.error(recordingError(err));
  const update = useUpdateRule(sayError);
  const [open, setOpen] = useState(false);
  const [asking, setAsking] = useState<{ latest: number; count: number; bytes: number } | null>(null);
  const keepLatest = (latest: number) => update.mutate({ id: rule.id, keep_latest: latest }, { onSettled: () => setAsking(null) });
  // A padding the menu doesn't offer, set before, stays offered.
  const minutes = (seconds: number) => [...new Set([...PADDING_MINUTES, Math.round(seconds / 60)])].sort((a, b) => a - b);
  const keeps = [...new Set([...KEEP_LATEST, rule.keep_latest])].sort((a, b) => a - b);
  const id = `rule-${rule.id}`;
  return (
    <li className="px-4 py-3">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center">
        <div className="flex min-w-0 flex-1 items-center gap-3">
          <span className="flex size-9 shrink-0 items-center justify-center rounded-md bg-surface-2 text-accent">
            {rule.channel_id == null ? <ListVideo className="size-4" /> : <Clapperboard className="size-4" />}
          </span>
          <div className="min-w-0">
            <div className="truncate font-medium">{rule.title}</div>
            <div className="truncate text-sm text-muted">
              {[
                rule.channel_name ?? t("recordings.anyChannel"),
                t("recordings.toCome", { count: rule.scheduled }),
                rule.keep_latest ? t("recordings.keepsLatest", { count: rule.keep_latest }) : null,
              ]
                .filter(Boolean)
                .join(" · ")}
            </div>
            {canRecord && rule.new_only && rule.scheduled === 0 ? <p className="mt-0.5 text-xs text-subtle">{t("recordings.nothingNew", { option: t("recordings.newOnly") })}</p> : null}
          </div>
        </div>
        {/* On a phone the switch has a line of its own. */}
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2 sm:shrink-0 sm:flex-nowrap">
          <label className="flex w-full items-center gap-2 text-sm text-muted sm:w-auto">
            <Toggle checked={rule.new_only} disabled={!canRecord} onChange={(v) => update.mutate({ id: rule.id, new_only: v })} label={t("recordings.newOnly")} />
            <span aria-hidden>{t("recordings.newOnly")}</span>
          </label>
          <Button
            variant="ghost"
            size="sm"
            icon={<SlidersHorizontal className="size-4" />}
            onClick={() => setOpen((o) => !o)}
            aria-expanded={open}
            aria-controls={`${id}-options`}
          >
            {t("recordings.seriesOptions")}
          </Button>
          <StopSeries rule={rule} variant="ghost" icon={<X className="size-4" />} />
        </div>
      </div>
      {open ? (
        <div id={`${id}-options`} className="mt-3 grid gap-3 rounded-md bg-surface-2/60 p-3 text-sm sm:grid-cols-3">
          <label className="space-y-1">
            <span className="block text-xs text-subtle">{t("recordings.keepLatest")}</span>
            <Select
              value={asking?.latest ?? rule.keep_latest}
              disabled={!canRecord}
              onChange={(e) => {
                const latest = Number(e.target.value);
                const gone = pastLatest(recordings, rule, latest);
                if (gone.length) setAsking({ latest, count: gone.length, bytes: gone.reduce((n, r) => n + r.bytes, 0) });
                else keepLatest(latest);
              }}
              className="w-full"
            >
              {keeps.map((n) => (
                <option key={n} value={n}>
                  {n ? t("recordings.latest", { count: n }) : t("recordings.keepAll")}
                </option>
              ))}
            </Select>
          </label>
          <label className="space-y-1">
            <span className="block text-xs text-subtle">{t("recordings.startEarly")}</span>
            <Select
              value={Math.round(rule.padding_before / 60)}
              disabled={!canRecord}
              onChange={(e) => update.mutate({ id: rule.id, padding_before: Number(e.target.value) * 60 })}
              className="w-full"
            >
              {minutes(rule.padding_before).map((m) => (
                <option key={m} value={m}>
                  {m ? t("recordings.minutes", { count: m }) : t("recordings.onTime")}
                </option>
              ))}
            </Select>
          </label>
          <label className="space-y-1">
            <span className="block text-xs text-subtle">{t("recordings.endLate")}</span>
            <Select
              value={Math.round(rule.padding_after / 60)}
              disabled={!canRecord}
              onChange={(e) => update.mutate({ id: rule.id, padding_after: Number(e.target.value) * 60 })}
              className="w-full"
            >
              {minutes(rule.padding_after).map((m) => (
                <option key={m} value={m}>
                  {m ? t("recordings.minutes", { count: m }) : t("recordings.onTime")}
                </option>
              ))}
            </Select>
          </label>
          <p className="text-xs text-subtle sm:col-span-3">{t("recordings.keepLatestHint")}</p>
        </div>
      ) : null}
      {asking ? (
        <ConfirmModal
          open
          onClose={() => setAsking(null)}
          onConfirm={() => keepLatest(asking.latest)}
          title={t("settings.options.expireTitle")}
          message={t("recordings.fewerMessage", { count: asking.count, title: rule.title, size: formatBytes(asking.bytes) })}
          confirmLabel={t("recordings.delete")}
          danger
          loading={update.isPending}
        />
      ) : null}
    </li>
  );
}
