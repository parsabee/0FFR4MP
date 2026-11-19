// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! [`CarRunner`] — the offramp [`Game`] implementation.
//!
//! This is the seam the whole demo is built on: [`CarRunner`] implements
//! [`stickshift_core::Game`] and is driven by the engine loop through
//! [`EngineCtx`]. Everything here is *game* state and
//! *game* rules (lanes, obstacles, score, the state machine); the ECS world,
//! physics, and scene streaming it manipulates are all engine-generic services
//! reached only through `EngineCtx`. See [`crate::assets`] for how the models it
//! places are loaded, [`crate::scenery`] for the procedural geometry it streams,
//! and [`crate::render`] for how a frame built from this state is drawn.

use stickshift_assets::AssetCache;
use stickshift_camera::ChaseController;
use stickshift_core::input::Key;
use stickshift_core::{EngineCtx, Game, SoundHandle};
use stickshift_ecs::hecs::Entity;
use stickshift_ecs::{
    DynamicTag, PhysicsBodyComponent, RenderComponent, StaticTag, TransformComponent,
};
use stickshift_math::glam::{Quat, Vec2, Vec3};
use stickshift_math::Transform;
use stickshift_render_api::{
    MeshData, MeshHandle, PipelineDescriptor, PipelineHandle, PipelineKind, TextureHandle,
};
use stickshift_scene::{Scene, StreamingConfig};

use crate::asset_root::asset_path;
use crate::assets::{
    building_fit, color_layout, fit_transform, load_model, load_textured_mesh, pick_model, Model,
};
use crate::city::roadside_building;
use crate::components::{
    BuildingVariant, GuardrailTag, Obstacle, StreamSlot, StreetlightTag, TrafficVariant,
    WindowLight,
};
use crate::config;
use crate::daytime::{DayClock, Look, TimeOfDay};
use crate::rng::{variant_for_slot, Rng};
use crate::scenery::{guardrail_geometry, streetlight_geometry, terrain_geometry, Geometry};
use crate::traffic::{self, Car, Driver};
use crate::vehicle::{CarState, Footprint};

/// The offramp game state.
///
/// The scene (ECS world + physics world + streaming) is owned by the engine loop
/// and reached through [`EngineCtx::scene_mut`]. This struct holds only the
/// *game's* own bookkeeping.
///
/// # Two distances
///
/// The world scrolls forever, so the player's **`travel`** (its monotonically
/// increasing world position along the axis) never rewinds — that keeps the
/// scene's spawn frontier valid, since the engine-owned streaming frontier is
/// private and cannot be reset. The **`distance`** the *score* is built from is a
/// separate tally that resets to zero on a crash. So "restart the run" means:
/// score back to zero and the obstacles around the player cleared, while the road
/// keeps scrolling seamlessly.
pub(crate) struct CarRunner {
    /// The player-controlled box entity (spawned once in `init`).
    pub(crate) player: Option<Entity>,
    /// The player's car on the road: where it is across it, which way it
    /// points and how far its wheels are turned ([`crate::vehicle`]).
    pub(crate) car: CarState,
    /// Monotonic world distance travelled (drives the player's `Z` and the
    /// streaming focus). Never rewinds, so the scene frontier stays valid.
    travel: f32,
    /// Score distance for the current run; resets to zero on a crash.
    distance: f32,
    /// Best run distance this session, for the crash report.
    best: f32,
    /// Whether the run that just ended beat an earlier run's best, for the
    /// game-over screen's NEW BEST strip. Set on the crash edge
    /// ([`Self::game_over`]); see [`beats_best`] for why the session's first run
    /// never counts.
    pub(crate) new_best: bool,
    /// Deterministic obstacle-placement PRNG (seeded once; the same seed always
    /// streams the same obstacle world).
    rng: Rng,
    /// The untextured Phong pipeline (`[pos,normal,color]`), created in `init`.
    /// The cars are drawn on it; per-vertex color carries their look.
    pub(crate) pipeline: Option<PipelineHandle>,
    /// The **textured** pipeline (`[pos,normal,uv]`), created in `init`. The road
    /// tiles are drawn on it, sampling the asphalt base-color texture.
    pub(crate) textured_pipeline: Option<PipelineHandle>,
    /// The road-tile mesh — a flat quad carrying the tiling UVs, imported once from
    /// `assets/road.gltf` and scaled by each tile's transform.
    pub(crate) road_mesh: Option<MeshHandle>,
    /// The asphalt base-color texture uploaded once in `init`; bound
    /// before the road-tile draws so the textured pipeline samples it.
    pub(crate) asphalt: Option<TextureHandle>,
    /// The guardrail segment mesh — a procedural rail + posts one
    /// `spawn_interval` long, built once and streamed along both road edges. Drawn
    /// on the untextured pipeline (its metal color is baked into the vertices).
    pub(crate) guardrail_mesh: Option<MeshHandle>,
    /// The streetlight pole-and-arm mesh, built once and streamed along both
    /// road edges ([`crate::scenery::streetlight_geometry`]).
    pub(crate) streetlight_mesh: Option<MeshHandle>,
    /// The streetlight lamp-head mesh, drawn separately so it can glow at night.
    pub(crate) streetlamp_mesh: Option<MeshHandle>,
    /// The hill-terrain ground mesh — a wide ground surface built once and
    /// drawn camera-locked: a flat valley floor **under** the road and buildings
    /// that rises into hills on both flanks, so the buildings sit on ground and the
    /// sky doesn't show through the mid-ground.
    pub(crate) hills_mesh: Option<MeshHandle>,
    /// The **player** car model, imported once from the CC0 `assets/sports_car.glb`:
    /// one part per drawable mesh-node, fit to the road, plus where its headlamps
    /// are. Uploaded once and reused every frame.
    pub(crate) player_car: Model,
    /// The **traffic** car models — the CC0 `assets/{car,car2,police_car}.glb`
    /// ([`crate::config::TRAFFIC_CAR_ASSETS`]). Each obstacle draws one of these,
    /// chosen deterministically per streaming slot ([`variant_for_slot`]). All
    /// uploaded once and shared across every obstacle on screen.
    pub(crate) traffic_cars: Vec<Model>,
    /// The roadside **building** prefabs — the CC0 Kenney City Kit models
    /// ([`crate::config::BUILDING_ASSETS`]), imported once and streamed along both
    /// sides of the elevated road. Each streamed building draws one of these,
    /// chosen by a weighted per-slot pick
    /// ([`building_for_slot`](crate::rng::building_for_slot)); shared across all
    /// instances.
    pub(crate) buildings: Vec<Model>,
    /// The chase camera controller that keeps the player framed. It
    /// trails the box from behind and above along the travel axis, with light
    /// smoothing so the follow eases rather than snapping.
    chase: ChaseController,
    /// Whether the run is live or crashed. `Playing` advances the world and reads
    /// Left/Right; `GameOver` freezes the run and waits for the replay key.
    pub(crate) state: GameState,
    /// What the HUD draws with (its font atlas and sign kit), loaded once in
    /// `init`. `None` until then — the HUD simply draws nothing.
    pub(crate) hud: Option<crate::hud::HudAssets>,
    /// The looping driving-music track, loaded once in `init` and started
    /// on the `Ready → Playing` transition. See [`Self::start_music`] for why it is
    /// started there and never restarted.
    music: Option<SoundHandle>,
    /// The impact one-shot, loaded once in `init` and played exactly once
    /// per ended run, from [`Self::game_over`].
    impact: Option<SoundHandle>,
    /// Seconds of the opening fade still to play. The title screen is fully black;
    /// starting a run sets this to [`config::HUD_FADE_SECONDS`] and it counts down
    /// on the fixed timestep, fading the black away to reveal the scene. Purely
    /// cosmetic — it never gates simulation, so determinism is unaffected.
    fade_remaining: f32,
    /// Seconds of driving elapsed in the **current run**, accumulated on the fixed
    /// timestep. Drives the difficulty ramp ([`Self::current_speed`]) and resets
    /// to zero on replay, so every run starts at the base speed.
    run_time: f32,
    /// Whether the floating-origin rebase shifted the world on the most recent
    /// step. Lets tests assert behaviour on the exact frames the world moved
    /// under the camera and the collision test.
    rebased_last_step: bool,
    /// The time of day ([`crate::daytime`]): the session's clock, advanced by
    /// driving time only, so it carries on across crashes and stands still on the
    /// title and game-over screens. Purely cosmetic: it never gates simulation.
    pub(crate) day: DayClock,
}

/// Whether a run that scored `score` is a **new best** against the session's
/// best before it, `previous_best`.
///
/// Only a run that beats an earlier run counts: the session's first run sets
/// the best trivially (there is nothing to beat), and a strip saying so after
/// every first crash would be noise. A tie is not a new best either.
pub(crate) fn beats_best(score: u64, previous_best: u64) -> bool {
    previous_best > 0 && score > previous_best
}

/// The demo's tiny game-state machine: drive until you crash, then replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GameState {
    /// The opening state: the world is built and framed but frozen, waiting for
    /// the player to start. The start key begins the run.
    Ready,
    /// Driving: the world scrolls, Left/Right steer, collisions end the run.
    Playing,
    /// Crashed: the world is frozen and the score reported; a replay key restarts.
    GameOver,
}

impl CarRunner {
    /// World-space `X` of a traffic lane's center.
    pub(crate) fn lane_x(lane: usize) -> f32 {
        // Center lanes about x=0: lane 0 → -LANE_WIDTH, center → 0, etc.
        (lane as f32 - (config::LANES as f32 - 1.0) / 2.0) * config::LANE_WIDTH
    }

    /// The player's current world position (its offset across the road along
    /// `X`, monotonic travel along `-Z`). A pure function of game state, so it
    /// matches the ECS transform and is used for the streaming focus, the crash
    /// test, and (via [`crate::render`]) the camera-locked terrain placement.
    pub(crate) fn player_position(&self) -> Vec3 {
        Vec3::new(self.car.offset, config::PLAYER_Y, -self.travel)
    }

    /// Create an unspawned game; [`init`](Game::init) populates the world.
    pub(crate) fn new() -> Self {
        Self {
            player: None,
            car: CarState::default(),
            travel: 0.0,
            distance: 0.0,
            best: 0.0,
            new_best: false,
            rng: Rng::new(config::SEED),
            pipeline: None,
            textured_pipeline: None,
            road_mesh: None,
            asphalt: None,
            guardrail_mesh: None,
            streetlight_mesh: None,
            streetlamp_mesh: None,
            hills_mesh: None,
            player_car: Model::default(),
            traffic_cars: Vec::new(),
            buildings: Vec::new(),
            chase: ChaseController::new(config::CHASE_DISTANCE, config::CHASE_HEIGHT)
                .with_look_at_height(config::CHASE_LOOK_AT_HEIGHT)
                .with_half_life(config::CHASE_HALF_LIFE),
            state: GameState::Ready,
            hud: None,
            music: None,
            impact: None,
            fade_remaining: 0.0,
            run_time: 0.0,
            rebased_last_step: false,
            day: DayClock::new(TimeOfDay::Cycle),
        }
    }

    /// The same game with the time of day cycling or held at one phase (the
    /// `--time-of-day` flag). A new game cycles.
    pub(crate) fn with_time_of_day(mut self, time_of_day: TimeOfDay) -> Self {
        self.day = DayClock::new(time_of_day);
        self
    }

    /// This frame's look: the sun or moon and sky, and how far the night lights
    /// are on.
    pub(crate) fn look(&self) -> Look {
        self.day.look()
    }

    /// The car's forward speed this frame, in world units per second.
    ///
    /// The run gets harder as it goes: the base [`config::SPEED`] is multiplied by
    /// [`config::SPEED_RAMP`] for every [`config::SPEED_RAMP_SECONDS`] survived.
    /// The growth is continuous rather than stepped, so the car accelerates
    /// smoothly instead of lurching every five seconds, while still hitting exactly
    /// `×1.1` at each interval boundary. Clamped to [`config::SPEED_MAX`] — see
    /// that constant for why the ceiling is a correctness requirement, not just
    /// a difficulty choice.
    pub(crate) fn current_speed(&self) -> f32 {
        let factor = config::SPEED_RAMP.powf(self.run_time / config::SPEED_RAMP_SECONDS);
        (config::SPEED * factor).min(config::SPEED_MAX)
    }

    /// How opaque the opening fade's black overlay should be this frame, `0.0`
    /// (fully revealed) to `1.0` (fully black).
    pub(crate) fn fade_alpha(&self) -> f32 {
        if config::HUD_FADE_SECONDS <= 0.0 {
            return 0.0;
        }
        (self.fade_remaining / config::HUD_FADE_SECONDS).clamp(0.0, 1.0)
    }

    /// The best score of the session so far, for the game-over banner.
    pub(crate) fn best_score(&self) -> u64 {
        self.best.max(0.0) as u64
    }

    /// The score derived from the current run's distance (1 point per world unit).
    pub(crate) fn score(&self) -> u64 {
        self.distance.max(0.0) as u64
    }

