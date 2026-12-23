import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { recordingError, useDeleteRule, type RecordingRule } from "@/api/livetv";
import { ConfirmModal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Button } from "@/components/ui";

/** Stops recording a series, asking first: its options, and its recordings to come, go with it. */
export function StopSeries({ rule, variant, icon }: { rule: RecordingRule; variant: "ghost" | "outline"; icon: ReactNode }) {
  const { t } = useTranslation("livetv");
  const toast = useToast();
  const remove = useDeleteRule((err) => toast.error(recordingError(err)));
  const [asking, setAsking] = useState(false);
  return (
    <>
      <Button variant={variant} size="sm" icon={icon} onClick={() => setAsking(true)}>
        {t("recordings.stopSeries")}
      </Button>
      <ConfirmModal
        open={asking}
        onClose={() => setAsking(false)}
        onConfirm={() => remove.mutate(rule.id, { onSettled: () => setAsking(false) })}
        title={t("recordings.stopSeriesTitle")}
        message={t("recordings.stopSeriesMessage", { title: rule.title })}
        confirmLabel={t("recordings.stopSeries")}
        danger
        loading={remove.isPending}
      />
    </>
  );
}
