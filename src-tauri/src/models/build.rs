//! Builds a preview model from the user's install: mesh → parts → GLB,
//! plus the skin size and the 2D template. Read only; nothing is bundled.
//!
//! Cars: the body package's `ProductAsset_Body_TA` gives the mesh
//! (`Mesh`), the skin material slot (`SkinMaterialIndex`) and the wheel
//! sizes (`FrontAxle` / `BackAxle`: `WheelMeshRadius`, `WheelMeshOffsetSide`).
//! Bodies only carry wheel bones; the default wheel `WHEEL_Star_SM`
//! (`Startup.upk`) is placed at each `*_Disc_jnt` bone, scaled to the axle's
//! wheel radius and mirrored on the left side. Without it, cylinders.
//! Materials of other meshes (chassis, wheel) are looked up in the body
//! package then in `Startup.upk`; their `Diffuse` texture is embedded when
//! it can be read.

use std::cell::OnceCell;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbaImage;

use crate::base::{AppError, AppResult};
use crate::decals::pipeline::ART_PARAM;
use crate::models::assemble::{self, Anchor, Part, Placement, Role};
use crate::models::glb;
use crate::models::targets::{
    ModelTarget, Source, StockTexture, DEFAULT_WHEEL_MESH, STARTUP_PACKAGE,
};
use crate::upk::keys::KeyRing;
use crate::upk::mesh::{self, MeshGeometry};
use crate::upk::tables::Export;
use crate::upk::{material, props, skeletal_mesh, static_mesh, texture, thumbs, Body, Package};

/// UV channel of the body mesh the decal skin (`1_Diffuse_Skin`,
/// `2_Diffuse_Skin_Mask`, AlphaConsole `Diffuse` / `Skin`) is mapped with.
/// Verified on the Octane: the body section's UV0 islands match the
/// AlphaConsole body template pixel for pixel, UV2 differs (see
/// `docs_rl/skeletal_mesh.md`).
pub const DECAL_UV_CHANNEL: usize = 0;
/// Largest mip embedded for chassis / wheel textures.
const PART_TEXTURE_MAX: u32 = 512;
/// Largest mip written as the 2D template.
const TEMPLATE_MAX: u32 = 1024;

pub struct Built {
    pub glb: Vec<u8>,
    pub template: Option<RgbaImage>,
    pub skin_size: (u32, u32),
}

struct Opened {
    pkg: Package,
    body: Body,
}

/// `file` in `dir`, matched case-insensitively.
fn resolve(dir: &Path, file: &str) -> Option<PathBuf> {
    let exact = dir.join(file);
    if exact.is_file() {
        return Some(exact);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(file))
        .map(|e| e.path())
}

fn open(cooked: &Path, ring: &KeyRing, file: &str) -> AppResult<Opened> {
    let path = resolve(cooked, file).ok_or_else(|| AppError::FileNotFound(file.to_string()))?;
    let bytes = std::fs::read(&path).map_err(|e| AppError::from_game_io(e, &path))?;
    let pkg = Package::open(bytes, ring)?;
    let body = pkg.body()?;
    Ok(Opened { pkg, body })
}

/// The packages a model draws from; `Startup.upk` is opened on first use.
struct Sources<'a> {
    cooked: &'a Path,
    ring: &'a KeyRing,
    startup: OnceCell<Option<Opened>>,
}

impl<'a> Sources<'a> {
    fn new(cooked: &'a Path, ring: &'a KeyRing) -> Self {
        Self {
            cooked,
            ring,
            startup: OnceCell::new(),
        }
    }

    fn startup(&self) -> Option<&Opened> {
        self.startup
            .get_or_init(|| match open(self.cooked, self.ring, STARTUP_PACKAGE) {
                Ok(o) => Some(o),
                Err(err) => {
                    tracing::warn!(%err, "Startup.upk unreadable: no default wheel or stock materials");
                    None
                }
            })
            .as_ref()
    }
}

pub fn build(cooked: &Path, ring: &KeyRing, target: &ModelTarget) -> AppResult<Built> {
    let sources = Sources::new(cooked, ring);
    match target.source {
        Source::Car {
            package,
            body_id,
            template,
        } => build_car(&sources, package, body_id, template),
        Source::Ball {
            package,
            mesh,
            texture,
        } => build_ball(&sources, package, mesh, texture),
    }
}

