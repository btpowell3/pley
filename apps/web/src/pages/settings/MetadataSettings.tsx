import type { Settings, TvMetadata } from "@/api/types";
import { Select, TextInput, Toggle } from "@/components/ui";
import { Link as RouterLink } from "react-router";
import { Trans, useTranslation } from "react-i18next";
import { useDocumentTitle } from "@/lib/hooks";
import { metadataLanguageChoices } from "@/lib/metadataLanguages";
import { Group, Link, Note, Row, SecretInput, SettingsForm, TestButton, useSettingsForm } from "./SettingsForm";

/** The settings this page edits: where titles' details and subtitles come from. */
const KEYS = [
  "tmdb_api_key",
  "metadata_language",
  "tv_metadata",
  "tvdb_api_key",
  "tvdb_pin",
  "read_nfo",
  "music_metadata",
  "fanart_api_key",
  "book_metadata",
  "introdb",
  "introdb_api_key",
  "opensubtitles_api_key",
  "opensubtitles_username",
  "opensubtitles_password",
] as const satisfies readonly (keyof Settings)[];

const TV_SOURCES: Record<Exclude<TvMetadata, "auto">, string> = { tmdb: "TMDB", tvdb: "TheTVDB", tvmaze: "TVmaze" };

/** The TV source "Automatic" stands for with these keys (the server decides the same way). */
function automaticTvSource(form: Settings): Exclude<TvMetadata, "auto"> {
  if (form.tmdb_api_key.trim()) return "tmdb";
  if (form.tvdb_api_key.trim()) return "tvdb";
  return "tvmaze";
}

