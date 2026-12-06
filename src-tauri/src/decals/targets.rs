//! Which car bodies take custom decals, which stock packages donate the
//! material, and which owned decal slots receive them.
//!
//! Two donor kinds per body:
//! - **paintable** (mask-only AlphaConsole packs): a Force-pattern decal on
//!   `Body_Paintable_Mat` (Octane: GaleFire, validated 2026-05).
//! - **hybrid** (art + zone mask): a decal on the stock
//!   `Body_Paintable_Diffuse_Mat` without forced colours, so the colour
//!   pickers stay active (Octane: ClassyLady, validated 2026-09-27). Donors
//!   were found with a scan of every `skin_<codename>_*_SF.upk` that runs the
//!   real pipeline on it; Venom, Road Hog and Esper have none (Venom's only
//!   one, Sneaky 7, forces its colours and has no zone mask), so they use
//!   ClassyLady re-pointed at their body ([`Retarget`], ARM-11).
//!
//! - **universal** (AlphaConsole universal packs: `1_Diffuse_Skin` art +
//!   `TrimSheet` logo sheet): the auto-universal esports decals, whose art
//!   follows every body; AlphaConsole authored these packs for Team BDS
//!   (2025). They force their colours: the art shows as is.
//!
//! Target slots are stock decals of the body that every player owns; for
//! universal decals, one of the esports 2025 universal decals (Spacestation
//! Gaming's package name does not fit the donor's name table).

use serde::Serialize;

use crate::upk::Rename;

pub struct DonorSpec {
    pub body_id: i32,
    pub body_name: &'static str,
    /// Donor for mask-only packs, if this body has one.
    pub paintable: Option<Donor>,
    /// Donor for hybrid packs (art + zone mask), if this body has one.
    pub hybrid: Option<Donor>,
    /// Donor for universal packs (body -1 only).
    pub universal: Option<Donor>,
    pub targets: &'static [TargetSpec],
}

pub struct Donor {
    /// Stock package the swap starts from.
    pub file: &'static str,
    /// Package base name inside the donor (as spelled in its name table).
    pub package: &'static str,
    /// Pattern word used in the donor's texture/material names.
    pub pattern: &'static str,
    /// Cross-body donor: how a donor cooked for another body is pointed at
    /// this body (see [`Retarget`]). `None` for native donors.
    pub retarget: Option<&'static Retarget>,
}

/// Turns a decal cooked for one body into a decal of another body
/// (`decals::cross_body`): the donor's imports of the source body's
/// textures and chassis material are moved to the target body's objects,
/// and `ProductAssetReferenceBody_TA.ProductID` becomes the target body id.
/// Psyonix's own non-Octane decals carry copies of these objects; ours
/// import them from the body package (`body_package`), loaded with the car.
pub struct Retarget {
    /// Stock package of the target body that exports every object the
    /// imports move to (checked offline, `docs_rl/cross_body_decals.md`).
    pub body_package: &'static str,
    /// `(path in the donor, path in the target body's package)`.
    pub imports: &'static [(&'static str, &'static str)],
    /// Donor exports whose names may be dropped (renamed `<Class>_<n>`) to
    /// make room for the longer target names. Nothing looks them up by name.
    pub spare_exports: &'static [&'static str],
}

/// Exports of `skin_octane_classylady` nothing looks up by name: its art and
/// zone textures (the MICs bind them by object index).
const CLASSY_LADY_SPARES: &[&str] = &[
    "Skin_Octane_ClassyLady_RGB_Painted",
    "Skin_Octane_ClassyLady_Diff",
    "Skin_Octane_ClassyLady_RGB",
];

/// ClassyLady's MICs bind `Diffuse`, `BodyMasks` and `CurvaturePack` to the
/// Octane's body textures, and its `BodySettings` lists the Octane chassis
/// MIC: each target body gets the objects its own body MIC binds
/// (`Body_<Body>_MIC` in the body package).
const VENOM_RETARGET: Retarget = Retarget {
    body_package: "Body_Venom_SF.upk",
    imports: &[
        ("Body_Octane_Textures", "Body_Venom_Textures"),
        (
            "Body_Octane_Textures.Pepe_Body_D",
            "Body_Venom_Textures.Venom_Body00_D",
        ),
        (
            "Body_Octane_Textures.Pepe_Body_BlankSkin",
            "Body_Venom_Textures.Venom_Body_BlankSkin",
        ),
        (
            "Body_Octane_Textures.Body_Octane_Curvature_New",
            "Body_Venom_Textures.Body_Venom_Curvature",
        ),
        ("Body_Octane", "Body_Venom"),
        (
            "Body_Octane.OctaneChassis_MIC",
            "Body_Venom.VenomChassis_MIC",
        ),
    ],
    spare_exports: CLASSY_LADY_SPARES,
};

