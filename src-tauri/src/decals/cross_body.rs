//! Cross-body donors: a hybrid decal cooked for one car body, pointed at
//! another (ARM-11: Venom, Road Hog and Esper have no native donor).
//!
//! [`retarget`] runs before the regular texture swap
//! ([`crate::decals::pipeline::build_hybrid`]) and changes only what ties
//! the donor to its body:
//! - the imports of the body textures its MICs bind (`Diffuse`,
//!   `BodyMasks`, `CurvaturePack`) and of the chassis MIC listed in
//!   `BodySettings`, moved to the target body's objects
//!   ([`crate::upk::repoint`]);
//! - `ProductAssetReferenceBody_TA.ProductID`, the body the decal's
//!   `BodySettings` entry is for.
//!
//! The result keeps the donor's name and key; it is a valid package of the
//! same size. See `docs_rl/cross_body_decals.md`.

use crate::base::{AppError, AppResult};
use crate::decals::targets::Retarget;
use crate::upk::chunks::StreamPatch;
use crate::upk::repoint::{self, ImportRepoint, RepointReport};
use crate::upk::{props, KeyRing, Package};

pub const BODY_REFERENCE_CLASS: &str = "ProductAssetReferenceBody_TA";

#[derive(Debug)]
pub struct Retargeted {
    /// The donor, re-pointed (same size, same name, same key).
    pub package: Vec<u8>,
    pub report: RepointReport,
    /// `ProductID` values replaced by the target body id.
    pub previous_body_ids: Vec<i32>,
}

/// Stream offsets of every `ProductAssetReferenceBody_TA.ProductID` value,
/// with the current id.
pub fn body_id_fields(pkg: &Package, body: &crate::upk::Body) -> Vec<(usize, i32)> {
    pkg.exports
        .iter()
        .filter(|e| e.serial_size > 0 && pkg.class_of(e) == BODY_REFERENCE_CLASS)
        .filter_map(|e| {
            let pos = body.export_pos(e)?;
            let (list, _) = props::walk(&body.data, pos + 4, &pkg.names).ok()?;
            let id = props::find(&list, "ProductID")?;
            (id.type_name == "IntProperty" && id.size == 4)
                .then(|| id.as_i32(&body.data).map(|v| (id.value_pos, v)))
                .flatten()
        })
        .collect()
}

pub fn rules(spec: &Retarget) -> Vec<ImportRepoint> {
    spec.imports
        .iter()
        .map(|(from, to)| ImportRepoint::new(*from, *to))
        .collect()
}

/// Points `donor` at body `body_id` as described by `spec`.
pub fn retarget(
    donor: Vec<u8>,
    ring: &KeyRing,
    spec: &Retarget,
    body_id: i32,
) -> AppResult<Retargeted> {
    let mut pkg = Package::open(donor, ring)?;
    let body = pkg.body()?;
    let ids = body_id_fields(&pkg, &body);
    if ids.is_empty() {
        return Err(AppError::Unsupported(
            "donor declares no body (ProductAssetReferenceBody_TA)".into(),
        ));
    }
    let report = repoint::repoint_imports(&mut pkg, &body, &rules(spec), spec.spare_exports)
        .map_err(|e| AppError::Unsupported(format!("cross-body donor: {e}")))?;
    let mut patch = StreamPatch::new();
    for (at, _) in &ids {
        patch.put(*at, body_id.to_le_bytes());
    }
    let mut out = pkg.header_bytes()?;
    patch.apply(&mut out, &body.map)?;
    pkg.seal(&mut out)?;
    debug_assert_eq!(out.len(), pkg.bytes.len());
    tracing::debug!(moved = ?report.moved, renamed = ?report.renamed_exports, body_id, "cross-body donor");
    Ok(Retargeted {
        package: out,
        report,
        previous_body_ids: ids.into_iter().map(|(_, v)| v).collect(),
    })
}

