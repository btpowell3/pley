import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Trans, useTranslation } from "react-i18next";
import { Link } from "react-router";
import { ArrowRight, CircleCheck, HeartPulse, RefreshCw } from "lucide-react";
import { api, errorMessage } from "@/api/client";
import { useCheckAgain, useDiagnostics, useForgetDrive, type Check, type CheckStatus, type Diagnostics } from "@/api/troubleshooting";
import { ConfirmModal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Badge, Button, SectionTitle, Skeleton } from "@/components/ui";
import { formatAgo } from "@/lib/format";
import { useNow } from "@/lib/hooks";
import { droppedPort } from "../ProxyAddresses";
import { checkPage, checkTitle, checkWords } from "./checks";
import { LoadError } from "./shared";

const TONE = { error: "danger", warning: "warning", note: "info", unknown: "neutral" } as const satisfies Record<
  Exclude<CheckStatus, "ok">,
  string
>;

/** What only a browser can tell: a reverse proxy on the way here leaves the port out of Pley's address. */
const PORT_LEFT_OUT: Check = { id: "network", status: "warning", reason: "port_left_out", values: {}, detail: null };

function usePortLeftOut(): boolean {
  const seen = useQuery({
    queryKey: ["issuer"],
    queryFn: ({ signal }) => api.get<{ issuer: string }>("/.well-known/oauth-authorization-server", { signal }),
    retry: false,
  });
  return !!seen.data && droppedPort(window.location.origin, seen.data.issuer);
}

/** The way out for a drive that won't come back, whose titles stay as long as it is away. */
function ForgetDrive({ library, name, folder }: { library: number; name: string; folder: string }) {
  const { t } = useTranslation(["settings", "common"]);
  const toast = useToast();
  const forget = useForgetDrive();
  const [asking, setAsking] = useState(false);
  return (
    <>
      <Button size="sm" className="mt-1" onClick={() => setAsking(true)}>
        {t("troubleshooting.drive.remove")}
      </Button>
      <ConfirmModal
        open={asking}
        onClose={() => setAsking(false)}
        title={t("troubleshooting.drive.title")}
        danger
        confirmLabel={t("common:actions.remove")}
        loading={forget.isPending}
        message={
          <Trans
            t={t}
            i18nKey="troubleshooting.drive.message"
            values={{ folder, library: name }}
            components={{ folder: <strong className="break-words text-fg" /> }}
          />
        }
        onConfirm={() =>
          forget.mutate(
            { library, folder },
            {
              onSuccess: () => {
                toast.success(t("troubleshooting.drive.removing", { folder }));
                setAsking(false);
              },
              onError: (e) => toast.error(errorMessage(e)),
            },
          )
        }
      />
    </>
  );
}

function CheckRow({ check, found }: { check: Check; found: Diagnostics }) {
  const { t } = useTranslation("settings");
  const page = check.status === "ok" ? undefined : checkPage(check);
  const { library_id: library, library: name, folder } = check.values;
  return (
    <li className="flex flex-col gap-1.5 px-4 py-3 sm:flex-row sm:gap-4">
      <div className="flex shrink-0 items-start gap-2 sm:w-60 sm:flex-row-reverse sm:justify-end">
        <span className="text-sm font-medium">{checkTitle(check)}</span>
        {check.status === "ok" ? null : (
          <Badge tone={TONE[check.status]} className="shrink-0">
            {t(`troubleshooting.statuses.${check.status}`)}
          </Badge>
        )}
      </div>
      <div className="min-w-0 flex-1 space-y-1 text-sm">
        <p className="break-words text-fg/85">{checkWords(check, found)}</p>
        {check.detail ? <p className="font-mono text-xs break-words whitespace-pre-line text-subtle">{check.detail}</p> : null}
        {library === undefined ? null : <ForgetDrive library={Number(library)} name={String(name)} folder={String(folder)} />}
      </div>
      {page ? (
        <Link to={`/settings/${page}`} className="flex shrink-0 items-center gap-1 self-start text-sm font-medium text-accent hover:underline">
          {t(`layout.nav.${page}`)}
          <ArrowRight aria-hidden className="size-3.5" />
        </Link>
      ) : null}
    </li>
  );
}

function Checks({ found }: { found: Diagnostics }) {
  const { t } = useTranslation("settings");
  useNow();
  const checks = usePortLeftOut() ? [...found.checks.filter((c) => c.id !== "network" || c.status !== "ok"), PORT_LEFT_OUT] : found.checks;
  const wrong = checks.filter((check) => check.status !== "ok");
  const fine = checks.filter((check) => check.status === "ok");
  const list = (some: Check[]) => (
    <ul className="divide-y divide-fg/[0.07]">
      {some.map((check, i) => (
        <CheckRow key={`${check.id}.${check.reason}.${i}`} check={check} found={found} />
      ))}
    </ul>
  );
  return (
    <>
      <div className="overflow-hidden rounded-lg border border-border bg-surface">
        {wrong.some((check) => check.status === "error" || check.status === "warning") ? null : (
          <p className="flex items-center gap-2 px-4 py-3 text-sm font-medium">
            <CircleCheck aria-hidden className="size-4 text-success" /> {t("troubleshooting.health.noProblems")}
          </p>
        )}
        {wrong.length ? <div className="border-t border-fg/[0.07] first:border-t-0">{list(wrong)}</div> : null}
        {fine.length ? (
          <details className="border-t border-fg/[0.07]">
            <summary className="cursor-pointer px-4 py-3 text-sm text-muted hover:text-fg">
              {t("troubleshooting.health.fine", { n: fine.length })}
            </summary>
            <div className="border-t border-fg/[0.07]">{list(fine)}</div>
          </details>
        ) : null}
      </div>
      <p className="mt-2 text-xs text-subtle">
        {t("troubleshooting.health.checked", { when: formatAgo(found.checked_at) })}
        {found.folders_checked ? null : <> {t("troubleshooting.health.foldersHint")}</>}
      </p>
    </>
  );
}

/** What is wrong with the server, the worst first. Only Check again looks into the library folders, whose drives may sleep. */
export function HealthSection() {
  const { t } = useTranslation("settings");
  const toast = useToast();
  const diagnostics = useDiagnostics();
  const again = useCheckAgain();
  return (
    <section>
      <SectionTitle
        action={
          <Button
            size="sm"
            icon={<RefreshCw className="size-4" />}
            loading={again.isPending}
            onClick={() => again.mutate(undefined, { onError: (e) => toast.error(errorMessage(e)) })}
          >
            {t("troubleshooting.health.again")}
          </Button>
        }
      >
        <span className="flex items-center gap-2">
          <HeartPulse className="size-5 text-accent" /> {t("troubleshooting.health.title")}
        </span>
      </SectionTitle>
      {diagnostics.data ? (
        <Checks found={diagnostics.data} />
      ) : diagnostics.isError ? (
        <LoadError error={diagnostics.error} onRetry={() => void diagnostics.refetch()} />
      ) : (
        <Skeleton className="h-40" />
      )}
    </section>
  );
}