// ── Body product asset ───────────────────────────────────────────────────

#[derive(Debug, Default, Clone, Copy)]
struct Axle {
    mesh_radius: Option<f32>,
    offset_side: Option<f32>,
}

#[derive(Debug, Default)]
struct BodyAsset {
    mesh: i32,
    skin_material: Option<usize>,
    front: Axle,
    back: Axle,
}

fn body_asset(o: &Opened) -> Option<BodyAsset> {
    let (pkg, body) = (&o.pkg, &o.body);
    let mut assets: Vec<&Export> = pkg
        .exports
        .iter()
        .filter(|e| pkg.class_of(e) == "ProductAsset_Body_TA")
        .collect();
    // The `_Dev` variant is an editor copy.
    assets.sort_by_key(|e| e.object_name.to_ascii_lowercase().ends_with("_dev"));
    let e = assets.first()?;
    let buf = &body.data;
    let pos = body.export_pos(e)?;
    let (tags, _) = props::walk(buf, pos + 4, &pkg.names).ok()?;
    let axle = |name: &str| -> Axle {
        let Some(p) = props::find(&tags, name) else {
            return Axle::default();
        };
        let Ok((fields, _)) = props::walk(buf, p.value_pos, &pkg.names) else {
            return Axle::default();
        };
        let f = |n: &str| props::find(&fields, n).and_then(|p| p.as_f32(buf));
        Axle {
            mesh_radius: f("WheelMeshRadius").or_else(|| f("WheelRadius")),
            offset_side: f("WheelMeshOffsetSide"),
        }
    };
    Some(BodyAsset {
        mesh: props::find(&tags, "Mesh")
            .and_then(|p| p.as_i32(buf))
            .unwrap_or(0),
        skin_material: props::find(&tags, "SkinMaterialIndex")
            .and_then(|p| p.as_i32(buf))
            .and_then(|i| usize::try_from(i).ok()),
        front: axle("FrontAxle"),
        back: axle("BackAxle"),
    })
}

/// The body's skeletal mesh: the one the product asset names (export, or a
/// forced export found by name in `Startup.upk`), else the largest one.
fn body_mesh<'s>(
    body_pkg: &'s Opened,
    sources: &'s Sources<'_>,
    asset: Option<&BodyAsset>,
) -> AppResult<(skeletal_mesh::SkeletalMesh, &'s Opened)> {
    let pkg = &body_pkg.pkg;
    if let Some(index) = asset.map(|a| a.mesh).filter(|&i| i != 0) {
        let name = crate::upk::tables::object_name(index, &pkg.imports, &pkg.exports).to_string();
        let local = mesh::find_export(pkg, "SkeletalMesh", &name).map(|e| (e, body_pkg));
        let found = local.or_else(|| {
            let s = sources.startup()?;
            mesh::find_export(&s.pkg, "SkeletalMesh", &name).map(|e| (e, s))
        });
        if let Some((e, src)) = found {
            return Ok((skeletal_mesh::read(&src.pkg, &src.body, e)?, src));
        }
        tracing::warn!(mesh = %name, "body mesh not found, using the largest skeletal mesh");
    }
    let e = pkg
        .exports
        .iter()
        .filter(|e| pkg.class_of(e) == "SkeletalMesh")
        .max_by_key(|e| e.serial_size)
        .ok_or_else(|| AppError::Unsupported("no skeletal mesh in the body package".into()))?;
    Ok((skeletal_mesh::read(pkg, &body_pkg.body, e)?, body_pkg))
}

// ── Textures ─────────────────────────────────────────────────────────────