export function MetadataSettings() {
  const { t } = useTranslation("settings");
  useDocumentTitle(t("metadata.documentTitle"));
  const draft = useSettingsForm(KEYS);
  const { set, setForm } = draft;
  // A source can't stay chosen once its key is gone.
  const setKey = (key: "tmdb_api_key" | "tvdb_api_key", value: string) =>
    setForm((f) => {
      if (!f) return f;
      const source: TvMetadata = key === "tmdb_api_key" ? "tmdb" : "tvdb";
      const orphaned = !value.trim() && f.tv_metadata === source;
      return { ...f, [key]: value, ...(orphaned ? { tv_metadata: "auto" as const } : {}) };
    });

  return (
    <SettingsForm draft={draft} title={t("metadata.title")} description={t("metadata.description")}>
      {(form) => {
        const hasTmdb = form.tmdb_api_key.trim() !== "";
        const hasTvdb = form.tvdb_api_key.trim() !== "";
        return (
          <>
            <Group title={t("metadata.sections.video")}>
              <Row
                label={t("metadata.tmdbKey")}
                htmlFor="tmdb-key"
                hint={<Trans t={t} i18nKey="metadata.tmdbKeyHint" components={{ a: <Link href="https://www.themoviedb.org/settings/api" /> }} />}
              >
                <SecretInput id="tmdb-key" what="key" value={form.tmdb_api_key} onChange={(v) => setKey("tmdb_api_key", v)} />
                <TestButton key={form.tmdb_api_key} label={t("metadata.testTmdb")} test={{ service: "tmdb", api_key: form.tmdb_api_key }} />
              </Row>
              <Row
                label={t("metadata.tvShows")}
                htmlFor="tv-source"
                hint={<Trans t={t} i18nKey="metadata.tvShowsHint" components={{ a: <Link href="https://www.tvmaze.com" /> }} />}
              >
                <Select id="tv-source" value={form.tv_metadata} onChange={(e) => set("tv_metadata", e.target.value as TvMetadata)} className="w-full">
                  <option value="auto">{t("metadata.automatic", { source: TV_SOURCES[automaticTvSource(form)] })}</option>
                  <option value="tmdb" disabled={!hasTmdb}>
                    {hasTmdb ? TV_SOURCES.tmdb : t("metadata.needsKey", { source: TV_SOURCES.tmdb })}
                  </option>
                  <option value="tvdb" disabled={!hasTvdb}>
                    {hasTvdb ? TV_SOURCES.tvdb : t("metadata.needsKey", { source: TV_SOURCES.tvdb })}
                  </option>
                  <option value="tvmaze">{t("metadata.tvmazeNoKey")}</option>
                </Select>
                <TestButton label={t("metadata.testTvmaze")} test={{ service: "tvmaze" }} />
              </Row>
              <Row
                label={t("metadata.tvdbKey")}
                htmlFor="tvdb-key"
                hint={<Trans t={t} i18nKey="metadata.tvdbKeyHint" components={{ a: <Link href="https://thetvdb.com/api-information" /> }} />}
              >
                <SecretInput id="tvdb-key" what="key" value={form.tvdb_api_key} onChange={(v) => setKey("tvdb_api_key", v)} />
              </Row>
              <Row label={t("metadata.tvdbPin")} htmlFor="tvdb-pin" hint={t("metadata.tvdbPinHint")}>
                <SecretInput id="tvdb-pin" what="pin" value={form.tvdb_pin} onChange={(v) => set("tvdb_pin", v)} />
                <TestButton
                  key={`${form.tvdb_api_key}
${form.tvdb_pin}`}
                  label={t("metadata.testTvdb")}
                  test={{ service: "tvdb", api_key: form.tvdb_api_key, pin: form.tvdb_pin }}
                />
              </Row>
              <Row label={t("metadata.language")} htmlFor="meta-lang" hint={t("metadata.languageHint")}>
                <Select id="meta-lang" value={form.metadata_language} onChange={(e) => set("metadata_language", e.target.value)} className="w-full">
                  {metadataLanguageChoices(form.metadata_language).map((l) => (
                    <option key={l.value} value={l.value}>
                      {l.label}
                    </option>
                  ))}
                </Select>
              </Row>
              {form.read_nfo !== undefined ? (
                <Row label={t("metadata.nfo")} hint={t("metadata.nfoHint")}>
                  <Toggle checked={form.read_nfo} onChange={(v) => set("read_nfo", v)} label={t("metadata.nfoToggle")} />
                </Row>
              ) : null}
            </Group>

            <Group title={t("metadata.sections.music")}>
              <Row
                label={t("metadata.music")}
                hint={<Trans t={t} i18nKey="metadata.musicHint" components={{ a: <Link href="https://musicbrainz.org" /> }} />}
              >
                <Toggle checked={form.music_metadata} onChange={(v) => set("music_metadata", v)} label={t("metadata.musicToggle")} />
                <TestButton label={t("metadata.testMusicBrainz")} test={{ service: "musicbrainz" }} />
              </Row>
              {form.fanart_api_key !== undefined ? (
                <Row
                  label={t("metadata.fanartKey")}
                  htmlFor="fanart-key"
                  hint={<Trans t={t} i18nKey="metadata.fanartKeyHint" components={{ a: <Link href="https://fanart.tv/get-an-api-key/" /> }} />}
                >
                  <SecretInput id="fanart-key" what="key" value={form.fanart_api_key} onChange={(v) => set("fanart_api_key", v)} />
                  <TestButton key={form.fanart_api_key} label={t("metadata.testFanart")} test={{ service: "fanart", api_key: form.fanart_api_key }} />
                </Row>
              ) : null}
            </Group>

            {/* A server before audiobooks has nothing for this section. */}
            {form.book_metadata !== undefined ? (
              <Group title={t("metadata.sections.audiobooks")}>
                <Row
                  label={t("metadata.books")}
                  hint={
                    <Trans
                      t={t}
                      i18nKey="metadata.booksHint"
                      components={{ openlibrary: <Link href="https://openlibrary.org" />, audnexus: <Link href="https://audnex.us" /> }}
                    />
                  }
                >
                  <Toggle checked={form.book_metadata} onChange={(v) => set("book_metadata", v)} label={t("metadata.booksToggle")} />
                  <TestButton label={t("metadata.testBooks")} test={{ service: "audiobooks" }} />
                </Row>
              </Group>
            ) : null}

            {/* A server before TheIntroDB has nothing for this section. */}
            {form.introdb !== undefined ? (
              <Group title={t("metadata.sections.intros")}>
                {/* Intro detection is what asks it, so with detection off it can't be turned on (but can be turned off). */}
                <Row label={t("metadata.introdb.label")} hint={t("metadata.introdb.hint")}>
                  <Toggle
                    checked={form.introdb}
                    disabled={!form.detect_markers && !form.introdb}
                    onChange={(v) => set("introdb", v)}
                    label={t("metadata.introdb.label")}
                  />
                  {!form.detect_markers ? (
                    <Note>
                      <Trans
                        t={t}
                        i18nKey="metadata.introdb.needsDetection"
                        components={{ server: <RouterLink to="/settings/server" className="text-accent hover:underline" /> }}
                      />
                    </Note>
                  ) : !(form.introdb_api_key ?? "").trim() ? (
                    <Note notice={form.introdb}>{t("metadata.introdb.noKey")}</Note>
                  ) : null}
                </Row>
                <Row label={t("metadata.introdb.key")} htmlFor="introdb-key" hint={t("metadata.introdb.keyHint")}>
                  <SecretInput id="introdb-key" what="key" value={form.introdb_api_key ?? ""} onChange={(v) => set("introdb_api_key", v)} />
                </Row>
              </Group>
            ) : null}

            <Group title={t("metadata.subtitles.title")} description={t("metadata.subtitles.description")}>
              <Row
                label={t("metadata.subtitles.key")}
                htmlFor="opensubtitles-key"
                hint={<Trans t={t} i18nKey="metadata.subtitles.keyHint" components={{ a: <Link href="https://www.opensubtitles.com/consumers" /> }} />}
              >
                <SecretInput
                  id="opensubtitles-key"
                  what="key"
                  value={form.opensubtitles_api_key ?? ""}
                  onChange={(v) => set("opensubtitles_api_key", v)}
                />
              </Row>
              <Row label={t("metadata.subtitles.account")} htmlFor="opensubtitles-username" hint={t("metadata.subtitles.accountHint")}>
                <div className="grid gap-2 sm:grid-cols-2">
                  <TextInput
                    id="opensubtitles-username"
                    aria-label={t("metadata.subtitles.username")}
                    autoComplete="off"
                    spellCheck={false}
                    placeholder={t("metadata.subtitles.usernamePlaceholder")}
                    value={form.opensubtitles_username ?? ""}
                    onChange={(e) => {
                      const username = e.target.value;
                      // Another account's password isn't this one's (the server forgets it too).
                      setForm((f) =>
                        f ? { ...f, opensubtitles_username: username, opensubtitles_password: undefined, opensubtitles_password_set: false } : f,
                      );
                    }}
                  />
                  <TextInput
                    id="opensubtitles-password"
                    aria-label={t("metadata.subtitles.password")}
                    type="password"
                    autoComplete="new-password"
                    placeholder={form.opensubtitles_password_set ? t("metadata.subtitles.passwordSaved") : t("metadata.subtitles.passwordPlaceholder")}
                    disabled={!form.opensubtitles_username?.trim()}
                    value={form.opensubtitles_password ?? ""}
                    // Left empty, the saved password stays.
                    onChange={(e) => set("opensubtitles_password", e.target.value || undefined)}
                  />
                </div>
                <TestButton
                  key={`${form.opensubtitles_api_key ?? ""}
${form.opensubtitles_username ?? ""}
${form.opensubtitles_password ?? ""}`}
                  label={t("metadata.subtitles.test")}
                  test={{
                    service: "opensubtitles",
                    api_key: form.opensubtitles_api_key ?? "",
                    username: form.opensubtitles_username ?? "",
                    ...(form.opensubtitles_password ? { password: form.opensubtitles_password } : {}),
                  }}
                />
              </Row>
            </Group>

            <p className="text-xs text-subtle">
              <Trans
                t={t}
                i18nKey="metadata.attribution"
                components={{ tvdb: <Link href="https://thetvdb.com" />, license: <Link href="https://creativecommons.org/licenses/by-sa/4.0/" /> }}
              />
            </p>
          </>
        );
      }}
    </SettingsForm>
  );
}
