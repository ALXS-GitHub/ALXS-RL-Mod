import { Car, FolderOpen, Trash2, Volleyball } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { EmptyState, ErrorState, Skeleton } from "@/components/ui/feedback";
import { GlassCard, GlassPanel } from "@/components/ui/glass";
import { Section } from "@/components/ui/layout";
import { assetUrl, PackPreview } from "@/features/decals/components/PackCard";
import { formatRelative } from "@/lib/format";
import type { EditorBody, EditorTargets, ProjectSummary } from "../api";

interface StartScreenProps {
  targets: EditorTargets | undefined;
  projects: ProjectSummary[] | undefined;
  projectsLoading: boolean;
  projectsError: unknown;
  onRetry: () => void;
  onNewCar: (body: EditorBody) => void;
  onNewBall: () => void;
  onOpen: (id: string) => void;
  onDelete: (id: string) => void;
  opening: string | null;
}

/** Pick what to paint, or reopen a project. */
export function StartScreen({
  targets,
  projects,
  projectsLoading,
  projectsError,
  onRetry,
  onNewCar,
  onNewBall,
  onOpen,
  onDelete,
  opening,
}: StartScreenProps) {
  const { t } = useTranslation("editor");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const bodyName = (id: number | null) =>
    targets?.bodies.find((b) => b.bodyId === id)?.bodyName ?? (id === null ? t("start.ball") : "?");

  return (
    <>
      <Section title={t("start.newTitle")} description={t("start.newHint")}>
        <div className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-3">
          {(targets?.bodies ?? []).map((b, i) => (
            <motion.div
              key={b.bodyId}
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: i * 0.03, type: "spring", stiffness: 380, damping: 30 }}
            >
              <GlassCard
                role="button"
                tabIndex={b.hybrid ? 0 : -1}
                aria-disabled={!b.hybrid}
                onClick={() => b.hybrid && onNewCar(b)}
                onKeyDown={(e) => {
                  if (b.hybrid && (e.key === "Enter" || e.key === " ")) {
                    e.preventDefault();
                    onNewCar(b);
                  }
                }}
                className={b.hybrid ? "cursor-pointer p-4" : "cursor-not-allowed p-4 opacity-55"}
              >
                <div className="flex items-center gap-2">
                  <Car className="size-4 text-fg-subtle" />
                  <p className="truncate text-sm font-semibold">{b.bodyName}</p>
                </div>
                <p className="mt-1.5 text-xs text-fg-muted">
                  {b.hybrid ? t("start.carHint") : t("start.noDonor")}
                </p>
              </GlassCard>
            </motion.div>
          ))}
          {targets ? (
            <GlassCard
              role="button"
              tabIndex={0}
              onClick={onNewBall}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onNewBall();
                }
              }}
              className="cursor-pointer p-4"
            >
              <div className="flex items-center gap-2">
                <Volleyball className="size-4 text-fg-subtle" />
                <p className="text-sm font-semibold">{t("start.ball")}</p>
              </div>
              <p className="mt-1.5 text-xs text-fg-muted">{t("start.ballHint")}</p>
            </GlassCard>
          ) : (
            Array.from({ length: 4 }, (_, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: placeholders
              <Skeleton key={i} className="h-[74px]" />
            ))
          )}
        </div>
      </Section>

      <Section
        title={t("start.projectsTitle")}
        description={t("start.projectsCount", { count: projects?.length ?? 0 })}
      >
        {projectsError ? <ErrorState error={projectsError} onRetry={onRetry} /> : null}
        {projectsLoading ? (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(190px,1fr))] gap-3">
            {Array.from({ length: 3 }, (_, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: placeholders
              <Skeleton key={i} className="aspect-[4/4.6]" />
            ))}
          </div>
        ) : !projects?.length ? (
          <GlassPanel>
            <EmptyState
              icon={FolderOpen}
              title={t("start.noProjects")}
              description={t("start.noProjectsHint")}
            />
          </GlassPanel>
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(190px,1fr))] gap-3">
            {projects.map((p) => (
              <GlassCard key={p.id} interactive={false} className="overflow-hidden">
                <button
                  type="button"
                  className="block w-full text-left"
                  onClick={() => onOpen(p.id)}
                  aria-label={t("start.open", { name: p.name })}
                >
                  <PackPreview
                    src={
                      p.previewPath ? `${assetUrl(p.previewPath)}?v=${encodeURIComponent(p.updatedAt)}` : null
                    }
                    alt={p.name}
                    className="aspect-square"
                  />
                </button>
                <div className="flex items-center gap-2 p-3">
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-sm font-semibold">{p.name}</p>
                    <p className="truncate text-[11px] text-fg-subtle">
                      {bodyName(p.bodyId)} · {formatRelative(p.updatedAt)}
                    </p>
                  </div>
                  {confirmDelete === p.id ? (
                    <Button size="sm" variant="danger" onClick={() => onDelete(p.id)}>
                      {t("start.confirmDelete")}
                    </Button>
                  ) : (
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      aria-label={t("start.delete")}
                      onClick={() => {
                        setConfirmDelete(p.id);
                        window.setTimeout(() => setConfirmDelete((c) => (c === p.id ? null : c)), 3000);
                      }}
                    >
                      <Trash2 />
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="secondary"
                    loading={opening === p.id}
                    onClick={() => onOpen(p.id)}
                  >
                    {t("start.openShort")}
                  </Button>
                </div>
              </GlassCard>
            ))}
          </div>
        )}
      </Section>
    </>
  );
}
