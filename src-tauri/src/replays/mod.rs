//! Replay manager: the game's local replays (list, rename in game, delete to
//! the recycle bin, favourites / tags) and advanced stats decoded from the
//! network stream. Everything stays local; nothing is uploaded.
//!
//! - `listing`: replay folders, parsed summaries cached in `index.json`
//! - `header`: summary from the header properties (+ playlist id)
//! - `rename`: `ReplayName` + header CRC rewrite
//! - `meta`: favourites and tags (`meta.json`)
//! - `timeline` → `stats`: network frames → compact timeline → pure stats
//! - `cache`: stats per replay (`stats/<file>.json`)

pub mod analyze;
pub mod cache;
pub mod commands;
pub mod field;
pub mod header;
pub mod listing;
pub mod meta;
pub mod rename;
pub mod stats;
pub mod timeline;

use tauri::AppHandle;

use crate::base::error::AppResult;
use crate::base::paths;

pub fn init(_app: &AppHandle) -> AppResult<()> {
    paths::data_subdir("replays")?;
    Ok(())
}
