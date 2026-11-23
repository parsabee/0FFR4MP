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

use stickshift_render_api::MeshHandle;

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
    /// Index into [`crate::config::TRAFFIC_CAR_ASSETS`], or
    /// [`crate::config::RIVAL_CAR`] for the rival.
    pub(crate) usize,
);

/// A game-side ECS component marking a traffic car as a cop ([`crate::cops`]):
/// a police car that chases the player once it sees it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Cop {
    /// Whether it has given up a chase (or crashed). It never chases again:
    /// it drives on as traffic.
    pub(crate) lost: bool,
    /// Whether the player has slipped past it unseen, and been paid for it.
    pub(crate) passed: bool,
}

/// A game-side ECS marker on the rival ([`crate::rival`]): the player's car
/// turned black with a yellow stripe, which chases the player once it has got
/// past it, and brake-checks it. It drives as a chasing cop does, carrying
/// [`Chasing`] while it chases.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Rival;

/// A game-side ECS component on an ambulance in the traffic: passed close, it
/// hands the player a spare life, once, if the player holds none.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Ambulance {
    /// Whether it has handed its spare life over.
    pub(crate) given: bool,
}

/// A game-side ECS component on a cop chasing the player, or on the rival: where it is against
/// the player's car, along the road and across it, each easing toward its
/// place in the chase ([`crate::cops::formation`]). While it chases, the game
/// drives it, not its driver; the traffic keeps clear of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chasing {
    /// Its place in line: `0` the first, which comes up to catch the player.
    pub(crate) rank: usize,
    /// How far behind the player it is, centre to centre.
    pub(crate) behind: crate::cops::Follow,
    /// How far across the road it is (its offset).
    pub(crate) across: crate::cops::Follow,
    /// Its place last step (how far behind, its line across the road) and
    /// whether that was its own way there, to know how fast its place moves.
    pub(crate) place: Option<(f32, f32, bool)>,
    /// The traffic car the player has just threaded past with it on its
    /// tail (a near miss): it cannot fit through after the player, and swerves
    /// into the car.
    pub(crate) squeezed: Option<stickshift_ecs::hecs::Entity>,
}

/// A game-side ECS marker on a car wrecked in a crash the player made a cop
/// have: the cop, and the car it hit. It cannot hurt the player: the player's
/// car passes through it, and it never joins the player's own crash.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Harmless;

/// A game-side ECS component giving a traffic car its colour: an index into
/// its model's [`Paint::colors`](crate::config::Paint::colors), ignored by a
/// model that is not painted (the police car, the taxi). Assigned once at spawn
/// from the streaming slot, like its [`TrafficVariant`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct CarPaint(
    /// Index into the model's paint colours.
    pub(crate) usize,
);

/// A game-side ECS component tagging a streamed roadside building (or yard
/// prop, or street tree) with which of the city's models it draws (index into
/// `Game::buildings`, the City Kit models in every colourway; see
/// [`crate::city::roadside`]). Assigned once at spawn (deterministic per lot
/// and side) so a building keeps the same model for its whole life. A building is **non-colliding** decoration — it carries no
/// [`Obstacle`] marker and no physics body.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BuildingVariant(
    /// Index into `Game::buildings`.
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

/// A game-side ECS component recording the lot of road an entity was spawned
/// for: the stretch of road every [`spawn_interval`] along it, which the game
/// streams the road in (see `CarRunner::spawn_lot`). The roadside buildings
/// carry it, so the tests can match each to the building the far city band drew
/// for its lot before it streamed in.
///
/// [`spawn_interval`]: stickshift_scene::StreamingConfig::spawn_interval
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamSlot(
    /// The lot's index: lot `n` is centred `n · spawn_interval` along the road.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) i64,
);

/// A game-side ECS marker for a lot's road deck, so the renderer draws it, with
/// its own [`LotMesh`] and the asphalt texture.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoadTag;

/// A game-side ECS marker for the worn piece of asphalt laid on a lot (a crack
/// or a patch), so the renderer draws it with its own [`LotMesh`] and the wear
/// atlas, just above the deck.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WearTag;

/// A game-side ECS marker for a lot's guardrails (both sides), so the renderer
/// draws them with their own [`LotMesh`]. Non-colliding decoration.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GuardrailTag;

/// The mesh a lot's road deck or guardrails draw with: built for that lot,
/// bent along the road's curve there, and freed once the lot falls behind.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LotMesh(
    /// The mesh's handle across the render seam.
    pub(crate) MeshHandle,
);

/// A game-side ECS marker for a streamed streetlight, so the renderer draws it
/// with the shared pole and lamp-head meshes and lights the road below its lamp
/// at night. Non-colliding decoration.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreetlightTag;

/// Which imported model a placed entity draws: the player's car, one of the
/// traffic-car variants, one of the roadside building prefabs, a wall
/// section, or an exit sign's gantry.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PlacedModel {
    /// The player's car, and what its lamps show this frame (its brake
    /// lights).
    Player(Lamps),
    /// A traffic car, by variant index (into
    /// [`crate::game::CarRunner::traffic_cars`]), its paint ([`CarPaint`]), and
    /// what its lamps show this frame (its blinker and brake lights).
    Traffic(usize, usize, Lamps),
    /// A roadside building, by prefab index (into
    /// [`crate::game::CarRunner::buildings`]), and how brightly its windows are
    /// lit at night ([`WindowLight`]).
    Building(usize, f32),
    /// A wall section between a road on the ground and its buildings, by
    /// which wall it is ([`WallTag`]).
    Wall(usize),
    /// An exit sign's gantry ([`crate::exit_signs`]).
    Sign,
    /// In the player's car's place in the showroom, the stand-in for a type
    /// of car not to be driven yet (by its row of the types), blacked out
    /// ([`crate::game::CarRunner::blacked_out`]).
    BlackedOut(usize),
}

/// A game-side ECS component for a wall section: which wall it is (a
/// [`crate::city::Wall`], an index into [`crate::game::CarRunner::walls`]),
/// so the renderer draws it. Non-colliding decoration.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WallTag(
    /// Index into the game's walls.
    pub(crate) usize,
);
