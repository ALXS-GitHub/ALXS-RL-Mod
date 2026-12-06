//! `SkeletalMesh` exports (car bodies): materials, reference skeleton and
//! the bind-pose geometry of LOD 0.
//!
//! Native layout after the tagged properties (Rocket League, package
//! version 868 / licensee 32–34; see `docs_rl/skeletal_mesh.md`):
//!
//! ```text
//! FBoxSphereBounds (28) · TArray<i32> Materials · FVector MeshOrigin ·
//! FRotator RotOrigin · TArray<FMeshBone> RefSkeleton (52 bytes each) ·
//! i32 SkeletalDepth · TArray<FStaticLODModel> LODModels
//! ```
//!
//! LOD 0 is read up to its GPU vertex buffer; the rest (vertex colours,
//! extra influences, adjacency, the other LODs) is not needed.

use crate::upk::error::{UpkError, UpkResult};
use crate::upk::mesh::{
    self, half_to_f32, packed_normal, read_bulk_array, read_count, skip_bulk_data, MaterialSlot,
    MeshGeometry, MeshSection,
};
use crate::upk::names::NameTable;
use crate::upk::package::{Body, Package};
use crate::upk::reader::Reader;
use crate::upk::tables::Export;

const MAX_BONES: usize = 2048;

/// One bone of the reference skeleton, relative to its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Parent bone index (the root is its own parent: 0).
    pub parent: usize,
    /// `(x, y, z, w)`.
    pub orientation: [f32; 4],
    pub position: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct SkeletalMesh {
    pub name: String,
    pub materials: Vec<MaterialSlot>,
    pub bones: Vec<Bone>,
    /// LOD 0.
    pub lod: MeshGeometry,
}

impl SkeletalMesh {
    /// Bind-pose position of every bone in mesh space (parents composed).
    pub fn bone_positions(&self) -> Vec<[f32; 3]> {
        let mut rot: Vec<[f32; 4]> = Vec::with_capacity(self.bones.len());
        let mut pos: Vec<[f32; 3]> = Vec::with_capacity(self.bones.len());
        for (i, b) in self.bones.iter().enumerate() {
            // Parents always precede their children in UE3 skeletons; a
            // malformed parent falls back to the bone's own local transform.
            if i == 0 || b.parent >= i {
                rot.push(b.orientation);
                pos.push(b.position);
                continue;
            }
            let (pr, pp) = (rot[b.parent], pos[b.parent]);
            let off = rotate(pr, b.position);
            pos.push([pp[0] + off[0], pp[1] + off[1], pp[2] + off[2]]);
            rot.push(quat_mul(pr, b.orientation));
        }
        pos
    }

