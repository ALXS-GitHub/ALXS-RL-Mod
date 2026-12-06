//! IPC commands of the replays module.

use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::base::error::{AppError, AppResult};
use crate::base::fsx;
use crate::game::watcher;
use crate::replays::listing::{self, ReplayEntry, ReplayList};
use crate::replays::meta::{self, MetaPatch, ReplayMeta};
use crate::replays::stats::ReplayStats;
use crate::replays::{analyze, cache, rename};

/// Progress of the first parse of new / changed replay files.
pub const EVENT_INDEX: &str = "replays://index";

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct IndexProgress {
    done: usize,
    total: usize,
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn replays_list(app: AppHandle) -> AppResult<ReplayList> {
    blocking(move || {
        let list = listing::list(&|done, total| {
            let _ = app.emit(EVENT_INDEX, IndexProgress { done, total });
        })?;
        let paths: Vec<PathBuf> = list
            .replays
            .iter()
            .map(|r| PathBuf::from(&r.path))
            .collect();
        cache::prune(&paths);
        Ok(list)
    })
    .await
}

/// Advanced stats of one replay (network stream decoded, cached).
#[tauri::command]
pub async fn replays_stats(path: String) -> AppResult<ReplayStats> {
    blocking(move || analyze::stats_for(&listing::resolve(&path)?)).await
}

/// Renames the replay in game: rewrites `ReplayName` + the header CRC.
#[tauri::command]
pub async fn replays_rename(path: String, name: String) -> AppResult<ReplayEntry> {
    blocking(move || {
        if watcher::probe_now().running {
            return Err(AppError::GameRunning);
        }
        let file = listing::resolve(&path)?;
        let data = std::fs::read(&file).map_err(|e| AppError::from_game_io(e, &file))?;
        let renamed = rename::rename_bytes(&data, &name).map_err(|e| match e {
            rename::RenameError::InvalidName => AppError::InvalidInput(e.to_string()),
            other => AppError::Unsupported(other.to_string()),
        })?;
        rename::verify(&renamed, &name).map_err(|e| AppError::Internal(e.to_string()))?;
        let modified = file.metadata().and_then(|m| m.modified()).ok();
        fsx::write_atomic(&file, &renamed)?;
        // Keep the original date so the file does not jump to the top.
        if let Some(t) = modified {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&file) {
                let _ = f.set_modified(t);
            }
        }
        tracing::info!(?file, "replay renamed");
        listing::entry_for(&file)
    })
    .await
}

/// Moves replays to the recycle bin. Returns how many were moved.
#[tauri::command]
pub async fn replays_delete(paths: Vec<String>) -> AppResult<u32> {
    blocking(move || {
        let files = paths
            .iter()
            .map(|p| listing::resolve(p))
            .collect::<AppResult<Vec<_>>>()?;
        if files.is_empty() {
            return Ok(0);
        }
        trash::delete_all(&files).map_err(|e| AppError::Internal(format!("recycle bin: {e}")))?;
        for f in &files {
            cache::remove(f);
        }
        tracing::info!(count = files.len(), "replays moved to the recycle bin");
        Ok(u32::try_from(files.len()).unwrap_or(u32::MAX))
    })
    .await
}

/// Favourite / tags of a replay (by replay id).
#[tauri::command]
pub async fn replays_meta_update(id: String, patch: MetaPatch) -> AppResult<ReplayMeta> {
    blocking(move || meta::update(&id, &patch)).await
}
