// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! Deterministic randomness: the lane-obstacle PRNG and the per-slot scenery
//! hash.
//!
//! Two independent sources of "randomness" drive the demo, and they are kept
//! deliberately separate:
//!
//! - [`Rng`] (SplitMix64) is seeded once ([`crate::config::SEED`]) and advanced
//!   only when [`crate::game::CarRunner::spawn_slot`] decides an obstacle lane.
//!   This is the sequence the smoke oracle and the game-logic tests depend on
//!   being reproducible.
//! - [`hash_u64`] and the `*_for_slot` helpers below derive **scenery** choices
//!   (which traffic-car model, which building prefab, how much lateral jitter)
//!   straight from the streaming slot index, *without* touching [`Rng`]. That
//!   keeps cosmetic variety from ever perturbing the obstacle world: the same
//!   seed always produces the same lane sequence and the same obstacle
//!   positions, whether or not a building or traffic-car variant is drawn on
//!   top.
//!
//! Both live in the game crate on purpose: randomness (and how it's spent) is a
//! *game* concern, not an engine one, so it stays out of the `stickshift-*` crates.

use crate::config::{BUILDING_WEIGHTS, DARK_WINDOWS_PERCENT, PAINTS, WINDOW_LIGHT_RANGE};

/// A tiny deterministic PRNG (SplitMix64) so obstacle placement is reproducible
/// from a seed — no wall-clock time is ever read, which the smoke path and the
/// game-logic tests rely on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rng {
    /// The generator's running state; advanced by [`next_u64`](Self::next_u64).
    state: u64,
}

