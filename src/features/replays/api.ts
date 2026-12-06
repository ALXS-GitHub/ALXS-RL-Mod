import { z } from "zod";
import { call } from "@/lib/ipc";

// Mirrors src-tauri/src/replays/{listing,header,meta,stats}.rs

export const headerPlayerSchema = z.object({
  name: z.string(),
  team: z.number(),
  score: z.number(),
  goals: z.number(),
  assists: z.number(),
  saves: z.number(),
  shots: z.number(),
  bot: z.boolean(),
  platform: z.string().nullable(),
});
export type HeaderPlayer = z.infer<typeof headerPlayerSchema>;

export const matchResultSchema = z.enum(["win", "loss", "draw"]);
export type MatchResult = z.infer<typeof matchResultSchema>;

export const replaySummarySchema = z.object({
  id: z.string(),
  name: z.string().nullable(),
  map: z.string().nullable(),
  date: z.string().nullable(),
  matchType: z.string().nullable(),
  playlistId: z.number().nullable(),
  teamSize: z.number().nullable(),
  blueScore: z.number(),
  orangeScore: z.number(),
  durationSeconds: z.number().nullable(),
  forfeit: z.boolean(),
  localPlayer: z.string().nullable(),
  localTeam: z.number().nullable(),
  result: matchResultSchema.nullable(),
  players: z.array(headerPlayerSchema),
  goals: z.array(z.object({ time: z.number(), player: z.string(), team: z.number() })),
  buildVersion: z.string().nullable(),
  networkOk: z.boolean(),
});
export type ReplaySummary = z.infer<typeof replaySummarySchema>;

export const replayMetaSchema = z.object({
  favorite: z.boolean(),
  tags: z.array(z.string()),
});
export type ReplayMeta = z.infer<typeof replayMetaSchema>;

export const replayEntrySchema = z.object({
  fileName: z.string(),
  path: z.string(),
  sizeBytes: z.number(),
  modifiedAt: z.string().nullable(),
  summary: replaySummarySchema.nullable(),
  error: z.string().nullable(),
  meta: replayMetaSchema,
});
export type ReplayEntry = z.infer<typeof replayEntrySchema>;

export const replayListSchema = z.object({
  folders: z.array(z.string()),
  replays: z.array(replayEntrySchema),
});
export type ReplayList = z.infer<typeof replayListSchema>;

export const indexProgressSchema = z.object({ done: z.number(), total: z.number() });

const boostStatsSchema = z.object({
  collected: z.number(),
  bigPads: z.number(),
  smallPads: z.number(),
  wasted: z.number(),
  pickupsAtFull: z.number(),
  secondsEmpty: z.number(),
  secondsFull: z.number(),
  average: z.number(),
});

const movementStatsSchema = z.object({
  averageSpeed: z.number(),
  supersonicSeconds: z.number(),
  groundSeconds: z.number(),
  airSeconds: z.number(),
  wallSeconds: z.number(),
  distance: z.number(),
});

const positioningStatsSchema = z.object({
  defensiveThirdSeconds: z.number(),
  neutralThirdSeconds: z.number(),
  offensiveThirdSeconds: z.number(),
  behindBallSeconds: z.number(),
  aheadBallSeconds: z.number(),
  averageBallDistance: z.number(),
});

export const playerStatsSchema = z.object({
  name: z.string(),
  team: z.number(),
  bot: z.boolean(),
  score: z.number(),
  goals: z.number(),
  assists: z.number(),
  saves: z.number(),
  shots: z.number(),
  touches: z.number(),
  possessionSeconds: z.number(),
  demosInflicted: z.number(),
  demosTaken: z.number(),
  playedSeconds: z.number(),
  boost: boostStatsSchema,
  movement: movementStatsSchema,
  positioning: positioningStatsSchema,
  heatmap: z.array(z.number()),
});
export type PlayerStats = z.infer<typeof playerStatsSchema>;

export const teamStatsSchema = z.object({
  team: z.number(),
  goals: z.number(),
  shots: z.number(),
  saves: z.number(),
  assists: z.number(),
  touches: z.number(),
  possessionSeconds: z.number(),
  demosInflicted: z.number(),
  boostCollected: z.number(),
  bigPads: z.number(),
  smallPads: z.number(),
  boostWasted: z.number(),
  supersonicSeconds: z.number(),
  defensiveThirdSeconds: z.number(),
  neutralThirdSeconds: z.number(),
  offensiveThirdSeconds: z.number(),
});
export type TeamStats = z.infer<typeof teamStatsSchema>;

export const replayStatsSchema = z.object({
  version: z.number(),
  playlistId: z.number().nullable(),
  activeSeconds: z.number(),
  heatmapCols: z.number(),
  heatmapRows: z.number(),
  teams: z.array(teamStatsSchema),
  players: z.array(playerStatsSchema),
  demos: z.array(z.object({ time: z.number(), attacker: z.string().nullable(), victim: z.string() })),
});
export type ReplayStats = z.infer<typeof replayStatsSchema>;

export interface MetaPatch {
  favorite?: boolean;
  tags?: string[];
}

export const replaysApi = {
  list: () => call("replays_list", {}, replayListSchema),
  stats: (path: string) => call("replays_stats", { path }, replayStatsSchema),
  rename: (path: string, name: string) => call("replays_rename", { path, name }, replayEntrySchema),
  delete: (paths: string[]) => call("replays_delete", { paths }, z.number()),
  updateMeta: (id: string, patch: MetaPatch) => call("replays_meta_update", { id, patch }, replayMetaSchema),
};