    /// The steering held this step: `-1` for `Left`, `1` for `Right`, `0` for
    /// neither or both. **Held**, not pressed: the car steers for as long as a
    /// key is down (via
    /// [`InputState::is_key_down`](stickshift_core::InputState::is_key_down)).
    fn steering(ctx: &EngineCtx) -> f32 {
        let input = ctx.input();
        let held = |key| if input.is_key_down(key) { 1.0 } else { 0.0 };
        held(Key::Right) - held(Key::Left)
    }

    /// The player car's footprint on the road this step.
    pub(crate) fn player_footprint(&self) -> Footprint {
        Footprint::at(
            self.player_position(),
            self.player_car.footprint,
            self.car.heading,
        )
    }

    /// Whether the player's car touches a traffic car of model `variant` at
    /// `at`, turned to `heading`: whether their footprints, each the size of its
    /// model and turned with its car, overlap ([`Footprint::overlaps`]).
    ///
    /// This is deliberately a *game* computation over entity transforms: it does
    /// **not** query the obstacles' physics bodies for contacts.
    pub(crate) fn hits(&self, at: Vec3, variant: usize, heading: f32) -> bool {
        let Some(model) = pick_model(&self.traffic_cars, variant) else {
            return false;
        };
        let traffic = Footprint::at(at, model.footprint, heading);
        self.player_footprint().overlaps(&traffic)
    }

    /// The player's car as traffic sees it ([`traffic::Body`]).
    pub(crate) fn player_body(&self) -> traffic::Body {
        let at = self.player_position();
        traffic::Body {
            at: Vec2::new(at.x, at.z),
            half: self.player_car.footprint,
            heading: self.car.heading,
            speed: self.current_speed(),
        }
    }

    /// Drive the traffic one step ([`traffic::drive`]), then carry each car's
    /// transform and physics body to where it went.
    fn drive_traffic(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let mut entities = Vec::new();
        let mut cars: Vec<Car> = ctx
            .world()
            .query::<(&TransformComponent, &TrafficVariant, &Driver)>()
            .iter()
            .filter_map(|(entity, (t, variant, driver))| {
                let half = pick_model(&self.traffic_cars, variant.0)?.footprint;
                entities.push(entity);
                let p = t.transform.position;
                Some(Car {
                    id: entities.len() - 1,
                    driver: driver.clone(),
                    body: traffic::Body {
                        at: Vec2::new(p.x, p.z),
                        half,
                        heading: driver.car.heading,
                        speed: driver.speed,
                    },
                })
            })
            .collect();
        traffic::drive(&mut cars, &self.player_body(), dt);

        let mut bodies = Vec::new();
        for car in cars {
            let entity = entities[car.id];
            let position = Vec3::new(car.body.at.x, config::PLAYER_Y, car.body.at.y);
            let Ok((t, driver, body)) = ctx.world_mut().query_one_mut::<(
                &mut TransformComponent,
                &mut Driver,
                Option<&PhysicsBodyComponent>,
            )>(entity) else {
                continue;
            };
            t.transform.position = position;
            t.transform.rotation = car.driver.car.rotation();
            *driver = car.driver;
            if let Some(body) = body {
                bodies.push((body.handle, position));
            }
        }
        let physics = ctx.scene_mut().physics_mut();
        for (handle, position) in bodies {
            physics.set_translation(handle, position);
        }
    }

    /// Spawn the player box at `position` and return its entity.
    fn spawn_player(scene: &mut Scene, position: Vec3) -> Entity {
        scene.world_mut().spawn((
            TransformComponent::from_position(position),
            RenderComponent::cube([0.9, 0.15, 0.1]),
            DynamicTag,
        ))
    }

    /// Start the looping music.
    ///
    /// # The policy: one loop, started once, never restarted
    ///
    /// Called from the `Ready → Playing` transition only — the first Space press —
    /// so the title screen is silent and the music comes up with the first metre of
    /// road. From there it **keeps playing for the rest of the session**: a crash
    /// does not stop it and a replay does not restart it. The alternative (stop on
    /// crash, restart on replay) was rejected because it cuts the track mid-phrase
    /// every time and restarts it from the top on every retry, which in an endless
    /// runner you retry constantly is far more noticeable than a bed that simply
    /// keeps going under the game-over banner.
    ///
    /// The practical consequence is that this must never be reached twice with the
    /// loop already running, or the player hears two copies of the track drifting
    /// apart. Two independent things prevent that: the demo only calls it on the
    /// `Ready → Playing` edge (and never returns to `Ready`), and the engine's audio
    /// layer has a single loop channel where re-asking for the sound already looping
    /// starts nothing. `audio.loop_starts()` counts the starts that really happened,
    /// which is what the test pins.
    fn start_music(&self, ctx: &mut EngineCtx) {
        if let Some(music) = self.music {
            ctx.audio().play_looping(music, config::MUSIC_VOLUME);
        }
    }

    /// End the run: play the impact, record the best score, report it, and enter
    /// `GameOver`.
    ///
    /// The world is left frozen (the crashed car stays put) until the player hits
    /// the replay key; the HUD shows the final score on the game-over screen.
    ///
    /// This is the run's single **edge** from live to ended, which is what makes it
    /// the right place for a one-shot: it is reached from the collision test at the
    /// end of a `Playing` step, and the very next `update` returns early on
    /// `GameOver` before that test runs again. So sitting in `GameOver` for a
    /// thousand frames plays the impact once, not a thousand times — a test pins
    /// that, because "trigger a sound from a state instead of from the transition
    /// into it" is the classic way to get a machine-gun sound effect.
    fn game_over(&mut self, ctx: &mut EngineCtx) {
        if let Some(impact) = self.impact {
            ctx.audio().play_once(impact, config::IMPACT_VOLUME);
        }
        self.new_best = beats_best(self.score(), self.best_score());
        self.best = self.best.max(self.distance);
        self.state = GameState::GameOver;
        println!(
            "GAME OVER — score {} — best {}. Press Space to replay.",
            self.score(),
            self.best as u64
        );
    }

    /// Start a fresh run (from `GameOver`): recenter the car, zero the score,
    /// clear the obstacles around the player so it doesn't instantly re-collide,
    /// and go back to `Playing`. The world keeps scrolling — `travel` is monotonic,
    /// so the scene's (private) spawn frontier stays valid and the road ahead is
    /// unbroken. Fully deterministic: no PRNG reseed, no wall-clock read.
    fn start_new_run(&mut self, ctx: &mut EngineCtx) {
        // Clear obstacles within a window around the player so the restart lane is
        // safe. Obstacles are the streamed entities with the `Obstacle` marker;
        // despawn removes the ECS entity and its rigid body atomically.
        let player_along = self.player_position().dot(ctx.scene().config().axis);
        let window = config::CLEAR_AHEAD;
        let victims: Vec<Entity> = ctx
            .world()
            .query::<(&TransformComponent, &Obstacle)>()
            .iter()
            .filter(|(_e, (t, _))| {
                let d = t.transform.position.dot(ctx.scene().config().axis);
                (d - player_along).abs() <= window
            })
            .map(|(e, _)| e)
            .collect();
        let scene = ctx.scene_mut();
        for e in victims {
            scene.despawn(e);
        }

        self.car = CarState::default();
        self.distance = 0.0;
        // A fresh run starts at the base speed again, and no traffic car is ever
        // faster than the player.
        self.run_time = 0.0;
        let speed = self.current_speed();
        for (_e, driver) in ctx.world_mut().query_mut::<&mut Driver>() {
            driver.speed = driver.speed.min(speed);
        }
        self.state = GameState::Playing;
        // Audio is deliberately untouched here: the music has been looping since the
        // first run started and keeps going across the crash and this replay, so
        // there is nothing to restart (and nothing to accidentally double). See
        // `start_music` for the policy.
        println!("replay — best {}. go!", self.best as u64);
    }

    /// Fill one streaming slot with a road tile and, on the obstacle cadence, an
    /// obstacle in a deterministically-chosen lane, plus its roadside scenery:
    /// buildings, guardrails and, on their own cadence, streetlights.
    ///
    /// Every entity is reported via
    /// [`SpawnCtx::spawned`](stickshift_scene::SpawnCtx::spawned) so the scene despawns
    /// it (and an obstacle's physics body) once it falls behind the player.
    fn spawn_slot(
        rng: &mut Rng,
        tile_depth: f32,
        player_speed: f32,
        priming: bool,
        cx: &mut stickshift_scene::SpawnCtx<'_>,
    ) {
        // Road tile: a wide, flat, dark box centered across all lanes at this slot.
        let road_z = cx.position.z;
        let road_width = config::LANES as f32 * config::LANE_WIDTH + config::LANE_WIDTH;
        let road = cx.world.spawn((
            TransformComponent::new(Transform {
                position: Vec3::new(0.0, -0.5, road_z),
                scale: Vec3::new(road_width, 0.4, tile_depth),
                ..Transform::identity()
            }),
            RenderComponent::cube([0.16, 0.16, 0.2]),
            StaticTag,
        ));
        cx.spawned(road);

        // Traffic cadence: not every slot, and never at slot 0 (right on the
        // player's start) so the very first frame is always survivable. A traffic
        // slot always draws its lane from the PRNG, so the lane sequence never
        // changes; then it spawns a car only by chance (moving traffic stays in
        // view long, so few spawn) and only where its lane has room. The road
        // primed in `init` gets a car at every traffic slot instead: that is
        // about as busy as the road settles to, so a session starts busy rather
        // than taking half a minute to fill up.
        if cx.slot != 0 && cx.slot.rem_euclid(config::OBSTACLE_EVERY) == 0 {
            let lane = rng.next_below(config::LANES as u32) as usize;
            let pos = Vec3::new(Self::lane_x(lane), config::PLAYER_Y, road_z);
            let room = cx
                .world
                .query::<(&TransformComponent, &Obstacle)>()
                .iter()
                .all(|(_, (t, _))| {
                    let p = t.transform.position;
                    (p.x - pos.x).abs() > config::LANE_WIDTH * 0.75
                        || (p.z - pos.z).abs() > config::TRAFFIC_SPAWN_GAP
                });
            if room && (priming || traffic::spawns_at(cx.slot)) {
                // Pick a traffic car variant for this obstacle deterministically
                // from its slot — independent of the lane PRNG, so the obstacle
                // world (and the smoke run) is unchanged by adding variety. Its
                // driver comes from the slot too.
                let variant = variant_for_slot(cx.slot, config::TRAFFIC_CAR_ASSETS.len());
                let driver = Driver::for_slot(cx.slot, lane, player_speed);

                // A physics body + box collider. The scene removes it with the
                // entity and shifts it on a rebase, and `drive_traffic` carries it
                // along with the car. It never drives anything; collision is the
                // game-side footprint test.
                let handle = cx.physics.create_static_body(Transform::from_position(pos));
                cx.physics.add_box_collider(handle, config::OBSTACLE_HALF);

                let obstacle = cx.world.spawn((
                    TransformComponent::from_position(pos),
                    Obstacle,
                    PhysicsBodyComponent::new(handle),
                    RenderComponent::cube([0.95, 0.8, 0.1]),
                    TrafficVariant(variant),
                    driver,
                    DynamicTag,
                ));
                cx.spawned(obstacle);
            }
        }

        // Roadside buildings: one on each side of the road at this slot, placed
        // by `roadside_building` (which the far city band uses too, so a building
        // drawn there before it streams in is drawn identically once it has).
        // Non-colliding decoration (no `Obstacle` marker, no physics body),
        // independent of the lane PRNG.
        for side in 0..2u64 {
            let building = roadside_building(cx.slot, side, road_z);
            let entity = cx.world.spawn((
                TransformComponent::new(building.transform),
                RenderComponent::cube([0.5, 0.5, 0.5]),
                BuildingVariant(building.prefab),
                WindowLight(building.windows),
                StreamSlot(cx.slot),
                StaticTag,
            ));
            cx.spawned(entity);
        }

        // Streetlights: along each road edge every `STREETLIGHT_EVERY` slots, the
        // two sides staggered by half that, standing on the deck outboard of the
        // guardrails with their arms over the road. The right-hand row stands as
        // its mesh is built; the left-hand row is turned half a turn so its arm
        // reaches the other way. Non-colliding decoration, placed by slot alone
        // (no lane PRNG), so the obstacle world is unchanged by it.
        for side in 0..2u64 {
            let stagger = if side == 0 {
                0
            } else {
                config::STREETLIGHT_EVERY / 2
            };
            if cx.slot.rem_euclid(config::STREETLIGHT_EVERY) != stagger {
                continue;
            }
            let sign = if side == 0 { -1.0 } else { 1.0 };
            let facing = if side == 0 {
                Quat::from_rotation_y(std::f32::consts::PI)
            } else {
                Quat::IDENTITY
            };
            let streetlight = cx.world.spawn((
                TransformComponent::new(Transform {
                    position: Vec3::new(
                        sign * config::STREETLIGHT_X,
                        config::GUARDRAIL_DECK_Y,
                        road_z,
                    ),
                    rotation: facing,
                    ..Transform::identity()
                }),
                RenderComponent::cube([0.35, 0.35, 0.37]),
                StreetlightTag,
                StaticTag,
            ));
            cx.spawned(streetlight);
        }

        // Guardrails: a rail + posts segment along each road edge at this
        // slot, sitting on the road deck. The shared mesh is one `spawn_interval`
        // long, so tile-to-tile segments abut seamlessly. Non-colliding decoration.
        for side in 0..2u64 {
            let sign = if side == 0 { -1.0 } else { 1.0 };
            let rail = cx.world.spawn((
                TransformComponent::from_position(Vec3::new(
                    sign * config::GUARDRAIL_X,
                    config::GUARDRAIL_DECK_Y,
                    road_z,
                )),
                RenderComponent::cube([0.6, 0.6, 0.6]),
                GuardrailTag,
                StaticTag,
            ));
            cx.spawned(rail);
        }
    }

