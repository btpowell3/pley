import { useTranslation } from "react-i18next";
import { ArrowUp, Folder } from "lucide-react";
import { errorMessage } from "@/api/client";
import { useLibraryFolder } from "@/api/hooks";
import { ItemGrid, ItemGridSkeleton } from "@/components/ItemGrid";
import { Button, EmptyState } from "@/components/ui";

export function FoldersTab({ libraryId, folder, open }: { libraryId: number; folder: string; open: (key: string) => void }) {
  const { t } = useTranslation(["pages", "common"]);
  const query = useLibraryFolder(libraryId, folder);
  const pages = query.data?.pages ?? [];
  const folders = pages.flatMap((page) => page.folders);
  const items = pages.flatMap((page) => page.items);
  const parent = pages[0]?.parent;
  return (
    <div className="space-y-5 px-4 pt-5 sm:px-8">
      {folder ? (
        <div className="flex items-center gap-3">
          <Button icon={<ArrowUp className="size-4" />} onClick={() => open(parent ?? "")}>
            {t("common:actions.back")}
          </Button>
          <span className="truncate text-sm text-muted">{folder.split("/").slice(1).join(" / ")}</span>
        </div>
      ) : null}
      {folders.length ? (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,14rem),1fr))] gap-3">
          {folders.map(({ name, key }) => (
            <button
              key={key}
              type="button"
              className="flex min-w-0 items-center gap-3 rounded-lg border border-border bg-surface-2 p-4 text-sm font-medium hover:border-accent focus-visible:ring-2 focus-visible:ring-accent"
              title={name}
              onClick={() => open(key)}
            >
              <Folder className="size-6 shrink-0 text-accent" />
              <span className="truncate">{name}</span>
            </button>
          ))}
        </div>
      ) : null}
      {items.length ? <ItemGrid items={items} aspect="poster" cardWidth={180} /> : null}
      {query.isPending ? (
        <ItemGridSkeleton aspect="poster" cardWidth={180} />
      ) : query.isError ? (
        <EmptyState
          title={t("library.cantLoad")}
          description={errorMessage(query.error)}
          action={<Button onClick={() => void query.refetch()}>{t("common:actions.retry")}</Button>}
        />
      ) : query.hasNextPage ? (
        <Button loading={query.isFetchingNextPage} onClick={() => void query.fetchNextPage()}>{t("common:actions.showMore")}</Button>
      ) : !folders.length && !items.length ? (
        <EmptyState title={t("library.noMatches")} />
      ) : null}
    </div>
  );
}
