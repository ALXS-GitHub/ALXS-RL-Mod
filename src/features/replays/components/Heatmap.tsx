import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { PlayerStats } from "../api";
import { teamColor, useFormat } from "./labels";

/** Pitch in Unreal units (x: ±4096, y: ±5120), corner cut at |x| + |y| = 8064. */
const W = 8192;
const H = 10240;
const CORNER = 1152;
const GOAL_W = 1786;
const GOAL_D = 880;

/**
 * Time spent per cell, drawn over a top view of the pitch (orange goal at
 * the top). One hue (the player's team) light → strong: a sequential scale.
 */
export function Heatmap({ player, cols, rows }: { player: PlayerStats; cols: number; rows: number }) {
  const { t } = useTranslation("replays");
  const fmt = useFormat();
  const [hover, setHover] = useState<number | null>(null);
  const clipId = `pitch${useId().replace(/[^a-zA-Z0-9]/g, "")}`;
  const cw = W / cols;
  const ch = H / rows;
  const color = teamColor(player.team);
  const total = player.heatmap.reduce((s, v) => s + v, 0);
  const corners: [number, number][] = [
    [CORNER, 0],
    [W - CORNER, 0],
    [W, CORNER],
    [W, H - CORNER],
    [W - CORNER, H],
    [CORNER, H],
    [0, H - CORNER],
    [0, CORNER],
  ];
  const outline = corners.map(([x, y]) => `${x},${y + GOAL_D}`).join(" ");
  const hovered = hover !== null ? (player.heatmap[hover] ?? 0) : null;

  return (
    <div className="relative">
      <svg
        viewBox={`-200 0 ${W + 400} ${H + 2 * GOAL_D}`}
        className="h-[340px] w-auto max-w-full"
        role="img"
        aria-label={t("heatmap.title")}
        onMouseLeave={() => setHover(null)}
      >
        <defs>
          <clipPath id={clipId}>
            <polygon points={outline} />
          </clipPath>
        </defs>
        <polygon points={outline} fill="rgb(255 255 255 / 0.025)" />
        <g clipPath={`url(#${clipId})`}>
          {player.heatmap.map((v, i) => {
            const x = (i % cols) * cw;
            const y = Math.floor(i / cols) * ch + GOAL_D;
            return (
              // biome-ignore lint/a11y/noStaticElementInteractions: hover readout only, the values are also in the tables
              <rect
                // biome-ignore lint/suspicious/noArrayIndexKey: fixed grid cells
                key={i}
                x={x + 12}
                y={y + 12}
                width={cw - 24}
                height={ch - 24}
                rx={40}
                fill={color}
                fillOpacity={v > 0 ? 0.08 + (v / 1000) * 0.82 : 0}
                stroke={hover === i ? "var(--color-fg)" : "none"}
                strokeWidth={24}
                onMouseEnter={() => setHover(i)}
              />
            );
          })}
        </g>
        {/* Lines: outline, halfway line, centre circle, goals. */}
        <g fill="none" stroke="var(--color-line-strong)" strokeWidth={28}>
          <polygon points={outline} />
          <line x1={0} x2={W} y1={H / 2 + GOAL_D} y2={H / 2 + GOAL_D} />
          <circle cx={W / 2} cy={H / 2 + GOAL_D} r={1000} />
          <rect x={(W - GOAL_W) / 2} y={0} width={GOAL_W} height={GOAL_D} stroke={teamColor(1)} />
          <rect x={(W - GOAL_W) / 2} y={H + GOAL_D} width={GOAL_W} height={GOAL_D} stroke={teamColor(0)} />
        </g>
      </svg>
      {hovered !== null && total > 0 ? (
        <div className="pointer-events-none absolute top-2 right-2 rounded-md border border-line-strong bg-[var(--color-surface-strong)] px-2.5 py-1.5 text-xs tabular-nums">
          {t("heatmap.cell", { share: fmt.pct((hovered / total) * 100) })}
        </div>
      ) : null}
    </div>
  );
}