    /// Test the player against every streamed obstacle; return `true` on a hit.
    ///
    /// An obstacle is any entity with the [`Obstacle`] marker (road tiles and
    /// buildings have none), so this reads their transforms and models and
    /// runs the game-side footprint test ([`Self::hits`]).
    fn hit_any_obstacle(&self, ctx: &EngineCtx) -> bool {
        ctx.world()
            .query::<(&TransformComponent, &Obstacle, &TrafficVariant, &Driver)>()
            .iter()
            .any(|(_e, (t, _, variant, driver))| {
                self.hits(t.transform.position, variant.0, driver.car.heading)
            })
    }
}

impl Game for CarRunner {
    fn init(&mut self, ctx: &mut EngineCtx) {
        // The scene is owned by the loop and created with the engine-default
        // `StreamingConfig` — which streams along `-Z`, exactly our travel axis.
        // Keep its axis, spacing and rebase threshold, and set only the reach:
        // the demo draws 3× further ahead than the default. We drive `stream` /
        // `maybe_rebase` against that scene; road tiles are sized to the scene's
        // own `spawn_interval` so they tile flush.
        let streaming = StreamingConfig {
            spawn_ahead: config::SPAWN_AHEAD,
            despawn_behind: config::DESPAWN_BEHIND,
            ..ctx.scene().config()
        };
        ctx.scene_mut().set_config(streaming);
        // ...and let the chase camera see that far (see `config::CAMERA_FAR`).
        ctx.camera_mut()
            .set_clip_planes(config::CAMERA_NEAR, config::CAMERA_FAR);

        let start = self.player_position();
        let scene = ctx.scene_mut();
        self.player = Some(Self::spawn_player(scene, start));

        // Sounds: decoded **here**, once, and referenced by handle from
        // then on — same discipline as the meshes below, and for the same reason:
        // decoding a 27-second track is not something that may happen anywhere near
        // a fixed update. Nothing is played yet. The music deliberately does not
        // start at launch; the demo opens on a frozen title prompt, and music under
        // a still image reads as a bug, so it starts when the player does (see
        // `start_music`).
        //
        // No error handling and no availability check on purpose: the engine's audio
        // layer never fails and never needs a device — headless, on CI, or under
        // `--smoke` these calls are silent no-ops that still hand back valid handles.
        let audio = ctx.audio();
        audio.set_master_volume(config::MASTER_VOLUME);
        self.music = Some(audio.load(asset_path(config::MUSIC_ASSET)));
        self.impact = Some(audio.load(asset_path(config::IMPACT_ASSET)));

        // The cars are **imported** through `stickshift-assets` from
        // committed CC0 `.glb` models (Quaternius, public domain): the player drives
        // `assets/sports_car.glb`; the traffic cars are `assets/{car,car2,police_car}.glb`.
        // `load_model` fits each model to the road (uniform scale + orientation +
        // resting height) and uploads its meshes once plus any base-color
        // textures. A car part with a texture draws on the **textured** pipeline;
        // an untextured part draws on the Phong pipeline with its packed
        // material color. The road tile is likewise a textured quad from
        // `assets/road.gltf`, drawn on the textured pipeline with the
        // asphalt texture.
        //
        // The guardrail segment mesh is sized to the scene's
        // `spawn_interval` so streamed segments abut seamlessly.
        let tile_depth = ctx.scene().config().spawn_interval;
        let renderer = ctx.renderer();

        // Untextured Phong pipeline (kept for any untextured car part / future use).
        self.pipeline =
            Some(renderer.create_pipeline(&PipelineDescriptor::new(PipelineKind::VertexColor)));

        // Textured pipeline (`[pos,normal,uv]`) for the asphalt road + the car
        // models (samples their base-color texture).
        self.textured_pipeline =
            Some(renderer.create_pipeline(&PipelineDescriptor::new(PipelineKind::Textured)));

        // Ask the engine for the session's opening sun: the summer afternoon a
        // session starts on (or the fixed time of day). The render pass pushes the
        // clock's sun again every frame, since the day moves; pushing it here too
        // means it is in effect before anything is drawn. The *choice* of hour is
        // game policy, which is why the looks live in `config` and the engine only
        // ever sees angles and colours.
        renderer.set_sun_sky(&self.look().sky);

        let mut cache = AssetCache::new();

        // Import the road tile once: the imported quad carries the tiling UVs and
        // is packed on the textured layout (its material has a base-color texture),
        // so `AssetCache::load` uploads it as a textured mesh. Its decoded asphalt
        // base-color PNG becomes the bound texture.
        let (road_mesh, asphalt) =
            load_textured_mesh(&mut cache, renderer, &asset_path(config::ROAD_ASSET));
        self.road_mesh = Some(road_mesh);
        self.asphalt = Some(asphalt);

        self.player_car = load_model(
            &mut cache,
            renderer,
            &asset_path(config::PLAYER_CAR_ASSET),
            fit_transform,
        );
        self.traffic_cars = config::TRAFFIC_CAR_ASSETS
            .iter()
            .map(|name| load_model(&mut cache, renderer, &asset_path(name), fit_transform))
            .collect();

        // Roadside building prefabs: imported + uploaded once each, fit to
        // a common footprint (heights preserved), base at the model origin so the
        // spawn transform drops each onto the ground plane below the road.
        self.buildings = config::BUILDING_ASSETS
            .iter()
            .map(|name| load_model(&mut cache, renderer, &asset_path(name), building_fit))
            .collect();

        // HUD: the committed SDF font atlas and the generated sign kit,
        // uploaded once so the HUD can draw every frame by handle.
        self.hud = Some(crate::hud::HudAssets::load(
            renderer,
            &asset_path(config::FONT_ASSET),
        ));

        // Guardrail segment mesh: built once (a rail + posts one
        // `spawn_interval` long) and streamed along both road edges.
        let (gr_vertices, gr_indices) = guardrail_geometry(tile_depth);
        self.guardrail_mesh = Some(renderer.create_mesh(&MeshData {
            vertices: &gr_vertices,
            indices: &gr_indices,
            layout: color_layout(),
        }));

        // Streetlight meshes: built once (a pole and arm, and a lamp head that
        // glows at night) and streamed along both road edges.
        let upload = |renderer: &mut dyn stickshift_core::Renderer,
                      (vertices, indices): Geometry| {
            renderer.create_mesh(&MeshData {
                vertices: &vertices,
                indices: &indices,
                layout: color_layout(),
            })
        };
        let (pole, lamp) = streetlight_geometry();
        self.streetlight_mesh = Some(upload(renderer, pole));
        self.streetlamp_mesh = Some(upload(renderer, lamp));

        // Ground terrain sheet: built once, drawn camera-locked — a level
        // valley floor under the road/buildings that climbs into hills on the flanks.
        let (terrain_vertices, terrain_indices) = terrain_geometry();
        self.hills_mesh = Some(renderer.create_mesh(&MeshData {
            vertices: &terrain_vertices,
            indices: &terrain_indices,
            layout: color_layout(),
        }));

        // Prime the road ahead so the first frame is not empty.
        let focus = self.player_position();
        let tile_depth = ctx.scene().config().spawn_interval;
        let speed = self.current_speed();
        let rng = &mut self.rng;
        ctx.scene_mut().stream(focus, |cx| {
            Self::spawn_slot(rng, tile_depth, speed, true, cx)
        });
    }

    fn update(&mut self, ctx: &mut EngineCtx, dt: f32) {
        // Ready: the scene is built and framed but nothing moves yet — the world
        // holds still behind the "press to start" prompt until the player commits.
        // Pressing the start key begins the run from this frame.
        if self.state == GameState::Ready {
            if ctx.input().is_key_just_pressed(Key::Space) {
                self.state = GameState::Playing;
                // Start the opening fade: the black title screen dissolves into
                // the running game over the next fraction of a second.
                self.fade_remaining = config::HUD_FADE_SECONDS;
                // ...and bring the music up with it. This transition is
                // the only place it starts: the title screen stays silent.
                self.start_music(ctx);
            }
            let player_pos = self.player_position();
            self.chase
                .follow(ctx.camera_mut(), player_pos, config::FORWARD, dt);
            return;
        }

        // Game over: the world is frozen; wait for the replay key, keep the camera
        // framing the crashed car, and do nothing else.
        if self.state == GameState::GameOver {
            if ctx.input().is_key_just_pressed(Key::Space) {
                self.start_new_run(ctx);
            }
            let player_pos = self.player_position();
            self.chase
                .follow(ctx.camera_mut(), player_pos, config::FORWARD, dt);
            return;
        }

        // Retire the opening fade on the fixed timestep, so it takes the same
        // wall-clock time regardless of framerate (and stays deterministic).
        self.fade_remaining = (self.fade_remaining - dt).max(0.0);

        // Advance the car one fixed step. `dt` is always `FIXED_DT`, so the
        // simulation is framerate-independent — no wall-clock is read.
        // The run's speed ramps with time survived, so advance the run clock
        // first and move at this frame's speed.
        self.run_time += dt;
        // The time of day moves with driving time only, so it stands still while
        // the run is frozen and carries on across a crash and a replay.
        self.day.advance(dt);
        // Playing: Left/Right steer the car (a kinematic bicycle model, game
        // code, no physics solver), and it goes as far down the road as its
        // heading allows. `travel` (world position) and `distance` (score)
        // advance together; only `distance` rewinds on a crash.
        let speed = self.current_speed();
        let steer = Self::steering(ctx);
        let step = self.car.step(steer, speed, self.player_car.footprint, dt);
        self.travel += step.progress;
        self.distance += step.progress;

        // Streaming cadence: rebase FIRST (between physics steps), against the
        // focus. A rebase shifts every streamed transform back toward the origin;
        // the player is kinematic and rebuilt from `travel`, so we fold the same
        // shift into `travel` to stay aligned with the shifted world.
        let axis = ctx.scene().config().axis;
        let offset = ctx.scene_mut().maybe_rebase(self.player_position());
        self.rebased_last_step = offset != Vec3::ZERO;
        if offset != Vec3::ZERO {
            // `travel` is measured along +axis from the origin; shifting the world
            // by `offset` moves the player's along-axis coordinate by offset·axis.
            self.travel += offset.dot(axis);

            // Carry the camera through the same coordinate change. A rebase moves
            // every transform at once; the camera holds world coordinates too, so
            // it has to move with them or it is suddenly pointing a whole
            // `rebase_threshold` away.
            //
            // Translating by `offset` (rather than re-deriving the pose from the
            // car) is deliberate: the smoothed follow always trails its desired
            // pose by a little, and snapping to the desired pose would erase that
            // lag in one frame — a small but visible jolt. Shifting preserves the
            // lag exactly, so the rebase is *invisible*.
            let camera = ctx.camera_mut();
            let position = camera.position() + offset;
            let target = camera.target() + offset;
            camera.set_position(position);
            camera.set_target(target);
        }

        // Place the player's transform kinematically where the car is and turn
        // it with the car's heading, now consistent with any rebase this step.
        let player_pos = self.player_position();
        if let Some(p) = self.player {
            if let Ok(mut t) = ctx.world_mut().get::<&mut TransformComponent>(p) {
                t.transform.position = player_pos;
                t.transform.rotation = self.car.rotation();
            }
        }

        // Follow the car with the chase camera: trail it from behind and
        // above along the travel axis, looking at it. The engine pushes the
        // camera's view-projection across the render seam before `render`, so the
        // car stays framed. Done in `update` (post-rebase) so the camera tracks
        // the same shifted world the draws use.
        //
        // No rebase special case is needed here. A rebase teleports every transform
        // (including the car) by up to a whole `rebase_threshold`, and the smoothed
        // follow only closes a fraction of a gap per step, so chasing the car across
        // that jump would send the camera hurtling through the world for half a
        // second. But the camera was already carried through the same coordinate
        // change above, so the follow sees no jump and ordinary smoothing applies.
        self.chase
            .follow(ctx.camera_mut(), player_pos, config::FORWARD, dt);

        // Then stream ahead / despawn behind, with the player as the focus.
        let tile_depth = ctx.scene().config().spawn_interval;
        let rng = &mut self.rng;
        ctx.scene_mut().stream(player_pos, |cx| {
            Self::spawn_slot(rng, tile_depth, speed, false, cx)
        });

        // Collision → game over (freeze the run; the player replays with Space).
        // The test runs after the player moves and before traffic does, so a
        // crash is always the player driving into traffic: traffic never moves
        // into the player ([`crate::traffic`]).
        //
        // Nothing follows: the score needs no stdout milestone, because
        // the HUD draws it live on screen every frame.
        if self.hit_any_obstacle(ctx) {
            self.game_over(ctx);
            return;
        }

        // Then the traffic drives.
        self.drive_traffic(ctx, dt);
    }

