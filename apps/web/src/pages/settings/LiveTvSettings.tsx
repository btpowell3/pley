import { useEffect, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router";
import { CircleCheck, CircleDot, FolderOpen, FolderTree, HardDriveDownload, ListVideo, Save, SlidersHorizontal, Tv2, Waypoints } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { errorMessage, isApiError } from "@/api/client";
import { useUsers } from "@/api/hooks";
import {
  recordingError,
  useCheckRecordingsFolder,
  useLiveSettings,
  useLiveSources,
  useRecordings,
  useRecordingsSpace,
  useSaveLiveSettings,
  type FolderCheck,
  type LiveSettings,
  type Recording,
  type RecordingsSpace,
} from "@/api/livetv";
import { FolderPicker } from "@/components/FolderPicker";
import { ConfirmModal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Badge, Button, buttonClass, EmptyState, PageSpinner, Select, TextInput, Toggle } from "@/components/ui";
import { formatBytes } from "@/lib/format";
import { cn } from "@/lib/cn";
import { useDocumentTitle, useLocalStorage } from "@/lib/hooks";
import { Groups } from "./livetv/Groups";
import { Lineup } from "./livetv/Lineup";
import { Sources } from "./livetv/Sources";
import { Group, Note, Row } from "./SettingsForm";

type Tab = "sources" | "groups" | "channels" | "options" | "recording";

const TABS: { key: Tab; icon: typeof Tv2 }[] = [
  { key: "sources", icon: Waypoints },
  { key: "groups", icon: FolderTree },
  { key: "channels", icon: ListVideo },
  { key: "options", icon: SlidersHorizontal },
  { key: "recording", icon: CircleDot },
];

/** The tabs open before there's a source: the settings themselves. */
const WITHOUT_SOURCES: Tab[] = ["sources", "options", "recording"];

/** Settings → Live TV: where channels come from, which show, and how they play. */
export function LiveTvSettings() {
  const { t } = useTranslation("livetv");
  useDocumentTitle(t("settingsTitle"));
  const [tab, setTab] = useLocalStorage<Tab>("pley.settings.live.tab", "sources");
  // A link may open a tab: `?tab=recording`.
  const [params, setParams] = useSearchParams();
  const asked = params.get("tab");
  useEffect(() => {
    if (!asked) return;
    const known = TABS.find((x) => x.key === asked);
    if (known) setTab(known.key);
    setParams({}, { replace: true });
  }, [asked, setTab, setParams]);
  const sources = useLiveSources();
  const hasSources = (sources.data?.length ?? 0) > 0;
  const shownTab = useRef<HTMLButtonElement>(null);
  // On a narrow screen the tabs scroll: the one shown, opened by a link too, is in view.
  // (In braces: a browser whose `scrollIntoView` answers a promise would have React call it as the effect's cleanup.)
  useEffect(() => {
    shownTab.current?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [tab]);
  return (
    <div className="space-y-5 pb-20">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold">{t("liveTv")}</h2>
          <p className="text-sm text-muted">{t("settings.intro")}</p>
        </div>
        {hasSources ? (
          <Link to="/live" className={buttonClass("outline", "sm")}>
            <Tv2 className="size-4" /> {t("settings.openLiveTv")}
          </Link>
        ) : null}
      </div>
      <div role="tablist" aria-label={t("settingsTitle")} className="scrollbar-none flex gap-1 overflow-x-auto border-b border-border">
        {TABS.map(({ key, icon: Icon }) => (
          <button
            key={key}
            role="tab"
            ref={tab === key ? shownTab : undefined}
            aria-selected={tab === key}
            onClick={() => setTab(key)}
            disabled={!WITHOUT_SOURCES.includes(key) && !hasSources}
            className={cn(
              "-mb-px flex h-10 shrink-0 items-center gap-2 whitespace-nowrap border-b-2 px-3 text-sm font-medium transition-colors disabled:opacity-40",
              tab === key ? "border-accent text-fg" : "border-transparent text-muted hover:text-fg",
            )}
          >
            <Icon className={cn("size-4", tab === key ? "text-accent" : "text-subtle")} />
            {t(`settings.tabs.${key}`)}
            {key === "recording" ? <Badge tone="info">{t("settings.options.beta")}</Badge> : null}
          </button>
        ))}
      </div>
      <div role="tabpanel">
        {tab === "sources" || (!WITHOUT_SOURCES.includes(tab) && !hasSources) ? (
          <Sources />
        ) : tab === "groups" ? (
          <Groups />
        ) : tab === "channels" ? (
          <Lineup />
        ) : (
          <Options part={tab === "recording" ? "recording" : "options"} />
        )}
      </div>
    </div>
  );
}

/** The most lines a transcoded channel has; null: as many as it's sent with. */
const HEIGHTS: (number | null)[] = [null, 1080, 720, 480];

/** The Options and Recording tabs: two parts of one form, saved alike. */
function Options({ part }: { part: "options" | "recording" }) {
  const { t } = useTranslation(["livetv", "common"]);
  const settings = useLiveSettings();
  if (settings.isPending) return <PageSpinner />;
  if (settings.isError) {
    return (
      <EmptyState
        title={t("settings.options.couldntLoad")}
        description={errorMessage(settings.error)}
        action={<Button onClick={() => void settings.refetch()}>{t("common:actions.retry")}</Button>}
      />
    );
  }
  return <OptionsForm key={`${part}:${JSON.stringify(settings.data)}`} part={part} saved={settings.data} />;
}

function OptionsForm({ part, saved }: { part: "options" | "recording"; saved: LiveSettings }) {
  const { t } = useTranslation(["livetv", "common"]);
  const save = useSaveLiveSettings();
  const toast = useToast();
  const [form, setForm] = useState(saved);
  const set = <K extends keyof LiveSettings>(key: K, value: LiveSettings[K]) => setForm((f) => ({ ...f, [key]: value }));
  const dirty = JSON.stringify(form) !== JSON.stringify(saved);
  // Asks the folder check to run again: where recordings would go changed, or saving found it can't be written.
  const [recheck, setRecheck] = useState(0);
  const [asking, setAsking] = useState<"expire" | "room" | null>(null);
  const recording = part === "recording";
  // Asked for even while recording is off: turning it on with "Delete after" deletes them too.
  const recordings = useRecordings(recording).data;
  const space = useRecordingsSpace(recording).data;
  const expiring = recording ? expiringNow(form, saved, recordings) : null;
  // Making room deletes as a recording is written: at once while one is. Which go isn't known here (those everyone who
  // asked for them has watched go first), only how much they must free.
  const underWay = recordings?.some((r) => r.state === "recording" && !r.waiting) ?? false;
  const overNow =
    recording &&
    form.recordings_make_room &&
    form.recordings_max_gb > 0 &&
    (!saved.recordings_make_room || form.recordings_max_gb !== saved.recordings_max_gb) &&
    space != null &&
    space.used_bytes > form.recordings_max_gb * GB;
  const store = () => {
    setAsking(null);
    save.mutate(form, {
      onSuccess: () => toast.success(t("settings.options.saved")),
      onError: (err) => {
        // With another folder, any refusal has it checked, to say what is wrong with it under its field. A path that
        // isn't a full one is refused as a bad request, in the server's own words.
        const folder = form.recordings_folder !== saved.recordings_folder;
        toast.error(folder && isApiError(err, 400) ? t("recordings.errors.recordings_folder") : recordingError(err));
        if (folder || (isApiError(err) && err.code === "recordings_folder")) setRecheck((n) => n + 1);
      },
    });
  };
  const fromExpire = () => (overNow ? setAsking("room") : store());
  return (
    <form
      className="space-y-5"
      onSubmit={(e) => {
        e.preventDefault();
        if (expiring) setAsking("expire");
        else fromExpire();
      }}
    >
      {recording ? <RecordingOptions form={form} saved={saved} set={set} recheck={recheck} /> : null}
      <ConfirmModal
        open={asking === "expire"}
        onClose={() => setAsking(null)}
        onConfirm={fromExpire}
        title={t("settings.options.expireTitle")}
        message={expiring ? t("settings.options.expireMessage", { count: expiring.count, size: formatBytes(expiring.bytes) }) : ""}
        confirmLabel={t("settings.options.expireConfirm")}
        danger
      />
      <ConfirmModal
        open={asking === "room"}
        onClose={() => setAsking(null)}
        onConfirm={store}
        title={underWay ? t("settings.options.expireTitle") : t("settings.options.roomTitle")}
        message={
          underWay && space
            ? t("settings.options.roomNowMessage", { size: formatBytes(space.used_bytes - form.recordings_max_gb * GB) })
            : t("settings.options.roomMessage")
        }
        confirmLabel={underWay ? t("settings.options.expireConfirm") : t("common:actions.save")}
        danger
      />

      {part === "options" ? (
        <>
          <Group title={t("settings.options.whoWatches")} description={t("settings.options.whoWatchesHint")}>
            <Row label={t("settings.options.openTo")} htmlFor="live-access">
              <Select id="live-access" value={form.access} onChange={(e) => set("access", e.target.value as LiveSettings["access"])} className="w-full">
                <option value="everyone">{t("settings.options.everyone")}</option>
                <option value="home">{t("settings.options.homeUsers")}</option>
                <option value="admins">{t("settings.options.adminsOnly")}</option>
              </Select>
              {form.access === "home" ? <Note>{t("settings.options.homeNote")}</Note> : null}
            </Row>
            <Row label={t("settings.options.ageLimited")} hint={t("settings.options.ageLimitedHint")}>
              <Toggle
                checked={form.age_limited}
                onChange={(v) => set("age_limited", v)}
                label={t("settings.options.ageLimitedToggle")}
                disabled={form.access === "admins"}
              />
            </Row>
            <People form={form} set={set} />
          </Group>

          <Group title={t("settings.options.playing")} description={t("settings.options.playingHint")}>
            <Row label={t("settings.options.deinterlace")} hint={t("settings.options.deinterlaceHint")}>
              <Toggle checked={form.deinterlace} onChange={(v) => set("deinterlace", v)} label={t("settings.options.deinterlaceToggle")} />
            </Row>
            <Row label={t("settings.options.transcoded")} hint={t("settings.options.transcodedHint")} htmlFor="live-height">
              <Select
                id="live-height"
                value={String(form.max_height ?? "")}
                onChange={(e) => set("max_height", e.target.value ? Number(e.target.value) : null)}
                className="w-full"
              >
                {HEIGHTS.map((h) => (
                  <option key={h ?? "source"} value={h ?? ""}>
                    {h ? `${h}p` : t("settings.options.asSent")}
                  </option>
                ))}
              </Select>
              <Note>{t("settings.options.h264Note")}</Note>
            </Row>
          </Group>

          <Group title={t("settings.options.channelsAndGuide")}>
            <Row label={t("settings.options.readEvery")} htmlFor="live-refresh">
              <Select id="live-refresh" value={form.refresh_hours} onChange={(e) => set("refresh_hours", Number(e.target.value))} className="w-full">
                {[3, 6, 12, 24, 48, 168].map((h) => (
                  <option key={h} value={h}>
                    {h === 168
                      ? t("settings.options.everyWeek")
                      : h === 24
                        ? t("settings.options.everyDay")
                        : h === 48
                          ? t("settings.options.everyTwoDays")
                          : t("settings.options.everyHours", { count: h })}
                  </option>
                ))}
              </Select>
            </Row>
            <Row label={t("settings.options.hideOffline")} hint={t("settings.options.hideOfflineHint")}>
              <Toggle checked={form.hide_offline} onChange={(v) => set("hide_offline", v)} label={t("settings.options.hideOffline")} />
            </Row>
            <Row label={t("settings.options.guideDays")} htmlFor="live-days">
              <Select id="live-days" value={form.guide_days} onChange={(e) => set("guide_days", Number(e.target.value))} className="w-full">
                {[1, 2, 3, 5, 7, 10, 14].map((d) => (
                  <option key={d} value={d}>
                    {t("settings.options.days", { count: d })}
                  </option>
                ))}
              </Select>
            </Row>
          </Group>
        </>
      ) : null}

      <div className={cn("flex justify-end", (dirty || save.isPending) && "sticky bottom-4 z-10")}>
        <div className="flex items-center gap-3 rounded-lg border border-border bg-surface-2/95 px-3 py-2 shadow-xl backdrop-blur">
          {dirty ? <span className="text-xs text-muted">{t("settings.options.unsaved")}</span> : null}
          <Button variant="ghost" size="sm" disabled={!dirty || save.isPending} onClick={() => setForm(saved)}>
            {t("common:actions.reset")}
          </Button>
          <Button type="submit" variant="primary" size="sm" icon={<Save className="size-4" />} loading={save.isPending} disabled={!dirty}>
            {t("common:actions.save")}
          </Button>
        </div>
      </div>
    </form>
  );
}

/** Each person's own access, whatever "Open to" says: as the rule says, always, or never. */
function People({
  form,
  set,
}: {
  form: LiveSettings;
  set: <K extends keyof LiveSettings>(key: K, value: LiveSettings[K]) => void;
}) {
  const { t } = useTranslation("livetv");
  const users = useUsers();
  const people = (users.data ?? []).filter((u) => !u.is_admin);
  if (!people.length) return null;
  const choice = (id: number) => (form.allowed_users.includes(id) ? "always" : form.denied_users.includes(id) ? "never" : "rule");
  const choose = (id: number, value: string) => {
    set("allowed_users", value === "always" ? [...form.allowed_users.filter((x) => x !== id), id] : form.allowed_users.filter((x) => x !== id));
    set("denied_users", value === "never" ? [...form.denied_users.filter((x) => x !== id), id] : form.denied_users.filter((x) => x !== id));
  };
  return (
    <Row label={t("settings.options.people")} hint={t("settings.options.peopleHint")}>
      <ul className="divide-y divide-border/60 rounded-lg border border-border">
        {people.map((u) => (
          <li key={u.id} className="flex items-center gap-3 px-3 py-2">
            <span className="min-w-0 flex-1 truncate text-sm">
              {u.name}
              {!u.home ? <span className="ml-2 text-xs text-subtle">{t("settings.options.notInHome")}</span> : null}
            </span>
            <Select value={choice(u.id)} onChange={(e) => choose(u.id, e.target.value)} aria-label={t("settings.options.personAccess", { name: u.name })} className="h-8 w-36 text-sm">
              <option value="rule">{t("settings.options.asOpenTo")}</option>
              <option value="always">{t("settings.options.always")}</option>
              <option value="never">{t("settings.options.never")}</option>
            </Select>
          </li>
        ))}
      </ul>
    </Row>
  );
}

/** Free space kept on a recording's disk, in GB. */
const FREE_GB = [0, 5, 10, 20, 50, 100, 200, 500];
/** GB as the server counts them, 1,024³ bytes. */
const GB = 2 ** 30;

/** What Automatic keeps free on a disk this size, as the server works it out. */
function autoFree(total: number | null): number {
  return total == null ? 10 * GB : Math.min(100 * GB, Math.max(10 * GB, Math.floor(total / 20)));
}

/**
 * The recordings a shorter "Delete after" deletes as soon as it's saved:
 * done, kept by nobody, and ended before then. Null when there are none.
 */
function expiringNow(form: LiveSettings, saved: LiveSettings, recordings: Recording[] | undefined) {
  const days = form.recordings_keep_days;
  if (!form.recording_enabled || !days || !recordings) return null;
  if (saved.recording_enabled && saved.recordings_keep_days && saved.recordings_keep_days <= days) return null;
  const before = Date.now() / 1000 - days * 86_400;
  const gone = recordings.filter((r) => {
    if (r.state !== "done" || r.keep || r.owners?.some((o) => o.keep)) return false;
    // When it ended: what its expiry says, under the days saved, or its stop.
    const ended = r.expires_at != null && saved.recordings_keep_days ? r.expires_at - saved.recordings_keep_days * 86_400 : r.stop + r.padding_after;
    return ended < before;
  });
  return gone.length ? { count: gone.length, bytes: gone.reduce((n, r) => n + r.bytes, 0) } : null;
}
/** The most recordings take, in GB; 0: no limit. */
const MAX_GB = [0, 50, 100, 250, 500, 1000, 2000, 4000];
/** Days recordings are kept; 0: always. */
const KEEP_DAYS = [0, 7, 14, 30, 60, 90, 180, 365];

/** Minutes recorded before and after a program, unless whoever records it says otherwise. */
const PADDING_MINUTES = [0, 1, 2, 5, 10, 15, 30, 60];

/** About what an hour of broadcast HD takes, to say a folder's free space in hours. */
const HOUR_BYTES = 8 * GB;

/** `list`, with `value` among it when it isn't. */
const withValue = (list: number[], value: number) => (list.includes(value) ? list : [...list, value].sort((a, b) => a - b));

/** Recording on or off, who records, where recordings go, and the space and days they're given. */
function RecordingOptions({
  form,
  saved,
  set,
  recheck,
}: {
  form: LiveSettings;
  saved: LiveSettings;
  set: <K extends keyof LiveSettings>(key: K, value: LiveSettings[K]) => void;
  recheck: number;
}) {
  const { t } = useTranslation("livetv");
  const space = useRecordingsSpace().data;
  const on = form.recording_enabled;
  return (
    <Group title={t("settings.options.recording")} description={t("settings.options.recordingHint")}>
      <Row
        label={t("settings.options.recordLiveTv")}
        hint={t("settings.options.recordLiveTvHint")}
        htmlFor="live-recording-on"
      >
        <Toggle id="live-recording-on" checked={on} onChange={(v) => set("recording_enabled", v)} label={t("settings.options.recordLiveTv")} />
        {!on && saved.recording_enabled ? <Note>{t("settings.options.recordingOffNote")}</Note> : null}
      </Row>
      <Row label={t("settings.options.whoRecords")} htmlFor="live-recording">
        <Select
          id="live-recording"
          value={form.recording}
          onChange={(e) => set("recording", e.target.value as LiveSettings["recording"])}
          className="w-full"
          disabled={!on || (form.access === "admins" && form.allowed_users.length === 0)}
        >
          <option value="everyone">{t("settings.options.everyoneWhoWatches")}</option>
          <option value="home">{t("settings.options.homeUsers")}</option>
          <option value="admins">{t("settings.options.adminsOnly")}</option>
        </Select>
        {on && form.access === "admins" && form.allowed_users.length > 0 ? <Note>{t("settings.options.whoRecordsAllowedNote")}</Note> : null}
      </Row>
      <Row label={t("settings.options.seenBy")} hint={t("settings.options.seenByHint")} htmlFor="live-seen-by">
        <Select
          id="live-seen-by"
          value={form.recordings_seen_by}
          onChange={(e) => set("recordings_seen_by", e.target.value as LiveSettings["recordings_seen_by"])}
          className="w-full"
        >
          <option value="owners">{t("settings.options.seenByOwners")}</option>
          <option value="home">{t("settings.options.seenByHome")}</option>
          <option value="everyone">{t("settings.options.seenByEveryone")}</option>
        </Select>
        <Note>{t("settings.options.seenByNote")}</Note>
      </Row>
      <Row label={t("settings.options.padding")} hint={t("settings.options.paddingHint")} htmlFor="live-padding-before">
        <div className="grid grid-cols-2 gap-2">
          <label className="space-y-1">
            <span className="block text-xs text-subtle">{t("recordings.startEarly")}</span>
            <Select
              id="live-padding-before"
              value={Math.round(form.recordings_padding_before / 60)}
              onChange={(e) => set("recordings_padding_before", Number(e.target.value) * 60)}
              className="w-full"
            >
              {withValue(PADDING_MINUTES, Math.round(form.recordings_padding_before / 60)).map((m) => (
                <option key={m} value={m}>
                  {m ? t("recordings.minutes", { count: m }) : t("recordings.onTime")}
                </option>
              ))}
            </Select>
          </label>
          <label className="space-y-1">
            <span className="block text-xs text-subtle">{t("recordings.endLate")}</span>
            <Select
              value={Math.round(form.recordings_padding_after / 60)}
              onChange={(e) => set("recordings_padding_after", Number(e.target.value) * 60)}
              className="w-full"
            >
              {withValue(PADDING_MINUTES, Math.round(form.recordings_padding_after / 60)).map((m) => (
                <option key={m} value={m}>
                  {m ? t("recordings.minutes", { count: m }) : t("recordings.onTime")}
                </option>
              ))}
            </Select>
          </label>
        </div>
      </Row>
      <RecordingsFolder form={form} saved={saved} set={set} recheck={recheck} />
      <Row label={t("settings.options.keepFree")} hint={t("settings.options.keepFreeHint")} htmlFor="live-free">
        <Select
          id="live-free"
          value={form.recordings_min_free_auto ? "auto" : String(form.recordings_min_free_gb)}
          onChange={(e) => {
            const auto = e.target.value === "auto";
            set("recordings_min_free_auto", auto);
            if (!auto) set("recordings_min_free_gb", Number(e.target.value));
          }}
          className="w-full"
        >
          <option value="auto">{autoFreeLabel(space, t)}</option>
          {withValue(FREE_GB, form.recordings_min_free_gb).map((gb) => (
            <option key={gb} value={gb}>
              {gb === 0 ? t("settings.options.anyFree") : t("settings.options.gigabytes", { count: gb })}
            </option>
          ))}
        </Select>
        {form.recordings_min_free_auto ? <Note>{t("settings.options.keepFreeAutoNote")}</Note> : null}
      </Row>
      <Row label={t("settings.options.mostSpace")} hint={t("settings.options.mostSpaceHint")} htmlFor="live-max">
        <Select id="live-max" value={form.recordings_max_gb} onChange={(e) => set("recordings_max_gb", Number(e.target.value))} className="w-full">
          {withValue(MAX_GB, form.recordings_max_gb).map((gb) => (
            <option key={gb} value={gb}>
              {gb === 0
                ? space?.could_take_bytes != null && !saved.recordings_max_gb
                  ? t("settings.options.autoMostIs", { most: formatBytes(space.could_take_bytes) })
                  : t("settings.options.autoChoice")
                : t("settings.options.gigabytes", { count: gb })}
            </option>
          ))}
        </Select>
        {form.recordings_max_gb === 0 ? <Note>{t("settings.options.mostSpaceAutoNote")}</Note> : null}
      </Row>
      <Row label={t("settings.options.keepFor")} hint={t("settings.options.keepForHint")} htmlFor="live-keep">
        <Select id="live-keep" value={form.recordings_keep_days} onChange={(e) => set("recordings_keep_days", Number(e.target.value))} className="w-full">
          {withValue(KEEP_DAYS, form.recordings_keep_days).map((d) => (
            <option key={d} value={d}>
              {d === 0 ? t("settings.options.keepAlways") : t("settings.options.days", { count: d })}
            </option>
          ))}
        </Select>
      </Row>
      <Row label={t("settings.options.makeRoom")} hint={t("settings.options.makeRoomHint")} htmlFor="live-make-room">
        <Toggle id="live-make-room" checked={form.recordings_make_room} onChange={(v) => set("recordings_make_room", v)} label={t("settings.options.makeRoom")} />
      </Row>
      {saved.recording_enabled ? <SpaceRow /> : null}
    </Group>
  );
}

/** "Automatic", with what it keeps free when every disk recordings go to keeps the same. */
function autoFreeLabel(space: RecordingsSpace | undefined, t: TFunction<"livetv">): string {
  const each = [...new Set(space?.folders.map((f) => autoFree(f.total_bytes)) ?? [])];
  return each.length === 1 ? t("settings.options.autoFreeIs", { free: formatBytes(each[0]) }) : t("settings.options.autoChoice");
}

/**
 * Where recordings go: Pley's own folder in its data folder, or one chosen,
 * checked for writing. The own folder's path and space are asked for once,
 * to show what an empty field means.
 */
function RecordingsFolder({
  form,
  saved,
  set,
  recheck,
}: {
  form: LiveSettings;
  saved: LiveSettings;
  set: <K extends keyof LiveSettings>(key: K, value: LiveSettings[K]) => void;
  recheck: number;
}) {
  const { t } = useTranslation("livetv");
  const [picking, setPicking] = useState(false);
  const check = useCheckRecordingsFolder();
  const own = useCheckRecordingsFolder();
  const space = useRecordingsSpace().data;
  const folder = form.recordings_folder;
  const run = (path: string | null) => check.mutate({ path: path ?? "" });
  const { mutate } = check;
  const { mutate: checkOwn } = own;
  useEffect(() => {
    checkOwn({ path: "" });
  }, [checkOwn]);
  // Checked again when saving found it can't be written.
  useEffect(() => {
    if (recheck) mutate({ path: folder ?? "" });
    // Only a new request runs it: typing in the folder doesn't.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recheck]);
  const choose = (path: string | null) => {
    set("recordings_folder", path);
    check.reset();
    run(path);
  };
  // What was checked is shown while it is what the form says.
  const found = check.data && check.variables?.path === (folder ?? "") ? check.data : null;
  // Pley's own, while no other is chosen and nothing else was checked.
  const shown = found ?? (!folder ? own.data : null) ?? null;
  // Pley's own folder says how the server's system writes paths.
  const example = own.data && /^([A-Za-z]:|\\)/.test(own.data.path) ? "D:\\recordings" : "/recordings";
  return (
    <Row label={t("settings.options.folder")} hint={t("settings.options.folderHint", { example })} htmlFor="live-folder">
      <div className="space-y-2">
        <TextInput
          id="live-folder"
          value={folder ?? ""}
          placeholder={own.data?.path ?? t("settings.options.folderOwn")}
          onChange={(e) => {
            set("recordings_folder", e.target.value.trim() ? e.target.value : null);
            check.reset();
          }}
          className="font-mono text-xs"
          spellCheck={false}
          autoCapitalize="off"
        />
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" icon={<FolderOpen className="size-4" />} onClick={() => setPicking(true)}>
            {t("settings.options.browse")}
          </Button>
          <Button size="sm" variant="ghost" icon={<HardDriveDownload className="size-4" />} loading={check.isPending} onClick={() => run(folder)}>
            {t("settings.options.checkFolder")}
          </Button>
          {folder ? (
            <Button size="sm" variant="ghost" onClick={() => choose(null)}>
              {t("settings.options.useOwnFolder")}
            </Button>
          ) : null}
        </div>
        <div role="status" aria-live="polite" className="space-y-2">
          {check.isError ? <Note notice>{errorMessage(check.error)}</Note> : null}
          {(folder ?? null) !== (saved.recordings_folder ?? null) && saved.recording_enabled ? <Note>{t("settings.options.folderStaysNote")}</Note> : null}
          {shown ? <FolderResult result={shown} keep={keptFree(form, shown.total_bytes)} most={mostMore(form, shown, own.data, space)} /> : null}
          {!folder && shown?.problem == null && shown?.in_data_folder ? <Note>{t("settings.options.folderOwnNote")}</Note> : null}
        </div>
      </div>
      <FolderPicker
        open={picking}
        onClose={() => setPicking(false)}
        initialPath={folder ?? own.data?.path ?? null}
        onSelect={(path) => {
          setPicking(false);
          choose(path);
        }}
      />
    </Row>
  );
}

/** What's kept free of a disk with these settings. */
function keptFree(form: LiveSettings, total: number | null): number {
  return form.recordings_min_free_auto ? autoFree(total) : form.recordings_min_free_gb * GB;
}

/** Whether two folders are on one disk, as its size and free space say: the same, but for what was written between the two checks. */
function sameDisk(a: FolderCheck, b: FolderCheck): boolean {
  if (a.total_bytes == null || a.free_bytes == null || b.free_bytes == null) return false;
  return a.total_bytes === b.total_bytes && Math.abs(a.free_bytes - b.free_bytes) < GB;
}

/**
 * What recordings may still take in the folder checked, whatever its disk
 * has: up to the most chosen, or, when that's Automatic, up to half of the
 * data folder's disk, as the server works it out. Null: no such limit.
 * `own` is Pley's own folder, in its data folder unless set up otherwise.
 */
function mostMore(form: LiveSettings, r: FolderCheck, own: FolderCheck | undefined, space: RecordingsSpace | undefined): number | null {
  const used = space?.used_bytes ?? 0;
  if (form.recordings_max_gb > 0) return form.recordings_max_gb * GB - used;
  const known = space?.folders.find((f) => f.path === r.path && f.found);
  const onDataDisk = known?.on_data_disk ?? (r.in_data_folder || (own?.in_data_folder === true && sameDisk(r, own)));
  if (!onDataDisk || r.free_bytes == null) return null;
  // Only the recordings on that disk count.
  const there = space?.folders.some((f) => f.on_data_disk) ? used : 0;
  return (r.free_bytes + there) / 2 - there;
}

/**
 * What a folder check found: writable and its space, or why not and what to
 * change. `keep` is what stays free there: a disk with less records nothing.
 * `most` is what recordings may still take there, when something limits it.
 */
function FolderResult({ result: r, keep, most }: { result: FolderCheck; keep: number; most: number | null }) {
  const { t } = useTranslation("livetv");
  const space =
    r.free_bytes != null
      ? r.total_bytes
        ? t("settings.options.freeOf", { free: formatBytes(r.free_bytes), total: formatBytes(r.total_bytes) })
        : t("settings.options.freeOnly", { free: formatBytes(r.free_bytes) })
      : t("settings.options.freeUnknown");
  const left = r.free_bytes != null ? r.free_bytes - keep : null;
  const recordable = left != null ? Math.min(left, most ?? left) : null;
  if (r.writable && !r.problem) {
    return (
      <>
        <p className="flex items-start gap-1.5 text-xs text-fg/80">
          <CircleCheck className="mt-px size-3.5 shrink-0 text-success" />
          <span>
            <span className="break-all font-mono">{r.path}</span> · {r.will_create ? t("settings.options.folderMade") : t("settings.options.folderWritable")} · {space}
            {recordable != null && recordable > 0 ? <> · {t("settings.options.aboutHours", { count: Math.floor(recordable / HOUR_BYTES) })}</> : null}
          </span>
        </p>
        {left != null && left <= 0 ? <Note notice>{t("settings.options.noRoom", { free: formatBytes(r.free_bytes), keep: formatBytes(keep) })}</Note> : null}
      </>
    );
  }
  return (
    <div className="space-y-1">
      <Note notice>
        <span className="break-all font-mono">{r.path}</span> · {t(`settings.options.folderProblems.${r.problem ?? "write_failed"}`)}
      </Note>
      {r.hint ? <p className="pl-5 text-xs text-subtle">{t(`settings.options.folderHints.${r.hint}`)}</p> : null}
    </div>
  );
}

/** The space recordings take, against the most they may, and what each disk has free. */
function SpaceRow() {
  const { t } = useTranslation("livetv");
  const space = useRecordingsSpace().data;
  if (!space) return null;
  const share = space.max_bytes ? Math.min(1, space.used_bytes / space.max_bytes) : null;
  return (
    <Row label={t("settings.options.space")}>
      <div className="space-y-1.5 text-xs text-muted">
        <p className="tabular-nums text-fg/80">
          {space.max_bytes
            ? t("settings.options.usedOf", { used: formatBytes(space.used_bytes), most: formatBytes(space.max_bytes) })
            : t("settings.options.used", { used: formatBytes(space.used_bytes) })}{" "}
          · {t("recordings.count", { count: space.recordings })}
        </p>
        {share != null ? (
          <div className="h-1.5 overflow-hidden rounded-full bg-surface-3" role="presentation">
            <div className={cn("h-full rounded-full", share >= 0.9 ? "bg-warning" : "bg-accent")} style={{ width: `${share * 100}%` }} />
          </div>
        ) : null}
        {space.folders.map((f) => (
          <p key={f.path} className={cn("tabular-nums", !f.found && "text-warning")}>
            <span className="break-all font-mono">{f.path}</span> ·{" "}
            {!f.found
              ? t("settings.options.folderAway")
              : f.free_bytes != null
              ? f.total_bytes
                ? t("settings.options.freeOf", { free: formatBytes(f.free_bytes), total: formatBytes(f.total_bytes) })
                : t("settings.options.freeOnly", { free: formatBytes(f.free_bytes) })
              : t("settings.options.freeUnknown")}
          </p>
        ))}
      </div>
    </Row>
  );
}
