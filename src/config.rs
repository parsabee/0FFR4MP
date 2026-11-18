// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! Every tuning constant the demo uses, grouped by area.
//!
//! Keeping every knob in one file makes the demo's feel (lane spacing, speed,
//! camera framing, asset placement) easy to find and retune without hunting
//! through game logic, asset loading, or procedural geometry. Nothing here is
//! read from the engine — these are purely game-side numbers the demo's own
//! code (`game.rs`, `daytime.rs`, `assets.rs`, `scenery.rs`, `lighting.rs`,
//! `render.rs`) consumes.

use stickshift_core::Volume;
use stickshift_math::glam::Vec3;
use stickshift_render_api::SunSky;

use crate::assets::Glow;
use crate::daytime::{Body, Look, Phase};

// ---------------------------------------------------------------------------
// Lanes / speed / chase camera
// ---------------------------------------------------------------------------

/// Forward speed of the player along the streaming axis, in units/second.
pub(crate) const SPEED: f32 = 14.0;

/// The run speeds up as it goes: speed is multiplied by this factor every
/// [`SPEED_RAMP_SECONDS`] of driving, so a run gets progressively harder.
pub(crate) const SPEED_RAMP: f32 = 1.1;
/// How long it takes the speed to grow by one [`SPEED_RAMP`] factor, in seconds.
pub(crate) const SPEED_RAMP_SECONDS: f32 = 5.0;
/// Hard ceiling on the ramped speed, in world units per second.
///
/// This is a **correctness** limit, not just a difficulty knob. Collision is a
/// per-frame AABB overlap test at the car's current position, so if the car moved
/// more than the combined half-extents of car and obstacle (~1 world unit) in a
/// single fixed step it could pass straight through traffic. At the fixed timestep
/// that tunnelling threshold is ~60 u/s; this stays comfortably below it.
pub(crate) const SPEED_MAX: f32 = 45.0;
/// Number of discrete lanes.
pub(crate) const LANES: usize = 3;
/// Distance between adjacent lane centers along `X`, in world units.
pub(crate) const LANE_WIDTH: f32 = 3.0;
/// The car's resting height (its transform's `Y`), chosen so the wheels sit on
/// the road surface. Shared by the player and the obstacle cars so they align.
pub(crate) const PLAYER_Y: f32 = 0.1;
/// Half-extents of the player box (a 1×1×1 cube ⇒ 0.5 each) used for the
/// game-side overlap test.
pub(crate) const PLAYER_HALF: Vec3 = Vec3::new(0.5, 0.5, 0.5);
/// Half-extents of an obstacle box, used for the game-side overlap test.
pub(crate) const OBSTACLE_HALF: Vec3 = Vec3::new(0.5, 0.5, 0.5);
/// Spawn an obstacle on every Nth streaming slot; the rest are clear road.
pub(crate) const OBSTACLE_EVERY: i64 = 2;
/// On a restart, clear obstacles within this many units of the player (both
/// ahead and behind) so the fresh run has a safe runway.
pub(crate) const CLEAR_AHEAD: f32 = 10.0;
/// The starting lane (center) and the reset lane.
pub(crate) const START_LANE: usize = LANES / 2;
/// Fixed seed for the run's PRNG, so a headless run is fully reproducible.
pub(crate) const SEED: u64 = 0xC0FF_EE00_1234_5678;
/// How far behind the player the chase camera trails, along travel.
pub(crate) const CHASE_DISTANCE: f32 = 12.0;
/// How high above the player the chase camera sits.
pub(crate) const CHASE_HEIGHT: f32 = 6.0;
/// Height above the player the camera aims at, so the road ahead stays framed.
pub(crate) const CHASE_LOOK_AT_HEIGHT: f32 = 1.5;
/// Chase smoothing half-life, in seconds: long enough to ease, short enough to
/// keep the fast-moving car centered. (The same ease as closing 20% of the gap
/// every 60 Hz step.)
pub(crate) const CHASE_HALF_LIFE: f32 = 0.052;
/// The car's travel direction (the streaming axis, `-Z`); the chase camera
/// trails along it.
pub(crate) const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// Near clip distance of the chase camera. Raised from the engine default `0.1`
/// in proportion to [`CAMERA_FAR`], which keeps the depth buffer's precision
/// (set by `near`) where it was; nothing is ever closer than ~6 units to the
/// camera, which trails [`CHASE_DISTANCE`] behind and [`CHASE_HEIGHT`] above.
pub(crate) const CAMERA_NEAR: f32 = 0.3;
/// Far clip distance of the chase camera: beyond everything the demo draws — the
/// spawn edge ([`SPAWN_AHEAD`] + [`CHASE_DISTANCE`] = 192 from the camera), the
/// skyline backdrop (~171) and the far edge of the terrain sheet
/// ([`TERRAIN_Z_FAR`], 252).
pub(crate) const CAMERA_FAR: f32 = 300.0;

