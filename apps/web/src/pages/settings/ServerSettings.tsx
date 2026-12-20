import { Link as RouterLink } from "react-router";
import { useQueryClient } from "@tanstack/react-query";
import { appKeys } from "@/api/apps";
import { keys, useSettings, useSystemInfo, useUsers, useWatchingHours } from "@/api/hooks";
import type { LibraryWork, Settings } from "@/api/types";
import { useAuth } from "@/auth";
import { CountrySelect } from "@/components/CountrySelect";
import { Select, TextInput, Toggle } from "@/components/ui";
import { DATE_FORMATS, TIME_FORMATS, writeDate, writeTime } from "@/i18n/dates";
import { LanguageOptions } from "@/i18n/LanguageOptions";
import { Trans, useTranslation } from "react-i18next";
import { regionOf } from "@/lib/access";
import { formatTimestamp } from "@/lib/format";
import { useDocumentTitle } from "@/lib/hooks";
import { Group, Note, Row, SettingsForm, useSettingsForm } from "./SettingsForm";
import { knownTranscoder } from "./transcodeChoices";
import { hourOfDay, WatchingHoursChart } from "./WatchingHoursChart";

/** The settings this page edits (the transcoder's, and metadata's and subtitles', are on their own pages). */
const KEYS = [
  "server_name",
  "language",
  "date_format",
  "time_format",
  "country",
  "scan_interval_minutes",
  "watch_libraries",
  "strm_files",
  "strm_probe",
  "detect_markers",
  "seek_previews",
  "previews_in_background",
  "library_work",
  "library_work_from",
  "library_work_to",
  "library_work_max_cpu",
  "third_party_apps",
  "require_two_step",
] as const satisfies readonly (keyof Settings)[];

