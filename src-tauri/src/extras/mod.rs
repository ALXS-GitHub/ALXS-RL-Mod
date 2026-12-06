//! Small read-mostly features: launching the game and BakkesMod detection.
//! (Replays have their own module, `crate::replays`.)

pub mod bakkes;
pub mod commands;
pub mod launch;

use tauri::AppHandle;

use crate::base::error::AppResult;

pub fn init(_app: &AppHandle) -> AppResult<()> {
    Ok(())
}
