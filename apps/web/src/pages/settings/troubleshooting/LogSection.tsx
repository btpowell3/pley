import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Download, RefreshCw, ScrollText } from "lucide-react";
import { errorMessage } from "@/api/client";
import { useLog, useSetDebugLog, type DebugLog, type LogEntry, type LogLevel } from "@/api/troubleshooting";
import { useToast } from "@/components/Toast";
import { Badge, Button, buttonClass, SectionTitle, Select, Skeleton, TextInput, Toggle } from "@/components/ui";
import { writeDate, writeTime } from "@/i18n/dates";
import { formatBytes } from "@/lib/format";
import { useDebouncedValue, useNow } from "@/lib/hooks";
import { Empty, LoadError } from "./shared";

const LEVELS = ["", "info", "warn", "error"] as const;

/** Only what went wrong stands out. */
const TONE = { error: "danger", warn: "warning", info: "neutral", debug: "neutral", trace: "neutral" } as const satisfies Record<LogLevel, string>;

/** Most a search may say (the server's limit). */
const MAX_SEARCH = 200;

function Entry({ entry }: { entry: LogEntry }) {
  const { t } = useTranslation("settings");
  const at = new Date(entry.at);
  return (
    <li className="px-3 py-2 sm:grid sm:grid-cols-[9.5rem_5rem_1fr] sm:gap-3">
      <span className="mr-2 text-xs text-subtle tabular-nums sm:mr-0">
        {Number.isNaN(at.getTime()) ? entry.at : `${writeDate(at, "short")}, ${writeTime(at, undefined, { seconds: true })}`}
      </span>
      <span>
        <Badge tone={TONE[entry.level]}>{t(`troubleshooting.log.levels.${entry.level}`)}</Badge>
      </span>
      <p className="mt-1 min-w-0 font-mono text-xs break-words whitespace-pre-wrap text-fg/85 sm:mt-0">{entry.message}</p>
    </li>
  );
}

function DebugSwitch({ debug }: { debug: DebugLog }) {
  const { t } = useTranslation("settings");
  const toast = useToast();
  const set = useSetDebugLog();
  const now = useNow();
  const on = debug.until != null && debug.until > now;
  return (
    <div className="flex items-start justify-between gap-4 rounded-lg border border-border bg-surface px-4 py-3">
      <div>
        <p className="text-sm font-medium">{t("troubleshooting.log.debug")}</p>
        <p className="text-xs text-subtle">
          {!debug.available
            ? t("troubleshooting.log.noFile")
            : on
              ? t("troubleshooting.log.debugUntil", { time: writeTime(new Date((debug.until ?? 0) * 1000)) })
              : t("troubleshooting.log.debugHint")}
        </p>
      </div>
      <Toggle
        checked={on}
        disabled={!debug.available || set.isPending}
        onChange={(v) => set.mutate(v, { onError: (e) => toast.error(errorMessage(e)) })}
        label={t("troubleshooting.log.debug")}
      />
    </div>
  );
}

/** The server's log, newest first, read a page at a time. */
export function LogSection() {
  const { t } = useTranslation(["settings", "common"]);
  const [level, setLevel] = useState<(typeof LEVELS)[number]>("");
  const [typed, setTyped] = useState("");
  const search = useDebouncedValue(typed.trim(), 400);
  const log = useLog({ level, search });

  const pages = log.data?.pages ?? [];
  // A page that couldn't go on is the newest again: those before it show twice.
  const from = Math.max(0, pages.map((page) => page.restarted).lastIndexOf(true));
  const entries = pages.slice(from).flatMap((page) => page.entries);
  const latest = pages.at(-1);

  return (
    <section className="space-y-3">
      <SectionTitle
        action={
          <Button
            size="sm"
            icon={<RefreshCw className="size-4" />}
            loading={log.isFetching && !log.isFetchingNextPage && !log.isPending}
            onClick={() => void log.refresh()}
          >
            {t("common:actions.refresh")}
          </Button>
        }
      >
        <span className="flex items-center gap-2">
          <ScrollText className="size-5 text-accent" /> {t("troubleshooting.log.title")}
        </span>
      </SectionTitle>
      <div className="flex flex-wrap gap-2">
        <Select
          className="h-10"
          aria-label={t("troubleshooting.log.level")}
          value={level}
          onChange={(e) => setLevel(LEVELS.find((l) => l === e.target.value) ?? "")}
        >
          {LEVELS.map((l) => (
            <option key={l} value={l}>
              {t(`troubleshooting.log.filters.${l || "all"}`)}
            </option>
          ))}
        </Select>
        <TextInput
          type="search"
          className="w-auto min-w-48 flex-1"
          value={typed}
          maxLength={MAX_SEARCH}
          placeholder={t("troubleshooting.log.search")}
          aria-label={t("troubleshooting.log.search")}
          onChange={(e) => setTyped(e.target.value)}
        />
      </div>
      {!latest ? (
        log.isError ? (
          <LoadError error={log.error} onRetry={() => void log.refetch()} />
        ) : (
          <Skeleton className="h-64" />
        )
      ) : (
        <>
          {entries.length ? (
            // Scrolls on its own, so the keyboard has to reach it.
            <ol
              tabIndex={0}
              aria-label={t("troubleshooting.log.title")}
              className="max-h-[32rem] divide-y divide-fg/[0.07] overflow-y-auto rounded-lg border border-border bg-surface"
            >
              {entries.map((entry, i) => (
                <Entry key={`${entry.at}.${i}`} entry={entry} />
              ))}
            </ol>
          ) : (
            <Empty>
              {latest.before
                ? t("troubleshooting.log.noneYet")
                : level || search
                  ? t("troubleshooting.log.noMatch")
                  : t("troubleshooting.log.empty")}
            </Empty>
          )}
          <div className="flex flex-wrap items-center gap-3">
            {log.hasNextPage ? (
              <Button size="sm" loading={log.isFetchingNextPage} onClick={() => void log.fetchNextPage()}>
                {t("troubleshooting.log.older")}
              </Button>
            ) : null}
            <span role="status" className="text-xs text-subtle">
              {entries.length ? t("troubleshooting.log.shown", { n: entries.length }) : ""}
            </span>
          </div>
          {log.isFetchNextPageError ? <LoadError error={log.error} onRetry={() => void log.fetchNextPage()} /> : null}
          <DebugSwitch debug={latest.debug} />
          {latest.files.length ? (
            <div className="space-y-2">
              <p className="text-xs text-subtle">{t("troubleshooting.log.downloadHint")}</p>
              <div className="flex flex-wrap gap-2">
                {latest.files.map((file) => (
                  <a key={file.index} href={`/api/system/logs/${file.index}`} download={file.name} className={buttonClass("secondary", "sm")}>
                    <Download aria-hidden className="size-4" /> {file.name}
                    <span className="text-xs text-subtle">{formatBytes(file.bytes)}</span>
                  </a>
                ))}
              </div>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}
