//! Mesh exports (`SkeletalMesh`, `StaticMesh`): bind-pose geometry of the
//! first LOD, for previews. No skinning, no collision data.
//!
//! Shared pieces live here: the geometry type, the vertex codecs (half
//! floats, packed normals) and UE3's bulk-serialized arrays. The export
//! layouts are in [`crate::upk::skeletal_mesh`] and
//! [`crate::upk::static_mesh`]; `docs_rl/skeletal_mesh.md` describes them.
//!
//! Everything stays in Unreal space: centimetres, X forward, Y right, Z up
//! (left-handed). Converting to another convention is the caller's job.

use crate::upk::error::{UpkError, UpkResult};
use crate::upk::package::{Body, Package};
use crate::upk::props;
use crate::upk::reader::{read_i32, Reader};
use crate::upk::tables::{self, Export};

/// Upper bound for any element count read from a mesh (vertices, indices,
/// bones…): far above real car meshes, low enough to refuse garbage before
/// allocating.
pub const MAX_ELEMENTS: usize = 8_000_000;

/// A range of the index buffer drawn with one material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshSection {
    /// Index into the mesh's material list.
    pub material: usize,
    /// First index (not triangle) in [`MeshGeometry::indices`].
    pub first_index: usize,
    pub triangles: usize,
}

/// One LOD: vertex streams, triangle list and sections.
#[derive(Debug, Clone, Default)]
pub struct MeshGeometry {
    pub positions: Vec<[f32; 3]>,
    /// Vertex normals (`TangentZ`); same length as `positions`.
    pub normals: Vec<[f32; 3]>,
    /// One entry per UV channel, each as long as `positions`.
    pub uvs: Vec<Vec<[f32; 2]>>,
    /// Triangle list (three indices per triangle).
    pub indices: Vec<u32>,
    pub sections: Vec<MeshSection>,
}

impl MeshGeometry {
    /// Checks that every index and section is in range.
    pub fn validate(&self, what: &str) -> UpkResult<()> {
        let n = self.positions.len();
        if self.normals.len() != n || self.uvs.iter().any(|c| c.len() != n) {
            return Err(UpkError::Mesh(format!(
                "{what}: vertex streams differ in length"
            )));
        }
        if let Some(bad) = self.indices.iter().find(|&&i| i as usize >= n) {
            return Err(UpkError::Mesh(format!(
                "{what}: index {bad} out of {n} vertices"
            )));
        }
        for s in &self.sections {
            if s.first_index + s.triangles * 3 > self.indices.len() {
                return Err(UpkError::Mesh(format!(
                    "{what}: section out of the index buffer"
                )));
            }
        }
        Ok(())
    }

    /// Axis-aligned bounds `(min, max)`; `None` without vertices.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(self.positions.iter().fold((first, first), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
                [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
            )
        }))
    }
}

/// A material slot of a mesh: the object it references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialSlot {
    /// ObjectIndex (> 0 export, < 0 import, 0 none).
    pub object: i32,
    pub name: String,
}

pub(crate) fn material_slot(object: i32, pkg: &Package) -> MaterialSlot {
    MaterialSlot {
        object,
        name: tables::object_name(object, &pkg.imports, &pkg.exports).to_string(),
    }
}

// ── Codecs ───────────────────────────────────────────────────────────────

/// IEEE 754 binary16 → f32 (UV channels are stored as half floats).
pub fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0f32 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let mant = f32::from(h & 0x3ff);
    match exp {
        0 => sign * mant * 2f32.powi(-24),
        31 if mant == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        e => sign * (1.0 + mant / 1024.0) * 2f32.powi(e - 15),
    }
}

/// UE3 `FPackedNormal`: four bytes mapped to [-1, 1] (`b / 127.5 - 1`).
/// `w` carries the binormal sign on `TangentZ`.
pub fn packed_normal(b: [u8; 4]) -> [f32; 4] {
    b.map(|v| f32::from(v) / 127.5 - 1.0)
}

/// Normalises a vector, leaving zero vectors alone.
pub fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        v
    }
}

