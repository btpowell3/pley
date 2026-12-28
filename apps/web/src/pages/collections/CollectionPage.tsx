import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, useNavigate, useParams } from "react-router";
import { ArrowUpDown, ChevronDown, ChevronUp, GripVertical, ImageUp, Layers, Pencil, Play, Shuffle, Trash2, X } from "lucide-react";
import { markGlyph } from "pley-placeholder";
import { errorMessage, isApiError } from "@/api/client";
import { useLibraries } from "@/api/hooks";
import {
  namedCategory,
  useCollection,
  useDeleteCollection,
  useRemoveFromCollection,
  useReorderCollection,
  type CollectionDetail,
} from "@/api/lists";
import { useAuth } from "@/auth";
import { Artwork } from "@/components/Artwork";
import { CardSkeleton, MediaCard } from "@/components/cards";
import { collectionNoun } from "@/components/lists/CollectionCard";
import { moved, useDragReorder } from "@/components/lists/reorder";
import { ConfirmModal } from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { Badge, Button, EmptyState, IconButton, SectionTitle, Skeleton } from "@/components/ui";
import { cn } from "@/lib/cn";
import { describeSmartFilter } from "@/lib/smartFilter";
import { useDocumentTitle, useElementWidth } from "@/lib/hooks";
import { posterCandidates } from "@/lib/images";
import { usePlayItem } from "@/lib/usePlayItem";
import { useVideoQueue } from "@/lib/videoQueue";
import { NotFoundPage } from "../NotFoundPage";
import { MetaLine, Summary } from "../item/shared";
import { CollectionFormModal } from "./CollectionFormModal";
import { CollectionPosterModal } from "./CollectionPosterModal";
import { collectionUrl, itemUrl, libraryUrl } from "@/lib/urls";
import { idParam } from "@/lib/ids";

/** The page's words, by what the collection's library holds. */
const WORDS = {
  movies: { heading: "collection.movies", empty: "collection.emptyMovies", remove: "collection.deleteMovies" },
  shows: { heading: "collection.shows", empty: "collection.emptyShows", remove: "collection.deleteShows" },
  titles: { heading: "collection.titles", empty: "collection.emptyTitles", remove: "collection.deleteTitles" },
} as const;

export function CollectionPage() {
  const { t } = useTranslation(["item", "common"]);
  const { id } = useParams();
  const collectionId = idParam(id);
  const collection = useCollection(collectionId);
  useDocumentTitle(collection.data?.title);

  if (!Number.isFinite(collectionId) || collectionId <= 0) return <NotFoundPage />;
  if (collection.isPending) return <CollectionSkeleton />;
  if (collection.isError) {
    if (isApiError(collection.error, 404)) return <NotFoundPage />;
    return (
      <EmptyState
        className="min-h-[60vh]"
        title={t("collection.loadError")}
        description={errorMessage(collection.error)}
        action={<Button onClick={() => void collection.refetch()}>{t("common:actions.retry")}</Button>}
      />
    );
  }
  return <CollectionView key={collection.data.id} collection={collection.data} />;
}