/// Decodes the largest mip of `export` not wider than `max` (or the
/// smallest one). Returns the image and the texture's largest stored size.
fn texture_image(
    cooked: &Path,
    src: &Opened,
    export: &Export,
    max: u32,
) -> AppResult<(RgbaImage, (u32, u32))> {
    let (pkg, body) = (&src.pkg, &src.body);
    let pos = body
        .export_pos(export)
        .ok_or_else(|| AppError::Upk(format!("{}: not in the body", export.object_name)))?;
    let tex = texture::parse_texture(
        &body.data,
        pos,
        export.serial_size,
        export.index,
        &export.object_name,
        &pkg.names,
    )?;
    let stored: Vec<&texture::Mip> = tex.mips.iter().filter(|m| !m.is_empty()).collect();
    let size = stored
        .iter()
        .map(|m| (m.width, m.height))
        .max()
        .unwrap_or((tex.width, tex.height));
    let mut candidates: Vec<&texture::Mip> = stored.clone();
    // Fitting mips first (largest first), then the too-large ones (smallest first).
    candidates.sort_by_key(|m| {
        if m.width <= max {
            (0, u32::MAX - m.width)
        } else {
            (1, m.width)
        }
    });
    let mut last = AppError::Upk(format!("{}: no readable mip", export.object_name));
    for mip in candidates {
        match thumbs::read_mip(cooked, &body.data, tex.tfc_name.as_deref(), mip)
            .and_then(|raw| texture::decode(tex.format, mip.width, mip.height, &raw))
        {
            Ok(img) => return Ok((img, size)),
            Err(e) => last = e.into(),
        }
    }
    Err(last)
}

fn opaque(mut img: RgbaImage) -> RgbaImage {
    img.pixels_mut().for_each(|p| p[3] = 255);
    img
}

pub fn png(img: &RgbaImage) -> AppResult<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| AppError::Internal(format!("PNG encode: {e}")))?;
    Ok(out.into_inner())
}

/// The base colour texture of material `name` (a MIC of one of `srcs`):
/// its `Diffuse`-like parameter, resolved to a texture export of any source.
fn diffuse_texture(cooked: &Path, srcs: &[&Opened], name: &str) -> Option<RgbaImage> {
    let src = srcs
        .iter()
        .find(|s| mesh::find_export(&s.pkg, "MaterialInstanceConstant", name).is_some())?;
    let params: Vec<material::TextureParam> = material::texture_params(&src.pkg, &src.body)
        .into_iter()
        .filter(|p| p.material.eq_ignore_ascii_case(name))
        .collect();
    let score = |p: &material::TextureParam| {
        let n = p.parameter.to_ascii_lowercase();
        match n.as_str() {
            "diffuse" => 0,
            "basecolor" | "albedo" => 1,
            _ if n.contains("diffuse") && !n.contains("skin") => 2,
            _ => 9,
        }
    };
    let best = params
        .iter()
        .filter(|p| score(p) < 9)
        .min_by_key(|p| score(p))?;
    // The bound texture: an export of the MIC's package or, for an import,
    // an export of that name in any source.
    let local = (best.object > 0)
        .then(|| {
            src.pkg
                .exports
                .get(best.object as usize - 1)
                .map(|e| (e, *src))
        })
        .flatten();
    let (export, owner) = local.or_else(|| {
        srcs.iter().find_map(|s| {
            mesh::find_export(&s.pkg, "Texture2D", &best.object_name).map(|e| (e, *s))
        })
    })?;
    match texture_image(cooked, owner, export, PART_TEXTURE_MAX) {
        Ok((img, _)) => Some(opaque(img)),
        Err(err) => {
            tracing::debug!(material = name, %err, "material texture skipped");
            None
        }
    }
}

fn attach_textures(cooked: &Path, srcs: &[&Opened], parts: &mut [Part]) {
    let mut cache: std::collections::HashMap<String, Option<Arc<Vec<u8>>>> = Default::default();
    for p in parts
        .iter_mut()
        .filter(|p| p.role != Role::Body && p.role != Role::Glass)
    {
        let png = cache
            .entry(p.source.clone())
            .or_insert_with(|| {
                diffuse_texture(cooked, srcs, &p.source)
                    .and_then(|img| png(&img).ok())
                    .map(Arc::new)
            })
            .clone();
        p.texture = png;
    }
}

// ── Cars ─────────────────────────────────────────────────────────────────

