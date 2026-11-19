// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! Game-side ECS components and the model-placement enum.
//!
//! These types ride alongside the engine-generic components
//! ([`TransformComponent`](stickshift_ecs::TransformComponent),
//! [`RenderComponent`](stickshift_ecs::RenderComponent),
//! [`PhysicsBodyComponent`](stickshift_ecs::PhysicsBodyComponent), …) on the same ECS
//! entities, but they name game concepts (which car model, which building, which
//! decoration) — which is exactly why they live here in the game crate and not in
//! `stickshift-ecs`: the engine's no-game-symbol guard would reject them there.
//!
//! A traffic car also carries its [`Driver`](crate::traffic::Driver), which lives
//! with the traffic code that drives it.

use crate::traffic::Lamps;

/// A game-side ECS marker for an obstacle: a traffic car the player crashes into.
/// An obstacle also carries a physics body with a box collider
/// ([`PhysicsBodyComponent`](stickshift_ecs::PhysicsBodyComponent)), which the scene
/// removes with the entity and shifts on a floating-origin rebase, and which the
/// game moves along with the car. Collision is the game's own footprint test
/// against the transforms of entities carrying this marker.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Obstacle;

/// A game-side ECS component tagging an obstacle with which traffic car variant it
/// draws (index into [`crate::config::TRAFFIC_CAR_ASSETS`]). Assigned once at
/// spawn from the streaming slot so an obstacle keeps the same car for its whole
/// life.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrafficVariant(
    /// Index into [`crate::config::TRAFFIC_CAR_ASSETS`].
    pub(crate) usize,
);

/// A game-side ECS component tagging a streamed roadside building with which prefab
/// it draws (index into [`crate::config::BUILDING_ASSETS`]). Assigned once at spawn
/// (deterministic per slot + side) so a building keeps the same prefab for its
/// whole life. A building is **non-colliding** decoration — it carries no
/// [`Obstacle`] marker and no physics body.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BuildingVariant(
    /// Index into [`crate::config::BUILDING_ASSETS`].
    pub(crate) usize,
);

/// A game-side ECS component giving a streamed building how brightly its windows
/// are lit at night, as a multiple of
/// [`WINDOW_GLOW`](crate::config::WINDOW_GLOW): `0` for a building whose windows
/// stay dark. Picked once at spawn from the streaming slot, so a building keeps
/// its lights for its whole life.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowLight(
    /// Window brightness, `0` (dark) or within
    /// [`WINDOW_LIGHT_RANGE`](crate::config::WINDOW_LIGHT_RANGE).
    pub(crate) f32,
);

/// A game-side ECS component recording the streaming slot an entity was spawned
/// for. The roadside buildings carry it, so the far city band knows which slot
/// the streamed city has reached and starts at the next.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamSlot(
    /// The slot index (see `stickshift_scene::SpawnCtx::slot`).
    pub(crate) i64,
);

/// A game-side ECS marker for a streamed guardrail segment, so the
/// renderer draws it with the shared guardrail mesh and excludes it from the road
/// pass. Non-colliding decoration.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GuardrailTag;

/// A game-side ECS marker for a streamed streetlight, so the renderer draws it
/// with the shared pole and lamp-head meshes and lights the road below its lamp
/// at night. Non-colliding decoration.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreetlightTag;

/// Which imported model a placed entity draws: the player's car, one of the
/// traffic-car variants, or one of the roadside building prefabs.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PlacedModel {
    /// The player's car.
    Player,
    /// A traffic car, by variant index (into
    /// [`crate::game::CarRunner::traffic_cars`]), and what its lamps show this
    /// frame (its blinker and brake lights).
    Traffic(usize, Lamps),
    /// A roadside building, by prefab index (into
    /// [`crate::game::CarRunner::buildings`]), and how brightly its windows are
    /// lit at night ([`WindowLight`]).
    Building(usize, f32),
}
