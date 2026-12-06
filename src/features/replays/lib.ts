/** Pure helpers of the replays page: labels, filtering, sorting. */
import type { MatchResult, ReplayEntry } from "./api";
import { mapLabel } from "./maps";

/** Playlist ids with a translated name (`replays:playlists.<id>`). */
export const KNOWN_PLAYLISTS = [1, 2, 3, 4, 6, 10, 11, 13, 15, 17, 18, 22, 23, 27, 28, 29, 30, 34] as const;

export type SortKey = "date" | "duration" | "score" | "name";
export type SortDir = "asc" | "desc";

export interface ReplayFilters {
  query: string;
  /** `all`, `p:<playlistId>`, `t:<matchType>` or `unknown`. */
  mode: string;
  /** `all` or a lower-cased map codename. */
  map: string;
  result: "all" | MatchResult;
  favorites: boolean;
  tag: string | null;
  /** `YYYY-MM-DD` (local), empty = open. */
  from: string;
  to: string;
}

export const DEFAULT_FILTERS: ReplayFilters = {
  query: "",
  mode: "all",
  map: "all",
  result: "all",
  favorites: false,
  tag: null,
  from: "",
  to: "",
};

export function modeKey(r: ReplayEntry): string {
  const s = r.summary;
  if (s?.playlistId !== null && s?.playlistId !== undefined) return `p:${s.playlistId}`;
  if (s?.matchType) return `t:${s.matchType}`;
  return "unknown";
}

export function replayDate(r: ReplayEntry): Date | null {
  const raw = r.summary?.date ?? r.modifiedAt;
  if (!raw) return null;
  const d = new Date(raw);
  return Number.isNaN(d.getTime()) ? null : d;
}

export function replayTitle(r: ReplayEntry): string | null {
  return r.summary?.name ?? null;
}

function dayStart(ymd: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  if (!m) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
}

export function searchText(r: ReplayEntry): string {
  const s = r.summary;
  return [
    s?.name,
    s?.map,
    s?.map ? mapLabel(s.map) : null,
    s?.localPlayer,
    ...(s?.players.map((p) => p.name) ?? []),
    ...r.meta.tags,
  ]
    .filter(Boolean)
    .join(" \u0000 ")
    .toLowerCase();
}

export function filterReplays(list: readonly ReplayEntry[], f: ReplayFilters): ReplayEntry[] {
  const q = f.query.trim().toLowerCase();
  const from = dayStart(f.from);
  const toStart = dayStart(f.to);
  const to = toStart === null ? null : toStart + 86_400_000;
  return list.filter((r) => {
    if (f.favorites && !r.meta.favorite) return false;
    if (f.tag && !r.meta.tags.includes(f.tag)) return false;
    if (f.mode !== "all" && modeKey(r) !== f.mode) return false;
    if (f.map !== "all" && (r.summary?.map ?? "").toLowerCase() !== f.map) return false;
    if (f.result !== "all" && r.summary?.result !== f.result) return false;
    if (from !== null || to !== null) {
      const t = replayDate(r)?.getTime();
      if (t === undefined) return false;
      if (from !== null && t < from) return false;
      if (to !== null && t >= to) return false;
    }
    if (q && !searchText(r).includes(q)) return false;
    return true;
  });
}

function sortValue(r: ReplayEntry, key: SortKey): number | string {
  switch (key) {
    case "date":
      return replayDate(r)?.getTime() ?? 0;
    case "duration":
      return r.summary?.durationSeconds ?? 0;
    case "score":
      return (r.summary?.blueScore ?? 0) + (r.summary?.orangeScore ?? 0);
    case "name":
      return (replayTitle(r) ?? "").toLowerCase();
  }
}

export function sortReplays(list: readonly ReplayEntry[], key: SortKey, dir: SortDir): ReplayEntry[] {
  const sign = dir === "asc" ? 1 : -1;
  return [...list].sort((a, b) => {
    const va = sortValue(a, key);
    const vb = sortValue(b, key);
    const c =
      typeof va === "string" && typeof vb === "string" ? va.localeCompare(vb) : Number(va) - Number(vb);
    // Ties: newest first, stable.
    return c !== 0 ? c * sign : (replayDate(b)?.getTime() ?? 0) - (replayDate(a)?.getTime() ?? 0);
  });
}

/** Distinct values present in the list, for the filter menus. */
export function facets(list: readonly ReplayEntry[]) {
  const modes = new Map<string, number>();
  const maps = new Map<string, string>();
  const tags = new Set<string>();
  for (const r of list) {
    const k = modeKey(r);
    modes.set(k, (modes.get(k) ?? 0) + 1);
    const m = r.summary?.map;
    if (m) maps.set(m.toLowerCase(), m);
    for (const t of r.meta.tags) tags.add(t);
  }
  return {
    modes: [...modes.keys()].sort(),
    maps: [...maps.entries()].map(([key, codename]) => ({ key, codename })),
    tags: [...tags].sort((a, b) => a.localeCompare(b)),
  };
}

/** `0.42` → `42 %`. */
export function pct(part: number, whole: number): number {
  return whole > 0 ? (part / whole) * 100 : 0;
}

/** uu/s → km/h (1 uu = 1 cm). */
export function kmh(uuPerSecond: number): number {
  return uuPerSecond * 0.036;
}
