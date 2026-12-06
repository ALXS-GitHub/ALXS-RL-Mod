# Meshes: SkeletalMesh (car bodies) and StaticMesh (ball, wheels)

Found on the 2026-12 build (package version 868, licensee 34) while building
the 3D preview (`src-tauri/src/upk/{mesh,skeletal_mesh,static_mesh}.rs`,
`src-tauri/src/models/`). Bodies are AES-ECB or fully encrypted (CTR)
packages: `Package::open` + `Body` as for textures. References: umodel
(`UnMesh3.cpp`) for the UE3 field order; everything below was checked byte by
byte on the real files.

## Where the meshes are

| Target | Package | Mesh | Skin material slot |
|---|---|---|---|
| Octane | `Body_Octane_SF.upk` | `Body_Octane_PremiumSkin_SK` | 1 `MIC_Body_Octane` |
| Dominus | `Body_MuscleCar_SF.upk` | `Body_Dominus_PremiumSkin_SK` (the package also has the older `Body_MuscleCar_SK`, same sections) | 0 `Body_MuscleCar_MIC` (`SkinMaterialIndex` omitted) |
| Fennec | `body_grain_SF.upk` | `Body_Grain_SK` (+ static `Body_Grain_Lenses_SM`) | 1 `MIC_Body_Grain` |
| Venom | `Body_Venom_SF.upk` | `Body_Venom_PremiumSkin_SK` | 1 `Body_Venom_MIC` |
| Road Hog | `Body_Rhino_SF.upk` | `Body_TruckTruck_SK` | 1 `Body_TruckTruck_MIC` |
| Esper | `Body_NeoBike_SF.upk` | `Body_NeoBike_SK` | 1 `Body_NeoBike_MIC` |
| Ball | `GameInfo_Soccar_SF.upk` | static `Ball_DefaultBall00` (`MAT_Ball_V3`, texture `Ball_Default00_D`) | — |
| Default wheel | `Startup.upk` | static `WHEEL_Star_SM` (`Wheel_OEM_MIC`) | — |

Always go through the body's `ProductAsset_Body_TA` export (not the `_Dev`
one): `Mesh` (ObjectProperty) is the mesh the game draws — the
`*_PremiumSkin_SK` export is the current Octane / Venom mesh, while
`Startup.upk` still carries an older `Body_Octane_SK` (forced export, same UV0
layout). `SkinMaterialIndex` is the material slot the decal skin goes on
(omitted when it equals the class default, as on the Dominus: slot 0).
`FrontAxle` / `BackAxle` (struct `VehicleAxleSettings`, tagged) hold
`WheelMeshRadius`, `WheelWidth`, `WheelMeshOffsetSide`, `WheelRadius`
(Octane front: 12.5, 11.5, 0.25, 12.5 cm).

