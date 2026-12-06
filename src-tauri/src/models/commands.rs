//! IPC commands of the 3D preview models.

use tauri::AppHandle;

use crate::base::{AppError, AppResult};
use crate::models::{self, ModelInfo};

/// The GLB + template of `target` (`octane`, `dominus`, `fennec`, `venom`,
/// `roadHog`, `esper`, `ball`), generated from the install on first use and
/// after each game update (a few hundred milliseconds), cached otherwise.
#[tauri::command]
pub async fn models_get(app: AppHandle, target: String) -> AppResult<ModelInfo> {
    tauri::async_runtime::spawn_blocking(move || models::get(&app, &target))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}