fn uv_order(role: Role) -> Vec<usize> {
    if role == Role::Body {
        let mut order = vec![DECAL_UV_CHANNEL];
        order.extend((0..4).filter(|&c| c != DECAL_UV_CHANNEL));
        order
    } else {
        vec![0]
    }
}

/// The default wheel as one part per material, centred, with its radius
/// (half its largest extent across the axle, which is Y).
fn wheel_template(sources: &Sources<'_>) -> (Vec<Part>, f32) {
    let loaded = sources.startup().and_then(|s| {
        let e = mesh::find_export(&s.pkg, "StaticMesh", DEFAULT_WHEEL_MESH)?;
        match static_mesh::read(&s.pkg, &s.body, e) {
            Ok(m) => Some((m, s)),
            Err(err) => {
                tracing::warn!(%err, "default wheel unreadable, using cylinders");
                None
            }
        }
    });
    let Some((m, s)) = loaded else {
        return (vec![cylinder(1.0, 0.8, 32)], 1.0);
    };
    let Some((lo, hi)) = m.lod.bounds() else {
        return (vec![cylinder(1.0, 0.8, 32)], 1.0);
    };
    let centre = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let radius = ((hi[0] - lo[0]).max(hi[2] - lo[2]) / 2.0).max(1e-3);
    let mut parts = assemble::parts_from_mesh(&m.lod, &m.materials, &|_, _| Role::Wheel, &uv_order);
    attach_textures(sources.cooked, &[s], &mut parts);
    let parts = parts
        .into_iter()
        .map(|p| {
            p.placed(Placement {
                scale: [1.0; 3],
                translation: centre.map(|c| -c),
            })
        })
        .collect();
    (parts, radius)
}

/// A closed cylinder along Y (radius `r`, width `w`), for wheels when the
/// stock wheel mesh is unavailable.
fn cylinder(r: f32, w: f32, segments: u32) -> Part {
    let mut p = Part {
        role: Role::Wheel,
        source: "wheel".into(),
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: vec![Vec::new()],
        indices: Vec::new(),
        texture: None,
    };
    let h = w / 2.0;
    for i in 0..=segments {
        let a = i as f32 / segments as f32 * std::f32::consts::TAU;
        let (x, z) = (a.cos(), a.sin());
        for y in [-h, h] {
            p.positions.push([x * r, y, z * r]);
            p.normals.push([x, 0.0, z]);
            p.uvs[0].push([i as f32 / segments as f32, if y < 0.0 { 0.0 } else { 1.0 }]);
        }
    }
    for i in 0..segments {
        let b = i * 2;
        p.indices.extend([b, b + 2, b + 1, b + 1, b + 2, b + 3]);
    }
    for (y, ny) in [(-h, -1.0f32), (h, 1.0)] {
        let centre = p.positions.len() as u32;
        p.positions.push([0.0, y, 0.0]);
        p.normals.push([0.0, ny, 0.0]);
        p.uvs[0].push([0.5, 0.5]);
        for i in 0..=segments {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            p.positions.push([a.cos() * r, y, a.sin() * r]);
            p.normals.push([0.0, ny, 0.0]);
            p.uvs[0].push([0.5 + a.cos() / 2.0, 0.5 + a.sin() / 2.0]);
        }
        for i in 0..segments {
            p.indices.extend([centre, centre + 1 + i, centre + 2 + i]);
        }
    }
    p
}

/// Wheel centres `(corner, position)` from the body's bones: the disc bone
/// of each corner (where the wheel mesh is drawn), else its translation bone.
fn wheel_anchors(m: &skeletal_mesh::SkeletalMesh) -> Vec<(&'static str, [f32; 3])> {
    let positions = m.bone_positions();
    let mut out = Vec::new();
    for corner in ["FL", "FR", "BL", "BR"] {
        let starts = |n: &str| {
            n.get(..2).is_some_and(|p| p.eq_ignore_ascii_case(corner))
                && n.as_bytes().get(2) == Some(&b'_')
        };
        let bone = m
            .find_bone(|n| starts(n) && n.ends_with("_Disc_jnt"))
            .or_else(|| m.find_bone(|n| starts(n) && n.contains("WheelTranslation")));
        if let Some(b) = bone {
            out.push((corner, positions[b]));
        }
    }
    out
}

