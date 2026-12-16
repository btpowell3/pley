import { Captions } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Card, CardTitle } from "@/components/ui";
import { useLocalStorage } from "@/lib/hooks";
import { SubtitlePreview, SubtitleStyleChoices } from "@/player/SubtitleStyle";
import { DEFAULT_SUBTITLE_STYLE, SUBTITLE_STYLE_KEY, subtitleStyle, type SubtitleStyle } from "@/player/subtitles";

/**
 * How text subtitles look on this device: the player's Style view, kept in
 * the same place, so a choice here shows at the next playback and one made
 * while watching shows here. The preview's line has the size it has over a
 * player filling this window.
 */
export function SubtitleStyleCard() {
  const { t } = useTranslation("pages");
  const [stored, setStored] = useLocalStorage<SubtitleStyle>(SUBTITLE_STYLE_KEY, DEFAULT_SUBTITLE_STYLE);
  const style = subtitleStyle(stored);
  return (
    <Card>
      <CardTitle icon={<Captions />}>{t("account.subtitleStyle.title")}</CardTitle>
      <p className="mb-4 text-sm text-muted">{t("account.subtitleStyle.hint")}</p>
      <div className="@container">
        {/* Side by side where the card is wide, or both would be stretched along it. */}
        <div className="flex flex-col gap-5 @6xl:flex-row">
          <SubtitlePreview style={style} className="@6xl:w-0 @6xl:grow" />
          <SubtitleStyleChoices style={style} onChange={setStored} tone="page" className="@6xl:w-[34rem]" />
        </div>
      </div>
    </Card>
  );
}
