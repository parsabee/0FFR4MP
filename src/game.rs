// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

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

use crate::files::AssetCache;
use std::collections::VecDeque;
use std::time::Duration;
use stickshift_camera::ChaseController;
use stickshift_core::input::{Key, MouseButton};
use stickshift_core::{
    DiagnosticsInfo, DiagnosticsSample, EngineCtx, Game, LayerHandle, SoundHandle, Volume,
};

use stickshift_ecs::hecs::Entity;
use stickshift_ecs::{
    DynamicTag, PhysicsBodyComponent, RenderComponent, StaticTag, TransformComponent,
};
use stickshift_math::glam::{DQuat, DVec2, Quat, Vec2, Vec3};
use stickshift_math::Transform;
use stickshift_render_api::{
    Atmosphere, ColorSpace, EmitterHandle, EmitterParams, Floor, MeshData, MeshHandle,
    ParticleBlend, ParticleFacing, PipelineDescriptor, PipelineHandle, PipelineKind, TextureData,
    TextureHandle,
};
use stickshift_scene::{Scene, StreamingConfig};

use crate::asset_root::asset_path;
use crate::assets::{
    ambulance_fit, as_built_fit, color_layout, fit_transform, load_blacked_out_model,
    load_city_model, load_colour_map, load_model, load_painted_model, load_recoloured_model,
    load_repainted_model, load_textured_mesh, pick_model, sign_fit, wall_fit, CellFill, CellSwap,
    ColourMap, Model,
};
use crate::city::{roadside, CityModel, CityModels};
use crate::components::{
    Ambulance, BuildingVariant, CarPaint, Chasing, Cop, GuardrailTag, Harmless, LotMesh, Obstacle,
    Rival, RoadTag, StreamSlot, StreetlightTag, TrafficVariant, WallTag, WearTag, WindowLight,
};
use crate::config;
use crate::controls::{Controls, Press, MOUSE};
use crate::cops::{self, CopSettings, Follow, Outcome, Pursuit};
use crate::crash::{magnitude, touch, Spark, Struck, Touch, Who, Wreck, Wrecked};
use crate::daytime::{DayClock, Look, TimeOfDay};
use crate::lanes::{self, Ramp};
use crate::menu::{Choice, MainChoice, OverChoice, PauseChoice, Pointer, SettingsChoice};
use crate::pager;
use crate::rival::{self, Began, Move, Rage, Sight};
use crate::rng::{civilian_for_slot, hash_u64, paint_for_slot, Rng};
use crate::road::{ramp_progress, Crossing, Road};
use crate::save::{Save, Scoreboard};
use crate::scenery::{
    crossing_geometry, deck_geometry, exit_sign_legend, ground_geometry, rail_geometry,
    ramp_geometry, streetlight_geometry, terrain_geometry, wear_geometry, Geometry, Lot,
};
use crate::showroom::{Room, Showroom, Unlocks};
use crate::title::Title;
use crate::traffic::{self, Car, Driver};
use crate::vehicle::{reach, CarState, Footprint, Side};
use crate::weather::{Weather, WeatherClock};
use crate::wheel::{self, Wheel};

/// The offramp game state.
///
/// The scene (ECS world + physics world + streaming) is owned by the engine loop
/// and reached through [`EngineCtx::scene_mut`]. This struct holds only the
/// *game's* own bookkeeping.
///
/// # Two distances
///
/// The world scrolls forever, so how far the player is along the road
/// (**`s`**, measured along the road's centreline since the session began)
/// never rewinds — that keeps the scene's spawn frontier valid, since the
/// engine-owned streaming frontier is private and cannot be reset. The
/// **`distance`** the *score* is built from is a separate tally that resets to
/// zero on a crash. So "restart the run" means: score back to zero and the
/// obstacles around the player cleared, while the road keeps going.
///
/// # The road
///
/// The road curves ([`crate::road`]), and everything on it is placed through
/// it: the player and every traffic car by how far along it they are and how
/// far across, and every lot of road (its deck, guardrails, buildings,
/// streetlights and traffic, see [`Self::spawn_lot`]) by where its middle is
/// along it. The engine streams by slots along the world's forward axis; each
/// lot is streamed with the slot its middle falls in.
pub(crate) struct CarRunner {
    /// The player-controlled box entity (spawned once in `init`).
    pub(crate) player: Option<Entity>,
    /// The player's car on the road: where it is across it, which way it
    /// points and how far its wheels are turned ([`crate::vehicle`]).
    pub(crate) car: CarState,
    /// How far along the road the player is, since the session began: the
    /// road's own measure, along its centreline. Never rewinds, so the scene
    /// frontier stays valid; `f64`, because it grows all session.
    pub(crate) s: f64,
    /// The road: its centreline from a little behind the player to beyond
    /// everything drawn, laid ahead as the player goes.
    pub(crate) road: Road,
    /// The seed the session's road and traffic grow from
    /// ([`Self::with_seed`]): the same one lays the same road.
    seed: u64,
    /// The next lot of road to stream in. Every lot before it has streamed;
    /// the far city band draws from it on.
    pub(crate) next_lot: i64,
    /// The meshes built for lots the stream is about to reach, in lot order.
    prepared: VecDeque<LotMeshes>,
    /// The meshes of lots that have streamed in, in lot order, until each lot's
    /// deck is despawned and they are freed.
    live: VecDeque<LotMeshes>,
    /// The terrain's chunks along the road, back to front.
    pub(crate) terrain: VecDeque<TerrainChunk>,
    /// The chunks of the road the player left by a ramp that lay ahead of
    /// where it left: kept, and drawn, until the player is clear of them.
    pub(crate) old_terrain: Vec<TerrainChunk>,
    /// The road the player left by a ramp, as it was: the cars left on it
    /// ([`Ghost`]s) drive on along it.
    pub(crate) old_road: Option<Road>,
    /// Seconds of driving this session, crashes and replays included: how far
    /// the session is through the curves' ramp ([`crate::road::ramp_progress`]).
    session_time: f32,
    /// How far the current run has driven, in world units; resets on a replay.
    distance: f32,
    /// The current run's score: the run's speed in points a second, counting
    /// double while Up is held ([`config::SCORE_BOOST`]), plus near-miss
    /// bonuses ([`Self::near_misses`]); resets on a replay.
    points: f64,
    /// The best scores of any runs, of this launch or any before it, best
    /// first: the game-over board's scoreboard. Kept ([`Self::save`]).
    pub(crate) scoreboard: Scoreboard,
    /// The row of [`Self::scoreboard`] the run that ended took, if it made
    /// it, for the game-over board to light. Set on the crash edge
    /// ([`Self::game_over`]).
    pub(crate) placed: Option<usize>,
    /// Whether the score is counting double: Up held while driving. The HUD
    /// shows the "×2" sign while it is.
    pub(crate) doubled: bool,
    /// The near-miss bonuses showing over the car, oldest first.
    pub(crate) bonuses: Vec<Bonus>,
    /// The pairs of obstacles this run has been rewarded for threading
    /// between, kept while either car is still beside the player's: each pair
    /// pays once.
    threaded: Vec<(Beside, Beside)>,
    /// Whether the run that just ended beat an earlier run's best (the top of
    /// [`Self::scoreboard`]), for the game-over screen's NEW BEST strip. Set
    /// on the crash edge ([`Self::game_over`]); see [`beats_best`] for why the
    /// very first run never counts.
    pub(crate) new_best: bool,
    /// Deterministic obstacle-placement PRNG (seeded once; the same seed always
    /// streams the same obstacle world).
    rng: Rng,
    /// The untextured Phong pipeline (`[pos,normal,color]`), created in `init`.
    /// The cars are drawn on it; per-vertex color carries their look.
    pub(crate) pipeline: Option<PipelineHandle>,
    /// The **textured** pipeline (`[pos,normal,uv]`), created in `init`. The road
    /// deck is drawn on it, sampling the asphalt base-color texture.
    pub(crate) textured_pipeline: Option<PipelineHandle>,
    /// The asphalt base-color texture, imported once in `init` from
    /// `assets/road.gltf`; bound before the road deck draws so the textured
    /// pipeline samples it.
    pub(crate) asphalt: Option<TextureHandle>,
    /// The wear atlas texture, imported once in `init` from
    /// `assets/road_wear.gltf`: the worn pieces of asphalt laid here and there
    /// on the road, bound before their draws.
    pub(crate) road_wear: Option<TextureHandle>,
    /// The streetlight pole-and-arm mesh, built once and streamed along both
    /// road edges ([`crate::scenery::streetlight_geometry`]).
    pub(crate) streetlight_mesh: Option<MeshHandle>,
    /// The flat ground under everything, drawn under the player wherever it
    /// is ([`crate::scenery::ground_geometry`]).
    pub(crate) ground_mesh: Option<MeshHandle>,
    /// The streetlight lamp-head mesh, drawn separately so it can glow at night.
    pub(crate) streetlamp_mesh: Option<MeshHandle>,
    /// The **player** car model, imported once from the CC0 `assets/sports_car.glb`:
    /// one part per drawable mesh-node, fit to the road, plus where its headlamps
    /// are. Uploaded once and reused every frame.
    pub(crate) player_car: Model,
    /// The player's car in each of its paints ([`config::CAR_PAINTS`]), by
    /// row: its own, and the rest, its atlas's bodywork and stripes filled.
    /// The paint driven ([`Self::driven`]) is the one drawn.
    pub(crate) player_paints: Vec<Model>,
    /// The player's car blacked out: in its place in the showroom while the
    /// paint shown is locked.
    pub(crate) blacked_out_car: Option<Model>,
    /// The **traffic** car models — the CC0
    /// `assets/{car,car2,police_car,suv,sports_car2,taxi}.glb`
    /// ([`crate::config::TRAFFIC_CAR_ASSETS`]), each painted model's bodywork in
    /// each of its colours ([`crate::config::TRAFFIC_CAR_PAINTS`]). Each obstacle
    /// draws one of these in one of its colours, both chosen deterministically
    /// per streaming slot ([`civilian_for_slot`], [`paint_for_slot`]); the police car comes
    /// only as a cop ([`crate::cops`]). All
    /// uploaded once and shared across every obstacle on screen.
    pub(crate) traffic_cars: Vec<Model>,
    /// The city's models: every one of [`crate::config::CITY_MODELS`] (Kenney's
    /// City Kit), each in each of its kit's colourways, its own colour map's
    /// first and the rest after it, sharing its meshes. Imported once, and
    /// drawn by every building and prop along the road ([`crate::city`]).
    pub(crate) buildings: Vec<Model>,
    /// Where each of the city's models' colourways are in
    /// [`buildings`](Self::buildings), and their sizes, for placing them.
    pub(crate) city: CityModels,
    /// The wall sections ([`config::WALL_ASSETS`], in [`crate::city::Wall`]'s
    /// order), along a road on the ground between it and the city.
    pub(crate) walls: Vec<Model>,
    /// The exit sign's gantry ([`config::SIGN_ASSET`]), over the road where
    /// each exit's lane becomes exit-only ([`crate::exit_signs`]).
    pub(crate) sign: Option<Model>,
    /// The arrow on an exit sign's panel ([`exit_sign_legend`]).
    pub(crate) sign_legend: Option<MeshHandle>,
    /// The forest's plants ([`crate::forest`]), baked into the terrain on the
    /// interchanges' open ground as it streams in.
    pub(crate) flora: Option<crate::forest::Flora>,
    /// The device the game runs as, by its `--device` id, if it is one: the
    /// HUD's tuning for it ([`config::HudTuning`]).
    pub(crate) device: Option<&'static str>,
    /// The chase camera controller that keeps the player framed. It
    /// trails the car from behind and above along its heading, with light
    /// smoothing so the follow eases rather than snapping.
    chase: ChaseController,
    /// Whether the run is live or crashed. `Playing` advances the world and reads
    /// Left/Right; `GameOver` freezes the run and waits for the replay key.
    pub(crate) state: GameState,
    /// What the HUD draws with (its font atlas and sign kit), loaded once in
    /// `init`. `None` until then — the HUD simply draws nothing.
    pub(crate) hud: Option<crate::hud::HudAssets>,
    /// The sounds, loaded once in `init` ([`Sounds`]). The music and the
    /// traffic ambience start on the `Ready → Playing` transition; see
    /// [`Self::start_music`] for why there and never again.
    pub(crate) sounds: Option<Sounds>,
    /// The traffic ambience's layer, playing under the music from the first
    /// run on.
    pub(crate) traffic_layer: Option<LayerHandle>,
    /// The engine's layers while the car drives ([`Self::engine_sounds`]).
    pub(crate) engine: Option<EngineLayers>,
    /// The showroom's music and idling engine, from the top of the way there
    /// to the start of the way back ([`Self::showroom_sound_up`]).
    pub(crate) showroom_sound: Option<ShowroomSound>,
    /// Whether the engine's roar is up (Up held).
    roaring: bool,
    /// The traffic cars that have honked at the player's this pass, kept while
    /// they are still beside it: each honks once.
    honked: Vec<Entity>,
    /// How many sound variants have been picked, so they take turns.
    picks: u32,
    /// The wreck's effects, created in `init` ([`WreckFx`]).
    pub(crate) wreck_fx: Option<WreckFx>,
    /// How hard the run's crash was, while its wreck stands.
    pub(crate) crash_tier: Option<CrashTier>,
    /// Seconds of the opening fade still to play. The title screen is fully black;
    /// starting a run sets this to [`config::HUD_FADE_SECONDS`] and it counts down
    /// on the fixed timestep, fading the black away to reveal the scene. Purely
    /// cosmetic — it never gates simulation, so determinism is unaffected.
    fade_remaining: f32,
    /// The title the session opens on ([`crate::title`]), until the player
    /// has the car: `None` once they do, and in a game built without it.
    pub(crate) title: Option<Title>,
    /// The showroom ([`crate::showroom`]), from CARS on the main menu
    /// until BACK has brought it back.
    pub(crate) showroom: Option<Showroom>,
    /// How many times the showroom has been gone to this session: each picks
    /// a place of its own.
    showroom_visits: u64,
    /// The paint driven, by its row of [`config::CAR_PAINTS`]: picked in the
    /// showroom, and kept ([`Self::save`]).
    pub(crate) driven: usize,
    /// The best score of any run, of this session or any before it: what
    /// unlocks the paints ([`Self::unlocks`]). Kept ([`Self::save`]).
    pub(crate) best_ever: u64,
    /// Whether the FPS count is shown at the top of the screen: the settings'
    /// FPS COUNT. Kept ([`Self::save`]).
    pub(crate) show_fps: bool,
    /// The FPS count: the frame rate over the last frames, as last read, once
    /// it has been.
    pub(crate) fps: Option<u32>,
    /// Seconds since the FPS count was last read ([`config::FPS_EVERY`]).
    fps_clock: f32,
    /// How the paints unlock this launch: at their usual best scores, unless
    /// `--unlock-at` or `--unlock` say otherwise.
    pub(crate) unlocks: Unlocks,
    /// The paints the last run to end unlocked, by their rows of
    /// [`config::CAR_PAINTS`], in order: the game-over screen's NEW COLOR
    /// UNLOCKED banner shows each one's ribbon. None, mostly.
    pub(crate) unlocked_now: Vec<usize>,
    /// Where the save is kept, if it is ([`crate::save`]): read as the game
    /// is built ([`Self::with_save`]); `None` in the tests, the smoke run and
    /// a preview ([`Self::with_best`]), which keep nothing.
    save: Option<std::path::PathBuf>,
    /// Seconds still to go of the HUD's signs fading up, once the car has
    /// driven in from the title: the scene is in view by then, so the signs
    /// come up over it, not out of black.
    signs_fade: f32,
    /// The pause menu's wheel (RESUME, QUIT), RESUME in its band as the run
    /// pauses.
    pub(crate) pause_wheel: Wheel,
    /// The game-over screen's wheel (RESTART, QUIT), RESTART in its band as
    /// the run ends.
    pub(crate) over_wheel: Wheel,
    /// Whether the mouse's left button was down at the last step, to see it
    /// go down.
    mouse_held: bool,
    /// Where the cursor was at the last step, to see it move.
    cursor_was: Option<(f64, f64)>,
    /// The touch controls ([`crate::controls`]): the steering wheel and the
    /// pedals at the foot of the screen, while driving, held by the fingers
    /// on them (or the mouse held on them), read each step
    /// ([`Self::read_controls`]), and how they are drawn.
    pub(crate) controls: Controls,
    /// Seconds of driving elapsed in the **current run**, accumulated on the fixed
    /// timestep. Drives the difficulty ramp ([`Self::current_speed`]) and resets
    /// to zero on replay, so every run starts at the base speed.
    run_time: f32,
    /// Seconds of the speed-up ([`Self::current_speed`]) the run has lost to
    /// bumps: hits that did not end it ([`Self::bump`]), and to the ramps it
    /// has taken ([`Self::take_exit`]).
    ramp_lost: f32,
    /// How far into its speed-up every run begins ([`Self::with_start_speed`]):
    /// `0`, at the usual [`config::SPEED`].
    head_start: f32,
    /// A ramp taken easing the speed-up back: from and to how far into it
    /// the run is, and the seconds it has eased so far.
    slowing: Option<(f32, f32, f32)>,
    /// The most the car may go, slowing for a ramp it is going along
    /// ([`Self::brake_for_ramps`]): unlimited elsewhere.
    ramp_cap: f32,
    /// How far the road's surface was moved where the sparks' floor was last
    /// set: they bounce off the road, wherever it is.
    spark_rise: f32,
    /// Seconds before a bump costs speed again
    /// ([`config::CRASH_BUMP_COOLDOWN`]).
    bump_cooldown: f32,
    /// How far into accelerating the car is: `0` at the run's speed, `1` at
    /// [`config::BOOST_MAX`] times it ([`Self::current_speed`]). Holding Up
    /// builds it over [`config::BOOST_UP_SECONDS`]; letting go drains it over
    /// [`config::BOOST_DOWN_SECONDS`]; a bump knocks it out.
    pub(crate) boost: f32,
    /// How far the car's nose is lifted on its springs, in radians: up while
    /// it accelerates, down while it eases off ([`Self::squat`]).
    pub(crate) pitch: f32,
    /// How fast it is rocking, in radians a second.
    pitch_rate: f32,
    /// How hard the car is braking: `0` not at all, `1` down to
    /// [`config::BRAKE_MIN`] of its speed ([`Self::current_speed`]). Holding
    /// Down builds it over [`config::BRAKE_DOWN_SECONDS`]; held on past
    /// [`config::BRAKE_LIMIT`]'s worth of it, the chase camera runs into the
    /// car. Letting go drains it over [`config::BRAKE_UP_SECONDS`], so braking
    /// again before it has drained leaves less time before the camera does.
    pub(crate) brake: f32,
    /// Whether the car's brake lights are on: while Down is held, and on
    /// through the camera running into the car.
    pub(crate) brake_lit: bool,
    /// The chase camera running into the car from braking too long, while
    /// [`GameState::Crashing`], and left standing (its lens cracked) through
    /// [`GameState::GameOver`].
    pub(crate) ram: Option<Ram>,
    /// The brakes' screech, while Down is held.
    pub(crate) screech: Option<LayerHandle>,
    /// The cracked lens's image ([`crate::crack`]), uploaded in `init`.
    pub(crate) crack_texture: Option<TextureHandle>,
    /// Whether the floating-origin rebase shifted the world on the most recent
    /// step. Lets tests assert behaviour on the exact frames the world moved
    /// under the camera and the collision test.
    rebased_last_step: bool,
    /// The crash playing out while [`GameState::Crashing`] ([`crate::crash`]),
    /// and left standing through [`GameState::GameOver`].
    pub(crate) wreck: Option<Wreck>,
    /// The chase camera's velocity while a crash plays out: at the impact it
    /// stops following the car and drifts on, slowing to a stop.
    camera_drift: Vec3,
    /// How much further back down the road than usual the world, the terrain
    /// and the road are kept while the camera drifts through a crash, so that
    /// nothing it can still see goes ([`Self::lag_of_camera`]). `0` whenever
    /// it follows the car.
    camera_lag: f64,
    /// The spark emitter (the engine's GPU particles), created in `init`: placed
    /// and fired wherever a car hits something ([`Self::throw_sparks`]).
    pub(crate) sparks: Option<EmitterHandle>,
    /// The rear tyres' smoke and mark emitters, created in `init`
    /// ([`Self::tyre_effects`]).
    pub(crate) tyres: Option<Tyres>,
    /// Seconds the steering has been held hard ([`config::SKID_AFTER`]),
    /// drained while it is not.
    pub(crate) skid_held: f32,
    /// The smoke's and the marks' rates as last set, so they are only set
    /// again when they change.
    tyre_rates: (f32, f32),
    /// The time of day ([`crate::daytime`]): the session's clock, advanced by
    /// driving time only, so it carries on across crashes and stands still on the
    /// title and game-over screens. Purely cosmetic: it never gates simulation.
    pub(crate) day: DayClock,
    /// The weather ([`crate::weather`]): clear, cloudy or raining, on driving
    /// time like the day, clearing as each run begins. Rain wets the road,
    /// and on a wet road the car slides.
    pub(crate) weather: WeatherClock,
    /// What every run begins in instead of clearing to fine (`--weather`).
    weather_begin: Option<Weather>,
    /// The rain: its drops, and the spray off each rear tyre on a wet road.
    rain_fx: Option<RainFx>,
    /// The drops' and the spray's rates, colour and the drops' slant as last
    /// set, so they are only set again when they change.
    rain_rates: (f32, f32, [f32; 4], f32),
    /// How far along the road the next puddle lies, on a wet road.
    next_puddle: f64,
    /// Begun short of an exit ([`Self::at_ramp`]): its lane, and how far along
    /// the road it runs to the nose of its gore. The traffic primed there is
    /// cleared from around the car, as a replay's is, and from that lane up to
    /// the nose, so the way to the ramp is open.
    ramp_start: Option<(usize, f64)>,
    /// The interchange whose exit the player just took, its ramp as it was
    /// drawn kept until the road taken's lots stream in over it.
    kept_ramp: Option<u64>,
    /// How many cops there may be and how often they come ([`crate::cops`]):
    /// the `--cops` and `--cop-every` flags.
    pub(crate) cops: CopSettings,
    /// Seconds of driving until the next cop is due. It comes as the next
    /// traffic car, once there is room on the road for it.
    pub(crate) cop_due: f32,
    /// The chase, while cops chase the player.
    pub(crate) pursuit: Option<Pursuit>,
    /// The seconds between one rival and the next, on average
    /// ([`crate::rival`]): the `--rival-every` flag.
    pub(crate) rival_every: f32,
    /// Seconds of driving until the next rival is due. It comes as the next
    /// traffic car, once no cop is about.
    pub(crate) rival_due: f32,
    /// The rival's chase, while it chases the player.
    pub(crate) rage: Option<Rage>,
    /// The siren's layer while a chase is on, and the level it was last set
    /// to, in decibels.
    siren: Option<(LayerHandle, f32)>,
    /// The player's wake: how far across the road it was at each step, by
    /// how far along it, back over the last [`config::COP_WAKE`]. The
    /// chasing cops drive in it.
    wake: VecDeque<(f64, f32)>,
    /// Crashes between traffic cars while the run goes on (a cop the player
    /// made crash, and the car it hit), each played out like the player's own
    /// ([`Wreck`]) until its cars come to rest.
    side_wrecks: Vec<Wreck>,
    /// Crashes on the road the player left by an exit: a cop on its tail
    /// into the exit's crash cushion.
    old_wrecks: Vec<Wreck>,
    /// Steam, smoke and flames for wrecked cops, created in `init`, not in
    /// use...
    cop_fx_spare: Vec<WreckFx>,
    /// ...and in use: under each wrecked cop's bonnet, as hard as its crash
    /// was, for as long as it is on the road.
    cop_fx: Vec<(Entity, WreckFx, CrashTier)>,
    /// How far up the POLICE PURSUIT sign is (`0` gone, `1` there): it comes up
    /// while cops chase the player, and goes once they stop
    /// ([`config::HUD_CHASE_IN`], [`config::HUD_CHASE_OUT`]).
    pub(crate) chase_sign: f32,
    /// Whether every run begins with a cop on the player's tail, chasing it
    /// (`--chase`).
    pub(crate) chase_start: bool,
    /// How far up the ROAD RAGE sign is (`0` gone, `1` there): it comes up
    /// while the rival chases the player, and goes once it has crashed.
    pub(crate) rage_sign: f32,
    /// Whether every run begins with the rival on the player's tail, chasing
    /// it (`--road-rage`).
    pub(crate) rage_start: bool,
    /// The spare lives the player holds: a crash with one spends it, plays
    /// out, and puts the car back on the road ([`Self::revive`]).
    pub(crate) lives: u32,
    /// How many spare lives every run begins with (`--extra-life`).
    pub(crate) start_lives: u32,
    /// How much longer the car, revived by a spare life, flickers and passes
    /// through the traffic, in seconds ([`config::REVIVE_SECONDS`]).
    pub(crate) revived: f32,
    /// How far up the spare life's sign is (`0` gone, `1` there): it stands
    /// beside the score while the player holds one.
    pub(crate) life_sign: f32,
    /// How far up the slippery road sign is (`0` gone, `1` there): it stands
    /// beside the pause button while it rains.
    pub(crate) wet_sign: f32,
    /// The seconds of driving between one ambulance and the next
    /// (`--ambulance-every`).
    pub(crate) ambulance_every: f32,
    /// The seconds of driving until the next ambulance comes, as the next
    /// traffic car to spawn: counted across runs, whatever else is on the
    /// road.
    pub(crate) ambulance_due: f32,
    /// The cop or rival sent after the player as a run began, while it is on
    /// the road: the game spawned it, not the stream, so the game takes it off
    /// again.
    sent: Option<Entity>,
}

/// Which car is sent after the player as a run begins, or comes as the next
/// traffic car when it is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Chaser {
    /// A cop ([`crate::cops`]).
    Cop,
    /// The rival ([`crate::rival`]).
    Rival,
}

/// The meshes built for one lot of road: its deck and its guardrails, and,
/// once the lot has streamed in, the deck entity whose despawn frees them.
#[derive(Debug, Clone, Copy)]
struct LotMeshes {
    /// The lot.
    lot: i64,
    /// Its road deck, on the textured layout.
    deck: MeshHandle,
    /// Its guardrails, on the vertex-colour layout.
    rails: MeshHandle,
    /// The worn piece of asphalt laid on its deck, if any, on the textured
    /// layout ([`crate::scenery::wear_geometry`]).
    wear: Option<MeshHandle>,
    /// The interchange pieces drawn from it: the road crossing under it,
    /// and the ramps that leave or join it here. Each a textured mesh (the
    /// asphalt) and a vertex-coloured one (everything else).
    extras: [Option<Extra>; 5],
    /// The interchange whose entrance ramp is drawn from it, if one is: its
    /// first cars come up the ramp when it streams in.
    entrance: Option<Crossing>,
    /// Its deck's entity, once it has streamed in.
    entity: Option<Entity>,
}

/// One chunk of the ground terrain ([`crate::scenery::terrain_geometry`]): a
/// stretch of road's worth, bent along it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TerrainChunk {
    /// Which chunk: chunk `n` covers `n · TERRAIN_CHUNK` to the next along the
    /// road.
    pub(crate) index: i64,
    /// Its mesh.
    pub(crate) mesh: MeshHandle,
    /// The road plane point its vertices are relative to: where it is drawn
    /// from, put into the world (and so through any rebase) every frame.
    pub(crate) anchor: DVec2,
}

/// How far behind the player the road is kept, along it, at the least: past
/// everything that still asks where the road was there (a traffic car not
/// yet despawned, the terrain behind the camera). Further while the stream
/// keeps more ([`CarRunner::prepare_road`]).
const ROAD_KEPT_BEHIND: f64 = 240.0;

/// The room a bump leaves between the cars, in world units: more than traffic
/// keeps clear of the player ([`crate::traffic`]), so the car it bumped drives
/// on rather than stopping dead beside it.
const BUMP_ROOM: f32 = 0.1;

/// The least share of [`config::CRASH_BUMP_TURN_DEG`] a bump turns the cars
/// away from each other, however near nose to tail it was: enough to steer
/// them off a corner they clipped.
const BUMP_LEAST_TURN: f32 = 0.5;

/// The road's surface, in world `Y`: where a car's wheels rest.
const ROAD_SURFACE_Y: f32 = config::PLAYER_Y + config::CAR_BOTTOM;

/// The sparks a hit of `magnitude` throws ([`crate::crash::magnitude`]).
fn sparks_for(magnitude: f32) -> u32 {
    if magnitude < config::SPARKS_MIN_SPEED {
        return 0;
    }
    ((magnitude * config::SPARKS_PER_SPEED) as u32).min(config::SPARKS_MAX)
}

/// The spark emitter's params: white-hot streaks thrown up off whatever was
/// hit and the car they came off, slowing in the air, falling and bouncing off
/// the road as they cool and fade.
fn spark_params(rise: f32) -> EmitterParams {
    let (bounce, friction) = config::SPARK_BOUNCE;
    EmitterParams {
        rate: 0.0,
        lifetime: config::SPARK_LIFETIME,
        speed: config::SPARK_SPEED,
        direction: Vec3::Y,
        spread_deg: config::SPARK_SPREAD_DEG,
        radius: 0.1,
        inherit: 1.0,
        gravity: Vec3::new(0.0, -config::SPARK_GRAVITY, 0.0),
        drag: config::SPARK_DRAG,
        floor: Some(Floor {
            height: ROAD_SURFACE_Y + rise,
            bounce,
            friction,
        }),
        size: config::SPARK_SIZE,
        color: config::SPARK_COLOR,
        stretch: config::SPARK_STRETCH,
        blend: ParticleBlend::Additive,
        facing: ParticleFacing::Camera,
    }
}

/// The tyre smoke emitters' params, emitting `rate` a second: pale grey puffs
/// leaving a rear tyre back and up, hanging back as the car pulls away, rising
/// and billowing as they thin out.
fn smoke_params(rate: f32) -> EmitterParams {
    EmitterParams {
        rate,
        lifetime: config::SMOKE_LIFETIME,
        speed: config::SMOKE_SPEED,
        // Back (a fitted car faces `-Z`) and up.
        direction: Vec3::new(0.0, 0.6, 1.0),
        spread_deg: config::SMOKE_SPREAD_DEG,
        radius: 0.08,
        inherit: config::SMOKE_INHERIT,
        gravity: Vec3::new(0.0, config::SMOKE_RISE, 0.0),
        drag: config::SMOKE_DRAG,
        floor: None,
        size: config::SMOKE_SIZE,
        color: config::SMOKE_COLOR,
        stretch: 0.0,
        blend: ParticleBlend::Alpha,
        facing: ParticleFacing::Camera,
    }
}

/// The rain's drops' params, `rate` a second: thin streaks of `color`
/// falling hard, leaning back toward the camera by `slant` for their fall (a
/// placed emitter faces down the road, `-Z`), anywhere in a wide ball over the
/// road ahead.
fn rain_params(rate: f32, color: [f32; 4], slant: f32) -> EmitterParams {
    EmitterParams {
        rate,
        lifetime: config::RAIN_DROP_LIFETIME,
        speed: config::RAIN_DROP_SPEED,
        direction: Vec3::new(0.0, -1.0, slant),
        spread_deg: 3.0,
        radius: config::RAIN_RADIUS,
        inherit: 0.0,
        gravity: Vec3::ZERO,
        drag: 0.0,
        floor: None,
        size: [config::RAIN_DROP_WIDTH; 2],
        color: [color, color],
        stretch: config::RAIN_STRETCH,
        blend: ParticleBlend::Alpha,
        facing: ParticleFacing::Camera,
    }
}

/// How far the rain's drops lean back toward the camera when the car goes at
/// `pace` times the run's speed: [`config::RAIN_SLANTS`], straight between its
/// points and held past either end.
fn rain_slant(pace: f32) -> f32 {
    let points = &config::RAIN_SLANTS;
    if pace <= points[0].0 {
        return points[0].1;
    }
    for pair in points.windows(2) {
        let ((p0, s0), (p1, s1)) = (pair[0], pair[1]);
        if pace <= p1 {
            return s0 + (s1 - s0) * (pace - p0) / (p1 - p0);
        }
    }
    points[points.len() - 1].1
}

/// The tyre spray's params, `rate` a second: mist of `color` thrown back and
/// up off a rear tyre, hanging back as the car goes on and spreading as it
/// thins out.
fn spray_params(rate: f32, color: [f32; 4]) -> EmitterParams {
    let [r, g, b, a] = color;
    EmitterParams {
        rate,
        lifetime: config::SPRAY_LIFETIME,
        speed: config::SPRAY_SPEED,
        // Back (a fitted car faces `-Z`) and up.
        direction: Vec3::new(0.0, 0.45, 1.0),
        spread_deg: 25.0,
        radius: 0.15,
        inherit: config::SPRAY_INHERIT,
        gravity: Vec3::new(0.0, -2.0, 0.0),
        drag: 1.5,
        floor: None,
        size: config::SPRAY_SIZE,
        color: [[r, g, b, a * config::SPRAY_ALPHA], [r, g, b, 0.0]],
        stretch: 0.0,
        blend: ParticleBlend::Alpha,
        facing: ParticleFacing::Camera,
    }
}

/// The tyre mark emitters' params, laying `rate` a second: dark rubber lying
/// flat on the road along the way the car points, staying where it is laid
/// and fading out.
fn mark_params(rate: f32) -> EmitterParams {
    EmitterParams {
        rate,
        lifetime: [config::SKID_LIFETIME, config::SKID_LIFETIME],
        speed: [0.0, 0.0],
        // Along the car, which faces `-Z`.
        direction: Vec3::NEG_Z,
        spread_deg: 0.0,
        radius: 0.0,
        inherit: 0.0,
        gravity: Vec3::ZERO,
        drag: 0.0,
        floor: None,
        size: [config::SKID_WIDTH, config::SKID_WIDTH],
        color: config::SKID_COLOR,
        stretch: 0.0,
        blend: ParticleBlend::Alpha,
        facing: ParticleFacing::Flat,
    }
}

/// The game's sounds, loaded once in `init`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sounds {
    /// The driving music, on the engine's one loop channel.
    pub(crate) music: SoundHandle,
    /// The freeway's ambience, layered under the music.
    pub(crate) traffic: SoundHandle,
    /// The engine at a cruise, layered while the car drives.
    pub(crate) engine_hum: SoundHandle,
    /// The engine revving, faded in over the hum while Up is held.
    pub(crate) engine_roar: SoundHandle,
    /// Tyre chirps as Up is pressed, taking turns.
    pub(crate) chirps: Vec<SoundHandle>,
    /// Tyre skids as the marks begin, taking turns.
    pub(crate) skids: Vec<SoundHandle>,
    /// Horns honked at a close pass, taking turns.
    pub(crate) horns: Vec<SoundHandle>,
    /// A hit that bumps rather than crashes.
    pub(crate) bump: SoundHandle,
    /// A low crash.
    pub(crate) crash_low: SoundHandle,
    /// A medium or high crash.
    pub(crate) crash_high: SoundHandle,
    /// A chasing cop's siren, looped while the chase is on.
    pub(crate) siren: SoundHandle,
    /// A car going by fast, as the car driving in from the title goes by the
    /// drone.
    pub(crate) pass_by: SoundHandle,
    /// The showroom's music: the driving theme as smooth jazz.
    pub(crate) showroom_music: SoundHandle,
}

/// The engine's two layers while the car drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EngineLayers {
    /// The hum, always up.
    pub(crate) hum: LayerHandle,
    /// The roar, faded in while Up is held.
    pub(crate) roar: LayerHandle,
}

/// The showroom's layers while it is shown: its music, and in Unlockables,
/// the car's engine idling (the engine's hum, slowed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShowroomSound {
    /// The music.
    pub(crate) music: LayerHandle,
    /// The engine, idling: in Unlockables, where the car is shown, alone.
    pub(crate) idle: Option<LayerHandle>,
}

/// The chase camera running into the back of the car, braked too long
/// ([`config::BRAKE_LIMIT`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ram {
    /// Seconds since the camera began its run at the car.
    pub(crate) time: f32,
    /// Where it began: how far behind the car and how high above it.
    pub(crate) from: [f32; 2],
    /// Seconds since its lens cracked against the car, once it has.
    pub(crate) cracked: Option<f32>,
}

/// How hard a crash was, by its magnitude ([`config::CRASH_TIERS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CrashTier {
    /// Under the first tier: the car steams; the crash crunches.
    Low,
    /// From the first: the car smokes black; the crash smashes.
    Medium,
    /// From the second: the car smokes black and burns.
    High,
}

impl CrashTier {
    /// The tier of a crash of `magnitude`.
    pub(crate) fn of(magnitude: f32) -> Self {
        let [medium, high] = config::CRASH_TIERS;
        if magnitude >= high {
            Self::High
        } else if magnitude >= medium {
            Self::Medium
        } else {
            Self::Low
        }
    }
}

/// The wreck's effects: emitters under the player's car's bonnet, off until a
/// crash turns on the ones its tier calls for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WreckFx {
    /// White steam: a low crash.
    pub(crate) steam: EmitterHandle,
    /// Black smoke: a medium or high crash.
    pub(crate) smoke: EmitterHandle,
    /// Flames: a high crash.
    pub(crate) flames: EmitterHandle,
}

/// What the player's car passed beside: a traffic car, or a guardrail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Beside {
    /// The traffic car `.0`.
    Car(Entity),
    /// A guardrail.
    Rail,
}

/// A near-miss bonus showing over the car: how many points it paid, and for how
/// many seconds it has shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bonus {
    /// The points it paid.
    pub(crate) points: u32,
    /// Seconds since it was paid.
    pub(crate) age: f32,
    /// What it was paid for, which its sign pictures.
    pub(crate) kind: BonusKind,
}

/// What a bonus was paid for: the picture on the sign that rises over the car.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BonusKind {
    /// Threading the needle: between two cars, or a car and a rail, as close
    /// as a near miss ([`config::NEAR_MISS_POINTS`]).
    Needle,
    /// Getting away from the cops: past one unseen, or shaking off a chase
    /// ([`config::COP_SNEAK_POINTS`], [`config::COP_ESCAPE_POINTS`]).
    Evaded,
    /// A cop made to crash ([`config::COP_CRASH_POINTS`]).
    CopCrash,
    /// The rival made to crash ([`config::RIVAL_CRASH_POINTS`]).
    RivalCrash,
    /// A spare life picked up from an ambulance ([`CarRunner::lives`]): no
    /// points, the round blue cross sign instead.
    Life,
}

/// Light a wreck's steam (a low crash), black smoke (medium or high) and
/// flames (high) as its crash's `tier` calls for, or put them all out.
fn light_wreck_fx(ctx: &mut EngineCtx, fx: WreckFx, tier: Option<CrashTier>) {
    let on = |wanted: bool, rate: f32| if wanted { rate } else { 0.0 };
    let renderer = ctx.renderer();
    renderer.set_emitter(
        fx.steam,
        &steam_params(on(tier == Some(CrashTier::Low), config::STEAM_RATE)),
    );
    renderer.set_emitter(
        fx.smoke,
        &wreck_smoke_params(on(
            tier.is_some_and(|t| t >= CrashTier::Medium),
            config::WRECK_SMOKE_RATE,
        )),
    );
    renderer.set_emitter(
        fx.flames,
        &flame_params(on(tier == Some(CrashTier::High), config::FLAME_RATE)),
    );
}

/// A wreck's plumes put out at once, the steam, smoke and flames already in
/// the air gone with them, and a fresh set of emitters, unlit, in their place.
///
/// An emitter's particles live out their lives whatever it is set to after,
/// or if it is destroyed; but they take its looks as it changes. So each is
/// made clear and nothing across (drawn as nothing from then on), and let go
/// of, its slot freed once they have died (within a few seconds,
/// [`config::WRECK_SMOKE_LIFETIME`] at most).
fn snuff_wreck_fx(ctx: &mut EngineCtx, fx: WreckFx) -> WreckFx {
    let renderer = ctx.renderer();
    for (emitter, params) in [
        (fx.steam, steam_params(0.0)),
        (fx.smoke, wreck_smoke_params(0.0)),
        (fx.flames, flame_params(0.0)),
    ] {
        let clear = EmitterParams {
            color: [[0.0; 4]; 2],
            size: [0.0; 2],
            ..params
        };
        renderer.set_emitter(emitter, &clear);
        renderer.destroy_emitter(emitter);
    }
    WreckFx {
        steam: renderer.create_emitter(&steam_params(0.0)),
        smoke: renderer.create_emitter(&wreck_smoke_params(0.0)),
        flames: renderer.create_emitter(&flame_params(0.0)),
    }
}

/// Where a wrecked car's plumes rise, its body `half` extents at `position`,
/// turned to `rotation`: under its bonnet, turned upright so they rise, and
/// for the smoke of a `tier` high crash, a little above the flames (smoke
/// draws over them).
///
/// A car on its side or its roof has its bonnet down by the road, inside
/// the body, where the body would hide the flames: the emitters rise to sit
/// as far under the body's top as the bonnet sits under the roof of a car
/// on its wheels.
fn bonnet(position: Vec3, rotation: Quat, half: Vec3, tier: CrashTier) -> (Vec3, Vec3) {
    let [ahead, up] = config::WRECK_BONNET;
    let centre = Vec3::Y * (config::CAR_BOTTOM + half.y);
    let below_top = half.y * (2.0 - 2.0 * up);
    let bonnet = centre + Vec3::new(0.0, half.y - below_top, -half.z * ahead);
    let mut at = position + rotation * bonnet;
    // How far the body reaches up from its centre, turned as it is.
    let reach = (rotation.inverse() * Vec3::Y).abs().dot(half);
    at.y =
        at.y.max((position + rotation * centre).y + reach - below_top);
    let smoke_at = if tier == CrashTier::High {
        at + Vec3::Y * config::WRECK_SMOKE_OVER_FLAMES
    } else {
        at
    };
    (at, smoke_at)
}

/// A plume rising from a wrecked car's bonnet, emitting `rate` a second, with
/// particles living `lifetime`, `size` across and `color` over their lives,
/// blended by `blend`: the steam, smoke and flames share their motion.
fn plume(
    rate: f32,
    lifetime: [f32; 2],
    size: [f32; 2],
    color: [[f32; 4]; 2],
    blend: ParticleBlend,
) -> EmitterParams {
    EmitterParams {
        rate,
        lifetime,
        speed: [0.6, 1.6],
        direction: Vec3::Y,
        spread_deg: 22.0,
        radius: 0.15,
        inherit: 0.3,
        gravity: Vec3::new(0.0, 1.0, 0.0),
        drag: 1.2,
        floor: None,
        size,
        color,
        stretch: 0.0,
        blend,
        facing: ParticleFacing::Camera,
    }
}

/// The wreck's steam, emitting `rate` a second.
fn steam_params(rate: f32) -> EmitterParams {
    plume(
        rate,
        config::STEAM_LIFETIME,
        config::STEAM_SIZE,
        config::STEAM_COLOR,
        ParticleBlend::Alpha,
    )
}

/// The wreck's black smoke, emitting `rate` a second.
fn wreck_smoke_params(rate: f32) -> EmitterParams {
    plume(
        rate,
        config::WRECK_SMOKE_LIFETIME,
        config::WRECK_SMOKE_SIZE,
        config::WRECK_SMOKE_COLOR,
        ParticleBlend::Alpha,
    )
}

/// The wreck's flames, emitting `rate` a second: quicker and hotter, licking
/// upward as streaks.
fn flame_params(rate: f32) -> EmitterParams {
    EmitterParams {
        speed: [0.8, 2.2],
        gravity: Vec3::new(0.0, 3.0, 0.0),
        drag: 0.6,
        radius: 0.3,
        stretch: 0.08,
        ..plume(
            rate,
            config::FLAME_LIFETIME,
            config::FLAME_SIZE,
            config::FLAME_COLOR,
            ParticleBlend::Additive,
        )
    }
}

/// The emitters on the rear tyres, left then right: their smoke, and their
/// marks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tyres {
    /// The smoke each rear tyre puffs as the car accelerates.
    pub(crate) smoke: [EmitterHandle; 2],
    /// The marks each rear tyre lays as the car steers hard.
    pub(crate) marks: [EmitterHandle; 2],
}

/// The rain's emitters.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RainFx {
    /// The drops, falling over the road ahead of the camera.
    pub(crate) drops: EmitterHandle,
    /// The spray thrown up behind each rear tyre on a wet road.
    pub(crate) spray: [EmitterHandle; 2],
}

/// A traffic car left on a road the player turned off by a ramp: it drives
/// on along that road at its speed, drawn but no longer driving among the
/// player's traffic.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ghost {
    s: f64,
    offset: f32,
    heading: f32,
    speed: f32,
    /// For a cop that was chasing the player off the road: where along the
    /// road the crash cushion at the exit's gore is, and how far across. A cop
    /// never takes a ramp, so it swerves for the road it is on, too late, and
    /// hits the cushion: a crash, played out on that road ([`CarRunner::old_wrecks`]).
    cushion: Option<(f64, f32)>,
    /// For the rival past the gore already as the player took the exit (in
    /// front of it): the side of the road the exit is on, `-1` left or `1`
    /// right. It swerves for the exit, too late, into the barrier on that side
    /// where it is, rather than the cushion behind it.
    beside: Option<f32>,
}

/// A car on a two-way road's other carriageway, driving the other way. Its
/// driver drives as any traffic does ([`traffic::drive`]), in that
/// carriageway's own frame: along the road the other way, its `s` falling;
/// across it the other way, its offset from that carriageway's centre to its
/// own right; on curves turning the other way.
#[derive(Debug, Clone)]
pub(crate) struct Oncoming {
    pub(crate) driver: Driver,
}

impl Oncoming {
    /// Where to draw it on `road`, whose median is on `median`: on the other
    /// carriageway, facing back down the road, pitched with the grade it is
    /// driving (the road's, the other way), so its headlights shine along it.
    fn pose(&self, road: &Road, median: crate::road::Side) -> (Vec3, Quat) {
        let driver = &self.driver;
        let centre = median.sign() as f32 * lanes::far_centre();
        let pose = road.pose(driver.s);
        let across = f64::from(centre - driver.car.offset);
        let position = road.world(pose.beside(across), config::PLAYER_Y + road.rise(driver.s));
        let heading = pose.theta + std::f64::consts::PI + f64::from(driver.car.heading);
        (
            position,
            Road::rotation(heading) * grade(road, driver.s).inverse(),
        )
    }
}

/// Which interchange piece a lot draws ([`LotMeshes::extras`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Piece {
    /// The crossing road.
    Crossing,
    /// A ramp.
    Ramp(Ramp),
    /// One of a two-way road's other carriageway's ramps: the mirror of the
    /// road's own across its median ([`lanes::mirror_line`]).
    Mirrored(Ramp),
}

/// One interchange piece a lot draws: which, of which interchange, its two
/// meshes (asphalt, textured; and the rest, vertex-coloured) and, once the
/// lot has streamed in, the two entities drawing them.
#[derive(Debug, Clone, Copy)]
struct Extra {
    piece: Piece,
    crossing: u64,
    meshes: (MeshHandle, MeshHandle),
    entities: Option<(Entity, Entity)>,
}

/// A traffic car on a ramp, off the road: driven along the ramp's shape
/// rather than by a [`Driver`], which it hands back once an entrance has
/// brought it onto the road.
#[derive(Debug, Clone)]
pub(crate) struct RampRider {
    /// The interchange.
    pub(crate) crossing: Crossing,
    /// Which of its ramps.
    pub(crate) ramp: Ramp,
    /// How far along the ramp it is.
    pub(crate) t: f64,
    /// Its speed.
    pub(crate) speed: f32,
    /// How far off the ramp's centreline it took the exit, easing away over
    /// [`RIDER_SETTLE`].
    pub(crate) drift: f32,
    /// How far along the ramp it was when it took it.
    pub(crate) from: f64,
    /// The driver it becomes on the road: for a car coming up an entrance,
    /// once it joins; for one going down an exit, if the player takes it too.
    pub(crate) driver: Option<Driver>,
    /// Whether it is a car of a two-way road's other carriageway, taking its
    /// exit: the road's exit turned half round about where the median meets
    /// the crossing road, the mirror of the road's entrance.
    pub(crate) mirrored: bool,
}

/// How far down a ramp a car taking it eases onto its centreline.
const RIDER_SETTLE: f64 = 25.0;

/// The share of the run's pace a car ahead of the player on a ramp both take
/// cruises at: past it, so it holds the player's speed.
const RAMP_AHEAD_SHARE: f32 = 1.1;

impl RampRider {
    /// Where to draw it on `road`: on its ramp, turned along it and pitched
    /// with its grade.
    fn pose(&self, road: &Road) -> (Vec3, Quat) {
        let side = self.crossing.side;
        let p = lanes::ramp_point_on(self.crossing.kind, self.ramp, side, self.t);
        let next = lanes::ramp_point_on(self.crossing.kind, self.ramp, side, self.t + 1.0);
        let settle = (1.0 - (self.t - self.from) / RIDER_SETTLE).max(0.0);
        let x = p.x + f64::from(self.drift) * settle;
        // On the other carriageway, half round about the median at the
        // crossing road.
        let (u, x, phi) = match lanes::mirror_line(road, self.crossing.s).filter(|_| self.mirrored)
        {
            Some(m) => (-p.u, 2.0 * f64::from(m) - x, p.phi + std::f64::consts::PI),
            None => (p.u, x, p.phi),
        };
        let plane = lanes::frame(road, &self.crossing, u, x);
        let lift = config::PLAYER_Y - config::GUARDRAIL_DECK_Y;
        let position = road.world(plane, p.y + lift);
        let grade = (next.y - p.y).atan();
        let heading = road.heading(self.crossing.s) + phi;
        (
            position,
            Road::rotation(heading) * Quat::from_rotation_x(grade),
        )
    }
}

/// The most a car going along a ramp can go and still take its turn, keeping
/// to [`config::RAMP_GRIP_SHARE`] of its grip on [`config::RAMP_RADIUS`].
pub(crate) fn ramp_limit() -> f32 {
    (config::RAMP_GRIP_SHARE * config::GRIP * config::RAMP_RADIUS).sqrt()
}

/// How long a run speeds up for to reach `speed` from the usual
/// [`config::SPEED`] ([`CarRunner::run_speed`]).
fn ramped_to(speed: f32) -> f32 {
    config::SPEED_RAMP_SECONDS * (speed / config::SPEED).ln() / config::SPEED_RAMP.ln()
}

/// The tilt of something standing on `road` at `s` with its grade there: its
/// nose down where the road drops ahead, up where it climbs.
fn grade(road: &Road, s: f64) -> Quat {
    let slope = road.rise(s + 0.5) - road.rise(s - 0.5);
    Quat::from_rotation_x(slope.atan())
}

/// `-1` for the left, `+1` for the right.
fn median_sign(side: Side) -> f64 {
    if side == Side::Left {
        -1.0
    } else {
        1.0
    }
}

/// The engine's streaming slot that lot `lot` streams with: the one its
/// middle's distance along the world's forward axis falls in, lots and slots
/// both being `interval` apart (along the road and along the axis). On a
/// straight road lot and slot coincide.
/// The seed that picks lot `lot`'s worn piece of asphalt, if it has one
/// ([`crate::scenery::wear_spot`]): from its index alone, independent of the
/// lane PRNG, so the road wears the same way every run.
fn wear_seed(lot: i64) -> u64 {
    hash_u64(lot as u64 ^ 0x0A5F_A17E_4EA2_0000)
}

/// A hash's top bits as a share, `0` to `1`.
fn unit_of(hash: u64) -> f32 {
    (hash >> 40) as f32 / (1u64 << 24) as f32
}

/// The way `look` points, as a heading (level, as [`Road::forward`] has it)
/// and a pitch up from level, and how long it is.
fn aim(look: Vec3) -> (f64, f32, f32) {
    let level = Vec2::new(look.x, look.z).length();
    (level_heading(look), look.y.atan2(level), look.length())
}

/// The way `look` points, level, as a heading ([`Road::forward`]).
fn level_heading(look: Vec3) -> f64 {
    f64::from(look.x).atan2(f64::from(-look.z))
}

/// The way along `heading`, pitched `pitch` up from level.
fn look_along(heading: f64, pitch: f32) -> Vec3 {
    Road::forward(heading) * pitch.cos() + Vec3::Y * pitch.sin()
}

/// Whether the traffic car drawn from `key` (a lot's, or its other
/// carriageway's) is a long vehicle, and if so which, and the share of the
/// player's speed it drives at: by a hash of the key, so nothing else drawn
/// from it changes.
fn long_vehicle_for(key: i64) -> Option<(usize, f32)> {
    let roll = hash_u64(key as u64 ^ 0x1046_C1E5_7A11_0B05);
    (unit_of(roll) < config::LONG_VEHICLE_CHANCE).then(|| {
        let which = (roll >> 8) as usize % config::LONG_VEHICLE_ASSETS.len();
        let (least, most) = config::LONG_VEHICLE_SHARE;
        (
            config::FIRST_LONG_VEHICLE + which,
            least + (most - least) * unit_of(hash_u64(roll)),
        )
    })
}

/// The rightmost lane at `s` that traffic may join, if any is: where a long
/// vehicle drives.
fn rightmost_joinable(road: &Road, s: f64) -> Option<usize> {
    let joinable = lanes::joinable(road, s);
    (0..config::LANES).rev().find(|&lane| joinable[lane])
}

/// How far apart, centre to centre, two cars half `a` and half `b` long spawn
/// in one lane: [`config::TRAFFIC_SPAWN_GAP`] between two cars, and as much
/// further as they are longer, bumper to bumper.
fn spawn_gap(a: f32, b: f32) -> f64 {
    f64::from(config::TRAFFIC_SPAWN_GAP + a + b - config::CAR_LEN)
}

fn lot_slot(road: &Road, lot: i64, interval: f64) -> i64 {
    let d = road.pose(lot as f64 * interval).at.y;
    (d / interval + 0.5).floor() as i64
}

/// Free a lot's meshes.
fn free_lot(renderer: &mut dyn stickshift_core::Renderer, lot: &LotMeshes) {
    renderer.destroy_mesh(lot.deck);
    renderer.destroy_mesh(lot.rails);
    if let Some(wear) = lot.wear {
        renderer.destroy_mesh(wear);
    }
    for extra in lot.extras.iter().flatten() {
        renderer.destroy_mesh(extra.meshes.0);
        renderer.destroy_mesh(extra.meshes.1);
    }
}

/// Upload procedural `geometry` on vertex `layout` through the render seam.
fn upload(
    renderer: &mut dyn stickshift_core::Renderer,
    (vertices, indices): Geometry,
    layout: stickshift_render_api::VertexLayout,
) -> MeshHandle {
    renderer.create_mesh(&MeshData {
        vertices: &vertices,
        indices: &indices,
        layout,
    })
}

/// Whether a run that scored `score` is a **new best** against the best on
/// the scoreboard before it, `previous_best`.
///
/// Only a run that beats an earlier run counts: the very first run (or the
/// first of a launch that keeps no save) sets the best trivially, as there is
/// nothing to beat, and a strip saying so would be noise. A tie is not a new
/// best either.
pub(crate) fn beats_best(score: u64, previous_best: u64) -> bool {
    previous_best > 0 && score > previous_best
}

/// The demo's tiny game-state machine: drive until you crash, then replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GameState {
    /// The opening state, waiting for the player to start.
    ///
    /// Without a [`Title`], the world is built and framed but frozen behind a
    /// black title screen, and the start key begins the run. With one, the
    /// logos play over black, then the drone's view of the freeway comes up,
    /// its traffic moving, and once the main menu is up, DRIVE sends
    /// the car in ([`GameState::Arriving`]).
    Ready,
    /// The showroom (CARS or HANDBOOK on the main menu,
    /// [`crate::showroom`]): the camera going up into the sky from the drone
    /// and down to the car on a road of its own, the car shown (and over it
    /// the paints, or the handbook), and the camera going back up and down
    /// to the main menu ([`GameState::Ready`], on the title).
    Showroom,
    /// The car driving in from the title: up its lane from back down the road
    /// past the drone, which falls in behind it. The player has it after
    /// [`config::TITLE_DRIVE_IN`], and the run begins ([`GameState::Playing`]).
    Arriving,
    /// Driving: the world scrolls, Left/Right steer, collisions end the run.
    /// Escape or the pause button pauses it.
    Playing,
    /// Paused: the world stands still under the pause menu, RESUME (or
    /// Escape) back to [`GameState::Playing`] where it was, or QUIT, which ends
    /// the run, its score not kept, back to the main menu
    /// ([`GameState::Ready`], on the title).
    Paused,
    /// Crashing: the run has ended against a car or a guardrail, and the crash
    /// plays out ([`crate::crash`]) for up to [`config::CRASH_SECONDS`] before
    /// the game-over screen. The start key skips the rest of it.
    Crashing,
    /// Crashed: the world is frozen and the score reported; a replay key restarts.
    GameOver,
}

impl CarRunner {
    /// World-space `X` of a traffic lane's center.
    pub(crate) fn lane_x(lane: usize) -> f32 {
        // Center lanes about x=0: lane 0 → -LANE_WIDTH, center → 0, etc.
        (lane as f32 - (config::LANES as f32 - 1.0) / 2.0) * config::LANE_WIDTH
    }

    /// The player's current world position: its offset across the road at how
    /// far along it the player is. A pure function of game state, so it matches
    /// the ECS transform and is used for the streaming focus, the camera and the
    /// night lights.
    pub(crate) fn player_position(&self) -> Vec3 {
        let pose = self.road.pose(self.s);
        let y = config::PLAYER_Y + self.road.rise(self.s);
        self.road.world(pose.beside(f64::from(self.car.offset)), y)
    }

    /// The height of the road's surface where the player is.
    fn surface(&self) -> f32 {
        ROAD_SURFACE_Y + self.road.rise(self.s)
    }

    /// The player car's heading in the world: the road's where the car is,
    /// plus the car's own against it.
    pub(crate) fn player_heading(&self) -> f64 {
        self.road.heading(self.s) + f64::from(self.car.heading)
    }

    /// The player car's rotation in the world.
    pub(crate) fn player_rotation(&self) -> Quat {
        Road::rotation(self.player_heading()) * grade(&self.road, self.s)
    }

    /// The direction the player car points in the world.
    pub(crate) fn player_forward(&self) -> Vec3 {
        Road::forward(self.player_heading())
    }

    /// Create an unspawned game; [`init`](Game::init) populates the world.
    pub(crate) fn new() -> Self {
        Self {
            player: None,
            car: CarState::default(),
            s: 0.0,
            road: Road::new(config::SEED),
            seed: config::SEED,
            next_lot: 0,
            prepared: VecDeque::new(),
            live: VecDeque::new(),
            terrain: VecDeque::new(),
            old_terrain: Vec::new(),
            old_road: None,
            session_time: 0.0,
            distance: 0.0,
            points: 0.0,
            scoreboard: Scoreboard::default(),
            placed: None,
            doubled: false,
            bonuses: Vec::new(),
            threaded: Vec::new(),
            new_best: false,
            rng: Rng::new(config::SEED),
            pipeline: None,
            textured_pipeline: None,
            asphalt: None,
            road_wear: None,
            streetlight_mesh: None,
            ground_mesh: None,
            streetlamp_mesh: None,
            player_car: Model::default(),
            player_paints: Vec::new(),
            blacked_out_car: None,
            traffic_cars: Vec::new(),
            buildings: Vec::new(),
            city: CityModels::default(),
            walls: Vec::new(),
            sign: None,
            sign_legend: None,
            flora: None,
            device: None,
            chase: ChaseController::new(config::CHASE_DISTANCE, config::CHASE_HEIGHT)
                .with_look_at_height(config::CHASE_LOOK_AT_HEIGHT)
                .with_half_life(config::CHASE_HALF_LIFE),
            state: GameState::Ready,
            hud: None,
            sounds: None,
            traffic_layer: None,
            engine: None,
            showroom_sound: None,
            roaring: false,
            honked: Vec::new(),
            picks: 0,
            wreck_fx: None,
            crash_tier: None,
            fade_remaining: 0.0,
            title: None,
            showroom: None,
            showroom_visits: 0,
            driven: 0,
            best_ever: 0,
            show_fps: false,
            fps: None,
            fps_clock: 0.0,
            unlocks: Unlocks::default(),
            unlocked_now: Vec::new(),
            save: None,
            signs_fade: 0.0,
            pause_wheel: Wheel::list(PauseChoice::ALL.len(), 0),
            over_wheel: Wheel::list(OverChoice::ALL.len(), 0),
            mouse_held: false,
            cursor_was: None,
            controls: Controls::default(),
            run_time: 0.0,
            ramp_lost: 0.0,
            head_start: 0.0,
            slowing: None,
            ramp_cap: f32::INFINITY,
            spark_rise: 0.0,
            bump_cooldown: 0.0,
            boost: 0.0,
            pitch: 0.0,
            pitch_rate: 0.0,
            brake: 0.0,
            brake_lit: false,
            ram: None,
            screech: None,
            crack_texture: None,
            rebased_last_step: false,
            wreck: None,
            camera_drift: Vec3::ZERO,
            camera_lag: 0.0,
            sparks: None,
            tyres: None,
            skid_held: 0.0,
            tyre_rates: (0.0, 0.0),
            day: DayClock::new(TimeOfDay::Cycle),
            weather: WeatherClock::new(config::SEED, None),
            weather_begin: None,
            rain_fx: None,
            rain_rates: (0.0, 0.0, [0.0; 4], 0.0),
            next_puddle: 0.0,
            ramp_start: None,
            kept_ramp: None,
            cops: CopSettings::default(),
            cop_due: CopSettings::default().gap(config::SEED),
            pursuit: None,
            rival_every: config::RIVAL_EVERY,
            rival_due: rival::default_gap(config::SEED),
            rage: None,
            siren: None,
            wake: VecDeque::new(),
            side_wrecks: Vec::new(),
            old_wrecks: Vec::new(),
            cop_fx_spare: Vec::new(),
            cop_fx: Vec::new(),
            chase_sign: 0.0,
            chase_start: false,
            rage_sign: 0.0,
            rage_start: false,
            lives: 0,
            start_lives: 0,
            revived: 0.0,
            life_sign: 0.0,
            wet_sign: 0.0,
            ambulance_every: config::AMBULANCE_EVERY,
            ambulance_due: config::AMBULANCE_EVERY,
            sent: None,
        }
    }

    /// The same game run as the device `device` (its `--device` id), so the
    /// HUD takes its tuning ([`config::HUD_DEVICE_TUNING`]).
    pub(crate) fn with_device(mut self, device: Option<&'static str>) -> Self {
        self.device = device;
        self
    }

    /// The same game with the time of day cycling or held at one phase (the
    /// `--time-of-day` flag). A new game cycles.
    pub(crate) fn with_time_of_day(mut self, time_of_day: TimeOfDay) -> Self {
        self.day = DayClock::new(time_of_day);
        self
    }

    /// The same game with its road and traffic grown from `seed` rather than
    /// [`config::SEED`]: a launch's own (the `--seed` flag, or one of its
    /// own each launch). Set before where it begins ([`Self::with_level`]
    /// and the rest), which lay the road from it.
    pub(crate) fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self.road = Road::new(seed);
        self.rng = Rng::new(seed);
        self.cop_due = self.cops.gap(seed);
        self.rival_due = rival::gap(self.rival_every, seed);
        self.weather = WeatherClock::new(seed, self.weather_begin);
        self
    }

    /// The same game keeping its save at `path` ([`crate::save`]), if there is
    /// one: the best score of any run, the scoreboard, the paint driven (if it
    /// is still unlocked) and whether the FPS count is shown read from it now;
    /// and written to it as a run makes the scoreboard, as the showroom is
    /// left and as the FPS count is turned on or off.
    pub(crate) fn with_save(mut self, path: Option<std::path::PathBuf>) -> Self {
        if let Some(path) = &path {
            let save = Save::load(path);
            self.best_ever = save.best;
            self.scoreboard = save.top.with_best(save.best);
            self.show_fps = save.fps;
            if self.unlocks.unlocked(save.paint, save.best) {
                self.driven = save.paint;
            }
        }
        self.save = path;
        self
    }

    /// The same game with its paints unlocked as `unlocks` has them
    /// (`--unlock`, `--unlock-at`), for this launch.
    pub(crate) fn with_unlocks(mut self, unlocks: Unlocks) -> Self {
        self.unlocks = unlocks;
        self
    }

    /// The same game as if `best` were the best score of any run (`--best`),
    /// its paints unlocked as that unlocks them: a preview, which keeps
    /// nothing ([`Self::with_save`]).
    pub(crate) fn with_best(mut self, best: u64) -> Self {
        self.best_ever = best;
        self.save = None;
        self
    }

    /// Keep the save ([`Self::with_save`]), if it is kept: the best score of
    /// any run, the scoreboard, the paint driven and whether the FPS count is
    /// shown. A save that can't be written is said, and the game goes on.
    fn keep_save(&self) {
        let Some(path) = &self.save else {
            return;
        };
        let save = Save {
            best: self.best_ever,
            paint: self.driven,
            top: self.scoreboard,
            fps: self.show_fps,
        };
        if let Err(error) = save.store(path) {
            eprintln!("could not save to {}: {error}", path.display());
        }
    }

    /// A run has ended with `score`: entered on the scoreboard, the row it
    /// took (if any) shown on the game-over screen ([`Self::placed`]); and
    /// if it beats the best of any run, the best now, and any paint it
    /// unlocks said, and shown there too ([`Self::unlocked_now`]). Kept, if
    /// either changed.
    fn record_run(&mut self, score: u64) {
        self.placed = self.scoreboard.enter(score);
        self.unlocked_now = (0..config::CAR_PAINTS.len())
            .filter(|&paint| {
                !self.unlocks.unlocked(paint, self.best_ever) && self.unlocks.unlocked(paint, score)
            })
            .collect();
        let beaten = score > self.best_ever;
        if beaten {
            for &paint in &self.unlocked_now {
                println!("unlocked: {}", config::CAR_PAINTS[paint].name);
            }
            self.best_ever = score;
        }
        if beaten || self.placed.is_some() {
            self.keep_save();
        }
    }

    /// The same game with every run begun in `weather`, already set in,
    /// rather than clearing to fine (`--weather`), if given. The weather
    /// moves on from there as ever.
    pub(crate) fn with_weather(mut self, weather: Option<Weather>) -> Self {
        self.weather_begin = weather;
        self.weather = WeatherClock::new(self.seed, weather);
        self
    }

    /// The same game with every run begun with a cop on the player's tail,
    /// chasing it, if `chase` (`--chase`).
    pub(crate) fn with_chase(mut self, chase: bool) -> Self {
        self.chase_start = chase;
        self
    }

    /// The same game with every run begun with the rival on the player's
    /// tail, chasing it, if `rage` (`--road-rage`).
    pub(crate) fn with_road_rage(mut self, rage: bool) -> Self {
        self.rage_start = rage;
        self
    }

    /// The same game with every run begun holding a spare life, if `spare`
    /// (`--extra-life`): its first crash plays out and the car is put back
    /// on the road ([`Self::revive`]).
    pub(crate) fn with_extra_life(mut self, spare: bool) -> Self {
        self.start_lives = u32::from(spare);
        self.lives = self.start_lives;
        self
    }

    /// The same game with an ambulance every `every` seconds of driving
    /// (`--ambulance-every`), the first that far in.
    pub(crate) fn with_ambulance_every(mut self, every: f32) -> Self {
        self.ambulance_every = every;
        self.ambulance_due = every;
        self
    }

    /// The same game opening on its title ([`crate::title`]): the logos, the
    /// drone's view of the freeway, and the car driving in to where the run
    /// begins. Built last, from where the others have the run begin: the car
    /// waits back down the road from there, unseen, until the start key.
    pub(crate) fn with_intro(mut self) -> Self {
        let lane = lanes::nearest_open(&self.road, self.s, self.car.offset);
        let title = Title::new(self.s, lane);
        self.s = title.entry_s();
        self.car.offset = Self::lane_x(lane);
        self.title = Some(title);
        self
    }

    /// Whether the player's car is out of sight: waiting back down the road
    /// for the title's start key, on the title, and in the showroom while
    /// the world is at the drone's; and in the driver's handbook throughout,
    /// where its pages stand over an empty road.
    pub(crate) fn car_hidden(&self) -> bool {
        match self.state {
            GameState::Ready => self.title.is_some(),
            GameState::Showroom => !self
                .showroom
                .is_some_and(|show| show.there && show.room == Room::Unlockables),
            _ => false,
        }
    }

    /// Seconds of driving this session: what an ambulance's roof lamps flash
    /// to.
    pub(crate) fn session_seconds(&self) -> f32 {
        self.session_time
    }

    /// Whether the player's car is drawn this frame: always, but while it
    /// waits for the title's start key ([`Self::car_hidden`]), and while it has
    /// just been revived, when it flickers on and off
    /// ([`config::REVIVE_FLICKER`]).
    pub(crate) fn player_shown(&self) -> bool {
        !self.car_hidden()
            && (self.revived <= 0.0
                || ((self.revived / config::REVIVE_FLICKER) as u32).is_multiple_of(2))
    }

    /// The same game with a rival due every `every` seconds on average
    /// ([`crate::rival`], `--rival-every`).
    pub(crate) fn with_rival_every(mut self, every: f32) -> Self {
        self.rival_every = every;
        self.rival_due = rival::gap(every, self.seed);
        self
    }

    /// The same game with `cops` ([`crate::cops`]): how many there may be on
    /// the road at once, and how often they come (`--cops`, `--cop-every`).
    pub(crate) fn with_cops(mut self, cops: CopSettings) -> Self {
        self.cops = cops;
        self.cop_due = cops.gap(self.seed);
        self
    }

    /// The same game begun on road `level`: `2`, the freeway, or `1`, a road
    /// on the ground ([`Road::on_ground`]); two-way if `two_way`
    /// ([`Road::with_median`]).
    pub(crate) fn with_level(mut self, level: u8, two_way: bool) -> Self {
        self.road = self.road_for(level, two_way);
        self
    }

    /// The road a session on `level` begins on, two-way if `two_way`.
    fn road_for(&self, level: u8, two_way: bool) -> Road {
        let road = Road::new(self.seed);
        match (level, two_way) {
            (1, two_way) => road.on_ground(two_way),
            (_, true) => road.with_median(),
            (_, false) => road,
        }
    }

    /// The same game begun a few seconds short of the first exit of an
    /// interchange with its ramps on `side`, on road `level` (two-way if
    /// `two_way`, whose ramps are on the right), in that exit's lane: on the
    /// freeway, an exit down (on the left to a one-way road, on the right to
    /// a two-way one, or `onto` the kind of road given); on the ground, an
    /// exit up. The `--ramp` flag.
    pub(crate) fn at_ramp(
        mut self,
        level: u8,
        two_way: bool,
        side: crate::road::Side,
        onto: Option<crate::road::Kind>,
    ) -> Self {
        let road = self.road_for(level, two_way).with_first_exit(side);
        self.road = match onto {
            Some(kind) => road.with_first_kind(kind),
            None => road,
        };
        let progress = ramp_progress(self.session_time);
        let exit = loop {
            if let Some(c) = self.road.crossings().next() {
                break *c;
            }
            let further = self.road.end() + 500.0;
            self.road.extend_to(further, progress);
        };
        let shape = lanes::shape();
        let lead = f64::from(config::EXIT_ONLY + config::RAMP_START_LEAD);
        self.s = exit.s + shape.diverge() - lead;
        let lane = lanes::edge_lane(side);
        self.car.offset = Self::lane_x(lane);
        self.ramp_start = Some((lane, exit.s + shape.nose_u()));
        self
    }

    /// The same game with every run beginning at `speed` (the `--speed`
    /// flag) rather than the usual [`config::SPEED`]: as far into its
    /// speed-up as a run reaches it, and speeding up from there as ever. No
    /// slower than the usual, nor faster than the most, [`config::SPEED_MAX`].
    pub(crate) fn with_start_speed(mut self, speed: f32) -> Self {
        self.head_start = ramped_to(speed.clamp(config::SPEED, config::SPEED_MAX));
        self.run_time = self.head_start;
        self
    }

    /// The same game begun a few seconds short of where the freeway (two-way
    /// if `two_way`), down to two lanes past an exit on the right to a
    /// one-way road, comes down to the ground, a lane of the road it crosses
    /// merging in there ([`crate::road::Kind::Descent`]). The `--descent`
    /// flag.
    pub(crate) fn at_descent(mut self, two_way: bool) -> Self {
        use crate::road::{Kind, Side};
        self.road = self
            .road_for(2, two_way)
            .with_first_exit(Side::Right)
            .with_first_kind(Kind::BelowExit)
            .with_descent_next();
        let progress = ramp_progress(self.session_time);
        let descent = loop {
            if let Some(c) = self.road.crossings().find(|c| c.kind == Kind::Descent) {
                break *c;
            }
            let further = self.road.end() + 500.0;
            self.road.extend_to(further, progress);
        };
        self.s = descent.s - f64::from(config::DESCENT_START_LEAD);
        // In the middle lane, its way down open a while.
        let lane = config::LANES / 2;
        self.car.offset = Self::lane_x(lane);
        self.ramp_start = Some((lane, self.s + f64::from(config::DESCENT_START_LEAD) * 0.5));
        self
    }

    /// The same game begun a few seconds short of where a road on the ground
    /// (two-way if `two_way`) splits, its right lane leaving at the ground's
    /// level and the rest rising to the freeway's
    /// ([`crate::road::Kind::Ascent`]). The `--ascent` flag.
    pub(crate) fn at_ascent(mut self, two_way: bool) -> Self {
        use crate::road::Kind;
        self.road = self.road_for(1, two_way).with_ascent_next();
        let progress = ramp_progress(self.session_time);
        let ascent = loop {
            if let Some(c) = self.road.crossings().find(|c| c.kind == Kind::Ascent) {
                break *c;
            }
            let further = self.road.end() + 500.0;
            self.road.extend_to(further, progress);
        };
        self.s = ascent.s - f64::from(config::ASCENT_START_LEAD);
        // In the middle lane, its way up open a while.
        let lane = config::LANES / 2;
        self.car.offset = Self::lane_x(lane);
        self.ramp_start = Some((lane, self.s + f64::from(config::ASCENT_START_LEAD) * 0.5));
        self
    }

    /// The same game already `seconds` of driving into the session, so the
    /// road it lays has the curves of that far through their ramp: for the
    /// tests of the sharpest curves, and the demo recorder.
    #[allow(dead_code)]
    pub(crate) fn with_session_seconds(mut self, seconds: f32) -> Self {
        self.session_time = seconds;
        self
    }

    /// This frame's look: the sun or moon and sky, and how far the night lights
    /// are on: the day's, under the weather.
    pub(crate) fn look(&self) -> Look {
        self.weather.look(self.day.look())
    }

    /// This frame's air and sky beyond the sun: how far one sees through the
    /// weather, a rainbow after rain, a bolt of lightning.
    pub(crate) fn atmosphere(&self) -> Atmosphere {
        self.weather.atmosphere(&self.day.look())
    }

    /// The bearing the camera looks along, in degrees from north (`-Z`)
    /// toward east (`+X`): down the road.
    fn view_azimuth(&self) -> f32 {
        let ahead = Road::forward(self.camera_heading());
        ahead.x.atan2(-ahead.z).to_degrees().rem_euclid(360.0)
    }

    /// The car's forward speed this frame, in world units per second: the
    /// run's speed ([`Self::run_speed`]), up to [`config::BOOST_MAX`] times it
    /// while accelerating, and down to [`config::BRAKE_MIN`] of that while
    /// braking.
    pub(crate) fn current_speed(&self) -> f32 {
        self.free_speed().min(self.ramp_cap)
    }

    /// The car's speed with nothing to slow for but its brakes: the run's, up
    /// to [`config::BOOST_MAX`] times it while accelerating, down to
    /// [`config::BRAKE_MIN`] of that while braking.
    fn free_speed(&self) -> f32 {
        self.unbraked_speed() * (1.0 - (1.0 - config::BRAKE_MIN) * self.brake)
    }

    /// The car's speed before its brakes: the run's, up to
    /// [`config::BOOST_MAX`] times it while accelerating.
    fn unbraked_speed(&self) -> f32 {
        self.run_speed() * (1.0 + (config::BOOST_MAX - 1.0) * self.boost)
    }

    /// Slow for a ramp the car is going along (taken, or following its lane
    /// off the road), down to what its turn allows ([`ramp_limit`]) at
    /// [`config::RAMP_BRAKE`], and once off it, pick up again as fast. The
    /// run's own speed, and with it the score, carries on regardless.
    fn brake_for_ramps(&mut self, dt: f32) {
        let free = self.free_speed();
        let target = if lanes::on_ramp(&self.road, self.s, self.car.offset) {
            ramp_limit()
        } else {
            f32::INFINITY
        };
        let now = free.min(self.ramp_cap);
        let change = config::RAMP_BRAKE * dt;
        let next = if now > target {
            (now - change).max(target)
        } else {
            now + change
        };
        self.ramp_cap = if target.is_infinite() && next >= free {
            f32::INFINITY
        } else {
            next.min(target)
        };
    }

    /// The run's speed this frame, in world units per second: the car's speed
    /// before any accelerating, and what traffic cruises at its share of.
    ///
    /// The run gets harder as it goes: the base [`config::SPEED`] is multiplied by
    /// [`config::SPEED_RAMP`] for every [`config::SPEED_RAMP_SECONDS`] survived.
    /// The growth is continuous rather than stepped, so the car accelerates
    /// smoothly instead of lurching every five seconds, while still hitting exactly
    /// `×1.1` at each interval boundary. Clamped to [`config::SPEED_MAX`] — see
    /// that constant for why the ceiling is a correctness requirement, not just
    /// a difficulty choice. Bumps set it back: every one costs the run
    /// [`config::CRASH_BUMP_SLOWDOWN`] seconds of the speed-up, though never
    /// below the speed it started at.
    pub(crate) fn run_speed(&self) -> f32 {
        let ramped = self.run_time - self.ramp_lost;
        let factor = config::SPEED_RAMP.powf(ramped / config::SPEED_RAMP_SECONDS);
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

    /// The best score on the scoreboard ([`Self::scoreboard`]).
    pub(crate) fn best_score(&self) -> u64 {
        self.scoreboard.best()
    }

    /// The current run's score, in whole points.
    pub(crate) fn score(&self) -> u64 {
        self.points.max(0.0) as u64
    }

    /// The steering held this step, `-1` (full lock left) to `1` (full lock
    /// right): `-1` for `Left`, `1` for `Right`, `0` for both. **Held**, not
    /// pressed: the car steers for as long as a key is down (via
    /// [`InputState::is_key_down`](stickshift_core::InputState::is_key_down)).
    /// With neither key down, as far as a finger has the touch controls'
    /// wheel turned ([`crate::controls`]), a little turn steering a little.
    fn steering(&self, ctx: &EngineCtx) -> f32 {
        let input = ctx.input();
        let held = |key| if input.is_key_down(key) { 1.0 } else { 0.0 };
        if input.is_key_down(Key::Left) || input.is_key_down(Key::Right) {
            held(Key::Right) - held(Key::Left)
        } else {
            self.controls.steer()
        }
    }

    /// Whether the accelerator is held this step: `Up`, or the touch
    /// controls' gas pedal, for as long as it is down, unless the brake is
    /// too.
    fn accelerating(&self, ctx: &EngineCtx) -> bool {
        (ctx.input().is_key_down(Key::Up) || self.controls.gas()) && !self.braking(ctx)
    }

    /// Whether the brake is held this step: `Down`, or the touch controls'
    /// brake pedal, for as long as it is down.
    fn braking(&self, ctx: &EngineCtx) -> bool {
        ctx.input().is_key_down(Key::Down) || self.controls.brake()
    }

    /// Brake one step of `dt` seconds while `braking`, or let the brakes off:
    /// harder up to `1` over [`config::BRAKE_DOWN_SECONDS`], off over
    /// [`config::BRAKE_UP_SECONDS`]. Returns whether Down was held on past
    /// where the chase camera runs into the car: from full speed, after
    /// [`config::BRAKE_LIMIT`] held; with the brakes still part way on from
    /// before, sooner.
    fn brake(&mut self, braking: bool, dt: f32) -> bool {
        self.brake_lit = braking;
        if braking {
            let harder = self.brake + dt / config::BRAKE_DOWN_SECONDS;
            self.brake = harder.min(1.0);
            harder > config::BRAKE_LIMIT / config::BRAKE_DOWN_SECONDS + 1e-4
        } else {
            self.brake = (self.brake - dt / config::BRAKE_UP_SECONDS).max(0.0);
            false
        }
    }

    /// Build the boost one step of `dt` seconds while `accelerating`, or let it
    /// drain: up to `1` over [`config::BOOST_UP_SECONDS`], down to `0` over
    /// [`config::BOOST_DOWN_SECONDS`].
    fn accelerate(&mut self, accelerating: bool, dt: f32) {
        self.boost = if accelerating {
            (self.boost + dt / config::BOOST_UP_SECONDS).min(1.0)
        } else {
            (self.boost - dt / config::BOOST_DOWN_SECONDS).max(0.0)
        };
    }

    /// Rock the car's body one step of `dt` seconds on its springs, the boost
    /// having changed by `change` this step and the brakes by `braked`: nose
    /// down [`config::BRAKE_DIVE_DEG`] while `braking`, and up
    /// [`config::BRAKE_REBOUND_DEG`] as the brakes come off; otherwise toward
    /// [`config::SQUAT_DEG`] of nose lift while the boost builds,
    /// [`config::SQUAT_DIP_DEG`] of dip while it drains, and level, as a
    /// damped spring ([`config::SQUAT_HZ`], [`config::SQUAT_DAMPING`]) so
    /// pressing Up kicks the nose up past where it holds, and braking pitches
    /// it down past where it holds.
    fn squat(&mut self, change: f32, braking: bool, braked: f32, dt: f32) {
        let target = if braking {
            -config::BRAKE_DIVE_DEG
        } else if braked < 0.0 {
            config::BRAKE_REBOUND_DEG
        } else if change > 0.0 {
            config::SQUAT_DEG
        } else if change < 0.0 {
            -config::SQUAT_DIP_DEG
        } else {
            0.0
        }
        .to_radians();
        let omega = std::f32::consts::TAU * config::SQUAT_HZ;
        let pull = omega * omega * (target - self.pitch);
        let damp = 2.0 * config::SQUAT_DAMPING * omega * self.pitch_rate;
        self.pitch_rate += (pull - damp) * dt;
        self.pitch += self.pitch_rate * dt;
    }

    /// The player's car at `position`, turned to `rotation` on the road,
    /// rocked by its [`Self::pitch`]: tipped about the axle it rocks on, the
    /// rear one as its nose lifts and the front one as it dips, at the road,
    /// so its wheels stay down.
    fn rocked(&self, position: Vec3, rotation: Quat) -> (Vec3, Quat) {
        let tip = Quat::from_rotation_x(self.pitch);
        // A fitted car faces `-Z`: its rear axle is toward `+Z`.
        let axle = Vec3::new(
            0.0,
            config::CAR_BOTTOM,
            config::WHEELBASE / 2.0 * self.pitch.signum(),
        );
        (position + rotation * (axle - tip * axle), rotation * tip)
    }

    /// The player car's footprint on the road this step, in the road's frame
    /// measured from the player.
    pub(crate) fn player_footprint(&self) -> Footprint {
        Footprint::at(
            self.car.offset,
            0.0,
            self.player_car.footprint,
            self.car.heading,
        )
    }

    /// Whether the player's car touches a traffic car of model `variant` that
    /// stands `s` along the road and `offset` across it, turned to `heading`
    /// against the road: whether their footprints, each the size of its model
    /// and turned with its car, overlap ([`Footprint::overlaps`]).
    ///
    /// This is deliberately a *game* computation in the road's frame: it does
    /// **not** query the obstacles' physics bodies for contacts.
    pub(crate) fn hits(&self, s: f64, offset: f32, variant: usize, heading: f32) -> bool {
        let Some(model) = pick_model(&self.traffic_cars, variant) else {
            return false;
        };
        let ahead = (s - self.s) as f32;
        let traffic = Footprint::at(offset, ahead, model.footprint, heading);
        self.player_footprint().overlaps(&traffic)
    }

    /// The player's car as traffic sees it ([`traffic::Body`]), in the road's
    /// frame measured from the player.
    pub(crate) fn player_body(&self) -> traffic::Body {
        traffic::Body {
            at: Vec2::new(self.car.offset, 0.0),
            half: self.player_car.footprint,
            heading: self.car.heading,
            speed: self.current_speed(),
            lanes: [None, None],
        }
    }

    /// Drive the traffic one step ([`traffic::drive`]), then carry each car's
    /// transform and physics body to where it went.
    ///
    /// Traffic drives in the road's frame, measured from the player; each car's
    /// transform is put back into the world through the road where it stands,
    /// turned with the road there and its own heading against it.
    fn drive_traffic(&mut self, ctx: &mut EngineCtx, dt: f32) {
        self.take_exits(ctx);
        let mut entities = Vec::new();
        let (road, here) = (&self.road, self.s);
        // Until the player has the car, the title's traffic keeps to its lanes,
        // so the car's stays open; and while the car waits out of sight back
        // down the road, nothing makes way for it.
        let holding = self.title.is_some();
        let mut cars: Vec<Car> = ctx
            .world()
            .query::<(&TrafficVariant, &Driver, Option<&Cop>)>()
            .without::<&Chasing>()
            .iter()
            .filter_map(|(entity, (variant, driver, cop))| {
                let half = pick_model(&self.traffic_cars, variant.0)?.footprint;
                if driver.wrecked || !road.holds(driver.s) {
                    return None;
                }
                // Taking an exit (a cop never does): how far to the split.
                let hurry = lanes::nearing_exit(road, driver.s)
                    .filter(|&(lane, _)| driver.exits && cop.is_none() && driver.lane == lane)
                    .map(|(_, left)| left as f32);
                entities.push(entity);
                Some(Car {
                    id: entities.len() - 1,
                    driver: driver.clone(),
                    body: traffic::Body {
                        at: Vec2::new(driver.car.offset, -(driver.s - here) as f32),
                        half,
                        heading: driver.car.heading,
                        speed: driver.speed,
                        lanes: driver.lanes(),
                    },
                    curvature: road.curvature(driver.s) as f32,
                    rails: lanes::rails(road, driver.s),
                    joinable: if holding {
                        std::array::from_fn(|lane| lane == driver.lane)
                    } else {
                        lanes::joinable(road, driver.s)
                    },
                    shift: lanes::shift(road, driver.s),
                    hurry,
                    closing: {
                        let on = f64::from(driver.speed * config::TRAFFIC_CLOSING_LOOK);
                        !lanes::open(road, driver.s + on)[driver.lane]
                    },
                })
            })
            .collect();
        // A wreck, and the chasing cops (which the chase drives), are in the
        // traffic's way like any car, but drive themselves.
        let mut obstacles = self.wrecked_bodies(ctx);
        obstacles.extend(self.chaser_bodies(ctx));
        let player = if self.car_hidden() {
            traffic::Body {
                at: Vec2::new(0.0, f32::MAX),
                ..self.player_body()
            }
        } else {
            self.player_body()
        };
        traffic::drive(&mut cars, &player, &obstacles, self.run_speed(), dt);

        let mut bodies = Vec::new();
        for car in cars {
            let entity = entities[car.id];
            let pose = self.road.pose(car.driver.s);
            let position = self.road.world(
                pose.beside(f64::from(car.driver.car.offset)),
                config::PLAYER_Y + self.road.rise(car.driver.s),
            );
            let rotation = Road::rotation(pose.theta + f64::from(car.driver.car.heading))
                * grade(&self.road, car.driver.s);
            let Ok((t, driver, body)) = ctx.world_mut().query_one_mut::<(
                &mut TransformComponent,
                &mut Driver,
                Option<&PhysicsBodyComponent>,
            )>(entity) else {
                continue;
            };
            t.transform.position = position;
            t.transform.rotation = rotation;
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

    /// Send every traffic car still in an exit's lane where its ramp leaves
    /// down the ramp: its driver hands over to a [`RampRider`].
    fn take_exits(&mut self, ctx: &mut EngineCtx) {
        let road = &self.road;
        let exiting: Vec<(Entity, Crossing, Driver)> = ctx
            .world()
            .query::<&Driver>()
            .without::<&Cop>()
            .without::<&Chasing>()
            .iter()
            .filter(|(_, driver)| driver.exits)
            .filter_map(|(entity, driver)| {
                let (crossing, lane) = lanes::taking(road, driver.s)?;
                (driver.lane == lane && !driver.wrecked).then(|| (entity, crossing, driver.clone()))
            })
            .collect();
        for (entity, crossing, driver) in exiting {
            Self::ride_off(ctx, entity, crossing, driver);
        }
    }

    /// Take the traffic car `entity`, driven by `driver`, off the road onto
    /// the exit's ramp at `crossing`, from wherever along it the car is.
    fn ride_off(ctx: &mut EngineCtx, entity: Entity, crossing: Crossing, driver: Driver) {
        let t = lanes::along_ramp(driver.s - crossing.s);
        let at = lanes::ramp_point_on(crossing.kind, Ramp::Exit, crossing.side, t);
        let rider = RampRider {
            crossing,
            ramp: Ramp::Exit,
            t,
            speed: driver.speed,
            drift: driver.car.offset - at.x as f32,
            from: t,
            driver: Some(driver),
            mirrored: false,
        };
        let world = ctx.world_mut();
        let _ = world.remove_one::<Driver>(entity);
        let _ = world.insert_one(entity, rider);
    }

    /// Drive every car on a ramp one step: along the ramp at an easy speed
    /// (but down an exit at the run's own speed for its first
    /// [`config::RAMP_PACE_DISTANCE`]), down off the end of an exit (gone into
    /// the crossing road's traffic), and off the top of an entrance onto the
    /// road, where its waiting driver takes over in the lane it joins.
    fn drive_riders(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let shape = lanes::shape();
        let pace = self.run_speed();
        let mut gone = Vec::new();
        let mut joined = Vec::new();
        let mut bodies = Vec::new();
        for (entity, (t, rider, body)) in ctx.world_mut().query_mut::<(
            &mut TransformComponent,
            &mut RampRider,
            Option<&PhysicsBodyComponent>,
        )>() {
            let pacing = rider.ramp == Ramp::Exit
                && rider.t - rider.from < f64::from(config::RAMP_PACE_DISTANCE);
            let (cruise, speed_up) = match (rider.ramp, &rider.driver) {
                (Ramp::Entrance, Some(driver)) => (driver.share * pace, config::TRAFFIC_ACCEL),
                _ if pacing => (pace, config::RAMP_PACE_ACCEL),
                _ => (
                    (rider.speed * 0.98).max(config::RAMP_SPEED),
                    config::TRAFFIC_ACCEL,
                ),
            };
            let accel = (cruise - rider.speed).clamp(-config::TRAFFIC_BRAKE * dt, speed_up * dt);
            rider.speed += accel;
            rider.t += f64::from(rider.speed * dt);
            let (position, rotation) = rider.pose(&self.road);
            t.transform.position = position;
            t.transform.rotation = rotation;
            if let Some(body) = body {
                bodies.push((body.handle, position));
            }
            match rider.ramp {
                Ramp::Exit if rider.t >= shape.length - 1.0 => gone.push(entity),
                Ramp::Entrance if rider.t >= lanes::entrance_join() => joined.push(entity),
                _ => {}
            }
        }
        let physics = ctx.scene_mut().physics_mut();
        for (handle, position) in bodies {
            physics.set_translation(handle, position);
        }
        for entity in gone {
            ctx.scene_mut().despawn(entity);
        }
        for entity in joined {
            let world = ctx.world_mut();
            let Ok(rider) = world.remove_one::<RampRider>(entity) else {
                continue;
            };
            let Some(mut driver) = rider.driver else {
                continue;
            };
            let p = lanes::ramp_point_on(
                rider.crossing.kind,
                Ramp::Entrance,
                rider.crossing.side,
                rider.t,
            );
            driver.s = rider.crossing.s + p.u;
            driver.car.offset = p.x as f32;
            driver.car.heading = p.phi as f32;
            driver.speed = rider.speed;
            let _ = world.insert_one(entity, driver);
        }
    }

    /// Take the exit of the interchange at `crossing`: the road ahead becomes
    /// the ramp and the road it leads to ([`lanes::take_exit`]).
    ///
    /// The road left stays in the world as it was until it streams out: its
    /// lots ahead, the cars on it (which drive on along it as [`Ghost`]s), its
    /// ground. Of the interchange, the exit's own ramp stays until the road
    /// taken's lots stream in (for the stretch already streamed, a moment
    /// later), so none of it goes missing meanwhile ([`Self::kept_ramp`]),
    /// the cars coming up its entrance go, the cars going down its exit
    /// become the road taken's traffic, and the crossing road is cut where the
    /// road taken carries it on. The lots built ahead are laid
    /// again along the road taken, and the run's speed eases off by half
    /// ([`Self::ease_off`]).
    fn take_exit(&mut self, ctx: &mut EngineCtx, crossing: Crossing) {
        let interval = f64::from(ctx.scene().config().spawn_interval);
        self.kept_ramp = Some(crossing.index);
        let shape = lanes::shape();

        // Taking an exit loses the cops: they give up, and drive on along the
        // road left with the rest of the traffic. One on the player's tail
        // into the exit's lane, past where the road forks, never takes the
        // ramp: it hits the crash cushion at the gore.
        //
        // The rival never gives up: it follows the player into the exit's
        // lane wherever it is, and hits the cushion too.
        let sign = crossing.side.sign() as f32;
        let cushion = (crossing.s + shape.nose_u(), shape.split() * sign);
        let reach = self.police_half().x;
        let doomed: Vec<Entity> = ctx
            .world()
            .query::<(&Chasing, &Driver, Option<&Rival>)>()
            .iter()
            .filter(|(_, (_, driver, rival))| {
                rival.is_some()
                    || (driver.car.offset * sign > cushion.1 * sign - reach && driver.s < cushion.0)
            })
            .map(|(entity, _)| entity)
            .collect();
        if self.pursuit.is_some() {
            self.lose_cops(ctx, true);
        }
        if self.rage.take().is_some() {
            let rivals: Vec<Entity> = ctx
                .world()
                .query::<(&Rival, &Chasing)>()
                .iter()
                .map(|(entity, _)| entity)
                .collect();
            for entity in rivals {
                let _ = ctx.world_mut().remove_one::<Chasing>(entity);
            }
        }
        self.wake.clear();
        self.side_wrecks.clear();

        // The cars following the exit's ramp off the road in its lane go with
        // the player: never a cop, nor the rival.
        let following: Vec<(Entity, Driver)> = ctx
            .world()
            .query::<&Driver>()
            .without::<&Cop>()
            .without::<&Rival>()
            .iter()
            .filter(|(_, driver)| {
                lanes::leaving(&self.road, driver.s).is_some_and(|(c, lane)| {
                    c.index == crossing.index && driver.lane == lane && !driver.wrecked
                })
            })
            .map(|(entity, driver)| (entity, driver.clone()))
            .collect();
        for (entity, driver) in following {
            Self::ride_off(ctx, entity, crossing, driver);
        }
        // The rest of the traffic on the road left drives on along it.
        let drivers: Vec<(Entity, Driver)> = ctx
            .world()
            .query::<&Driver>()
            .iter()
            .map(|(entity, driver)| (entity, driver.clone()))
            .collect();
        for (entity, driver) in drivers {
            let doomed = doomed.contains(&entity);
            // One already past the cushion (the rival in front of the
            // player) swerves for the exit too late, into the barrier beside
            // it, where it is: kept between the road's rails there, its crash
            // played out on the road it stays on.
            let nose = f64::from(self.police_half().y);
            let past = doomed && driver.s + nose >= cushion.0;
            let (offset, cushion, beside) = if past {
                let held = driver.s.clamp(self.road.start(), self.road.end());
                let rails = lanes::rails(&self.road, held);
                let half = self.half_of(config::RIVAL_CAR).x;
                let offset = driver.car.offset.clamp(
                    rails.left + half,
                    (rails.right - half).max(rails.left + half),
                );
                (offset, Some((driver.s, offset)), Some(sign))
            } else {
                (driver.car.offset, doomed.then_some(cushion), None)
            };
            let world = ctx.world_mut();
            let _ = world.remove_one::<Driver>(entity);
            let _ = world.insert_one(
                entity,
                Ghost {
                    s: driver.s,
                    offset,
                    heading: driver.car.heading,
                    // A wreck stays where it is.
                    speed: if driver.wrecked { 0.0 } else { driver.speed },
                    cushion,
                    beside,
                },
            );
        }
        // The cars on this interchange's ramps.
        let riders: Vec<(Entity, RampRider)> = ctx
            .world()
            .query::<&RampRider>()
            .iter()
            .filter(|(_, rider)| rider.crossing.index == crossing.index)
            .map(|(entity, rider)| (entity, rider.clone()))
            .collect();
        let mut joining = Vec::new();
        for (entity, rider) in riders {
            match rider.ramp {
                Ramp::Exit if !rider.mirrored => {
                    joining.push((entity, rider.pose(&self.road).0, rider));
                }
                // Coming up its entrance, or leaving the other carriageway.
                _ => {
                    ctx.scene_mut().despawn(entity);
                }
            }
        }

        // The interchange's pieces drawn from lots already streamed in.
        let cut = shape.centre(shape.length).x.abs();
        for lot in self.live.iter_mut() {
            for slot in lot.extras.iter_mut() {
                let Some(extra) = slot else {
                    continue;
                };
                if extra.crossing != crossing.index {
                    continue;
                }
                match extra.piece {
                    Piece::Crossing => {
                        let piece = Lot {
                            road: &self.road,
                            centre: lot.lot as f64 * interval,
                            length: interval,
                        };
                        let (asphalt, concrete) = crossing_geometry(piece, &crossing, Some(cut));
                        let renderer = ctx.renderer();
                        renderer.destroy_mesh(extra.meshes.0);
                        renderer.destroy_mesh(extra.meshes.1);
                        extra.meshes = (
                            upload(renderer, asphalt, PipelineKind::Textured.vertex_layout()),
                            upload(renderer, concrete, color_layout()),
                        );
                        if let Some((a, b)) = extra.entities {
                            let world = ctx.world_mut();
                            for (entity, mesh) in [(a, extra.meshes.0), (b, extra.meshes.1)] {
                                if let Ok(mut drawn) = world.get::<&mut LotMesh>(entity) {
                                    drawn.0 = mesh;
                                }
                            }
                        }
                    }
                    Piece::Ramp(_) | Piece::Mirrored(_) => {}
                }
            }
        }

        // The road ahead becomes the ramp's. The player, a little way past
        // where it left, is wherever that is on it.
        let at = self.road.pose(self.s).beside(f64::from(self.car.offset));
        let heading = self.road.heading(self.s);
        self.old_road = Some(self.road.clone());
        lanes::take_exit(&mut self.road, &crossing);
        let left = crossing.s + shape.diverge();
        let (s, offset) = self.road.locate(at, self.s);
        self.s = s;
        self.car.offset = offset as f32;
        self.car.heading += (heading - self.road.heading(s)) as f32;

        // Lots built ahead for the road left are laid again along the road
        // taken, from the first past where it left.
        let renderer = ctx.renderer();
        for lot in self.prepared.drain(..) {
            free_lot(renderer, &lot);
        }
        self.next_lot = (left / interval).round() as i64 + 1;
        // Ground laid ahead along the road left is kept, as it was.
        let chunk = f64::from(config::TERRAIN_CHUNK);
        let from = (left / chunk).floor() as i64;
        while self.terrain.back().is_some_and(|c| c.index > from) {
            if let Some(chunk) = self.terrain.pop_back() {
                self.old_terrain.push(chunk);
            }
        }

        // The cars going down the exit go on along the road taken.
        for (entity, position, rider) in joining {
            let Some(mut driver) = rider.driver else {
                ctx.scene_mut().despawn(entity);
                continue;
            };
            let plane = self.road.plane(position);
            let (s, offset) = self.road.locate(plane, left + rider.t);
            driver.s = s;
            driver.car.offset = offset as f32;
            driver.car.heading = 0.0;
            driver.settle_in(lanes::edge_lane(crossing.side));
            // On a ramp of one lane the player could never get by a car
            // slower than it: these keep pace, and those ahead, from the
            // first, would go faster still (but traffic never outruns the
            // player), so they are never caught.
            (driver.share, driver.speed) = if s > self.s {
                (RAMP_AHEAD_SHARE, rider.speed.max(self.current_speed()))
            } else {
                (1.0, rider.speed)
            };
            let world = ctx.world_mut();
            let _ = world.remove_one::<RampRider>(entity);
            let _ = world.insert_one(entity, driver);
        }

        // Taking a ramp halves the run's speed, but never below where it
        // started.
        let speed = self.run_speed();
        let to = ramped_to((0.5 * speed).max(config::SPEED));
        self.slowing = Some((ramped_to(speed), to, 0.0));
    }

    /// Ease the run's speed-up back while a ramp taken slows it: over
    /// [`config::RAMP_SLOW_SECONDS`], from where it was to where the ramp
    /// takes it, then on again from there.
    fn ease_off(&mut self, dt: f32) {
        let Some((from, to, t)) = self.slowing else {
            return;
        };
        let t = t + dt;
        let q = (t / config::RAMP_SLOW_SECONDS).clamp(0.0, 1.0);
        let ramped = from + (to - from) * q * q * (3.0 - 2.0 * q);
        self.ramp_lost = self.run_time - ramped;
        self.slowing = (q < 1.0).then_some((from, to, t));
    }

    /// Take the cars coming the other way in their edge lane, past the nose
    /// of their carriageway's exit (the mirror of the road's entrance), off
    /// down it ([`RampRider::mirrored`]).
    fn oncoming_take_exits(&mut self, ctx: &mut EngineCtx) {
        let road = &self.road;
        let taking: Vec<(Entity, Crossing, Driver)> = ctx
            .world()
            .query::<&Oncoming>()
            .iter()
            .filter_map(|(entity, oncoming)| {
                let driver = &oncoming.driver;
                let (c, lane) = lanes::oncoming_taking(road, driver.s)?;
                (driver.lane == lane && driver.exits).then(|| (entity, c, driver.clone()))
            })
            .collect();
        for (entity, crossing, driver) in taking {
            let Some(m) = lanes::mirror_line(road, crossing.s) else {
                continue;
            };
            let Some(median) = road.two_way(driver.s) else {
                continue;
            };
            // Where it is across the road, and on the exit's ramp turned half
            // round, how far along.
            let across = median.sign() as f32 * lanes::far_centre() - driver.car.offset;
            let t = lanes::along_ramp(-(driver.s - crossing.s));
            let at = lanes::ramp_point_on(crossing.kind, Ramp::Exit, crossing.side, t);
            let rider = RampRider {
                crossing,
                ramp: Ramp::Exit,
                t,
                speed: driver.speed,
                drift: (2.0 * f64::from(m) - at.x - f64::from(across)) as f32,
                from: t,
                driver: None,
                mirrored: true,
            };
            let world = ctx.world_mut();
            let _ = world.remove_one::<Oncoming>(entity);
            let _ = world.insert_one(entity, rider);
        }
    }

    /// Drive the cars left on the road the player turned off ([`Ghost`]s) on
    /// along it, until they stream out or run past what of it was laid.
    fn drive_ghosts(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let Some(old) = &self.old_road else {
            return;
        };
        let mut gone = Vec::new();
        let mut bodies = Vec::new();
        let mut struck = Vec::new();
        let reach = self.police_half().y;
        for (entity, (t, ghost, body)) in ctx.world_mut().query_mut::<(
            &mut TransformComponent,
            &mut Ghost,
            Option<&PhysicsBodyComponent>,
        )>() {
            if let Some((at, across)) = ghost.cushion {
                // Swerving for the road it stays on, too late...
                let swerve = config::COP_SIDE_SPEED * dt;
                ghost.offset += (across - ghost.offset).clamp(-swerve, swerve);
                if ghost.s + f64::from(reach) >= at {
                    // ...into the cushion.
                    struck.push((entity, *ghost));
                    continue;
                }
            }
            ghost.s += f64::from(ghost.speed * dt);
            if !old.holds(ghost.s) {
                gone.push(entity);
                continue;
            }
            let pose = old.pose(ghost.s);
            let position = old.world(
                pose.beside(f64::from(ghost.offset)),
                config::PLAYER_Y + old.rise(ghost.s),
            );
            t.transform.position = position;
            t.transform.rotation = Road::rotation(pose.theta + f64::from(ghost.heading));
            if let Some(body) = body {
                bodies.push((body.handle, position));
            }
        }
        let physics = ctx.scene_mut().physics_mut();
        for (handle, position) in bodies {
            physics.set_translation(handle, position);
        }
        for entity in gone {
            ctx.scene_mut().despawn(entity);
        }
        for (entity, ghost) in struck {
            self.crash_into_cushion(ctx, entity, ghost);
        }
    }

    /// The cop `entity`, driving as `ghost` along the road the player left, has
    /// hit the crash cushion at the exit's gore head on: a crash as hard as the
    /// player's would be at its speed, thrown off the cushion and played out
    /// on that road ([`Self::old_wrecks`]), with its crash's sound and its
    /// steam, smoke or flames, and a bonus.
    fn crash_into_cushion(&mut self, ctx: &mut EngineCtx, entity: Entity, ghost: Ghost) {
        let Some(old) = &self.old_road else {
            return;
        };
        let rival = ctx.world().get::<&Rival>(entity).is_ok();
        let variant = if rival {
            config::RIVAL_CAR
        } else {
            config::POLICE_CAR
        };
        let Some(model) = pick_model(&self.traffic_cars, variant) else {
            return;
        };
        let mut car = Wrecked::driving(
            Who::Traffic(entity),
            old,
            ghost.s,
            ghost.offset,
            ghost.heading,
            ghost.speed,
            0.0,
            model.footprint,
            model.half_height,
        );
        let hit = magnitude(ghost.speed, Struck::Car { square: 1.0 });
        let forward = car.forward();
        let (normal, point) = match ghost.beside {
            // Into the barrier on the exit's side, its corner first.
            Some(sign) => {
                let out = DVec2::new(forward.y, -forward.x) * f64::from(sign);
                let corner = car.at
                    + out * f64::from(model.footprint.x)
                    + forward * f64::from(model.footprint.y);
                (-out, corner)
            }
            // Head on into the cushion.
            None => (-forward, car.at + forward * f64::from(model.footprint.y)),
        };
        car.crash_into(normal, point, f64::from(hit - config::CRASH_MAGNITUDE));
        let _ = ctx.world_mut().remove_one::<Ghost>(entity);
        self.old_wrecks.push(Wreck::new(vec![car], 0.0));
        let tier = CrashTier::of(hit);
        self.crash_sound(ctx, tier);
        self.ignite_cop(ctx, entity, tier);
        if rival {
            let points = self.pay(config::RIVAL_CRASH_POINTS, BonusKind::RivalCrash);
            println!("the rival hit the barrier — +{points}");
        } else {
            let points = self.pay(config::COP_CRASH_POINTS, BonusKind::CopCrash);
            println!("a cop hit the barrier — +{points}");
        }
    }

    /// Play the crashes on the road the player left on one step
    /// ([`Self::old_wrecks`]), putting each car where its wreck has it, until
    /// they come to rest.
    fn step_old_wrecks(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let Some(old) = &self.old_road else {
            self.old_wrecks.clear();
            return;
        };
        let mut sparks = Vec::new();
        for wreck in &mut self.old_wrecks {
            wreck.step(old, dt);
            for spark in std::mem::take(&mut wreck.sparks) {
                let (s, _) = old.locate(spark.at, wreck.cars[0].s);
                let at = old.world(spark.at, ROAD_SURFACE_Y + old.rise(s) + spark.height);
                let velocity = Vec3::new(spark.velocity.x as f32, 0.0, -spark.velocity.y as f32);
                sparks.push((at, velocity, spark.count));
            }
            for car in &wreck.cars {
                let Who::Traffic(entity) = car.who else {
                    continue;
                };
                let (position, rotation) = car.transform(old);
                if let Ok(mut t) = ctx.world_mut().get::<&mut TransformComponent>(entity) {
                    t.transform.position = position;
                    t.transform.rotation = rotation;
                }
            }
        }
        self.old_wrecks.retain(|wreck| {
            wreck.still < config::CRASH_HOLD_SECONDS && wreck.time < config::CRASH_SECONDS
        });
        for (at, velocity, count) in sparks {
            self.throw_sparks(ctx, at, velocity, count);
        }
    }

    /// Drive the traffic on a two-way road's other carriageway one step
    /// ([`Oncoming`]): the same traffic as the road's own, in that
    /// carriageway's frame, among themselves alone (the median keeps them
    /// and the player apart). A car that reaches road no longer two-way, or
    /// not laid, is gone.
    fn drive_oncoming(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let road = &self.road;
        let here = self.s;
        let mut entities = Vec::new();
        let mut gone = Vec::new();
        let mut cars: Vec<Car> = Vec::new();
        for (entity, (variant, oncoming)) in
            ctx.world().query::<(&TrafficVariant, &Oncoming)>().iter()
        {
            let driver = &oncoming.driver;
            if !road.holds(driver.s) || road.two_way(driver.s).is_none() {
                gone.push(entity);
                continue;
            }
            let Some(model) = pick_model(&self.traffic_cars, variant.0) else {
                continue;
            };
            entities.push(entity);
            let hurry = lanes::oncoming_nearing_exit(road, driver.s)
                .filter(|&(lane, _)| driver.exits && driver.lane == lane)
                .map(|(_, left)| left as f32);
            cars.push(Car {
                id: entities.len() - 1,
                driver: driver.clone(),
                // Ahead of it is down the road: back toward the player.
                body: traffic::Body {
                    at: Vec2::new(driver.car.offset, (driver.s - here) as f32),
                    half: model.footprint,
                    heading: driver.car.heading,
                    speed: driver.speed,
                    lanes: driver.lanes(),
                },
                curvature: -road.curvature(driver.s) as f32,
                // Its carriageway mirrors the road's own: in its own frame,
                // the same rails and lanes where it is.
                rails: lanes::rails(road, driver.s),
                joinable: lanes::joinable(road, driver.s),
                shift: lanes::oncoming_shift(road, driver.s),
                hurry,
                closing: false,
            });
        }
        // The player, as far as they are concerned: nowhere near, at its speed
        // (no traffic drives faster than the player), its brakes aside: the
        // other carriageway's traffic does not slow when the player does.
        let player = traffic::Body {
            at: Vec2::new(1.0e4, 0.0),
            speed: self.unbraked_speed().min(self.ramp_cap),
            ..self.player_body()
        };
        let before: Vec<f64> = cars.iter().map(|car| car.driver.s).collect();
        traffic::drive(&mut cars, &player, &[], self.run_speed(), dt);

        let mut bodies = Vec::new();
        for mut car in cars {
            // It drove the other way: as far down the road as traffic thinks
            // it went up.
            let was = before[car.id];
            car.driver.s = was - (car.driver.s - was);
            let entity = entities[car.id];
            let Some(median) = road.two_way(car.driver.s) else {
                gone.push(entity);
                continue;
            };
            let oncoming = Oncoming { driver: car.driver };
            let (position, rotation) = oncoming.pose(road, median);
            let Ok((t, slot, body)) = ctx.world_mut().query_one_mut::<(
                &mut TransformComponent,
                &mut Oncoming,
                Option<&PhysicsBodyComponent>,
            )>(entity) else {
                continue;
            };
            t.transform.position = position;
            t.transform.rotation = rotation;
            *slot = oncoming;
            if let Some(body) = body {
                bodies.push((body.handle, position));
            }
        }
        let physics = ctx.scene_mut().physics_mut();
        for (handle, position) in bodies {
            physics.set_translation(handle, position);
        }
        for entity in gone {
            ctx.scene_mut().despawn(entity);
        }
        // Past the nose of their carriageway's exit, off down it.
        self.oncoming_take_exits(ctx);
    }

    /// Move the sparks' floor to the road's surface where the player is, when
    /// the road has climbed or dropped.
    fn keep_sparks_on_the_road(&mut self, ctx: &mut EngineCtx) {
        let rise = self.road.rise(self.s);
        if (rise - self.spark_rise).abs() < 0.2 {
            return;
        }
        self.spark_rise = rise;
        if let Some(sparks) = self.sparks {
            ctx.renderer().set_emitter(sparks, &spark_params(rise));
        }
    }

    /// The traffic cars in a crash as traffic sees them ([`traffic::Body`]):
    /// cars stopped or sliding on the road, to brake for. The player's own car
    /// is traffic's player already.
    fn wrecked_bodies(&self, ctx: &EngineCtx) -> Vec<traffic::Body> {
        ctx.world()
            .query::<(&TrafficVariant, &Driver)>()
            .iter()
            .filter(|(_, (_, driver))| driver.wrecked)
            .filter_map(|(_, (variant, driver))| {
                let half = pick_model(&self.traffic_cars, variant.0)?.footprint;
                Some(traffic::Body {
                    at: Vec2::new(driver.car.offset, -(driver.s - self.s) as f32),
                    half,
                    heading: driver.car.heading,
                    speed: driver.speed,
                    lanes: [None, None],
                })
            })
            .collect()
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
    /// Called as the first run begins only: on the `Ready → Playing` transition, the
    /// first Space press, so the title screen is silent and the music comes up with
    /// the first metre of road; or opening on the title, as the player takes the car
    /// it drove in ([`Self::take_control`]), where it cuts in as the engine's
    /// crescendo drops. From there it **keeps playing for the rest of the session**
    /// (but for quitting a run from the pause menu, which stops it under the main
    /// menu, [`Self::back_to_the_menu`]): a crash
    /// does not stop it and a replay does not restart it. The alternative (stop on
    /// crash, restart on replay) was rejected because it cuts the track mid-phrase
    /// every time and restarts it from the top on every retry, which in an endless
    /// runner you retry constantly is far more noticeable than a bed that simply
    /// keeps going under the game-over banner.
    ///
    /// The practical consequence is that this must never be reached twice with the
    /// loop already running, or the player hears two copies of the track drifting
    /// apart. Two independent things prevent that: the demo only calls it as the
    /// first run begins (and never returns to `Ready`), and the engine's audio
    /// layer has a single loop channel where re-asking for the sound already looping
    /// starts nothing. `audio.loop_starts()` counts the starts that really happened,
    /// which is what the test pins.
    ///
    /// The freeway's traffic comes up with it, under it, on an audio layer of its
    /// own (layers loop beside the loop channel), and the same way: once a
    /// session, kept running across crashes and replays. Opening on the title,
    /// it is already playing: the title's own sound ([`Self::title_step`]).
    fn start_music(&mut self, ctx: &mut EngineCtx) {
        let Some(sounds) = &self.sounds else {
            return;
        };
        ctx.audio().play_looping(sounds.music, config::MUSIC_VOLUME);
        // The freeway's ambience comes up with it, under it, the same way: once.
        self.start_traffic(ctx, config::TRAFFIC_VOLUME);
    }

    /// Start the freeway's ambience at `volume`, if it is not playing yet: once
    /// a session, under the music, or on the title before it.
    fn start_traffic(&mut self, ctx: &mut EngineCtx, volume: Volume) {
        let Some(sounds) = &self.sounds else {
            return;
        };
        if self.traffic_layer.is_none() {
            self.traffic_layer = Some(ctx.audio().play_layer(sounds.traffic, volume));
        }
    }

    /// Start the engine: its hum, and its roar, silent until Up is held. Each
    /// run starts it; a crash stops it ([`Self::stop_engine`]).
    fn start_engine(&mut self, ctx: &mut EngineCtx) {
        let Some(sounds) = &self.sounds else {
            return;
        };
        if self.engine.is_some() {
            return;
        }
        let audio = ctx.audio();
        self.engine = Some(EngineLayers {
            hum: audio.play_layer(sounds.engine_hum, config::ENGINE_HUM_VOLUME),
            roar: audio.play_layer(sounds.engine_roar, Volume::SILENT),
        });
        self.roaring = false;
    }

    /// Stop the engine, dying away over [`config::ENGINE_STOP_FADE`]: the car
    /// has crashed.
    fn stop_engine(&mut self, ctx: &mut EngineCtx) {
        if let Some(engine) = self.engine.take() {
            let fade = Duration::from_secs_f32(config::ENGINE_STOP_FADE);
            ctx.audio().stop_layer(engine.hum, fade);
            ctx.audio().stop_layer(engine.roar, fade);
        }
        self.roaring = false;
    }

    /// The engine's roar this step: fading in over the hum as Up is held, and
    /// away once it is let go; and a tyre chirp as Up is `pressed`.
    fn engine_sounds(&mut self, ctx: &mut EngineCtx, pressed: bool) {
        let Some(engine) = self.engine else {
            return;
        };
        let roaring = self.accelerating(ctx);
        if roaring != self.roaring {
            let (rise, fall) = config::ENGINE_ROAR_FADE;
            let (level, fade) = if roaring {
                (config::ENGINE_ROAR_VOLUME, rise)
            } else {
                (Volume::SILENT, fall)
            };
            ctx.audio()
                .set_layer_volume(engine.roar, level, Duration::from_secs_f32(fade));
            self.roaring = roaring;
        }
        if pressed {
            self.play_variant(ctx, |sounds| &sounds.chirps, config::CHIRP_VOLUME);
        }
    }

    /// The brakes' screech this step: a tyre skid looped from the moment Down
    /// is held, dying away over [`config::BRAKE_SCREECH_FADE`] once it is let
    /// go.
    fn brake_sounds(&mut self, ctx: &mut EngineCtx, braking: bool) {
        if braking && self.screech.is_none() {
            let Some(sounds) = &self.sounds else {
                return;
            };
            if sounds.skids.is_empty() {
                return;
            }
            let sound = sounds.skids[self.picks as usize % sounds.skids.len()];
            self.picks = self.picks.wrapping_add(1);
            self.screech = Some(ctx.audio().play_layer(sound, config::BRAKE_SCREECH_VOLUME));
        } else if !braking {
            self.stop_screech(ctx);
        }
    }

    /// Stop the brakes' screech, if it is playing.
    fn stop_screech(&mut self, ctx: &mut EngineCtx) {
        if let Some(screech) = self.screech.take() {
            let fade = Duration::from_secs_f32(config::BRAKE_SCREECH_FADE);
            ctx.audio().stop_layer(screech, fade);
        }
    }

    /// Play one of a set of variant sounds, taking turns, at `volume`.
    fn play_variant(
        &mut self,
        ctx: &mut EngineCtx,
        set: impl Fn(&Sounds) -> &Vec<SoundHandle>,
        volume: Volume,
    ) {
        let Some(sounds) = &self.sounds else {
            return;
        };
        let variants = set(sounds);
        if variants.is_empty() {
            return;
        }
        let sound = variants[self.picks as usize % variants.len()];
        self.picks = self.picks.wrapping_add(1);
        ctx.audio().play_once(sound, volume);
    }

    /// Turn on the wreck's effects for a crash of `tier`: steam for a low one,
    /// black smoke for a medium one, and black smoke and flames for a high one.
    fn ignite_wreck(&mut self, ctx: &mut EngineCtx, tier: Option<CrashTier>) {
        self.crash_tier = tier;
        if let Some(fx) = self.wreck_fx {
            light_wreck_fx(ctx, fx, tier);
        }
    }

    /// Light the wrecked cop `entity`'s steam, smoke or flames, as hard as its
    /// crash's `tier`, from the spare sets, if one is left.
    fn ignite_cop(&mut self, ctx: &mut EngineCtx, entity: Entity, tier: CrashTier) {
        if let Some(fx) = self.cop_fx_spare.pop() {
            light_wreck_fx(ctx, fx, Some(tier));
            self.cop_fx.push((entity, fx, tier));
        }
    }

    /// Put each wrecked cop's steam, smoke or flames under its bonnet, where
    /// its car is now, moving with its wreck; and put out (and spare again)
    /// those of a cop no longer on the road.
    fn place_cop_fx(&mut self, ctx: &mut EngineCtx) {
        let Some(police) = pick_model(&self.traffic_cars, config::POLICE_CAR) else {
            return;
        };
        let half = Vec3::new(police.footprint.x, police.half_height, police.footprint.y);
        let mut gone = Vec::new();
        for (i, &(entity, fx, tier)) in self.cop_fx.iter().enumerate() {
            let Ok(t) = ctx
                .world()
                .get::<&TransformComponent>(entity)
                .map(|t| t.transform)
            else {
                gone.push(i);
                continue;
            };
            let moving = self
                .side_wrecks
                .iter()
                .chain(&self.old_wrecks)
                .flat_map(|wreck| &wreck.cars)
                .find(|car| car.who == Who::Traffic(entity))
                .map_or(Vec3::ZERO, |car| {
                    Vec3::new(
                        car.velocity.x as f32,
                        car.rise as f32,
                        -car.velocity.y as f32,
                    )
                });
            let (at, smoke_at) = bonnet(t.position, t.rotation, half, tier);
            let renderer = ctx.renderer();
            for (emitter, at) in [(fx.steam, at), (fx.smoke, smoke_at), (fx.flames, at)] {
                renderer.place_emitter(emitter, &Transform::from_position(at), moving);
            }
        }
        for i in gone.into_iter().rev() {
            let (_, fx, _) = self.cop_fx.swap_remove(i);
            light_wreck_fx(ctx, fx, None);
            self.cop_fx_spare.push(fx);
        }
    }

    /// Put out every wreck's steam, smoke and flames, the player's and the
    /// cops', the plumes already in the air gone at once ([`snuff_wreck_fx`]):
    /// the run is over, and the next must not see the last one's smoke.
    fn snuff_wrecks(&mut self, ctx: &mut EngineCtx) {
        self.crash_tier = None;
        if let Some(fx) = self.wreck_fx {
            self.wreck_fx = Some(snuff_wreck_fx(ctx, fx));
        }
        let cops: Vec<WreckFx> = std::mem::take(&mut self.cop_fx)
            .into_iter()
            .map(|(_, fx, _)| fx)
            .chain(std::mem::take(&mut self.cop_fx_spare))
            .collect();
        self.cop_fx_spare = cops.into_iter().map(|fx| snuff_wreck_fx(ctx, fx)).collect();
    }

    /// Play a crash's sound, by its `tier`: the low crash's crunch, or a
    /// medium or high one's smash.
    fn crash_sound(&self, ctx: &mut EngineCtx, tier: CrashTier) {
        if let Some(sounds) = &self.sounds {
            let (crash, volume) = match tier {
                CrashTier::Low => (sounds.crash_low, config::CRASH_LOW_VOLUME),
                CrashTier::Medium | CrashTier::High => {
                    (sounds.crash_high, config::CRASH_HIGH_VOLUME)
                }
            };
            ctx.audio().play_once(crash, volume);
        }
    }

    /// Put the wreck's emitters under the player's wrecked car's bonnet, moving
    /// with it, turned upright so its plumes rise.
    ///
    /// A car on its side or its roof has its bonnet down by the road, inside
    /// the body, where the body would hide the flames: the emitters rise to sit
    /// as far under the body's top as the bonnet sits under the roof of a car
    /// on its wheels.
    fn place_wreck_fx(&self, ctx: &mut EngineCtx) {
        let (Some(fx), Some(car)) = (self.wreck_fx, self.wreck.as_ref().and_then(Wreck::player))
        else {
            return;
        };
        let (position, rotation) = car.transform(&self.road);
        let half = Vec3::new(
            self.player_car.footprint.x,
            self.player_car.half_height,
            self.player_car.footprint.y,
        );
        let tier = self.crash_tier.unwrap_or(CrashTier::Low);
        let (at, smoke_at) = bonnet(position, rotation, half, tier);
        let velocity = Vec3::new(
            car.velocity.x as f32,
            car.rise as f32,
            -car.velocity.y as f32,
        );
        let renderer = ctx.renderer();
        for (emitter, at) in [(fx.steam, at), (fx.smoke, smoke_at), (fx.flames, at)] {
            renderer.place_emitter(emitter, &Transform::from_position(at), velocity);
        }
    }

    /// End the run once its crash has played out: record the best score,
    /// report it, and enter `GameOver`.
    ///
    /// The world is left frozen (the wreck stays where it came to rest) until the
    /// player hits the replay key; the HUD shows the final score on the
    /// game-over screen.
    /// The crash has played out, or been skipped: with a spare life, the car
    /// is put back on the road and the run goes on ([`Self::revive`]); without
    /// one, the run is over.
    fn crash_over(&mut self, ctx: &mut EngineCtx) {
        if self.lives > 0 {
            self.revive(ctx);
        } else {
            self.game_over();
        }
    }

    /// Spend a spare life: the car, out of its wreck, is back on the road
    /// where it came to rest, in the open lane nearest it, straight down the
    /// road, at the run's speed, and the run goes on. Its score, its distance
    /// and its speed are its own still; only the crash is undone.
    ///
    /// - The traffic the crash caught plays on by itself ([`Self::side_wrecks`]),
    ///   and the car's own steam, smoke or fire dies down.
    /// - The camera, left drifting (or run into the car), is straight back
    ///   behind it, its lens whole.
    /// - Any chase is over: the cops lose the car in the wreck, and the rival
    ///   calms down.
    /// - For [`config::REVIVE_SECONDS`] it flickers ([`Self::player_shown`])
    ///   and the traffic passes through it, so it is not caught again in the
    ///   wreck it came out of or by the next car along.
    fn revive(&mut self, ctx: &mut EngineCtx) {
        self.lives -= 1;
        if let Some(mut wreck) = self.wreck.take() {
            wreck.cars.retain(|car| car.who != Who::Player);
            if !wreck.cars.is_empty() {
                self.side_wrecks.push(wreck);
            }
        }
        self.ram = None;
        self.camera_drift = Vec3::ZERO;
        self.camera_lag = 0.0;
        self.keep_title_view(ctx);
        self.lose_cops(ctx, false);
        self.rage = None;

        let lane = lanes::nearest_open(&self.road, self.s, self.car.offset);
        self.car = CarState {
            offset: Self::lane_x(lane),
            ..CarState::default()
        };
        self.place_player(ctx);
        let (at, forward) = (self.player_position(), Road::forward(self.camera_heading()));
        let (position, target) = (
            self.chase.desired_position(at, forward),
            self.chase.desired_target(at),
        );
        let camera = ctx.camera_mut();
        camera.set_position(position);
        camera.set_target(target);

        self.ignite_wreck(ctx, None);
        self.start_engine(ctx);
        self.slowing = None;
        self.ramp_cap = f32::INFINITY;
        self.bump_cooldown = 0.0;
        self.boost = 0.0;
        (self.brake, self.brake_lit) = (0.0, false);
        self.stop_screech(ctx);
        (self.pitch, self.pitch_rate) = (0.0, 0.0);
        self.skid_held = 0.0;
        self.revived = config::REVIVE_SECONDS;
        self.state = GameState::Playing;
        println!("revived by a spare life — {} left", self.lives);
    }

    fn game_over(&mut self) {
        let score = self.score();
        self.new_best = beats_best(score, self.best_score());
        self.state = GameState::GameOver;
        self.over_wheel = Wheel::list(OverChoice::ALL.len(), 0);
        self.record_run(score);
        let placed = self
            .placed
            .map(|row| format!(" — {} on the scoreboard", config::SCOREBOARD_RANKS[row]))
            .unwrap_or_default();
        println!(
            "GAME OVER — score {score}{placed} — best {}. RESTART or QUIT.",
            self.best_score()
        );
    }

    /// The run has ended against the traffic cars `hit` (none for a guardrail),
    /// `punch` harder than a hit only just hard enough to end it: hand the
    /// player's car and theirs over to a crash ([`crate::crash`]) as they were
    /// moving at the start of this step, `before` the player's car moved into
    /// them, play the impact, and enter `Crashing`.
    ///
    /// This is the run's single **edge** from live to ended, which is what makes
    /// it the right place for a one-shot: the very next `update` plays the crash
    /// on and never runs the collision test that led here. So the impact plays
    /// once per crash, not every frame of it — a test pins that, because
    /// "trigger a sound from a state instead of from the transition into it" is
    /// the classic way to get a machine-gun sound effect.
    fn crash(
        &mut self,
        ctx: &mut EngineCtx,
        before: (f64, CarState),
        speed: f32,
        hit: &[Entity],
        punch: f32,
    ) {
        let tier = CrashTier::of(punch + config::CRASH_MAGNITUDE);
        self.crash_sound(ctx, tier);
        self.stop_engine(ctx);
        self.stop_screech(ctx);
        self.stop_tyres(ctx);
        self.doubled = false;
        self.brake_lit = false;
        (self.s, self.car) = before;
        let mut player = Wrecked::driving(
            Who::Player,
            &self.road,
            self.s,
            self.car.offset,
            self.car.heading,
            speed,
            self.car.turning(speed),
            self.player_car.footprint,
            self.player_car.half_height,
        );
        // Rocked as it was on its springs.
        player.tilt = DQuat::from_rotation_x(f64::from(self.pitch));
        player.tumble.x = f64::from(self.pitch_rate);
        let mut wreck = Wreck::new(vec![player], punch);
        for &entity in hit {
            self.wreck_car(ctx, &mut wreck, entity);
        }
        // The camera drifts on as the car was moving, and stops following it.
        let ahead = player.velocity;
        self.camera_drift = Vec3::new(ahead.x as f32, 0.0, -ahead.y as f32);
        self.wreck = Some(wreck);
        self.place_player(ctx);
        self.ignite_wreck(ctx, Some(tier));
        self.place_wreck_fx(ctx);
        self.state = GameState::Crashing;
    }

    /// Bring the traffic car `entity` into `wreck` as it is moving now: its
    /// driver lets go, and the wreck moves it from here on.
    fn wreck_car(&self, ctx: &mut EngineCtx, wreck: &mut Wreck, entity: Entity) {
        let Ok((driver, variant)) = ctx
            .world_mut()
            .query_one_mut::<(&mut Driver, &TrafficVariant)>(entity)
        else {
            return;
        };
        let Some(model) = pick_model(&self.traffic_cars, variant.0) else {
            return;
        };
        driver.wrecked = true;
        wreck.join(Wrecked::driving(
            Who::Traffic(entity),
            &self.road,
            driver.s,
            driver.car.offset,
            driver.car.heading,
            driver.speed,
            driver.car.turning(driver.speed),
            model.footprint,
            model.half_height,
        ));
    }

    /// Play the crash on one step: the wreck moves, every car in it is put where
    /// it went (on the road, for the rest of the game to read), a traffic car it
    /// has reached joins it, the rest of the traffic drives on and brakes for
    /// it, and the camera drifts to a stop. A beat after every car has come to
    /// rest ([`config::CRASH_HOLD_SECONDS`]), or once [`config::CRASH_SECONDS`]
    /// have passed, the run is over.
    fn crash_step(&mut self, ctx: &mut EngineCtx, dt: f32) {
        // The touch controls come to rest: the wheel straight, the pedals up.
        self.controls.animate(0.0, false, false, dt);
        if let Some(chase) = &mut self.pursuit {
            chase.time += dt;
        }
        let Some(mut wreck) = self.wreck.take() else {
            self.crash_over(ctx);
            return;
        };
        wreck.step(&self.road, dt);
        for spark in std::mem::take(&mut wreck.sparks) {
            self.throw_wreck_sparks(ctx, &spark);
        }
        self.wreck = Some(wreck);
        self.place_wreck_fx(ctx);
        let Some(mut wreck) = self.wreck.take() else {
            return;
        };

        // Every car where the wreck put it: the player's through how far along
        // and across the road it is, the traffic's transforms directly.
        for car in &wreck.cars {
            match car.who {
                Who::Player => {
                    let (s, offset) = self.road.locate(car.at, car.s);
                    self.s = s;
                    self.car.offset = offset as f32;
                    self.car.heading = (car.heading - self.road.heading(s)) as f32;
                    self.car.wheel = 0.0;
                }
                Who::Traffic(entity) => self.place_wrecked(ctx, entity, car),
            }
        }

        // A traffic car the wreck has reached joins it.
        let reached: Vec<Entity> = ctx
            .world()
            .query::<(&Driver, &TrafficVariant)>()
            .iter()
            .filter(|(_, (driver, variant))| {
                let Some(model) = pick_model(&self.traffic_cars, variant.0) else {
                    return false;
                };
                if driver.wrecked || !self.road.holds(driver.s) {
                    return false;
                }
                let pose = self.road.pose(driver.s);
                let at = pose.beside(f64::from(driver.car.offset));
                let heading = pose.theta + f64::from(driver.car.heading);
                wreck.reaches(at, heading, model.footprint, model.half_height)
            })
            .map(|(entity, _)| entity)
            .collect();
        for entity in reached {
            self.wreck_car(ctx, &mut wreck, entity);
        }
        let over = wreck.still >= config::CRASH_HOLD_SECONDS || wreck.time >= config::CRASH_SECONDS;
        self.wreck = Some(wreck);

        self.rebase(ctx);
        self.place_player(ctx);
        // A cop's wreck plays on by itself: it cannot hurt the player.
        self.step_side_wrecks(ctx, dt);
        self.step_old_wrecks(ctx, dt);
        self.place_cop_fx(ctx);
        self.drift_camera(ctx, dt);
        // The wreck slid on away from the camera: keep what it can still see.
        self.camera_lag = self.lag_of_camera(ctx);
        self.keep_title_view(ctx);
        self.stream_road(ctx, false);
        self.drive_traffic(ctx, dt);
        self.drive_riders(ctx, dt);
        self.drive_ghosts(ctx, dt);
        self.drive_oncoming(ctx, dt);
        if over {
            self.crash_over(ctx);
        }
    }

    /// The chase camera through a crash: it drifts on with the speed it had,
    /// slowing to a stop over [`config::CRASH_CAMERA_HALF_LIFE`], and keeps
    /// looking at the car as the wreck slides on.
    fn drift_camera(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let fade = (-dt * std::f32::consts::LN_2 / config::CRASH_CAMERA_HALF_LIFE).exp();
        self.camera_drift *= fade;
        let lifted = self
            .wreck
            .as_ref()
            .and_then(Wreck::player)
            .map_or(0.0, Wrecked::lifted);
        let look = self.player_position() + Vec3::Y * (config::CHASE_LOOK_AT_HEIGHT + lifted);
        let ease = self.chase.follow_fraction(dt);
        let camera = ctx.camera_mut();
        let position = camera.position() + self.camera_drift * dt;
        let target = camera.target() + (look - camera.target()) * ease;
        camera.set_position(position);
        camera.set_target(target);
    }

    /// How much further back down the road than usual to keep the world for
    /// the camera as it drifts through a crash ([`Self::camera_lag`]). Left
    /// behind as the wreck slides on away from it, and looking on down the
    /// road at it, as much as it has fallen back from its place behind the
    /// car: the usual margin, kept behind it there. Carried past the wreck
    /// (one stopped dead), and turned to look back down the road at it, as
    /// far back as its view reaches: the stream's reach, the distance fog.
    fn lag_of_camera(&self, ctx: &EngineCtx) -> f64 {
        let camera = ctx.camera();
        // Where it is along the road held: off either end of it, the search
        // for its place runs on along the end's heading, without end.
        let (s, _) = self.road.locate(self.road.plane(camera.position()), self.s);
        let s = s.clamp(self.road.start(), self.road.end());
        let look = camera.target() - camera.position();
        let on = Road::forward(self.road.heading(s));
        let back = if look.dot(on) >= 0.0 {
            s - f64::from(config::DESPAWN_BEHIND - self.chase_distance())
        } else {
            s - f64::from(ctx.scene().config().spawn_ahead)
        };
        (self.s - f64::from(config::DESPAWN_BEHIND) - back).max(0.0)
    }

    /// Braked too long: the chase camera, which does not brake, runs into the
    /// back of the car. The run is over; the camera's run at the car plays out
    /// ([`Self::ram_step`]) before the game-over screen.
    fn ram_camera(&mut self, ctx: &mut EngineCtx) {
        self.ram = Some(Ram {
            time: 0.0,
            from: [self.chase_distance(), config::CHASE_HEIGHT],
            cracked: None,
        });
        self.doubled = false;
        self.set_tyre_rates(ctx, 0.0, 0.0);
        self.state = GameState::Crashing;
    }

    /// One step of `dt` seconds of the camera's run into the car: the car
    /// rolls on at its speed, straight down its lane, as the camera rushes in
    /// faster and faster over [`config::CAMERA_RAM_SECONDS`] to just behind
    /// it ([`config::CAMERA_RAMMED`]); there its lens cracks
    /// ([`Self::crack_lens`]), everything stops, and it shakes; and after
    /// [`config::CRACK_HOLD_SECONDS`], the game-over screen.
    fn ram_step(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let Some(mut ram) = self.ram else {
            self.crash_over(ctx);
            return;
        };
        let forward = Road::forward(self.camera_heading());
        let at = self.player_position();
        match ram.cracked {
            None => {
                ram.time += dt;
                let speed = self.current_speed();
                self.s += f64::from(speed * dt);
                self.rebase(ctx);
                self.place_player(ctx);
                self.stream_road(ctx, false);
                self.drive_traffic(ctx, dt);
                self.drive_riders(ctx, dt);
                self.drive_ghosts(ctx, dt);
                self.drive_oncoming(ctx, dt);
                let q = (ram.time / config::CAMERA_RAM_SECONDS).min(1.0);
                let rush = q * q;
                let [distance, height] = config::CAMERA_RAMMED;
                let look = config::CHASE_LOOK_AT_HEIGHT
                    + (config::CAMERA_RAMMED_LOOK - config::CHASE_LOOK_AT_HEIGHT) * rush;
                let chase = ChaseController::new(
                    ram.from[0] + (distance - ram.from[0]) * rush,
                    ram.from[1] + (height - ram.from[1]) * rush,
                )
                .with_look_at_height(look);
                chase.follow(ctx.camera_mut(), self.player_position(), forward, dt);
                if q >= 1.0 {
                    ram.cracked = Some(0.0);
                    self.ram = Some(ram);
                    self.crack_lens(ctx);
                    return;
                }
            }
            Some(seconds) => {
                let seconds = seconds + dt;
                ram.cracked = Some(seconds);
                // Where it struck, shaking and settling.
                let [distance, height] = config::CAMERA_RAMMED;
                let chase = ChaseController::new(distance, height)
                    .with_look_at_height(config::CAMERA_RAMMED_LOOK);
                let settle = (1.0 - seconds / config::CRACK_SHAKE_SECONDS).max(0.0);
                let right = Vec3::new(-forward.z, 0.0, forward.x);
                let shake = (right * (seconds * 97.0).sin()
                    + Vec3::Y * (seconds * 131.0 + 1.0).sin())
                    * config::CRACK_SHAKE
                    * settle;
                let camera = ctx.camera_mut();
                camera.set_position(chase.desired_position(at, forward) + shake);
                camera.set_target(chase.desired_target(at));
                if seconds >= config::CRACK_HOLD_SECONDS {
                    self.ram = Some(ram);
                    self.crash_over(ctx);
                    return;
                }
            }
        }
        self.ram = Some(ram);
    }

    /// The camera strikes the car and its lens cracks: the crunch, and the
    /// car's engine, brakes and tyres fall quiet.
    fn crack_lens(&mut self, ctx: &mut EngineCtx) {
        if let Some(sounds) = &self.sounds {
            ctx.audio()
                .play_once(sounds.crash_low, config::CAMERA_RAM_VOLUME);
        }
        self.stop_engine(ctx);
        self.stop_screech(ctx);
        self.stop_tyres(ctx);
    }

    /// How long since the camera's lens cracked, if it has (braking too long).
    pub(crate) fn cracked(&self) -> Option<f32> {
        self.ram.and_then(|ram| ram.cracked)
    }

    /// How far behind the car the chase camera trails: [`config::CHASE_DISTANCE`],
    /// closing by up to [`config::BRAKE_CLOSE`] of it as the car brakes, the
    /// camera not braking with it.
    pub(crate) fn chase_distance(&self) -> f32 {
        config::CHASE_DISTANCE * (1.0 - config::BRAKE_CLOSE * self.brake)
    }

    /// Floating-origin rebase. The engine shifts every entity and body; the
    /// road and the camera are the game's to carry through it. The road's world
    /// placement takes the shift, which moves the player with it: the player's
    /// world position is read through the road.
    fn rebase(&mut self, ctx: &mut EngineCtx) {
        let offset = ctx.scene_mut().maybe_rebase(self.player_position());
        self.rebased_last_step = offset != Vec3::ZERO;
        if offset != Vec3::ZERO {
            self.road.rebase(offset);
            if let Some(old) = &mut self.old_road {
                old.rebase(offset);
            }
            // The sparks in the air move with the world.
            ctx.renderer().shift_particles(offset);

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
    }

    /// Start a fresh run (from `GameOver`): recenter the car, zero the score,
    /// clear the obstacles around the player so it doesn't instantly re-collide,
    /// and go back to `Playing`. The world keeps scrolling — `s` is monotonic,
    /// so the scene's (private) spawn frontier stays valid and the road ahead is
    /// unbroken. In a curve the car comes back on the centreline pointing down
    /// the road, and has to steer from there. Fully deterministic: no PRNG reseed, no wall-clock read.
    /// Take the exit's ramp of the interchange `index` out of the lots that
    /// drew it: its entities and meshes.
    fn drop_exit_ramp(&mut self, ctx: &mut EngineCtx, index: u64) {
        for lot in self.live.iter_mut() {
            for slot in lot.extras.iter_mut() {
                let Some(extra) = slot else {
                    continue;
                };
                if extra.crossing != index || extra.piece != Piece::Ramp(Ramp::Exit) {
                    continue;
                }
                if let Some((a, b)) = extra.entities {
                    ctx.scene_mut().despawn(a);
                    ctx.scene_mut().despawn(b);
                }
                let renderer = ctx.renderer();
                renderer.destroy_mesh(extra.meshes.0);
                renderer.destroy_mesh(extra.meshes.1);
                *slot = None;
            }
        }
    }

    /// Clear the traffic within a window around the player, so the lane it
    /// starts in is safe, and any car wrecked in a crash. Obstacles are the
    /// streamed entities with the `Obstacle` marker; despawn removes the ECS
    /// entity and its rigid body atomically.
    fn clear_around_player(&mut self, ctx: &mut EngineCtx) {
        let window = f64::from(config::CLEAR_AHEAD);
        let victims: Vec<Entity> = ctx
            .world()
            .query::<(&Driver, &Obstacle)>()
            .iter()
            .filter(|(_e, (driver, _))| driver.wrecked || (driver.s - self.s).abs() <= window)
            .map(|(e, _)| e)
            .collect();
        let scene = ctx.scene_mut();
        for e in victims {
            scene.despawn(e);
        }
    }

    fn start_new_run(&mut self, ctx: &mut EngineCtx) {
        self.end_run(ctx);
        self.clear_around_player(ctx);

        // It begins again in the open lane nearest where it crashed, straight
        // down the road: on a ramp taken, the ramp's lane.
        let lane = lanes::nearest_open(&self.road, self.s, self.car.offset);
        self.car = CarState {
            offset: Self::lane_x(lane),
            ..CarState::default()
        };
        self.place_player(ctx);
        // The camera left drifting by the crash comes straight back behind the car.
        let (at, forward) = (self.player_position(), Road::forward(self.camera_heading()));
        let (position, target) = (
            self.chase.desired_position(at, forward),
            self.chase.desired_target(at),
        );
        let camera = ctx.camera_mut();
        camera.set_position(position);
        camera.set_target(target);
        // The wreck's steam, smoke and fire are gone with it (`end_run`), and
        // the engine starts again.
        self.start_engine(ctx);
        // No traffic car is ever faster than the player.
        let speed = self.current_speed();
        for (_e, driver) in ctx.world_mut().query_mut::<&mut Driver>() {
            driver.speed = driver.speed.min(speed);
        }
        self.controls.reset();
        self.state = GameState::Playing;
        self.begin_weather();
        self.send_chaser(ctx);
        // Audio is deliberately untouched here: the music has been looping since the
        // first run started and keeps going across the crash and this replay, so
        // there is nothing to restart (and nothing to accidentally double). See
        // `start_music` for the policy.
        println!("replay — best {}. go!", self.best_score());
    }

    /// Tie off the run that is ending, before the next begins or the main
    /// menu comes up: any chase over and its cops and the rival gone, the
    /// wrecks forgotten, the score and the run's speed, boost and brakes back
    /// to a run's start, the bonuses and the alert signs gone.
    fn end_run(&mut self, ctx: &mut EngineCtx) {
        // Any chase is over, and the next cop is a whole gap away. The rival
        // goes: it was there for the run that ended.
        self.lose_cops(ctx, false);
        self.rage = None;
        let rivals: Vec<Entity> = ctx
            .world()
            .query::<&Rival>()
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        for entity in rivals {
            ctx.scene_mut().despawn(entity);
        }
        self.rival_due = rival::gap(self.rival_every, self.seed ^ self.next_lot as u64);
        self.wake.clear();
        self.side_wrecks.clear();
        self.old_wrecks.clear();
        self.snuff_wrecks(ctx);
        self.cop_due = self.cops.gap(self.seed ^ self.next_lot as u64);
        self.wreck = None;
        self.camera_drift = Vec3::ZERO;
        self.camera_lag = 0.0;
        self.keep_title_view(ctx);
        self.distance = 0.0;
        self.points = 0.0;
        self.doubled = false;
        self.lives = self.start_lives;
        self.revived = 0.0;
        self.bonuses.clear();
        self.threaded.clear();
        self.honked.clear();
        // A fresh run starts at its starting speed again.
        self.run_time = self.head_start;
        self.ramp_lost = 0.0;
        // Nor is it still slowing for a ramp the last one took.
        self.slowing = None;
        self.ramp_cap = f32::INFINITY;
        self.bump_cooldown = 0.0;
        self.boost = 0.0;
        (self.brake, self.brake_lit) = (0.0, false);
        self.ram = None;
        self.stop_screech(ctx);
        (self.pitch, self.pitch_rate) = (0.0, 0.0);
        self.skid_held = 0.0;
        (self.chase_sign, self.rage_sign) = (0.0, 0.0);
        if let Some(sent) = self.sent.take() {
            ctx.scene_mut().despawn(sent);
        }
    }

    /// Fill one lot of road: its deck and guardrails (with the meshes built
    /// for it), and, on the obstacle cadence, a traffic car in a
    /// deterministically-chosen lane (`halves` is each traffic model's half
    /// width, for its driver's place in the lane), plus its roadside scenery: buildings and,
    /// on their own cadence, streetlights. Everything is placed through the
    /// road at the lot's middle, `lot · interval` along it. Returns the deck's
    /// entity, whose despawn frees the lot's meshes.
    ///
    /// Without `traffic` (the showroom's road), no car of any kind: none of
    /// its own, none coming the other way and none up an entrance ramp.
    ///
    /// Every entity is reported via
    /// [`SpawnCtx::spawned`](stickshift_scene::SpawnCtx::spawned) so the scene despawns
    /// it (and an obstacle's physics body) once it falls behind the player.
    #[allow(clippy::too_many_arguments)]
    fn spawn_lot(
        lot: i64,
        road: &Road,
        city: &CityModels,
        halves: &[f32],
        lengths: &[f32],
        meshes: &LotMeshes,
        rng: &mut Rng,
        interval: f32,
        player_speed: f32,
        priming: bool,
        traffic: bool,
        due: &mut Option<Chaser>,
        ambulance: &mut bool,
        cx: &mut stickshift_scene::SpawnCtx<'_>,
    ) -> (Entity, [Option<Extra>; 5]) {
        let s = lot as f64 * f64::from(interval);
        let pose = road.pose(s);
        let middle = road.world(pose.at, 0.0);

        // Road deck and guardrails: this lot's own meshes, bent along the road
        // and drawn from the centreline at its middle.
        let deck = cx.world.spawn((
            TransformComponent::from_position(middle),
            LotMesh(meshes.deck),
            RoadTag,
            StaticTag,
        ));
        cx.spawned(deck);
        let rails = cx.world.spawn((
            TransformComponent::from_position(middle),
            LotMesh(meshes.rails),
            GuardrailTag,
            StaticTag,
        ));
        cx.spawned(rails);
        // The worn piece of asphalt on its deck, if it has one.
        if let Some(wear) = meshes.wear {
            let wear = cx.world.spawn((
                TransformComponent::from_position(middle),
                LotMesh(wear),
                WearTag,
                StaticTag,
            ));
            cx.spawned(wear);
        }
        // The interchange pieces drawn from it, from the same point.
        let mut extras = meshes.extras;
        for extra in extras.iter_mut().flatten() {
            let (asphalt, concrete) = extra.meshes;
            let road = cx.world.spawn((
                TransformComponent::from_position(middle),
                LotMesh(asphalt),
                RoadTag,
                StaticTag,
            ));
            cx.spawned(road);
            let concrete = cx.world.spawn((
                TransformComponent::from_position(middle),
                LotMesh(concrete),
                GuardrailTag,
                StaticTag,
            ));
            cx.spawned(concrete);
            extra.entities = Some((road, concrete));
        }

        // Traffic cadence: not every lot, and never at lot 0 (right on the
        // player's start) so the very first frame is always survivable. A traffic
        // lot always draws its lane from the PRNG, so the lane sequence never
        // changes; then it spawns a car only by chance (moving traffic stays in
        // view long, so few spawn) and only where its lane has room. The road
        // primed in `init` gets a car at every traffic lot instead: that is
        // about as busy as the road settles to, so a session starts busy rather
        // than taking half a minute to fill up.
        // Half a traffic model's length, by its variant; half a car's for
        // a car that has none.
        let length_of = |variant: Option<usize>| {
            variant
                .and_then(|v| lengths.get(v).copied())
                .unwrap_or(config::CAR_LEN * 0.5)
        };
        if lot != 0 && lot.rem_euclid(config::OBSTACLE_EVERY) == 0 {
            let lane = rng.next_below(config::LANES as u32) as usize;
            // A cop that is due keeps to an edge lane, the left or the right,
            // whichever is open: never the middle.
            let edges = [0, config::LANES - 1];
            let first = (hash_u64(lot as u64 ^ 0xC0B_1A4E) % 2) as usize;
            let cop_lane = [edges[first], edges[1 - first]]
                .into_iter()
                .find(|&lane| lanes::open(road, s)[lane]);
            let cop = *due == Some(Chaser::Cop);
            let lane = match cop_lane {
                Some(edge) if cop => edge,
                _ => lane,
            };
            let cop_here = cop && cop_lane.is_some();
            // The rival that is due comes as this car, in its lane.
            let rival_here = *due == Some(Chaser::Rival);
            // Pick a traffic car variant for this obstacle deterministically
            // from its lot — independent of the lane PRNG, so the obstacle
            // world (and the smoke run) is unchanged by adding variety. Its
            // driver comes from the lot too, and spawns at its own place in
            // the lane.
            // A cop that is due comes as this car, if it spawns.
            // The ambulance that is due comes as this car, if no cop or rival
            // does.
            let ambulance_here = *ambulance && !cop_here && !rival_here;
            // Now and then, if none of them does, a long vehicle comes, in the
            // rightmost lane it may join: by a hash of the lot, so the lane
            // sequence is unchanged by it.
            let long = long_vehicle_for(lot)
                .zip(rightmost_joinable(road, s))
                .filter(|_| !cop_here && !rival_here && !ambulance_here);
            let lane = long.map_or(lane, |(_, right)| right);
            let variant = if cop_here {
                config::POLICE_CAR
            } else if rival_here {
                config::RIVAL_CAR
            } else if ambulance_here {
                config::AMBULANCE_CAR
            } else if let Some(((long, _), _)) = long {
                long
            } else {
                civilian_for_slot(lot)
            };
            let half_width = halves.get(variant).copied().unwrap_or(0.0);
            let mut driver = Driver::for_lot(lot, s, lane, half_width, player_speed);
            if let Some(((_, share), _)) = long {
                driver = driver.long_vehicle(share, player_speed);
            }
            if ambulance_here {
                driver.exits = false;
            }
            if cop_here {
                // A cop cruises steadily at its own pace, in the middle of its
                // edge lane, keeping to it.
                driver.share = config::COP_SHARE;
                driver.speed = config::COP_SHARE * player_speed;
                driver.bias = 0.0;
                driver.car.offset = driver.line(lane);
                driver.home = Some(lane);
            }
            if rival_here {
                // The rival is faster than any of the traffic.
                driver.share = config::RIVAL_SHARE;
                driver.speed = config::RIVAL_SHARE * player_speed;
            }
            // Room in its lane: as far from the next car as two cars spawn
            // apart, bumper to bumper.
            let offset = driver.car.offset;
            let half_length = length_of(Some(variant));
            let room = cx
                .world
                .query::<(&Driver, Option<&TrafficVariant>)>()
                .iter()
                .all(|(_, (other, kind))| {
                    (other.car.offset - offset).abs() > config::LANE_WIDTH * 0.75
                        || (other.s - s).abs()
                            > spawn_gap(half_length, length_of(kind.map(|k| k.0)))
                });
            // None on a ramp taken: a car on its one lane, slower than the
            // player as traffic is, could never be got by.
            let ramp = road.taken().is_some_and(|t| s >= t.s && s < t.s + t.length);
            let open = lanes::open(road, s)[lane] && !ramp;
            if traffic && room && open && (priming || traffic::spawns_at(lot)) {
                let at = road.world(
                    pose.beside(f64::from(offset)),
                    config::PLAYER_Y + road.rise(s),
                );

                // A physics body + box collider. The scene removes it with the
                // entity and shifts it on a rebase, and `drive_traffic` carries it
                // along with the car. It never drives anything; collision is the
                // game-side footprint test. The car carries no `DynamicTag`, so
                // the engine does not copy the body's pose back over the
                // transform `drive_traffic` writes, turned with the road.
                let handle = cx.physics.create_static_body(Transform::from_position(at));
                cx.physics.add_box_collider(handle, config::OBSTACLE_HALF);

                let obstacle = cx.world.spawn((
                    TransformComponent::new(Transform {
                        position: at,
                        rotation: Road::rotation(pose.theta),
                        ..Transform::identity()
                    }),
                    Obstacle,
                    PhysicsBodyComponent::new(handle),
                    RenderComponent::cube([0.95, 0.8, 0.1]),
                    TrafficVariant(variant),
                    CarPaint(paint_for_slot(lot)),
                    driver,
                ));
                if cop_here {
                    let _ = cx.world.insert_one(obstacle, Cop::default());
                    *due = None;
                }
                if rival_here {
                    let _ = cx.world.insert_one(obstacle, Rival);
                    *due = None;
                }
                if ambulance_here {
                    let _ = cx.world.insert_one(obstacle, Ambulance::default());
                    *ambulance = false;
                }
                cx.spawned(obstacle);
            }
        }

        // On a two-way road, its other carriageway's traffic, driving the
        // other way: from a hash of the lot of its own, so the road's own
        // traffic is unchanged by it.
        if let Some(median) = road.two_way(s) {
            let key = lot ^ (0x0C0_FFEE << 24);
            let mut pick = Rng::new(crate::rng::hash_u64(key as u64));
            if lot != 0 && pick.next_unit() < config::ONCOMING_CHANCE {
                let lane = pick.next_below(config::LANES as u32) as usize;
                // Its carriageway mirrors the road's own: only in a lane open
                // there, and a long vehicle in the rightmost it may join,
                // on its own right.
                let long = long_vehicle_for(key).zip(rightmost_joinable(road, s));
                let lane = long.map_or(lane, |(_, right)| right);
                let open = lanes::open(road, s)[lane];
                let variant = long.map_or_else(|| civilian_for_slot(key), |((long, _), _)| long);
                let half_width = halves.get(variant).copied().unwrap_or(0.0);
                let mut driver = Driver::for_lot(key, s, lane, half_width, player_speed);
                if let Some(((_, share), _)) = long {
                    driver = driver.long_vehicle(share, player_speed);
                }
                let half_length = length_of(Some(variant));
                let room = cx.world.query::<(&Oncoming, &TrafficVariant)>().iter().all(
                    |(_, (other, kind))| {
                        (other.driver.car.offset - driver.car.offset).abs()
                            > config::LANE_WIDTH * 0.75
                            || (other.driver.s - s).abs()
                                > spawn_gap(half_length, length_of(Some(kind.0)))
                    },
                );
                if traffic && room && open {
                    let oncoming = Oncoming { driver };
                    let (position, rotation) = oncoming.pose(road, median);
                    let handle = cx
                        .physics
                        .create_static_body(Transform::from_position(position));
                    cx.physics.add_box_collider(handle, config::OBSTACLE_HALF);
                    let car = cx.world.spawn((
                        TransformComponent::new(Transform {
                            position,
                            rotation,
                            ..Transform::identity()
                        }),
                        Obstacle,
                        PhysicsBodyComponent::new(handle),
                        RenderComponent::cube([0.95, 0.8, 0.1]),
                        TrafficVariant(variant),
                        CarPaint(paint_for_slot(key)),
                        oncoming,
                    ));
                    cx.spawned(car);
                }
            }
        }

        // Cars coming up an entrance ramp drawn from this lot, spread along it:
        // each with the driver it becomes once it joins the road.
        if let Some(crossing) = meshes.entrance.filter(|_| traffic) {
            let join = lanes::entrance_join();
            let count = 1 + (crossing.index % 2) as usize;
            for k in 0..count {
                let key = lot ^ ((k as i64 + 1) << 32);
                let variant = civilian_for_slot(key);
                let half_width = halves.get(variant).copied().unwrap_or(0.0);
                let lane = lanes::edge_lane(crossing.side);
                let driver = Driver::for_lot(key, s, lane, half_width, player_speed);
                let rider = RampRider {
                    crossing,
                    ramp: Ramp::Entrance,
                    t: join * (0.1 + 0.4 * k as f64),
                    speed: driver.speed,
                    drift: 0.0,
                    from: 0.0,
                    driver: Some(driver),
                    mirrored: false,
                };
                let (position, rotation) = rider.pose(road);
                let handle = cx
                    .physics
                    .create_static_body(Transform::from_position(position));
                cx.physics.add_box_collider(handle, config::OBSTACLE_HALF);
                let car = cx.world.spawn((
                    TransformComponent::new(Transform {
                        position,
                        rotation,
                        ..Transform::identity()
                    }),
                    Obstacle,
                    PhysicsBodyComponent::new(handle),
                    RenderComponent::cube([0.95, 0.8, 0.1]),
                    TrafficVariant(variant),
                    CarPaint(paint_for_slot(key)),
                    rider,
                ));
                cx.spawned(car);
            }
        }

        // The city: whatever stands on each side of the road at this lot, its
        // district's plot's buildings and props if one begins here, placed by
        // `roadside` (which the far city band uses too, so what it drew before
        // the lot streamed in is drawn identically once it has). Non-colliding
        // decoration (no `Obstacle` marker, no physics body), independent of
        // the lane PRNG.
        for side in 0..2u64 {
            for building in roadside(lot, side, road, interval, city) {
                let entity = cx.world.spawn((
                    TransformComponent::new(building.transform),
                    RenderComponent::cube([0.5, 0.5, 0.5]),
                    BuildingVariant(building.prefab),
                    WindowLight(building.windows),
                    StreamSlot(lot),
                    StaticTag,
                ));
                cx.spawned(entity);
            }
        }

        // On the ground, a wall between the road and each building: along the
        // road's own outer edge, and on a two-way road its median's side along
        // the other carriageway's.
        let on_ground = road.rise(s) < 0.5 * (lanes::crossing_y() - config::GUARDRAIL_DECK_Y);
        let on_ramp = road.taken().is_some_and(|t| s >= t.s && s < t.s + t.length);
        if on_ground && !on_ramp {
            for side in 0..2u64 {
                let sign: f64 = if side == 0 { -1.0 } else { 1.0 };
                // Yard fences by the suburbs, iron by the factories, grey elsewhere.
                let kind = crate::city::wall_at(lot, side, road, interval, city);
                let side = if side == 0 {
                    crate::road::Side::Left
                } else {
                    crate::road::Side::Right
                };
                // None where the ground is kept clear for an interchange.
                if road.kept_clear(s, side) {
                    continue;
                }
                let median = road.two_way(s) == Some(side);
                // In a stretch of two lanes, in by the lane that is gone (on a
                // two-way road's median side, mirroring its own).
                let narrowed = lanes::narrowed_on(road, s, side);
                let out = if median { lanes::far_centre() } else { 0.0 }
                    - if narrowed { config::LANE_WIDTH } else { 0.0 };
                let across = sign * f64::from(out + config::WALL_X);
                let wall = cx.world.spawn((
                    TransformComponent::new(Transform {
                        position: road.world(pose.beside(across), config::GROUND_Y),
                        rotation: Road::rotation(pose.theta),
                        ..Transform::identity()
                    }),
                    RenderComponent::cube([0.6, 0.3, 0.2]),
                    WallTag(kind as usize),
                    StaticTag,
                ));
                cx.spawned(wall);
            }
        }

        // Streetlights: along each road edge every `STREETLIGHT_EVERY` lots, the
        // two sides staggered by half that, standing on the deck outboard of the
        // guardrails with their arms over the road, turned with it. The
        // right-hand row stands as its mesh is built; the left-hand row is turned
        // half a turn so its arm reaches the other way. Non-colliding decoration,
        // placed by lot alone (no lane PRNG), so the obstacle world is unchanged
        // by it.
        for side in 0..2u64 {
            let stagger = if side == 0 {
                0
            } else {
                config::STREETLIGHT_EVERY / 2
            };
            if lot.rem_euclid(config::STREETLIGHT_EVERY) != stagger {
                continue;
            }
            // None on a ramp taken: its rails stand round its one lane. None
            // on an interchange's ramps' side, where its ramps leave and join.
            if road.taken().is_some_and(|t| s >= t.s && s < t.s + t.length) {
                continue;
            }
            let reach = -lanes::shape().diverge() + 10.0;
            if road
                .crossing_near(s, reach)
                .is_some_and(|c| (c.side.sign() < 0.0) == (side == 0))
            {
                continue;
            }
            let sign = if side == 0 { -1.0 } else { 1.0 };
            let half_turn = Quat::from_rotation_y(std::f32::consts::PI);
            // Its arm reaching in over the road from this side.
            let inward = if side == 0 { half_turn } else { Quat::IDENTITY };
            let median = if side == 0 { Side::Left } else { Side::Right };
            // On a two-way road's median side, one pole in the median barrier
            // with an arm and a lamp over each carriageway (two streetlights
            // on the one pole, turned apart), and one along the other
            // carriageway's outer edge reaching in over it.
            let poles = if lanes::two_way(road, s).is_some_and(|m| m.sign() == median_sign(median))
            {
                let mut poles = vec![
                    (sign * lanes::median_x(), inward),
                    (sign * lanes::median_x(), inward * half_turn),
                ];
                // The other carriageway's outer lamps mirror the road's own:
                // none by its ramps, nor along a stretch of two lanes.
                let mirrored =
                    road.crossing_near(s, reach).is_some() || lanes::narrow_side(road, s).is_some();
                if !mirrored {
                    poles.push((sign * (lanes::far_centre() + config::STREETLIGHT_X), inward));
                }
                poles
            } else {
                // None along a stretch of two lanes' near side: the road is
                // narrow enough there to light from the median.
                let narrowed =
                    lanes::narrow_side(road, s).is_some_and(|n| n.sign() == median_sign(median));
                if narrowed {
                    vec![]
                } else {
                    vec![(sign * config::STREETLIGHT_X, inward)]
                }
            };
            for (across, facing) in poles {
                let streetlight = cx.world.spawn((
                    TransformComponent::new(Transform {
                        position: road.world(
                            pose.beside(f64::from(across)),
                            config::GUARDRAIL_DECK_Y + road.rise(s),
                        ),
                        rotation: Road::rotation(pose.theta) * facing,
                        ..Transform::identity()
                    }),
                    RenderComponent::cube([0.35, 0.35, 0.37]),
                    StreetlightTag,
                    StaticTag,
                ));
                cx.spawned(streetlight);
            }
        }
        (deck, extras)
    }

    /// Get the road ready for this step's stream: lay it far enough ahead,
    /// drop what has fallen behind, build the meshes of every lot the stream
    /// can reach this step, and keep the terrain's chunks covering the stretch
    /// around the player. Meshes are made here, through the render seam,
    /// because the stream's spawn callback cannot reach the renderer.
    fn prepare_road(&mut self, ctx: &mut EngineCtx) {
        let streaming = ctx.scene().config();
        let interval = f64::from(streaming.spawn_interval);
        let ahead = f64::from(streaming.spawn_ahead);

        // Lay the road out past everything drawn: the stream's reach (up to
        // twice as far along the road as along the axis it streams on), the far
        // city band's and the terrain's.
        let band = f64::from(config::FAR_CITY_AHEAD * streaming.spawn_ahead / config::SPAWN_AHEAD);
        // The terrain's, and the plots whose dirt reaches onto it.
        let terrain = f64::from(config::TERRAIN_AHEAD + config::TERRAIN_CHUNK)
            + crate::city::DIRT_REACH
            + 3.0 * interval;
        let reach = (2.0 * ahead + 2.0 * interval)
            .max(band + interval)
            .max(terrain);
        self.road
            .extend_to(self.s + reach, ramp_progress(self.session_time));
        // Kept behind: past the camera, wherever a crash has left it; and
        // past everything the stream keeps, which may still ask where the
        // road is there. The stream lets a thing go once it is
        // `despawn_behind` behind the car along the axis it streams on, and
        // where the road heads as far off that axis as it ever does, that is
        // `1 / cos(CURVE_HEADING_LIMIT_DEG)` (twice) as far along the road.
        let streamed = f64::from(streaming.despawn_behind)
            / f64::from(config::CURVE_HEADING_LIMIT_DEG)
                .to_radians()
                .cos()
            + interval;
        let behind = (ROAD_KEPT_BEHIND + self.camera_lag).max(streamed);
        self.road.trim_before(self.s - behind);

        // The lots of every slot the stream can reach this step.
        let focus = self.road.plane(self.player_position()).y;
        let last_slot = ((focus + ahead) / interval).floor() as i64 + 1;
        let mut lot = self.prepared.back().map_or(self.next_lot, |m| m.lot + 1);
        while lot_slot(&self.road, lot, interval) <= last_slot {
            let piece = Lot {
                road: &self.road,
                centre: lot as f64 * interval,
                length: interval,
            };
            let (deck, rails) = (deck_geometry(piece), rail_geometry(piece));
            let wear = wear_geometry(piece, wear_seed(lot));
            // The interchange pieces whose anchor falls in this lot: the
            // crossing road at its crossing, an exit at its diverge and an
            // entrance where it has joined, so each streams in before the
            // stretch of road it meets.
            let holds =
                |s: f64| s >= piece.centre - 0.5 * interval && s < piece.centre + 0.5 * interval;
            let mut built: Vec<(Piece, u64, (Geometry, Geometry))> = Vec::new();
            let mut entrance_here = None;
            if let Some(c) = self
                .road
                .crossing_near(piece.centre, 2.0 * f64::from(config::INTERCHANGE_OPEN))
            {
                let (exit, entrance) = lanes::span(c);
                if holds(c.s) {
                    built.push((Piece::Crossing, c.index, crossing_geometry(piece, c, None)));
                }
                // A two-way road's other carriageway has the mirror of each.
                let mirrored = lanes::mirror_line(&self.road, c.s).is_some();
                for (ramp, at, there) in [
                    (Ramp::Exit, exit, c.kind.has_exit()),
                    (Ramp::Entrance, entrance, c.kind.has_entrance()),
                ] {
                    if !holds(at) || !there {
                        continue;
                    }
                    let geometry = ramp_geometry(piece, c, ramp, false);
                    built.push((Piece::Ramp(ramp), c.index, geometry));
                    if mirrored {
                        let geometry = ramp_geometry(piece, c, ramp, true);
                        built.push((Piece::Mirrored(ramp), c.index, geometry));
                    }
                    if ramp == Ramp::Entrance {
                        entrance_here = Some(*c);
                    }
                }
            }
            let renderer = ctx.renderer();
            let mut extras = [None; 5];
            for (slot, (piece, crossing, (asphalt, concrete))) in extras.iter_mut().zip(built) {
                *slot = Some(Extra {
                    piece,
                    crossing,
                    meshes: (
                        upload(renderer, asphalt, PipelineKind::Textured.vertex_layout()),
                        upload(renderer, concrete, color_layout()),
                    ),
                    entities: None,
                });
            }
            self.prepared.push_back(LotMeshes {
                lot,
                deck: upload(renderer, deck, PipelineKind::Textured.vertex_layout()),
                rails: upload(renderer, rails, color_layout()),
                wear: wear.map(|w| upload(renderer, w, PipelineKind::Textured.vertex_layout())),
                extras,
                entrance: entrance_here,
                entity: None,
            });
            lot += 1;
        }

        // The terrain: chunks from just behind the camera to past the far band.
        let chunk = f64::from(config::TERRAIN_CHUNK);
        let first = ((self.s - self.terrain_behind()) / chunk).floor() as i64;
        let last = ((self.s + f64::from(config::TERRAIN_AHEAD)) / chunk).floor() as i64;
        while self.terrain.front().is_some_and(|c| c.index < first) {
            if let Some(gone) = self.terrain.pop_front() {
                ctx.renderer().destroy_mesh(gone.mesh);
            }
        }
        // Past a ramp taken, the road lays no ground of its own until it is
        // clear of the ground the road it left laid; that ground goes once
        // the player is well past it.
        let own = (self.road.ground_from() / chunk).ceil();
        let own = if own.is_finite() {
            own as i64
        } else {
            i64::MIN
        };
        if self.s > self.road.ground_from() + f64::from(config::TERRAIN_BEHIND) * 2.0 {
            for gone in self.old_terrain.drain(..) {
                ctx.renderer().destroy_mesh(gone.mesh);
            }
        }
        let ground_from = self.road.ground_from();
        let mut next = self
            .terrain
            .back()
            .map_or(first, |c| c.index + 1)
            .max(own.saturating_sub(1));
        while next <= last {
            // The chunk the road's own ground begins in starts where it does.
            let (back, front) = (next as f64 * chunk, (next + 1) as f64 * chunk);
            if front <= ground_from {
                next += 1;
                continue;
            }
            let back = back.max(ground_from);
            let piece = Lot {
                road: &self.road,
                centre: 0.5 * (back + front),
                length: front - back,
            };
            // The dirt the city's plots wear into it.
            let dirt = crate::city::Dirt::near(
                &self.road,
                back,
                front,
                streaming.spawn_interval,
                &self.city,
            );
            let soil = |s: f64, x: f32, grass: [f32; 3]| dirt.ground(s, x, grass);
            let geometry = match &self.flora {
                Some(flora) => crate::forest::forested_terrain(piece, flora, &soil),
                None => terrain_geometry(piece, &soil),
            };
            let anchor = self.road.pose(piece.centre).at;
            let mesh = upload(ctx.renderer(), geometry, color_layout());
            self.terrain.push_back(TerrainChunk {
                index: next,
                mesh,
                anchor,
            });
            next += 1;
        }
    }

    /// Stream the road this step: spawn every lot whose slot the scene fills,
    /// with the meshes [`Self::prepare_road`] built for it, then free the
    /// meshes of the lots the scene has despawned.
    fn stream_road(&mut self, ctx: &mut EngineCtx, priming: bool) {
        let first = self.next_lot;
        self.prepare_road(ctx);
        let focus = self.player_position();
        let interval = ctx.scene().config().spawn_interval;
        let speed = self.run_speed();
        // Each traffic model's half width, for where its drivers keep in a lane.
        let halves: Vec<f32> = self.traffic_cars.iter().map(|m| m.footprint.x).collect();
        // ...and half its length, for the room it needs to spawn.
        let lengths: Vec<f32> = self.traffic_cars.iter().map(|m| m.footprint.y).collect();
        // A cop, if one is due and there is room on the road for it, or the
        // rival, if it is due and no cop is about: it comes as the next traffic
        // car to spawn. The two are never about at once.
        let cops = ctx.world().query::<(&Cop, &Driver)>().iter().count();
        let rivals = ctx.world().query::<(&Rival, &Driver)>().iter().count();
        let cop_about = cops > 0 || self.pursuit.is_some();
        let rival_about = rivals > 0 || self.rage.is_some();
        let mut due = if priming {
            None
        } else if self.cop_due <= 0.0 && (cops as u32) < self.cops.most && !rival_about {
            Some(Chaser::Cop)
        } else if self.rival_due <= 0.0 && !cop_about && !rival_about {
            Some(Chaser::Rival)
        } else {
            None
        };
        let wanted = due;
        // The showroom's road has no traffic on it.
        let traffic = !self.showroom.is_some_and(|show| show.there);
        // The ambulance, if it is due: whatever else is about.
        let mut ambulance = !priming && self.ambulance_due <= 0.0;
        let ambulance_wanted = ambulance;
        let (road, rng, prepared, live, next_lot, city) = (
            &self.road,
            &mut self.rng,
            &mut self.prepared,
            &mut self.live,
            &mut self.next_lot,
            &self.city,
        );
        ctx.scene_mut().stream(focus, |cx| {
            while lot_slot(road, *next_lot, f64::from(interval)) <= cx.slot {
                let Some(meshes) = prepared.pop_front() else {
                    break;
                };
                debug_assert_eq!(meshes.lot, *next_lot, "lot meshes are built in order");
                let (deck, extras) = Self::spawn_lot(
                    *next_lot,
                    road,
                    city,
                    &halves,
                    &lengths,
                    &meshes,
                    rng,
                    interval,
                    speed,
                    priming,
                    traffic,
                    &mut due,
                    &mut ambulance,
                    cx,
                );
                live.push_back(LotMeshes {
                    entity: Some(deck),
                    extras,
                    ..meshes
                });
                *next_lot += 1;
            }
        });

        // The ambulance came: the next is as long again.
        if ambulance_wanted && !ambulance {
            self.ambulance_due = self.ambulance_every;
        }
        // The cop or rival came: the next is a gap away.
        let salt = self.seed ^ self.next_lot as u64;
        match (wanted, due) {
            (Some(Chaser::Cop), None) => self.cop_due = self.cops.gap(salt),
            (Some(Chaser::Rival), None) => self.rival_due = rival::gap(self.rival_every, salt),
            _ => {}
        }

        // Once the road taken's lots stream in (all of them up to the
        // streaming edge at once), the exit's ramp as it was drawn goes: they
        // draw it now.
        if self.next_lot != first {
            if let Some(index) = self.kept_ramp.take() {
                self.drop_exit_ramp(ctx, index);
            }
        }

        // A lot's deck and guardrails stand at its middle on the centreline,
        // so they despawn together. Lots of a road the player left despawn
        // in their own time, so free any whose deck has gone.
        let world = ctx.world();
        let (gone, kept): (Vec<LotMeshes>, Vec<LotMeshes>) = self
            .live
            .drain(..)
            .partition(|lot| !lot.entity.is_some_and(|e| world.contains(e)));
        self.live.extend(kept);
        let renderer = ctx.renderer();
        for lot in gone {
            free_lot(renderer, &lot);
        }
    }

    /// Put the player's transform where the car is on the road, turned with
    /// the road and the car's heading against it and rocked on its springs
    /// ([`Self::rocked`]), and in a crash, thrown up and tipped over as the
    /// wreck has it.
    fn place_player(&self, ctx: &mut EngineCtx) {
        let (mut position, rotation) = match self.wreck.as_ref().and_then(Wreck::player) {
            Some(car) => car.transform(&self.road),
            None => self.rocked(self.player_position(), self.player_rotation()),
        };
        // In the showroom, floating a hair over the road.
        if let Some(show) = self.showroom.filter(|show| show.there) {
            position += Vec3::Y * show.lift();
        }
        if let Some(p) = self.player {
            if let Ok(mut t) = ctx.world_mut().get::<&mut TransformComponent>(p) {
                t.transform.position = position;
                t.transform.rotation = rotation;
            }
        }
    }

    /// Point the chase camera at the car, trailing it down the road: along the
    /// road's direction where the car is, not the car's own heading. So a lane
    /// change turns the car in the frame and leaves the view still, and
    /// through a curve the view turns with the road.
    fn follow_camera(&self, ctx: &mut EngineCtx, dt: f32) {
        let forward = Road::forward(self.camera_heading());
        let at = self.player_position();
        // Closer as the car brakes: the camera does not.
        let chase = ChaseController::new(self.chase_distance(), config::CHASE_HEIGHT)
            .with_look_at_height(config::CHASE_LOOK_AT_HEIGHT)
            .with_half_life(config::CHASE_HALF_LIFE);
        chase.follow(ctx.camera_mut(), at, forward, dt);
    }

    /// One step of the title before the start key: its clock, the traffic
    /// going by the drone (kept coming, [`Self::loop_title_traffic`]), the
    /// rain, and the drone's view. Once the main menu is up, its keys and the
    /// mouse turn its wheel and press what is in its band ([`wheel::step`]),
    /// and DRIVE sends the car in.
    fn title_step(&mut self, ctx: &mut EngineCtx, dt: f32, pointer: Pointer) {
        let rects = self.main_menu_rects(&*ctx.renderer()).unwrap_or_default();
        let settings = self
            .settings_menu_rects(&*ctx.renderer())
            .unwrap_or_default();
        let keys = Self::menu_keys(ctx);
        let escape = ctx.input().is_key_just_pressed(Key::Escape);
        let Some(title) = self.title.as_mut() else {
            return;
        };
        title.clock += dt;
        title.wheel.advance(dt);
        title.step_settings(dt);
        let clock = title.clock;
        // The settings, while they are open: a toggle pressed turns its
        // setting on or off (full screen asked for in the step just after
        // the press, while the browser still grants it), and BACK or Escape
        // goes back to the main menu.
        if title.ready() && title.settings_open {
            let pressed = wheel::step(&mut title.settings, settings, pointer, keys);
            match pressed.map(|i| SettingsChoice::shown()[i]) {
                #[cfg(target_arch = "wasm32")]
                Some(SettingsChoice::FullScreen) => crate::web::toggle_full_screen(),
                Some(SettingsChoice::FpsCount) => {
                    self.show_fps = !self.show_fps;
                    self.keep_save();
                }
                Some(SettingsChoice::Back) => title.close_settings(),
                None if escape => title.close_settings(),
                None => {}
            }
        }
        // The main menu, once it is up: DRIVE sends the car in;
        // HANDBOOK and CARS go to the showroom, each its own room; SETTINGS
        // opens the settings in its place; QUIT closes the game.
        else if title.ready() {
            let pressed = wheel::step(&mut title.wheel, rects, pointer, keys);
            match pressed.map(|i| MainChoice::ALL[i]) {
                Some(MainChoice::Drive) => {
                    title.drive_in = Some(0.0);
                    self.send_the_car_in(ctx);
                }
                Some(MainChoice::Unlockables) => {
                    self.go_to_the_showroom(ctx, Room::Unlockables);
                    return;
                }
                Some(MainChoice::Handbook) => {
                    self.go_to_the_showroom(ctx, Room::Handbook);
                    return;
                }
                Some(MainChoice::Settings) => title.open_settings(),
                Some(MainChoice::Quit) => {
                    println!("quit");
                    ctx.request_exit();
                    return;
                }
                None => {}
            }
        }
        // The freeway's sound comes up out of nothing as the title opens, up by
        // the time the engine's logo is gone.
        if self.traffic_layer.is_none() {
            self.start_traffic(ctx, Volume::SILENT);
            if let Some(traffic) = self.traffic_layer {
                let rise = Duration::from_secs_f32((Title::engine_gone_at() - clock).max(0.0));
                ctx.audio()
                    .set_layer_volume(traffic, config::TITLE_TRAFFIC_VOLUME, rise);
            }
        }
        self.drive_traffic(ctx, dt);
        self.drive_riders(ctx, dt);
        self.drive_oncoming(ctx, dt);
        self.loop_title_traffic(ctx);
        self.rain_effects(ctx, 0.0);
        self.drone_camera(ctx);
    }

    /// The title's start key: the car comes in ([`GameState::Arriving`]), and
    /// the weather clears to fine for the run. Its engine comes in from far
    /// off: faint at first, louder and higher all the second it takes, to a
    /// crescendo as the player takes it ([`Self::take_control`]). The title's
    /// traffic sinks under it, over the same second, to its level under the
    /// music.
    fn send_the_car_in(&mut self, ctx: &mut EngineCtx) {
        self.state = GameState::Arriving;
        self.begin_weather();
        let Some(sounds) = &self.sounds else {
            return;
        };
        let (hum, roar) = (sounds.engine_hum, sounds.engine_roar);
        let second = Duration::from_secs_f32(config::TITLE_DRIVE_IN);
        let (far, crescendo) = (config::ENGINE_FAR_VOLUME, config::ENGINE_CRESCENDO_VOLUME);
        let (low, high) = config::ENGINE_CRESCENDO_RATE;
        let audio = ctx.audio();
        let engine = EngineLayers {
            hum: audio.play_layer(hum, far.0),
            roar: audio.play_layer(roar, far.1),
        };
        for (layer, loud) in [(engine.hum, crescendo.0), (engine.roar, crescendo.1)] {
            audio.set_layer_rate(layer, low, Duration::ZERO);
            audio.set_layer_rate(layer, high, second);
            audio.set_layer_volume(layer, loud, second);
        }
        if let Some(traffic) = self.traffic_layer {
            audio.set_layer_volume(traffic, config::TRAFFIC_VOLUME, second);
        }
        self.engine = Some(engine);
        self.roaring = true;
    }

    /// One step of the car driving in from the title: up its lane to where
    /// the run begins ([`Title::car`]), braking as it slows, the world
    /// streaming with it, the traffic still going by, and the camera going
    /// over from the drone to the chase ([`Self::drone_camera`]). After
    /// [`config::TITLE_DRIVE_IN`] the player has it ([`Self::take_control`]).
    fn arrive_step(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let run_speed = self.current_speed();
        let Some(title) = self.title.as_mut() else {
            self.state = GameState::Playing;
            return;
        };
        title.clock += dt;
        // Counted in steps, so a second of them always gets there, exactly.
        let seconds = title.drive_in.unwrap_or(0.0) + dt;
        let done = seconds >= config::TITLE_DRIVE_IN - 1e-4;
        title.drive_in = Some(if done {
            config::TITLE_DRIVE_IN
        } else {
            seconds
        });
        let progress = title.progress().unwrap_or(1.0);
        let (s, speed) = title.car(progress, run_speed);
        // The whoosh as it goes by the drone, begun so that its loudest moment
        // is as the car is level with it.
        let whoosh = !title.whooshed
            && progress >= title.passing(run_speed) - config::PASS_BY_LEAD / config::TITLE_DRIVE_IN;
        title.whooshed |= whoosh;
        self.s = s;
        if whoosh {
            if let Some(sounds) = &self.sounds {
                ctx.audio()
                    .play_once(sounds.pass_by, config::PASS_BY_VOLUME);
            }
        }
        self.brake_lit = progress >= config::DRONE_BRAKE_FROM;
        self.rebase(ctx);
        self.place_player(ctx);
        self.keep_title_view(ctx);
        self.stream_road(ctx, false);
        self.drive_traffic(ctx, dt);
        self.drive_riders(ctx, dt);
        self.drive_oncoming(ctx, dt);
        self.rain_effects(ctx, speed);
        if done {
            self.take_control(ctx);
        } else {
            self.drone_camera(ctx);
        }
    }

    /// The car has driven in: the run begins, the player has it, and the
    /// title is over. The engine's crescendo drops away, the roar gone and the
    /// hum back to cruising, and the music cuts in. The world behind is let go
    /// as usual, the camera is the chase camera from here (it is already where
    /// that would be), the HUD's signs fade up over the scene, and a chaser is
    /// sent if the flags ask.
    fn take_control(&mut self, ctx: &mut EngineCtx) {
        if let Some(engine) = self.engine {
            let drop = Duration::from_secs_f32(config::ENGINE_DROP);
            let audio = ctx.audio();
            audio.set_layer_volume(engine.roar, Volume::SILENT, drop);
            audio.set_layer_volume(engine.hum, config::ENGINE_HUM_VOLUME, drop);
            for layer in [engine.hum, engine.roar] {
                audio.set_layer_rate(layer, 1.0, drop);
            }
            // Held Up brings the roar back as it would.
            self.roaring = false;
        }
        self.start_music(ctx);
        self.controls.reset();
        self.state = GameState::Playing;
        self.title = None;
        self.brake_lit = false;
        self.keep_title_view(ctx);
        let (at, forward) = (self.player_position(), Road::forward(self.camera_heading()));
        let (position, target) = (
            self.chase.desired_position(at, forward),
            self.chase.desired_target(at),
        );
        let camera = ctx.camera_mut();
        camera.set_position(position);
        camera.set_target(target);
        camera.set_fov_y(config::CAMERA_FOV_DEG.to_radians());
        self.signs_fade = config::HUD_FADE_SECONDS;
        self.send_chaser(ctx);
    }

    /// The mouse this step ([`Pointer`]): where the cursor is, in drawable
    /// pixels (the engine gives window points), whether it moved, and whether
    /// the left button went down since the last step.
    fn pointer(&mut self, ctx: &mut EngineCtx) -> Pointer {
        let scale = f64::from(ctx.renderer().surface_scale());
        let input = ctx.input();
        let held = input.is_mouse_down(MouseButton::Left);
        let at = input.cursor_position();
        let pointer = Pointer {
            at: at.map(|(x, y)| [(x * scale) as f32, (y * scale) as f32]),
            moved: at != self.cursor_was,
            clicked: held && !self.mouse_held,
            held,
        };
        (self.mouse_held, self.cursor_was) = (held, at);
        pointer
    }

    /// Read the touch controls this step ([`crate::controls`]): while
    /// driving, every finger on the screen, or the mouse while its left
    /// button is held (and no finger is down: a browser makes the first
    /// finger the mouse as well), in drawable pixels (the engine gives window
    /// points), on the controls where they stand; out of a run, none.
    fn read_controls(&mut self, ctx: &mut EngineCtx) {
        let driving = self.state == GameState::Playing;
        let layout = driving.then(|| self.controls_layout(&*ctx.renderer()));
        let scale = f64::from(ctx.renderer().surface_scale().max(1e-3));
        let pixels = |x: f64, y: f64| [(x * scale) as f32, (y * scale) as f32];
        let input = ctx.input();
        let mut presses: Vec<Press> = Vec::new();
        if driving {
            presses.extend(input.touches().iter().map(|t| Press {
                id: t.id,
                at: pixels(t.x, t.y),
            }));
            if presses.is_empty() && input.is_mouse_down(MouseButton::Left) {
                presses.extend(input.cursor_position().map(|(x, y)| Press {
                    id: MOUSE,
                    at: pixels(x, y),
                }));
            }
        }
        self.controls.step(&presses, layout.as_ref());
    }

    /// The menu keys just pressed this step: Up, Down, and Space.
    fn menu_keys(ctx: &EngineCtx) -> (bool, bool, bool) {
        let input = ctx.input();
        (
            input.is_key_just_pressed(Key::Up),
            input.is_key_just_pressed(Key::Down),
            input.is_key_just_pressed(Key::Space),
        )
    }

    /// Pause the run: the world stands still under the pause menu, RESUME
    /// highlighted. The car goes quiet (its engine, its brakes, the siren),
    /// and its tyres stop smoking and marking; the music and the freeway's
    /// sound play on.
    fn pause(&mut self, ctx: &mut EngineCtx) {
        self.state = GameState::Paused;
        self.pause_wheel = Wheel::list(PauseChoice::ALL.len(), 0);
        let hush = Duration::from_secs_f32(config::PAUSE_HUSH);
        if let Some(engine) = self.engine {
            for layer in [engine.hum, engine.roar] {
                ctx.audio().set_layer_volume(layer, Volume::SILENT, hush);
            }
        }
        if let Some((layer, _)) = self.siren {
            ctx.audio().set_layer_volume(layer, Volume::SILENT, hush);
        }
        self.roaring = false;
        self.stop_screech(ctx);
        self.set_tyre_rates(ctx, 0.0, 0.0);
        self.rain_effects(ctx, 0.0);
    }

    /// One step paused: the pause menu's wheel turned by the keys and the
    /// mouse ([`wheel::step`]); RESUME or Escape resumes the run, QUIT goes
    /// back to the main menu.
    fn pause_step(&mut self, ctx: &mut EngineCtx, dt: f32, pointer: Pointer) {
        if ctx.input().is_key_just_pressed(Key::Escape) {
            self.resume(ctx);
            return;
        }
        self.pause_wheel.advance(dt);
        let rects = self.pause_menu_rects(&*ctx.renderer()).unwrap_or_default();
        let pressed = wheel::step(&mut self.pause_wheel, rects, pointer, Self::menu_keys(ctx));
        match pressed.map(|i| PauseChoice::ALL[i]) {
            Some(PauseChoice::Resume) => self.resume(ctx),
            Some(PauseChoice::Quit) => self.back_to_the_menu(ctx),
            None => {}
        }
    }

    /// One step of the game-over screen: the world frozen, the camera where
    /// the crash left it, and its wheel turned by the keys and the mouse
    /// ([`wheel::step`]); RESTART (Space, to begin with) begins another run,
    /// QUIT goes back to the main menu.
    fn game_over_step(&mut self, ctx: &mut EngineCtx, dt: f32, pointer: Pointer) {
        self.rain_effects(ctx, 0.0);
        self.over_wheel.advance(dt);
        let rects = self.game_over_rects(&*ctx.renderer()).unwrap_or_default();
        let pressed = wheel::step(&mut self.over_wheel, rects, pointer, Self::menu_keys(ctx));
        match pressed.map(|i| OverChoice::ALL[i]) {
            Some(OverChoice::Restart) => self.start_new_run(ctx),
            Some(OverChoice::Quit) => self.back_to_the_menu(ctx),
            None => {}
        }
    }

    /// Resume the run where it was: the engine's hum and the siren come back
    /// (and the roar, if Up is held, as it always comes).
    fn resume(&mut self, ctx: &mut EngineCtx) {
        self.state = GameState::Playing;
        let back = Duration::from_secs_f32(config::PAUSE_HUSH);
        if let Some(engine) = self.engine {
            ctx.audio()
                .set_layer_volume(engine.hum, config::ENGINE_HUM_VOLUME, back);
        }
        if let Some((layer, level)) = self.siren {
            ctx.audio().set_layer_volume(layer, Volume(level), back);
        }
    }

    /// QUIT from the pause menu or the game-over screen: the run ends (its
    /// score not kept, paused; already kept, over), and the
    /// main menu comes up on a title of its own further along the road
    /// ([`Self::title_start_ahead`]), as at launch but for the logos: its sign
    /// up on black, the black lifting on the drone's view. The world streams
    /// on to it, filled as the session opened, in steps the scene fills
    /// without a gap, hidden under the black. The engine and the music stop,
    /// and the freeway's sound comes back up on its own.
    fn back_to_the_menu(&mut self, ctx: &mut EngineCtx) {
        self.end_run(ctx);
        self.clear_around_player(ctx);
        self.ignite_wreck(ctx, None);
        self.stop_engine(ctx);
        ctx.audio().stop_looping();
        if let Some(traffic) = self.traffic_layer {
            let up = Duration::from_secs_f32(config::TITLE_REVEAL[1]);
            ctx.audio()
                .set_layer_volume(traffic, config::TITLE_TRAFFIC_VOLUME, up);
        }

        let start = self.title_start_ahead();
        let lane = lanes::nearest_open(&self.road, start, 0.0);
        let mut title = Title::new(start, lane);
        title.clock = Title::reveal_at();
        self.title = Some(title);
        self.state = GameState::Ready;
        self.car = CarState {
            offset: Self::lane_x(lane),
            ..CarState::default()
        };
        self.signs_fade = 0.0;
        // On to it, filled with a car on every traffic lot.
        self.walk_to(ctx, title.entry_s());
        self.clear_title_lane(ctx);
        self.place_player(ctx);
        self.drone_camera(ctx);
    }

    /// Walk the stream on to `s`, as the world moves somewhere new: a step at
    /// a time, each short of the stream's reach so the scene fills every slot
    /// it passes (as the session opened, with a car on every traffic lot, if
    /// there is traffic), and lets go of the world behind as it goes.
    fn walk_to(&mut self, ctx: &mut EngineCtx, s: f64) {
        let step = f64::from(ctx.scene().config().spawn_ahead) * 0.8;
        while self.s < s {
            self.s = (self.s + step).min(s);
            self.keep_title_view(ctx);
            self.rebase(ctx);
            self.stream_road(ctx, true);
        }
    }

    /// Where along the road a title quit back to begins its run: far enough
    /// on that the far end of its drone's view is no further back than the
    /// world is kept, past any ramp taken, and on past any interchange, so
    /// that none stands in its view, by its drone, or where its car comes in.
    fn title_start_ahead(&mut self) -> f64 {
        self.title_start_from(self.s - f64::from(config::DRONE_ROOM))
    }

    /// Where along the road a title begins its run whose drone's view reaches
    /// back no further than `far`: on past any ramp taken, and on past any
    /// interchange, so that none stands in its view, by its drone, or where
    /// its car comes in: twice an interchange's open ground clear of its view
    /// either way.
    ///
    /// The road need not have such a stretch: on a two-way road every
    /// interchange's ramps are on the same side, so it never bends between
    /// them, and early in a session it has no curves between them either,
    /// and then they come closer together than that, one after another for
    /// as far as it goes. So it looks only [`config::TITLE_SEARCH`] on; and
    /// finding none there, it begins where its view is furthest from every
    /// interchange of those it tried.
    fn title_start_from(&mut self, far: f64) -> f64 {
        let back = f64::from(config::DRONE_VIEW + config::DRONE_PASS);
        let mut start = far + back;
        if let Some(taken) = self.road.taken() {
            start = start.max(taken.s + taken.length + back);
        }
        let clear = 2.0 * f64::from(config::INTERCHANGE_OPEN);
        let progress = ramp_progress(self.session_time);
        let most = start + f64::from(config::TITLE_SEARCH);
        // The furthest any interchange tried was from the view, and where.
        let mut best = (f64::NEG_INFINITY, start);
        loop {
            self.road.extend_to(start + clear, progress);
            // The view runs back `back` from the start; the interchange
            // nearest its middle is the nearest to it.
            let middle = start - 0.5 * back;
            let Some(near) = self.road.crossing_near(middle, 0.5 * back + clear) else {
                return start;
            };
            let room = (near.s - middle).abs() - 0.5 * back;
            if room > best.0 {
                best = (room, start);
            }
            if start >= most {
                return best.1;
            }
            start += f64::from(config::DRONE_ROOM);
        }
    }

    /// CARS on the main menu: to the showroom ([`crate::showroom`]),
    /// further on along the road ([`Self::showroom_at`]). The camera begins
    /// to look up from the drone's view, and the freeway's sound fades away
    /// as it rises off it, gone by the top.
    fn go_to_the_showroom(&mut self, ctx: &mut EngineCtx, room: Room) {
        let Some(title) = self.title else {
            return;
        };
        let s = self.showroom_at(title.start);
        let (hover, look) = self.drone(&title);
        let mut show = Showroom::new(s, [level_heading(look - hover); 2], self.driven, room);
        let (w, h) = ctx.renderer().surface_size();
        show.aspect = w as f32 / (h as f32).max(1.0);
        let (eye, car) = self.showroom_shot(&show);
        show.headings[1] = level_heading(car - eye);
        self.showroom = Some(show);
        self.state = GameState::Showroom;
        if let Some(traffic) = self.traffic_layer {
            let rise = Duration::from_secs_f32(Showroom::swap_at());
            ctx.audio().set_layer_volume(traffic, Volume::SILENT, rise);
        }
    }

    /// One step of the showroom: the way there, the car shown, or the way
    /// back. At the top of the camera's rise, the world moves on under it
    /// ([`Self::move_to_the_showroom`] there, [`Self::move_to_the_drone`]
    /// back). While the world is at a drone's, its traffic goes by; while it
    /// is at the showroom, the car turns. Once the car is shown, the keys and
    /// the mouse work the showroom ([`Self::showroom_keys`]). Back on the
    /// main menu, the title goes on from there.
    fn showroom_step(&mut self, ctx: &mut EngineCtx, dt: f32, pointer: Pointer) {
        let Some(mut show) = self.showroom else {
            self.state = GameState::Ready;
            return;
        };
        let (w, h) = ctx.renderer().surface_size();
        show.aspect = w as f32 / (h as f32).max(1.0);
        show.advance(dt);
        // The drones sway on.
        if let Some(title) = self.title.as_mut() {
            title.clock += dt;
        }
        if let Some(next) = show.next.as_mut() {
            next.clock += dt;
        }
        // The ways the camera turns between, each while its road is held: the
        // drone's, the one it looks up from (on the way back, the next one,
        // that it comes down to), and the showroom's.
        let drone = if show.there { show.next } else { self.title };
        if let Some(title) = drone {
            let (hover, look) = self.drone(&title);
            show.headings[0] = level_heading(look - hover);
        }
        if show.there || show.leaving.is_none() {
            let (eye, car) = self.showroom_shot(&show);
            show.headings[1] = level_heading(car - eye);
        }
        if show.ready() {
            show = self.showroom_keys(ctx, show, pointer);
        }
        self.showroom = Some(show);
        if show.due() {
            if show.there {
                self.move_to_the_drone(ctx);
            } else {
                self.move_to_the_showroom(ctx);
            }
        }
        let Some(show) = self.showroom else {
            return;
        };
        if show.gone() {
            self.showroom = None;
            self.state = GameState::Ready;
        } else if show.there {
            self.car.heading = show.car_heading();
            self.place_player(ctx);
        } else {
            self.drive_traffic(ctx, dt);
            self.drive_riders(ctx, dt);
            self.drive_oncoming(ctx, dt);
            self.loop_title_traffic(ctx);
        }
        self.rain_effects(ctx, 0.0);
        self.drone_camera(ctx);
    }

    /// The showroom's keys and the mouse this step, once the car is shown.
    /// In CARS, Up and Down, or the mouse dragging or tapping it, turn the
    /// wheel of the paints ([`wheel::step`]), the car shown in each; Space,
    /// or a tap on the band, picks the paint in it, if it is unlocked, as the
    /// paint driven, and goes back (a locked one can't be picked). In the
    /// handbook, Left and Right, or the mouse swiping it, turn its pages
    /// ([`pager::step`]). Escape, or the U-turn sign clicked, begins the way
    /// back ([`Self::leave_the_showroom`]), the paint driven as it was.
    fn showroom_keys(
        &mut self,
        ctx: &mut EngineCtx,
        mut show: Showroom,
        pointer: Pointer,
    ) -> Showroom {
        let rects = self.showroom_rects(&*ctx.renderer());
        let on =
            |rect: Option<[f32; 4]>| rect.is_some_and(|rect| pointer.clicked && pointer.over(rect));
        match show.room {
            Room::Unlockables => {
                let wheel = rects.map(|r| r.paints).unwrap_or_default();
                let pressed = wheel::step(&mut show.wheel, wheel, pointer, Self::menu_keys(ctx));
                show.shown = show.wheel.picked();
                if let Some(paint) = pressed.filter(|&p| self.unlocks.unlocked(p, self.best_ever)) {
                    self.driven = paint;
                    self.leave_the_showroom(ctx, &mut show);
                    return show;
                }
            }
            Room::Handbook => {
                let input = ctx.input();
                let keys = (
                    input.is_key_just_pressed(Key::Left),
                    input.is_key_just_pressed(Key::Right),
                );
                let (area, pitch) = rects.map_or(([0.0; 4], 1.0), |r| (r.page, r.pitch));
                pager::step(&mut show.pager, area, pitch, pointer, keys);
            }
        }
        if ctx.input().is_key_just_pressed(Key::Escape) || on(rects.map(|r| r.back)) {
            self.leave_the_showroom(ctx, &mut show);
        }
        show
    }

    /// Whether the rival is turned the player's own way out, yellow with black
    /// stripes: while the player drives the rival's paint
    /// ([`config::RIVAL_PAINT`]), black with a yellow stripe, the rival is the
    /// other way about.
    pub(crate) fn rival_turned(&self) -> bool {
        self.driven == config::RIVAL_PAINT
    }

    /// The model a traffic car of `variant` is drawn with
    /// ([`TrafficVariant`]): its own, but the rival, turned
    /// ([`Self::rival_turned`]), is the player's car in its own paint.
    pub(crate) fn traffic_model(&self, variant: usize) -> Option<&Model> {
        if variant == config::RIVAL_CAR && self.rival_turned() {
            return self.player_paints.first();
        }
        pick_model(&self.traffic_cars, variant)
    }

    /// The paint the player's car is drawn in: in CARS, the one on the
    /// wheel's band (blacked out instead, if it is locked:
    /// [`Self::blacked_out`]); everywhere else, the one driven.
    pub(crate) fn paint_drawn(&self) -> usize {
        self.showroom
            .filter(|show| show.there && show.room == Room::Unlockables)
            .map_or(self.driven, |show| show.shown)
    }

    /// Whether CARS shows a paint not unlocked yet: the car is drawn
    /// blacked out in its place.
    pub(crate) fn blacked_out(&self) -> bool {
        self.showroom
            .filter(|show| show.there && show.room == Room::Unlockables)
            .is_some_and(|show| !self.unlocks.unlocked(show.shown, self.best_ever))
    }

    /// The U-turn sign, or Escape, in the showroom: the way back begins. The main menu it
    /// goes back to is picked now, further on along the road: its drone's view
    /// begins past all that the showroom's road was streamed to, so that its
    /// traffic fills it ([`Self::title_start_from`]). Up in the sky, the
    /// camera turns to the way that drone looks. The showroom's music and the
    /// idling engine fade away as it rises ([`Self::showroom_sound_down`]),
    /// and the paint driven is kept ([`Self::keep_save`]).
    fn leave_the_showroom(&mut self, ctx: &mut EngineCtx, show: &mut Showroom) {
        let Some(title) = self.title else {
            return;
        };
        self.showroom_sound_down(ctx);
        self.keep_save();
        let streaming = ctx.scene().config();
        let far = show.s + f64::from(streaming.spawn_ahead + streaming.spawn_interval);
        let start = self.title_start_from(far);
        let lane = lanes::nearest_open(&self.road, start, 0.0);
        let next = Title {
            start,
            lane,
            drive_in: None,
            whooshed: false,
            ..title
        };
        let (hover, look) = self.drone(&next);
        show.headings[0] = level_heading(look - hover);
        show.next = Some(next);
        show.leaving = Some(0.0);
    }

    /// At the top of the rise on the way there, out of the camera's sight,
    /// the world moves on to the showroom: every car on the road goes, and
    /// the stream walks on to the showroom's place ([`Self::walk_to`]), with
    /// no traffic on any of it. The car is set down there in the middle lane,
    /// to turn from where it is to be as the camera looks down at it; and the
    /// showroom's music and the car's idling come in ([`Self::showroom_sound_up`]).
    fn move_to_the_showroom(&mut self, ctx: &mut EngineCtx) {
        let Some(mut show) = self.showroom else {
            return;
        };
        show.there = true;
        self.showroom = Some(show);
        self.clear_traffic(ctx);
        self.walk_to(ctx, show.s);
        self.car = CarState {
            offset: Self::lane_x(config::LANES / 2),
            heading: show.car_heading(),
            ..CarState::default()
        };
        self.brake_lit = false;
        self.place_player(ctx);
        self.showroom_sound_up(ctx);
    }

    /// The showroom's sound comes in, from nothing, as the camera comes down
    /// to the car from the top of its rise: its music
    /// ([`config::SHOWROOM_MUSIC_ASSET`]), and in Unlockables, where the car
    /// is shown, its engine idling (its hum, slowed to
    /// [`config::SHOWROOM_IDLE_RATE`]), soft under it.
    fn showroom_sound_up(&mut self, ctx: &mut EngineCtx) {
        let Some(sounds) = &self.sounds else {
            return;
        };
        if self.showroom_sound.is_some() {
            return;
        }
        let down = Duration::from_secs_f32(config::SHOWROOM_IN - Showroom::swap_at());
        let audio = ctx.audio();
        let music = audio.play_layer(sounds.showroom_music, Volume::SILENT);
        audio.set_layer_volume(music, config::SHOWROOM_MUSIC_VOLUME, down);
        let room = self.showroom.map_or(Room::Unlockables, |show| show.room);
        let idle = (room == Room::Unlockables).then(|| {
            let idle = audio.play_layer(sounds.engine_hum, Volume::SILENT);
            audio.set_layer_rate(idle, config::SHOWROOM_IDLE_RATE, Duration::ZERO);
            audio.set_layer_volume(idle, config::SHOWROOM_IDLE_VOLUME, down);
            idle
        });
        self.showroom_sound = Some(ShowroomSound { music, idle });
    }

    /// The showroom's sound goes, fading away as the camera rises on the way
    /// back, gone by the top.
    fn showroom_sound_down(&mut self, ctx: &mut EngineCtx) {
        if let Some(sound) = self.showroom_sound.take() {
            let rise = Duration::from_secs_f32(Showroom::swap_at());
            ctx.audio().stop_layer(sound.music, rise);
            if let Some(idle) = sound.idle {
                ctx.audio().stop_layer(idle, rise);
            }
        }
    }

    /// At the top of the rise on the way back, out of the camera's sight,
    /// the world moves on to the main menu's drone, further on still
    /// ([`Self::leave_the_showroom`]): the stream walks on to it, filled with
    /// a car on every traffic lot, its car's lane cleared; and the freeway's
    /// sound comes back up as the camera comes down to it.
    fn move_to_the_drone(&mut self, ctx: &mut EngineCtx) {
        let Some(mut show) = self.showroom else {
            return;
        };
        let Some(title) = show.next.take() else {
            return;
        };
        show.there = false;
        self.showroom = Some(show);
        self.title = Some(title);
        self.car = CarState {
            offset: Self::lane_x(title.lane),
            ..CarState::default()
        };
        self.walk_to(ctx, title.entry_s());
        self.clear_title_lane(ctx);
        self.place_player(ctx);
        if let Some(traffic) = self.traffic_layer {
            let down = Duration::from_secs_f32(Showroom::swap_at());
            ctx.audio()
                .set_layer_volume(traffic, config::TITLE_TRAFFIC_VOLUME, down);
        }
    }

    /// Every car on the road goes: its traffic, the cars coming the other
    /// way and up the ramps, and any left on a road the player turned off.
    fn clear_traffic(&mut self, ctx: &mut EngineCtx) {
        let world = ctx.world();
        let mut cars: Vec<Entity> = world.query::<&Driver>().iter().map(|(e, _)| e).collect();
        cars.extend(world.query::<&Oncoming>().iter().map(|(e, _)| e));
        cars.extend(world.query::<&RampRider>().iter().map(|(e, _)| e));
        cars.extend(world.query::<&Ghost>().iter().map(|(e, _)| e));
        cars.sort_unstable();
        cars.dedup();
        let scene = ctx.scene_mut();
        for e in cars {
            scene.despawn(e);
        }
    }

    /// Where the showroom stands this time: [`config::SHOWROOM_AWAY`] on
    /// along the road from `from`, how far picked at random (from the seed, a
    /// pick of its own each time), and on from there, if need be, to a level
    /// stretch of three lanes, each its own all the way (no lane leaving for
    /// an exit or joining from an entrance), from [`config::SHOWROOM_CLEAR`]
    /// back down the road from the car to past its camera, and no interchange
    /// within [`config::INTERCHANGE_OPEN_BLEND`] of any of it; but looking no
    /// further than [`config::TITLE_SEARCH`] for it.
    fn showroom_at(&mut self, from: f64) -> f64 {
        self.showroom_visits += 1;
        let pick = self.showroom_visits.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let unit = unit_of(hash_u64(self.seed ^ 0x5A0B_700A ^ pick));
        let [near, far] = config::SHOWROOM_AWAY;
        let mut s = from + f64::from(near + (far - near) * unit);
        let (back, ahead) = (
            f64::from(config::SHOWROOM_CLEAR),
            f64::from(config::SHOWROOM_BACK_MOST),
        );
        let clear = f64::from(config::INTERCHANGE_OPEN_BLEND);
        let progress = ramp_progress(self.session_time);
        let (first, most) = (s, s + f64::from(config::TITLE_SEARCH));
        loop {
            self.road.extend_to(s + ahead + clear, progress);
            let (from, to) = (s - back, s + ahead);
            let level = self.road.rise(s);
            let along = (0..=((to - from) / 5.0) as usize).map(|k| from + 5.0 * k as f64);
            let fits = self
                .road
                .crossings()
                .all(|c| c.s < from - clear || c.s > to + clear)
                && along
                    .clone()
                    .all(|at| lanes::joinable(&self.road, at) == [true; config::LANES])
                && along
                    .clone()
                    .all(|at| (self.road.rise(at) - level).abs() < 0.3);
            // Should no stretch fit, the first place tried: rather a showroom
            // by an interchange than none ([`config::TITLE_SEARCH`]).
            if fits || s >= most {
                return if fits { s } else { first };
            }
            s += 10.0;
        }
    }

    /// How far from the car the showroom's camera stands: far enough that
    /// the circle the car turns in fills [`config::SHOWROOM_FRAME`]'s share
    /// of the view's width, never nearer than its least, nor further than
    /// [`config::SHOWROOM_BACK_MOST`].
    fn showroom_back(&self, show: &Showroom) -> f32 {
        let [fill, nearest] = config::SHOWROOM_FRAME;
        let radius = self.player_car.footprint.length().max(1.0);
        let wide = (config::SHOWROOM_FOV_DEG * 0.5).to_radians().tan() * show.aspect;
        (radius / (fill * wide)).clamp(nearest, config::SHOWROOM_BACK_MOST)
    }

    /// Where the showroom's camera stands at the car, and the point on the
    /// car it looks at: in the middle lane in front of it
    /// ([`Self::showroom_back`]), [`config::SHOWROOM_EYE`] over the road,
    /// looking back down the road.
    fn showroom_shot(&self, show: &Showroom) -> (Vec3, Vec3) {
        let [high, look] = config::SHOWROOM_EYE;
        let surface = |s: f64| ROAD_SURFACE_Y + self.road.rise(s);
        let middle = f64::from(Self::lane_x(config::LANES / 2));
        let back = show.s + f64::from(self.showroom_back(show));
        let eye = self
            .road
            .world(self.road.pose(back).beside(middle), surface(back) + high);
        let car = self.road.world(
            self.road.pose(show.s).beside(middle),
            surface(show.s) + look,
        );
        (eye, car)
    }

    /// Where the camera is through the showroom ([`crate::showroom`]), and
    /// the point it looks at. At a drone's, its view looking up into the sky
    /// and rising; at the showroom, coming down to the road in front of the
    /// car still looking up, and looking down at it. Up in the sky it turns
    /// from the drone's way to the showroom's ([`Showroom::looking`]).
    /// Looking up, the two are the same: so is the world moving on under it
    /// unseen.
    fn showroom_view(&self, show: &Showroom) -> Option<(Vec3, Vec3)> {
        let sky = config::SHOWROOM_SKY_PITCH_DEG.to_radians();
        let up = Vec3::Y * config::SHOWROOM_SKY * show.risen();
        let (eye, pitch, reach) = if show.there {
            let (eye, car) = self.showroom_shot(show);
            let (_, pitch, reach) = aim(car - eye);
            (eye, sky + (pitch - sky) * show.looked_down(), reach)
        } else {
            let (hover, look) = self.drone(&self.title?);
            let (_, pitch, reach) = aim(look - hover);
            (hover, pitch + (sky - pitch) * show.looked_up(), reach)
        };
        let eye = eye + up;
        Some((eye, eye + look_along(show.looking(), pitch) * reach))
    }

    /// How opaque the HUD's signs are: fading up as the run begins from the
    /// title, otherwise all there.
    pub(crate) fn signs_alpha(&self) -> f32 {
        if config::HUD_FADE_SECONDS <= 0.0 {
            return 1.0;
        }
        1.0 - (self.signs_fade / config::HUD_FADE_SECONDS).clamp(0.0, 1.0)
    }

    /// While the title's drone looks back down the road, keep the world it
    /// sees standing: let nothing go that is nearer than the far end of its
    /// view, however far that is behind the car; and at the showroom, as far
    /// back down the road from the car as the drone's view reaches. Otherwise
    /// the usual [`config::DESPAWN_BEHIND`], and as much again as a crash has
    /// left the camera behind its place ([`Self::camera_lag`]).
    fn keep_title_view(&self, ctx: &mut EngineCtx) {
        let at_showroom = self.showroom.is_some_and(|show| show.there);
        let behind = match self.title {
            // At the showroom, its camera looks back down the road as far.
            _ if at_showroom => config::DRONE_VIEW + config::DRONE_ROOM,
            Some(title) => {
                ((self.s - title.far_s()) as f32 + config::DRONE_ROOM).max(config::DESPAWN_BEHIND)
            }
            None => config::DESPAWN_BEHIND + self.camera_lag as f32,
        };
        let streaming = ctx.scene().config();
        if streaming.despawn_behind != behind {
            ctx.scene_mut().set_config(StreamingConfig {
                despawn_behind: behind,
                ..streaming
            });
        }
    }

    /// How far behind the car the terrain is kept: just past the chase camera
    /// ([`config::TERRAIN_BEHIND`]), wherever a crash has left it
    /// ([`Self::camera_lag`]); or while the title's drone or the showroom's
    /// camera looks back down the road, as far past the far end of its view.
    fn terrain_behind(&self) -> f64 {
        let usual = f64::from(config::TERRAIN_BEHIND) + self.camera_lag;
        if self.showroom.is_some_and(|show| show.there) {
            return usual + f64::from(config::DRONE_VIEW);
        }
        self.title
            .map_or(usual, |title| (self.s - title.far_s()).max(0.0) + usual)
    }

    /// Clear the title's car's lane of traffic down the drone's view, from
    /// its far end to [`config::DRONE_LANE_CLEAR`] ahead of the drone, so the
    /// car comes in down an open lane: each car there moves over to a lane
    /// beside it with room for it, or goes. The traffic keeps to its lanes
    /// until the player has the car, so the lane stays open.
    fn clear_title_lane(&mut self, ctx: &mut EngineCtx) {
        let Some(title) = self.title else {
            return;
        };
        let open = title.far_s() - f64::from(config::DRONE_ROOM)
            ..=title.drone_s() + f64::from(config::DRONE_LANE_CLEAR);
        let mut cars: Vec<(Entity, usize, f64)> = ctx
            .world()
            .query::<(&Driver, &Obstacle)>()
            .iter()
            .map(|(e, (driver, _))| (e, driver.lane, driver.s))
            .collect();
        let room = f64::from(config::DRONE_ROOM);
        let mut gone = Vec::new();
        for i in 0..cars.len() {
            let (entity, lane, s) = cars[i];
            if lane != title.lane || !open.contains(&s) {
                continue;
            }
            let beside = [lane.wrapping_sub(1), lane + 1]
                .into_iter()
                .filter(|&to| to < config::LANES && lanes::open(&self.road, s)[to])
                .find(|&to| {
                    cars.iter().all(|&(other, at_lane, at)| {
                        other == entity || at_lane != to || (at - s).abs() > room
                    })
                });
            let moved = beside.and_then(|to| {
                let mut driver = ctx.world_mut().get::<&mut Driver>(entity).ok()?;
                driver.settle_in(to);
                driver.car.offset = driver.line(to);
                Some(to)
            });
            match moved {
                Some(to) => cars[i].1 = to,
                None => gone.push(entity),
            }
        }
        let scene = ctx.scene_mut();
        for e in gone {
            scene.despawn(e);
        }
    }

    /// Keep the title's traffic coming past the drone however long it
    /// hovers: a car that has driven out to the far end of the streamed world
    /// ahead comes back in at the far end of the drone's view, out of the fog,
    /// in its lane and at a pace of its own. One in the car's lane comes back
    /// in ahead of the drone instead, out of its sight, so that lane stays open
    /// down the view. An oncoming car driven out past the far end of the view
    /// comes back in at the far end of the world ahead. Each waits until there
    /// is room in its lane ([`config::DRONE_ROOM`]).
    fn loop_title_traffic(&mut self, ctx: &mut EngineCtx) {
        let Some(mut title) = self.title else {
            return;
        };
        let ahead = self.s + f64::from(ctx.scene().config().spawn_ahead - config::DRONE_ROOM);
        let room = f64::from(config::DRONE_ROOM);
        let has_room = |cars: &[(Entity, usize, f64)], entity: Entity, lane: usize, to: f64| {
            cars.iter().all(|&(other, at_lane, at)| {
                other == entity || at_lane != lane || (at - to).abs() > room
            })
        };

        let mut cars: Vec<(Entity, usize, f64)> = ctx
            .world()
            .query::<&Driver>()
            .without::<&Chasing>()
            .iter()
            .map(|(e, driver)| (e, driver.lane, driver.s))
            .collect();
        let mut back = Vec::new();
        for i in 0..cars.len() {
            let (entity, lane, s) = cars[i];
            if s <= ahead {
                continue;
            }
            let to = if lane == title.lane {
                title.drone_s() + f64::from(config::DRONE_LANE_CLEAR)
            } else {
                title.far_s()
            };
            if has_room(&cars, entity, lane, to) {
                cars[i].2 = to;
                back.push((entity, to));
            }
        }
        let speed = self.run_speed();
        for (entity, to) in back {
            title.loops += 1;
            let unit = unit_of(hash_u64(
                self.seed ^ title.loops.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            ));
            let share = config::TRAFFIC_SHARE_MIN
                + (config::TRAFFIC_SHARE_MAX - config::TRAFFIC_SHARE_MIN) * unit;
            if let Ok(mut driver) = ctx.world_mut().get::<&mut Driver>(entity) {
                driver.s = to;
                // A long vehicle keeps its own slow pace.
                if driver.exits {
                    driver.share = share;
                }
                driver.speed = driver.share * speed;
                driver.car.heading = 0.0;
                let lane = driver.lane;
                driver.settle_in(lane);
            }
        }

        // The other carriageway's, the other way.
        let mut oncoming: Vec<(Entity, usize, f64)> = ctx
            .world()
            .query::<&Oncoming>()
            .iter()
            .map(|(e, car)| (e, car.driver.lane, car.driver.s))
            .collect();
        let far = title.far_s();
        let mut round = Vec::new();
        for i in 0..oncoming.len() {
            let (entity, lane, s) = oncoming[i];
            if s < far && has_room(&oncoming, entity, lane, ahead) {
                oncoming[i].2 = ahead;
                round.push(entity);
            }
        }
        for entity in round {
            if let Ok(mut car) = ctx.world_mut().get::<&mut Oncoming>(entity) {
                car.driver.s = ahead;
            }
        }
        self.title = Some(title);
    }

    /// Point the camera for the title: the drone where it hovers, looking back
    /// down the road ([`Self::drone`]); once the car is coming in, its look
    /// turning onto the car, and from [`config::DRONE_FOLLOW_FROM`] of the way
    /// on, going over to the chase camera's place behind it ([`Title::follow`]),
    /// to be there, moving with it, as the player takes it.
    fn drone_camera(&self, ctx: &mut EngineCtx) {
        if let Some((position, target)) = self.title_view() {
            let camera = ctx.camera_mut();
            camera.set_position(position);
            camera.set_target(target);
            camera.set_fov_y(self.title_fov().to_radians());
        }
    }

    /// The title camera's vertical field of view, in degrees: the drone's
    /// long lens ([`config::DRONE_FOV_DEG`]), widening to the chase camera's
    /// ([`config::CAMERA_FOV_DEG`]) as the car comes in ([`Title::widen`]).
    fn title_fov(&self) -> f32 {
        let drone_fov = config::DRONE_FOV_DEG;
        if let Some(show) = &self.showroom {
            let fov = config::SHOWROOM_FOV_DEG;
            return if show.there {
                fov
            } else {
                drone_fov + (fov - drone_fov) * show.looked_up()
            };
        }
        let widen = self
            .title
            .and_then(|title| title.progress())
            .map_or(0.0, Title::widen);
        drone_fov + (config::CAMERA_FOV_DEG - drone_fov) * widen
    }

    /// Where the title's camera is and the point it looks at
    /// ([`Self::drone_camera`]), while there is a title.
    pub(crate) fn title_view(&self) -> Option<(Vec3, Vec3)> {
        if let Some(show) = &self.showroom {
            return self.showroom_view(show);
        }
        let title = self.title?;
        let (hover, look) = self.drone(&title);
        Some(match title.progress() {
            None => (hover, look),
            Some(progress) => {
                let car = self.player_position();
                let forward = Road::forward(self.camera_heading());
                let behind = self.chase.desired_position(car, forward);
                let ahead = self.chase.desired_target(car);
                let follow = Title::follow(progress);
                let on_car = look.lerp(
                    car + Vec3::Y * config::DRONE_LOOK[2],
                    Title::on_the_car(progress),
                );
                (hover.lerp(behind, follow), on_car.lerp(ahead, follow))
            }
        })
    }

    /// The way the camera looks, level, as a heading: the title's camera's
    /// own while there is a title, otherwise the chase camera's
    /// ([`Self::camera_heading`]).
    fn view_heading(&self) -> f64 {
        match self.title_view() {
            Some((eye, target)) => {
                let look = target - eye;
                f64::from(look.x).atan2(f64::from(-look.z))
            }
            None => self.camera_heading(),
        }
    }

    /// Where the night lights are picked from, nearest first, and the way
    /// their far-ahead fade is measured: the car and the way it points; or
    /// while there is a title, a chase camera's distance on from its camera
    /// along its level look, at the car's height. As the player takes the car
    /// that is where the car is.
    pub(crate) fn light_focus(&self) -> (Vec3, Vec3) {
        let (car, forward) = (self.player_position(), self.player_forward());
        match self.title_view() {
            Some((eye, target)) => {
                let look = Vec3::new(target.x - eye.x, 0.0, target.z - eye.z)
                    .try_normalize()
                    .unwrap_or(forward);
                let at = eye + look * config::CHASE_DISTANCE;
                (Vec3::new(at.x, car.y, at.z), look)
            }
            None => (car, forward),
        }
    }

    /// Where the title's drone is now, swaying as it hovers
    /// ([`Title::sway`]) [`config::DRONE_OUT`] beyond the right guardrail and
    /// [`config::DRONE_HEIGHT`] over the road, and the point it looks at back
    /// down the road ([`config::DRONE_LOOK`]).
    pub(crate) fn drone(&self, title: &Title) -> (Vec3, Vec3) {
        let [along, across, up] = title.sway();
        let surface = |s: f64| ROAD_SURFACE_Y + self.road.rise(s);
        let s = title.drone_s() + f64::from(along);
        let out = lanes::rails(&self.road, s).right + config::DRONE_OUT + across;
        let hover = self.road.world(
            self.road.pose(s).beside(f64::from(out)),
            surface(s) + config::DRONE_HEIGHT + up,
        );
        let [back, side, high] = config::DRONE_LOOK;
        let s = title.drone_s() - f64::from(back);
        let look = self
            .road
            .world(self.road.pose(s).beside(f64::from(side)), surface(s) + high);
        (hover, look)
    }

    /// The way the chase camera looks: down the road, or where an exit's ramp
    /// is leaving it and the car is going off along its lane, down that
    /// ([`lanes::lane_heading`]).
    fn camera_heading(&self) -> f64 {
        self.road.heading(self.s) + lanes::lane_heading(&self.road, self.s, self.car.offset)
    }

    /// The streamed obstacles the player touches at `speed`, and how
    /// ([`Touch`]).
    ///
    /// An obstacle is any entity with the [`Obstacle`] marker (the road and
    /// buildings have none), so this reads where each stands on the road and
    /// its model, and runs the game-side footprint test ([`Self::hits`]). How
    /// the cars touch is read from the same two boxes in the road's plane; in
    /// a curve the two can differ by a hair at the very edge of a touch, which
    /// counts as glancing.
    fn touches(&self, ctx: &EngineCtx, speed: f32) -> Vec<(Entity, Touch)> {
        let player = Wrecked::driving(
            Who::Player,
            &self.road,
            self.s,
            self.car.offset,
            self.car.heading,
            speed,
            0.0,
            self.player_car.footprint,
            self.player_car.half_height,
        );
        // A chasing cop keeps clear of the player's car until it catches it,
        // which is its own crash; and a cop's wreck cannot hurt it. The rival
        // can: driving into it as it brake-checks the player is a crash.
        ctx.world()
            .query::<(
                &Obstacle,
                &TrafficVariant,
                &Driver,
                Option<&Chasing>,
                Option<&Rival>,
            )>()
            .without::<&Harmless>()
            .iter()
            .filter(|(_e, (_, variant, driver, chasing, rival))| {
                (chasing.is_none() || rival.is_some())
                    && self.hits(driver.s, driver.car.offset, variant.0, driver.car.heading)
            })
            .map(|(e, (_, variant, driver, _, _))| {
                let model = pick_model(&self.traffic_cars, variant.0);
                let (half, half_height) =
                    model.map_or((Vec2::ZERO, 0.0), |m| (m.footprint, m.half_height));
                let other = Wrecked::driving(
                    Who::Traffic(e),
                    &self.road,
                    driver.s,
                    driver.car.offset,
                    driver.car.heading,
                    driver.speed,
                    0.0,
                    half,
                    half_height,
                );
                let glancing = Touch {
                    square: 0.0,
                    normal: (other.at - player.at).normalize_or_zero(),
                    depth: 0.0,
                    point: (player.at + other.at) * 0.5,
                };
                (e, touch(&player, &other).unwrap_or(glancing))
            })
            .collect()
    }

    /// A hit that did not end the run: the player's car bumped the traffic
    /// cars `touches` at `speed`, or the guardrail on side `rail`.
    ///
    /// The cars come apart and turn away from each other: each turned by up to
    /// [`config::CRASH_BUMP_TURN_DEG`] (all of it side to side), the traffic
    /// car shoved on by its share of the closing speed (all of it nose to
    /// tail). Off a guardrail the car turns back off it, at least half as far.
    /// The bump knocks out any accelerating ([`Self::boost`]), costs the run
    /// [`config::CRASH_BUMP_SLOWDOWN`] seconds of its speed-up, and plays the
    /// impact quietly, once in any [`config::CRASH_BUMP_COOLDOWN`].
    fn bump(
        &mut self,
        ctx: &mut EngineCtx,
        speed: f32,
        rail: Option<Side>,
        touches: &[(Entity, Touch)],
    ) {
        let turn = config::CRASH_BUMP_TURN_DEG.to_radians();
        // Turn `heading` away from `side`: no longer toward it at all, and
        // `by` away.
        let away = |heading: f32, side: f32, by: f32| (heading * side).min(0.0) * side - side * by;
        let pose = self.road.pose(self.s);
        let forward = DVec2::new(pose.theta.sin(), pose.theta.cos());
        let moving = self.player_forward() * speed;
        for (entity, touch) in touches {
            let hit = magnitude(
                speed,
                Struck::Car {
                    square: touch.square,
                },
            );
            let at = self
                .road
                .world(touch.point, self.surface() + config::SPARKS_BUMPER_HEIGHT);
            self.throw_sparks(ctx, at, moving, sparks_for(hit));
            let across = touch.normal.dot(pose.right()) as f32;
            let along = touch.normal.dot(forward) as f32;
            let Some((driver, half)) = ctx
                .world()
                .query_one::<(&Driver, &TrafficVariant)>(*entity)
                .ok()
                .and_then(|mut q| {
                    let (driver, variant) = q.get()?;
                    let half = pick_model(&self.traffic_cars, variant.0)?.footprint;
                    Some((driver.clone(), half))
                })
            else {
                continue;
            };
            // Each turned away from the other, and apart across the road half
            // each, and the car ahead on along it: with room between them to
            // drive on, and for the corners each turn swings out.
            let side = (driver.car.offset - self.car.offset).signum();
            let by = turn * across.abs().max(BUMP_LEAST_TURN);
            let (mine, theirs) = (
                away(self.car.heading, side, by),
                away(driver.car.heading, -side, by),
            );
            let swing =
                |half: Vec2, from: f32, to: f32| (reach(half, to) - reach(half, from)).max(0.0);
            let apart = touch.depth as f32
                + BUMP_ROOM
                + swing(self.player_car.footprint, self.car.heading, mine)
                + swing(half, driver.car.heading, theirs);
            let mut moved = driver;
            moved.car.offset += across * apart / 2.0;
            moved.s += f64::from(along.max(0.0) * apart);
            moved.car.heading = theirs;
            let closing = (speed - moved.speed).max(0.0);
            moved.speed += along.max(0.0) * closing * (1.0 + config::CRASH_RESTITUTION) / 2.0;
            self.car.heading = mine;
            // Only into room it has: a car the bump would push into another
            // stays where it is, and the player's car takes the whole push.
            if self.clear_of_traffic(ctx, *entity, &moved, half) {
                self.car.offset -= across * apart / 2.0;
                if let Ok(driver) = ctx.world_mut().query_one_mut::<&mut Driver>(*entity) {
                    *driver = moved;
                }
            } else {
                self.car.offset -= across * apart;
                self.s -= f64::from(along.max(0.0) * apart);
            }
        }
        if let Some(side) = rail {
            let side = if side == Side::Right { 1.0 } else { -1.0 };
            // From the car's side against the rail, toward its front.
            let face = lanes::rails(&self.road, self.s).toward(side);
            let ahead = f64::from(self.player_car.footprint.y * 0.5);
            let point = self.road.pose(self.s + ahead).beside(f64::from(face));
            let at = self
                .road
                .world(point, self.surface() + config::GUARDRAIL_H * 0.5);
            self.throw_sparks(ctx, at, moving, sparks_for(magnitude(speed, Struck::Rail)));
            let off = (self.car.heading * side).max(0.0) * config::CRASH_RAIL_RESTITUTION;
            self.car.heading = -side * off.max(turn / 2.0);
        }
        self.car.wheel = 0.0;
        // A bump knocks the accelerating out of the car.
        self.boost = 0.0;
        if self.bump_cooldown <= 0.0 {
            // Never below the run's starting speed.
            self.ramp_lost = (self.ramp_lost + config::CRASH_BUMP_SLOWDOWN).min(self.run_time);
            self.bump_cooldown = config::CRASH_BUMP_COOLDOWN;
            if let Some(sounds) = &self.sounds {
                ctx.audio().play_once(sounds.bump, config::BUMP_VOLUME);
            }
        }
        self.place_player(ctx);
    }

    /// Where the rear tyres are, left then right, `height` above the road: at
    /// the rear axle, [`config::TYRE_INSET`] in from the car's sides, turned
    /// with the car.
    fn rear_tyres(&self, height: f32) -> [Vec3; 2] {
        let (position, rotation) = (self.player_position(), self.player_rotation());
        let across = self.player_car.footprint.x - config::TYRE_INSET;
        // A fitted car faces `-Z`: its rear axle is toward `+Z`.
        let back = config::WHEELBASE / 2.0;
        let up = config::CAR_BOTTOM + height;
        [-across, across].map(|x| position + rotation * Vec3::new(x, up, back))
    }

    /// The rear tyres' effects this step, with `steer` held, Up just `pressed`
    /// or not, at `speed`, over `dt` seconds:
    ///
    /// - **Smoke** as the car accelerates: a puff of [`config::SMOKE_PUFF`]
    ///   off each tyre when Up is pressed (fewer the further into accelerating
    ///   the car already is), then [`config::SMOKE_WISPS`] a second thinning to
    ///   none as the speed builds to full.
    /// - **Marks** as it steers hard: once a steering key has been held at
    ///   full lock, or swinging the wheels over from the other lock, for
    ///   [`config::SKID_AFTER`] (time not steering hard drains it at
    ///   [`config::SKID_EASE`]), each tyre lays a mark flat on the road while it
    ///   still is, its
    ///   particles [`config::SKID_SPACING`] apart: further apart, and so
    ///   lighter, at first, closer and darker by [`config::SKID_FULL`].
    ///
    /// The emitters are placed at the tyres every step, so a mark starts where
    /// the tyre is and follows it.
    fn tyre_effects(
        &mut self,
        ctx: &mut EngineCtx,
        steer: f32,
        pressed: bool,
        braking: bool,
        speed: f32,
        dt: f32,
    ) {
        let Some(tyres) = self.tyres else {
            return;
        };
        // Steering hard: a key held at full lock, or swinging the wheels over
        // from the other lock (a flick).
        let hard = steer != 0.0 && (self.car.wheel.abs() >= 0.98 || self.car.wheel * steer < 0.0);
        self.skid_held = if hard {
            (self.skid_held + dt).min(config::SKID_FULL)
        } else {
            (self.skid_held - config::SKID_EASE * dt).max(0.0)
        };
        let skid = (self.skid_held - config::SKID_AFTER) / (config::SKID_FULL - config::SKID_AFTER);
        let steer_rate = if hard && skid > 0.0 {
            let [light, dark] = config::SKID_SPACING;
            speed / (light + (dark - light) * skid.min(1.0))
        } else {
            0.0
        };
        // Braking marks the road too, darker the harder it brakes.
        let brake_rate = if braking {
            let [light, dark] = config::BRAKE_MARK_SPACING;
            speed / (light + (dark - light) * self.brake)
        } else {
            0.0
        };
        // A wet road takes no marks: the water between tyre and road.
        let dry = 1.0 - self.weather.wet();
        let mark_rate = steer_rate.max(brake_rate) * dry;
        let building = self.accelerating(ctx) && self.boost < 1.0;
        let smoke_rate = if building {
            config::SMOKE_WISPS * (1.0 - self.boost)
        } else {
            0.0
        };

        let rotation = self.player_rotation();
        let velocity = self.player_forward() * speed;
        let smoke_at = self.rear_tyres(config::SMOKE_HEIGHT);
        let marks_at = self.rear_tyres(config::SKID_HEIGHT);
        let renderer = ctx.renderer();
        for (emitter, at) in tyres.smoke.into_iter().zip(smoke_at) {
            renderer.place_emitter(
                emitter,
                &Transform::from_position_rotation(at, rotation),
                velocity,
            );
        }
        for (emitter, at) in tyres.marks.into_iter().zip(marks_at) {
            renderer.place_emitter(
                emitter,
                &Transform::from_position_rotation(at, rotation),
                velocity,
            );
        }
        if pressed {
            let puff = (config::SMOKE_PUFF as f32 * (1.0 - self.boost)).round() as u32;
            for emitter in tyres.smoke {
                renderer.emit(emitter, puff);
            }
        }
        // The tyres squeal as the marks begin (the brakes screech of their
        // own, [`Self::brake_sounds`]).
        if steer_rate > 0.0 && self.tyre_rates.1 == 0.0 && !braking && dry > 0.5 {
            self.play_variant(ctx, |sounds| &sounds.skids, config::SKID_VOLUME);
        }
        self.set_tyre_rates(ctx, smoke_rate, mark_rate);
    }

    /// A run begins: the weather clears to fine (or is `--weather`'s), and the
    /// first puddle lies a little way on.
    fn begin_weather(&mut self) {
        self.weather.begin_run();
        self.next_puddle = self.s + f64::from(config::PUDDLE_EVERY.0);
    }

    /// On a wet road, the puddles the car reaches each nudge it into a slide
    /// ([`CarState::nudge`]), harder the faster it goes and the wetter the
    /// road: a random way, a random amount, each from where it lies, so the
    /// same road splashes the same.
    fn splash_through_puddles(&mut self, speed: f32) {
        let (near, far) = config::PUDDLE_EVERY;
        if self.next_puddle > self.s + f64::from(far) {
            // The road changed under the car (a ramp taken): the next is near.
            self.next_puddle = self.s + f64::from(near);
        }
        if self.s < self.next_puddle {
            return;
        }
        let unit = |h: u64| (h >> 40) as f32 / (1u64 << 24) as f32;
        let roll = hash_u64(self.seed ^ (self.next_puddle as u64) ^ 0x9DD1_E50F_C0DE);
        self.next_puddle = self.s + f64::from(near + (far - near) * unit(roll));
        let wet = self.weather.wet();
        if wet <= 0.0 {
            return;
        }
        let (least, most) = config::PUDDLE_KICK_DEG;
        let fast = speed / config::SPEED_MAX;
        let kick = ((least + (most - least) * unit(hash_u64(roll))) * fast * fast * wet)
            .min(config::PUDDLE_KICK_MAX_DEG);
        let way = if roll & 1 == 0 { 1.0 } else { -1.0 };
        self.car.nudge(way * kick.to_radians());
    }

    /// The rain: its drops over the road ahead of the camera, as many as it
    /// rains, lit as the sky is and coming at the camera the more the faster
    /// the car is going (`speed`, `0` standing still), and the spray thrown up
    /// behind the rear tyres, as much as the road is wet and the car is fast.
    fn rain_effects(&mut self, ctx: &mut EngineCtx, speed: f32) {
        let Some(rain_fx) = self.rain_fx else {
            return;
        };
        let rain = self.weather.rain();
        let wet = self.weather.wet();
        let drops = config::RAIN_DROPS * rain;
        let spray = config::SPRAY_RATE * wet * (speed / config::SPEED_MAX).min(1.0);
        // Lit as the sky is: brighter by day, faint at night.
        let sky = self.look().sky.sky_horizon_color;
        let light = (0.2126 * sky[0] + 0.7152 * sky[1] + 0.0722 * sky[2])
            .max(config::RAIN_LEAST_LIGHT)
            * config::RAIN_LIGHT;
        let color = [light, light, light * 1.04, config::RAIN_ALPHA];
        // Leaning back at the camera by the car's speed against the run's, in
        // steps too small to see, so it is not set again every frame.
        let slant =
            (rain_slant(speed / self.run_speed().max(f32::EPSILON)) * 100.0).round() / 100.0;

        // Over the road ahead of the camera, facing down it, so the drops come
        // back at the camera as the car drives into them: ahead of the way it
        // looks, through the title.
        let heading = self.view_heading();
        let ahead = Road::forward(heading);
        let at =
            ctx.camera().position() + ahead * config::RAIN_AHEAD + Vec3::Y * config::RAIN_ABOVE;
        let facing = Road::rotation(heading);
        let rotation = self.player_rotation();
        let tyres = self.rear_tyres(config::SPRAY_HEIGHT);
        let velocity = self.player_forward() * speed;
        let renderer = ctx.renderer();
        renderer.place_emitter(
            rain_fx.drops,
            &Transform::from_position_rotation(at, facing),
            velocity,
        );
        for (emitter, at) in rain_fx.spray.into_iter().zip(tyres) {
            renderer.place_emitter(
                emitter,
                &Transform::from_position_rotation(at, rotation),
                velocity,
            );
        }
        // Set again only when they change: the colour in steps it is not seen
        // to take.
        let (was_drops, was_spray, was_color, was_slant) = self.rain_rates;
        let moved = color
            .iter()
            .zip(was_color)
            .any(|(a, b)| (a - b).abs() > 0.01 * b.max(0.05));
        if drops != was_drops || moved || slant != was_slant {
            renderer.set_emitter(rain_fx.drops, &rain_params(drops, color, slant));
        }
        if spray != was_spray || moved {
            for emitter in rain_fx.spray {
                renderer.set_emitter(emitter, &spray_params(spray, color));
            }
        }
        let color = if moved { color } else { was_color };
        self.rain_rates = (drops, spray, color, slant);
    }

    /// Set the tyre smoke's and marks' rates, if they changed.
    fn set_tyre_rates(&mut self, ctx: &mut EngineCtx, smoke: f32, marks: f32) {
        let Some(tyres) = self.tyres else {
            return;
        };
        let renderer = ctx.renderer();
        if smoke != self.tyre_rates.0 {
            for emitter in tyres.smoke {
                renderer.set_emitter(emitter, &smoke_params(smoke));
            }
        }
        if marks != self.tyre_rates.1 {
            for emitter in tyres.marks {
                renderer.set_emitter(emitter, &mark_params(marks));
            }
        }
        self.tyre_rates = (smoke, marks);
    }

    /// Reward threading between two obstacles side by side: a traffic car on
    /// each side of the player's, or a car on one and a guardrail on the other,
    /// both within [`config::NEAR_MISS_GAP`] of its body as it passes them.
    ///
    /// "Beside" is the bodies overlapping along the road. On each side the
    /// nearest obstacle counts; its gap is the space between the bodies across
    /// the road. Each pair pays once, while either of its cars is still
    /// beside the player's: [`config::NEAR_MISS_POINTS`], scaled by how far the
    /// run has sped up, and by [`config::SCORE_BOOST`] while Up is held. The
    /// bonus shows over the car ([`Self::bonuses`]).
    fn near_misses(&mut self, ctx: &mut EngineCtx) {
        let half = self.player_car.footprint;
        let mine = reach(half, self.car.heading);
        // The nearest obstacle on a side so far, and its gap.
        type Nearest = Option<(Beside, f32)>;
        let (mut left, mut right): (Nearest, Nearest) = (None, None);
        let nearer = |slot: &mut Nearest, what: Beside, gap: f32| {
            if slot.is_none_or(|(_, nearest)| gap < nearest) {
                *slot = Some((what, gap));
            }
        };
        let mut beside_now = Vec::new();
        let mut honk = Vec::new();
        for (entity, (driver, variant)) in ctx
            .world()
            .query::<(&Driver, &TrafficVariant)>()
            .without::<&Chasing>()
            .without::<&Harmless>()
            .iter()
        {
            let Some(model) = pick_model(&self.traffic_cars, variant.0) else {
                continue;
            };
            let along = (driver.s - self.s).abs() as f32;
            if driver.wrecked || along >= half.y + model.footprint.y {
                continue;
            }
            beside_now.push(Beside::Car(entity));
            let across = driver.car.offset - self.car.offset;
            let gap = across.abs() - mine - reach(model.footprint, driver.car.heading);
            if gap <= config::NEAR_MISS_GAP && !self.honked.contains(&entity) {
                honk.push(entity);
            }
            let side = if across < 0.0 { &mut left } else { &mut right };
            nearer(side, Beside::Car(entity), gap);
        }
        let rails = lanes::rails(&self.road, self.s);
        nearer(&mut left, Beside::Rail, self.car.offset - mine - rails.left);
        nearer(
            &mut right,
            Beside::Rail,
            rails.right - self.car.offset - mine,
        );

        // A car passed this close honks, once while it is beside the car; an
        // ambulance instead hands the player a spare life.
        self.honked
            .retain(|car| beside_now.contains(&Beside::Car(*car)));
        for car in honk {
            self.honked.push(car);
            if ctx.world().get::<&Ambulance>(car).is_ok() {
                self.pick_up_life(ctx, car);
            } else {
                self.play_variant(ctx, |sounds| &sounds.horns, config::HORN_VOLUME);
            }
        }

        // Forget the pairs that have fallen behind.
        self.threaded.retain(|pair| {
            [pair.0, pair.1]
                .iter()
                .any(|what| matches!(what, Beside::Car(_)) && beside_now.contains(what))
        });
        let (Some((l, l_gap)), Some((r, r_gap))) = (left, right) else {
            return;
        };
        let close = |gap: f32| gap <= config::NEAR_MISS_GAP;
        let pair = (l, r);
        if !close(l_gap) || !close(r_gap) || pair == (Beside::Rail, Beside::Rail) {
            return;
        }
        if self.threaded.contains(&pair) {
            return;
        }
        self.threaded.push(pair);
        self.pay(config::NEAR_MISS_POINTS, BonusKind::Needle);
        // A cop on the player's tail cannot fit through after it.
        self.squeeze_cops(ctx, pair);
    }

    /// Age the near-miss bonuses showing by `dt` seconds, dropping the ones
    /// that have had their time ([`config::HUD_BONUS_SECONDS`]).
    fn age_bonuses(&mut self, dt: f32) {
        for bonus in &mut self.bonuses {
            bonus.age += dt;
        }
        self.bonuses
            .retain(|bonus| bonus.age < config::HUD_BONUS_SECONDS);
    }

    /// Put the traffic car `entity` where the wreck has its `car`: its
    /// transform directly, and its driver (stood on the brakes) through how far
    /// along and across the road it is, for the rest of the game to read.
    fn place_wrecked(&self, ctx: &mut EngineCtx, entity: Entity, car: &Wrecked) {
        let (s, offset) = self.road.locate(car.at, car.s);
        let heading = (car.heading - self.road.heading(s)) as f32;
        let (position, rotation) = car.transform(&self.road);
        let Ok((t, driver, body)) = ctx.world_mut().query_one_mut::<(
            &mut TransformComponent,
            &mut Driver,
            Option<&PhysicsBodyComponent>,
        )>(entity) else {
            return;
        };
        t.transform.position = position;
        t.transform.rotation = rotation;
        driver.s = s;
        driver.car.offset = offset as f32;
        driver.car.heading = heading;
        driver.speed = car.velocity.length() as f32;
        driver.hold_brakes();
        let handle = body.map(|body| body.handle);
        if let Some(handle) = handle {
            ctx.scene_mut()
                .physics_mut()
                .set_translation(handle, position);
        }
    }

    /// Play the crashes among the traffic on one step while the run goes on
    /// ([`Self::side_wrecks`]): each moves, throws its sparks and puts its cars
    /// where it has them, until they have come to rest
    /// ([`config::CRASH_HOLD_SECONDS`]), where they stay.
    fn step_side_wrecks(&mut self, ctx: &mut EngineCtx, dt: f32) {
        let mut wrecks = std::mem::take(&mut self.side_wrecks);
        for wreck in &mut wrecks {
            wreck.step(&self.road, dt);
            for spark in std::mem::take(&mut wreck.sparks) {
                self.throw_wreck_sparks(ctx, &spark);
            }
            for car in &wreck.cars {
                if let Who::Traffic(entity) = car.who {
                    self.place_wrecked(ctx, entity, car);
                }
            }
        }
        wrecks.retain(|wreck| {
            wreck.still < config::CRASH_HOLD_SECONDS && wreck.time < config::CRASH_SECONDS
        });
        self.side_wrecks = wrecks;
    }

    /// The ambulance `car` has been passed close: it hands the player its
    /// spare life, if it still has it and the player holds none (one is all
    /// the player can carry), and its round blue cross sign rises over the car. Otherwise
    /// nothing happens.
    fn pick_up_life(&mut self, ctx: &mut EngineCtx, car: Entity) {
        if self.lives > 0 {
            return;
        }
        let Ok(mut ambulance) = ctx.world_mut().get::<&mut Ambulance>(car) else {
            return;
        };
        if ambulance.given {
            return;
        }
        ambulance.given = true;
        self.lives = 1;
        self.bonuses.push(Bonus {
            points: 0,
            age: 0.0,
            kind: BonusKind::Life,
        });
        println!("picked up a spare life from the ambulance");
    }

    /// Pay a bonus of `base` points at the start's speed for `kind`, as a
    /// near miss is: scaled up with the run's speed and doubled while Up is
    /// held, shown on a sign over the car picturing it. Returns the points
    /// paid.
    fn pay(&mut self, base: f32, kind: BonusKind) -> u32 {
        let rate = if self.doubled {
            config::SCORE_BOOST
        } else {
            1.0
        };
        let points = (base * self.run_speed() / config::SPEED * rate).round() as u32;
        self.points += f64::from(points);
        self.bonuses.push(Bonus {
            points,
            age: 0.0,
            kind,
        });
        points
    }

    /// Every cop the player has got past unseen, out of its sight ahead
    /// ([`cops::past_sight`]), pays a bonus, once
    /// ([`config::COP_SNEAK_POINTS`]).
    fn sneak(&mut self, ctx: &mut EngineCtx) {
        let police = self.police_half();
        let passed: Vec<Entity> = ctx
            .world()
            .query::<(&Cop, &Driver)>()
            .without::<&Chasing>()
            .iter()
            .filter(|(_, (cop, driver))| {
                !cop.lost
                    && !cop.passed
                    && !driver.wrecked
                    && cops::past_sight(driver.s, police.y, self.s)
            })
            .map(|(entity, _)| entity)
            .collect();
        for entity in passed {
            if let Ok(mut cop) = ctx.world().get::<&mut Cop>(entity) {
                cop.passed = true;
            }
            let points = self.pay(config::COP_SNEAK_POINTS, BonusKind::Evaded);
            println!("slipped past a cop — +{points}");
        }
    }

    /// The chasing cop `cop` has hit the traffic car `car`: it could not get
    /// round it, or could not fit through the gap the player threaded after
    /// it. The two crash ([`Wreck`]), played out while the run goes on
    /// ([`Self::side_wrecks`]), and the player gets a bonus
    /// ([`config::COP_CRASH_POINTS`]). The cop is out of the chase for good;
    /// if it was the last chasing, the chase is over.
    fn crash_cop(&mut self, ctx: &mut EngineCtx, cop: Entity, car: Entity) {
        {
            let world = ctx.world_mut();
            let _ = world.remove_one::<Chasing>(cop);
            if let Ok(mut c) = world.get::<&mut Cop>(cop) {
                c.lost = true;
            }
        }
        // As hard as the player's crash would be, hitting the car as the cop
        // did at its speed: thrown about by a punch, its sound and its steam,
        // smoke or flames by how hard it was.
        let mut probe = Wreck::new(Vec::new(), 0.0);
        self.wreck_car(ctx, &mut probe, cop);
        self.wreck_car(ctx, &mut probe, car);
        let (speed, square) = match probe.cars.as_slice() {
            [cop_car, other] => (
                cop_car.velocity.length() as f32,
                touch(cop_car, other).map_or(0.0, |t| t.square),
            ),
            _ => (0.0, 0.0),
        };
        let hit = magnitude(speed, Struck::Car { square });
        let mut wreck =
            Wreck::new(Vec::new(), hit - config::CRASH_MAGNITUDE).struck_by(Who::Traffic(cop));
        for car in probe.cars {
            wreck.join(car);
        }
        let tier = CrashTier::of(hit);
        self.crash_sound(ctx, tier);
        self.ignite_cop(ctx, cop, tier);
        // Neither can hurt the player now.
        for entity in [cop, car] {
            let _ = ctx.world_mut().insert_one(entity, Harmless);
        }
        self.side_wrecks.push(wreck);
        if ctx.world().get::<&Rival>(cop).is_ok() {
            // The rival's chase is over: only this ends it.
            self.rage = None;
            let points = self.pay(config::RIVAL_CRASH_POINTS, BonusKind::RivalCrash);
            println!("the rival crashed — +{points}");
            return;
        }
        let points = self.pay(config::COP_CRASH_POINTS, BonusKind::CopCrash);
        println!("a cop crashed — +{points}");
        if ctx.world().query::<(&Chasing, &Cop)>().iter().count() == 0 {
            self.pursuit = None;
            self.stop_siren(ctx, config::SIREN_FADE);
        } else {
            self.rerank(ctx);
        }
    }

    /// The player has just threaded between `pair` (a near miss): a chasing
    /// cop on its tail (in view, within a lane of the player's line, and not
    /// yet up to the gap) cannot fit through after it, and swerves into the car
    /// of the two nearest its line ([`Chasing::squeezed`]), however it had
    /// begun to go round.
    fn squeeze_cops(&mut self, ctx: &mut EngineCtx, pair: (Beside, Beside)) {
        let cars: Vec<(Entity, f32)> = [pair.0, pair.1]
            .into_iter()
            .filter_map(|beside| match beside {
                Beside::Car(entity) => {
                    let driver = ctx.world().get::<&Driver>(entity).ok()?;
                    Some((entity, driver.car.offset))
                }
                Beside::Rail => None,
            })
            .collect();
        if cars.is_empty() {
            return;
        }
        let view = self.chase_distance() - config::COP_SEEN_AHEAD_OF_CAMERA;
        for (_, (chasing, driver, variant)) in ctx
            .world()
            .query::<(&mut Chasing, &Driver, &TrafficVariant)>()
            .iter()
        {
            let half = self.half_of(variant.0);
            let near = (driver.car.offset - self.wake_at(driver.s)).abs() < config::LANE_WIDTH;
            let short = chasing.behind.at > self.player_car.footprint.y + half.y;
            if chasing.behind.at < view && near && short && chasing.squeezed.is_none() {
                chasing.squeezed = cars
                    .iter()
                    .min_by(|a, b| {
                        (a.1 - driver.car.offset)
                            .abs()
                            .total_cmp(&(b.1 - driver.car.offset).abs())
                    })
                    .map(|(entity, _)| *entity);
            }
        }
    }

    /// The cops, one step ([`crate::cops`]), Up `accelerating` or not, the
    /// player's car moving across the road at `side_rate`: the chase's counts
    /// first (the cops giving up, or the first coming up for the PIT when it
    /// has an opening, and catching the player once it is up), then any cop
    /// that sees the player giving chase, then the chasing cops driving and
    /// the siren. Returns whether a cop has run the player off the road: the
    /// run is crashing, and nothing else should move this step.
    fn police(&mut self, ctx: &mut EngineCtx, accelerating: bool, side_rate: f32, dt: f32) -> bool {
        if let Some(mut chase) = self.pursuit {
            let chasing = ctx.world().query::<(&Chasing, &Cop)>().iter().count();
            if chasing == 0 {
                // Its cops are gone (off the road the player left).
                self.lose_cops(ctx, false);
            } else {
                let opening = self.pit_opening(ctx, chase.side);
                let outcome = chase.step(accelerating, opening, dt);
                self.pursuit = Some(chase);
                match outcome {
                    Outcome::Escaped => self.lose_cops(ctx, true),
                    // A car just revived passes through the cop too.
                    Outcome::Caught if self.revived <= 0.0 => {
                        if let Some(cop) = self.caught_by(ctx) {
                            self.pit(ctx, cop);
                            return true;
                        }
                    }
                    Outcome::Caught => {}
                    Outcome::Chasing => {}
                }
            }
        }
        self.retire_sent(ctx);
        self.spot(ctx);
        self.sneak(ctx);
        self.drive_cops(ctx, side_rate, dt);
        self.step_side_wrecks(ctx, dt);
        self.step_old_wrecks(ctx, dt);
        self.place_cop_fx(ctx);
        self.siren_level(ctx);
        false
    }

    /// Send a car after the player as a run begins, if the flags ask for one:
    /// a cop with `--chase`, the rival with `--road-rage`.
    fn send_chaser(&mut self, ctx: &mut EngineCtx) {
        if self.chase_start {
            self.send_after_the_player(ctx, Chaser::Cop);
        } else if self.rage_start {
            self.send_after_the_player(ctx, Chaser::Rival);
        }
    }

    /// Send a cop or the rival after the player as a run begins (`--chase`,
    /// `--road-rage`): right behind it in its line, keeping up with it, which
    /// sees it at the next step and gives chase ([`Self::spot`],
    /// [`Self::spot_rival`]). A cop keeps to the edge lane on the player's
    /// side once it gives up.
    fn send_after_the_player(&mut self, ctx: &mut EngineCtx, chaser: Chaser) {
        let variant = match chaser {
            Chaser::Cop => config::POLICE_CAR,
            Chaser::Rival => config::RIVAL_CAR,
        };
        let Some(model) = pick_model(&self.traffic_cars, variant) else {
            return;
        };
        let s = self.s - f64::from(config::COP_TRAIL_GAP + 1.0);
        let offset = self.car.offset;
        let lane = (0..config::LANES)
            .min_by(|a, b| {
                let off = |lane: usize| (Self::lane_x(lane) - offset).abs();
                off(*a).total_cmp(&off(*b))
            })
            .unwrap_or(1);
        let speed = self.current_speed();
        let mut driver = Driver::for_lot(-1 - self.next_lot, s, lane, model.footprint.x, speed);
        driver.speed = speed;
        driver.bias = 0.0;
        driver.car.offset = offset;
        match chaser {
            Chaser::Cop => {
                driver.share = config::COP_SHARE;
                driver.home = Some(if offset < 0.0 { 0 } else { config::LANES - 1 });
            }
            Chaser::Rival => driver.share = config::RIVAL_SHARE,
        }
        let pose = self.road.pose(s);
        let position = self.road.world(
            pose.beside(f64::from(offset)),
            config::PLAYER_Y + self.road.rise(s),
        );
        let rotation = Road::rotation(pose.theta) * grade(&self.road, s);
        let physics = ctx.scene_mut().physics_mut();
        let handle = physics.create_static_body(Transform::from_position(position));
        physics.add_box_collider(handle, config::OBSTACLE_HALF);
        let world = ctx.world_mut();
        let sent = world.spawn((
            TransformComponent::new(Transform {
                position,
                rotation,
                ..Transform::identity()
            }),
            Obstacle,
            PhysicsBodyComponent::new(handle),
            RenderComponent::cube([0.95, 0.8, 0.1]),
            TrafficVariant(variant),
            CarPaint(0),
            driver,
        ));
        let _ = match chaser {
            Chaser::Cop => world.insert_one(sent, Cop::default()),
            Chaser::Rival => world.insert_one(sent, Rival),
        };
        self.sent = Some(sent);
    }

    /// Take the cop or rival sent after the player off the road once it is out
    /// of the chase and well behind, where the stream would have taken it, had
    /// the stream spawned it ([`config::DESPAWN_BEHIND`]).
    fn retire_sent(&mut self, ctx: &mut EngineCtx) {
        let Some(cop) = self.sent else {
            return;
        };
        if !ctx.world().contains(cop) {
            self.sent = None;
            return;
        }
        if ctx.world().get::<&Chasing>(cop).is_ok() {
            return;
        }
        let Ok(at) = ctx
            .world()
            .get::<&TransformComponent>(cop)
            .map(|t| t.transform.position)
        else {
            return;
        };
        let behind = (self.player_position() - at).dot(self.player_forward());
        if behind > config::DESPAWN_BEHIND {
            ctx.scene_mut().despawn(cop);
            self.sent = None;
        }
    }

    /// The police car's half extents.
    fn police_half(&self) -> Vec2 {
        self.half_of(config::POLICE_CAR)
    }

    /// The half extents of the traffic car `variant`: a police car's, the
    /// rival's, or any other's.
    fn half_of(&self, variant: usize) -> Vec2 {
        pick_model(&self.traffic_cars, variant).map_or(Vec2::ZERO, |m| m.footprint)
    }

    /// Every traffic car the cops drive among, and its body as traffic sees it
    /// ([`traffic::Body`]), measured from the player: all but the chasing cops
    /// and the wrecked.
    fn traffic_around(&self, ctx: &EngineCtx) -> Vec<(Entity, traffic::Body)> {
        ctx.world()
            .query::<(&TrafficVariant, &Driver)>()
            .without::<&Chasing>()
            .iter()
            .filter(|(_, (_, driver))| !driver.wrecked && self.road.holds(driver.s))
            .filter_map(|(entity, (variant, driver))| {
                let half = pick_model(&self.traffic_cars, variant.0)?.footprint;
                let body = traffic::Body {
                    at: Vec2::new(driver.car.offset, -(driver.s - self.s) as f32),
                    half,
                    heading: driver.car.heading,
                    speed: driver.speed,
                    lanes: driver.lanes(),
                };
                Some((entity, body))
            })
            .collect()
    }

    /// [`Self::traffic_around`]'s bodies alone.
    fn traffic_bodies(&self, ctx: &EngineCtx) -> Vec<traffic::Body> {
        self.traffic_around(ctx)
            .into_iter()
            .map(|(_, body)| body)
            .collect()
    }

    /// The chasing cops, as the traffic sees them: in its way like a wreck,
    /// in no lane of their own.
    fn chaser_bodies(&self, ctx: &EngineCtx) -> Vec<traffic::Body> {
        ctx.world()
            .query::<(&Chasing, &Driver, &TrafficVariant)>()
            .iter()
            .map(|(_, (_, driver, variant))| traffic::Body {
                at: Vec2::new(driver.car.offset, -(driver.s - self.s) as f32),
                half: self.half_of(variant.0),
                heading: driver.car.heading,
                speed: driver.speed,
                lanes: [None, None],
            })
            .collect()
    }

    /// Every cop that sees the player gives chase ([`cops::sees`]): the chase
    /// begins with the first, and each joins it at the back of the line,
    /// easing in from where it is and how fast it is going.
    fn spot(&mut self, ctx: &mut EngineCtx) {
        let player = self.player_car.footprint;
        let police = self.police_half();
        let seen: Vec<(Entity, Driver)> = ctx
            .world()
            .query::<(&Cop, &Driver)>()
            .without::<&Chasing>()
            .iter()
            .filter(|(_, (cop, driver))| {
                !cop.lost
                    && !driver.wrecked
                    && cops::sees(
                        driver.s,
                        driver.car.offset,
                        Self::lane_x(driver.lane),
                        police.y,
                        self.s,
                        self.car.offset,
                        player.x,
                    )
            })
            .map(|(entity, (_, driver))| (entity, driver.clone()))
            .collect();
        if seen.is_empty() {
            return;
        }
        if self.pursuit.is_none() {
            // It comes up on the side toward the middle of the road, if there
            // is room there.
            let toward_middle = if self.car.offset > 0.0 {
                Side::Left
            } else {
                Side::Right
            };
            let others = self.traffic_bodies(ctx);
            let rails = lanes::rails(&self.road, self.s);
            let side = cops::pit_side(
                toward_middle,
                self.car.offset,
                player,
                police,
                config::COP_TRAIL_GAP,
                rails,
                &others,
            );
            self.pursuit = Some(Pursuit::new(side));
        }
        let mut rank = ctx.world().query::<(&Chasing, &Cop)>().iter().count();
        let speed = self.current_speed();
        for (entity, driver) in seen {
            let chasing = Chasing {
                rank,
                behind: Follow {
                    at: (self.s - driver.s) as f32,
                    rate: speed - driver.speed,
                },
                across: Follow {
                    at: driver.car.offset,
                    rate: 0.0,
                },
                place: None,
                squeezed: None,
            };
            let _ = ctx.world_mut().insert_one(entity, chasing);
            rank += 1;
        }
    }

    /// Where across the road the player drove at `s` along it, from its wake:
    /// between the steps either side, or where it is now ahead of the wake's
    /// start, or its oldest step behind it.
    fn wake_at(&self, s: f64) -> f32 {
        let Some(&(last_s, last)) = self.wake.back() else {
            return self.car.offset;
        };
        if s >= last_s {
            return self.car.offset;
        }
        let i = self.wake.partition_point(|(at, _)| *at <= s);
        if i == 0 {
            return self.wake.front().map_or(last, |(_, offset)| *offset);
        }
        let (s0, x0) = self.wake[i - 1];
        let (s1, x1) = self.wake[i];
        let t = if s1 > s0 {
            ((s - s0) / (s1 - s0)) as f32
        } else {
            0.0
        };
        x0 + (x1 - x0) * t
    }

    /// Drive the chasing cops one step, the player's car moving across the
    /// road at `side_rate`: each eases toward its place in the chase
    /// ([`cops::formation`]) in the player's wake, round the traffic in its
    /// way, and off the player's car until the first comes up to catch it.
    ///
    /// Well out of the chase camera's view a cop pays the traffic no mind.
    /// Nearer it plans its way round it, and is kept out of any car it would
    /// otherwise come into view inside. In view it can only steer and brake as
    /// hard as a car can: a car it cannot get round, it crashes into
    /// ([`Self::crash_cop`]). And a cop on the player's tail as it threads a
    /// gap swerves into one side of it ([`Chasing::squeezed`]).
    fn drive_cops(&mut self, ctx: &mut EngineCtx, side_rate: f32, dt: f32) {
        let Some(mut chase) = self.pursuit else {
            return;
        };
        let player = self.player_car.footprint;
        let police = self.police_half();
        let cars = self.traffic_around(ctx);
        let others: Vec<traffic::Body> = cars.iter().map(|(_, body)| *body).collect();
        let rails = lanes::rails(&self.road, self.s);
        let closing = chase.closing();
        if closing < cops::STILL_BEHIND {
            let lead = self.lead_behind(ctx).unwrap_or(config::COP_TRAIL_GAP);
            chase.side = cops::pit_side(
                chase.side,
                self.car.offset,
                player,
                police,
                lead,
                rails,
                &others,
            );
            self.pursuit = Some(chase);
        }
        let speed = self.current_speed();
        let view = self.chase_distance() - config::COP_SEEN_AHEAD_OF_CAMERA;
        let (along, across) = config::COP_RESPONSE;
        let mut bodies = Vec::new();
        let mut crashes = Vec::new();
        let mut side = chase.side;
        for (entity, (t, chasing, driver, body)) in ctx
            .world_mut()
            .query_mut::<(
                &mut TransformComponent,
                &mut Chasing,
                &mut Driver,
                Option<&PhysicsBodyComponent>,
            )>()
            .without::<&Rival>()
        {
            // Where the player drove, at the cop's place on the road (a little
            // ahead of it, to turn in time).
            let wake = self.wake_at(driver.s + 1.0);
            let seen = chasing.behind.at < view;
            let planning = chasing.behind.at < view + config::COP_PLAN_MARGIN;
            // A car the player threaded past with it on its tail, while it is
            // still behind the car.
            let squeezed = chasing
                .squeezed
                .and_then(|car| cars.iter().find(|(e, _)| *e == car))
                .map(|(e, car)| (*e, *car))
                .filter(|(_, car)| chasing.behind.at > car.at.y - car.half.y - police.y);
            chasing.squeezed = squeezed.map(|(e, _)| e);
            let traffic: &[traffic::Body] = if planning && squeezed.is_none() {
                &others
            } else {
                &[]
            };
            let (mut place, came, mut own) = if chasing.rank == 0 && closing >= cops::STILL_BEHIND {
                // Coming up for the PIT, or backing off, the first keeps to
                // the way it came: it only comes up with an opening.
                let up = cops::formation(0, closing, chase.side, player, police);
                (Vec2::new(wake + up.x, up.y), chase.side, true)
            } else {
                cops::plan(
                    chasing.rank,
                    closing,
                    chase.side,
                    wake,
                    player,
                    police,
                    chasing.behind.at,
                    traffic,
                    rails,
                )
            };
            if let Some((_, car)) = squeezed {
                // It cannot fit through after the player: it swerves into the
                // car.
                place.x = wake + (car.at.x - wake).signum() * config::COP_SQUEEZE;
                own = false;
            }
            if chasing.rank == 0 {
                side = came;
            }
            let line = place.x;
            // How fast its place moves: across the road, only while it keeps
            // to its own way (a way round a car stands still).
            let (behind_rate, line_rate) = match chasing.place {
                Some((was, was_line, was_own)) if dt > 0.0 => {
                    let along = (place.y - was) / dt;
                    let across = if own && was_own {
                        (line - was_line) / dt
                    } else {
                        0.0
                    };
                    (along, across)
                }
                _ => (0.0, side_rate),
            };
            chasing.place = Some((place.y, line, own));
            chasing.behind.step(
                place.y,
                behind_rate,
                along,
                config::COP_ACCEL,
                config::COP_CLOSING_SPEED,
                dt,
            );
            chasing.across.step(
                line,
                line_rate,
                across,
                config::COP_ACCEL,
                config::COP_SIDE_SPEED,
                dt,
            );
            // Coming into view, never inside a car...
            let held = if planning && !seen {
                cops::held_back(chasing.behind.at, chasing.across.at, police, traffic)
            } else {
                f32::NEG_INFINITY
            };
            // ...nor into the player's car, until the first comes up to catch it.
            let beside = (chasing.across.at - self.car.offset).abs()
                < player.x + police.x + config::COP_ROOM;
            let catching = chasing.rank == 0 && closing >= 0.9;
            let clear = if beside && !catching {
                player.y + police.y + config::COP_ROOM
            } else {
                f32::NEG_INFINITY
            };
            let least = held.max(clear);
            if least > chasing.behind.at {
                chasing.behind.at = least;
                chasing.behind.rate = chasing.behind.rate.max(0.0);
            }
            // In view (or swerving into a car), a car it has not got round, it
            // hits.
            if seen || squeezed.is_some() {
                let at = Vec2::new(chasing.across.at, chasing.behind.at);
                if let Some((car, _)) = cars.iter().find(|(_, other)| cops::hits(at, police, other))
                {
                    crashes.push((entity, *car));
                }
            }

            driver.s = self.s - f64::from(chasing.behind.at);
            driver.car.offset = chasing.across.at;
            driver.speed = (speed - chasing.behind.rate).max(0.0);
            driver.car.heading = chasing.across.rate.atan2(driver.speed.max(1.0));
            driver.car.wheel = 0.0;
            let pose = self.road.pose(driver.s);
            let position = self.road.world(
                pose.beside(f64::from(driver.car.offset)),
                config::PLAYER_Y + self.road.rise(driver.s),
            );
            t.transform.position = position;
            t.transform.rotation = Road::rotation(pose.theta + f64::from(driver.car.heading))
                * grade(&self.road, driver.s);
            if let Some(body) = body {
                bodies.push((body.handle, position));
            }
        }
        let physics = ctx.scene_mut().physics_mut();
        for (handle, position) in bodies {
            physics.set_translation(handle, position);
        }
        if let Some(chase) = &mut self.pursuit {
            chase.side = side;
        }
        for (cop, car) in crashes {
            self.crash_cop(ctx, cop, car);
        }
    }

    /// The rival, one step ([`crate::rival`]), the player's car moving across
    /// the road at `side_rate`: once the player has got past it, it gives
    /// chase ([`Self::spot_rival`]), and while it chases, it drives
    /// ([`Self::drive_rival`]).
    fn road_rage(&mut self, ctx: &mut EngineCtx, side_rate: f32, dt: f32) {
        if self.rage.is_some() && ctx.world().query::<(&Rival, &Chasing)>().iter().count() == 0 {
            // It has gone.
            self.rage = None;
        }
        self.spot_rival(ctx);
        self.drive_rival(ctx, side_rate, dt);
    }

    /// The rival gives chase once the player has got past it: the player's
    /// car wholly in front of it. It begins on the player's tail, easing in
    /// from where it is and how fast it is going.
    fn spot_rival(&mut self, ctx: &mut EngineCtx) {
        if self.rage.is_some() {
            return;
        }
        let player = self.player_car.footprint;
        let half = self.half_of(config::RIVAL_CAR);
        let passed = ctx
            .world()
            .query::<(&Rival, &Driver)>()
            .without::<&Chasing>()
            .without::<&Harmless>()
            .iter()
            .find(|(_, (_, driver))| {
                !driver.wrecked
                    && self.road.holds(driver.s)
                    && self.s - f64::from(player.y) > driver.s + f64::from(half.y)
            })
            .map(|(entity, (_, driver))| (entity, driver.clone()));
        let Some((entity, driver)) = passed else {
            return;
        };
        let speed = self.current_speed();
        let chasing = Chasing {
            rank: 0,
            behind: Follow {
                at: (self.s - driver.s) as f32,
                rate: speed - driver.speed,
            },
            across: Follow {
                at: driver.car.offset,
                rate: 0.0,
            },
            place: None,
            squeezed: None,
        };
        let _ = ctx.world_mut().insert_one(entity, chasing);
        // It means to come past on the side toward the middle of the road.
        let side = if self.car.offset > 0.0 {
            Side::Left
        } else {
            Side::Right
        };
        self.rage = Some(Rage::new(side));
        println!("the rival is after you");
    }

    /// Drive the chasing rival one step, the player's car moving across the
    /// road at `side_rate`: its chase's next move ([`Rage::step`]), then
    /// toward its place for it, easing along the road and across it as a
    /// chasing cop does ([`Self::drive_cops`]).
    ///
    /// On the player's tail it drives in its wake, round the traffic. Coming
    /// past, it keeps a lane over from the player; in front, in the player's
    /// line, or round any car in its way there ([`rival::clear_line`]).
    /// Braking, it slows on its own brakes in its line, its brake lights lit
    /// and its horn blaring. Whatever it does, it keeps off the traffic it
    /// can see ([`rival::keep`]), braking for a car in its way, its brake
    /// lights lit, and never moving over into one; and off the player's car,
    /// but as it brakes, or is held back by a car ahead of it, when the player
    /// can drive into it. In view a car it has not kept off (one cutting in
    /// nearer than it can stop for), it hits ([`Self::crash_cop`]), and on the
    /// player's tail as it threads a gap it swerves into one side
    /// ([`Chasing::squeezed`]).
    fn drive_rival(&mut self, ctx: &mut EngineCtx, side_rate: f32, dt: f32) {
        let Some(mut rage) = self.rage else {
            return;
        };
        let Some((entity, chasing, speed_now)) = ctx
            .world()
            .query::<(&Rival, &Chasing, &Driver)>()
            .iter()
            .next()
            .map(|(entity, (_, chasing, driver))| (entity, *chasing, driver.speed))
        else {
            return;
        };
        let player = self.player_car.footprint;
        let half = self.half_of(config::RIVAL_CAR);
        let cars = self.traffic_around(ctx);
        let others: Vec<traffic::Body> = cars.iter().map(|(_, body)| *body).collect();
        // The road's rails where it is and a little way on: it keeps between
        // the nearer of them, so it leaves a lane that ends (an exit's, at
        // its gore) before it ends.
        let rails = self.rails_ahead_of(self.s - f64::from(chasing.behind.at), speed_now);
        let speed = self.current_speed();
        let player_offset = self.car.offset;
        let ahead = rival::cut_ahead(player, half, speed);
        let apart = player.y + half.y + config::COP_ROOM;

        // Its next move.
        let behind = chasing.behind.at;
        let in_front = behind < -apart;
        let opening = match rage.now {
            // Not while the player moves over: its way past moves with it.
            Move::Tail if side_rate.abs() >= config::RIVAL_STEADY => None,
            Move::Tail => rival::opening_side(
                rage.side,
                player_offset,
                player,
                half,
                behind,
                ahead,
                speed,
                &others,
                rails,
            ),
            Move::Pass => rival::opening(
                rage.side,
                player_offset,
                player,
                half,
                behind,
                ahead,
                speed,
                true,
                &others,
                rails,
            )
            .then_some(rage.side),
            Move::Ahead | Move::Brake { .. } => None,
        };
        let sight = Sight {
            behind,
            ahead,
            opening,
            lined_up: in_front
                && (chasing.across.at - player_offset).abs() < config::RIVAL_LINED_UP
                && (behind + ahead).abs() < config::RIVAL_LINED_UP,
            behind_player: behind > apart,
            in_front,
            speed: speed_now,
            line: chasing.across.at,
        };
        // How much quicker the player's car is than it was.
        let quicker = rage.player_speed.map_or(0.0, |was| speed - was);
        rage.player_speed = Some(speed);
        let was = std::mem::discriminant(&rage.now);
        if rage.step(sight, dt) == Began::Braking {
            self.play_variant(ctx, |sounds| &sounds.horns, config::RIVAL_HORN_VOLUME);
        }
        let changed = std::mem::discriminant(&rage.now) != was;
        self.rage = Some(rage);

        let view = self.chase_distance() - config::COP_SEEN_AHEAD_OF_CAMERA;
        let (along, across) = config::RIVAL_RESPONSE;
        let Ok(driver_s) = ctx.world().get::<&Driver>(entity).map(|driver| driver.s) else {
            return;
        };
        let wake = self.wake_at(driver_s + 1.0);
        let Ok((t, chasing, driver, body)) = ctx.world_mut().query_one_mut::<(
            &mut TransformComponent,
            &mut Chasing,
            &mut Driver,
            Option<&PhysicsBodyComponent>,
        )>(entity) else {
            return;
        };
        let seen = chasing.behind.at < view;
        let planning = chasing.behind.at < view + config::COP_PLAN_MARGIN;
        // A car the player threaded past with it on its tail, while it is
        // still behind the car.
        let squeezed = chasing
            .squeezed
            .filter(|_| rage.now == Move::Tail)
            .and_then(|car| cars.iter().find(|(e, _)| *e == car))
            .map(|(e, car)| (*e, *car))
            .filter(|(_, car)| chasing.behind.at > car.at.y - car.half.y - half.y);
        chasing.squeezed = squeezed.map(|(e, _)| e);
        let traffic: &[traffic::Body] = if planning && squeezed.is_none() {
            &others
        } else {
            &[]
        };
        let behind_player = chasing.behind.at > apart;
        let in_front = chasing.behind.at < -apart;
        // What the traffic it can see leaves it, as it is, and the player's
        // car, but as it brakes in front of it, when the player can drive
        // into it.
        let mut around = traffic.to_vec();
        if !matches!(rage.now, Move::Brake { .. }) {
            around.push(traffic::Body {
                at: Vec2::new(player_offset, 0.0),
                half: player,
                heading: 0.0,
                speed,
                lanes: [None, None],
            });
        }
        let keep = rival::keep(
            Vec2::new(chasing.across.at, chasing.behind.at),
            Vec2::new(chasing.across.rate, chasing.behind.rate),
            half,
            speed,
            &around,
        );
        let (mut place, own) = match rage.now {
            Move::Tail => {
                // In the player's wake, or a lane either way of it (or two)
                // round the traffic.
                let tail = cops::formation(0, 0.0, rage.side, player, half).y;
                let line = rival::clear_line(
                    wake,
                    Vec2::new(chasing.across.at, chasing.behind.at),
                    half,
                    chasing.behind.rate,
                    speed,
                    traffic,
                    rails,
                    &keep,
                );
                let (mut place, mut own) = (Vec2::new(line, tail), line == wake);
                if !behind_player {
                    // Back from in front, it keeps its line until it is
                    // behind the player.
                    place.x = chasing.across.at;
                    own = false;
                }
                if let Some((_, car)) = squeezed {
                    // It cannot fit through after the player: it swerves into
                    // the car.
                    place.x = wake + (car.at.x - wake).signum() * config::COP_SQUEEZE;
                    own = false;
                }
                (place, own)
            }
            Move::Pass => {
                // A lane over from the player; or, with no lane there any
                // more, or one it cannot reach, in the player's line, or round
                // a car in it.
                let line = rival::passing_line(rage.side, player_offset, half, rails)
                    .filter(|x| keep.reaches(*x))
                    .unwrap_or_else(|| {
                        rival::clear_line(
                            player_offset,
                            Vec2::new(chasing.across.at, chasing.behind.at),
                            half,
                            chasing.behind.rate,
                            speed,
                            &others,
                            rails,
                            &keep,
                        )
                    });
                (Vec2::new(line, -ahead), true)
            }
            Move::Ahead => {
                // In front of the player, it moves into its line, round any
                // car in its way there.
                let want = if in_front {
                    player_offset
                } else {
                    chasing.across.at
                };
                let line = if seen {
                    rival::clear_line(
                        want,
                        Vec2::new(chasing.across.at, chasing.behind.at),
                        half,
                        chasing.behind.rate,
                        speed,
                        &others,
                        rails,
                        &keep,
                    )
                } else {
                    want
                };
                (Vec2::new(line, -ahead), in_front && line == want)
            }
            Move::Brake { line, .. } => (Vec2::new(line, chasing.behind.at), false),
        };
        // Never into the line of a car it could not stop for, but swerving
        // into one it cannot fit past after the player.
        if squeezed.is_none() {
            place.x = keep.reaching(place.x);
        }
        let line = place.x;
        // How fast its place moves: across the road, only while it keeps to
        // its own way (a way round a car stands still); neither as its move
        // changes.
        let (behind_rate, line_rate) = match chasing.place {
            Some((was, was_line, was_own)) if dt > 0.0 && !changed => {
                let along = (place.y - was) / dt;
                let across = if own && was_own {
                    (line - was_line) / dt
                } else {
                    0.0
                };
                (along, across)
            }
            _ => (0.0, if own { side_rate } else { 0.0 }),
        };
        chasing.place = Some((place.y, line, own));
        let was = chasing.behind.rate;
        match rage.now {
            Move::Brake { from, .. } => {
                // On its own brakes: the player closes on it, unless it brakes
                // too.
                let own_speed = rival::brake_speed(from, rage.time);
                chasing.behind.rate = speed - own_speed;
                chasing.behind.at += chasing.behind.rate * dt;
            }
            _ => chasing.behind.step(
                place.y,
                behind_rate,
                along,
                config::RIVAL_ACCEL,
                config::RIVAL_CLOSING_SPEED,
                dt,
            ),
        }
        chasing.across.step(
            line,
            line_rate,
            across,
            config::RIVAL_ACCEL,
            config::RIVAL_SIDE_SPEED,
            dt,
        );
        // It never drives into a car it can see, braking for one in its way,
        // nor moves over into one.
        let kept = keep.along(chasing.behind.at, [was, chasing.behind.rate], quicker, dt);
        (chasing.behind.at, chasing.behind.rate) = (kept.at, kept.rate);
        (chasing.across.at, chasing.across.rate) =
            keep.across(chasing.across.at, chasing.across.rate);
        // Coming into view, never inside a car...
        if planning && !seen {
            let held = cops::held_back(chasing.behind.at, chasing.across.at, half, traffic);
            if held > chasing.behind.at {
                chasing.behind.at = held;
                chasing.behind.rate = chasing.behind.rate.max(0.0);
            }
        }
        // ...nor into the player's car, from behind or in front, but as it
        // brakes.
        let beside =
            (chasing.across.at - player_offset).abs() < player.x + half.x + config::COP_ROOM;
        if beside && !matches!(rage.now, Move::Brake { .. }) {
            if chasing.behind.at >= 0.0 && chasing.behind.at < apart {
                chasing.behind.at = apart;
                chasing.behind.rate = chasing.behind.rate.max(0.0);
            } else if chasing.behind.at < 0.0 && chasing.behind.at > -apart && !kept.held {
                // In front of the player, unless the car ahead holds it back:
                // then the player can drive into it.
                chasing.behind.at = -apart;
                chasing.behind.rate = chasing.behind.rate.min(0.0);
            }
        }
        // In view (or swerving into a car), a car it has not got round, it
        // hits.
        let mut crashed = None;
        if seen || squeezed.is_some() {
            let at = Vec2::new(chasing.across.at, chasing.behind.at);
            crashed = cars
                .iter()
                .find(|(_, other)| cops::hits(at, half, other))
                .map(|(car, _)| *car);
        }

        driver.s = self.s - f64::from(chasing.behind.at);
        driver.car.offset = chasing.across.at;
        driver.speed = (speed - chasing.behind.rate).max(0.0);
        driver.car.heading = chasing.across.rate.atan2(driver.speed.max(1.0));
        driver.car.wheel = 0.0;
        if rage.braking() || kept.braking {
            driver.hold_brakes();
        } else {
            driver.release_brakes();
        }
        let pose = self.road.pose(driver.s);
        let position = self.road.world(
            pose.beside(f64::from(driver.car.offset)),
            config::PLAYER_Y + self.road.rise(driver.s),
        );
        t.transform.position = position;
        t.transform.rotation = Road::rotation(pose.theta + f64::from(driver.car.heading))
            * grade(&self.road, driver.s);
        let handle = body.map(|body| body.handle);
        if let Some(handle) = handle {
            ctx.scene_mut()
                .physics_mut()
                .set_translation(handle, position);
        }
        if let Some(car) = crashed {
            self.crash_cop(ctx, entity, car);
        }
    }

    /// The road's rails for a car at `s` doing `speed`: the nearer of them
    /// there and [`config::RIVAL_RAILS_LOOK`] seconds on, so that it is
    /// between them still when it gets there (where they are both on the
    /// road held); just there's, should they not overlap.
    fn rails_ahead_of(&self, s: f64, speed: f32) -> lanes::Rails {
        let held = |s: f64| s.clamp(self.road.start(), self.road.end());
        let here = lanes::rails(&self.road, held(s));
        let on = held(s + f64::from(speed.max(0.0) * config::RIVAL_RAILS_LOOK));
        let there = lanes::rails(&self.road, on);
        let both = lanes::Rails {
            left: here.left.max(there.left),
            right: here.right.min(there.right),
        };
        if both.left < both.right {
            both
        } else {
            here
        }
    }

    /// How far behind the player the first chasing cop is, if there is one.
    fn lead_behind(&self, ctx: &EngineCtx) -> Option<f32> {
        ctx.world()
            .query::<&Chasing>()
            .without::<&Rival>()
            .iter()
            .find(|(_, chasing)| chasing.rank == 0)
            .map(|(_, chasing)| chasing.behind.at)
    }

    /// Whether the first chasing cop has an opening to come up for the PIT on
    /// `side` ([`cops::opening`]).
    fn pit_opening(&self, ctx: &EngineCtx, side: Side) -> bool {
        let Some(behind) = self.lead_behind(ctx) else {
            return false;
        };
        cops::opening(
            side,
            self.car.offset,
            self.player_car.footprint,
            self.police_half(),
            behind,
            &self.traffic_bodies(ctx),
            lanes::rails(&self.road, self.s),
        )
    }

    /// Number the chasing cops afresh, nearest the player first: after one has
    /// left the chase, the next comes up first.
    fn rerank(&self, ctx: &mut EngineCtx) {
        let mut chasers: Vec<(Entity, f32)> = ctx
            .world()
            .query::<&Chasing>()
            .without::<&Rival>()
            .iter()
            .map(|(entity, chasing)| (entity, chasing.behind.at))
            .collect();
        chasers.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (rank, (entity, _)) in chasers.into_iter().enumerate() {
            if let Ok(mut chasing) = ctx.world().get::<&mut Chasing>(entity) {
                chasing.rank = rank;
            }
        }
    }

    /// The first chasing cop, if it is in its place to catch the player:
    /// against its rear quarter ([`cops::in_place`]).
    fn caught_by(&self, ctx: &EngineCtx) -> Option<Entity> {
        let chase = self.pursuit?;
        let (player, police) = (self.player_car.footprint, self.police_half());
        ctx.world()
            .query::<&Chasing>()
            .without::<&Rival>()
            .iter()
            .find(|(_, chasing)| chasing.rank == 0)
            .filter(|(_, chasing)| {
                let at = Vec2::new(chasing.across.at - self.car.offset, chasing.behind.at);
                cops::in_place(at, chase.side, player, police)
            })
            .map(|(entity, _)| entity)
    }

    /// The first chasing cop, `cop`, has caught the player: it taps the
    /// player's car on its rear quarter (the PIT maneuver), and the run ends in
    /// a crash between the two ([`Self::crash`]), the player's car spun round
    /// toward the cop's side ([`config::COP_PIT_SPIN`]) and its back shoved
    /// away from it ([`config::COP_PIT_PUSH`]). The siren dies away.
    fn pit(&mut self, ctx: &mut EngineCtx, cop: Entity) {
        let Some(chase) = self.pursuit else {
            return;
        };
        let speed = self.current_speed();
        self.crash(ctx, (self.s, self.car), speed, &[cop], 0.0);
        let side = f64::from(cops::sign(chase.side));
        let player = self
            .wreck
            .as_mut()
            .and_then(|wreck| wreck.cars.iter_mut().find(|car| car.who == Who::Player));
        if let Some(player) = player {
            player.spin += side * f64::from(config::COP_PIT_SPIN);
            let forward = player.forward();
            let right = DVec2::new(forward.y, -forward.x);
            player.velocity -= right * side * f64::from(config::COP_PIT_PUSH);
        }
        self.stop_siren(ctx, 2.0 * config::SIREN_FADE);
        println!("PIT — the cops caught you");
    }

    /// The cops give up the chase: the player has lost them (`escaped`, for a
    /// bonus: [`config::COP_ESCAPE_POINTS`], paid as a near miss is), or the run
    /// is over. Each chasing cop drives on as traffic from where it is, settled
    /// in the lane it is nearest, never to chase again; the siren dies away.
    fn lose_cops(&mut self, ctx: &mut EngineCtx, escaped: bool) {
        let chasers: Vec<Entity> = ctx
            .world()
            .query::<&Chasing>()
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        for entity in chasers {
            let world = ctx.world_mut();
            let _ = world.remove_one::<Chasing>(entity);
            if let Ok(mut cop) = world.get::<&mut Cop>(entity) {
                cop.lost = true;
            }
            if let Ok(mut driver) = world.get::<&mut Driver>(entity) {
                let lane = (0..config::LANES)
                    .min_by(|a, b| {
                        let off = |lane: usize| (Self::lane_x(lane) - driver.car.offset).abs();
                        off(*a).total_cmp(&off(*b))
                    })
                    .unwrap_or(0);
                driver.settle_in(lane);
            }
        }
        if escaped && self.pursuit.is_some() {
            let points = self.pay(config::COP_ESCAPE_POINTS, BonusKind::Evaded);
            println!("lost the cops — +{points}");
        }
        self.pursuit = None;
        self.stop_siren(ctx, config::SIREN_FADE);
    }

    /// The siren this step, while a chase is on: started as it begins, under
    /// the music while the first cop trails the player, rising over it as the
    /// cop comes up to catch it ([`config::SIREN_FAR_VOLUME`] to
    /// [`config::SIREN_NEAR_VOLUME`]). Its level is only set again once it has
    /// moved half a decibel.
    fn siren_level(&mut self, ctx: &mut EngineCtx) {
        let Some(chase) = self.pursuit else {
            return;
        };
        let (far, near) = (config::SIREN_FAR_VOLUME.0, config::SIREN_NEAR_VOLUME.0);
        let level = far + (near - far) * chase.closing();
        match self.siren {
            None => {
                let Some(sounds) = &self.sounds else {
                    return;
                };
                let layer = ctx.audio().play_layer(sounds.siren, Volume(level));
                self.siren = Some((layer, level));
            }
            Some((layer, was)) if (level - was).abs() >= 0.5 => {
                ctx.audio()
                    .set_layer_volume(layer, Volume(level), Duration::from_secs_f32(0.1));
                self.siren = Some((layer, level));
            }
            Some(_) => {}
        }
    }

    /// Stop the siren, if it is wailing, dying away over `fade` seconds.
    fn stop_siren(&mut self, ctx: &mut EngineCtx, fade: f32) {
        if let Some((layer, _)) = self.siren.take() {
            ctx.audio().stop_layer(layer, Duration::from_secs_f32(fade));
        }
    }

    /// Stop the tyres smoking and marking: the run has ended.
    fn stop_tyres(&mut self, ctx: &mut EngineCtx) {
        self.skid_held = 0.0;
        self.set_tyre_rates(ctx, 0.0, 0.0);
    }

    /// Throw `count` sparks from `at`, off something moving at `velocity`: place
    /// the spark emitter there and fire it.
    fn throw_sparks(&self, ctx: &mut EngineCtx, at: Vec3, velocity: Vec3, count: u32) {
        let Some(sparks) = self.sparks else {
            return;
        };
        if count == 0 {
            return;
        }
        let renderer = ctx.renderer();
        renderer.place_emitter(sparks, &Transform::from_position(at), velocity);
        renderer.emit(sparks, count);
    }

    /// Throw the sparks a wreck reports ([`Spark`]), from the road's plane into
    /// the world.
    fn throw_wreck_sparks(&self, ctx: &mut EngineCtx, spark: &Spark) {
        let at = self.road.world(spark.at, self.surface() + spark.height);
        let velocity = Vec3::new(spark.velocity.x as f32, 0.0, -spark.velocity.y as f32);
        self.throw_sparks(ctx, at, velocity, spark.count);
    }

    /// Whether the traffic car `entity`, driven by `driver` with body `half`,
    /// would stand clear of every other traffic car, with
    /// [`BUMP_ROOM`] to spare.
    fn clear_of_traffic(
        &self,
        ctx: &EngineCtx,
        entity: Entity,
        driver: &Driver,
        half: Vec2,
    ) -> bool {
        let at = |driver: &Driver, half: Vec2| {
            let ahead = (driver.s - self.s) as f32;
            Footprint::at(driver.car.offset, ahead, half, driver.car.heading)
        };
        let me = at(driver, half + Vec2::splat(BUMP_ROOM / 2.0));
        ctx.world()
            .query::<(&Driver, &TrafficVariant)>()
            .iter()
            .filter(|(other, _)| *other != entity)
            .filter_map(|(_, (other, variant))| {
                Some(at(
                    other,
                    pick_model(&self.traffic_cars, variant.0)?.footprint,
                ))
            })
            .all(|other| !other.overlaps(&me))
    }
}

impl Game for CarRunner {
    fn init(&mut self, ctx: &mut EngineCtx) {
        // The scene is owned by the loop and created with the engine-default
        // `StreamingConfig` — which streams along `-Z`, the axis the road wanders
        // around. Keep its axis, spacing and rebase threshold, and set only the
        // reach: the demo draws 3× further ahead than the default. We drive
        // `stream` / `maybe_rebase` against that scene; lots of road are the
        // scene's own `spawn_interval` long, along the road.
        let streaming = StreamingConfig {
            spawn_ahead: config::SPAWN_AHEAD,
            despawn_behind: config::DESPAWN_BEHIND,
            ..ctx.scene().config()
        };
        ctx.scene_mut().set_config(streaming);
        // ...and let the chase camera see that far (see `config::CAMERA_FAR`).
        ctx.camera_mut()
            .set_clip_planes(config::CAMERA_NEAR, config::CAMERA_FAR);
        ctx.camera_mut()
            .set_fov_y(config::CAMERA_FOV_DEG.to_radians());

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
        // Each from its file's bytes (a page has no files to read: they are
        // fetched); headless, as nothing is played, not even read.
        let mut load = |name: &str| {
            let path = asset_path(name);
            if audio.is_silent() {
                audio.load(&path)
            } else {
                audio.load_bytes(&path, crate::files::read(&path).unwrap_or_default())
            }
        };
        let sounds = Sounds {
            music: load(config::MUSIC_ASSET),
            traffic: load(config::TRAFFIC_ASSET),
            engine_hum: load(config::ENGINE_HUM_ASSET),
            engine_roar: load(config::ENGINE_ROAR_ASSET),
            chirps: config::CHIRP_ASSETS.iter().map(|name| load(name)).collect(),
            skids: config::SKID_ASSETS.iter().map(|name| load(name)).collect(),
            horns: config::HORN_ASSETS.iter().map(|name| load(name)).collect(),
            bump: load(config::BUMP_ASSET),
            crash_low: load(config::CRASH_LOW_ASSET),
            crash_high: load(config::CRASH_HIGH_ASSET),
            siren: load(config::SIREN_ASSET),
            pass_by: load(config::PASS_BY_ASSET),
            showroom_music: load(config::SHOWROOM_MUSIC_ASSET),
        };
        self.sounds = Some(sounds);

        // The sparks: one emitter, placed and fired wherever a hit happens.
        // Its particles bounce off the road.
        self.sparks = Some(ctx.renderer().create_emitter(&spark_params(0.0)));
        // The rear tyres: smoke as the car accelerates, marks as it steers
        // hard. Both off until then.
        let renderer = ctx.renderer();
        let mut make = |params: &EmitterParams| renderer.create_emitter(params);
        self.tyres = Some(Tyres {
            smoke: [make(&smoke_params(0.0)), make(&smoke_params(0.0))],
            marks: [make(&mark_params(0.0)), make(&mark_params(0.0))],
        });
        // The rain: its drops and the tyres' spray, off until it rains.
        self.rain_fx = Some(RainFx {
            drops: make(&rain_params(0.0, [0.0; 4], config::RAIN_SLANTS[0].1)),
            spray: [
                make(&spray_params(0.0, [0.0; 4])),
                make(&spray_params(0.0, [0.0; 4])),
            ],
        });
        // The wreck: steam, smoke and flames, off until a crash.
        self.wreck_fx = Some(WreckFx {
            steam: make(&steam_params(0.0)),
            smoke: make(&wreck_smoke_params(0.0)),
            flames: make(&flame_params(0.0)),
        });
        // And the same for the cops the player makes crash, a few at once.
        self.cop_fx_spare = (0..config::COP_WRECK_FX)
            .map(|_| WreckFx {
                steam: make(&steam_params(0.0)),
                smoke: make(&wreck_smoke_params(0.0)),
                flames: make(&flame_params(0.0)),
            })
            .collect();

        // The cars are **imported** through `stickshift-assets` from
        // committed CC0 `.glb` models (Quaternius, public domain): the player drives
        // `assets/sports_car.glb`; the traffic cars are `assets/{car,car2,police_car}.glb`.
        // `load_model` fits each model to the road (uniform scale + orientation +
        // resting height) and uploads its meshes once plus any base-color
        // textures. A car part with a texture draws on the **textured** pipeline;
        // an untextured part draws on the Phong pipeline with its packed
        // material color. The road deck is drawn on the textured pipeline with
        // the asphalt texture from `assets/road.gltf`.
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

        // Import the road tile once for its asphalt: its decoded base-color PNG
        // becomes the bound texture. The tile's own quad is not drawn: the deck
        // is built per lot, bent along the road, with the tile's UVs.
        let (_tile, asphalt) =
            load_textured_mesh(&mut cache, renderer, &asset_path(config::ROAD_ASSET));
        self.asphalt = Some(asphalt);
        // And the wear atlas, the same way, for the worn pieces on the road.
        let (_tile, road_wear) =
            load_textured_mesh(&mut cache, renderer, &asset_path(config::ROAD_WEAR_ASSET));
        self.road_wear = Some(road_wear);

        self.player_car = load_model(
            &mut cache,
            renderer,
            &asset_path(config::PLAYER_CAR_ASSET),
            fit_transform,
        );
        self.traffic_cars = config::TRAFFIC_CAR_ASSETS
            .iter()
            .zip(config::TRAFFIC_CAR_PAINTS)
            .map(|(name, paint)| {
                load_painted_model(
                    &mut cache,
                    renderer,
                    &asset_path(name),
                    fit_transform,
                    paint,
                )
            })
            .collect();
        // The player's car in each of its paints: its own, and the rest, its
        // bodywork's and its stripes' cells of its atlas filled.
        let [body, stripes] = config::CAR_PAINT_CELLS;
        self.player_paints = config::CAR_PAINTS
            .iter()
            .map(|paint| match paint.colours {
                None => self.player_car.clone(),
                Some((bodywork, stripe)) => load_repainted_model(
                    &mut cache,
                    renderer,
                    &asset_path(config::PLAYER_CAR_ASSET),
                    fit_transform,
                    CellFill {
                        cells: [(body, bodywork), (stripes, stripe)],
                        size: config::RIVAL_ATLAS_CELL,
                    },
                ),
            })
            .collect();
        // And blacked out, for a paint not unlocked yet.
        let (black, _) = config::SHOWROOM_BLACKED_OUT;
        self.blacked_out_car = Some(load_blacked_out_model(
            &mut cache,
            renderer,
            &asset_path(config::PLAYER_CAR_ASSET),
            fit_transform,
            [black[0], black[1], black[2]],
        ));
        // The rival, after them: the player's car, black with a yellow stripe.
        debug_assert_eq!(self.traffic_cars.len(), config::RIVAL_CAR);
        self.traffic_cars.push(load_recoloured_model(
            &mut cache,
            renderer,
            &asset_path(config::PLAYER_CAR_ASSET),
            fit_transform,
            CellSwap {
                cells: config::RIVAL_SWAP_CELLS,
                size: config::RIVAL_ATLAS_CELL,
            },
        ));
        // And the ambulance, after it, and the long vehicles after that.
        debug_assert_eq!(self.traffic_cars.len(), config::AMBULANCE_CAR);
        self.traffic_cars.push(load_model(
            &mut cache,
            renderer,
            &asset_path(config::AMBULANCE_ASSET),
            ambulance_fit,
        ));
        debug_assert_eq!(self.traffic_cars.len(), config::FIRST_LONG_VEHICLE);
        for name in config::LONG_VEHICLE_ASSETS {
            self.traffic_cars.push(load_model(
                &mut cache,
                renderer,
                &asset_path(name),
                as_built_fit,
            ));
        }

        // The city: every model of every kit, at the kits' one scale, base at
        // the model origin so the spawn transform drops it onto the ground,
        // each in its kit's every colourway (the kit's colour maps, each loaded
        // once from its quad, the model's meshes shared).
        let kits = [&config::COMMERCIAL, &config::SUBURBAN, &config::INDUSTRIAL];
        let colour_maps: Vec<ColourMap> = kits
            .iter()
            .map(|kit| {
                let path = asset_path(&format!("{}/{}", kit.dir, config::CITY_COLOUR_MAP));
                load_colour_map(&mut cache, renderer, &path)
            })
            .collect();
        let colourways: Vec<Vec<TextureHandle>> = kits
            .iter()
            .map(|kit| {
                kit.colourways
                    .iter()
                    .map(|file| {
                        let path = asset_path(&format!("{}/{file}", kit.dir));
                        load_textured_mesh(&mut cache, renderer, &path).1
                    })
                    .collect()
            })
            .collect();
        self.buildings.clear();
        self.city = CityModels::default();
        for (kit, file, role) in config::CITY_MODELS {
            let (scale, windows, tree) = match role {
                config::CityRole::Building => (1.0, true, false),
                config::CityRole::Prop(scale) => (*scale, false, false),
                config::CityRole::Tree(scale) => (*scale, false, true),
            };
            let path = asset_path(&format!("{}/{file}", kit.dir));
            // A kit that shares its colour map draws with it; one that
            // doesn't, with its models' own textures, in no other colourway.
            let shared = kits
                .iter()
                .position(|k| k.dir == kit.dir)
                .filter(|_| kit.shared_map);
            let colours = shared.map(|i| &colour_maps[i]);
            // A street tree's leaves come in the fall's colours: each a
            // colourway of its own, as many times over as its share.
            let leaves = tree.then(|| config::Paint {
                material: config::TREE_LEAF_MATERIAL,
                colors: std::array::from_fn(|i| config::TREE_FALL[i % config::TREE_FALL.len()].0),
            });
            let model =
                load_city_model(&mut cache, renderer, &path, scale, windows, colours, leaves);
            let variants: Vec<Model> = if tree {
                config::TREE_FALL
                    .iter()
                    .enumerate()
                    .flat_map(|(i, &(_, share))| std::iter::repeat_n(model.in_paint(i), share))
                    .collect()
            } else {
                let textures = match shared {
                    Some(i) => colourways[i].as_slice(),
                    None => &[][..],
                };
                std::iter::once(model.clone())
                    .chain(textures.iter().map(|t| model.in_colourway(*t)))
                    .collect()
            };
            self.city.models.push(CityModel {
                kit,
                file,
                first: self.buildings.len(),
                colourways: variants.len(),
                half: model.footprint,
                height: 2.0 * model.half_height + config::CAR_BOTTOM,
                windows,
            });
            self.buildings.extend(variants);
        }
        // Every wall, in `city::Wall`'s order.
        self.walls = config::WALL_ASSETS
            .iter()
            .map(|asset| load_model(&mut cache, renderer, &asset_path(asset), wall_fit))
            .collect();
        // The exit sign: its gantry, and the arrow on its panel.
        self.sign = Some(load_model(
            &mut cache,
            renderer,
            &asset_path(config::SIGN_ASSET),
            sign_fit,
        ));
        self.sign_legend = Some(upload(renderer, exit_sign_legend(), color_layout()));
        // The forest's plants, kept to bake into the terrain.
        self.flora = Some(crate::forest::Flora::load(asset_path));

        // HUD: the committed SDF font atlas and the generated sign kit,
        // uploaded once so the HUD can draw every frame by handle.
        self.hud = Some(crate::hud::HudAssets::load(
            renderer,
            &asset_path(config::FONT_ASSET),
            &asset_path(config::ENGINE_LOGO_ASSET),
        ));
        // The cracked lens, ready for the camera to run into the car.
        let size = config::CRACK_TEXTURE_SIZE;
        self.crack_texture = Some(renderer.create_texture(&TextureData {
            width: size,
            height: size,
            rgba8: crate::crack::crack_pixels(),
            color_space: ColorSpace::Srgb,
        }));

        // Streetlight meshes: built once (a pole and arm, and a lamp head that
        // glows at night) and streamed along both road edges.
        let (pole, lamp) = streetlight_geometry();
        self.streetlight_mesh = Some(upload(renderer, pole, color_layout()));
        self.ground_mesh = Some(upload(renderer, ground_geometry(), color_layout()));
        self.streetlamp_mesh = Some(upload(renderer, lamp, color_layout()));

        // Begun along the road, its lots stream in from the car's own, as
        // from lot 0 at the road's start.
        if self.ramp_start.is_some() {
            let interval = f64::from(ctx.scene().config().spawn_interval);
            self.next_lot = (self.s / interval).floor() as i64;
        }
        // Opening on the title, the drone looks back down the road from past
        // where the car waits, so the world it sees begins further back: fill
        // it from the far end of the drone's view first, then on from the car.
        // The scene fills only ahead of its focus, so each pass is from there.
        if let Some(title) = self.title {
            let interval = f64::from(ctx.scene().config().spawn_interval);
            let waiting = self.s;
            self.s = title.far_s() - interval;
            self.next_lot = (self.s / interval).floor() as i64;
            self.stream_road(ctx, true);
            self.s = waiting;
            self.keep_title_view(ctx);
            // The drone's view is in the run's weather from the first: fine, or
            // `--weather`'s.
            self.begin_weather();
        }
        // Prime the road ahead so the first frame is not empty: lay it, build
        // the meshes of its lots and the terrain, and fill it out to the full
        // reach, with a traffic car on every traffic lot.
        self.stream_road(ctx, true);
        if self.title.is_some() {
            self.clear_title_lane(ctx);
            self.drone_camera(ctx);
        }
        // Begun short of an exit: none right where the car is, nor in the
        // way to the ramp, nor beside that way, from where one might move
        // into it to take the exit too.
        if let Some((lane, nose)) = self.ramp_start {
            self.clear_around_player(ctx);
            let s = self.s;
            let in_the_way: Vec<Entity> = ctx
                .world()
                .query::<(&Driver, &Obstacle)>()
                .iter()
                .filter(|(_, (driver, _))| {
                    driver.lane.abs_diff(lane) <= 1 && (s..=nose).contains(&driver.s)
                })
                .map(|(e, _)| e)
                .collect();
            let scene = ctx.scene_mut();
            for e in in_the_way {
                scene.despawn(e);
            }
        }
    }

    fn update(&mut self, ctx: &mut EngineCtx, dt: f32) {
        // The mouse, every step, so a click is seen as it goes down.
        let pointer = self.pointer(ctx);
        // The FPS count, read every so often so it can be read.
        self.fps_clock += dt;
        if self.fps.is_none() || self.fps_clock >= config::FPS_EVERY {
            self.fps_clock = 0.0;
            let fps = ctx.perf().avg_fps;
            if fps > 0.0 {
                self.fps = Some(fps.round() as u32);
            }
        }
        // Whether the web page left full screen: by Escape, as a browser
        // takes it, so the run pauses as Escape would have. Asked every step,
        // so each time is told once.
        #[cfg(target_arch = "wasm32")]
        let left_full_screen = crate::web::left_full_screen();
        #[cfg(not(target_arch = "wasm32"))]
        let left_full_screen = false;
        // And the touch controls, held only while driving.
        self.read_controls(ctx);
        // In the showroom, or on the way there or back.
        if self.state == GameState::Showroom {
            self.showroom_step(ctx, dt, pointer);
            return;
        }
        // Opening on the title: the logos, then the drone's view with its
        // traffic going by, until the start key sends the car in; then the
        // car driving in, until the player has it.
        if self.state == GameState::Ready && self.title.is_some() {
            self.title_step(ctx, dt, pointer);
            return;
        }
        // Paused, nothing moves but the pause menu.
        if self.state == GameState::Paused {
            self.pause_step(ctx, dt, pointer);
            return;
        }
        if self.state == GameState::Arriving {
            self.arrive_step(ctx, dt);
            return;
        }
        // Ready: the scene is built and framed but nothing moves yet — the world
        // holds still behind the "press to start" prompt until the player commits.
        // Pressing the start key begins the run from this frame.
        if self.state == GameState::Ready {
            if ctx.input().is_key_just_pressed(Key::Space) {
                self.state = GameState::Playing;
                self.begin_weather();
                // Start the opening fade: the black title screen dissolves into
                // the running game over the next fraction of a second.
                self.fade_remaining = config::HUD_FADE_SECONDS;
                // ...and bring the music up with it. This transition is
                // the only place it starts: the title screen stays silent.
                self.start_music(ctx);
                self.start_engine(ctx);
                self.send_chaser(ctx);
            }
            self.follow_camera(ctx, dt);
            return;
        }

        // The POLICE PURSUIT sign comes up while cops chase the player, and goes
        // once they stop.
        let (rate, toward) = if self.pursuit.is_some() {
            (dt / config::HUD_CHASE_IN, 1.0)
        } else {
            (dt / config::HUD_CHASE_OUT, 0.0)
        };
        self.chase_sign += (toward - self.chase_sign).clamp(-rate, rate);
        // And the ROAD RAGE sign while the rival chases it.
        let (rate, toward) = if self.rage.is_some() {
            (dt / config::HUD_CHASE_IN, 1.0)
        } else {
            (dt / config::HUD_CHASE_OUT, 0.0)
        };
        self.rage_sign += (toward - self.rage_sign).clamp(-rate, rate);
        // And the spare life's sign while the player holds one.
        let (rate, toward) = if self.lives > 0 {
            (dt / config::HUD_LIFE_IN, 1.0)
        } else {
            (dt / config::HUD_LIFE_OUT, 0.0)
        };
        self.life_sign += (toward - self.life_sign).clamp(-rate, rate);
        // And the slippery road sign while it rains.
        let (rate, toward) = if self.weather.rain() >= config::HUD_WET_AT {
            (dt / config::HUD_WET_IN, 1.0)
        } else {
            (dt / config::HUD_WET_OUT, 0.0)
        };
        self.wet_sign += (toward - self.wet_sign).clamp(-rate, rate);

        // The near-miss bonuses over the car rise and fade on their own clock.
        self.age_bonuses(dt);

        // Crashing: the crash plays out until the wreck comes to rest; the start
        // key skips the rest of it.
        if self.state == GameState::Crashing {
            // The rain falls on the stopped car as it does on a still one.
            self.rain_effects(ctx, 0.0);
            if ctx.input().is_key_just_pressed(Key::Space) {
                // Skipped before the lens cracked, it has cracked by now.
                if let Some(ram) = &mut self.ram {
                    if ram.cracked.is_none() {
                        ram.cracked = Some(config::CRACK_FLASH_SECONDS);
                        self.crack_lens(ctx);
                    }
                }
                self.crash_over(ctx);
            } else if self.ram.is_some() {
                self.ram_step(ctx, dt);
            } else {
                self.crash_step(ctx, dt);
            }
            return;
        }

        // Game over: the world is frozen; nothing moves but its wheel.
        if self.state == GameState::GameOver {
            self.game_over_step(ctx, dt, pointer);
            return;
        }

        // Escape, or the pause button clicked, pauses the run; so does the
        // page leaving full screen, which in a browser is what Escape does.
        let on_pause = pointer.clicked
            && self
                .pause_button_rect(&*ctx.renderer())
                .is_some_and(|rect| pointer.over(rect));
        if ctx.input().is_key_just_pressed(Key::Escape) || on_pause || left_full_screen {
            self.pause(ctx);
            return;
        }

        // Retire the opening fade on the fixed timestep, so it takes the same
        // wall-clock time regardless of framerate (and stays deterministic).
        self.fade_remaining = (self.fade_remaining - dt).max(0.0);
        self.signs_fade = (self.signs_fade - dt).max(0.0);

        // Advance the car one fixed step. `dt` is always `FIXED_DT`, so the
        // simulation is framerate-independent — no wall-clock is read.
        // The run's speed ramps with time survived, so advance the run clock
        // first and move at this frame's speed.
        self.run_time += dt;
        self.cop_due -= dt;
        self.rival_due -= dt;
        self.revived = (self.revived - dt).max(0.0);
        self.ambulance_due -= dt;
        self.ease_off(dt);
        // The time of day and the curves' ramp move with driving time only, so
        // they stand still while the run is frozen and carry on across a crash
        // and a replay.
        self.day.advance(dt);
        let (day, azimuth) = (self.day.look(), self.view_azimuth());
        self.weather.advance(dt, &day, azimuth);
        self.session_time += dt;
        // Playing: Up accelerates, and Left/Right steer the car (a kinematic
        // bicycle model, game code, no physics solver) on the road's curvature
        // where it is, and it goes as far down the road as its heading allows.
        // `s` (along the road) and `distance` (score) advance together; only
        // `distance` rewinds on a crash.
        // Down brakes, and held on too long, the chase camera (which does not
        // brake) runs into the car: the run ends there.
        let braking = self.braking(ctx);
        let braked = self.brake;
        if self.brake(braking, dt) {
            self.ram_camera(ctx);
            return;
        }
        let was = self.boost;
        self.accelerate(self.accelerating(ctx), dt);
        self.squat(self.boost - was, braking, self.brake - braked, dt);
        self.brake_for_ramps(dt);
        let speed = self.current_speed();
        let steer = self.steering(ctx);
        let before = (self.s, self.car);
        let curvature = self.road.curvature(self.s) as f32;
        let aim = lanes::aim(&self.road, self.s, self.car.offset);
        self.splash_through_puddles(speed);
        let step = self.car.step_aiming(
            steer,
            aim,
            speed,
            curvature,
            self.player_car.footprint,
            lanes::rails(&self.road, self.s),
            self.weather.wet(),
            dt,
        );
        self.s += f64::from(step.progress);
        self.distance += step.progress;
        // The touch controls drawn as the car is driven: the wheel turned as
        // its front wheels are (or as a finger has it), each pedal down while
        // it is on, whichever pressed it, key or finger.
        self.controls
            .animate(self.car.wheel, self.accelerating(ctx), braking, dt);
        // Past an exit's gore nose on the ramp's side of its crash cushion,
        // the player has taken it.
        let nose = lanes::shape().nose_u();
        let exit = self
            .road
            .crossings()
            .filter(|c| c.kind.has_exit())
            .find(|c| before.0 < c.s + nose && self.s >= c.s + nose)
            .copied();
        if let Some(crossing) = exit {
            let split = lanes::shape().split();
            if self.car.offset * crossing.side.sign() as f32 > split {
                self.take_exit(ctx, crossing);
            }
        }
        self.keep_sparks_on_the_road(ctx);
        // The score counts the run's speed, double while Up is held: as fast as
        // the run has sped up, whatever the car's own speed is doing.
        self.doubled = self.accelerating(ctx);
        let rate = if self.doubled {
            config::SCORE_BOOST
        } else {
            1.0
        };
        self.points += f64::from(self.run_speed() * rate * dt);

        // Streaming cadence: rebase FIRST (between physics steps), against the
        // focus.
        self.rebase(ctx);

        // Place the player's transform kinematically where the car is and turn
        // it with the road and the car's heading against it, now consistent with
        // any rebase this step.
        self.place_player(ctx);

        // The rear tyres smoke as the car accelerates and mark the road as it
        // steers hard or brakes, from where they now are; the brakes screech.
        let pressed = self.accelerating(ctx)
            && (ctx.input().is_key_just_pressed(Key::Up) || self.controls.gas_pressed());
        self.tyre_effects(ctx, steer, pressed, braking, speed, dt);
        self.rain_effects(ctx, speed);
        self.engine_sounds(ctx, pressed);
        self.brake_sounds(ctx, braking);

        // Follow the car with the chase camera: trail it from behind and above
        // down the road, turning with the road through a curve, looking at it.
        // The engine pushes
        // the camera's view-projection across the render seam before `render`,
        // so the car stays framed. Done in `update` (post-rebase) so the camera
        // tracks the same shifted world the draws use.
        //
        // No rebase special case is needed here. A rebase teleports every transform
        // (including the car) by up to a whole `rebase_threshold`, and the smoothed
        // follow only closes a fraction of a gap per step, so chasing the car across
        // that jump would send the camera hurtling through the world for half a
        // second. But the camera was already carried through the same coordinate
        // change above, so the follow sees no jump and ordinary smoothing applies.
        self.follow_camera(ctx, dt);

        // Then stream ahead / despawn behind, with the player as the focus.
        self.stream_road(ctx, false);

        // Collision → crash or bump: a hit on a guardrail or a traffic car as
        // hard as `CRASH_MAGNITUDE` ends the run, and the crash plays out before
        // the game-over screen; a softer one bumps the cars apart and the run
        // goes on, slower. The test runs after the player moves and before
        // traffic does, so a hit is always the player driving into traffic:
        // traffic never moves into the player ([`crate::traffic`]).
        //
        // Nothing follows: the score needs no stdout milestone, because
        // the HUD draws it live on screen every frame.
        self.bump_cooldown = (self.bump_cooldown - dt).max(0.0);
        // A car just revived by a spare life passes through the traffic.
        let touches = if self.revived > 0.0 {
            Vec::new()
        } else {
            self.touches(ctx, speed)
        };
        let rail = step.scraping;
        let hardest = touches
            .iter()
            .map(|(_, touch)| {
                magnitude(
                    speed,
                    Struck::Car {
                        square: touch.square,
                    },
                )
            })
            .chain(rail.map(|_| magnitude(speed, Struck::Rail)))
            .fold(0.0, f32::max);
        if hardest >= config::CRASH_MAGNITUDE {
            let hit: Vec<Entity> = touches.iter().map(|(entity, _)| *entity).collect();
            self.crash(ctx, before, speed, &hit, hardest - config::CRASH_MAGNITUDE);
            return;
        }
        if rail.is_some() || !touches.is_empty() {
            self.bump(ctx, speed, rail, &touches);
        } else if self.revived <= 0.0 {
            // Only a clean pass counts as a near miss: not one through a car.
            self.near_misses(ctx);
        }

        // The cops: the chase's counts, any cop that sees the player giving
        // chase, and the chasing cops driving. One that has caught the player
        // runs it off the road, and the run ends.
        let side_rate = if dt > 0.0 {
            (self.car.offset - before.1.offset) / dt
        } else {
            0.0
        };
        self.wake.push_back((self.s, self.car.offset));
        while self
            .wake
            .front()
            .is_some_and(|(s, _)| *s < self.s - f64::from(config::COP_WAKE))
        {
            self.wake.pop_front();
        }
        if self.police(ctx, self.accelerating(ctx), side_rate, dt) {
            return;
        }
        // The rival: giving chase once the player is past it, and driving.
        self.road_rage(ctx, side_rate, dt);

        // Then the traffic drives.
        self.drive_traffic(ctx, dt);
        self.drive_riders(ctx, dt);
        self.drive_ghosts(ctx, dt);
        self.drive_oncoming(ctx, dt);
    }

    fn render(&mut self, ctx: &mut EngineCtx) {
        self.render_frame(ctx);
    }

    /// A diagnostics capture's columns of the game's own, a row a frame:
    /// the run's state, how far along the road and how fast, where the car
    /// is in the world (which the floating-origin rebase keeps near the
    /// origin) and where it truly is (in the road's plane), its level, the
    /// score, the chases, and the time of day.
    fn diagnostics(&self, sample: &mut DiagnosticsSample) {
        let at = self.player_position();
        let plane = self.road.pose(self.s).at;
        let (phase, _) = crate::daytime::phase_at(self.day.seconds());
        sample.set("state", format!("{:?}", self.state));
        sample.set("s", format!("{:.2}", self.s));
        sample.set("speed", format!("{:.2}", self.current_speed()));
        sample.set("run_speed", format!("{:.2}", self.run_speed()));
        sample.set("car_x", format!("{:.3}", at.x));
        sample.set("car_y", format!("{:.3}", at.y));
        sample.set("car_z", format!("{:.3}", at.z));
        sample.set("road_x", format!("{:.2}", plane.x));
        sample.set("road_d", format!("{:.2}", plane.y));
        sample.set("offset", format!("{:.3}", self.car.offset));
        sample.set("rise", format!("{:.2}", self.road.rise(self.s)));
        let on_ramp = self
            .road
            .taken()
            .is_some_and(|t| self.s >= t.s && self.s < t.s + t.length);
        sample.set("on_ramp", u8::from(on_ramp));
        sample.set("score", self.score());
        sample.set("cops_chasing", u8::from(self.pursuit.is_some()));
        sample.set("rival_chasing", u8::from(self.rage.is_some()));
        sample.set("lives", self.lives);
        sample.set("revived", format!("{:.2}", self.revived));
        sample.set("ambulance_due", format!("{:.1}", self.ambulance_due));
        sample.set("time_of_day", format!("{phase:?}"));
        sample.set("night", format!("{:.2}", self.look().night));
        sample.set("weather", format!("{:?}", self.weather.weather()));
        sample.set("weather_left", format!("{:.1}", self.weather.left()));
        sample.set("flash", format!("{:.2}", self.weather.flash()));
        sample.set("cloud", format!("{:.2}", self.weather.cloud()));
        sample.set("rain", format!("{:.2}", self.weather.rain()));
        sample.set("wet", format!("{:.2}", self.weather.wet()));
        sample.set("slide_deg", format!("{:.2}", self.car.slide.to_degrees()));
    }

    /// A diagnostics capture's facts about the game: its version, the road's
    /// seed (`--seed` drives it again), and what it was launched with.
    fn diagnostics_info(&self, info: &mut DiagnosticsInfo) {
        info.set("game", "Offramp");
        info.set("version", env!("CARGO_PKG_VERSION"));
        info.set("seed", self.seed);
        info.set("time_of_day", format!("{:?}", self.day.time_of_day()));
        info.set(
            "weather",
            self.weather_begin
                .map_or("cycle".to_string(), |w| format!("{w:?}")),
        );
        info.set("cops_most", self.cops.most);
        info.set("cop_every", self.cops.every);
        info.set("rival_every", self.rival_every);
        info.set("chase", self.chase_start);
        info.set("road_rage", self.rage_start);
        info.set("extra_life", self.start_lives > 0);
        info.set("ambulance_every", self.ambulance_every);
        info.set("start_speed", self.current_speed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{pick_model, Glow};
    use crate::autopilot::Autopilot;
    use crate::city::FarBuilding;
    use crate::cops::Beacon;
    use crate::daytime::Phase;
    use crate::lighting::far_fade;
    use crate::traffic::Lamps;
    use crate::vehicle::Side;
    use std::collections::{HashMap, HashSet};
    use stickshift_core::headless::Headless;
    use stickshift_core::FIXED_DT;
    use stickshift_render_api::{
        Light, LightKind, OverlayFill, OverlayQuad, RecordedDraw, MAX_LIGHTS,
    };

    /// Boot a game and tap the start key, leaving it in [`GameState::Playing`] —
    /// the state the gameplay tests below exercise. The demo opens frozen on its
    /// title prompt, so every test that drives the world starts here,
    /// mirroring what a player does.
    fn started() -> (CarRunner, Headless) {
        start(CarRunner::new())
    }

    /// Where the touch controls stand on a test's screen, in points (as the
    /// engine gives touches): the wheel's centre and radius, and each pedal's
    /// middle.
    struct Spots {
        wheel: [f64; 2],
        radius: f64,
        gas: [f64; 2],
        brake: [f64; 2],
    }

    /// Drive a fresh run `steps` steps, the traffic out of the way, with
    /// `press` working the touch controls each step (given where they stand
    /// and the step). How far across the road the car went, how far it got
    /// into accelerating and braking, and the controls as drawn at the end.
    fn controls_drive(
        press: &dyn Fn(&mut Headless, &Spots, u32),
        steps: u32,
    ) -> (f32, f32, f32, crate::controls::Shown) {
        let (mut game, mut h) = started();
        let layout = game.controls_layout(h.renderer());
        let scale = f64::from(h.renderer().surface_scale());
        let points = |[x, y]: [f32; 2]| [f64::from(x) / scale, f64::from(y) / scale];
        let middle = |r: [f32; 4]| points([r[0] + r[2] * 0.5, r[1] + r[3] * 0.5]);
        let spots = Spots {
            wheel: points(layout.centre),
            radius: f64::from(layout.radius()) / scale,
            gas: middle(layout.gas),
            brake: middle(layout.brake),
        };
        let from = game.car.offset;
        let (mut boost, mut brake) = (0.0f32, 0.0f32);
        for step in 0..steps {
            clear_traffic(&game, &h);
            press(&mut h, &spots, step);
            h.run(&mut game, 1);
            boost = boost.max(game.boost);
            brake = brake.max(game.brake);
        }
        assert_eq!(game.state, GameState::Playing, "still driving");
        (game.car.offset - from, boost, brake, game.controls.shown())
    }

    #[test]
    fn the_wheel_steers_by_a_finger_dragged_across_it_while_another_works_the_pedals() {
        // A finger taking hold of the wheel at its centre, then dragged
        // `by` radii across.
        let wheel = |by: f64| {
            move |h: &mut Headless, spots: &Spots, step: u32| {
                let [x, y] = spots.wheel;
                let x = if step == 0 { x } else { x + by * spots.radius };
                h.input_mut().touch_down(1, x, y);
            }
        };
        let gas = |h: &mut Headless, spots: &Spots, _: u32| {
            h.input_mut().touch_down(2, spots.gas[0], spots.gas[1]);
        };
        // Held nothing: straight on, no gas, no brake, the controls at rest.
        let (across, boost, brake, shown) = controls_drive(&|_, _, _| {}, 30);
        assert!(across.abs() < 0.05 && boost == 0.0 && brake == 0.0);
        assert!(shown.wheel.abs() < 0.05 && shown.gas == 0.0 && shown.brake == 0.0);
        // The wheel dragged left steers left, and only that; drawn turned left.
        let (across, boost, brake, shown) = controls_drive(&wheel(-1.0), 30);
        assert!(across < -0.3, "steered left: {across}");
        assert!(boost == 0.0 && brake == 0.0);
        assert!(shown.wheel < -0.95, "{shown:?}");
        // Taken hold of and held still: straight on.
        let (across, _, _, _) = controls_drive(&wheel(0.0), 30);
        assert!(across.abs() < 0.05, "{across}");
        // The other thumb on the gas at once: left, and accelerating, the gas
        // pedal drawn down.
        let both = |h: &mut Headless, spots: &Spots, step: u32| {
            wheel(-1.0)(h, spots, step);
            gas(h, spots, step);
        };
        let (across, boost, _, shown) = controls_drive(&both, 30);
        assert!(across < -0.3 && boost > 0.3, "{across} {boost}");
        assert!(shown.gas > 0.9 && shown.brake == 0.0, "{shown:?}");
        // A thumb on the brake brakes (held less than the camera allows),
        // drawn down.
        let brake_pedal = |h: &mut Headless, spots: &Spots, _: u32| {
            h.input_mut().touch_down(3, spots.brake[0], spots.brake[1]);
        };
        let (_, _, brake, shown) = controls_drive(&brake_pedal, 10);
        assert!(brake > 0.0 && shown.brake > 0.5, "braking: {shown:?}");
        // A finger on the top of the screen presses nothing.
        let top = |h: &mut Headless, spots: &Spots, _: u32| {
            h.input_mut().touch_down(4, spots.gas[0], 20.0);
        };
        let (across, boost, brake, _) = controls_drive(&top, 30);
        assert!(across.abs() < 0.05 && boost == 0.0 && brake == 0.0);
        // The mouse held on the wheel and dragged right steers right.
        let mouse = |h: &mut Headless, spots: &Spots, step: u32| {
            let [x, y] = spots.wheel;
            let x = if step == 0 { x } else { x + spots.radius };
            let input = h.input_mut();
            input.set_cursor_position(x, y);
            input.press_mouse(MouseButton::Left);
        };
        let (across, _, _, shown) = controls_drive(&mouse, 30);
        assert!(
            across > 0.3 && shown.wheel > 0.95,
            "steered right: {across}"
        );
    }

    #[test]
    fn the_keys_turn_the_wheel_drawn_and_press_the_pedals_drawn() {
        // Right and Up held: the wheel drawn turns right as the car's front
        // wheels do, and the gas pedal goes down.
        let keys = |h: &mut Headless, _: &Spots, _: u32| {
            h.input_mut().press_key(Key::Right);
            h.input_mut().press_key(Key::Up);
        };
        let (across, _, _, shown) = controls_drive(&keys, 30);
        assert!(across > 0.3, "{across}");
        assert!(
            shown.wheel > 0.5 && shown.gas > 0.9 && shown.brake == 0.0,
            "{shown:?}"
        );
        // Down held a moment: the brake pedal goes down, the gas stays up.
        let brake = |h: &mut Headless, _: &Spots, _: u32| {
            h.input_mut().press_key(Key::Down);
        };
        let (_, _, _, shown) = controls_drive(&brake, 10);
        assert!(shown.brake > 0.5 && shown.gas == 0.0, "{shown:?}");
    }

    /// Boot a session already through the curves' ramp, so the road curves
    /// sharply and often from soon after the start, and tap the start key.
    fn started_late() -> (CarRunner, Headless) {
        start(CarRunner::new().with_session_seconds(config::CURVE_RAMP_SECONDS))
    }

    /// Boot `game` and tap the start key, leaving it [`GameState::Playing`].
    fn start(mut game: CarRunner) -> (CarRunner, Headless) {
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
        // Warm, golden, but not an orange sunset sun.
        assert!(
            sun.sun_color[2] < 0.75 * sun.sun_color[0],
            "warm: well less blue than red"
        );
        assert!(sun.sun_color[2] > 0.5, "golden at 4pm, not orange");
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
    fn a_worn_piece_meets_the_road_texture_at_its_edges() {
        // The road texture is one tile of clean asphalt repeated, and each worn
        // piece is that same clean asphalt, worn only in its middle. So all
        // round its edge a piece is exactly the road texture, and laid on the
        // tile grid it shows no seam.
        let texture = |name: &str| {
            let scene = crate::files::import(&asset_path(name)).expect(name);
            scene.meshes[0]
                .base_color
                .clone()
                .expect("an embedded texture")
        };
        let (road, wear) = (
            texture(config::ROAD_ASSET),
            texture(config::ROAD_WEAR_ASSET),
        );
        let tiles_across = (config::ROAD_WIDTH / config::ASPHALT_TILE).round() as u32;
        let tile = road.width / tiles_across;
        assert_eq!(road.height, tile, "the road texture is one tile along");
        assert_eq!(wear.width, tile * config::WEAR_PIECES as u32);
        let along = (config::WEAR_PIECE_LENGTH / config::ASPHALT_TILE).round() as u32;
        assert_eq!(wear.height, tile * along);

        fn pixel(t: &stickshift_assets::BaseColorTexture, x: u32, y: u32) -> &[u8] {
            let at = ((y * t.width + x) * 4) as usize;
            &t.rgba8[at..at + 4]
        }
        let mut worn = 0;
        for x in 0..wear.width {
            for y in 0..wear.height {
                let edge = x % tile == 0 || x % tile == tile - 1 || y == 0 || y == wear.height - 1;
                let same = pixel(&wear, x, y) == pixel(&road, x % tile, y % tile);
                if edge {
                    assert!(same, "a piece's edge differs from the road at ({x}, {y})");
                } else if !same {
                    worn += 1;
                }
            }
        }
        assert!(worn > 0, "the pieces are worn in their middles");
    }

    #[test]
    fn every_car_has_headlamps_and_tail_lights_and_the_buildings_have_windows() {
        // The cars' glowing parts are picked out by their material names, so
        // this pins the committed models' names to what
        // `config::GLOW_MATERIALS` expects; the buildings' glass by its colour.
        let mut game = CarRunner::new();
        let _h = stickshift_core::headless::run(&mut game, 0);

        // The sports car's headlamp material also covers its reverse lights at the
        // back, which would read as white tail lights from the chase camera, so
        // those stay unlit; its two front lamps glow, one at each front corner.
        let lit: Vec<Option<Side>> = game
            .player_car
            .parts_glowing_as(Glow::Headlamp)
            .map(|part| part.corner)
            .collect();
        assert_eq!(
            lit,
            [Some(Side::Left), Some(Side::Right)],
            "its front lamps"
        );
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

        // Every building's glass glows at night, in every colourway; no
        // prop's does.
        for city in &game.city.models {
            for colourway in 0..city.colourways {
                let model = &game.buildings[city.first + colourway];
                let windows = model.parts_glowing_as(Glow::Window).count();
                if city.windows {
                    assert!(windows > 0, "{}/{} has windows", city.kit.dir, city.file);
                } else {
                    assert_eq!(windows, 0, "{}/{} has none", city.kit.dir, city.file);
                }
            }
        }
    }

    #[test]
    fn the_suburbs_street_trees_are_ordinary_leafy_trees_about_the_houses_height() {
        let mut game = CarRunner::new();
        let _h = stickshift_core::headless::run(&mut game, 0);
        let house = game
            .city
            .models
            .iter()
            .filter(|m| m.kit.dir == config::SUBURBAN.dir)
            .map(|m| m.height)
            .fold(0.0, f32::max);
        for &(kit, file, _) in config::SUBURB_TREES {
            assert_eq!(kit.dir, config::TREES.dir, "{file}: a Nature Kit tree");
            let tree = game
                .city
                .models
                .iter()
                .find(|m| m.kit.dir == kit.dir && m.file == file)
                .unwrap_or_else(|| panic!("{file} loaded"));
            let fall: usize = config::TREE_FALL.iter().map(|&(_, share)| share).sum();
            assert!(
                !tree.windows && tree.colourways == fall,
                "{file}: a prop, in the fall's colours"
            );
            assert!(
                (7.0..9.5).contains(&tree.height) && tree.height > 0.9 * house,
                "{file}: {} high, the houses up to {house}",
                tree.height
            );
            // Its crown a leaf's green as it comes (the fall paints it), its
            // trunk a bark's brown.
            let path = asset_path(&format!("{}/{file}", kit.dir));
            let scene = crate::files::import(&path).expect("import");
            for mesh in &scene.meshes {
                let [r, g, b, _] = mesh.base_color_factor;
                match mesh.material_name.as_deref() {
                    Some("leafsGreen") => assert!(g > 2.0 * r && g > 3.0 * b, "{file}: green"),
                    _ => assert!(r > g && g > b, "{file}: brown"),
                }
            }
        }
    }

    #[test]
    fn the_suburbs_street_trees_turn_in_the_fall_mostly_deep_green_a_quarter_yellow() {
        let (mut game, _h) = started();
        game.road.extend_to(8100.0 * 6.0, 1.0);
        let mut counts = [0usize; 4];
        for side in 0..2u64 {
            for (_, _, b, model) in city_along(&game, 0..8000, side) {
                if model.kit.dir != config::TREES.dir {
                    continue;
                }
                // Its colourway's colour: the colourways run through the
                // fall's colours, each as many times over as its share.
                let way = b.prefab - model.first;
                let mut upto = 0;
                let colour = config::TREE_FALL
                    .iter()
                    .position(|&(_, share)| {
                        upto += share;
                        way < upto
                    })
                    .expect("one of the fall's colours");
                counts[colour] += 1;
            }
        }
        let total = counts.iter().sum::<usize>();
        assert!(total > 200, "only {total} street trees");
        let shares = counts.map(|c| c as f32 / total as f32);
        for (share, want) in shares.iter().zip([0.60, 0.25, 0.05, 0.10]) {
            assert!(
                (share - want).abs() < 0.05,
                "deep green, yellow, green, red: {shares:?}"
            );
        }
        // And each colour as it should be: deep green, yellow, green, red.
        let [deep, yellow, fresh, red] = config::TREE_FALL.map(|(c, _)| c);
        assert!(deep[1] > 2.0 * deep[0] && deep[1] < fresh[1], "deep green");
        assert!(
            yellow[0] > yellow[1] && yellow[1] > 10.0 * yellow[2],
            "yellow"
        );
        assert!(fresh[1] > 2.0 * fresh[0], "green");
        assert!(red[0] > 5.0 * red[1], "red");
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
        let tallest = game
            .city
            .models
            .iter()
            .map(|city| city.height)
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

    /// How far `building`'s near face stands from the road's centreline at
    /// `s` (as near as it is): its middle's distance less half its depth as
    /// placed.
    fn near_face(game: &CarRunner, building: &crate::city::RoadsideBuilding, s: f64) -> f64 {
        let (_, across) = game
            .road
            .locate(game.road.plane(building.transform.position), s);
        let model = game
            .city
            .models
            .iter()
            .find(|m| (m.first..m.first + m.colourways).contains(&building.prefab))
            .expect("one of the city's models");
        across.abs() - f64::from(model.half.y * building.transform.scale.x)
    }

    /// Every placement on one side of the road's lots `lots`, with the
    /// district of its lot and the city model it is.
    fn city_along(
        game: &CarRunner,
        lots: std::ops::Range<i64>,
        side: u64,
    ) -> Vec<(
        i64,
        crate::city::District,
        crate::city::RoadsideBuilding,
        CityModel,
    )> {
        let interval = StreamingConfig::default().spawn_interval;
        lots.flat_map(|lot| {
            let kind = game
                .road
                .districts()
                .at(lot as f64 * f64::from(interval))
                .kind;
            roadside(lot, side, &game.road, interval, &game.city)
                .into_iter()
                .map(move |b| (lot, kind, b))
        })
        .map(|(lot, kind, b)| {
            let model = *game
                .city
                .models
                .iter()
                .find(|m| (m.first..m.first + m.colourways).contains(&b.prefab))
                .expect("one of the city's models");
            (lot, kind, b, model)
        })
        .collect()
    }

    #[test]
    fn the_city_keeps_off_the_road_and_nothing_in_it_stands_in_anything_else() {
        let (mut game, _h) = started();
        game.road.extend_to(4100.0 * 6.0, 1.0);
        let interval = f64::from(StreamingConfig::default().spawn_interval);
        for side in 0..2u64 {
            let placed = city_along(&game, 0..4000, side);
            assert!(placed.len() > 1000, "{} placed", placed.len());
            // Each as a rectangle on the ground, in the road's plane: where it
            // is along the road, and its corners.
            let boxes: Vec<(f64, [DVec2; 4])> = placed
                .iter()
                .filter(|(_, _, b, _)| b.transform.position.y < config::GROUND_Y + 0.01)
                .map(|(lot, _, b, model)| {
                    let centre = game.road.plane(b.transform.position);
                    let (s, _) = game.road.locate(centre, *lot as f64 * interval);
                    (s, corners(&game, b, model))
                })
                .collect();
            let road_side = if side == 0 {
                crate::road::Side::Left
            } else {
                crate::road::Side::Right
            };
            for (i, (s, a)) in boxes.iter().enumerate() {
                // Off the road: beyond the deck's edge where it stands (in by
                // the lane gone along two lanes, out beyond a two-way road's
                // other carriageway on its median's side), all round.
                let mut edge = f64::from(config::WALL_X);
                if lanes::narrowed_on(&game.road, *s, road_side) {
                    edge -= f64::from(config::LANE_WIDTH);
                }
                if lanes::two_way(&game.road, *s) == Some(road_side) {
                    edge += f64::from(lanes::far_centre());
                }
                for k in 0..4 {
                    for t in 0..8 {
                        let point = a[k].lerp(a[(k + 1) % 4], f64::from(t) / 8.0);
                        let (_, across) = game.road.locate(point, *s);
                        assert!(
                            across.abs() > edge + 0.4,
                            "something stands {:.2} from the road at {s:.0}",
                            across.abs()
                        );
                    }
                }
                // Clear of everything else: some edge of one of the two has
                // them on either side of it.
                for (t, b) in &boxes[i + 1..] {
                    if *t > s + 60.0 {
                        break;
                    }
                    let apart = [a, b].iter().any(|r| {
                        (0..4).any(|k| {
                            let edge = r[(k + 1) % 4] - r[k];
                            let normal = DVec2::new(-edge.y, edge.x);
                            let span = |q: &[DVec2; 4]| {
                                q.iter()
                                    .map(|p| p.dot(normal))
                                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                                        (lo.min(d), hi.max(d))
                                    })
                            };
                            let ((a0, a1), (b0, b1)) = (span(a), span(b));
                            let tolerance = 1e-3 * normal.length();
                            b0 >= a1 - tolerance || a0 >= b1 - tolerance
                        })
                    });
                    assert!(apart, "two stand in each other at {s:.1}: {a:?} and {b:?}");
                }
            }
        }
    }

    /// Whether `building`, in a district of `kind`, lies about in the field
    /// before the factories.
    fn in_the_field(kind: crate::city::District, building: &crate::city::RoadsideBuilding) -> bool {
        kind == crate::city::District::Industrial && building.row == 3
    }

    /// The corners of `building` (a `model`) on the ground, in the road's
    /// plane, in turn round it.
    fn corners(
        game: &CarRunner,
        building: &crate::city::RoadsideBuilding,
        model: &CityModel,
    ) -> [DVec2; 4] {
        let centre = game.road.plane(building.transform.position);
        let fit = building.transform.scale.x;
        // Its own axes in the plane (the plane's `y` is the world's `-z`),
        // as far as it reaches along each.
        let axis = |v: Vec3, half: f32| {
            let v = building.transform.rotation * v * half * fit;
            DVec2::new(f64::from(v.x), -f64::from(v.z))
        };
        let (x, z) = (axis(Vec3::X, model.half.x), axis(Vec3::Z, model.half.y));
        [
            centre - x - z,
            centre + x - z,
            centre + x + z,
            centre - x + z,
        ]
    }

    #[test]
    fn every_building_stands_on_dirt_and_the_factories_field_is_grass() {
        use crate::city::{Dirt, District};
        let (mut game, _h) = started();
        game.road.extend_to(4100.0 * 6.0, 1.0);
        let interval = StreamingConfig::default().spawn_interval;
        let step = f64::from(interval);
        let (mut buildings, mut fields) = (0, 0);
        // A window of road at a time, with the dirt on its ground.
        for window in (0..4000i64).step_by(40) {
            let lots = window..window + 40;
            let dirt = Dirt::near(
                &game.road,
                lots.start as f64 * step - 30.0,
                lots.end as f64 * step + 30.0,
                interval,
                &game.city,
            );
            for side in 0..2u64 {
                let placed = city_along(&game, lots.clone(), side);
                // What lies about in the factories' fields, where it is along
                // the road, its middle across it, and how far it reaches
                // either way along and across, its own dirt's edge and all.
                let edge = f64::from(
                    config::FIELD_DIRT_MARGIN + config::DIRT_RAGGED + config::DIRT_FADE + 0.5,
                );
                let things: Vec<(f64, f64, f64, f64)> = placed
                    .iter()
                    .filter(|(_, kind, b, _)| in_the_field(*kind, b))
                    .map(|(lot, _, b, model)| {
                        let fit = f64::from(b.transform.scale.x);
                        let (s, x) = game
                            .road
                            .locate(game.road.plane(b.transform.position), *lot as f64 * step);
                        let reach = f64::from(model.half.x.max(model.half.y)) * fit * 1.5;
                        (s, x, reach + edge, f64::from(model.half.y) * fit + edge)
                    })
                    .collect();
                for (lot, kind, b, model) in placed {
                    // Not a street tree, which stands on the grass, nor a
                    // container stacked on another.
                    if model.kit.dir == config::TREES.dir
                        || b.transform.position.y > config::GROUND_Y + 0.01
                    {
                        continue;
                    }
                    buildings += 1;
                    // Dirt all round it.
                    let near = lot as f64 * step;
                    let r = corners(&game, &b, &model);
                    for k in 0..4 {
                        for t in 0..4 {
                            let point = r[k].lerp(r[(k + 1) % 4], f64::from(t) / 4.0);
                            let (s, x) = game.road.locate(point, near);
                            let cover = dirt.cover(s, x as f32);
                            assert!(
                                cover > 0.999,
                                "{kind:?}: {} has grass under it at {s:.1}, {x:.1} ({cover})",
                                model.file
                            );
                        }
                    }
                    // In front of a factory, from the road to its yard, a
                    // field of grass, but for the dirt under what lies about
                    // in it.
                    if kind == District::Industrial && !in_the_field(kind, &b) {
                        fields += 1;
                        let (s, x) = game.road.locate(r[0].lerp(r[2], 0.5), near);
                        let sign = x.signum();
                        let clear = config::INDUSTRY_FRONT_NEAR
                            - config::LANE_WIDTH
                            - 4.0
                            - config::DIRT_RAGGED
                            - config::DIRT_FADE;
                        let mut out = f64::from(config::WALL_X + 1.0);
                        while out < f64::from(clear) {
                            let x = sign * out;
                            let by_a_thing = things.iter().any(|(ts, tx, along, across)| {
                                (s - ts).abs() < *along && (x - tx).abs() < *across
                            });
                            if !by_a_thing {
                                assert_eq!(
                                    dirt.cover(s, x as f32),
                                    0.0,
                                    "dirt {out:.1} out at {s:.0}"
                                );
                            }
                            out += 1.0;
                        }
                    }
                }
            }
        }
        assert!(
            buildings > 2000 && fields > 200,
            "{buildings} buildings, {fields} fields"
        );

        // And the ground's own mesh carries it: brown under a factory, green
        // in its field.
        let (lot, _, b, model) = city_along(&game, 0..4000, 1)
            .into_iter()
            .find(|(_, kind, b, m)| {
                *kind == District::Industrial
                    && m.kit.dir != config::TREES.dir
                    && b.transform.position.y < config::GROUND_Y + 0.01
            })
            .expect("a factory");
        let r = corners(&game, &b, &model);
        let (s, across) = game.road.locate(r[0].lerp(r[2], 0.5), lot as f64 * step);
        let chunk = config::TERRAIN_CHUNK;
        let piece = crate::scenery::Lot {
            road: &game.road,
            centre: s,
            length: f64::from(chunk),
        };
        let dirt = Dirt::near(&game.road, s - 12.0, s + 12.0, interval, &game.city);
        let (bytes, _) = terrain_geometry(piece, &|s, x, grass| dirt.ground(s, x, grass));
        let columns = config::TERRAIN_COLUMNS as usize + 1;
        let middle_row = (chunk / config::TERRAIN_ROW / 2.0) as usize;
        let colour_at = |x: f32| {
            let column = ((x / config::TERRAIN_W + 0.5) * config::TERRAIN_COLUMNS as f32).round();
            let v = &bytes[(middle_row * columns + column as usize) * 36..][24..36];
            let f = |i: usize| f32::from_ne_bytes(v[4 * i..4 * i + 4].try_into().expect("f32"));
            [f(0), f(1), f(2)]
        };
        let under = colour_at(across as f32);
        let field = colour_at(across.signum() as f32 * 15.0);
        assert!(
            under[0] > under[1] && under[1] > under[2],
            "dirt is brown: {under:?}"
        );
        assert!(
            field[1] > field[0] && field[1] > field[2],
            "the field is green: {field:?}"
        );
    }

    #[test]
    fn the_factories_stand_well_back_and_well_away_from_the_rest_of_the_city() {
        use crate::city::District;
        let (mut game, _h) = started();
        game.road.extend_to(6100.0 * 6.0, 1.0);
        let step = f64::from(StreamingConfig::default().spawn_interval);
        let (mut factories, mut others, mut things) = (Vec::new(), Vec::new(), Vec::new());
        let (mut factory_plots, mut field_plots) = (HashSet::new(), HashSet::new());
        let mut in_fields = Vec::new();
        for side in 0..2u64 {
            for (lot, kind, b, model) in city_along(&game, 0..6000, side) {
                let near = lot as f64 * step;
                let (s, _) = game
                    .road
                    .locate(game.road.plane(b.transform.position), near);
                if in_the_field(kind, &b) {
                    // What lies about in the field: past the road's edge,
                    // none of it a building, and on a plot with factories,
                    // short of their yard (checked once they are all known).
                    let face = near_face(&game, &b, s);
                    let far = face + 2.0 * f64::from(model.half.y * b.transform.scale.x);
                    let road_side = if side == 0 {
                        crate::road::Side::Left
                    } else {
                        crate::road::Side::Right
                    };
                    let beyond = if lanes::two_way(&game.road, s) == Some(road_side) {
                        f64::from(lanes::far_centre())
                    } else {
                        0.0
                    };
                    assert!(
                        face > f64::from(config::FIELD_NEAR - config::LANE_WIDTH) - 1e-3,
                        "{} lies {face:.1} from the road at {s:.0}",
                        model.file
                    );
                    assert!(!model.windows, "{} is no building", model.file);
                    in_fields.push((lot, side, far - beyond, s, model.file));
                    things.push(s);
                    field_plots.insert((lot, side));
                } else if kind == District::Industrial {
                    // Back from the road, across a field: as far as the front
                    // row stands, less a lane where the road is down to two.
                    let face = near_face(&game, &b, s);
                    assert!(
                        face > f64::from(config::INDUSTRY_FRONT_NEAR - config::LANE_WIDTH) - 1e-3,
                        "a factory stands {face:.1} from the road at {s:.0}"
                    );
                    factories.push(s);
                    factory_plots.insert((lot, side));
                } else {
                    others.push(s);
                }
            }
        }
        assert!(factories.len() > 300, "{} factories", factories.len());
        // Everything the field has turns up, the deepest (too deep for the
        // field before the factories) where there are none.
        let kinds: HashSet<&str> = in_fields.iter().map(|f| f.4).collect();
        for file in [
            "windmill.glb",
            "truck-grey.glb",
            "solar-panel-landscape-group.glb",
            "pallet.glb",
        ] {
            assert!(kinds.contains(file), "no {file} in any field: {kinds:?}");
        }
        // In front of factories, short of their yard; with none, no further
        // back than their back row would stand.
        for (lot, side, far, s, file) in in_fields {
            let limit = if factory_plots.contains(&(lot, side)) {
                config::INDUSTRY_FRONT_NEAR - config::FIELD_GAP
            } else {
                config::INDUSTRY_BACK_NEAR
            };
            assert!(
                far < f64::from(limit) + 1e-3,
                "{file} reaches {far:.1} out at {s:.0}, past {limit}"
            );
        }
        // A thing here and there: in about a third of the plots, the factories'
        // and those along the field's kept-off ends.
        let share = field_plots.len() as f64 / factory_plots.len() as f64;
        assert!(
            (0.2..0.7).contains(&share),
            "{} fields to {} factory plots",
            field_plots.len(),
            factory_plots.len()
        );
        // Nowhere near any other district's buildings along the road: as far
        // as the district keeps its factories from its ends, less a plot's
        // length and a street tree's place at the end of one; and what lies in
        // their fields, as far as the ground's blend, less the same.
        others.sort_by(f64::total_cmp);
        let near_others = |s: f64, apart: f64, what: &str| {
            let i = others.partition_point(|o| *o < s);
            for o in others[i.saturating_sub(1)..(i + 1).min(others.len())].iter() {
                assert!(
                    (o - s).abs() >= apart,
                    "{what} at {s:.0} stands by another district's building at {o:.0}"
                );
            }
        };
        for s in factories {
            near_others(s, config::INDUSTRY_KEEP_OFF - 12.0, "a factory");
        }
        for s in things {
            near_others(
                s,
                f64::from(config::DISTRICT_BLEND) - 12.0,
                "a field's thing",
            );
        }
    }

    #[test]
    fn walls_are_yard_fences_by_the_suburbs_iron_by_the_factories_and_grey_elsewhere() {
        use crate::city::{wall_at, District, Wall};
        let (mut game, _h) = started();
        game.road.extend_to(6100.0 * 6.0, 1.0);
        let interval = StreamingConfig::default().spawn_interval;
        let mut counts: HashMap<Wall, u32> = HashMap::new();
        for side in 0..2u64 {
            for lot in 0..6000i64 {
                let wall = wall_at(lot, side, &game.road, interval, &game.city);
                *counts.entry(wall).or_default() += 1;
                let kind = game
                    .road
                    .districts()
                    .at(lot as f64 * f64::from(interval))
                    .kind;
                match kind {
                    District::Industrial => {
                        assert!(
                            matches!(wall, Wall::Fence | Wall::Grate),
                            "{wall:?} by the factories"
                        );
                        continue;
                    }
                    District::Downtown | District::City => {
                        assert_eq!(wall, Wall::Plain, "{kind:?} keeps the grey wall");
                        continue;
                    }
                    District::Suburbs => {}
                }
                // Whether a building stands on the plot this lot is on: a
                // plot's buildings stand at its middle, half a lot from
                // either of its two lots (and further from any other).
                let built =
                    city_along(&game, lot - 1..lot + 1, side)
                        .iter()
                        .any(|(start, _, b, m)| {
                            let (s, _) = game.road.locate(
                                game.road.plane(b.transform.position),
                                *start as f64 * f64::from(interval),
                            );
                            m.kit.dir != config::TREES.dir
                                && (s / f64::from(interval) - lot as f64).abs() < 0.6
                        });
                match wall {
                    Wall::Yard | Wall::YardLow => {
                        assert!(built, "a yard fence by no house at lot {lot}")
                    }
                    Wall::Plain => assert!(!built, "grey by a house at lot {lot}"),
                    other => panic!("{other:?} by the suburbs at lot {lot}"),
                }
            }
        }
        let n = |wall| f64::from(counts.get(&wall).copied().unwrap_or(0));
        // The yard fence more than the low one, and the iron fence more than
        // the grates.
        let yard = n(Wall::Yard) + n(Wall::YardLow);
        assert!((0.5..0.7).contains(&(n(Wall::Yard) / yard)), "{counts:?}");
        let iron = n(Wall::Fence) + n(Wall::Grate);
        assert!((0.5..0.7).contains(&(n(Wall::Fence) / iron)), "{counts:?}");
        assert!(
            n(Wall::Plain) > 0.0,
            "grey where nothing stands: {counts:?}"
        );

        // And each wall on a road on the ground is the one for its lot.
        let (mut game, mut h) = start(CarRunner::new().with_level(1, true));
        h.run(&mut game, 60);
        let mut seen = 0;
        for (_, (t, tag)) in h.world().query::<(&TransformComponent, &WallTag)>().iter() {
            let (s, across) = game
                .road
                .locate(game.road.plane(t.transform.position), game.s);
            let lot = (s / f64::from(interval)).round() as i64;
            let side = u64::from(across > 0.0);
            let want = wall_at(lot, side, &game.road, interval, &game.city);
            assert_eq!(Wall::ALL[tag.0], want, "lot {lot}, side {side}");
            assert!(game.walls[tag.0]
                .parts
                .iter()
                .all(|p| p.texture.is_some() || tag.0 >= 4 || tag.0 == 0));
            seen += 1;
        }
        assert!(seen > 20, "{seen} walls seen");
    }

    #[test]
    fn every_city_model_stands_as_tall_as_it_is_drawn() {
        // Its height, from the ground, is above the ground: a prop drawn
        // smaller than its kit included (a stack of pallets stands on the one
        // below).
        let mut game = CarRunner::new();
        let _h = stickshift_core::headless::run(&mut game, 0);
        for city in &game.city.models {
            assert!(city.height > 0.05, "{} is {} tall", city.file, city.height);
        }
    }

    #[test]
    fn a_building_beside_a_curve_is_out_of_sight_before_it_despawns() {
        // The engine despawns an entity by how far behind the player it is
        // along the forward axis, from its own position. Beside a road heading
        // off that axis, a building on the side the road turns away from is
        // further behind along the axis than the road beside it, by its
        // distance out times the heading's sine, so it goes sooner than the
        // road. At the heading limit, every building the city stands must be
        // out of the camera's sight by then: behind it, or off to the side of
        // even the widest view (an ultrawide window's, wider than any
        // iPhone's held sideways).
        let (mut game, mut h) = started();
        h.run(&mut game, 60);
        game.road.extend_to(4100.0 * 6.0, 1.0);
        let camera = h.camera();
        let widest = 2.4f32;
        let half_wide = f64::from(((camera.fov_y() / 2.0).tan() * widest).atan());
        let eye = camera.position();
        let player = game.player_position();
        let trailing = f64::from(Vec2::new(player.x - eye.x, player.z - eye.z).length());
        let pitch = f64::from((-camera.forward().y).asin());
        let height = f64::from(eye.y - config::GROUND_Y);
        let theta = f64::from(config::CURVE_HEADING_LIMIT_DEG.to_radians());
        let despawn = f64::from(config::DESPAWN_BEHIND);
        let mut checked = 0;
        for side in 0..2u64 {
            for (lot, _, b, model) in city_along(&game, 0..4000, side) {
                let near = lot as f64 * StreamingConfig::default().spawn_interval as f64;
                let (_, across) = game
                    .road
                    .locate(game.road.plane(b.transform.position), near);
                let fit = f64::from(b.transform.scale.x);
                let (half_along, half_out) =
                    (f64::from(model.half.x) * fit, f64::from(model.half.y) * fit);
                // Where along the road from the player it is as it despawns...
                let at = (across.abs() * theta.sin() - despawn) / theta.cos();
                // ...and the nearest of it to being in sight: its corner
                // nearest the road and furthest ahead, on the ground.
                let ahead = at + half_along + trailing;
                if ahead <= 0.0 {
                    checked += 1;
                    continue;
                }
                let depth = ahead * pitch.cos() + height * pitch.sin();
                let out = across.abs() - half_out;
                assert!(
                    out > depth * half_wide.tan(),
                    "{} {out:.1} out goes {at:.1} along the road from the player, in sight",
                    model.file
                );
                checked += 1;
            }
        }
        assert!(checked > 2000, "{checked} checked");
    }

    #[test]
    fn each_district_draws_on_its_own_buildings_in_every_colourway_on_level_ground() {
        use crate::city::District;
        let (mut game, _h) = started();
        game.road.extend_to(6100.0 * 6.0, 1.0);
        let mut models: HashMap<District, HashSet<&str>> = HashMap::new();
        let mut colourways: HashMap<District, HashSet<usize>> = HashMap::new();
        for side in 0..2u64 {
            for (lot, kind, b, model) in city_along(&game, 0..6000, side) {
                let picks: &[config::CityPicks] = match kind {
                    District::Downtown => &[config::DOWNTOWN_FRONT, config::DOWNTOWN_BACK],
                    District::City => &[config::CITY_BLOCKS],
                    District::Suburbs => &[config::SUBURB_HOUSES, config::SUBURB_TREES],
                    District::Industrial => &[config::INDUSTRY_FRONT, config::INDUSTRY_BACK],
                };
                let own = picks
                    .iter()
                    .flat_map(|p| p.iter())
                    .any(|(kit, file, _)| kit.dir == model.kit.dir && *file == model.file);
                let yard = kind == District::Industrial && !model.windows;
                assert!(own || yard, "{}/{} in {kind:?}", model.kit.dir, model.file);
                // On its district's level ground.
                let s = lot as f64 * f64::from(StreamingConfig::default().spawn_interval);
                let (_, across) = game.road.locate(game.road.plane(b.transform.position), s);
                let far = across.abs() + f64::from(model.half.y * b.transform.scale.x);
                let beyond = if crate::lanes::two_way(&game.road, s).is_some() {
                    f64::from(crate::lanes::far_centre())
                } else {
                    0.0
                };
                assert!(
                    far <= f64::from(kind.flat_half()) + beyond + 1e-3,
                    "{kind:?}: {} reaches {far:.1} out",
                    model.file
                );
                models.entry(kind).or_default().insert(model.file);
                // (The street trees' colourways are the fall's colours.)
                if model.kit.dir != config::TREES.dir {
                    colourways
                        .entry(kind)
                        .or_default()
                        .insert(b.prefab - model.first);
                }
            }
        }
        for kind in District::ALL {
            let seen = models.get(&kind).map_or(0, HashSet::len);
            assert!(seen >= 8, "{kind:?} drew only {seen} models");
            let schemes = colourways.get(&kind).map_or(0, HashSet::len);
            let all = if kind == District::Suburbs || kind == District::Industrial {
                4
            } else {
                3
            };
            assert_eq!(schemes, all, "{kind:?} in every colourway");
        }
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

    /// Which side of the road a building of lot `slot` standing at `at` is on:
    /// `true` for the left. From the road itself: once the road has wandered
    /// across the world, both of a lot's buildings can stand on either side of
    /// world `X = 0`.
    fn left_of_road(game: &CarRunner, h: &Headless, slot: i64, at: Vec3) -> bool {
        let interval = f64::from(h.scene().config().spawn_interval);
        let pose = game.road.pose(slot as f64 * interval);
        (game.road.plane(at) - pose.at).dot(pose.right()) < 0.0
    }

    #[test]
    fn the_far_city_hands_each_building_over_exactly_as_it_streams_in() {
        let (game, h) = started();
        hands_each_building_over_exactly(game, h);
    }

    #[test]
    fn the_far_city_hands_each_building_over_exactly_through_curves() {
        let (game, h) = started_late();
        hands_each_building_over_exactly(game, h);
    }

    /// Until a lot streams in, the far band draws its buildings; once it has,
    /// its entities do. They must be the same buildings in the same places, or
    /// the hand-over shows. Driven through a floating-origin rebase, which moves
    /// the world under both: band placements recorded before it are dropped,
    /// and those recorded after it must still line up.
    fn hands_each_building_over_exactly(mut game: CarRunner, mut h: Headless) {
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

            // Every building awaiting hand-over whose lot has now streamed in:
            // the streamed building of its lot standing nearest it.
            let edge = streamed_edge(&h);
            for far in awaiting.iter().filter(|far| far.slot <= edge) {
                let b = far.building;
                let (t, prefab, windows) = h
                    .world()
                    .query::<(
                        &TransformComponent,
                        &StreamSlot,
                        &BuildingVariant,
                        &WindowLight,
                    )>()
                    .iter()
                    .filter(|(_, (_, slot, _, _))| slot.0 == far.slot)
                    .map(|(_, (t, _, prefab, windows))| (t.transform, prefab.0, windows.0))
                    .min_by(|a, c| {
                        let gap = |t: &Transform| (t.position - b.transform.position).length();
                        gap(&a.0).total_cmp(&gap(&c.0))
                    })
                    .expect("the streamed building for a lot the band drew");
                assert!(
                    (t.position - b.transform.position).length() < 1e-3,
                    "lot {}: the band drew it at {}, the stream placed it at {}",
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

            // The band's buildings in the next lot with any to stream (the
            // next plot's first lot), at full height.
            let band = game.far_city(h.scene().config());
            let next = band.first().map(|far| far.slot);
            awaiting.extend(band.iter().filter(|far| Some(far.slot) == next));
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
        let (game, h) = started();
        no_building_appears_at_full_height(game, h);
    }

    #[test]
    fn no_building_ever_appears_at_full_height_on_a_curving_road() {
        let (game, h) = started_late();
        no_building_appears_at_full_height(game, h);
    }

    /// What made tall buildings pop in: one appearing out of nothing. Every
    /// building drawn, streamed or in the far band, must either have been drawn
    /// the frame before or come in barely risen, at the band's far end.
    fn no_building_appears_at_full_height(mut game: CarRunner, mut h: Headless) {
        let drawn = |game: &CarRunner, h: &Headless| {
            let mut buildings: Vec<((i64, bool), f32)> = h
                .world()
                .query::<(&TransformComponent, &StreamSlot, &BuildingVariant)>()
                .iter()
                .map(|(_, (t, slot, _))| {
                    let left = left_of_road(game, h, slot.0, t.transform.position);
                    ((slot.0, left), 1.0)
                })
                .collect();
            buildings.extend(game.far_city(h.scene().config()).iter().map(|far| {
                let t = far.building.transform;
                let left = left_of_road(game, h, far.slot, t.position);
                ((far.slot, left), t.scale.y)
            }));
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
        let band = game.far_city(config);
        let edge = streamed_edge(&h);
        // How far along the road ahead of the car (the band's own measure:
        // where the road bends, a building out beside it may lie further
        // along the world's axis).
        let interval = f64::from(config.spawn_interval);
        let ahead = |far: &FarBuilding| (far.slot as f64 * interval - game.s) as f32;

        // It starts at the first lot not yet streamed (or the first plot
        // past it), with no slot both streamed and in the band, and reaches
        // out to its reach, within a plot of it.
        let plot = 3.0 * config.spawn_interval;
        assert!(band
            .iter()
            .all(|far| far.slot > edge && far.slot >= game.next_lot));
        let first = band.first().map(|far| far.slot).expect("a band");
        assert!(first < game.next_lot + 3, "from the streamed edge: {first}");
        let furthest = band.iter().map(ahead).fold(0.0, f32::max);
        assert!(furthest <= config::FAR_CITY_AHEAD);
        assert!(furthest > config::FAR_CITY_AHEAD - plot - config.spawn_interval);

        // Full height near the edge; lower and lower over the last stretch
        // (a building's rise its height against its width, which a building
        // drawn smaller to fit its plot keeps).
        let risen =
            |far: &FarBuilding| far.building.transform.scale.y / far.building.transform.scale.x;
        for pair in band.windows(2) {
            assert!(risen(&pair[1]) <= risen(&pair[0]) + 1e-6);
        }
        for far in &band {
            let height = risen(far);
            if ahead(far) < config::FAR_CITY_AHEAD - config::FAR_CITY_RISE {
                assert!((height - 1.0).abs() < 1e-6, "full height at {}", ahead(far));
            }
        }
        let last = risen(band.last().expect("a band"));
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
        let near = game.far_city(half);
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
            .filter(|at| {
                far_fade(
                    player,
                    game.player_forward(),
                    *at,
                    config::TRAFFIC_BEAM_RANGE,
                ) > 0.0
            })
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
    #[test]
    fn in_the_exit_lane_where_its_ramp_leaves_the_player_takes_it_down_a_level() {
        // Drive on, keeping out of trouble; just before an exit's ramp
        // leaves, be in its lane. Traffic may be there: then try the next.
        // Each run begun faster than the slowest, so the ramp has a run to
        // slow even just after a crash.
        let (mut game, mut h) = start(CarRunner::new().with_start_speed(config::START_SPEEDS[2]));
        let mut pilot = Autopilot::new();
        let diverge = lanes::shape().diverge();
        let mut placed = None;
        let mut steps = 0;
        while game.road.taken().is_none() && steps < 60_000 {
            steps += 1;
            let next = game.road.crossings().next().copied();
            // An exit down: from the freeway, before it comes down itself.
            let down = |c: &Crossing| game.road.rise(c.s).abs() < 1e-6;
            if let Some(c) = next.filter(|c| game.state == GameState::Playing && down(c)) {
                let gap = c.s + diverge - game.s;
                if placed != Some(c.index) && (2.0..6.0).contains(&gap) {
                    placed = Some(c.index);
                    game.car.offset = CarRunner::lane_x(lanes::edge_lane(c.side));
                    game.car.heading = 0.0;
                    game.car.wheel = 0.0;
                }
            }
            if placed.is_some() && game.state == GameState::Playing {
                let input = h.input_mut();
                input.release_key(Key::Left);
                input.release_key(Key::Right);
            } else {
                take_the_wheel(&game, &mut h, &mut pilot);
            }
            let (was, at) = (game.road.taken(), game.player_position());
            h.run(&mut game, 1);
            if was.is_none() && game.road.taken().is_some() {
                // Taken where the player is, with no jump.
                let moved = (game.player_position() - at).length();
                assert!(moved < 1.0, "the car jumped {moved} taking the exit");
            }
            if game.state != GameState::Playing && game.road.taken().is_none() {
                placed = placed.filter(|_| false);
            }
        }
        let taken = game.road.taken().expect("the player took an exit");
        assert!(
            game.old_road.is_some(),
            "the road left is kept for its cars"
        );
        let speed = game.run_speed();
        // Down the ramp and onto the level below, slowed.
        while game.s < taken.s + taken.length + 20.0 && game.state == GameState::Playing {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
        }
        assert_eq!(game.state, GameState::Playing, "it drove down the ramp");
        let down = lanes::crossing_y() - config::GUARDRAIL_DECK_Y;
        assert!((game.road.rise(game.s) - down).abs() < 1e-4);
        let y = game.player_position().y;
        assert!(
            (y - (config::PLAYER_Y + down)).abs() < 1e-3,
            "on the road down there"
        );
        assert!(game.run_speed() < speed, "the ramp slowed the run");
    }

    #[test]
    fn begun_on_the_ground_the_road_is_two_way_with_oncoming_traffic_and_median_lamps() {
        let down = lanes::crossing_y() - config::GUARDRAIL_DECK_Y;
        two_way_road_has_oncoming_traffic_and_median_lamps(1, down);
    }

    #[test]
    fn the_traffic_coming_the_other_way_leaves_by_the_mirrored_exits() {
        // On a two-way road, the cars beyond the median keep out of their
        // carriageway's edge lane where it is gone, the mirror of the road's
        // own, and those in it take the mirrored exit off down its ramp.
        for level in [2, 1] {
            let (mut game, mut h) = start(CarRunner::new().with_level(level, true));
            let mut pilot = Autopilot::new();
            let mut took = 0;
            // On past interchanges with an entrance (whose mirror is their
            // exit), until someone has taken one, three at the most.
            let mut passed: Vec<u64> = Vec::new();
            let mut past = false;
            for _ in 0..60 * 900 {
                for c in game.road.crossings() {
                    if c.kind.has_entrance() && game.s > c.s + 100.0 && !passed.contains(&c.index) {
                        passed.push(c.index);
                    }
                }
                past = !passed.is_empty();
                if (past && took > 0) || passed.len() >= 3 {
                    break;
                }
                take_the_wheel(&game, &mut h, &mut pilot);
                h.run(&mut game, 1);
                for (_, oncoming) in h.world().query::<&Oncoming>().iter() {
                    let d = &oncoming.driver;
                    if lanes::narrow_side(&game.road, d.s).is_some() {
                        assert_ne!(
                            d.lane,
                            config::LANES - 1,
                            "level {level}: coming the other way in a lane gone at {}",
                            d.s
                        );
                    }
                }
                took = took.max(
                    h.world()
                        .query::<&RampRider>()
                        .iter()
                        .filter(|(_, r)| r.mirrored)
                        .count(),
                );
                if game.road.taken().is_some() {
                    break;
                }
            }
            assert!(past, "level {level}: never got past an entrance");
            assert!(took > 0, "level {level}: no one took a mirrored exit");
        }
    }

    #[test]
    fn begun_on_a_two_way_freeway_it_has_oncoming_traffic_and_median_lamps_up_there_too() {
        two_way_road_has_oncoming_traffic_and_median_lamps(2, 0.0);
    }

    /// Begun on a two-way road on `level`, `rise` from the freeway's level:
    /// the traffic beyond the median comes the other way, on the other
    /// carriageway, and the lamps in the median carry one arm over each.
    fn two_way_road_has_oncoming_traffic_and_median_lamps(level: u8, rise: f32) {
        let (mut game, mut h) = start(CarRunner::new().with_level(level, true));
        assert!(
            (game.road.rise(game.s) - rise).abs() < 1e-6,
            "on level {level}"
        );
        assert!(game.road.two_way(game.s).is_some());
        let mut pilot = Autopilot::new();
        let mut seen: Vec<(Entity, f64)> = Vec::new();
        for _ in 0..900 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            for (entity, (t, oncoming)) in
                h.world().query::<(&TransformComponent, &Oncoming)>().iter()
            {
                let s = oncoming.driver.s;
                // On the other carriageway, facing back down the road.
                let (at, offset) = game.road.locate(game.road.plane(t.transform.position), s);
                assert!((at - s).abs() < 0.5);
                let median = game.road.two_way(s).expect("two-way here");
                let centre = median.sign() * f64::from(lanes::far_centre());
                assert!(
                    (offset - centre).abs() < 6.0,
                    "off its carriageway at {offset}"
                );
                let facing = turn_between(
                    yaw(t.transform.rotation),
                    game.road.heading(s) + std::f64::consts::PI,
                );
                assert!(facing.abs() < 0.5, "turned {facing} from facing back");
                if let Some(seen) = seen.iter_mut().find(|(e, _)| *e == entity) {
                    assert!(s <= seen.1 + 1e-9, "driving the other way");
                    seen.1 = s;
                } else {
                    seen.push((entity, s));
                }
            }
        }
        assert!(seen.len() > 5, "oncoming traffic came: {}", seen.len());
        // Every median pole carries two lamps, turned apart, one over each
        // carriageway.
        let median = game.road.two_way(game.s).expect("two-way");
        let poles: Vec<Transform> = h
            .world()
            .query::<(&TransformComponent, &StreetlightTag)>()
            .iter()
            .map(|(_, (t, _))| t.transform)
            .filter(|t| {
                let plane = game.road.plane(t.position);
                let (_, offset) = game.road.locate(plane, game.s);
                (offset - median.sign() * f64::from(lanes::median_x())).abs() < 0.1
            })
            .collect();
        assert!(!poles.is_empty(), "lamps stand in the median");
        assert_eq!(poles.len() % 2, 0);
        for pole in &poles {
            let twin = poles.iter().any(|other| {
                (other.position - pole.position).length() < 1e-3
                    && turn_between(
                        yaw(other.rotation),
                        yaw(pole.rotation) + std::f64::consts::PI,
                    )
                    .abs()
                        < 1e-3
            });
            assert!(twin, "a median pole with one arm");
        }
    }

    /// Every exit `--ramp` begins at: the level, whether the road is two-way,
    /// the side its ramp is on, the kind of road it is asked to lead onto,
    /// and the kind of interchange it is.
    fn ramp_starts() -> [(
        u8,
        bool,
        crate::road::Side,
        Option<crate::road::Kind>,
        crate::road::Kind,
    ); 10] {
        use crate::road::{Kind, Side};
        let start = |level, two_way, side, kind| (level, two_way, side, Some(kind), kind);
        [
            start(2, false, Side::Right, Kind::Below),
            start(2, false, Side::Right, Kind::BelowExit),
            start(2, false, Side::Left, Kind::BelowExit),
            start(2, true, Side::Right, Kind::Below),
            start(2, true, Side::Right, Kind::BelowExit),
            start(1, false, Side::Right, Kind::Above),
            start(1, false, Side::Right, Kind::AboveExit),
            start(1, false, Side::Left, Kind::AboveExit),
            start(1, true, Side::Right, Kind::Above),
            start(1, true, Side::Right, Kind::AboveExit),
        ]
    }

    #[test]
    fn a_road_on_the_ground_splits_and_the_car_rises_with_it_or_leaves_by_the_right() {
        for two_way in [true, false] {
            let game = CarRunner::new().at_ascent(two_way);
            let ascent = *game
                .road
                .crossings()
                .find(|c| c.kind == crate::road::Kind::Ascent)
                .expect("an ascent ahead");
            let down = lanes::crossing_y() - config::GUARDRAIL_DECK_Y;
            // Staying in the middle, up to the freeway with the road.
            let (mut game, mut h) = start(game);
            assert!(
                (game.road.rise(game.s) - down).abs() < 1e-6,
                "begun on the ground"
            );
            let mut pilot = Autopilot::new();
            for _ in 0..60 * 120 {
                if game.s > ascent.s + 150.0 {
                    break;
                }
                take_the_wheel(&game, &mut h, &mut pilot);
                h.run(&mut game, 1);
            }
            assert!(game.s > ascent.s + 150.0, "never got up");
            assert!(game.road.taken().is_none());
            assert!(game.road.rise(game.s).abs() < 1e-4, "up on the freeway");
            assert!((game.player_position().y - config::PLAYER_Y).abs() < 1e-3);
            // In the right lane, hands off, off onto the road it crosses, on
            // the ground still.
            let (mut game, mut h) = start(CarRunner::new().at_ascent(two_way));
            game.car.offset = CarRunner::lane_x(config::LANES - 1);
            clear_traffic(&game, &h);
            for _ in 0..60 * 60 {
                if game
                    .road
                    .taken()
                    .is_some_and(|t| game.s > t.s + t.length + 20.0)
                {
                    break;
                }
                h.input_mut().release_key(Key::Left);
                h.run(&mut game, 1);
                assert_eq!(game.state, GameState::Playing, "{two_way}: crashed");
            }
            assert!(game.road.taken().is_some(), "{two_way}: took it");
            assert!(
                (game.road.rise(game.s) - down).abs() < 1e-4,
                "on the ground"
            );
        }
    }

    #[test]
    fn the_freeway_comes_down_to_the_ground_and_the_car_with_it() {
        for two_way in [false, true] {
            let (mut game, mut h) = start(CarRunner::new().at_descent(two_way));
            let descent = *game
                .road
                .crossings()
                .find(|c| c.kind == crate::road::Kind::Descent)
                .expect("a descent ahead");
            assert!(
                game.road.rise(game.s).abs() < 1e-6,
                "begun up on the freeway"
            );
            let mut pilot = Autopilot::new();
            for _ in 0..60 * 120 {
                if game.s > descent.s + 150.0 {
                    break;
                }
                take_the_wheel(&game, &mut h, &mut pilot);
                h.run(&mut game, 1);
            }
            assert!(game.s > descent.s + 150.0, "never got down");
            let down = lanes::crossing_y() - config::GUARDRAIL_DECK_Y;
            assert!(
                (game.road.rise(game.s) - down).abs() < 1e-4,
                "down on the ground"
            );
            assert!(
                (game.player_position().y - (config::PLAYER_Y + down)).abs() < 1e-3,
                "and the car on it"
            );
        }
    }

    #[test]
    fn begun_at_a_ramp_hands_off_the_car_takes_it() {
        for (level, two_way, side, onto, kind) in ramp_starts() {
            let game = CarRunner::new().at_ramp(level, two_way, side, onto);
            let exit = *game.road.crossings().next().expect("an exit ahead");
            assert_eq!((exit.side, exit.kind), (side, kind));
            // A few seconds short of its exit-only lane, in its lane.
            let lane = lanes::edge_lane(side);
            let lead = f64::from(config::EXIT_ONLY + config::RAMP_START_LEAD);
            assert!((game.s - (exit.s + lanes::shape().diverge() - lead)).abs() < 1e-9);
            assert_eq!(game.car.offset, CarRunner::lane_x(lane));
            let (mut game, mut h) = start(game);
            assert!(
                h.world()
                    .query::<&Driver>()
                    .iter()
                    .all(|(_, d)| (d.s - game.s).abs() > f64::from(config::CLEAR_AHEAD)),
                "no traffic where the car begins"
            );
            // Hands off, the lane takes it off along the ramp.
            let mut frames = 0;
            while game.road.taken().is_none() && game.state == GameState::Playing && frames < 3000 {
                h.run(&mut game, 1);
                frames += 1;
            }
            assert_eq!(
                game.state,
                GameState::Playing,
                "level {level} {side:?}: crashed"
            );
            let taken = game.road.taken().expect("it took the exit");
            assert_eq!(taken.side, side);
        }
    }

    #[test]
    fn a_replay_in_a_ramps_turn_begins_in_its_lane_at_the_start_speed() {
        use crate::road::Side;
        for speed in [config::SPEED, config::SPEED_MAX] {
            let game = CarRunner::new()
                .at_ramp(1, true, Side::Right, None)
                .with_start_speed(speed);
            let (mut game, mut h) = start(game);
            // Hands off, into the ramp's turn.
            while game.state == GameState::Playing
                && game.road.taken().is_none_or(|t| game.s < t.s + 70.0)
            {
                h.run(&mut game, 1);
            }
            assert_eq!(game.state, GameState::Playing, "{speed}: crashed taking it");
            // As though it had crashed there, turned into the inner rail.
            game.car.offset = 1.4;
            game.car.heading = -0.3;
            game.state = GameState::GameOver;
            h.input_mut().press_key(Key::Space);
            h.run(&mut game, 1);
            h.input_mut().release_key(Key::Space);
            assert_eq!(game.state, GameState::Playing);
            let lane = CarRunner::lane_x(lanes::edge_lane(Side::Right));
            assert!(
                (game.car.offset - lane).abs() < 0.1,
                "{speed}: at {}",
                game.car.offset
            );
            assert!(
                game.slowing.is_none(),
                "{speed}: still slowing for the last run's ramp"
            );
            assert!(
                game.run_speed() <= speed + 0.1,
                "{speed}: replayed at {}",
                game.run_speed()
            );
            // And it drives on, the traffic kept out of its way: what this
            // tests is where the replay begins, not the cars on the road.
            for _ in 0..240 {
                clear_traffic(&game, &h);
                h.run(&mut game, 1);
            }
            assert_eq!(game.state, GameState::Playing, "{speed}: crashed again");
        }
    }

    #[test]
    fn even_at_top_speed_the_car_slows_for_a_ramp_and_takes_it() {
        for (level, two_way, side, onto, _) in ramp_starts() {
            let game = CarRunner::new()
                .at_ramp(level, two_way, side, onto)
                .with_start_speed(config::SPEED_MAX);
            let (mut game, mut h) = start(game);
            let mut fastest_on_it = 0.0f32;
            loop {
                h.run(&mut game, 1);
                assert_eq!(
                    game.state,
                    GameState::Playing,
                    "level {level} {side:?}: crashed"
                );
                let Some(t) = game.road.taken() else {
                    continue;
                };
                let along = game.s - t.s;
                if along > t.length + 20.0 {
                    break;
                }
                // Slowed to what the turn allows by the time it is in it.
                if along > lanes::shape().nose + 10.0 && along < t.length {
                    fastest_on_it = fastest_on_it.max(game.current_speed());
                }
            }
            assert!(
                fastest_on_it <= ramp_limit() + 1e-3,
                "level {level} {side:?}: {fastest_on_it} on the ramp"
            );
            // Off it, nothing holds it back.
            for _ in 0..120 {
                h.run(&mut game, 1);
            }
            assert!(
                game.ramp_cap.is_infinite(),
                "level {level} {side:?}: still braking"
            );
        }
    }

    #[test]
    fn taking_an_exit_the_camera_turns_with_the_car_and_the_ramp_stays_drawn() {
        for (level, two_way, side, onto, _) in ramp_starts() {
            let (mut game, mut h) = start(CarRunner::new().at_ramp(level, two_way, side, onto));
            let exit = *game.road.crossings().next().expect("an exit ahead");
            let mut last = game.camera_heading();
            let mut after = 0;
            while after < 60 && game.state == GameState::Playing {
                let was = game.road.taken().is_some();
                h.run(&mut game, 1);
                let heading = game.camera_heading();
                // It turns as the car does, never at a stroke.
                assert!(
                    (heading - last).abs() < 0.03,
                    "level {level} {side:?}: the camera turned {} in a frame",
                    heading - last
                );
                last = heading;
                if game.road.taken().is_some() {
                    // The ramp as it was drawn stays until the road taken's
                    // lots have streamed in over where the car is: none of it
                    // goes missing meanwhile.
                    let kept = game.live.iter().any(|lot| {
                        lot.extras.iter().flatten().any(|extra| {
                            extra.crossing == exit.index && extra.piece == Piece::Ramp(Ramp::Exit)
                        })
                    });
                    let interval = f64::from(h.scene().config().spawn_interval);
                    let streamed = game.next_lot > (game.s / interval).ceil() as i64;
                    assert!(kept || streamed, "level {level} {side:?}: the ramp went");
                    if !was {
                        assert!(kept, "level {level} {side:?}: the ramp went at once");
                    }
                    // And once they have, it goes.
                    if streamed && after > 0 {
                        assert!(!kept, "level {level} {side:?}: the ramp drawn twice");
                    }
                    after += 1;
                }
            }
            assert_eq!(game.state, GameState::Playing);
            assert!(
                game.road.taken().is_some(),
                "level {level} {side:?}: not taken"
            );
        }
    }

    #[test]
    fn begun_on_a_one_way_road_on_the_ground_nothing_comes_the_other_way() {
        let (mut game, mut h) = start(CarRunner::new().with_level(1, false));
        let down = lanes::crossing_y() - config::GUARDRAIL_DECK_Y;
        assert!((game.road.rise(game.s) - down).abs() < 1e-6, "a level down");
        assert_eq!(game.road.two_way(game.s), None);
        let mut pilot = Autopilot::new();
        for _ in 0..900 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            assert_eq!(h.world().query::<&Oncoming>().iter().count(), 0);
        }
        // Walls along both edges, lamps along both, none in a median.
        let mut sides = [false; 2];
        for (_, (t, _)) in h.world().query::<(&TransformComponent, &WallTag)>().iter() {
            let (s, across) = game
                .road
                .locate(game.road.plane(t.transform.position), game.s);
            if lanes::narrow_side(&game.road, s).is_some()
                || game.road.crossing_near(s, 300.0).is_some()
            {
                continue;
            }
            assert!(
                (across.abs() - f64::from(config::WALL_X)).abs() < 0.05,
                "a wall {across} out"
            );
            sides[usize::from(across > 0.0)] = true;
        }
        assert_eq!(sides, [true; 2], "walls both sides");
        for (_, (t, _)) in h
            .world()
            .query::<(&TransformComponent, &StreetlightTag)>()
            .iter()
        {
            let (_, across) = game
                .road
                .locate(game.road.plane(t.transform.position), game.s);
            assert!(
                (across.abs() - f64::from(config::STREETLIGHT_X)).abs() < 0.05,
                "a lamp {across} out"
            );
        }
    }

    #[test]
    fn the_ground_is_laid_on_every_road_and_walls_line_the_one_on_the_ground() {
        for level in [2, 1] {
            let (mut game, mut h) = start(CarRunner::new().with_level(level, true));
            h.run(&mut game, 60);
            assert!(
                game.terrain.len() > 10,
                "level {level}: {} chunks of ground",
                game.terrain.len()
            );
            assert!(game.ground_mesh.is_some(), "and the flat ground under it");
            let walls = h.world().query::<&WallTag>().iter().count();
            if level == 1 {
                assert!(walls > 20, "walls along the road on the ground: {walls}");
            } else {
                assert_eq!(walls, 0, "none along the freeway");
            }
        }
    }

    #[test]
    fn along_two_lanes_the_wall_buildings_and_lamps_come_in() {
        // Its first interchange an exit up, with no entrance back.
        let mut game = CarRunner::new().with_level(1, true);
        game.road = game
            .road
            .clone()
            .with_first_kind(crate::road::Kind::AboveExit);
        let (mut game, mut h) = start(game);
        let interval = f64::from(h.scene().config().spawn_interval);
        let mut pilot = Autopilot::new();
        // Drive until a lot of the stretch of two lanes has streamed in.
        let mut seen = false;
        for _ in 0..20_000 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            let walls: Vec<(f64, f64)> = h
                .world()
                .query::<(&TransformComponent, &WallTag)>()
                .iter()
                .map(|(_, (t, _))| {
                    game.road
                        .locate(game.road.plane(t.transform.position), game.s)
                })
                .collect();
            for (s, across) in walls {
                if across > 0.0
                    && lanes::narrow_side(&game.road, s) == Some(crate::road::Side::Right)
                {
                    seen = true;
                    let want = f64::from(config::WALL_X - config::LANE_WIDTH);
                    assert!(
                        (across - want).abs() < 0.05,
                        "a wall {across} out, not {want}"
                    );
                    // The front row of the plot beside it comes in by the lane
                    // too.
                    let lot = (s / interval).round() as i64;
                    let nearest = (lot - 2..=lot)
                        .flat_map(|l| roadside(l, 1, &game.road, interval as f32, &game.city))
                        .map(|b| near_face(&game, &b, s))
                        .fold(f64::INFINITY, f64::min);
                    if nearest.is_finite() {
                        let most = config::CITY_FRONT_NEAR + config::CITY_JITTER + 1.0
                            - config::LANE_WIDTH;
                        assert!(nearest < f64::from(most) + 0.05, "{nearest} out");
                    }
                }
            }
            for (_, (t, _)) in h
                .world()
                .query::<(&TransformComponent, &StreetlightTag)>()
                .iter()
            {
                let (s, across) = game
                    .road
                    .locate(game.road.plane(t.transform.position), game.s);
                if lanes::narrow_side(&game.road, s) == Some(crate::road::Side::Right) {
                    assert!(across < 0.0, "a lamp on the narrow side at {across}");
                }
            }
            if seen && game.s > 3000.0 {
                break;
            }
        }
        assert!(seen, "a stretch of two lanes streamed in");
    }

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
            let was = game.state;
            h.run(&mut game, 1);
            let now = beams(&game, &h);
            // A replay puts the car back on the road and the camera straight
            // behind it at a stroke, and every light's fade with them.
            if was == GameState::GameOver {
                last = now;
                continue;
            }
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
    /// How far the road's frame, which the game's crash test works in, can
    /// put a car's corner from where the world has it, bending through a curve
    /// (see [`Footprint`]): what the world-space checks below allow for.
    const FRAME_SLACK: f32 = 0.02;

    /// A car's footprint in the world, from its transform: centred where it
    /// stands, turned with its rotation, grown by `margin` all round.
    /// Independent of the game's own crash test, which works in the road's
    /// frame.
    fn world_footprint(t: &Transform, half: Vec2, margin: f32) -> Footprint {
        let ahead = t.rotation * Vec3::NEG_Z;
        Footprint {
            centre: Vec2::new(t.position.x, t.position.z),
            half: half + Vec2::splat(margin),
            heading: ahead.x.atan2(-ahead.z),
        }
    }

    /// Every traffic car's footprint in the world ([`world_footprint`]), grown
    /// by `margin`: [`FRAME_SLACK`] to ask whether a car could be touching,
    /// minus it to ask whether one surely is.
    fn traffic_footprints(game: &CarRunner, h: &Headless, margin: f32) -> Vec<Footprint> {
        h.world()
            .query::<(&TransformComponent, &TrafficVariant)>()
            .iter()
            .filter_map(|(_, (t, variant))| {
                let half = pick_model(&game.traffic_cars, variant.0)?.footprint;
                Some(world_footprint(&t.transform, half, margin))
            })
            .collect()
    }

    /// [`traffic_footprints`] of the traffic cars still driving: not in a
    /// crash.
    fn driving_footprints(game: &CarRunner, h: &Headless, margin: f32) -> Vec<Footprint> {
        h.world()
            .query::<(&TransformComponent, &TrafficVariant, &Driver)>()
            .iter()
            .filter(|(_, (_, _, driver))| !driver.wrecked)
            .map(|(_, (t, variant, _))| {
                world_footprint(&t.transform, game.traffic_cars[variant.0].footprint, margin)
            })
            .collect()
    }

    /// The player's footprint in the world, from its transform.
    fn player_footprint_in_world(game: &CarRunner, h: &Headless) -> Footprint {
        let player = game.player.expect("the player spawned in init");
        let t = h
            .world()
            .get::<&TransformComponent>(player)
            .expect("the player has a transform")
            .transform;
        // Exactly the car's size here: the margin goes on the traffic's side.
        world_footprint(&t, game.player_car.footprint, 0.0)
    }

    /// Whether the player's car is within `by` of a guardrail: its body that
    /// near as far across the road as the rail lets it reach.
    fn near_a_rail(game: &CarRunner, by: f32) -> bool {
        let half = game.player_car.footprint;
        let (sin, cos) = game.car.heading.sin_cos();
        let reach = half.x * cos + half.y * sin.abs();
        game.car.offset.abs() + reach
            >= config::GUARDRAIL_X - config::GUARDRAIL_POST_HALF - by - 1e-3
    }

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
            let footprints = traffic_footprints(game, h, -FRAME_SLACK);
            if game.state == GameState::Playing {
                let player = player_footprint_in_world(game, h);
                assert!(
                    footprints.iter().all(|car| !car.overlaps(&player)),
                    "a traffic car moved into the player"
                );
            } else if was == GameState::Playing {
                crashes += 1;
            }
            was = game.state;
            // The cars in a crash are the wreck's to keep apart: a tipped
            // car's transform is not over its centre, and one in the air passes
            // over the others.
            let driving = driving_footprints(game, h, -FRAME_SLACK);
            for (i, a) in driving.iter().enumerate() {
                for b in &driving[i + 1..] {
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
            // Traffic drives on through a crash too.
            if !matches!(game.state, GameState::Playing | GameState::Crashing) {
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
        // The police car's roof bar is its red, blue and white lamps, which
        // flash only in a chase: none of them is a corner lamp, and no other
        // car has one.
        assert_eq!(
            config::TRAFFIC_CAR_ASSETS[config::POLICE_CAR],
            "police_car.glb"
        );
        for (i, car) in game.traffic_cars.iter().enumerate() {
            let beacons: HashSet<Beacon> = car
                .parts
                .iter()
                .filter_map(|p| match p.glow {
                    Glow::Beacon(lamp) => Some(lamp),
                    _ => None,
                })
                .collect();
            if i == config::POLICE_CAR {
                let all = [Beacon::Red, Beacon::Blue, Beacon::White];
                assert_eq!(beacons, HashSet::from(all), "the roof bar");
                assert!(car
                    .parts
                    .iter()
                    .all(|p| !matches!(p.glow, Glow::Beacon(_)) || p.corner.is_none()));
            } else if i == config::AMBULANCE_CAR {
                // The ambulance's roof lamps, red and white, which flash always.
                let all = [Beacon::Red, Beacon::White];
                assert_eq!(beacons, HashSet::from(all), "the ambulance's lamps");
            } else {
                assert!(beacons.is_empty(), "car {i}");
            }
        }
    }

    #[test]
    fn every_long_vehicle_has_its_headlamps_at_the_front_and_its_lamps_at_its_corners() {
        // Built at their own lengths, the buses and trucks have two headlamps
        // at the front (`-Z`) and tail lights at the back, split by side so
        // their blinkers flash.
        let (game, _h) = started();
        let long = &game.traffic_cars[config::FIRST_LONG_VEHICLE..];
        assert_eq!(long.len(), config::LONG_VEHICLE_ASSETS.len());
        for (name, car) in config::LONG_VEHICLE_ASSETS.iter().zip(long) {
            let half = car.footprint.y;
            let [left, right] = car.headlamps[..] else {
                panic!("{name} has {} headlamps, not two", car.headlamps.len());
            };
            assert!(left.x < 0.0 && right.x > 0.0, "{name}: {left} and {right}");
            for lamp in [left, right] {
                assert!(lamp.z < -half * 0.8, "{name}: lamp {lamp} is at the front");
            }
            for side in [Side::Left, Side::Right] {
                let corner = |glow: Glow| {
                    car.parts
                        .iter()
                        .any(|p| p.corner == Some(side) && p.glow == glow)
                };
                assert!(
                    corner(Glow::Headlamp) && corner(Glow::TailLight),
                    "{name} has a front and a rear lamp on its {side:?} side"
                );
            }
        }
    }

    #[test]
    fn a_painted_car_comes_in_each_of_its_colours_and_the_police_car_and_taxi_in_their_own() {
        let (game, _h) = started();
        for ((name, car), paint) in config::TRAFFIC_CAR_ASSETS
            .iter()
            .zip(&game.traffic_cars)
            .zip(config::TRAFFIC_CAR_PAINTS)
        {
            let painted: Vec<_> = car
                .parts
                .iter()
                .filter_map(|part| part.paints.map(|paints| (part, paints)))
                .collect();
            let Some(paint) = paint else {
                assert!(painted.is_empty(), "{name} keeps its own colour");
                continue;
            };
            assert!(
                !painted.is_empty(),
                "{name}'s {} bodywork is painted",
                paint.material
            );
            for (part, paints) in painted {
                let meshes: HashSet<_> = paints.iter().chain([&part.mesh]).collect();
                assert_eq!(
                    meshes.len(),
                    config::PAINTS + 1,
                    "{name}: a mesh per colour"
                );
                for (i, mesh) in paints.iter().enumerate() {
                    assert_eq!(part.mesh_in(i), *mesh, "{name}: colour {i}");
                }
                assert_eq!(part.glow, Glow::None, "{name}: no lamp is painted");
            }
            // Every other part is drawn as it is, whatever the colour.
            for part in car.parts.iter().filter(|part| part.paints.is_none()) {
                assert!((0..config::PAINTS).all(|i| part.mesh_in(i) == part.mesh));
            }
            for (i, a) in paint.colors.iter().enumerate() {
                for b in &paint.colors[i + 1..] {
                    assert_ne!(a, b, "{name}: five different colours");
                }
            }
        }
        for own in ["police_car.glb", "taxi.glb"] {
            let i = config::TRAFFIC_CAR_ASSETS
                .iter()
                .position(|name| *name == own)
                .expect(own);
            assert!(config::TRAFFIC_CAR_PAINTS[i].is_none(), "{own}");
        }
        assert!(
            game.player_car
                .parts
                .iter()
                .all(|part| part.paints.is_none()),
            "the player's car keeps its colour"
        );
    }

    #[test]
    fn each_traffic_car_is_drawn_in_its_own_paint() {
        let mut colours = HashSet::new();
        let mut seen = 0;
        drive_with(3600, |game, h| {
            let drawn: HashSet<MeshHandle> = h.renderer().draws()[seen..]
                .iter()
                .map(|d| d.mesh)
                .collect();
            seen = h.renderer().draw_count();
            let mut cars = h.world().query::<(&TrafficVariant, &CarPaint)>();
            for (_, (variant, paint)) in cars.iter() {
                assert!(paint.0 < config::PAINTS, "paint {}", paint.0);
                // Only the painted cars: not the police car or the taxi, nor
                // the rival, the ambulance or a long vehicle.
                if !matches!(config::TRAFFIC_CAR_PAINTS.get(variant.0), Some(Some(_))) {
                    continue;
                }
                colours.insert((variant.0, paint.0));
                for part in game.traffic_cars[variant.0].parts.iter() {
                    if part.paints.is_some() {
                        assert!(
                            drawn.contains(&part.mesh_in(paint.0)),
                            "a car's bodywork is drawn in its paint"
                        );
                    }
                }
            }
            // Bodywork is never drawn in the model's own material colour, only
            // in a paint (the first of which is that colour).
            for part in game.traffic_cars.iter().flat_map(|car| &car.parts) {
                if part.paints.is_some() {
                    assert!(!drawn.contains(&part.mesh), "bodywork drawn unpainted");
                }
            }
        });
        let painted = config::TRAFFIC_CAR_PAINTS
            .iter()
            .filter(|paint| paint.is_some())
            .count();
        assert!(
            colours.len() >= painted * 3,
            "a minute's drive shows {} model and colour pairs: {colours:?}",
            colours.len()
        );
    }

    #[test]
    fn the_cars_paint_and_glass_are_clear_coated_and_nothing_else_is() {
        let (mut game, mut h) = started();
        for (name, car) in config::TRAFFIC_CAR_ASSETS.iter().zip(&game.traffic_cars) {
            let coats: Vec<f32> = car.parts.iter().map(|part| part.clearcoat).collect();
            assert!(
                coats.contains(&config::PAINT_CLEARCOAT),
                "{name}'s paint is coated"
            );
            assert!(
                coats.contains(&config::GLASS_CLEARCOAT),
                "{name}'s glass is coated"
            );
            for part in &car.parts {
                if part.paints.is_some() {
                    assert_eq!(part.clearcoat, config::PAINT_CLEARCOAT, "{name}'s paint");
                }
                if part.glow != Glow::None {
                    assert_eq!(part.clearcoat, 0.0, "{name}'s lamps stay matt");
                }
            }
        }
        // The player's car in every paint: its body coated (paint, stripes,
        // glass and trim, all one texture); its wheels and lamps not.
        for car in std::iter::once(&game.player_car).chain(&game.player_paints) {
            let coated: Vec<&crate::assets::ModelPart> =
                car.parts.iter().filter(|p| p.clearcoat > 0.0).collect();
            assert_eq!(coated.len(), 1, "the body alone");
            assert_eq!(coated[0].clearcoat, config::PAINT_CLEARCOAT);
            assert!(coated[0].texture.is_some() && coated[0].glow == Glow::None);
        }
        let others = game
            .buildings
            .iter()
            .chain(&game.walls)
            .chain(game.sign.as_ref());
        for model in others {
            assert!(model.parts.iter().all(|part| part.clearcoat == 0.0));
        }

        // Drawn so: each draw of a car's part carries the part's coat, the
        // player's car's too.
        let coat_of: HashMap<MeshHandle, f32> = game
            .traffic_cars
            .iter()
            .flat_map(|car| &car.parts)
            .flat_map(|part| (0..config::PAINTS).map(|i| (part.mesh_in(i), part.clearcoat)))
            .chain(
                game.player_paints
                    .iter()
                    .flat_map(|car| &car.parts)
                    .map(|part| (part.mesh, part.clearcoat)),
            )
            .collect();
        let body: HashSet<MeshHandle> = game
            .player_paints
            .iter()
            .flat_map(|car| &car.parts)
            .filter(|p| p.clearcoat > 0.0)
            .map(|p| p.mesh)
            .collect();
        let draws = next_frame_draws(&mut game, &mut h);
        let mut drawn = HashSet::new();
        for draw in &draws {
            if let Some(coat) = coat_of.get(&draw.mesh) {
                assert_eq!(draw.material.clearcoat, *coat);
                drawn.insert(coat.to_bits());
            }
        }
        assert!(
            draws
                .iter()
                .any(|d| body.contains(&d.mesh) && d.material.clearcoat == config::PAINT_CLEARCOAT),
            "the player's car is drawn coated"
        );
        assert!(
            drawn.contains(&config::PAINT_CLEARCOAT.to_bits())
                && drawn.contains(&config::GLASS_CLEARCOAT.to_bits()),
            "the traffic on the road is drawn coated"
        );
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
        assert_eq!(game.s, 0.0, "the world does not scroll while frozen");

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
        // ...and accelerating flat out on top of it is the fastest a car goes.
        game.boost = 1.0;
        let fastest = game.current_speed();
        assert_eq!(fastest, config::SPEED_MAX * config::BOOST_MAX);

        let per_step = fastest * stickshift_core::FIXED_DT;
        let shortest = game
            .traffic_cars
            .iter()
            .map(|car| car.footprint.y)
            .fold(f32::INFINITY, f32::min);
        let window = game.player_car.footprint.y + shortest;
        assert!(
            per_step < window,
            "at its fastest the car moves {per_step} per step, which must stay under \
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
            if playing && game.state == GameState::Crashing {
                // The crash starts from where the car was before the step that
                // touched: within one step's travel of what it hit.
                crashes += 1;
                let travel = game.current_speed() * stickshift_core::FIXED_DT;
                let player = player_footprint_in_world(&game, &h);
                let touching = traffic_footprints(&game, &h, FRAME_SLACK + travel)
                    .iter()
                    .any(|car| car.overlaps(&player));
                assert!(
                    touching || near_a_rail(&game, travel),
                    "the run ended at step {step} (at {:.1}, speed {:.1}, {rebases} rebases \
                     so far) with no car touching the player and the car off the rails",
                    game.s,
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
    fn a_long_drive_keeps_the_world_near_the_origin_across_the_road_too() {
        // The road winds up to 60 degrees either side of the streaming axis, so
        // over a long session it can wander thousands of units across it. The
        // floating-origin rebase must pull the world back that way too: far
        // out, each draw's f32 matrix loses enough to move objects' depths by
        // tenths of a unit, and close surfaces draw through each other. Seed 7,
        // at top speed, wanders well past the threshold across the road within
        // the minute.
        let threshold = StreamingConfig::default().rebase_threshold;
        let fastest = config::START_SPEEDS[config::START_SPEEDS.len() - 1];
        let (mut game, mut h) = start(CarRunner::new().with_seed(7).with_start_speed(fastest));
        let mut pilot = Autopilot::new();
        let (mut wandered, mut across_rebases) = (0.0f64, 0u32);
        let reach = threshold + config::SPEED_MAX * 2.0 * stickshift_core::FIXED_DT;
        for frame in 0..60 * 60u32 {
            if game.state == GameState::GameOver {
                h.input_mut().press_key(Key::Space);
                h.run(&mut game, 1);
                h.input_mut().release_key(Key::Space);
                continue;
            }
            if game.state == GameState::Playing {
                // The traffic kept out of the way, so the drive gets on: what
                // this tests is how far the road takes it across.
                clear_traffic(&game, &h);
                take_the_wheel(&game, &mut h, &mut pilot);
                if (frame / 600) % 2 == 0 {
                    h.input_mut().press_key(Key::Up);
                } else {
                    h.input_mut().release_key(Key::Up);
                }
            }
            let was = game.player_position();
            let before = h.camera().position() - was;
            h.run(&mut game, 1);
            let at = game.player_position();
            if game.rebased_last_step && (at.x - was.x).abs() > threshold * 0.5 {
                across_rebases += 1;
                // The camera came across with the world.
                let after = h.camera().position() - at;
                assert!((after - before).length() < 2.0, "the camera jolted");
            }
            assert!(
                at.x.abs() <= reach && at.z.abs() <= reach,
                "the car is at {at} at frame {frame}: the world was not pulled back"
            );
            wandered = wandered.max(game.road.pose(game.s).at.x.abs());
        }
        assert!(
            wandered > f64::from(threshold) * 1.5,
            "the road only wandered {wandered:.0} across, so the drive does not cover it"
        );
        assert!(across_rebases > 0, "rebased across the road");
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

        // Every car is fitted to the same length (the ambulance, a van, to
        // its own), and is narrower than it is long. The long vehicles are
        // built at their own lengths, all one width, longer than the
        // ambulance.
        for (i, model) in std::iter::once(&game.player_car)
            .chain(&game.traffic_cars)
            .enumerate()
        {
            let half = model.footprint;
            if i > config::FIRST_LONG_VEHICLE {
                assert!(
                    (half.x - config::LONG_VEHICLE_WIDTH / 2.0).abs() < 1e-3,
                    "half width {}",
                    half.x
                );
                assert!(
                    half.y > config::AMBULANCE_LEN / 2.0,
                    "half length {}",
                    half.y
                );
                continue;
            }
            let length = if i == config::AMBULANCE_CAR + 1 {
                config::AMBULANCE_LEN
            } else {
                config::CAR_LEN
            };
            assert!(
                (half.y - length / 2.0).abs() < 1e-3,
                "half length {}",
                half.y
            );
            assert!(half.x > 0.3 && half.x < half.y, "half width {}", half.x);
        }

        game.s = 10.0;
        let at = game.s;
        let player = game.player_car.footprint;
        for (variant, traffic) in game.traffic_cars.iter().enumerate() {
            let traffic = traffic.footprint;
            // On the same spot, and nose to tail just touching or just apart.
            assert!(game.hits(at, 0.0, variant, 0.0));
            let nose_to_tail = f64::from(player.y + traffic.y);
            assert!(game.hits(at + nose_to_tail - 0.01, 0.0, variant, 0.0));
            assert!(!game.hits(at + nose_to_tail + 0.01, 0.0, variant, 0.0));
            // Side by side: only when the bodies' sides meet, never a lane apart.
            let side_by_side = player.x + traffic.x;
            assert!(game.hits(at, side_by_side - 0.01, variant, 0.0));
            assert!(!game.hits(at, side_by_side + 0.01, variant, 0.0));
            assert!(!game.hits(at, config::LANE_WIDTH, variant, 0.0));
        }

        // Turned toward a car alongside, the player's front corner reaches it.
        let beside = player.x + game.traffic_cars[0].footprint.x + 0.01;
        assert!(!game.hits(at, beside, 0, 0.0));
        game.car.heading = 0.3;
        assert!(game.hits(at, beside, 0, 0.0));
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
        let along_before = game.s;
        let score_at_crash = game.distance;
        assert!(score_at_crash > 0.0);

        // Tap Space (edge-triggered) to replay.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);

        assert_eq!(game.state, GameState::Playing, "replay resumes play");
        assert!(game.distance < score_at_crash, "score reset on replay");
        assert_eq!(game.car, CarState::default(), "car recentered");
        assert!(
            game.s >= along_before,
            "how far along the road stays monotonic"
        );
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
        let files =
            10 + config::CHIRP_ASSETS.len() + config::SKID_ASSETS.len() + config::HORN_ASSETS.len();
        assert_eq!(
            h.audio().sound_count(),
            files,
            "every sound, loaded once each"
        );
        assert_eq!(h.audio().decode_count(), 0, "silent mode decodes nothing");
        let sounds = game.sounds.clone().expect("loaded in init");
        let mut distinct = vec![
            sounds.music,
            sounds.traffic,
            sounds.engine_hum,
            sounds.engine_roar,
            sounds.bump,
            sounds.crash_low,
            sounds.crash_high,
            sounds.siren,
            sounds.pass_by,
            sounds.showroom_music,
        ];
        distinct.extend(
            sounds
                .chirps
                .iter()
                .chain(&sounds.skids)
                .chain(&sounds.horns),
        );
        distinct.sort_by_key(|s| format!("{s:?}"));
        distinct.dedup();
        assert_eq!(distinct.len(), files, "distinct handles");
        assert_eq!(h.audio().master_volume(), config::MASTER_VOLUME);

        // Thirty frames of frozen title prompt: nothing has played.
        assert_eq!(h.audio().looping(), None, "no music under the title prompt");
        assert_eq!(h.audio().layer_count(), 0, "no traffic, no engine");
        assert_eq!(h.audio().one_shots_played(), 0);

        // The start key brings the music up — this transition, and only it.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(
            h.audio().looping(),
            Some(sounds.music),
            "the start key starts the music"
        );
        assert_eq!(h.audio().loop_starts(), 1);
        assert_eq!(
            h.audio().layer_count(),
            3,
            "and the traffic under it, and the engine's hum and roar"
        );
    }

    /// One-shots played so far of `sound`.
    fn plays_of(h: &Headless, sound: SoundHandle) -> u32 {
        h.audio().one_shots_of(sound)
    }

    /// Crash sounds played so far.
    fn crashes_heard(game: &CarRunner, h: &Headless) -> u32 {
        let sounds = game.sounds.as_ref().expect("loaded");
        plays_of(h, sounds.crash_low) + plays_of(h, sounds.crash_high)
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
        assert_eq!(crashes_heard(&game, &h), 1, "one crash for the first run");
        let traffic = game.traffic_layer.expect("started with the music");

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
        assert_eq!(
            h.audio().looping(),
            game.sounds.as_ref().map(|s| s.music),
            "and it is still playing"
        );
        assert_eq!(crashes_heard(&game, &h), 2, "one crash per ended run");
        assert_eq!(
            game.traffic_layer,
            Some(traffic),
            "the traffic, never restarted"
        );
        assert!(
            h.audio().layer_volume(traffic).is_some(),
            "and still playing"
        );
    }

    #[test]
    fn a_crash_sounds_once_per_ended_run_and_not_once_per_frame() {
        // Edge-triggered, not state-triggered: `crash` is the single transition
        // out of `Playing`, and the `Crashing` and `GameOver` branches of `update`
        // return before the collision test can run again. Playing the crash out
        // and sitting in `GameOver` must therefore not re-fire the sound — the
        // failure mode being a machine-gun effect for as long as the banner is up.
        let (mut game, mut h) = drive_to_game_over();
        assert_eq!(
            crashes_heard(&game, &h),
            1,
            "exactly one crash on the crash"
        );
        let heard = h.audio().one_shots_played();

        // Sit in GameOver for a long time (no input, so no replay).
        h.run(&mut game, 500);
        assert_eq!(
            game.state,
            GameState::GameOver,
            "still waiting for the replay key"
        );
        assert_eq!(
            crashes_heard(&game, &h),
            1,
            "500 frames of GameOver must not play the crash again",
        );
        assert_eq!(
            h.audio().one_shots_played(),
            heard,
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

        let names: Vec<&str> = [
            config::MUSIC_ASSET,
            config::TRAFFIC_ASSET,
            config::ENGINE_HUM_ASSET,
            config::ENGINE_ROAR_ASSET,
            config::BUMP_ASSET,
            config::CRASH_LOW_ASSET,
            config::CRASH_HIGH_ASSET,
        ]
        .into_iter()
        .chain(config::CHIRP_ASSETS.iter().copied())
        .chain(config::SKID_ASSETS.iter().copied())
        .chain(config::HORN_ASSETS.iter().copied())
        .collect();
        let sounds: Vec<_> = names
            .iter()
            .map(|name| audio.load(crate::asset_root::asset_path(name)))
            .collect();
        assert_eq!(
            audio.decode_count(),
            names.len(),
            "every committed WAV decoded: {names:?}",
        );

        // Quiet enough to be inaudible, loud enough to exercise the real mixer.
        audio.set_master_volume(Volume(-60.0));
        audio.play_looping(sounds[0], Volume(-60.0));
        assert_eq!(
            audio.looping(),
            Some(sounds[0]),
            "the music took the loop channel"
        );
        let layer = audio.play_layer(sounds[1], Volume(-60.0));
        assert!(audio.layer_volume(layer).is_some(), "the traffic layered");
        for sound in &sounds[4..] {
            audio.play_once(*sound, Volume(-60.0));
        }
        assert_eq!(audio.one_shots_played() as usize, names.len() - 4);
    }

    #[test]
    fn streaming_stays_bounded_over_a_long_run() {
        // Endless streaming must not leak: entity and body counts stay flat over a
        // long run that keeps moving (replaying after every crash) and crosses
        // floating-origin rebases. Begun on the ground, two-way, where the
        // most is streamed (walls and buildings at the road, the oncoming
        // carriageway and its traffic), so the count held to is the most a
        // window holds on any road the run goes on to.
        let (mut game, mut h) = start(CarRunner::new().with_level(1, true));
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
        while game.s < f64::from(window_full) {
            step(&mut game, &mut h);
        }
        let entities_at_start = h.scene().world().len() as usize;
        let meshes_at_start = h.renderer().live_mesh_count();
        let (mut rebases, mut max_entities, mut max_obstacles, mut max_bodies) = (0, 0, 0, 0);
        let (mut widest, mut max_meshes) = (0.0f64, 0);
        // Long enough to cross a rebase even where the road runs at an angle
        // to the axis it rebases along, as it does through an interchange.
        for _ in 0..8000 {
            step(&mut game, &mut h);
            rebases += u32::from(game.rebased_last_step);
            max_entities = max_entities.max(h.scene().world().len() as usize);
            max_meshes = max_meshes.max(h.renderer().live_mesh_count());
            widest = widest.max(game.road.heading(game.s).abs());
            let obstacles = h.scene().world().query::<&Obstacle>().iter().count();
            max_obstacles = max_obstacles.max(obstacles);
            max_bodies = max_bodies.max(h.scene().physics().rigid_body_set.len());
        }
        println!(
            "start {entities_at_start}, max entities {max_entities}, max obstacles \
             {max_obstacles}, max bodies {max_bodies}, rebases {rebases}, along {:.0}",
            game.s
        );
        assert!(rebases > 0, "the run crossed a floating-origin rebase");
        // The stream holds what lies within its reach along the world's
        // forward axis, and the road packs 1 / cos(heading) as much road into
        // that where it runs at an angle: the count may grow by that much, and
        // no more.
        let room = 1.1 / widest.cos();
        let bound = |start: usize| (start as f64 * room).ceil() as usize;
        assert!(
            max_entities <= bound(entities_at_start),
            "entity count stayed flat: {max_entities} (started at {entities_at_start}, the \
             road turning up to {:.0}°)",
            widest.to_degrees()
        );
        // The lots' meshes and the terrain's are freed as they fall behind.
        assert!(
            max_meshes <= bound(meshes_at_start),
            "live meshes stayed flat: {max_meshes} (started at {meshes_at_start})"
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

    /// A world rotation's heading: from forward (`-Z`) toward `+X`.
    fn yaw(rotation: Quat) -> f64 {
        let ahead = rotation * Vec3::NEG_Z;
        f64::from(ahead.x).atan2(-f64::from(ahead.z))
    }

    /// The gap between two headings, wrapped to `-π..π`.
    fn turn_between(a: f64, b: f64) -> f64 {
        let d = (a - b).rem_euclid(std::f64::consts::TAU);
        if d > std::f64::consts::PI {
            d - std::f64::consts::TAU
        } else {
            d
        }
    }

    #[test]
    fn on_a_curving_road_everything_stands_on_the_road_turned_with_it() {
        // Late in a session the road curves sharply and often. Through those
        // curves, every step: the player, every traffic car and every building
        // stands where the road puts it and is turned with the road; the lots'
        // meshes are freed as the road streams past; and nothing is ever drawn
        // with a mesh already freed.
        let (mut game, mut h) = started_late();
        let mut pilot = Autopilot::new();
        let interval = f64::from(h.scene().config().spawn_interval);
        let (mut widest, mut curving, mut checked) = (0.0f64, 0u32, 0u32);
        let meshes_at_start = h.renderer().live_mesh_count();
        let mut most_meshes = 0;
        for _ in 0..4000 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            most_meshes = most_meshes.max(h.renderer().live_mesh_count());
            if game.state != GameState::Playing {
                continue;
            }
            widest = widest.max(game.road.heading(game.s).abs());
            curving += u32::from(game.road.curvature(game.s) != 0.0);
            checked += 1;

            // The player.
            let player = game.player.expect("the player spawned in init");
            let t = h
                .world()
                .get::<&TransformComponent>(player)
                .expect("the player has a transform")
                .transform;
            assert!((t.position - game.player_position()).length() < 1e-3);
            assert!(turn_between(yaw(t.rotation), game.player_heading()).abs() < 1e-4);

            // Traffic: on the road where its driver is, turned with the road there
            // and its own heading against it.
            for (_, (t, driver)) in h.world().query::<(&TransformComponent, &Driver)>().iter() {
                let pose = game.road.pose(driver.s);
                let at = game
                    .road
                    .world(pose.beside(f64::from(driver.car.offset)), config::PLAYER_Y);
                assert!(
                    (t.transform.position - at).length() < 1e-3,
                    "a traffic car stands off its place on the road"
                );
                let heading = pose.theta + f64::from(driver.car.heading);
                assert!(
                    turn_between(yaw(t.transform.rotation), heading).abs() < 1e-4,
                    "a traffic car is not turned with the road"
                );
            }

            // Buildings: where the city places them on their lot's road
            // ([`roadside`]), square across the road from where they stand,
            // facing it, clear of the deck.
            for (_, (t, slot, _)) in h
                .world()
                .query::<(&TransformComponent, &StreamSlot, &BuildingVariant)>()
                .iter()
            {
                let placed = (0..2u64)
                    .flat_map(|side| {
                        roadside(slot.0, side, &game.road, interval as f32, &game.city)
                    })
                    .find(|b| (b.transform.position - t.transform.position).length() < 1e-3);
                let placed = placed.expect("a building stands where the city places it");
                let (s, across) = game.road.locate(
                    game.road.plane(t.transform.position),
                    slot.0 as f64 * interval,
                );
                let facing = turn_between(yaw(t.transform.rotation), game.road.heading(s)).abs();
                assert!(
                    (facing - std::f64::consts::FRAC_PI_2).abs() < 1e-3,
                    "a building faces the road"
                );
                assert!(
                    across.abs() > 7.0,
                    "a building stands clear of the deck: {across}"
                );
                assert!((placed.transform.rotation.dot(t.transform.rotation)).abs() > 1.0 - 1e-5);
            }
        }
        println!(
            "widest heading {:.1}°, {curving} steps in curves, meshes {meshes_at_start} \
             at the start and at most {most_meshes}",
            widest.to_degrees()
        );
        assert!(
            checked > 2000,
            "the drive kept going: {checked} steps checked"
        );
        assert!(widest.to_degrees() > 20.0, "the road turned far: {widest}");
        assert!(
            curving > 500,
            "the drive spent time in curves: {curving} steps"
        );
        assert!(
            h.renderer().protocol_violations().is_empty(),
            "the render seam saw {:?}",
            h.renderer().protocol_violations()
        );
        // The lots' meshes are freed as they fall behind: the count stays near
        // what the stream holds at the start.
        assert!(
            most_meshes < meshes_at_start * 2,
            "meshes piled up: {most_meshes} live, from {meshes_at_start} at the start"
        );
    }

    #[test]
    fn the_camera_looks_down_the_road_through_curves_and_lane_changes() {
        // The chase camera trails the car down the road: it looks along the
        // road's direction where the car is, never the car's own heading. Through
        // a curve the view turns with the road; a lane change, or the car running
        // wide, turns the car in the frame and leaves the view where it was. The
        // only give is the follow's own easing as the car moves.
        let (mut game, mut h) = started_late();
        let mut pilot = Autopilot::new();
        let (mut worst, mut road_turned, mut car_turned) = (0.0f64, 0.0f64, 0.0f64);
        for _ in 0..4000 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                continue;
            }
            let look = h.camera().target() - h.camera().position();
            let camera = f64::from(look.x).atan2(-f64::from(look.z));
            let road = game.road.heading(game.s);
            worst = worst.max(turn_between(camera, road).abs());
            road_turned = road_turned.max(road.abs());
            car_turned = car_turned.max(f64::from(game.car.heading).abs());
        }
        assert!(
            road_turned.to_degrees() > 20.0,
            "the road turned {road_turned}"
        );
        assert!(
            car_turned.to_degrees() > 5.0,
            "the car turned against the road"
        );
        assert!(
            worst.to_degrees() < 4.0,
            "the camera looked {:.1}° off down the road",
            worst.to_degrees()
        );
    }

    /// Move every traffic car far down the road, out of the way.
    fn clear_traffic(game: &CarRunner, h: &Headless) {
        for (i, (_, driver)) in h.world().query::<&mut Driver>().iter().enumerate() {
            driver.s = game.s + 5_000.0 + 10.0 * i as f64;
        }
    }

    /// Leave one traffic car, `ahead` of the player along the road in the
    /// middle of its lane, cruising at `speed` (for the player's speed now)
    /// and staying in its lane; the rest out of the way. Returns it and its body's half width and length.
    fn one_car(game: &CarRunner, h: &Headless, ahead: f64, speed: f32) -> (Entity, Vec2) {
        clear_traffic(game, h);
        let mut query = h.world().query::<(&mut Driver, &TrafficVariant)>();
        let (entity, (driver, variant)) = query.iter().next().expect("traffic streamed in");
        driver.s = game.s + ahead;
        driver.keep_lane(60.0);
        driver.bias = 0.0;
        driver.car = CarState {
            offset: driver.line(driver.lane),
            ..CarState::default()
        };
        driver.speed = speed;
        driver.share = speed / game.run_speed();
        (entity, game.traffic_cars[variant.0].footprint)
    }

    /// The traffic car `entity`'s driver.
    fn driver_of(h: &Headless, entity: Entity) -> Driver {
        (*h.world().get::<&Driver>(entity).expect("a traffic car")).clone()
    }

    /// At `run_time` seconds into a run, put one traffic car beside the
    /// player's car, a hair apart, with the player's already turned into its
    /// side and steering on into it, for up to a second: until the cars touch.
    /// (Traffic stops dead rather than move into the player, so a slower
    /// swerve would leave it behind.) Returns the game, the car, and the side
    /// it is on (`1` to the right). The player starts `boost` into
    /// accelerating, though not holding Up.
    fn swipe(run_time: f32, boost: f32) -> (CarRunner, Headless, Entity, f32) {
        let (mut game, mut h) = started();
        game.run_time = run_time;
        game.boost = boost;
        let speed = game.current_speed();
        let (car, half) = one_car(&game, &h, 0.0, speed);
        let x = driver_of(&h, car).car.offset;
        // Toward the middle of the road from it, so there is room.
        let side = if x > 0.0 { 1.0 } else { -1.0 };
        let apart = game.player_car.footprint.x + half.x + 0.02;
        game.car = CarState {
            offset: x - side * apart,
            heading: side * 0.1,
            wheel: side,
            ..CarState::default()
        };
        let key = if side > 0.0 { Key::Right } else { Key::Left };
        h.input_mut().press_key(key);
        for _ in 0..60 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing || game.bump_cooldown > 0.0 {
                break;
            }
        }
        h.input_mut().release_key(key);
        (game, h, car, side)
    }

    #[test]
    fn early_on_a_glancing_hit_bumps_the_cars_apart_and_the_run_goes_on_slower() {
        // Ten seconds in, a side swipe is under the crash's magnitude: the cars
        // bump apart, each turned away from the other, and the run goes on at
        // a lower speed.
        let (mut game, mut h, car, side) = swipe(10.0, 0.0);
        assert_eq!(game.state, GameState::Playing, "the run goes on");
        assert!(game.bump_cooldown > 0.0, "the cars touched");
        assert!(
            game.car.heading * side < 0.0,
            "the player's car turned away: {:.3}",
            game.car.heading
        );
        assert!(
            driver_of(&h, car).car.heading * side > 0.0,
            "and the car it hit, the other way"
        );
        let unbumped =
            config::SPEED * config::SPEED_RAMP.powf(game.run_time / config::SPEED_RAMP_SECONDS);
        assert!(
            game.current_speed() < unbumped * 0.95,
            "the run lost speed: {:.2} against {unbumped:.2}",
            game.current_speed()
        );
        // And they come apart: the run carries on.
        for _ in 0..60 {
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing, "nothing left touching");
        }
    }

    #[test]
    fn once_the_run_has_picked_up_speed_a_glancing_hit_crashes() {
        let (game, _h, _, _) = swipe(25.0, 0.0);
        assert_eq!(game.state, GameState::Crashing, "a side swipe at speed");
        let wreck = game.wreck.as_ref().expect("a crash is playing out");
        assert_eq!(wreck.cars.len(), 2, "the player's car and the car it hit");
    }

    #[test]
    fn a_square_hit_ends_the_run_even_at_the_start() {
        let (mut game, mut h) = started();
        let speed = game.current_speed();
        let (car, half) = one_car(&game, &h, 0.0, speed * 0.4);
        // Just behind it, in its tracks.
        let ahead = f64::from(game.player_car.footprint.y + half.y) + 0.3;
        {
            let mut driver = h.world().get::<&mut Driver>(car).expect("a traffic car");
            driver.s = game.s + ahead;
            game.car.offset = driver.car.offset;
        }
        for _ in 0..60 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        assert_eq!(game.state, GameState::Crashing, "nose to tail ends the run");
        assert_eq!(game.wreck.as_ref().map(|w| w.cars.len()), Some(2));
    }

    /// How far across the road the player's car's body reaches: its centre,
    /// plus its corner turned toward the rail.
    fn reach(game: &CarRunner) -> f32 {
        let half = game.player_car.footprint;
        let (sin, cos) = game.car.heading.sin_cos();
        game.car.offset.abs() + half.x * cos + half.y * sin.abs()
    }

    #[test]
    fn early_on_a_guardrail_turns_the_car_back_and_the_run_goes_on_slower() {
        // Steer hard right, ten seconds in, and hold it: the car runs into the
        // right-hand rail, which turns it back off every time, and the run goes
        // on, slower for it, though never slower than it started.
        let (mut game, mut h) = started();
        game.run_time = 10.0;
        clear_traffic(&game, &h);
        let face = config::GUARDRAIL_X - config::GUARDRAIL_POST_HALF;
        let (mut deepest, mut bumps, mut was) = (0.0f32, 0, 0.0);
        h.input_mut().press_key(Key::Right);
        for _ in 0..300 {
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing, "the run goes on");
            deepest = deepest.max(reach(&game));
            bumps += usize::from(game.bump_cooldown > was);
            was = game.bump_cooldown;
        }
        h.input_mut().release_key(Key::Right);
        assert!(deepest > face - 0.05, "reached the rail: {deepest}");
        assert!(deepest < face + 0.01, "never through it: {deepest}");
        assert!(bumps >= 2, "turned back off it, again and again: {bumps}");
        let unbumped =
            config::SPEED * config::SPEED_RAMP.powf(game.run_time / config::SPEED_RAMP_SECONDS);
        assert!(
            game.current_speed() < unbumped * 0.9,
            "slower for it: {:.2} against {unbumped:.2}",
            game.current_speed()
        );
        assert!(
            game.current_speed() >= config::SPEED - 1e-3,
            "but never slower than the start"
        );
        h.run(&mut game, 60);
        assert!(reach(&game) < face - 0.1, "let go, it comes off the rail");
    }

    /// A minute into the run, the road clear, steer hard right into the
    /// guardrail: the crash begins.
    fn crash_into_the_rail(game: &mut CarRunner, h: &mut Headless) {
        game.run_time = 60.0;
        clear_traffic(game, h);
        h.input_mut().press_key(Key::Right);
        for _ in 0..600 {
            h.run(game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        h.input_mut().release_key(Key::Right);
        assert_eq!(game.state, GameState::Crashing, "into the rail");
    }

    /// Play a crash out, however it ends. Returns how many frames it took.
    fn play_out(game: &mut CarRunner, h: &mut Headless) -> usize {
        let mut frames = 0;
        while game.state == GameState::Crashing {
            h.run(game, 1);
            frames += 1;
            assert!(frames < 1000, "the crash plays out");
        }
        frames
    }

    /// Put one slow traffic car just `ahead` of the player in its own lane.
    fn one_car_in_its_lane(game: &CarRunner, h: &Headless, ahead: f64) -> Entity {
        let (car, _) = one_car(game, h, ahead, 1.0);
        let mut driver = h.world().get::<&mut Driver>(car).expect("a traffic car");
        driver.lane = (0..config::LANES)
            .min_by(|a, b| {
                let off = |lane: usize| (CarRunner::lane_x(lane) - game.car.offset).abs();
                off(*a).total_cmp(&off(*b))
            })
            .expect("lanes");
        driver.car.offset = game.car.offset;
        car
    }

    #[test]
    fn every_run_begins_with_the_weather_clearing_to_fine() {
        let (mut game, mut h) = started();
        assert_eq!(game.weather.weather(), Weather::Clear);
        // Rain set in mid-run stays: only a new run clears it.
        game.weather.set_in(Weather::Rain);
        h.run(&mut game, 60);
        assert_eq!(game.weather.weather(), Weather::Rain);
        assert_eq!(game.weather.rain(), 1.0);
        // The run ends; the next clears to fine, smoothly, over a few seconds.
        game.state = GameState::GameOver;
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(game.weather.weather(), Weather::Clear);
        assert!(game.weather.rain() > 0.99, "not at a stroke");
        let mut pilot = Autopilot::new();
        let mut last = game.weather.rain();
        for _ in 0..((config::RUN_CLEARS_SECONDS + 0.5) * 60.0) as usize {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
            assert!(game.weather.rain() <= last, "it only clears");
            last = game.weather.rain();
        }
        if game.state == GameState::Playing {
            let w = &game.weather;
            assert_eq!((w.cloud(), w.rain(), w.wet()), (0.0, 0.0, 0.0));
        }
    }

    #[test]
    fn the_renderer_draws_the_weathers_sky_and_air() {
        // Clear: the sky as the day has it, and clear air.
        let (mut game, mut h) = started();
        h.run(&mut game, 2);
        assert_eq!(h.renderer().atmosphere(), Some(Atmosphere::default()));
        assert_eq!(h.renderer().sun_sky(), Some(game.day.look().sky));
        // Rain: a darker sky, the fog drawn in.
        let (mut game, mut h) = start(CarRunner::new().with_weather(Some(Weather::Rain)));
        h.run(&mut game, 2);
        let sun = h.renderer().sun_sky().expect("pushed");
        assert_eq!(sun, game.look().sky);
        assert!(sun.sun_intensity < 0.5 * game.day.look().sky.sun_intensity);
        let air = h.renderer().atmosphere().expect("pushed");
        assert!(air.visibility < 0.6, "the fog draws in: {}", air.visibility);
        assert!(h.renderer().protocol_violations().is_empty());
    }

    #[test]
    fn a_wet_road_shines_the_rain_falls_and_the_tyres_spray_but_mark_nothing() {
        let road_coats = |game: &mut CarRunner, h: &mut Headless| {
            let asphalt = game.asphalt;
            next_frame_draws(game, h)
                .into_iter()
                .filter(|d| d.texture == asphalt)
                .map(|d| (d.material.clearcoat, d.material.base_color[0]))
                .collect::<Vec<_>>()
        };
        let (mut game, mut h) = started();
        h.run(&mut game, 30);
        let dry = road_coats(&mut game, &mut h);
        assert!(
            !dry.is_empty() && dry.iter().all(|&c| c == (0.0, 1.0)),
            "dry"
        );
        let fx = game.rain_fx.expect("rain emitters");
        let rate =
            |h: &Headless, e: EmitterHandle| h.renderer().emitter(e).expect("live").params.rate;
        assert_eq!(rate(&h, fx.drops), 0.0);
        assert_eq!(rate(&h, fx.spray[0]), 0.0);

        let (mut game, mut h) = start(CarRunner::new().with_weather(Some(Weather::Rain)));
        h.run(&mut game, 30);
        let wet = road_coats(&mut game, &mut h);
        let shade = 1.0 - config::WET_ROAD_DARKEN;
        assert!(
            wet.iter()
                .all(|&(coat, base)| (coat - config::WET_ROAD_COAT).abs() < 1e-6
                    && (base - shade).abs() < 1e-6),
            "soaked: {wet:?}"
        );
        let fx = game.rain_fx.expect("rain emitters");
        assert_eq!(rate(&h, fx.drops), config::RAIN_DROPS);
        assert!(rate(&h, fx.spray[0]) > 0.0 && rate(&h, fx.spray[1]) > 0.0);
        let drops = h.renderer().emitter(fx.drops).expect("live");
        assert!(drops.position.y > game.player_position().y, "over the road");
        // Steering hard for long, which marks a dry road, marks a wet one not
        // at all.
        let tyres = game.tyres.expect("tyre emitters");
        h.input_mut().press_key(Key::Left);
        for _ in 0..60 {
            h.run(&mut game, 1);
            for mark in tyres.marks {
                assert_eq!(h.renderer().emitter(mark).expect("live").params.rate, 0.0);
            }
        }
    }

    #[test]
    fn the_rain_comes_at_the_camera_the_faster_the_car_goes() {
        let (mut game, mut h) = start(CarRunner::new().with_weather(Some(Weather::Rain)));
        let fx = game.rain_fx.expect("rain emitters");
        let lean = |h: &Headless| {
            let drops = h.renderer().emitter(fx.drops).expect("live").params;
            drops.direction.z / -drops.direction.y
        };
        // Cruising: slightly toward the camera.
        h.run(&mut game, 30);
        let cruising = lean(&h);
        assert!(
            (cruising - config::RAIN_SLANTS[1].1).abs() < 0.02,
            "{cruising}"
        );
        // Accelerating flat out: more.
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 120);
        let boosted = lean(&h);
        h.input_mut().release_key(Key::Up);
        assert!(boosted > cruising + 0.2, "{boosted} vs {cruising}");
        // Stopped by a crash: as it falls on a still car.
        game.state = GameState::GameOver;
        h.run(&mut game, 1);
        assert_eq!(lean(&h), config::RAIN_SLANTS[0].1);
        assert!(lean(&h) < cruising);
        // And the slant runs straight between its points.
        assert_eq!(rain_slant(0.0), config::RAIN_SLANTS[0].1);
        assert_eq!(rain_slant(-1.0), config::RAIN_SLANTS[0].1);
        assert_eq!(rain_slant(1.0), config::RAIN_SLANTS[1].1);
        assert_eq!(rain_slant(9.0), config::RAIN_SLANTS[2].1);
        let half = rain_slant(0.5);
        assert!((half - (config::RAIN_SLANTS[0].1 + config::RAIN_SLANTS[1].1) / 2.0).abs() < 1e-6);
    }

    #[test]
    fn in_the_rain_the_car_slides_and_on_a_dry_road_it_never_does() {
        // Weaving, then holding straight: dry, it never slides.
        let weave = |game: &mut CarRunner, h: &mut Headless| {
            let mut most: f32 = 0.0;
            for i in 0..60 * 20 {
                let input = h.input_mut();
                input.release_key(Key::Left);
                input.release_key(Key::Right);
                if i < 60 * 8 {
                    let key = if (i / 40) % 2 == 0 {
                        Key::Left
                    } else {
                        Key::Right
                    };
                    if i % 40 < 10 {
                        input.press_key(key);
                    }
                }
                h.run(game, 1);
                if game.state != GameState::Playing {
                    break;
                }
                most = most.max(game.car.slide.abs());
            }
            most
        };
        let (mut game, mut h) = started();
        assert_eq!(weave(&mut game, &mut h), 0.0, "dry: never");
        let (mut game, mut h) = start(
            CarRunner::new()
                .with_weather(Some(Weather::Rain))
                .with_start_speed(config::SPEED_MAX),
        );
        assert!(
            weave(&mut game, &mut h) > 1f32.to_radians(),
            "wet: it slides"
        );
    }

    #[test]
    fn puddles_on_a_wet_road_nudge_the_car_and_a_dry_road_has_none() {
        let hands_off = |weather: Option<Weather>| {
            let (mut game, mut h) = start(
                CarRunner::new()
                    .with_weather(weather)
                    .with_start_speed(config::SPEED_MAX),
            );
            clear_traffic(&game, &h);
            let mut nudges = 0;
            let mut last = 0.0;
            for _ in 0..60 * 10 {
                h.run(&mut game, 1);
                if game.state != GameState::Playing {
                    break;
                }
                let slide = game.car.slide;
                if (slide - last).abs() > 0.2f32.to_radians() {
                    nudges += 1;
                }
                last = slide;
            }
            nudges
        };
        assert_eq!(hands_off(None), 0);
        assert!(
            hands_off(Some(Weather::Rain)) >= 3,
            "splashing through puddles"
        );
    }

    #[test]
    fn lightning_strikes_in_the_night_rain_and_the_sky_flashes_with_it() {
        let (mut game, mut h) = start(
            CarRunner::new()
                .with_time_of_day(TimeOfDay::Fixed(Phase::Night))
                .with_weather(Some(Weather::Rain)),
        );
        let calm_fill = game.look().sky.sky_fill;
        let mut struck = false;
        for _ in 0..60 * 40 {
            h.run(&mut game, 1);
            let air = h.renderer().atmosphere().expect("pushed");
            if let Some(bolt) = air.bolt.filter(|b| b.light[0] > 2.0) {
                struck = true;
                let sky = h.renderer().sun_sky().expect("pushed");
                assert!(sky.sky_fill > calm_fill, "the scene flashes");
                assert!((1.0..=60.0).contains(&bolt.height_deg));
            }
        }
        assert!(struck, "lightning struck in forty seconds of night rain");
    }

    #[test]
    fn a_spare_life_plays_the_crash_out_then_puts_the_car_back_on_the_road() {
        let (mut game, mut h) = start(CarRunner::new().with_extra_life(true));
        assert_eq!(game.lives, 1, "a run begins holding it");
        crash_into_the_rail(&mut game, &mut h);
        assert_eq!(game.lives, 1, "held while the crash plays out");
        let (score, distance, run_time) = (game.score(), game.distance, game.run_time);

        // The crash is seen, as ever, and then the car is back on the road.
        let frames = play_out(&mut game, &mut h);
        assert!(
            frames as f32 * stickshift_core::FIXED_DT > 0.5,
            "the crash is seen: {frames} frames"
        );
        assert_eq!(game.state, GameState::Playing, "revived, the run goes on");
        assert_eq!(game.lives, 0, "the life spent");
        assert!(game.wreck.is_none() && game.ram.is_none());
        assert!(
            game.score() >= score && game.distance >= distance && game.run_time >= run_time,
            "the run's own still"
        );
        let lanes: Vec<f32> = (0..config::LANES).map(CarRunner::lane_x).collect();
        assert!(
            lanes.iter().any(|x| (x - game.car.offset).abs() < 1e-4),
            "in a lane: {}",
            game.car.offset
        );
        assert_eq!(game.car.heading, 0.0, "straight down the road");
        assert_eq!(game.revived, config::REVIVE_SECONDS);

        // It flickers for a while, and then it is just a car again.
        let mut shown = Vec::new();
        while game.revived > 0.0 {
            h.run(&mut game, 1);
            shown.push(game.player_shown());
        }
        assert!(
            shown.iter().any(|s| *s) && shown.iter().any(|s| !*s),
            "it flickers"
        );
        assert!(game.player_shown(), "and then stays");
        h.run(&mut game, 30);
        assert_eq!(game.state, GameState::Playing, "and drives on");

        // A crash with no life left ends the run.
        crash_into_the_rail(&mut game, &mut h);
        play_out(&mut game, &mut h);
        assert_eq!(game.state, GameState::GameOver);

        // The next run holds a spare life again.
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(game.lives, 1, "a fresh run, a fresh life");
    }

    #[test]
    fn without_a_spare_life_a_crash_ends_the_run_as_ever() {
        let (mut game, mut h) = started();
        assert_eq!(game.lives, 0);
        crash_into_the_rail(&mut game, &mut h);
        play_out(&mut game, &mut h);
        assert_eq!(game.state, GameState::GameOver);
    }

    #[test]
    fn skipping_the_crash_with_a_spare_life_revives_the_car_at_once() {
        let (mut game, mut h) = start(CarRunner::new().with_extra_life(true));
        crash_into_the_rail(&mut game, &mut h);
        h.run(&mut game, 5);
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing, "skipped to the revive");
        assert_eq!(game.lives, 0);
    }

    #[test]
    fn just_revived_the_car_passes_through_the_traffic_and_then_it_does_not() {
        let (mut game, mut h) = start(CarRunner::new().with_extra_life(true));
        crash_into_the_rail(&mut game, &mut h);
        play_out(&mut game, &mut h);
        // A step on, the stream has let go of what the crash kept back for
        // its camera.
        h.run(&mut game, 1);
        assert!(game.revived > 0.0);

        // A slow car just ahead in its lane: it drives through it, untouched,
        // and no near miss is paid for it.
        let car = one_car_in_its_lane(&game, &h, 3.0);
        let (points, bonuses) = (game.points, game.bonuses.len());
        for _ in 0..30 {
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing, "through the car");
        }
        assert!(driver_of(&h, car).s < game.s, "and past it");
        assert_eq!(game.bonuses.len(), bonuses, "no near miss through a car");
        assert!(game.points > points);

        // Once it has stopped flickering, the traffic is solid again.
        while game.revived > 0.0 {
            h.run(&mut game, 1);
        }
        one_car_in_its_lane(&game, &h, 3.0);
        for _ in 0..60 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        assert_eq!(game.state, GameState::Crashing, "into the car");
        play_out(&mut game, &mut h);
        assert_eq!(game.state, GameState::GameOver, "with no life left");
    }

    #[test]
    fn a_revived_car_is_drawn_only_while_it_is_shown() {
        let (mut game, mut h) = start(CarRunner::new().with_extra_life(true));
        crash_into_the_rail(&mut game, &mut h);
        play_out(&mut game, &mut h);
        let meshes: HashSet<MeshHandle> = game.player_car.parts.iter().map(|p| p.mesh).collect();
        let (mut on, mut off) = (0, 0);
        while game.revived > 0.0 {
            let seen = h.renderer().draw_count();
            h.run(&mut game, 1);
            let drawn = h.renderer().draws()[seen..]
                .iter()
                .any(|d| meshes.contains(&d.mesh));
            assert_eq!(drawn, game.player_shown(), "drawn as it is shown");
            if drawn {
                on += 1;
            } else {
                off += 1;
            }
        }
        assert!(on > 0 && off > 0, "{on} frames shown, {off} hidden");
    }

    #[test]
    fn at_speed_a_guardrail_crashes_the_car_off_it_and_ends_the_run() {
        // A minute in, steer hard right: the car runs into the right-hand rail,
        // and the crash begins there with no traffic involved. The rail stops
        // the car, and once it has come to rest the run is over.
        let (mut game, mut h) = started();
        game.run_time = 60.0;
        clear_traffic(&game, &h);
        h.input_mut().press_key(Key::Right);
        for _ in 0..600 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        h.input_mut().release_key(Key::Right);
        assert_eq!(game.state, GameState::Crashing, "the rail ended the run");
        let wreck = game.wreck.as_ref().expect("a crash is playing out");
        assert_eq!(wreck.cars.len(), 1, "the player's car alone");

        let face = config::GUARDRAIL_X - config::GUARDRAIL_POST_HALF;
        let (mut deepest, mut frames) = (0.0f32, 0);
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
            frames += 1;
            deepest = deepest.max(reach(&game));
        }
        assert_eq!(game.state, GameState::GameOver);
        let seconds = frames as f32 * stickshift_core::FIXED_DT;
        assert!(
            seconds <= config::CRASH_SECONDS + 0.05,
            "played out in {seconds} s"
        );
        assert!(deepest > face - 0.05, "reached the rail: {deepest}");
        assert!(deepest < face + 0.01, "never through it: {deepest}");
    }

    #[test]
    fn a_crash_at_speed_throws_the_cars_up_and_tips_them_over() {
        // A minute in, into the back of a slow car: both are thrown up off the
        // road and tip over, drawn so, and the camera keeps watching the
        // player's car in the air.
        let (mut game, mut h) = started();
        game.run_time = 60.0;
        let speed = game.current_speed();
        let (car, half) = one_car(&game, &h, 0.0, speed * 0.4);
        let ahead = f64::from(game.player_car.footprint.y + half.y) + 0.5;
        {
            let mut driver = h.world().get::<&mut Driver>(car).expect("a traffic car");
            driver.s = game.s + ahead;
            game.car.offset = driver.car.offset + 0.3;
        }
        for _ in 0..60 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        assert_eq!(game.state, GameState::Crashing);
        let player = game.player.expect("spawned");
        let (mut highest, mut tipped) = ([0.0f32; 2], [0.0f32; 2]);
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
            for (i, entity) in [player, car].into_iter().enumerate() {
                let t = h
                    .world()
                    .get::<&TransformComponent>(entity)
                    .expect("drawn")
                    .transform;
                highest[i] = highest[i].max(t.position.y - config::PLAYER_Y);
                tipped[i] = tipped[i].max((t.rotation * Vec3::Y).angle_between(Vec3::Y));
            }
            let lifted = game
                .wreck
                .as_ref()
                .and_then(Wreck::player)
                .map_or(0.0, Wrecked::lifted);
            let look = game.player_position() + Vec3::Y * (config::CHASE_LOOK_AT_HEIGHT + lifted);
            assert!(h.camera().target().distance(look) < 3.0, "watching the car");
        }
        for (who, (high, tip)) in ["the player's car", "the car it hit"]
            .iter()
            .zip(highest.into_iter().zip(tipped))
        {
            assert!(high > 0.5, "{who} thrown up: {high:.2}");
            assert!(tip > 0.5, "{who} tipped over: {tip:.2} rad");
        }
        let wreck = game.wreck.as_ref().expect("the wreck stands at game over");
        for car in wreck.cars.iter().filter(|car| !car.moving()) {
            assert!(
                car.low().abs() < 0.05,
                "at rest on the road: {:.3}",
                car.low()
            );
        }
    }

    #[test]
    fn no_place_across_the_road_is_out_of_traffics_way() {
        // Traffic keeps to places of its own across its lanes, out to the
        // guardrails, so nowhere across the road (hugging a rail, or straddling a
        // lane line) can the player sit and never meet a car. Over a long drive,
        // every place the player's car could hold, from against the left rail to
        // against the right, is driven through by some traffic car's body.
        let player_half = {
            let (game, _) = started();
            game.player_car.footprint.x
        };
        let rail = config::GUARDRAIL_X - config::GUARDRAIL_POST_HALF - player_half;
        let places: Vec<f32> = (0..=100)
            .map(|i| -rail + 2.0 * rail * i as f32 / 100.0)
            .collect();
        let mut met = vec![false; places.len()];
        drive_with(6000, |game, h| {
            for (_, (driver, variant)) in h.world().query::<(&Driver, &TrafficVariant)>().iter() {
                let half = game.traffic_cars[variant.0].footprint.x;
                for (x, met) in places.iter().zip(met.iter_mut()) {
                    *met |= (driver.car.offset - x).abs() < half + player_half;
                }
            }
        });
        let missed: Vec<String> = places
            .iter()
            .zip(&met)
            .filter(|(_, met)| !**met)
            .map(|(x, _)| format!("{x:.2}"))
            .collect();
        assert!(
            missed.is_empty(),
            "no traffic car ever drove through the player at {missed:?} (rails at ±{rail:.2})"
        );
    }

    /// Drive the centre runner (no input) until the run ends, and return the
    /// game on the step the crash begins.
    fn drive_to_crash() -> (CarRunner, Headless) {
        let (mut game, mut h) = started();
        for _ in 0..3000 {
            h.run(&mut game, 1);
            if game.state == GameState::Crashing {
                return (game, h);
            }
        }
        panic!("the centre runner never crashed in 3000 frames");
    }

    #[test]
    fn a_run_begun_faster_speeds_up_from_there_and_a_replay_begins_there_again() {
        let (mut game, mut h) = start(CarRunner::new().with_start_speed(30.0));
        assert!(
            (game.run_speed() - 30.0).abs() < 1e-3,
            "{}",
            game.run_speed()
        );
        // Driving straight down the middle, it speeds up as ever until it hits
        // something.
        let mut fastest = game.run_speed();
        for _ in 0..3000 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
            fastest = fastest.max(game.run_speed());
        }
        assert_eq!(game.state, GameState::Crashing, "it crashed in the end");
        assert!(fastest > 30.0 * config::SPEED_RAMP, "sped up to {fastest}");
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
        }
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        assert!(
            (game.run_speed() - 30.0).abs() < 0.1,
            "replayed at {}",
            game.run_speed()
        );
        // Never past the top speed, never under the usual.
        let top = CarRunner::new().with_start_speed(99.0);
        assert!((top.run_speed() - config::SPEED_MAX).abs() < 1e-3);
        let usual = CarRunner::new().with_start_speed(1.0);
        assert!((usual.run_speed() - config::SPEED).abs() < 1e-6);
    }

    #[test]
    fn a_crash_plays_out_before_the_game_over_screen() {
        // Into the back of a car: the crash takes the player's car and the car it
        // hit, both carry on moving and come to rest, the score stands where it
        // was at the impact, and the game-over screen comes up within the crash's
        // time.
        let (mut game, mut h) = drive_to_crash();
        let wreck = game.wreck.as_ref().expect("a crash is playing out");
        assert!(wreck.cars.len() >= 2, "the player's car and the car it hit");
        let score = game.score();
        let start = game.player_position();
        let hit: Vec<Entity> = wreck
            .cars
            .iter()
            .filter_map(|car| match car.who {
                Who::Traffic(entity) => Some(entity),
                Who::Player => None,
            })
            .collect();
        assert!(hit.iter().all(|&e| h
            .world()
            .get::<&Driver>(e)
            .is_ok_and(|driver| driver.wrecked)));

        let mut frames = 0;
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
            frames += 1;
            assert_eq!(game.score(), score, "the score stands through the crash");
        }
        assert_eq!(game.state, GameState::GameOver);
        let seconds = frames as f32 * stickshift_core::FIXED_DT;
        assert!(
            seconds <= config::CRASH_SECONDS + 0.05,
            "played out in {seconds} s"
        );
        assert!(
            game.player_position().distance(start) > 1.0,
            "the player's car carried on through the crash"
        );
        let wreck = game.wreck.as_ref().expect("the wreck stands at game over");
        assert!(
            seconds >= config::CRASH_SECONDS - 0.05
                || (!wreck.cars.iter().any(|car| car.moving())
                    && wreck.still >= config::CRASH_HOLD_SECONDS - 1e-3),
            "it ends early only a beat after everything has come to rest"
        );
    }

    #[test]
    fn the_start_key_skips_the_rest_of_a_crash() {
        let (mut game, mut h) = drive_to_crash();
        h.run(&mut game, 10);
        assert_eq!(game.state, GameState::Crashing);
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(
            game.state,
            GameState::GameOver,
            "straight to the game-over screen"
        );
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        assert_eq!(game.state, GameState::Playing, "and a second press replays");
    }

    #[test]
    fn the_camera_stops_following_and_drifts_to_a_stop_watching_the_car() {
        // At the impact the camera stops following: it drifts on, slower and
        // slower, until it stands still, and all the while it looks at the car.
        let (mut game, mut h) = drive_to_crash();
        let mut last = h.camera().position();
        let mut moves = Vec::new();
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
            let now = h.camera().position();
            moves.push(now.distance(last));
            last = now;
            let lifted = game
                .wreck
                .as_ref()
                .and_then(Wreck::player)
                .map_or(0.0, Wrecked::lifted);
            let look = game.player_position() + Vec3::Y * (config::CHASE_LOOK_AT_HEIGHT + lifted);
            assert!(
                h.camera().target().distance(look) < 3.0,
                "looking at the car ({:.2} off)",
                h.camera().target().distance(look)
            );
        }
        assert!(moves.len() > 60, "the crash played on");
        assert!(moves[0] > 0.1, "it drifts on at first: {}", moves[0]);
        assert!(
            moves.windows(2).all(|w| w[1] <= w[0] + 1e-4),
            "always slowing"
        );
        let second = (1.0 / stickshift_core::FIXED_DT) as usize;
        assert!(
            moves.get(2 * second).is_none_or(|m| *m < 0.02),
            "all but stopped after two seconds"
        );
    }

    #[test]
    fn traffic_brakes_for_a_wreck_or_joins_it() {
        // Through every crash of a long drive, no traffic car still driving ever
        // runs into the wreck: it brakes for it, or the wreck reaches it and it
        // becomes part of the crash.
        let (mut crashes, mut was) = (0, GameState::Playing);
        drive_with(12_000, |game, h| {
            if game.state == GameState::Crashing {
                crashes += u32::from(was == GameState::Playing);
                let wreck = game.wreck.as_ref().expect("a crash is playing out");
                let wrecked: Vec<Footprint> = wreck
                    .cars
                    .iter()
                    .map(|car| Footprint {
                        centre: Vec2::new(car.at.x as f32, -car.at.y as f32),
                        half: car.half - Vec2::splat(FRAME_SLACK),
                        heading: car.heading as f32,
                    })
                    .collect();
                for (_, (t, variant, driver)) in h
                    .world()
                    .query::<(&TransformComponent, &TrafficVariant, &Driver)>()
                    .iter()
                {
                    if driver.wrecked {
                        continue;
                    }
                    let half = game.traffic_cars[variant.0].footprint;
                    let moving = world_footprint(&t.transform, half, 0.0);
                    let shifted = Footprint {
                        centre: moving.centre - wreck_origin(game),
                        ..moving
                    };
                    assert!(
                        !wrecked.iter().any(|car| car.overlaps(&shifted)),
                        "a traffic car drove into the wreck"
                    );
                }
            }
            was = game.state;
        });
        assert!(crashes >= 2, "only {crashes} crashes to check");
    }

    /// The world `(X, Z)` of the road plane's origin, to compare a wreck's
    /// plane positions with world footprints.
    fn wreck_origin(game: &CarRunner) -> Vec2 {
        let origin = game.road.world(DVec2::ZERO, 0.0);
        Vec2::new(origin.x, origin.z)
    }

    #[test]
    fn a_replay_clears_the_wreck_and_brings_the_camera_back() {
        let (mut game, mut h) = drive_to_crash();
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
        }
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        assert!(game.wreck.is_none(), "the wreck is gone");
        assert!(
            !h.world()
                .query::<&Driver>()
                .iter()
                .any(|(_, driver)| driver.wrecked),
            "and the cars in it"
        );
        let gap = h.camera().position().distance(game.player_position());
        let behind = config::CHASE_DISTANCE.hypot(config::CHASE_HEIGHT);
        assert!((gap - behind).abs() < 1.0, "back behind the car: {gap:.2}");
    }

    /// The player's speed as a multiple of the run's.
    fn boosted(game: &CarRunner) -> f32 {
        game.current_speed() / game.run_speed()
    }

    #[test]
    fn holding_up_doubles_the_speed_over_a_second_and_letting_go_undoes_it_in_half() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        assert_eq!(boosted(&game), 1.0, "the run's speed to start with");
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 30);
        assert!(
            (boosted(&game) - 1.5).abs() < 1e-3,
            "halfway in half a second"
        );
        h.run(&mut game, 30);
        assert!(
            (boosted(&game) - 2.0).abs() < 1e-3,
            "twice the speed in one"
        );
        let run_speed = game.run_speed();
        h.run(&mut game, 120);
        assert_eq!(boosted(&game), config::BOOST_MAX, "and no more, held on");
        assert!(
            game.run_speed() > run_speed,
            "twice a run speed still rising"
        );
        h.input_mut().release_key(Key::Up);
        h.run(&mut game, 15);
        assert!(
            (boosted(&game) - 1.5).abs() < 1e-3,
            "halfway back in a quarter second"
        );
        h.run(&mut game, 15);
        assert_eq!(boosted(&game), 1.0, "all the way back in half");
        assert_eq!(game.state, GameState::Playing);
    }

    #[test]
    fn accelerating_covers_ground_faster_and_scores_faster() {
        let drive = |up: bool| {
            let (mut game, mut h) = started();
            clear_traffic(&game, &h);
            if up {
                h.input_mut().press_key(Key::Up);
            }
            h.run(&mut game, 120);
            assert_eq!(game.state, GameState::Playing);
            game.score()
        };
        let (cruising, accelerating) = (drive(false), drive(true));
        assert!(
            accelerating as f32 > cruising as f32 * 1.6,
            "{accelerating} against {cruising}"
        );
    }

    #[test]
    fn accelerating_leaves_traffic_cruising_at_the_runs_pace() {
        // Traffic cruises at its share of the run's speed, not of the player's
        // accelerated one: flooring it does not make the traffic speed up too.
        let (mut game, mut h) = started();
        h.input_mut().press_key(Key::Up);
        for _ in 0..240 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
            let pace = game.run_speed();
            for (_, driver) in h.world().query::<&Driver>().iter() {
                assert!(
                    driver.speed <= driver.share * pace + 1e-3,
                    "a car at {:.2}, over its {:.2} cruise",
                    driver.speed,
                    driver.share * pace
                );
            }
        }
    }

    #[test]
    fn a_bump_knocks_the_accelerating_out() {
        // A little into accelerating at the start, a side swipe is still only a
        // bump, and it drops the car back to the run's speed.
        let (game, _h, _, _) = swipe(0.0, 0.3);
        assert_eq!(game.state, GameState::Playing, "only a bump");
        assert!(game.bump_cooldown > 0.0, "the cars touched");
        assert_eq!(game.boost, 0.0, "the accelerating knocked out");
        assert_eq!(boosted(&game), 1.0);
    }

    #[test]
    fn accelerating_makes_every_hit_harder() {
        // Flat out, even at the start, a side swipe is fast enough to crash.
        let (game, _h, _, _) = swipe(0.0, 1.0);
        assert_eq!(game.state, GameState::Crashing, "a glancing hit, flat out");
    }

    /// Run `frames` steps, returning the highest and lowest the car's nose
    /// went, in degrees.
    fn rocking(game: &mut CarRunner, h: &mut Headless, frames: u32) -> (f32, f32) {
        let (mut high, mut low) = (f32::MIN, f32::MAX);
        for _ in 0..frames {
            h.run(game, 1);
            high = high.max(game.pitch.to_degrees());
            low = low.min(game.pitch.to_degrees());
        }
        (high, low)
    }

    #[test]
    fn accelerating_kicks_the_nose_up_and_easing_off_dips_it() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let (high, low) = rocking(&mut game, &mut h, 30);
        assert!(high.abs() < 1e-6 && low.abs() < 1e-6, "level without Up");

        // Floor it: the nose kicks up past where it holds, and holds there
        // while the speed builds...
        h.input_mut().press_key(Key::Up);
        let (kick, _) = rocking(&mut game, &mut h, 30);
        assert!(
            kick > config::SQUAT_DEG && kick < config::SQUAT_DEG * 1.3,
            "kicked up to {kick:.2}°"
        );
        let (_, held) = rocking(&mut game, &mut h, 30);
        assert!(
            (held - config::SQUAT_DEG).abs() < 0.5,
            "squatting at about {:.1}° while it builds: {held:.2}°",
            config::SQUAT_DEG
        );
        // ...then settles level once at full speed.
        rocking(&mut game, &mut h, 30);
        assert!(game.pitch.to_degrees().abs() < 0.2, "level at full speed");

        // Let go: the nose dips while it eases off, then settles level.
        h.input_mut().release_key(Key::Up);
        let (_, dip) = rocking(&mut game, &mut h, 30);
        assert!(dip < -config::SQUAT_DIP_DEG * 0.8, "dipped to {dip:.2}°");
        rocking(&mut game, &mut h, 40);
        assert!(game.pitch.to_degrees().abs() < 0.1, "level again");
        assert_eq!(game.state, GameState::Playing);
    }

    #[test]
    fn the_car_squats_on_its_rear_wheels_and_dips_on_its_front_ones() {
        // The drawn car rocks about the axle at the road, so its wheels stay
        // down: nose up about the rear axle, nose down about the front.
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let transform = |game: &CarRunner, h: &Headless| {
            h.world()
                .get::<&TransformComponent>(game.player.expect("spawned"))
                .expect("drawn")
                .transform
        };
        let at_axle =
            |t: &Transform, z: f32| t.position + t.rotation * Vec3::new(0.0, config::CAR_BOTTOM, z);
        let rear = config::WHEELBASE / 2.0;
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 20);
        let (t, road) = (transform(&game, &h), game.player_rotation());
        assert!(game.pitch > 0.0);
        assert!((t.rotation * Vec3::NEG_Z).y > 0.03, "the nose drawn up");
        let level = Transform {
            position: game.player_position(),
            rotation: road,
            ..t
        };
        assert!(
            at_axle(&t, rear).distance(at_axle(&level, rear)) < 1e-4,
            "rear wheels down"
        );
        assert!(
            at_axle(&t, -rear).y > at_axle(&level, -rear).y + 0.05,
            "front wheels up"
        );

        // Up to full speed and level, then let go: the nose dips.
        h.run(&mut game, 70);
        h.input_mut().release_key(Key::Up);
        for _ in 0..30 {
            h.run(&mut game, 1);
            if game.pitch.to_degrees() < -0.5 {
                break;
            }
        }
        assert!(game.pitch.to_degrees() < -0.5, "the nose dipped");
        let t = transform(&game, &h);
        let level = Transform {
            position: game.player_position(),
            rotation: game.player_rotation(),
            ..t
        };
        assert!(
            at_axle(&t, -rear).distance(at_axle(&level, -rear)) < 1e-4,
            "front wheels down"
        );
    }

    /// Every spark burst fired so far.
    fn sparks_fired(h: &Headless) -> Vec<stickshift_render_api::RecordedBurst> {
        h.renderer().bursts().to_vec()
    }

    /// Where a burst is on the road: along it, and across it.
    fn on_road(game: &CarRunner, at: Vec3) -> (f64, f32) {
        let (s, offset) = game.road.locate(game.road.plane(at), game.s);
        (s, offset as f32)
    }

    #[test]
    fn the_spark_emitter_throws_white_hot_streaks_that_bounce_off_the_road() {
        let (game, h) = started();
        let sparks = game.sparks.expect("created in init");
        let emitter = h.renderer().emitter(sparks).expect("live");
        let floor = emitter.params.floor.expect("sparks bounce");
        assert_eq!(floor.height, ROAD_SURFACE_Y, "off the road's surface");
        assert_eq!(emitter.params.blend, ParticleBlend::Additive);
        assert!(emitter.params.stretch > 0.0, "streaks");
        assert_eq!(emitter.params.inherit, 1.0, "they carry the car's speed");
        assert!(h.renderer().protocol_violations().is_empty());
    }

    #[test]
    fn a_bump_throws_sparks_from_where_the_cars_touch() {
        let (game, h, car, _) = swipe(10.0, 0.0);
        assert!(game.bump_cooldown > 0.0, "the cars touched");
        let fired = sparks_fired(&h);
        assert!(!fired.is_empty(), "sparks flew");
        let burst = fired[0];
        assert!(burst.count > 10, "{} sparks", burst.count);
        let player = game.car.offset;
        let other = driver_of(&h, car).car.offset;
        let (_, across) = on_road(&game, burst.position);
        assert!(
            across > player.min(other) && across < player.max(other),
            "between the cars: {across:.2} between {player:.2} and {other:.2}"
        );
        assert!(
            burst.velocity.length() > game.run_speed() * 0.9,
            "thrown off the moving car"
        );
    }

    #[test]
    fn a_guardrail_throws_sparks_at_the_rail() {
        let (mut game, mut h) = started();
        game.run_time = 10.0;
        clear_traffic(&game, &h);
        h.input_mut().press_key(Key::Right);
        for _ in 0..120 {
            h.run(&mut game, 1);
            if game.bump_cooldown > 0.0 {
                break;
            }
        }
        h.input_mut().release_key(Key::Right);
        let fired = sparks_fired(&h);
        assert!(!fired.is_empty(), "the rail threw sparks");
        let face = config::GUARDRAIL_X - config::GUARDRAIL_POST_HALF;
        let (_, across) = on_road(&game, fired[0].position);
        assert!(
            (across - face).abs() < 0.05,
            "at the rail's face: {across:.2}"
        );
    }

    #[test]
    fn a_harder_crash_throws_more_sparks() {
        let sparks_in = |run_time: f32| {
            let (mut game, mut h) = started();
            game.run_time = run_time;
            let speed = game.current_speed();
            let (car, half) = one_car(&game, &h, 0.0, speed * 0.4);
            let ahead = f64::from(game.player_car.footprint.y + half.y) + 0.5;
            {
                let mut driver = h.world().get::<&mut Driver>(car).expect("a traffic car");
                driver.s = game.s + ahead;
                game.car.offset = driver.car.offset;
            }
            for _ in 0..60 {
                h.run(&mut game, 1);
                if game.state != GameState::Playing {
                    break;
                }
            }
            assert_eq!(game.state, GameState::Crashing);
            while game.state == GameState::Crashing {
                h.run(&mut game, 1);
            }
            sparks_fired(&h).iter().map(|b| b.count).sum::<u32>()
        };
        let (gentle, hard) = (sparks_in(0.0), sparks_in(60.0));
        assert!(gentle > 0, "even a crash at the start throws some");
        assert!(hard > 3 * gentle, "{hard} against {gentle}");
    }

    #[test]
    fn a_rebase_carries_the_sparks_with_the_world() {
        let (mut game, mut h) = started();
        let origin = game.road.world(DVec2::ZERO, 0.0);
        let mut pilot = Autopilot::new();
        for _ in 0..20_000 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            if game.rebased_last_step {
                break;
            }
        }
        assert!(game.rebased_last_step, "the world rebased");
        let moved = game.road.world(DVec2::ZERO, 0.0) - origin;
        assert!(moved.length() > 100.0);
        assert!(
            (h.renderer().particle_shift() - moved).length() < 1e-2,
            "the sparks moved as far as the world: {:?} against {moved:?}",
            h.renderer().particle_shift()
        );
    }

    /// The rear tyres' emitters.
    fn tyres_of(game: &CarRunner) -> Tyres {
        game.tyres.expect("created in init")
    }

    /// An emitter's rate now.
    fn rate_of(h: &Headless, emitter: EmitterHandle) -> f32 {
        h.renderer().emitter(emitter).expect("live").params.rate
    }

    #[test]
    fn pressing_up_puffs_smoke_off_both_rear_tyres_that_thins_as_the_speed_builds() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let tyres = tyres_of(&game);
        let before = h.renderer().bursts().len();
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        let puffs: Vec<_> = h.renderer().bursts()[before..]
            .iter()
            .filter(|b| tyres.smoke.contains(&b.emitter))
            .copied()
            .collect();
        assert_eq!(puffs.len(), 2, "one puff off each rear tyre");
        assert!(puffs.iter().all(|p| p.count >= config::SMOKE_PUFF - 1));
        assert_eq!(puffs[0].params.blend, ParticleBlend::Alpha, "smoke covers");
        let (left, right) = (
            on_road(&game, puffs[0].position),
            on_road(&game, puffs[1].position),
        );
        assert!(
            left.0 < game.s && right.0 < game.s,
            "from behind the car's middle"
        );
        assert!(
            left.1 < game.car.offset && game.car.offset < right.1,
            "either side of it: {:.2} and {:.2} round {:.2}",
            left.1,
            right.1,
            game.car.offset
        );

        let early = rate_of(&h, tyres.smoke[0]);
        h.run(&mut game, 30);
        let later = rate_of(&h, tyres.smoke[0]);
        assert!(
            early > later && later > 0.0,
            "thinning: {early:.1} then {later:.1}"
        );
        h.run(&mut game, 40);
        assert_eq!(rate_of(&h, tyres.smoke[0]), 0.0, "none at full speed");
        let puffed = h.renderer().bursts().len();
        h.run(&mut game, 10);
        assert_eq!(
            h.renderer().bursts().len(),
            puffed,
            "held on, no more puffs"
        );
        h.input_mut().release_key(Key::Up);
        h.run(&mut game, 1);
        assert_eq!(rate_of(&h, tyres.smoke[0]), 0.0);
    }

    /// Thirty seconds into a run, in the left lane with the road clear: room to
    /// steer right.
    fn room_to_steer() -> (CarRunner, Headless) {
        let (mut game, h) = started();
        game.run_time = 30.0;
        clear_traffic(&game, &h);
        game.car = CarState {
            offset: -config::LANE_WIDTH,
            ..CarState::default()
        };
        (game, h)
    }

    /// Hold `key` for `frames`, returning the tyre marks' rate after each.
    fn hold(game: &mut CarRunner, h: &mut Headless, key: Key, frames: u32) -> Vec<f32> {
        let marks = tyres_of(game).marks[0];
        h.input_mut().press_key(key);
        let rates = (0..frames)
            .map(|_| {
                h.run(game, 1);
                rate_of(h, marks)
            })
            .collect();
        h.input_mut().release_key(key);
        rates
    }

    #[test]
    fn a_quick_lane_change_leaves_no_marks_but_holding_the_turn_does() {
        let (mut game, mut h) = room_to_steer();
        let marks = tyres_of(&game).marks[0];
        let tap = hold(&mut game, &mut h, Key::Right, 10);
        assert!(
            tap.iter().all(|&r| r == 0.0),
            "a quick lane change leaves none"
        );
        h.run(&mut game, 60);

        game.car = CarState {
            offset: -config::LANE_WIDTH,
            ..CarState::default()
        };
        let held = hold(&mut game, &mut h, Key::Right, 40);
        let first = held.iter().position(|&r| r > 0.0).expect("marks once held");
        // The wheels reach full lock in `STEER_RAMP_SECONDS`, then a quarter
        // second more.
        let expected = ((config::STEER_RAMP_SECONDS + config::SKID_AFTER) * 60.0) as usize;
        assert!(
            first.abs_diff(expected) <= 3,
            "marks from frame {first}, about {expected}"
        );
        assert!(
            held[39] > held[first] * 1.5,
            "darker (closer laid) the longer it is held: {:.0} then {:.0}",
            held[first],
            held[39]
        );
        h.run(&mut game, 1);
        assert_eq!(rate_of(&h, marks), 0.0, "let go, and the marks stop");
    }

    #[test]
    fn a_hard_flick_leaves_marks_sooner_than_a_fresh_turn() {
        let (mut game, mut h) = room_to_steer();
        game.car.offset = 0.0;
        hold(&mut game, &mut h, Key::Left, 18);
        let flick = hold(&mut game, &mut h, Key::Right, 30);
        let flicked = flick
            .iter()
            .position(|&r| r > 0.0)
            .expect("the flick marks");

        let (mut game, mut h) = room_to_steer();
        let fresh = hold(&mut game, &mut h, Key::Right, 30);
        let turned = fresh.iter().position(|&r| r > 0.0).expect("the turn marks");
        assert!(
            flicked + 5 < turned,
            "a flick marks from frame {flicked}, a fresh turn from {turned}"
        );
    }

    #[test]
    fn the_marks_lie_flat_on_the_road_under_the_rear_tyres() {
        let (mut game, mut h) = room_to_steer();
        hold(&mut game, &mut h, Key::Right, 5);
        let tyres = tyres_of(&game);
        for (i, emitter) in tyres.marks.into_iter().enumerate() {
            let mark = *h.renderer().emitter(emitter).expect("live");
            assert_eq!(
                mark.params.facing,
                ParticleFacing::Flat,
                "lying on the road"
            );
            assert_eq!(mark.params.blend, ParticleBlend::Alpha);
            assert_eq!(mark.params.inherit, 0.0, "staying where it is laid");
            assert!(
                (mark.position.y - (ROAD_SURFACE_Y + config::SKID_HEIGHT)).abs() < 1e-4,
                "just above the road"
            );
            assert!(
                mark.rotation.angle_between(game.player_rotation()) < 1e-4,
                "along the car"
            );
            let smoke = h.renderer().emitter(tyres.smoke[i]).expect("live").position;
            assert!(
                (Vec2::new(mark.position.x, mark.position.z) - Vec2::new(smoke.x, smoke.z))
                    .length()
                    < 1e-4,
                "under the same tyre as its smoke"
            );
        }
    }

    #[test]
    fn a_crash_stops_the_smoke_and_the_marks() {
        let (mut game, mut h) = started();
        game.run_time = 60.0;
        clear_traffic(&game, &h);
        h.input_mut().press_key(Key::Up);
        h.input_mut().press_key(Key::Right);
        for _ in 0..600 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        assert_eq!(game.state, GameState::Crashing, "into the rail");
        let tyres = tyres_of(&game);
        for emitter in tyres.smoke.into_iter().chain(tyres.marks) {
            assert_eq!(rate_of(&h, emitter), 0.0);
        }
    }

    /// Leave only the traffic cars `cars` on the road, each `(ahead, lane)`: that
    /// far ahead of the player, in the middle of that lane and staying there,
    /// cruising at `share` of the run's speed. Returns them and their bodies.
    fn cars_in_lanes(
        game: &CarRunner,
        h: &Headless,
        cars: &[(f64, usize)],
        share: f32,
    ) -> Vec<(Entity, Vec2)> {
        clear_traffic(game, h);
        let mut query = h.world().query::<(&mut Driver, &TrafficVariant)>();
        query
            .iter()
            .zip(cars)
            .map(|((entity, (driver, variant)), &(ahead, lane))| {
                driver.s = game.s + ahead;
                driver.lane = lane;
                driver.keep_lane(60.0);
                driver.bias = 0.0;
                driver.car = CarState {
                    offset: CarRunner::lane_x(lane),
                    ..CarState::default()
                };
                driver.speed = share * game.run_speed();
                driver.share = share;
                (entity, game.traffic_cars[variant.0].footprint)
            })
            .collect()
    }

    /// Drive on for `frames`, counting the near-miss bonuses paid.
    fn bonuses_paid(game: &mut CarRunner, h: &mut Headless, frames: u32) -> Vec<u32> {
        let mut paid = Vec::new();
        for _ in 0..frames {
            let before = game.bonuses.len();
            h.run(game, 1);
            assert_eq!(game.state, GameState::Playing, "a clean pass");
            if game.bonuses.len() > before {
                paid.push(game.bonuses.last().expect("just paid").points);
            }
        }
        paid
    }

    #[test]
    fn the_score_counts_the_runs_speed_and_doubles_the_moment_up_is_pressed() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let step = |game: &mut CarRunner, h: &mut Headless| {
            let before = game.points;
            h.run(game, 1);
            (game.points - before) as f32
        };
        let cruising = step(&mut game, &mut h);
        let expected = game.run_speed() * stickshift_core::FIXED_DT;
        assert!(
            (cruising - expected).abs() < 1e-3,
            "{cruising} a step, the run's speed"
        );
        h.input_mut().press_key(Key::Up);
        let doubled = step(&mut game, &mut h);
        assert!(game.doubled, "the ×2 is on");
        assert!(
            (doubled - 2.0 * game.run_speed() * stickshift_core::FIXED_DT).abs() < 1e-3,
            "exactly double from the first step: {doubled}"
        );
        h.run(&mut game, 90);
        let flat_out = step(&mut game, &mut h);
        assert!(
            (flat_out - 2.0 * game.run_speed() * stickshift_core::FIXED_DT).abs() < 1e-3,
            "and still exactly double flat out, not four times: {flat_out}"
        );
        h.input_mut().release_key(Key::Up);
        h.run(&mut game, 1);
        assert!(!game.doubled, "let go, the ×2 is off");

        // Thirty seconds in, the run is faster, and so is the score.
        let (mut later, mut h) = started();
        later.run_time = 30.0;
        clear_traffic(&later, &h);
        let faster = step(&mut later, &mut h);
        assert!(
            faster > cruising * 1.5,
            "{faster} a step against {cruising}"
        );
    }

    #[test]
    fn threading_between_two_cars_pays_a_bonus_once() {
        let (mut game, mut h) = started();
        let cars = cars_in_lanes(&game, &h, &[(5.0, 1), (5.0, 2)], 0.4);
        // On the lane line between them, as far from each as can be.
        let (left_edge, right_edge) = (
            CarRunner::lane_x(1) + cars[0].1.x,
            CarRunner::lane_x(2) - cars[1].1.x,
        );
        let gap = (right_edge - left_edge) / 2.0 - game.player_car.footprint.x;
        assert!(
            (0.0..=config::NEAR_MISS_GAP).contains(&gap),
            "the gap each side is {gap:.2}"
        );
        game.car.offset = (left_edge + right_edge) / 2.0;
        let paid = bonuses_paid(&mut game, &mut h, 90);
        assert_eq!(paid.len(), 1, "paid once: {paid:?}");
        assert!(
            (100..=105).contains(&paid[0]),
            "about 100 at the start: {}",
            paid[0]
        );
    }

    #[test]
    fn threading_between_a_car_and_the_guardrail_pays_too() {
        let (mut game, mut h) = started();
        let cars = cars_in_lanes(&game, &h, &[(5.0, 2)], 0.4);
        let face = config::GUARDRAIL_X - config::GUARDRAIL_POST_HALF;
        let car_edge = CarRunner::lane_x(2) + cars[0].1.x;
        game.car.offset = (car_edge + face) / 2.0;
        let gap = (face - car_edge) / 2.0 - game.player_car.footprint.x;
        assert!((0.0..=config::NEAR_MISS_GAP).contains(&gap), "gap {gap:.2}");
        assert_eq!(bonuses_paid(&mut game, &mut h, 90).len(), 1);
    }

    #[test]
    fn a_wide_gap_pays_nothing() {
        let (mut game, mut h) = started();
        cars_in_lanes(&game, &h, &[(5.0, 0), (5.0, 2)], 0.4);
        game.car.offset = CarRunner::lane_x(1);
        assert!(
            bonuses_paid(&mut game, &mut h, 90).is_empty(),
            "a lane's width each side"
        );
    }

    #[test]
    fn the_bonus_grows_with_the_runs_speed_and_doubles_while_up_is_held() {
        let (mut game, mut h) = started();
        game.run_time = 30.0;
        let cars = cars_in_lanes(&game, &h, &[(6.0, 1), (6.0, 2)], 0.4);
        game.car.offset =
            (CarRunner::lane_x(1) + cars[0].1.x + CarRunner::lane_x(2) - cars[1].1.x) / 2.0;
        h.input_mut().press_key(Key::Up);
        let mut paid = None;
        for _ in 0..90 {
            let before = game.bonuses.len();
            h.run(&mut game, 1);
            if game.bonuses.len() > before {
                let expected = config::NEAR_MISS_POINTS * game.run_speed() / config::SPEED
                    * config::SCORE_BOOST;
                let bonus = game.bonuses.last().expect("paid");
                assert_eq!(
                    bonus.kind,
                    BonusKind::Needle,
                    "its sign: threading the needle"
                );
                paid = Some((bonus.points, expected));
                break;
            }
        }
        let (points, expected) = paid.expect("a bonus");
        assert!(
            (points as f32 - expected).abs() <= 1.0,
            "{points} against {expected:.1}"
        );
        assert!(points > 300, "well over double the start's 100: {points}");
    }

    #[test]
    fn a_crash_takes_the_x2_away() {
        let (mut game, mut h) = started();
        let cars = cars_in_lanes(&game, &h, &[(4.0, 1)], 0.3);
        game.car.offset = CarRunner::lane_x(1);
        h.input_mut().press_key(Key::Up);
        for _ in 0..120 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        assert_eq!(game.state, GameState::Crashing, "into the back of it");
        assert!(!game.doubled, "no ×2 in a crash");
        let _ = cars;
    }

    /// The game's sounds.
    fn sounds_of(game: &CarRunner) -> Sounds {
        game.sounds.clone().expect("loaded in init")
    }

    /// One-shots played so far of any of `set`.
    fn plays_of_any(h: &Headless, set: &[SoundHandle]) -> u32 {
        set.iter().map(|&s| h.audio().one_shots_of(s)).sum()
    }

    #[test]
    fn holding_up_roars_the_engine_over_its_hum_and_chirps_the_tyres_once() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let (sounds, engine) = (sounds_of(&game), game.engine.expect("driving"));
        let level = |h: &Headless, layer| h.audio().layer_volume(layer);
        assert_eq!(
            level(&h, engine.hum),
            Some(config::ENGINE_HUM_VOLUME),
            "the hum"
        );
        assert_eq!(level(&h, engine.roar), Some(Volume::SILENT), "no roar yet");

        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        assert_eq!(
            level(&h, engine.roar),
            Some(config::ENGINE_ROAR_VOLUME),
            "a roar"
        );
        assert_eq!(plays_of_any(&h, &sounds.chirps), 1, "and a chirp");
        h.run(&mut game, 60);
        assert_eq!(
            plays_of_any(&h, &sounds.chirps),
            1,
            "once, however long it is held"
        );
        h.input_mut().release_key(Key::Up);
        h.run(&mut game, 1);
        assert_eq!(
            level(&h, engine.roar),
            Some(Volume::SILENT),
            "let go, it dies away"
        );
        assert_eq!(
            level(&h, engine.hum),
            Some(config::ENGINE_HUM_VOLUME),
            "the hum stays"
        );

        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        let chirped: Vec<u32> = sounds.chirps.iter().map(|&c| plays_of(&h, c)).collect();
        assert_eq!(
            chirped.iter().filter(|&&n| n == 1).count(),
            2,
            "a different chirp: {chirped:?}"
        );
    }

    #[test]
    fn the_tyres_skid_as_their_marks_begin_and_not_again_while_they_last() {
        let (mut game, mut h) = room_to_steer();
        let skids = sounds_of(&game).skids;
        hold(&mut game, &mut h, Key::Right, 10);
        assert_eq!(plays_of_any(&h, &skids), 0, "a quick lane change, no skid");
        h.run(&mut game, 60);
        game.car = CarState {
            offset: -config::LANE_WIDTH,
            ..CarState::default()
        };
        hold(&mut game, &mut h, Key::Right, 40);
        assert_eq!(plays_of_any(&h, &skids), 1, "one skid as the marks begin");
    }

    #[test]
    fn a_close_pass_honks_once_per_car_and_a_wide_one_does_not() {
        let (mut game, mut h) = started();
        let cars = cars_in_lanes(&game, &h, &[(5.0, 1), (5.0, 2)], 0.4);
        game.car.offset =
            (CarRunner::lane_x(1) + cars[0].1.x + CarRunner::lane_x(2) - cars[1].1.x) / 2.0;
        let horns = sounds_of(&game).horns;
        bonuses_paid(&mut game, &mut h, 90);
        assert_eq!(plays_of_any(&h, &horns), 2, "each car honks once");

        let (mut game, mut h) = started();
        cars_in_lanes(&game, &h, &[(5.0, 0), (5.0, 2)], 0.4);
        game.car.offset = CarRunner::lane_x(1);
        bonuses_paid(&mut game, &mut h, 90);
        assert_eq!(
            plays_of_any(&h, &sounds_of(&game).horns),
            0,
            "a lane away, no honk"
        );
    }

    /// Bring an ambulance on, the road kept clear meanwhile: due now, it comes
    /// as the next traffic car to spawn. Returns it (not one of those `known`
    /// already).
    fn an_ambulance(game: &mut CarRunner, h: &mut Headless, known: &[Entity]) -> Entity {
        game.ambulance_due = 0.0;
        for _ in 0..1200 {
            clear_traffic(game, h);
            h.run(game, 1);
            let found = h
                .world()
                .query::<&Ambulance>()
                .iter()
                .map(|(e, _)| e)
                .find(|e| !known.contains(e));
            if let Some(entity) = found {
                return entity;
            }
        }
        panic!("no ambulance came");
    }

    /// Pass `ambulance` as close as a car would honk at: it slow in the right
    /// lane a little ahead, the player's car just clear of its side, the rest
    /// of the road clear. Returns whether a heart rose over the car.
    fn pass_close(game: &mut CarRunner, h: &mut Headless, ambulance: Entity) -> bool {
        clear_traffic(game, h);
        let half = game.traffic_cars[config::AMBULANCE_CAR].footprint;
        {
            let mut driver = h
                .world()
                .get::<&mut Driver>(ambulance)
                .expect("on the road");
            driver.s = game.s + 5.0;
            driver.lane = 2;
            driver.keep_lane(60.0);
            driver.bias = 0.0;
            driver.car = CarState {
                offset: CarRunner::lane_x(2),
                ..CarState::default()
            };
            driver.speed = 0.4 * game.run_speed();
            driver.share = 0.4;
        }
        game.car.offset = CarRunner::lane_x(2) - half.x - game.player_car.footprint.x - 0.3;
        let mut heart = false;
        for _ in 0..90 {
            h.run(game, 1);
            assert_eq!(game.state, GameState::Playing, "a clean pass");
            heart |= game.bonuses.iter().any(|b| b.kind == BonusKind::Life);
        }
        heart
    }

    #[test]
    fn passing_an_ambulance_close_hands_over_a_spare_life_once_if_none_is_held() {
        let (mut game, mut h) = started();
        let ambulance = an_ambulance(&mut game, &mut h, &[]);
        let variant = h
            .world()
            .get::<&TrafficVariant>(ambulance)
            .expect("a car")
            .0;
        assert_eq!(variant, config::AMBULANCE_CAR, "drawn as the ambulance");
        let horns = sounds_of(&game).horns;

        // Passed close, holding none: it hands over its spare life, and a heart
        // rises over the car. It does not honk.
        assert_eq!(game.lives, 0);
        let heart = pass_close(&mut game, &mut h, ambulance);
        assert_eq!(game.lives, 1, "a spare life picked up");
        assert!(h.world().get::<&Ambulance>(ambulance).expect("it").given);
        assert!(heart, "a heart over the car");
        assert_eq!(plays_of_any(&h, &horns), 0, "no honk from it");

        // The same ambulance again, the life spent meanwhile: it has none left.
        game.lives = 0;
        assert!(!pass_close(&mut game, &mut h, ambulance));
        assert_eq!(game.lives, 0, "one each");

        // Another, holding one already: nothing happens, and it keeps its own.
        game.lives = 1;
        let other = an_ambulance(&mut game, &mut h, &[ambulance]);
        assert!(!pass_close(&mut game, &mut h, other));
        assert_eq!(game.lives, 1, "one is all the player can carry");
        assert!(!h.world().get::<&Ambulance>(other).expect("it").given);
        assert_eq!(plays_of_any(&h, &horns), 0, "and no honk");
    }

    #[test]
    fn an_ambulance_comes_every_so_often_and_its_clock_runs_on_across_runs() {
        let every = 6.0;
        let (mut game, mut h) = start(CarRunner::new().with_ambulance_every(every));
        assert_eq!(game.ambulance_due, every);
        // Along a clear road for half a minute, ambulances keep coming, each
        // the next car to spawn once its time is up.
        let mut seen: HashSet<Entity> = HashSet::new();
        let mut came = Vec::new();
        for frame in 0..(30.0 / stickshift_core::FIXED_DT) as u32 {
            let due = game.ambulance_due;
            clear_traffic(&game, &h);
            h.run(&mut game, 1);
            for (entity, _) in h.world().query::<&Ambulance>().iter() {
                if seen.insert(entity) {
                    came.push(frame as f32 * stickshift_core::FIXED_DT);
                    assert!(due <= stickshift_core::FIXED_DT, "only once due: {due}");
                    assert!(game.ambulance_due > every - 0.1, "the next as long again");
                }
            }
        }
        assert!(came.len() >= 3, "came at {came:?}");
        for pair in came.windows(2) {
            assert!(pair[1] - pair[0] >= every - 0.1, "came at {came:?}");
        }
        // And a new run does not set its clock back.
        game.state = GameState::GameOver;
        let due = game.ambulance_due;
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert!((game.ambulance_due - (due - stickshift_core::FIXED_DT)).abs() < 0.05);
    }

    #[test]
    fn long_vehicles_drive_in_the_traffic_slower_than_the_rest_keeping_to_the_right() {
        let long = config::FIRST_LONG_VEHICLE
            ..config::FIRST_LONG_VEHICLE + config::LONG_VEHICLE_ASSETS.len();
        let (mut seen, mut kinds, mut traffic) = (HashSet::new(), HashSet::new(), HashSet::new());
        let mut shares: Vec<f32> = Vec::new();
        drive_with(60 * 120, |game, h| {
            for (entity, (driver, variant)) in
                h.world().query::<(&Driver, &TrafficVariant)>().iter()
            {
                if variant.0 <= config::RIVAL_CAR {
                    traffic.insert(entity);
                }
                if !long.contains(&variant.0) || !seen.insert(entity) {
                    continue;
                }
                traffic.insert(entity);
                kinds.insert(variant.0);
                shares.push(driver.share);
                // Slower than any of the rest, keeping right, never taking an
                // exit; come in the rightmost lane it may join.
                let (least, most) = config::LONG_VEHICLE_SHARE;
                assert!(
                    (least..=most).contains(&driver.share),
                    "share {}",
                    driver.share
                );
                assert!(driver.share < config::TRAFFIC_SHARE_MIN);
                assert_eq!(driver.home, Some(config::LANES - 1), "keeps to the right");
                assert!(!driver.exits, "never takes an exit");
                let joinable = lanes::joinable(&game.road, driver.s);
                let rightmost = (0..config::LANES).rev().find(|&l| joinable[l]);
                assert_eq!(Some(driver.lane), rightmost, "come on the right");
            }
        });
        let share = seen.len() as f32 / traffic.len() as f32;
        assert!(kinds.len() >= 3, "buses and trucks: {kinds:?}");
        // Each at its own speed, across the range.
        let (least, most) = config::LONG_VEHICLE_SHARE;
        let spread = shares.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b))
            - shares.iter().fold(f32::INFINITY, |a, &b| a.min(b));
        assert!(spread > (most - least) * 0.5, "shares {shares:?}");
        assert!(
            (0.07..0.3).contains(&share),
            "{} of {} cars long",
            seen.len(),
            traffic.len()
        );
    }

    #[test]
    fn long_vehicles_drive_the_other_carriageway_too_on_its_right_and_never_off_it() {
        // On a two-way road, the other carriageway's traffic has its buses and
        // trucks too: on its own right, in the rightmost lane it may join, and
        // they never take its exits, which the rest of its traffic does.
        let (mut game, mut h) = start(CarRunner::new().with_level(1, true));
        let long = config::FIRST_LONG_VEHICLE
            ..config::FIRST_LONG_VEHICLE + config::LONG_VEHICLE_ASSETS.len();
        let mut pilot = Autopilot::new();
        let mut seen = HashSet::new();
        let mut exiting = 0;
        for _ in 0..60 * 120 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            for (_, (rider, variant)) in h.world().query::<(&RampRider, &TrafficVariant)>().iter() {
                if rider.mirrored {
                    assert!(!long.contains(&variant.0), "model {} off it", variant.0);
                    exiting += 1;
                }
            }
            for (entity, (oncoming, variant)) in
                h.world().query::<(&Oncoming, &TrafficVariant)>().iter()
            {
                if !long.contains(&variant.0) || !seen.insert(entity) {
                    continue;
                }
                let driver = &oncoming.driver;
                assert!(driver.share < config::TRAFFIC_SHARE_MIN);
                assert_eq!(driver.home, Some(config::LANES - 1));
                assert!(!driver.exits);
                let rightmost = (0..config::LANES)
                    .rev()
                    .find(|&l| lanes::joinable(&game.road, driver.s)[l]);
                assert_eq!(Some(driver.lane), rightmost, "on its right");
            }
        }
        assert!(
            seen.len() >= 2,
            "{} long vehicles came the other way",
            seen.len()
        );
        assert!(exiting > 0, "the rest of its traffic takes its exits");
    }

    #[test]
    fn a_car_taking_an_exit_speeds_up_from_the_split_to_the_runs_speed_by_the_barrels() {
        // Along a drive past many exits: a car in an exit's lane comes to the
        // split (where the lane's yellow lines part in a V) at its own speed,
        // speeds up from there to be at the run's speed by the gore's nose,
        // where the crash cushion's barrels stand, holds it for the first 100
        // feet of its ramp, and only then eases off along it.
        let (mut game, mut h) = start(CarRunner::new().with_cops(CopSettings {
            most: 0,
            every: 600.0,
        }));
        let mut pilot = Autopilot::new();
        let window = f64::from(config::RAMP_PACE_DISTANCE);
        let shape = lanes::shape();
        let stretch = shape.nose_u() - shape.diverge();
        let (mut at_split, mut slow_at_split) = (0, 0);
        let (mut taken, mut held, mut eased) = (0, 0, 0);
        let mut seen: HashSet<Entity> = HashSet::new();
        for _ in 0..60 * 150 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                continue;
            }
            let pace = game.run_speed();
            for (_, driver) in h.world().query::<&Driver>().without::<&Cop>().iter() {
                let Some((lane, left)) = lanes::nearing_exit(&game.road, driver.s) else {
                    continue;
                };
                if driver.lane == lane && driver.exits && left > stretch - 3.0 {
                    at_split += 1;
                    if driver.speed < 0.85 * pace {
                        slow_at_split += 1;
                    }
                }
            }
            for (entity, rider) in h.world().query::<&RampRider>().iter() {
                if rider.ramp != Ramp::Exit || rider.mirrored {
                    continue;
                }
                let along = rider.t - rider.from;
                if seen.insert(entity) {
                    // Just past the barrels: at about the run's speed.
                    assert!(
                        rider.speed > 0.9 * pace,
                        "left at {} of {pace}",
                        rider.speed
                    );
                    taken += 1;
                } else if along < window - 1.0 {
                    assert!(
                        rider.speed > 0.9 * pace,
                        "{along} down: {} of {pace}",
                        rider.speed
                    );
                    held += 1;
                } else if along > window + 20.0 && rider.speed < 0.85 * pace {
                    eased += 1;
                }
            }
        }
        assert!(
            at_split > 0 && slow_at_split > 0,
            "came to the split at its own speed: {slow_at_split} of {at_split}"
        );
        assert!(taken > 3, "cars took exits: {taken}");
        assert!(held > 0 && eased > 0, "held {held}, eased {eased}");
    }

    #[test]
    fn neither_a_long_vehicle_nor_an_ambulance_ever_takes_an_exit() {
        // A long drive past many exits, an ambulance every few seconds: none of
        // them ever goes down a ramp, and some of them meet an exit-only lane
        // on the way and leave it.
        let (mut game, mut h) = start(CarRunner::new().with_ambulance_every(5.0));
        let mut pilot = Autopilot::new();
        let mut met = 0;
        let mut exiting_traffic = 0;
        for _ in 0..60 * 150 {
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            for (_, (_, variant)) in h.world().query::<(&RampRider, &TrafficVariant)>().iter() {
                assert!(
                    variant.0 < config::AMBULANCE_CAR,
                    "model {} down a ramp",
                    variant.0
                );
                exiting_traffic += 1;
            }
            for (_, (driver, variant)) in h.world().query::<(&Driver, &TrafficVariant)>().iter() {
                if variant.0 < config::AMBULANCE_CAR || !game.road.holds(driver.s) {
                    continue;
                }
                if !lanes::joinable(&game.road, driver.s)[driver.lane] {
                    met += 1;
                }
                // Out of the exit's lane before it leaves.
                assert!(
                    lanes::open(&game.road, driver.s)[driver.lane] || driver.wrecked,
                    "model {} in lane {} where it is gone",
                    variant.0,
                    driver.lane
                );
            }
        }
        assert!(exiting_traffic > 0, "the rest of the traffic takes exits");
        assert!(met > 0, "some met an exit-only lane");
    }

    #[test]
    fn a_bump_thuds_and_does_not_crash() {
        let (game, h, _, _) = swipe(10.0, 0.0);
        assert_eq!(game.state, GameState::Playing);
        let sounds = sounds_of(&game);
        assert_eq!(plays_of(&h, sounds.bump), 1, "a thud");
        assert_eq!(crashes_heard(&game, &h), 0, "and no crash");
    }

    /// Run into the back of a slow car `run_time` seconds into a run, until
    /// the crash begins.
    fn rear_end_at(run_time: f32) -> (CarRunner, Headless) {
        let (mut game, mut h) = started();
        game.run_time = run_time;
        let speed = game.current_speed();
        let (car, half) = one_car(&game, &h, 0.0, speed * 0.4);
        let ahead = f64::from(game.player_car.footprint.y + half.y) + 0.5;
        {
            let mut driver = h.world().get::<&mut Driver>(car).expect("a traffic car");
            driver.s = game.s + ahead;
            game.car.offset = driver.car.offset;
        }
        for _ in 0..60 {
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
        }
        assert_eq!(game.state, GameState::Crashing);
        (game, h)
    }

    #[test]
    fn crash_tiers_follow_how_hard_the_hit_was() {
        let [medium, high] = config::CRASH_TIERS;
        assert_eq!(CrashTier::of(config::CRASH_MAGNITUDE), CrashTier::Low);
        assert_eq!(CrashTier::of(medium - 0.01), CrashTier::Low);
        assert_eq!(CrashTier::of(medium), CrashTier::Medium);
        assert_eq!(CrashTier::of(high), CrashTier::High);
        assert_eq!(CrashTier::of(90.0), CrashTier::High);
    }

    #[test]
    fn a_low_crash_crunches_and_steams_and_the_engine_stops() {
        let (game, h) = rear_end_at(0.0);
        let sounds = sounds_of(&game);
        assert_eq!(game.crash_tier, Some(CrashTier::Low));
        assert_eq!(plays_of(&h, sounds.crash_low), 1, "a crunch");
        assert_eq!(plays_of(&h, sounds.crash_high), 0);
        let fx = game.wreck_fx.expect("created in init");
        let rate = |e| h.renderer().emitter(e).expect("live").params.rate;
        assert_eq!(rate(fx.steam), config::STEAM_RATE, "steaming");
        assert_eq!((rate(fx.smoke), rate(fx.flames)), (0.0, 0.0), "not smoking");
        assert!(game.engine.is_none(), "the engine has stopped");
        assert_eq!(h.audio().layer_count(), 1, "only the traffic is left");
    }

    #[test]
    fn a_medium_crash_smokes_and_a_high_one_burns_too() {
        let (game, h) = rear_end_at(25.0);
        assert_eq!(game.crash_tier, Some(CrashTier::Medium));
        let fx = game.wreck_fx.expect("created in init");
        let rate = |h: &Headless, e| h.renderer().emitter(e).expect("live").params.rate;
        assert_eq!(rate(&h, fx.smoke), config::WRECK_SMOKE_RATE, "black smoke");
        assert_eq!((rate(&h, fx.steam), rate(&h, fx.flames)), (0.0, 0.0));
        assert_eq!(plays_of(&h, sounds_of(&game).crash_high), 1, "a smash");

        let (game, h) = rear_end_at(60.0);
        assert_eq!(game.crash_tier, Some(CrashTier::High));
        assert_eq!(rate(&h, fx.smoke), config::WRECK_SMOKE_RATE, "black smoke");
        assert_eq!(rate(&h, fx.flames), config::FLAME_RATE, "and flames");
        assert_eq!(rate(&h, fx.steam), 0.0);
    }

    #[test]
    fn the_wreck_burns_under_its_bonnet_as_it_moves_and_a_replay_puts_it_out() {
        let (mut game, mut h) = rear_end_at(60.0);
        let fx = game.wreck_fx.expect("created in init");
        let mut furthest = 0.0f32;
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
            let car = game
                .wreck
                .as_ref()
                .and_then(Wreck::player)
                .expect("wrecked");
            let (position, _) = car.transform(&game.road);
            let fire = h.renderer().emitter(fx.flames).expect("live").position;
            furthest = furthest.max(fire.distance(position));
        }
        assert!(
            furthest < 2.0,
            "always at the car: {furthest:.2} away at most"
        );
        h.run(&mut game, 60);
        let rate = |h: &Headless, e| h.renderer().emitter(e).expect("live").params.rate;
        assert_eq!(
            rate(&h, fx.flames),
            config::FLAME_RATE,
            "still burning at game over"
        );

        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        // Put out, and its smoke and flames already in the air gone with it:
        // the emitters that made them let go of, fresh ones, unlit, in their
        // place.
        for emitter in [fx.steam, fx.smoke, fx.flames] {
            assert!(h.renderer().destroyed_emitters().contains(&emitter));
            assert!(h.renderer().emitter(emitter).is_none(), "let go of");
        }
        let fresh = game.wreck_fx.expect("fresh ones");
        for emitter in [fresh.steam, fresh.smoke, fresh.flames] {
            assert_eq!(rate(&h, emitter), 0.0, "unlit");
        }
        assert!(
            h.renderer().protocol_violations().is_empty(),
            "{:?}",
            h.renderer().protocol_violations()
        );
        assert_eq!(game.crash_tier, None);
        assert!(game.engine.is_some(), "and the engine is running again");
        // The next crash lights the fresh ones.
        let (game, h) = rear_end_at(60.0);
        let fx = game.wreck_fx.expect("its emitters");
        assert_eq!(rate(&h, fx.flames), config::FLAME_RATE);
    }

    #[test]
    fn a_crash_at_top_speed_leaves_standing_what_the_camera_can_see() {
        // Up held at top speed, into the back of a car: one going nearly as
        // fast, and the wreck slides on far ahead of the camera drifting to
        // a stop; or one going slowly, and it stops dead, the camera carried
        // on past it, turned to look back at it.
        for (ratio, what) in [(0.85, "slid on ahead"), (0.2, "passed by the camera")] {
            let (mut game, mut h) = started();
            game.run_time = 600.0;
            h.input_mut().press_key(Key::Up);
            h.run(&mut game, 90);
            let speed = game.current_speed();
            let (car, half) = one_car(&game, &h, 0.0, speed * ratio);
            let ahead = f64::from(game.player_car.footprint.y + half.y) + 0.5;
            {
                let mut driver = h.world().get::<&mut Driver>(car).expect("a traffic car");
                driver.s = game.s + ahead;
                game.car.offset = driver.car.offset;
            }
            for _ in 0..120 {
                h.run(&mut game, 1);
                if game.state != GameState::Playing {
                    break;
                }
            }
            h.input_mut().release_key(Key::Up);
            assert_eq!(game.state, GameState::Crashing, "{what}");
            let (mut most, mut kept, mut gap) = (0.0f64, 0, 0.0f32);
            let mut start = game.road.start();
            while game.state == GameState::Crashing {
                // What stands in the camera's view (buildings, walls, the
                // road's pieces and the street lights)...
                let camera = h.camera();
                let (eye, look) = (
                    camera.position(),
                    (camera.target() - camera.position()).normalize(),
                );
                let world = h.world();
                let stands = |e: Entity| {
                    world.get::<&BuildingVariant>(e).is_ok()
                        || world.get::<&WallTag>(e).is_ok()
                        || world.get::<&RoadTag>(e).is_ok()
                        || world.get::<&StreetlightTag>(e).is_ok()
                };
                let seen: Vec<Entity> = world
                    .query::<&TransformComponent>()
                    .iter()
                    .filter(|&(e, t)| {
                        let to = t.transform.position - eye;
                        let ahead = to.dot(look);
                        stands(e)
                            && ahead > 0.0
                            && ahead < 120.0
                            && (to - look * ahead).length() < ahead
                    })
                    .map(|(e, _)| e)
                    .collect();
                h.run(&mut game, 1);
                most = most.max(game.camera_lag);
                gap = gap.max(eye.distance(game.player_position()));
                // ...is still there the next frame, however far apart the
                // wreck and the camera have come.
                if game.state == GameState::Crashing {
                    kept += seen.len();
                    for e in seen {
                        assert!(h.world().contains(e), "{what}: {e:?} went in view");
                    }
                    let despawn = h.scene().config().despawn_behind;
                    assert!(despawn >= config::DESPAWN_BEHIND + game.camera_lag as f32);
                    // And the road kept past all the stream keeps, wherever
                    // the road heads: cut, so far back along it that a car
                    // kept there can still ask where the road is...
                    let reach = f64::from(despawn)
                        / f64::from(config::CURVE_HEADING_LIMIT_DEG)
                            .to_radians()
                            .cos();
                    if game.road.start() > start {
                        assert!(
                            game.s - game.road.start() >= reach,
                            "{what}: the road cut {:.0} back, the stream reaching {reach:.0}",
                            game.s - game.road.start()
                        );
                    }
                    // ...and every car still about on it.
                    for (_, driver) in h.world().query::<&Driver>().iter() {
                        assert!(driver.s >= game.road.start(), "{what}: a car off the road");
                    }
                }
                start = game.road.start();
            }
            assert!(gap > 40.0, "{what}: far from the camera, {gap:.0}");
            assert!(most > 20.0, "{what}: kept further back, {most:.0}");
            assert!(kept > 100, "{what}: things in view to keep, {kept}");
            // A new run: the camera back behind the car, the usual margins.
            h.run(&mut game, 30);
            tap(&mut game, &mut h, Key::Space);
            assert_eq!(game.state, GameState::Playing);
            assert_eq!(game.camera_lag, 0.0);
            assert_eq!(h.scene().config().despawn_behind, config::DESPAWN_BEHIND);
        }
    }

    /// The player's speed as a share of the run's.
    fn braked(game: &CarRunner) -> f32 {
        game.current_speed() / game.run_speed()
    }

    /// Drive one frame and return the HUD quads it drew, in order.
    fn hud_frame(game: &mut CarRunner, h: &mut Headless) -> Vec<OverlayQuad> {
        let before = h.renderer().overlay_quad_count();
        h.run(game, 1);
        h.renderer().overlay_quads()[before..].to_vec()
    }

    /// How far the chase camera is from the car.
    fn camera_gap(game: &CarRunner, h: &Headless) -> f32 {
        h.camera().position().distance(game.player_position())
    }

    #[test]
    fn holding_down_slows_the_car_and_letting_go_restores_its_speed_in_a_second() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        assert_eq!(braked(&game), 1.0);
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 6);
        assert!((braked(&game) - 0.9).abs() < 1e-3, "{}", braked(&game));
        h.run(&mut game, 6);
        assert!((braked(&game) - 0.8).abs() < 1e-3, "{}", braked(&game));
        // Let go at 0.2 s: the brakes come off over a second, so 0.4 of the
        // way on takes 0.4 s to come off.
        h.input_mut().release_key(Key::Down);
        h.run(&mut game, 15);
        assert!((braked(&game) - 0.925).abs() < 1e-3, "{}", braked(&game));
        h.run(&mut game, 10);
        assert_eq!(braked(&game), 1.0, "back to the run's speed");
        assert_eq!(game.state, GameState::Playing, "never held too long");
        assert_eq!(game.brake, 0.0);

        // Held to 0.3 s, at 70% of its speed; any longer is too long.
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 17);
        assert_eq!(game.state, GameState::Playing);
        assert!((braked(&game) - (1.0 - 0.5 * 17.0 / 30.0)).abs() < 1e-3);
        h.run(&mut game, 3);
        assert_eq!(game.state, GameState::Crashing, "held past 0.3 s");
        assert!(game.ram.is_some(), "the camera runs into the car");
        assert!(
            braked(&game) > 0.65 && braked(&game) < 0.72,
            "about 70% of its speed: {}",
            braked(&game)
        );
    }

    #[test]
    fn braking_beats_accelerating() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 30);
        assert!(game.boost > 0.4 && game.doubled);
        h.input_mut().press_key(Key::Down);
        let before = game.current_speed();
        h.run(&mut game, 15);
        assert!(game.current_speed() < before, "slowing with both held");
        assert!(!game.doubled, "and no double score");
        assert!(game.boost < 0.2, "the boost draining");
    }

    #[test]
    fn braking_brings_the_car_back_toward_the_camera_but_not_too_close() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        h.run(&mut game, 30);
        let usual = camera_gap(&game, &h);
        h.input_mut().press_key(Key::Down);
        let mut nearest = usual;
        for _ in 0..15 {
            h.run(&mut game, 1);
            nearest = nearest.min(camera_gap(&game, &h));
        }
        h.input_mut().release_key(Key::Down);
        for _ in 0..30 {
            h.run(&mut game, 1);
            nearest = nearest.min(camera_gap(&game, &h));
        }
        assert!(
            nearest < usual - 1.0,
            "closer: {nearest:.2} from {usual:.2}"
        );
        assert!(
            nearest > usual * 0.6,
            "not too close: {nearest:.2} from {usual:.2}"
        );
        h.run(&mut game, 60);
        assert!(
            (camera_gap(&game, &h) - usual).abs() < 0.3,
            "back where it was"
        );
    }

    #[test]
    fn braking_dives_the_nose_and_it_lifts_as_the_brakes_come_off() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        h.input_mut().press_key(Key::Down);
        let (_, dive) = rocking(&mut game, &mut h, 15);
        assert!(
            dive < -config::BRAKE_DIVE_DEG * 0.9,
            "the nose dived to {dive:.2}°"
        );
        h.input_mut().release_key(Key::Down);
        let (lift, _) = rocking(&mut game, &mut h, 30);
        assert!(
            lift > config::BRAKE_REBOUND_DEG * 0.8,
            "it lifted to {lift:.2}°"
        );
        rocking(&mut game, &mut h, 60);
        assert!(game.pitch.to_degrees().abs() < 0.2, "level again");
    }

    #[test]
    fn braking_marks_the_road_and_screeches_while_held() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let marks = game.tyres.expect("tyres").marks;
        let rate = |h: &Headless| h.renderer().emitter(marks[0]).expect("live").params.rate;
        let layers = h.audio().layer_count();
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 6);
        let light = rate(&h);
        assert!(light > 0.0, "marks as it brakes");
        h.run(&mut game, 9);
        assert!(rate(&h) > light, "darker the harder it brakes");
        let screech = game.screech.expect("the brakes screech");
        assert_eq!(h.audio().layer_count(), layers + 1);
        let skids = &game.sounds.as_ref().expect("sounds").skids;
        assert!(skids.contains(&h.audio().layer_sound(screech).expect("playing")));
        assert_eq!(
            plays_of_any(&h, skids),
            0,
            "no steering skid on top of the screech"
        );
        h.input_mut().release_key(Key::Down);
        h.run(&mut game, 2);
        assert!(game.screech.is_none(), "quiet once let go");
        assert_eq!(rate(&h), 0.0, "and no more marks");
    }

    #[test]
    fn braking_too_long_runs_the_camera_into_the_car_and_cracks_its_lens() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        h.run(&mut game, 30);
        let score = game.score();
        h.input_mut().press_key(Key::Down);
        let mut frames = 0;
        while game.state == GameState::Playing {
            h.run(&mut game, 1);
            frames += 1;
            assert!(frames <= 19, "it should end just past 0.3 s held");
        }
        assert_eq!(game.state, GameState::Crashing);
        let ram = game.ram.expect("the camera runs at the car");
        assert_eq!(ram.cracked, None, "not yet cracked");
        let crunch = game.sounds.as_ref().expect("sounds").crash_low;
        assert_eq!(plays_of(&h, crunch), 0);

        // It rushes in, and cracks against the car, the car still in view in
        // front of it.
        let mut gap = camera_gap(&game, &h);
        while game.cracked().is_none() {
            h.run(&mut game, 1);
            let now = camera_gap(&game, &h);
            assert!(now < gap + 1e-3, "rushing in: {now:.2} after {gap:.2}");
            gap = now;
        }
        assert_eq!(plays_of(&h, crunch), 1, "the crunch, once");
        let [behind, above] = config::CAMERA_RAMMED;
        assert!(
            (gap - behind.hypot(above)).abs() < 0.5,
            "against the car: {gap:.2}"
        );
        let clip = h.camera().view_projection_matrix() * game.player_position().extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(clip.w > config::CAMERA_NEAR + 1.0, "in front of the lens");
        assert!(ndc.x.abs() < 0.8 && ndc.y.abs() < 0.9, "in view: {ndc:?}");
        assert!(game.engine.is_none() && game.screech.is_none(), "all quiet");

        // The cracked glass over the scene, first of the HUD, and a flash.
        let texture = game.crack_texture.expect("uploaded");
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(quads[0].fill, OverlayFill::Textured(texture));
        assert!(
            quads[1].fill == OverlayFill::Solid && quads[1].color[0] == 1.0,
            "the flash"
        );

        // Everything stops; the score with it; then the game-over screen,
        // the lens still cracked.
        let at = game.s;
        h.run(&mut game, 30);
        assert_eq!(game.s, at, "everything stopped");
        assert_eq!(game.score(), game.score().max(score));
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
        }
        assert_eq!(game.state, GameState::GameOver);
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(
            quads[0].fill,
            OverlayFill::Textured(texture),
            "still cracked"
        );

        // A replay mends it.
        h.input_mut().release_key(Key::Down);
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Playing);
        assert!(game.ram.is_none() && game.brake == 0.0 && !game.brake_lit);
        let quads = hud_frame(&mut game, &mut h);
        assert!(!quads
            .iter()
            .any(|q| q.fill == OverlayFill::Textured(texture)));
    }

    #[test]
    fn braking_lets_traffic_ahead_pull_away_and_traffic_behind_never_catch_up() {
        let (mut game, mut h) = started();
        h.run(&mut game, 120);
        let mut faster_ahead = false;
        for _ in 0..6 {
            h.input_mut().press_key(Key::Down);
            // Just short of too long: down to about 72% of its speed.
            for _ in 0..17 {
                h.run(&mut game, 1);
                if game.state != GameState::Playing {
                    return;
                }
                let mine = game.current_speed();
                for (_, driver) in h.world().query::<&Driver>().iter() {
                    if driver.wrecked || !game.road.holds(driver.s) {
                        continue;
                    }
                    if driver.s < game.s {
                        assert!(
                            driver.speed <= mine + 1e-3,
                            "a car behind at {:.2}, faster than the player's {mine:.2}",
                            driver.speed
                        );
                    } else if driver.speed > mine + 1e-3 {
                        faster_ahead = true;
                    }
                }
            }
            h.input_mut().release_key(Key::Down);
            h.run(&mut game, 60);
        }
        assert!(
            faster_ahead,
            "braking, some car ahead kept a speed above the player's"
        );
    }

    #[test]
    fn braking_again_before_the_speed_is_back_leaves_less_time() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        // Brake 0.2 s (0.4 of the way on), let go 0.2 s (0.2 still on)...
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 12);
        h.input_mut().release_key(Key::Down);
        h.run(&mut game, 12);
        assert!((game.brake - 0.2).abs() < 1e-3, "{}", game.brake);
        // ...and brake again: a third of the 0.3 s it allows is used, and held
        // on past the rest, the camera runs into the car.
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 11);
        assert_eq!(game.state, GameState::Playing, "not yet");
        h.run(&mut game, 3);
        assert_eq!(
            game.state,
            GameState::Crashing,
            "0.23 s held is too long now"
        );
        assert!(game.ram.is_some());
    }

    #[test]
    fn the_brake_lights_glow_red_while_braking() {
        let (mut game, mut h) = started();
        clear_traffic(&game, &h);
        let player_tail_lights = |game: &CarRunner, h: &Headless, from: usize| {
            let meshes: Vec<MeshHandle> = game
                .player_car
                .parts_glowing_as(Glow::TailLight)
                .map(|part| part.mesh)
                .collect();
            assert!(!meshes.is_empty(), "the car has tail lights");
            h.renderer().draws()[from..]
                .iter()
                .filter(|d| meshes.contains(&d.mesh))
                .map(|d| d.material.emissive)
                .collect::<Vec<_>>()
        };
        let seen = h.renderer().draw_count();
        h.run(&mut game, 1);
        let off = player_tail_lights(&game, &h, seen);
        assert!(
            off.iter().all(|e| *e != config::BRAKE_LIGHT_GLOW),
            "off to start with"
        );
        h.input_mut().press_key(Key::Down);
        let seen = h.renderer().draw_count();
        h.run(&mut game, 1);
        let on = player_tail_lights(&game, &h, seen);
        assert!(
            !on.is_empty() && on.iter().all(|e| *e == config::BRAKE_LIGHT_GLOW),
            "{on:?}"
        );
        h.input_mut().release_key(Key::Down);
        let seen = h.renderer().draw_count();
        h.run(&mut game, 1);
        let off = player_tail_lights(&game, &h, seen);
        assert!(
            off.iter().all(|e| *e != config::BRAKE_LIGHT_GLOW),
            "off once let go"
        );
    }

    #[test]
    fn at_night_the_brake_lights_glow_red_on_the_road_behind() {
        let (mut game, mut h) =
            start(CarRunner::new().with_time_of_day(TimeOfDay::Fixed(Phase::Night)));
        clear_traffic(&game, &h);
        let red = |game: &CarRunner, h: &Headless| -> Vec<Light> {
            game.night_lights(h.world(), 1.0)
                .into_iter()
                .filter(|l| l.color == config::BRAKE_CAST_COLOR)
                .collect()
        };
        assert!(red(&game, &h).is_empty(), "none while not braking");
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 1);
        let lights = red(&game, &h);
        assert_eq!(lights.len(), 1, "one red glow");
        let glow = lights[0];
        // Behind the car, shining back and down.
        let back = glow.position - game.player_position();
        assert!(back.dot(game.player_forward()) < 0.0, "at the car's back");
        let LightKind::Spot { direction, .. } = glow.kind else {
            panic!("a spot");
        };
        assert!(direction.dot(game.player_forward()) < 0.0 && direction.y < 0.0);
    }

    // --- Cops ---------------------------------------------------------------

    /// Cops due at once, at most one.
    fn cops_at_once() -> CopSettings {
        CopSettings {
            most: 1,
            every: 0.001,
        }
    }

    /// Move every traffic car but the cops far out of the way.
    fn clear_all_but_cops(game: &CarRunner, h: &Headless) {
        for (i, (_, driver)) in h
            .world()
            .query::<&mut Driver>()
            .without::<&Cop>()
            .iter()
            .enumerate()
        {
            driver.s = game.s + 5_000.0 + 10.0 * i as f64;
        }
    }

    /// Boot `game`, with cops coming at once, and drive until the first comes
    /// (within `frames`, the autopilot steering if `steer`); the rest of the
    /// traffic out of the way.
    fn first_cop(game: CarRunner, frames: u32, steer: bool) -> (CarRunner, Headless, Entity) {
        let (game, h, cop) = wait_for_a_cop(game, frames, steer);
        clear_all_but_cops(&game, &h);
        (game, h, cop)
    }

    /// [`first_cop`], the traffic left as it is.
    fn wait_for_a_cop(game: CarRunner, frames: u32, steer: bool) -> (CarRunner, Headless, Entity) {
        let (mut game, mut h) = start(game.with_cops(cops_at_once()));
        let mut pilot = Autopilot::new();
        let mut cop = None;
        for _ in 0..frames {
            cop = h.world().query::<&Cop>().iter().next().map(|(e, _)| e);
            if cop.is_some() {
                break;
            }
            if steer {
                take_the_wheel(&game, &mut h, &mut pilot);
            }
            h.run(&mut game, 1);
        }
        let cop = cop.expect("a cop came");
        (game, h, cop)
    }

    /// Put the cop `ahead` of the player's car (behind, if negative) and
    /// `across` the road, keeping to the lane there, cruising at its pace.
    fn place_cop(game: &CarRunner, h: &Headless, ahead: f64, across: f32) {
        let speed = game.current_speed();
        let mut query = h.world().query::<&mut Driver>().with::<&Cop>();
        let (_, driver) = query.iter().next().expect("the cop drives");
        let lane = (0..config::LANES)
            .min_by(|a, b| {
                let off = |lane: usize| (CarRunner::lane_x(lane) - across).abs();
                off(*a).total_cmp(&off(*b))
            })
            .expect("a lane");
        driver.s = game.s + ahead;
        driver.settle_in(lane);
        driver.home = Some(lane);
        driver.keep_lane(60.0);
        driver.car = CarState {
            offset: across,
            ..CarState::default()
        };
        driver.speed = config::COP_SHARE * speed;
    }

    /// Boot `game`, with cops coming at once, and drive until the first comes
    /// (within `frames`, the autopilot steering if `steer`); then put it just
    /// behind the player's car, `across` from it, the rest of the traffic out
    /// of the way. It sees the player at the next step if it can.
    fn a_cop_behind_steering(
        game: CarRunner,
        across: f32,
        frames: u32,
        steer: bool,
    ) -> (CarRunner, Headless, Entity) {
        let (game, h, cop) = first_cop(game, frames, steer);
        place_cop(&game, &h, -5.0, game.car.offset + across);
        (game, h, cop)
    }

    /// [`a_cop_behind_steering`] with the autopilot steering.
    fn a_cop_behind_in(game: CarRunner, across: f32, frames: u32) -> (CarRunner, Headless, Entity) {
        a_cop_behind_steering(game, across, frames, true)
    }

    /// [`a_cop_behind_in`] on the usual road, the cop right behind.
    fn a_cop_behind() -> (CarRunner, Headless, Entity) {
        a_cop_behind_in(CarRunner::new(), 0.0, 1200)
    }

    /// Drive one step: the autopilot steers, Up held or not, the traffic
    /// but the cops kept out of the way.
    fn chase_step(game: &mut CarRunner, h: &mut Headless, pilot: &mut Autopilot, up: bool) {
        clear_all_but_cops(game, h);
        take_the_wheel(game, h, pilot);
        if up {
            h.input_mut().press_key(Key::Up);
        } else {
            h.input_mut().release_key(Key::Up);
        }
        h.run(game, 1);
    }

    #[test]
    fn cops_come_on_their_own_schedule_never_more_than_allowed_and_never_as_random_traffic() {
        for most in [0u32, 1, 2] {
            let settings = CopSettings { most, every: 3.0 };
            let (mut game, mut h) = start(CarRunner::new().with_cops(settings));
            let mut pilot = Autopilot::new();
            let mut most_seen = 0;
            for _ in 0..60 * 30 {
                take_the_wheel(&game, &mut h, &mut pilot);
                h.run(&mut game, 1);
                let on_road = h.world().query::<(&Cop, &Driver)>().iter().count();
                assert!(on_road <= most as usize, "{on_road} cops, at most {most}");
                for (_, (_, driver)) in h.world().query::<(&Cop, &Driver)>().iter() {
                    assert!(
                        matches!(driver.home, Some(lane) if lane == 0 || lane == config::LANES - 1),
                        "a cop keeps to an edge lane: {:?}",
                        driver.home
                    );
                }
                most_seen = most_seen.max(on_road);
                for (_, (variant, cop)) in
                    h.world().query::<(&TrafficVariant, Option<&Cop>)>().iter()
                {
                    assert!(
                        variant.0 != config::POLICE_CAR || cop.is_some(),
                        "every police car is a cop"
                    );
                }
            }
            assert_eq!(most_seen, most as usize, "--cops {most}");
        }
    }

    #[test]
    fn a_cop_gives_chase_once_the_player_is_ahead_of_it_in_its_sight() {
        // Right behind: it sees the player at once.
        let (mut game, mut h, cop) = a_cop_behind();
        assert!(game.pursuit.is_none());
        h.run(&mut game, 1);
        assert!(game.pursuit.is_some(), "the chase is on");
        assert!(h.world().get::<&Chasing>(cop).is_ok());

        // Two lanes over, just behind: out of its sight.
        let (mut game, mut h, cop) = first_cop(CarRunner::new(), 1200, true);
        game.car = CarState {
            offset: CarRunner::lane_x(0),
            ..CarState::default()
        };
        place_cop(&game, &h, -5.0, CarRunner::lane_x(2));
        h.run(&mut game, 1);
        assert!(game.pursuit.is_none(), "out of its sight");
        assert!(h.world().get::<&Chasing>(cop).is_err());
    }

    #[test]
    fn left_alone_with_room_the_cop_comes_up_and_spins_the_player_out() {
        let (mut game, mut h, cop) = a_cop_behind();
        let mut pilot = Autopilot::new();
        chase_step(&mut game, &mut h, &mut pilot, false);
        assert!(game.pursuit.is_some());
        let mut frames = 1;
        let mut side = None;
        while game.state == GameState::Playing && frames < 600 {
            side = game.pursuit.map(|chase| chase.side);
            chase_step(&mut game, &mut h, &mut pilot, false);
            frames += 1;
        }
        let seconds = frames as f32 * FIXED_DT;
        assert_eq!(game.state, GameState::Crashing, "caught");
        // Settled in behind, then up over its run-in.
        let within = config::COP_RUN_IN_SECONDS - FIXED_DT..=config::COP_RUN_IN_SECONDS + 1.5;
        assert!(within.contains(&seconds), "caught after {seconds} s");
        // A crash between the player's car and the cop's, the player's car
        // spun round toward the cop's side.
        let wreck = game.wreck.as_ref().expect("a wreck");
        assert!(wreck.cars.iter().any(|car| car.who == Who::Traffic(cop)));
        let player = wreck.player().expect("the player's car");
        let turning = player.spin as f32 * cops::sign(side.expect("a side"));
        assert!(turning > config::COP_PIT_SPIN * 0.5, "spun {}", player.spin);
        for _ in 0..60 * 10 {
            if game.state != GameState::Crashing {
                break;
            }
            h.run(&mut game, 1);
        }
        assert_eq!(game.state, GameState::GameOver);
    }

    #[test]
    fn holding_up_keeps_the_cop_from_catching_the_player_and_ten_seconds_loses_it_for_a_bonus() {
        let (mut game, mut h, cop) = a_cop_behind();
        let mut pilot = Autopilot::new();
        chase_step(&mut game, &mut h, &mut pilot, true);
        assert!(game.pursuit.is_some());
        let mut frames = 1;
        while game.pursuit.is_some() && frames < 60 * 12 {
            chase_step(&mut game, &mut h, &mut pilot, true);
            frames += 1;
            assert_eq!(game.state, GameState::Playing, "never caught");
            if let Some(chase) = game.pursuit {
                assert_eq!(chase.closing, 0.0);
                // Once settled in, it keeps up right behind.
                if frames > 90 {
                    let chasing = *h.world().get::<&Chasing>(cop).expect("chasing");
                    assert!(
                        (chasing.behind.at - config::COP_TRAIL_GAP).abs() < 1.5,
                        "{} behind",
                        chasing.behind.at
                    );
                }
            }
        }
        let seconds = frames as f32 * FIXED_DT;
        assert!(
            (seconds - config::COP_ESCAPE_SECONDS).abs() <= 2.0 * FIXED_DT,
            "lost after {seconds} s"
        );
        let bonus = game.bonuses.last().expect("a bonus");
        assert!(
            bonus.points as f32 >= config::COP_ESCAPE_POINTS,
            "+{}",
            bonus.points
        );
        assert_eq!(bonus.kind, BonusKind::Evaded, "its sign: got away");
        assert!(h.world().get::<&Chasing>(cop).is_err());
        assert!(h.world().get::<&Cop>(cop).expect("still a cop").lost);
        // It never chases again, though it sees the player.
        for _ in 0..180 {
            chase_step(&mut game, &mut h, &mut pilot, false);
            assert!(game.pursuit.is_none());
        }
    }

    #[test]
    fn letting_go_winds_the_escape_back_twice_as_fast_as_up_builds_it() {
        let (mut game, mut h, _) = a_cop_behind();
        let mut pilot = Autopilot::new();
        for _ in 0..240 {
            chase_step(&mut game, &mut h, &mut pilot, true);
        }
        for _ in 0..60 {
            chase_step(&mut game, &mut h, &mut pilot, false);
        }
        let chase = game.pursuit.expect("still chasing");
        // About 4 s of Up, less twice the 1 s without; and a second of coming
        // up, with the road clear.
        assert!((chase.escape - 2.0).abs() < 0.1, "{}", chase.escape);
        let up = 1.0 / config::COP_RUN_IN_SECONDS;
        assert!((chase.closing - up).abs() < 0.05, "{}", chase.closing);
    }

    #[test]
    fn taking_an_exit_loses_the_cops_and_none_follows_the_player_off_the_road() {
        use crate::road::{Kind, Side as RoadSide};
        let ramp = CarRunner::new().at_ramp(2, false, RoadSide::Right, Some(Kind::BelowExit));
        // Begun in the exit's lane, hands off the wheel: it takes the exit.
        let (mut game, mut h, cop) = a_cop_behind_steering(ramp, 0.0, 600, false);
        assert!(game.road.taken().is_none(), "the cop came before the exit");
        // The chase begins a few seconds short of the gore, the cop kept well
        // ahead, out of sight, until then: held on Up all the way, the player
        // gets there before ten seconds of it shake the cop off.
        let nose = game
            .road
            .crossings()
            .filter(|c| c.kind.has_exit() && c.s > game.s)
            .map(|c| c.s + lanes::shape().nose_u())
            .fold(f64::INFINITY, f64::min);
        while nose - game.s > f64::from(game.current_speed() * 5.0) {
            place_cop(&game, &h, 300.0, game.car.offset);
            clear_all_but_cops(&game, &h);
            h.run(&mut game, 1);
        }
        place_cop(&game, &h, -5.0, game.car.offset);
        // Up held, so the cop does not catch it first.
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        assert!(game.pursuit.is_some());
        // The rest of the traffic kept out of the way: the cop and the player
        // are what this tests.
        let mut frames = 0;
        while game.road.taken().is_none() && frames < 60 * 20 {
            clear_all_but_cops(&game, &h);
            h.run(&mut game, 1);
            frames += 1;
        }
        assert!(game.road.taken().is_some(), "took the exit");
        assert_eq!(game.state, GameState::Playing);
        assert!(game.pursuit.is_none(), "lost them");
        assert!(!game.bonuses.is_empty(), "a bonus");
        // The cop never takes the ramp: on the player's tail into the exit's
        // lane, it hits the crash cushion at the gore, for another bonus.
        assert!(h.world().get::<&RampRider>(cop).is_err());
        assert!(h.world().get::<&Chasing>(cop).is_err());
        let mut struck = false;
        for _ in 0..60 {
            h.run(&mut game, 1);
            struck = game
                .old_wrecks
                .iter()
                .any(|wreck| wreck.cars.iter().any(|car| car.who == Who::Traffic(cop)));
            if struck {
                break;
            }
        }
        assert!(struck, "it hit the cushion");
        assert!(game.bonuses.len() >= 2, "lost them, and crashed one");
        // A crash of its own, as the player's would be: its sound, and its
        // wreck burning or smoking, played out on the road left.
        assert!(game.cop_fx.iter().any(|(entity, _, _)| *entity == cop));
        for _ in 0..60 * 6 {
            if game.old_wrecks.is_empty() {
                break;
            }
            h.run(&mut game, 1);
        }
        assert!(game.old_wrecks.is_empty(), "the wreck came to rest");
    }

    #[test]
    fn a_chasing_cops_roof_bar_flashes_red_blue_and_white_and_is_dark_otherwise() {
        let (mut game, mut h, _) = first_cop(CarRunner::new(), 1200, true);
        game.car = CarState {
            offset: CarRunner::lane_x(0),
            ..CarState::default()
        };
        place_cop(&game, &h, -5.0, CarRunner::lane_x(2));
        let beacons: Vec<(MeshHandle, Beacon)> = game.traffic_cars[config::POLICE_CAR]
            .parts
            .iter()
            .filter_map(|part| match part.glow {
                Glow::Beacon(lamp) => Some((part.mesh, lamp)),
                _ => None,
            })
            .collect();
        assert_eq!(beacons.len(), 3, "red, blue and white");
        let lit = |draws: &[RecordedDraw]| -> HashSet<Beacon> {
            draws
                .iter()
                .filter_map(|draw| {
                    let (_, lamp) = beacons.iter().find(|(mesh, _)| *mesh == draw.mesh)?;
                    (draw.material.emissive == config::COP_BEACON_GLOW[*lamp as usize])
                        .then_some(*lamp)
                })
                .collect()
        };
        // Patrolling (out of its sight): dark.
        let draws = next_frame_draws(&mut game, &mut h);
        assert!(lit(&draws).is_empty(), "dark on patrol");
        // Chasing: over a flash, each lamp lights.
        clear_all_but_cops(&game, &h);
        place_cop(&game, &h, -5.0, game.car.offset);
        let mut seen = HashSet::new();
        for _ in 0..(config::COP_FLASH_PERIOD / FIXED_DT).ceil() as usize + 2 {
            seen.extend(lit(&next_frame_draws(&mut game, &mut h)));
        }
        assert!(game.pursuit.is_some());
        assert_eq!(
            seen,
            HashSet::from([Beacon::Red, Beacon::Blue, Beacon::White])
        );
    }

    #[test]
    fn the_siren_wails_through_a_chase_louder_as_the_cop_closes_in_and_stops_after() {
        let (mut game, mut h, _) = a_cop_behind();
        let mut pilot = Autopilot::new();
        assert!(game.siren.is_none());
        chase_step(&mut game, &mut h, &mut pilot, false);
        let (layer, _) = game.siren.expect("a siren");
        let siren = game.sounds.as_ref().expect("sounds").siren;
        assert_eq!(h.audio().layer_sound(layer), Some(siren));
        let far = h.audio().layer_volume(layer).expect("playing").0;
        assert!((far - config::SIREN_FAR_VOLUME.0).abs() < 0.6, "{far}");
        for _ in 0..90 {
            chase_step(&mut game, &mut h, &mut pilot, false);
        }
        let nearer = h.audio().layer_volume(layer).expect("playing").0;
        assert!(nearer > far + 5.0, "{far} dB, then {nearer} dB");
        // Hold Up until they give up: the siren goes.
        while game.pursuit.is_some() && game.state == GameState::Playing {
            chase_step(&mut game, &mut h, &mut pilot, true);
        }
        assert!(game.siren.is_none());
    }

    #[test]
    fn a_chasing_cop_never_touches_the_traffic_or_the_player_where_it_can_be_seen() {
        // A cop in view either keeps clear of every car, or crashes into the
        // one it hits there and then: no chasing cop is ever in a car (nor in
        // the player's, before it comes up to catch it). Chases through the
        // traffic on a few roads, Up held in spells, so they both end in a
        // catch and run on.
        let mut seen = 0;
        for seed in 1..=4u64 {
            let (mut game, mut h, _) = wait_for_a_cop(CarRunner::new().with_seed(seed), 1200, true);
            place_cop(&game, &h, -5.0, game.car.offset);
            let police = game.police_half();
            let mut pilot = Autopilot::new();
            for frame in 0..60 * 12 {
                take_the_wheel(&game, &mut h, &mut pilot);
                if (frame / 150) % 2 == 0 {
                    h.input_mut().press_key(Key::Up);
                } else {
                    h.input_mut().release_key(Key::Up);
                }
                h.run(&mut game, 1);
                if game.state != GameState::Playing {
                    break;
                }
                let closing = game.pursuit.map_or(0.0, |chase| chase.closing());
                let mut cars = h.world().query::<(&Chasing, &Driver)>();
                for (_, (chasing, cop)) in cars.iter() {
                    let behind = (game.s - cop.s) as f32;
                    if behind >= game.chase_distance() - config::COP_SEEN_AHEAD_OF_CAMERA {
                        continue;
                    }
                    seen += 1;
                    let overlaps = |at: Vec2, half: Vec2| {
                        let gap = (Vec2::new(cop.car.offset, behind) - at).abs() - police - half;
                        gap.x < -0.05 && gap.y < -0.05
                    };
                    for (_, (variant, driver)) in h
                        .world()
                        .query::<(&TrafficVariant, &Driver)>()
                        .without::<&Chasing>()
                        .iter()
                    {
                        if driver.wrecked {
                            continue;
                        }
                        let half = game.traffic_cars[variant.0].footprint;
                        let at = Vec2::new(driver.car.offset, -(driver.s - game.s) as f32);
                        assert!(
                            !overlaps(at, half),
                            "seed {seed}: a chasing cop is in a traffic car: cop {behind:.2} \\
                             behind at {:.2}, car {:.2} behind at {:.2}, frame {frame}",
                            cop.car.offset,
                            at.y,
                            at.x
                        );
                    }
                    let catching = chasing.rank == 0 && closing >= 0.9;
                    if !catching {
                        let player = Vec2::new(game.car.offset, 0.0);
                        assert!(
                            !overlaps(player, game.player_car.footprint),
                            "seed {seed}: a cop drove into the player before catching it"
                        );
                    }
                }
            }
        }
        assert!(seen > 600, "seen chasing for {seen} frames");
    }

    #[test]
    fn at_night_a_chasing_cop_throws_red_and_blue_on_the_road_around_it() {
        let night = CarRunner::new().with_time_of_day(TimeOfDay::Fixed(Phase::Night));
        let (mut game, mut h, _) = a_cop_behind_in(night, 0.0, 1200);
        let flashing = |game: &CarRunner, h: &Headless| -> HashSet<usize> {
            game.night_lights(h.world(), 1.0)
                .iter()
                .filter(|light| matches!(light.kind, LightKind::Point))
                .filter_map(|light| {
                    config::COP_FLASH_COLORS
                        .iter()
                        .position(|colour| *colour == light.color)
                })
                .collect()
        };
        assert!(flashing(&game, &h).is_empty(), "none before the chase");
        let mut seen = HashSet::new();
        for _ in 0..(config::COP_FLASH_PERIOD / FIXED_DT).ceil() as usize + 2 {
            h.run(&mut game, 1);
            seen.extend(flashing(&game, &h));
        }
        assert_eq!(seen, HashSet::from([0, 1]), "red, then blue");
    }

    /// Move every traffic car but the cops and `keep` far out of the way.
    fn clear_all_but(game: &CarRunner, h: &Headless, keep: &[Entity]) {
        for (i, (entity, driver)) in h
            .world()
            .query::<&mut Driver>()
            .without::<&Cop>()
            .iter()
            .enumerate()
        {
            if !keep.contains(&entity) {
                driver.s = game.s + 5_000.0 + 10.0 * i as f64;
            }
        }
    }

    #[test]
    fn the_player_slips_past_a_cop_in_the_far_lane_for_a_bonus_but_is_seen_from_the_lane_beside_it()
    {
        for (lane, seen) in [(config::LANES - 1, false), (1, true)] {
            let (mut game, mut h, cop) = first_cop(CarRunner::new(), 1200, true);
            game.car = CarState {
                offset: CarRunner::lane_x(lane),
                ..CarState::default()
            };
            place_cop(&game, &h, 15.0, CarRunner::lane_x(0));
            let paid = game.bonuses.len();
            let mut chased = false;
            for _ in 0..60 * 15 {
                clear_all_but_cops(&game, &h);
                h.run(&mut game, 1);
                chased |= game.pursuit.is_some();
                let past = h.world().get::<&Cop>(cop).is_ok_and(|cop| cop.passed);
                if chased || past {
                    break;
                }
            }
            assert_eq!(chased, seen, "from lane {lane}");
            let passed = h.world().get::<&Cop>(cop).expect("the cop").passed;
            assert_eq!(passed, !seen, "from lane {lane}");
            if !seen {
                assert_eq!(game.bonuses.len(), paid + 1);
                let bonus = game.bonuses.last().expect("a bonus");
                assert!(
                    bonus.points as f32 >= config::COP_SNEAK_POINTS,
                    "+{}",
                    bonus.points
                );
                assert_eq!(bonus.kind, BonusKind::Evaded, "its sign: got past");
            }
        }
    }

    #[test]
    fn threading_a_gap_with_a_cop_on_the_tail_makes_it_crash_into_one_side_for_a_bonus() {
        let (mut game, mut h, cop) = first_cop(CarRunner::new(), 1200, true);
        // Two slow cars side by side ahead, each keeping to its lane's right
        // edge, in the left and middle lanes: a gap the player only just fits.
        let cars: Vec<Entity> = h
            .world()
            .query::<&Driver>()
            .without::<&Cop>()
            .iter()
            .map(|(entity, _)| entity)
            .take(2)
            .collect();
        assert_eq!(cars.len(), 2, "two cars to thread");
        let speed = game.current_speed();
        let mut edges = [0.0f32; 2];
        for (i, &car) in cars.iter().enumerate() {
            let variant = h.world().get::<&TrafficVariant>(car).expect("a car").0;
            let half = game.traffic_cars[variant].footprint.x;
            let mut driver = h.world().get::<&mut Driver>(car).expect("a driver");
            driver.s = game.s + 12.0;
            driver.settle_in(i);
            driver.keep_lane(60.0);
            driver.bias = 1.0;
            driver.car = CarState {
                offset: driver.line(i),
                ..CarState::default()
            };
            driver.speed = 0.3 * speed;
            edges[i] = driver.car.offset + if i == 0 { half } else { -half };
        }
        let room = edges[1] - edges[0] - 2.0 * game.player_car.footprint.x;
        assert!(
            room > 0.0 && room <= 2.0 * config::NEAR_MISS_GAP,
            "{room} to spare"
        );
        let middle = 0.5 * (edges[0] + edges[1]);
        game.car = CarState {
            offset: middle,
            ..CarState::default()
        };
        // The cop right behind, chasing.
        place_cop(&game, &h, -5.0, middle);
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        assert!(game.pursuit.is_some());
        let paid = game.bonuses.len();
        let mut wrecked = false;
        for _ in 0..240 {
            clear_all_but(&game, &h, &cars);
            h.run(&mut game, 1);
            wrecked = h.world().get::<&Driver>(cop).is_ok_and(|d| d.wrecked);
            if wrecked {
                break;
            }
        }
        assert!(wrecked, "the cop crashed");
        assert_eq!(game.state, GameState::Playing, "the player threaded it");
        assert!(h.world().get::<&Chasing>(cop).is_err());
        assert!(h.world().get::<&Cop>(cop).expect("the cop").lost);
        let hit = cars
            .iter()
            .filter(|car| h.world().get::<&Driver>(**car).is_ok_and(|d| d.wrecked))
            .count();
        assert_eq!(hit, 1, "into one side of the gap");
        // The near miss, and the crash.
        assert!(game.bonuses.len() >= paid + 2, "{:?}", game.bonuses);
        assert!(game
            .bonuses
            .iter()
            .any(|b| b.points as f32 >= config::COP_CRASH_POINTS && b.kind == BonusKind::CopCrash));
        assert!(game.bonuses.iter().any(|b| b.kind == BonusKind::Needle));
        assert!(game.pursuit.is_none(), "the chase is over");
    }

    #[test]
    fn a_chasing_cop_that_cannot_get_round_a_car_crashes_into_it() {
        let (mut game, mut h, cop) = first_cop(CarRunner::new(), 1200, true);
        place_cop(&game, &h, -8.5, game.car.offset);
        // Keeping up with the player, just in view.
        {
            let mut query = h.world().query::<&mut Driver>().with::<&Cop>();
            let (_, driver) = query.iter().next().expect("the cop");
            driver.speed = game.current_speed();
        }
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        assert!(game.pursuit.is_some());
        // A slow car pulls into its line just ahead of it, too near to get
        // round or stop for.
        let car = {
            let mut query = h.world().query::<&mut Driver>().without::<&Cop>();
            let (car, driver) = query.iter().next().expect("a car");
            driver.s = game.s - 4.5;
            driver.keep_lane(60.0);
            driver.car = CarState {
                offset: game.car.offset,
                ..CarState::default()
            };
            driver.speed = 0.3 * game.current_speed();
            car
        };
        let mut wrecked = false;
        for _ in 0..60 {
            clear_all_but(&game, &h, &[car]);
            h.run(&mut game, 1);
            wrecked = h.world().get::<&Driver>(cop).is_ok_and(|d| d.wrecked);
            if wrecked {
                break;
            }
        }
        assert!(wrecked, "it crashed");
        assert!(h.world().get::<&Driver>(car).expect("the car").wrecked);
        assert_eq!(game.state, GameState::Playing);
        assert!(game.side_wrecks.len() == 1 || game.side_wrecks.is_empty());

        // Its wreck cannot hurt the player: driven right into it, the player's
        // car passes through, neither crashing nor bumping.
        let sounds = game.sounds.as_ref().expect("sounds");
        let (bump, low, high) = (sounds.bump, sounds.crash_low, sounds.crash_high);
        let heard = |h: &Headless| {
            [bump, low, high]
                .map(|sound| h.audio().one_shots_of(sound))
                .iter()
                .sum::<u32>()
        };
        let before = heard(&h);
        for wreck in [cop, car] {
            let (s, offset) = {
                let driver = h.world().get::<&Driver>(wreck).expect("the wreck");
                (driver.s, driver.car.offset)
            };
            game.s = s;
            game.car.offset = offset;
            for _ in 0..30 {
                clear_all_but(&game, &h, &[car]);
                h.run(&mut game, 1);
                assert_eq!(game.state, GameState::Playing, "unhurt by the wreck");
            }
        }
        assert_eq!(heard(&h), before, "not a bump");
    }

    #[test]
    fn a_cop_with_no_opening_beside_the_player_never_comes_up_for_the_pit() {
        let (mut game, mut h, cop) = first_cop(CarRunner::new(), 1200, true);
        // The player in the middle lane, a car keeping pace beside it in each
        // of the others: nowhere for the cop to come up.
        game.car = CarState {
            offset: CarRunner::lane_x(1),
            ..CarState::default()
        };
        let cars: Vec<Entity> = h
            .world()
            .query::<&Driver>()
            .without::<&Cop>()
            .iter()
            .map(|(entity, _)| entity)
            .take(2)
            .collect();
        assert_eq!(cars.len(), 2);
        let speed = game.current_speed();
        for (&car, lane) in cars.iter().zip([0, 2]) {
            let mut driver = h.world().get::<&mut Driver>(car).expect("a driver");
            driver.s = game.s + 2.0;
            driver.settle_in(lane);
            driver.keep_lane(60.0);
            driver.bias = 0.0;
            driver.car = CarState {
                offset: CarRunner::lane_x(lane),
                ..CarState::default()
            };
            driver.share = 1.0;
            driver.speed = speed;
        }
        place_cop(&game, &h, -5.0, game.car.offset);
        let pace = |game: &CarRunner, h: &Headless, cars: &[Entity]| {
            for &car in cars {
                if let Ok(mut driver) = h.world().get::<&mut Driver>(car) {
                    driver.s = game.s + 2.0;
                    driver.speed = game.current_speed();
                }
            }
        };
        for _ in 0..60 * 5 {
            clear_all_but(&game, &h, &cars);
            pace(&game, &h, &cars);
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing, "never caught");
            if let Some(chase) = game.pursuit {
                assert!(chase.closing < cops::STILL_BEHIND, "{}", chase.closing);
            }
        }
        assert!(game.pursuit.is_some(), "still chasing");
        assert!(!h.world().get::<&Driver>(cop).expect("the cop").wrecked);
        // An opening: one of the cars goes, and it comes up on that side.
        let mut frames = 0;
        while game.state == GameState::Playing && frames < 300 {
            clear_all_but(&game, &h, &cars[..1]);
            pace(&game, &h, &cars[..1]);
            h.run(&mut game, 1);
            frames += 1;
        }
        assert_eq!(game.state, GameState::Crashing, "caught once it could be");
        assert!(frames as f32 * FIXED_DT <= config::COP_RUN_IN_SECONDS + 1.0);
    }

    #[test]
    fn a_cop_crashing_at_speed_is_thrown_about_burns_and_smashes_as_the_player_would() {
        let (mut game, mut h, cop) = first_cop(CarRunner::new(), 1200, true);
        // Late in a run, at speed: the cop right behind, keeping up, a slow
        // car pulling in just in front of its nose.
        game.run_time = 120.0;
        place_cop(&game, &h, -7.0, game.car.offset);
        {
            let mut query = h.world().query::<&mut Driver>().with::<&Cop>();
            let (_, driver) = query.iter().next().expect("the cop");
            driver.speed = game.current_speed();
        }
        h.run(&mut game, 1);
        assert!(game.pursuit.is_some());
        let behind = {
            let mut query = h.world().query::<&Chasing>();
            let (_, chasing) = query.iter().next().expect("chasing");
            chasing.behind.at
        };
        let car = {
            let mut query = h.world().query::<&mut Driver>().without::<&Cop>();
            let (car, driver) = query.iter().next().expect("a car");
            driver.s = game.s - f64::from(behind) + 2.0 * f64::from(game.police_half().y) + 0.1;
            driver.keep_lane(60.0);
            driver.car = CarState {
                offset: game.wake_at(game.s - f64::from(behind)),
                ..CarState::default()
            };
            driver.speed = 0.2 * game.current_speed();
            car
        };
        let smashes = |h: &Headless, game: &CarRunner| {
            let sounds = game.sounds.as_ref().expect("sounds");
            h.audio().one_shots_of(sounds.crash_high)
        };
        let before = smashes(&h, &game);
        let mut pilot = Autopilot::new();
        let mut highest = 0.0f32;
        let mut crashed = false;
        let mut burning = None;
        for _ in 0..60 * 3 {
            clear_all_but(&game, &h, &[car]);
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
            crashed |= h.world().get::<&Driver>(cop).is_ok_and(|d| d.wrecked);
            if crashed && burning.is_none() {
                burning = game
                    .cop_fx
                    .iter()
                    .find(|(entity, _, _)| *entity == cop)
                    .map(|(_, _, tier)| *tier);
            }
            for wrecked in game
                .side_wrecks
                .iter()
                .chain(&game.wreck)
                .flat_map(|wreck| &wreck.cars)
                .filter(|wrecked| wrecked.who == Who::Traffic(cop))
            {
                highest = highest.max(wrecked.height as f32);
            }
        }
        assert!(crashed, "the cop crashed");
        assert!(highest > 0.5, "thrown up {highest}");
        assert!(smashes(&h, &game) > before, "a smash");
        assert_eq!(burning, Some(CrashTier::High), "its wreck burns");
    }

    #[test]
    fn begun_in_a_chase_every_run_starts_with_a_cop_on_the_tail() {
        let (mut game, mut h) = start(CarRunner::new().with_chase(true));
        h.run(&mut game, 1);
        assert!(game.pursuit.is_some(), "chased from the start");
        let first = game.sent.expect("the cop sent after the player");
        let behind = h.world().get::<&Chasing>(first).expect("chasing").behind.at;
        assert!(behind < 10.0, "right behind: {behind}");

        // Caught (the road clear, Up let go), then a replay: chased again,
        // by a new cop, the last one gone.
        let mut pilot = Autopilot::new();
        for _ in 0..60 * 10 {
            if game.state != GameState::Playing {
                break;
            }
            clear_all_but_cops(&game, &h);
            take_the_wheel(&game, &mut h, &mut pilot);
            h.run(&mut game, 1);
        }
        assert_eq!(game.state, GameState::Crashing, "caught");
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
        }
        take_the_wheel(&game, &mut h, &mut pilot);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        h.run(&mut game, 1);
        assert_eq!(game.state, GameState::Playing);
        assert!(game.pursuit.is_some(), "chased again");
        let second = game.sent.expect("another cop");
        assert_ne!(first, second);
        assert!(!h.world().contains(first), "the last one gone");
    }

    #[test]
    fn the_cop_sent_after_the_player_goes_once_it_is_out_of_the_chase_and_far_behind() {
        let (mut game, mut h) = start(CarRunner::new().with_chase(true));
        h.run(&mut game, 1);
        let cop = game.sent.expect("a cop");
        let mut pilot = Autopilot::new();
        // Ten seconds of Up loses it; then it falls behind.
        for frame in 0..60 * 30 {
            clear_all_but_cops(&game, &h);
            take_the_wheel(&game, &mut h, &mut pilot);
            if frame < 60 * 11 {
                h.input_mut().press_key(Key::Up);
            } else {
                h.input_mut().release_key(Key::Up);
            }
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing);
            if !h.world().contains(cop) {
                break;
            }
        }
        assert!(game.pursuit.is_none(), "lost it");
        assert!(!h.world().contains(cop), "and it is gone");
        assert!(game.sent.is_none());
    }

    // --- The rival ----------------------------------------------------------

    /// No cops at all.
    fn no_cops() -> CopSettings {
        CopSettings {
            most: 0,
            every: 60.0,
        }
    }

    /// Move every traffic car but the rival far out of the way.
    fn clear_all_but_the_rival(game: &CarRunner, h: &Headless) {
        for (i, (_, driver)) in h
            .world()
            .query::<&mut Driver>()
            .without::<&Rival>()
            .iter()
            .enumerate()
        {
            driver.s = game.s + 5_000.0 + 10.0 * i as f64;
        }
    }

    /// Boot `game` with the rival sent after the player (`--road-rage`) and no
    /// cops, and step once: the chase is on.
    fn rival_behind(game: CarRunner) -> (CarRunner, Headless, Entity) {
        let (mut game, mut h) = start(game.with_cops(no_cops()).with_road_rage(true));
        h.run(&mut game, 1);
        let rival = game.sent.expect("the rival sent after the player");
        assert!(game.rage.is_some(), "the chase is on");
        (game, h, rival)
    }

    /// Keep the rival waiting on the player's tail: it never comes past.
    fn hold_on_the_tail(game: &mut CarRunner) {
        if let Some(rage) = &mut game.rage {
            if rage.now == Move::Tail {
                rage.time = 0.0;
            }
        }
    }

    /// How long the rival has been braking, if it is.
    fn braking_for(game: &CarRunner) -> Option<f32> {
        game.rage.and_then(|rage| match rage.now {
            Move::Brake { .. } => Some(rage.time),
            _ => None,
        })
    }

    /// Hold the keys `keys` down and every other up.
    fn hold_keys(h: &mut Headless, keys: &[Key]) {
        for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
            if keys.contains(&key) {
                h.input_mut().press_key(key);
            } else {
                h.input_mut().release_key(key);
            }
        }
    }

    #[test]
    fn the_rival_comes_on_its_own_schedule_faster_than_the_traffic_and_never_with_a_cop_about() {
        // Cops and rivals both due within seconds of a run beginning, as often
        // as each other: whichever comes first in a run keeps the other off the
        // road while it is about. A fresh run every ten seconds, so both come.
        let (mut game, mut h) = start(
            CarRunner::new()
                .with_cops(CopSettings {
                    most: 1,
                    every: 4.0,
                })
                .with_rival_every(4.0),
        );
        let mut pilot = Autopilot::new();
        let (mut rivals, mut cops) = (HashSet::new(), HashSet::new());
        let mut runs = 0;
        for frame in 0..60 * 90 {
            if frame % (60 * 10) == 0 && game.state == GameState::Playing {
                game.state = GameState::GameOver;
            }
            if game.state == GameState::GameOver {
                h.input_mut().press_key(Key::Space);
            } else {
                h.input_mut().release_key(Key::Space);
                take_the_wheel(&game, &mut h, &mut pilot);
            }
            let was = game.state;
            h.run(&mut game, 1);
            // A cop due first takes the road; every other run it is held off
            // a few seconds, so the rival, on its own schedule, comes first.
            if was != GameState::Playing && game.state == GameState::Playing {
                runs += 1;
                if runs % 2 == 0 {
                    game.cop_due += 6.0;
                }
            }
            let rival: Vec<(Entity, Driver)> = h
                .world()
                .query::<(&Rival, &Driver)>()
                .iter()
                .map(|(e, (_, d))| (e, d.clone()))
                .collect();
            let cop_about = h.world().query::<(&Cop, &Driver)>().iter().count() > 0;
            assert!(rival.len() <= 1, "one rival at a time");
            assert!(
                rival.is_empty() || !cop_about,
                "never a rival with a cop about"
            );
            for (entity, driver) in &rival {
                if rivals.insert(*entity) && h.world().get::<&Chasing>(*entity).is_err() {
                    // Just come: faster than any traffic.
                    assert_eq!(driver.share, config::RIVAL_SHARE);
                }
            }
            for (entity, _) in h.world().query::<(&Cop, &Driver)>().iter() {
                cops.insert(entity);
            }
            for (_, (variant, rival)) in h
                .world()
                .query::<(&TrafficVariant, Option<&Rival>)>()
                .iter()
            {
                assert!(
                    (variant.0 == config::RIVAL_CAR) == rival.is_some(),
                    "the rival's car is the rival's alone"
                );
            }
        }
        assert!(!rivals.is_empty(), "a rival came");
        assert!(!cops.is_empty(), "and a cop");
    }

    #[test]
    fn the_rival_gives_chase_once_the_player_has_got_past_it() {
        let (mut game, mut h) = start(CarRunner::new().with_cops(no_cops()).with_road_rage(true));
        let rival = game.sent.expect("the rival");
        // Put it ahead, a lane over, cruising.
        {
            let mut query = h.world().query::<&mut Driver>().with::<&Rival>();
            let (_, driver) = query.iter().next().expect("the rival drives");
            let lane = if game.car.offset > 0.0 {
                0
            } else {
                config::LANES - 1
            };
            driver.s = game.s + 12.0;
            driver.settle_in(lane);
            driver.keep_lane(60.0);
            driver.car = CarState {
                offset: CarRunner::lane_x(lane),
                ..CarState::default()
            };
            driver.speed = 0.5 * game.current_speed();
        }
        let half = game.traffic_cars[config::RIVAL_CAR].footprint;
        let player = game.player_car.footprint;
        let mut chased = false;
        for _ in 0..60 * 5 {
            clear_all_but_the_rival(&game, &h);
            h.run(&mut game, 1);
            let rival_s = h.world().get::<&Driver>(rival).map(|d| d.s);
            if game.rage.is_some() {
                chased = true;
                break;
            }
            // Not until the player is wholly past it.
            let rival_s = rival_s.expect("still driving as traffic");
            assert!(game.s - f64::from(player.y) <= rival_s + f64::from(half.y) + 1.0);
        }
        assert!(chased, "it gives chase");
        assert!(h.world().get::<&Chasing>(rival).is_ok());
    }

    #[test]
    fn the_rival_comes_past_cuts_in_and_brake_checks_and_a_player_who_does_nothing_drives_into_it()
    {
        let (mut game, mut h, rival) = rival_behind(CarRunner::new());
        let horns = game.sounds.as_ref().expect("sounds").horns.clone();
        let honks = |h: &Headless| {
            horns
                .iter()
                .map(|horn| h.audio().one_shots_of(*horn))
                .sum::<u32>()
        };
        let (mut passed, mut ahead, mut lit) = (false, false, false);
        let line = game.car.offset;
        for _ in 0..60 * 15 {
            if game.state != GameState::Playing {
                break;
            }
            clear_all_but_the_rival(&game, &h);
            hold_keys(&mut h, &[]);
            h.run(&mut game, 1);
            match game.rage.map(|rage| rage.now) {
                Some(Move::Pass) => passed = true,
                Some(Move::Ahead) => ahead = true,
                Some(Move::Brake {
                    line: braking_in, ..
                }) => {
                    assert!(
                        (braking_in - line).abs() < config::RIVAL_LINED_UP,
                        "in its line"
                    );
                    lit |= h
                        .world()
                        .get::<&Driver>(rival)
                        .is_ok_and(|d| d.lamps().braking);
                }
                _ => {}
            }
        }
        assert!(passed && ahead, "it came past and in front");
        assert!(lit, "its brake lights lit");
        assert!(honks(&h) >= 1, "its horn blared");
        assert_ne!(game.state, GameState::Playing, "the player drove into it");
        let wreck = game.wreck.as_ref().expect("a crash");
        assert!(
            wreck.cars.iter().any(|car| car.who == Who::Traffic(rival)),
            "into the rival"
        );
    }

    #[test]
    fn a_rival_in_front_boxed_in_behind_a_slow_car_brakes_for_it_and_the_player_can_hit_it() {
        let (mut game, mut h, rival) = rival_behind(CarRunner::new());
        // Wait for it to come past and line up in front.
        let mut lined_up = false;
        for _ in 0..60 * 10 {
            clear_all_but_the_rival(&game, &h);
            h.run(&mut game, 1);
            if game
                .rage
                .is_some_and(|r| r.now == Move::Ahead && r.time > 0.0)
            {
                lined_up = true;
                break;
            }
        }
        assert!(lined_up, "in front of the player");
        // A slow car well ahead of it in its line, and a car alongside it in
        // each other lane, keeping pace: it cannot get round.
        let speed = game.current_speed();
        let line = h.world().get::<&Chasing>(rival).expect("chasing").across.at;
        let slow = h
            .world()
            .query::<&Driver>()
            .without::<&Rival>()
            .iter()
            .map(|(e, _)| e)
            .next()
            .expect("a car");
        let lanes: Vec<f32> = [-1.0, 0.0, 1.0]
            .map(|l| l * config::LANE_WIDTH)
            .into_iter()
            .filter(|x| (x - line).abs() > 1.0)
            .collect();
        let mut slow_s = h.world().get::<&Driver>(rival).expect("driven").s + 18.0;
        let mut beside: Vec<Entity> = Vec::new();
        let (mut lit, mut slowest) = (false, f32::MAX);
        for _ in 0..60 * 6 {
            // Two cars beside it (others, should one go).
            beside.retain(|car| h.world().contains(*car));
            while beside.len() < lanes.len() {
                let spare = h
                    .world()
                    .query::<&Driver>()
                    .without::<&Rival>()
                    .iter()
                    .map(|(e, _)| e)
                    .find(|e| *e != slow && !beside.contains(e))
                    .expect("a spare car");
                beside.push(spare);
            }
            let mut kept = beside.clone();
            kept.extend([slow, rival]);
            clear_all_but(&game, &h, &kept);
            if let Some(rage) = &mut game.rage {
                // No brake check of its own.
                if rage.now == Move::Ahead {
                    rage.time = 0.0;
                }
            }
            let (rival_s, rival_speed) = h
                .world()
                .get::<&Driver>(rival)
                .map(|d| (d.s, d.speed))
                .expect("driven");
            {
                // The slow car keeps its line, and its speed.
                let mut car = h.world().get::<&mut Driver>(slow).expect("a car");
                car.s = slow_s;
                car.keep_lane(60.0);
                car.car = CarState {
                    offset: line,
                    ..CarState::default()
                };
                car.speed = 0.4 * speed;
                slow_s += f64::from(car.speed * FIXED_DT);
            }
            for (car, x) in beside.iter().zip(&lanes) {
                let mut car = h.world().get::<&mut Driver>(*car).expect("a car");
                car.s = rival_s;
                car.keep_lane(60.0);
                car.car = CarState {
                    offset: *x,
                    ..CarState::default()
                };
                car.speed = rival_speed;
            }
            h.run(&mut game, 1);
            if game.state != GameState::Playing {
                break;
            }
            let driver = h.world().get::<&Driver>(rival).expect("driven");
            assert!(!driver.wrecked, "it never hits the slow car");
            lit |= driver.lamps().braking;
            slowest = slowest.min(driver.speed);
        }
        assert!(lit, "its brake lights lit");
        assert!(
            slowest < 0.8 * speed,
            "it slowed for the car: {slowest} of {speed}"
        );
        // The player, doing nothing, drives into it.
        assert_ne!(game.state, GameState::Playing);
        let wreck = game.wreck.as_ref().expect("a crash");
        assert!(
            wreck.cars.iter().any(|car| car.who == Who::Traffic(rival)),
            "into the rival"
        );
    }

    #[test]
    fn a_tap_of_the_brakes_clears_the_brake_check_and_the_rival_tries_again() {
        let (mut game, mut h, _) = rival_behind(CarRunner::new());
        let mut checks = 0;
        let mut was_braking = false;
        for _ in 0..60 * 25 {
            clear_all_but_the_rival(&game, &h);
            // A tap of most of what the brakes allow, a quarter second after
            // its brake lights come on.
            let tap = braking_for(&game).is_some_and(|t| (0.25..0.25 + 16.0 / 60.0).contains(&t));
            hold_keys(&mut h, if tap { &[Key::Down] } else { &[] });
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing, "clear of it");
            let braking = braking_for(&game).is_some();
            if was_braking && !braking {
                checks += 1;
                assert_eq!(
                    game.rage.map(|r| r.now),
                    Some(Move::Ahead),
                    "in front still"
                );
            }
            was_braking = braking;
            if checks == 3 {
                break;
            }
        }
        assert_eq!(checks, 3, "it tried again, and again");
    }

    #[test]
    fn moving_over_clears_the_brake_check_too_and_it_never_gives_up() {
        let (mut game, mut h, _) = rival_behind(CarRunner::new());
        let mut checks = 0;
        let mut was_braking = false;
        let mut away = None;
        for _ in 0..60 * 25 {
            clear_all_but_the_rival(&game, &h);
            let braking = braking_for(&game);
            if braking.is_none() {
                away = None;
            } else if away.is_none() {
                // Move over toward the middle of the road.
                away = Some(if game.car.offset > 0.0 {
                    Key::Left
                } else {
                    Key::Right
                });
            }
            let steer = away.filter(|_| braking.is_some_and(|t| t < 0.45));
            hold_keys(&mut h, steer.as_slice());
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing, "clear of it");
            let braking = braking_for(&game).is_some();
            if was_braking && !braking {
                checks += 1;
            }
            was_braking = braking;
            if checks == 2 {
                break;
            }
        }
        assert_eq!(checks, 2, "it came back for another");
        assert!(game.rage.is_some(), "still after the player");
    }

    #[test]
    fn holding_up_never_loses_the_rival() {
        let (mut game, mut h, rival) = rival_behind(CarRunner::new());
        let mut pilot = Autopilot::new();
        // Twelve seconds of Up, more than loses the cops.
        for _ in 0..60 * 12 {
            clear_all_but_the_rival(&game, &h);
            hold_on_the_tail(&mut game);
            take_the_wheel(&game, &mut h, &mut pilot);
            h.input_mut().press_key(Key::Up);
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing);
        }
        assert!(game.rage.is_some(), "still after the player");
        assert!(h.world().get::<&Chasing>(rival).is_ok());
        assert!(game.bonuses.is_empty(), "no bonus for it");
    }

    #[test]
    fn a_rival_that_cannot_get_round_a_car_crashes_into_it_for_three_hundred_points() {
        let (mut game, mut h, rival) = rival_behind(CarRunner::new());
        // On the player's tail, in view.
        for _ in 0..60 {
            clear_all_but_the_rival(&game, &h);
            hold_on_the_tail(&mut game);
            h.run(&mut game, 1);
        }
        let behind = h.world().get::<&Chasing>(rival).expect("chasing").behind.at;
        assert!(behind > 0.0 && behind < game.chase_distance(), "{behind}");
        // A slow car pulls into its line just ahead of it, too near to get
        // round or stop for.
        let car = {
            let mut query = h.world().query::<&mut Driver>().without::<&Rival>();
            let (car, driver) = query.iter().next().expect("a car");
            driver.s = game.s - f64::from(behind) * 0.5;
            driver.keep_lane(60.0);
            driver.car = CarState {
                offset: game.car.offset,
                ..CarState::default()
            };
            driver.speed = 0.3 * game.current_speed();
            car
        };
        let mut wrecked = false;
        for _ in 0..60 {
            clear_all_but(&game, &h, &[car]);
            hold_on_the_tail(&mut game);
            h.run(&mut game, 1);
            wrecked = h.world().get::<&Driver>(rival).is_ok_and(|d| d.wrecked);
            if wrecked {
                break;
            }
        }
        assert!(wrecked, "it crashed");
        assert_eq!(game.state, GameState::Playing);
        assert!(game.rage.is_none(), "the chase is over");
        assert!(h.world().get::<&Harmless>(rival).is_ok());
        assert!(h.world().get::<&Harmless>(car).is_ok());
        // 300 points, grown with the run's speed (Up was not held).
        let bonus = game.bonuses.last().expect("a bonus");
        let expected = (config::RIVAL_CRASH_POINTS * game.run_speed() / config::SPEED).round();
        assert_eq!(bonus.points, expected as u32);
        assert!(bonus.points >= 300);
        assert_eq!(
            bonus.kind,
            BonusKind::RivalCrash,
            "its sign: the rival crashed"
        );
    }

    #[test]
    fn taking_an_exit_the_rival_follows_into_the_barrels_from_any_lane() {
        use crate::road::{Kind, Side as RoadSide};
        let ramp = CarRunner::new().at_ramp(2, false, RoadSide::Right, Some(Kind::BelowExit));
        // Begun in the exit's lane, hands off the wheel: it takes the exit.
        let (mut game, mut h, rival) = rival_behind(ramp);
        // The rival kept on its tail, but in the far lane from the exit.
        let far = CarRunner::lane_x(0);
        let mut frames = 0;
        while game.road.taken().is_none() && frames < 60 * 20 {
            clear_all_but_the_rival(&game, &h);
            hold_on_the_tail(&mut game);
            if let Ok(mut chasing) = h.world().get::<&mut Chasing>(rival) {
                chasing.across = Follow { at: far, rate: 0.0 };
                chasing.place = None;
            }
            h.input_mut().press_key(Key::Up);
            h.run(&mut game, 1);
            frames += 1;
        }
        let across = h.world().get::<&Ghost>(rival).map(|ghost| ghost.offset);
        assert!(
            across.as_ref().is_ok_and(|x| (x - far).abs() < 1.0),
            "in the far lane: {across:?}"
        );
        assert!(game.road.taken().is_some(), "took the exit");
        assert_eq!(game.state, GameState::Playing);
        assert!(game.rage.is_none(), "its chase is over");
        assert!(game.bonuses.is_empty(), "nothing for the exit itself");
        // It never takes the ramp: it hits the crash cushion at the gore.
        assert!(h.world().get::<&RampRider>(rival).is_err());
        let mut struck = false;
        for _ in 0..60 * 2 {
            h.run(&mut game, 1);
            struck = game
                .old_wrecks
                .iter()
                .any(|wreck| wreck.cars.iter().any(|car| car.who == Who::Traffic(rival)));
            if struck {
                break;
            }
        }
        assert!(struck, "it hit the cushion");
        let bonus = game.bonuses.last().expect("a bonus for its crash");
        assert!(
            bonus.points >= 2 * 300,
            "{}: 300, grown, doubled by Up",
            bonus.points
        );
    }

    #[test]
    fn the_rival_in_front_as_the_player_takes_an_exit_crashes_where_it_is() {
        use crate::road::{Kind, Side as RoadSide};
        // Begun in the exit's lane, hands off the wheel: it takes the exit,
        // the rival come past by then, in front of it.
        let ramp =
            CarRunner::new()
                .with_seed(2)
                .at_ramp(2, true, RoadSide::Right, Some(Kind::BelowExit));
        let (mut game, mut h, rival) = rival_behind(ramp);
        let half = game.half_of(config::RIVAL_CAR).x;
        let (mut in_front, mut last) = (false, None);
        for _ in 0..60 * 30 {
            if game.road.taken().is_some() {
                break;
            }
            clear_all_but_the_rival(&game, &h);
            if let Ok(chasing) = h.world().get::<&Chasing>(rival) {
                in_front = chasing.behind.at < 0.0;
                // Chasing, it keeps between the road's rails where it is:
                // never past the gore onto the ramp.
                let s = game.s - f64::from(chasing.behind.at);
                let rails = lanes::rails(&game.road, s);
                let x = chasing.across.at;
                assert!(
                    x >= rails.left + half - 0.05 && x <= rails.right - half + 0.05,
                    "{x} between {rails:?} at {s}"
                );
                last = Some((s, x));
            }
            // Clear of its brake checks.
            let tap = braking_for(&game).is_some_and(|t| (0.25..0.25 + 16.0 / 60.0).contains(&t));
            hold_keys(&mut h, if tap { &[Key::Down] } else { &[] });
            h.run(&mut game, 1);
            assert_eq!(game.state, GameState::Playing);
        }
        assert!(game.road.taken().is_some(), "took the exit");
        assert!(in_front, "with the rival in front");
        assert!(game.rage.is_none(), "its chase is over");
        // It crashes where it was, beside the exit, its crash played out on
        // the road left; and the run goes on.
        let (was_s, was_x) = last.expect("it chased");
        let (mut struck, mut paid) = (false, false);
        for _ in 0..60 * 10 {
            hold_keys(&mut h, &[]);
            h.run(&mut game, 1);
            let car = game
                .old_wrecks
                .iter()
                .flat_map(|wreck| &wreck.cars)
                .find(|car| car.who == Who::Traffic(rival))
                .map(|car| (car.s, car.at));
            if let Some((s, _)) = car.filter(|_| !struck) {
                assert!((s - was_s).abs() < 3.0, "where it was: {s} not {was_s}");
                paid = game.bonuses.last().map(|bonus| bonus.kind) == Some(BonusKind::RivalCrash);
                struck = true;
            }
            for wreck in &game.old_wrecks {
                for car in &wreck.cars {
                    let old = game.old_road.as_ref().expect("the road left");
                    assert!(old.holds(car.s), "its wreck on the road left: {}", car.s);
                }
            }
            if game.state != GameState::Playing {
                break;
            }
        }
        assert!(struck, "it crashed (from {was_x} across)");
        assert!(paid, "for the rival's crash");
    }

    #[test]
    fn begun_in_road_rage_every_run_starts_with_the_rival_on_the_tail() {
        let (mut game, mut h, first) = rival_behind(CarRunner::new());
        // Doing nothing, the player drives into its brake check.
        for _ in 0..60 * 15 {
            if game.state != GameState::Playing {
                break;
            }
            clear_all_but_the_rival(&game, &h);
            hold_keys(&mut h, &[]);
            h.run(&mut game, 1);
        }
        while game.state == GameState::Crashing {
            h.run(&mut game, 1);
        }
        assert_eq!(game.state, GameState::GameOver);
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        h.run(&mut game, 1);
        assert_eq!(game.state, GameState::Playing);
        assert!(game.rage.is_some(), "after the player again");
        let second = game.sent.expect("another rival");
        assert_ne!(first, second);
        assert!(!h.world().contains(first), "the last one gone");
        assert_eq!(h.world().query::<&Rival>().iter().count(), 1);
    }

    #[test]
    fn the_rival_shares_the_players_car_in_a_texture_of_its_own() {
        let (game, _h) = started();
        let rival = &game.traffic_cars[config::RIVAL_CAR];
        let player = &game.player_car;
        assert_eq!(rival.parts.len(), player.parts.len());
        assert_eq!(rival.footprint, player.footprint);
        let mut textured = 0;
        for (theirs, ours) in rival.parts.iter().zip(&player.parts) {
            assert_eq!(theirs.glow, ours.glow, "the same lamps");
            assert_eq!(theirs.local, ours.local, "in the same places");
            if ours.texture.is_some() {
                // Its bodywork and wheels: the same meshes, uploaded once, in
                // a texture of its own.
                assert_eq!(theirs.mesh, ours.mesh, "the same meshes");
                assert!(theirs.texture.is_some());
                assert_ne!(theirs.texture, ours.texture, "its own colours");
                textured += 1;
            }
        }
        assert!(textured > 0);
    }

    #[test]
    fn a_diagnostics_capture_logs_the_games_own_columns_and_facts() {
        use stickshift_core::driver::Loop;
        use stickshift_core::{Clock, DiagnosticsConfig, Session, View};
        use stickshift_render_api::NullRenderer;
        let dir = std::env::temp_dir().join(format!("offramp-capture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::new(Loop::new(), None, true);
        session.set_diagnostics(DiagnosticsConfig {
            dir: dir.clone(),
            name: String::from("offramp"),
            footage: None,
            start_at_launch: false,
        });
        let (mut game, mut renderer) = (CarRunner::new().with_seed(9), NullRenderer::new());
        let _ = session.resume(View::new(1280, 720, 1.0), &mut game, &mut renderer);
        session.lp.input.press_key(Key::Space);
        let _ = session.frame(Clock::FixedStep, &mut game, &mut renderer);
        session.lp.input.release_key(Key::Space);
        let folder = session
            .start_diagnostics(&game, &mut renderer)
            .expect("a capture");
        for _ in 0..120 {
            let _ = session.frame(Clock::FixedStep, &mut game, &mut renderer);
        }
        let summary = session
            .stop_diagnostics(&mut renderer)
            .expect("capturing")
            .expect("finished");
        assert_eq!(summary.frames, 120);
        let frames = std::fs::read_to_string(folder.join("frames.csv")).expect("frames.csv");
        let mut lines = frames.lines();
        let header: Vec<&str> = lines.next().expect("a header").split(',').collect();
        for column in [
            "state",
            "s",
            "speed",
            "car_x",
            "road_x",
            "road_d",
            "score",
            "time_of_day",
        ] {
            assert!(header.contains(&column), "{column} in {header:?}");
        }
        let at = |row: &str, name: &str| -> String {
            let i = header.iter().position(|c| *c == name).expect("a column");
            row.split(',').nth(i).expect("a field").to_owned()
        };
        let rows: Vec<&str> = lines.collect();
        assert_eq!(rows.len(), 120);
        assert_eq!(at(rows[0], "state"), "Playing");
        let along = |row: &str| at(row, "s").parse::<f64>().expect("s");
        assert!(along(rows[119]) > along(rows[0]), "it drove on");
        let json = std::fs::read_to_string(folder.join("session.json")).expect("session.json");
        assert!(json.contains("\"seed\": \"9\""), "{json}");
        assert!(json.contains("\"game\": \"Offramp\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Boot a game opening on its title (with `seed`'s road) and run it to
    /// where its start key is first taken.
    fn on_the_title(seed: u64) -> (CarRunner, Headless) {
        let mut game = CarRunner::new().with_seed(seed).with_intro();
        let mut h = Headless::new();
        let frames = (Title::prompt_at() / FIXED_DT).ceil() as u32 + 1;
        h.run(&mut game, frames);
        assert!(
            game.title.is_some_and(|t| t.ready()),
            "the start key is taken"
        );
        (game, h)
    }

    /// Tap the start key for one frame.
    fn tap_start(game: &mut CarRunner, h: &mut Headless) {
        h.input_mut().press_key(Key::Space);
        h.run(game, 1);
        h.input_mut().release_key(Key::Space);
    }

    /// The traffic on the road: each car's entity, lane and how far along.
    fn traffic_on(h: &Headless) -> Vec<(Entity, usize, f64)> {
        h.scene()
            .world()
            .query::<&Driver>()
            .iter()
            .map(|(e, driver)| (e, driver.lane, driver.s))
            .collect()
    }

    #[test]
    fn the_title_takes_the_start_key_only_once_its_main_menu_is_up() {
        let mut game = CarRunner::new()
            .with_time_of_day(TimeOfDay::Fixed(Phase::Night))
            .with_intro();
        let mut h = Headless::new();
        let title = game.title.expect("a title");
        assert_eq!(game.s, title.entry_s(), "the car waits back down the road");
        // Pressed through the logos and as the view comes up: nothing.
        let mut seconds = 0.0;
        for at in [0.5, 2.0, 3.5, 5.0, Title::prompt_at() - 0.1] {
            let frames = ((at - seconds) / FIXED_DT).round() as u32;
            h.run(&mut game, frames);
            tap_start(&mut game, &mut h);
            seconds = at + FIXED_DT;
            assert_eq!(game.state, GameState::Ready, "at {at}s: nothing skips it");
            assert!(game.title.is_some_and(|t| t.drive_in.is_none()));
            // The car waits out of sight: not drawn, and its lamps not lit.
            assert!(game.car_hidden() && !game.player_shown());
            let (car, turn) = (game.player_position(), game.player_rotation());
            let lights = game.night_lights(h.scene().world(), 1.0);
            for lamp in &game.player_car.headlamps {
                let at = car + turn * *lamp;
                assert!(
                    lights.iter().all(|l| l.position.distance(at) > 1e-3),
                    "at {at}s: its headlamps are lit",
                );
            }
        }
        // Once the main menu is up, the start key (DRIVE) sends the car in.
        h.run(&mut game, 20);
        tap_start(&mut game, &mut h);
        assert_eq!(game.state, GameState::Arriving);
        assert!(
            !game.car_hidden() && game.player_shown(),
            "the car is in sight"
        );
    }

    #[test]
    fn a_second_after_the_start_key_the_car_has_come_in_past_the_drone_and_the_player_has_it() {
        let (mut game, mut h) = on_the_title(7);
        let title = game.title.expect("a title");
        tap_start(&mut game, &mut h);
        assert_eq!(game.state, GameState::Arriving);
        let mut along = vec![game.s];
        let mut steps = 0;
        while game.state == GameState::Arriving {
            h.run(&mut game, 1);
            steps += 1;
            along.push(game.s);
            assert!(steps <= 60, "still coming in after a second");
            assert_eq!(game.distance, 0.0, "nothing scores until the run begins");
        }
        // One second of steps from the key, and the player has it.
        assert_eq!(steps, 60);
        assert_eq!(game.state, GameState::Playing);
        assert!(game.title.is_none(), "the title is over");
        // From back down the road, up past the drone, to where the run begins.
        assert!(
            (along[0] - title.entry_s()).abs() < 1e-9,
            "from where it waited"
        );
        assert!(along.windows(2).all(|w| w[1] > w[0]), "forward all the way");
        assert!(
            along.iter().any(|&s| s < title.drone_s() - 50.0),
            "from far back"
        );
        assert!(
            (game.s - title.start).abs() < 1e-9,
            "to where the run begins"
        );
        assert!((game.current_speed() - game.run_speed()).abs() < 1e-6);
        assert_eq!((game.points, game.run_time), (0.0, 0.0));
        // The camera is the chase camera, where it would be, its lens its own.
        let car = game.player_position();
        let forward = Road::forward(game.camera_heading());
        let camera = h.camera();
        let position = game.chase.desired_position(car, forward);
        assert!(
            camera.position().distance(position) < 0.05,
            "{:?}",
            camera.position()
        );
        assert!(camera.target().distance(game.chase.desired_target(car)) < 0.05);
        assert!((camera.fov_y() - config::CAMERA_FOV_DEG.to_radians()).abs() < 1e-6);
        // The signs fade up, and the world behind is let go as usual again.
        assert!(game.signs_alpha() < 1.0);
        h.run(&mut game, 1);
        assert_eq!(h.scene().config().despawn_behind, config::DESPAWN_BEHIND);
        h.run(&mut game, (config::HUD_FADE_SECONDS / FIXED_DT) as u32 + 1);
        assert_eq!(game.signs_alpha(), 1.0);
        assert_eq!(game.state, GameState::Playing, "and the run goes on");
    }

    #[test]
    fn the_car_comes_in_down_an_open_lane_and_touches_nothing() {
        for seed in [1, 7, 42, 99, 2026, 31337] {
            let (mut game, mut h) = on_the_title(seed);
            tap_start(&mut game, &mut h);
            while game.state == GameState::Arriving {
                h.run(&mut game, 1);
                let me = Footprint::at(game.car.offset, 0.0, game.player_car.footprint, 0.0);
                let world = h.scene().world();
                for (_, (driver, variant)) in world.query::<(&Driver, &TrafficVariant)>().iter() {
                    let half = pick_model(&game.traffic_cars, variant.0).expect("a model");
                    let ahead = (driver.s - game.s) as f32;
                    let it =
                        Footprint::at(driver.car.offset, ahead, half.footprint, driver.car.heading);
                    assert!(!it.overlaps(&me), "seed {seed}: through a car at {ahead}");
                }
            }
            assert_eq!(game.state, GameState::Playing, "seed {seed}");
        }
    }

    #[test]
    fn the_drones_view_keeps_traffic_coming_up_the_lanes_beside_the_cars_and_its_own_open() {
        let mut game = CarRunner::new().with_intro();
        let mut h = Headless::new();
        h.run(&mut game, 1);
        let title = game.title.expect("a title");
        let count = traffic_on(&h).len();
        let mut was: HashMap<Entity, f64> = HashMap::new();
        let (mut passed, mut least) = (0, usize::MAX);
        for _ in 0..90 * 60 {
            h.run(&mut game, 1);
            let cars = traffic_on(&h);
            for &(entity, lane, s) in &cars {
                // The car's lane open from the far end of the view to past the
                // drone, where its lane's cars come back in.
                let open =
                    title.far_s()..title.drone_s() + f64::from(config::DRONE_LANE_CLEAR) - 0.5;
                assert!(
                    lane != title.lane || !open.contains(&s),
                    "a car in its lane at {s}"
                );
                if was
                    .get(&entity)
                    .is_some_and(|&before| before < title.drone_s() && s >= title.drone_s())
                {
                    passed += 1;
                }
                was.insert(entity, s);
            }
            assert_eq!(cars.len(), count, "none lost, none gained");
            let in_view = cars
                .iter()
                .filter(|&&(_, _, s)| (title.far_s()..title.drone_s()).contains(&s))
                .count();
            least = least.min(in_view);
        }
        assert!(least >= 5, "only {least} cars in the drone's view at times");
        assert!(
            passed >= 30,
            "only {passed} cars went by the drone in 90 seconds"
        );
        assert_eq!(game.state, GameState::Ready, "still on the title");
    }

    #[test]
    fn the_drones_view_stands_back_to_its_far_end_until_the_player_has_the_car() {
        let (mut game, mut h) = on_the_title(7);
        let title = game.title.expect("a title");
        let interval = f64::from(h.scene().config().spawn_interval);
        // The nearest end of the road's decks, back down the road.
        let back = |game: &CarRunner, h: &Headless| -> f64 {
            h.scene()
                .world()
                .query::<(&TransformComponent, &RoadTag)>()
                .iter()
                .map(|(_, (t, _))| game.road.plane(t.transform.position).y)
                .fold(f64::MAX, f64::min)
        };
        let chunk = f64::from(config::TERRAIN_CHUNK);
        let ground = |game: &CarRunner| {
            game.terrain
                .front()
                .map_or(f64::MAX, |c| c.index as f64 * chunk)
        };
        assert!(
            back(&game, &h) <= title.far_s() + interval,
            "{}",
            back(&game, &h)
        );
        assert!(ground(&game) <= title.far_s(), "{}", ground(&game));
        assert!(h.scene().config().despawn_behind > config::DESPAWN_BEHIND);
        // While the car comes in and the drone still looks back, it stands.
        tap_start(&mut game, &mut h);
        h.run(&mut game, 40);
        assert_eq!(game.state, GameState::Arriving);
        assert!(back(&game, &h) <= title.far_s() + interval);
        // Once the player has it, it goes as usual.
        h.run(&mut game, 30);
        assert_eq!(game.state, GameState::Playing);
        let kept = game.s - f64::from(config::DESPAWN_BEHIND) - interval;
        assert!(
            back(&game, &h) >= kept,
            "{} behind {}",
            back(&game, &h),
            game.s
        );
        assert!(ground(&game) >= game.s - f64::from(config::TERRAIN_BEHIND) - chunk);
    }

    #[test]
    fn a_replay_after_the_title_starts_at_once() {
        let (mut game, mut h) = on_the_title(7);
        tap_start(&mut game, &mut h);
        h.run(&mut game, 60);
        assert_eq!(game.state, GameState::Playing);
        game.state = GameState::GameOver;
        tap_start(&mut game, &mut h);
        assert_eq!(game.state, GameState::Playing, "no title, no drive-in");
        assert!(game.title.is_none());
    }

    #[test]
    fn the_title_sounds_its_traffic_then_the_cars_crescendo_its_whoosh_and_the_drop() {
        let mut game = CarRunner::new().with_intro();
        let mut h = Headless::new();
        h.run(&mut game, 2);
        let sounds = game.sounds.clone().expect("loaded in init");
        // The freeway's sound, alone, up out of silence as the title opens.
        let traffic = game.traffic_layer.expect("the traffic is up");
        assert_eq!(h.audio().layer_sound(traffic), Some(sounds.traffic));
        assert_eq!(
            h.audio().layer_volume(traffic),
            Some(config::TITLE_TRAFFIC_VOLUME)
        );
        assert_eq!(h.audio().looping(), None, "no music on the title");
        assert!(game.engine.is_none(), "nor the car, out of sight");
        let frames = (Title::prompt_at() / FIXED_DT).ceil() as u32;
        h.run(&mut game, frames);
        assert_eq!(h.audio().looping(), None);
        assert_eq!(
            game.traffic_layer,
            Some(traffic),
            "the same traffic all along"
        );

        // The start key: the car's engine coming up from far off to its
        // crescendo, its note rising, and the traffic sinking under it.
        tap_start(&mut game, &mut h);
        let engine = game.engine.expect("its engine");
        let (crescendo, high) = (
            config::ENGINE_CRESCENDO_VOLUME,
            config::ENGINE_CRESCENDO_RATE.1,
        );
        assert_eq!(h.audio().layer_volume(engine.hum), Some(crescendo.0));
        assert_eq!(h.audio().layer_volume(engine.roar), Some(crescendo.1));
        for layer in [engine.hum, engine.roar] {
            assert_eq!(h.audio().layer_rate(layer), Some(high), "its note rising");
        }
        assert_eq!(
            h.audio().layer_volume(traffic),
            Some(config::TRAFFIC_VOLUME)
        );
        assert_eq!(h.audio().looping(), None, "no music yet");

        // The whoosh, once, begun ahead of the car going by the drone.
        let title = game.title.expect("the title");
        let passing = title.passing(game.run_speed());
        let mut whooshed_at = None;
        while game.state == GameState::Arriving {
            let before = h.audio().one_shots_of(sounds.pass_by);
            h.run(&mut game, 1);
            if h.audio().one_shots_of(sounds.pass_by) > before {
                assert!(whooshed_at.is_none(), "only once");
                whooshed_at = game.title.and_then(|t| t.progress());
            }
        }
        let at = whooshed_at.expect("the whoosh");
        let lead = (passing - at) * config::TITLE_DRIVE_IN;
        assert!(
            (lead - config::PASS_BY_LEAD).abs() <= FIXED_DT + 1e-4,
            "begun {lead}s before the pass",
        );
        assert_eq!(h.audio().one_shots_of(sounds.pass_by), 1);

        // The drop: the crescendo falls away, the music cuts in.
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(h.audio().looping(), Some(sounds.music));
        assert_eq!(h.audio().loop_starts(), 1);
        assert_eq!(h.audio().layer_volume(engine.roar), Some(Volume::SILENT));
        assert_eq!(
            h.audio().layer_volume(engine.hum),
            Some(config::ENGINE_HUM_VOLUME)
        );
        for layer in [engine.hum, engine.roar] {
            assert_eq!(h.audio().layer_rate(layer), Some(1.0), "back to cruising");
        }
        assert_eq!(
            h.audio().layer_volume(traffic),
            Some(config::TRAFFIC_VOLUME)
        );
        assert_eq!(
            h.audio().layer_starts(),
            3,
            "the traffic and the engine's two"
        );
        // Up held brings the roar back, as it would.
        h.input_mut().press_key(Key::Up);
        h.run(&mut game, 1);
        assert_eq!(
            h.audio().layer_volume(engine.roar),
            Some(config::ENGINE_ROAR_VOLUME)
        );
    }

    use stickshift_render_api::RenderDevice as _;

    /// Tap `key` for one frame.
    fn tap(game: &mut CarRunner, h: &mut Headless, key: Key) {
        h.input_mut().press_key(key);
        h.run(game, 1);
        h.input_mut().release_key(key);
    }

    /// Click the mouse's left button at the middle of `rect` (drawable
    /// pixels), for one frame.
    fn click(game: &mut CarRunner, h: &mut Headless, rect: [f32; 4]) {
        let scale = f64::from(h.renderer().surface_scale());
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        h.input_mut()
            .set_cursor_position(f64::from(x) / scale, f64::from(y) / scale);
        h.input_mut().press_mouse(MouseButton::Left);
        h.run(game, 1);
        h.input_mut().release_mouse(MouseButton::Left);
    }

    #[test]
    fn paused_the_world_stands_still_and_the_car_goes_quiet_until_it_resumes() {
        let (mut game, mut h) = started();
        h.run(&mut game, 120);
        let engine = game.engine.expect("its engine");
        tap(&mut game, &mut h, Key::Escape);
        assert_eq!(game.state, GameState::Paused);
        assert_eq!(
            PauseChoice::ALL[game.pause_wheel.picked()],
            PauseChoice::Resume
        );
        assert_eq!(h.audio().layer_volume(engine.hum), Some(Volume::SILENT));
        let (s, run, points) = (game.s, game.run_time, game.points);
        let traffic = traffic_on(&h);
        let day = game.day.seconds();
        // Held Up and steering do nothing while paused.
        h.input_mut().press_key(Key::Up);
        h.input_mut().press_key(Key::Left);
        h.run(&mut game, 180);
        h.input_mut().release_key(Key::Up);
        h.input_mut().release_key(Key::Left);
        assert_eq!(game.state, GameState::Paused);
        assert_eq!(
            (game.s, game.run_time, game.points),
            (s, run, points),
            "it stands still"
        );
        assert_eq!(traffic_on(&h), traffic, "and so does the traffic");
        assert_eq!(game.day.seconds(), day, "and the day");
        assert_eq!(
            h.audio().looping(),
            game.sounds.as_ref().map(|s| s.music),
            "the music plays on"
        );
        // Escape resumes it where it was, the engine's hum back.
        tap(&mut game, &mut h, Key::Escape);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(
            h.audio().layer_volume(engine.hum),
            Some(config::ENGINE_HUM_VOLUME)
        );
        h.run(&mut game, 10);
        assert!(game.s > s, "it drives on");
        // The pause button pauses it too; RESUME resumes it.
        let rect = game
            .pause_button_rect(h.renderer())
            .expect("the pause button");
        click(&mut game, &mut h, rect);
        assert_eq!(game.state, GameState::Paused);
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(
            game.state,
            GameState::Playing,
            "RESUME, highlighted, resumes"
        );
        // A click anywhere else does nothing.
        click(&mut game, &mut h, [300.0, 300.0, 1.0, 1.0]);
        assert_eq!(game.state, GameState::Playing);
    }

    /// Put the cursor at `at` (drawable pixels), the mouse's left button
    /// `held` or not, for one frame.
    fn mouse(game: &mut CarRunner, h: &mut Headless, at: [f32; 2], held: bool) {
        let scale = f64::from(h.renderer().surface_scale());
        h.input_mut()
            .set_cursor_position(f64::from(at[0]) / scale, f64::from(at[1]) / scale);
        if held {
            h.input_mut().press_mouse(MouseButton::Left);
        } else {
            h.input_mut().release_mouse(MouseButton::Left);
        }
        h.run(game, 1);
    }

    /// Tap the mouse at `at` (drawable pixels): down for a frame, then up.
    fn tap_at(game: &mut CarRunner, h: &mut Headless, at: [f32; 2]) {
        mouse(game, h, at, true);
        mouse(game, h, at, false);
    }

    #[test]
    fn the_main_menus_wheel_turns_and_drive_sends_the_car_in() {
        let (mut game, mut h) = on_the_title(7);
        let choice = |game: &CarRunner| game.title.map(|t| t.choice());
        assert_eq!(choice(&game), Some(MainChoice::Drive));
        tap(&mut game, &mut h, Key::Down);
        assert_eq!(choice(&game), Some(MainChoice::Handbook));
        assert_eq!(game.state, GameState::Ready, "turned, not pressed");
        let wheel = game.main_menu_rects(h.renderer()).expect("its wheel");
        let band = [
            wheel.band[0] + wheel.band[2] * 0.5,
            wheel.band[1] + wheel.band[3] * 0.5,
        ];
        h.run(&mut game, 30);
        // Dragged up an item, the next comes up into the band: CARS.
        mouse(&mut game, &mut h, band, true);
        for k in 1..=5 {
            let up = [band[0], band[1] - wheel.spacing * k as f32 / 5.0];
            mouse(&mut game, &mut h, up, true);
        }
        mouse(&mut game, &mut h, [band[0], band[1] - wheel.spacing], false);
        assert_eq!(choice(&game), Some(MainChoice::Unlockables));
        h.run(&mut game, 30);
        // On from it, a tap on the item under the band: SETTINGS, then QUIT,
        // the last; and again, DRIVE, round the wheel from the last to the
        // first.
        tap_at(&mut game, &mut h, [band[0], band[1] + wheel.spacing]);
        assert_eq!(choice(&game), Some(MainChoice::Settings));
        assert_eq!(game.state, GameState::Ready, "turned, not pressed");
        assert!(!game.title.is_some_and(|t| t.settings_open));
        h.run(&mut game, 30);
        tap_at(&mut game, &mut h, [band[0], band[1] + wheel.spacing]);
        assert_eq!(choice(&game), Some(MainChoice::Quit));
        assert_eq!(game.state, GameState::Ready, "turned, not pressed");
        h.run(&mut game, 30);
        tap_at(&mut game, &mut h, [band[0], band[1] + wheel.spacing]);
        assert_eq!(choice(&game), Some(MainChoice::Drive));
        h.run(&mut game, 30);
        // And a tap on the band drives.
        tap_at(&mut game, &mut h, band);
        assert_eq!(game.state, GameState::Arriving, "DRIVE drives");
    }

    #[test]
    fn quit_on_the_main_menu_closes_the_game() {
        let (mut game, mut h) = on_the_title(7);
        // Up from DRIVE, round the wheel: QUIT, the last.
        tap(&mut game, &mut h, Key::Up);
        assert_eq!(game.title.map(|t| t.choice()), Some(MainChoice::Quit));
        let ran = h.frames_run();
        h.run(&mut game, 10);
        assert_eq!(h.frames_run(), ran + 10, "turned to, it runs on");
        tap(&mut game, &mut h, Key::Space);
        let ran = h.frames_run();
        h.run(&mut game, 10);
        assert_eq!(h.frames_run(), ran, "pressed, the game has asked to close");
    }

    #[test]
    fn settings_open_in_the_main_menus_place_turn_the_fps_count_on_and_off_and_go_back() {
        let folder = std::env::temp_dir().join(format!("offramp-settings-{}", std::process::id()));
        let path = folder.join("save.txt");
        let _ = std::fs::remove_file(&path);
        let (game, mut h) = on_the_title(7);
        let mut game = game.with_save(Some(path.clone()));
        let open = |game: &CarRunner| game.title.is_some_and(|t| t.settings_open);
        let shown = |game: &CarRunner| game.title.map(|t| t.settings_shown());
        // Up twice from DRIVE, round the wheel: SETTINGS, over QUIT.
        tap(&mut game, &mut h, Key::Up);
        tap(&mut game, &mut h, Key::Up);
        assert_eq!(game.title.map(|t| t.choice()), Some(MainChoice::Settings));
        tap(&mut game, &mut h, Key::Space);
        assert!(open(&game), "SETTINGS opens them");
        assert_eq!(game.state, GameState::Ready, "on the title still");
        assert_eq!(
            game.title.map(|t| t.setting()),
            Some(SettingsChoice::FpsCount)
        );
        h.run(&mut game, 30);
        assert_eq!(shown(&game), Some(1.0), "faded over");
        // Space turns the FPS count on, kept; and the main menu's keys are
        // not taken: nothing drives.
        assert!(!game.show_fps, "off to begin with");
        tap(&mut game, &mut h, Key::Space);
        assert!(game.show_fps, "on");
        assert!(Save::load(&path).fps, "kept");
        assert_eq!(game.state, GameState::Ready);
        assert_eq!(game.title.map(|t| t.choice()), Some(MainChoice::Settings));
        // And off again with a tap on the band.
        h.run(&mut game, 30);
        let wheel = game.settings_menu_rects(h.renderer()).expect("their wheel");
        let band = [
            wheel.band[0] + wheel.band[2] * 0.5,
            wheel.band[1] + wheel.band[3] * 0.5,
        ];
        tap_at(&mut game, &mut h, band);
        assert!(!game.show_fps, "off");
        assert!(!Save::load(&path).fps, "kept off");
        // Down: BACK, and no further (a list); Space, back to the main menu.
        tap(&mut game, &mut h, Key::Down);
        tap(&mut game, &mut h, Key::Down);
        assert_eq!(game.title.map(|t| t.setting()), Some(SettingsChoice::Back));
        assert!(open(&game), "turned, not pressed");
        tap(&mut game, &mut h, Key::Space);
        assert!(!open(&game), "BACK");
        h.run(&mut game, 30);
        assert_eq!(shown(&game), Some(0.0), "faded back");
        assert_eq!(game.title.map(|t| t.choice()), Some(MainChoice::Settings));
        // Open again, first again; Escape goes back too.
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(
            game.title.map(|t| t.setting()),
            Some(SettingsChoice::FpsCount)
        );
        tap(&mut game, &mut h, Key::Escape);
        assert!(!open(&game), "Escape");
        assert_eq!(game.state, GameState::Ready, "and the game runs on");
        // A game built on the save shows the FPS count as it was left.
        tap(&mut game, &mut h, Key::Space);
        tap(&mut game, &mut h, Key::Space);
        assert!(CarRunner::new().with_save(Some(path.clone())).show_fps);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn game_over_restarts_or_quits_to_the_main_menu_from_its_wheel() {
        let (mut game, mut h) = started();
        let picked = |game: &CarRunner| OverChoice::ALL[game.over_wheel.picked()];
        assert!(drive_until_over(&mut game, &mut h, 3000), "a crash");
        assert_eq!(picked(&game), OverChoice::Restart, "RESTART to begin with");
        // Space presses it: another run, as ever.
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Playing);
        assert!(drive_until_over(&mut game, &mut h, 3000), "another crash");
        assert_eq!(picked(&game), OverChoice::Restart, "RESTART again");
        // So does a tap on its band.
        h.run(&mut game, 30);
        let wheel = game.game_over_rects(h.renderer()).expect("its wheel");
        let band = [
            wheel.band[0] + wheel.band[2] * 0.5,
            wheel.band[1] + wheel.band[3] * 0.5,
        ];
        tap_at(&mut game, &mut h, band);
        assert_eq!(game.state, GameState::Playing, "tapped");
        assert!(drive_until_over(&mut game, &mut h, 3000), "a third crash");
        // Down: QUIT, and no further; Space, back to the main menu.
        tap(&mut game, &mut h, Key::Down);
        tap(&mut game, &mut h, Key::Down);
        assert_eq!(picked(&game), OverChoice::Quit);
        assert_eq!(game.state, GameState::GameOver, "turned, not pressed");
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Ready);
        assert!(game.title.is_some(), "the main menu");
        assert_eq!(game.score(), 0);
    }

    #[test]
    fn quit_ends_the_run_unscored_and_brings_the_main_menu_up_further_along_the_road() {
        let (mut game, mut h) = start(CarRunner::new().with_chase(true));
        h.run(&mut game, 60);
        let (best, was) = (game.best_score(), game.s);
        assert!(game.score() > 0);
        assert!(
            h.scene().world().query::<&Cop>().iter().count() > 0,
            "a cop on its tail"
        );
        tap(&mut game, &mut h, Key::Escape);
        assert_eq!(game.state, GameState::Paused);
        tap(&mut game, &mut h, Key::Down);
        assert_eq!(
            PauseChoice::ALL[game.pause_wheel.picked()],
            PauseChoice::Quit
        );
        tap(&mut game, &mut h, Key::Space);
        // The main menu, on a title of its own on along the road: its sign
        // up on black, the black lifting; the car waiting back from its drone.
        assert_eq!(game.state, GameState::Ready);
        let title = game.title.expect("a title");
        assert!(title.clock >= Title::reveal_at() && title.black() > 0.9);
        assert!(
            title.far_s() >= was - f64::from(config::DESPAWN_BEHIND),
            "on along the road"
        );
        assert_eq!(game.s, title.entry_s());
        assert!(game.car_hidden());
        // The run gone, unscored: no score, no best from it, no cops.
        assert_eq!((game.score(), game.best_score()), (0, best));
        assert!(game.pursuit.is_none());
        assert_eq!(
            h.scene().world().query::<&Cop>().iter().count(),
            0,
            "the cops gone"
        );
        // Its sound: no engine, no music, the traffic up on its own.
        assert!(game.engine.is_none());
        assert_eq!(h.audio().looping(), None);
        let traffic = game.traffic_layer.expect("the traffic");
        assert_eq!(
            h.audio().layer_volume(traffic),
            Some(config::TITLE_TRAFFIC_VOLUME)
        );
        // Its world stands back to the far end of the drone's view, its car's
        // lane open down it.
        let interval = f64::from(h.scene().config().spawn_interval);
        let back = h
            .scene()
            .world()
            .query::<(&TransformComponent, &RoadTag)>()
            .iter()
            .map(|(_, (t, _))| game.road.plane(t.transform.position).y)
            .fold(f64::MAX, f64::min);
        assert!(
            back <= title.far_s() + interval,
            "{back} for {}",
            title.far_s()
        );
        let open = title.far_s()..title.drone_s() + f64::from(config::DRONE_LANE_CLEAR) - 0.5;
        assert!(traffic_on(&h)
            .iter()
            .all(|&(_, lane, s)| lane != title.lane || !open.contains(&s)));
        // And DRIVE drives from it, a fresh run.
        h.run(&mut game, (config::TITLE_REVEAL[1] / FIXED_DT) as u32 + 60);
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Arriving);
        h.run(&mut game, 60);
        assert_eq!(game.state, GameState::Playing);
        assert!((game.s - title.start).abs() < 1e-9);
        assert_eq!((game.points, game.distance), (0.0, 0.0));
        assert_eq!(
            h.audio().looping(),
            game.sounds.as_ref().map(|s| s.music),
            "the music again"
        );
    }

    #[test]
    fn quit_on_a_road_with_no_room_for_a_clear_title_still_brings_the_main_menu_up() {
        // A two-way freeway early in the session: its interchanges' ramps all
        // on the right, so it never bends between them, and no curves between
        // them yet, so they come 500 to 700 apart, never far enough for the
        // drone's view and twice their open ground either side of it. QUIT
        // used to look on down it for ever.
        let (mut game, mut h) = start(CarRunner::new().with_level(2, true));
        let back = f64::from(config::DRONE_VIEW + config::DRONE_PASS);
        let clear = 2.0 * f64::from(config::INTERCHANGE_OPEN);
        game.road.extend_to(game.s + 20_000.0, 0.0);
        let at: Vec<f64> = game.road.crossings().map(|c| c.s).collect();
        assert!(at.len() > 20);
        assert!(
            at.windows(2).all(|w| w[1] - w[0] < back + 2.0 * clear),
            "no room anywhere: {at:?}"
        );
        // The title comes all the same, not far on, where its view is as
        // far from every interchange as it can be: past their open ground.
        let search = f64::from(config::TITLE_SEARCH + config::DRONE_ROOM);
        let here = game.s;
        for _ in 0..4 {
            let start = game.title_start_ahead();
            assert!(start <= game.s + back + search, "{start} from {}", game.s);
            let (lo, hi) = (start - back, start);
            let room = at
                .iter()
                .map(|&c| (lo - c).max(c - hi).max(0.0))
                .fold(f64::INFINITY, f64::min);
            assert!(
                room > f64::from(config::INTERCHANGE_OPEN),
                "its view {room} from an interchange"
            );
            game.s += 777.0;
        }
        game.s = here;
        // And QUIT from the pause menu brings the main menu up.
        tap(&mut game, &mut h, Key::Escape);
        tap(&mut game, &mut h, Key::Down);
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Ready);
        assert!(game.title.is_some(), "the main menu");
    }

    #[test]
    fn a_title_quit_back_to_stands_clear_of_every_interchange() {
        let (mut game, _h) = started();
        let clear = 2.0 * f64::from(config::INTERCHANGE_OPEN);
        let back = f64::from(config::DRONE_VIEW + config::DRONE_PASS);
        game.road.extend_to(6000.0, 0.0);
        let crossings: Vec<f64> = game.road.crossings().map(|c| c.s).take(4).collect();
        assert!(!crossings.is_empty(), "interchanges to keep clear of");
        let here = game.s;
        for c in crossings {
            for before in [600.0, 400.0, 250.0, 100.0, 0.0] {
                game.s = c - before;
                let start = game.title_start_ahead();
                assert!(start >= game.s + back - f64::from(config::DRONE_ROOM) - 1e-9);
                let (from, to) = (start - back - clear, start + clear);
                assert!(
                    game.road.crossings().all(|x| x.s < from || x.s > to),
                    "{before} short of {c}: a title at {start} by an interchange",
                );
            }
        }
        game.s = here;
    }

    /// From the main menu to the showroom: CARS, at the foot.
    fn press_unlockables(game: &mut CarRunner, h: &mut Headless) {
        while game
            .title
            .is_some_and(|t| t.choice() != MainChoice::Unlockables)
        {
            tap(game, h, Key::Down);
        }
        tap(game, h, Key::Space);
        assert_eq!(game.state, GameState::Showroom);
    }

    /// Every car on the road, of every kind.
    fn cars_on(h: &Headless) -> usize {
        let world = h.scene().world();
        world.query::<&Driver>().iter().count()
            + world.query::<&Oncoming>().iter().count()
            + world.query::<&RampRider>().iter().count()
    }

    /// Run the showroom's move, there or back, a frame at a time, until
    /// `done`: the camera never jumps nor swings, but where the world moves on
    /// under it, at the top of its rise, looking up into the sky about the same
    /// way just before as just after. How many times the world moved on.
    fn fly(game: &mut CarRunner, h: &mut Headless, done: impl Fn(&CarRunner) -> bool) -> u32 {
        let look = |h: &Headless| (h.camera().target() - h.camera().position()).normalize();
        let there = |game: &CarRunner| game.showroom.map(|show| show.there);
        let mut was = (h.camera().position(), look(h), there(game));
        let (mut moved, mut frames) = (0, 0);
        while !done(game) {
            h.run(game, 1);
            frames += 1;
            assert!(frames < 400, "it gets there");
            let now = (h.camera().position(), look(h), there(game));
            let turn = was.1.angle_between(now.1).to_degrees();
            if now.2.is_some() && was.2.is_some() && now.2 != was.2 {
                moved += 1;
                let show = game.showroom.expect("the showroom");
                assert!(show.risen() > 0.99, "at the top: {}", show.risen());
                for way in [was.1, now.1] {
                    let up = way.y.asin().to_degrees();
                    assert!(up > 55.0, "looking up into the sky: {up}°");
                }
                // Turning as it does up there from one frame to the next, no
                // more.
                assert!(turn < 3.0, "the same way: {turn}°");
            } else {
                let step = (now.0 - was.0).length();
                assert!(step < 6.0, "frame {frames}: no jump ({step})");
                assert!(turn < 6.0, "frame {frames}: no swing ({turn}°)");
            }
            was = now;
        }
        moved
    }

    #[test]
    fn unlockables_flies_up_into_the_sky_and_down_to_the_car_turning_on_a_road_of_its_own() {
        let (mut game, mut h) = on_the_title(7);
        let title = game.title.expect("a title");
        let traffic = game.traffic_layer.expect("the traffic");
        assert!(cars_on(&h) > 0, "the freeway's traffic");
        press_unlockables(&mut game, &mut h);
        // The freeway's sound fades away as the camera rises off it.
        assert_eq!(h.audio().layer_volume(traffic), Some(Volume::SILENT));
        assert_eq!(
            game.showroom_sound, None,
            "nothing yet: it comes at the top"
        );
        let frames = h.frames_run();
        let moved = fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        assert_eq!(moved, 1, "the world moved on once, at the top");
        let seconds = (h.frames_run() - frames) as f32 * FIXED_DT;
        assert!((seconds - 2.5).abs() < 0.05, "in {seconds} s");
        // The showroom's music up, and the car's engine idling soft under it,
        // its hum slowed; no driving music.
        let sounds = game.sounds.clone().expect("the sounds");
        let sound = game.showroom_sound.expect("the showroom's sound");
        let audio = h.audio();
        assert_eq!(audio.layer_sound(sound.music), Some(sounds.showroom_music));
        assert_eq!(
            audio.layer_volume(sound.music),
            Some(config::SHOWROOM_MUSIC_VOLUME)
        );
        let idle = sound.idle.expect("the engine idling");
        assert_eq!(audio.layer_sound(idle), Some(sounds.engine_hum));
        assert_eq!(audio.layer_volume(idle), Some(config::SHOWROOM_IDLE_VOLUME));
        assert_eq!(audio.layer_rate(idle), Some(config::SHOWROOM_IDLE_RATE));
        assert_eq!(audio.looping(), None);
        // Further along, on a level road of three lanes, each its own, no
        // interchange near, and no traffic.
        let show = game.showroom.expect("the showroom");
        assert!(show.there);
        assert!(show.s >= title.start + f64::from(config::SHOWROOM_AWAY[0]));
        for k in 0..=40 {
            let at = show.s - f64::from(config::SHOWROOM_CLEAR) + f64::from(k) * 4.0;
            assert_eq!(
                lanes::joinable(&game.road, at),
                [true; config::LANES],
                "{at}"
            );
            assert!((game.road.rise(at) - game.road.rise(show.s)).abs() < 0.3);
        }
        assert!(game.road.crossing_near(show.s, 150.0).is_none());
        assert_eq!(cars_on(&h), 0, "no traffic");
        // The car, shown in the middle lane a hair over the road, and the
        // camera low in front of it, looking back down the road at it.
        assert!(game.player_shown() && !game.car_hidden());
        let car = h
            .scene()
            .world()
            .get::<&TransformComponent>(game.player.expect("the car"))
            .expect("its transform")
            .transform
            .position;
        let (along, across) = game.road.locate(game.road.plane(car), show.s);
        assert!(
            (along - show.s).abs() < 0.1 && across.abs() < 0.1,
            "{along} {across}"
        );
        let over = car.y - (config::PLAYER_Y + game.road.rise(show.s));
        assert!((0.05..0.2).contains(&over), "a hair over: {over}");
        let camera = h.camera();
        let (eye, _) = game.road.locate(game.road.plane(camera.position()), show.s);
        assert!(eye > show.s + 5.0, "in front of it: {eye}");
        assert!(camera.position().y - car.y < 2.0, "low");
        let look = (camera.target() - camera.position()).normalize();
        let at_car = (car - camera.position()).normalize();
        assert!(
            look.angle_between(at_car).to_degrees() < 5.0,
            "looking at it"
        );
        // It turns slowly, and still no traffic comes.
        let heading = game.car.heading;
        h.run(&mut game, 120);
        let turned = (game.car.heading - heading).rem_euclid(std::f32::consts::TAU);
        assert!(
            (turned - 2.0 * config::SHOWROOM_SPIN).abs() < 0.05,
            "{turned}"
        );
        assert_eq!(cars_on(&h), 0);
        // Down the wheel of the paints from the car's own: with no best yet,
        // white unlocked too, every other one locked, the car blacked out in
        // its place, no headlamps lit, the paint driven still its own; and
        // round, past the hidden one, to its own again. Space on a locked one
        // does nothing.
        let lights =
            |game: &CarRunner, h: &Headless| game.night_lights(h.scene().world(), 1.0).len();
        let lit = lights(&game, &h);
        let headlamps = game.player_car.headlamps.len();
        assert_eq!(game.best_ever, 0);
        for step in 0..=config::CAR_PAINTS.len() {
            let shown = step % config::CAR_PAINTS.len();
            let locked = shown > 1;
            if step > 0 {
                tap(&mut game, &mut h, Key::Down);
            }
            if locked {
                tap(&mut game, &mut h, Key::Space);
                assert_eq!(game.state, GameState::Showroom, "step {step}");
                assert!(game.showroom.is_some_and(|s| s.ready()), "still there");
            }
            assert_eq!(game.showroom.map(|s| s.shown), Some(shown), "step {step}");
            assert_eq!(game.blacked_out(), locked, "step {step}");
            assert_eq!(game.driven, 0);
            let less = if locked { headlamps } else { 0 };
            assert_eq!(lights(&game, &h), lit - less, "step {step}");
        }
        // Down past white, to blue with white stripes, locked: the car drawn
        // flat black in its place, no clear coat, nothing lit.
        tap(&mut game, &mut h, Key::Down);
        tap(&mut game, &mut h, Key::Down);
        assert_eq!(game.showroom.map(|s| s.shown), Some(2));
        let player = game.player.expect("the car");
        let at = h
            .scene()
            .world()
            .get::<&TransformComponent>(player)
            .expect("placed")
            .transform;
        let blacked = game.blacked_out_car.clone().expect("the car, blacked out");
        assert!(blacked.parts.len() > 3, "its shape");
        let draws = next_frame_draws(&mut game, &mut h);
        let ours: Vec<_> = blacked.parts.iter().map(|part| part.mesh_in(0)).collect();
        let mut drawn = draws.iter().filter(|d| ours.contains(&d.mesh));
        assert!(
            drawn
                .clone()
                .all(|d| (d.model.w_axis.truncate() - at.position).length() < 3.0),
            "in the car's place"
        );
        let (black, coat) = config::SHOWROOM_BLACKED_OUT;
        assert_eq!((black, coat), ([0.0, 0.0, 0.0, 1.0], 0.0), "flat black");
        assert!(blacked
            .parts
            .iter()
            .all(|part| drawn.clone().any(|d| d.mesh == part.mesh_in(0)
                && d.material.base_color == black
                && d.material.clearcoat == coat)));
        assert!(
            drawn.all(|d| d.material.emissive == [0.0; 3]),
            "nothing lit"
        );
        // Taps on the item over the band, twice: white, then its own paint
        // again.
        let wheel = game.showroom_rects(h.renderer()).expect("its wheel").paints;
        let band = [
            wheel.band[0] + wheel.band[2] * 0.5,
            wheel.band[1] + wheel.band[3] * 0.5,
        ];
        for shown in [1, 0] {
            h.run(&mut game, 30);
            tap_at(&mut game, &mut h, [band[0], band[1] - wheel.spacing]);
            assert_eq!(game.showroom.map(|s| s.shown), Some(shown));
        }
        assert!(!game.blacked_out());
        assert_eq!(game.state, GameState::Showroom);
        assert_eq!(game.driven, 0);
    }

    #[test]
    fn a_paint_unlocked_by_the_best_score_is_shown_on_the_wheel_and_picked_with_space() {
        let (mut game, mut h) = on_the_title(5);
        let atlas = |model: &Model| model.parts.iter().find_map(|part| part.texture);
        let drawn_in = |game: &mut CarRunner, h: &mut Headless, paint: usize| {
            let paint = atlas(&game.player_paints[paint]).expect("its atlas");
            next_frame_draws(game, h)
                .iter()
                .any(|d| d.texture == Some(paint))
        };
        // A best of 17,000: white and blue unlocked, red not.
        game.best_ever = 17_000;
        press_unlockables(&mut game, &mut h);
        fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        // Down to blue with white stripes: shown, the car drawn in it, but
        // not driven yet.
        tap(&mut game, &mut h, Key::Down);
        tap(&mut game, &mut h, Key::Down);
        assert_eq!(game.showroom.map(|s| s.shown), Some(2));
        assert!(!game.blacked_out());
        assert_ne!(atlas(&game.player_paints[2]), atlas(&game.player_paints[0]));
        assert!(drawn_in(&mut game, &mut h, 2), "shown in blue");
        assert_eq!(game.driven, 0, "not picked");
        // On to red: locked, the car blacked out; Space does nothing.
        tap(&mut game, &mut h, Key::Down);
        assert!(game.blacked_out());
        tap(&mut game, &mut h, Key::Space);
        assert!(game.showroom.is_some_and(|s| s.ready()), "still there");
        assert_eq!(game.driven, 0);
        // Back up to blue, and Space: blue driven, and the way back begins.
        tap(&mut game, &mut h, Key::Up);
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.driven, 2, "blue, picked");
        assert!(game.showroom.is_some_and(|s| !s.ready()), "on the way back");
        fly(&mut game, &mut h, |g| g.showroom.is_none());
        assert_eq!(game.paint_drawn(), 2, "blue, once it drives");

        // Back in, down to white, and BACK: blue still driven, and drawn.
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Showroom);
        fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        assert_eq!(game.showroom.map(|s| s.shown), Some(2), "at the one driven");
        tap(&mut game, &mut h, Key::Up);
        assert!(drawn_in(&mut game, &mut h, 1), "shown in white");
        tap(&mut game, &mut h, Key::Escape);
        fly(&mut game, &mut h, |g| g.showroom.is_none());
        assert_eq!(game.driven, 2, "as it was");
        assert_eq!(game.paint_drawn(), 2, "blue, once it drives");

        // A tap on the band picks too.
        tap(&mut game, &mut h, Key::Space);
        fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        tap(&mut game, &mut h, Key::Up);
        let wheel = game.showroom_rects(h.renderer()).expect("its wheel").paints;
        h.run(&mut game, 30);
        tap_at(
            &mut game,
            &mut h,
            [
                wheel.band[0] + wheel.band[2] * 0.5,
                wheel.band[1] + wheel.band[3] * 0.5,
            ],
        );
        assert_eq!(game.driven, 1, "white, picked");
        assert!(game.showroom.is_some_and(|s| !s.ready()), "on the way back");
    }

    #[test]
    fn the_best_of_any_run_is_kept_from_one_launch_to_the_next() {
        let folder = std::env::temp_dir().join(format!("offramp-best-{}", std::process::id()));
        let path = folder.join("save.txt");
        let mut game = CarRunner::new().with_save(Some(path.clone()));
        assert_eq!((game.best_ever, game.driven), (0, 0), "a fresh save");
        // A run of 15,000: the best, kept, blue unlocked, and the game-over
        // screen says so.
        game.record_run(15_000);
        assert_eq!(
            Save::load(&path),
            Save {
                best: 15_000,
                paint: 0,
                top: Scoreboard::of([15_000]),
                fps: false,
            }
        );
        assert!(
            game.unlocks.unlocked(2, game.best_ever) && !game.unlocks.unlocked(3, game.best_ever)
        );
        assert_eq!(game.unlocked_now, [2]);
        // A lower one leaves it, and unlocks nothing.
        game.record_run(5_000);
        assert_eq!(Save::load(&path).best, 15_000);
        assert!(game.unlocked_now.is_empty());
        // One past the rest: all of them at once, the rival's too.
        let mut far = CarRunner::new();
        far.record_run(50_000);
        assert_eq!(far.unlocked_now, [2, 3, 4, 5]);
        far.record_run(120_000);
        assert!(far.unlocked_now.is_empty(), "already unlocked");
        // The next launch reads it, and drives the paint picked, if it is
        // still unlocked.
        Save {
            best: 15_000,
            paint: 1,
            ..Save::default()
        }
        .store(&path)
        .expect("kept");
        let next = CarRunner::new().with_save(Some(path.clone()));
        assert_eq!((next.best_ever, next.driven), (15_000, 1));
        Save {
            best: 15_000,
            paint: 4,
            ..Save::default()
        }
        .store(&path)
        .expect("kept");
        assert_eq!(CarRunner::new().with_save(Some(path.clone())).driven, 0);
        // A preview keeps nothing.
        let mut preview = CarRunner::new()
            .with_save(Some(path.clone()))
            .with_best(100_000);
        assert_eq!(preview.best_ever, 100_000);
        preview.record_run(150_000);
        assert_eq!(Save::load(&path).best, 15_000);
        std::fs::remove_dir_all(&folder).expect("cleaned up");
        // A run's end makes its score the best of any, when it beats it.
        let (mut game, mut h) = started();
        assert!(drive_until_over(&mut game, &mut h, 3000), "a crash");
        assert_eq!(game.best_ever, game.score());
    }

    #[test]
    fn the_four_best_runs_are_kept_on_the_scoreboard_from_one_launch_to_the_next() {
        let folder = std::env::temp_dir().join(format!("offramp-top-{}", std::process::id()));
        let path = folder.join("save.txt");
        // A save from before the scoreboard: its best is on it.
        Save {
            best: 15_000,
            ..Save::default()
        }
        .store(&path)
        .expect("kept");
        let mut game = CarRunner::new().with_save(Some(path.clone()));
        assert_eq!(game.scoreboard.rows(), [Some(15_000), None, None, None]);
        for (score, row) in [
            (9_000, Some(1)),
            (20_000, Some(0)),
            (400, Some(3)),
            (12_000, Some(2)),
            (100, None),
        ] {
            game.record_run(score);
            assert_eq!(game.placed, row, "a run of {score}");
            assert_eq!(
                Save::load(&path).top,
                game.scoreboard,
                "kept after the run of {score}"
            );
        }
        assert_eq!(
            game.scoreboard.rows(),
            [Some(20_000), Some(15_000), Some(12_000), Some(9_000)],
            "the run of 400 fallen off"
        );
        // The next launch reads it.
        let next = CarRunner::new().with_save(Some(path.clone()));
        assert_eq!((next.scoreboard, next.best_ever), (game.scoreboard, 20_000));
        std::fs::remove_dir_all(&folder).expect("cleaned up");

        // A run's end enters it; and with a kept best to beat, the first run
        // of a launch can be a new best.
        let (mut game, mut h) = started();
        game.scoreboard = Scoreboard::of([1]);
        assert!(drive_until_over(&mut game, &mut h, 3000), "a crash");
        assert!(game.score() > 1);
        assert!(game.new_best, "the kept best beaten");
        assert_eq!(game.placed, Some(0));
        assert_eq!(game.scoreboard.rows()[..2], [Some(game.score()), Some(1)]);
    }

    #[test]
    fn paints_given_or_rescored_by_the_flags_unlock_in_cars_and_at_a_runs_end() {
        // `--unlock-at blue=500 --unlock rival`.
        let mut unlocks = Unlocks::default();
        unlocks.at[2] = 500;
        unlocks.given[config::RIVAL_PAINT] = true;
        let mut game = CarRunner::new().with_unlocks(unlocks);
        assert!(game.unlocks.unlocked(config::RIVAL_PAINT, 0), "given");
        assert!(!game.unlocks.unlocked(2, 0));
        // A run of 600 unlocks blue, and says so; not red, at 20,000, nor
        // the rival's, given already.
        game.record_run(600);
        assert_eq!(game.unlocked_now, [2]);
        // A saved paint given by the flag is driven; without it, not.
        let folder = std::env::temp_dir().join(format!("offramp-given-{}", std::process::id()));
        let path = folder.join("save.txt");
        Save {
            paint: config::RIVAL_PAINT,
            ..Save::default()
        }
        .store(&path)
        .expect("kept");
        let given = CarRunner::new()
            .with_unlocks(unlocks)
            .with_save(Some(path.clone()));
        assert_eq!(given.driven, config::RIVAL_PAINT);
        assert_eq!(CarRunner::new().with_save(Some(path.clone())).driven, 0);
        std::fs::remove_dir_all(&folder).expect("cleaned up");
    }

    #[test]
    fn a_paint_given_by_the_flags_is_shown_and_picked_in_cars_and_its_hint_follows_its_score() {
        let mut unlocks = Unlocks::default();
        unlocks.at[1] = 2_500;
        unlocks.given[config::RIVAL_PAINT] = true;
        let (mut game, mut h) = on_the_title(5);
        game.unlocks = unlocks;
        press_unlockables(&mut game, &mut h);
        fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        // Up from the car's own, round to the last: the rival's, shown, not
        // hidden nor blacked out, and picked with Space.
        tap(&mut game, &mut h, Key::Up);
        assert_eq!(game.showroom.map(|s| s.shown), Some(config::RIVAL_PAINT));
        assert!(!game.blacked_out() && !game.unlocks.hidden(config::RIVAL_PAINT, 0));
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.driven, config::RIVAL_PAINT, "picked");
        // White, locked, hints at its own score.
        assert_eq!(
            game.unlocks.hint(1, game.best_ever).as_deref(),
            Some("2.5K")
        );
    }

    #[test]
    fn driving_the_rivals_own_paint_turns_the_rival_yellow_with_black_stripes() {
        let atlas = |model: &Model| model.parts.iter().find_map(|part| part.texture);
        for (driven, turned) in [(0, false), (config::RIVAL_PAINT, true)] {
            let mut game = CarRunner::new();
            game.driven = driven;
            let (mut game, mut h, _) = rival_behind(game);
            assert_eq!(game.rival_turned(), turned);
            let rival = game.traffic_model(config::RIVAL_CAR).expect("its model");
            let (own, black) = (
                atlas(&game.player_paints[0]),
                atlas(&game.traffic_cars[config::RIVAL_CAR]),
            );
            assert_eq!(atlas(rival), if turned { own } else { black });
            // As big as ever, either way.
            assert_eq!(rival.footprint, game.half_of(config::RIVAL_CAR));
            // And drawn so, behind the player: the player's car in the
            // rival's paint, the rival in the car's own.
            clear_all_but_the_rival(&game, &h);
            let draws = next_frame_draws(&mut game, &mut h);
            let drawn = |texture| draws.iter().any(|d| d.texture == texture);
            assert_eq!(drawn(black), !turned, "driving {driven}");
            assert!(drawn(own), "driving {driven}");
            if turned {
                assert!(drawn(atlas(&game.player_paints[config::RIVAL_PAINT])));
            }
        }
    }

    #[test]
    fn the_drivers_handbook_flies_to_a_road_of_its_own_and_turns_its_pages() {
        let (mut game, mut h) = on_the_title(9);
        tap(&mut game, &mut h, Key::Down);
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Showroom);
        assert_eq!(game.showroom.map(|s| s.room), Some(Room::Handbook));
        let moved = fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        assert_eq!(moved, 1, "the world moved on once, at the top");
        // The same place as Unlockables': a road of its own, no traffic; but
        // no car on it (nor its headlamps), nor its engine: the jazz alone.
        assert_eq!(cars_on(&h), 0, "no traffic");
        assert!(game.car_hidden() && !game.player_shown() && !game.blacked_out());
        let draws = next_frame_draws(&mut game, &mut h);
        let car: Vec<_> = game.player_car.parts.iter().map(|p| p.mesh).collect();
        assert!(!draws.iter().any(|d| car.contains(&d.mesh)), "no car drawn");
        let sound = game.showroom_sound.expect("the showroom's sound");
        assert_eq!(sound.idle, None, "no engine idling");
        let sounds = game.sounds.clone().expect("the sounds");
        assert_eq!(
            h.audio().layer_sound(sound.music),
            Some(sounds.showroom_music)
        );
        // Its pages: Right and Left turn them, stopping at either end; Up
        // and Down leave the paint driven alone.
        let page = |game: &CarRunner| game.showroom.map(|s| s.pager.page());
        assert_eq!(page(&game), Some(0));
        for (key, want) in [
            (Key::Right, 1),
            (Key::Right, 2),
            (Key::Right, 2),
            (Key::Left, 1),
            (Key::Down, 1),
        ] {
            tap(&mut game, &mut h, key);
            assert_eq!(page(&game), Some(want), "{key:?}");
        }
        assert_eq!(game.driven, 0);
        h.run(&mut game, 30);
        // Swiped left with the mouse, the next page.
        let rects = game.showroom_rects(h.renderer()).expect("its page");
        let middle = [
            rects.page[0] + rects.page[2] * 0.5,
            rects.page[1] + rects.page[3] * 0.5,
        ];
        mouse(&mut game, &mut h, middle, true);
        for k in 1..=5 {
            let x = middle[0] - rects.pitch * 0.3 * k as f32 / 5.0;
            mouse(&mut game, &mut h, [x, middle[1]], true);
        }
        mouse(
            &mut game,
            &mut h,
            [middle[0] - rects.pitch * 0.3, middle[1]],
            false,
        );
        assert_eq!(page(&game), Some(2), "swiped on");
        // Back: to the main menu, HANDBOOK still highlighted, the
        // jazz gone.
        tap(&mut game, &mut h, Key::Escape);
        assert_eq!(h.audio().layer_volume(sound.music), None);
        fly(&mut game, &mut h, |g| g.showroom.is_none());
        assert_eq!(game.state, GameState::Ready);
        assert_eq!(game.title.map(|t| t.choice()), Some(MainChoice::Handbook));
    }

    #[test]
    fn the_u_turn_sign_flies_back_to_a_main_menu_further_on_with_its_traffic() {
        let (mut game, mut h) = on_the_title(11);
        let traffic = game.traffic_layer.expect("the traffic");
        press_unlockables(&mut game, &mut h);
        fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        let show = game.showroom.expect("the showroom");
        // The U-turn sign stands where the pause button does while driving.
        let rects = game.showroom_rects(h.renderer()).expect("its buttons");
        assert_eq!(Some(rects.back), game.pause_button_rect(h.renderer()));
        let sound = game.showroom_sound.expect("the showroom's sound");
        click(&mut game, &mut h, rects.back);
        assert!(
            game.showroom.is_some_and(|s| s.leaving.is_some()),
            "going back"
        );
        // The showroom's music and the idling engine go as the camera rises.
        assert_eq!(game.showroom_sound, None);
        assert_eq!(h.audio().layer_volume(sound.music), None);
        assert_eq!(h.audio().layer_volume(sound.idle.expect("idling")), None);
        let moved = fly(&mut game, &mut h, |g| g.showroom.is_none());
        assert_eq!(moved, 1, "the world moved on once, at the top");
        // The main menu, CARS highlighted, taking its keys: its drone's
        // view on past all the showroom streamed, the car waiting back down the
        // road out of sight, the camera the drone's.
        assert_eq!(game.state, GameState::Ready);
        let title = game.title.expect("a title");
        assert!(title.ready());
        assert_eq!(title.choice(), MainChoice::Unlockables);
        let reach = f64::from(h.scene().config().spawn_ahead);
        assert!(title.far_s() >= show.s + reach, "on past the showroom");
        assert_eq!(game.s, title.entry_s());
        assert!(game.car_hidden());
        let (eye, _) = game.title_view().expect("the drone's view");
        assert!((h.camera().position() - eye).length() < 1e-3);
        // Its traffic coming up the drone's view, its car's lane clear, and
        // the freeway's sound back up.
        let view = title.far_s()..title.drone_s();
        let coming = traffic_on(&h)
            .iter()
            .filter(|(_, _, s)| view.contains(s))
            .count();
        assert!(coming >= 4, "{coming} cars coming");
        let open = title.far_s()..title.drone_s() + f64::from(config::DRONE_LANE_CLEAR) - 0.5;
        assert!(traffic_on(&h)
            .iter()
            .all(|&(_, lane, s)| lane != title.lane || !open.contains(&s)));
        assert_eq!(
            h.audio().layer_volume(traffic),
            Some(config::TITLE_TRAFFIC_VOLUME)
        );
        h.run(&mut game, 30);
        assert!(cars_on(&h) > 0);
        // Escape goes back from the showroom too, and from the menu after,
        // DRIVE drives.
        press_unlockables(&mut game, &mut h);
        fly(&mut game, &mut h, |g| g.showroom.is_some_and(|s| s.ready()));
        assert_ne!(
            game.showroom.map(|s| s.s),
            Some(show.s),
            "a place of its own"
        );
        let again = game.showroom_sound.expect("its sound again");
        assert_ne!(again, sound, "begun afresh");
        tap(&mut game, &mut h, Key::Escape);
        assert_eq!(h.audio().layer_volume(again.music), None);
        fly(&mut game, &mut h, |g| g.showroom.is_none());
        tap(&mut game, &mut h, Key::Up);
        tap(&mut game, &mut h, Key::Up);
        tap(&mut game, &mut h, Key::Space);
        assert_eq!(game.state, GameState::Arriving);
        h.run(&mut game, 70);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(
            h.audio().looping(),
            game.sounds.as_ref().map(|s| s.music),
            "the music"
        );
    }
}