function CollectionView({ collection: c }: { collection: CollectionDetail }) {
  const { t } = useTranslation(["item", "common"]);
  const user = useAuth();
  const navigate = useNavigate();
  const toast = useToast();
  const libs = useLibraries();
  const lib = libs.data?.find((l) => l.id === c.library_id);
  const noun = collectionNoun(lib);
  const startQueue = useVideoQueue();
  const play = usePlayItem();
  const remove = useDeleteCollection();
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [managing, setManaging] = useState(false);
  const [choosingPoster, setChoosingPoster] = useState(false);
  const returnTo = collectionUrl(c.id);
  const movies = c.items.some((i) => i.kind === "movie");
  const category = namedCategory(c);

  const onPlay = (shuffle: boolean) => {
    if (movies) return startQueue(c.items, { shuffle, returnTo });
    const pick = shuffle ? c.items[Math.floor(Math.random() * c.items.length)] : c.items[0];
    if (pick) void play(pick);
  };

  return (
    <div className="relative min-h-[calc(100vh-4rem)] animate-fade-in">
      <div className="pointer-events-none absolute inset-x-0 top-0 h-[78vh] max-h-[760px] overflow-hidden" aria-hidden>
        <Artwork
          candidates={[c.backdrop_url]}
          width={1920}
          alt=""
          title={c.title}
          eager
          className="size-full backdrop-fade"
          imgClassName="object-cover object-[center_20%]"
        />
      </div>

      <div className="relative px-4 pb-16 pt-6 sm:px-8 sm:pt-[10vh] lg:pt-[14vh]">
        <div className="flex flex-col gap-6 sm:flex-row sm:gap-10">
          <div className="hidden w-52 shrink-0 sm:block md:w-60 lg:w-64">
            <Artwork
              candidates={[c.poster_url]}
              width={256}
              alt={c.title}
              title={c.title}
              mark="play"
              eager
              className="aspect-[2/3] w-full rounded-lg shadow-2xl shadow-shade/60 ring-1 ring-fg/10"
            />
          </div>
          <div className="min-w-0 flex-1 space-y-4">
            <div className="flex items-center gap-2 text-sm font-medium text-muted">
              <Layers className="size-3.5" /> {t("collection.label")}
              {c.automatic ? <Badge>TMDB</Badge> : null}
              {c.smart_filter ? <Badge tone="accent">{t("smart")}</Badge> : null}
              {category ? <Badge>{category.title}</Badge> : null}
            </div>
            <h1 className="text-3xl font-bold leading-tight tracking-tight text-balance sm:text-4xl">{c.title}</h1>
            <MetaLine
              parts={[
                t(`counts.${noun}`, { count: c.item_count }),
                lib ? (
                  <Link key="lib" to={libraryUrl(lib.id, "tab=collections")} className="transition-colors hover:text-fg">
                    {lib.name}
                  </Link>
                ) : null,
                // A smart collection shows what its filter finds, in its order.
                ...(c.smart_filter ? describeSmartFilter(c.smart_filter) : [t(`collection.sortNotes.${c.sort}`)]),
              ]}
            />
            <div className="flex flex-wrap items-center gap-2.5 pt-1">
              <Button
                variant="primary"
                size="lg"
                icon={<Play className="size-5 fill-current" />}
                onClick={() => onPlay(false)}
                disabled={!c.items.length}
              >
                {t("common:actions.play")}
              </Button>
              <Button size="lg" icon={<Shuffle className="size-4" />} onClick={() => onPlay(true)} disabled={c.items.length < 2}>
                {t("shuffle")}
              </Button>
              {user.is_admin ? (
                <>
                  <IconButton label={t("collection.edit")} size="lg" className="bg-surface-3/80 hover:bg-border" onClick={() => setEditing(true)}>
                    <Pencil className="size-5" />
                  </IconButton>
                  <IconButton label={t("collectionPoster.title")} size="lg" className="bg-surface-3/80 hover:bg-border" onClick={() => setChoosingPoster(true)}>
                    <ImageUp className="size-5" />
                  </IconButton>
                  {c.smart_filter ? null : (
                    <IconButton
                      label={managing ? t("collection.doneManaging") : t("collection.manage")}
                      size="lg"
                      active={managing}
                      className="bg-surface-3/80 hover:bg-border"
                      onClick={() => setManaging((m) => !m)}
                      disabled={!c.items.length}
                    >
                      <ArrowUpDown className="size-5" />
                    </IconButton>
                  )}
                  <IconButton label={t("collection.delete")} size="lg" className="bg-surface-3/80 hover:bg-border hover:text-danger!" onClick={() => setDeleting(true)}>
                    <Trash2 className="size-5" />
                  </IconButton>
                </>
              ) : null}
            </div>
            <Summary text={c.summary} />
          </div>
        </div>

        <section className="mt-12">
          <SectionTitle
            action={
              managing ? (
                <Button size="sm" variant="primary" onClick={() => setManaging(false)}>
                  {t("common:actions.done")}
                </Button>
              ) : undefined
            }
          >
            {t(WORDS[noun].heading)}
          </SectionTitle>
          {c.items.length === 0 ? (
            <p className="text-sm text-muted">{t(WORDS[noun].empty)}</p>
          ) : managing ? (
            <ManageItems collection={c} />
          ) : (
            <ItemsGrid collection={c} />
          )}
        </section>
      </div>

      {user.is_admin ? (
        <>
          {choosingPoster ? <CollectionPosterModal collection={c} onClose={() => setChoosingPoster(false)} /> : null}
          <CollectionFormModal
            key={editing ? `edit${c.updated_at}` : "closed"}
            open={editing}
            onClose={() => setEditing(false)}
            libraryId={c.library_id}
            collection={c}
          />
          <ConfirmModal
            open={deleting}
            onClose={() => setDeleting(false)}
            title={t("collection.deleteTitle")}
            message={t(c.automatic ? "collection.deleteAutomatic" : WORDS[noun].remove, {
              title: c.title,
            })}
            confirmLabel={t("common:actions.delete")}
            danger
            loading={remove.isPending}
            onConfirm={() =>
              remove.mutate(c, {
                onSuccess: () => {
                  toast.success(t("collection.deleted"));
                  void navigate(libraryUrl(c.library_id, "tab=collections"), { replace: true });
                },
                onError: (err) => toast.error(errorMessage(err)),
              })
            }
          />
        </>
      ) : null}
    </div>
  );
}