    /// Index of the first bone whose name satisfies `pred`.
    pub fn find_bone(&self, pred: impl Fn(&str) -> bool) -> Option<usize> {
        self.bones.iter().position(|b| pred(&b.name))
    }
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Rotates `v` by the unit quaternion `q` (`q v q*`).
fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    // t = 2 · (q.xyz × v)
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

/// Reads a `SkeletalMesh` export of `pkg`.
pub fn read(pkg: &Package, body: &Body, export: &Export) -> UpkResult<SkeletalMesh> {
    let (pos, end) = mesh::export_span(body, export)?;
    let buf = &body.data[..end];
    let start = mesh::native_start(buf, pos, &pkg.names)?;
    parse(buf, start, &pkg.names, &export.object_name, &|o| {
        mesh::material_slot(o, pkg)
    })
    .map_err(|e| match e {
        UpkError::Mesh(m) => UpkError::Mesh(format!("{}: {m}", export.object_name)),
        UpkError::Truncated(w) => UpkError::Mesh(format!(
            "{}: truncated while reading {w}",
            export.object_name
        )),
        other => other,
    })
}

/// Parses the native part of a skeletal mesh starting at `start` (just past
/// the property block). `slot` resolves a material ObjectIndex.
pub fn parse(
    buf: &[u8],
    start: usize,
    names: &NameTable,
    name: &str,
    slot: &dyn Fn(i32) -> MaterialSlot,
) -> UpkResult<SkeletalMesh> {
    let mut r = Reader::at(buf, start);
    r.skip(28, "bounds")?;
    let material_count = read_count(&mut r, "materials")?;
    let mut materials = Vec::with_capacity(material_count.min(256));
    for _ in 0..material_count {
        materials.push(slot(r.i32("material")?));
    }
    r.skip(24, "mesh origin")?;

    let bone_count = read_count(&mut r, "skeleton")?;
    if bone_count == 0 || bone_count > MAX_BONES {
        return Err(UpkError::Mesh(format!("{bone_count} bones")));
    }
    let mut bones = Vec::with_capacity(bone_count);
    for _ in 0..bone_count {
        let bone_name = names.get(r.i32("bone")?).to_string();
        r.skip(4 + 4, "bone")?; // name number, flags
        let mut f = [0f32; 7];
        for v in &mut f {
            *v = f32::from_bits(r.u32("bone")?);
        }
        let _children = r.i32("bone")?;
        let parent = r.i32("bone")?;
        r.skip(4, "bone")?; // editor colour
        if parent < 0 || parent as usize >= bone_count {
            return Err(UpkError::Mesh(format!("bone {bone_name}: parent {parent}")));
        }
        bones.push(Bone {
            name: bone_name,
            parent: parent as usize,
            orientation: [f[0], f[1], f[2], f[3]],
            position: [f[4], f[5], f[6]],
        });
    }
    let _depth = r.i32("skeletal depth")?;
    if read_count(&mut r, "LOD models")? == 0 {
        return Err(UpkError::Mesh("no LOD".into()));
    }
    let lod = parse_lod(&mut r, materials.len())?;
    lod.validate(name)?;
    Ok(SkeletalMesh {
        name: name.to_string(),
        materials,
        bones,
        lod,
    })
}

/// `FStaticLODModel` up to and including its GPU vertex buffer.
fn parse_lod(r: &mut Reader<'_>, material_count: usize) -> UpkResult<MeshGeometry> {
    // Sections: u16 material · u16 chunk · u32 first index · u32 triangles · u8 sorting.
    let section_count = read_count(r, "sections")?;
    let mut sections = Vec::with_capacity(section_count.min(256));
    for _ in 0..section_count {
        let material = r.u16("section")? as usize;
        let _chunk = r.u16("section")?;
        let first_index = r.u32("section")? as usize;
        let triangles = r.u32("section")? as usize;
        let _sorting = r.u8("section")?;
        if material >= material_count.max(1) {
            return Err(UpkError::Mesh(format!(
                "section material {material} of {material_count}"
            )));
        }
        sections.push(MeshSection {
            material,
            first_index,
            triangles,
        });
    }

    // Index buffer: i32 NeedsCPUAccess · u8 DataTypeSize · bulk array.
    let _cpu = r.i32("index buffer")?;
    let _type_size = r.u8("index buffer")?;
    let ib = read_bulk_array(r, "index buffer")?;
    let indices: Vec<u32> = match ib.element_size {
        4 => ib
            .data
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        2 => ib
            .data
            .chunks_exact(2)
            .map(|c| u32::from(u16::from_le_bytes([c[0], c[1]])))
            .collect(),
        _ if ib.count == 0 => Vec::new(),
        n => return Err(UpkError::Mesh(format!("{n}-byte indices"))),
    };

    let used_bones = read_count(r, "used bones")?;
    r.skip(used_bones * 2, "used bones")?;

    // Skin chunks. Cooked meshes keep their vertices in the GPU buffer only:
    // the CPU rigid/smooth vertex arrays are empty.
    let chunk_count = read_count(r, "chunks")?;
    for _ in 0..chunk_count {
        let _first_vertex = r.i32("chunk")?;
        let rigid = read_count(r, "chunk")?;
        let smooth = read_count(r, "chunk")?;
        if rigid != 0 || smooth != 0 {
            return Err(UpkError::Mesh("uncooked skin chunk vertices".into()));
        }
        let bones = read_count(r, "chunk bones")?;
        r.skip(bones * 2, "chunk bones")?;
        r.skip(12, "chunk")?; // NumRigidVertices, NumSmoothVertices, MaxBoneInfluences
    }
    let _size = r.i32("LOD size")?;
    let vertex_count = read_count(r, "vertex count")?;
    let required = read_count(r, "required bones")?;
    r.skip(required, "required bones")?;
    skip_bulk_data(r, "raw point indices")?;
    let _tex_coords = r.i32("tex coord count")?;

    // FSkeletalMeshVertexBuffer.
    let uv_sets = read_count(r, "uv sets")?;
    if !(1..=4).contains(&uv_sets) {
        return Err(UpkError::Mesh(format!("{uv_sets} UV sets")));
    }
    let full_precision = r.i32("vertex buffer")? != 0;
    // bUsePackedPosition is only honoured on consoles: PC vertices keep a
    // full FVector whatever the flag says.
    let _packed = r.i32("vertex buffer")?;
    r.skip(24, "vertex buffer")?; // MeshExtension, MeshOrigin
    let verts = read_bulk_array(r, "vertices")?;
    decode_gpu_vertices(&verts, uv_sets, full_precision, vertex_count).map(
        |(positions, normals, uvs)| MeshGeometry {
            positions,
            normals,
            uvs,
            indices,
            sections,
        },
    )
}

type Streams = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<Vec<[f32; 2]>>);

