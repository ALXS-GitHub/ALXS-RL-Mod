# Cross-body hybrid decals (Venom, Road Hog, Esper) — ARM-11, 2026-12-06

Hybrid decals (art `1_Diffuse_Skin` + zones `2_Diffuse_Skin_Mask` on the stock
`Body_Paintable_Diffuse_Mat`, validated on the Octane 2026-09-27) need a donor
decal built on that material. Venom, Road Hog and Esper have none, so the
Octane donor `skin_octane_classylady` (Shmeedian) is pointed at their body.
Code: `decals::cross_body`, `decals::targets::Retarget`, `upk::repoint`.
Status: built and checked offline, **not tested in game yet**.

## No native donor (scan)

`cargo run --release --example cross_body_probe -- <keys> scan <CookedPCConsole> 31 25 1317`
opens every package declaring `ProductAssetReferenceBody_TA` and keeps those
whose body id is Venom (31), Road Hog (25) or Esper (1317). 36 decals; all
use `Body_Paintable_Mat` (one `Skin` mask) except `skin_venom_flug`
(**Sneaky 7**, Venom): `Body_Paintable_Diffuse_Mat` with art but no
`2_Diffuse_Skin_Mask` binding and forced colours (`ForcedTeamColors`,
`ForcedCustomColor`, `bTeamFinishDisabled`). The premium skin packages
(`body_venom_premium_skins_SF`, `body_rhino_premium_skins_SF`; none for the
Esper) only hold `UberSkin_V1_Mat` MICs and chassis MICs. The `Rhino2`
packages are Road Hog XL (1300), not Road Hog.

Body ids (AlphaConsole `BodyID`, also `ProductAssetReferenceBody_TA.ProductID`
in the stock decals): Venom 31, Road Hog 25, Esper 1317.

## What ties a decal to its body

Dump with `cross_body_probe -- <keys> <pkg>` (`DEEP=1` for nested properties):

| | ClassyLady (Octane) | stock Venom decal |
|---|---|---|
| MIC `Diffuse` | import `Body_Octane_Textures.Pepe_Body_D` | export copy `Body_Venom_Textures.Venom_Body00_D` |
| MIC `BodyMasks` | import `…Pepe_Body_BlankSkin` | export copy `…Venom_Body_BlankSkin` |
| MIC `CurvaturePack` | import `…Body_Octane_Curvature_New` | export copy `…Body_Venom_Curvature` |
| `BodySettings[0].AdditionalBodyParameters[0].Material` | import `Body_Octane.OctaneChassis_MIC` | export copy `Body_Venom.VenomChassis_MIC` |
| `ProductAssetReferenceBody_TA.ProductID` | 23 | 31 |

`MaterialParams` structs are empty in both. Nothing else is body-specific:
`Body_Paintable_Diffuse_Mat` is exported in the package (outer
`Vehicle_Parent_Materials`), the art and zones are local textures, and the
paint attribute (`ProductAttribute_PaintSettings_TA.MaterialGroups`) points
at the `_Painted` MIC by object index.

The texture each parameter must get is what the body's own MIC binds in its
body package (`Body_<x>_MIC`):

| body | package | `Diffuse` | `BodyMasks` | `CurvaturePack` | chassis MIC |
|---|---|---|---|---|---|
| Venom | `Body_Venom_SF` | `Body_Venom_Textures.Venom_Body00_D` | `Body_Venom_Textures.Venom_Body_BlankSkin` | `Body_Venom_Textures.Body_Venom_Curvature` | `Body_Venom.VenomChassis_MIC` |
| Road Hog | `Body_Rhino_SF` | `Body_TruckTruck.Body_TruckTruck_D` | `Body_TruckTruck.Body_TruckTruck_BlankSkin` | `Body_TruckTruck.Body_TruckTruck_Curvature` | `Body_TruckTruck.Chassis_TruckTruck_MIC` |
| Esper | `Body_NeoBike_SF` | `Body_NeoBike.Anim.NeoBike_Car_Body_D` | `Body_NeoBike.Anim.NeoBike_Body_BlankSkin_RGB` | `Body_NeoBike.Anim.NeoBike_Body_Curvature` | `Body_NeoBike.MIC_Chassis_JJ_NeoBike` |

Formats match the Octane's (`_D` and `BlankSkin` DXT5 2048, curvature DXT1
2048), so the compiled shaders sample them the same way. Stock Esper decals
list no chassis MIC; the Esper's own `MIC_Chassis_JJ_NeoBike` is used (the
params applied to it are empty).

## The transformation