/// Road Hog (codename Rhino): body and chassis objects share the package
/// `Body_TruckTruck`; the donor's `Body_Octane` import is left unused.
const ROAD_HOG_RETARGET: Retarget = Retarget {
    body_package: "Body_Rhino_SF.upk",
    imports: &[
        ("Body_Octane_Textures", "Body_TruckTruck"),
        (
            "Body_Octane_Textures.Pepe_Body_D",
            "Body_TruckTruck.Body_TruckTruck_D",
        ),
        (
            "Body_Octane_Textures.Pepe_Body_BlankSkin",
            "Body_TruckTruck.Body_TruckTruck_BlankSkin",
        ),
        (
            "Body_Octane_Textures.Body_Octane_Curvature_New",
            "Body_TruckTruck.Body_TruckTruck_Curvature",
        ),
        (
            "Body_Octane.OctaneChassis_MIC",
            "Body_TruckTruck.Chassis_TruckTruck_MIC",
        ),
    ],
    spare_exports: CLASSY_LADY_SPARES,
};

/// Esper (codename NeoBike): body textures sit one level deeper, under
/// `Body_NeoBike.Anim`, so the textures package import becomes the child of
/// the `Body_Octane` one.
const ESPER_RETARGET: Retarget = Retarget {
    body_package: "Body_NeoBike_SF.upk",
    imports: &[
        ("Body_Octane", "Body_NeoBike"),
        ("Body_Octane_Textures", "Body_NeoBike.Anim"),
        (
            "Body_Octane_Textures.Pepe_Body_D",
            "Body_NeoBike.Anim.NeoBike_Car_Body_D",
        ),
        (
            "Body_Octane_Textures.Pepe_Body_BlankSkin",
            "Body_NeoBike.Anim.NeoBike_Body_BlankSkin_RGB",
        ),
        (
            "Body_Octane_Textures.Body_Octane_Curvature_New",
            "Body_NeoBike.Anim.NeoBike_Body_Curvature",
        ),
        (
            "Body_Octane.OctaneChassis_MIC",
            "Body_NeoBike.MIC_Chassis_JJ_NeoBike",
        ),
    ],
    spare_exports: CLASSY_LADY_SPARES,
};

/// The Octane hybrid donor, re-pointed at another body.
const fn classy_lady_on(retarget: &'static Retarget) -> Donor {
    Donor {
        file: "skin_octane_classylady_SF.upk",
        package: "skin_octane_classylady",
        pattern: "ClassyLady",
        retarget: Some(retarget),
    }
}

pub struct TargetSpec {
    pub key: &'static str,
    pub label: &'static str,
    /// Package base of the owned decal (`Skin_Octane_Stars` → `Skin_Octane_Stars_SF.upk`).
    pub package: &'static str,
    pub pattern: &'static str,
}

const fn target(
    key: &'static str,
    label: &'static str,
    package: &'static str,
    pattern: &'static str,
) -> TargetSpec {
    TargetSpec {
        key,
        label,
        package,
        pattern,
    }
}

const OCTANE_TARGETS: &[TargetSpec] = &[
    target("octane-stars", "Stars", "Skin_Octane_Stars", "Stars"),
    target("octane-flames", "Flames", "Skin_Octane_Flames", "Flames"),
];

const DOMINUS_TARGETS: &[TargetSpec] = &[
    target(
        "dominus-flames",
        "Flames",
        "Skin_MuscleCar_Flames",
        "Flames",
    ),
    target(
        "dominus-stripes",
        "Stripes",
        "Skin_MuscleCar_Stripes",
        "Stripes",
    ),
];

const FENNEC_TARGETS: &[TargetSpec] = &[
    target("fennec-flames", "Flames", "skin_grain_flames", "flames"),
    target("fennec-stripes", "Stripes", "skin_grain_stripes", "stripes"),
];

