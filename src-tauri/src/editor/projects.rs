//! Editor projects: the layer document, the images it uses and the last
//! renders, one folder per project under `%LOCALAPPDATA%\ALXS-RL-Mod\editor\
//! projects\<id>\`:
//!
//! - `project.json` — [`StoredProject`]; `doc` is the front-end's layer
//!   document (validated there with zod, kept opaque here).
//! - `assets/<sha>.<ext>` — imported images, copied so a project stays
//!   re-editable when the originals move. Content-addressed: importing the
//!   same image twice stores it once.
//! - `render/{art,zones,ball,thumb}.png` — textures composed by the
//!   front-end at full size, read by the pack export.
//!
//! Images never leave the machine.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::base::{fsx, AppError, AppResult};

pub const PROJECT_FILE: &str = "project.json";
pub const ASSETS_DIR: &str = "assets";
pub const RENDER_DIR: &str = "render";

/// Largest image the editor imports.
pub const IMPORT_MAX_BYTES: u64 = 50 * 1024 * 1024;
/// Largest render PNG accepted over IPC.
pub const RENDER_MAX_BYTES: usize = 64 * 1024 * 1024;
/// Largest serialised project document.
pub const DOC_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Texture side limits (the game's skins are 2048², 4096 is plenty).
pub const RENDER_MIN_SIDE: u32 = 16;
pub const RENDER_MAX_SIDE: u32 = 4096;
pub const THUMB_MAX_SIDE: u32 = 512;
pub const NAME_MAX_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    /// Car body: hybrid art + zone mask.
    Decal,
    /// Standard ball texture.
    Ball,
}

/// What the front-end sends to save a project.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInput {
    pub id: String,
    pub name: String,
    pub kind: ProjectKind,
    #[serde(default)]
    pub body_id: Option<i32>,
    pub doc: serde_json::Value,
}

/// `project.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredProject {
    pub id: String,
    pub name: String,
    pub kind: ProjectKind,
    #[serde(default)]
    pub body_id: Option<i32>,
    pub updated_at: DateTime<Utc>,
    pub doc: serde_json::Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAsset {
    pub file_name: String,
    /// Absolute path (inside the app data folder, readable by the asset protocol).
    pub path: String,
}

/// A loaded project with the files it can reference.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectData {
    #[serde(flatten)]
    pub project: StoredProject,
    pub assets: Vec<ProjectAsset>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub kind: ProjectKind,
    pub body_id: Option<i32>,
    pub updated_at: DateTime<Utc>,
    pub preview_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderRole {
    Art,
    Zones,
    Ball,
    Thumb,
}

impl RenderRole {
    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw {
            "art" => Ok(Self::Art),
            "zones" => Ok(Self::Zones),
            "ball" => Ok(Self::Ball),
            "thumb" => Ok(Self::Thumb),
            other => Err(AppError::InvalidInput(format!(
                "unknown render role {other:?}"
            ))),
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Art => "art.png",
            Self::Zones => "zones.png",
            Self::Ball => "ball.png",
            Self::Thumb => "thumb.png",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderInfo {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

/// Project ids come from the front-end (`crypto.randomUUID()`): only
/// `[A-Za-z0-9-]`, so an id can never escape the projects folder.
pub fn validate_id(id: &str) -> AppResult<()> {
    let ok =
        (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(AppError::InvalidInput(format!("invalid project id {id:?}")))
    }
}

pub fn project_dir(root: &Path, id: &str) -> AppResult<PathBuf> {
    validate_id(id)?;
    Ok(root.join(id))
}

fn clean_name(raw: &str) -> AppResult<String> {
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX_CHARS)
        .collect();
    if name.is_empty() {
        return Err(AppError::InvalidInput("the project needs a name".into()));
    }
    Ok(name)
}

pub fn save(root: &Path, input: ProjectInput) -> AppResult<ProjectSummary> {
    let dir = project_dir(root, &input.id)?;
    if !input.doc.is_object() {
        return Err(AppError::InvalidInput(
            "the project document must be an object".into(),
        ));
    }
    let body_id = match input.kind {
        ProjectKind::Decal => Some(
            input
                .body_id
                .ok_or_else(|| AppError::InvalidInput("a car project needs a body".into()))?,
        ),
        ProjectKind::Ball => None,
    };
    let stored = StoredProject {
        id: input.id,
        name: clean_name(&input.name)?,
        kind: input.kind,
        body_id,
        updated_at: Utc::now(),
        doc: input.doc,
    };
    let raw = serde_json::to_vec_pretty(&stored)?;
    if raw.len() > DOC_MAX_BYTES {
        return Err(AppError::InvalidInput(
            "the project document is too large".into(),
        ));
    }
    fsx::write_atomic(&dir.join(PROJECT_FILE), &raw)?;
    Ok(summary(&dir, &stored))
}

fn read_stored(dir: &Path) -> AppResult<StoredProject> {
    let path = dir.join(PROJECT_FILE);
    let raw = std::fs::read(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            AppError::NotFound(format!("editor project {}", dir.display()))
        }
        _ => AppError::Io(e),
    })?;
    Ok(serde_json::from_slice(&raw)?)
}