impl Rng {
    /// Seed the generator. The same seed always yields the same sequence.
    pub(crate) fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Next 64-bit value (SplitMix64).
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..n` (`n > 0`).
    pub(crate) fn next_below(&mut self, n: u32) -> u32 {
        (self.next_u64() % u64::from(n)) as u32
    }

    /// A value in `0.0..1.0`, from the top 24 bits of the next value.
    pub(crate) fn next_unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// A SplitMix64 finalizer over `x`, used for all deterministic per-slot choices so
/// they are independent of the lane PRNG ([`Rng`]) (adding variety never perturbs
/// the obstacle world / the smoke run).
pub(crate) fn hash_u64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Pick a traffic car variant (index into
/// [`crate::config::TRAFFIC_CAR_ASSETS`]) for a streaming `slot`. Deterministic
/// and independent of the lane PRNG. Returns `0` if there are no traffic models.
pub(crate) fn variant_for_slot(slot: i64, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (hash_u64(slot as u64) % n as u64) as usize
}

/// Pick a car for random traffic (an index into
/// [`crate::config::TRAFFIC_CAR_ASSETS`]) for a streaming `slot`, as
/// [`variant_for_slot`] does, but never the police car
/// ([`crate::config::POLICE_CAR`]): every police car is a cop, which comes on
/// its own schedule ([`crate::cops`]).
pub(crate) fn civilian_for_slot(slot: i64) -> usize {
    let pick = variant_for_slot(slot, crate::config::TRAFFIC_CAR_ASSETS.len() - 1);
    if pick >= crate::config::POLICE_CAR {
        pick + 1
    } else {
        pick
    }
}

/// Pick a traffic car's paint (index into its
/// [`Paint::colors`](crate::config::Paint::colors)) for a streaming `slot`.
/// Deterministic, independent of the lane PRNG, and hashed apart from
/// [`variant_for_slot`], so every model comes in every colour.
pub(crate) fn paint_for_slot(slot: i64) -> usize {
    (hash_u64((slot as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ 0x5EED_9A17) % PAINTS as u64)
        as usize
}

/// Pick a roadside building prefab (index into
/// [`crate::config::BUILDING_ASSETS`]) for a streaming `slot` and `side`
/// (0 = left, 1 = right), weighted by [`BUILDING_WEIGHTS`] so skyscrapers are
/// rare and mid/small buildings common. Deterministic and independent of the
/// lane PRNG.
pub(crate) fn building_for_slot(slot: i64, side: u64) -> usize {
    let total: u32 = BUILDING_WEIGHTS.iter().sum();
    if total == 0 {
        return 0;
    }
    let r = (hash_u64((slot as u64).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ (side + 1))
        % total as u64) as u32;
    let mut acc = 0;
    for (i, &w) in BUILDING_WEIGHTS.iter().enumerate() {
        acc += w;
        if r < acc {
            return i;
        }
    }
    BUILDING_WEIGHTS.len() - 1
}

/// How brightly the building at streaming `slot` and `side` (0 = left, 1 =
/// right) has its windows lit at night: `0` for the [`DARK_WINDOWS_PERCENT`] of
/// buildings left dark, otherwise a brightness within [`WINDOW_LIGHT_RANGE`].
/// Deterministic and independent of the lane PRNG.
pub(crate) fn window_light_for_slot(slot: i64, side: u64) -> f32 {
    let h = hash_u64((slot as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25) ^ (side + 0x51));
    if h % 100 < DARK_WINDOWS_PERCENT {
        return 0.0;
    }
    let (dim, bright) = WINDOW_LIGHT_RANGE;
    dim + (bright - dim) * ((h >> 32) % 1001) as f32 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_traffic_is_never_a_police_car_and_is_every_other_model() {
        let picked: std::collections::HashSet<usize> =
            (0..5000i64).map(civilian_for_slot).collect();
        let models = crate::config::TRAFFIC_CAR_ASSETS.len();
        assert!(!picked.contains(&crate::config::POLICE_CAR));
        assert_eq!(picked.len(), models - 1, "{picked:?}");
        assert!(picked.iter().all(|i| *i < models));
    }

    #[test]
    fn every_traffic_model_comes_in_every_colour_about_as_often() {
        // The paint is hashed apart from the model, so no model is stuck with
        // some colours: each one's cars spread over all of them.
        let models = crate::config::TRAFFIC_CAR_ASSETS.len();
        let mut counts = vec![[0u32; PAINTS]; models];
        for slot in -20_000..40_000i64 {
            counts[variant_for_slot(slot, models)][paint_for_slot(slot)] += 1;
        }
        for (model, colours) in counts.iter().enumerate() {
            let total: u32 = colours.iter().sum();
            for (paint, count) in colours.iter().enumerate() {
                let share = *count as f32 / total as f32;
                assert!(
                    (share - 1.0 / PAINTS as f32).abs() < 0.02,
                    "model {model} in paint {paint}: {share:.3} of its cars"
                );
            }
        }
        assert_eq!(paint_for_slot(1234), paint_for_slot(1234), "deterministic");
    }

    #[test]
    fn about_a_quarter_of_buildings_stay_dark_and_the_rest_vary() {
        let lights: Vec<f32> = (0..2000i64)
            .flat_map(|slot| {
                [
                    window_light_for_slot(slot, 0),
                    window_light_for_slot(slot, 1),
                ]
            })
            .collect();
        let dark = lights.iter().filter(|l| **l == 0.0).count() as f32 / lights.len() as f32;
        assert!((0.2..0.3).contains(&dark), "{:.0}% dark", dark * 100.0);

        let (dim, bright) = WINDOW_LIGHT_RANGE;
        let lit: Vec<f32> = lights.into_iter().filter(|l| *l > 0.0).collect();
        assert!(lit.iter().all(|l| (dim..=bright).contains(l)));
        let spread =
            lit.iter().copied().fold(f32::MAX, f32::min)..lit.iter().copied().fold(0.0, f32::max);
        assert!(
            spread.end - spread.start > (bright - dim) * 0.9,
            "brightness varies: {spread:?}"
        );

        // A building keeps its lights: the same slot and side, the same answer.
        assert_eq!(window_light_for_slot(42, 1), window_light_for_slot(42, 1));
    }
}
