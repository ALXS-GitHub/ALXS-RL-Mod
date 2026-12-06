import type { ReactNode } from "react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { GlassCard } from "@/components/ui/glass";
import { Segmented } from "@/components/ui/segmented";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import type { PlayerStats, ReplayStats } from "../api";
import { kmh, pct } from "../lib";
import { Legend, SplitBar, StackedBar, Swatch, ValueBar } from "./bars";
import { Heatmap } from "./Heatmap";
import { PART_COLORS, teamColor, useFormat } from "./labels";

interface Column {
  key: string;
  header: ReactNode;
  hint?: ReactNode;
  /** Wider column for bars. */
  wide?: boolean;
  render: (p: PlayerStats) => ReactNode;
}

/** Players (blue then orange, best score first) × columns. */
export function PlayerTable({
  players,
  columns,
}: {
  players: readonly PlayerStats[];
  columns: readonly Column[];
}) {
  const { t } = useTranslation("replays");
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-[13px]">
        <thead className="text-left text-xs text-fg-subtle">
          <tr className="border-line border-b">
            <th className="py-2 pr-3 font-medium">{t("board.player")}</th>
            {columns.map((c) => (
              <th key={c.key} className={cn("px-2 py-2 font-medium", c.wide ? "w-[28%]" : "text-right")}>
                {c.hint ? (
                  <Tooltip content={c.hint}>
                    <span className="cursor-help underline decoration-dotted underline-offset-2">
                      {c.header}
                    </span>
                  </Tooltip>
                ) : (
                  c.header
                )}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {players.map((p) => (
            <tr key={p.name} className="border-line border-b last:border-b-0">
              <td className="max-w-[180px] py-1.5 pr-3">
                <span className="flex min-w-0 items-center gap-2">
                  <Swatch color={teamColor(p.team)} />
                  <span className="truncate">{p.name}</span>
                </span>
              </td>
              {columns.map((c) => (
                <td key={c.key} className={cn("px-2 py-1.5 tabular-nums", !c.wide && "text-right")}>
                  {c.render(p)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Card({ title, hint, children }: { title: ReactNode; hint?: ReactNode; children: ReactNode }) {
  return (
    <GlassCard interactive={false} className="flex flex-col gap-3 p-4">
      <div>
        <h3 className="text-sm font-semibold">{title}</h3>
        {hint ? <p className="text-xs text-fg-muted">{hint}</p> : null}
      </div>
      {children}
    </GlassCard>
  );
}

export function StatsSections({ stats }: { stats: ReplayStats }) {
  const { t } = useTranslation("replays");
  const fmt = useFormat();
  const players = useMemo(
    () => [...stats.players].sort((a, b) => a.team - b.team || b.score - a.score),
    [stats.players],
  );
  const team = (n: number) => stats.teams.find((x) => x.team === n);
  const blue = team(0);
  const orange = team(1);
  const totalPossession = (blue?.possessionSeconds ?? 0) + (orange?.possessionSeconds ?? 0);
  const share = (seconds: number, p: PlayerStats) => fmt.pct(pct(seconds, p.playedSeconds));
  const timeHint = (seconds: number, p: PlayerStats) => `${fmt.clock(seconds)} · ${share(seconds, p)}`;

  const surfaceParts = [
    { key: "ground", color: PART_COLORS[0], label: t("movement.ground") },
    { key: "air", color: PART_COLORS[1], label: t("movement.air") },
    { key: "wall", color: PART_COLORS[2], label: t("movement.wall") },
  ];
  const thirdParts = [
    { key: "def", color: PART_COLORS[0], label: t("positioning.defensive") },
    { key: "mid", color: PART_COLORS[1], label: t("positioning.neutral") },
    { key: "off", color: PART_COLORS[2], label: t("positioning.offensive") },
  ];
  const segments = (p: PlayerStats, parts: typeof thirdParts, values: number[]) =>
    parts.map((part, i) => {
      const value = values[i] ?? 0;
      return { ...part, value, hint: `${part.label} · ${timeHint(value, p)}` };
    });
  const surfaces = (p: PlayerStats) =>
    segments(p, surfaceParts, [p.movement.groundSeconds, p.movement.airSeconds, p.movement.wallSeconds]);
  const thirds = (p: PlayerStats) =>
    segments(p, thirdParts, [
      p.positioning.defensiveThirdSeconds,
      p.positioning.neutralThirdSeconds,
      p.positioning.offensiveThirdSeconds,
    ]);

  return (
    <div className="flex flex-col gap-4">
      <p className="text-xs text-fg-subtle">
        {t("detail.statsNote", { time: fmt.clock(stats.activeSeconds) })}
      </p>
      <div className="grid gap-4 @5xl:grid-cols-2">
        <Card title={t("possession.title")} hint={t("possession.hint")}>
          <SplitBar
            blue={blue?.possessionSeconds ?? 0}
            orange={orange?.possessionSeconds ?? 0}
            format={(v) => fmt.pct(pct(v, totalPossession))}
            hint={(n) => fmt.clock(team(n)?.possessionSeconds ?? 0)}
          />
          <PlayerTable
            players={players}
            columns={[
              { key: "time", header: t("possession.time"), render: (p) => fmt.clock(p.possessionSeconds) },
              {
                key: "share",
                header: t("possession.share"),
                render: (p) => fmt.pct(pct(p.possessionSeconds, totalPossession)),
              },
              { key: "touches", header: t("possession.touches"), render: (p) => p.touches },
            ]}
          />
        </Card>

        <Card title={t("boost.title")}>
          <SplitBar
            blue={blue?.boostCollected ?? 0}
            orange={orange?.boostCollected ?? 0}
            format={(v) => fmt.num(v)}
          />
          <PlayerTable
            players={players}
            columns={[
              {
                key: "avg",
                header: t("boost.average"),
                wide: true,
                render: (p) => (
                  <div className="flex items-center gap-2">
                    <ValueBar value={p.boost.average} max={100} color={teamColor(p.team)} />
                    <span className="w-9 shrink-0 text-right">{fmt.num(p.boost.average)}</span>
                  </div>
                ),
              },
              {
                key: "collected",
                header: t("boost.collected"),
                hint: t("boost.collectedHint"),
                render: (p) => fmt.num(p.boost.collected),
              },
              { key: "big", header: t("boost.big"), render: (p) => p.boost.bigPads },
              { key: "small", header: t("boost.small"), render: (p) => p.boost.smallPads },
              {
                key: "wasted",
                header: t("boost.wasted"),
                hint: t("boost.wastedHint"),
                render: (p) => fmt.num(p.boost.wasted),
              },
              { key: "atFull", header: t("boost.atFull"), render: (p) => p.boost.pickupsAtFull },
              { key: "empty", header: t("boost.empty"), render: (p) => share(p.boost.secondsEmpty, p) },
              { key: "full", header: t("boost.full"), render: (p) => share(p.boost.secondsFull, p) },
            ]}
          />
        </Card>

        <Card title={t("movement.title")}>
          <Legend items={surfaceParts} />
          <PlayerTable
            players={players}
            columns={[
              {
                key: "split",
                header: t("movement.split"),
                wide: true,
                render: (p) => <StackedBar segments={surfaces(p)} />,
              },
              {
                key: "speed",
                header: t("movement.speed"),
                render: (p) => t("units.kmh", { value: fmt.num(kmh(p.movement.averageSpeed)) }),
              },
              {
                key: "supersonic",
                header: t("movement.supersonic"),
                render: (p) => share(p.movement.supersonicSeconds, p),
              },
              {
                key: "distance",
                header: t("movement.distance"),
                render: (p) => t("units.km", { value: fmt.num(p.movement.distance / 100_000, 1) }),
              },
            ]}
          />
        </Card>

        <Card title={t("positioning.title")}>
          <Legend items={thirdParts} />
          <PlayerTable
            players={players}
            columns={[
              {
                key: "thirds",
                header: t("positioning.thirds"),
                wide: true,
                render: (p) => <StackedBar segments={thirds(p)} />,
              },
              {
                key: "behind",
                header: t("positioning.behind"),
                render: (p) => share(p.positioning.behindBallSeconds, p),
              },
              {
                key: "distance",
                header: t("positioning.distance"),
                render: (p) => t("units.m", { value: fmt.num(p.positioning.averageBallDistance / 100) }),
              },
            ]}
          />
        </Card>

        <Card title={t("demos.title")}>
          <PlayerTable
            players={players}
            columns={[
              { key: "inflicted", header: t("demos.inflicted"), render: (p) => p.demosInflicted },
              { key: "taken", header: t("demos.taken"), render: (p) => p.demosTaken },
            ]}
          />
          {stats.demos.length ? (
            <ul className="flex flex-col gap-1 text-xs text-fg-muted">
              {stats.demos.map((d, i) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: events are immutable and ordered
                <li key={i} className="flex gap-3 tabular-nums">
                  <span className="w-10 shrink-0 text-fg-subtle">{fmt.clock(d.time)}</span>
                  {t("demos.event", {
                    attacker: d.attacker ?? t("demos.unknownAttacker"),
                    victim: d.victim,
                  })}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-xs text-fg-subtle">{t("demos.none")}</p>
          )}
        </Card>

        <HeatmapCard stats={stats} players={players} />
      </div>
    </div>
  );
}

function HeatmapCard({ stats, players }: { stats: ReplayStats; players: readonly PlayerStats[] }) {
  const { t } = useTranslation("replays");
  const withTime = players.filter((p) => p.playedSeconds > 0);
  const [selected, setSelected] = useState(withTime[0]?.name ?? "");
  const player = withTime.find((p) => p.name === selected) ?? withTime[0];
  if (!player) return null;
  return (
    <Card title={t("heatmap.title")} hint={t("heatmap.hint")}>
      <Segmented
        size="sm"
        value={player.name}
        onValueChange={setSelected}
        options={withTime.map((p) => ({
          value: p.name,
          label: p.name,
          icon: <Swatch color={teamColor(p.team)} />,
        }))}
        className="flex-wrap"
      />
      <div className="flex justify-center">
        <Heatmap player={player} cols={stats.heatmapCols} rows={stats.heatmapRows} />
      </div>
    </Card>
  );
}