    fn render(&mut self, ctx: &mut EngineCtx) {
        self.render_frame(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{pick_model, Glow};
    use crate::autopilot::Autopilot;
    use crate::city::FarBuilding;
    use crate::daytime::Phase;
    use crate::lighting::far_fade;
    use crate::traffic::Lamps;
    use crate::vehicle::Side;
    use std::collections::HashMap;
    use stickshift_core::headless::Headless;
    use stickshift_render_api::{Light, LightKind, RecordedDraw, MAX_LIGHTS};

    /// Boot a game and tap the start key, leaving it in [`GameState::Playing`] —
    /// the state the gameplay tests below exercise. The demo opens frozen on its
    /// title prompt, so every test that drives the world starts here,
    /// mirroring what a player does.
    fn started() -> (CarRunner, Headless) {
        let mut game = CarRunner::new();
        let mut h = Headless::new();
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(
            game.state,
            GameState::Playing,
            "the start key begins the run"
        );
        (game, h)
    }

    #[test]
    fn only_beating_an_earlier_run_is_a_new_best() {
        assert!(
            !beats_best(120, 0),
            "the session's first run has nothing to beat"
        );
        assert!(!beats_best(0, 0));
        assert!(beats_best(121, 120), "beating the best is a new best");
        assert!(!beats_best(120, 120), "a tie is not");
        assert!(!beats_best(80, 120), "falling short is not");
    }

    #[test]
    fn a_crash_records_whether_the_run_beat_the_best() {
        // Two runs of the deterministic centre runner: the first can never be a
        // new best, the second is one exactly when it outscored the first.
        let (mut game, mut h) = started();
        let crash = |game: &mut CarRunner, h: &mut Headless| {
            for _ in 0..3000 {
                h.run(game, 1);
                if game.state == GameState::GameOver {
                    return game.score();
                }
            }
            panic!("the centre runner never crashed");
        };
        let first = crash(&mut game, &mut h);
        assert!(!game.new_best, "the first run is not a new best");

        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing, "replayed");
        let second = crash(&mut game, &mut h);
        assert_eq!(
            game.new_best,
            first > 0 && second > first,
            "the second run ({second}) against the first ({first})",
        );
        assert_eq!(game.best_score(), first.max(second));
    }

    #[test]
    fn init_spawns_player_and_streams_road() {
        let mut game = CarRunner::new();
        let harness = stickshift_core::headless::run(&mut game, 0);
        assert!(game.player.is_some(), "player spawned in init");
        // Streaming primed some road/obstacles ahead.
        assert!(
            harness.scene().streamed_count() > 0,
            "init primed streamed content ahead of the player"
        );
    }

    #[test]
    fn init_streams_the_full_draw_distance_and_the_camera_sees_it() {
        let mut game = CarRunner::new();
        let harness = stickshift_core::headless::run(&mut game, 0);
        let scene = harness.scene();
        assert_eq!(scene.config().spawn_ahead, config::SPAWN_AHEAD);
        assert_eq!(scene.config().despawn_behind, config::DESPAWN_BEHIND);
        // Spacing is untouched, so traffic per unit of road is unchanged.
        assert_eq!(
            scene.config().spawn_interval,
            StreamingConfig::default().spawn_interval
        );

        // The primed world reaches the spawn edge.
        let axis = scene.config().axis;
        let player = game.player_position().dot(axis);
        let farthest = scene
            .world()
            .query::<&TransformComponent>()
            .iter()
            .map(|(_, t)| t.transform.position.dot(axis) - player)
            .fold(f32::MIN, f32::max);
        assert!(
            farthest > config::SPAWN_AHEAD - scene.config().spawn_interval,
            "streamed content reaches only {farthest} ahead"
        );

        // The camera was given the demo's clip range (whose layering against the
        // spawn edge, the far city band and the terrain `config.rs` checks at
        // compile time).
        assert_eq!(
            harness.camera().clip_planes(),
            (config::CAMERA_NEAR, config::CAMERA_FAR)
        );
    }

    /// Boot a game held at `phase` and tap the start key, leaving it
    /// [`GameState::Playing`] under that phase's look.
    fn started_at(phase: Phase) -> (CarRunner, Headless) {
        let mut game = CarRunner::new().with_time_of_day(TimeOfDay::Fixed(phase));
        let mut h = Headless::new();
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        (game, h)
    }

    /// The draws the next frame records.
    fn next_frame_draws(game: &mut CarRunner, h: &mut Headless) -> Vec<RecordedDraw> {
        let before = h.renderer().draw_count();
        h.run(game, 1);
        h.renderer().draws()[before..].to_vec()
    }

    #[test]
    fn a_session_opens_on_a_summer_afternoon_sun() {
        // the demo's time of day is a *demo* decision pushed through the
        // seam, so it is assertable headlessly — no GPU, no pixels.
        let mut game = CarRunner::new();
        let harness = stickshift_core::headless::run(&mut game, 0);
        let sun = harness
            .renderer()
            .sun_sky()
            .expect("init pushes the demo's sun across the seam");

        assert_eq!(
            sun,
            config::AFTERNOON.sky,
            "a session opens in the afternoon"
        );
        // A summer 4pm sun: 30-35 degrees up, from the west (270 +/- ~20).
        assert!((30.0..=35.0).contains(&sun.sun_elevation_deg));
        assert!((250.0..=290.0).contains(&sun.sun_azimuth_deg));
        // Warm, but only slightly — not an orange golden-hour sun.
        assert!(
            sun.sun_color[2] < sun.sun_color[0],
            "warm: less blue than red"
        );
        assert!(sun.sun_color[2] > 0.8, "still nearly white at 4pm");
        // Sky fill stays fill; the direct sun dominates.
        assert!(sun.sky_fill < sun.sun_intensity * 0.35);

        // And the derived light: arriving from the west and above means it travels
        // eastward (+X) and downward (-Y) — off the car's left flank as it drives
        // north along FORWARD (-Z).
        let d = sun.direction();
        assert!(
            d.x > 0.0,
            "light travels eastward, so the sun is in the west"
        );
        assert!(
            d.y < 0.0,
            "light travels downward, so the sun is above the horizon"
        );
    }

    #[test]
    fn every_frame_pushes_the_clocks_sun() {
        // The day moves, so the sun is pushed every frame, not once: whatever the
        // renderer holds after a frame is the look the clock was at for it.
        let (mut game, mut h) = started();
        for _ in 0..5 {
            h.run(&mut game, 1);
            assert_eq!(h.renderer().sun_sky(), Some(game.look().sky));
        }
        let (mut game, mut h) = started_at(Phase::Night);
        h.run(&mut game, 1);
        assert_eq!(h.renderer().sun_sky(), Some(config::NIGHT.sky));
    }

    #[test]
    fn the_day_moves_only_while_driving_and_carries_across_a_crash() {
        // The title screen holds the opening look.
        let mut game = CarRunner::new();
        let mut h = Headless::new();
        let opening = game.day.seconds();
        h.run(&mut game, 30);
        assert_eq!(
            game.day.seconds(),
            opening,
            "the title screen holds the time"
        );

        // A run moves the day on by exactly its driving time...
        let (mut game, mut h) = drive_to_game_over();
        let at_crash = game.day.seconds();
        // (Two f32 sums of the same steps, one starting from the opening time,
        // round apart a little over a long run: allow a thousandth of it.)
        assert!(
            (at_crash - opening - game.run_time).abs() < 1e-3 * game.run_time.max(1.0),
            "the day moved {} s over a {} s run",
            at_crash - opening,
            game.run_time
        );

        // ...stands still under the game-over banner...
        h.run(&mut game, 300);
        assert_eq!(
            game.day.seconds(),
            at_crash,
            "the game-over screen holds the time"
        );

        // ...and carries on from there on a replay, rather than starting over.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        h.run(&mut game, 30);
        assert!(
            game.day.seconds() > at_crash,
            "the replay carried the day on from the crash"
        );
        assert!(
            game.run_time < game.day.seconds() - opening,
            "the run clock restarted; the day did not"
        );
    }

    #[test]
    fn every_car_has_headlamps_and_tail_lights_and_the_buildings_have_windows() {
        // The glowing parts are picked out by their material names, so this pins
        // the committed models' names to what `config::GLOW_MATERIALS` expects.
        let mut game = CarRunner::new();
        let _h = stickshift_core::headless::run(&mut game, 0);

        // The sports car's headlamp material also covers its reverse lights at the
        // back, which would read as white tail lights from the chase camera, so
        // that part stays unlit; its front lamps still place its headlight beams.
        assert_eq!(game.player_car.parts_glowing_as(Glow::Headlamp).count(), 0);
        for (name, car) in config::TRAFFIC_CAR_ASSETS.iter().zip(&game.traffic_cars) {
            assert!(
                car.parts_glowing_as(Glow::Headlamp).count() > 0,
                "{name} headlamps"
            );
        }

        let cars = std::iter::once((&config::PLAYER_CAR_ASSET, &game.player_car))
            .chain(config::TRAFFIC_CAR_ASSETS.iter().zip(&game.traffic_cars));
        for (name, car) in cars {
            assert!(
                car.parts_glowing_as(Glow::TailLight).count() > 0,
                "{name} tail lights"
            );
            // Two lamps, left and right of centre, at the front (`-Z`) of the car.
            let [left, right] = car.headlamps[..] else {
                panic!("{name} has {} headlamps, not two", car.headlamps.len());
            };
            assert!(left.x < 0.0 && right.x > 0.0, "{name}: {left} and {right}");
            for lamp in [left, right] {
                assert!(
                    lamp.z < -config::CAR_LEN * 0.3,
                    "{name}: lamp {lamp} is at the front"
                );
            }
        }

        for (name, building) in config::BUILDING_ASSETS.iter().zip(&game.buildings) {
            let windows = building.parts_glowing_as(Glow::Window).count();
            if *name == "low_a.glb" {
                assert_eq!(windows, 0, "{name} is a windowless block");
            } else {
                assert!(windows > 0, "{name} has windows");
            }
        }
    }

    #[test]
    fn nothing_is_despawned_while_its_light_or_shadow_can_still_reach_the_view() {
        // Where the bottom edge of the view meets a plane at height `y`, measured
        // behind the player: anything lit or shaded on that plane ahead of there
        // is on screen.
        let (mut game, mut h) = started();
        h.run(&mut game, 60);
        let camera = h.camera();
        let half = camera.fov_y() / 2.0;
        let edge = [half, -half]
            .map(|a| Quat::from_axis_angle(camera.right(), a) * camera.forward())
            .into_iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("two edges");
        let eye = camera.position();
        let player = game.player_position();
        let visible_from = |y: f32| (eye + edge * ((y - eye.y) / edge.y)).z - player.z;
        let deck = config::GUARDRAIL_DECK_Y;

        // A traffic car lights the deck out to its beam's reach ahead of its
        // lamps, which are at most half a car ahead of its centre.
        let beam = config::TRAFFIC_BEAM_RANGE + config::CAR_LEN / 2.0;

        // A building's shadow reaches forward over a plane by its height above
        // that plane, over the tangent of the light's elevation, times how much of
        // the light comes from behind. The tallest building, at the worst moment
        // of the day while the light is up:
        let tallest = config::BUILDING_ASSETS
            .iter()
            .map(|name| {
                let scene = stickshift_assets::import_gltf(asset_path(name)).expect(name);
                let (min, max) = crate::assets::scene_bounds(&scene);
                (max.y - min.y) * crate::assets::building_fit(&scene).scale.y
            })
            .fold(0.0, f32::max);
        let worst_reach_per_height = (0..config::DAY_CYCLE_SECONDS as u32)
            .map(|s| crate::daytime::look_at(s as f32).sky)
            .filter(|sky| sky.sun_intensity >= 0.05 && sky.toward_sun().y > 0.0)
            .map(|sky| sky.toward_sun().z.max(0.0) / sky.toward_sun().y)
            .fold(0.0, f32::max);
        let top = config::GROUND_Y + tallest;
        let deck_shadow = (top - deck) * worst_reach_per_height;
        let ground_shadow = tallest * worst_reach_per_height;

        let needed = (visible_from(deck) + beam.max(deck_shadow))
            .max(visible_from(config::GROUND_Y) + ground_shadow);
        println!(
            "visible from {:.1} behind; beam {beam:.1}; shadow {deck_shadow:.1} on the deck, \
             {ground_shadow:.1} on the ground; needed {needed:.1}",
            visible_from(deck)
        );
        assert!(
            config::DESPAWN_BEHIND >= needed,
            "entities despawn {} behind the car, but a light or shadow from {needed:.1} behind \
             still reaches the view",
            config::DESPAWN_BEHIND
        );
    }

    /// The furthest slot the stream has spawned buildings for.
    fn streamed_edge(h: &Headless) -> i64 {
        h.world()
            .query::<(&StreamSlot, &BuildingVariant)>()
            .iter()
            .map(|(_, (slot, _))| slot.0)
            .max()
            .expect("the stream has spawned buildings")
    }

    #[test]
    fn the_far_city_hands_each_building_over_exactly_as_it_streams_in() {
        // Until a slot streams in, the far band draws its buildings; once it has,
        // its entities do. They must be the same buildings in the same places, or
        // the hand-over shows. Driven through a floating-origin rebase, which moves
        // the world under both: band placements recorded before it are dropped,
        // and those recorded after it must still line up.
        let (mut game, mut h) = started();
        let mut awaiting: Vec<FarBuilding> = Vec::new();
        let (mut handed_over, mut after_rebase, mut rebases) = (0, 0, 0);
        // Drive until well past the first rebase (replaying after each crash).
        for _ in 0..20_000 {
            if rebases > 0 && after_rebase >= 40 {
                break;
            }
            if game.state == GameState::GameOver {
                h.input_mut().press_key(Key::Space);
                h.run(&mut game, 1);
                h.input_mut().release_key(Key::Space);
            }
            h.run(&mut game, 1);
            if game.rebased_last_step {
                rebases += 1;
                awaiting.clear();
            }

            // Every building awaiting hand-over whose slot has now streamed in.
            let edge = streamed_edge(&h);
            for far in awaiting.iter().filter(|far| far.slot <= edge) {
                let b = far.building;
                let side_left = b.transform.position.x < 0.0;
                let (t, prefab, windows) = h
                    .world()
                    .query::<(
                        &TransformComponent,
                        &StreamSlot,
                        &BuildingVariant,
                        &WindowLight,
                    )>()
                    .iter()
                    .find(|(_, (t, slot, _, _))| {
                        slot.0 == far.slot && (t.transform.position.x < 0.0) == side_left
                    })
                    .map(|(_, (t, _, prefab, windows))| (t.transform, prefab.0, windows.0))
                    .expect("the streamed building for a slot the band drew");
                assert!(
                    (t.position - b.transform.position).length() < 1e-3,
                    "slot {}: the band drew it at {}, the stream placed it at {}",
                    far.slot,
                    b.transform.position,
                    t.position
                );
                assert!(t.rotation.abs_diff_eq(b.transform.rotation, 1e-6));
                assert_eq!(t.scale, b.transform.scale, "drawn at full height by both");
                assert_eq!((prefab, windows), (b.prefab, b.windows));
                handed_over += 1;
                after_rebase += u32::from(rebases > 0);
            }
            awaiting.retain(|far| far.slot > edge);

            // The band's buildings in the next slot to stream, at full height.
            let band = game.far_city(h.world(), h.scene().config());
            awaiting.extend(band.iter().filter(|far| far.slot == edge + 1));
        }
        assert!(rebases > 0, "the drive crossed a floating-origin rebase");
        assert!(
            after_rebase >= 40,
            "only {after_rebase} hand-overs checked after the rebase"
        );
        assert!(handed_over > 100, "only {handed_over} hand-overs checked");
    }

    #[test]
    fn no_building_ever_appears_at_full_height() {
        // What made tall buildings pop in: one appearing out of nothing. Every
        // building drawn, streamed or in the far band, must either have been
        // drawn the frame before or come in barely risen, at the band's far end.
        let (mut game, mut h) = started();
        let drawn = |game: &CarRunner, h: &Headless| {
            let mut buildings: Vec<((i64, bool), f32)> = h
                .world()
                .query::<(&TransformComponent, &StreamSlot, &BuildingVariant)>()
                .iter()
                .map(|(_, (t, slot, _))| ((slot.0, t.transform.position.x < 0.0), 1.0))
                .collect();
            buildings.extend(
                game.far_city(h.world(), h.scene().config())
                    .iter()
                    .map(|far| {
                        let t = far.building.transform;
                        ((far.slot, t.position.x < 0.0), t.scale.y)
                    }),
            );
            buildings
        };
        let mut before = drawn(&game, &h);
        let mut arrivals = 0;
        for _ in 0..1500 {
            if game.state == GameState::GameOver {
                h.input_mut().press_key(Key::Space);
                h.run(&mut game, 1);
                h.input_mut().release_key(Key::Space);
            }
            h.run(&mut game, 1);
            let now = drawn(&game, &h);
            for (building, height) in &now {
                if !before.iter().any(|(seen, _)| seen == building) {
                    assert!(
                        *height < 0.05,
                        "building {building:?} appeared at {:.0}% of its height",
                        height * 100.0
                    );
                    arrivals += 1;
                }
            }
            before = now;
        }
        assert!(arrivals > 50, "only {arrivals} buildings came into view");
    }

    #[test]
    fn the_far_city_reaches_from_the_streamed_edge_and_rises_at_its_far_end() {
        let (mut game, mut h) = started();
        h.run(&mut game, 30);
        let config = h.scene().config();
        let band = game.far_city(h.world(), config);
        let edge = streamed_edge(&h);
        let player = game.player_position();
        let ahead = |far: &FarBuilding| player.z - far.building.transform.position.z;

        // It starts at the slot after the streamed edge, with no slot both
        // streamed and in the band, and reaches out to its reach.
        assert_eq!(band.first().map(|far| far.slot), Some(edge + 1));
        assert!(band.iter().all(|far| far.slot > edge));
        let furthest = band.iter().map(ahead).fold(0.0, f32::max);
        assert!(furthest <= config::FAR_CITY_AHEAD);
        assert!(furthest > config::FAR_CITY_AHEAD - 2.0 * config.spawn_interval);

        // Full height near the edge; lower and lower over the last stretch.
        for pair in band.windows(2) {
            assert!(pair[1].building.transform.scale.y <= pair[0].building.transform.scale.y);
        }
        for far in &band {
            let height = far.building.transform.scale.y;
            if ahead(far) < config::FAR_CITY_AHEAD - config::FAR_CITY_RISE {
                assert_eq!(height, 1.0, "full height at {}", ahead(far));
            }
        }
        let last = band.last().expect("a band").building.transform.scale.y;
        assert!(
            last < 0.1,
            "the furthest buildings have barely risen: {last}"
        );

        // The Graphics menu's draw distance scales the streaming reach; the band's
        // reach scales with it.
        let half = StreamingConfig {
            spawn_ahead: config.spawn_ahead / 2.0,
            ..config
        };
        let near = game.far_city(h.world(), half);
        assert!(!near.is_empty());
        assert!(near
            .iter()
            .all(|far| ahead(far) <= config::FAR_CITY_AHEAD / 2.0));
    }

    #[test]
    fn streetlights_stand_on_both_edges_alternating_every_twelve_units() {
        let mut game = CarRunner::new();
        let h = stickshift_core::headless::run(&mut game, 0);
        let mut poles: Vec<Transform> = h
            .world()
            .query::<(&TransformComponent, &StreetlightTag)>()
            .iter()
            .map(|(_, (t, _))| t.transform)
            .collect();
        assert!(poles.len() >= 10, "{} streetlights streamed", poles.len());
        poles.sort_by(|a, b| a.position.z.total_cmp(&b.position.z));

        let spacing = h.scene().config().spawn_interval * (config::STREETLIGHT_EVERY / 2) as f32;
        for pair in poles.windows(2) {
            let (a, b) = (pair[0].position, pair[1].position);
            assert!((b.z - a.z - spacing).abs() < 1e-3, "poles {a} and {b}");
            assert!(a.x.signum() != b.x.signum(), "the sides alternate");
        }
        let lamp = crate::scenery::streetlamp_position();
        for pole in &poles {
            assert_eq!(pole.position.x.abs(), config::STREETLIGHT_X);
            assert_eq!(pole.position.y, config::GUARDRAIL_DECK_Y, "on the deck");
            // The lamp hangs over the outer lane, inboard of its pole.
            let at = pole.to_matrix().transform_point3(lamp);
            assert!(
                at.x.abs() > config::LANE_WIDTH && at.x.abs() < config::STREETLIGHT_X,
                "lamp at {at} for a pole at {}",
                pole.position
            );
        }
    }

    #[test]
    fn night_lights_the_road_and_day_does_not() {
        let (mut game, mut h) = started_at(Phase::Night);
        h.run(&mut game, 30);
        let lights = h.renderer().lights().to_vec();
        assert!(
            lights.len() <= MAX_LIGHTS,
            "{} lights is over the frame budget",
            lights.len()
        );
        assert!(
            lights.iter().all(Light::is_valid),
            "every light is one the backend draws"
        );

        // The player's own headlights come first: at the front of the car, aimed
        // ahead along the road and a little down.
        let player = game.player_position();
        for light in &lights[..2] {
            let LightKind::Spot { direction, .. } = light.kind else {
                panic!("a headlight is a spot light: {light:?}");
            };
            assert!(
                direction.z < 0.0 && direction.y < 0.0,
                "aimed ahead and down"
            );
            let offset = light.position - player;
            assert!(
                offset.z < 0.0 && offset.x.abs() < 1.5,
                "at the car's front: {offset}"
            );
        }

        // Then the streetlights, shining straight down, and traffic headlights.
        let downward = lights
            .iter()
            .filter(
                |l| matches!(l.kind, LightKind::Spot { direction, .. } if direction == Vec3::NEG_Y),
            )
            .count();
        assert!(downward >= 8, "{downward} streetlights lit");

        // And a beam from between the lamps of every traffic car out to where the
        // far fade ends: no car is left dark for being outside a counted few.
        let unfaded: Vec<Vec3> = traffic_beams(&game, &h)
            .into_iter()
            .map(|(_, at)| at)
            .filter(|at| far_fade(player, *at, config::TRAFFIC_BEAM_RANGE) > 0.0)
            .collect();
        assert_eq!(
            lights.len() - 2 - downward,
            unfaded.len(),
            "one beam each for every traffic car short of the fade's end"
        );
        for at in &unfaded {
            assert!(
                lights.iter().any(|l| l.position == *at),
                "the traffic car whose lamps are at {at} has its beam"
            );
        }

        let (mut game, mut h) = started_at(Phase::Noon);
        h.run(&mut game, 30);
        assert!(h.renderer().lights().is_empty(), "no lights by day");
    }

    /// Take the wheel for the coming frame: hold the key `pilot` steers with,
    /// and tap Space if the run has ended, so a test can drive on through any
    /// crash. Everything goes through the game's own input.
    fn take_the_wheel(game: &CarRunner, h: &mut Headless, pilot: &mut Autopilot) {
        let steer = pilot.steer(game, h.world());
        let input = h.input_mut();
        for (key, held) in [(Key::Left, steer < 0.0), (Key::Right, steer > 0.0)] {
            if held {
                input.press_key(key);
            } else {
                input.release_key(key);
            }
        }
        input.release_key(Key::Space);
        if game.state == GameState::GameOver {
            input.press_key(Key::Space);
        }
    }

    /// Each traffic car with headlamps, and where its beam starts: between its
    /// lamps.
    fn traffic_beams(game: &CarRunner, h: &Headless) -> Vec<(Entity, Vec3)> {
        h.world()
            .query::<(&TransformComponent, &Obstacle, &TrafficVariant)>()
            .iter()
            .filter_map(|(entity, (t, _, variant))| {
                let model = pick_model(&game.traffic_cars, variant.0)?;
                let lamps = &model.headlamps;
                (!lamps.is_empty()).then(|| {
                    let centre = lamps.iter().sum::<Vec3>() / lamps.len() as f32;
                    (entity, t.transform.position + t.transform.rotation * centre)
                })
            })
            .collect()
    }

    #[test]
    fn no_traffic_beam_ever_switches_on_at_strength() {
        // A traffic car's beam comes up through the far fade as the car approaches
        // and changes only a little from one frame to the next: it never switches
        // on in view, as it would if beams were capped at the nearest few cars.
        let (mut game, mut h) = started_at(Phase::Night);
        let full = config::TRAFFIC_BEAM_INTENSITY;
        // Each traffic car's beam strength in the frame just drawn (0 if unlit).
        let beams = |game: &CarRunner, h: &Headless| -> HashMap<Entity, f32> {
            let lights = h.renderer().lights();
            traffic_beams(game, h)
                .into_iter()
                .map(|(car, at)| {
                    let beam = lights.iter().find(|l| l.position == at);
                    (car, beam.map_or(0.0, |l| l.intensity))
                })
                .collect()
        };
        let mut last = beams(&game, &h);
        let (mut came_up, mut most) = (0, 0);
        let mut pilot = Autopilot::new();
        for frame in 1..=1800 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            let now = beams(&game, &h);
            for (car, &intensity) in &now {
                // A car that has just streamed in starts out dark.
                let before = last.get(car).copied().unwrap_or(0.0);
                assert!(
                    (intensity - before).abs() < 0.1 * full,
                    "frame {frame}: a traffic beam went from {before:.1} to {intensity:.1}"
                );
                if before == 0.0 && intensity > 0.0 {
                    came_up += 1;
                }
            }
            most = most.max(now.values().filter(|&&i| i > 0.0).count());
            last = now;
        }
        assert!(came_up > 0, "some traffic beams came up during the drive");
        println!("{came_up} traffic beams came up; at most {most} lit at once");
    }