const VENOM_TARGETS: &[TargetSpec] = &[
    target("venom-flames", "Flames", "Skin_Venom_Flames", "Flames"),
    target("venom-stripes", "Stripes", "Skin_Venom_Stripes", "Stripes"),
];

const ROAD_HOG_TARGETS: &[TargetSpec] = &[
    target("roadhog-flames", "Flames", "Skin_Rhino_Flames", "Flames"),
    target(
        "roadhog-stripes",
        "Stripes",
        "Skin_Rhino_Stripes",
        "Stripes",
    ),
];

/// Esper has no Flames/Stripes: its stock decals, labelled with their
/// in-game names (the asset names differ). Super F3
/// (`Skin_NeoBike_FormulaIII`) is left out: its name is longer than the
/// donor's, and the re-pointed package name would take a slot the body uses.
const ESPER_TARGETS: &[TargetSpec] = &[
    target("esper-neo", "Neo", "Skin_NeoBike_Neo", "Neo"),
    target(
        "esper-pegasus",
        "Pegasus",
        "Skin_NeoBike_Pegasus",
        "Pegasus",
    ),
    target("esper-kaiju", "Kaiju", "Skin_NeoBike_Kaiju", "Kaiju"),
    target(
        "esper-mousecat",
        "Mouse Cat",
        "Skin_NeoBike_MouseCat",
        "MouseCat",
    ),
    target("esper-shank", "Shank", "Skin_NeoBike_Cutter", "Cutter"),
];

const UNIVERSAL_TARGETS: &[TargetSpec] = &[
    target(
        "universal-bds",
        "Team BDS (2025)",
        "skin_autobds_00",
        "autobds",
    ),
    target("universal-nrg", "NRG (2025)", "skin_autonrg_00", "autonrg"),
    target("universal-tsm", "TSM (2025)", "skin_autotsm_00", "autotsm"),
    target(
        "universal-g2",
        "Gen.G (2025)",
        "skin_autogeng_00",
        "autogeng",
    ),
    target(
        "universal-furia",
        "Furia (2025)",
        "skin_autofuria_00",
        "autofuria",
    ),
    target(
        "universal-falcons",
        "Team Falcons (2025)",
        "skin_autofalcon_00",
        "autofalcon",
    ),
    target(
        "universal-vitality",
        "Team Vitality (2025)",
        "skin_autovitality_00",
        "autovitality",
    ),
    target(
        "universal-dignitas",
        "Dignitas (2025)",
        "skin_autodignitas_00",
        "autodignitas",
    ),
    target(
        "universal-luminosity",
        "Luminosity (2025)",
        "skin_autoluminosity_00",
        "autoluminosity",
    ),
    target(
        "universal-limitless",
        "Limitless (2025)",
        "skin_autolimitless_00",
        "autolimitless",
    ),
    target(
        "universal-gentlemates",
        "Gentle Mates (2025)",
        "skin_autogentlemates_00",
        "autogentlemates",
    ),
    target(
        "universal-ssg",
        "Spacestation Gaming (2025)",
        "skin_autospacestationgaming_00",
        "autospacestationgaming",
    ),
];

pub const DONORS: &[DonorSpec] = &[
    DonorSpec {
        body_id: 23,
        body_name: "Octane",
        paintable: Some(Donor {
            file: "skin_octane_galefire_SF.upk",
            package: "skin_octane_galefire",
            pattern: "GaleFire",
            retarget: None,
        }),
        hybrid: Some(Donor {
            file: "skin_octane_classylady_SF.upk",
            package: "skin_octane_classylady",
            pattern: "ClassyLady",
            retarget: None,
        }),
        universal: None,
        targets: OCTANE_TARGETS,
    },
    DonorSpec {
        body_id: 403,
        body_name: "Dominus",
        paintable: None,
        hybrid: Some(Donor {
            file: "skin_musclecar_copystripes_SF.upk",
            package: "skin_musclecar_copystripes",
            pattern: "copystripes",
            retarget: None,
        }),
        universal: None,
        targets: DOMINUS_TARGETS,
    },
    DonorSpec {
        body_id: 4284,
        body_name: "Fennec",
        paintable: None,
        hybrid: Some(Donor {
            file: "skin_grain_bugbite_SF.upk",
            package: "skin_grain_bugbite",
            pattern: "BugBite",
            retarget: None,
        }),
        universal: None,
        targets: FENNEC_TARGETS,
    },
    DonorSpec {
        body_id: 31,
        body_name: "Venom",
        paintable: None,
        hybrid: Some(classy_lady_on(&VENOM_RETARGET)),
        universal: None,
        targets: VENOM_TARGETS,
    },
    DonorSpec {
        body_id: 25,
        body_name: "Road Hog",
        paintable: None,
        hybrid: Some(classy_lady_on(&ROAD_HOG_RETARGET)),
        universal: None,
        targets: ROAD_HOG_TARGETS,
    },
    DonorSpec {
        body_id: 1317,
        body_name: "Esper",
        paintable: None,
        hybrid: Some(classy_lady_on(&ESPER_RETARGET)),
        universal: None,
        targets: ESPER_TARGETS,
    },
    DonorSpec {
        body_id: -1,
        body_name: "Universal",
        paintable: None,
        hybrid: None,
        universal: Some(Donor {
            // The longest name of the family: every target is then an
            // in-place, shorter rename (a longer one would have to recycle
            // name slots the material uses, see `docs_rl/cross_body_decals.md`).
            file: "skin_autospacestationgaming_00_SF.upk",
            package: "skin_autospacestationgaming_00",
            pattern: "autospacestationgaming",
            retarget: None,
        }),
        targets: UNIVERSAL_TARGETS,
    },
];

