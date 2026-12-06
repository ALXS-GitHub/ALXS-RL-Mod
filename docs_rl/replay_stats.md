# Replays: file format notes and advanced stats

Code: `src-tauri/src/replays/` (parsing with the `boxcars` crate, 0.13). Checked
2026-12-06 on 74 local replays (builds 868.32 → 868.34, net versions 10 → 12):
all of them parse fully (header + network stream, every CRC checked).

## File layout and CRC

```
u32 header_size, u32 header_crc, header[header_size],
u32 content_size, u32 content_crc, content[content_size]
```

- Both CRCs are Rocket League's CRC-32 variant (poly `0x04C11DB7`, init
  `0x10340DFE` / `!0xEFCBF201` byte-swapped, xorout `0xFFFFFFFF`, not reflected):
  `boxcars::crc::calc_crc`.
- Header = `major, minor, [net_version if major > 865 && minor > 17], game type`
  then an Unreal property list (`name, type, u32 size, u32 index, value`, ended
  by `None`). Do not trust `size`: structs and arrays are walked (boxcars does
  the same). `ByteProperty` = enum name + value (`None` enum → 1 raw byte).
- Strings: positive length = Windows-1252 with NUL, negative = UTF-16LE code
  units with NUL. The game writes ASCII names as positive.
- Interesting header properties: `ReplayName` (absent when unnamed), `Id`
  (GUID = Epic file name), `MapName`, `Date` (`YYYY-MM-DD HH-MM-SS`),
  `MatchStartEpoch`, `MatchType` (`Online` / `Private` / `Tournament` /
  `Offline` …), `TeamSize`, `Team0Score`/`Team1Score` (absent when 0),
  `TotalSecondsPlayed`, `bForfeit`, `PlayerName` (who saved it), `PlayerStats`
  (per player: name, team, score, goals, assists, saves, shots, bot,
  platform), `Goals` (frame, player, team), `RecordFPS`, `NumFrames`. No rank
  and no MMR in recent replays.
- The playlist is not in the header: `ProjectX.GRI_X:ReplicatedGamePlaylist`
  (network, Int; 13 = ranked standard, 11 = ranked doubles…).

## Rename (in game)

Only the header changes: the `ReplayName` property is replaced (or inserted
before the header's `None` when the replay is unnamed), `header_size` and
`header_crc` are recomputed, the content section is copied byte for byte (so
the content CRC — used as the stats cache key — does not change). Re-encoding
a replay's existing name gives back the identical file (checked on every
local replay), and every renamed copy re-parses with all CRCs checked and the
same frame count. Refused while the game runs (it keeps its own replay
list); the file mtime is restored after the atomic write.

## Network stream quirks (builds 868.32–868.34)

- Rigid bodies (`RBActor_TA:ReplicatedRBState`) are sent only when they
  change: carry the last value forward. `boxcars` positions are uu,
  velocities uu/s.
- Every keyframe (`KeyframeDelay` = 10 s) re-announces all live actors with
  the **same actor ids** (new-actor without delete) and re-sends their
  attributes. Keep actor state when the archetype is the same, and only count
  events on a value change.
- `GameEvent_TA:ReplicatedStateName` is an index into the replay's name table:
  `Countdown`, `Active` (live play), `PostGoalScored`. Live play = state
  `Active` and a ball exists. The stream skips the goal replays (one big
  frame delta: deltas are capped at 0.25 s).
- `GameEvent_Soccar_TA:ReplicatedScoredOnTeam` = team conceding (255 = none).
- Player counters `PRI_TA:Match{Score,Goals,Assists,Saves,Shots,Demolishes}`
  exist everywhere; `BallTouches`, `BoostPickups`, `MatchTimesDemolished` only
  from 868.33/34. Touch counts use them when present.
- Boost: `CarComponent_Boost_TA:ReplicatedBoost` `{ grant_count, boost_amount }`,
  amount 0..255 (255 = 100 %, 85 at kickoff). `grant_count` is **not**
  replicated for the player who recorded the replay (stays 0), so pickups
  come from the pads instead: `VehiclePickup_TA:NewReplicatedPickupData`
  `{ instigator = car, picked_up }` (255 = available again). Matches the
  game's `BoostPickups` counter (1374 detected vs 1373 counted).
- Demolitions: `Car_TA:ReplicatedDemolish{,Extended,_CustomFX,GoalExplosion}`
  on the victim car (attacker / victim = car actor ids). The victim car's
  `Engine.Pawn:PlayerReplicationInfo` is cleared just before: cars remember
  their last player. Matches `MatchDemolishes` exactly (84 / 84).

## Stats (`replays::stats`, pure functions over `replays::timeline`)

Field constants (`replays::field`, standard Soccar):

| Constant | Value |
|---|---|
| side walls | x = ±4096 |
| back walls | y = ±5120 (blue defends −y) |
| corner walls | \|x\| + \|y\| = 8064 |
| ceiling | z = 2044 |
| thirds | y = ±5120 / 3 ≈ ±1707, seen from each team's side |
| on the ground | z < 30 (a resting car is at z ≈ 17) |
| on a wall | within 120 uu of a wall/corner/ceiling plane, above the ground |
| supersonic | speed ≥ 2200 uu/s |
| big / small pad | +100 % / +12 % |
| big pads (x, y) | (±3072, ±4096), (±3584, 0) |
| small pads | the 28 standard positions in `field::SMALL_PADS` |
| heatmap | 16 × 20 cells of 512 uu |

- **Time-based stats** count live play only, per player only while they have
  a (non-demolished) car; shares are of that played time.
- **Touches / possession**: a touch is a ball velocity jump ≥ 350 uu/s between
  two frames with a car centre within 280 uu of the ball (nearest car wins;
  same player within 0.25 s = one touch). Detects ~86 % of the game's own
  touch count (soft touches are missed), which is fine for possession timing;
  displayed touch counts use the game counter when the build has it.
  Possession: the last player to touch owns the ball until the next touch;
  reset at every stoppage.
- **Boost**: pad type = nearest standard pad within 500 uu of the car
  (fallback on non-standard maps: gain > 12 % + margin → big). Gain = full pad
  if the tank did not end full, else `min(pad, 100 % − before)`; wasted = pad −
  gain; "taken at 100" = before ≥ 254/255. `before` is the last replicated
  amount (can be stale by a few %). Average / time at 0 / time at 100 from the
  carried-forward amount.
- **Movement**: speed = |linear velocity|; ground / wall / air from the
  position (a car flying next to a wall counts as wall).
- **Positioning**: thirds and behind/in front of the ball along y from the
  team's side; average 3D distance to the ball.

Approximate / to tune: the hit thresholds, the wall margin, non-standard
arenas (Hoops, Dropshot, Labs) for pads, thirds and the heatmap outline,
modes without a ball state (very old replays use "ball awake + no goal
pending" as live play).
