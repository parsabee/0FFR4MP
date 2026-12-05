// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The **exit signs**: an overhead sign across the road where each exit's
//! lane becomes exit-only, so a driver sees an exit coming, and on which side,
//! in time to move over to it.
//!
//! The sign is Kenney's highway gantry ([`crate::config::SIGN_ASSET`]),
//! stretched to span the carriageway with its posts in the guardrails, its
//! one green panel over the lanes on the exit's side (mirrored for an exit on
//! the left), just high enough that the chase camera passes under it. On it
//! an arrow ([`crate::scenery::exit_sign_legend`]) slanting up and off toward
//! the exit.
//!
//! Like the far city, the signs are not streamed with the lots: each frame
//! they are read off the road's crossings, out to [`SIGN_AHEAD`], so a sign is
//! there to see well before the lots of its ramp stream in. On a two-way road
//! the other carriageway mirrors the road's own, so it has its exits' signs
//! too, facing the traffic coming the other way.

use stickshift_math::glam::{Quat, Vec3};
use stickshift_math::Transform;

use crate::config::{EXIT_ONLY, GUARDRAIL_DECK_Y, SIGN_AHEAD, SIGN_BEHIND};
use crate::game::CarRunner;
use crate::lanes;
use crate::road::{Road, Side};

/// An exit sign as drawn this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExitSign {
    /// Where it stands: on the deck in the middle of the carriageway it spans,
    /// turned to face the cars coming along it, and for an exit on their left,
    /// mirrored across it, its panel and arrow with it.
    pub(crate) transform: Transform,
}

/// How far before the crossing an exit's sign stands: where its lane becomes
/// exit-only, that lane's length before its ramp leaves.
pub(crate) fn sign_before() -> f64 {
    f64::from(EXIT_ONLY) - lanes::shape().diverge()
}

/// The exit signs along `road` in sight of a car at `s`: from
/// [`SIGN_BEHIND`] behind it to [`SIGN_AHEAD`] ahead. One where each exit's
/// lane becomes exit-only, and on a two-way road, its mirror over the other
/// carriageway, where the exit mirrored there (point-reflected about the
/// crossing) has its lane become exit-only, facing the other way.
pub(crate) fn exit_signs(road: &Road, s: f64) -> Vec<ExitSign> {
    let before = sign_before();
    let (near, far) = (s - f64::from(SIGN_BEHIND), s + f64::from(SIGN_AHEAD));
    let mut signs = Vec::new();
    for c in road.crossings().filter(|c| c.kind.has_exit()) {
        let own = (c.s - before, false);
        let mirrored = (c.s + before, true);
        for (at, turned) in [own, mirrored] {
            if at < near.max(road.start()) || at > far.min(road.end()) {
                continue;
            }
            // Over the road's own carriageway, or the other's, beyond its
            // median.
            let centre = if turned {
                match lanes::mirror_line(road, at) {
                    Some(median) => 2.0 * f64::from(median),
                    None => continue,
                }
            } else {
                0.0
            };
            let pose = road.pose(at);
            let base = GUARDRAIL_DECK_Y + road.rise(at);
            let facing = if turned {
                Quat::from_rotation_y(std::f32::consts::PI)
            } else {
                Quat::IDENTITY
            };
            let mirrored = if c.side == Side::Left { -1.0 } else { 1.0 };
            signs.push(ExitSign {
                transform: Transform {
                    position: road.world(pose.beside(centre), base),
                    rotation: Road::rotation(pose.theta) * facing,
                    scale: Vec3::new(mirrored, 1.0, 1.0),
                },
            });
        }
    }
    signs
}