// ---------------------------------------------------------------------------
// Streaming (draw distance)
// ---------------------------------------------------------------------------

/// How far ahead of the car (along [`FORWARD`]) the streamed world — road tiles,
/// traffic, roadside buildings, guardrails — is kept filled, in world units.
///
/// This is the draw distance. It only decides how far out content *exists*;
/// traffic density per unit of road, lane choice and difficulty are all per-slot
/// and so unaffected by it. Three times the engine default (60). The far end is
/// never seen being filled: new slots appear behind the skyline backdrop
/// ([`BACKDROP_DIST`]), and everything short of it fades into the distance fog
/// (the render backend's default, which clears to 105 and is ~98% opaque at 165
/// view depth).
pub(crate) const SPAWN_AHEAD: f32 = 180.0;
/// How far behind the car a streamed entity may fall before it is despawned.
///
/// Not just past the camera, which trails [`CHASE_DISTANCE`] (12) behind: an
/// entity out of view can still reach into it, and despawning it then makes
/// what it reaches vanish on screen. A traffic car behind the camera lights the
/// road ahead of it with its beam, and with the sun or moon behind the car a
/// building behind the camera throws its shadow forward over the road. So an
/// entity stays until neither can reach the bottom of the view: the test
/// `nothing_is_despawned_while_its_light_or_shadow_can_still_reach_the_view`
/// works out that distance from the camera, the day's sun path, the tallest
/// building and the beam's reach, and holds this to it.
pub(crate) const DESPAWN_BEHIND: f32 = 40.0;

// The draw-distance layering, checked at compile time: new slots fill in behind
// the backdrop, the ground runs on under it, and the far plane (measured from the
// camera, which trails `CHASE_DISTANCE` behind the car) covers all of it.
const _: () = assert!(BACKDROP_DIST < SPAWN_AHEAD);
const _: () = assert!(-TERRAIN_Z_FAR > BACKDROP_DIST);
const _: () = assert!(SPAWN_AHEAD + CHASE_DISTANCE < CAMERA_FAR);
const _: () = assert!(-TERRAIN_Z_FAR + CHASE_DISTANCE < CAMERA_FAR);

// ---------------------------------------------------------------------------
// Car fit
// ---------------------------------------------------------------------------

/// Target car length in world units (the model is fit so its longer horizontal
/// extent matches this). Sized to sit within a lane with margin.
pub(crate) const CAR_LEN: f32 = 2.85;
/// World-space `Y` the fitted car's underside rests at, so it sits on the road
/// (the road surface top is at `y = -0.3`; the car entity is placed at
/// [`PLAYER_Y`]` = 0.1`, so the model bottom lands on the road at
/// `0.1 + CAR_BOTTOM`).
pub(crate) const CAR_BOTTOM: f32 = -0.4;
/// Yaw (about `+Y`) applied when fitting the model so it faces the travel
/// direction (`-Z`). Tuned to the imported models' authored orientation.
pub(crate) const CAR_YAW: f32 = std::f32::consts::PI;

// ---------------------------------------------------------------------------
// Asset paths
// ---------------------------------------------------------------------------
//
// File names **relative to the asset root**, which is resolved once at startup
// (`$OFFRAMP_ASSETS`, an installed `share/offramp/assets`, or this crate's
// `assets/` — see `asset_root`). Join with `asset_root::asset_path`, so the paths
// hold regardless of the process working directory or where the binary lives.