fn build_car(
    sources: &Sources<'_>,
    package: &str,
    body_id: Option<i32>,
    template: Option<StockTexture>,
) -> AppResult<Built> {
    let body_pkg = open(sources.cooked, sources.ring, package)?;
    let asset = body_asset(&body_pkg);
    let (skel, mesh_src) = body_mesh(&body_pkg, sources, asset.as_ref())?;
    // `SkinMaterialIndex` is omitted when it is the class default (the
    // Dominus): then the body-named material, else slot 0.
    let skin_slot = asset
        .as_ref()
        .and_then(|a| a.skin_material)
        .filter(|&i| i < skel.materials.len())
        .or_else(|| {
            skel.materials.iter().position(|m| {
                let n = m.name.to_ascii_lowercase();
                n.contains("body") && assemble::role_for(&m.name) == Role::Other
            })
        })
        .or(Some(0));
    let mut parts = assemble::parts_from_mesh(
        &skel.lod,
        &skel.materials,
        &|slot, name| {
            if Some(slot) == skin_slot {
                Role::Body
            } else {
                assemble::role_for(name)
            }
        },
        &uv_order,
    );
    // Extra static meshes of the body drawn with it (Fennec's lenses).
    for e in body_pkg.pkg.exports.iter().filter(|e| {
        body_pkg.pkg.class_of(e) == "StaticMesh"
            && e.object_name.to_ascii_lowercase().contains("lens")
    }) {
        match static_mesh::read(&body_pkg.pkg, &body_pkg.body, e) {
            Ok(sm) => parts.extend(assemble::parts_from_mesh(
                &sm.lod,
                &sm.materials,
                &|_, name| match assemble::role_for(name) {
                    Role::Other => Role::Lights,
                    r => r,
                },
                &uv_order,
            )),
            Err(err) => tracing::debug!(%err, "body attachment skipped"),
        }
    }
    let mut srcs: Vec<&Opened> = vec![&body_pkg];
    if !std::ptr::eq(mesh_src, &body_pkg) {
        srcs.push(mesh_src);
    }
    if let Some(s) = sources.startup() {
        if !srcs.iter().any(|o| std::ptr::eq(*o, s)) {
            srcs.push(s);
        }
    }
    attach_textures(sources.cooked, &srcs, &mut parts);

    // Wheels.
    let (wheel, wheel_radius) = wheel_template(sources);
    let mut wheels = Vec::new();
    for (corner, centre) in wheel_anchors(&skel) {
        let axle = asset
            .as_ref()
            .map(|a| {
                if corner.starts_with('F') {
                    a.front
                } else {
                    a.back
                }
            })
            .unwrap_or_default();
        let radius = axle.mesh_radius.filter(|r| *r > 1.0).unwrap_or(12.5);
        let side = if centre[1] < 0.0 { -1.0 } else { 1.0 };
        let s = radius / wheel_radius;
        let place = Placement {
            // The stock wheel faces +Y (the car's right): mirror it on the left.
            scale: [s, s * side, s],
            translation: [
                centre[0],
                centre[1] + side * axle.offset_side.unwrap_or(0.0),
                centre[2],
            ],
        };
        wheels.extend(wheel.iter().map(|p| p.placed(place)));
    }
    if wheels.is_empty() {
        tracing::warn!(package, "no wheel bones: model without wheels");
    }

    let scene = assemble::to_scene(
        vec![("car".into(), parts), ("wheels".into(), wheels)],
        Anchor::Ground,
    );
    let glb = glb::write(&scene)?;

    let (template, skin_size) = car_template(sources, body_id, template, &skel.lod, skin_slot);
    Ok(Built {
        glb,
        template,
        skin_size,
    })
}

