import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { Clapperboard, FolderOpen, RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { EmptyState, ErrorState, Skeleton } from "@/components/ui/feedback";
import { GlassPanel } from "@/components/ui/glass";
import { Page, PageHeader } from "@/components/ui/layout";
import { notify } from "@/components/ui/toast";
import { useTauriEvent } from "@/lib/events";
import { indexProgressSchema, type ReplayEntry } from "./api";
import { type BrowserState, DEFAULT_BROWSER, ReplayBrowser } from "./components/ReplayBrowser";
import { ReplayDetail } from "./components/ReplayDetail";
import { DeleteDialog, RenameDialog } from "./components/ReplayDialogs";
import { facets } from "./lib";
import { useReplayList } from "./queries";

const EVENT_INDEX = "replays://index";

export function ReplaysPage() {
  const { t } = useTranslation("replays");
  const { t: tc } = useTranslation();
  const list = useReplayList();
  const [browser, setBrowser] = useState<BrowserState>(DEFAULT_BROWSER);
  const [openPath, setOpenPath] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<ReplayEntry | null>(null);
  const [deleting, setDeleting] = useState<ReplayEntry | null>(null);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);

  useTauriEvent(EVENT_INDEX, indexProgressSchema, (p) => setProgress(p.done >= p.total ? null : p));

  const replays = list.data?.replays ?? [];
  const open = replays.find((r) => r.path === openPath) ?? null;
  const knownTags = useMemo(() => facets(replays).tags, [replays]);
  const folder = list.data?.folders[0];

  return (
    <Page>
      <PageHeader
        icon={Clapperboard}
        eyebrow={t("eyebrow")}
        title={t("title")}
        subtitle={t("subtitle")}
        actions={
          <>
            {list.data ? (
              <span className="text-xs text-fg-subtle tabular-nums">
                {t("count", { count: list.data.replays.length })}
              </span>
            ) : null}
            <Button
              size="icon-sm"
              variant="ghost"
              onClick={() => void list.refetch()}
              aria-label={tc("actions.refresh")}
              title={tc("actions.refresh")}
            >
              <RefreshCw className={list.isFetching ? "animate-spin" : undefined} />
            </Button>
            {folder ? (
              <Button
                size="sm"
                variant="secondary"
                onClick={() => void revealItemInDir(folder).catch(notify.error)}
              >
                <FolderOpen />
                {t("actions.reveal")}
              </Button>
            ) : null}
          </>
        }
      />

      {progress ? (
        <div className="flex items-center gap-3 text-xs text-fg-muted">
          <span className="tabular-nums">{t("indexing", progress)}</span>
          <div className="h-1 w-48 rounded-full bg-white/[0.06]">
            <div
              className="h-full rounded-full bg-[var(--color-accent)] transition-[width]"
              style={{ width: `${(progress.done / Math.max(1, progress.total)) * 100}%` }}
            />
          </div>
        </div>
      ) : null}

      {list.isError ? (
        <ErrorState error={list.error} onRetry={() => void list.refetch()} />
      ) : list.isPending ? (
        <Skeleton className="h-96" />
      ) : open ? (
        <ReplayDetail
          replay={open}
          knownTags={knownTags}
          onBack={() => setOpenPath(null)}
          onRename={setRenaming}
          onDelete={setDeleting}
        />
      ) : !replays.length ? (
        <GlassPanel>
          <EmptyState
            icon={Clapperboard}
            title={t("empty")}
            description={list.data?.folders.length ? t("emptyHint") : t("noFolder")}
          />
        </GlassPanel>
      ) : (
        <ReplayBrowser
          replays={replays}
          state={browser}
          onStateChange={setBrowser}
          onOpen={(r) => setOpenPath(r.path)}
          onRename={setRenaming}
          onDelete={setDeleting}
        />
      )}

      <RenameDialog replay={renaming} onClose={() => setRenaming(null)} />
      <DeleteDialog
        replay={deleting}
        onClose={() => setDeleting(null)}
        onDeleted={() => {
          if (deleting?.path === openPath) setOpenPath(null);
        }}
      />
    </Page>
  );
}