    /// Drive `frames` frames from a fresh start with the autopilot, replaying
    /// after any crash, and call `each` after every frame.
    fn drive_with(frames: u32, mut each: impl FnMut(&CarRunner, &Headless)) {
        let (mut game, mut h) = started();
        let mut pilot = Autopilot::new();
        for _ in 0..frames {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            each(&game, &h);
        }
    }

    /// Every traffic car: its entity, where it stands, its model and its driver.
    fn traffic(h: &Headless) -> Vec<(Entity, Vec3, usize, Driver)> {
        h.world()
            .query::<(&TransformComponent, &TrafficVariant, &Driver)>()
            .iter()
            .map(|(e, (t, variant, driver))| (e, t.transform.position, variant.0, driver.clone()))
            .collect()
    }

    #[test]
    fn traffic_drives_at_speeds_of_its_own_and_never_faster_than_the_player() {
        let mut widest = 0.0f32;
        let mut last: HashMap<Entity, f32> = HashMap::new();
        let mut moved = 0;
        drive_with(3600, |game, h| {
            if game.state != GameState::Playing {
                return;
            }
            let speed = game.current_speed();
            let cars = traffic(h);
            for (entity, at, _, driver) in &cars {
                assert!(
                    driver.speed <= speed + 1e-4,
                    "a car drove at {} with the player at {speed}",
                    driver.speed
                );
                if last.get(entity).is_some_and(|&z| at.z < z) {
                    moved += 1;
                }
            }
            if let (Some(slow), Some(fast)) = (
                cars.iter().map(|c| c.3.speed).reduce(f32::min),
                cars.iter().map(|c| c.3.speed).reduce(f32::max),
            ) {
                widest = widest.max((fast - slow) / speed);
            }
            last = cars.iter().map(|(e, at, ..)| (*e, at.z)).collect();
        });
        assert!(moved > 0, "traffic drives down the road");
        assert!(widest > 0.25, "speeds spread over {widest} of the player's");
    }