/// The committed **player** car model, imported at startup: the CC0
/// Quaternius Sports Car (`.glb`, public domain).
pub(crate) const PLAYER_CAR_ASSET: &str = "sports_car.glb";

/// The committed **traffic** car models (CC0 Quaternius, public domain). Each
/// obstacle draws one of these, chosen per streaming slot by
/// [`variant_for_slot`](crate::rng::variant_for_slot).
pub(crate) const TRAFFIC_CAR_ASSETS: [&str; 3] = ["car.glb", "car2.glb", "police_car.glb"];

/// The committed roadside **building** prefabs (CC0 Kenney City Kit, public
/// domain), imported at startup. Order matches [`BUILDING_WEIGHTS`].
pub(crate) const BUILDING_ASSETS: [&str; 8] = [
    "skyscraper_a.glb",
    "skyscraper_b.glb",
    "large_a.glb",
    "large_b.glb",
    "large_c.glb",
    "small_a.glb",
    "small_b.glb",
    "low_a.glb",
];

/// Spawn weights per prefab (out of 100), parallel to [`BUILDING_ASSETS`]:
/// skyscrapers rare (8% total), large/mid common (~55%), small/low the rest
/// (~37%). Tunes how the streamed city reads.
pub(crate) const BUILDING_WEIGHTS: [u32; 8] = [4, 4, 18, 18, 19, 12, 12, 13];

/// The committed asphalt road-tile glTF, imported at startup: a flat
/// textured quad carrying the tiling UVs plus an embedded asphalt base-color PNG.
pub(crate) const ROAD_ASSET: &str = "road.gltf";

/// The committed city skyline backdrop glTF: a vertical billboard quad
/// with an embedded skyline base-color PNG cropped from a CC0 photo.
pub(crate) const SKYLINE_ASSET: &str = "skyline.gltf";

/// The committed driving-music track: a ~27 s 16-bit stereo PCM WAV,
/// looped seamlessly for the whole session once a run starts.
pub(crate) const MUSIC_ASSET: &str = "runner_loop.wav";

/// The committed impact one-shot: a ~2.3 s 16-bit mono PCM WAV, played
/// once at the moment a run ends.
pub(crate) const IMPACT_ASSET: &str = "car_crash_impact_only.wav";

// ---------------------------------------------------------------------------
// Buildings
// ---------------------------------------------------------------------------

/// Target horizontal footprint (world units) each building is fit to; the model's
/// height scales with it, so tall prefabs stay tall and short ones short.
pub(crate) const BUILDING_FOOTPRINT: f32 = 8.0;
/// World `Y` of the ground plane the buildings' bases rest on — well below the road
/// surface (`≈ -0.3`), so the road reads as an elevated freeway above the city.
pub(crate) const GROUND_Y: f32 = -10.0;
/// Lateral offset (from center, `x = 0`) of the building row on each side of the
/// road. Beyond the road's outer edge (`±6`).
pub(crate) const BUILDING_SIDE_X: f32 = 11.0;
/// Per-slot lateral jitter added to [`BUILDING_SIDE_X`] so the rows aren't a flat
/// wall.
pub(crate) const BUILDING_SIDE_JITTER: f32 = 4.0;

// ---------------------------------------------------------------------------
// Guardrail
// ---------------------------------------------------------------------------

/// Lateral position of the guardrail on each side of the road — just inside the
/// road's outer edge (`±6`), outboard of the drivable lanes (`±4.5`).
pub(crate) const GUARDRAIL_X: f32 = 5.7;
/// World `Y` the guardrail's base sits at — the top of the road deck (the road tile
/// is centered at `y = -0.5` with half-height `0.2`, so its surface is `y = -0.3`).
pub(crate) const GUARDRAIL_DECK_Y: f32 = -0.3;
/// Height of the guardrail (top rail) above its base, in world units.
pub(crate) const GUARDRAIL_H: f32 = 0.6;
/// Spacing between guardrail posts, in world units.
pub(crate) const GUARDRAIL_POST_SPACING: f32 = 2.0;

// ---------------------------------------------------------------------------
// Terrain
// ---------------------------------------------------------------------------

