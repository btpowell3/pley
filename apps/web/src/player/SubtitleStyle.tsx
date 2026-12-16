import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { SubtitleLine } from "./SubtitleOverlay";
import {
  formatBrightness,
  SUBTITLE_BACKGROUNDS,
  SUBTITLE_BOTTOM,
  SUBTITLE_BRIGHTNESSES,
  SUBTITLE_FONTS,
  SUBTITLE_POSITIONS,
  SUBTITLE_SIZES,
  subtitleColor,
  subtitleLift,
  subtitleTextStyle,
  type SubtitleStyle,
} from "./subtitles";

/** The preview's height (rem), more where the line needs it: the player it stands for, as far as how high the line sits. */
const PREVIEW_HEIGHT = 13;

/**
 * A sample line drawn as the player draws subtitles (`SubtitleLine`, sized
 * by the player's height, or the window's outside the player), over the
 * video's frame when there is one, else over a picture going from dark to
 * light: the outline, the box and the brightness show over both. The line
 * sits as high in it as it will over the video.
 */
export function SubtitlePreview({
  style,
  frame,
  className,
}: {
  style: SubtitleStyle;
  frame?: () => HTMLVideoElement | null;
  className?: string;
}) {
  const { t } = useTranslation("player");
  const canvas = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const video = frame?.();
    const into = canvas.current;
    if (!video || !into || video.readyState < HTMLMediaElement.HAVE_CURRENT_DATA || !video.videoWidth) return;
    // The frame as it was on opening, small: the canvas's CSS crops it to its bottom, where subtitles go.
    const scale = Math.min(1, 960 / video.videoWidth);
    into.width = Math.round(video.videoWidth * scale);
    into.height = Math.round(video.videoHeight * scale);
    try {
      into.getContext("2d")?.drawImage(video, 0, 0, into.width, into.height);
      // Shown once drawn (React leaves `hidden` alone after the first render).
      into.hidden = false;
    } catch {
      // Nothing to draw yet: the picture stands in.
    }
  }, [frame]);
  const under = ((SUBTITLE_BOTTOM + subtitleLift(style.position)) * PREVIEW_HEIGHT) / 100;
  return (
    <div
      aria-hidden
      data-testid="subtitle-preview"
      className={cn("relative isolate flex flex-col justify-end overflow-hidden rounded-lg ring-1 ring-white/10", className)}
    >
      <canvas ref={canvas} hidden className="absolute inset-0 -z-10 size-full object-cover object-bottom" />
      <div className="subtitle-dusk absolute inset-0 -z-10" />
      <div
        // Balanced: the sample is longer than most lines, and wraps at the subtitles' own size.
        // Where the preview is shorter than it, its top is what goes out of sight.
        className="flex shrink-0 flex-col items-center justify-end px-3 pt-5 transition-[padding] duration-300 [text-wrap:balance]"
        style={{ ...subtitleTextStyle(style), minHeight: `${PREVIEW_HEIGHT}rem`, paddingBottom: `${under}rem` }}
      >
        <SubtitleLine background={style.background}>{t("settings.style.sample")}</SubtitleLine>
      </div>
    </div>
  );
}

/** Colours for the choices: over the player's dark menu, or on a page in its theme. */
const TONES = {
  player: {
    label: "text-xs font-medium text-white/60",
    track: "bg-white/[0.07]",
    on: "bg-white/20 text-white shadow-sm",
    off: "text-white/65 hover:bg-white/[0.06] hover:text-white",
    swatch: "ring-white/30",
  },
  page: {
    label: "text-sm font-medium text-fg",
    track: "bg-surface-2",
    on: "bg-surface-3 text-fg shadow ring-1 ring-border",
    off: "text-muted hover:text-fg",
    swatch: "ring-fg/25",
  },
} as const;

type Tone = keyof typeof TONES;

interface Choice<T> {
  id: T;
  label: ReactNode;
}

/**
 * One setting's choices side by side, as radio buttons: Tab comes to the
 * group, the arrow keys move along it and choose.
 */
function Segmented<T extends string | number>({
  label,
  value,
  choices,
  onChange,
  tone,
}: {
  label: string;
  value: T;
  choices: Choice<T>[];
  onChange: (value: T) => void;
  tone: Tone;
}) {
  const id = useId();
  const colors = TONES[tone];
  return (
    <div className="grid gap-1.5 @sm:grid-cols-[6rem_1fr] @sm:items-center @sm:gap-3">
      <span id={`${id}-label`} className={colors.label}>
        {label}
      </span>
      <div role="radiogroup" aria-labelledby={`${id}-label`} className={cn("grid auto-cols-fr grid-flow-col gap-0.5 rounded-lg p-0.5", colors.track)}>
        {choices.map((c) => {
          const checked = c.id === value;
          return (
            <label
              key={c.id}
              className={cn(
                "flex min-h-8 cursor-pointer items-center justify-center gap-1.5 rounded-md px-1.5 py-1 text-center text-xs font-medium leading-tight transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-accent",
                checked ? colors.on : colors.off,
              )}
            >
              <input
                type="radio"
                name={id}
                value={String(c.id)}
                checked={checked}
                onChange={() => onChange(c.id)}
                className="sr-only"
              />
              {c.label}
            </label>
          );
        })}
      </div>
    </div>
  );
}

/**
 * The style's settings, each a row of choices: size, background, font (each
 * in its own), position and brightness (each with its colour). A choice
 * applies at once.
 */
export function SubtitleStyleChoices({
  style,
  onChange,
  tone,
  className,
}: {
  style: SubtitleStyle;
  onChange: (style: SubtitleStyle) => void;
  tone: Tone;
  className?: string;
}) {
  const { t } = useTranslation("player");
  const set = (change: Partial<SubtitleStyle>) => onChange({ ...style, ...change });
  return (
    <div className={cn("@container flex flex-col gap-2.5", className)}>
      <Segmented
        tone={tone}
        label={t("settings.style.size")}
        value={style.size}
        choices={SUBTITLE_SIZES.map((s) => ({ id: s.id, label: t(`settings.sizes.${s.id}`) }))}
        onChange={(size) => set({ size })}
      />
      <Segmented
        tone={tone}
        label={t("settings.style.background")}
        value={style.background}
        choices={SUBTITLE_BACKGROUNDS.map((b) => ({ id: b.id, label: t(`settings.backgrounds.${b.id}`) }))}
        onChange={(background) => set({ background })}
      />
      <Segmented
        tone={tone}
        label={t("settings.style.font")}
        value={style.font}
        choices={SUBTITLE_FONTS.map((f) => ({
          id: f.id,
          label: <span style={{ fontFamily: f.family }}>{t(`settings.fonts.${f.id}`)}</span>,
        }))}
        onChange={(font) => set({ font })}
      />
      <Segmented
        tone={tone}
        label={t("settings.style.position")}
        value={style.position}
        choices={SUBTITLE_POSITIONS.map((p) => ({ id: p.id, label: t(`settings.positions.${p.id}`) }))}
        onChange={(position) => set({ position })}
      />
      <Segmented
        tone={tone}
        label={t("settings.style.brightness")}
        value={style.brightness}
        choices={SUBTITLE_BRIGHTNESSES.map((b) => ({
          id: b.id,
          label: (
            <>
              <span
                aria-hidden
                className={cn("size-2.5 shrink-0 rounded-full ring-1", TONES[tone].swatch)}
                style={{ background: subtitleColor(b.id) }}
              />
              <span className="tabular-nums">{formatBrightness(b.id)}</span>
            </>
          ),
        }))}
        onChange={(brightness) => set({ brightness })}
      />
    </div>
  );
}
