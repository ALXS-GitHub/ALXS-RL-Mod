//! App-side replay metadata (favourites, tags) in
//! `data_subdir("replays")/meta.json`, keyed by the replay GUID so it
//! survives renames and moves between the Steam / Epic folders.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::base::error::{AppError, AppResult};
use crate::base::{fsx, paths};

pub const MAX_TAGS: usize = 16;
pub const MAX_TAG_CHARS: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReplayMeta {
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl ReplayMeta {
    fn is_empty(&self) -> bool {
        !self.favorite && self.tags.is_empty()
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MetaPatch {
    pub favorite: Option<bool>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct MetaFile {
    #[serde(default)]
    replays: BTreeMap<String, ReplayMeta>,
}

/// Serialises read-modify-write of `meta.json`.
static LOCK: Mutex<()> = Mutex::new(());

fn file() -> AppResult<PathBuf> {
    Ok(paths::data_subdir("replays")?.join("meta.json"))
}

/// Trimmed, de-duplicated (case-insensitive), bounded tags.
pub fn clean_tags(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in raw {
        let t: String = tag
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TAG_CHARS)
            .collect();
        let t = t.trim().to_owned();
        if !t.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&t)) {
            out.push(t);
        }
        if out.len() == MAX_TAGS {
            break;
        }
    }
    out
}

/// Applies a patch; pure.
pub fn apply_patch(current: &ReplayMeta, patch: &MetaPatch) -> ReplayMeta {
    ReplayMeta {
        favorite: patch.favorite.unwrap_or(current.favorite),
        tags: patch
            .tags
            .as_deref()
            .map(clean_tags)
            .unwrap_or_else(|| current.tags.clone()),
    }
}

pub fn load_all() -> AppResult<BTreeMap<String, ReplayMeta>> {
    let _guard = LOCK.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(fsx::read_json_or_default::<MetaFile>(&file()?)?.replays)
}

pub fn update(id: &str, patch: &MetaPatch) -> AppResult<ReplayMeta> {
    if id.trim().is_empty() {
        return Err(AppError::InvalidInput("empty replay id".into()));
    }
    let _guard = LOCK.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    let path = file()?;
    let mut all: MetaFile = fsx::read_json_or_default(&path)?;
    let next = apply_patch(&all.replays.get(id).cloned().unwrap_or_default(), patch);
    if next.is_empty() {
        all.replays.remove(id);
    } else {
        all.replays.insert(id.to_owned(), next.clone());
    }
    fsx::write_json(&path, &all)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_cleaned() {
        let raw = vec![
            "  ranked ".to_owned(),
            "Ranked".to_owned(),
            String::new(),
            "x".repeat(40),
        ];
        let t = clean_tags(&raw);
        assert_eq!(t[0], "ranked");
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].chars().count(), MAX_TAG_CHARS);
        let many: Vec<String> = (0..30).map(|i| format!("t{i}")).collect();
        assert_eq!(clean_tags(&many).len(), MAX_TAGS);
    }

    #[test]
    fn patch_keeps_unset_fields() {
        let cur = ReplayMeta {
            favorite: true,
            tags: vec!["a".into()],
        };
        let p = MetaPatch {
            favorite: None,
            tags: Some(vec!["b".into(), "b".into()]),
        };
        assert_eq!(
            apply_patch(&cur, &p),
            ReplayMeta {
                favorite: true,
                tags: vec!["b".into()]
            }
        );
    }
}
