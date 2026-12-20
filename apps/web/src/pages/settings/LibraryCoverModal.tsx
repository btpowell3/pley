import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ImageOff, ImageUp } from "lucide-react";
import { errorMessage } from "@/api/client";
import { useLibraryCover, useResetLibraryCover, useUploadLibraryCover } from "@/api/hooks";
import type { Library } from "@/api/types";
import { Modal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Button, Spinner } from "@/components/ui";
import { cn } from "@/lib/cn";
import { sizedImage } from "@/lib/images";

/** The pictures the server stores as a cover, and the most it takes. */
const PICTURES = ["image/jpeg", "image/png", "image/webp", "image/gif"];
const MAX_BYTES = 25 * 1024 * 1024;

/**
 * A library's cover (administrators): the wide picture Jellyfin's apps show
 * for the library, uploaded here; or the one Pley draws from its titles,
 * which comes back when an uploaded one is removed. The dialog stays open
 * after a change and shows the cover as it now is: the server cuts an upload
 * to a cover's shape, so what is here is what the apps get. The web app
 * itself shows no cover: this is where it's set.
 */
export function LibraryCoverModal({ library, onClose }: { library: Library; onClose: () => void }) {
  const { t } = useTranslation(["settings", "common"]);
  const toast = useToast();
  const cover = useLibraryCover(library.id);
  const upload = useUploadLibraryCover();
  const reset = useResetLibraryCover();
  const fileRef = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<string | null>(null);
  // The picture that finished loading, or couldn't be: until then it's on its way.
  const [settled, setSettled] = useState<{ url: string; ok: boolean } | null>(null);

  const busy = upload.isPending || reset.isPending;
  const kind = cover.data?.kind;
  // A cover that can't be drawn after all (its posters gone) is no cover.
  const url = cover.data?.url && !(settled?.url === cover.data.url && !settled.ok) ? cover.data.url : undefined;
  const loading = cover.isPending || busy || (!!url && settled?.url !== url);
  const failed = error ?? (cover.isError ? errorMessage(cover.error) : null);

  const choose = (file: File) => {
    // Checked here for an answer at once; the server checks again. A file
    // the browser can't name the type of is left to the server.
    if (file.type && !PICTURES.includes(file.type)) return setError(t("libraries.cover.notPicture"));
    if (file.size > MAX_BYTES) return setError(t("libraries.cover.tooLarge"));
    setError(null);
    upload.mutate(
      { id: library.id, file },
      { onSuccess: () => toast.success(t("libraries.cover.saved")), onError: (e) => setError(errorMessage(e)) },
    );
  };
  const useDrawn = () => {
    setError(null);
    reset.mutate(library.id, {
      onSuccess: () => toast.success(t("libraries.cover.resetDone")),
      onError: (e) => setError(errorMessage(e)),
    });
  };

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
            {t("common:actions.done")}
          </Button>
          <Button
            variant="primary"
            icon={<ImageUp className="size-4" />}
            loading={upload.isPending}
            onClick={() => fileRef.current?.click()}
            disabled={busy || cover.isPending}
            data-autofocus
          >
            {upload.isPending
              ? t("libraries.cover.uploading")
              : t(kind === "custom" ? "libraries.cover.replace" : "libraries.cover.upload")}
          </Button>
        </>
      }
    >
      <input
        ref={fileRef}
        type="file"
        accept={PICTURES.join(",")}
        className="hidden"
        tabIndex={-1}
        aria-hidden
        onChange={(e) => {
          const file = e.target.files?.[0];
          if (file) choose(file);
          e.target.value = "";
        }}
      />
      <div className="space-y-3">
        {/* The cover whole, in the 16:9 shape it has in Jellyfin's apps. */}
        <div
          className="relative aspect-video w-full overflow-hidden rounded-lg border border-border bg-surface-3"
          aria-busy={loading}
        >
          {url ? (
            <img
              key={url}
              src={sizedImage(url, 480) ?? undefined}
              alt=""
              className={cn("size-full object-cover transition-opacity", settled?.url === url ? "opacity-100" : "opacity-0")}
              onLoad={() => setSettled({ url, ok: true })}
              onError={() => setSettled({ url, ok: false })}
            />
          ) : cover.isPending ? null : (
            <div className="flex size-full flex-col items-center justify-center gap-1.5 px-6 text-center">
              <ImageOff className="size-6 text-subtle" aria-hidden />
              <p className="text-sm font-medium text-muted">{t("libraries.cover.none")}</p>
              <p className="text-xs text-subtle">{t("libraries.cover.noneHint")}</p>
            </div>
          )}
          {loading ? (
            <div className="absolute inset-0 flex items-center justify-center bg-surface-3/70">
              <Spinner className="size-6" label={t(upload.isPending ? "libraries.cover.uploading" : "libraries.cover.loading")} />
            </div>
          ) : null}
        </div>
        {/* What the cover is, read out when it changes. */}
        <div className="flex min-h-8 items-center justify-between gap-3">
          <p className="text-sm font-medium" aria-live="polite">
            {url && kind === "custom" ? t("libraries.cover.custom") : url && kind === "drawn" ? t("libraries.cover.drawn") : null}
          </p>
          {kind === "custom" ? (
            <Button variant="ghost" size="sm" className="shrink-0" loading={reset.isPending} onClick={useDrawn} disabled={busy}>
              {t("libraries.cover.useDrawn")}
            </Button>
          ) : null}
        </div>
        {failed ? (
          <p role="alert" className="rounded-md border border-danger/40 bg-danger/10 px-3 py-2 text-sm text-danger">
            {failed}
          </p>
        ) : null}
        <p className="text-sm text-muted">
          {t("libraries.cover.hint")} <span className="text-subtle">{t("libraries.cover.formats")}</span>
        </p>
      </div>
    </Modal>
  );
}
