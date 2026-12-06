import { useVirtualizer } from "@tanstack/react-virtual";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  ArrowDownWideNarrow,
  ArrowUpNarrowWide,
  Clapperboard,
  FolderOpen,
  Pencil,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/feedback";
import { GlassPanel } from "@/components/ui/glass";
import { Input, SearchInput } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { notify } from "@/components/ui/toast";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import type { ReplayEntry } from "../api";
import {
  DEFAULT_FILTERS,
  facets,
  filterReplays,
  modeKey,
  type ReplayFilters,
  replayDate,
  replayTitle,
  type SortDir,
  type SortKey,
  sortReplays,
} from "../lib";
import { mapLabel } from "../maps";
import { useUpdateMeta } from "../queries";
import { useFormat } from "./labels";

const ROW_HEIGHT = 50;
const COLUMNS = "grid-cols-[28px_minmax(0,1fr)_132px_168px_92px_64px_136px_92px]";

export interface BrowserState {
  filters: ReplayFilters;
  sortKey: SortKey;
  sortDir: SortDir;
}

export const DEFAULT_BROWSER: BrowserState = { filters: DEFAULT_FILTERS, sortKey: "date", sortDir: "desc" };

interface ReplayBrowserProps {
  replays: readonly ReplayEntry[];
  state: BrowserState;
  onStateChange: (s: BrowserState) => void;
  onOpen: (r: ReplayEntry) => void;
  onRename: (r: ReplayEntry) => void;
  onDelete: (r: ReplayEntry) => void;
}