/// The 2D guide and the decal art size: the hybrid donor's `1_Diffuse_Skin`,
/// else the configured stock texture, else the body's UV layout drawn from
/// the mesh (2048², the size of every stock decal art).
fn car_template(
    sources: &Sources<'_>,
    body_id: Option<i32>,
    stock: Option<StockTexture>,
    geom: &MeshGeometry,
    skin_slot: Option<usize>,
) -> (Option<RgbaImage>, (u32, u32)) {
    let donor = body_id
        .and_then(crate::decals::targets::donor_for)
        .and_then(|d| d.hybrid.as_ref());
    if let Some(d) = donor {
        match donor_art(sources, d.file) {
            Ok((img, size)) => return (Some(opaque(img)), size),
            Err(err) => tracing::warn!(donor = d.file, %err, "donor art unreadable"),
        }
    }
    if let Some(s) = stock {
        let found = open(sources.cooked, sources.ring, s.package).and_then(|o| {
            let e = mesh::find_export(&o.pkg, "Texture2D", s.texture)
                .ok_or_else(|| AppError::NotFound(s.texture.to_string()))?;
            texture_image(sources.cooked, &o, e, TEMPLATE_MAX)
        });
        match found {
            Ok((img, size)) => return (Some(opaque(img)), size),
            Err(err) => tracing::warn!(package = s.package, %err, "template texture unreadable"),
        }
    }
    let layout = skin_slot.map(|slot| uv_layout(geom, slot, TEMPLATE_MAX));
    (layout, (2048, 2048))
}

fn donor_art(sources: &Sources<'_>, file: &str) -> AppResult<(RgbaImage, (u32, u32))> {
    let o = open(sources.cooked, sources.ring, file)?;
    let param = material::texture_params(&o.pkg, &o.body)
        .into_iter()
        .find(|p| p.parameter.eq_ignore_ascii_case(ART_PARAM) && p.object > 0)
        .ok_or_else(|| AppError::Unsupported(format!("{file}: no local {ART_PARAM}")))?;
    let e = o
        .pkg
        .exports
        .get(param.object as usize - 1)
        .ok_or_else(|| AppError::Upk(format!("{file}: bad texture reference")))?;
    texture_image(sources.cooked, &o, e, TEMPLATE_MAX)
}

/// The skin's UV islands (white on dark grey), drawn from the mesh.
pub fn uv_layout(geom: &MeshGeometry, slot: usize, size: u32) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(size, size, image::Rgba([40, 40, 44, 255]));
    let Some(uv) = geom.uvs.get(DECAL_UV_CHANNEL) else {
        return img;
    };
    let s = size as f32;
    for sec in geom.sections.iter().filter(|s| s.material == slot) {
        for t in geom.indices[sec.first_index..sec.first_index + sec.triangles * 3].chunks_exact(3)
        {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| {
                let p = uv[i as usize];
                [p[0] * s, p[1] * s]
            });
            fill_triangle(&mut img, a, b, c, image::Rgba([235, 235, 235, 255]));
        }
    }
    img
}

fn fill_triangle(
    img: &mut RgbaImage,
    a: [f32; 2],
    b: [f32; 2],
    c: [f32; 2],
    color: image::Rgba<u8>,
) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0) as i64;
    let max_x = (a[0].max(b[0]).max(c[0]).ceil() as i64).min(w - 1);
    let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0) as i64;
    let max_y = (a[1].max(b[1]).max(c[1]).ceil() as i64).min(h - 1);
    let edge = |p: [f32; 2], q: [f32; 2], x: f32, y: f32| {
        (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
    };
    let area = edge(a, b, c[0], c[1]);
    if area.abs() < 1e-9 {
        return;
    }
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (w0, w1, w2) = (edge(b, c, px, py), edge(c, a, px, py), edge(a, b, px, py));
            let inside = if area > 0.0 {
                w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0
            } else {
                w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0
            };
            if inside {
                img.put_pixel(x as u32, y as u32, color);
            }
        }
    }
}

// ── Ball ─────────────────────────────────────────────────────────────────

