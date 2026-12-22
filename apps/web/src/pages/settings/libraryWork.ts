import type { LibraryWorkStatus } from "@/api/types";
import { t } from "@/i18n";
import { formatTimestamp } from "@/lib/format";

/** Why the libraries' intros, credits and previews wait, if they do. */
export function libraryWorkWaits(work: LibraryWorkStatus | null): string {
  if (!work) return "";
  switch (work.waiting) {
    case "playing":
      return t("dashboard.waits.playing", { ns: "settings" });
    case "busy":
      return t("dashboard.waits.busy", { ns: "settings" });
    case "scanning":
      return t("dashboard.waits.scanning", { ns: "settings" });
    case "hours": {
      const mode = work.mode === "auto" ? "auto" : "hours";
      return work.resumes_at
        ? t(`dashboard.waits.${mode}From`, { ns: "settings", time: formatTimestamp(work.resumes_at) })
        : t(`dashboard.waits.${mode}`, { ns: "settings" });
    }
    default:
      return "";
  }
}