/// Total width (along `X`) of the ground terrain sheet.
pub(crate) const TERRAIN_W: f32 = 260.0;
/// How far in front of the (trailing) camera the terrain sheet extends
/// (camera-locked, relative `Z`).
pub(crate) const TERRAIN_Z_NEAR: f32 = 30.0;
/// How far ahead the terrain sheet extends (camera-locked, relative `Z`): past
/// the skyline backdrop ([`BACKDROP_DIST`]) so the ground runs all the way under
/// it, and inside the camera's far plane ([`CAMERA_FAR`]; the edge is 252 from
/// the trailing camera) so it never clips.
pub(crate) const TERRAIN_Z_FAR: f32 = -240.0;
/// Half-width of the flat valley floor the road and buildings sit on — the terrain
/// stays level at [`GROUND_Y`] out to here, so buildings rest flush, then rises.
pub(crate) const TERRAIN_FLAT_HALF: f32 = 13.0;
/// World `Y` the flanking hills crest at. Comfortably above the apparent horizon so
/// the hills fully eclipse the sky behind the buildings.
pub(crate) const HILL_CREST: f32 = 13.0;
/// Number of columns across the terrain sheet (smoothness of the hill profile).
pub(crate) const TERRAIN_COLUMNS: u32 = 96;

// ---------------------------------------------------------------------------
// Backdrop
// ---------------------------------------------------------------------------

/// How far ahead of the player (along the travel axis, `-Z`) the skyline backdrop
/// sits: 171 units from the trailing camera, 3× the 57 it was before the draw
/// distance was tripled.
///
/// It sits a little short of the spawn edge ([`SPAWN_AHEAD`]) on purpose: new
/// slots are filled *behind* it, so a tall building never visibly pops in (the
/// fog hugs the ground, so it cannot hide a skyscraper's upper floors on its
/// own). Everything in front of it is drawn. Under the camera far plane
/// ([`CAMERA_FAR`]), so it never clips; far enough that the distance fog blends
/// its base toward the horizon so it reads as a far skyline.
pub(crate) const BACKDROP_DIST: f32 = 159.0;
/// How much larger the backdrop is drawn than its authored size
/// ([`BACKDROP_W`] × [`BACKDROP_H`] at [`BACKDROP_Y`], which is what
/// `examples/gen_skyline.rs` is built against).
///
/// The backdrop was authored to be seen from 57 units; it is now 3× as far, so
/// it is scaled 3× **about the chase camera's eye** (width, height, the depth of
/// its curve, and its height offset from the eye). That keeps its on-screen size,
/// position and curvature exactly as they were: the skyline frames the view the
/// same way, there is just 3× more road in front of it.
pub(crate) const BACKDROP_SCALE: f32 = 3.0;
/// Authored backdrop billboard width in world units (before [`BACKDROP_SCALE`]) —
/// wide enough to span the view frustum.
pub(crate) const BACKDROP_W: f32 = 150.0;
/// Authored backdrop billboard height in world units (before
/// [`BACKDROP_SCALE`]). One full image height renders as 17
/// units; the extra height extends the frame **downward** (the generator's
/// `V_SPAN` matches, so the picture keeps its scale and position and the extra
/// frame just shows more of the image's bottom). Keep in sync with the
/// `FRAME_WORLD_H` constant in `examples/gen_skyline.rs`.
pub(crate) const BACKDROP_H: f32 = 24.0;
/// Authored world `Y` of the backdrop's center (before [`BACKDROP_SCALE`], which
/// scales its offset from the camera's eye height). Chosen so the frame's **top
/// edge stays at `13.5`** while [`BACKDROP_H`] grows downward (`Y = 13.5 - H/2`),
/// extending the frame's bottom to cover the mid-ground without moving the skyline
/// picture.
pub(crate) const BACKDROP_Y: f32 = 1.5;

// ---------------------------------------------------------------------------
// HUD
// ---------------------------------------------------------------------------

/// The committed SDF font atlas the HUD draws with, baked by the `gen_font`
/// example from the OFL-licensed `assets/font.ttf`.
pub(crate) const FONT_ASSET: &str = "font.bin";