export function ReplayBrowser({
  replays,
  state,
  onStateChange,
  onOpen,
  onRename,
  onDelete,
}: ReplayBrowserProps) {
  const { t } = useTranslation("replays");
  const fmt = useFormat();
  const { filters, sortKey, sortDir } = state;
  const setFilters = (patch: Partial<ReplayFilters>) =>
    onStateChange({ ...state, filters: { ...filters, ...patch } });

  const f = useMemo(() => facets(replays), [replays]);
  const shown = useMemo(
    () => sortReplays(filterReplays(replays, filters), sortKey, sortDir),
    [replays, filters, sortKey, sortDir],
  );
  const filtered = JSON.stringify(filters) !== JSON.stringify(DEFAULT_FILTERS);

  const modeOptions = [
    { value: "all", label: t("filters.allModes") },
    ...f.modes.map((m) => ({ value: m, label: fmt.modeLabel(m) })),
  ];
  const mapOptions = [
    { value: "all", label: t("filters.allMaps") },
    ...f.maps
      .map((m) => ({ value: m.key, label: mapLabel(m.codename) }))
      .sort((a, b) => a.label.localeCompare(b.label)),
  ];
  const resultOptions = [
    { value: "all" as const, label: t("filters.allResults") },
    { value: "win" as const, label: t("results.win") },
    { value: "loss" as const, label: t("results.loss") },
    { value: "draw" as const, label: t("results.draw") },
  ];
  const tagOptions = [
    { value: "__all", label: t("filters.allTags") },
    ...f.tags.map((tag) => ({ value: tag, label: tag })),
  ];
  const sortOptions = (["date", "duration", "score", "name"] as const).map((k) => ({
    value: k,
    label: t(`sort.${k}`),
  }));

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <SearchInput
          value={filters.query}
          onValueChange={(query) => setFilters({ query })}
          placeholder={t("filters.search")}
          className="w-64"
        />
        <Select
          value={filters.mode}
          onValueChange={(mode) => setFilters({ mode })}
          options={modeOptions}
          className="w-44"
        />
        <Select
          value={filters.map}
          onValueChange={(map) => setFilters({ map })}
          options={mapOptions}
          className="w-48"
        />
        <Select
          value={filters.result}
          onValueChange={(result) => setFilters({ result })}
          options={resultOptions}
          className="w-36"
        />
        {f.tags.length ? (
          <Select
            value={filters.tag ?? "__all"}
            onValueChange={(v) => setFilters({ tag: v === "__all" ? null : v })}
            options={tagOptions}
            className="w-36"
          />
        ) : null}
        <label className="flex items-center gap-1.5 text-xs text-fg-subtle">
          {t("filters.from")}
          <Input
            type="date"
            value={filters.from}
            onChange={(e) => setFilters({ from: e.target.value })}
            className="w-[130px] [color-scheme:dark]"
          />
        </label>
        <label className="flex items-center gap-1.5 text-xs text-fg-subtle">
          {t("filters.to")}
          <Input
            type="date"
            value={filters.to}
            onChange={(e) => setFilters({ to: e.target.value })}
            className="w-[130px] [color-scheme:dark]"
          />
        </label>
        <Button
          size="sm"
          variant={filters.favorites ? "outline" : "ghost"}
          aria-pressed={filters.favorites}
          onClick={() => setFilters({ favorites: !filters.favorites })}
        >
          <Star className={filters.favorites ? "fill-warning text-warning" : undefined} />
          {t("filters.favorites")}
        </Button>
        {filtered ? (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => onStateChange({ ...state, filters: DEFAULT_FILTERS })}
          >
            <X />
            {t("filters.reset")}
          </Button>
        ) : null}
        <div className="ml-auto flex items-center gap-1.5">
          <span className="text-xs text-fg-subtle tabular-nums">
            {t("shown", { shown: shown.length, total: replays.length })}
          </span>
          <Select
            value={sortKey}
            onValueChange={(k) => onStateChange({ ...state, sortKey: k })}
            options={sortOptions}
            className="w-28"
          />
          <Tooltip content={sortDir === "asc" ? t("filters.ascending") : t("filters.descending")}>
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label={t("filters.sort")}
              onClick={() => onStateChange({ ...state, sortDir: sortDir === "asc" ? "desc" : "asc" })}
            >
              {sortDir === "asc" ? <ArrowUpNarrowWide /> : <ArrowDownWideNarrow />}
            </Button>
          </Tooltip>
        </div>
      </div>

      <GlassPanel className="overflow-hidden">
        {shown.length ? (
          <>
            <div
              className={cn(
                "grid items-center gap-3 border-line border-b bg-white/[0.02] px-3 py-2 text-xs text-fg-subtle",
                COLUMNS,
              )}
            >
              <span />
              <span>{t("cols.name")}</span>
              <span>{t("cols.mode")}</span>
              <span>{t("cols.map")}</span>
              <span className="text-center">{t("cols.score")}</span>
              <span className="text-right">{t("cols.duration")}</span>
              <span className="text-right">{t("cols.date")}</span>
              <span />
            </div>
            <ReplayRows rows={shown} onOpen={onOpen} onRename={onRename} onDelete={onDelete} />
          </>
        ) : (
          <EmptyState icon={Clapperboard} title={t("noMatch")} />
        )}
      </GlassPanel>
    </div>
  );
}

function ReplayRows({
  rows,
  onOpen,
  onRename,
  onDelete,
}: {
  rows: readonly ReplayEntry[];
  onOpen: (r: ReplayEntry) => void;
  onRename: (r: ReplayEntry) => void;
  onDelete: (r: ReplayEntry) => void;
}) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 8,
  });
  return (
    <div ref={scrollRef} className="max-h-[calc(100vh-290px)] min-h-[200px] overflow-y-auto">
      <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
        {virtualizer.getVirtualItems().map((v) => {
          const r = rows[v.index];
          if (!r) return null;
          return (
            <div
              key={r.path}
              className="absolute inset-x-0"
              style={{ transform: `translateY(${v.start}px)`, height: ROW_HEIGHT }}
            >
              <ReplayRow replay={r} onOpen={onOpen} onRename={onRename} onDelete={onDelete} />
            </div>
          );
        })}
      </div>
    </div>
  );
}

