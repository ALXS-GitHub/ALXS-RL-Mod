//! IPC commands of the editor.

use std::path::PathBuf;

use serde::Serialize;
use tauri::ipc::{InvokeBody, Request};

use crate::ball::library::BallPack;
use crate::base::{AppError, AppResult};
use crate::decals::library::DecalPack;
use crate::editor::export::{self, ExportRequest};
use crate::editor::projects::{
    self, ProjectAsset, ProjectData, ProjectInput, ProjectKind, ProjectSummary, RenderInfo,
    RenderRole,
};
use crate::editor::projects_root;
use crate::editor::targets::{self, EditorTargets};

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

/// Car bodies (hybrid ones editable) and the ball.
#[tauri::command]
pub fn editor_targets() -> EditorTargets {
    targets::list()
}

#[tauri::command]
pub async fn editor_projects_list() -> AppResult<Vec<ProjectSummary>> {
    blocking(|| Ok(projects::list(&projects_root()?))).await
}

#[tauri::command]
pub async fn editor_project_load(id: String) -> AppResult<ProjectData> {
    blocking(move || projects::load(&projects_root()?, &id)).await
}

#[tauri::command]
pub async fn editor_project_save(project: ProjectInput) -> AppResult<ProjectSummary> {
    blocking(move || projects::save(&projects_root()?, project)).await
}

#[tauri::command]
pub async fn editor_project_delete(id: String) -> AppResult<()> {
    blocking(move || projects::delete(&projects_root()?, &id)).await
}

/// Copies an image the user picked (dialog or drop) into the project.
#[tauri::command]
pub async fn editor_import_image(project_id: String, path: String) -> AppResult<ProjectAsset> {
    blocking(move || projects::import_image(&projects_root()?, &project_id, &PathBuf::from(path)))
        .await
}

fn header(request: &Request<'_>, name: &str) -> AppResult<String> {
    request
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .ok_or_else(|| AppError::InvalidInput(format!("missing header {name}")))
}

/// Stores a texture composed by the front-end. Raw binary body (the PNG,
/// no JSON/base64 round trip) with headers `x-project-id` and
/// `x-render-role` (`art` | `zones` | `ball` | `thumb`).
#[tauri::command]
pub async fn editor_save_render(request: Request<'_>) -> AppResult<RenderInfo> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(AppError::InvalidInput("expected a binary PNG body".into()));
    };
    if bytes.len() > projects::RENDER_MAX_BYTES {
        return Err(AppError::InvalidInput("render larger than 64 MB".into()));
    }
    let id = header(&request, "x-project-id")?;
    let role = RenderRole::parse(&header(&request, "x-render-role")?)?;
    let bytes = bytes.clone();
    blocking(move || projects::save_render(&projects_root()?, &id, role, &bytes)).await
}

/// The pack an export created, as its library lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExportedPack {
    Decal { pack: DecalPack },
    Ball { pack: BallPack },
}

/// Writes the project's pack into the app's decal or ball library (from
/// its last saved renders) and returns it, ready for `decals_apply` /
/// `ball_apply`.
#[tauri::command]
pub async fn editor_export(req: ExportRequest) -> AppResult<ExportedPack> {
    blocking(move || {
        let decals_root = crate::decals::library::app_root()
            .ok_or_else(|| AppError::Internal("no decal library folder".into()))?;
        let ball_root = crate::ball::library::app_root()
            .ok_or_else(|| AppError::Internal("no ball library folder".into()))?;
        let (kind, written) = export::export(&projects_root()?, &decals_root, &ball_root, &req)?;
        let missing = || {
            AppError::Internal(format!(
                "exported pack not found in {}",
                written.dir.display()
            ))
        };
        match kind {
            ProjectKind::Decal => {
                let pack = crate::decals::library::scan(&[(decals_root.clone(), true)], true)
                    .into_iter()
                    .find(|p| {
                        p.pack_name.eq_ignore_ascii_case(&written.pack_name)
                            && p.body_folder.eq_ignore_ascii_case(&written.variant)
                    })
                    .ok_or_else(missing)?;
                Ok(ExportedPack::Decal { pack })
            }
            ProjectKind::Ball => {
                let pack = crate::ball::library::scan_root(&ball_root, true)
                    .into_iter()
                    .find(|p| {
                        p.pack_name.eq_ignore_ascii_case(&written.pack_name)
                            && p.ball.eq_ignore_ascii_case(&written.variant)
                    })
                    .ok_or_else(missing)?;
                Ok(ExportedPack::Ball { pack })
            }
        }
    })
    .await
}
