//! Turns mesh sections into a glTF scene: material roles, axis conversion,
//! winding, placement.
//!
//! Parts are built in Unreal space (centimetres, X forward, Y right, Z up,
//! left-handed). [`to_scene`] converts them to glTF (metres, Y up, +Z
//! forward, right-handed — the car's right side is -X):
//! `gltf = (-ue.y, ue.z, ue.x) / 100`. That map has determinant -1, which
//! is exactly the handedness change, so the car is not mirrored; triangle
//! winding is then fixed per part so front faces are counter-clockwise
//! (checked against the stored normals, see [`orient_triangles`]).

use std::collections::HashMap;

use crate::models::glb;
use crate::upk::mesh::{MaterialSlot, MeshGeometry};

/// What a material is, for the preview. The glTF material carries this
/// name; the UI applies the decal skin to `body`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Body,
    Chassis,
    Glass,
    Lights,
    Wheel,
    Other,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Body => "body",
            Role::Chassis => "chassis",
            Role::Glass => "glass",
            Role::Lights => "lights",
            Role::Wheel => "wheel",
            Role::Other => "other",
        }
    }

    /// Flat look of the role when no texture is embedded.
    fn material(self) -> glb::Material {
        let (base_color, metallic, roughness, blend) = match self {
            Role::Body => ([0.82, 0.82, 0.84, 1.0], 0.1, 0.45, false),
            Role::Chassis => ([0.09, 0.09, 0.1, 1.0], 0.3, 0.6, false),
            Role::Glass => ([0.05, 0.06, 0.08, 0.55], 0.0, 0.05, true),
            Role::Lights => ([0.95, 0.93, 0.85, 1.0], 0.0, 0.2, false),
            Role::Wheel => ([0.07, 0.07, 0.07, 1.0], 0.2, 0.7, false),
            Role::Other => ([0.35, 0.35, 0.37, 1.0], 0.2, 0.5, false),
        };
        glb::Material {
            name: self.name().into(),
            base_color,
            metallic,
            roughness,
            texture: None,
            blend,
            double_sided: matches!(self, Role::Glass),
        }
    }
}

/// Role of a material from its object name. The skin material is known
/// from the body's product asset (`SkinMaterialIndex`) and is not guessed
/// here; this covers the others, first match wins (case-insensitive
/// substrings, `rim` only as a whole `_`-separated word so `Trim` stays
/// chassis): glass / window / windshield → glass; light / lamp / lens /
/// glow / emissive → lights; chassis / trim / undercarriage → chassis;
/// wheel / tire / tyre / rim → wheel; anything else → other.
pub fn role_for(material: &str) -> Role {
    let n = material.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let word = |w: &str| {
        n.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|t| t == w)
    };
    if has(&["glass", "window", "windshield"]) {
        Role::Glass
    } else if has(&["light", "lamp", "lens", "glow", "emissive"]) {
        Role::Lights
    } else if has(&["chassis", "trim", "undercarriage"]) {
        Role::Chassis
    } else if has(&["wheel", "tire", "tyre"]) || word("rim") {
        Role::Wheel
    } else {
        Role::Other
    }
}

/// Geometry of one material, in Unreal space.
#[derive(Debug, Clone)]
pub struct Part {
    pub role: Role,
    /// Source material name (parts sharing it share a glTF material).
    pub source: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<Vec<[f32; 2]>>,
    pub indices: Vec<u32>,
    /// Base colour texture (PNG, sampled with TEXCOORD_0).
    pub texture: Option<std::sync::Arc<Vec<u8>>>,
}

/// One part per material slot used by the mesh, vertices compacted.
/// `uv_order` lists the source UV channels to keep, in output order
/// (`TEXCOORD_0` first); channels the mesh lacks are skipped.
pub fn parts_from_mesh(
    geom: &MeshGeometry,
    materials: &[MaterialSlot],
    role_of: &dyn Fn(usize, &str) -> Role,
    uv_order: &dyn Fn(Role) -> Vec<usize>,
) -> Vec<Part> {
    let mut out = Vec::new();
    for (slot, mat) in materials.iter().enumerate() {
        let tris: Vec<u32> = geom
            .sections
            .iter()
            .filter(|s| s.material == slot)
            .flat_map(|s| {
                geom.indices[s.first_index..s.first_index + s.triangles * 3]
                    .iter()
                    .copied()
            })
            .collect();
        if tris.is_empty() {
            continue;
        }
        let role = role_of(slot, &mat.name);
        let channels: Vec<usize> = uv_order(role)
            .into_iter()
            .filter(|&c| c < geom.uvs.len())
            .collect();
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let mut part = Part {
            role,
            source: mat.name.clone(),
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: vec![Vec::new(); channels.len()],
            indices: Vec::with_capacity(tris.len()),
            texture: None,
        };
        for i in tris {
            let next = part.positions.len() as u32;
            let j = *remap.entry(i).or_insert_with(|| {
                let v = i as usize;
                part.positions.push(geom.positions[v]);
                part.normals.push(geom.normals[v]);
                for (dst, &c) in part.uvs.iter_mut().zip(&channels) {
                    dst.push(geom.uvs[c][v]);
                }
                next
            });
            part.indices.push(j);
        }
        out.push(part);
    }
    out
}