// ── Serialized containers ────────────────────────────────────────────────

/// A UE3 bulk-serialized array (`TArray` written with `BulkSerialize`):
/// `i32 element_size · i32 count · count × element_size bytes`.
pub struct BulkArray<'a> {
    pub element_size: usize,
    pub count: usize,
    pub data: &'a [u8],
}

impl<'a> BulkArray<'a> {
    pub fn element(&self, i: usize) -> &'a [u8] {
        &self.data[i * self.element_size..(i + 1) * self.element_size]
    }
}

pub fn read_bulk_array<'a>(r: &mut Reader<'a>, what: &'static str) -> UpkResult<BulkArray<'a>> {
    let element_size = r.i32(what)?;
    let count = r.i32(what)?;
    if count == 0 {
        return Ok(BulkArray {
            element_size: element_size.max(0) as usize,
            count: 0,
            data: &[],
        });
    }
    if !(1..=256).contains(&element_size) || count < 0 || count as usize > MAX_ELEMENTS {
        return Err(UpkError::Mesh(format!(
            "{what}: bad bulk array ({element_size} bytes × {count})"
        )));
    }
    let (element_size, count) = (element_size as usize, count as usize);
    let data = r.bytes(element_size * count, what)?;
    Ok(BulkArray {
        element_size,
        count,
        data,
    })
}

/// A plain `TArray` count, bounded.
pub fn read_count(r: &mut Reader<'_>, what: &'static str) -> UpkResult<usize> {
    let n = r.i32(what)?;
    if n < 0 || n as usize > MAX_ELEMENTS {
        return Err(UpkError::Mesh(format!("{what}: bad count {n}")));
    }
    Ok(n as usize)
}

/// Skips an inline `FUntypedBulkData` (e.g. a mesh's raw point indices).
/// Rocket League writes `u32 flags · i32 elements · i32 size_on_disk` and,
/// only when there is a payload, an `i64` file offset and (when stored in
/// the package) the payload itself — empty ones are 12 bytes.
pub fn skip_bulk_data(r: &mut Reader<'_>, what: &'static str) -> UpkResult<()> {
    const SEPARATE_FILE: u32 = 0x01;
    const UNUSED: u32 = 0x20;
    let flags = r.u32(what)?;
    let _elements = r.i32(what)?;
    let size = r.i32(what)?;
    if flags & UNUSED != 0 || size <= 0 {
        return Ok(());
    }
    r.skip(8, what)?;
    if flags & SEPARATE_FILE == 0 {
        r.skip(size as usize, what)?;
    }
    Ok(())
}

/// Start of an export's native data: past its NetIndex and tagged
/// properties.
pub fn native_start(
    buf: &[u8],
    pos: usize,
    names: &crate::upk::names::NameTable,
) -> UpkResult<usize> {
    if read_i32(buf, pos) != Some(-1) {
        return Err(UpkError::Mesh("no NetIndex at serial start".into()));
    }
    let (_, end) = props::walk(buf, pos + 4, names)?;
    Ok(end)
}

/// The export of `class` named `name` (case-insensitive), if any.
pub fn find_export<'p>(pkg: &'p Package, class: &str, name: &str) -> Option<&'p Export> {
    pkg.exports
        .iter()
        .find(|e| e.object_name.eq_ignore_ascii_case(name) && pkg.class_of(e) == class)
}

