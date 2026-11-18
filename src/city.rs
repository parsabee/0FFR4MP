// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The roadside city: where each streaming slot's buildings stand, and the far
//! city band that draws them before they stream in.
//!
//! # Why a far band
//!
//! The streamed world reaches [`SPAWN_AHEAD`] ahead. At road level the fog hides
//! whatever appears at that edge, but the renderer's fog hugs the ground (it is
//! nearly gone 20 units up), so a tall building streaming in would show its upper
//! floors appearing out of nothing. Open-world cities never let a building appear
//! from nothing: something cheaper always stands in its place first.
//!
//! Here the city is generated per slot from a hash, so the building a slot will
//! have is known long before it streams in. The band draws those buildings, the
//! real models at their real placements, from the slot after the streamed edge
//! out to [`FAR_CITY_AHEAD`]. When a slot streams in, its entity draws exactly what
//! the band drew, so the hand-over changes nothing on screen. The band is
//! render-only: no entities and no physics, just draws.
//!
//! The band has a far end of its own, where its buildings first appear. There they
//! rise out of the ground over the last [`FAR_CITY_RISE`] units rather than pop
//! in: that far out a building is small, and it reads as the skyline coming up
//! over the horizon.
//!
//! The band starts at the streamed edge as it is, not as configured: it anchors on
//! the furthest building the stream has spawned, so it follows the Graphics menu's
//! draw distance (which scales the streaming reach) and stays aligned across a
//! floating-origin rebase. Its reach scales with the streaming reach too.

use stickshift_ecs::hecs::World;
use stickshift_ecs::TransformComponent;
use stickshift_math::glam::{Quat, Vec3};
use stickshift_math::Transform;
use stickshift_scene::StreamingConfig;

use crate::components::{BuildingVariant, StreamSlot};
use crate::config::{
    BUILDING_SIDE_JITTER, BUILDING_SIDE_X, FAR_CITY_AHEAD, FAR_CITY_RISE, GROUND_Y, SPAWN_AHEAD,
};
use crate::game::CarRunner;
use crate::rng::{building_for_slot, hash_u64, window_light_for_slot};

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

/// The building on `side` (`0` left, `1` right) of streaming `slot`, whose
/// centre lies at `road_z` along the road.
///
/// A pure function of its arguments, independent of the lane PRNG: the same
/// slot and side give the same building whenever they are asked for, which is
/// what lets the far band draw a building before it streams in.
pub(crate) fn roadside_building(slot: i64, side: u64, road_z: f32) -> RoadsideBuilding {
    let sign = if side == 0 { -1.0 } else { 1.0 };
    let jitter = (hash_u64(slot as u64 ^ (side << 40) ^ 0xB57D) % 1000) as f32 / 1000.0;
    let x = sign * (BUILDING_SIDE_X + jitter * BUILDING_SIDE_JITTER);
    // Turned 90° to face the freeway: the left row (`x < 0`) faces `+X`, toward
    // the road, and the right row faces `-X`.
    let facing = Quat::from_rotation_y(-sign * std::f32::consts::FRAC_PI_2);
    RoadsideBuilding {
        transform: Transform {
            position: Vec3::new(x, GROUND_Y, road_z),
            rotation: facing,
            ..Transform::identity()
        },
        prefab: building_for_slot(slot, side),
        windows: window_light_for_slot(slot, side),
    }
}

/// A building of the far city band, as drawn this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FarBuilding {
    /// The streaming slot it belongs to. The render pass draws the building
    /// alone; the tests match a band building to the entity its slot streams in.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) slot: i64,
    /// The building, its height scaled down by however far it has yet to rise.
    pub(crate) building: RoadsideBuilding,
}

impl CarRunner {
    /// The far city band this frame: the buildings of every slot beyond the
    /// streamed edge, out to the band's reach, under the streaming `config` in
    /// effect. Empty until the stream has spawned a building to anchor on.
    pub(crate) fn far_city(&self, world: &World, config: StreamingConfig) -> Vec<FarBuilding> {
        // The furthest building the stream has spawned: its slot, and where along
        // the road that slot lies.
        let Some((edge_slot, edge_z)) = world
            .query::<(&TransformComponent, &StreamSlot, &BuildingVariant)>()
            .iter()
            .map(|(_, (t, slot, _))| (slot.0, t.transform.position.z))
            .max_by_key(|(slot, _)| *slot)
        else {
            return Vec::new();
        };

        let scale = config.spawn_ahead / SPAWN_AHEAD;
        let (reach, rise) = (FAR_CITY_AHEAD * scale, FAR_CITY_RISE * scale);
        let step = config.spawn_interval * config.axis.z;
        let player_z = self.player_position().z;

        let mut band = Vec::new();
        for slot in edge_slot + 1.. {
            let road_z = edge_z + (slot - edge_slot) as f32 * step;
            let ahead = (road_z - player_z) * config.axis.z;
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
                let mut building = roadside_building(slot, side, road_z);
                building.transform.scale.y *= height;
                band.push(FarBuilding { slot, building });
            }
        }
        band
    }
}
