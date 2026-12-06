//! 3D preview models of the car bodies and the ball, read from the user's
//! install at runtime (nothing from the game is bundled) and cached as GLB
//! under `%LOCALAPPDATA%\ALXS-RL-Mod\models\`, per target and game build.
//!
//! - [`build`]: mesh → parts → GLB, skin size and 2D template;
//! - [`assemble`]: material roles, Unreal → glTF axes, placement;
//! - [`glb`]: the glTF 2.0 binary writer;
//! - [`targets`]: which packages each target comes from.
//!
//! GLB conventions (the editor relies on them): glTF axes (Y up, +Z = the
//! car's front, right-handed, metres), centred on X/Z with the lowest point
//! (wheels) at y = 0 — the ball is centred on the origin. One material per
//! source material, named by role: `body` (decal skin surface; its
//! `TEXCOORD_0` is the decal UV channel, the other UV sets follow),
//! `chassis`, `glass`, `lights`, `wheel`, `other`. Nodes: `car` + `wheels`,
//! or `ball`.

pub mod assemble;
pub mod build;
pub mod commands;
pub mod glb;
pub mod targets;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::base::{fsx, paths, AppError, AppResult};
use crate::game::{fingerprint, install};
use crate::upk::keys::{self, KeyRing};

/// Bump when the generated files change shape: caches of older formats are
/// rebuilt.
const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub target: String,
    /// Absolute path of the GLB (inside the asset-protocol scope).
    pub glb_path: String,
    /// Native size of the decal art texture of that body (or of the ball).
    pub skin_size: SkinSize,
    /// PNG guide in skin UV space for the 2D editor.
    pub template_path: Option<String>,
    /// Game build fingerprint the files were generated for.
    pub build: String,
}

/// Sidecar `<target>.json` describing a cached model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct CacheMeta {
    format: u32,
    build: String,
    skin_size: SkinSize,
    template: bool,
}

/// One build at a time: two windows asking for the same model must not
/// write the same files concurrently.
static BUILD_LOCK: Mutex<()> = Mutex::new(());

pub fn init(_app: &AppHandle) -> AppResult<()> {
    Ok(())
}

/// The model of `target`, built on first use and after every game update.
pub fn get(app: &AppHandle, target: &str) -> AppResult<ModelInfo> {
    let spec = targets::find(target)
        .ok_or_else(|| AppError::InvalidInput(format!("unknown model target {target:?}")))?;
    let install = install::current_install(app)?;
    let build = fingerprint::current(&install)
        .map(|f| f.id())
        .unwrap_or_else(|| "unknown".into());
    let ring = keys::ring(app);
    let dir = paths::data_subdir("models")?;
    get_in(&dir, &install.cooked_dir, &ring, spec, &build)
}

fn files(dir: &Path, key: &str) -> (PathBuf, PathBuf, PathBuf) {
    (
        dir.join(format!("{key}.glb")),
        dir.join(format!("{key}_template.png")),
        dir.join(format!("{key}.json")),
    )
}

fn info(key: &str, glb: &Path, template: Option<&Path>, meta: &CacheMeta) -> ModelInfo {
    ModelInfo {
        target: key.to_string(),
        glb_path: glb.to_string_lossy().into_owned(),
        skin_size: meta.skin_size,
        template_path: template.map(|p| p.to_string_lossy().into_owned()),
        build: meta.build.clone(),
    }
}

/// [`get`] with explicit locations (examples, tests).
pub fn get_in(
    dir: &Path,
    cooked: &Path,
    ring: &KeyRing,
    spec: &targets::ModelTarget,
    build_id: &str,
) -> AppResult<ModelInfo> {
    let _guard = BUILD_LOCK
        .lock()
        .map_err(|_| AppError::Internal("model lock poisoned".into()))?;
    let (glb_path, template_path, meta_path) = files(dir, spec.key);
    let cached: Option<CacheMeta> = fsx::read_json_or_default(&meta_path).unwrap_or(None);
    if let Some(meta) = cached.filter(|m| {
        m.format == FORMAT
            && m.build == build_id
            && glb_path.is_file()
            && (!m.template || template_path.is_file())
    }) {
        let template = meta.template.then_some(template_path.as_path());
        return Ok(info(spec.key, &glb_path, template, &meta));
    }

    let started = std::time::Instant::now();
    let built = build::build(cooked, ring, spec)?;
    fsx::write_atomic(&glb_path, &built.glb)?;
    let template = match &built.template {
        Some(img) => {
            fsx::write_atomic(&template_path, &build::png(img)?)?;
            true
        }
        None => {
            let _ = std::fs::remove_file(&template_path);
            false
        }
    };
    let meta = CacheMeta {
        format: FORMAT,
        build: build_id.to_string(),
        skin_size: SkinSize {
            width: built.skin_size.0,
            height: built.skin_size.1,
        },
        template,
    };
    fsx::write_json(&meta_path, &Some(meta.clone()))?;
    tracing::info!(
        model = spec.key,
        bytes = built.glb.len(),
        ms = started.elapsed().as_millis() as u64,
        "preview model built"
    );
    Ok(info(
        spec.key,
        &glb_path,
        template.then_some(template_path.as_path()),
        &meta,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_info_matches_the_ipc_contract() {
        let meta = CacheMeta {
            format: FORMAT,
            build: "1:2".into(),
            skin_size: SkinSize {
                width: 2048,
                height: 1024,
            },
            template: false,
        };
        let v = serde_json::to_value(info("roadHog", Path::new("C:/m/roadHog.glb"), None, &meta))
            .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "target": "roadHog",
                "glbPath": "C:/m/roadHog.glb",
                "skinSize": { "width": 2048, "height": 1024 },
                "templatePath": null,
                "build": "1:2",
            })
        );
    }

    #[test]
    fn unknown_targets_are_refused_before_any_io() {
        assert!(targets::find("../evil").is_none());
    }

    /// Writes every model of the real install into a temp dir, twice (the
    /// second call must hit the cache).
    #[test]
    #[ignore]
    fn caches_models_per_build() {
        let (cooked, ring) = crate::upk::mesh::tests::real_install();
        let dir = tempfile::tempdir().unwrap();
        let spec = targets::find("octane").unwrap();
        let a = get_in(dir.path(), &cooked, &ring, spec, "b1").unwrap();
        let t = std::time::Instant::now();
        let b = get_in(dir.path(), &cooked, &ring, spec, "b1").unwrap();
        assert_eq!(a, b);
        assert!(t.elapsed().as_millis() < 200);
        let c = get_in(dir.path(), &cooked, &ring, spec, "b2").unwrap();
        assert_eq!(c.build, "b2");
    }
}
