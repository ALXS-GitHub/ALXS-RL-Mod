//! What the editor can paint: the car bodies of `decals::targets` (a body is
//! editable when it has a hybrid donor) and the standard ball.
//!
//! Nothing is hard-coded here: a body that gets a hybrid donor in
//! `decals::targets::DONORS` shows up in the editor on its own.

use serde::Serialize;

use crate::base::fsx;
use crate::decals::targets::{self, TargetSlot};

/// Variant folder of ball packs made in the editor (the standard ball, as
/// AlphaConsole names it).
pub const BALL_FOLDER: &str = "Default";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorBody {
    /// RL body product id (`Template.json` `BodyID`).
    pub body_id: i32,
    pub body_name: String,
    /// Folder of the body inside a pack (`<library>/<Pack>/<Body>/`).
    pub body_folder: String,
    /// Key of the 3D model (`models_get` target: `octane`, `roadHog`…).
    pub model_target: String,
    /// A hybrid donor exists: art + zone mask packs can be applied.
    pub hybrid: bool,
    /// Owned decal slots the pack can replace.
    pub slots: Vec<TargetSlot>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorBall {
    pub model_target: String,
    /// Texture of the standard ball the image replaces.
    pub texture: String,
    pub ball_folder: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorTargets {
    /// Hybrid bodies first, then the others (shown, not editable).
    pub bodies: Vec<EditorBody>,
    pub ball: EditorBall,
}

/// Model key of a body name: lower camel case of its words
/// (`Octane` → `octane`, `Road Hog` / `RoadHog` → `roadHog`).
pub fn model_target(body_name: &str) -> String {
    let mut out = String::new();
    for (i, word) in body_name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .enumerate()
    {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.extend(first.to_lowercase());
            } else {
                out.extend(first.to_uppercase());
            }
            out.push_str(chars.as_str());
        }
    }
    out
}

/// Every non-universal body of `decals::targets`.
pub fn list() -> EditorTargets {
    let slots = targets::all_slots();
    let mut bodies: Vec<EditorBody> = targets::DONORS
        .iter()
        .filter(|d| d.body_id >= 0)
        .map(|d| EditorBody {
            body_id: d.body_id,
            body_name: d.body_name.to_string(),
            body_folder: fsx::sanitize_file_name(d.body_name),
            model_target: model_target(d.body_name),
            hybrid: d.hybrid.is_some(),
            slots: slots
                .iter()
                .filter(|s| s.body_id == d.body_id)
                .cloned()
                .collect(),
        })
        .collect();
    // Stable: keeps the DONORS order inside each group.
    bodies.sort_by_key(|b| !b.hybrid);
    EditorTargets {
        bodies,
        ball: EditorBall {
            model_target: "ball".into(),
            texture: crate::ball::engine::BALL_TEXTURE.into(),
            ball_folder: BALL_FOLDER.into(),
        },
    }
}

/// The editable body with this id (it must have a hybrid donor).
pub fn hybrid_body(body_id: i32) -> Option<EditorBody> {
    list()
        .bodies
        .into_iter()
        .find(|b| b.body_id == body_id && b.hybrid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_targets_are_lower_camel_case() {
        assert_eq!(model_target("Octane"), "octane");
        assert_eq!(model_target("Road Hog"), "roadHog");
        assert_eq!(model_target("RoadHog"), "roadHog");
        assert_eq!(model_target("Dominus GT"), "dominusGT");
        assert_eq!(model_target(""), "");
    }

    #[test]
    fn lists_hybrid_bodies_first_without_universal() {
        let t = list();
        assert!(t.bodies.iter().all(|b| b.body_id >= 0));
        let first_other = t.bodies.iter().position(|b| !b.hybrid);
        if let Some(i) = first_other {
            assert!(t.bodies[i..].iter().all(|b| !b.hybrid));
        }
        let octane = t.bodies.iter().find(|b| b.body_id == 23).unwrap();
        assert!(octane.hybrid);
        assert_eq!(octane.model_target, "octane");
        assert_eq!(octane.body_folder, "Octane");
        assert!(octane.slots.iter().any(|s| s.key == "octane-stars"));
        assert!(hybrid_body(23).is_some());
        assert!(hybrid_body(-1).is_none());
        assert_eq!(t.ball.model_target, "ball");
    }
}
