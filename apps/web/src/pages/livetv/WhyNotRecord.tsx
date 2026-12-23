import { Link } from "react-router";
import { useTranslation } from "react-i18next";
import type { LiveSummary } from "@/api/livetv";
import { useAuth } from "@/auth";
import { cn } from "@/lib/cn";

/** Why recording isn't offered, in a line: administrators get to the settings that change it. */
export function WhyNotRecord({ why, className }: { why: LiveSummary["why_not_record"]; className?: string }) {
  const { t } = useTranslation("livetv");
  const admin = useAuth().is_admin;
  if (!why) return null;
  return (
    <p className={cn("flex flex-wrap items-center gap-x-3 gap-y-1", className)}>
      <span>{t(`recordings.whyNot.${why === "off" ? "off" : "notAllowed"}`)}</span>
      {admin && why !== "not_allowed" ? (
        <Link to="/settings/livetv?tab=recording" className="font-medium text-accent hover:underline">
          {t("recordings.settingsLink")}
        </Link>
      ) : null}
    </p>
  );
}