pub fn donor_for(body_id: i32) -> Option<&'static DonorSpec> {
    DONORS.iter().find(|d| d.body_id == body_id)
}

pub fn body_name(body_id: i32) -> Option<&'static str> {
    donor_for(body_id).map(|d| d.body_name)
}

pub fn find_target(donor: &DonorSpec, key: Option<&str>) -> Option<&'static TargetSpec> {
    match key {
        Some(k) => donor.targets.iter().find(|t| t.key == k),
        None => donor.targets.first(),
    }
}

impl TargetSpec {
    pub fn file_name(&self) -> String {
        format!("{}_SF.upk", self.package)
    }
}

/// Renames turning the paintable donor into the target slot. The first two
/// (package names) are mandatory; the others are best-effort (a donor may
/// not carry a thumbnail entry, for instance). All are length-preserving.
pub fn renames(spec: &DonorSpec, donor: &Donor, target: &TargetSpec) -> (Vec<Rename>, Vec<Rename>) {
    let (package, dp, tp) = (donor.package, donor.pattern, target.pattern);
    let body = spec.body_name;
    let required = vec![
        Rename::new(format!("{package}_SF"), format!("{}_SF", target.package)),
        Rename::new(package, target.package),
    ];
    let optional = vec![
        Rename::new(
            format!("Skin_{body}_{dp}_RGB"),
            format!("Skin_{body}_{tp}_RGB"),
        ),
        Rename::new(format!("{body}_{dp}_MIC"), format!("{body}_{tp}_MIC")),
        Rename::new(
            format!("skin_{}_{dp}_TThumbnail", body.to_lowercase()),
            format!("skin_{}_{tp}_TThumbnail", body.to_lowercase()),
        ),
        Rename::new(
            format!("skin_{}_{dp}_T", body.to_lowercase()),
            format!("skin_{}_{tp}_T", body.to_lowercase()),
        ),
    ];
    (required, optional)
}

