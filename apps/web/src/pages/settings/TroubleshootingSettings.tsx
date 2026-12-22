import { useState } from "react";
import { useTranslation } from "react-i18next";
import { FileText } from "lucide-react";
import { useDiagnostics } from "@/api/troubleshooting";
import { Button } from "@/components/ui";
import { versionLabel } from "@/lib/build";
import { formatUptime } from "@/lib/format";
import { useDocumentTitle } from "@/lib/hooks";
import { HealthSection } from "./troubleshooting/HealthSection";
import { LogSection } from "./troubleshooting/LogSection";
import { PlaysSection } from "./troubleshooting/PlaysSection";
import { ReportModal } from "./troubleshooting/ReportModal";
import { UsageSection } from "./troubleshooting/UsageSection";

/** What the server is, in a line. */
function ServerLine() {
  const { t } = useTranslation("settings");
  const server = useDiagnostics().data?.server;
  // Its room is kept while it loads.
  if (!server) return <p className="text-sm">&nbsp;</p>;
  const parts = [
    `Pley ${versionLabel(server.version, server.commit)}`,
    `${server.os} ${server.arch}`,
    server.container && t("troubleshooting.container"),
    t("troubleshooting.up", { time: formatUptime(server.uptime_secs) }),
    server.ffmpeg_version && `FFmpeg ${server.ffmpeg_version}`,
  ];
  return <p className="min-w-0 text-sm break-words text-muted">{parts.filter(Boolean).join(" · ")}</p>;
}

/**
 * Settings → Troubleshooting: what is wrong with the server, what was played
 * last, how busy it is, its log, and all of it as a report to give someone
 * who can help. Each part loads and fails on its own.
 */
export function TroubleshootingSettings() {
  const { t } = useTranslation("settings");
  useDocumentTitle(t("troubleshooting.title"));
  const [reporting, setReporting] = useState(false);
  return (
    <div className="space-y-10">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <ServerLine />
        <Button icon={<FileText className="size-4" />} onClick={() => setReporting(true)}>
          {t("troubleshooting.report.create")}
        </Button>
      </div>
      <HealthSection />
      <PlaysSection />
      <UsageSection />
      <LogSection />
      <ReportModal open={reporting} onClose={() => setReporting(false)} />
    </div>
  );
}
