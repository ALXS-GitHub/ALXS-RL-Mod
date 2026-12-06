//! `StaticMesh` exports (the ball, the default wheel): LOD 0 geometry and
//! the material of each section.
//!
//! Native layout after the tagged properties (Rocket League, package
//! version 868; see `docs_rl/skeletal_mesh.md`):
//!
//! ```text
//! FBoxSphereBounds (28) · i32 BodySetup · kDOP tree (FBox root without
//! IsValid (24) · bulk nodes · bulk triangles) · i32 InternalVersion ·
//! i32 × 4 (source data / simplification flags, zero when cooked) ·
//! TArray<FStaticMeshLODModel>
//! ```
//!
//! LOD: inline bulk data (empty) · sections · position stream · UV stream
//! (`TangentX`, `TangentZ`, UVs) · colour stream · i32 NumVertices · index
//! buffer (u16). The four flag words are not trusted blindly: the LOD list
//! is searched in the next few words and must parse completely.

use crate::upk::error::{UpkError, UpkResult};
use crate::upk::mesh::{
    self, half_to_f32, packed_normal, read_bulk_array, read_count, skip_bulk_data, MaterialSlot,
    MeshGeometry, MeshSection,
};
use crate::upk::package::{Body, Package};
use crate::upk::reader::Reader;
use crate::upk::tables::Export;

#[derive(Debug, Clone)]
pub struct StaticMesh {
    pub name: String,
    /// Distinct materials of the sections, in first-use order.
    pub materials: Vec<MaterialSlot>,
    pub lod: MeshGeometry,
}

/// How many words after `InternalVersion` may precede the LOD list.
const MAX_EXTRA_WORDS: usize = 8;

