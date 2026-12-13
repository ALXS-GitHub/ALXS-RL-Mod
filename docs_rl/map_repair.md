# Custom map repair (moved arena objects)

## Symptom

Custom UDK maps (Workshop / bakkesplugins / Lethamyr) loaded on the
2026-11 build (`++Prime+Update60.1`, package licensee 34) show surfaces as a
**blue and grey checkerboard** (walls, skies…), although they worked before
Easy Anti-Cheat (April 2026). `Launch.log` reports nothing.

## Cause (verified 2026-11-27)

- Maps reuse stock arena objects by **import path**, e.g. Minigolf's walls
  use `EuroStadium_P.FutureTech.Materials.ForceField_Mat`, skies use
  `Park_P.Proto_World01.SM.SkySphere01`.
- Psyonix updates **move or rename** such objects. `ForceField_Mat` is no
  longer in `EuroStadium_P` (Mannfield now has `ForceField_HexGage_Mat`, a
  team-coloured hex shield) but still exists, unchanged, in
  `CHN_Stadium_Cage.upk` and `TutorialTest_K.upk`. `SkySphere01` moved to
  `Startup.upk` (top-level package `Proto_World01`, always loaded).
- A missing import resolves to nothing; the surface renders with
  `EngineMaterials.DefaultMaterial`, whose `DefaultDiffuse` is the blue/grey
  checker (extracted from `Startup.upk`). No warning is logged.
- Ruled out: the Workshop Textures pack (present and loaded; removing it
  changes nothing), shader compiling (RL cannot compile at runtime; the
  base materials maps instance — `EngineDebugMaterials.TexturePaint_2Tex_Color`
  etc. — are still cooked in `Startup.upk` with their parameters and
  `bUsedWithStaticLighting`), the licensee 33/34 container changes.
- Not repairable by re-pointing: objects that only exist in the UDK pack
  (uncooked, no shader map in `RefShaderCache`), e.g.
  `Engine_MI_Shaders.M_Shader_SimpleTranslucent` (Yoshi Circuit) and
  `MapTemplates.Sky.M_Procedural_Sky_*`; packs from map makers
  (`LethNeonHeightsPack`, `4v4MapPack`); packages Psyonix removed
  (`grass_textures`, `PostProcess`, `FXActorEvents`).

## Repair (`maps::repair`)

Pure function of (original package, mapping version) → identical bytes for
every player. Uncompressed UDK packages only (licensee 0, no chunks).

- For each rule `{from, to, class}` matching an import (path compared
  case-insensitively, class exact): the import keeps its index; its outer
  chain is rebuilt from reused or appended `Core.Package` imports and its
  object name re-pointed. A target in an always-loaded file (`Startup`,
  `Engine`, `TAGame`, `Core`) is written top-level (`Proto_World01.SM…`);
  otherwise the file name becomes the top package (`CHN_Stadium_Cage.FutureTech…`),
  which the game loads on demand.
