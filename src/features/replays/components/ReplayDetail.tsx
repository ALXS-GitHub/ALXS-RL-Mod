import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { ArrowLeft, FolderOpen, LoaderCircle, Pencil, Star, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ErrorState, Skeleton } from "@/components/ui/feedback";
import { GlassCard } from "@/components/ui/glass";
import { notify } from "@/components/ui/toast";
import { cn } from "@/lib/cn";
import type { HeaderPlayer, PlayerStats, ReplayEntry } from "../api";
import { modeKey, replayDate, replayTitle } from "../lib";
import { mapLabel } from "../maps";
import { useReplayStats, useUpdateMeta } from "../queries";
import { Swatch } from "./bars";
import { teamColor, useFormat } from "./labels";
import { StatsSections } from "./StatsSections";
import { TagEditor } from "./TagEditor";

interface ReplayDetailProps {
  replay: ReplayEntry;
  knownTags: readonly string[];
  onBack: () => void;
  onRename: (r: ReplayEntry) => void;
  onDelete: (r: ReplayEntry) => void;
}

export function ReplayDetail({ replay, knownTags, onBack, onRename, onDelete }: ReplayDetailProps) {
  const { t } = useTranslation("replays");
  const fmt = useFormat();
  const meta = useUpdateMeta();
  const s = replay.summary;
  const stats = useReplayStats(replay.path, s?.networkOk ?? false);
  const title = replayTitle(replay);
  const date = replayDate(replay);
  const reveal = () => void revealItemInDir(replay.path).catch(notify.error);

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="ghost" onClick={onBack}>
          <ArrowLeft />
          {t("actions.back")}
        </Button>
        <div className="ml-auto flex items-center gap-1.5">
          <Button
            size="sm"
            variant="ghost"
            aria-pressed={replay.meta.favorite}
            onClick={() => meta.mutate({ entry: replay, patch: { favorite: !replay.meta.favorite } })}
          >
            <Star className={replay.meta.favorite ? "fill-warning text-warning" : undefined} />
            {replay.meta.favorite ? t("actions.unfavorite") : t("actions.favorite")}
          </Button>
          <Button size="sm" variant="secondary" onClick={() => onRename(replay)} disabled={!s}>
            <Pencil />
            {t("actions.rename")}
          </Button>
          <Button size="sm" variant="secondary" onClick={reveal}>
            <FolderOpen />
            {t("actions.reveal")}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => onDelete(replay)}>
            <Trash2 />
            {t("actions.delete")}
          </Button>
        </div>
      </div>

      <GlassCard interactive={false} className="flex flex-wrap items-center gap-x-8 gap-y-4 p-5">
        <div className="min-w-0 flex-1">
          <h2 className={cn("truncate text-lg font-semibold", !title && "text-fg-muted italic")}>
            {title ?? (s ? t("unnamed") : t("unreadable"))}
          </h2>
          <p className="mt-1 flex flex-wrap items-center gap-x-2 text-[13px] text-fg-muted">
            {s ? <span>{fmt.modeLabel(modeKey(replay))}</span> : null}
            {s?.teamSize ? (
              <span className="tabular-nums">
                {s.teamSize}v{s.teamSize}
              </span>
            ) : null}
            <span>{mapLabel(s?.map)}</span>
            {date ? <span className="tabular-nums">{fmt.date(date)}</span> : null}
            {s?.durationSeconds ? <span className="tabular-nums">{fmt.clock(s.durationSeconds)}</span> : null}
            {s?.localPlayer ? (
              <span className="text-fg-subtle">{t("detail.savedBy", { name: s.localPlayer })}</span>
            ) : null}
          </p>
          <div className="mt-3">
            <TagEditor replay={replay} known={knownTags} />
          </div>
        </div>
        {s ? (
          <div className="flex items-center gap-4">
            <div className="text-center">
              <p className="text-xs text-fg-subtle">{t("detail.blue")}</p>
              <p className="text-3xl font-semibold tabular-nums">{s.blueScore}</p>
            </div>
            <span className="text-fg-subtle">–</span>
            <div className="text-center">
              <p className="text-xs text-fg-subtle">{t("detail.orange")}</p>
              <p className="text-3xl font-semibold tabular-nums">{s.orangeScore}</p>
            </div>
            <div className="flex flex-col items-start gap-1">
              {s.result ? (
                <Badge tone={s.result === "win" ? "success" : s.result === "loss" ? "danger" : "neutral"}>
                  {t(`results.${s.result}`)}
                </Badge>
              ) : null}
              {s.forfeit ? <Badge>{t("detail.forfeit")}</Badge> : null}
            </div>
          </div>
        ) : null}
      </GlassCard>

      {s ? (
        <Scoreboard
          players={s.players}
          stats={stats.data?.players}
          localPlayer={s.localPlayer}
          goals={s.goals}
        />
      ) : replay.error ? (
        <ErrorState error={replay.error} />
      ) : null}

      {s && !s.networkOk ? (
        <p className="text-[13px] text-fg-muted">{t("detail.noNetwork")}</p>
      ) : stats.isPending && s ? (
        <div className="flex flex-col gap-3">
          <div className="flex items-center gap-2 text-[13px] text-fg-muted">
            <LoaderCircle className="size-4 animate-spin" />
            {t("detail.analysing")}
            <span className="text-xs text-fg-subtle">{t("detail.analysingHint")}</span>
          </div>
          <div className="grid gap-4 @5xl:grid-cols-2">
            <Skeleton className="h-56" />
            <Skeleton className="h-56" />
          </div>
        </div>
      ) : stats.isError ? (
        <ErrorState error={stats.error} onRetry={() => void stats.refetch()} />
      ) : stats.data ? (
        <StatsSections stats={stats.data} />
      ) : null}
    </div>
  );
}

