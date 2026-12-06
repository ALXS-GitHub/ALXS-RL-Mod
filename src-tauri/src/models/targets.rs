//! Which game files each preview model comes from.
//!
//! Bodies: the body package's `ProductAsset_Body_TA` names the mesh and its
//! skin material; the decal art size and the template come from the body's
//! hybrid decal donor (`decals::targets`) or, for bodies without one, from
//! a stock decal of that body. The ball is `GameInfo_Soccar_SF.upk`.

/// A stock texture used as the 2D editor's guide (and for the skin size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockTexture {
    pub package: &'static str,
    pub texture: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Car {
        package: &'static str,
        /// Product id of the body (`decals::targets::donor_for`), for the
        /// hybrid donor's `1_Diffuse_Skin`.
        body_id: Option<i32>,
        /// Fallback guide when the body has no hybrid donor.
        template: Option<StockTexture>,
    },
    Ball {
        package: &'static str,
        mesh: &'static str,
        texture: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelTarget {
    /// IPC key (`models_get(target)`).
    pub key: &'static str,
    pub source: Source,
}

const fn car(
    key: &'static str,
    package: &'static str,
    body_id: Option<i32>,
    template: Option<StockTexture>,
) -> ModelTarget {
    ModelTarget {
        key,
        source: Source::Car {
            package,
            body_id,
            template,
        },
    }
}

const fn stock(package: &'static str, texture: &'static str) -> Option<StockTexture> {
    Some(StockTexture { package, texture })
}

pub const TARGETS: &[ModelTarget] = &[
    car("octane", "Body_Octane_SF.upk", Some(23), None),
    car("dominus", "Body_MuscleCar_SF.upk", Some(403), None),
    car("fennec", "body_grain_SF.upk", Some(4284), None),
    car(
        "venom",
        "Body_Venom_SF.upk",
        None,
        stock("Skin_Venom_Flames_SF.upk", "Venom_Body00_Flames_RGB"),
    ),
    car(
        "roadHog",
        "Body_Rhino_SF.upk",
        None,
        stock("Skin_Rhino_Flames_SF.upk", "Skin_Rhino_Flames_D"),
    ),
    car(
        "esper",
        "Body_NeoBike_SF.upk",
        None,
        stock("Skin_NeoBike_Cutter_SF.upk", "Skin_NeoBike_Cutter"),
    ),
    ModelTarget {
        key: "ball",
        source: Source::Ball {
            package: "GameInfo_Soccar_SF.upk",
            mesh: "Ball_DefaultBall00",
            texture: "Ball_Default00_D",
        },
    },
];

pub fn find(key: &str) -> Option<&'static ModelTarget> {
    TARGETS.iter().find(|t| t.key == key)
}

/// Package holding the default wheel mesh and the materials of the stock
/// bodies (Octane's meshes and MICs are forced exports of it).
pub const STARTUP_PACKAGE: &str = "Startup.upk";
/// The default wheel (product `WHEEL_Star`), a static mesh of `Startup.upk`.
pub const DEFAULT_WHEEL_MESH: &str = "WHEEL_Star_SM";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_contract_target_exists() {
        for key in [
            "octane", "dominus", "fennec", "venom", "roadHog", "esper", "ball",
        ] {
            assert!(find(key).is_some(), "{key}");
        }
        assert!(find("Octane").is_none());
    }

    #[test]
    fn donor_bodies_have_a_hybrid_donor() {
        for t in TARGETS {
            if let Source::Car {
                body_id: Some(id),
                template,
                ..
            } = t.source
            {
                let spec = crate::decals::targets::donor_for(id).unwrap();
                assert!(spec.hybrid.is_some(), "{}", t.key);
                assert!(template.is_none());
            }
        }
    }
}