- New names and imports are **appended** to their tables. Every absolute
  offset after the insertion points is shifted: summary
  (`TotalHeaderSize`, import/export/depends/guids/thumbnail offsets, name
  and import counts, last generation's name count), each export's
  `SerialOffset`, the thumbnail table, and **inline bulk data**: UE3 bulk
  headers (`flags u32, count i32, size i32, offset i32`) inside export data
  store their own absolute file offset — for inline data `offset ==
  header position + 16`, which is how they are found. Missing this step
  turns every texture white (first prototype).
- Verified on 16 library maps: re-auditing the repaired files resolves all
  45 moved references; every export is byte-identical to the original once
  bulk offsets are neutralised.

Storage: the original package is never modified; each repair is
`repaired/v<N>.upk` + `repaired/v<N>.json` (fixes, source and result
SHA-256) in the map folder, so several mapping versions can coexist and the
user picks the variant (original or vN) per install / host.

## Building a new mapping version

1. Index the game: `cargo run --release --example asset_probe -- <keys.txt> index <CookedPCConsole> game_index.tsv`
   (~10 s, ~300k objects; packages whose AES key is unknown are skipped).
2. Dump each map's imports: `asset_probe <keys.txt> imports <map.upk> > <name>.imports`.
3. `python tools/map_repair_audit.py game_index.tsv <imports_dir> <CookedPCConsole> v`
   lists moved / same / gone references; `… rules` prints the moved ones as
   rules. Review `same` entries by hand (renamed objects).
4. Copy the previous `src-tauri/src/maps/repair_mappings/vN.json` to
   `v(N+1).json`, add the rules, add it to `repair::mappings()`. Never edit a
   released version: friends with that version must produce the same file.
5. Check a map end to end: `cargo run --release --example map_repair_check -- <map.upk> <N> <out.upk>`
   prints the fixes and writes the repaired package (dump its Kismet to
   verify the patched links).

## Kismet patches (behaviour changes, `maps::kismet`)

Some maps break because the game's behaviour changed, not its assets.
Found on Eversax Olympics 2 (2026-12-10, build 261031.63733.533021),
by decompiling `TAGame.upk` bytecode (RL uses a few non-standard tokens:
`0x19` context takes an extra byte, `0x5e` prefixes null-checked contexts,
`0x09` assert carries a message and returns a bool):

- **Free Play reset needs a ball.** `PlayerController_TA.PlayerResetTraining`
  goes through `FreeplayCommands_TA` whenever the player has a
  `FreeplaySessionManager`. `ActivateFreeplayCommand` starts with
  `if (!assert(Ball != none)) return;` (`Ball = SoccarGame.GameBalls[0]`,
  log: `Assertion failed, line 92`). With a ball it calls `ResetTraining`
  (`GotoGameState(InitialEventState)` + `StartNewRound`: `ResetBalls`,
  `ResetPlayers` → `DestroyCars` + `RestartPlayer`), the same as the old
  `Mutator_Freeplay_TA.HandlePlayerResetTraining` path. Without a ball,
  nothing happens. The manager is not created for the `Workshop` playlist
  (`Mutator_Freeplay_TA.HandlePlayerAdded`, unless `-EnableWorkshopFreeplayCommands`)
  or without a playlist, but a Labs swap launched from the Free Play menu
  has the Free Play playlist.
- **Respawns ignore a moved `DynamicPlayerStart_TA`.** `Team_Soccar_TA.InitSpawnPoints`
  builds the spawn lists once (plus mirrored spots), so a car respawns at
  the load-time spawn, not where Kismet teleported the player start.
  Checkpoint maps that move their player start and rely on the respawn
  (reset = back to the challenge start) send the car back to the lobby.
- `SeqEvent_CarSpawned_TA` still fires on every respawn (during
  `SpawnCar`/`Possess`, before `MoveToGround`); Kismet runs afterwards.

A patch re-points links between existing Kismet objects (no new object):
`setOutput` (ops fired by an output, `path#inputIndex`), `setVariables`
(variables read by a variable link) and `setObject` (the actor a
`SeqVar_Object` holds, `ObjValue`, inserted when the variable is empty;
`from` is `""` then). Each edit states its `from` links; a
patch applies only if every edit matches, so it cannot touch another map or
version. Edited exports change size: following export offsets, inline bulk
offsets and the thumbnail table are shifted (`kismet::rebuild`). Patches
live in the mapping (`"kismet": [...]`), after the import rules.

Eversax Olympics 2 (`EverOlympics2.udk`, bakkesplugins #60 v1.2, mapping v2):

1. Respawn at the map's start: the unused `Flick.SeqEvent_CarSpawned_TA_1`
   (its only link went to a dead `CompareInt`) now fires the unused
   `Shooting.SeqAct_Teleport_17` (player 0), whose destination is now
   `DynamicPlayerStart_TA_0`. Every respawn lands where the map put its start,
   as before.
2. Always a ball: wherever the map removes every ball and adds none
   (`AddGameBall` *DestroyAll* with no *Add* after: hub `97→102`, end of
   challenge `88` "Reset your car…", `5`, `Parkour 95`, `Tube 4/5/82`),
   `AddGameBall_TA_97` adds one at `PathNode_Dynamic_103` (the Flick ball
   spot, out of sight of the hub; Flick destroys and respawns its own ball).

Immortals Progressive Island (`IPI`, Lethamyr, 2024-10, mapping v3):

- Every car spawn runs `SeqEvent_CarSpawned_TA_0` → `SeqAct_AttachToActor_0`
  → `SeqAct_AddGameBall_TA_4` *DestroyAll*: no ball outside a challenge, so
  every Free Play reset hit the assert (`Launch.log` 2026-12-13). Same for
  the other *DestroyAll* (`_2`, `_9`, `_21`).
- Patch: the dead `SeqAct_AddGameBall_TA_28` (asleep, `bWake` 0, its *Added*
  link to the dead Wake `_24` cut) adds a ball at `TriggerVolume_292`
  (0, 0, -17976): under the hub (player start Z ≈ -6600), no Kismet event on
  that volume. Fired by the unused `SeqEvent_LevelLoaded_3` and after each
  *DestroyAll*. A reset then destroys every ball, spawns one (no Pylon: field
  centre), respawns the car, whose spawn destroys it and re-adds the hidden
  one; the map's `OnSpawn` remote event puts the car back in the current
  challenge as before.
- Positions: actor `Location` follows a state frame in actor exports; scan
  for the first tagged property instead of skipping 4 bytes.
- Not changed: `IPI_World_Support.physmats.StickyWalls` (9 interp actors) is
  not shipped with the map (Lethamyr's editor package), so it never loaded
  for players either. `PhysicalMaterials.Collision_Sticky` (Startup) would be
  the stock equivalent if it is ever wanted.

### Map Expansion Plugin (progress saves)

IPI and Immortals Progressive Tower (Lethamyr) save through BakkesMod's **Map Expansion
Plugin** (MEP): the plugin fires the remote event `MEPLoaded`, the map writes
commands in the named string `mepcommand` (`loaddata IPIData4`,
`savedata FirstTime?,TotalStars,… IPIData3`) and the plugin reads/writes the
named Kismet variables to `%APPDATA%\bakkesmod\bakkesmod\data\expansion\<name>.data`
(text blocks `{ KismetVar:<name> Type:Bool|Int|String Value:<v> }`).
`bmcommand` is the same for BakkesMod console commands (`boost set amount 0`).
Nothing in the game can persist Kismet state, so saving needs BakkesMod:
verified 2026-12-10 that BakkesMod (injector 33, API 95) and MEP still load in
a no-EAC game and fire `MEPLoaded` on a Labs swap. The app starts BakkesMod
with "Play offline" for such maps (`MapEntry.map_expansion`).

Tools used: a Python UDK reader + Kismet graph dump (export props, output
and variable links, predecessors) and a bytecode lister for TAGame
functions; keep this approach for other maps.