/// GPU skin vertex: `FPackedNormal TangentX, TangentZ · u8 bones[4] ·
/// u8 weights[4] · FVector position · UV × uv_sets` (half or full floats).
pub fn decode_gpu_vertices(
    verts: &mesh::BulkArray<'_>,
    uv_sets: usize,
    full_precision: bool,
    expected: usize,
) -> UpkResult<Streams> {
    let uv_size = if full_precision { 8 } else { 4 };
    let want = 28 + uv_sets * uv_size;
    if verts.element_size != want {
        return Err(UpkError::Mesh(format!(
            "vertex size {} (expected {want}: packed positions are not supported)",
            verts.element_size
        )));
    }
    if verts.count != expected {
        return Err(UpkError::Mesh(format!(
            "{} vertices in the buffer, {expected} declared",
            verts.count
        )));
    }
    let f32_at = |e: &[u8], o: usize| f32::from_le_bytes([e[o], e[o + 1], e[o + 2], e[o + 3]]);
    let h_at = |e: &[u8], o: usize| half_to_f32(u16::from_le_bytes([e[o], e[o + 1]]));
    let mut positions = Vec::with_capacity(verts.count);
    let mut normals = Vec::with_capacity(verts.count);
    let mut uvs = vec![Vec::with_capacity(verts.count); uv_sets];
    for i in 0..verts.count {
        let e = verts.element(i);
        let n = packed_normal([e[4], e[5], e[6], e[7]]);
        normals.push(mesh::normalize([n[0], n[1], n[2]]));
        positions.push([f32_at(e, 16), f32_at(e, 20), f32_at(e, 24)]);
        for (k, channel) in uvs.iter_mut().enumerate() {
            let o = 28 + k * uv_size;
            channel.push(if full_precision {
                [f32_at(e, o), f32_at(e, o + 4)]
            } else {
                [h_at(e, o), h_at(e, o + 2)]
            });
        }
    }
    Ok((positions, normals, uvs))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::upk::names::tests::build;

    pub const NAMES: &[&str] = &["None", "root_jnt", "FL_WheelTranslation_jnt"];

    fn half(v: f32) -> [u8; 2] {
        // Exact for the small dyadic values used here.
        let bits: u16 = match v {
            0.0 => 0x0000,
            0.5 => 0x3800,
            1.0 => 0x3c00,
            _ => unreachable!(),
        };
        bits.to_le_bytes()
    }

    /// Native part of a one-triangle skeletal mesh, two bones, two UV sets.
    pub fn synthetic() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend([0u8; 28]); // bounds
        b.extend(1i32.to_le_bytes());
        b.extend((-5i32).to_le_bytes()); // material import
        b.extend([0u8; 24]);
        b.extend(2i32.to_le_bytes());
        for (name, parent, pos) in [(1i32, 0i32, [0f32; 3]), (2, 0, [51.0, -24.0, -6.0])] {
            b.extend(name.to_le_bytes());
            b.extend(0i32.to_le_bytes());
            b.extend(0u32.to_le_bytes());
            for q in [0f32, 0.0, 0.0, 1.0] {
                b.extend(q.to_le_bytes());
            }
            for p in pos {
                b.extend(p.to_le_bytes());
            }
            b.extend(0i32.to_le_bytes());
            b.extend(parent.to_le_bytes());
            b.extend(u32::MAX.to_le_bytes());
        }
        b.extend(1i32.to_le_bytes()); // depth
        b.extend(1i32.to_le_bytes()); // LODs
        b.extend(1i32.to_le_bytes()); // sections
        b.extend(0u16.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.push(0);
        b.extend(1i32.to_le_bytes()); // index buffer
        b.push(4);
        b.extend(4i32.to_le_bytes());
        b.extend(3i32.to_le_bytes());
        for i in [0u32, 1, 2] {
            b.extend(i.to_le_bytes());
        }
        b.extend(1i32.to_le_bytes()); // used bones
        b.extend(1u16.to_le_bytes());
        b.extend(1i32.to_le_bytes()); // chunks
        b.extend(0i32.to_le_bytes());
        b.extend(0i32.to_le_bytes());
        b.extend(0i32.to_le_bytes());
        b.extend(1i32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend([3, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        b.extend(0i32.to_le_bytes()); // size
        b.extend(3i32.to_le_bytes()); // vertices
        b.extend(2i32.to_le_bytes()); // required bones
        b.extend([0, 1]);
        b.extend(0x0001_0000u32.to_le_bytes()); // empty bulk data
        b.extend([0u8; 8]);
        b.extend(2i32.to_le_bytes()); // tex coords
        b.extend(2i32.to_le_bytes()); // uv sets
        b.extend(0i32.to_le_bytes()); // half UVs
        b.extend(1i32.to_le_bytes()); // packed flag (ignored)
        b.extend([0u8; 24]);
        b.extend(36i32.to_le_bytes());
        b.extend(3i32.to_le_bytes());
        for (p, uv) in [
            ([0f32, 0.0, 0.0], [0.0f32, 0.0]),
            ([10.0, 0.0, 0.0], [1.0, 0.0]),
            ([0.0, 10.0, 0.0], [0.0, 0.5]),
        ] {
            b.extend([127, 127, 255, 127]); // tangent X
            b.extend([127, 127, 255, 255]); // tangent Z = +Z
            b.extend([0, 0, 0, 0, 255, 0, 0, 0]);
            for v in p {
                b.extend(v.to_le_bytes());
            }
            b.extend(half(uv[0]));
            b.extend(half(uv[1]));
            b.extend(half(uv[1]));
            b.extend(half(uv[0]));
        }
        b
    }

    #[test]
    fn parses_a_synthetic_skeletal_mesh() {
        let names = NameTable::parse(&build(NAMES), NAMES.len());
        let buf = synthetic();
        let slot = |o: i32| MaterialSlot {
            object: o,
            name: format!("mat{o}"),
        };
        let m = parse(&buf, 0, &names, "Test_SK", &slot).unwrap();
        assert_eq!(m.materials, vec![slot(-5)]);
        assert_eq!(m.bones.len(), 2);
        assert_eq!(m.bones[1].name, "FL_WheelTranslation_jnt");
        assert_eq!(m.bone_positions()[1], [51.0, -24.0, -6.0]);
        assert_eq!(m.lod.indices, vec![0, 1, 2]);
        assert_eq!(m.lod.positions[1], [10.0, 0.0, 0.0]);
        assert_eq!(m.lod.uvs.len(), 2);
        assert_eq!(m.lod.uvs[0][2], [0.0, 0.5]);
        assert_eq!(m.lod.uvs[1][2], [0.5, 0.0]);
        assert!(m.lod.normals[0][2] > 0.99);
        assert_eq!(
            m.lod.sections,
            vec![MeshSection {
                material: 0,
                first_index: 0,
                triangles: 1
            }]
        );
        // Truncated input fails cleanly.
        assert!(parse(&buf[..buf.len() - 10], 0, &names, "T", &slot).is_err());
    }

    /// Octane body of the installed game (needs keys.txt).
    #[test]
    #[ignore]
    fn parses_the_real_octane() {
        let (pkg, body) = crate::upk::mesh::tests::open_real("Body_Octane_SF.upk");
        let e = crate::upk::mesh::find_export(&pkg, "SkeletalMesh", "Body_Octane_PremiumSkin_SK")
            .unwrap();
        let m = read(&pkg, &body, e).unwrap();
        assert_eq!(m.materials.len(), 2);
        assert_eq!(m.materials[1].name, "MIC_Body_Octane");
        assert_eq!(m.lod.uvs.len(), 3);
        assert!(m.lod.positions.len() > 10_000);
        assert!(m.bones.iter().any(|b| b.name == "FL_Disc_jnt"));
        // UV0 (the decal channel) stays in [0, 1].
        assert!(m.lod.uvs[0]
            .iter()
            .all(|uv| (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1])));
        let (lo, hi) = m.lod.bounds().unwrap();
        assert!(
            hi[0] - lo[0] > 100.0 && hi[0] - lo[0] < 200.0,
            "length in cm"
        );
    }

    #[test]
    fn composes_bone_transforms() {
        let half_turn_z = [
            0.0,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ];
        let m = SkeletalMesh {
            name: "t".into(),
            materials: Vec::new(),
            bones: vec![
                Bone {
                    name: "root".into(),
                    parent: 0,
                    orientation: [0.0, 0.0, 0.0, 1.0],
                    position: [1.0, 0.0, 0.0],
                },
                Bone {
                    name: "a".into(),
                    parent: 0,
                    orientation: half_turn_z,
                    position: [0.0, 0.0, 2.0],
                },
                Bone {
                    name: "b".into(),
                    parent: 1,
                    orientation: [0.0, 0.0, 0.0, 1.0],
                    position: [1.0, 0.0, 0.0],
                },
            ],
            lod: MeshGeometry::default(),
        };
        let p = m.bone_positions();
        assert_eq!(p[1], [1.0, 0.0, 2.0]);
        // 90° about Z turns +X into +Y.
        assert!((p[2][0] - 1.0).abs() < 1e-5 && (p[2][1] - 1.0).abs() < 1e-5);
        assert_eq!(m.find_bone(|n| n == "b"), Some(2));
    }
}
