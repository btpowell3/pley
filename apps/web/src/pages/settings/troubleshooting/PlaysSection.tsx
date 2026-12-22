import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { MonitorPlay } from "lucide-react";
import { useLastPlays, type Play } from "@/api/troubleshooting";
import type { PlaybackMethod } from "@/api/types";
import { Badge, Button, SectionTitle, Skeleton } from "@/components/ui";
import { currentLocale } from "@/i18n";
import { formatAgo, formatBitrate, formatTimestamp } from "@/lib/format";
import { useNow } from "@/lib/hooks";
import { itemUrl } from "@/lib/urls";
import { Empty, LoadError } from "./shared";

/** How many show before Show more. */
const SHOWN = 5;
/** An answer that took this long is worth saying. */
const SLOW_MS = 1000;

const METHOD_TONE: Record<PlaybackMethod, "success" | "info" | "accent"> = { direct: "success", remux: "info", transcode: "accent" };

const decimal = (n: number) => n.toLocaleString(currentLocale(), { maximumFractionDigits: 1 });

function PlayRow({ play }: { play: Play }) {
  const { t } = useTranslation("settings");
  const slow = play.speed != null && play.speed < 1;
  const what = [
    play.media,
    play.encoder,
    play.speed != null && t("troubleshooting.plays.speed", { speed: decimal(play.speed) }),
    play.max_bitrate != null && t("troubleshooting.plays.limit", { bitrate: formatBitrate(play.max_bitrate * 1000) }),
    play.answered_ms >= SLOW_MS && t("troubleshooting.plays.answered", { seconds: decimal(play.answered_ms / 1000) }),
  ];
  const wrong = [
    play.failure && (play.failure.code === "left" && !play.failure.message ? t("troubleshooting.plays.left") : play.failure.message),
    slow && t("troubleshooting.plays.slow"),
    play.transcode_error,
  ];
  const before = [play.after && t(`troubleshooting.plays.after.${play.after}`), play.player_error];
  return (
    <li className="space-y-1 px-4 py-3 text-sm">
      <div className="flex items-start justify-between gap-3">
        <Link to={itemUrl(play.item_id)} className="min-w-0 font-medium break-words hover:text-accent">
          {play.title ?? t("troubleshooting.plays.untitled")}
        </Link>
        {play.method ? (
          <Badge tone={METHOD_TONE[play.method]} className="shrink-0">
            {t(`dashboard.methods.${play.method}`)}
          </Badge>
        ) : (
          <Badge tone="danger" className="shrink-0">
            {t("troubleshooting.plays.failed")}
          </Badge>
        )}
      </div>
      <p className="text-xs text-muted">
        <time dateTime={new Date(play.at * 1000).toISOString()} title={formatTimestamp(play.at)}>
          {formatAgo(play.at)}
        </time>
        {[play.user, play.device, t(`dashboard.players.${play.api}`)].filter(Boolean).map((part) => ` · ${part}`)}
      </p>
      {what.some(Boolean) ? <p className="text-xs break-words text-muted">{what.filter(Boolean).join(" · ")}</p> : null}
      {play.reasons.length ? <p className="text-xs break-words text-muted">{play.reasons.join(" ")}</p> : null}
      {before.some(Boolean) ? (
        <p className="text-xs break-words text-muted">{t("troubleshooting.plays.again", { why: before.filter(Boolean).join(" · ") })}</p>
      ) : null}
      {wrong.filter(Boolean).map((text) => (
        <p key={String(text)} className="text-xs break-words text-danger">
          {text}
        </p>
      ))}
    </li>
  );
}

/** What was asked to play last, and how that went. */
export function PlaysSection() {
  const { t } = useTranslation(["settings", "common"]);
  const plays = useLastPlays();
  const [all, setAll] = useState(false);
  useNow();
  const list = plays.data ?? [];
  return (
    <section>
      <SectionTitle>
        <span className="flex items-center gap-2">
          <MonitorPlay className="size-5 text-accent" /> {t("troubleshooting.plays.title")}
        </span>
      </SectionTitle>
      {!plays.data ? (
        plays.isError ? (
          <LoadError error={plays.error} onRetry={() => void plays.refetch()} />
        ) : (
          <Skeleton className="h-28" />
        )
      ) : list.length ? (
        <>
          <ul className="divide-y divide-fg/[0.07] rounded-lg border border-border bg-surface">
            {(all ? list : list.slice(0, SHOWN)).map((play) => (
              <PlayRow key={play.id} play={play} />
            ))}
          </ul>
          {list.length > SHOWN ? (
            <Button size="sm" variant="ghost" className="mt-2" aria-expanded={all} onClick={() => setAll(!all)}>
              {all ? t("common:actions.showLess") : t("common:actions.showMore")}
            </Button>
          ) : null}
        </>
      ) : (
        <Empty>{t("troubleshooting.plays.none")}</Empty>
      )}
    </section>
  );
}
