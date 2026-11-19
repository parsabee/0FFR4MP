// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The roadside city: where each lot of road has its buildings, and the far
//! city band that draws them before they stream in.
//!
//! # Along the road
//!
//! Every lot of road (every `spawn_interval` along it, see
//! `CarRunner::spawn_lot`), but those around an interchange, has a building on each side, standing on the
//! ground below the elevated road a hashed distance out from the centreline and
//! turned to face it. Through a curve they follow the road: placed along its
//! centreline's normal at the lot and turned with its heading there.
//!
//! # Why a far band
//!
//! The streamed world reaches [`SPAWN_AHEAD`] ahead. At road level the fog hides
//! whatever appears at that edge, but the renderer's fog hugs the ground (it is
//! nearly gone 20 units up), so a tall building streaming in would show its upper
//! floors appearing out of nothing. Open-world cities never let a building appear
//! from nothing: something cheaper always stands in its place first.
//!
//! Here the city is generated per lot from a hash, so the building a lot will
//! have is known long before it streams in. The band draws those buildings, the
//! real models at their real placements, from the first lot not yet streamed out
//! to [`FAR_CITY_AHEAD`] along the road. When a lot streams in, its entity draws
//! exactly what the band drew, so the hand-over changes nothing on screen. The
//! band is render-only: no entities and no physics, just draws.
//!
//! The band has a far end of its own, where its buildings first appear. There they
//! rise out of the ground over the last [`FAR_CITY_RISE`] units rather than pop
//! in: that far out a building is small, and it reads as the skyline coming up
//! over the horizon.
//!
//! The band starts where the stream has got to, not where it is configured to
//! reach, so it follows the Graphics menu's draw distance (which scales the
//! streaming reach); its own reach scales with the streaming reach too. It is
//! placed on the road, which carries the floating-origin rebase, so it stays
//! aligned across one.

use stickshift_math::glam::Quat;
use stickshift_math::Transform;
use stickshift_scene::StreamingConfig;

use crate::config::{
    BUILDING_SIDE_JITTER, BUILDING_SIDE_X, FAR_CITY_AHEAD, FAR_CITY_RISE, GROUND_Y, SPAWN_AHEAD,
};
use crate::game::CarRunner;
use crate::rng::{building_for_slot, hash_u64, window_light_for_slot};
use crate::road::{Road, Side};

/// One roadside building: where it stands, which prefab it is, and how brightly
/// its windows are lit at night.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoadsideBuilding {
    /// Its placement: on the ground below the elevated road, turned to face it.
    pub(crate) transform: Transform,
    /// Index into [`crate::config::BUILDING_ASSETS`].
    pub(crate) prefab: usize,
    /// Window brightness at night (see [`crate::components::WindowLight`]).
    pub(crate) windows: f32,
}

/// The building on `side` (`0` left, `1` right) of the road's `lot`, lots
/// being `interval` apart along the road: none where the ground is kept clear
/// around an interchange ([`Road::kept_clear`]).
///
/// A pure function of its arguments and the road, independent of the lane PRNG:
/// the same lot and side give the same building whenever they are asked for,
/// which is what lets the far band draw a building before it streams in.
pub(crate) fn roadside_building(
    lot: i64,
    side: u64,
    road: &Road,
    interval: f32,
) -> Option<RoadsideBuilding> {
    let s = lot as f64 * f64::from(interval);
    if road.kept_clear(s, if side == 0 { Side::Left } else { Side::Right }) {
        return None;
    }
    let sign = if side == 0 { -1.0 } else { 1.0 };
    let jitter = (hash_u64(lot as u64 ^ (side << 40) ^ 0xB57D) % 1000) as f32 / 1000.0;
    // Beyond a two-way road's other carriageway, on its median's side.
    let beyond = match crate::lanes::two_way(road, s) {
        Some(median) if median == if side == 0 { Side::Left } else { Side::Right } => {
            crate::lanes::far_centre()
        }
        _ => 0.0,
    };
    // Along a stretch of two lanes, in by the lane that is gone.
    let narrowed = crate::lanes::narrow_side(road, s)
        .is_some_and(|n| n == if side == 0 { Side::Left } else { Side::Right });
    let nearer = if narrowed {
        crate::config::LANE_WIDTH
    } else {
        0.0
    };
    let across = sign * (BUILDING_SIDE_X + beyond - nearer + jitter * BUILDING_SIDE_JITTER);
    let pose = road.pose(lot as f64 * f64::from(interval));
    // Turned 90° to face the freeway: the left row faces right across the road,
    // and the right row left; both turned with the road's heading.
    let facing =
        Road::rotation(pose.theta) * Quat::from_rotation_y(-sign * std::f32::consts::FRAC_PI_2);
    Some(RoadsideBuilding {
        transform: Transform {
            position: road.world(pose.beside(f64::from(across)), GROUND_Y),
            rotation: facing,
            ..Transform::identity()
        },
        prefab: building_for_slot(lot, side),
        windows: window_light_for_slot(lot, side),
    })
}

/// A building of the far city band, as drawn this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FarBuilding {
    /// The lot it belongs to. The render pass draws the building alone; the
    /// tests match a band building to the entity its lot streams in.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) slot: i64,
    /// The building, its height scaled down by however far it has yet to rise.
    pub(crate) building: RoadsideBuilding,
}

impl CarRunner {
    /// The far city band this frame: the buildings of every lot beyond the
    /// streamed edge, out to the band's reach along the road, under the
    /// streaming `config` in effect.
    pub(crate) fn far_city(&self, config: StreamingConfig) -> Vec<FarBuilding> {
        let scale = config.spawn_ahead / SPAWN_AHEAD;
        let (reach, rise) = (FAR_CITY_AHEAD * scale, FAR_CITY_RISE * scale);
        let interval = f64::from(config.spawn_interval);

        let mut band = Vec::new();
        for slot in self.next_lot.. {
            let ahead = (slot as f64 * interval - self.s) as f32;
            if ahead > reach {
                break;
            }
            // Fully up until the last `rise` units of the reach, then lower and
            // lower toward its end.
            let t = ((ahead - (reach - rise)) / rise).clamp(0.0, 1.0);
            let height = 1.0 - t * t * (3.0 - 2.0 * t);
            if height <= 0.0 {
                continue;
            }
            for side in 0..2u64 {
                let Some(mut building) =
                    roadside_building(slot, side, &self.road, config.spawn_interval)
                else {
                    continue;
                };
                building.transform.scale.y *= height;
                band.push(FarBuilding { slot, building });
            }
        }
        band
    }
}