/// Padding, in points, between the safe-area edge and the HUD's live score. Like
/// every HUD size here it is multiplied by the renderer's `surface_scale` (drawable
/// pixels per point), so the HUD looks the same at every render resolution.
pub(crate) const HUD_MARGIN: f32 = 24.0;
/// Em size, in points, of the live score readout.
pub(crate) const HUD_SCORE_PX: f32 = 30.0;
/// Em size of the "GAME OVER" banner headline.
pub(crate) const HUD_TITLE_PX: f32 = 64.0;
/// Em size of the banner's supporting lines (final score, best, replay prompt).
pub(crate) const HUD_BANNER_PX: f32 = 30.0;
/// HUD text color (near-white, fully opaque).
pub(crate) const HUD_TEXT_COLOR: [f32; 4] = [0.96, 0.96, 0.98, 1.0];
/// Full-screen dim drawn behind the game-over banner so it stays readable.
pub(crate) const HUD_DIM_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.55];

/// How long the opening black screen takes to fade away once a run starts.
pub(crate) const HUD_FADE_SECONDS: f32 = 0.75;
/// Opaque black, used for the title screen and the fade that dissolves it.
pub(crate) const HUD_BLACK_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

// ---------------------------------------------------------------------------
// Time of day
// ---------------------------------------------------------------------------
//
// The day is six looks, each held for a minute of driving and then blended into
// the next, so a full day and night takes eight minutes (see `daytime`). Each look
// is the demo's *choice*: the engine only accepts physical parameters
// (`stickshift_render_api::SunSky`: an elevation/azimuth pair, colours,
// intensities), so "what time is it in this game" is game policy and lives here.
//
// Azimuth follows the seam's convention: a compass bearing with `-Z` as north and
// `+X` as east. The car drives north along [`FORWARD`] (`-Z`), so a summer sun
// rises off its right flank (east-northeast), passes behind it at noon (south) and
// sets off its left (west-northwest). The sun's looks are listed along that arc
// with their azimuths increasing, so a blend between two of them never wraps.
// A look's angles are where the sun stands as its phase *begins*: through the
// phase it moves on toward the next look's at a steady pace (`daytime::sun_path`),
// while the colours hold and then blend.
//
// Colours are linear RGB. The horizon colour is load-bearing beyond the sky: the
// distance fog blends toward it, so it is also the colour the streaming spawn edge,
// the far hills and the base of the skyline backdrop dissolve into.

/// How long the clock holds each phase's look, in seconds of driving.
pub(crate) const DAY_PHASE_HOLD_SECONDS: f32 = 60.0;
/// How long the clock then takes to blend that look into the next phase's.
pub(crate) const DAY_PHASE_BLEND_SECONDS: f32 = 20.0;
/// One phase: its hold, then its blend into the next.
pub(crate) const DAY_PHASE_SECONDS: f32 = DAY_PHASE_HOLD_SECONDS + DAY_PHASE_BLEND_SECONDS;
/// A full day and night: six phases, eight minutes of driving.
pub(crate) const DAY_CYCLE_SECONDS: f32 = Phase::ALL.len() as f32 * DAY_PHASE_SECONDS;
/// The phase a session opens on: the summer afternoon the demo was first tuned
/// for, so a session starts on the look it always had, with dusk and night next.
pub(crate) const START_PHASE: Phase = Phase::Afternoon;

/// **Dawn**: the sun just up in the east-northeast, off the car's right, low and
/// pale gold. Cooler than dusk: a rose-lavender horizon under a soft blue sky,
/// with a little more sky fill, since the air is clearer in the morning. The
/// night lights are going out.
pub(crate) const DAWN: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 5.0,
        sun_azimuth_deg: 62.0,
        sun_color: [1.0, 0.72, 0.54],
        sun_intensity: 0.8,
        sky_fill: 0.2,
        sky_zenith_color: [0.22, 0.26, 0.48],
        sky_horizon_color: [0.80, 0.62, 0.66],
    },
    body: Body::Sun,
    night: 0.3,
};

