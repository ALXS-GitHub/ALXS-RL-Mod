//! In-app sticker and ball editor (ARM-6/7/8): the front-end composes layers
//! (images, text, shapes, fills) over a car body or the ball texture; this
//! module stores the projects, lists what can be edited and turns a project
//! into a pack of the decal or ball library. Applying the pack goes through
//! the existing `decals_apply` / `ball_apply` commands.
//!
//! The 3D models come from `models` (`models_get`), not from here.

pub mod commands;
pub mod export;
pub mod projects;
pub mod targets;

use std::time::Duration;

use tauri::AppHandle;

use crate::base::{paths, AppResult};

/// `%LOCALAPPDATA%\ALXS-RL-Mod\editor\projects`.
pub fn projects_root() -> AppResult<std::path::PathBuf> {
    paths::data_subdir("editor/projects")
}

/// Projects never saved (images imported, then the editor closed) are
/// removed a day later.
const UNSAVED_TTL: Duration = Duration::from_secs(24 * 3600);

pub fn init(_app: &AppHandle) -> AppResult<()> {
    let root = projects_root()?;
    std::thread::spawn(move || {
        let removed = projects::sweep_unsaved(&root, UNSAVED_TTL);
        if removed > 0 {
            tracing::info!(removed, "unsaved editor projects removed");
        }
    });
    Ok(())
}
