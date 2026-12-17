import { useSyncExternalStore } from "react";
import { Globe } from "lucide-react";
import { useTranslation } from "react-i18next";
import { errorMessage } from "@/api/client";
import { useServer, useUpdateProfile } from "@/api/hooks";
import { useAuth } from "@/auth";
import { useToast } from "@/components/Toast";
import { Card, CardTitle, Field, Select } from "@/components/ui";
import { automaticLanguage, deviceChoiceLanguage, onDeviceLanguage, supportedLanguage } from "@/i18n";
import {
  DATE_FORMATS,
  dateFormatOf,
  deviceClock24,
  onFormats,
  pickedDateFormat,
  pickedTimeFormat,
  serverFormats,
  setDateFormat,
  setTimeFormat,
  TIME_FORMATS,
  timeFormatOf,
  uses24Hours,
  writeDate,
  writeTime,
} from "@/i18n/dates";
import { LanguageOptions } from "@/i18n/LanguageOptions";
import { useNow } from "@/lib/hooks";

/**
 * The account's language: Automatic (this device's) until it picks one.
 * Below it, how dates and times are written, kept in this browser alone.
 */
export function LanguageCard() {
  const { t } = useTranslation();
  const user = useAuth();
  const server = useServer().data;
  const update = useUpdateProfile();
  const toast = useToast();
  // What Automatic stands for here, which a pick on this device changes.
  useSyncExternalStore(onDeviceLanguage, deviceChoiceLanguage);
  const automatic = automaticLanguage(server?.language);

  return (
    <Card>
      <CardTitle icon={<Globe />}>{t("language.label")}</CardTitle>
      <p className="mb-4 text-sm text-muted">{t("language.accountHint")}</p>
      <Select
        aria-label={t("language.label")}
        className="w-full sm:w-80"
        value={supportedLanguage(user.language) ?? ""}
        disabled={update.isPending}
        onChange={(e) => update.mutate({ language: e.target.value || null }, { onError: (err) => toast.error(errorMessage(err)) })}
      >
        <option value="">{t("language.automatic", { language: t(`language.names.${automatic}`) })}</option>
        <LanguageOptions />
      </Select>
      <DateTimeFormats />
    </Card>
  );
}

/** Date format and Time format: each choice reads as what it writes now, Automatic as what it stands for here. */
function DateTimeFormats() {
  const { t } = useTranslation();
  const dateFormat = useSyncExternalStore(onFormats, pickedDateFormat);
  const timeFormat = useSyncExternalStore(onFormats, pickedTimeFormat);
  const now = new Date(useNow(60_000) * 1000);
  const device24 = deviceClock24();
  // Automatic's examples are the server's default where it has one.
  useSyncExternalStore(onFormats, serverFormats);

  return (
    <div className="mt-6">
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label={t("language.dateFormat")} htmlFor="date-format">
          <Select id="date-format" className="w-full" value={dateFormat} onChange={(e) => setDateFormat(dateFormatOf(e.target.value))}>
            {DATE_FORMATS.map((format) => {
              const example = writeDate(now, "full", format);
              return (
                <option key={format} value={format}>
                  {format === "auto" ? t("language.formatAutomatic", { example }) : example}
                </option>
              );
            })}
          </Select>
        </Field>
        <Field label={t("language.timeFormat")} htmlFor="time-format">
          <Select id="time-format" className="w-full" value={timeFormat} onChange={(e) => setTimeFormat(timeFormatOf(e.target.value))}>
            {TIME_FORMATS.map((format) => {
              const example = writeTime(now, uses24Hours(device24, format));
              const key = format === "auto" ? "formatAutomatic" : format === "24" ? "hours24" : "hours12";
              return (
                <option key={format} value={format}>
                  {t(`language.${key}`, { example })}
                </option>
              );
            })}
          </Select>
        </Field>
      </div>
      <p className="mt-2 text-xs text-subtle">{t("language.formatsHint")}</p>
    </div>
  );
}