fn build_ball(
    sources: &Sources<'_>,
    package: &str,
    mesh_name: &str,
    texture_name: &str,
) -> AppResult<Built> {
    let o = open(sources.cooked, sources.ring, package)?;
    let e = mesh::find_export(&o.pkg, "StaticMesh", mesh_name)
        .ok_or_else(|| AppError::NotFound(format!("{mesh_name} in {package}")))?;
    let m = static_mesh::read(&o.pkg, &o.body, e)?;
    // Every section of the ball is drawn with the ball material: all `body`.
    let parts = assemble::parts_from_mesh(&m.lod, &m.materials, &|_, _| Role::Body, &|_| vec![0]);
    let glb = glb::write(&assemble::to_scene(
        vec![("ball".into(), parts)],
        Anchor::Centre,
    ))?;
    let (template, skin_size) = match mesh::find_export(&o.pkg, "Texture2D", texture_name)
        .map(|t| texture_image(sources.cooked, &o, t, TEMPLATE_MAX))
    {
        Some(Ok((img, size))) => (Some(opaque(img)), size),
        Some(Err(err)) => {
            tracing::warn!(%err, "ball texture unreadable");
            (None, (1024, 1024))
        }
        None => (None, (1024, 1024)),
    };
    Ok(Built {
        glb,
        template,
        skin_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upk::mesh::MeshSection;

    #[test]
    fn body_uvs_put_the_decal_channel_first() {
        assert_eq!(uv_order(Role::Body)[0], DECAL_UV_CHANNEL);
        assert_eq!(uv_order(Role::Body).len(), 4);
        assert_eq!(uv_order(Role::Chassis), vec![0]);
    }

    #[test]
    fn wheels_anchor_on_disc_bones_else_translation() {
        let bone = |name: &str, parent: usize, position: [f32; 3]| skeletal_mesh::Bone {
            name: name.into(),
            parent,
            orientation: [0.0, 0.0, 0.0, -1.0],
            position,
        };
        let m = skeletal_mesh::SkeletalMesh {
            name: "t".into(),
            materials: Vec::new(),
            bones: vec![
                bone("root_jnt", 0, [0.0; 3]),
                bone("FL_WheelTranslation_jnt", 0, [50.0, -25.0, -6.0]),
                bone("FL_Disc_jnt", 1, [0.0, -2.0, 0.0]),
                bone("FL_Disc_geo_jnt", 2, [0.0, -9.0, 0.0]),
                bone("BR_WheelTranslation_jnt", 0, [-35.0, 26.0, -4.0]),
                bone("é_odd", 0, [0.0; 3]),
            ],
            lod: MeshGeometry::default(),
        };
        let anchors = wheel_anchors(&m);
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0], ("FL", [50.0, -27.0, -6.0]));
        assert_eq!(anchors[1], ("BR", [-35.0, 26.0, -4.0]));
    }

    #[test]
    fn cylinder_is_closed_and_valid() {
        let c = cylinder(2.0, 1.0, 8);
        assert!(c.indices.iter().all(|&i| (i as usize) < c.positions.len()));
        assert_eq!(c.indices.len() % 3, 0);
        let max_r = c
            .positions
            .iter()
            .map(|p| (p[0] * p[0] + p[2] * p[2]).sqrt())
            .fold(0f32, f32::max);
        assert!((max_r - 2.0).abs() < 1e-4);
    }

    #[test]
    fn layout_fills_the_skin_islands() {
        let geom = MeshGeometry {
            positions: vec![[0.0; 3]; 3],
            normals: vec![[0.0; 3]; 3],
            uvs: vec![vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]],
            indices: vec![0, 1, 2],
            sections: vec![MeshSection {
                material: 1,
                first_index: 0,
                triangles: 1,
            }],
        };
        let img = uv_layout(&geom, 1, 64);
        assert_eq!(img.get_pixel(5, 5)[0], 235);
        assert_eq!(img.get_pixel(60, 60)[0], 40);
        // Another slot draws nothing.
        assert_eq!(uv_layout(&geom, 0, 64).get_pixel(5, 5)[0], 40);
    }

    /// Builds every model from the real install (needs keys.txt).
    #[test]
    #[ignore]
    fn builds_every_target_from_the_install() {
        let (cooked, ring) = crate::upk::mesh::tests::real_install();
        for t in crate::models::targets::TARGETS {
            let b = build(&cooked, &ring, t).unwrap_or_else(|e| panic!("{}: {e}", t.key));
            assert!(b.glb.len() > 10_000, "{}", t.key);
            assert!(b.template.is_some(), "{}", t.key);
            assert!(b.skin_size.0 >= 512, "{}", t.key);
        }
    }
}