impl CarRunner {
    /// The exit signs in sight this frame ([`exit_signs`]).
    pub(crate) fn exit_signs(&self) -> Vec<ExitSign> {
        exit_signs(&self.road, self.s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SEED;
    use crate::road::Kind;

    #[test]
    fn each_exit_has_a_sign_where_its_lane_becomes_exit_only() {
        let mut road = Road::new(SEED);
        road.extend_to(6000.0, 0.5);
        let crossings: Vec<_> = road.crossings().copied().collect();
        let exits: Vec<_> = crossings.iter().filter(|c| c.kind.has_exit()).collect();
        assert!(!exits.is_empty() && exits.len() < crossings.len());
        for c in &exits {
            let at = c.s - sign_before();
            let signs = exit_signs(&road, at - 100.0);
            let sign = signs
                .iter()
                .find(|sign| {
                    let (along, across) = road.locate(road.plane(sign.transform.position), at);
                    (along - at).abs() < 1e-3 && across.abs() < 1e-3
                })
                .unwrap_or_else(|| panic!("no sign for {c:?}"));
            // Its panel over the lanes on the exit's side: mirrored for one on
            // the left.
            assert_eq!(sign.transform.scale.x, c.side.sign() as f32);
            // Facing back down the road, on its deck.
            let back = sign.transform.rotation * stickshift_math::glam::Vec3::Z;
            let toward = Road::forward(road.heading(at)) * -1.0;
            assert!(back.dot(toward) > 0.999, "faces {back}, not {toward}");
            let deck = GUARDRAIL_DECK_Y + road.rise(at);
            assert!((sign.transform.position.y - deck).abs() < 1e-4);
        }
        // An entrance has none: a sign stands only where an exit's lane does.
        let entrances = crossings.iter().filter(|c| !c.kind.has_exit());
        for c in entrances {
            let at = c.s - sign_before();
            assert!(exit_signs(&road, at - 100.0).iter().all(|sign| {
                let (along, _) = road.locate(road.plane(sign.transform.position), at);
                (along - at).abs() > 1.0
            }));
        }
    }

    #[test]
    fn a_sign_is_in_sight_only_from_its_reach_until_the_camera_has_passed() {
        let mut road = Road::new(SEED);
        road.extend_to(6000.0, 0.5);
        let c = *road
            .crossings()
            .find(|c| c.kind.has_exit())
            .expect("an exit");
        let at = c.s - sign_before();
        let has = |s: f64| {
            exit_signs(&road, s).iter().any(|sign| {
                let (along, _) = road.locate(road.plane(sign.transform.position), at);
                (along - at).abs() < 1e-3
            })
        };
        assert!(!has(at - f64::from(SIGN_AHEAD) - 1.0));
        assert!(has(at - f64::from(SIGN_AHEAD) + 1.0));
        assert!(has(at + f64::from(SIGN_BEHIND) - 1.0));
        assert!(!has(at + f64::from(SIGN_BEHIND) + 1.0));
    }

    #[test]
    fn a_two_way_roads_other_carriageway_has_the_mirror_of_its_signs() {
        let mut road = Road::new(SEED).with_median();
        road.extend_to(6000.0, 0.5);
        let c = *road
            .crossings()
            .find(|c| c.kind.has_exit() && c.kind != Kind::Ascent)
            .expect("an exit");
        let at = c.s + sign_before();
        let signs = exit_signs(&road, c.s);
        let median = lanes::mirror_line(&road, at).expect("two-way");
        let sign = signs
            .iter()
            .find(|sign| {
                let (along, _) = road.locate(road.plane(sign.transform.position), at);
                (along - at).abs() < 1e-3
            })
            .expect("a mirrored sign");
        let (_, across) = road.locate(road.plane(sign.transform.position), at);
        assert!((across - 2.0 * f64::from(median)).abs() < 1e-3);
        // Facing the traffic coming the other way, up the road.
        let back = sign.transform.rotation * stickshift_math::glam::Vec3::Z;
        assert!(back.dot(Road::forward(road.heading(at))) > 0.999);
        // Its exit on the same side as the drivers it faces see it.
        assert_eq!(sign.transform.scale.x, c.side.sign() as f32);
    }
}
