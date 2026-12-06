//! Editor project → pack in the app's libraries.
//!
//! - **Car**: a hybrid pack (`decals::library`): `<decals library>/<Pack>/
//!   <Body>/Template.json` with `1_Diffuse_Skin: hybrid_art.png` and
//!   `2_Diffuse_Skin_Mask: hybrid_zones.png`, the layout `decals::convert`
//!   writes and `decals_apply` takes.
//! - **Ball**: an AlphaConsole-style ball pack (`ball::library`):
//!   `<ball library>/<Pack>/Default/Template.json` with `Params.Diffuse`.
//!
//! The textures are the project's `render/*.png`, composed by the front-end
//! at the skin's native size. Packs made here carry a marker file so a later
//! export of the same project replaces them; a pack the editor did not make
//! is never overwritten.

use std::path::{Path, PathBuf};

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::base::{fsx, AppError, AppResult};
use crate::decals::convert;
use crate::editor::projects::{self, ProjectKind, RenderRole};
use crate::editor::targets;

/// `Group` of the packs made in the editor.
pub const EDITOR_GROUP: &str = "ALXS Editor";
/// Marker written next to the `Template.json` of packs made in the editor.
pub const MARKER_FILE: &str = ".alxs-editor.json";
pub const BALL_IMAGE_FILE: &str = "diffuse.png";
pub const PACK_NAME_MAX_CHARS: usize = 64;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub project_id: String,
    /// Pack name (folder + display name).
    pub name: String,
    /// Replace a pack of the same name made in the editor by another project.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Marker {
    project_id: String,
}

/// Where a pack was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub pack_name: String,
    /// Body or ball variant folder.
    pub variant: String,
    pub dir: PathBuf,
}

/// Folder-safe pack name.
pub fn pack_name(raw: &str) -> AppResult<String> {
    let trimmed: String = raw.trim().chars().take(PACK_NAME_MAX_CHARS).collect();
    if trimmed.trim().is_empty() {
        return Err(AppError::InvalidInput("the pack needs a name".into()));
    }
    Ok(fsx::sanitize_file_name(&trimmed))
}

/// The art's alpha is the material's highlight mask: none (as
/// `decals::convert` writes it). The browser exports opaque PNGs because a
/// canvas cannot keep colours under alpha 0.
pub fn art_for_game(img: &mut RgbaImage) {
    img.pixels_mut().for_each(|p| p.0[3] = 0);
}

/// Zone mask channels: R team, G accent; B (paint) and A (animated) unused
/// (black / opaque, as `decals::convert` writes them).
pub fn zones_for_game(img: &mut RgbaImage) {
    img.pixels_mut().for_each(|p| {
        p.0[2] = 0;
        p.0[3] = 255;
    });
}

/// Ball texture: opaque.
pub fn ball_for_game(img: &mut RgbaImage) {
    img.pixels_mut().for_each(|p| p.0[3] = 255);
}

fn read_marker(dir: &Path) -> Option<Marker> {
    let raw = std::fs::read(dir.join(MARKER_FILE)).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Checks that `dir` may receive the pack: new, made by this project, or
/// made in the editor and `overwrite` is set.
fn claim(dir: &Path, project_id: &str, overwrite: bool) -> AppResult<()> {
    let has_pack = dir.is_dir() && crate::decals::library::manifest_in(dir).is_some();
    if !has_pack {
        return Ok(());
    }
    match read_marker(dir) {
        Some(m) if m.project_id == project_id || overwrite => Ok(()),
        Some(_) => Err(AppError::Conflict(format!(
            "a pack named \"{}\" already exists",
            dir.parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ))),
        None => Err(AppError::NotAllowed(
            "a pack with this name exists and was not made in the editor: choose another name"
                .into(),
        )),
    }
}

fn write_png(path: &Path, img: &RgbaImage) -> AppResult<()> {
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )?;
    fsx::write_atomic(path, &bytes)
}

fn write_marker(dir: &Path, project_id: &str) -> AppResult<()> {
    fsx::write_json(
        &dir.join(MARKER_FILE),
        &Marker {
            project_id: project_id.to_string(),
        },
    )
}

fn load_render(projects_root: &Path, id: &str, role: RenderRole) -> AppResult<RgbaImage> {
    let path = projects::render_path(projects_root, id, role)?;
    if !path.is_file() {
        return Err(AppError::NotFound(format!(
            "render {} of project {id}",
            role.file_name()
        )));
    }
    Ok(image::open(&path)?.to_rgba8())
}