    #[test]
    fn traffic_never_moves_into_the_player_or_another_car() {
        // The crash test runs after the player moves and before traffic does, so
        // after every step of a run still going, no traffic car touches the
        // player, and none ever touches another.
        let (mut crashes, mut was) = (0, GameState::Playing);
        drive_with(20_000, |game, h| {
            let footprints: Vec<Footprint> = traffic(h)
                .iter()
                .map(|(_, at, variant, driver)| {
                    let half = game.traffic_cars[*variant].footprint;
                    Footprint::at(*at, half, driver.car.heading)
                })
                .collect();
            if game.state == GameState::Playing {
                let player = game.player_footprint();
                assert!(
                    footprints.iter().all(|car| !car.overlaps(&player)),
                    "a traffic car moved into the player"
                );
            } else if was == GameState::Playing {
                crashes += 1;
            }
            was = game.state;
            for (i, a) in footprints.iter().enumerate() {
                for b in &footprints[i + 1..] {
                    assert!(!a.overlaps(b), "two traffic cars touched");
                }
            }
        });
        println!("{crashes} crashes, every one the player driving into traffic");
    }

    #[test]
    fn traffic_changes_lanes_and_three_in_four_signal_first() {
        let mut lane: HashMap<Entity, usize> = HashMap::new();
        let mut signalled: HashMap<Entity, f32> = HashMap::new();
        let (mut changes, mut signalling) = (0, 0);
        drive_with(7200, |game, h| {
            if game.state != GameState::Playing {
                return;
            }
            for (entity, _, _, driver) in traffic(h) {
                let lit = signalled.entry(entity).or_default();
                if driver.signalling().is_some() {
                    assert!(driver.signals, "a driver who never signals blinked");
                    *lit += stickshift_core::FIXED_DT;
                }
                if lane.get(&entity).is_some_and(|&l| l != driver.lane) {
                    changes += 1;
                    if driver.signals {
                        signalling += 1;
                        assert!(
                            *lit >= config::TRAFFIC_SIGNAL_LEAD - 0.05,
                            "a signaller moved over after signalling for {lit} s"
                        );
                    }
                }
                if driver.signalling().is_none() {
                    *lit = 0.0;
                }
                lane.insert(entity, driver.lane);
            }
        });
        assert!(changes >= 10, "{changes} lane changes in two minutes");
        let share = signalling as f32 / changes as f32;
        assert!(
            (0.5..=0.95).contains(&share),
            "{share} of lane changes signalled"
        );
    }

    #[test]
    fn blinkers_and_brake_lights_light_the_traffic_lamps() {
        let (mut blinked, mut braked) = (false, false);
        let mut seen = 0;
        drive_with(3600, |game, h| {
            let draws = &h.renderer().draws()[seen..];
            seen = h.renderer().draw_count();
            if game.state != GameState::Playing {
                return;
            }
            let lamps: Vec<_> = traffic(h).iter().map(|c| c.3.lamps()).collect();
            let drawn = |glow: [f32; 3]| draws.iter().any(|d| d.material.emissive == glow);
            if lamps.iter().any(|l| l.blinker.is_some()) {
                assert!(drawn(config::BLINKER_GLOW), "a lit blinker is drawn amber");
                blinked = true;
            }
            if lamps.iter().any(|l| l.braking) {
                assert!(drawn(config::BRAKE_LIGHT_GLOW), "brake lights are drawn");
                braked = true;
            }
            if lamps.iter().all(|l| *l == Lamps::default()) {
                assert!(!drawn(config::BLINKER_GLOW) && !drawn(config::BRAKE_LIGHT_GLOW));
            }
        });
        assert!(
            blinked && braked,
            "saw a blinker ({blinked}) and brake lights ({braked})"
        );
    }

    #[test]
    fn a_blinker_flashes_the_lamps_on_its_own_side_only() {
        // Each traffic car's lamps at its front and rear corners are split by
        // side, and a police car's roof bar is a lamp of its own that never
        // flashes.
        let (game, _h) = started();
        for (name, car) in config::TRAFFIC_CAR_ASSETS.iter().zip(&game.traffic_cars) {
            for side in [Side::Left, Side::Right] {
                let corners: Vec<_> = car
                    .parts
                    .iter()
                    .filter(|p| p.corner == Some(side))
                    .collect();
                assert!(
                    corners.iter().any(|p| p.glow == Glow::Headlamp)
                        && corners.iter().any(|p| p.glow == Glow::TailLight),
                    "{name} has a front and a rear lamp on its {side:?} side"
                );
            }
        }
        let police = config::TRAFFIC_CAR_ASSETS
            .iter()
            .position(|name| name.starts_with("police"))
            .expect("a police car");
        assert!(game.traffic_cars[police]
            .parts
            .iter()
            .any(|p| p.glow == Glow::TailLight && p.corner.is_none()));
    }

    #[test]
    fn traffic_keeps_about_as_many_cars_on_screen_as_standing_traffic_did() {
        // Standing traffic, one car every other slot, had about 18 cars alive at
        // a time. Driving traffic stays in view far longer, so fewer spawn, to
        // keep the road about as busy.
        let (mut alive, mut frames) = (0, 0);
        drive_with(6000, |game, h| {
            if game.state == GameState::Playing && game.run_time > 5.0 {
                alive += traffic(h).len();
                frames += 1;
            }
        });
        let average = alive as f32 / frames as f32;
        assert!(
            (14.0..=22.0).contains(&average),
            "{average} cars alive on average"
        );
    }

    #[test]
    fn traffic_drives_the_same_way_every_time() {
        let run = || {
            let mut states = Vec::new();
            drive_with(1800, |_, h| {
                let mut cars: Vec<_> = traffic(h)
                    .into_iter()
                    .map(|c| (c.1.to_array(), c.3))
                    .collect();
                cars.sort_by(|a, b| a.0[2].total_cmp(&b.0[2]));
                states.push(cars);
            });
            states
        };
        assert!(
            run() == run(),
            "two runs of the same seed drove differently"
        );
    }

    #[test]
    fn night_lights_come_up_gradually_far_ahead() {
        // Far ahead the lights fade out by where their reach ends, gone short of
        // the streaming edge, so a streetlight that streams in starts unlit and
        // comes up gradually instead of switching on at full strength in view.
        let (mut game, mut h) = started_at(Phase::Night);
        let (mut faded, mut far_poles) = (0, 0);
        for _ in 0..8 {
            h.run(&mut game, 25);
            let player = game.player_position();
            for light in h.renderer().lights() {
                let reach = (light.position - player).dot(config::FORWARD) + light.range;
                assert!(
                    reach < config::NIGHT_LIGHT_FADE_END,
                    "a light reaches {reach:.1} ahead, past the fade's end at {}",
                    config::NIGHT_LIGHT_FADE_END
                );
                let streetlight = matches!(
                    light.kind,
                    LightKind::Spot { direction, .. } if direction == Vec3::NEG_Y
                );
                if reach > config::NIGHT_LIGHT_FADE_START && streetlight {
                    assert!(
                        light.intensity < config::STREETLIGHT_INTENSITY,
                        "fading out"
                    );
                    faded += 1;
                }
            }
            // Streetlights stand all the way out to the spawn edge; the far ones
            // are streamed but unlit.
            let lamp = crate::scenery::streetlamp_position();
            far_poles += h
                .world()
                .query::<(&TransformComponent, &StreetlightTag)>()
                .iter()
                .filter(|(_, (t, _))| {
                    let at = t.transform.to_matrix().transform_point3(lamp);
                    (at - player).dot(config::FORWARD) + config::STREETLIGHT_RANGE
                        >= config::NIGHT_LIGHT_FADE_END
                })
                .count();
        }
        assert!(
            faded > 0,
            "some streetlights were caught partway through the fade"
        );
        assert!(far_poles > 0, "some streetlights stood beyond the fade");
    }

    #[test]
    fn after_dark_lamps_windows_and_streetlights_glow_and_by_day_nothing_does() {
        // By day nothing glows but traffic's brake lights and blinkers, which
        // show at any time of day.
        let (mut game, mut h) = started_at(Phase::Noon);
        let day = next_frame_draws(&mut game, &mut h);
        let signals = [[0.0; 3], config::BRAKE_LIGHT_GLOW, config::BLINKER_GLOW];
        assert!(
            day.iter().all(|d| signals.contains(&d.material.emissive)),
            "nothing glows by day"
        );

        let (mut game, mut h) = started_at(Phase::Night);
        let night = next_frame_draws(&mut game, &mut h);
        let glowing = |glow: [f32; 3]| night.iter().filter(|d| d.material.emissive == glow).count();
        assert!(glowing(config::HEADLAMP_GLOW) > 0, "headlamps glow");
        assert!(glowing(config::TAIL_LIGHT_GLOW) > 0, "tail lights glow");
        assert!(glowing(config::STREETLAMP_GLOW) > 0, "streetlamps glow");
        // Windows glow with their building's own brightness, so match the hue.
        let window = Vec3::from(config::WINDOW_GLOW).normalize();
        let lit_windows = night
            .iter()
            .filter(|d| {
                let e = Vec3::from(d.material.emissive);
                e != Vec3::ZERO && e.normalize().abs_diff_eq(window, 1e-4)
            })
            .count();
        assert!(lit_windows > 0, "some buildings have their windows lit");
    }

    #[test]
    fn lane_x_is_centered_and_ordered() {
        // Three lanes centered on 0: -W, 0, +W.
        assert!((CarRunner::lane_x(0) + config::LANE_WIDTH).abs() < 1e-6);
        assert!(CarRunner::lane_x(1).abs() < 1e-6);
        assert!((CarRunner::lane_x(2) - config::LANE_WIDTH).abs() < 1e-6);
    }