function ReplayRow({
  replay: r,
  onOpen,
  onRename,
  onDelete,
}: {
  replay: ReplayEntry;
  onOpen: (r: ReplayEntry) => void;
  onRename: (r: ReplayEntry) => void;
  onDelete: (r: ReplayEntry) => void;
}) {
  const { t } = useTranslation("replays");
  const fmt = useFormat();
  const meta = useUpdateMeta();
  const s = r.summary;
  const title = replayTitle(r);
  const date = replayDate(r);
  const players = s
    ? [0, 1]
        .map((team) =>
          s.players
            .filter((p) => p.team === team)
            .map((p) => p.name)
            .join(", "),
        )
        .filter(Boolean)
        .join(` ${t("vs")} `)
    : "";
  const reveal = () => void revealItemInDir(r.path).catch(notify.error);
  const stop = (fn: () => void) => (e: React.MouseEvent) => {
    e.stopPropagation();
    fn();
  };

  return (
    <div
      role="button"
      tabIndex={0}
      onClick={() => onOpen(r)}
      onKeyDown={(e) => {
        if (e.key === "Enter") onOpen(r);
      }}
      className={cn(
        "group grid h-full cursor-pointer items-center gap-3 border-line border-b px-3 text-[13px] transition-colors hover:bg-white/[0.035] focus-visible:bg-white/[0.05] focus-visible:outline-none",
        COLUMNS,
      )}
    >
      <Tooltip content={r.meta.favorite ? t("actions.unfavorite") : t("actions.favorite")}>
        <button
          type="button"
          aria-pressed={r.meta.favorite}
          aria-label={r.meta.favorite ? t("actions.unfavorite") : t("actions.favorite")}
          onClick={stop(() => meta.mutate({ entry: r, patch: { favorite: !r.meta.favorite } }))}
          className="grid size-6 place-items-center rounded-[5px] text-fg-subtle hover:bg-white/[0.07] hover:text-fg"
        >
          <Star className={cn("size-3.5", r.meta.favorite && "fill-warning text-warning")} />
        </button>
      </Tooltip>
      <div className="min-w-0">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className={cn("truncate font-medium", !title && "text-fg-muted italic")}>
            {title ?? (s ? t("unnamed") : t("unreadable"))}
          </span>
          {s?.teamSize ? (
            <span className="shrink-0 text-xs text-fg-subtle tabular-nums">
              {s.teamSize}v{s.teamSize}
            </span>
          ) : null}
          {r.meta.tags.slice(0, 3).map((tag) => (
            <Badge key={tag} className="shrink-0">
              {tag}
            </Badge>
          ))}
        </div>
        <p className="truncate text-xs text-fg-subtle">{players || r.error || r.fileName}</p>
      </div>
      <span className="truncate text-fg-muted">{s ? fmt.modeLabel(modeKey(r)) : "—"}</span>
      <span className="truncate text-fg-muted">{mapLabel(s?.map)}</span>
      <div className="flex items-center justify-center gap-1.5 tabular-nums">
        {s ? (
          <>
            <span className="text-[#9cc1ff]">{s.blueScore}</span>
            <span className="text-fg-subtle">-</span>
            <span className="text-[#ffbe8f]">{s.orangeScore}</span>
            {s.result ? (
              <Badge
                tone={s.result === "win" ? "success" : s.result === "loss" ? "danger" : "neutral"}
                className="ml-1 h-[18px] px-1 text-[10px]"
              >
                {t(`results.${s.result}`)}
              </Badge>
            ) : null}
          </>
        ) : (
          <span className="text-fg-subtle">—</span>
        )}
      </div>
      <span className="text-right text-fg-muted tabular-nums">{fmt.clock(s?.durationSeconds)}</span>
      <span className="truncate text-right text-fg-muted tabular-nums">{date ? fmt.date(date) : "—"}</span>
      <div className="flex justify-end gap-0.5 opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100">
        <Tooltip content={t("actions.rename")}>
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label={t("actions.rename")}
            disabled={!s}
            onClick={stop(() => onRename(r))}
          >
            <Pencil />
          </Button>
        </Tooltip>
        <Tooltip content={t("actions.reveal")}>
          <Button size="icon-sm" variant="ghost" aria-label={t("actions.reveal")} onClick={stop(reveal)}>
            <FolderOpen />
          </Button>
        </Tooltip>
        <Tooltip content={t("actions.delete")}>
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label={t("actions.delete")}
            onClick={stop(() => onDelete(r))}
          >
            <Trash2 />
          </Button>
        </Tooltip>
      </div>
    </div>
  );
}