/// Writes the project's pack into `decals_root` (car) or `ball_root` (ball).
pub fn export(
    projects_root: &Path,
    decals_root: &Path,
    ball_root: &Path,
    req: &ExportRequest,
) -> AppResult<(ProjectKind, Written)> {
    let project = projects::stored(projects_root, &req.project_id)?;
    let name = pack_name(&req.name)?;
    match project.kind {
        ProjectKind::Decal => {
            let body_id = project
                .body_id
                .ok_or_else(|| AppError::InvalidInput("the project has no body".into()))?;
            let body = targets::hybrid_body(body_id).ok_or_else(|| {
                AppError::Unsupported(format!("body {body_id} has no hybrid decal donor"))
            })?;
            let mut art = load_render(projects_root, &req.project_id, RenderRole::Art)?;
            let mut zones = load_render(projects_root, &req.project_id, RenderRole::Zones)?;
            if art.dimensions() != zones.dimensions() {
                return Err(AppError::InvalidInput(format!(
                    "art {:?} and zones {:?} differ in size",
                    art.dimensions(),
                    zones.dimensions()
                )));
            }
            let dir = decals_root.join(&name).join(&body.body_folder);
            claim(&dir, &req.project_id, req.overwrite)?;
            art_for_game(&mut art);
            zones_for_game(&mut zones);
            write_png(&dir.join(convert::ART_FILE), &art)?;
            write_png(&dir.join(convert::ZONES_FILE), &zones)?;
            let template = serde_json::json!({
                format!("{name} ({})", body.body_name): {
                    "Group": EDITOR_GROUP,
                    "BodyID": body.body_id,
                    "SkinID": 0,
                    "Body": {
                        "1_Diffuse_Skin": convert::ART_FILE,
                        "2_Diffuse_Skin_Mask": convert::ZONES_FILE,
                    },
                    "Chassis": {},
                }
            });
            fsx::write_json(&dir.join("Template.json"), &template)?;
            write_marker(&dir, &req.project_id)?;
            Ok((
                ProjectKind::Decal,
                Written {
                    pack_name: name,
                    variant: body.body_folder,
                    dir,
                },
            ))
        }
        ProjectKind::Ball => {
            let mut img = load_render(projects_root, &req.project_id, RenderRole::Ball)?;
            let dir = ball_root.join(&name).join(targets::BALL_FOLDER);
            claim(&dir, &req.project_id, req.overwrite)?;
            ball_for_game(&mut img);
            write_png(&dir.join(BALL_IMAGE_FILE), &img)?;
            let template = serde_json::json!({
                format!("{name} ({})", targets::BALL_FOLDER): {
                    "Group": EDITOR_GROUP,
                    "Params": { "Diffuse": BALL_IMAGE_FILE },
                }
            });
            fsx::write_json(&dir.join("Template.json"), &template)?;
            write_marker(&dir, &req.project_id)?;
            Ok((
                ProjectKind::Ball,
                Written {
                    pack_name: name,
                    variant: targets::BALL_FOLDER.into(),
                    dir,
                },
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::projects::{save, save_render, ProjectInput};
    use image::Rgba;

    const ID: &str = "11111111-2222-3333-4444-555555555555";
    const OTHER: &str = "99999999-2222-3333-4444-555555555555";

    fn png(w: u32, px: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        RgbaImage::from_pixel(w, w, Rgba(px))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    struct Roots {
        _tmp: tempfile::TempDir,
        projects: PathBuf,
        decals: PathBuf,
        ball: PathBuf,
    }

    fn roots() -> Roots {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().to_path_buf();
        Roots {
            projects: p.join("projects"),
            decals: p.join("decals"),
            ball: p.join("ball"),
            _tmp: tmp,
        }
    }

    fn car_project(r: &Roots, id: &str) {
        save(
            &r.projects,
            ProjectInput {
                id: id.into(),
                name: "Proj".into(),
                kind: ProjectKind::Decal,
                body_id: Some(23),
                doc: serde_json::json!({}),
            },
        )
        .unwrap();
        save_render(
            &r.projects,
            id,
            RenderRole::Art,
            &png(32, [10, 20, 30, 255]),
        )
        .unwrap();
        save_render(
            &r.projects,
            id,
            RenderRole::Zones,
            &png(32, [255, 0, 77, 128]),
        )
        .unwrap();
    }

    fn req(id: &str, name: &str, overwrite: bool) -> ExportRequest {
        ExportRequest {
            project_id: id.into(),
            name: name.into(),
            overwrite,
        }
    }

    #[test]
    fn pack_names_are_folder_safe() {
        assert_eq!(pack_name(" My: Pack ").unwrap(), "My_ Pack");
        assert!(pack_name("   ").is_err());
        assert_eq!(
            pack_name(&"x".repeat(200)).unwrap().len(),
            PACK_NAME_MAX_CHARS
        );
    }

    #[test]
    fn game_channels() {
        let mut art = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
        art_for_game(&mut art);
        assert_eq!(art.get_pixel(0, 0).0, [1, 2, 3, 0]);
        let mut zones = RgbaImage::from_pixel(1, 1, Rgba([200, 40, 9, 10]));
        zones_for_game(&mut zones);
        assert_eq!(zones.get_pixel(0, 0).0, [200, 40, 0, 255]);
    }

    #[test]
    fn exports_a_hybrid_pack_the_library_reads() {
        let r = roots();
        car_project(&r, ID);
        let (kind, w) = export(&r.projects, &r.decals, &r.ball, &req(ID, "Neon", false)).unwrap();
        assert_eq!(kind, ProjectKind::Decal);
        assert_eq!(w.variant, "Octane");
        let packs = crate::decals::library::scan(&[(r.decals.clone(), true)], false);
        assert_eq!(packs.len(), 1);
        let p = &packs[0];
        assert!(p.hybrid && p.supported, "{p:?}");
        assert_eq!(p.display_name, "Neon (Octane)");
        assert_eq!(p.group, EDITOR_GROUP);
        let art = image::open(w.dir.join(convert::ART_FILE))
            .unwrap()
            .to_rgba8();
        assert_eq!(art.get_pixel(0, 0).0, [10, 20, 30, 0]);
        let zones = image::open(w.dir.join(convert::ZONES_FILE))
            .unwrap()
            .to_rgba8();
        assert_eq!(zones.get_pixel(0, 0).0, [255, 0, 0, 255]);
        // Same project again: replaced in place.
        export(&r.projects, &r.decals, &r.ball, &req(ID, "Neon", false)).unwrap();
    }

    #[test]
    fn never_overwrites_foreign_packs() {
        let r = roots();
        car_project(&r, ID);
        car_project(&r, OTHER);
        export(&r.projects, &r.decals, &r.ball, &req(ID, "Neon", false)).unwrap();
        let conflict = export(&r.projects, &r.decals, &r.ball, &req(OTHER, "Neon", false));
        assert!(matches!(conflict, Err(AppError::Conflict(_))));
        export(&r.projects, &r.decals, &r.ball, &req(OTHER, "Neon", true)).unwrap();

        // A pack imported from AlphaConsole (no marker).
        let foreign = r.decals.join("Imported").join("Octane");
        std::fs::create_dir_all(&foreign).unwrap();
        std::fs::write(foreign.join("Template.json"), "{}").unwrap();
        let refused = export(&r.projects, &r.decals, &r.ball, &req(ID, "Imported", true));
        assert!(matches!(refused, Err(AppError::NotAllowed(_))));
    }

    #[test]
    fn exports_a_ball_pack() {
        let r = roots();
        save(
            &r.projects,
            ProjectInput {
                id: ID.into(),
                name: "Ball".into(),
                kind: ProjectKind::Ball,
                body_id: None,
                doc: serde_json::json!({}),
            },
        )
        .unwrap();
        assert!(matches!(
            export(&r.projects, &r.decals, &r.ball, &req(ID, "Orb", false)),
            Err(AppError::NotFound(_))
        ));
        save_render(&r.projects, ID, RenderRole::Ball, &png(32, [9, 9, 9, 100])).unwrap();
        let (kind, w) = export(&r.projects, &r.decals, &r.ball, &req(ID, "Orb", false)).unwrap();
        assert_eq!(kind, ProjectKind::Ball);
        let packs = crate::ball::library::scan_root(&r.ball, false);
        assert_eq!(packs.len(), 1);
        assert!(packs[0].supported);
        assert_eq!(packs[0].display_name, "Orb (Default)");
        let img = image::open(w.dir.join(BALL_IMAGE_FILE)).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(0, 0).0[3], 255);
    }

    #[test]
    fn mismatched_renders_are_refused() {
        let r = roots();
        car_project(&r, ID);
        save_render(&r.projects, ID, RenderRole::Zones, &png(16, [0, 0, 0, 255])).unwrap();
        assert!(export(&r.projects, &r.decals, &r.ball, &req(ID, "X", false)).is_err());
    }
}
