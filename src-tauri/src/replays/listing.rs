//! Local replay files (`Documents\My Games\Rocket League\TAGame\DemosEpic`
//! for the Epic version, `Demos` for Steam) and their summaries.
//!
//! Each file is parsed once with boxcars (header + network stream, for the
//! playlist id) and its summary kept in `data_subdir("replays")/index.json`
//! keyed by path + size + modification time, so listing hundreds of replays
//! after the first scan only stats the files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::base::error::{AppError, AppResult};
use crate::base::{fsx, paths};
use crate::replays::header::{self, ReplaySummary};
use crate::replays::meta::{self, ReplayMeta};

/// Bump when `ReplaySummary` changes: every file is summarised again.
const INDEX_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayEntry {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_at: Option<chrono::DateTime<chrono::Utc>>,
    /// `None` when the file could not be parsed (see `error`).
    pub summary: Option<ReplaySummary>,
    pub error: Option<String>,
    pub meta: ReplayMeta,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayList {
    /// Existing replay folders (Epic `DemosEpic`, Steam `Demos`).
    pub folders: Vec<String>,
    pub replays: Vec<ReplayEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct IndexEntry {
    size: u64,
    mtime_ms: u128,
    summary: Option<ReplaySummary>,
    error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct IndexFile {
    version: u32,
    entries: HashMap<String, IndexEntry>,
}

/// One scan at a time (the index file is rewritten at the end).
static SCAN: Mutex<()> = Mutex::new(());

pub fn demos_dirs() -> Vec<PathBuf> {
    paths::rl_user_dir()
        .map(|d| vec![d.join("DemosEpic"), d.join("Demos")])
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.is_dir())
        .collect()
}

fn is_replay(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("replay"))
}

/// Resolves a path coming from the UI: it must be a `.replay` file directly
/// inside one of the game's replay folders. Nothing else is ever touched.
pub fn resolve(path: &str) -> AppResult<PathBuf> {
    let p = PathBuf::from(path);
    if !is_replay(&p) {
        return Err(AppError::NotAllowed(format!("not a replay file: {path}")));
    }
    let canonical = dunce::canonicalize(&p).map_err(|_| AppError::FileNotFound(path.to_owned()))?;
    let parent = canonical
        .parent()
        .ok_or_else(|| AppError::NotAllowed(path.to_owned()))?;
    let inside = demos_dirs()
        .iter()
        .filter_map(|d| dunce::canonicalize(d).ok())
        .any(|d| d == parent);
    if inside {
        Ok(canonical)
    } else {
        Err(AppError::NotAllowed(format!(
            "outside the Rocket League replay folders: {path}"
        )))
    }
}

fn mtime_ms(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn file_stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Parses one replay for the list. The network stream is decoded only for
/// the playlist id; a network failure keeps the header summary.
pub fn summarize_bytes(data: &[u8], fallback_id: &str) -> Result<ReplaySummary, String> {
    let replay = boxcars::ParserBuilder::new(data)
        .on_error_check_crc()
        .ignore_network_data_on_error()
        .parse()
        .map_err(|e| e.to_string())?;
    Ok(header::summarize(&replay, fallback_id))
}

fn summarize_file(path: &Path) -> (Option<ReplaySummary>, Option<String>) {
    match std::fs::read(path) {
        Ok(data) => match summarize_bytes(&data, &file_stem(path)) {
            Ok(s) => (Some(s), None),
            Err(e) => {
                tracing::warn!(?path, error = %e, "replay not parsed");
                (None, Some(e))
            }
        },
        Err(e) => (None, Some(e.to_string())),
    }
}

fn index_path() -> AppResult<PathBuf> {
    Ok(paths::data_subdir("replays")?.join("index.json"))
}

/// Lists every replay, newest first. `progress(done, total)` is called while
/// new or changed files are parsed (in parallel).
pub fn list(progress: &(dyn Fn(usize, usize) + Sync)) -> AppResult<ReplayList> {
    let _guard = SCAN.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    let dirs = demos_dirs();
    let mut files: Vec<(PathBuf, std::fs::Metadata)> = dirs
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .map(|e| e.path())
        .filter(|p| is_replay(p))
        .filter_map(|p| p.metadata().ok().filter(|m| m.is_file()).map(|m| (p, m)))
        .collect();
    files.sort_by_key(|(_, m)| std::cmp::Reverse(m.modified().ok()));

    let index_file = index_path()?;
    let mut index: IndexFile = fsx::read_json_or_default(&index_file)?;
    if index.version != INDEX_VERSION {
        index = IndexFile {
            version: INDEX_VERSION,
            entries: HashMap::new(),
        };
    }

    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let stale: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, (p, m))| {
            index
                .entries
                .get(&key(p))
                .is_none_or(|e| e.size != m.len() || e.mtime_ms != mtime_ms(m))
        })
        .map(|(i, _)| i)
        .collect();

    let mut changed = !stale.is_empty();
    if !stale.is_empty() {
        let total = stale.len();
        let next = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let results: Mutex<Vec<(usize, IndexEntry)>> = Mutex::new(Vec::with_capacity(total));
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(4)
            .min(total);
        progress(0, total);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| loop {
                    let slot = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = stale.get(slot) else { break };
                    let (path, m) = &files[i];
                    let (summary, error) = summarize_file(path);
                    let entry = IndexEntry {
                        size: m.len(),
                        mtime_ms: mtime_ms(m),
                        summary,
                        error,
                    };
                    if let Ok(mut r) = results.lock() {
                        r.push((i, entry));
                    }
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                });
            }
        });
        let results = results
            .into_inner()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        for (i, entry) in results {
            index.entries.insert(key(&files[i].0), entry);
        }
    }

    // Forget files that are gone.
    let present: std::collections::HashSet<String> = files.iter().map(|(p, _)| key(p)).collect();
    let before = index.entries.len();
    index.entries.retain(|k, _| present.contains(k));
    changed |= index.entries.len() != before;
    if changed {
        fsx::write_json(&index_file, &index)?;
    }

    let metas = meta::load_all()?;
    let replays = files
        .iter()
        .map(|(p, m)| {
            let entry = index.entries.get(&key(p));
            let summary = entry.and_then(|e| e.summary.clone());
            let id = summary
                .as_ref()
                .map(|s| s.id.clone())
                .unwrap_or_else(|| file_stem(p));
            ReplayEntry {
                file_name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: p.to_string_lossy().into_owned(),
                size_bytes: m.len(),
                modified_at: m.modified().ok().map(chrono::DateTime::<chrono::Utc>::from),
                error: entry.and_then(|e| e.error.clone()),
                meta: metas.get(&id).cloned().unwrap_or_default(),
                summary,
            }
        })
        .collect();
    Ok(ReplayList {
        folders: dirs
            .iter()
            .map(|d| d.to_string_lossy().into_owned())
            .collect(),
        replays,
    })
}

