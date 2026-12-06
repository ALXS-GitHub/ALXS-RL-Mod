/**
 * Small flat bars for the replay stats (no chart library): a blue/orange
 * split, a stacked part-to-whole bar and a single value bar. Marks follow
 * the dataviz method: thin, 2px surface gap between segments, rounded
 * data ends, a tooltip on every segment, text in text inks (never in the
 * series colour) with a swatch carrying the identity.
 */
import type { ReactNode } from "react";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { TEAM_COLORS } from "./labels";

export interface Segment {
  key: string;
  value: number;
  color: string;
  label: ReactNode;
  /** Tooltip text (falls back to `label`). */
  hint?: ReactNode;
}

export function Swatch({ color }: { color: string }) {
  return <span className="inline-block size-2.5 shrink-0 rounded-[2px]" style={{ background: color }} />;
}

/** Legend row for a set of segments. */
export function Legend({ items }: { items: readonly { key: string; color: string; label: ReactNode }[] }) {
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-fg-muted">
      {items.map((i) => (
        <span key={i.key} className="inline-flex items-center gap-1.5">
          <Swatch color={i.color} />
          {i.label}
        </span>
      ))}
    </div>
  );
}

/** Part-to-whole bar. Empty when every value is 0. */
export function StackedBar({ segments, className }: { segments: readonly Segment[]; className?: string }) {
  const total = segments.reduce((s, x) => s + Math.max(0, x.value), 0);
  return (
    <div className={cn("flex h-2 w-full gap-[2px] overflow-hidden rounded-[3px] bg-white/[0.04]", className)}>
      {total > 0
        ? segments
            .filter((s) => s.value > 0)
            .map((s, i, arr) => (
              <Tooltip key={s.key} content={s.hint ?? s.label}>
                <div
                  className={cn(
                    "h-full",
                    i === 0 && "rounded-l-[3px]",
                    i === arr.length - 1 && "rounded-r-[3px]",
                  )}
                  style={{ width: `${(s.value / total) * 100}%`, background: s.color }}
                />
              </Tooltip>
            ))
        : null}
    </div>
  );
}

/** Blue vs orange share with the two values printed at the ends. */
export function SplitBar({
  blue,
  orange,
  format,
  hint,
}: {
  blue: number;
  orange: number;
  format: (v: number) => string;
  hint?: (team: 0 | 1) => ReactNode;
}) {
  return (
    <div className="flex items-center gap-3 text-[13px] tabular-nums">
      <span className="w-14 shrink-0">{format(blue)}</span>
      <StackedBar
        className="h-2.5"
        segments={[
          { key: "blue", value: blue, color: TEAM_COLORS[0], label: format(blue), hint: hint?.(0) },
          { key: "orange", value: orange, color: TEAM_COLORS[1], label: format(orange), hint: hint?.(1) },
        ]}
      />
      <span className="w-14 shrink-0 text-right">{format(orange)}</span>
    </div>
  );
}

/** One value against a max (e.g. average boost out of 100). */
export function ValueBar({ value, max, color }: { value: number; max: number; color: string }) {
  const pct = max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0;
  return (
    <div className="h-1.5 w-full rounded-[3px] bg-white/[0.05]">
      <div className="h-full rounded-[3px]" style={{ width: `${pct}%`, background: color }} />
    </div>
  );
}
