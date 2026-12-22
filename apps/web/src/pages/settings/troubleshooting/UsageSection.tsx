import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { ArrowRight, Gauge } from "lucide-react";
import { useActivity, useResources, useTranscoderStatus } from "@/api/hooks";
import { useDiagnostics } from "@/api/troubleshooting";
import { SectionTitle } from "@/components/ui";
import { currentLocale } from "@/i18n";
import { formatBytes, formatPercent } from "@/lib/format";
import { libraryWorkWaits } from "../libraryWork";
import { Stat } from "../Stat";

/** Not known: never a zero, which says something. */
const UNKNOWN = "—";

/** How busy the server is, at a glance: the Dashboard has the rest. */
export function UsageSection() {
  const { t } = useTranslation("settings");
  const resources = useResources(5_000);
  const transcoder = useTranscoderStatus(10_000);
  const activity = useActivity({ poll: 15_000 });
  const disks = useDiagnostics().data?.disks ?? [];

  const now = resources.isError || !resources.data?.available ? undefined : resources.data.samples.at(-1);
  const memory = resources.data?.memory_total;
  const jobs = transcoder.isError || !transcoder.data?.available ? undefined : transcoder.data;
  const doing = activity.isError ? undefined : activity.data;
  const work = doing && [
    ...doing.scans.filter((scan) => scan.phase !== "done").map((scan) => `${t(`scanPhases.${scan.phase}`)}: ${scan.library_name}`),
    doing.seasons_pending ? `${t("dashboard.findingMarkers")}: ${t("dashboard.seasonsLeft", { count: doing.seasons_pending })}` : "",
    doing.previews_pending ? `${t("dashboard.makingPreviews")}: ${t("dashboard.filesLeft", { count: doing.previews_pending })}` : "",
  ].filter(Boolean);

  return (
    <section>
      <SectionTitle
        action={
          <Link to="/settings/dashboard" className="flex items-center gap-1 text-sm font-medium text-accent hover:underline">
            {t("layout.nav.dashboard")}
            <ArrowRight aria-hidden className="size-3.5" />
          </Link>
        }
      >
        <span className="flex items-center gap-2">
          <Gauge className="size-5 text-accent" /> {t("troubleshooting.usage.title")}
        </span>
      </SectionTitle>
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-3">
        <Stat label={t("resources.cpu")} value={now ? formatPercent(now.cpu) : UNKNOWN} sub={now && `Pley ${formatPercent(now.pley_cpu)}`} />
        <Stat
          label={t("resources.memory")}
          value={now && memory ? formatPercent((now.memory / memory) * 100) : UNKNOWN}
          sub={now && `Pley ${formatBytes(now.pley_memory)}`}
        />
        <Stat label={t("dashboard.nowPlaying")} value={doing ? doing.sessions.length.toLocaleString(currentLocale()) : UNKNOWN} />
        <Stat
          label={t("dashboard.live.runningJobs")}
          value={jobs ? `${jobs.running_processes} / ${jobs.max_jobs}` : UNKNOWN}
          sub={jobs && `${t("dashboard.live.hwSessions")}: ${jobs.hw_processes} / ${jobs.max_hw_jobs}`}
        />
        {disks.map((disk) => (
          <Stat
            key={disk.place}
            label={t(`troubleshooting.usage.${disk.place}`)}
            value={formatBytes(disk.free)}
            sub={t("troubleshooting.usage.free", { total: formatBytes(disk.total) })}
          />
        ))}
      </div>
      {work?.length ? (
        <p className="mt-3 text-sm text-muted">{[...work, libraryWorkWaits(doing?.library_work ?? null)].filter(Boolean).join(" · ")}</p>
      ) : null}
    </section>
  );
}