1. `upk::repoint` moves the imports (header only, same file size): the
   import keeps its index (body references follow), its object name points
   at an entry holding the new name and its outer at the import whose new
   path is the parent. Esper's textures sit one level deeper: the
   `Body_Octane_Textures` package import becomes `Anim` under the
   `Body_Octane` import renamed `Body_NeoBike`. Road Hog's chassis MIC is
   re-parented under the moved textures package (`Body_TruckTruck`); the
   donor's `Body_Octane` package import stays, unused.
2. Name slots (the table cannot grow): names go into entries nothing in the
   header references any more, best fit, longest names first. The raw body
   scan flags `(index, 0)` pairs, which for small indices are mostly plain
   integers, so it is refined by walking every export's tagged properties:
   names seen there are never recycled; names only the raw scan flags are
   reused only if they are old names of the moved imports. When room is
   still short, ClassyLady's own texture exports are renamed `Texture2D_0..2`
   (class name entry + instance number, like UE3's unnamed objects): nothing
   looks them up by name. All three bodies need that.
3. `ProductID` 23 → target body id (one int in the body, block recompressed
   within its budget).
4. The regular hybrid build (`pipeline::build_hybrid`): package names →
   target slot (in place: target names must not be longer than
   `skin_octane_classylady`), art and zones into `AlxsDecal.tfc`, header
   re-encrypted with the target's key.

Esper's **Super F3** (`Skin_NeoBike_FormulaIII`) is not offered: its name is
one character longer than the donor's, and the re-pointed package name took
`TrimSheet1Mirrored_Opacity`, a slot the body uses (`rename::apply_all` falls
back to such slots with a warning). Universal targets longer than
`skin_autobds_00` hit the same fallback: checked 2026-12-06, 8 of 11 of them
overwrote `TertiaryMaterial_Color`, `TeamFinishToApply`,
`TertiaryMaterial_ControlA` or `TrimSheet1Mirrored_Opacity`. Fixed by taking
the longest-named universal (`skin_autospacestationgaming_00`, same 38
imports / 112 exports) as donor, and `pipeline::build_swap` now refuses any
rename that recycles a slot the body uses. Real-file check:
`cargo test renames_never_recycle_used_slots -- --ignored` (with `RL_COOKED`,
`ALXS_KEYS`). Karmine Corp (`skin_autokarminegroup_00`) is not a target: no
key opens it yet.

## Offline checks (pass)

`RL_COOKED=<CookedPCConsole> ALXS_KEYS=<keys.txt> cargo test --release cross_body -- --ignored`
builds every target of the three bodies and checks: same size as the
donor; opens with our engine; key = the stock target's key; target package
names present; `ProductID` = body id; each moved import exists as an export
of the body package with the same class (Package / Texture2D /
MaterialInstanceConstant); every import a MIC parameter binds is either a
body-package export or a `Vehicle_Parent_Textures` one; `1_Diffuse_Skin` and
`2_Diffuse_Skin_Mask` bound to local textures. `cross_body_probe build` writes
the same files to a scratch folder for inspection.

## Main risk: load order

Psyonix's non-Octane decals carry **copies** of the body textures and chassis
MIC (seek-free cooking duplicates everything not in `Startup.upk`); only the
Octane's are imported, because they live in `Startup.upk`. Our imports
resolve only if the body package (`Body_Venom_SF`…) is in memory when the
decal package loads. That holds in the garage (the car is loaded before a
decal is equipped) and most likely when a loadout loads (body slot first),
but is not guaranteed. A stock scan (`cross_body_probe foreign`) finds a few
shipped decals importing objects absent from `Startup.upk`
(`skin_octane_bouncecube` → `Body_Import.Body_Import00_D`…), so an unresolved
import is most likely not fatal: the texture would be missing (default
texture: wrong shading, not a crash).

If the game shows Octane-like shading or a checker on the body, the next
step is a self-contained donor: copy the body textures into the package as
exports with the stock paths, like Psyonix does (needs adding exports, or a
donor with enough spare texture exports).

## In-game test

Library pack `ALXS Hybrid Test` (`examples/decal_test_pack.rs`), folders
`Venom`, `Roadhog`, `Esper`: rainbow art (hue along X, dark 128 px checker),
zones = 160 px horizontal bands red / green / black. Apply it on the
Decals page, equip the hijacked decal in game (Venom/Road Hog: **Flames**,
Esper: **Neo** by default). Expected: the rainbow in its own colours on the
black bands, the primary colour on the red bands, the accent colour on the
green bands, laid out along the body's decal UVs; the body keeps its normal
shading (no blotches, no checker other than ours) and its chassis looks
stock. AlphaConsole packs already in the library for these bodies (Born To
Be Itzy and Yuna Itzy on Venom, Yuna Itzy on Road Hog, Fast and Furious on
Esper) become applicable too.