fn summary(dir: &Path, p: &StoredProject) -> ProjectSummary {
    let thumb = dir.join(RENDER_DIR).join(RenderRole::Thumb.file_name());
    ProjectSummary {
        id: p.id.clone(),
        name: p.name.clone(),
        kind: p.kind,
        body_id: p.body_id,
        updated_at: p.updated_at,
        preview_path: thumb.is_file().then(|| thumb.display().to_string()),
    }
}

fn assets_of(dir: &Path) -> Vec<ProjectAsset> {
    let Ok(entries) = std::fs::read_dir(dir.join(ASSETS_DIR)) else {
        return Vec::new();
    };
    let mut out: Vec<ProjectAsset> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| ProjectAsset {
            file_name: e.file_name().to_string_lossy().into_owned(),
            path: e.path().display().to_string(),
        })
        .collect();
    out.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    out
}

pub fn load(root: &Path, id: &str) -> AppResult<ProjectData> {
    let dir = project_dir(root, id)?;
    let project = read_stored(&dir)?;
    if project.id != id {
        return Err(AppError::InvalidInput(format!(
            "project {id} names another id"
        )));
    }
    Ok(ProjectData {
        assets: assets_of(&dir),
        project,
    })
}

/// Every readable project, most recently saved first.
pub fn list(root: &Path) -> Vec<ProjectSummary> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<ProjectSummary> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let dir = e.path();
            match read_stored(&dir) {
                Ok(p) => Some(summary(&dir, &p)),
                Err(AppError::NotFound(_)) => None,
                Err(err) => {
                    tracing::warn!(dir = %dir.display(), %err, "editor project unreadable");
                    None
                }
            }
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.updated_at));
    out
}

pub fn delete(root: &Path, id: &str) -> AppResult<()> {
    let dir = project_dir(root, id)?;
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// Image type from the file's first bytes (the browser decodes it).
pub fn sniff_image(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("webp")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("gif")
    } else if head.starts_with(b"BM") {
        Some("bmp")
    } else {
        None
    }
}

/// Copies a user-chosen image into the project's `assets/`.
pub fn import_image(root: &Path, id: &str, source: &Path) -> AppResult<ProjectAsset> {
    let dir = project_dir(root, id)?;
    let meta = std::fs::metadata(source).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AppError::FileNotFound(source.display().to_string()),
        _ => AppError::Io(e),
    })?;
    if !meta.is_file() {
        return Err(AppError::InvalidInput(format!(
            "{} is not a file",
            source.display()
        )));
    }
    if meta.len() > IMPORT_MAX_BYTES {
        return Err(AppError::InvalidInput(format!(
            "{} is larger than {} MB",
            source.display(),
            IMPORT_MAX_BYTES / (1024 * 1024)
        )));
    }
    let bytes = std::fs::read(source)?;
    let ext = sniff_image(&bytes).ok_or_else(|| {
        AppError::InvalidInput(format!(
            "{} is not a PNG, JPEG, WebP, GIF or BMP image",
            source.display()
        ))
    })?;
    let file_name = format!("{}.{ext}", &fsx::sha256_bytes(&bytes)[..20]);
    let target = dir.join(ASSETS_DIR).join(&file_name);
    if !target.is_file() {
        fsx::write_atomic(&target, &bytes)?;
    }
    Ok(ProjectAsset {
        file_name,
        path: target.display().to_string(),
    })
}

/// Dimensions of a PNG, checked against the role's limits.
pub fn check_png(bytes: &[u8], role: RenderRole) -> AppResult<(u32, u32)> {
    if bytes.len() > RENDER_MAX_BYTES {
        return Err(AppError::InvalidInput("render larger than 64 MB".into()));
    }
    if sniff_image(bytes) != Some("png") {
        return Err(AppError::InvalidInput("renders must be PNG".into()));
    }
    let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png)
        .into_dimensions()?;
    let max = if role == RenderRole::Thumb {
        THUMB_MAX_SIDE
    } else {
        RENDER_MAX_SIDE
    };
    if !(RENDER_MIN_SIDE..=max).contains(&w) || !(RENDER_MIN_SIDE..=max).contains(&h) {
        return Err(AppError::InvalidInput(format!(
            "render size {w}×{h} outside {RENDER_MIN_SIDE}..{max}"
        )));
    }
    Ok((w, h))
}

/// Stores a texture composed by the front-end (`render/<role>.png`).
pub fn save_render(root: &Path, id: &str, role: RenderRole, bytes: &[u8]) -> AppResult<RenderInfo> {
    let dir = project_dir(root, id)?;
    let (width, height) = check_png(bytes, role)?;
    let path = dir.join(RENDER_DIR).join(role.file_name());
    fsx::write_atomic(&path, bytes)?;
    Ok(RenderInfo {
        path: path.display().to_string(),
        width,
        height,
    })
}

