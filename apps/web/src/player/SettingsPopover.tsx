import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Check, ChevronLeft, ChevronRight, Minus, Plus, Search, Settings2, Trash2, Upload } from "lucide-react";
import { SUBTITLE_FILE_MAX, SUBTITLE_FILE_TYPES } from "@/api/subtitles";
import type { MediaStream } from "@/api/types";
import { cn } from "@/lib/cn";
import { streamLabel } from "@/lib/format";
import { useDismiss } from "@/lib/hooks";
import { AddSubtitleFile, FindSubtitles, subtitleSearchUnavailable, type SubtitleSources } from "./FindSubtitles";
import { AUTO, ORIGINAL, qualityLabel, type QualityOption } from "./quality";
import { SPEEDS, speedLabel } from "./speed";
import { SubtitlePreview, SubtitleStyleChoices } from "./SubtitleStyle";
import { clampSubtitleOffset, formatSubtitleOffset, SUBTITLE_OFFSET_MAX, SUBTITLE_OFFSET_STEP, type SubtitleStyle } from "./subtitles";

/** The menu's panels; each but the first is titled `settings.panel.<panel>`. */
type Panel = "root" | "quality" | "audio" | "subtitles" | "find" | "upload" | "style" | "speed" | "details";

/** The least space between the style's view and the screen's sides (px; in `STYLE_VIEW`'s width too). */
const EDGE = 8;

/**
 * The style's view in the menu: as wide for the player's height as its
 * sample needs (the subtitles' sizes are shares of that height), so the line
 * breaks in the same places in a window and on a big screen, the longest
 * words whole. All its choices stay in view: the preview gives way, and
 * stands beside them where the screen is short. It lets nothing through: the
 * subtitles behind it would show among its choices.
 */
const STYLE_VIEW =
  "flex max-h-[min(calc(100dvh-8rem),56rem)] w-[min(clamp(32rem,66cqh,50rem),calc(100vw-16px))] flex-col bg-black short:max-h-[calc(100dvh-5.25rem)] short:w-[min(54rem,calc(100vw-16px))]";

function GroupLabel({ children }: { children: ReactNode }) {
  return <div className="px-4 pb-1 pt-2 text-xs font-medium text-white/50">{children}</div>;
}

function Option({
  selected,
  onClick,
  hint,
  children,
}: {
  selected: boolean;
  onClick: () => void;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      role="menuitemradio"
      aria-checked={selected}
      onClick={onClick}
      className="flex w-full items-center gap-2.5 px-4 py-2 text-left text-sm transition-colors hover:bg-white/10"
    >
      <Check className={cn("size-4 shrink-0 text-accent", !selected && "invisible")} />
      <span className="min-w-0 flex-1">
        <span className="block truncate">{children}</span>
        {hint ? <span className="block truncate text-xs text-white/50">{hint}</span> : null}
      </span>
    </button>
  );
}

/** A row that does something rather than choose: find subtitles, add a file. */
function Action({ icon, hint, onClick, children }: { icon: ReactNode; hint?: string; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onClick}
      className="flex w-full items-center gap-2.5 px-4 py-2 text-left text-sm transition-colors hover:bg-white/10"
    >
      <span className="flex size-4 shrink-0 items-center justify-center text-white/70">{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate">{children}</span>
        {hint ? <span className="block truncate text-xs text-white/50">{hint}</span> : null}
      </span>
    </button>
  );
}

/**
 * A row that opens a panel (`opens`, which focus comes back to from it).
 * `extra`: said after the value, never cut off ("+0.5 s").
 */
function Nav({ label, value, extra, opens, onClick }: { label: string; value?: string; extra?: string; opens?: Panel; onClick: () => void }) {
  return (
    <button
      type="button"
      data-panel={opens}
      onClick={onClick}
      className="flex w-full items-center gap-3 px-4 py-2.5 text-left text-sm transition-colors hover:bg-white/10"
    >
      <span className="flex-1">{label}</span>
      <span className="flex min-w-0 max-w-44 items-center gap-1.5 text-white/60">
        <span className="truncate">{value}</span>
        {extra ? <span className="shrink-0 tabular-nums text-accent">{extra}</span> : null}
      </span>
      <ChevronRight className="size-4 shrink-0 text-white/50" />
    </button>
  );
}