pub fn read(pkg: &Package, body: &Body, export: &Export) -> UpkResult<StaticMesh> {
    let (pos, end) = mesh::export_span(body, export)?;
    let buf = &body.data[..end];
    let start = mesh::native_start(buf, pos, &pkg.names)?;
    parse(buf, start, &export.object_name, &|o| {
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

pub fn parse(
    buf: &[u8],
    start: usize,
    name: &str,
    slot: &dyn Fn(i32) -> MaterialSlot,
) -> UpkResult<StaticMesh> {
    let mut r = Reader::at(buf, start);
    r.skip(28 + 4, "bounds")?;
    r.skip(24, "kDOP bounds")?;
    read_bulk_array(&mut r, "kDOP nodes")?;
    read_bulk_array(&mut r, "kDOP triangles")?;
    let _internal_version = r.i32("internal version")?;
    let after = r.pos();
    let mut last_err = UpkError::Mesh("LOD list not found".into());
    for k in 0..=MAX_EXTRA_WORDS {
        let mut attempt = Reader::at(buf, after + 4 * k);
        match parse_lods(&mut attempt, slot) {
            Ok((materials, lod)) => {
                lod.validate(name)?;
                return Ok(StaticMesh {
                    name: name.to_string(),
                    materials,
                    lod,
                });
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn parse_lods(
    r: &mut Reader<'_>,
    slot: &dyn Fn(i32) -> MaterialSlot,
) -> UpkResult<(Vec<MaterialSlot>, MeshGeometry)> {
    let lods = read_count(r, "LOD models")?;
    if !(1..=8).contains(&lods) {
        return Err(UpkError::Mesh(format!("{lods} LODs")));
    }
    skip_bulk_data(r, "raw triangles")?;
    let section_count = read_count(r, "sections")?;
    if !(1..=256).contains(&section_count) {
        return Err(UpkError::Mesh(format!("{section_count} sections")));
    }
    let mut materials: Vec<MaterialSlot> = Vec::new();
    let mut sections = Vec::with_capacity(section_count);
    for _ in 0..section_count {
        let object = r.i32("section")?;
        r.skip(12, "section")?; // collision, old collision, shadow casting flags
        let first_index = read_count(r, "section")?;
        let triangles = read_count(r, "section")?;
        r.skip(12, "section")?; // min / max vertex index, material index
        let fragments = read_count(r, "section fragments")?;
        r.skip(fragments * 8 + 1, "section fragments")?;
        let material = match materials.iter().position(|m| m.object == object) {
            Some(i) => i,
            None => {
                materials.push(slot(object));
                materials.len() - 1
            }
        };
        sections.push(MeshSection {
            material,
            first_index,
            triangles,
        });
    }

    // Positions: i32 stride · i32 count · bulk FVector array.
    let stride = r.i32("position stream")?;
    let count = read_count(r, "position stream")?;
    let pos = read_bulk_array(r, "positions")?;
    if stride != 12 || pos.element_size != 12 || pos.count != count || count == 0 {
        return Err(UpkError::Mesh("bad position stream".into()));
    }
    let f32_at = |e: &[u8], o: usize| f32::from_le_bytes([e[o], e[o + 1], e[o + 2], e[o + 3]]);
    let positions: Vec<[f32; 3]> = (0..count)
        .map(|i| {
            let e = pos.element(i);
            [f32_at(e, 0), f32_at(e, 4), f32_at(e, 8)]
        })
        .collect();

    // UVs: i32 channels · i32 stride · i32 count · i32 full precision · bulk.
    let channels = read_count(r, "uv stream")?;
    let stride = read_count(r, "uv stream")?;
    let uv_count = read_count(r, "uv stream")?;
    let full = r.i32("uv stream")? != 0;
    let uv = read_bulk_array(r, "uv stream")?;
    let uv_size = if full { 8 } else { 4 };
    if !(1..=8).contains(&channels)
        || stride != 8 + channels * uv_size
        || uv.element_size != stride
        || uv.count != count
        || uv_count != count
    {
        return Err(UpkError::Mesh("bad UV stream".into()));
    }
    let mut normals = Vec::with_capacity(count);
    let mut uvs = vec![Vec::with_capacity(count); channels];
    for i in 0..count {
        let e = uv.element(i);
        let n = packed_normal([e[4], e[5], e[6], e[7]]);
        normals.push(mesh::normalize([n[0], n[1], n[2]]));
        for (k, channel) in uvs.iter_mut().enumerate() {
            let o = 8 + k * uv_size;
            channel.push(if full {
                [f32_at(e, o), f32_at(e, o + 4)]
            } else {
                [
                    half_to_f32(u16::from_le_bytes([e[o], e[o + 1]])),
                    half_to_f32(u16::from_le_bytes([e[o + 2], e[o + 3]])),
                ]
            });
        }
    }

    // Colours: i32 stride · i32 count · bulk array only when not empty.
    let _color_stride = r.i32("colour stream")?;
    if read_count(r, "colour stream")? > 0 {
        read_bulk_array(r, "colours")?;
    }
    if read_count(r, "vertex count")? != count {
        return Err(UpkError::Mesh("vertex count mismatch".into()));
    }
    let ib = read_bulk_array(r, "index buffer")?;
    let indices: Vec<u32> = match ib.element_size {
        2 => ib
            .data
            .chunks_exact(2)
            .map(|c| u32::from(u16::from_le_bytes([c[0], c[1]])))
            .collect(),
        4 => ib
            .data
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        n => return Err(UpkError::Mesh(format!("{n}-byte indices"))),
    };
    Ok((
        materials,
        MeshGeometry {
            positions,
            normals,
            uvs,
            indices,
            sections,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bulk(out: &mut Vec<u8>, size: i32, count: i32, payload: &[u8]) {
        out.extend(size.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(payload);
    }

    /// One triangle, one section, one half-float UV channel; `extra` flag
    /// words between InternalVersion and the LOD list.
    fn synthetic(extra: usize) -> Vec<u8> {
        let mut b = vec![0u8; 32]; // bounds + body setup
        b.extend([0u8; 24]);
        bulk(&mut b, 6, 1, &[0u8; 6]);
        bulk(&mut b, 8, 1, &[0u8; 8]);
        b.extend(18i32.to_le_bytes());
        b.extend(vec![0u8; extra * 4]);
        b.extend(1i32.to_le_bytes()); // LODs
        b.extend(0x0001_0000u32.to_le_bytes());
        b.extend([0u8; 8]);
        b.extend(1i32.to_le_bytes()); // sections
        b.extend((-3i32).to_le_bytes());
        for v in [1i32, 1, 1, 0, 1, 0, 2, 0] {
            b.extend(v.to_le_bytes());
        }
        b.extend(1i32.to_le_bytes());
        b.extend(0i32.to_le_bytes());
        b.extend(1i32.to_le_bytes());
        b.push(0);
        b.extend(12i32.to_le_bytes());
        b.extend(3i32.to_le_bytes());
        let mut p = Vec::new();
        for v in [[0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in v {
                p.extend(c.to_le_bytes());
            }
        }
        bulk(&mut b, 12, 3, &p);
        for v in [1i32, 12, 3, 0] {
            b.extend(v.to_le_bytes());
        }
        let mut uv = Vec::new();
        for (u, v) in [(0u16, 0u16), (0x3c00, 0), (0, 0x3800)] {
            uv.extend([255, 127, 127, 127, 127, 127, 255, 255]);
            uv.extend(u.to_le_bytes());
            uv.extend(v.to_le_bytes());
        }
        bulk(&mut b, 12, 3, &uv);
        b.extend(0i32.to_le_bytes());
        b.extend(0i32.to_le_bytes());
        b.extend(3i32.to_le_bytes());
        bulk(&mut b, 2, 3, &[0, 0, 1, 0, 2, 0]);
        bulk(&mut b, 2, 0, &[]);
        b
    }

    /// The standard ball of the installed game (needs keys.txt): a sphere
    /// whose stored normals point outwards.
    #[test]
    #[ignore]
    fn parses_the_real_ball() {
        let (pkg, body) = crate::upk::mesh::tests::open_real("GameInfo_Soccar_SF.upk");
        let e = mesh::find_export(&pkg, "StaticMesh", "Ball_DefaultBall00").unwrap();
        let m = read(&pkg, &body, e).unwrap();
        assert_eq!(m.materials[0].name, "MAT_Ball_V3");
        let outward = m
            .lod
            .positions
            .iter()
            .zip(&m.lod.normals)
            .filter(|(p, n)| p[0] * n[0] + p[1] * n[1] + p[2] * n[2] > 0.0)
            .count();
        assert!(outward * 10 > m.lod.positions.len() * 9);
    }

    #[test]
    fn parses_a_synthetic_static_mesh() {
        let slot = |o: i32| MaterialSlot {
            object: o,
            name: format!("m{o}"),
        };
        for extra in [0, 4] {
            let buf = synthetic(extra);
            let m = parse(&buf, 0, "Ball", &slot).unwrap();
            assert_eq!(m.materials, vec![slot(-3)]);
            assert_eq!(m.lod.indices, vec![0, 1, 2]);
            assert_eq!(m.lod.uvs[0][1], [1.0, 0.0]);
            assert_eq!(m.lod.uvs[0][2], [0.0, 0.5]);
            assert!(m.lod.normals[0][2] > 0.99);
            assert_eq!(m.lod.sections[0].triangles, 1);
        }
        let buf = synthetic(0);
        assert!(parse(&buf[..buf.len() - 20], 0, "Ball", &slot).is_err());
    }
}