/// **Morning**, about 9am: the sun climbing in the east-southeast, off the car's
/// right and a little behind. Crisp, nearly white light under a clear sky.
pub(crate) const MORNING: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 34.0,
        sun_azimuth_deg: 105.0,
        sun_color: [1.0, 0.95, 0.86],
        sun_intensity: 1.1,
        sky_fill: 0.22,
        sky_zenith_color: [0.10, 0.26, 0.55],
        sky_horizon_color: [0.64, 0.70, 0.78],
    },
    body: Body::Sun,
    night: 0.0,
};

/// **Noon**: a high summer sun due south, behind the car, so shadows are short
/// and fall ahead of what casts them. The brightest, whitest look of the day.
pub(crate) const NOON: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 66.0,
        sun_azimuth_deg: 180.0,
        sun_color: [1.0, 0.99, 0.95],
        sun_intensity: 1.2,
        sky_fill: 0.24,
        sky_zenith_color: [0.08, 0.24, 0.58],
        sky_horizon_color: [0.60, 0.68, 0.80],
    },
    body: Body::Sun,
    night: 0.0,
};

/// **Afternoon**, about 4pm: the look the demo was first tuned for, and the one a
/// session opens on ([`START_PHASE`]).
///
/// - **32° up**: well past its peak but nowhere near setting, high enough to light
///   the road deck and the tops of the buildings, low enough that the car and the
///   guardrails throw their shading sideways. Below ~25° it reads as golden hour;
///   above ~40° it flattens back toward noon.
/// - **284°**, a touch north of due west: off the car's left flank and slightly
///   ahead, so the road catches it, the left sides of the buildings are lit and
///   their right sides fall into sky fill. The sun disc itself is not in frame: the
///   chase camera pitches down, so the visible sky stops a couple of degrees above
///   the horizon.
/// - A **gentle** warm white: 4pm summer light is still close to white, so only the
///   blue (and a sliver of green) is trimmed.
/// - Intensity slightly over `1.0`, so the road and the car's upper surfaces sit
///   near the top of the tonemap's shoulder and the scene reads bright.
/// - **Sky fill 0.22** against that sun leaves a face the sun misses at ~19% of a
///   lit one: a deep but not black shadow side, as in open sunlight.
/// - The horizon is a bright, faintly warm haze close to the engine's own default
///   (`0.55, 0.62, 0.72`), because the backdrop stands in front of it and the two
///   have to meet without a seam.
pub(crate) const AFTERNOON: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 32.0,
        sun_azimuth_deg: 284.0,
        sun_color: [1.0, 0.96, 0.88],
        sun_intensity: 1.15,
        sky_fill: 0.22,
        sky_zenith_color: [0.11, 0.27, 0.56],
        sky_horizon_color: [0.62, 0.67, 0.74],
    },
    body: Body::Sun,
    night: 0.0,
};

/// **Dusk**: the sun about to set in the west-northwest, off the car's left, low
/// and deep orange-red, the sky darkening to violet overhead above a burning
/// horizon. Warmer and darker than dawn. The night lights are coming on.
pub(crate) const DUSK: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 4.0,
        sun_azimuth_deg: 296.0,
        sun_color: [1.0, 0.42, 0.18],
        sun_intensity: 0.75,
        sky_fill: 0.15,
        sky_zenith_color: [0.13, 0.10, 0.26],
        sky_horizon_color: [0.90, 0.42, 0.24],
    },
    body: Body::Sun,
    night: 0.5,
};

/// **Night**: the moon stands in the sun's slot, high in the south-southwest, dim
/// and cool, so the city keeps its shape against a near-black navy sky. The road
/// is lit by the night lights, at full strength.
pub(crate) const NIGHT: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 38.0,
        sun_azimuth_deg: 200.0,
        sun_color: [0.55, 0.66, 1.0],
        sun_intensity: 0.10,
        sky_fill: 0.045,
        sky_zenith_color: [0.004, 0.007, 0.02],
        sky_horizon_color: [0.02, 0.026, 0.045],
    },
    body: Body::Moon,
    night: 1.0,
};

// ---------------------------------------------------------------------------
// Night lights
// ---------------------------------------------------------------------------
//
// Every glow and light below is at its full strength at night and is scaled by
// the look's `night` level, which is 0 in daylight, so the lights come up through
// dusk and go out through dawn.

