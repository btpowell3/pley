import { Trans, useTranslation } from "react-i18next";
import { FolderOpen, Plus, Trash2 } from "lucide-react";
import { useFs } from "@/api/hooks";
import type { FolderKind, LibraryKind } from "@/api/types";
import { LibraryIcon } from "@/components/Sidebar";
import { Button, Field, IconButton, Select, TextInput } from "@/components/ui";
import { cn } from "@/lib/cn";

/** Each kind's label, recommended layout and default name are in `libraries.kinds`. */
export const KINDS: LibraryKind[] = ["movies", "shows", "music", "audiobooks"];

/** What a new library can be, in the order shown. */
const TYPES = ["movies", "shows", "mixed", "music", "audiobooks"] as const;

/** A library being added or edited, as its fields show it. */
export interface LibraryDraft {
  name: string;
  kind: LibraryKind;
  paths: string[];
  folderKinds?: Record<string, FolderKind>;
  manualKind?: FolderKind;
  /** A path typed but not added to `paths` yet. */
  manual: string;
}

export const emptyDraft = (kind: LibraryKind = "movies"): LibraryDraft => ({ name: "", kind, paths: [], manual: "" });

export const folderKind = (draft: LibraryDraft, path: string) =>
  draft.folderKinds?.[path] ?? (path === draft.manual.trim() ? draft.manualKind : undefined) ?? "auto";

/** The folders a draft adds: those listed, and one typed but not added yet. */
export const draftPaths = (draft: LibraryDraft): string[] =>
  draft.manual.trim() ? Array.from(new Set([...draft.paths, draft.manual.trim()])) : draft.paths;

/**
 * A library's type (when `chooseKind`), name and folders, for Settings ›
 * Libraries' dialog and setup's Your libraries step. Browse is the
 * parent's: it shows the folder picker and adds what's picked.
 */
