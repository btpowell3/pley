import type { ItemDetail } from "../../api/types";
import { t } from "../../i18n";
import type { Settings } from "../../state";
import {
  brightnessLabel,
  fontFamily,
  fontsHere,
  liftPx,
  sizeName,
  SUBTITLE_BRIGHTNESS,
  SUBTITLE_FONTS,
  SUBTITLE_POSITIONS,
  SUBTITLE_SIZES,
  type SubtitleFont,
  type SubtitlePosition,
} from "../../subs/style";
import { Art, artCandidates } from "../kit/art";
import { PanelRow } from "../kit/buttons";
import { F } from "../kit/focusable";
import { Icon } from "../kit/icons";
import { memo } from "../kit/memo";
import { PanelTitle, SidePanel } from "../kit/panel";
import { useApp } from "../screens/common";
import { cueClass, textStyle } from "./subtitles";

/** The preview's picture inside its border: as wide as the wide panel's rows, the screen's shape. */
const PREVIEW_W = 366;
const PREVIEW_H = 205;

function fontName(font: SubtitleFont): string {
  return t(`settings.display.fonts.${font}`);
}

function positionName(position: SubtitlePosition): string {
  return t(`settings.display.positions.${position}`);
}

/**
 * Subtitles' Style row, under Sync: the size chosen, and the Style panel
 * behind it. Shown while text subtitles are on.
 */
export function StyleRow(p: { initial: boolean; onSelect: () => void }) {
  const size = sizeName(useApp().settings.value.subtitleSize);
  return (
    <PanelRow
      fid="subtitle-style"
      label={t("player.subtitleStyle.title")}
      trailing={
        <>
          <span class="panel-value t-caption">{size}</span>
          <Icon name="chevron-right" size={20} class="panel-more" />
        </>
      }
      initial={p.initial}
      onSelect={p.onSelect}
    />
  );
}

/**
 * The Style panel (the Android TV app's): a sample line over the title's
 * backdrop, drawn as the player draws subtitles, then a row per choice that
 * Left and Right (or OK, round again after the last) step through. Each
 * step is saved at once, as Settings → Subtitles and display keeps it, and
 * the subtitles behind the panel change with it; Back goes to Subtitles.
 */
export function StylePanel(p: { item: ItemDetail | null; onBack: () => void }) {
  const app = useApp();
  const s = app.settings.value;
  const set = (patch: Partial<Settings>) => app.updateSettings(patch);
  // The fonts this TV has a face for, and the one chosen if it has none (as Settings offers them).
  const fonts = SUBTITLE_FONTS.filter((f) => f.id === s.subtitleFont || fontsHere().indexOf(f.id) >= 0).map((f) => f.id);
  return (
    <SidePanel onClose={p.onBack} wide instant label={t("player.subtitleStyle.title")}>
      <PanelTitle>{t("player.subtitleStyle.title")}</PanelTitle>
      <StylePreview
        size={s.subtitleSize}
        box={s.subtitleBox}
        font={s.subtitleFont}
        position={s.subtitlePosition}
        brightness={s.subtitleBrightness}
        backdrop={p.item ? artCandidates(p.item, "backdrop") : []}
        title={p.item?.title ?? ""}
      />
      <StepRow fid="style-size" initial label={t("player.subtitleStyle.size")} values={SUBTITLE_SIZES} value={s.subtitleSize} name={sizeName} onChange={(v) => set({ subtitleSize: v })} />
      <StepRow
        fid="style-background"
        label={t("player.subtitleStyle.background")}
        values={[false, true]}
        value={s.subtitleBox}
        name={(box) => (box ? t("settings.display.box") : t("settings.display.outline"))}
        onChange={(v) => set({ subtitleBox: v })}
      />
      {fonts.length > 1 && (
        <StepRow
          fid="style-font"
          label={t("player.subtitleStyle.font")}
          values={fonts}
          value={s.subtitleFont}
          name={fontName}
          family={fontFamily}
          onChange={(v) => set({ subtitleFont: v })}
        />
      )}
      <StepRow
        fid="style-position"
        label={t("player.subtitleStyle.position")}
        values={SUBTITLE_POSITIONS.map((x) => x.id)}
        value={s.subtitlePosition}
        name={positionName}
        onChange={(v) => set({ subtitlePosition: v })}
      />
      <StepRow
        fid="style-brightness"
        label={t("player.subtitleStyle.brightness")}
        values={SUBTITLE_BRIGHTNESS}
        value={s.subtitleBrightness}
        name={brightnessLabel}
        onChange={(v) => set({ subtitleBrightness: v })}
      />
    </SidePanel>
  );
}

/**
 * A choice as a row (the Sync row's look): its name, then the value between
 * arrows, dimmed at the end it can't pass. Left and Right step and stop at
 * the ends; OK steps on, from the last to the first.
 */
function StepRow<T>(p: {
  fid: string;
  label: string;
  values: readonly T[];
  value: T;
  name: (v: T) => string;
  /** The value drawn in a font of its own (a font's name in that font). */
  family?: (v: T) => string;
  initial?: boolean;
  onChange: (v: T) => void;
}) {
  const at = Math.max(0, p.values.indexOf(p.value));
  const last = p.values.length - 1;
  const go = (i: number) => {
    if (i !== at) p.onChange(p.values[i]!);
  };
  const name = p.name(p.values[at]!);
  return (
    <F
      class="panel-row step-row"
      fid={p.fid}
      initial={p.initial}
      label={`${p.label}, ${name}`}
      onSelect={() => go(at === last ? 0 : at + 1)}
      onKey={(key) => {
        if (key === "left") {
          go(Math.max(0, at - 1));
          return true;
        }
        if (key === "right") {
          go(Math.min(last, at + 1));
          return true;
        }
        return false;
      }}
    >
      <div class="grow t-label one-line">{p.label}</div>
      <Icon name="chevron-left" size={20} class={at === 0 ? "step-end" : ""} />
      <span class="t-label one-line step-value" style={p.family ? `font-family:${p.family(p.values[at]!)}` : undefined}>
        {name}
      </span>
      <Icon name="chevron-right" size={20} class={at === last ? "step-end" : ""} />
    </F>
  );
}

/** The backdrop under the sample: drawn again only for another title. */
const PreviewArt = memo(Art);

/**
 * The sample line as the player would draw it now: the same text style and
 * classes, at its real size, over the title's backdrop (a dark-to-light
 * gradient without one), so the outline, the box and the brightness can be
 * judged. The preview stands for the screen: how high the line sits is the
 * position's, scaled to it. It grows where the largest text needs more.
 */
function StylePreview(p: {
  size: Settings["subtitleSize"];
  box: boolean;
  font: SubtitleFont;
  position: SubtitlePosition;
  brightness: Settings["subtitleBrightness"];
  backdrop: string[];
  title: string;
}) {
  const under = Math.round(((40 + liftPx(p.position)) * PREVIEW_H) / 540);
  return (
    <div class="style-preview" style={`width:${PREVIEW_W}px`} aria-hidden="true">
      {p.backdrop.length > 0 && <PreviewArt candidates={p.backdrop} width={PREVIEW_W} title={p.title} class="style-preview-art" />}
      <div class="subtitles" style={`${textStyle(p.size, p.font, p.brightness, p.box)};min-height:${PREVIEW_H}px;padding:3px 12px ${under}px 12px`}>
        <div class="cues-top" />
        <div class="cues-bottom">
          <div class="cue-line" style="text-align:center">
            <span class={cueClass(p.box)}>{t("player.subtitleStyle.sample")}</span>
          </div>
        </div>
      </div>
    </div>
  );
}