    #[test]
    fn holding_a_key_steers_the_car_and_turns_it() {
        // Held, not tapped: the car keeps turning that way while the key is down,
        // and its transform (which the model and its beams are drawn from) turns
        // with it.
        for (key, sign) in [(Key::Left, -1.0), (Key::Right, 1.0)] {
            let (mut game, mut h) = started();
            h.input_mut().press_key(key);
            h.run(&mut game, 20);
            assert_eq!(game.state, GameState::Playing);
            assert!(game.car.heading * sign > 0.0, "turned that way");
            assert!(game.car.offset * sign > 0.0, "and moving that way");
            let turned = game.car.heading;
            h.run(&mut game, 5);
            assert!(game.car.heading * sign > turned * sign, "still turning");

            let player = game.player.expect("the player is spawned");
            let t = h
                .world()
                .get::<&TransformComponent>(player)
                .expect("the player has a transform")
                .transform;
            assert!((t.position - game.player_position()).length() < 1e-6);
            let facing = t.rotation * config::FORWARD;
            assert!(facing.x * sign > 0.0, "facing that way: {facing}");
        }
    }

    #[test]
    fn the_headlight_beams_turn_with_the_car() {
        let (mut game, mut h) = started_at(Phase::Night);
        h.input_mut().press_key(Key::Right);
        h.run(&mut game, 20);
        assert_eq!(game.state, GameState::Playing);
        let turn = game.car.rotation();
        let player = game.player_position();
        let lights = h.renderer().lights();
        for (light, lamp) in lights.iter().zip(&game.player_car.headlamps) {
            assert!(
                (light.position - (player + turn * *lamp)).length() < 1e-4,
                "the beam starts at its lamp"
            );
            let LightKind::Spot { direction, .. } = light.kind else {
                panic!("a headlight is a spot light: {light:?}");
            };
            let level = Vec3::new(direction.x, 0.0, direction.z).normalize();
            assert!(
                level.abs_diff_eq(turn * config::FORWARD, 1e-4),
                "aimed where the car points: {level}"
            );
        }
    }

    #[test]
    fn let_go_and_the_car_straightens_up_where_it_is() {
        // There is no lane to snap back to: the car straightens up and holds the
        // line it has moved to.
        let (mut game, mut h) = started();
        h.input_mut().press_key(Key::Right);
        h.run(&mut game, 15);
        h.input_mut().release_key(Key::Right);
        h.run(&mut game, 90);
        assert_eq!(game.state, GameState::Playing);
        assert!(
            game.car.heading.abs() < 0.01,
            "still turned {}",
            game.car.heading
        );
        assert!(game.car.wheel.abs() < 0.01, "the wheels are straight");
        let moved = game.car.offset;
        assert!(moved > 0.5, "moved {moved} across the road");
        h.run(&mut game, 30);
        assert!(
            (game.car.offset - moved).abs() < 0.01,
            "and stays on its line"
        );
    }

    #[test]
    fn both_steering_keys_at_once_cancel() {
        let (mut game, mut h) = started();
        h.input_mut().press_key(Key::Left);
        h.input_mut().press_key(Key::Right);
        h.run(&mut game, 30);
        assert_eq!(game.car, CarState::default());
    }