function Scoreboard({
  players,
  stats,
  localPlayer,
  goals,
}: {
  players: readonly HeaderPlayer[];
  stats: readonly PlayerStats[] | undefined;
  localPlayer: string | null;
  goals: readonly { time: number; player: string; team: number }[];
}) {
  const { t } = useTranslation("replays");
  const fmt = useFormat();
  const byName = new Map(stats?.map((p) => [p.name, p]));
  const cols = ["score", "goals", "assists", "saves", "shots"] as const;
  return (
    <GlassCard interactive={false} className="flex flex-col gap-4 p-4">
      <h3 className="text-sm font-semibold">{t("detail.scoreboard")}</h3>
      <div className="grid gap-4 @5xl:grid-cols-2">
        {[0, 1].map((team) => {
          const rows = players.filter((p) => p.team === team).sort((a, b) => b.score - a.score);
          return (
            <table key={team} className="w-full text-[13px]">
              <thead className="text-left text-xs text-fg-subtle">
                <tr className="border-line border-b">
                  <th className="py-2 pr-3 font-medium">
                    <span className="inline-flex items-center gap-2">
                      <Swatch color={teamColor(team)} />
                      {team === 0 ? t("detail.blue") : t("detail.orange")}
                    </span>
                  </th>
                  {cols.map((c) => (
                    <th key={c} className="px-2 py-2 text-right font-medium">
                      {t(`board.${c}`)}
                    </th>
                  ))}
                  <th className="px-2 py-2 text-right font-medium">{t("board.touches")}</th>
                  <th className="py-2 pl-2 text-right font-medium">{t("board.demos")}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((p) => {
                  const st = byName.get(p.name);
                  return (
                    <tr key={p.name} className="border-line border-b last:border-b-0">
                      <td className="max-w-[180px] py-1.5 pr-3">
                        <span className="flex min-w-0 items-center gap-1.5">
                          <span className={cn("truncate", p.name === localPlayer && "font-semibold")}>
                            {p.name}
                          </span>
                          {p.bot ? <Badge className="shrink-0">{t("board.bot")}</Badge> : null}
                        </span>
                      </td>
                      {cols.map((c) => (
                        <td key={c} className="px-2 py-1.5 text-right tabular-nums">
                          {p[c]}
                        </td>
                      ))}
                      <td className="px-2 py-1.5 text-right text-fg-muted tabular-nums">
                        {st ? st.touches : "—"}
                      </td>
                      <td className="py-1.5 pl-2 text-right text-fg-muted tabular-nums">
                        {st ? `${st.demosInflicted} / ${st.demosTaken}` : "—"}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          );
        })}
      </div>
      {goals.length ? (
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-muted">
          <span className="text-fg-subtle">{t("detail.goals")}</span>
          {goals.map((g, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: goals are ordered and immutable
            <span key={i} className="inline-flex items-center gap-1.5 tabular-nums">
              <Swatch color={teamColor(g.team)} />
              {fmt.clock(g.time)} {g.player}
            </span>
          ))}
        </div>
      ) : null}
    </GlassCard>
  );
}