function StepButton({ label, disabled, onClick, children }: { label: string; disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className="flex size-8 shrink-0 items-center justify-center rounded-full bg-white/10 transition-colors hover:bg-white/20 disabled:opacity-40"
    >
      {children}
    </button>
  );
}

/** Moves subtitles (text, and pictures the player draws) earlier or later, 0.1 s at a time. */
function SubtitleSync({ offset, onChange }: { offset: number; onChange: (offset: number) => void }) {
  const { t } = useTranslation(["player", "common"]);
  const step = (by: number) => onChange(clampSubtitleOffset(offset + by));
  return (
    <>
      <GroupLabel>{t("settings.timing")}</GroupLabel>
      <div className="flex items-center gap-2 px-4 py-1.5">
        <StepButton label={t("settings.earlier")} disabled={offset <= -SUBTITLE_OFFSET_MAX} onClick={() => step(-SUBTITLE_OFFSET_STEP)}>
          <Minus className="size-4" />
        </StepButton>
        <span className="min-w-16 flex-1 text-center text-sm tabular-nums" aria-live="polite" data-testid="subtitle-offset">
          {formatSubtitleOffset(offset)}
        </span>
        <StepButton label={t("settings.later")} disabled={offset >= SUBTITLE_OFFSET_MAX} onClick={() => step(SUBTITLE_OFFSET_STEP)}>
          <Plus className="size-4" />
        </StepButton>
        <button
          type="button"
          disabled={offset === 0}
          onClick={() => onChange(0)}
          className="ml-1 h-8 rounded-md px-2.5 text-xs font-semibold transition-colors hover:bg-white/10 disabled:opacity-40"
        >
          {t("common:actions.reset")}
        </button>
      </div>
    </>
  );
}

export interface SettingsPopoverProps {
  open: boolean;
  setOpen: (open: boolean) => void;
  /** How the video plays now ([`PlaybackDetails`]), in its own panel at the bottom of the menu. */
  details?: ReactNode;
  /** The qualities offered for this file, the original first. */
  qualities: QualityOption[];
  quality: string;
  /** What the original is ("1080p · 8.2 Mbps"). */
  originalHint: string | null;
  /** While Automatic plays: what it plays now ("Original", "8 Mbps 1080p"). */
  autoNow?: string | null;
  /** Why Automatic plays lower, when it does ("Lowered for your connection"). */
  autoWhy?: string | null;
  onQuality: (id: string) => void;
  audioStreams: MediaStream[];
  audioIndex: number | null;
  onAudio: (index: number) => void;
  subtitleStreams: MediaStream[];
  subtitleIndex: number | null;
  onSubtitle: (index: number | null) => void;
  /** How text subtitles look on this device: offered while the subtitles chosen are text. */
  subtitleStyle: SubtitleStyle;
  onSubtitleStyle: (style: SubtitleStyle) => void;
  /** The video, whose frame the style's preview is drawn over. */
  previewFrame?: () => HTMLVideoElement | null;
  /** Seconds subtitles are moved by (positive: later), for this file. */
  subtitleOffset: number;
  onSubtitleOffset: (offset: number) => void;
  /** Picture subtitles are drawn by the player (not burned into the video): they move too. */
  picturesMovable?: boolean;
  /** Finding subtitles and adding files, when the player offers it. */
  subtitleSources?: SubtitleSources | null;
  /** Whether this profile may delete an added track (an administrator, or whoever added it). */
  canDeleteSubtitle?: (stream: MediaStream) => boolean;
  onDeleteSubtitle?: (index: number) => void;
  /** Says why a subtitle file picked can't be added (too big). */
  onSubtitleFileRefused?: (message: string) => void;
  /** How fast it plays (1: normal), for this title. */
  speed: number;
  onSpeed: (speed: number) => void;
}