export function ServerSettings() {
  const { t } = useTranslation(["settings", "common"]);
  // The date formats' choices read as today's date, as on the Account page.
  const today = new Date();
  useDocumentTitle(t("server.documentTitle"));
  const draft = useSettingsForm(KEYS);
  const system = useSystemInfo();
  const qc = useQueryClient();
  const { set } = draft;
  const onSaved = (changes: Partial<Settings>) => {
    // Turning apps by other publishers off signed them out.
    if (changes.third_party_apps === false) {
      void qc.invalidateQueries({ queryKey: appKeys.mine });
      void qc.invalidateQueries({ queryKey: ["users"] });
    }
    // The pages before signing in, and accounts without their own, show the server's language.
    // So do their dates and times, while a device's formats are Automatic.
    if (changes.language !== undefined || changes.date_format !== undefined || changes.time_format !== undefined) {
      void qc.invalidateQueries({ queryKey: keys.server });
    }
    // Requiring two-step sign-in signed out everyone without it.
    if (changes.require_two_step !== undefined) {
      void qc.invalidateQueries({ queryKey: keys.server });
      void qc.invalidateQueries({ queryKey: ["users"] });
    }
    // The hours library work may begin in follow its settings.
    if (Object.keys(changes).some((k) => k.startsWith("library_work"))) {
      void qc.invalidateQueries({ queryKey: ["library-work"] });
    }
  };

  return (
    <SettingsForm draft={draft} title={t("server.title")} onSaved={onSaved}>
      {(form) => {
        const noChromaprint = knownTranscoder(system.data)?.chromaprint === false;
        return (
          <>
            <Group title={t("server.general")}>
              <Row label={t("server.serverName")} hint={t("server.serverNameHint")} htmlFor="server-name">
                <TextInput id="server-name" value={form.server_name} onChange={(e) => set("server_name", e.target.value)} />
              </Row>
              <Row label={t("common:language.serverLabel")} hint={t("common:language.serverHint")} htmlFor="server-language">
                {/* English until an administrator picks another (an empty setting). */}
                <Select id="server-language" value={form.language || "en"} onChange={(e) => set("language", e.target.value)}>
                  <LanguageOptions />
                </Select>
              </Row>
              <Row label={t("common:language.dateFormat")} hint={t("common:language.serverFormatsHint")} htmlFor="server-date-format">
                {/* Each device's own until an administrator picks one (an empty setting). */}
                <Select id="server-date-format" value={form.date_format} onChange={(e) => set("date_format", e.target.value)}>
                  {DATE_FORMATS.map((format) => (
                    <option key={format} value={format === "auto" ? "" : format}>
                      {format === "auto" ? t("common:language.formatEachDevice") : writeDate(today, "full", format)}
                    </option>
                  ))}
                </Select>
              </Row>
              <Row label={t("common:language.timeFormat")} htmlFor="server-time-format">
                <Select id="server-time-format" value={form.time_format} onChange={(e) => set("time_format", e.target.value)}>
                  {TIME_FORMATS.map((format) => (
                    <option key={format} value={format === "auto" ? "" : format}>
                      {format === "auto"
                        ? t("common:language.formatEachDevice")
                        : t(`common:language.${format === "24" ? "hours24" : "hours12"}`, { example: writeTime(today, format === "24") })}
                    </option>
                  ))}
                </Select>
              </Row>
              <Row label={t("server.country")} hint={t("server.countryHint")} htmlFor="server-country">
                {/* The metadata language's until an administrator picks one (an empty setting). */}
                <CountrySelect id="server-country" value={form.country || regionOf(form.metadata_language)} onChange={(v) => set("country", v)} />
              </Row>
            </Group>

            <Group title={t("server.scanning.title")}>
              <Row label={t("server.scanning.watch")} hint={t("server.scanning.watchHint")}>
                <Toggle checked={form.watch_libraries} onChange={(v) => set("watch_libraries", v)} label={t("server.scanning.watchToggle")} />
              </Row>
              <Row label={t("server.scanning.markers")} hint={t("server.scanning.markersHint")}>
                {/* Without Chromaprint the switch still matters where TheIntroDB can be asked: detection is what asks it. */}
                <Toggle
                  checked={form.detect_markers}
                  disabled={noChromaprint && form.introdb === undefined}
                  onChange={(v) => set("detect_markers", v)}
                  label={t("server.scanning.markers")}
                />
                {noChromaprint ? (
                  <Note>{t(form.introdb ? "server.scanning.noChromaprintIntroDb" : "server.scanning.noChromaprint")}</Note>
                ) : form.introdb !== undefined && (form.detect_markers || form.introdb) ? (
                  <Note notice={!form.detect_markers}>
                    <Trans
                      t={t}
                      i18nKey={
                        !form.detect_markers
                          ? "server.scanning.introdbIdle"
                          : form.introdb
                            ? "server.scanning.introdbOn"
                            : "server.scanning.introdbOff"
                      }
                      components={{ metadata: <RouterLink to="/settings/metadata" className="text-accent hover:underline" /> }}
                    />
                  </Note>
                ) : null}
              </Row>
              <Row label={t("server.scanning.seekPreviews")} hint={t("server.scanning.seekPreviewsHint")}>
                <Toggle checked={form.seek_previews} onChange={(v) => set("seek_previews", v)} label={t("server.scanning.seekPreviews")} />
              </Row>
              <Row label={t("server.scanning.wholeLibraries")} hint={t("server.scanning.wholeLibrariesHint")}>
                <Toggle
                  checked={form.previews_in_background}
                  disabled={!form.seek_previews}
                  onChange={(v) => set("previews_in_background", v)}
                  label={t("server.scanning.wholeLibraries")}
                />
                {form.seek_previews ? null : <Note>{t("server.scanning.needsSeekPreviews")}</Note>}
              </Row>
              {form.strm_files !== undefined ? (
                <Row label={t("server.scanning.strm")} hint={t("server.scanning.strmHint")}>
                  <Toggle checked={form.strm_files} onChange={(v) => set("strm_files", v)} label={t("server.scanning.strmToggle")} />
                </Row>
              ) : null}
              {/* Only while .strm files are read: without them there is nothing to find. */}
              {form.strm_probe !== undefined && form.strm_files ? (
                <Row label={t("server.scanning.strmProbe")} hint={t("server.scanning.strmProbeHint")}>
                  <Toggle checked={form.strm_probe} onChange={(v) => set("strm_probe", v)} label={t("server.scanning.strmProbeToggle")} />
                </Row>
              ) : null}
              <LibraryWorkRows form={form} set={set} />
              <Row label={t("server.scanning.interval")} htmlFor="scan-interval" hint={t("server.scanning.intervalHint")}>
                <div className="flex items-center gap-2">
                  <TextInput
                    id="scan-interval"
                    type="number"
                    min={0}
                    value={form.scan_interval_minutes}
                    onChange={(e) => set("scan_interval_minutes", Math.max(0, Number(e.target.value) || 0))}
                    className="w-28"
                  />
                  <span className="text-sm text-muted">{t("server.scanning.minutes")}</span>
                </div>
              </Row>
            </Group>

            <Group title={t("server.signIn.title")}>
              <RequireTwoStepRow
                checked={form.require_two_step ?? false}
                onChange={(v) => set("require_two_step", v)}
                known={form.require_two_step !== undefined}
              />
            </Group>

            <Group title={t("server.apps.title")}>
              <Row label={t("server.apps.thirdParty")} hint={t("server.apps.thirdPartyHint")}>
                {/* Off until a server that knows the setting sends it. */}
                <Toggle
                  checked={form.third_party_apps ?? false}
                  onChange={(v) => set("third_party_apps", v)}
                  label={t("server.apps.thirdParty")}
                />
              </Row>
            </Group>
          </>
        );
      }}
    </SettingsForm>
  );
}

/** Shares of the processors other programs may keep busy before library work waits; 100: it never waits. */
const MAX_CPU = [25, 50, 75, 100];

/**
 * Requiring two-step sign-in: only an administrator who uses it can turn it
 * on, and turning it on signs out everyone without it, who sets it up at
 * their next sign-in.
 */