/// `(buffer, start, end)` of an export's serial data inside the body.
pub fn export_span(body: &Body, export: &Export) -> UpkResult<(usize, usize)> {
    let pos = body
        .export_pos(export)
        .ok_or_else(|| UpkError::Mesh(format!("{}: export not in the body", export.object_name)))?;
    let end = pos
        .checked_add(export.serial_size)
        .filter(|&e| e <= body.data.len())
        .ok_or(UpkError::Truncated("mesh export"))?;
    Ok((pos, end))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::upk::keys::KeyRing;

    /// The detected game install's `CookedPCConsole` and the key ring
    /// (`resources/keys/keys.txt`, else the app's drop-in), for `#[ignore]`
    /// tests on real packages.
    pub(crate) fn real_install() -> (std::path::PathBuf, KeyRing) {
        let install = crate::game::install::detect().expect("Rocket League install not detected");
        let dev = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/keys/keys.txt");
        let keys = std::fs::read_to_string(dev)
            .ok()
            .or_else(|| {
                let p = crate::base::paths::data_dir().ok()?.join("keys.txt");
                std::fs::read_to_string(p).ok()
            })
            .expect("keys.txt");
        (install.cooked_dir, KeyRing::from_text(&keys, None))
    }

    pub(crate) fn open_real(file: &str) -> (Package, Body) {
        let (cooked, ring) = real_install();
        let pkg = Package::open(std::fs::read(cooked.join(file)).unwrap(), &ring).unwrap();
        let body = pkg.body().unwrap();
        (pkg, body)
    }

    #[test]
    fn half_floats() {
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0x7bff), 65504.0);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(half_to_f32(0x7c00), f32::INFINITY);
        assert!(half_to_f32(0x7e00).is_nan());
        // 0.333 ≈ 0x3555
        assert!((half_to_f32(0x3555) - 0.333_25).abs() < 1e-4);
    }

    #[test]
    fn packed_normals() {
        assert_eq!(packed_normal([0, 255, 0, 255]), [-1.0, 1.0, -1.0, 1.0]);
        let mid = packed_normal([127, 128, 127, 128]);
        assert!(mid.iter().all(|v| v.abs() < 0.01));
    }

    #[test]
    fn bulk_arrays() {
        let mut b = 4i32.to_le_bytes().to_vec();
        b.extend(2i32.to_le_bytes());
        b.extend(7u32.to_le_bytes());
        b.extend(9u32.to_le_bytes());
        b.extend([0xAA]);
        let mut r = Reader::new(&b);
        let a = read_bulk_array(&mut r, "t").unwrap();
        assert_eq!((a.element_size, a.count), (4, 2));
        assert_eq!(a.element(1), &9u32.to_le_bytes());
        assert_eq!(r.pos(), 16);
        // Absurd sizes are refused before reading.
        let mut bad = 0i32.to_le_bytes().to_vec();
        bad.extend(5i32.to_le_bytes());
        assert!(read_bulk_array(&mut Reader::new(&bad), "t").is_err());
        let mut huge = 4i32.to_le_bytes().to_vec();
        huge.extend(i32::MAX.to_le_bytes());
        assert!(read_bulk_array(&mut Reader::new(&huge), "t").is_err());
        // Truncated payload.
        let mut short = 4i32.to_le_bytes().to_vec();
        short.extend(3i32.to_le_bytes());
        short.extend([0u8; 8]);
        assert!(read_bulk_array(&mut Reader::new(&short), "t").is_err());
    }

    #[test]
    fn bulk_data_headers() {
        // Empty: 12 bytes.
        let mut b = 0x0001_0000u32.to_le_bytes().to_vec();
        b.extend([0u8; 8]);
        b.extend([0xEE; 4]);
        let mut r = Reader::new(&b);
        skip_bulk_data(&mut r, "t").unwrap();
        assert_eq!(r.pos(), 12);
        // Inline payload: header + offset + payload.
        let mut b = 0u32.to_le_bytes().to_vec();
        b.extend(3i32.to_le_bytes());
        b.extend(3i32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.extend([1, 2, 3]);
        let mut r = Reader::new(&b);
        skip_bulk_data(&mut r, "t").unwrap();
        assert_eq!(r.pos(), b.len());
    }

    #[test]
    fn geometry_validation() {
        let mut g = MeshGeometry {
            positions: vec![[0.0; 3]; 3],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![vec![[0.0; 2]; 3]],
            indices: vec![0, 1, 2],
            sections: vec![MeshSection {
                material: 0,
                first_index: 0,
                triangles: 1,
            }],
        };
        g.validate("t").unwrap();
        g.indices[2] = 3;
        assert!(g.validate("t").is_err());
        g.indices[2] = 2;
        g.sections[0].triangles = 2;
        assert!(g.validate("t").is_err());
    }
}