function ItemsGrid({ collection }: { collection: CollectionDetail }) {
  const [ref, width] = useElementWidth<HTMLDivElement>();
  const gap = width > 0 && width < 640 ? 12 : 18;
  const cols = width > 0 ? Math.max(2, Math.floor((width + gap) / (160 + gap))) : 6;
  const colWidth = width > 0 ? (width - gap * (cols - 1)) / cols : 160;
  return (
    <div
      ref={ref}
      className="grid"
      style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`, columnGap: gap, rowGap: gap < 18 ? 18 : 26 }}
    >
      {collection.items.map((item) => (
        <MediaCard key={item.id} item={item} aspect="poster" width={colWidth} />
      ))}
    </div>
  );
}

/** Administrators: drag (or move up / down) to reorder, remove items. */
function ManageItems({ collection: c }: { collection: CollectionDetail }) {
  const { t } = useTranslation("item");
  const reorder = useReorderCollection();
  const remove = useRemoveFromCollection();
  const toast = useToast();
  const move = (from: number, to: number) => {
    if (to < 0 || to >= c.items.length || from === to) return;
    reorder.mutate(
      { collection: c, itemIds: moved(c.items.map((i) => i.id), from, to) },
      { onError: (err) => toast.error(errorMessage(err)) },
    );
  };
  const { dragging, rowProps, dropMark } = useDragReorder(c.items.map((i) => i.id), move);

  return (
    <div className="max-w-3xl">
      {c.sort !== "custom" ? <p className="mb-2 text-xs text-muted">{t("collection.customOrderNote")}</p> : null}
      <ol className="-mx-2 space-y-0.5">
        {c.items.map((item, i) => {
          const mark = dropMark(i);
          return (
            <li
              key={item.id}
              {...rowProps(i)}
              className={cn(
                "group flex items-center gap-3 rounded-md border-y-2 border-transparent px-2 py-1.5 transition-colors hover:bg-fg/[0.04]",
                dragging === i && "opacity-40",
                mark === "before" && "border-t-accent",
                mark === "after" && "border-b-accent",
              )}
            >
              <GripVertical className="size-4 shrink-0 cursor-grab text-subtle" aria-hidden />
              <span className="w-6 shrink-0 text-right text-sm tabular-nums text-subtle">{i + 1}</span>
              <Artwork candidates={posterCandidates(item)} width={40} alt="" title={item.title} mark={markGlyph(item.kind)} className="aspect-[2/3] w-10 shrink-0 rounded" />
              <div className="min-w-0 flex-1">
                <Link to={itemUrl(item.id)} draggable={false} className="block truncate text-sm font-medium text-fg hover:text-accent">
                  {item.title}
                </Link>
                <div className="text-xs text-muted">{item.year ?? ""}</div>
              </div>
              <IconButton label={t("moveUp")} size="sm" disabled={i === 0} onClick={() => move(i, i - 1)}>
                <ChevronUp className="size-4" />
              </IconButton>
              <IconButton label={t("moveDown")} size="sm" disabled={i === c.items.length - 1} onClick={() => move(i, i + 1)}>
                <ChevronDown className="size-4" />
              </IconButton>
              <IconButton
                label={t("collection.remove")}
                size="sm"
                className="hover:text-danger!"
                disabled={remove.isPending}
                onClick={() =>
                  remove.mutate(
                    { collection: c, itemId: item.id },
                    {
                      onSuccess: () => toast.success(t("collection.removed", { title: item.title })),
                      onError: (err) => toast.error(errorMessage(err)),
                    },
                  )
                }
              >
                <X className="size-4" />
              </IconButton>
            </li>
          );
        })}
      </ol>
    </div>
  );
}

function CollectionSkeleton() {
  return (
    <div className="px-4 pb-16 pt-6 sm:px-8 sm:pt-[10vh] lg:pt-[14vh]">
      <div className="flex flex-col gap-8 sm:flex-row sm:gap-10">
        <Skeleton className="hidden aspect-[2/3] w-60 shrink-0 rounded-lg sm:block" />
        <div className="flex-1 space-y-4">
          <Skeleton className="h-4 w-24" />
          <Skeleton className="h-10 w-2/3" />
          <Skeleton className="h-4 w-1/3" />
          <Skeleton className="h-12 w-48" />
        </div>
      </div>
      <div className="mt-12 grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-x-[18px] gap-y-[26px]">
        {Array.from({ length: 6 }, (_, i) => (
          <CardSkeleton key={i} aspect="poster" />
        ))}
      </div>
    </div>
  );
}
