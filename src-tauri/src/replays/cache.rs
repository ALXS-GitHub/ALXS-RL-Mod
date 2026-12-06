//! Stats cache: one JSON per replay in `data_subdir("replays")/stats/`,
//! named after the replay file and keyed by the content CRC (unchanged by
//! a rename, which only rewrites the header) and `STATS_VERSION`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::base::error::AppResult;
use crate::base::{fsx, paths};
use crate::replays::stats::{ReplayStats, STATS_VERSION};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedStats {
    version: u32,
    content_crc: u32,
    stats: ReplayStats,
}

fn dir() -> AppResult<PathBuf> {
    paths::data_subdir("replays/stats")
}

fn file_for(dir: &Path, replay: &Path) -> PathBuf {
    let stem = replay
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    dir.join(format!("{}.json", fsx::sanitize_file_name(&stem)))
}

/// CRC of the content section, read from the file layout
/// (`header_size, header_crc, header, content_size, content_crc`).
pub fn content_crc(data: &[u8]) -> Option<u32> {
    let size = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?) as usize;
    let at = 8usize.checked_add(size)?.checked_add(4)?;
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

pub fn get(replay: &Path, crc: u32) -> Option<ReplayStats> {
    let path = file_for(&dir().ok()?, replay);
    let raw = std::fs::read(path).ok()?;
    let cached: CachedStats = serde_json::from_slice(&raw).ok()?;
    (cached.version == STATS_VERSION && cached.content_crc == crc).then_some(cached.stats)
}

pub fn put(replay: &Path, crc: u32, stats: &ReplayStats) -> AppResult<()> {
    let path = file_for(&dir()?, replay);
    let raw = serde_json::to_vec(&CachedStats {
        version: STATS_VERSION,
        content_crc: crc,
        stats: stats.clone(),
    })?;
    fsx::write_atomic(&path, &raw)
}

pub fn remove(replay: &Path) {
    if let Ok(d) = dir() {
        let _ = std::fs::remove_file(file_for(&d, replay));
    }
}

/// Drops cached stats of replays that no longer exist.
pub fn prune(replays: &[PathBuf]) {
    let Ok(d) = dir() else { return };
    let keep: HashSet<PathBuf> = replays.iter().map(|r| file_for(&d, r)).collect();
    let Ok(entries) = std::fs::read_dir(&d) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json") && !keep.contains(&p) {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_content_crc() {
        let bytes = crate::replays::rename::tests::synthetic_replay(Some("x"));
        let crc = content_crc(&bytes).unwrap();
        // Same CRC after a rename: the cache survives it.
        let renamed = crate::replays::rename::rename_bytes(&bytes, "A much longer name").unwrap();
        assert_eq!(content_crc(&renamed), Some(crc));
        assert_eq!(content_crc(b"abc"), None);
    }
}
