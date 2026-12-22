import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Copy, Download } from "lucide-react";
import { useReport } from "@/api/troubleshooting";
import { Modal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Button, Field, Skeleton, Toggle } from "@/components/ui";
import { versionLabel, WEB_COMMIT, WEB_VERSION } from "@/lib/build";
import { videoCaps } from "@/lib/caps";
import { copyText } from "@/lib/clipboard";
import { appShell } from "@/lib/shell";
import { downloadText } from "@/lib/twoStep";
import { LoadError } from "./shared";

/** This web app and its browser, in English as the server's part of the report is. */
export function browserReport(): string {
  const caps = videoCaps();
  const shell = { desktop: ", in the desktop app", android: ", in the Android app" };
  const app = appShell();
  const { width, height } = window.screen;
  return [
    "**This browser**",
    "",
    `- Web app ${versionLabel(WEB_VERSION, WEB_COMMIT)}${app ? shell[app] : ""}`,
    `- ${navigator.userAgent}`,
    `- Screen ${width}×${height}${caps.hdr ? ", HDR" : ""}`,
    `- Plays ${[caps.containers, caps.video_codecs, caps.audio_codecs].map((names) => names.join(", ")).join("; ")}`,
    "",
  ].join("\n");
}

/** This server in a page of Markdown to give someone who can help: what it says is shown before it is shared. */
export function ReportModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation(["settings", "common"]);
  const toast = useToast();
  const [withLog, setWithLog] = useState(false);
  const [happened, setHappened] = useState("");
  const report = useReport(withLog, open);
  const words = happened.trim();
  const text = report.data ? [words && `${words}\n`, report.data.text.trimEnd() + "\n", browserReport()].filter(Boolean).join("\n") : null;

  const copy = async () => {
    if (text == null) return;
    if (await copyText(text)) toast.success(t("common:actions.copied"));
    else toast.error(t("troubleshooting.report.couldntCopy"));
  };
  return (
    <Modal
      open={open}
      onClose={onClose}
      title={t("troubleshooting.report.title")}
      size="lg"
      footer={
        <>
          <Button icon={<Download className="size-4" />} disabled={text == null} onClick={() => text != null && downloadText("pley-report.md", text)}>
            {t("common:actions.download")}
          </Button>
          <Button variant="primary" icon={<Copy className="size-4" />} disabled={text == null} onClick={() => void copy()}>
            {t("common:actions.copy")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label={t("troubleshooting.report.happened")} htmlFor="report-happened" hint={t("troubleshooting.report.happenedHint")}>
          <textarea
            id="report-happened"
            rows={3}
            value={happened}
            onChange={(e) => setHappened(e.target.value)}
            className="w-full resize-y rounded-md border border-border bg-surface-2 px-3 py-2 text-sm text-fg placeholder:text-subtle transition-colors focus:border-accent focus:outline-none"
          />
        </Field>
        <div className="flex items-start justify-between gap-4">
          <div>
            <p className="text-sm font-medium">{t("troubleshooting.report.log")}</p>
            <p className="text-xs text-subtle">{t("troubleshooting.report.logHint")}</p>
          </div>
          <Toggle checked={withLog} onChange={setWithLog} label={t("troubleshooting.report.log")} />
        </div>
        <p className="rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-sm">{t("troubleshooting.report.private")}</p>
        {text != null ? (
          <pre
            tabIndex={0}
            aria-label={t("troubleshooting.report.title")}
            className="max-h-72 overflow-y-auto rounded-md border border-border bg-surface-2 p-3 font-mono text-xs break-words whitespace-pre-wrap"
          >
            {text}
          </pre>
        ) : report.isError ? (
          <LoadError error={report.error} onRetry={() => void report.refetch()} />
        ) : (
          <Skeleton className="h-72" />
        )}
      </div>
    </Modal>
  );
}