    #[test]
    fn opens_frozen_until_the_start_key() {
        // The demo opens on its title prompt: the world is built and
        // framed, but nothing advances until the player commits.
        let mut game = CarRunner::new();
        let mut h = Headless::new();
        assert_eq!(game.state, GameState::Ready, "starts on the title prompt");

        h.run(&mut game, 30);
        assert_eq!(game.state, GameState::Ready, "still frozen without input");
        assert_eq!(game.distance, 0.0, "no score accrues while frozen");
        assert_eq!(game.travel, 0.0, "the world does not scroll while frozen");

        // Tapping start begins the run, and the world advances from there.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        assert_eq!(
            game.state,
            GameState::Playing,
            "the start key begins the run"
        );
        h.input_mut().release_key(Key::Space);
        h.run(&mut game, 5);
        assert!(game.distance > 0.0, "the run advances once started");
    }

    #[test]
    fn opening_fade_retires_on_the_fixed_timestep() {
        // The title screen's blackness is the HUD's own opaque wash for `Ready`;
        // the fade timer only runs once a run starts, handing the black over to
        // this countdown so it dissolves over HUD_FADE_SECONDS of simulated time.
        let mut game = CarRunner::new();
        let mut h = Headless::new();
        assert_eq!(game.state, GameState::Ready);
        assert_eq!(
            game.fade_alpha(),
            0.0,
            "the fade is idle until a run starts"
        );

        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.fade_alpha(), 1.0, "the fade starts fully black");

        // Half the fade duration in: partially revealed, but not yet clear.
        let half = (config::HUD_FADE_SECONDS / (2.0 * stickshift_core::FIXED_DT)).round() as u32;
        h.run(&mut game, half);
        let mid = game.fade_alpha();
        assert!(
            mid > 0.0 && mid < 1.0,
            "mid-fade is partially revealed: {mid}"
        );

        // Well past the duration: fully revealed and clamped, not negative.
        h.run(&mut game, half + 10);
        assert_eq!(game.fade_alpha(), 0.0, "the fade fully retires and clamps");
    }

    #[test]
    fn speed_ramps_with_time_survived_and_resets_on_replay() {
        // The ramp is a pure function of the run clock, so drive it directly —
        // simulating five real seconds would just crash into traffic first.
        let mut game = CarRunner::new();
        assert!(
            (game.current_speed() - config::SPEED).abs() < 1e-3,
            "a run starts at the base speed",
        );

        // Each interval survived multiplies the speed by exactly one factor.
        game.run_time = config::SPEED_RAMP_SECONDS;
        let expected = config::SPEED * config::SPEED_RAMP;
        assert!(
            (game.current_speed() - expected).abs() < 1e-3,
            "one interval ⇒ ×{} ({} vs {expected})",
            config::SPEED_RAMP,
            game.current_speed(),
        );

        game.run_time = config::SPEED_RAMP_SECONDS * 2.0;
        let expected = config::SPEED * config::SPEED_RAMP * config::SPEED_RAMP;
        assert!(
            (game.current_speed() - expected).abs() < 1e-3,
            "two intervals compound",
        );

        // A fresh run drops back to the base speed.
        game.run_time = 0.0;
        assert!((game.current_speed() - config::SPEED).abs() < 1e-3);
    }

    #[test]
    fn the_run_clock_advances_only_while_playing() {
        // Frozen states must not accrue difficulty: the ramp is driven by the run
        // clock, which only ticks while actually driving.
        let mut game = CarRunner::new();
        let mut h = Headless::new();
        h.run(&mut game, 30);
        assert_eq!(
            game.run_time, 0.0,
            "the title screen does not ramp difficulty"
        );

        let (mut game, mut h) = started();
        h.run(&mut game, 5);
        assert!(game.run_time > 0.0, "driving advances the run clock");
    }

    #[test]
    fn speed_is_capped_below_the_tunnelling_threshold() {
        // The ramp is exponential, so it must be clamped: collision is a per-step
        // test of the cars' footprints, and a car moving further in one step than
        // two cars' half lengths together could pass straight through traffic.
        let (mut game, _h) = started();
        game.run_time = 10_000.0; // absurdly long run
        assert_eq!(
            game.current_speed(),
            config::SPEED_MAX,
            "the ramp is clamped"
        );

        let per_step = config::SPEED_MAX * stickshift_core::FIXED_DT;
        let shortest = game
            .traffic_cars
            .iter()
            .map(|car| car.footprint.y)
            .fold(f32::INFINITY, f32::min);
        let window = game.player_car.footprint.y + shortest;
        assert!(
            per_step < window,
            "at max speed the car moves {per_step} per step, which must stay under \
             the {window} overlap window or collisions are missed",
        );
    }

    #[test]
    fn a_run_only_ends_on_an_actual_collision() {
        // A run must only end when the car genuinely touches traffic. Drive a long
        // way — far enough to cross the floating-origin rebase threshold, which
        // shifts every streamed transform — with the autopilot, replaying after
        // any crash, and check each crash against the bodies where they stand.
        // Catches a false game-over from the world moving out from under the
        // collision test.
        let (mut game, mut h) = started();
        let mut pilot = Autopilot::new();
        let (mut rebases, mut crashes) = (0u32, 0u32);

        for step in 0..20_000u32 {
            take_the_wheel(&game, &mut h, &mut pilot);
            let playing = game.state == GameState::Playing;
            h.run(&mut game, 1);
            if game.rebased_last_step {
                rebases += 1;
            }
            if playing && game.state == GameState::GameOver {
                crashes += 1;
                let player = game.player_footprint();
                let touching = h
                    .world()
                    .query::<(&TransformComponent, &Obstacle, &TrafficVariant, &Driver)>()
                    .iter()
                    .any(|(_, (t, _, variant, driver))| {
                        let model = pick_model(&game.traffic_cars, variant.0).expect("a model");
                        Footprint::at(t.transform.position, model.footprint, driver.car.heading)
                            .overlaps(&player)
                    });
                assert!(
                    touching,
                    "the run ended at step {step} (travel {:.1}, speed {:.1}, {rebases} rebases \
                     so far) with no car touching the player",
                    game.travel,
                    game.current_speed(),
                );
            }
        }

        // The run must actually have crossed the floating-origin rebase, or this
        // test proves nothing about the world shifting under the collision test.
        assert!(
            rebases > 0,
            "the drive never triggered a rebase, so it does not cover it",
        );
        println!("{crashes} crashes over the drive, {rebases} rebases");
    }

    #[test]
    fn the_camera_stays_with_the_car_across_a_rebase() {
        // A floating-origin rebase teleports every transform by up to a whole
        // `rebase_threshold`. The smoothed chase camera must move with it: easing
        // across a ~1000-unit jump would send the camera flying through the world
        // for half a second, which reads as the game glitching out mid-run.
        let (mut game, mut h) = started();

        let mut saw_rebase = false;
        let mut pilot = Autopilot::new();
        for _ in 0..20_000u32 {
            // Keep driving (through any crash) until the world rebases.
            take_the_wheel(&game, &mut h, &mut pilot);

            // The camera's pose *relative to the car* is what the player actually
            // sees. Capture it before the step so we can prove the rebase does not
            // disturb it.
            let before = h.camera().position() - game.player_position();

            h.run(&mut game, 1);

            if game.rebased_last_step {
                saw_rebase = true;
                let car = game.player_position();
                let cam = h.camera().position();

                // 1. The camera must have come through the coordinate change: it is
                //    still trailing the car, not stranded a threshold away.
                let gap = (cam - car).length();
                let allowed = config::CHASE_DISTANCE + config::CHASE_HEIGHT + 5.0;
                assert!(
                    gap < allowed,
                    "after a rebase the camera was {gap:.1} from the car \
                     (allowed {allowed:.1}) — it did not move with the world",
                );

                // 2. And the view must be *continuous*: the relative pose should
                //    change no more in the rebase step than in an ordinary one.
                //    Re-deriving the pose instead of translating it would erase the
                //    follow's steady-state lag here and show up as a visible jolt.
                let after = cam - car;
                let jolt = (after - before).length();
                let per_step = game.current_speed() * stickshift_core::FIXED_DT;
                assert!(
                    jolt < per_step,
                    "the rebase moved the camera {jolt:.3} relative to the car \
                     (more than one step of motion, {per_step:.3}) — visible as a jolt",
                );
                break;
            }
        }

        assert!(
            saw_rebase,
            "the run never reached a rebase, so this proves nothing"
        );
    }

    #[test]
    fn score_increases_with_distance() {
        let (mut game, mut h) = started();
        h.run(&mut game, 1);
        let after_one = game.distance;
        assert!(after_one > 0.0, "distance advanced after one step");
        h.run(&mut game, 60);
        assert!(game.distance > after_one, "distance keeps increasing");
        // Score tracks distance monotonically.
        assert!(game.score() >= after_one as u64);
    }

    #[test]
    fn the_lane_rng_is_deterministic_from_its_seed() {
        // Two independent runs of the same seed produce the identical lane sequence.
        let lanes = |n: usize| {
            let mut rng = Rng::new(config::SEED);
            (0..n)
                .map(|_| rng.next_below(config::LANES as u32))
                .collect::<Vec<_>>()
        };
        assert_eq!(lanes(50), lanes(50), "same seed ⇒ same obstacle lanes");
    }

    #[test]
    fn the_crash_test_matches_the_cars_bodies() {
        let (mut game, _h) = started();

        // Every car is fitted to the same length, and is narrower than it is long.
        for model in std::iter::once(&game.player_car).chain(&game.traffic_cars) {
            let half = model.footprint;
            assert!(
                (half.y - config::CAR_LEN / 2.0).abs() < 1e-3,
                "half length {}",
                half.y
            );
            assert!(half.x > 0.3 && half.x < half.y, "half width {}", half.x);
        }

        game.travel = 10.0;
        let at = game.player_position();
        let player = game.player_car.footprint;
        for (variant, traffic) in game.traffic_cars.iter().enumerate() {
            let traffic = traffic.footprint;
            // On the same spot, and nose to tail just touching or just apart.
            assert!(game.hits(at, variant, 0.0));
            let nose_to_tail = player.y + traffic.y;
            assert!(game.hits(at - Vec3::Z * (nose_to_tail - 0.01), variant, 0.0));
            assert!(!game.hits(at - Vec3::Z * (nose_to_tail + 0.01), variant, 0.0));
            // Side by side: only when the bodies' sides meet, never a lane apart.
            let side_by_side = player.x + traffic.x;
            assert!(game.hits(at + Vec3::X * (side_by_side - 0.01), variant, 0.0));
            assert!(!game.hits(at + Vec3::X * (side_by_side + 0.01), variant, 0.0));
            assert!(!game.hits(at + Vec3::X * config::LANE_WIDTH, variant, 0.0));
        }

        // Turned toward a car alongside, the player's front corner reaches it.
        let beside = at + Vec3::X * (player.x + game.traffic_cars[0].footprint.x + 0.01);
        assert!(!game.hits(beside, 0, 0.0));
        game.car.heading = 0.3;
        assert!(game.hits(beside, 0, 0.0));
    }

    /// Drive the center runner (no input) until the deterministic stream puts an
    /// obstacle in its path. Returns the game at the moment it enters `GameOver`.
    fn drive_to_game_over() -> (CarRunner, stickshift_core::headless::Headless) {
        let (mut game, mut h) = started();
        for _ in 0..3000 {
            h.run(&mut game, 1);
            if game.state == GameState::GameOver {
                return (game, h);
            }
        }
        panic!("the center runner never crashed in 3000 frames");
    }

    #[test]
    fn collision_ends_the_run_at_game_over() {
        // A crash enters GameOver; the score is NOT reset (only a replay resets it).
        let (game, _h) = drive_to_game_over();
        assert_eq!(game.state, GameState::GameOver);
        assert!(
            game.distance > 0.0,
            "distance is preserved at game over (score to report)"
        );
    }

    #[test]
    fn replay_from_game_over_resets_score_keeps_world() {
        // From GameOver, pressing Space starts a fresh run: score zeroed, car
        // recentered — but the monotonic world position keeps advancing so the road
        // never breaks.
        let (mut game, mut h) = drive_to_game_over();
        let travel_before = game.travel;
        let score_at_crash = game.distance;
        assert!(score_at_crash > 0.0);

        // Tap Space (edge-triggered) to replay.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);

        assert_eq!(game.state, GameState::Playing, "replay resumes play");
        assert!(game.distance < score_at_crash, "score reset on replay");
        assert_eq!(game.car, CarState::default(), "car recentered");
        assert!(game.travel >= travel_before, "world travel stays monotonic");
    }

    /// Drive `game` until the run ends, up to `limit` frames. Returns whether it
    /// actually ended, so a test can insist that it did.
    fn drive_until_over(game: &mut CarRunner, h: &mut Headless, limit: u32) -> bool {
        for _ in 0..limit {
            h.run(game, 1);
            if game.state == GameState::GameOver {
                return true;
            }
        }
        false
    }

    #[test]
    fn sounds_load_once_in_init_and_the_title_screen_stays_silent() {
        // Audio. Two facts in one test, because they are the same fact: audio is
        // *loaded* at init and only *played* on a game event.
        let mut game = CarRunner::new();
        let mut h = Headless::new();
        h.run(&mut game, 30);

        // Headless means no audio device at all — which is what makes `--smoke` and
        // every test here silent, and what makes these assertions possible.
        assert!(
            h.audio().is_silent(),
            "a headless run opens no audio device"
        );
        assert_eq!(
            h.audio().sound_count(),
            2,
            "the music and the impact, loaded once each"
        );
        assert_eq!(h.audio().decode_count(), 0, "silent mode decodes nothing");
        assert_ne!(game.music, game.impact, "two distinct handles");
        assert_eq!(h.audio().master_volume(), config::MASTER_VOLUME);

        // Thirty frames of frozen title prompt: nothing has played.
        assert_eq!(h.audio().looping(), None, "no music under the title prompt");
        assert_eq!(h.audio().one_shots_played(), 0);

        // The start key brings the music up — this transition, and only it.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(
            h.audio().looping(),
            game.music,
            "the start key starts the music"
        );
        assert_eq!(h.audio().loop_starts(), 1);
    }

    #[test]
    fn the_music_is_never_layered_across_a_crash_and_replay() {
        // The bug this pins: a naive "start the music when the state becomes
        // Playing" fires again on every replay, so after one retry the player hears
        // two copies of the track drifting apart, and three after the next.
        // `loop_starts` counts starts that actually happened, so it is exactly 1 for
        // a session no matter how many runs it contains.
        let (mut game, mut h) = drive_to_game_over();
        assert_eq!(h.audio().loop_starts(), 1);
        assert_eq!(
            h.audio().one_shots_played(),
            1,
            "one impact for the first run"
        );

        // Replay: GameOver -> Playing.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing, "replay resumed play");

        // ...and crash again.
        assert!(
            drive_until_over(&mut game, &mut h, 3000),
            "the replayed run never ended, so this test would prove nothing",
        );

        assert_eq!(
            h.audio().loop_starts(),
            1,
            "the music must still be the one loop started at the beginning of the \
             session — a replay that restarts it layers a second copy",
        );
        assert_eq!(h.audio().looping(), game.music, "and it is still playing");
        assert_eq!(h.audio().one_shots_played(), 2, "one impact per ended run");
    }

    #[test]
    fn the_impact_fires_once_per_ended_run_and_not_once_per_frame() {
        // Edge-triggered, not state-triggered: `game_over` is the single transition
        // out of `Playing`, and the `GameOver` branch of `update` returns before the
        // collision test can run again. Sitting in `GameOver` must therefore not
        // re-fire the sound — the failure mode being a machine-gun effect for as
        // long as the banner is up.
        let (mut game, mut h) = drive_to_game_over();
        let impact = game.impact.expect("loaded in init");
        assert_eq!(
            h.audio().one_shots_of(impact),
            1,
            "exactly one impact on the crash"
        );

        // Sit in GameOver for a long time (no input, so no replay).
        h.run(&mut game, 500);
        assert_eq!(
            game.state,
            GameState::GameOver,
            "still waiting for the replay key"
        );
        assert_eq!(
            h.audio().one_shots_of(impact),
            1,
            "500 frames of GameOver must not play the impact again",
        );
        assert_eq!(
            h.audio().one_shots_played(),
            1,
            "and nothing else played either"
        );
    }

    /// The committed WAVs really decode and play on a **real** audio device.
    ///
    /// Every other audio test here runs against `Audio::silent()`, which by design
    /// does not even open the files — that is what keeps `cargo test` quiet and CI
    /// device-free, but it means nothing above would notice if
    /// [`config::MUSIC_ASSET`] pointed at a missing path, or if a committed WAV were
    /// truncated or in a container the enabled `kira` features cannot decode. This
    /// test closes exactly that gap by asserting the decode actually happened.
    ///
    /// `#[ignore]`d because it needs sound hardware and makes noise. Run it with:
    ///
    /// ```text
    /// cargo test -p offramp -- --ignored the_committed_sounds_decode
    /// ```
    ///
    /// It plays at -60 dB, so it verifies the path without being audible.
    #[test]
    #[ignore = "needs a real audio output device; makes sound"]
    fn the_committed_sounds_decode_on_a_real_device() {
        use stickshift_core::{Audio, Volume};

        let mut audio = Audio::with_output_device();
        if audio.is_silent() {
            // No device on this machine (or it was refused) — the layer degraded as
            // designed. Nothing to assert about decoding, so say so rather than
            // passing silently and implying the files were checked.
            println!("skipped: no audio output device available");
            return;
        }

        let (music_path, impact_path) = (
            crate::asset_root::asset_path(config::MUSIC_ASSET),
            crate::asset_root::asset_path(config::IMPACT_ASSET),
        );
        let music = audio.load(&music_path);
        let impact = audio.load(&impact_path);
        assert_eq!(
            audio.decode_count(),
            2,
            "both committed WAVs decoded ({music_path} and {impact_path})",
        );

        // Quiet enough to be inaudible, loud enough to exercise the real mixer.
        audio.set_master_volume(Volume(-60.0));
        audio.play_looping(music, Volume(-60.0));
        assert_eq!(
            audio.looping(),
            Some(music),
            "the music took the loop channel"
        );
        audio.play_once(impact, Volume(-60.0));
        assert_eq!(audio.one_shots_of(impact), 1, "the impact played once");
    }

    #[test]
    fn streaming_stays_bounded_over_a_long_run() {
        // Endless streaming must not leak: entity and body counts stay flat over a
        // long run that keeps moving (replaying after every crash) and crosses
        // floating-origin rebases.
        let (mut game, mut h) = started();
        let step = |game: &mut CarRunner, h: &mut Headless| {
            if game.state == GameState::GameOver {
                h.input_mut().press_key(Key::Space);
                h.run(game, 1);
                h.input_mut().release_key(Key::Space);
            }
            h.run(game, 1);
        };
        // The count to hold flat is the full window's: at the start nothing is
        // behind the car yet, so drive until the stretch behind it has filled.
        let window_full = config::DESPAWN_BEHIND + 2.0 * h.scene().config().spawn_interval;
        while game.travel < window_full {
            step(&mut game, &mut h);
        }
        let entities_at_start = h.scene().world().len() as usize;
        let (mut rebases, mut max_entities, mut max_obstacles, mut max_bodies) = (0, 0, 0, 0);
        for _ in 0..5000 {
            step(&mut game, &mut h);
            rebases += u32::from(game.rebased_last_step);
            max_entities = max_entities.max(h.scene().world().len() as usize);
            let obstacles = h.scene().world().query::<&Obstacle>().iter().count();
            max_obstacles = max_obstacles.max(obstacles);
            max_bodies = max_bodies.max(h.scene().physics().rigid_body_set.len());
        }
        println!(
            "start {entities_at_start}, max entities {max_entities}, max obstacles \
             {max_obstacles}, max bodies {max_bodies}, rebases {rebases}, travel {}",
            game.travel
        );
        assert!(rebases > 0, "the run crossed a floating-origin rebase");
        assert!(
            max_entities <= entities_at_start + entities_at_start / 10,
            "entity count stayed flat: {max_entities} (started at {entities_at_start})"
        );
        assert!(
            max_obstacles > 0 && max_obstacles <= max_entities,
            "{max_obstacles} obstacles"
        );
        // Every physics body belongs to a live obstacle, and every obstacle has one:
        // despawning an obstacle (behind the player, or on a replay) removed its body.
        let obstacles = h.scene().world().query::<&Obstacle>().iter().count();
        let with_body = h
            .scene()
            .world()
            .query::<(&Obstacle, &PhysicsBodyComponent)>()
            .iter()
            .count();
        assert_eq!(with_body, obstacles, "every obstacle has a physics body");
        assert_eq!(
            h.scene().physics().rigid_body_set.len(),
            obstacles,
            "every physics body still belongs to a live obstacle"
        );
        assert!(max_bodies <= max_entities, "{max_bodies} bodies");
        // Rebases shifted each body by the same offset as its obstacle's transform.
        for (_e, (t, body)) in h
            .scene()
            .world()
            .query::<(&TransformComponent, &PhysicsBodyComponent)>()
            .iter()
        {
            let at = h
                .scene()
                .physics()
                .get_transform(body.handle)
                .expect("a live body");
            let drift = (at.position - t.transform.position).length();
            assert!(drift < 1e-3, "a body drifted {drift} from its obstacle");
        }
        assert!(
            h.renderer().protocol_violations().is_empty(),
            "the demo made seam calls the Metal backend would ignore: {:?}",
            &h.renderer().protocol_violations()[..5.min(h.renderer().protocol_violations().len())]
        );
    }

    /// The obstacles streamed over a moving run for `seed`, as sorted `(x, z)`
    /// positions in centimetres.
    fn obstacle_layout(seed: u64) -> Vec<(i64, i64)> {
        let mut game = CarRunner::new();
        game.rng = Rng::new(seed);
        let mut h = Headless::new();
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        h.run(&mut game, 120);
        let mut layout: Vec<(i64, i64)> = h
            .scene()
            .world()
            .query::<(&TransformComponent, &Obstacle)>()
            .iter()
            .map(|(_e, (t, _))| {
                let p = t.transform.position;
                ((p.x * 100.0).round() as i64, (p.z * 100.0).round() as i64)
            })
            .collect();
        layout.sort_unstable();
        layout
    }

    #[test]
    fn the_obstacle_stream_is_a_function_of_the_seed() {
        // Same seed, same obstacles: lane (x) and slot (z) alike, over a run that
        // moves, so streaming spawns past the initial window.
        let layout = obstacle_layout(config::SEED);
        assert!(!layout.is_empty(), "the run streamed obstacles");
        assert_eq!(layout, obstacle_layout(config::SEED), "deterministic");
        // A different seed picks different lanes; without this the comparison
        // above would pass even if the lanes ignored the seed.
        assert_ne!(
            layout,
            obstacle_layout(config::SEED ^ 0x9E37_79B9_7F4A_7C15),
            "the seed decides the lanes"
        );
    }
}
