import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { ImageUp, Sparkles } from "lucide-react";
import { errorMessage } from "@/api/client";
import { useResetLibraryCover, useUploadLibraryCover } from "@/api/hooks";
import type { Library } from "@/api/types";
import { Modal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Button } from "@/components/ui";
import { sizedImage } from "@/lib/images";

/**
 * A library's cover (administrators): the wide picture Jellyfin's apps and
 * the compatibility APIs show for the library, uploaded here; or the one
 * Pley draws from its first titles, which comes back when an uploaded one is
 * removed. The web app itself shows no cover: this is where it's set.
 */
export function LibraryCoverModal({ library, onClose }: { library: Library; onClose: () => void }) {
  const { t } = useTranslation(["settings", "common"]);
  const toast = useToast();
  const upload = useUploadLibraryCover();
  const reset = useResetLibraryCover();
  const fileRef = useRef<HTMLInputElement>(null);
  const uploaded = library.cover === "custom";
  const busy = upload.isPending || reset.isPending;

  const done = (message: string) => {
    toast.success(message);
    onClose();
  };
  const onError = (e: unknown) => toast.error(errorMessage(e));

  return (
    <Modal
      open
      onClose={onClose}
      title={t("libraries.cover.title", { name: library.name })}
      size="md"
      locked={busy}
      footer={
        <>
          <Button variant="ghost" onClick={onClose} disabled={busy}>
            {t("common:actions.cancel")}
          </Button>
          {uploaded ? (
            <Button
              variant="ghost"
              icon={<Sparkles className="size-4" />}
              loading={reset.isPending}
              onClick={() =>
                reset.mutate(library.id, {
                  onSuccess: () => done(t("libraries.cover.resetDone", { name: library.name })),
                  onError,
                })
              }
              disabled={busy}
            >
              {t("libraries.cover.drawn")}
            </Button>
          ) : null}
          <Button
            variant="primary"
            icon={<ImageUp className="size-4" />}
            loading={upload.isPending}
            onClick={() => fileRef.current?.click()}
            disabled={busy}
          >
            {upload.isPending ? t("libraries.cover.uploading") : t("libraries.cover.upload")}
          </Button>
        </>
      }
    >
      <input
        ref={fileRef}
        type="file"
        accept="image/*"
        className="hidden"
        onChange={(e) => {
          const file = e.target.files?.[0];
          if (file) upload.mutate({ id: library.id, file }, { onSuccess: () => done(t("libraries.cover.saved")), onError });
          e.target.value = "";
        }}
      />
      <div className="space-y-3">
        {library.cover_url ? (
          // The cover at its 16:9 shape, as Jellyfin's apps draw it.
          <img
            key={library.cover_url}
            src={sizedImage(library.cover_url, 480) ?? undefined}
            alt=""
            className="aspect-video w-full rounded-lg bg-surface-3 object-cover"
          />
        ) : (
          <div className="flex aspect-video w-full items-center justify-center rounded-lg border border-dashed border-border-strong text-sm text-subtle">
            {t("libraries.cover.none")}
          </div>
        )}
        <p className="text-sm text-muted">{t(uploaded ? "libraries.cover.hint" : "libraries.cover.drawnHint")}</p>
      </div>
    </Modal>
  );
}