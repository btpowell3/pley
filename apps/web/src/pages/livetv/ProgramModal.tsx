import { useNavigate } from "react-router";
import { CircleDot, Play, Radio, Repeat, Star, TriangleAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  programProgress,
  recordingError,
  recordingOf,
  ruleOf,
  useAddRule,
  useDeleteRecording,
  useLiveSummary,
  useRecord,
  useRecordingRules,
  useRecordings,
  useSetFavorite,
  type Channel,
  type LiveCategory,
  type Program,
} from "@/api/livetv";
import { Modal } from "@/components/Modal";
import { PlayOn } from "@/components/PlayOn";
import { useToast } from "@/components/Toast";
import { Badge, Button, ProgressBar } from "@/components/ui";
import { sizedImage } from "@/lib/images";
import { ChannelLogo, formatGuideDay, formatSpan, liveUrl, timeLeft, useNow } from "./common";
import { StopSeries } from "./StopSeries";
import { WhyNotRecord } from "./WhyNotRecord";

/** A program's details, with what can be done with its channel. */
export function ProgramModal({
  channel,
  program,
  category,
  onClose,
}: {
  channel: Channel | null;
  program: Program | null;
  /** Where the channel was chosen: channel up and down stay there. */
  category?: LiveCategory;
  onClose: () => void;
}) {
  const { t } = useTranslation("livetv");
  const navigate = useNavigate();
  const now = useNow(10_000);
  const favorite = useSetFavorite();
  if (!channel || !program) return null;
  const airing = program.start <= now && program.stop > now;
  const ended = program.stop <= now;
  const episode =
    program.season != null && program.episode != null
      ? t("program.episode", { season: program.season, episode: program.episode })
      : program.episode != null
        ? t("program.episodeOnly", { episode: program.episode })
        : null;
  const image = sizedImage(program.image, 640);
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={
        <span className="flex items-center gap-3">
          <ChannelLogo channel={channel} width={48} showName={false} className="h-8 w-12 shrink-0 rounded bg-surface-3" />
          <span className="min-w-0 truncate">
            {channel.number ? <span className="mr-1.5 tabular-nums text-subtle">{channel.number}</span> : null}
            {channel.name}
          </span>
        </span>
      }
      footer={
        <>
          <Button
            variant="ghost"
            icon={<Star className={channel.favorite ? "size-4 fill-current text-accent" : "size-4"} />}
            onClick={() => favorite.mutate({ id: channel.id, favorite: !channel.favorite })}
          >
            {channel.favorite ? t("favourites.favourite") : t("favourites.add")}
          </Button>
          {/* Its menu opens above the footer; once a device took the channel, the dialog makes way for the remote. */}
          <PlayOn
            kind="live"
            label={t("watchOn")}
            size="md"
            placement="above"
            align="right"
            cast={() => ({ channel_id: channel.id })}
            onCast={onClose}
          />
          <Button variant="primary" icon={<Play className="size-4 fill-current" />} onClick={() => void navigate(liveUrl(channel, category))}>
            {airing ? t("program.watchNow") : t("program.watchChannel")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5 sm:flex-row">
        {image ? (
          <img src={image} alt="" className="aspect-video w-full shrink-0 rounded-md bg-surface-2 object-cover sm:w-56" />
        ) : null}
        <div className="min-w-0 flex-1">
          <h3 className="text-xl font-bold leading-tight tracking-tight [text-wrap:balance]">{program.title}</h3>
          {program.subtitle || episode ? (
            <p className="mt-1 text-sm text-muted">
              {[episode, program.subtitle].filter(Boolean).join(" · ")}
            </p>
          ) : null}
          <div className="mt-3 flex flex-wrap items-center gap-1.5 text-sm text-muted">
            <span className="tabular-nums">
              {formatGuideDay(program.start, now)} · {formatSpan(program)}
            </span>
            {airing ? (
              <Badge tone="danger" className="ml-1">
                <Radio className="size-3" /> {t("program.onNow")}
              </Badge>
            ) : null}
            {program.is_live ? <Badge tone="danger">{t("live")}</Badge> : null}
            {program.is_new ? <Badge tone="accent">{t("new")}</Badge> : null}
            {program.rating ? <Badge>{program.rating}</Badge> : null}
          </div>
          {airing ? (
            <div className="mt-3 flex items-center gap-3">
              <ProgressBar value={programProgress(program, now)} className="h-1.5" />
              <span className="shrink-0 text-xs text-subtle">{timeLeft(program, now)}</span>
            </div>
          ) : null}
          {program.description ? (
            <p className="mt-4 whitespace-pre-line text-sm leading-relaxed text-fg/90">{program.description}</p>
          ) : (
            <p className="mt-4 text-sm text-subtle">{t("program.noDescription")}</p>
          )}
          {program.categories.length ? (
            <div className="mt-4 flex flex-wrap gap-1.5">
              {program.categories.map((c) => (
                <span key={c} className="rounded-full border border-border px-2.5 py-0.5 text-xs text-muted">
                  {c}
                </span>
              ))}
            </div>
          ) : null}
          {ended ? <p className="mt-4 text-xs text-subtle">{t("program.ended")}</p> : <RecordButtons channel={channel} program={program} />}
        </div>
      </div>
    </Modal>
  );
}

/** Recording the program, or its series, for those who may record; why not, for those who can't. */
function RecordButtons({ channel, program }: { channel: Channel; program: Program }) {
  const { t } = useTranslation("livetv");
  const toast = useToast();
  const summary = useLiveSummary().data;
  const canRecord = summary?.can_record ?? false;
  const recordings = useRecordings(canRecord);
  const rules = useRecordingRules(canRecord);
  const sayError = (err: unknown) => toast.error(recordingError(err));
  const record = useRecord(sayError);
  const cancel = useDeleteRecording(sayError);
  const addRule = useAddRule(sayError);
  if (!canRecord) return <WhyNotRecord why={summary?.why_not_record ?? null} className="mt-5 text-xs text-subtle" />;
  const recording = recordingOf(recordings.data, channel.id, program.start);
  const rule = ruleOf(rules.data, program.title, channel.id);
  const state = recording
    ? recording.state === "recording"
      ? recording.waiting
        ? "waiting"
        : "recording"
      : recording.conflict
        ? "conflict"
        : "scheduled"
    : // As the guide had it when the dialog opened: only until the recordings are here.
      recordings.data
      ? null
      : program.recording;
  const held = state === "conflict" || state === "waiting";
  return (
    <div className="mt-5 space-y-2">
      {state ? (
        <p className="flex items-center gap-1.5 text-sm">
          {held ? <TriangleAlert className="size-4 text-warning" /> : <CircleDot className="size-4 text-danger" />}
          <span className={held ? "text-warning" : "text-fg"}>{t(`recordings.marks.${state}`)}</span>
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        {recording ? (
          <Button variant="outline" size="sm" icon={<CircleDot className="size-4" />} loading={cancel.isPending} onClick={() => cancel.mutate({ id: recording.id, state: recording.state })}>
            {recording.state === "recording" ? t("recordings.stopRecording") : t("recordings.cancelRecording")}
          </Button>
        ) : (
          <Button
            variant="outline"
            size="sm"
            icon={<CircleDot className="size-4 text-danger" />}
            loading={record.isPending}
            onClick={() => record.mutate({ channel_id: channel.id, start: program.start })}
          >
            {t("recordings.record")}
          </Button>
        )}
        {rule ? (
          <StopSeries rule={rule} variant="outline" icon={<Repeat className="size-4" />} />
        ) : (
          <Button
            variant="outline"
            size="sm"
            icon={<Repeat className="size-4" />}
            loading={addRule.isPending}
            onClick={() => addRule.mutate({ title: program.title, channel_id: channel.id })}
          >
            {t("recordings.recordSeries")}
          </Button>
        )}
      </div>
      {rule ? <p className="text-xs text-subtle">{rule.new_only ? t("recordings.seriesNewOnly") : t("recordings.seriesAll")}</p> : null}
    </div>
  );
}