/// The materials that glow after dark, by the name the model's author gave them
/// (`MeshAsset::material_name`), and what each glows as. The Quaternius cars name
/// their lamps `Headlights` and `TailLights` (the sports car's rear lamp is
/// `BrakeLight`); the Kenney buildings name their glass `window`.
pub(crate) const GLOW_MATERIALS: [(&str, Glow); 4] = [
    ("Headlights", Glow::Headlamp),
    ("TailLights", Glow::TailLight),
    ("BrakeLight", Glow::TailLight),
    ("window", Glow::Window),
];

/// Emissive colour of a car's headlamps. Well over `1.0`, so after the tonemap
/// they read as light sources rather than white paint.
pub(crate) const HEADLAMP_GLOW: [f32; 3] = [4.0, 3.7, 3.2];
/// Emissive colour of a car's tail lights.
pub(crate) const TAIL_LIGHT_GLOW: [f32; 3] = [3.0, 0.12, 0.06];
/// Emissive colour of a lit building's windows, before its own brightness
/// ([`WINDOW_LIGHT_RANGE`]): warm interior light.
pub(crate) const WINDOW_GLOW: [f32; 3] = [1.6, 1.15, 0.62];
/// Share of buildings, in percent, whose windows stay dark all night.
pub(crate) const DARK_WINDOWS_PERCENT: u64 = 25;
/// How dim and how bright a lit building's windows get, as multiples of
/// [`WINDOW_GLOW`]; each building picks its own from its streaming slot. A
/// building's windows are one part, so they all light together.
pub(crate) const WINDOW_LIGHT_RANGE: (f32, f32) = (0.55, 1.3);

/// Linear RGB of a headlight beam: a warm white.
pub(crate) const HEADLIGHT_COLOR: [f32; 3] = [1.0, 0.92, 0.80];
/// Brightness of one of the player's two headlight beams (see
/// `stickshift_render_api::Light`). A beam meets the road at a grazing angle, so
/// it needs to be far brighter than a streetlight shining straight down to light
/// the asphalt as well.
pub(crate) const HEADLIGHT_INTENSITY: f32 = 240.0;
/// How far one of the player's beams reaches before it has faded to nothing.
pub(crate) const HEADLIGHT_RANGE: f32 = 30.0;
/// Half angle, in degrees, of a beam's full-strength core.
pub(crate) const HEADLIGHT_INNER_DEG: f32 = 10.0;
/// Half angle, in degrees, past which a beam is gone.
pub(crate) const HEADLIGHT_OUTER_DEG: f32 = 22.0;
/// How far below level a beam is aimed, in degrees, so it lights the road ahead.
pub(crate) const HEADLIGHT_PITCH_DEG: f32 = 4.0;

/// How many traffic cars, nearest first, light the road with a headlight beam.
/// Every car's lamps glow; only these also light the road, to keep a frame's
/// light count low.
pub(crate) const LIT_TRAFFIC_CARS: usize = 10;
/// Brightness of a traffic car's beam: one beam from between its two lamps,
/// standing in for both, so a little brighter than one of the player's.
pub(crate) const TRAFFIC_BEAM_INTENSITY: f32 = 320.0;
/// How far a traffic car's beam reaches. Shorter than the player's, which keeps
/// the frame inside the renderer's light budget: a light whose reach takes in the
/// camera covers the whole screen and costs as much as dozens of small ones, and
/// with this reach only the cars right by the camera do.
pub(crate) const TRAFFIC_BEAM_RANGE: f32 = 24.0;
/// Half angle, in degrees, of a traffic beam's full-strength core: a little wider
/// than one of the player's, since it stands in for two lamps side by side.
pub(crate) const TRAFFIC_BEAM_INNER_DEG: f32 = 14.0;
/// Half angle, in degrees, past which a traffic beam is gone.
pub(crate) const TRAFFIC_BEAM_OUTER_DEG: f32 = 28.0;