export function SettingsPopover(props: SettingsPopoverProps) {
  const { t } = useTranslation(["player", "common"]);
  const { open, setOpen, details, qualities, quality, originalHint, autoNow, autoWhy, onQuality } = props;
  const { audioStreams, audioIndex, onAudio, subtitleStreams, subtitleIndex, onSubtitle } = props;
  const { subtitleStyle, onSubtitleStyle, previewFrame, subtitleOffset, onSubtitleOffset, picturesMovable, speed, onSpeed } = props;
  const { subtitleSources: sources, canDeleteSubtitle, onDeleteSubtitle, onSubtitleFileRefused } = props;
  const [panel, setPanel] = useState<Panel>("root");
  const [subtitleFile, setSubtitleFile] = useState<File | null>(null);
  /** The added track whose deletion is being confirmed. */
  const [deleting, setDeleting] = useState<number | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const ref = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  useDismiss(ref, open, () => {
    setOpen(false);
    setPanel("root");
  });

  const currentAudio = audioStreams.find((s) => s.index === audioIndex) ?? audioStreams.find((s) => s.default) ?? audioStreams[0];
  const currentSub = subtitleStreams.find((s) => s.index === subtitleIndex);
  // Picture subtitles burned into the video can't be moved; drawn by the player, they can.
  const movableSub = currentSub && (currentSub.text_based !== false || picturesMovable) ? currentSub : undefined;
  // The style is for text: pictures keep their own look, and subtitles off have none.
  const styled = !!currentSub && currentSub.text_based !== false;
  // The style goes back to the subtitles while it doesn't apply (C turned them off).
  const view = panel === "style" && !styled ? "subtitles" : panel;
  // The row pressed to change panels is gone: focus goes to the new panel's
  // first row (Back), or, coming back, to the row that opened the panel left.
  const shown = useRef(view);
  useLayoutEffect(() => {
    const left = shown.current;
    shown.current = view;
    const list = menu.current;
    if (left === view || !list) return;
    const focused = document.activeElement;
    if (focused && focused !== document.body && !list.contains(focused)) return;
    (list.querySelector<HTMLElement>(`[data-panel="${left}"]`) ?? list.querySelector<HTMLElement>("button"))?.focus();
  }, [view]);
  // The style is wider (STYLE_VIEW). It ends at the button as the menu does;
  // where that leaves too little room (a phone), it moves over, as far from
  // one side of the screen as from the other.
  const wide = view === "style";
  useLayoutEffect(() => {
    const list = menu.current;
    const anchor = ref.current;
    if (!wide || !list || !anchor) return;
    const fit = () => {
      const past = list.offsetWidth + EDGE - anchor.getBoundingClientRect().right;
      list.style.right = `${-Math.max(0, past)}px`;
    };
    fit();
    window.addEventListener("resize", fit);
    return () => {
      window.removeEventListener("resize", fit);
      list.style.right = "";
    };
  }, [wide]);
  const original = qualityLabel(ORIGINAL);
  const picked = qualities.find((q) => q.id === quality);
  const qualityValue =
    quality === "auto" ? `${qualityLabel(AUTO)} · ${autoNow ?? original}` : picked ? qualityLabel(picked) : original;
  const qualityHint = (id: string): string | undefined => {
    if (id === "original") return originalHint ?? undefined;
    if (id === "auto") {
      return quality === "auto" && autoNow
        ? [t("settings.automaticNow", { quality: autoNow }), autoWhy].filter(Boolean).join(" · ")
        : t("settings.automaticHint");
    }
    return undefined;
  };

  const close = () => {
    setOpen(false);
    setPanel("root");
    setDeleting(null);
  };
  // Search the server can't do: not offered where it never will, said for an administrator who can set it up.
  const searchUnavailable = subtitleSearchUnavailable();
  const showFind = !!sources && searchUnavailable !== "older" && (searchUnavailable !== "setup" || sources.isAdmin);
  const pickFile = (file: File | undefined) => {
    if (!file) return;
    if (file.size > SUBTITLE_FILE_MAX) {
      onSubtitleFileRefused?.(t("settings.fileTooBig"));
      return;
    }
    setSubtitleFile(file);
    setPanel("upload");
  };

  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        aria-label={t("settings.label")}
        aria-expanded={open}
        onClick={() => {
          setOpen(!open);
          setPanel("root");
        }}
        className={cn(
          "flex size-10 items-center justify-center rounded-full text-white/90 transition hover:bg-white/15 hover:text-white",
          open && "bg-white/15",
        )}
      >
        <Settings2 className={cn("size-5 transition-transform duration-300", open && "rotate-45")} />
      </button>
      {open ? (
        <div
          ref={menu}
          role="menu"
          className={cn(
            "absolute bottom-full right-0 mb-3 animate-pop-in overflow-y-auto rounded-xl border border-white/10 py-2 text-white shadow-2xl",
            wide ? STYLE_VIEW : "max-h-[60vh] w-80 bg-black/90",
          )}
        >
          {view === "root" ? (
            <>
              <Nav label={t("settings.panel.quality")} value={qualityValue} opens="quality" onClick={() => setPanel("quality")} />
              {audioStreams.length > 1 ? (
                <Nav
                  label={t("settings.panel.audio")}
                  value={currentAudio ? streamLabel(currentAudio) : t("settings.defaultAudio")}
                  opens="audio"
                  onClick={() => setPanel("audio")}
                />
              ) : null}
              <Nav
                label={t("settings.panel.subtitles")}
                value={currentSub ? streamLabel(currentSub) : subtitleStreams.length ? t("settings.subtitlesOff") : t("common:states.none")}
                extra={movableSub && subtitleOffset !== 0 ? formatSubtitleOffset(subtitleOffset) : undefined}
                opens="subtitles"
                onClick={() => setPanel("subtitles")}
              />
              <Nav label={t("settings.panel.speed")} value={speedLabel(speed)} opens="speed" onClick={() => setPanel("speed")} />
              {details ? (
                <>
                  <div className="my-1 h-px bg-white/10" />
                  <Nav label={t("settings.panel.details")} opens="details" onClick={() => setPanel("details")} />
                </>
              ) : null}
            </>
          ) : (
            <>
              <button
                type="button"
                onClick={() => setPanel(view === "find" || view === "upload" || view === "style" ? "subtitles" : "root")}
                className="flex w-full shrink-0 items-center gap-2 px-3 py-2 text-sm font-semibold transition-colors hover:bg-white/10"
              >
                <ChevronLeft className="size-4" />
                {t(`settings.panel.${view}`)}
              </button>
              <div className="my-1 h-px shrink-0 bg-white/10" />
              {panel === "quality"
                ? qualities.map((q) => (
                    <Option
                      key={q.id}
                      selected={q.id === quality}
                      hint={qualityHint(q.id)}
                      onClick={() => {
                        onQuality(q.id);
                        close();
                      }}
                    >
                      {qualityLabel(q)}
                    </Option>
                  ))
                : null}
              {panel === "audio"
                ? audioStreams.map((s) => (
                    <Option
                      key={s.index}
                      selected={s.index === currentAudio?.index}
                      onClick={() => {
                        onAudio(s.index);
                        close();
                      }}
                    >
                      {streamLabel(s)}
                    </Option>
                  ))
                : null}
              {view === "style" ? (
                <div className="flex min-h-0 flex-col gap-4 px-3 pb-1.5 pt-1 short:flex-row">
                  <SubtitlePreview style={subtitleStyle} frame={previewFrame} className="min-h-32 shrink short:w-0 short:grow" />
                  <SubtitleStyleChoices style={subtitleStyle} onChange={onSubtitleStyle} tone="player" className="shrink-0 short:w-[27rem]" />
                </div>
              ) : null}
              {panel === "details" ? details : null}
              {panel === "find" && sources ? <FindSubtitles sources={sources} onDone={close} /> : null}
              {panel === "upload" && sources && subtitleFile ? <AddSubtitleFile sources={sources} file={subtitleFile} onDone={close} /> : null}
              {panel === "speed"
                ? SPEEDS.map((s) => (
                    <Option
                      key={s}
                      selected={s === speed}
                      onClick={() => {
                        onSpeed(s);
                        close();
                      }}
                    >
                      {speedLabel(s)}
                    </Option>
                  ))
                : null}
              {view === "subtitles" ? (
                <>
                  {/* Timing and style first, then the tracks: what is tuned while watching sits where the menu opens. */}
                  {movableSub ? <SubtitleSync offset={subtitleOffset} onChange={onSubtitleOffset} /> : null}
                  {styled ? (
                    <Nav
                      label={t("settings.panel.style")}
                      value={t(`settings.sizes.${subtitleStyle.size}`)}
                      opens="style"
                      onClick={() => setPanel("style")}
                    />
                  ) : null}
                  {movableSub || styled ? <div className="my-1 h-px bg-white/10" /> : null}
                  <Option
                    selected={subtitleIndex == null}
                    onClick={() => {
                      onSubtitle(null);
                      close();
                    }}
                  >
                    {t("settings.subtitlesOff")}
                  </Option>
                  {subtitleStreams.map((s) => {
                    const option = (
                      <Option
                        key={s.index}
                        selected={s.index === subtitleIndex}
                        hint={s.added ? t("settings.added") : undefined}
                        onClick={() => {
                          onSubtitle(s.index);
                          close();
                        }}
                      >
                        {streamLabel(s)}
                      </Option>
                    );
                    if (!s.added || !onDeleteSubtitle || !canDeleteSubtitle?.(s)) return option;
                    if (deleting === s.index) {
                      return (
                        <div
                          key={s.index}
                          className="flex items-center gap-2 px-4 py-2 text-sm"
                          role="group"
                          aria-label={t("settings.deleteTrack", { track: streamLabel(s) })}
                        >
                          <span className="min-w-0 flex-1 truncate">{t("settings.deleteForEveryone")}</span>
                          <button
                            type="button"
                            onClick={() => {
                              setDeleting(null);
                              onDeleteSubtitle(s.index);
                            }}
                            className="h-7 rounded-md bg-danger px-2.5 text-xs font-semibold text-danger-fg transition-opacity hover:opacity-90"
                          >
                            {t("common:actions.delete")}
                          </button>
                          <button type="button" onClick={() => setDeleting(null)} className="h-7 rounded-md px-2.5 text-xs font-semibold hover:bg-white/10">
                            {t("settings.keep")}
                          </button>
                        </div>
                      );
                    }
                    return (
                      <div key={s.index} className="flex items-center pr-2">
                        <div className="min-w-0 flex-1">{option}</div>
                        <button
                          type="button"
                          aria-label={t("settings.deleteTrack", { track: streamLabel(s) })}
                          title={t("settings.deleteSubtitles")}
                          onClick={() => setDeleting(s.index)}
                          className="flex size-8 shrink-0 items-center justify-center rounded-full text-white/60 transition-colors hover:bg-white/10 hover:text-white"
                        >
                          <Trash2 className="size-4" />
                        </button>
                      </div>
                    );
                  })}
                  {sources ? (
                    <>
                      <div className="my-1 h-px bg-white/10" />
                      {showFind ? (
                        <Action
                          icon={<Search className="size-4" />}
                          hint={searchUnavailable === "setup" ? t("settings.searchNotSetUp") : undefined}
                          onClick={() => setPanel("find")}
                        >
                          {t("settings.findSubtitles")}
                        </Action>
                      ) : null}
                      <Action icon={<Upload className="size-4" />} onClick={() => fileInput.current?.click()}>
                        {t("settings.addSubtitleFile")}
                      </Action>
                      <input
                        ref={fileInput}
                        type="file"
                        accept={SUBTITLE_FILE_TYPES.join(",")}
                        className="hidden"
                        data-testid="subtitle-file"
                        onChange={(e) => {
                          pickFile(e.target.files?.[0]);
                          e.target.value = "";
                        }}
                      />
                    </>
                  ) : null}
                </>
              ) : null}
            </>
          )}
        </div>
      ) : null}
    </div>
  );
}