/// A similarity transform in Unreal space: `p' = translation + scale ⊙ p`
/// (per-axis scale; a negative axis mirrors).
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    pub scale: [f32; 3],
    pub translation: [f32; 3],
}

impl Part {
    pub fn placed(&self, t: Placement) -> Part {
        let mut p = self.clone();
        for v in &mut p.positions {
            *v = [0, 1, 2].map(|k| t.translation[k] + t.scale[k] * v[k]);
        }
        for n in &mut p.normals {
            // Normals transform by the inverse transpose: divide by the scale.
            let m = [n[0] / t.scale[0], n[1] / t.scale[1], n[2] / t.scale[2]];
            *n = crate::upk::mesh::normalize(m);
        }
        p
    }
}

/// Unreal (cm, left-handed Z-up, X forward) → glTF (m, right-handed Y-up,
/// +Z forward, -X right).
pub fn ue_to_gltf(v: [f32; 3]) -> [f32; 3] {
    [-v[1] * 0.01, v[2] * 0.01, v[0] * 0.01]
}

fn ue_dir_to_gltf(v: [f32; 3]) -> [f32; 3] {
    [-v[1], v[2], v[0]]
}

/// Makes front faces counter-clockwise: if most triangles' geometric
/// normal disagrees with their vertex normals, every triangle is flipped.
pub fn orient_triangles(positions: &[[f32; 3]], normals: &[[f32; 3]], indices: &mut [u32]) {
    let mut score = 0f64;
    for t in indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let (u, v) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let g = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let n = [t[0], t[1], t[2]]
            .map(|i| normals[i as usize])
            .iter()
            .fold([0f32; 3], |s, n| [s[0] + n[0], s[1] + n[1], s[2] + n[2]]);
        let d = g[0] * n[0] + g[1] * n[1] + g[2] * n[2];
        score += f64::from(d.signum());
    }
    if score < 0.0 {
        for t in indices.chunks_exact_mut(3) {
            t.swap(1, 2);
        }
    }
}

/// Where the assembled model sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// Centred on X/Z, lowest point at y = 0 (cars, wheels on the ground).
    Ground,
    /// Bounding box centred on the origin (the ball).
    Centre,
}

