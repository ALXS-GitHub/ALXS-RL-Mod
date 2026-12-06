//! Minimal glTF 2.0 binary (`.glb`) writer: triangle meshes with normals,
//! any number of UV sets, PBR materials (flat colour or an embedded PNG
//! base colour). Enough for three.js' `GLTFLoader`; no animation, skins or
//! extensions.
//!
//! Layout: one buffer (the BIN chunk); per primitive, accessors for
//! `POSITION` (with the min/max the spec requires), `NORMAL`, `TEXCOORD_n`
//! and `u32` indices; PNG images in their own buffer views. Every buffer
//! view is 4-byte aligned.

use serde_json::{json, Value};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

#[derive(Debug, Clone, Default)]
pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// `uvs[n]` becomes `TEXCOORD_n`.
    pub uvs: Vec<Vec<[f32; 2]>>,
    pub indices: Vec<u32>,
    /// Index into [`Scene::materials`].
    pub material: usize,
}

#[derive(Debug, Clone)]
pub struct Texture {
    pub png: Vec<u8>,
    pub tex_coord: u32,
}

#[derive(Debug, Clone)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub texture: Option<Texture>,
    /// `alphaMode: BLEND` (glass).
    pub blend: bool,
    pub double_sided: bool,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub nodes: Vec<Node>,
    pub materials: Vec<Material>,
}

struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
}

impl Bin {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while self.data.len() % 4 != 0 {
            self.data.push(0);
        }
        let mut v = json!({
            "buffer": 0,
            "byteOffset": self.data.len(),
            "byteLength": bytes.len(),
        });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.data.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }
}

fn floats<const N: usize>(items: &[[f32; N]]) -> Vec<u8> {
    items
        .iter()
        .flat_map(|v| v.iter().flat_map(|f| f.to_le_bytes()))
        .collect()
}