export function LibraryFields({
  draft,
  onChange,
  onBrowse,
  chooseKind,
  savedMixed,
}: {
  draft: LibraryDraft;
  onChange: (draft: LibraryDraft) => void;
  onBrowse: () => void;
  chooseKind: boolean;
  savedMixed?: boolean;
}) {
  const { t } = useTranslation(["settings", "common"]);
  const roots = useFs(null);
  // In a container with nothing mounted, Browse has no media to show.
  const unmounted = roots.data?.container === true && roots.data.mounts?.length === 0;
  const set = (change: Partial<LibraryDraft>) => onChange({ ...draft, ...change });
  const addManual = () => {
    const trimmed = draft.manual.trim();
    if (!trimmed) return;
    set({
      paths: draft.paths.includes(trimmed) ? draft.paths : [...draft.paths, trimmed],
      folderKinds: draft.folderKinds && { ...draft.folderKinds, [trimmed]: folderKind(draft, trimmed) },
      manual: "",
      manualKind: undefined,
    });
  };

  const kindSelect = (path?: string) => draft.folderKinds && (
    <Select
      className={cn("w-auto max-w-[45%] shrink-0 text-sm", !path && "h-10")}
      aria-label={path ? t("libraries.form.folderKind", { path }) : t("libraries.form.type")}
      value={folderKind(draft, path ?? draft.manual.trim())}
      onChange={(e) => {
        const kind = e.target.value as FolderKind;
        if (path) set({ folderKinds: { ...draft.folderKinds, [path]: kind } });
        else set({ manualKind: kind });
      }}
    >
      <option value="auto">{t("libraries.form.auto")}</option>
      <option value="movies">{t("libraries.kinds.movies.label")}</option>
      <option value="shows">{t("libraries.kinds.shows.label")}</option>
    </Select>
  );

  const mixedWarning = draft.folderKinds && !savedMixed ? (
    <p role="alert" className="rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-xs">
      {t("libraries.form.mixedWarning")}
    </p>
  ) : null;

  const selected = draft.folderKinds ? "mixed" : draft.kind;
  const choose = (k: LibraryKind | "mixed") => {
    if (k === selected) return;
    set(k === "mixed" ? { kind: "shows", folderKinds: {}, manualKind: undefined } : { kind: k, folderKinds: undefined });
  };

  return (
    <div className="space-y-5">
      {chooseKind ? (
        <div className="space-y-2">
          <div className="text-sm font-medium">{t("libraries.form.type")}</div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(6.5rem,1fr))] gap-1.5">
            {TYPES.map((k) => (
              <button
                key={k}
                type="button"
                onClick={() => choose(k)}
                aria-pressed={selected === k}
                className={cn(
                  "flex flex-col items-center gap-1.5 rounded-lg border px-0.5 py-3 text-center text-sm font-medium transition-colors",
                  selected === k
                    ? "border-accent bg-accent/10 text-fg"
                    : "border-border bg-surface-2 text-muted hover:border-border-strong hover:text-fg",
                )}
              >
                <LibraryIcon kind={k} className={cn("size-5", selected === k && "text-accent")} />
                {t(`libraries.kinds.${k}.label`)}
              </button>
            ))}
          </div>
          {mixedWarning}
        </div>
      ) : null}

      <Field label={t("libraries.form.name")} htmlFor="lib-name">
        <TextInput
          id="lib-name"
          value={draft.name}
          placeholder={t(`libraries.kinds.${selected}.defaultName`)}
          onChange={(e) => set({ name: e.target.value })}
        />
      </Field>

      {!chooseKind && (draft.kind === "movies" || draft.kind === "shows") ? (
        <div>
          <label className="flex items-center gap-2 text-sm font-medium">
            <input
              type="checkbox"
              checked={!!draft.folderKinds}
              disabled={savedMixed}
              onChange={(e) => {
                // Keep existing folders on their previous type until explicitly changed.
                const kind = draft.kind === "shows" ? "shows" : "movies";
                set({ folderKinds: e.target.checked ? Object.fromEntries(draft.paths.map((p) => [p, kind])) : undefined });
              }}
            />
            {t("libraries.kinds.mixed.label")}
          </label>
          <p className="mt-1 text-xs text-subtle">{t("libraries.form.mixedHint")}</p>
          {draft.folderKinds && !savedMixed ? <p className="mt-1 text-xs text-subtle">{t("libraries.form.mixedForGood")}</p> : null}
        </div>
      ) : null}
      {chooseKind ? null : mixedWarning}
      <div>
        <div className="mb-2 flex items-center justify-between">
          <span className="text-sm font-medium">{t("libraries.form.folders")}</span>
          <Button size="sm" icon={<FolderOpen className="size-4" />} onClick={onBrowse}>
            {t("libraries.form.browse")}
          </Button>
        </div>
        {unmounted ? (
          <p className="mb-2 rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-xs">
            <Trans t={t} i18nKey="libraries.form.nothingMounted" components={{ path: <span className="font-mono" /> }} />
          </p>
        ) : null}
        {draft.paths.length ? (
          <ul className="mb-2 divide-y divide-fg/[0.05] rounded-md border border-border">
            {draft.paths.map((p) => (
              <li key={p} className="flex items-center gap-2 px-3 py-1.5">
                <span className="min-w-0 flex-1 truncate font-mono text-xs" title={p}>
                  {p}
                </span>
                {kindSelect(p)}
                <IconButton label={t("libraries.form.removePath", { path: p })} size="sm" onClick={() => set({ paths: draft.paths.filter((x) => x !== p) })}>
                  <Trash2 className="size-4" />
                </IconButton>
              </li>
            ))}
          </ul>
        ) : null}
        <div className="flex gap-2">
          <TextInput
            value={draft.manual}
            onChange={(e) => set({ manual: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                addManual();
              }
            }}
            placeholder={t("libraries.form.typePath")}
            className="font-mono text-xs"
            aria-label={t("libraries.form.folderPath")}
          />
          {kindSelect()}
          <Button icon={<Plus className="size-4" />} onClick={addManual} disabled={!draft.manual.trim()}>
            {t("common:actions.add")}
          </Button>
        </div>
        <p className="mt-2 text-xs text-subtle">
          {draft.folderKinds ? t("libraries.kinds.mixed.layout") : <Trans
            t={t}
            i18nKey="libraries.form.layout"
            values={{ layout: t(`libraries.kinds.${draft.kind}.layout`) }}
            components={{ path: <span className="font-mono" /> }}
          />}
        </p>
      </div>
    </div>
  );
}