pub fn render_path(root: &Path, id: &str, role: RenderRole) -> AppResult<PathBuf> {
    Ok(project_dir(root, id)?
        .join(RENDER_DIR)
        .join(role.file_name()))
}

/// Loads a project's header (kind, body, name).
pub fn stored(root: &Path, id: &str) -> AppResult<StoredProject> {
    read_stored(&project_dir(root, id)?)
}

/// Removes folders of projects that were never saved (images imported,
/// then the editor closed) once they are older than `age`.
pub fn sweep_unsaved(root: &Path, age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0;
    for e in entries.flatten() {
        let dir = e.path();
        if !dir.is_dir() || dir.join(PROJECT_FILE).is_file() {
            continue;
        }
        let old = std::fs::metadata(&dir)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|d| d >= age);
        if old && std::fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    const ID: &str = "0b7c6f1e-2f2a-4f43-9d55-6a0c1d2e3f40";

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        RgbaImage::from_pixel(w, h, Rgba([1, 2, 3, 255]))
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn input(kind: ProjectKind, body: Option<i32>) -> ProjectInput {
        ProjectInput {
            id: ID.into(),
            name: "  My sticker  ".into(),
            kind,
            body_id: body,
            doc: serde_json::json!({ "version": 1, "layers": [] }),
        }
    }

    #[test]
    fn ids_cannot_escape_the_root() {
        assert!(validate_id(ID).is_ok());
        for bad in [
            "..",
            "../../x",
            "a/b",
            "short",
            "abc\\def12",
            "name with space",
        ] {
            assert!(validate_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn save_list_load_delete_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let s = save(root, input(ProjectKind::Decal, Some(23))).unwrap();
        assert_eq!(s.name, "My sticker");
        assert_eq!(s.body_id, Some(23));
        assert!(s.preview_path.is_none());
        save_render(root, ID, RenderRole::Thumb, &png(64, 64)).unwrap();
        let listed = list(root);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].preview_path.is_some());
        let loaded = load(root, ID).unwrap();
        assert_eq!(loaded.project.doc["version"], 1);
        assert!(loaded.assets.is_empty());
        delete(root, ID).unwrap();
        assert!(list(root).is_empty());
        assert!(matches!(load(root, ID), Err(AppError::NotFound(_))));
    }

    #[test]
    fn save_validates_kind_and_document() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save(dir.path(), input(ProjectKind::Decal, None)).is_err());
        let ball = save(dir.path(), input(ProjectKind::Ball, Some(23))).unwrap();
        assert_eq!(ball.body_id, None, "a ball has no body");
        let mut bad = input(ProjectKind::Ball, None);
        bad.doc = serde_json::json!([1, 2]);
        assert!(save(dir.path(), bad).is_err());
        let mut unnamed = input(ProjectKind::Ball, None);
        unnamed.name = " \n ".into();
        assert!(save(dir.path(), unnamed).is_err());
    }

    #[test]
    fn imports_images_by_content() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projects");
        let src = dir.path().join("photo.png");
        std::fs::write(&src, png(4, 4)).unwrap();
        let a = import_image(&root, ID, &src).unwrap();
        let b = import_image(&root, ID, &src).unwrap();
        assert_eq!(a.file_name, b.file_name);
        assert!(a.file_name.ends_with(".png"));
        let text = dir.path().join("notes.png");
        std::fs::write(&text, b"not an image").unwrap();
        assert!(import_image(&root, ID, &text).is_err());
        assert!(import_image(&root, ID, &dir.path().join("missing.png")).is_err());
        save(&root, input(ProjectKind::Ball, None)).unwrap();
        assert_eq!(load(&root, ID).unwrap().assets.len(), 1);
    }

    #[test]
    fn sniffs_common_formats() {
        assert_eq!(sniff_image(&png(1, 1)), Some("png"));
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff_image(b"GIF89a.."), Some("gif"));
        assert_eq!(sniff_image(b"<svg"), None);
    }

    #[test]
    fn renders_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let info = save_render(dir.path(), ID, RenderRole::Art, &png(32, 32)).unwrap();
        assert_eq!((info.width, info.height), (32, 32));
        assert!(save_render(dir.path(), ID, RenderRole::Art, &png(8, 8)).is_err());
        assert!(save_render(dir.path(), ID, RenderRole::Thumb, &png(600, 16)).is_err());
        assert!(save_render(dir.path(), ID, RenderRole::Art, b"\xFF\xD8\xFFjpeg").is_err());
        assert!(RenderRole::parse("zones").is_ok() && RenderRole::parse("x").is_err());
    }

    #[test]
    fn sweeps_only_unsaved_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        save(root, input(ProjectKind::Ball, None)).unwrap();
        std::fs::create_dir_all(root.join("ffffffff-unsaved").join(ASSETS_DIR)).unwrap();
        assert_eq!(
            sweep_unsaved(root, Duration::from_secs(3600)),
            0,
            "too recent"
        );
        assert_eq!(sweep_unsaved(root, Duration::ZERO), 1);
        assert!(root.join(ID).is_dir());
    }
}