/// Encodes the scene as a `.glb` file.
pub fn write(scene: &Scene) -> Result<Vec<u8>, serde_json::Error> {
    let mut bin = Bin {
        data: Vec::new(),
        views: Vec::new(),
    };
    let mut accessors: Vec<Value> = Vec::new();
    let mut accessor = |view: usize, count: usize, ty: &str, component: u32, extra: Value| {
        let mut a = json!({
            "bufferView": view,
            "componentType": component,
            "count": count,
            "type": ty,
        });
        if let (Value::Object(dst), Value::Object(src)) = (&mut a, extra) {
            dst.extend(src);
        }
        accessors.push(a);
        accessors.len() - 1
    };

    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for node in scene.nodes.iter().filter(|n| !n.primitives.is_empty()) {
        let mut prims = Vec::new();
        for p in node.primitives.iter().filter(|p| !p.indices.is_empty()) {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for v in &p.positions {
                for k in 0..3 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            let n = p.positions.len();
            let view = bin.view(&floats(&p.positions), Some(ARRAY_BUFFER));
            let pos = accessor(view, n, "VEC3", FLOAT, json!({ "min": lo, "max": hi }));
            let mut attributes = json!({ "POSITION": pos });
            if p.normals.len() == n {
                let view = bin.view(&floats(&p.normals), Some(ARRAY_BUFFER));
                attributes["NORMAL"] = json!(accessor(view, n, "VEC3", FLOAT, json!({})));
            }
            for (k, uv) in p.uvs.iter().enumerate().filter(|(_, uv)| uv.len() == n) {
                let view = bin.view(&floats(uv), Some(ARRAY_BUFFER));
                attributes[format!("TEXCOORD_{k}")] =
                    json!(accessor(view, n, "VEC2", FLOAT, json!({})));
            }
            let idx: Vec<u8> = p.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let view = bin.view(&idx, Some(ELEMENT_ARRAY_BUFFER));
            let indices = accessor(view, p.indices.len(), "SCALAR", UNSIGNED_INT, json!({}));
            prims.push(json!({
                "attributes": attributes,
                "indices": indices,
                "material": p.material,
                "mode": 4,
            }));
        }
        if prims.is_empty() {
            continue;
        }
        meshes.push(json!({ "name": node.name, "primitives": prims }));
        nodes.push(json!({ "name": node.name, "mesh": meshes.len() - 1 }));
    }

    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    for m in &scene.materials {
        let mut pbr = json!({
            "baseColorFactor": m.base_color,
            "metallicFactor": m.metallic,
            "roughnessFactor": m.roughness,
        });
        if let Some(t) = &m.texture {
            let view = bin.view(&t.png, None);
            images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
            textures.push(json!({ "source": images.len() - 1, "sampler": 0 }));
            pbr["baseColorTexture"] =
                json!({ "index": textures.len() - 1, "texCoord": t.tex_coord });
        }
        let mut mat = json!({
            "name": m.name,
            "pbrMetallicRoughness": pbr,
            "doubleSided": m.double_sided,
        });
        if m.blend {
            mat["alphaMode"] = json!("BLEND");
        }
        materials.push(mat);
    }
    while bin.data.len() % 4 != 0 {
        bin.data.push(0);
    }

    let node_ids: Vec<usize> = (0..nodes.len()).collect();
    let mut doc = json!({
        "asset": { "version": "2.0", "generator": "ALXS-RL-Mod" },
        "scene": 0,
        "scenes": [{ "nodes": node_ids }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": bin.views,
        "buffers": [{ "byteLength": bin.data.len() }],
    });
    if !textures.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        doc["samplers"] = json!([{
            "magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497
        }]);
    }
    let mut text = serde_json::to_vec(&doc)?;
    while text.len() % 4 != 0 {
        text.push(b' ');
    }

    let total = 12 + 8 + text.len() + 8 + bin.data.len();
    let mut out = Vec::with_capacity(total);
    out.extend(GLB_MAGIC.to_le_bytes());
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(CHUNK_JSON.to_le_bytes());
    out.extend(&text);
    out.extend((bin.data.len() as u32).to_le_bytes());
    out.extend(CHUNK_BIN.to_le_bytes());
    out.extend(&bin.data);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle_scene(texture: bool) -> Scene {
        Scene {
            nodes: vec![Node {
                name: "car".into(),
                primitives: vec![Primitive {
                    positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]],
                    normals: vec![[0.0, 0.0, 1.0]; 3],
                    uvs: vec![
                        vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                        vec![[0.5, 0.5]; 3],
                    ],
                    indices: vec![0, 1, 2],
                    material: 0,
                }],
            }],
            materials: vec![Material {
                name: "body".into(),
                base_color: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.5,
                texture: texture.then(|| Texture {
                    png: vec![1, 2, 3, 4, 5],
                    tex_coord: 1,
                }),
                blend: false,
                double_sided: false,
            }],
        }
    }

    fn split(glb: &[u8]) -> (Value, &[u8]) {
        let u =
            |o: usize| u32::from_le_bytes([glb[o], glb[o + 1], glb[o + 2], glb[o + 3]]) as usize;
        assert_eq!(u(0) as u32, GLB_MAGIC);
        assert_eq!(u(4), 2);
        assert_eq!(u(8), glb.len());
        let json_len = u(12);
        assert_eq!(u(16) as u32, CHUNK_JSON);
        assert_eq!(json_len % 4, 0);
        let doc: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        let b = 20 + json_len;
        let bin_len = u(b);
        assert_eq!(u(b + 4) as u32, CHUNK_BIN);
        assert_eq!(b + 8 + bin_len, glb.len());
        (doc, &glb[b + 8..])
    }

    #[test]
    fn writes_a_valid_glb() {
        let glb = write(&triangle_scene(false)).unwrap();
        let (doc, bin) = split(&glb);
        assert_eq!(doc["asset"]["version"], "2.0");
        assert_eq!(
            doc["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
            bin.len()
        );
        let prim = &doc["meshes"][0]["primitives"][0];
        assert!(prim["attributes"]["TEXCOORD_1"].is_number());
        let pos = &doc["accessors"][prim["attributes"]["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(pos["max"], json!([1.0, 2.0, 0.0]));
        assert_eq!(pos["count"], 3);
        // The index accessor reads back 0, 1, 2.
        let ia = &doc["accessors"][prim["indices"].as_u64().unwrap() as usize];
        let view = &doc["bufferViews"][ia["bufferView"].as_u64().unwrap() as usize];
        let off = view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(off % 4, 0);
        let idx: Vec<u32> = bin[off..off + 12]
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(idx, vec![0, 1, 2]);
        assert_eq!(doc["materials"][0]["name"], "body");
        assert!(doc.get("images").is_none());
    }

    #[test]
    fn embeds_textures() {
        let glb = write(&triangle_scene(true)).unwrap();
        let (doc, bin) = split(&glb);
        let tex = &doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"];
        assert_eq!(tex["texCoord"], 1);
        let img = &doc["images"][0];
        assert_eq!(img["mimeType"], "image/png");
        let view = &doc["bufferViews"][img["bufferView"].as_u64().unwrap() as usize];
        let off = view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(&bin[off..off + 5], &[1, 2, 3, 4, 5]);
    }

    #[test]
    fn skips_empty_nodes() {
        let mut s = triangle_scene(false);
        s.nodes.push(Node {
            name: "wheels".into(),
            primitives: Vec::new(),
        });
        let (doc, _) = split(&write(&s).unwrap());
        assert_eq!(doc["nodes"].as_array().unwrap().len(), 1);
    }
}