/// Renames turning a hybrid or universal donor into the target slot:
/// package names only (the game finds the decal through them). Longer
/// targets are re-pointed ([`crate::upk::rename`]).
pub fn hybrid_renames(donor: &Donor, target: &TargetSpec) -> Vec<Rename> {
    vec![
        Rename::new(
            format!("{}_SF", donor.package),
            format!("{}_SF", target.package),
        ),
        Rename::new(donor.package, target.package),
    ]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSlot {
    pub key: String,
    pub label: String,
    pub body_id: i32,
    pub body_name: String,
    pub file_name: String,
}

pub fn all_slots() -> Vec<TargetSlot> {
    DONORS
        .iter()
        .flat_map(|d| {
            d.targets.iter().map(move |t| TargetSlot {
                key: t.key.into(),
                label: t.label.into(),
                body_id: d.body_id,
                body_name: d.body_name.into(),
                file_name: t.file_name(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paintable_renames_are_length_preserving() {
        for spec in DONORS {
            for target in spec.targets {
                let mut rules = Vec::new();
                if let Some(p) = &spec.paintable {
                    let (req, opt) = renames(spec, p, target);
                    rules.extend(req);
                    rules.extend(opt);
                }
                assert!(
                    spec.paintable.is_some() || spec.hybrid.is_some() || spec.universal.is_some(),
                    "{} has no donor",
                    spec.body_name
                );
                for r in rules {
                    assert!(
                        r.target.len() <= r.source.len(),
                        "{} -> {}",
                        r.source,
                        r.target
                    );
                }
            }
        }
    }

    /// Cross-body donors (ARM-11): AlphaConsole body ids, package renames
    /// that pad in place (a re-pointed package name could take a name slot
    /// the body uses), and import moves that keep the donor's sources.
    #[test]
    fn cross_body_donors_are_consistent() {
        let ids: Vec<(i32, &str)> = DONORS
            .iter()
            .filter(|d| d.hybrid.as_ref().is_some_and(|h| h.retarget.is_some()))
            .map(|d| (d.body_id, d.body_name))
            .collect();
        assert_eq!(ids, [(31, "Venom"), (25, "Road Hog"), (1317, "Esper")]);
        for spec in DONORS {
            let Some(donor) = spec.hybrid.as_ref() else {
                continue;
            };
            let Some(rt) = donor.retarget else { continue };
            for t in spec.targets {
                for r in hybrid_renames(donor, t) {
                    assert!(
                        r.target.len() <= r.source.len(),
                        "{} -> {}",
                        r.source,
                        r.target
                    );
                }
            }
            let mut froms: Vec<&str> = rt.imports.iter().map(|(f, _)| *f).collect();
            froms.sort_unstable();
            froms.dedup();
            assert_eq!(
                froms.len(),
                rt.imports.len(),
                "{}: an import moved twice",
                spec.body_name
            );
            for (from, to) in rt.imports {
                assert!(from.starts_with("Body_Octane"), "{from}");
                assert!(!to.contains("Octane"), "{to}");
                // Every moved texture / material keeps its parent chain in the rules.
                if let Some((parent, _)) = to.rsplit_once('.') {
                    assert!(
                        rt.imports
                            .iter()
                            .any(|(_, t)| t.eq_ignore_ascii_case(parent)),
                        "{}: parent {parent} of {to} is not set up",
                        spec.body_name
                    );
                }
            }
            for param_source in [
                "Body_Octane_Textures.Pepe_Body_D",
                "Body_Octane_Textures.Pepe_Body_BlankSkin",
                "Body_Octane_Textures.Body_Octane_Curvature_New",
                "Body_Octane.OctaneChassis_MIC",
            ] {
                assert!(
                    rt.imports.iter().any(|(f, _)| *f == param_source),
                    "{param_source}"
                );
            }
        }
        assert_eq!(body_name(1317), Some("Esper"));
        assert_eq!(
            find_target(donor_for(25).unwrap(), None)
                .unwrap()
                .file_name(),
            "Skin_Rhino_Flames_SF.upk"
        );
    }

    #[test]
    fn target_keys_are_unique() {
        let slots = all_slots();
        for (i, s) in slots.iter().enumerate() {
            assert!(slots[i + 1..].iter().all(|o| o.key != s.key), "{}", s.key);
        }
    }

    #[test]
    fn octane_mapping_matches_validated_names() {
        let d = donor_for(23).unwrap();
        let t = find_target(d, None).unwrap();
        assert_eq!(t.file_name(), "Skin_Octane_Stars_SF.upk");
        let (req, opt) = renames(d, d.paintable.as_ref().unwrap(), t);
        assert_eq!(
            req[0],
            Rename::new("skin_octane_galefire_SF", "Skin_Octane_Stars_SF")
        );
        assert_eq!(
            opt[0],
            Rename::new("Skin_Octane_GaleFire_RGB", "Skin_Octane_Stars_RGB")
        );
        assert_eq!(
            opt[2],
            Rename::new(
                "skin_octane_GaleFire_TThumbnail",
                "skin_octane_Stars_TThumbnail"
            )
        );
        assert_eq!(
            hybrid_renames(d.hybrid.as_ref().unwrap(), t)[0],
            Rename::new("skin_octane_classylady_SF", "Skin_Octane_Stars_SF")
        );
        assert!(find_target(d, Some("nope")).is_none());
        assert_eq!(body_name(-1), Some("Universal"));
        assert_eq!(body_name(4284), Some("Fennec"));
    }
}