/// A streetlight on each side every this many streaming slots, the two sides
/// staggered by half that, so a light stands every 12 units, alternating sides.
pub(crate) const STREETLIGHT_EVERY: i64 = 4;
/// Lateral position of the streetlight poles: on the deck's outer edge, outboard
/// of the guardrails ([`GUARDRAIL_X`]).
pub(crate) const STREETLIGHT_X: f32 = 5.9;
/// Height of a streetlight pole above the road deck.
pub(crate) const STREETLIGHT_H: f32 = 7.5;
/// How far a streetlight's arm reaches in over the road from its pole.
pub(crate) const STREETLIGHT_REACH: f32 = 2.2;
/// Linear RGB of a streetlight: a warm 3000K white.
pub(crate) const STREETLIGHT_COLOR: [f32; 3] = [1.0, 0.80, 0.58];
/// Brightness of a streetlight, which shines straight down from its lamp head:
/// on the road right below it, about as bright as the noon sun.
pub(crate) const STREETLIGHT_INTENSITY: f32 = 75.0;
/// How far a streetlight reaches before it has faded to nothing: a few units past
/// the road below it, so it lights a pool about 16 units across, with darker road
/// between one pool and the next. Short, too, for the light budget (see
/// [`TRAFFIC_BEAM_RANGE`]).
pub(crate) const STREETLIGHT_RANGE: f32 = 11.0;
/// Half angle, in degrees, of a streetlight's full-strength core.
pub(crate) const STREETLIGHT_INNER_DEG: f32 = 28.0;
/// Half angle, in degrees, past which a streetlight is gone.
pub(crate) const STREETLIGHT_OUTER_DEG: f32 = 52.0;
/// Emissive colour of a streetlight's lamp head.
pub(crate) const STREETLAMP_GLOW: [f32; 3] = [5.0, 4.0, 2.9];

/// Far ahead, the night lights fade out, by how far ahead of the car their reach
/// ends: at full strength up to here...
pub(crate) const NIGHT_LIGHT_FADE_START: f32 = 125.0;
/// ...and gone by here. So no light ever reaches the skyline backdrop
/// ([`BACKDROP_DIST`] ahead, a little nearer at its edges, which bow toward the
/// camera), where a streetlight just out of the fog would paint a bright streak
/// on the billboard, one that faded as the lamp came on past it. Out here the fog
/// is already most of the way to opaque, so the lights fading is never seen.
pub(crate) const NIGHT_LIGHT_FADE_END: f32 = 150.0;
const _: () = assert!(NIGHT_LIGHT_FADE_START < NIGHT_LIGHT_FADE_END);
const _: () = assert!(NIGHT_LIGHT_FADE_END < BACKDROP_DIST - 3.0);

// ---------------------------------------------------------------------------
// Audio mix
// ---------------------------------------------------------------------------
//
// Levels are in **decibels relative to each file's own recorded level**
// (`stickshift_core::Volume`), which is why they are all negative: both committed WAVs
// are mastered close to full scale, and the mix is built by trimming down from
// there rather than by pushing anything up. The engine knows nothing about which
// sound is which — it takes a handle and a level — so the whole mixing policy is
// these three numbers.

/// Master level everything is mixed through.
///
/// A little headroom: the music bed and an impact land on top of each other at the
/// exact moment a run ends, and two near-full-scale sources summing is precisely
/// when a mix clips. Trimming the master (rather than each source) keeps the
/// relative balance below intact.
pub(crate) const MASTER_VOLUME: Volume = Volume(-3.0);

/// The looping music, well **under** the impact.
///
/// ~11 dB below [`IMPACT_VOLUME`] — enough that the effect cuts through a busy
/// loop instead of fighting it, and that the music reads as a bed rather than the
/// thing you are listening to. The raw file is mastered hot (it is a finished
/// track, not a game asset), so this is a big trim by design.
pub(crate) const MUSIC_VOLUME: Volume = Volume(-14.0);

/// The impact one-shot — the loudest thing in the mix.
///
/// It is the only *audible* signal that a run just ended, so it must land clearly
/// over the music. Still trimmed a touch from the recorded level so that it plus
/// the bed stays inside the master's headroom.
pub(crate) const IMPACT_VOLUME: Volume = Volume(-3.0);