/// Summary of one file (after a rename), refreshing its index entry.
pub fn entry_for(path: &Path) -> AppResult<ReplayEntry> {
    let m = path.metadata()?;
    let (summary, error) = summarize_file(path);
    let id = summary
        .as_ref()
        .map(|s| s.id.clone())
        .unwrap_or_else(|| file_stem(path));
    {
        let _guard = SCAN.lock().map_err(|e| AppError::Internal(e.to_string()))?;
        let index_file = index_path()?;
        let mut index: IndexFile = fsx::read_json_or_default(&index_file)?;
        if index.version == INDEX_VERSION {
            index.entries.insert(
                path.to_string_lossy().to_lowercase(),
                IndexEntry {
                    size: m.len(),
                    mtime_ms: mtime_ms(&m),
                    summary: summary.clone(),
                    error: error.clone(),
                },
            );
            fsx::write_json(&index_file, &index)?;
        }
    }
    Ok(ReplayEntry {
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.to_string_lossy().into_owned(),
        size_bytes: m.len(),
        modified_at: m.modified().ok().map(chrono::DateTime::<chrono::Utc>::from),
        meta: meta::load_all()?.get(&id).cloned().unwrap_or_default(),
        summary,
        error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_replay_files_qualify() {
        assert!(is_replay(Path::new("C:/x/ABC.replay")));
        assert!(is_replay(Path::new("C:/x/ABC.REPLAY")));
        assert!(!is_replay(Path::new("C:/x/ABC.upk")));
        assert!(resolve("C:/Windows/notepad.exe").is_err());
    }

    #[test]
    fn synthetic_replay_summarizes_without_network() {
        let bytes = crate::replays::rename::tests::synthetic_replay(Some("Clutch"));
        let s = summarize_bytes(&bytes, "STEM").unwrap();
        assert_eq!(s.id, "STEM");
        assert_eq!(s.name.as_deref(), Some("Clutch"));
        assert_eq!(s.map.as_deref(), Some("Stadium_P"));
        assert_eq!(s.team_size, Some(2));
        assert!(s.forfeit);
        assert_eq!(s.players.len(), 1);
        assert!(summarize_bytes(b"garbage", "x").is_err());
    }
}