/// Builds the glTF scene: one node per group, one primitive per part, one
/// material per (role, source material).
pub fn to_scene(groups: Vec<(String, Vec<Part>)>, anchor: Anchor) -> glb::Scene {
    // Convert every part, then centre on the overall bounds.
    let mut groups: Vec<(String, Vec<Part>)> = groups
        .into_iter()
        .map(|(name, parts)| {
            let parts = parts
                .into_iter()
                .map(|mut p| {
                    p.positions.iter_mut().for_each(|v| *v = ue_to_gltf(*v));
                    p.normals.iter_mut().for_each(|n| *n = ue_dir_to_gltf(*n));
                    orient_triangles(&p.positions, &p.normals, &mut p.indices);
                    p
                })
                .collect();
            (name, parts)
        })
        .collect();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in groups
        .iter()
        .flat_map(|(_, ps)| ps.iter().flat_map(|p| p.positions.iter()))
    {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let shift = if lo[0] > hi[0] {
        [0.0; 3]
    } else {
        let centre = |k: usize| -(lo[k] + hi[k]) / 2.0;
        match anchor {
            Anchor::Ground => [centre(0), -lo[1], centre(2)],
            Anchor::Centre => [centre(0), centre(1), centre(2)],
        }
    };

    let mut scene = glb::Scene::default();
    let mut material_ids: HashMap<(Role, String), usize> = HashMap::new();
    for (name, parts) in groups.iter_mut() {
        let mut node = glb::Node {
            name: name.clone(),
            primitives: Vec::new(),
        };
        for p in parts.iter_mut() {
            p.positions
                .iter_mut()
                .for_each(|v| *v = [v[0] + shift[0], v[1] + shift[1], v[2] + shift[2]]);
            let key = (p.role, p.source.clone());
            let material = *material_ids.entry(key).or_insert_with(|| {
                let mut m = p.role.material();
                if let Some(png) = &p.texture {
                    m.base_color = [1.0, 1.0, 1.0, m.base_color[3]];
                    m.texture = Some(glb::Texture {
                        png: png.as_ref().clone(),
                        tex_coord: 0,
                    });
                }
                scene.materials.push(m);
                scene.materials.len() - 1
            });
            node.primitives.push(glb::Primitive {
                positions: std::mem::take(&mut p.positions),
                normals: std::mem::take(&mut p.normals),
                uvs: std::mem::take(&mut p.uvs),
                indices: std::mem::take(&mut p.indices),
                material,
            });
        }
        scene.nodes.push(node);
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upk::mesh::MeshSection;

    #[test]
    fn roles_from_names() {
        assert_eq!(role_for("OctaneChassis_MIC"), Role::Chassis);
        assert_eq!(role_for("MIC_Vehicle_Windshield_MuscleCar"), Role::Glass);
        assert_eq!(role_for("MIC_PlasticLens_VertColor"), Role::Lights);
        assert_eq!(role_for("Wheel_OEM_MIC"), Role::Wheel);
        assert_eq!(role_for("MIC_Vehicle_Trim_MuscleCar"), Role::Chassis);
        assert_eq!(role_for("Car_Rim_MIC"), Role::Wheel);
        assert_eq!(role_for("Primer_MIC"), Role::Other);
        assert_eq!(role_for("Antenna_MAT"), Role::Other);
    }

    #[test]
    fn axes_keep_handedness() {
        // UE forward (+X) → glTF +Z; UE right (+Y) → glTF -X; UE up → +Y.
        assert_eq!(ue_to_gltf([100.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
        assert_eq!(ue_to_gltf([0.0, 100.0, 0.0]), [-1.0, 0.0, 0.0]);
        assert_eq!(ue_to_gltf([0.0, 0.0, 100.0]), [0.0, 1.0, 0.0]);
    }

    fn quad() -> (MeshGeometry, Vec<MaterialSlot>) {
        let geom = MeshGeometry {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [9.0; 3],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 5],
            uvs: vec![vec![[0.1, 0.2]; 5], vec![[0.3, 0.4]; 5]],
            indices: vec![0, 1, 2, 0, 2, 3, 4, 4, 4],
            sections: vec![
                MeshSection {
                    material: 1,
                    first_index: 0,
                    triangles: 2,
                },
                MeshSection {
                    material: 0,
                    first_index: 6,
                    triangles: 1,
                },
            ],
        };
        let slots = vec![
            MaterialSlot {
                object: -1,
                name: "Chassis_MIC".into(),
            },
            MaterialSlot {
                object: -2,
                name: "Body_MIC".into(),
            },
        ];
        (geom, slots)
    }

    #[test]
    fn splits_sections_and_compacts_vertices() {
        let (geom, slots) = quad();
        let parts = parts_from_mesh(
            &geom,
            &slots,
            &|slot, name| {
                if slot == 1 {
                    Role::Body
                } else {
                    role_for(name)
                }
            },
            &|role| {
                if role == Role::Body {
                    vec![1, 0, 7]
                } else {
                    vec![0]
                }
            },
        );
        assert_eq!(parts.len(), 2);
        let chassis = &parts[0];
        assert_eq!((chassis.role, chassis.positions.len()), (Role::Chassis, 1));
        let body = &parts[1];
        assert_eq!(body.role, Role::Body);
        assert_eq!(body.positions.len(), 4);
        assert_eq!(body.indices, vec![0, 1, 2, 0, 2, 3]);
        // TEXCOORD_0 is the requested channel; missing channels are dropped.
        assert_eq!(body.uvs.len(), 2);
        assert_eq!(body.uvs[0][0], [0.3, 0.4]);
    }

    #[test]
    fn winding_follows_normals_and_mirrors() {
        // Counter-clockwise seen from +Z with normal +Z: kept.
        let pos = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut idx = vec![0, 1, 2];
        orient_triangles(&pos, &[[0.0, 0.0, 1.0]; 3], &mut idx);
        assert_eq!(idx, vec![0, 1, 2]);
        // Normals say the other side: flipped.
        orient_triangles(&pos, &[[0.0, 0.0, -1.0]; 3], &mut idx);
        assert_eq!(idx, vec![0, 2, 1]);
        // Mirroring a part flips its normals with it.
        let part = Part {
            role: Role::Wheel,
            source: "w".into(),
            positions: pos.to_vec(),
            normals: vec![[1.0, 0.0, 0.0]; 3],
            uvs: Vec::new(),
            indices: vec![0, 1, 2],
            texture: None,
        };
        let m = part.placed(Placement {
            scale: [-2.0, 1.0, 1.0],
            translation: [0.0, 5.0, 0.0],
        });
        assert_eq!(m.positions[1], [-2.0, 5.0, 0.0]);
        assert_eq!(m.normals[0], [-1.0, 0.0, 0.0]);
    }

    #[test]
    fn scene_is_grounded_and_centred() {
        let (geom, slots) = quad();
        let parts = parts_from_mesh(&geom, &slots, &|_, n| role_for(n), &|_| vec![0]);
        let scene = to_scene(vec![("car".into(), parts)], Anchor::Ground);
        let all: Vec<[f32; 3]> = scene
            .nodes
            .iter()
            .flat_map(|n| n.primitives.iter().flat_map(|p| p.positions.clone()))
            .collect();
        let min_y = all.iter().map(|v| v[1]).fold(f32::MAX, f32::min);
        assert!(min_y.abs() < 1e-6);
        let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
            (lo.min(v[0]), hi.max(v[0]))
        });
        assert!((lo + hi).abs() < 1e-6);
        assert_eq!(scene.materials[0].name, "chassis");
        assert_eq!(scene.materials[1].name, "other");
    }
}