Bodies have no wheel geometry, only bones per corner (`FL`, `FR`, `BL`, `BR`):
`*_WheelTranslation_jnt` → `*_Pivot_jnt` → `*_Disc_jnt` → `*_Disc_geo_jnt`,
`*_Brakepad_jnt`, plus shocks and axle shafts. The wheel sits at the disc
bone (Venom's rear discs are 10 cm outside their translation bone). The
default wheel `WHEEL_Star_SM` is 32.6 cm across, 14.5 cm wide, axle along Y,
rim face towards +Y (right side): scale it to `WheelMeshRadius`, mirror Y on
the left.

## Common pieces

- **Bulk arrays** (`TArray::BulkSerialize`): `i32 element_size · i32 count ·
  data`. Vertex and index buffers use them.
- **Inline bulk data** (`FUntypedBulkData`, e.g. `RawPointIndices`, the static
  mesh raw triangles): `u32 flags · i32 elements · i32 size_on_disk`; when
  empty (flags `0x10000`, size 0) there is **no** file offset — 12 bytes, as
  for a texture's empty `SourceArt`.
- **FPackedNormal**: 4 bytes, `b / 127.5 - 1`. Vertices store `TangentX` then
  `TangentZ` (= the normal; `w` = binormal sign). No `TangentY`.
- **UVs**: half floats (IEEE binary16) unless `bUseFullPrecisionUVs`.
- Positions are centimetres in Unreal axes: X forward, Y right, Z up
  (left-handed).

## SkeletalMesh (after the tagged properties)

```text
FBoxSphereBounds   origin(3f) extent(3f) radius(f)            28
TArray<i32>        Materials (ObjectIndex, imports for MICs)
FVector, FRotator  MeshOrigin, RotOrigin                     24
TArray<FMeshBone>  RefSkeleton, 52 bytes each:
                   FName(8) u32 flags FQuat(16) FVector(12)
                   i32 NumChildren i32 ParentIndex FColor(4)
i32                SkeletalDepth
TArray<LOD>        LODModels (1 on every body)
```

LOD (`FStaticLODModel`):

```text
TArray<Section>    13 bytes: u16 MaterialIndex · u16 ChunkIndex ·
                   u32 BaseIndex · u32 NumTriangles · u8 TriangleSorting
IndexBuffer        i32 NeedsCPUAccess (1) · u8 DataTypeSize (4) ·
                   bulk array (element 4: 32-bit indices)
TArray<u16>        UsedBones
TArray<Chunk>      i32 BaseVertexIndex · TArray rigid (0) · TArray soft (0) ·
                   TArray<u16> BoneMap · i32 NumRigid · i32 NumSoft ·
                   i32 MaxBoneInfluences
i32 Size · i32 NumVertices
TArray<u8>         RequiredBones
bulk data          RawPointIndices (empty, 12 bytes)
i32                NumTexCoords
GPU vertex buffer  i32 NumTexCoords · i32 bUseFullPrecisionUVs (0) ·
                   i32 bUsePackedPosition (1, ignored on PC) ·
                   FVector MeshExtension · FVector MeshOrigin ·
                   bulk array of vertices (28 + 4 × NumTexCoords bytes):
                   TangentX(4) TangentZ(4) bones u8[4] weights u8[4]
                   Position FVector(12) UV half2 × NumTexCoords
-- not read: vertex colours (if bHasVertexColors), TArray extra influences,
   adjacency index buffer (same layout, 12 indices per triangle), rest.
```

Packed positions are a console thing: PC vertices keep a full `FVector` even
though the flag says 1 (umodel does the same). The cooked CPU vertex arrays
of the chunks are always empty.

## StaticMesh (after the tagged properties)

```text
FBoxSphereBounds (28) · i32 BodySetup
kDOP tree          FBox root without IsValid (24) · bulk nodes (6 bytes) ·
                   bulk triangles (8 bytes)
i32                InternalVersion (18)
i32 × 4            zero on every cooked mesh (source data / simplification
                   flags); the parser searches the LOD list in the next
                   words instead of trusting the count
TArray<LOD>:
  bulk data        raw triangles (empty, 12 bytes)
  TArray<Section>  i32 Material (ObjectIndex) · i32 EnableCollision ·
                   i32 OldEnableCollision · i32 EnableShadowCasting ·
                   i32 FirstIndex · i32 NumTriangles · i32 MinVertexIndex ·
                   i32 MaxVertexIndex · i32 MaterialIndex ·
                   TArray<(i32 BaseIndex, i32 NumPrimitives)> fragments ·
                   u8 LoadPerInstanceData
  positions        i32 stride (12) · i32 count · bulk FVector array
  UV stream        i32 NumTexCoords · i32 stride · i32 count ·
                   i32 bUseFullPrecisionUVs · bulk array
                   (TangentX(4) TangentZ(4) UV × n)
  colour stream    i32 stride · i32 count · bulk array only if count > 0
  i32 NumVertices
  index buffer     bulk array of u16
  wireframe, adjacency index buffers (often empty) …
```

## UV channels

- Bodies have 2 UV sets (Octane 3). **UV0 is the skin / decal channel**: the
  hybrid `1_Diffuse_Skin` + `2_Diffuse_Skin_Mask`, AlphaConsole `Diffuse` /
  `Skin`, the stock skins' `_RGB` masks are all in UV0 space, in [0, 1].
  Proof: rasterising the Octane body section's UV0 triangles over the
  AlphaConsole Octane template gives the template's islands exactly (UV2
  differs on the top half); Blender renders of the converted packs (portrait
  on the roof, names readable on both flanks and the hood) and of every
  body's donor / stock skin texture land coherently, windows included
  (`tools/render_model.py`).
- UV1 is a tiling detail channel (values in ±100). Octane's UV2 is another
  [0, 1] layout (not the decal one).
- The ball's single UV set matches `Ball_Default00_D`.
- Chassis / wheel textures (`Diffuse` parameter of their MIC) use UV0.

## Axis conversion to glTF

`gltf = (-ue.y, ue.z, ue.x) / 100` (metres, Y up, +Z = car front, −X = car
right). The map has determinant −1, which is the left- to right-handed
change: the model is not mirrored (lettering of the decals reads correctly).
Normals map the same way without the scale. RL's index order is already
counter-clockwise after that map (99.5 % of the Octane's triangles agree with
`TangentZ`); `models::assemble::orient_triangles` checks it per part anyway.
UVs need no flip: glTF and Unreal both put (0, 0) at the image's top-left.