function RequireTwoStepRow({ checked, onChange, known }: { checked: boolean; onChange: (v: boolean) => void; known: boolean }) {
  const { t } = useTranslation("settings");
  const me = useAuth();
  const saved = useSettings().data?.require_two_step ?? false;
  const noKey = useSystemInfo().data?.secret_key_ok === false;
  const users = useUsers();
  const without = (users.data ?? []).filter((u) => u.has_password && !u.two_step && !u.disabled).length;
  // Off, it turns on only for someone who uses it; on, it can always go off.
  const blocked = !checked && !me.two_step;

  return (
    <Row label={t("server.signIn.requireTwoStep")} hint={t("server.signIn.requireTwoStepHint")}>
      {/* Off until a server that knows the setting sends it. */}
      <Toggle checked={checked} onChange={onChange} label={t("server.signIn.requireTwoStep")} disabled={!known || blocked} />
      {blocked ? (
        <Note>
          <Trans t={t} i18nKey="server.signIn.ownFirst" components={{ a: <RouterLink to="/account" className="text-accent hover:underline" /> }} />
        </Note>
      ) : checked && !saved && users.data ? (
        <Note notice>{without === 0 ? t("server.signIn.everyoneHasIt") : t("server.signIn.signsOut", { count: without })}</Note>
      ) : checked && saved && noKey ? (
        <Note notice>{t("server.signIn.noSecretKey")}</Note>
      ) : null}
    </Row>
  );
}

/** When intro and credits detection and previews for whole libraries run. */
function LibraryWorkRows({ form, set }: { form: Settings; set: <K extends keyof Settings>(key: K, value: Settings[K]) => void }) {
  const { t } = useTranslation("settings");
  const mode = form.library_work ?? "auto";
  const background = form.detect_markers || (form.seek_previews && form.previews_in_background);
  const week = useWatchingHours(form.library_work !== undefined && mode === "auto" && background);
  // A server before these settings.
  if (form.library_work === undefined) return null;
  const maxCpu = form.library_work_max_cpu ?? 50;
  const hours = Array.from({ length: 24 }, (_, h) => h);
  return (
    <>
      <Row label={t("server.libraryWork.label")} htmlFor="library-work" hint={t("server.libraryWork.hint")}>
        <Select
          id="library-work"
          value={mode}
          disabled={!background}
          onChange={(e) => set("library_work", e.target.value as LibraryWork)}
          className="w-full"
        >
          <option value="auto">{t("server.libraryWork.auto")}</option>
          <option value="hours">{t("server.libraryWork.hours")}</option>
          <option value="idle">{t("server.libraryWork.idle")}</option>
        </Select>
        {!background ? (
          <Note>{t("server.libraryWork.needs")}</Note>
        ) : mode === "auto" ? (
          <Note>{t("server.libraryWork.autoNote")}</Note>
        ) : mode === "hours" ? (
          <div className="mt-2 flex flex-wrap items-center gap-2 text-sm">
            <Select aria-label={t("server.libraryWork.from")} value={form.library_work_from ?? 1} onChange={(e) => set("library_work_from", Number(e.target.value))}>
              {hours.map((h) => (
                <option key={h} value={h}>
                  {hourOfDay(h)}
                </option>
              ))}
            </Select>
            <span className="text-muted">{t("server.libraryWork.between")}</span>
            <Select aria-label={t("server.libraryWork.to")} value={form.library_work_to ?? 7} onChange={(e) => set("library_work_to", Number(e.target.value))}>
              {hours.map((h) => (
                <option key={h} value={h}>
                  {hourOfDay(h)}
                </option>
              ))}
            </Select>
            <span className="text-xs text-subtle">{t("server.libraryWork.serverTime")}</span>
          </div>
        ) : null}
      </Row>
      {background && mode === "auto" && week.data ? (
        <div className="space-y-2">
          <div>
            <p className="text-sm font-medium">{t("server.libraryWork.whenPeopleWatch")}</p>
            <p className="mt-0.5 text-xs text-subtle">
              {week.data.learned ? t("server.libraryWork.learned") : t("server.libraryWork.learning")}
              {week.data.waiting === "hours" && week.data.resumes_at
                ? ` ${t("server.libraryWork.nextFrom", { time: formatTimestamp(week.data.resumes_at) })}`
                : ""}
            </p>
          </div>
          <WatchingHoursChart week={week.data} />
        </div>
      ) : null}
      <Row label={t("server.libraryWork.waitForOthers")} htmlFor="library-work-cpu" hint={t("server.libraryWork.waitForOthersHint")}>
        <Select
          id="library-work-cpu"
          value={maxCpu}
          disabled={!background}
          onChange={(e) => set("library_work_max_cpu", Number(e.target.value))}
          className="w-full"
        >
          {(MAX_CPU.includes(maxCpu) ? MAX_CPU : [...MAX_CPU, maxCpu].sort((a, b) => a - b)).map((v) => (
            <option key={v} value={v}>
              {v === 100 ? t("server.libraryWork.never") : t("server.libraryWork.over", { percent: v })}
            </option>
          ))}
        </Select>
      </Row>
    </>
  );
}
