import { describe, expect, it } from "vitest";
import type { ReplayEntry, ReplaySummary } from "./api";
import { DEFAULT_FILTERS, facets, filterReplays, kmh, modeKey, sortReplays } from "./lib";
import { mapLabel } from "./maps";

function entry(
  file: string,
  summary: Partial<ReplaySummary> | null,
  meta?: Partial<ReplayEntry["meta"]>,
): ReplayEntry {
  return {
    fileName: `${file}.replay`,
    path: `C:/Demos/${file}.replay`,
    sizeBytes: 1000,
    modifiedAt: "2026-11-01T10:00:00Z",
    error: null,
    meta: { favorite: false, tags: [], ...meta },
    summary: summary
      ? {
          id: file,
          name: null,
          map: null,
          date: null,
          matchType: null,
          playlistId: null,
          teamSize: 3,
          blueScore: 0,
          orangeScore: 0,
          durationSeconds: 300,
          forfeit: false,
          localPlayer: null,
          localTeam: null,
          result: null,
          players: [],
          goals: [],
          buildVersion: null,
          networkOk: true,
          ...summary,
        }
      : null,
  };
}

const list = [
  entry("a", {
    name: "Pinch",
    map: "cs_day_p",
    playlistId: 13,
    date: "2026-11-13T22:22:45",
    blueScore: 3,
    orangeScore: 1,
    result: "win",
    players: [
      {
        name: "Zom",
        team: 0,
        score: 0,
        goals: 0,
        assists: 0,
        saves: 0,
        shots: 0,
        bot: false,
        platform: null,
      },
    ],
  }),
  entry(
    "b",
    {
      name: "Wall read",
      map: "Stadium_P",
      matchType: "Private",
      date: "2026-11-20T10:00:00",
      durationSeconds: 400,
      result: "loss",
    },
    { favorite: true, tags: ["clips"] },
  ),
  entry("c", null),
];

describe("replay filters", () => {
  it("keys modes by playlist, then match type", () => {
    expect(list.map(modeKey)).toEqual(["p:13", "t:Private", "unknown"]);
  });

  it("searches names, players, map labels and tags", () => {
    const q = (query: string) => filterReplays(list, { ...DEFAULT_FILTERS, query }).map((r) => r.fileName);
    expect(q("zom")).toEqual(["a.replay"]);
    expect(q("champions")).toEqual(["a.replay"]);
    expect(q("CLIPS")).toEqual(["b.replay"]);
    expect(q("")).toHaveLength(3);
  });

  it("combines favourites, tags, result, map and dates", () => {
    const f = (p: Partial<typeof DEFAULT_FILTERS>) =>
      filterReplays(list, { ...DEFAULT_FILTERS, ...p }).map((r) => r.fileName);
    expect(f({ favorites: true })).toEqual(["b.replay"]);
    expect(f({ tag: "clips" })).toEqual(["b.replay"]);
    expect(f({ result: "win" })).toEqual(["a.replay"]);
    expect(f({ map: "stadium_p" })).toEqual(["b.replay"]);
    expect(f({ mode: "p:13" })).toEqual(["a.replay"]);
    expect(f({ from: "2026-11-14" })).toEqual(["b.replay"]);
    expect(f({ to: "2026-11-13" })).toEqual(["a.replay", "c.replay"]);
  });

  it("sorts by date, duration, score and name", () => {
    const s = (k: Parameters<typeof sortReplays>[1], d: Parameters<typeof sortReplays>[2]) =>
      sortReplays(list, k, d).map((r) => r.fileName[0]);
    expect(s("date", "desc")).toEqual(["b", "a", "c"]);
    expect(s("duration", "desc")[0]).toBe("b");
    expect(s("score", "desc")[0]).toBe("a");
    expect(s("name", "asc")).toEqual(["c", "a", "b"]);
  });

  it("collects facets", () => {
    const f = facets(list);
    expect(f.modes).toEqual(["p:13", "t:Private", "unknown"]);
    expect(f.tags).toEqual(["clips"]);
    expect(f.maps.map((m) => m.key).sort()).toEqual(["cs_day_p", "stadium_p"]);
  });
});

describe("labels", () => {
  it("names known arenas and cleans unknown codenames", () => {
    expect(mapLabel("STADIUM_10A_P")).toBe("DFH Stadium (10th Anniversary)");
    expect(mapLabel("Some_New_Arena_P")).toBe("Some New Arena");
    expect(mapLabel(null)).toBe("—");
  });

  it("converts speeds", () => {
    expect(kmh(2200)).toBeCloseTo(79.2);
  });
});