/// Full paths of a package's exports (`Outer.Name`), with their class, for
/// checking that a body package holds what a retarget imports.
pub fn export_paths(pkg: &Package) -> Vec<(String, String)> {
    pkg.exports
        .iter()
        .map(|e| {
            let mut parts = vec![e.object_name.clone()];
            let mut outer = e.outer;
            for _ in 0..64 {
                let Some(o) = usize::try_from(outer)
                    .ok()
                    .and_then(|o| o.checked_sub(1))
                    .and_then(|o| pkg.exports.get(o))
                else {
                    break;
                };
                parts.push(o.object_name.clone());
                outer = o.outer;
            }
            parts.reverse();
            (parts.join("."), pkg.class_of(e).to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decals::{pipeline, targets};

    /// Offline check on the real game files (`RL_COOKED` = CookedPCConsole,
    /// `ALXS_KEYS` = keys.txt): every cross-body donor builds for every
    /// target slot, re-opens with our engine under the target's key, imports
    /// what its body package exports, and declares the target body.
    /// `cargo test --release cross_body -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the game files and keys"]
    fn cross_body_donors_build_on_real_files() {
        let (Ok(cooked), Ok(keys)) = (std::env::var("RL_COOKED"), std::env::var("ALXS_KEYS"))
        else {
            eprintln!("RL_COOKED / ALXS_KEYS not set, skipped");
            return;
        };
        let cooked = std::path::PathBuf::from(cooked);
        let ring = KeyRing::from_text(&std::fs::read_to_string(keys).unwrap(), None);
        let read = |f: &str| std::fs::read(cooked.join(f)).unwrap();
        let art = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 0]));
        let zones = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 255, 0, 255]));
        let read_cache = |name: &str, offset: u64, len: usize| {
            crate::game::tfc::read_range(&cooked, name, offset, len)
        };
        for spec in targets::DONORS {
            let Some(donor) = spec.hybrid.as_ref() else {
                continue;
            };
            let Some(rt) = donor.retarget else { continue };
            let body_pkg = Package::open(read(rt.body_package), &ring).unwrap();
            let exported = export_paths(&body_pkg);
            for (_, to) in rt.imports {
                assert!(
                    exported.iter().any(|(p, _)| p.eq_ignore_ascii_case(to)),
                    "{}: {to} not exported by {}",
                    spec.body_name,
                    rt.body_package
                );
            }
            let retargeted = retarget(read(donor.file), &ring, rt, spec.body_id).unwrap();
            eprintln!(
                "{}: moved {} imports, renamed {:?}, ids {:?}",
                spec.body_name,
                retargeted.report.moved.len(),
                retargeted.report.renamed_exports,
                retargeted.previous_body_ids
            );
            for target in spec.targets {
                let stock = read(&target.file_name());
                let target_key = crate::upk::rename::package_key(&stock, &ring);
                let swap = pipeline::build_hybrid(
                    retargeted.package.clone(),
                    &ring,
                    target_key,
                    &targets::hybrid_renames(donor, target),
                    &art,
                    &zones,
                    &read_cache,
                )
                .unwrap_or_else(|e| panic!("{}: {e}", target.key));
                assert_eq!(swap.package.len(), retargeted.package.len());
                assert_eq!(
                    crate::upk::rename::package_key(&swap.package, &ring),
                    target_key
                );
                let out = Package::open(swap.package, &ring).unwrap();
                assert!(out.names.find_ci(target.package).is_some());
                assert!(out
                    .names
                    .find_ci(&format!("{}_SF", target.package))
                    .is_some());
                let body = out.body().unwrap();
                assert!(body_id_fields(&out, &body)
                    .iter()
                    .all(|(_, v)| *v == spec.body_id));
                let params = crate::upk::material::texture_params(&out, &body);
                for p in params.iter().filter(|p| p.object < 0) {
                    let path = import_path(&out, p.object);
                    let ok = exported.iter().any(|(e, _)| e.eq_ignore_ascii_case(&path))
                        || path.starts_with("Vehicle_Parent_Textures.");
                    assert!(ok, "{}: {} -> {path}", target.key, p.parameter);
                }
                // Each moved import has the class of the object it now names.
                for (_, to) in rt.imports {
                    let imp = (0..out.imports.len())
                        .find(|&i| import_path(&out, -(i as i32) - 1).eq_ignore_ascii_case(to))
                        .unwrap_or_else(|| panic!("{}: no import at {to}", target.key));
                    let class = &exported
                        .iter()
                        .find(|(p, _)| p.eq_ignore_ascii_case(to))
                        .map(|(_, c)| c.clone())
                        .unwrap_or_default();
                    assert_eq!(&out.imports[imp].class_name, class, "{}: {to}", target.key);
                }
                for name in [pipeline::ART_PARAM, pipeline::ZONES_PARAM] {
                    assert!(params.iter().any(|p| p.parameter == name && p.object > 0));
                }
                assert_eq!(out.textures(&body).len(), 5, "{}", target.key);
            }
        }
    }

    fn import_path(pkg: &Package, mut index: i32) -> String {
        let mut parts = Vec::new();
        while index < 0 {
            let Some(i) = pkg.imports.get((-index - 1) as usize) else {
                break;
            };
            parts.push(i.object_name.clone());
            index = i.outer;
        }
        parts.reverse();
        parts.join(".")
    }
}
