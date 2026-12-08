// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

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
use crate::cops::Beacon;
use crate::daytime::{Body, Look, Phase};
use crate::signs::SignFrame;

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
/// A difficulty limit, and a correctness one. Collision is an overlap test of
/// the cars' footprints at their positions each step, so a car that moved
/// further in one step than the half lengths of two cars together (about 2.8
/// units) could pass straight through traffic: about 170 u/s at the fixed
/// timestep. This stays far below that, and so does twice it, the most
/// accelerating reaches ([`BOOST_MAX`]).
pub(crate) const SPEED_MAX: f32 = 45.0;
/// The speeds a run can begin at (`--speed 1` to `5`): the usual [`SPEED`],
/// [`SPEED_MAX`], and three evenly between. It speeds up from there as ever.
pub(crate) const START_SPEEDS: [f32; 5] = [SPEED, 22.0, 30.0, 37.0, SPEED_MAX];
/// Holding Up accelerates: the car speeds up to this many times the run's
/// speed (its speed-up so far, [`SPEED_RAMP`]) and holds there...
pub(crate) const BOOST_MAX: f32 = 2.0;
/// ...getting there over this many seconds held, from the run's speed...
pub(crate) const BOOST_UP_SECONDS: f32 = 1.0;
/// ...and coming back to the run's speed over this many once let go.
pub(crate) const BOOST_DOWN_SECONDS: f32 = 0.5;

/// Holding Down brakes: the car slows to this share of the speed it was
/// going...
pub(crate) const BRAKE_MIN: f32 = 0.5;
/// ...slowing toward it as if it would get there over this many seconds held...
pub(crate) const BRAKE_DOWN_SECONDS: f32 = 0.5;
/// ...and getting back up to speed over this many once Down is let go.
pub(crate) const BRAKE_UP_SECONDS: f32 = 1.0;
/// The chase camera does not brake: Down held longer than this, in seconds,
/// from the car at full speed, and the camera runs into the car, and the run
/// ends with its lens cracked (at [`BRAKE_DOWN_SECONDS`]' rate, the car is
/// down to 70% of its speed by then, never half). Braking again before the
/// speed is back, the brakes are still part way on, and there is that much
/// less time before it does.
pub(crate) const BRAKE_LIMIT: f32 = 0.3;
/// How much of its distance behind the car the chase camera closes as the car
/// brakes, at its hardest: close, but with the road still between them.
pub(crate) const BRAKE_CLOSE: f32 = 0.35;
/// How far the car's nose dives while it brakes, in degrees: the body pitching
/// forward onto its front wheels...
pub(crate) const BRAKE_DIVE_DEG: f32 = 5.0;
/// ...and how far it lifts as the car picks up speed again.
pub(crate) const BRAKE_REBOUND_DEG: f32 = 1.5;
/// How far apart along the road braking lays its marks' particles, in world
/// units, as it begins and at its hardest: darker the harder it brakes.
pub(crate) const BRAKE_MARK_SPACING: [f32; 2] = [0.12, 0.05];

/// The score counts this many times as fast while Up is held (the HUD's "×2"
/// sign). Otherwise it counts the run's speed in points a second: as fast as
/// the run has sped up, whether or not the car is accelerating.
pub(crate) const SCORE_BOOST: f32 = 2.0;
/// Points for threading between two obstacles side by side (two cars, or a
/// car and a guardrail) at the run's starting speed ([`SPEED`]); scaled up as
/// the run speeds up, and by [`SCORE_BOOST`] while Up is held.
pub(crate) const NEAR_MISS_POINTS: f32 = 100.0;
/// How close both sides must be, in world units, for a pass to count as
/// threading between them: the gap between the car's body and each
/// obstacle's.
pub(crate) const NEAR_MISS_GAP: f32 = 0.5;
/// How far the car's nose lifts while it accelerates, in degrees: the body
/// squatting back on its rear wheels for as long as the speed builds. Once at
/// full speed it settles level.
pub(crate) const SQUAT_DEG: f32 = 4.0;
/// How far its nose dips while it eases off, in degrees.
pub(crate) const SQUAT_DIP_DEG: f32 = 1.5;
/// How fast the body rocks on its springs, in cycles a second...
pub(crate) const SQUAT_HZ: f32 = 2.5;
/// ...and how damped it is: under `1` it overshoots a touch before settling,
/// which is the kick. Settled in under half a second.
pub(crate) const SQUAT_DAMPING: f32 = 0.55;
/// Number of traffic lanes.
pub(crate) const LANES: usize = 3;
/// Distance between adjacent lane centers along `X`, in world units.
pub(crate) const LANE_WIDTH: f32 = 3.0;
/// The car's resting height (its transform's `Y`), chosen so the wheels sit on
/// the road surface. Shared by the player and the obstacle cars so they align.
pub(crate) const PLAYER_Y: f32 = 0.1;
/// Half-extents of the box collider on each traffic car's physics body. The
/// crash test does not use it: it tests the cars' footprints (see
/// [`crate::vehicle::Footprint`]).
pub(crate) const OBSTACLE_HALF: Vec3 = Vec3::new(0.5, 0.5, 0.5);
/// Spawn an obstacle on every Nth lot of road; the rest are clear road.
pub(crate) const OBSTACLE_EVERY: i64 = 2;
/// On a restart, clear obstacles within this many units of the player (both
/// ahead and behind) so the fresh run has a safe runway.
pub(crate) const CLEAR_AHEAD: f32 = 10.0;
/// Fixed seed for the run's PRNG, so a headless run is fully reproducible.
pub(crate) const SEED: u64 = 0xC0FF_EE00_1234_5678;

// ---------------------------------------------------------------------------
// Crashes (see `crash.rs`)
// ---------------------------------------------------------------------------

/// How hard a hit has to be to end the run: its magnitude
/// ([`crate::crash::magnitude`]), the run's speed weighted by what was hit and
/// how squarely. Below it the cars bump and the run goes on; at or above it,
/// the crash. A car hit square nose to tail counts the whole speed, so that
/// ends the run from the start (speed [`SPEED`]).
pub(crate) const CRASH_MAGNITUDE: f32 = 12.0;
/// The share of the speed a glancing hit on a car counts: side to side, or a
/// corner's worth of bumper. It ends the run from a speed of 20, about 19
/// seconds into a run. Hits between glancing and square count between.
pub(crate) const CRASH_GLANCE_SHARE: f32 = 0.6;
/// The share of the speed touching a guardrail counts. It ends the run from a
/// speed of about 34, some 47 seconds into a run; from then on every hit does.
pub(crate) const CRASH_RAIL_SHARE: f32 = 0.35;
/// A hit that does not end the run turns each car away from the other by up
/// to this much, in degrees (all of it side to side, none of it nose to
/// tail), and one off a guardrail turns the car off the rail at least half
/// as far.
pub(crate) const CRASH_BUMP_TURN_DEG: f32 = 10.0;
/// ...and costs the run this many seconds of its speed-up
/// ([`SPEED_RAMP_SECONDS`]): about 7% of its speed.
pub(crate) const CRASH_BUMP_SLOWDOWN: f32 = 4.0;
/// A bump costs speed again only this many seconds after the last one that
/// did, so a car grinding along a rail or another car pays twice a second, not
/// every step it touches.
pub(crate) const CRASH_BUMP_COOLDOWN: f32 = 0.5;
/// Crash magnitudes ([`crate::crash::magnitude`], from [`CRASH_MAGNITUDE`] up)
/// at which a crash counts as **medium** and as **high**. A low crash leaves the
/// car steaming, a medium one smoking black, a high one smoking and on fire; a
/// low one sounds a crunch ([`CRASH_LOW_ASSET`]), the rest a smash. A square
/// hit reaches them at speed 20 and 32: about 19 and 43 seconds into a run, or
/// with the boost on, from the start and from about 7 seconds in.
pub(crate) const CRASH_TIERS: [f32; 2] = [20.0, 32.0];
/// How much harder a crash is the harder it hits: every unit of magnitude over
/// [`CRASH_MAGNITUDE`] adds this much shove, in world units per second, to the
/// first impact, on top of the physics of it. So at speed the cars are thrown
/// apart faster than they met.
pub(crate) const CRASH_PUNCH: f32 = 0.25;
/// ...and this much lift, in world units per second, at the point of impact:
/// the hit throws the cars up, and lifting them off centre tips them over.
pub(crate) const CRASH_LIFT: f32 = 0.25;
/// The fastest a wrecked car tumbles end over end or rolls, in radians per
/// second.
pub(crate) const CRASH_TUMBLE_MAX: f32 = 7.0;
/// Gravity on a wrecked car in the air, in world units per second²: more than
/// the real thing, so a car thrown up comes down while the crash is still on.
pub(crate) const CRASH_GRAVITY: f32 = 15.0;
/// How much of a wrecked car's speed into the road bounces back as it lands.
pub(crate) const CRASH_GROUND_BOUNCE: f32 = 0.3;
/// How fast the road stops a car tumbling or rolling on it, in radians per
/// second².
pub(crate) const CRASH_TUMBLE_DECEL: f32 = 10.0;
/// How quickly a car that has stopped tumbling falls flat onto whichever of
/// its wheels, sides or roof it is nearest: its time constant, in seconds.
pub(crate) const CRASH_SETTLE_SECONDS: f32 = 0.15;
/// The longest a crash plays out before the game-over screen, in seconds. It
/// comes up sooner, [`CRASH_HOLD_SECONDS`] after every car in the wreck has come
/// to rest. A wreck at top speed rolls to a stop in about this long
/// ([`CRASH_ROLL_DECEL`]).
pub(crate) const CRASH_SECONDS: f32 = 4.0;
/// How long the wreck stands once every car in it has come to rest before the
/// game-over screen comes up (within [`CRASH_SECONDS`]): a beat to see how it
/// ended.
pub(crate) const CRASH_HOLD_SECONDS: f32 = 0.6;
/// After a crash that a spare life saves, how long the car, back on the road,
/// flickers and passes through the traffic untouched, so it is not caught in
/// the wreck it came from or the next car along. The guardrails still hold
/// it.
pub(crate) const REVIVE_SECONDS: f32 = 3.0;
/// How long the revived car is shown, and then hidden, each flicker.
pub(crate) const REVIVE_FLICKER: f32 = 0.08;
/// How much of two cars' closing speed bounces back when they meet: a firm,
/// dead thump rather than a rebound.
pub(crate) const CRASH_RESTITUTION: f32 = 0.3;
/// How much of a car's speed into a guardrail bounces back off it.
pub(crate) const CRASH_RAIL_RESTITUTION: f32 = 0.25;
/// Friction where cars rub, against each other or a rail: up to this share of
/// the push between them resists their sliding along each other.
pub(crate) const CRASH_CONTACT_FRICTION: f32 = 0.4;
/// How fast a wrecked car slows along its length, in world units per second²:
/// the driver on the brakes. At top speed it stops in [`CRASH_SECONDS`].
pub(crate) const CRASH_ROLL_DECEL: f32 = SPEED_MAX / CRASH_SECONDS;
/// How fast a wrecked car slows sliding sideways, in world units per second²:
/// tyres scrubbing across the road grip far harder than they roll.
pub(crate) const CRASH_SLIDE_DECEL: f32 = 24.0;
/// How fast a wrecked car's spin dies away, in radians per second².
pub(crate) const CRASH_SPIN_DECEL: f32 = 6.0;
/// Substeps per fixed step while a crash plays out, so at top speed a car moves
/// under a fifth of a unit between contact tests.
pub(crate) const CRASH_SUBSTEPS: u32 = 4;
/// At the impact the chase camera stops following the car: it drifts on with
/// the speed it had, slowing with this half-life in seconds, and keeps looking
/// at the car as the wreck slides away from it.
pub(crate) const CRASH_CAMERA_HALF_LIFE: f32 = 0.5;

/// Braking too long ([`BRAKE_LIMIT`]): how long the chase camera takes to run
/// into the car, in seconds, rushing in faster and faster...
pub(crate) const CAMERA_RAM_SECONDS: f32 = 0.22;
/// ...and where it stops against it: how far behind the car's centre and how
/// high above it, close enough for its lens to crack on the car's back and
/// with the car still in view.
pub(crate) const CAMERA_RAMMED: [f32; 2] = [6.4, 3.2];
/// How high above the car the rammed camera looks: at its back.
pub(crate) const CAMERA_RAMMED_LOOK: f32 = 0.8;
/// How long the cracked view holds before the game-over board, in seconds.
pub(crate) const CRACK_HOLD_SECONDS: f32 = 1.3;
/// How long the white flash at the crack lasts, in seconds...
pub(crate) const CRACK_FLASH_SECONDS: f32 = 0.18;
/// ...and how bright it begins, as its opacity.
pub(crate) const CRACK_FLASH: f32 = 0.55;
/// How far the camera shakes at the crack, in world units...
pub(crate) const CRACK_SHAKE: f32 = 0.12;
/// ...dying away over this many seconds.
pub(crate) const CRACK_SHAKE_SECONDS: f32 = 0.35;
/// The cracked glass's image, this many pixels square: drawn over the whole
/// screen from where the car is on it.
pub(crate) const CRACK_TEXTURE_SIZE: u32 = 1536;

// ---------------------------------------------------------------------------
// Sparks (the engine's GPU particles; see `game.rs` and `crash.rs`)
// ---------------------------------------------------------------------------

/// Sparks thrown per unit of speed a hit has: a bump's magnitude, or how fast
/// two cars in a crash meet or a car hits a guardrail.
pub(crate) const SPARKS_PER_SPEED: f32 = 4.0;
/// Sparks thrown each second per unit of speed a car scrapes along at: along a
/// guardrail, or on its side or roof.
pub(crate) const SPARKS_PER_SCRAPE: f32 = 10.0;
/// The most sparks one hit throws.
pub(crate) const SPARKS_MAX: u32 = 240;
/// A hit slower than this, in world units per second, throws none.
pub(crate) const SPARKS_MIN_SPEED: f32 = 1.0;
/// How high above the road a hit between cars throws its sparks from: bumper
/// height.
pub(crate) const SPARKS_BUMPER_HEIGHT: f32 = 0.3;
/// The shortest and longest a spark lives, in seconds.
pub(crate) const SPARK_LIFETIME: [f32; 2] = [0.3, 0.8];
/// The slowest and fastest a spark flies off, in world units per second, on
/// top of the speed of the car it came off.
pub(crate) const SPARK_SPEED: [f32; 2] = [3.0, 11.0];
/// How far from straight up a spark flies off, in degrees.
pub(crate) const SPARK_SPREAD_DEG: f32 = 75.0;
/// How fast a spark slows in the air, per second: thrown off a fast car, it
/// trails behind it.
pub(crate) const SPARK_DRAG: f32 = 2.5;
/// Gravity on a spark, in world units per second²: more than the real thing,
/// so they arc and land quickly.
pub(crate) const SPARK_GRAVITY: f32 = 18.0;
/// How much of its speed into the road a spark keeps as it bounces, and how
/// much of its speed along it each bounce takes away.
pub(crate) const SPARK_BOUNCE: (f32, f32) = (0.35, 0.3);
/// A spark's size across at the start and the end of its life, in world units.
pub(crate) const SPARK_SIZE: [f32; 2] = [0.14, 0.06];
/// A spark's linear colour at the start and the end of its life: hot yellow
/// cooling to a fading orange. Brighter than white, so it glows, but not so
/// bright that the tonemap washes its colour out to white.
pub(crate) const SPARK_COLOR: [[f32; 4]; 2] = [[3.0, 1.4, 0.35, 1.0], [1.6, 0.35, 0.05, 0.0]];
/// How long a streak a spark draws: the distance it flies in this many seconds.
pub(crate) const SPARK_STRETCH: f32 = 0.05;

// ---------------------------------------------------------------------------
// Tyre smoke and tyre marks (the engine's GPU particles; see `game.rs`)
// ---------------------------------------------------------------------------

/// Smoke particles off each rear tyre the moment Up is pressed, fewer the
/// further into accelerating the car already is.
pub(crate) const SMOKE_PUFF: u32 = 16;
/// Smoke particles a second off each rear tyre while the speed builds: this
/// many at its start, thinning to none at full speed ([`BOOST_MAX`]).
pub(crate) const SMOKE_WISPS: f32 = 30.0;
/// How high above the road the smoke starts, in world units.
pub(crate) const SMOKE_HEIGHT: f32 = 0.15;
/// The shortest and longest a puff of smoke lasts, in seconds.
pub(crate) const SMOKE_LIFETIME: [f32; 2] = [0.6, 1.3];
/// The slowest and fastest smoke leaves a tyre, in world units per second:
/// back and up, within [`SMOKE_SPREAD_DEG`].
pub(crate) const SMOKE_SPEED: [f32; 2] = [0.4, 1.6];
/// How far from back and up smoke may leave a tyre, in degrees.
pub(crate) const SMOKE_SPREAD_DEG: f32 = 40.0;
/// The share of the car's speed smoke leaves with: little, so it hangs back as
/// the car pulls away.
pub(crate) const SMOKE_INHERIT: f32 = 0.25;
/// How fast smoke rises, in world units per second².
pub(crate) const SMOKE_RISE: f32 = 0.8;
/// How fast smoke slows, per second.
pub(crate) const SMOKE_DRAG: f32 = 2.0;
/// A puff's size across at the start and the end of its life: it billows.
pub(crate) const SMOKE_SIZE: [f32; 2] = [0.35, 1.4];
/// A puff's linear colour at the start and the end of its life: pale grey,
/// thinning to nothing.
pub(crate) const SMOKE_COLOR: [[f32; 4]; 2] = [[0.78, 0.78, 0.8, 0.45], [0.88, 0.88, 0.9, 0.0]];

/// Seconds of steering hard (a key held at full lock, or swinging the wheels
/// over from the other lock) before the tyres leave marks: a quick lane change
/// leaves none, a long swerve or a hard flick from one lock to the other does.
/// Time not steering hard drains it at [`SKID_EASE`].
pub(crate) const SKID_AFTER: f32 = 0.25;
/// ... and the seconds held at which the marks are darkest.
pub(crate) const SKID_FULL: f32 = 0.75;
/// How fast the time held drains while not steering hard, as a share of the
/// time passing.
pub(crate) const SKID_EASE: f32 = 0.5;
/// How far apart along the road the marks' particles are laid, in world units,
/// when lightest and when darkest: the closer, the more they overlap and the
/// darker the mark.
pub(crate) const SKID_SPACING: [f32; 2] = [0.16, 0.06];
/// A mark's width, in world units: a tyre's.
pub(crate) const SKID_WIDTH: f32 = 0.2;
/// How long a mark lasts, in seconds, fading all the while.
pub(crate) const SKID_LIFETIME: f32 = 6.0;
/// A mark particle's linear colour as it is laid and as it fades out: dark
/// rubber.
pub(crate) const SKID_COLOR: [[f32; 4]; 2] = [[0.02, 0.02, 0.02, 0.35], [0.02, 0.02, 0.02, 0.0]];
/// How high above the road marks are laid, in world units: just enough to
/// stay clear of it.
pub(crate) const SKID_HEIGHT: f32 = 0.015;
/// How far in from the car's sides its rear tyres are, in world units.
pub(crate) const TYRE_INSET: f32 = 0.18;

// ---------------------------------------------------------------------------
// Wreck effects (the engine's GPU particles; see `game.rs`)
// ---------------------------------------------------------------------------
//
// After a crash the player's car steams, smokes or burns, by how hard it was
// ([`CRASH_TIERS`]), from under its bonnet, for as long as the wreck stands.

/// Where the bonnet is, as shares of the car's half length (forward of its
/// middle) and of its height (up from its underside).
pub(crate) const WRECK_BONNET: [f32; 2] = [0.55, 0.75];
/// Steam off a low crash: wisps of white, rising, drifting and thinning.
pub(crate) const STEAM_RATE: f32 = 34.0;
/// ...each lasting this long, in seconds...
pub(crate) const STEAM_LIFETIME: [f32; 2] = [1.0, 2.0];
/// ...this big across at its start and its end...
pub(crate) const STEAM_SIZE: [f32; 2] = [0.4, 1.8];
/// ...and this colour, linear RGBA, at its start and its end.
pub(crate) const STEAM_COLOR: [[f32; 4]; 2] = [[0.9, 0.9, 0.93, 0.55], [0.95, 0.95, 1.0, 0.0]];
/// Black smoke off a medium or high crash: thick, rising, billowing.
pub(crate) const WRECK_SMOKE_RATE: f32 = 32.0;
/// ...each puff lasting this long...
pub(crate) const WRECK_SMOKE_LIFETIME: [f32; 2] = [2.0, 3.5];
/// ...this big across...
pub(crate) const WRECK_SMOKE_SIZE: [f32; 2] = [0.5, 3.2];
/// ...and this colour. Very dark: the frame's tone curve lifts it, and much
/// above this it reads grey on the asphalt.
pub(crate) const WRECK_SMOKE_COLOR: [[f32; 4]; 2] =
    [[0.012, 0.012, 0.012, 0.85], [0.035, 0.035, 0.035, 0.0]];
/// How far above the flames a burning wreck's smoke starts. Smoke is drawn
/// after flames (alpha particles after additive ones), so smoke started among
/// them would hide them.
pub(crate) const WRECK_SMOKE_OVER_FLAMES: f32 = 0.9;
/// Flames off a high crash, under its smoke: quick tongues licking upward.
pub(crate) const FLAME_RATE: f32 = 90.0;
/// ...each lasting this long...
pub(crate) const FLAME_LIFETIME: [f32; 2] = [0.3, 0.7];
/// ...this big across...
pub(crate) const FLAME_SIZE: [f32; 2] = [0.6, 0.15];
/// ...and this colour: orange, cooling to red as it fades. Each is dim, since
/// they add up where they overlap: much brighter and the fire burns white.
pub(crate) const FLAME_COLOR: [[f32; 4]; 2] = [[1.3, 0.38, 0.05, 0.8], [0.8, 0.12, 0.01, 0.0]];

// ---------------------------------------------------------------------------
// The road's curves
// ---------------------------------------------------------------------------

/// How far the road runs straight from where a session begins before the
/// first section (a straight and a curve) is laid.
pub(crate) const CURVE_START_STRAIGHT: f32 = 300.0;
/// Seconds of driving over which the curves grow from gentle to their
/// sharpest. Counted over the session, like the day clock: it carries on across
/// crashes and replays.
pub(crate) const CURVE_RAMP_SECONDS: f32 = 600.0;
/// The largest turn of a curve at the start of a session, in degrees. Each
/// curve turns between 60% and all of the session's current largest.
pub(crate) const CURVE_ANGLE_START_DEG: f32 = 10.0;
/// The largest turn of a curve once the ramp is over, in degrees.
pub(crate) const CURVE_ANGLE_MAX_DEG: f32 = 60.0;
/// How far the road's heading may stray from the world's forward axis, in
/// degrees. Under 90°, so the road always makes headway along the axis the
/// engine streams on; at 60° it makes at least half a unit per unit of road.
pub(crate) const CURVE_HEADING_LIMIT_DEG: f32 = 60.0;
/// The share of the tyres' grip ([`GRIP`]) a curve asks of a car taking it at
/// top speed. It sets the tightest radius the road ever has (169 units), and
/// leaves the rest of the grip for steering around traffic in the curve.
pub(crate) const CURVE_GRIP_SHARE: f32 = 0.5;
/// How much wider than that tightest radius curves are at the start of a
/// session, narrowing to it over the ramp. Each curve is up to half as wide
/// again.
pub(crate) const CURVE_RADIUS_START_SCALE: f32 = 2.0;
/// The straight before each curve at the start of a session: its length is
/// drawn from this range, in world units.
pub(crate) const CURVE_STRAIGHT_START: [f32; 2] = [600.0, 1000.0];
/// The same once the ramp is over.
pub(crate) const CURVE_STRAIGHT_END: [f32; 2] = [180.0, 420.0];
/// A curve eases in and out over spirals this share of its length, within
/// [`CURVE_SPIRAL_MIN`] and [`CURVE_SPIRAL_MAX`] (and never more than the
/// whole curve), so the steering it asks for builds and fades.
pub(crate) const CURVE_SPIRAL_SHARE: f32 = 0.3;
/// The shortest spiral, in world units: about a second at top speed.
pub(crate) const CURVE_SPIRAL_MIN: f32 = 40.0;
/// The longest spiral, in world units.
pub(crate) const CURVE_SPIRAL_MAX: f32 = 90.0;

// ---------------------------------------------------------------------------
// Interchanges (see `road.rs`)
// ---------------------------------------------------------------------------
//
// Every so often a road on the level below crosses under the freeway, square
// to it, with ramps between them. The freeway lines up for one first: it bends
// to [`INTERCHANGE_HEADING_DEG`] off the world's forward axis, to the side its
// ramps turn away from, so the crossing road (square to it) heads as far off
// the axis the other way: within the heading limit both, whichever the player
// drives on.

/// Where along the road the first interchange may begin: just past the opening
/// straight, so one comes within the first minute.
pub(crate) const INTERCHANGE_FIRST: f32 = 300.0;
/// Road laid between the end of one interchange and the start of the next, in
/// world units: drawn from this range. With the interchanges' own straights
/// and bends, one comes every 700 or so.
pub(crate) const INTERCHANGE_SPACING: [f32; 2] = [100.0, 300.0];
/// How far off the world's forward axis the road heads through an
/// interchange, in degrees: half of the right angle the road and the crossing
/// road make, so both lie within [`CURVE_HEADING_LIMIT_DEG`].
pub(crate) const INTERCHANGE_HEADING_DEG: f32 = 45.0;
/// The straight before an interchange's bend, so it never follows a curve at
/// once.
pub(crate) const INTERCHANGE_LEAD: f32 = 80.0;
/// The straight from the end of the bend to the crossing, and from the
/// crossing on: past where the ramps leave and join, so they turn off and on
/// a straight road.
pub(crate) const INTERCHANGE_BEFORE: f32 = 160.0;
/// See [`INTERCHANGE_BEFORE`].
pub(crate) const INTERCHANGE_AFTER: f32 = 160.0;
/// How much wider than the tightest curve the bend into an interchange is at
/// the start of a session, narrowing to it over the ramp (a curve's is
/// [`CURVE_RADIUS_START_SCALE`]).
pub(crate) const INTERCHANGE_BEND_SCALE: f32 = 1.3;
/// Half the length of road around a crossing kept open on its ramps' side: no
/// buildings, and the ground levelled.
pub(crate) const INTERCHANGE_OPEN: f32 = 150.0;
/// How far past [`INTERCHANGE_OPEN`] the ground takes to rise back to the
/// hills.
pub(crate) const INTERCHANGE_OPEN_BLEND: f32 = 60.0;
/// Half the width of the levelled ground across the road; past it the hills
/// rise again (in [`INTERCHANGE_CUT`]), so they still hide the horizon.
pub(crate) const INTERCHANGE_FLAT_HALF: f32 = 118.0;
/// How far the ground takes to climb from the levelled floor back to the hills.
pub(crate) const INTERCHANGE_CUT: f32 = 12.0;
/// Half the width, along the road, of the cut the crossing road runs through
/// on the side away from the ramps, where the buildings and hills stay:
/// the crossing road's own half width and a margin.
pub(crate) const CROSSING_CUT_HALF: f32 = 20.0;
/// How far past [`CROSSING_CUT_HALF`] that cut's sides take to rise.
pub(crate) const CROSSING_CUT_BLEND: f32 = 16.0;
/// How far the crossing road runs from the freeway each way, along it: to the
/// edge of the ground, through a cut in the hills levelled along it.
pub(crate) const CROSSING_REACH: f32 = 130.0;
/// The radius of a ramp's lane's turn onto or off the crossing road (it turns
/// a right angle).
pub(crate) const RAMP_RADIUS: f32 = 60.0;
/// The spirals a ramp's turn eases in and out over.
pub(crate) const RAMP_SPIRAL: f32 = 25.0;
/// Half the width of a ramp's deck: its lane and a shoulder each side.
pub(crate) const RAMP_HALF: f32 = 3.0;
/// Where a ramp's guardrails stand from its centreline.
pub(crate) const RAMP_RAIL: f32 = 2.7;
/// The gap at a gore's nose between the road's deck edge and its ramp's.
pub(crate) const GORE_GAP: f32 = 1.0;
/// How far before an exit's ramp leaves the road its lane is exit-only:
/// traffic moves into it no more, and the cars in it take the ramp.
pub(crate) const EXIT_ONLY: f32 = 160.0;
/// How far before the exit-only lane of the exit `--ramp` names a run begins
/// ([`crate::game::CarRunner::at_ramp`]): a few seconds of driving.
pub(crate) const RAMP_START_LEAD: f32 = 120.0;
/// The share of the tyres' grip ([`GRIP`]) a car going along a ramp keeps to
/// in its turn, the rest left for steering: it slows to the speed that
/// takes ([`crate::game::ramp_limit`]), about 32.
pub(crate) const RAMP_GRIP_SHARE: f32 = 0.7;
/// How fast a car slows for a ramp, in units a second each second: from the
/// top speed to a ramp's in under half a second.
pub(crate) const RAMP_BRAKE: f32 = 30.0;
/// How far short of the crossing a freeway coming down to the ground starts
/// down: late enough that it still clears the road it crosses, which passes
/// under it, and is down by the gore where that road's lane merges in.
pub(crate) const DESCENT_FROM: f32 = 30.0;
/// How far short of the crossing where a road on the ground splits and rises
/// `--ascent` begins a run ([`crate::game::CarRunner::at_ascent`]).
pub(crate) const ASCENT_START_LEAD: f32 = 360.0;
/// How far short of the crossing where the freeway comes down to the ground
/// `--descent` begins a run ([`crate::game::CarRunner::at_descent`]).
pub(crate) const DESCENT_START_LEAD: f32 = 260.0;
/// Seconds a ramp taken takes to halve the run's speed.
pub(crate) const RAMP_SLOW_SECONDS: f32 = 3.0;
/// The speed traffic slows to down an exit ramp, at the least.
pub(crate) const RAMP_SPEED: f32 = 14.0;
/// Height of the crossing road's surface above the ground.
pub(crate) const CROSSING_LIFT: f32 = 0.04;
/// Spacing of the piers that hold the freeway's deck up across an
/// interchange, along the road.
pub(crate) const PIER_SPACING: f32 = 24.0;
/// Half the width of a pier's column.
pub(crate) const PIER_HALF: f32 = 0.7;
/// How thick the freeway's deck is, under its surface.
pub(crate) const DECK_THICKNESS: f32 = 1.1;
/// How far behind the player the chase camera trails, back down the road.
pub(crate) const CHASE_DISTANCE: f32 = 12.0;
/// How high above the player the chase camera sits.
pub(crate) const CHASE_HEIGHT: f32 = 6.0;
/// Height above the player the camera aims at, so the road ahead stays framed.
pub(crate) const CHASE_LOOK_AT_HEIGHT: f32 = 1.5;
/// Chase smoothing half-life, in seconds: long enough to ease, short enough to
/// keep the fast-moving car centered. (The same ease as closing 20% of the gap
/// every 60 Hz step.)
pub(crate) const CHASE_HALF_LIFE: f32 = 0.052;
/// The world's forward axis (`-Z`): the engine's streaming axis, the direction
/// the road wanders around ([`crate::road`]), and the way every model faces in
/// its own space.
pub(crate) const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// The chase camera's vertical field of view, in degrees: the engine
/// camera's own.
pub(crate) const CAMERA_FOV_DEG: f32 = 45.0;
/// Near clip distance of the chase camera. Raised from the engine default `0.1`,
/// which keeps the depth buffer precise enough out at the far city band (a few
/// centimetres at 450); nothing is ever closer than ~6 units to the camera, which
/// trails [`CHASE_DISTANCE`] behind and [`CHASE_HEIGHT`] above.
pub(crate) const CAMERA_NEAR: f32 = 0.3;
/// Far clip distance of the chase camera: beyond everything the demo draws — the
/// far city band ([`FAR_CITY_AHEAD`] plus a building's depth, ~470 from the
/// camera) and the far edge of the terrain under it ([`TERRAIN_AHEAD`], 492).
pub(crate) const CAMERA_FAR: f32 = 520.0;

// ---------------------------------------------------------------------------
// Streaming (draw distance)
// ---------------------------------------------------------------------------

/// How far ahead of the car (along [`FORWARD`]) the streamed world — the road,
/// traffic, roadside buildings, guardrails — is kept filled, in world units.
/// The engine streams along that axis, so where the road runs at an angle to it
/// this reaches further along the road (up to twice as far at the road's
/// heading limit).
///
/// This is the draw distance. It only decides how far out content *exists*;
/// traffic density per unit of road, lane choice and difficulty are all per-lot
/// and so unaffected by it. Three times the engine default (60). The far end is
/// never seen being filled. At road level the distance fog hides it (the render
/// backend's default, which clears to 105 and is ~98% opaque at 165 view depth),
/// and the buildings, which stand far above that ground-hugging fog, are already
/// drawn there by the far city band ([`FAR_CITY_AHEAD`]) before they stream in.
pub(crate) const SPAWN_AHEAD: f32 = 180.0;
/// How far ahead the far city band reaches ([`crate::city`]). Beyond the streaming
/// edge ([`SPAWN_AHEAD`]) the roadside buildings are drawn, render-only, out to
/// here, so a tall building never appears from nothing as its lot streams in. At
/// the full draw distance: like the streaming reach, it scales with the Graphics
/// menu's draw distance.
pub(crate) const FAR_CITY_AHEAD: f32 = 450.0;
/// Over the last this many units of the far city band, its buildings rise out of
/// the ground instead of appearing at full height. That far out a building is
/// small, and its rising reads as the skyline coming up over the horizon.
pub(crate) const FAR_CITY_RISE: f32 = 70.0;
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
///
/// The engine measures "behind" along [`FORWARD`], from each entity's own
/// position. Where the road runs at an angle, a building beside it is that much
/// nearer or further along the axis than the road beside it: its distance from
/// the centreline times the sine of the road's heading. So on the side a curve
/// turns away from, a building goes sooner than the road beside it, and the
/// further out it stands the sooner: at the heading limit, a back-row factory
/// 48 out goes once the road beside it is 31 behind the player. It is off to
/// the side of even the widest view, which
/// `a_building_beside_a_curve_is_out_of_sight_before_it_despawns` checks for
/// everything the city stands. This carries 17 over the 40 a straight road
/// needs, as a margin for that.
pub(crate) const DESPAWN_BEHIND: f32 = 57.0;

// The draw-distance layering, checked at compile time: the far city band reaches
// past the streaming edge, the ground runs on under all of it, and the far plane
// (measured from the camera, which trails `CHASE_DISTANCE` behind the car) covers
// all of it.
const _: () = assert!(FAR_CITY_AHEAD > SPAWN_AHEAD + FAR_CITY_RISE);
const _: () = assert!(TERRAIN_AHEAD > FAR_CITY_AHEAD + BUILDING_FOOTPRINT);
const _: () = assert!(FAR_CITY_AHEAD + BUILDING_FOOTPRINT + CHASE_DISTANCE < CAMERA_FAR);
const _: () = assert!(TERRAIN_AHEAD + CHASE_DISTANCE < CAMERA_FAR);

// ---------------------------------------------------------------------------
// Car physics (see `vehicle.rs`)
// ---------------------------------------------------------------------------

/// Distance between the car's front and rear axles, in world units: about
/// three fifths of its length, as on a real car.
pub(crate) const WHEELBASE: f32 = 1.7;
/// The furthest the front wheels turn either way, in radians (35°). At speed
/// the tyres' grip ([`GRIP`]) allows much less, so this binds only when slow.
pub(crate) const MAX_LOCK: f32 = 0.61;
/// The most sideways acceleration the tyres hold, in world units per second²:
/// a turn that would ask for more is limited to this. About two and a half
/// times a real road car's, for an arcade feel.
pub(crate) const GRIP: f32 = 24.0;
/// How long the front wheels take to turn from straight ahead to full lock
/// while a steering key is held, in seconds; they come back as fast.
pub(crate) const STEER_RAMP_SECONDS: f32 = 0.12;
/// With no steering key held, the assist turns the car back to pointing down
/// the road over about this long, in seconds.
pub(crate) const STRAIGHTEN_SECONDS: f32 = 0.25;
/// A car turned into a guardrail swings along it over about this long, in
/// seconds.
pub(crate) const SCRAPE_ALIGN_SECONDS: f32 = 0.08;

// ---------------------------------------------------------------------------
// Traffic (see `traffic.rs`)
// ---------------------------------------------------------------------------

/// The slowest a traffic car cruises, as a share of the player's current speed.
pub(crate) const TRAFFIC_SHARE_MIN: f32 = 0.4;
/// The fastest a traffic car cruises, as a share of the player's current speed.
/// Below `1`, so the player always gains on traffic.
pub(crate) const TRAFFIC_SHARE_MAX: f32 = 0.8;
/// How near a traffic car's body comes to a lane line, keeping to its place in
/// the lane ([`crate::traffic::lane_line`]). With [`crate::traffic`]'s side room
/// it keeps two cars hugging the same line from either side out of each
/// other's way.
pub(crate) const TRAFFIC_LINE_ROOM: f32 = 0.15;
/// The chance that a lot of a two-way road spawns a car on its other
/// carriageway, driving the other way. They pass quickly, so a lot of them.
pub(crate) const ONCOMING_CHANCE: f32 = 0.35;
/// The chance that a traffic lot (every [`OBSTACLE_EVERY`]th) spawns a car.
/// Traffic that drives stays in view far longer than traffic that stands
/// still, so fewer cars spawn, to keep about as many on screen as before.
pub(crate) const TRAFFIC_SPAWN_CHANCE: f32 = 0.62;
/// A car spawns only where no other traffic is within this many units of it
/// along its lane.
pub(crate) const TRAFFIC_SPAWN_GAP: f32 = 14.0;
/// A traffic car's strongest acceleration, in world units per second².
pub(crate) const TRAFFIC_ACCEL: f32 = 5.0;
/// How hard a traffic car brakes when it brakes comfortably, in world units
/// per second².
pub(crate) const TRAFFIC_BRAKE: f32 = 8.0;
/// The hardest a traffic car can brake, in world units per second².
pub(crate) const TRAFFIC_BRAKE_MAX: f32 = 30.0;
/// A traffic car taking an exit drives at the run's speed (the player's,
/// unboosted) from its gore's nose (where the crash cushion's barrels stand)
/// to this far along its ramp past it: 100 feet, in world units (metres). It
/// speeds up to it from where its ramp starts leaving the road (the split,
/// where the lane's yellow lines part in a V), so it is at it by the barrels.
/// So it never holds up a player following it off the road.
pub(crate) const RAMP_PACE_DISTANCE: f32 = 30.5;
/// The hardest a traffic car speeds up to be at the run's speed by its
/// gore's nose, in world units per second²: as hard as that takes, up to
/// this (the car ahead allowing).
pub(crate) const RAMP_PACE_ACCEL: f32 = 25.0;
/// The time gap a traffic car keeps to the car ahead, in seconds.
pub(crate) const TRAFFIC_HEADWAY: f32 = 0.8;
/// The least bumper-to-bumper gap a traffic car keeps, in world units.
pub(crate) const TRAFFIC_MIN_GAP: f32 = 2.0;
/// A traffic car moves over to pass a car ahead cruising this much slower than
/// it wants to go, as a share of its own cruising speed.
pub(crate) const TRAFFIC_PASS_MARGIN: f32 = 0.08;
/// ... and only when the move would let it speed up by at least this much, in
/// world units per second².
pub(crate) const TRAFFIC_PASS_GAIN: f32 = 0.5;
/// How far a traffic car turns toward its new lane while changing lanes, in
/// degrees, so it visibly steers over rather than sliding sideways.
pub(crate) const TRAFFIC_LANE_TURN_DEG: f32 = 14.0;
/// The least speed across the road a traffic car changes lanes at, in world
/// units per second: a slow car turns further than
/// [`TRAFFIC_LANE_TURN_DEG`] rather than take too long to move over.
pub(crate) const TRAFFIC_LANE_SPEED: f32 = 2.4;
/// The shortest and longest wait, in seconds, before a traffic car next
/// changes lanes on a whim.
pub(crate) const TRAFFIC_WHIM_SECONDS: (f32, f32) = (8.0, 30.0);
/// The share of traffic drivers who signal before changing lanes.
pub(crate) const TRAFFIC_SIGNALLERS: f32 = 0.75;
/// How long a signalling driver's blinker is on before the car moves over, in
/// seconds.
pub(crate) const TRAFFIC_SIGNAL_LEAD: f32 = 1.0;
/// A car that never takes exits, still in an exit-only lane that has had no
/// safe gap beside it, moves over at any gap the traffic leaves from this many
/// seconds of its driving short of where the exit's ramp leaves with the lane:
/// so it is out of it as it goes.
pub(crate) const TRAFFIC_CLOSING_LOOK: f32 = 0.5;
/// A signalling driver gives up on a lane change it has waited this long for
/// a gap to make, in seconds.
pub(crate) const TRAFFIC_SIGNAL_PATIENCE: f32 = 3.0;
/// One on-and-off flash of a blinker, in seconds.
pub(crate) const BLINK_PERIOD: f32 = 0.7;
/// A traffic car keeps out of a lane the player is coming up on unless the
/// player is further back than this many seconds of closing...
pub(crate) const TRAFFIC_PLAYER_SECONDS: f32 = 2.5;
/// ... plus this many units.
pub(crate) const TRAFFIC_PLAYER_ROOM: f32 = 6.0;
/// A car slowing harder than this, in world units per second², shows its
/// brake lights.
pub(crate) const BRAKE_LIGHT_DECEL: f32 = 2.0;
/// How long brake lights stay on after the car stops braking, in seconds, so
/// a car easing on and off the brakes does not flicker.
pub(crate) const BRAKE_LIGHT_HOLD: f32 = 0.4;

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
/// Quaternius Sports Car (`.glb`, public domain), the showroom's muscle car.
pub(crate) const PLAYER_CAR_ASSET: &str = "sports_car.glb";

/// The committed **traffic** car models (CC0 Quaternius, public domain). Each
/// obstacle draws one of these, chosen per lot by
/// [`variant_for_slot`](crate::rng::variant_for_slot).
pub(crate) const TRAFFIC_CAR_ASSETS: [&str; 6] = [
    "car.glb",
    "car2.glb",
    "police_car.glb",
    "suv.glb",
    "sports_car2.glb",
    "taxi.glb",
];

/// How many colours each painted traffic car comes in.
pub(crate) const PAINTS: usize = 5;

/// A traffic car's paint: the material its bodywork is drawn with, and the
/// colours it comes in. Each car is given one of them at spawn
/// ([`paint_for_slot`](crate::rng::paint_for_slot)), drawn as its bodywork's
/// colour in place of the material's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Paint {
    /// The name of the bodywork's material in the model.
    pub(crate) material: &'static str,
    /// The colours, linear RGB. The first is the model's own.
    pub(crate) colors: [[f32; 3]; PAINTS],
}

/// Each traffic car's paint, in [`TRAFFIC_CAR_ASSETS`] order. The police car
/// and the taxi keep their own colours. Kept clear of yellow and orange, the
/// taxi's and the player's.
pub(crate) const TRAFFIC_CAR_PAINTS: [Option<Paint>; 6] = [
    // The hatchback.
    Some(Paint {
        material: "LightBlue",
        colors: [
            [0.459, 0.548, 0.64], // light blue
            [0.45, 0.03, 0.025],  // red
            [0.6, 0.6, 0.58],     // white
            [0.22, 0.36, 0.24],   // sage green
            [0.3, 0.31, 0.33],    // silver
        ],
    }),
    // The saloon.
    Some(Paint {
        material: "Blue",
        colors: [
            [0.278, 0.432, 0.64],  // blue
            [0.3, 0.31, 0.33],     // silver
            [0.09, 0.008, 0.016],  // maroon
            [0.035, 0.037, 0.042], // black
            [0.5, 0.42, 0.28],     // champagne
        ],
    }),
    None,
    // The SUV.
    Some(Paint {
        material: "White",
        colors: [
            [0.559, 0.559, 0.559], // white
            [0.035, 0.037, 0.042], // black
            [0.03, 0.12, 0.05],    // forest green
            [0.02, 0.04, 0.16],    // navy
            [0.3, 0.31, 0.33],     // silver
        ],
    }),
    // The coupé.
    Some(Paint {
        material: "White",
        colors: [
            [0.549, 0.549, 0.549], // white
            [0.45, 0.03, 0.025],   // red
            [0.035, 0.037, 0.042], // black
            [0.03, 0.14, 0.55],    // electric blue
            [0.12, 0.04, 0.3],     // violet
        ],
    }),
    None,
];

// ---------------------------------------------------------------------------
// The city: its districts of Kenney City Kit models (see `city.rs`)
// ---------------------------------------------------------------------------

/// World units to one unit of the City Kit models. Every kit is drawn at the
/// same scale, so a house is house-sized beside a factory or a tower, and the
/// elevated road (10 up) looks down on a suburb's rooftops.
pub(crate) const CITY_KIT_SCALE: f32 = 6.4;

/// A kit of Kenney's models for the city, under `assets/city/`: its folder,
/// and whether its models share a colour map. A City Kit's do: they carry a
/// 1-pixel placeholder in its place, and the kit's colour map and the
/// colourways it ships besides are each a colour map on a quad
/// (`colormap.glb`, `colourway-*.glb`), loaded once for them all. The Retro
/// Urban Kit's models carry their own textures.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CityKit {
    /// Its folder, under the assets folder.
    pub(crate) dir: &'static str,
    /// Its extra colourways' files, in its folder.
    pub(crate) colourways: &'static [&'static str],
    /// Whether its models share its colour map, or carry their own textures.
    pub(crate) shared_map: bool,
}

/// The file of each City Kit's own colour map, in its folder.
pub(crate) const CITY_COLOUR_MAP: &str = "colormap.glb";

/// City Kit (Commercial) 2.1: shops, offices and towers.
pub(crate) const COMMERCIAL: CityKit = CityKit {
    dir: "city/commercial",
    colourways: &["colourway-a.glb", "colourway-b.glb"],
    shared_map: true,
};
/// City Kit (Suburban) 2.0: houses.
pub(crate) const SUBURBAN: CityKit = CityKit {
    dir: "city/suburban",
    colourways: &["colourway-a.glb", "colourway-b.glb", "colourway-c.glb"],
    shared_map: true,
};
/// City Kit (Industrial) 2.0: factories and warehouses, and their yards'
/// chimneys, tanks, water towers and containers.
pub(crate) const INDUSTRIAL: CityKit = CityKit {
    dir: "city/industrial",
    colourways: &["colourway-a.glb", "colourway-b.glb", "colourway-c.glb"],
    shared_map: true,
};
/// Retro Urban Kit 2.0: what lies about in the field before the factories
/// (a parked lorry, pallets, planks, bricks, blocks, beams, a skip, a
/// barrier). Its models carry their own textures.
pub(crate) const RETRO: CityKit = CityKit {
    dir: "city/retro",
    colourways: &[],
    shared_map: false,
};

/// Nature Kit 2.1's leafy trees, the suburbs' street trees: an ordinary
/// tree's shape, a brown trunk under a round green crown, recoloured from the
/// kit's bright teal to a leaf's green. Their models carry their own colours.
pub(crate) const TREES: CityKit = CityKit {
    dir: "city/trees",
    colourways: &[],
    shared_map: false,
};

/// What one of the city's models is: a building, whose windows light at
/// night, or a prop of a yard or a street, drawn this many times its kit's
/// scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CityRole {
    /// A building: its glass (the colour map's light blue) glows at night.
    Building,
    /// A prop, scaled by this against [`CITY_KIT_SCALE`].
    Prop(f32),
    /// A street tree, scaled by this against [`CITY_KIT_SCALE`]: a prop,
    /// its leaves in the fall's colours ([`TREE_FALL`]), a colourway each.
    Tree(f32),
}

/// Every model the city loads: its kit, its file in the kit's folder, and
/// what it is. Each is loaded in each of its kit's colourways.
pub(crate) const CITY_MODELS: &[(&CityKit, &str, CityRole)] = &[
    (&COMMERCIAL, "building-a.glb", CityRole::Building),
    (&COMMERCIAL, "building-b.glb", CityRole::Building),
    (&COMMERCIAL, "building-c.glb", CityRole::Building),
    (&COMMERCIAL, "building-d.glb", CityRole::Building),
    (&COMMERCIAL, "building-e.glb", CityRole::Building),
    (&COMMERCIAL, "building-f.glb", CityRole::Building),
    (&COMMERCIAL, "building-g.glb", CityRole::Building),
    (&COMMERCIAL, "building-h.glb", CityRole::Building),
    (&COMMERCIAL, "building-i.glb", CityRole::Building),
    (&COMMERCIAL, "building-j.glb", CityRole::Building),
    (&COMMERCIAL, "building-k.glb", CityRole::Building),
    (&COMMERCIAL, "building-l.glb", CityRole::Building),
    (&COMMERCIAL, "building-m.glb", CityRole::Building),
    (&COMMERCIAL, "building-n.glb", CityRole::Building),
    (&COMMERCIAL, "building-skyscraper-a.glb", CityRole::Building),
    (&COMMERCIAL, "building-skyscraper-b.glb", CityRole::Building),
    (&COMMERCIAL, "building-skyscraper-c.glb", CityRole::Building),
    (&COMMERCIAL, "building-skyscraper-d.glb", CityRole::Building),
    (&COMMERCIAL, "building-skyscraper-e.glb", CityRole::Building),
    (&SUBURBAN, "building-type-a.glb", CityRole::Building),
    (&SUBURBAN, "building-type-b.glb", CityRole::Building),
    (&SUBURBAN, "building-type-c.glb", CityRole::Building),
    (&SUBURBAN, "building-type-d.glb", CityRole::Building),
    (&SUBURBAN, "building-type-e.glb", CityRole::Building),
    (&SUBURBAN, "building-type-f.glb", CityRole::Building),
    (&SUBURBAN, "building-type-g.glb", CityRole::Building),
    (&SUBURBAN, "building-type-h.glb", CityRole::Building),
    (&SUBURBAN, "building-type-i.glb", CityRole::Building),
    (&SUBURBAN, "building-type-j.glb", CityRole::Building),
    (&SUBURBAN, "building-type-k.glb", CityRole::Building),
    (&SUBURBAN, "building-type-l.glb", CityRole::Building),
    (&SUBURBAN, "building-type-m.glb", CityRole::Building),
    (&SUBURBAN, "building-type-n.glb", CityRole::Building),
    (&SUBURBAN, "building-type-o.glb", CityRole::Building),
    (&SUBURBAN, "building-type-p.glb", CityRole::Building),
    (&SUBURBAN, "building-type-q.glb", CityRole::Building),
    (&SUBURBAN, "building-type-r.glb", CityRole::Building),
    (&SUBURBAN, "building-type-s.glb", CityRole::Building),
    (&SUBURBAN, "building-type-t.glb", CityRole::Building),
    (&SUBURBAN, "building-type-u.glb", CityRole::Building),
    // The street trees, about a house's height or a little over: no deeper
    // than the room between the houses' front and the road's edge.
    (&TREES, "tree_default.glb", CityRole::Tree(0.685)),
    (&TREES, "tree_small.glb", CityRole::Tree(1.05)),
    (&TREES, "tree_simple.glb", CityRole::Tree(0.87)),
    (&INDUSTRIAL, "building-a.glb", CityRole::Building),
    (&INDUSTRIAL, "building-b.glb", CityRole::Building),
    (&INDUSTRIAL, "building-c.glb", CityRole::Building),
    (&INDUSTRIAL, "building-d.glb", CityRole::Building),
    (&INDUSTRIAL, "building-e.glb", CityRole::Building),
    (&INDUSTRIAL, "building-f.glb", CityRole::Building),
    (&INDUSTRIAL, "building-g.glb", CityRole::Building),
    (&INDUSTRIAL, "building-h.glb", CityRole::Building),
    (&INDUSTRIAL, "building-i.glb", CityRole::Building),
    (&INDUSTRIAL, "building-j.glb", CityRole::Building),
    (&INDUSTRIAL, "building-k.glb", CityRole::Building),
    (&INDUSTRIAL, "building-l.glb", CityRole::Building),
    (&INDUSTRIAL, "building-m.glb", CityRole::Building),
    (&INDUSTRIAL, "building-n.glb", CityRole::Building),
    (&INDUSTRIAL, "building-o.glb", CityRole::Building),
    (&INDUSTRIAL, "building-p.glb", CityRole::Building),
    (&INDUSTRIAL, "building-q.glb", CityRole::Building),
    (&INDUSTRIAL, "building-r.glb", CityRole::Building),
    (&INDUSTRIAL, "building-s.glb", CityRole::Building),
    (&INDUSTRIAL, "building-t.glb", CityRole::Building),
    (&INDUSTRIAL, "chimney-large.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "chimney-medium.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "detail-tank-large.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "detail-tank.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "water-tower.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "shipping-container-a.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "shipping-container-b.glb", CityRole::Prop(1.0)),
    (&INDUSTRIAL, "shipping-container-c.glb", CityRole::Prop(1.0)),
    // In the field before the factories: a solar array, a wind turbine (26
    // tall), and the Retro Urban Kit's odds and ends, each drawn as big as
    // it is against the cars (2.85 long): a lorry 7 long, a pallet 1.2, a
    // plank 2.4, a pile of bricks 1.6, a concrete block 1.4, a girder 3.5, a
    // skip 2.2 and a barrier 2.
    (
        &INDUSTRIAL,
        "solar-panel-landscape-group.glb",
        CityRole::Prop(1.0),
    ),
    (&INDUSTRIAL, "windmill.glb", CityRole::Prop(1.8)),
    (&RETRO, "truck-grey.glb", CityRole::Prop(0.67)),
    (&RETRO, "pallet.glb", CityRole::Prop(0.19)),
    (&RETRO, "planks.glb", CityRole::Prop(0.33)),
    (&RETRO, "detail-bricks-type-a.glb", CityRole::Prop(0.44)),
    (&RETRO, "detail-block.glb", CityRole::Prop(0.44)),
    (&RETRO, "detail-beam.glb", CityRole::Prop(0.55)),
    (&RETRO, "detail-dumpster-closed.glb", CityRole::Prop(0.57)),
    (
        &RETRO,
        "detail-barrier-strong-type-a.glb",
        CityRole::Prop(0.47),
    ),
];

/// A choice of the city's models, each by its kit and file, and how often it
/// is picked against the rest.
pub(crate) type CityPicks = &'static [(&'static CityKit, &'static str, u32)];

/// Downtown's front row: its tall offices and towers.
pub(crate) const DOWNTOWN_FRONT: CityPicks = &[
    (&COMMERCIAL, "building-i.glb", 2),
    (&COMMERCIAL, "building-j.glb", 2),
    (&COMMERCIAL, "building-l.glb", 3),
    (&COMMERCIAL, "building-m.glb", 3),
    (&COMMERCIAL, "building-n.glb", 2),
    (&COMMERCIAL, "building-skyscraper-a.glb", 3),
    (&COMMERCIAL, "building-skyscraper-c.glb", 3),
    (&COMMERCIAL, "building-skyscraper-e.glb", 3),
];
/// Downtown's back row: its towers.
pub(crate) const DOWNTOWN_BACK: CityPicks = &[
    (&COMMERCIAL, "building-skyscraper-a.glb", 2),
    (&COMMERCIAL, "building-skyscraper-b.glb", 3),
    (&COMMERCIAL, "building-skyscraper-c.glb", 3),
    (&COMMERCIAL, "building-skyscraper-d.glb", 3),
    (&COMMERCIAL, "building-skyscraper-e.glb", 3),
    (&COMMERCIAL, "building-m.glb", 2),
];
/// The city's rows: shops, offices and flats, and now and then a tower.
pub(crate) const CITY_BLOCKS: CityPicks = &[
    (&COMMERCIAL, "building-a.glb", 3),
    (&COMMERCIAL, "building-b.glb", 3),
    (&COMMERCIAL, "building-c.glb", 3),
    (&COMMERCIAL, "building-d.glb", 3),
    (&COMMERCIAL, "building-e.glb", 3),
    (&COMMERCIAL, "building-f.glb", 3),
    (&COMMERCIAL, "building-g.glb", 3),
    (&COMMERCIAL, "building-h.glb", 3),
    (&COMMERCIAL, "building-i.glb", 3),
    (&COMMERCIAL, "building-j.glb", 2),
    (&COMMERCIAL, "building-k.glb", 3),
    (&COMMERCIAL, "building-l.glb", 2),
    (&COMMERCIAL, "building-m.glb", 1),
    (&COMMERCIAL, "building-n.glb", 2),
    (&COMMERCIAL, "building-skyscraper-a.glb", 1),
];
/// The suburbs' houses, each as likely as the next.
pub(crate) const SUBURB_HOUSES: CityPicks = &[
    (&SUBURBAN, "building-type-a.glb", 1),
    (&SUBURBAN, "building-type-b.glb", 1),
    (&SUBURBAN, "building-type-c.glb", 1),
    (&SUBURBAN, "building-type-d.glb", 1),
    (&SUBURBAN, "building-type-e.glb", 1),
    (&SUBURBAN, "building-type-f.glb", 1),
    (&SUBURBAN, "building-type-g.glb", 1),
    (&SUBURBAN, "building-type-h.glb", 1),
    (&SUBURBAN, "building-type-i.glb", 1),
    (&SUBURBAN, "building-type-j.glb", 1),
    (&SUBURBAN, "building-type-k.glb", 1),
    (&SUBURBAN, "building-type-l.glb", 1),
    (&SUBURBAN, "building-type-m.glb", 1),
    (&SUBURBAN, "building-type-n.glb", 1),
    (&SUBURBAN, "building-type-o.glb", 1),
    (&SUBURBAN, "building-type-p.glb", 1),
    (&SUBURBAN, "building-type-q.glb", 1),
    (&SUBURBAN, "building-type-r.glb", 1),
    (&SUBURBAN, "building-type-s.glb", 1),
    (&SUBURBAN, "building-type-t.glb", 1),
    (&SUBURBAN, "building-type-u.glb", 1),
];
/// The suburbs' street trees in the fall: their leaves' colours (linear RGB,
/// drawn in place of the leaf material's own) and how many of every 20 trees
/// are each: most a deep green, a quarter gone yellow, a few red, and a few
/// still a fresh green.
pub(crate) const TREE_FALL: [([f32; 3], usize); 4] = [
    ([0.030, 0.105, 0.032], 12),
    ([0.62, 0.40, 0.025], 5),
    ([0.14, 0.34, 0.07], 1),
    ([0.46, 0.045, 0.022], 2),
];
/// The material a street tree's leaves are drawn with.
pub(crate) const TREE_LEAF_MATERIAL: &str = "leafsGreen";
/// The suburbs' street trees.
pub(crate) const SUBURB_TREES: CityPicks = &[
    (&TREES, "tree_default.glb", 2),
    (&TREES, "tree_small.glb", 2),
    (&TREES, "tree_simple.glb", 1),
];
/// The industrial district's front row: every factory and warehouse.
pub(crate) const INDUSTRY_FRONT: CityPicks = &[
    (&INDUSTRIAL, "building-a.glb", 1),
    (&INDUSTRIAL, "building-b.glb", 1),
    (&INDUSTRIAL, "building-c.glb", 1),
    (&INDUSTRIAL, "building-d.glb", 1),
    (&INDUSTRIAL, "building-e.glb", 1),
    (&INDUSTRIAL, "building-f.glb", 1),
    (&INDUSTRIAL, "building-g.glb", 1),
    (&INDUSTRIAL, "building-h.glb", 1),
    (&INDUSTRIAL, "building-i.glb", 1),
    (&INDUSTRIAL, "building-j.glb", 1),
    (&INDUSTRIAL, "building-k.glb", 1),
    (&INDUSTRIAL, "building-l.glb", 1),
    (&INDUSTRIAL, "building-m.glb", 1),
    (&INDUSTRIAL, "building-n.glb", 1),
    (&INDUSTRIAL, "building-o.glb", 1),
    (&INDUSTRIAL, "building-p.glb", 1),
    (&INDUSTRIAL, "building-q.glb", 1),
    (&INDUSTRIAL, "building-r.glb", 1),
    (&INDUSTRIAL, "building-s.glb", 1),
    (&INDUSTRIAL, "building-t.glb", 1),
];
/// Its back row: its biggest works.
pub(crate) const INDUSTRY_BACK: CityPicks = &[
    (&INDUSTRIAL, "building-a.glb", 1),
    (&INDUSTRIAL, "building-b.glb", 1),
    (&INDUSTRIAL, "building-c.glb", 1),
    (&INDUSTRIAL, "building-e.glb", 1),
    (&INDUSTRIAL, "building-f.glb", 1),
    (&INDUSTRIAL, "building-l.glb", 1),
    (&INDUSTRIAL, "building-m.glb", 1),
    (&INDUSTRIAL, "building-q.glb", 1),
    (&INDUSTRIAL, "building-r.glb", 1),
];

/// How long a district runs along the road, at least and at most, in world
/// units: half a minute or so of driving at a typical speed.
pub(crate) const DISTRICT_LENGTH: (f32, f32) = (700.0, 1300.0);
/// Over this far either side of where one district gives way to the next, the
/// ground's colour and the valley's width blend from one to the other.
pub(crate) const DISTRICT_BLEND: f32 = 60.0;
/// How far a building's near face stands from the road's centreline, at least,
/// in the front row: the deck is under 7 to its edge, and a street tree stands
/// in front of the row clear of it...
pub(crate) const CITY_FRONT_NEAR: f32 = 10.0;
/// ...give or take this much more, picked per building, so a row is not a wall.
pub(crate) const CITY_JITTER: f32 = 2.0;
/// Room left between neighbouring buildings along the road, at least: a
/// building wider than its plot less this is drawn smaller to fit.
pub(crate) const CITY_PLOT_GAP: f32 = 1.5;
/// How far the industrial district's front row stands from the centreline, at
/// least: back from the road, across a field, halfway between the rest of the
/// city's front rows (10) and where they first stood (34)...
pub(crate) const INDUSTRY_FRONT_NEAR: f32 = 22.0;
/// ...and its back row, behind its deepest factory (13.5 deep).
pub(crate) const INDUSTRY_BACK_NEAR: f32 = 40.0;
/// How far along the road the industrial district's factories keep from
/// either end of it, so they never stand by another district's buildings,
/// the suburbs' houses least of all.
pub(crate) const INDUSTRY_KEEP_OFF: f64 = 150.0;
/// The share of the industrial district's plots, in percent, with something
/// lying about in the field before the factories: a thing here and there.
pub(crate) const FIELD_SHARE: u64 = 30;
/// How far from the centreline the field's things stand, at least...
pub(crate) const FIELD_NEAR: f32 = 11.0;
/// ...and how far short of the factories' front row they stay, where there
/// are factories: a thing too deep for the field between is not put there.
/// Along the district's kept-off ends, with no factories, the field runs
/// back as far as the back row stands.
pub(crate) const FIELD_GAP: f32 = 3.0;
/// How far the dirt under a thing in the field reaches past it.
pub(crate) const FIELD_DIRT_MARGIN: f32 = 0.8;
/// The colour of bare dirt, where the city's buildings have worn the grass
/// away around them.
pub(crate) const DIRT_COLOR: [f32; 3] = [0.25, 0.18, 0.11];
/// Over how far past its edge a patch of dirt fades into the grass...
pub(crate) const DIRT_FADE: f32 = 1.8;
/// ...its edge wandering out past it by up to this much...
pub(crate) const DIRT_RAGGED: f32 = 1.2;
/// ...over about this far along it...
pub(crate) const DIRT_GRAIN: f32 = 4.0;
/// ...and its corners rounded this much.
pub(crate) const DIRT_CORNER: f32 = 3.0;
/// The light-blue texels of a City Kit colour map are glass: blue over red by
/// more than this...
pub(crate) const GLASS_BLUE_OVER_RED: i32 = 45;
/// ...and blue above this, out of 255.
pub(crate) const GLASS_BLUE_MIN: u8 = 140;

/// The committed asphalt road-tile glTF, imported at startup: a flat
/// textured quad carrying the tiling UVs plus an embedded asphalt base-color PNG.
pub(crate) const ROAD_ASSET: &str = "road.gltf";
/// The committed wear atlas glTF, imported at startup for its texture: the
/// worn pieces of asphalt (cracks, a patch, a sealed crack) laid here and there
/// on the road ([`WEAR_CHANCE`]). Baked with the road by
/// `examples/gen_asphalt.rs`.
pub(crate) const ROAD_WEAR_ASSET: &str = "road_wear.gltf";

/// The committed driving-music track: a ~27 s 16-bit stereo PCM WAV,
/// looped seamlessly for the whole session once a run starts.
pub(crate) const MUSIC_ASSET: &str = "runner_loop.wav";

/// The committed showroom music: the driving theme ([`MUSIC_ASSET`], its
/// melody and its changes, in A minor) played as arcade smooth jazz, a 40 s
/// 16-bit stereo PCM WAV, looped seamlessly while the showroom is shown.
pub(crate) const SHOWROOM_MUSIC_ASSET: &str = "showroom_jazz.wav";

/// The committed traffic ambience: a busy freeway heard from beside it, looped
/// under the music for the whole session once a run starts.
pub(crate) const TRAFFIC_ASSET: &str = "traffic_ambience.wav";
/// The committed engine hum: a car engine at a steady cruise, looped under
/// everything while the car drives.
pub(crate) const ENGINE_HUM_ASSET: &str = "engine_hum.wav";
/// The committed engine roar: the same engine revving hard, looped and faded in
/// over the hum while Up is held.
pub(crate) const ENGINE_ROAR_ASSET: &str = "engine_roar.wav";
/// The committed tyre chirps: short squeals, one played (in turn) each time Up
/// is pressed.
pub(crate) const CHIRP_ASSETS: &[&str] =
    &["tyre_chirp_1.wav", "tyre_chirp_2.wav", "tyre_chirp_3.wav"];
/// The committed tyre skids: longer squeals, one played (in turn) as the tyres
/// start laying marks.
pub(crate) const SKID_ASSETS: &[&str] = &["tyre_skid_1.wav", "tyre_skid_2.wav", "tyre_skid_3.wav"];
/// The committed horns: one honked (in turn) by a traffic car the player's
/// passes within [`NEAR_MISS_GAP`].
pub(crate) const HORN_ASSETS: &[&str] = &["horn_1.wav", "horn_2.wav", "horn_3.wav"];
/// The committed bump: a dull knock, played as a hit bumps the cars apart
/// without a crash.
pub(crate) const BUMP_ASSET: &str = "bump.wav";
/// The committed crash for a low crash ([`CRASH_TIERS`]): a crunch.
pub(crate) const CRASH_LOW_ASSET: &str = "crash_low.wav";
/// The committed crash for a medium or high one: a violent smash.
pub(crate) const CRASH_HIGH_ASSET: &str = "crash_high.wav";
/// The committed siren: an American police wail, looped while a cop chases.
pub(crate) const SIREN_ASSET: &str = "siren.wav";
/// The committed pass-by: a car going by fast, its note falling as it goes,
/// played as the car driving in from the title goes by the drone.
pub(crate) const PASS_BY_ASSET: &str = "pass_by.wav";

// ---------------------------------------------------------------------------
// Buildings
// ---------------------------------------------------------------------------

/// The furthest one of the city's plots runs along the road, past the lot
/// whose entities draw it (see [`crate::city`]): the industrial district's
/// three lots. The far band reaches on past its last lot by this much, and the
/// ground past a ramp taken is kept clear this much further.
pub(crate) const BUILDING_FOOTPRINT: f32 = 18.0;
/// World `Y` of the ground plane the buildings' bases rest on — well below the road
/// surface (`≈ -0.3`), so the road reads as an elevated freeway above the city.
pub(crate) const GROUND_Y: f32 = -10.0;

// ---------------------------------------------------------------------------
// Walls (the road on the ground)
// ---------------------------------------------------------------------------

/// The committed wall model: a wall section with a pillar each end (Kenney
/// City Kit Suburban's `fence`, its colour map turned grey and embedded),
/// downtown, in the city, and wherever no house stands beside the road.
pub(crate) const WALL_ASSET: &str = "wall.glb";
/// Every wall a road on the ground has beside it, in [`crate::city::Wall`]'s
/// order: the grey wall; by the suburbs' houses, yard fences in the City Kit
/// (Suburban)'s own terracotta (the grey wall's `fence` as the kit colours it,
/// and its `fence-low`, one of its two runs, turned to run along the road),
/// their colour map embedded; and by the factories, iron (the Retro Urban
/// Kit's `wall-fence`, and two of its `wall-c-flat` grates side by side,
/// their see-through bars made iron bars).
pub(crate) const WALL_ASSETS: [&str; 5] = [
    WALL_ASSET,
    "walls/yard.glb",
    "walls/yard-low.glb",
    "walls/fence.glb",
    "walls/grate.glb",
];
/// How often each yard fence stands by the suburbs' houses, against the
/// other: the fence, and the low fence.
pub(crate) const WALL_YARD_SHARES: [u64; 2] = [60, 40];
/// How often each iron wall stands by the factories: the fence on its
/// posts, and the grates.
pub(crate) const WALL_FACTORY_SHARES: [u64; 2] = [60, 40];
/// How long each wall section is fitted to, along the road: a lot's length,
/// so one stands per lot.
pub(crate) const WALL_LENGTH: f32 = 6.0;
/// How far out from its carriageway's centre a wall stands, between the road
/// and the buildings: just past the deck's edge.
pub(crate) const WALL_X: f32 = 6.55;

// ---------------------------------------------------------------------------
// Forest (the interchanges' open ground)
// ---------------------------------------------------------------------------

/// The forest's tall conifers, Douglas firs and hemlocks: Kenney Nature Kit's
/// tall pines.
pub(crate) const FOREST_TALL: [&str; 4] = [
    "forest/tree_pineTallA.glb",
    "forest/tree_pineTallB.glb",
    "forest/tree_pineTallC.glb",
    "forest/tree_pineTallD.glb",
];
/// Its young conifers, at the forest's edge.
pub(crate) const FOREST_YOUNG: [&str; 1] = ["forest/tree_pineSmallC.glb"];
/// Its undergrowth: salal and Oregon grape, and sword ferns.
pub(crate) const FOREST_UNDER: [&str; 4] = [
    "forest/plant_bush.glb",
    "forest/plant_bushLarge.glb",
    "forest/plant_flatTall.glb",
    "forest/plant_flatShort.glb",
];
/// What lies on its floor now and then: a nurse log, an old stump, a mossy
/// boulder.
pub(crate) const FOREST_FALLEN: [&str; 3] = [
    "forest/log_large.glb",
    "forest/stump_old.glb",
    "forest/rock_largeA.glb",
];
/// The side of the forest's grid squares: each holds a place for a tree (or
/// something fallen) and two for undergrowth, each somewhere in it.
pub(crate) const FOREST_CELL: f32 = 4.0;
/// How likely a square's tree is there, where it has room for one.
pub(crate) const FOREST_TREE_CHANCE: f32 = 0.85;
/// How likely a square's tree is instead something fallen.
pub(crate) const FOREST_FALLEN_CHANCE: f32 = 0.05;
/// How likely each of a square's undergrowth is there.
pub(crate) const FOREST_UNDER_CHANCE: f32 = 0.85;
/// How far from the nearest road, ramp or crossing road's edge a tall tree,
/// a young one and the undergrowth stand at least: the forest's edge is
/// young trees and undergrowth, so the roads and ramps stay in sight.
pub(crate) const FOREST_ROOM: [f32; 3] = [11.0, 5.0, 1.5];
/// How far in from where the levelled floor ends (and the hills rise) the
/// forest stands.
pub(crate) const FOREST_FLOOR_MARGIN: f32 = 3.0;
/// The forest's floor, linear: needles, moss and shade, where the forest
/// stands, in place of the open valley's grass.
pub(crate) const FOREST_FLOOR: [f32; 3] = [0.075, 0.095, 0.05];
/// How far the forest's floor takes to fade to grass at its edges: toward a
/// road, and out at the hills.
pub(crate) const FOREST_FLOOR_FADE: f32 = 6.0;
/// How each layer's models are sized up (from their unit size), least and
/// most: tall trees 12 to 22 high, young ones 6 to 8, ferns and bushes about
/// a metre and a half.
pub(crate) const FOREST_SCALE: [[f32; 2]; 4] = [[7.5, 10.5], [5.5, 7.5], [3.2, 4.8], [3.0, 4.5]];
/// The forest's colours, linear, by the Kenney material they replace: the
/// kit's bright stylised palette turned to a Pacific Northwest wood's. The
/// conifers' needles take one of [`FOREST_NEEDLES`].
pub(crate) const FOREST_COLORS: [(&str, [f32; 3]); 6] = [
    ("woodBarkDark", [0.10, 0.050, 0.030]),
    ("woodBark", [0.12, 0.070, 0.045]),
    ("woodInner", [0.30, 0.19, 0.10]),
    ("grass", [0.045, 0.110, 0.035]),
    ("leafsGreen", [0.040, 0.130, 0.040]),
    ("dirt", [0.17, 0.17, 0.15]),
];
/// The conifers' needles: Douglas fir, western red cedar and hemlock greens,
/// one to each tree.
pub(crate) const FOREST_NEEDLES: [[f32; 3]; 3] = [
    [0.022, 0.065, 0.035],
    [0.035, 0.080, 0.030],
    [0.020, 0.058, 0.042],
];

// ---------------------------------------------------------------------------
// Exit signs
// ---------------------------------------------------------------------------

/// The committed exit sign model: a gantry across the road holding one green
/// panel, white bordered, over its right-hand lanes (Kenney City Kit Roads's
/// `sign-highway`, its left panel taken off and its colour map embedded). A
/// unit across, its panel facing `-X`; mirrored for an exit on the left.
pub(crate) const SIGN_ASSET: &str = "sign_highway.glb";
/// How the sign's model is stretched to the road, along its own axes: its
/// depth, its height and its span. Its posts stand in the guardrails (a post
/// half a unit out either side), and its panel just clears the chase camera,
/// as low as that lets it be seen.
pub(crate) const SIGN_SCALE: [f32; 3] = [12.0, 13.3, 2.0 * (GUARDRAIL_X + 0.2)];
/// Where the model's panel's face is, along its depth, in its own units.
pub(crate) const SIGN_PANEL_FACE: f32 = -0.037;
/// How high the model's panel reaches, bottom and top, in its own units.
pub(crate) const SIGN_PANEL_Y: [f32; 2] = [0.488, 0.687];
/// How far out from the model's middle its panel reaches, on its right, inner
/// edge and outer, in its own units.
pub(crate) const SIGN_PANEL_SPAN: [f32; 2] = [0.045, 0.392];
/// How far ahead of the car the exit signs are drawn: as far as the far city,
/// so a sign is there to see well before the lots of its ramp stream in.
pub(crate) const SIGN_AHEAD: f32 = FAR_CITY_AHEAD;
/// How far behind the car a sign is still drawn: until the camera, trailing
/// it, has passed under.
pub(crate) const SIGN_BEHIND: f32 = 2.0 * CHASE_DISTANCE;
/// The glow of a sign's legend at full night: retroreflective, like the HUD's
/// signs, catching the headlights.
pub(crate) const SIGN_LEGEND_GLOW: [f32; 3] = [0.45, 0.45, 0.45];
// The chase camera passes under the panel.
const _: () = assert!(SIGN_PANEL_Y[0] * SIGN_SCALE[1] > CHASE_HEIGHT + 0.4);
// A sign is in sight before its ramp's lots stream in, the length of its
// exit-only lane before where the ramp leaves.
const _: () = assert!(SIGN_AHEAD - EXIT_ONLY > SPAWN_AHEAD + 100.0);

// ---------------------------------------------------------------------------
// Guardrail
// ---------------------------------------------------------------------------

/// Lateral position of the guardrail on each side of the road — just inside the
/// road's outer edge (`±6`), outboard of the drivable lanes (`±4.5`).
pub(crate) const GUARDRAIL_X: f32 = 5.7;
/// Half the thickness of the guardrail's posts across the road. Their inner
/// face, [`GUARDRAIL_X`] less this, is where a car's body stops.
pub(crate) const GUARDRAIL_POST_HALF: f32 = 0.06;
/// World `Y` the road deck's surface is at, and the guardrails' base on it.
pub(crate) const GUARDRAIL_DECK_Y: f32 = -0.3;
/// Height of the guardrail (top rail) above its base, in world units.
pub(crate) const GUARDRAIL_H: f32 = 0.6;
/// Spacing between guardrail posts along the road, in world units.
pub(crate) const GUARDRAIL_POST_SPACING: f32 = 2.0;
/// Width of the road deck: every lane, plus half a lane of shoulder each side,
/// out to just past the guardrails.
pub(crate) const ROAD_WIDTH: f32 = LANES as f32 * LANE_WIDTH + LANE_WIDTH;
/// Length of road the asphalt texture's markings repeat over (one dash and its
/// gap): `road.gltf` repeats them three times over a six-unit tile
/// (`examples/gen_asphalt.rs`).
pub(crate) const ROAD_MARKING_PERIOD: f32 = 2.0;
/// The asphalt texture's tile, both across the road and along it: the road's
/// texture is the same clean asphalt every this many units each way
/// (`examples/gen_asphalt.rs`), so a worn piece laid on that grid meets the
/// same asphalt at its edges.
pub(crate) const ASPHALT_TILE: f32 = 2.0;
const _: () = assert!(ROAD_MARKING_PERIOD == ASPHALT_TILE);
const _: () = assert!(ROAD_WIDTH == 6.0 * ASPHALT_TILE);
/// How many worn pieces the wear atlas holds, side by side.
pub(crate) const WEAR_PIECES: usize = 4;
/// How long a worn piece is along the road: two asphalt tiles. It is one tile
/// across.
pub(crate) const WEAR_PIECE_LENGTH: f32 = 2.0 * ASPHALT_TILE;
/// The share of the road's lots with a worn piece (a crack, a patch or a
/// sealed crack) laid on them somewhere: here and there, so the road is clean
/// for the most part.
pub(crate) const WEAR_CHANCE: f32 = 0.22;

// ---------------------------------------------------------------------------
// Terrain
// ---------------------------------------------------------------------------

/// Total width (across the road) of the ground terrain.
pub(crate) const TERRAIN_W: f32 = 260.0;
/// How far behind the car the terrain is kept, along the road: past the
/// trailing camera and the bottom of its view.
pub(crate) const TERRAIN_BEHIND: f32 = 30.0;
/// How far ahead of the car the terrain is kept, along the road: past the far
/// city band ([`FAR_CITY_AHEAD`]) so the ground runs on under every building
/// drawn, and inside the camera's far plane ([`CAMERA_FAR`]; the edge is 492 from
/// the trailing camera) so it never clips. Its far edge lies in fog that is
/// opaque at ground level, and the sky is the fog's colour there.
pub(crate) const TERRAIN_AHEAD: f32 = 480.0;
/// Length of road one terrain mesh covers. The terrain streams with the road in
/// chunks this long, each bent along it.
pub(crate) const TERRAIN_CHUNK: f32 = 24.0;
/// Spacing of the rows a terrain chunk bends at, along the road: close enough
/// for the dirt around the city's buildings to have a shape
/// ([`crate::city::Dirt`]). The terrain reaches 130 from the road, where on the
/// road's tightest curve a row this far apart on the centreline is under 4
/// apart.
pub(crate) const TERRAIN_ROW: f32 = 2.0;
/// Half-width of the flat valley floor the road and buildings sit on — the terrain
/// stays level at [`GROUND_Y`] out to here, so buildings rest flush, then rises.
pub(crate) const TERRAIN_FLAT_HALF: f32 = 13.0;
/// World `Y` the flanking hills crest at. Comfortably above the apparent horizon so
/// the hills fully eclipse the sky behind the buildings.
pub(crate) const HILL_CREST: f32 = 13.0;
/// Number of columns across the terrain sheet: the smoothness of the hill
/// profile, and of the dirt's edges (1.35 apart).
pub(crate) const TERRAIN_COLUMNS: u32 = 192;

// ---------------------------------------------------------------------------
// Touch controls
// ---------------------------------------------------------------------------

/// The touch controls' size (`crate::controls`), the wheel's diameter and the
/// tallest pedal's height, in HUD points: the room under the car at rest,
/// within these bounds. At least the first, so a short screen (a phone on its
/// side) still has a wheel a thumb can turn, standing beside the car rather
/// than under it; at most the second.
pub(crate) const CONTROLS_SIZE: [f32; 2] = [120.0, 220.0];
/// How far, in HUD points, the controls keep in from the safe area's edges.
pub(crate) const CONTROLS_MARGIN: f32 = 14.0;
/// How far under the car's foot, at rest, the controls begin, in HUD points.
pub(crate) const CONTROLS_CAR_GAP: f32 = 6.0;
/// The least room, in HUD points, between the pedals and the wheel: on a
/// narrow screen the controls shrink to keep it.
pub(crate) const CONTROLS_MIDDLE_GAP: f32 = 20.0;
/// The brake pedal's width and height, and the gas pedal's, and the gap
/// between them, each a share of the controls' size. The brake is the wider,
/// the gas the taller, as in a car, the brake on the left.
pub(crate) const BRAKE_PEDAL: [f32; 2] = [0.44, 0.56];
pub(crate) const GAS_PEDAL: [f32; 2] = [0.3, 0.86];
pub(crate) const PEDAL_GAP: f32 = 0.1;
/// How far round the steering wheel turns at full lock, in degrees.
pub(crate) const WHEEL_LOCK_DEG: f32 = 120.0;
/// How far across a finger drags the wheel to full lock, a share of its
/// radius. Across, wherever on the wheel it is held: a swipe right turns it
/// right.
pub(crate) const WHEEL_FULL_DRAG: f32 = 1.0;
/// A finger turning the wheel less than this share of full lock steers not
/// at all, so the assist lines the car up as if it were let go.
pub(crate) const WHEEL_DEAD: f32 = 0.06;
/// How far out from the wheel's centre a touch takes hold of it, a share of
/// its radius: a little past its rim.
pub(crate) const WHEEL_REACH: f32 = 1.15;
/// How quickly the wheel drawn catches up with where it is turned, a time
/// constant in seconds: held by a finger, all but at once; otherwise, as it
/// follows the car's front wheels round (the keys turning them, or the assist
/// bringing them back).
pub(crate) const WHEEL_FOLLOW_SECONDS: f32 = 0.03;
pub(crate) const WHEEL_RETURN_SECONDS: f32 = 0.08;
/// How quickly a pedal goes down when pressed and comes back up when let go,
/// time constants in seconds.
pub(crate) const PEDAL_DOWN_SECONDS: f32 = 0.04;
pub(crate) const PEDAL_UP_SECONDS: f32 = 0.09;
/// How much of its height a pedal pressed all the way loses as it tips away
/// (its top coming down), and how far its shadow falls under it let go, a
/// share of the controls' size.
pub(crate) const PEDAL_TRAVEL: f32 = 0.14;
pub(crate) const PEDAL_LIFT: f32 = 0.035;
/// The controls' body, graphite (#22272A), and their pedals' treads and the
/// wheel's spokes a shade lighter (#3C4347); their edging is sign white, a
/// pedal's turning warning yellow as it goes down.
pub(crate) const HUD_CONTROL_BODY: [f32; 4] = [34.0 / 255.0, 39.0 / 255.0, 42.0 / 255.0, 1.0];
pub(crate) const HUD_CONTROL_TREAD: [f32; 4] = [60.0 / 255.0, 67.0 / 255.0, 71.0 / 255.0, 1.0];
/// The shadow a pedal let go casts on the floor under it.
pub(crate) const HUD_CONTROL_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.45];

// ---------------------------------------------------------------------------
// HUD
// ---------------------------------------------------------------------------

/// The committed SDF font atlas the HUD draws with, baked by the `gen_font`
/// example from the OFL-licensed `assets/font.ttf` (Overpass ExtraBold).
pub(crate) const FONT_ASSET: &str = "font.bin";

// The HUD is freeway signage: green guide-sign plates with a white border and
// legend, a yellow warning plaque, key caps for the keys it names. Colours are
// display sRGB, the way the overlay composites them (it draws after the scene's
// tonemap, straight to the display), so they are the brand's hex values / 255.
// Every size is in **points**, multiplied by the renderer's `surface_scale`
// (drawable pixels per point), so the HUD looks the same at every render
// resolution.

/// Guide-sign green (#006B4F): the plates.
pub(crate) const HUD_GREEN: [f32; 4] = [0.0, 107.0 / 255.0, 79.0 / 255.0, 1.0];
/// Sign white: borders, legends, arrows, key caps.
pub(crate) const HUD_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Warning yellow (#FFC72C), kept for alerts: the GAME OVER plaque and the NEW
/// BEST strip.
pub(crate) const HUD_YELLOW: [f32; 4] = [1.0, 199.0 / 255.0, 44.0 / 255.0, 1.0];
/// Sign black (#111311): legend and border on yellow.
pub(crate) const HUD_INK: [f32; 4] = [17.0 / 255.0, 19.0 / 255.0, 17.0 / 255.0, 1.0];
/// The title's steering hint, quieter than the prompt above it (#8F9692).
pub(crate) const HUD_HINT_COLOR: [f32; 4] = [143.0 / 255.0, 150.0 / 255.0, 146.0 / 255.0, 1.0];
/// Full-screen dim drawn behind the game-over boards so they stay readable.
pub(crate) const HUD_DIM_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.55];

/// The warm white a sign's border and legend glow at night (#FFFCEB), as
/// retroreflective signs do in headlights.
pub(crate) const HUD_GLOW_RGB: [f32; 3] = [1.0, 252.0 / 255.0, 235.0 / 255.0];
/// The glow's strength at full night. It is scaled by the time of day's night
/// level, the same one that turns the night lights on, so it comes up through
/// dusk and is gone by morning.
pub(crate) const HUD_GLOW_MAX: f32 = 0.55;

/// Padding, in points, between the safe-area edge and the live score's plate.
pub(crate) const HUD_MARGIN: f32 = 24.0;
/// The road the signs along the top of the screen keep off while driving, so
/// the road ahead stays in view out to the horizon, as it runs down a straight
/// road with the chase camera at rest: how far either side of its centreline
/// (its edges, with a little to spare), from how far ahead of the car to how
/// far, in world units; and how much clear of it, in points, the signs keep.
pub(crate) const HUD_ROAD_HALF: f32 = 6.5;
pub(crate) const HUD_ROAD_REACH: [f32; 2] = [40.0, 600.0];
pub(crate) const HUD_ROAD_CLEAR: f32 = 8.0;
/// Where the signs along the top cannot all stand clear of the road and of
/// each other at their size, they shrink, in steps of this share, down to
/// [`HUD_FIT_LEAST`] of it.
pub(crate) const HUD_FIT_STEP: f32 = 0.92;
pub(crate) const HUD_FIT_LEAST: f32 = 0.55;
/// The score the signs along the top make room for: six digits, so a
/// score reaching them never moves them.
pub(crate) const HUD_SCORE_ROOM: u64 = 888_888;

/// The live score's plate: a small mile-marker sign in the top-left corner.
pub(crate) const HUD_SCORE_FRAME: SignFrame = SignFrame {
    radius: 10.0,
    inset: 4.0,
    stroke: 2.0,
};
/// Space inside the score plate's border, around the label and the number:
/// `[across, down]`.
pub(crate) const HUD_SCORE_PAD: [f32; 2] = [14.0, 10.0];
/// Em size of the score plate's "SCORE" label.
pub(crate) const HUD_SCORE_LABEL_PT: f32 = 12.0;
/// Em size of the score itself.
pub(crate) const HUD_SCORE_PT: f32 = 34.0;
/// Gap between the label's baseline and the top of the number's capitals.
pub(crate) const HUD_SCORE_GAP: f32 = 7.0;
/// The score plate is never narrower than this many digits, so it keeps its
/// width as the score counts up (the digits are tabular) until a run passes
/// 99,999.
pub(crate) const HUD_SCORE_MIN_DIGITS: &str = "00000";

/// The "×2" sign beside the score plate while the score counts double: a
/// white regulatory sign, like a speed limit.
pub(crate) const HUD_DOUBLE_FRAME: SignFrame = SignFrame {
    radius: 6.0,
    inset: 3.0,
    stroke: 2.5,
};
/// The gap, in points, between the score plate and the two signs under it,
/// and between those two: a square, each of them as tall as the plate.
pub(crate) const HUD_DOUBLE_GAP: f32 = 8.0;

/// The spare life's sign under the score plate: a round blue
/// motorist-services sign, the colour of the signs for a hospital, its border
/// the "×2" sign's...
pub(crate) const HUD_BLUE: [f32; 4] = [0.0, 78.0 / 255.0, 152.0 / 255.0, 1.0];
/// ...and its white cross's size, a share of its side.
pub(crate) const HUD_LIFE_CROSS: f32 = 0.44;
/// How long the spare life's sign takes to come up, and to go once the life
/// is spent, in seconds.
pub(crate) const HUD_LIFE_IN: f32 = 0.2;
/// See [`HUD_LIFE_IN`].
pub(crate) const HUD_LIFE_OUT: f32 = 0.4;
/// The slippery road sign, a yellow warning diamond in the square beside the
/// pause button: up while it rains, once the rain is this heavy
/// ([`crate::weather::WeatherClock::rain`])...
pub(crate) const HUD_WET_AT: f32 = 0.15;
/// ...coming up over this many seconds...
pub(crate) const HUD_WET_IN: f32 = 0.4;
/// ...and going over this many once it stops.
pub(crate) const HUD_WET_OUT: f32 = 0.8;

/// The "+100" sign over the car after a near miss: a white informational sign
/// with well-rounded corners.
pub(crate) const HUD_BONUS_FRAME: SignFrame = SignFrame {
    radius: 10.0,
    inset: 3.0,
    stroke: 2.0,
};
/// Em size of its legend.
pub(crate) const HUD_BONUS_PT: f32 = 22.0;
/// Space inside its border, around the legend: `[across, down]`.
pub(crate) const HUD_BONUS_PAD: [f32; 2] = [10.0, 7.0];
/// Its picture of what the bonus was for, to the legend's left: how big, as
/// a share of the legend's capitals' height, and the gap to the legend, in
/// points. Each kind of bonus has its sign: threading the needle a white one,
/// a needle and red thread; getting away from the cops, a yellow one, a
/// police car and an arrow sweeping past it; a cop crashed, a yellow one, a
/// police car in a burst; the rival crashed, a black one with yellow, its car
/// in a burst.
pub(crate) const HUD_BONUS_ICON: f32 = 2.0;
pub(crate) const HUD_BONUS_ICON_GAP: f32 = 6.0;
/// The needle's thread, and a crash's burst.
pub(crate) const HUD_THREAD: [f32; 4] = [0.86, 0.1, 0.12, 1.0];
pub(crate) const HUD_BURST: [f32; 4] = [1.0, 0.42, 0.04, 1.0];
/// How long it is up, in seconds, rising all the while...
pub(crate) const HUD_BONUS_SECONDS: f32 = 1.1;
/// ...by this many points...
pub(crate) const HUD_BONUS_RISE: f32 = 60.0;
/// ...and fading out over this last share of it.
pub(crate) const HUD_BONUS_FADE: f32 = 0.4;
/// How far above the car's base it starts, in world units: over its roof.
pub(crate) const HUD_BONUS_ABOVE: f32 = 1.6;

/// The title badge: the logo, a guide sign reading OFF-RAMP with an exit arrow.
pub(crate) const HUD_BADGE_FRAME: SignFrame = SignFrame {
    radius: 22.0,
    inset: 10.0,
    stroke: 4.0,
};
/// The badge's legend.
pub(crate) const HUD_WORDMARK: &str = "OFF-RAMP";
/// Em size of the badge's legend.
pub(crate) const HUD_BADGE_PT: f32 = 96.0;
/// Size of the badge's exit arrow: the larger side of its ink.
pub(crate) const HUD_BADGE_ARROW_PT: f32 = 68.0;
/// Gap between the legend and the arrow.
pub(crate) const HUD_BADGE_GAP: f32 = 34.0;
/// Space inside the badge's border: `[left, right, above and below the capitals]`.
pub(crate) const HUD_BADGE_PAD: [f32; 3] = [48.0, 40.0, 36.0];
/// Gap between the badge and the start prompt under it.
pub(crate) const HUD_TITLE_GAP: f32 = 60.0;

/// Em size of the "PRESS [SPACE] TO …" prompts.
pub(crate) const HUD_PROMPT_PT: f32 = 18.0;
/// Gap between the prompt's words and its key cap.
pub(crate) const HUD_PROMPT_GAP: f32 = 16.0;
/// A key cap's corner radius. Its outline is a third of that wide.
pub(crate) const HUD_KEY_RADIUS: f32 = 6.0;
/// Space inside a key cap around its legend: `[across, down]`.
pub(crate) const HUD_KEY_PAD: [f32; 2] = [14.0, 8.0];

/// Em size of the title's "← → STEER  ↑ ACCELERATE" hint.
pub(crate) const HUD_HINT_PT: f32 = 13.0;
/// The hint's key caps, `[width, height]`.
pub(crate) const HUD_HINT_KEY: [f32; 2] = [34.0, 26.0];
/// Size of the arrows on the hint's key caps.
pub(crate) const HUD_HINT_ARROW_PT: f32 = 12.0;
/// Gap between the hint's key caps, and before its label.
pub(crate) const HUD_HINT_GAP: f32 = 10.0;
/// Gap between the hint's two controls, steering and accelerating.
pub(crate) const HUD_HINT_GROUP_GAP: f32 = 36.0;
/// Distance from the safe area's bottom edge to the hint's key caps.
pub(crate) const HUD_HINT_BOTTOM: f32 = 48.0;
/// The least room between the start prompt and the hints under it: on a
/// screen too short to centre the title over them with this between, the
/// title rises above them instead (and shrinks, if even that does not fit).
pub(crate) const HUD_HINT_CLEARANCE: f32 = 28.0;

/// The shorter side, in points, of the window the HUD was laid out for (the
/// default 800 × 600 one): at that the HUD is its sizes in points as they are.
pub(crate) const HUD_DESIGN_SHORT: f32 = 600.0;
/// How much the HUD grows or shrinks with the window, least and most: the
/// square root of its shorter side over [`HUD_DESIGN_SHORT`], so a phone's
/// (about 0.8) stays readable and a full screen's (about 1.35) is not huge,
/// within these.
pub(crate) const HUD_SCALE_RANGE: [f32; 2] = [0.7, 1.6];

/// How the HUD is tuned for one device, over the sizing and fitting every
/// screen gets: each part's size times these (the title sign and its prompt,
/// the key hints, the score plate with its signs, the game-over board and its
/// prompt), and all of it times `scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HudTuning {
    /// Every part's size, times this.
    pub(crate) scale: f32,
    /// The title sign's and its start prompt's.
    pub(crate) title: f32,
    /// The key hints' at the title screen's foot.
    pub(crate) hints: f32,
    /// The score plate's, its "×2" sign's and the near-miss signs'.
    pub(crate) score: f32,
    /// The game-over plaque's, board's and replay prompt's.
    pub(crate) board: f32,
}

impl HudTuning {
    /// No tuning: every part as the sizing and fitting make it.
    pub(crate) const NONE: Self = Self {
        scale: 1.0,
        title: 1.0,
        hints: 1.0,
        score: 1.0,
        board: 1.0,
    };

    /// The tuning for the device `id` ([`HUD_DEVICE_TUNING`]), or none.
    pub(crate) fn for_device(id: Option<&str>) -> Self {
        id.and_then(|id| HUD_DEVICE_TUNING.iter().find(|(d, _)| *d == id))
            .map_or(Self::NONE, |(_, tuning)| *tuning)
    }
}

/// The HUD's tuning for particular devices (by `--device` id), the knobs for
/// fitting it to one: a device not listed gets none ([`HudTuning::NONE`]).
pub(crate) const HUD_DEVICE_TUNING: [(&str, HudTuning); 3] = [
    // The narrowest screen (375 points): its score plate and board a touch
    // smaller, so they leave the road more room.
    (
        "iphone-13-mini",
        HudTuning {
            score: 0.92,
            board: 0.92,
            ..HudTuning::NONE
        },
    ),
    // The Duo closed: short for a phone (678 points), so its title screen a
    // touch smaller, to leave the road showing around it.
    (
        "iphone-duo",
        HudTuning {
            title: 0.92,
            ..HudTuning::NONE
        },
    ),
    // The Duo open: nearly square (669 × 951) and held close, so its score
    // reads a touch larger.
    (
        "iphone-duo-open",
        HudTuning {
            score: 1.1,
            ..HudTuning::NONE
        },
    ),
];

/// Width of the game-over stack: the plaque and the board under it.
pub(crate) const HUD_BOARD_WIDTH: f32 = 480.0;

/// The POLICE PURSUIT sign, in the top-right corner while cops chase the player:
/// a yellow alert plaque with a black border (the brand's alert plaque, as the
/// NEW BEST strip and the GAME OVER plaque are), as tall as the score plate
/// opposite it and lettered as it is, a small label over a large legend.
pub(crate) const HUD_CHASE_FRAME: SignFrame = SignFrame {
    radius: 7.0,
    inset: 3.0,
    stroke: 2.0,
};
/// The sign's small label...
pub(crate) const HUD_CHASE_LABEL: &str = "POLICE";
/// ...and its legend.
pub(crate) const HUD_CHASE_LEGEND: &str = "PURSUIT";
/// Space inside its border across its lettering, in points.
pub(crate) const HUD_CHASE_PAD: f32 = 16.0;
/// Diameter of each of the two beacons mounted on its top edge, red over its
/// left quarter and blue over its right, as flashing beacons stand on a
/// highway warning sign, in points.
pub(crate) const HUD_CHASE_BEACON: f32 = 16.0;
/// Width of a beacon's black rim, in points.
pub(crate) const HUD_CHASE_BEACON_RIM: f32 = 2.0;
/// The red and the blue beacon's lens, unlit...
pub(crate) const HUD_BEACON_UNLIT: [[f32; 4]; 2] =
    [[0.36, 0.07, 0.06, 1.0], [0.07, 0.13, 0.36, 1.0]];
/// ...and lit, in step with the chasing cop's roof bar
/// ([`crate::cops::flash`]).
pub(crate) const HUD_BEACON_LIT: [[f32; 4]; 2] = [[1.0, 0.2, 0.14, 1.0], [0.2, 0.5, 1.0, 1.0]];
/// How strongly a lit beacon glows round its rim.
pub(crate) const HUD_BEACON_GLOW: f32 = 0.7;
/// Seconds the sign takes to come up as a chase begins...
pub(crate) const HUD_CHASE_IN: f32 = 0.2;
/// ...and to go once it is over.
pub(crate) const HUD_CHASE_OUT: f32 = 0.5;
/// How far above its place it drops in from as it comes up, in points.
pub(crate) const HUD_CHASE_DROP: f32 = 12.0;
/// The ROAD RAGE sign, in the same corner while the rival chases the player:
/// the POLICE PURSUIT sign's plaque turned inside out, as the rival is the
/// player's car, black with a yellow border and yellow lettering, and no
/// beacons. Its small label...
pub(crate) const HUD_RAGE_LABEL: &str = "ROAD";
/// ...and its legend.
pub(crate) const HUD_RAGE_LEGEND: &str = "RAGE";
/// The GAME OVER plaque: a yellow warning sign with a black border.
pub(crate) const HUD_PLAQUE_FRAME: SignFrame = SignFrame {
    radius: 14.0,
    inset: 6.0,
    stroke: 4.0,
};
/// Em size of the plaque's legend.
pub(crate) const HUD_PLAQUE_PT: f32 = 64.0;
/// Space inside the plaque's border above and below the capitals.
pub(crate) const HUD_PLAQUE_PAD: f32 = 26.0;
/// The score board: a green guide sign listing the run's score, and under a
/// rule the scoreboard ([`SCOREBOARD_ROWS`] best scores of any run), one to a
/// row, like the destinations and distances on a real one.
pub(crate) const HUD_BOARD_FRAME: SignFrame = SignFrame {
    radius: 14.0,
    inset: 6.0,
    stroke: 3.0,
};
/// Space inside the board's border: `[across, above the rows, below them]`.
pub(crate) const HUD_BOARD_PAD: [f32; 3] = [30.0, 20.0, 18.0];
/// Em size of the SCORE row's label.
pub(crate) const HUD_BOARD_LABEL_PT: f32 = 28.0;
/// Em size of the SCORE row's number.
pub(crate) const HUD_BOARD_VALUE_PT: f32 = 36.0;
/// The white rule across the board between the SCORE row and the
/// scoreboard: `[its thickness, the space above it, the space below it]`.
pub(crate) const HUD_BOARD_RULE: [f32; 3] = [3.0, 16.0, 14.0];
/// Em size of the scoreboard's row labels ("1ST" to "4TH").
pub(crate) const HUD_RANK_LABEL_PT: f32 = 22.0;
/// Em size of the scoreboard's numbers.
pub(crate) const HUD_RANK_VALUE_PT: f32 = 28.0;
/// Gap between the scoreboard's rows (baseline to the next row's capitals).
pub(crate) const HUD_RANK_GAP: f32 = 14.0;
/// An empty row of the scoreboard: a short white bar where its number would
/// end, `[long, thick]`, in ems of the number's size.
pub(crate) const HUD_RANK_EMPTY: [f32; 2] = [1.1, 0.12];
/// How many of the best scores of any run the scoreboard keeps, and the
/// game-over board lists ([`crate::save::Scoreboard`]).
pub(crate) const SCOREBOARD_ROWS: usize = 4;
/// The scoreboard's rows' labels, best first.
pub(crate) const SCOREBOARD_RANKS: [&str; SCOREBOARD_ROWS] = ["1ST", "2ND", "3RD", "4TH"];
/// Em size of the NEW BEST strip's legend: a yellow strip along the board's
/// foot, like the EXIT ONLY panel on a real guide sign.
pub(crate) const HUD_STRIP_PT: f32 = 18.0;
/// Space above and below the strip's capitals.
pub(crate) const HUD_STRIP_PAD: f32 = 10.0;
/// Gap between the plaque and the board.
pub(crate) const HUD_STACK_GAP: f32 = 14.0;
/// Gap between the board and the replay prompt.
pub(crate) const HUD_REPLAY_GAP: f32 = 34.0;
/// The NEW COLOR UNLOCKED banner, under the board when the run unlocked a
/// paint ([`CAR_PAINTS`]): a blue sign with a white border, as the spare
/// life's is, its legend in white, and under it the ribbon of each paint
/// unlocked, as the showroom's wheel has it.
pub(crate) const HUD_UNLOCK_FRAME: SignFrame = SignFrame {
    radius: 12.0,
    inset: 5.0,
    stroke: 3.0,
};
/// Its legend, for one paint unlocked...
pub(crate) const HUD_UNLOCK_ONE: &str = "NEW COLOR UNLOCKED";
/// ...and for more than one.
pub(crate) const HUD_UNLOCK_MANY: &str = "NEW COLORS UNLOCKED";
/// Em size of its legend, letter-spaced as the NEW BEST strip's.
pub(crate) const HUD_UNLOCK_PT: f32 = 24.0;
/// Space inside its border: `[across, above the legend, below the ribbons]`.
pub(crate) const HUD_UNLOCK_PAD: [f32; 3] = [24.0, 18.0, 18.0];
/// How tall each ribbon is, in points (shorter, if they must be, to fit
/// across it)...
pub(crate) const HUD_UNLOCK_RIBBON: f32 = 30.0;
/// ...the gap between the legend and them, and between one and the next.
pub(crate) const HUD_UNLOCK_GAP: f32 = 14.0;

// Letter-spacing, in ems, of each kind of HUD text: wide for the small
// uppercase labels and prompts, as signs space short legends, and tight for the
// large legends.

/// Letter-spacing of the badge's legend.
pub(crate) const HUD_TRACK_WORDMARK: f32 = 0.01;
/// Letter-spacing of the score plate's label.
pub(crate) const HUD_TRACK_LABEL: f32 = 0.22;
/// Letter-spacing of the prompts' words.
pub(crate) const HUD_TRACK_PROMPT: f32 = 0.18;
/// Letter-spacing of a key cap's legend.
pub(crate) const HUD_TRACK_KEY: f32 = 0.14;
/// Letter-spacing of the board's row labels.
pub(crate) const HUD_TRACK_ROW: f32 = 0.04;
/// Letter-spacing of the NEW BEST strip.
pub(crate) const HUD_TRACK_STRIP: f32 = 0.2;
/// Letter-spacing of the steering hint's label.
pub(crate) const HUD_TRACK_HINT: f32 = 0.2;

/// How long the opening black screen takes to fade away once a run starts.
pub(crate) const HUD_FADE_SECONDS: f32 = 0.75;
/// Opaque black, used for the title screen and the fade that dissolves it.
pub(crate) const HUD_BLACK_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

// The menus' buttons (the main menu's DRIVE and HANDBOOK, the pause
// menu's RESUME and QUIT): white lettering on nothing, a soft shadow under it
// to read over the scene, the one highlighted outlined in white over a faint
// white wash. Only the menu's own sign (OFF-RAMP, PAUSED) is a green sign.

/// A button's highlight's outline: rounded like the score's plate, its line
/// a third of its corners' radius.
pub(crate) const HUD_BUTTON_FRAME: SignFrame = SignFrame {
    radius: 10.0,
    inset: 3.0,
    stroke: 2.5,
};
/// A button's lettering size, in points: the pause menu's, and the one in the
/// main menu's wheel's band.
pub(crate) const HUD_BUTTON_MAIN_PT: f32 = 30.0;
/// Space inside a button's border around its lettering: `[across, down]`.
pub(crate) const HUD_BUTTON_PAD: [f32; 2] = [28.0, 14.0];
/// The highlighted button's wash, inside its white outline.
pub(crate) const HUD_BUTTON_WASH: [f32; 4] = [1.0, 1.0, 1.0, 0.14];
/// The shadow under every button's lettering: dark, soft, so it reads over
/// the bright sky and road.
pub(crate) const HUD_BUTTON_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.55];
/// The main menu's buttons stand this far up from the foot of the safe area.
pub(crate) const HUD_MENU_BOTTOM: f32 = 36.0;
/// The FPS count's lettering (the settings' FPS COUNT), in points: small.
pub(crate) const HUD_FPS_PT: f32 = 16.0;
/// How far down from the top of the safe area the FPS count's pill stands,
/// in points.
pub(crate) const HUD_FPS_TOP: f32 = 8.0;
/// Space inside the FPS count's pill around its lettering, in points:
/// `[across, down]`.
pub(crate) const HUD_FPS_PAD: [f32; 2] = [10.0, 6.0];
/// The FPS count's pill: dark, see-through, so it reads over the sky and the
/// road alike.
pub(crate) const HUD_FPS_PILL: [f32; 4] = [0.0, 0.0, 0.0, 0.5];
/// A wheel ([`crate::wheel`]: the main menu, and the showroom's types of car):
/// the gap between its band and the lettering of the items either side of
/// it, in points...
pub(crate) const HUD_WHEEL_GAP: f32 = 14.0;
/// ...how far round its drum one item stands from the next, in degrees (the
/// items either side of the band as big as its cosine)...
pub(crate) const WHEEL_SPREAD_DEG: f32 = 40.0;
/// ...how quickly it eases round to an item: the seconds it takes to close
/// all but a third of the way...
pub(crate) const WHEEL_EASE: f32 = 0.06;
/// ...and how far the mouse must pull it, in items, for a press to be a drag
/// rather than a tap.
pub(crate) const WHEEL_TAP: f32 = 0.15;
/// The driver's handbook's pages ([`crate::pager`]), easing across as the
/// wheels ease round ([`WHEEL_EASE`]): swiped this share of a page or more,
/// let go, they turn to the next the way they went...
pub(crate) const PAGER_FLICK: f32 = 0.15;
/// ...and dragged on past the first page or the last, they go only this
/// share as far, and spring back.
pub(crate) const PAGER_GIVE: f32 = 0.2;
/// Letter-spacing of a button's lettering.
pub(crate) const HUD_TRACK_BUTTON: f32 = 0.14;
/// The pause button: a stop sign, a red octagon, white bordered...
pub(crate) const HUD_STOP_RED: [f32; 4] = [193.0 / 255.0, 39.0 / 255.0, 45.0 / 255.0, 1.0];
/// ...its white STOP as wide as this share of its side.
pub(crate) const HUD_STOP_WORD: f32 = 0.66;
/// Letter-spacing of its STOP.
pub(crate) const HUD_TRACK_STOP: f32 = 0.02;
/// Seconds the car's sound (its engine, the siren) takes to go quiet as the
/// game pauses, and to come back as it resumes.
pub(crate) const PAUSE_HUSH: f32 = 0.15;
/// The pause menu: a green guide sign reading PAUSED, as wide as the game-over
/// board, its lettering this size, in points, with this much sign over and
/// under it...
pub(crate) const HUD_PAUSED_PT: f32 = 48.0;
/// See [`HUD_PAUSED_PT`].
pub(crate) const HUD_PAUSED_PAD: f32 = 22.0;
/// The showroom (CARS): in the top-left corner, where the score's
/// plate stands while driving and as tall, a green sign reading CARS,
/// its lettering this size, in points (smaller, if it must be, to stand
/// clear of the U-turn sign)...
pub(crate) const HUD_SHOWROOM_PT: f32 = 30.0;
/// ...under it, where the spare life's sign and the "×2" stand and as tall,
/// while the paint shown is locked, a yellow plate with the hint to
/// unlocking it on it in black, this size, in points, with this much room
/// either side of it...
pub(crate) const HUD_PAINT_HINT_PT: f32 = 30.0;
/// See [`HUD_PAINT_HINT_PT`].
pub(crate) const HUD_PAINT_HINT_PAD: f32 = 10.0;
/// ...and at the foot, where the main menu's buttons stand, a wheel of the
/// car's paints, as tall as a menu's button lettered this size, in points,
/// the one shown highlighted. Each paint is a ribbon in its bodywork's
/// colour with one stripe along it in its stripes': as tall as this share of
/// the band, and this many times as long as tall, its stripe this share of
/// it; a hidden one, still locked, its name ([`HIDDEN_PAINT`]).
pub(crate) const HUD_PAINT_PT: f32 = 24.0;
/// See [`HUD_PAINT_PT`].
pub(crate) const HUD_RIBBON_HIGH: f32 = 0.5;
/// See [`HUD_PAINT_PT`].
pub(crate) const HUD_RIBBON_LONG: f32 = 4.2;
/// See [`HUD_PAINT_PT`].
pub(crate) const HUD_RIBBON_STRIPE: f32 = 0.3;
/// Its U-turn sign, for going back, stands where the pause button does while
/// driving; its arrow fills this share of the sign inside its border.
pub(crate) const HUD_U_TURN: f32 = 0.92;
/// The driver's handbook (HANDBOOK, [`crate::handbook`]), in the
/// showroom's place: its sign where CARS' stands, and under it, down
/// to dots for its pages at the foot, a page of paper, this colour...
pub(crate) const HUD_PAPER: [f32; 4] = [0.97, 0.955, 0.915, 1.0];
/// ...no wider than this, in points, and this far from the sign over it and
/// the dots under it...
pub(crate) const HUD_PAGE_WIDE: f32 = 560.0;
/// See [`HUD_PAGE_WIDE`].
pub(crate) const HUD_PAGE_GAP: f32 = 14.0;
/// ...with this much paper round what is on it, in points...
pub(crate) const HUD_PAGE_PAD: f32 = 18.0;
/// ...across its top a band of the guide signs' green, the section's number
/// small over its title, in white, these sizes, in points...
pub(crate) const HUD_PAGE_SECTION_PT: f32 = 13.0;
/// See [`HUD_PAGE_SECTION_PT`].
pub(crate) const HUD_PAGE_TITLE_PT: f32 = 22.0;
/// ...then each rule, its number and heading in green and its words in ink,
/// these sizes, in points, its lines this far apart (times their size), the
/// rules this far apart, in points...
pub(crate) const HUD_RULE_HEAD_PT: f32 = 16.0;
/// See [`HUD_RULE_HEAD_PT`].
pub(crate) const HUD_RULE_PT: f32 = 15.0;
/// See [`HUD_RULE_HEAD_PT`].
pub(crate) const HUD_RULE_LEADING: f32 = 1.4;
/// See [`HUD_RULE_HEAD_PT`].
pub(crate) const HUD_RULE_GAP: f32 = 14.0;
/// ...its sign beside it on the left, this many times as big as a line is
/// tall, this far from its words, in points...
pub(crate) const HUD_RULE_SIGN: f32 = 2.6;
/// See [`HUD_RULE_SIGN`].
pub(crate) const HUD_RULE_SIGN_GAP: f32 = 14.0;
/// ...and at the page's foot, its number of the pages, small, in grey. All of
/// it as big as the page has room for, up to the first share of its size
/// and down to the second.
pub(crate) const HUD_PAGE_FOOT_PT: f32 = 11.0;
/// See [`HUD_PAGE_FOOT_PT`].
pub(crate) const HUD_PAGE_MOST: f32 = 1.4;
/// See [`HUD_PAGE_FOOT_PT`].
pub(crate) const HUD_PAGE_GREY: [f32; 4] = [0.42, 0.42, 0.4, 1.0];
/// See [`HUD_PAGE_FOOT_PT`].
pub(crate) const HUD_PAGE_LEAST: f32 = 0.55;
/// Under the page, a dot for each, the one shown white and the rest faint,
/// this big, in points, this far apart.
pub(crate) const HUD_PAGE_DOT: f32 = 9.0;
/// See [`HUD_PAGE_DOT`].
pub(crate) const HUD_PAGE_DOT_GAP: f32 = 12.0;

// ---------------------------------------------------------------------------
// The title (see `title.rs`)
// ---------------------------------------------------------------------------
//
// Seconds, one stage after another from launch: black; the engine's logo up,
// held and away; black again; the game's sign up and held; the black lifting
// on the drone's view; the main menu up. About six seconds in all.

/// Black before the engine's logo comes up.
pub(crate) const TITLE_LEAD: f32 = 0.4;
/// The engine's logo: fading up, held, and fading away.
pub(crate) const TITLE_ENGINE: [f32; 3] = [0.7, 1.3, 0.6];
/// Black between the engine's logo and the game's sign.
pub(crate) const TITLE_BETWEEN: f32 = 0.3;
/// The game's sign fading up.
pub(crate) const TITLE_LOGO_IN: f32 = 0.7;
/// The sign held on black, then the black lifting on the drone's view.
pub(crate) const TITLE_REVEAL: [f32; 2] = [0.2, 1.4];
/// The main menu: after the view is clear, fading up. The start key
/// counts from when they begin to.
pub(crate) const TITLE_PROMPT: [f32; 2] = [0.2, 0.5];
/// From the start key to the player having the car.
pub(crate) const TITLE_DRIVE_IN: f32 = 1.0;
/// The sign and the main menu fading away as the car comes in.
pub(crate) const TITLE_OUT: f32 = 0.3;
/// The main menu fading over to the settings, and back.
pub(crate) const TITLE_SETTINGS_FADE: f32 = 0.2;
/// How often the FPS count changes, in seconds: slow enough to read.
pub(crate) const FPS_EVERY: f32 = 0.5;
/// The engine's logo, as wide as this share of the safe area's shorter side
/// (about two fifths of a desktop window's width, three quarters of an
/// upright phone's)...
pub(crate) const TITLE_ENGINE_SIZE: f32 = 0.72;
/// ...and never wider than this share of its width.
pub(crate) const TITLE_ENGINE_MOST: f32 = 0.85;
/// The committed image of the engine's logo: Stick Shift Engine's
/// `logo-dark.svg`, on a quad of its own for the importer to decode.
pub(crate) const ENGINE_LOGO_ASSET: &str = "engine_logo.gltf";
/// Over the drone's view, the middle of the title's sign and the start
/// prompt under it stands this share of the safe area down: high, over the
/// sky, clear of the road coming at the drone.
pub(crate) const TITLE_STACK_AT: f32 = 0.3;

/// The drone: how far out from the right guardrail it hovers.
pub(crate) const DRONE_OUT: f32 = 2.0;
/// ...how high above the road.
pub(crate) const DRONE_HEIGHT: f32 = 7.0;
/// ...and where it looks: this far back down the road, this far across it,
/// this high over it.
pub(crate) const DRONE_LOOK: [f32; 3] = [80.0, -1.0, 0.0];
/// Its hover: each way (along the road, across it, up), how far it sways,
/// over how many seconds, from where in its sway it begins.
pub(crate) const DRONE_SWAY: [[f32; 3]; 3] = [[0.2, 5.7, 2.0], [0.25, 4.3, 1.0], [0.18, 3.1, 0.0]];
/// Its lens: a long one, its vertical field of view this many degrees,
/// drawing the traffic coming up the road in close.
pub(crate) const DRONE_FOV_DEG: f32 = 22.0;
/// How far back down the road from the drone the car comes in from: out of
/// the haze, small through the drone's long lens.
pub(crate) const DRONE_ENTRY: f32 = 110.0;
/// How far past the drone the car is as the player takes it: about as far as
/// the chase camera trails it, so the drone only rises and swings in over the
/// road to be the chase camera. And where a run begins at the road's start,
/// the drone hovers just short of a streetlight on its side, which so stands
/// behind it, out of its view, not in front of it.
pub(crate) const DRONE_PASS: f32 = 13.0;
/// How far back down the road from the drone the world is kept standing for
/// its view: past the distance fog, so traffic comes in out of it.
pub(crate) const DRONE_VIEW: f32 = 180.0;
/// Its car's lane is kept clear of traffic from the end of its view to this
/// far ahead of it, so the car comes in down an open lane.
pub(crate) const DRONE_LANE_CLEAR: f32 = 25.0;
/// The room a traffic car needs in its lane to be brought back in at the end
/// of the drone's view.
pub(crate) const DRONE_ROOM: f32 = 14.0;
/// How far on along the road the main menu quit back to (and the showroom)
/// looks for a stretch clear of interchanges before it settles for the best
/// it has found: some six interchanges' worth. A road need not have such a
/// stretch at all (see `CarRunner::title_start_from`).
pub(crate) const TITLE_SEARCH: f32 = 4000.0;
/// The share of the drive-in at which the drone begins to leave its place
/// for the chase camera's.
pub(crate) const DRONE_FOLLOW_FROM: f32 = 0.45;
/// The share of the drive-in at which the car's brake lights come on, as it
/// slows to the run's speed.
pub(crate) const DRONE_BRAKE_FROM: f32 = 0.55;

// ---------------------------------------------------------------------------
// Unlockables (see `showroom.rs`)
// ---------------------------------------------------------------------------
//
// The main menu's CARS: the camera looks up from the drone's view into
// the sky and rises into it; under it, out of its sight, the world moves on to
// a stretch of three-lane road further along with no traffic on it. It comes
// down to the road there still looking up, and looks down at the car, turning
// slowly a hair over the road. Each stage begins, from when CARS is
// pressed, as the one before it ends or a little before; two and a half
// seconds in all. BACK plays it the other way, back to a main menu of its own
// further on still.

/// The camera looking up from the drone's view into the sky: from when, and
/// over how long, in seconds...
pub(crate) const SHOWROOM_LOOK_UP: [f32; 2] = [0.0, 0.75];
/// ...rising into it, to where the world moves on under it...
pub(crate) const SHOWROOM_RISE: [f32; 2] = [0.45, 0.55];
/// ...coming down to the road at the showroom, still looking up...
pub(crate) const SHOWROOM_FALL: [f32; 2] = [1.0, 0.55];
/// ...and looking down at the car.
pub(crate) const SHOWROOM_LOOK_DOWN: [f32; 2] = [1.3, 1.2];
/// From CARS to the car on the screen, its signs up.
pub(crate) const SHOWROOM_IN: f32 = SHOWROOM_LOOK_DOWN[0] + SHOWROOM_LOOK_DOWN[1];
/// How high over the road the camera rises: high enough that, looking up,
/// nothing on the ground is in its view.
pub(crate) const SHOWROOM_SKY: f32 = 100.0;
/// How far up it looks in the sky: degrees over level. Steeply, but not so
/// steeply that the tops of the buildings leave its view at once as it rises,
/// or come into it only at the last as it comes down.
pub(crate) const SHOWROOM_SKY_PITCH_DEG: f32 = 65.0;
/// Its lens from the sky down to the car: its vertical field of view, in
/// degrees (the drone's long lens widening to it as it looks up).
pub(crate) const SHOWROOM_FOV_DEG: f32 = 34.0;
/// The camera at the car: this high over the road, in front of it, looking
/// back down the road at the car this high over the road.
pub(crate) const SHOWROOM_EYE: [f32; 2] = [1.3, 0.55];
/// It stands far enough back that the circle the car turns in fills this
/// share of the view's width (or of its height, if that is the narrower),
/// and never nearer than this.
pub(crate) const SHOWROOM_FRAME: [f32; 2] = [0.55, 6.0];
/// ...and never further than this (an upright phone's view is narrow).
pub(crate) const SHOWROOM_BACK_MOST: f32 = 32.0;
/// The car: how far it floats over the road...
pub(crate) const SHOWROOM_HOVER: f32 = 0.12;
/// ...bobbing this far up and down, over this many seconds...
pub(crate) const SHOWROOM_BOB: [f32; 2] = [0.02, 3.2];
/// ...turning this fast, in radians a second (once round in 18 seconds)...
pub(crate) const SHOWROOM_SPIN: f32 = 0.35;
/// ...from this heading against the road as the camera has looked down at
/// it: its front three quarters to the camera in front of it.
pub(crate) const SHOWROOM_FACING: f32 = 0.6;
/// Where the showroom is: this far on along the road from where the drone's
/// car would begin, and up to this far, picked at random each time...
pub(crate) const SHOWROOM_AWAY: [f32; 2] = [400.0, 1000.0];
/// ...on, if need be, to a level stretch with all three lanes open from this
/// far back down the road from the car to its camera, and no interchange
/// within [`INTERCHANGE_OPEN_BLEND`] of any of it. The world is kept as far
/// back down the road as the drone's is ([`DRONE_VIEW`]).
pub(crate) const SHOWROOM_CLEAR: f32 = 120.0;
/// The main menu fading away as the camera begins to look up, and the
/// showroom's signs fading up as it looks down at the car, over this long.
pub(crate) const SHOWROOM_FADE: f32 = 0.3;
/// A paint for the player's car, in the showroom: its bodywork's colour and
/// its stripes', each filling its cell of the car's colour atlas
/// ([`CAR_PAINT_CELLS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CarPaint {
    /// Its name, on its row of the showroom's wheel.
    pub(crate) name: &'static str,
    /// Its bodywork's colour and its stripes', sRGB; `None` for the car's own.
    pub(crate) colours: Option<([u8; 3], [u8; 3])>,
    /// The best score that unlocks it, in a run of any session, unless
    /// `--unlock-at` says otherwise ([`crate::showroom::Unlocks`]).
    pub(crate) unlock_at: u64,
    /// Whether, while it is locked, it is hidden: its ribbon not shown, but
    /// [`HIDDEN_PAINT`] in its place, and no hint of the score it takes
    /// ([`crate::showroom::Unlocks::hint`]).
    pub(crate) hidden: bool,
}

/// The paints the player's car comes in, in order round the showroom's
/// wheel: its own, yellow with black stripes, and white with black, to begin
/// with; then one unlocked at each of 15,000, 20,000 and 30,000 of the best
/// score; and last, hidden, with no hint, the rival's
/// ([`RIVAL_SWAP_CELLS`]), at 50,000.
pub(crate) const CAR_PAINTS: [CarPaint; 6] = [
    CarPaint {
        name: "YELLOW/BLACK",
        colours: None,
        unlock_at: 0,
        hidden: false,
    },
    CarPaint {
        name: "WHITE/BLACK",
        colours: Some(([232, 232, 226], [31, 31, 31])),
        unlock_at: 0,
        hidden: false,
    },
    CarPaint {
        name: "BLUE/WHITE",
        colours: Some(([30, 84, 192], [236, 236, 230])),
        unlock_at: 15_000,
        hidden: false,
    },
    CarPaint {
        name: "RED/WHITE",
        colours: Some(([196, 32, 34], [236, 236, 230])),
        unlock_at: 20_000,
        hidden: false,
    },
    CarPaint {
        name: "GREEN/WHITE",
        colours: Some(([30, 138, 64], [236, 236, 230])),
        unlock_at: 30_000,
        hidden: false,
    },
    CarPaint {
        name: "RIVAL",
        colours: Some(([31, 31, 31], [218, 167, 0])),
        unlock_at: 50_000,
        hidden: true,
    },
];
/// The player's car's own paint, as its atlas has it: its bodywork's yellow
/// and its stripes' black (what its ribbon on the showroom's wheel shows).
pub(crate) const CAR_OWN_COLOURS: ([u8; 3], [u8; 3]) = ([218, 167, 0], [31, 31, 31]);
/// The rival's paint, by its row of [`CAR_PAINTS`]: the player's own turned
/// inside out, black with a yellow stripe. Driven by the player, it turns the
/// rival the player's own way out, yellow with black stripes
/// ([`crate::game::CarRunner::rival_turned`]).
pub(crate) const RIVAL_PAINT: usize = CAR_PAINTS.len() - 1;
const _: () = {
    let (own, rival) = (CAR_OWN_COLOURS, CAR_PAINTS[RIVAL_PAINT].colours);
    let Some((body, stripe)) = rival else {
        panic!("the rival's paint has colours");
    };
    let mut i = 0;
    while i < 3 {
        assert!(body[i] == own.1[i] && stripe[i] == own.0[i]);
        i += 1;
    }
};

impl CarPaint {
    /// Its bodywork's colour and its stripes', sRGB.
    pub(crate) const fn swatch(&self) -> ([u8; 3], [u8; 3]) {
        match self.colours {
            Some(colours) => colours,
            None => CAR_OWN_COLOURS,
        }
    }
}
/// A hidden paint's name while it is locked.
pub(crate) const HIDDEN_PAINT: &str = "...";
/// The cells of the player's car's colour atlas a paint fills, as (column,
/// row) of [`RIVAL_ATLAS_CELL`]-pixel cells: its bodywork's, and its
/// stripes'.
pub(crate) const CAR_PAINT_CELLS: [[u32; 2]; 2] = RIVAL_SWAP_CELLS;
const _: () = assert!(CAR_PAINTS[0].unlock_at == 0 && CAR_PAINTS[0].colours.is_none());
/// A paint not unlocked yet: the car drawn blacked out, every part of it in
/// this colour, with this much clear coat. Black, with none: every light the
/// renderer shades a surface with is in proportion to its colour, so nothing
/// lights it, and it stands as a flat black silhouette.
pub(crate) const SHOWROOM_BLACKED_OUT: ([f32; 4], f32) = ([0.0, 0.0, 0.0, 1.0], 0.0);

// The stages in order, the world moving on at the top of the rise, where the
// camera falls from.
const _: () = assert!(SHOWROOM_RISE[0] + SHOWROOM_RISE[1] == SHOWROOM_FALL[0]);
const _: () = assert!(SHOWROOM_LOOK_UP[0] + SHOWROOM_LOOK_UP[1] < SHOWROOM_FALL[0]);
const _: () = assert!(SHOWROOM_LOOK_DOWN[0] > SHOWROOM_FALL[0]);
const _: () = assert!(SHOWROOM_FALL[0] + SHOWROOM_FALL[1] <= SHOWROOM_IN);
const _: () = assert!(SHOWROOM_IN > 2.0 && SHOWROOM_IN < 3.0);
const _: () = assert!(2.0 * SHOWROOM_FADE < SHOWROOM_IN);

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
// distance fog blends toward it, so it is also the colour the streaming spawn edge
// and the far end of the ground dissolve into, and the renderer makes the sky that
// colour at the horizon and below, so the two meet without a seam.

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
/// night lights are out: they go out in the blend from night into dawn, as the
/// sun comes up.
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
    night: 0.0,
};

/// **Morning**, about 9am: the sun climbing in the east-southeast, off the car's
/// right and a little behind. A warm, golden white light under a clear sky,
/// over a sunny haze.
pub(crate) const MORNING: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 34.0,
        sun_azimuth_deg: 105.0,
        sun_color: [1.0, 0.87, 0.68],
        sun_intensity: 1.15,
        sky_fill: 0.19,
        sky_zenith_color: [0.10, 0.26, 0.55],
        sky_horizon_color: [0.74, 0.70, 0.64],
    },
    body: Body::Sun,
    night: 0.0,
};

/// **Noon**: a high summer sun due south, behind the car, so shadows are short
/// and fall ahead of what casts them. The brightest look of the day, and the
/// least warm, but still a warm, sunny light.
pub(crate) const NOON: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 66.0,
        sun_azimuth_deg: 180.0,
        sun_color: [1.0, 0.91, 0.74],
        sun_intensity: 1.25,
        sky_fill: 0.20,
        sky_zenith_color: [0.08, 0.24, 0.58],
        sky_horizon_color: [0.72, 0.71, 0.66],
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
/// - A **golden** warm white, the warmest of the day's three looks, on its way to
///   dusk's orange: a near-white sun read as bland.
/// - Intensity over `1.0`, so the road and the car's upper surfaces sit near the
///   top of the tonemap's shoulder and the scene reads bright.
/// - **Sky fill 0.19** against that sun leaves a face the sun misses at ~16% of a
///   lit one: a deep but not black shadow side, as in open sunlight, firm enough
///   that the day has some contrast.
/// - The horizon is a warm, sunny haze. The chase camera sees only a sliver of sky
///   just above the horizon, so this is most of the sky it sees, and the fog
///   fades the distance into it.
pub(crate) const AFTERNOON: Look = Look {
    sky: SunSky {
        sun_elevation_deg: 32.0,
        sun_azimuth_deg: 284.0,
        sun_color: [1.0, 0.84, 0.62],
        sun_intensity: 1.2,
        sky_fill: 0.19,
        sky_zenith_color: [0.11, 0.27, 0.56],
        sky_horizon_color: [0.76, 0.70, 0.60],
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
// Weather
// ---------------------------------------------------------------------------
//
// The Pacific Northwest: as often cloudy or raining as not ([`crate::weather`]).
// Every length is driving time.

/// How long a clear spell lasts, at least and at most: five to seven minutes.
/// Every run begins with one.
pub(crate) const CLEAR_SECONDS: (f32, f32) = (300.0, 420.0);
/// How long a cloudy spell lasts: one to five minutes.
pub(crate) const CLOUDY_SECONDS: (f32, f32) = (60.0, 300.0);
/// How long rain lasts: two to three minutes.
pub(crate) const RAIN_SECONDS: (f32, f32) = (120.0, 180.0);
/// The chance a cloudy spell turns to rain rather than clearing.
pub(crate) const RAIN_CHANCE: f32 = 0.6;
/// How long clouds take to roll in, or to clear.
pub(crate) const CLOUD_ROLL_SECONDS: f32 = 40.0;
/// How long rain takes to build, or to ease off.
pub(crate) const RAIN_BUILD_SECONDS: f32 = 20.0;
/// How long the road takes to soak in rain, and to dry after it.
pub(crate) const ROAD_WETS_SECONDS: f32 = 15.0;
pub(crate) const ROAD_DRIES_SECONDS: f32 = 60.0;
/// How long the weather takes to clear to fine as a run begins, from whatever
/// it was: quickly, but not at a stroke.
pub(crate) const RUN_CLEARS_SECONDS: f32 = 8.0;

/// Under full cloud: the sky's horizon and zenith, as shares of the clear
/// horizon's brightness (an overcast sky is nearly as bright overhead as
/// along the horizon); the sun's light left through the cloud; and the sky's
/// fill, times the clear sky's (the cloud lights the scene evenly).
pub(crate) const OVERCAST_HORIZON: f32 = 0.8;
pub(crate) const OVERCAST_ZENITH: f32 = 0.68;
pub(crate) const OVERCAST_SUN: f32 = 0.15;
pub(crate) const OVERCAST_FILL: f32 = 1.4;
/// In full rain, on top of the cloud: how much darker the sky is, the sun's
/// light and the sky's fill left, and how far the night lights come on (cars'
/// headlights, lamps and windows on a dark wet day).
pub(crate) const RAIN_DARKEN: f32 = 0.45;
pub(crate) const RAIN_SUN: f32 = 0.5;
pub(crate) const RAIN_FILL: f32 = 0.8;
pub(crate) const RAIN_LIGHTS: f32 = 0.5;
/// How far one sees, as a share of the draw distance, under full cloud and in
/// full rain (on top of the cloud's): the distance fog draws in.
pub(crate) const OVERCAST_VISIBILITY: f32 = 0.8;
pub(crate) const RAIN_VISIBILITY: f32 = 0.6;

/// How long lightning waits between strikes, in hard rain at night, at least
/// and at most; how far either side of where the camera looks it strikes, in
/// degrees; and how high above the horizon its bolts reach, in degrees.
pub(crate) const LIGHTNING_EVERY: (f32, f32) = (5.0, 16.0);
pub(crate) const LIGHTNING_SPREAD_DEG: f32 = 25.0;
pub(crate) const LIGHTNING_HEIGHT_DEG: (f32, f32) = (10.0, 24.0);
/// A strike's flicker: its brightness (`0` to `1`) at each time (seconds)
/// since it struck, straight between them, and over at the last.
pub(crate) const LIGHTNING_FLICKER: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.02, 1.0),
    (0.08, 0.3),
    (0.13, 0.95),
    (0.2, 0.25),
    (0.28, 0.6),
    (0.75, 0.0),
];
/// A bolt's light at its brightest (linear RGB, glowing white-blue), and how
/// much a flash at its brightest adds to the sky's colour (its horizon; four
/// fifths of it overhead) and to the sky's fill.
pub(crate) const LIGHTNING_LIGHT: [f32; 3] = [5.0, 5.3, 7.0];
pub(crate) const LIGHTNING_FLASH_SKY: [f32; 3] = [0.30, 0.33, 0.45];
pub(crate) const LIGHTNING_FLASH_FILL: f32 = 0.3;

/// On a soaked road the car slides: where it goes lags where it points. The
/// lag's time constant at [`SPEED_MAX`] (growing with the square of the
/// speed, so barely anything slowly and twice this boosted hard, up to
/// [`WET_SLIDE_MAX_SECONDS`]), scaled down as the road is less wet.
pub(crate) const WET_SLIDE_SECONDS: f32 = 0.7;
pub(crate) const WET_SLIDE_MAX_SECONDS: f32 = 1.4;
/// How far the tail swings out with a slide, at its most: the share of the
/// slide's catching up that turns the car further instead (below `1`, so it
/// always settles), reached between the speeds of [`WET_SWING_SPEEDS`]
/// (none below the first, all of it past the second).
pub(crate) const WET_SWING: f32 = 0.7;
pub(crate) const WET_SWING_SPEEDS: (f32, f32) = (18.0, 70.0);
/// How much of the tyres' grip ([`GRIP`]) the front wheels lose on a soaked
/// road, so the steering is less sharp at speed.
pub(crate) const WET_LOCK_LOSS: f32 = 0.3;
/// Puddles on a wet road: how far apart along it, at least and at most, and
/// the slide each gives the car at [`SPEED_MAX`] on a soaked road, at least
/// and at most, in degrees (growing with the square of the speed, up to
/// [`PUDDLE_KICK_MAX_DEG`]), either way.
pub(crate) const PUDDLE_EVERY: (f32, f32) = (25.0, 70.0);
pub(crate) const PUDDLE_KICK_DEG: (f32, f32) = (0.5, 1.8);
pub(crate) const PUDDLE_KICK_MAX_DEG: f32 = 3.0;

/// The rain's drops in full rain: how many fall a second; how long each lives
/// and how fast it falls, at least and at most; how wide its streak is and how
/// many seconds of its fall the streak spans; and where they fall: in a ball
/// this wide, centred this far ahead of the camera and this high above it.
pub(crate) const RAIN_DROPS: f32 = 7000.0;
pub(crate) const RAIN_DROP_LIFETIME: [f32; 2] = [0.9, 1.3];
pub(crate) const RAIN_DROP_SPEED: [f32; 2] = [20.0, 26.0];
pub(crate) const RAIN_DROP_WIDTH: f32 = 0.03;
pub(crate) const RAIN_STRETCH: f32 = 0.045;
/// How far the drops lean back toward the camera as they fall, for their
/// fall straight down, at the car's speed as a share of the run's: standing
/// still (`0`: crashed, say), cruising (`1`) and accelerating flat out
/// ([`BOOST_MAX`]), straight between them. The car drives into the rain, so
/// the faster it goes, the more the rain comes at it.
pub(crate) const RAIN_SLANTS: [(f32, f32); 3] = [(0.0, 0.2), (1.0, 0.45), (BOOST_MAX, 0.9)];
pub(crate) const RAIN_RADIUS: f32 = 22.0;
pub(crate) const RAIN_AHEAD: f32 = 16.0;
pub(crate) const RAIN_ABOVE: f32 = 6.0;
/// How bright the drops are, times the sky's horizon (and never less than
/// [`RAIN_LEAST_LIGHT`] of it, so they still show at night), and how much
/// they cover.
pub(crate) const RAIN_LIGHT: f32 = 1.35;
pub(crate) const RAIN_LEAST_LIGHT: f32 = 0.06;
pub(crate) const RAIN_ALPHA: f32 = 0.32;
/// The spray off each rear tyre on a soaked road at [`SPEED_MAX`]: how many
/// puffs a second; how long each lives, how fast it leaves and how much of
/// the car's speed it keeps; how big it is as it leaves and as it fades; its
/// height off the road; and how much of the rain's cover it starts with.
pub(crate) const SPRAY_RATE: f32 = 70.0;
pub(crate) const SPRAY_LIFETIME: [f32; 2] = [0.35, 0.7];
pub(crate) const SPRAY_SPEED: [f32; 2] = [1.5, 4.0];
pub(crate) const SPRAY_INHERIT: f32 = 0.55;
pub(crate) const SPRAY_SIZE: [f32; 2] = [0.35, 1.7];
pub(crate) const SPRAY_HEIGHT: f32 = 0.15;
pub(crate) const SPRAY_ALPHA: f32 = 1.4;
/// How a soaked road looks: how much darker it is, and its clear coat (the
/// water on it mirrors the sky).
pub(crate) const WET_ROAD_DARKEN: f32 = 0.35;
pub(crate) const WET_ROAD_COAT: f32 = 0.6;

/// How long the rainbow stands after rain (fading in and out over
/// [`RAINBOW_FADE_SECONDS`] more), and how high its top stands above the
/// horizon, at least and at most, in degrees: a little rainbow along the
/// horizon.
pub(crate) const RAINBOW_SECONDS: f32 = 75.0;
pub(crate) const RAINBOW_FADE_SECONDS: f32 = 10.0;
pub(crate) const RAINBOW_TOP_DEG: (f32, f32) = (2.5, 3.5);

// ---------------------------------------------------------------------------
// Cops
// ---------------------------------------------------------------------------
//
// Police cars cruise in the traffic and chase the player once it is in front of
// one, inside its sight ([`crate::cops`]). How many there are and how often they
// come are the `--cops` and `--cop-every` flags; these are their defaults.

/// The most cops on the road at once, unless `--cops` says otherwise: one.
pub(crate) const COPS_MOST: u32 = 1;

/// The seconds between one cop and the next, on average, unless `--cop-every`
/// says otherwise: a minute.
pub(crate) const COP_EVERY: f32 = 60.0;

/// How far each gap between cops is from [`COP_EVERY`] (or `--cop-every`), as
/// a share of it either way, picked per cop: so one comes every 30 to 90
/// seconds by default, not like clockwork.
pub(crate) const COP_EVERY_JITTER: f32 = 0.5;

/// The police car's index in [`TRAFFIC_CAR_ASSETS`]. It is never picked for
/// random traffic: every police car on the road is a cop.
pub(crate) const POLICE_CAR: usize = 2;

/// The share of the run's speed a cop cruises at until it sees the player:
/// steady, at the slow end of the traffic's ([`TRAFFIC_SHARE_MIN`] to
/// [`TRAFFIC_SHARE_MAX`]), so the traffic passes it, and the player comes up
/// on it within about 20 seconds of it coming in at the streaming edge.
pub(crate) const COP_SHARE: f32 = 0.45;

/// How far ahead a cop sees, from its nose, in world units.
pub(crate) const COP_SIGHT_RANGE: f32 = 40.0;

/// Half the angle of a cop's cone of sight, in degrees: anything nearer the
/// line straight ahead of it than this (any part of the player's car, across
/// the road) is seen...
pub(crate) const COP_SIGHT_HALF_ANGLE_DEG: f32 = 25.0;

/// ...as far across as the lanes beside its own, and no further: this many
/// lanes either side of its own. A cop keeps to an edge lane, so on a road of
/// three lanes the player can slip past it in the far one, unseen.
pub(crate) const COP_SIGHT_LANES: f32 = 1.0;

/// The bonus for slipping past a cop unseen (once the player is past where
/// it can see), and for making one crash: paid like a near miss
/// ([`NEAR_MISS_POINTS`]), scaled up with the run's speed and doubled while
/// Up is held.
pub(crate) const COP_SNEAK_POINTS: f32 = 200.0;

/// See [`COP_SNEAK_POINTS`].
pub(crate) const COP_CRASH_POINTS: f32 = 200.0;

/// How many wrecked cops can smoke or burn at once: each crash lights its
/// own steam, smoke or flames, as the player's does, from this many sets.
pub(crate) const COP_WRECK_FX: usize = 3;

/// How far a chasing cop on the player's tail swerves toward the car the
/// player has just threaded past (a near miss), in world units: it cannot
/// fit through the gap after the player, and clips the car.
pub(crate) const COP_SQUEEZE: f32 = 0.7;

/// How much further back than it can be seen a chasing cop starts driving
/// round the traffic, in world units, so it is never in a car as it comes
/// into view. Within view it can only steer and brake as hard as a car can:
/// a car it cannot get round, it crashes into.
pub(crate) const COP_PLAN_MARGIN: f32 = 6.0;

/// Seconds a chasing cop takes to come up from right behind the player to
/// its rear quarter, where it runs it off the road. It only comes up while
/// the player is not accelerating and it has an opening ([`COP_OPENING_AHEAD`])...
pub(crate) const COP_RUN_IN_SECONDS: f32 = 1.6;

/// ...and otherwise backs off, all the way, in this many seconds.
pub(crate) const COP_BACK_OFF_SECONDS: f32 = 0.8;

/// An opening for the cop to come up beside the player: no traffic in the
/// lane it comes up in, from where it is to this far ahead of the player, in
/// world units, which the player would reach while it comes up.
pub(crate) const COP_OPENING_AHEAD: f32 = 25.0;

/// The room an opening leaves across the road between the cop and any car
/// beside the line it comes up on, in world units: the next lane clear, not a
/// gap to squeeze into.
pub(crate) const COP_OPENING_ROOM: f32 = 1.0;

/// Seconds of accelerating that lose a chase...
pub(crate) const COP_ESCAPE_SECONDS: f32 = 10.0;

/// ...which count back down this many times as fast while the player does not
/// accelerate: 8 seconds of it, then 1 of not, leaves 6.
pub(crate) const COP_ESCAPE_DRAIN: f32 = 2.0;

/// How far behind the player the chasing cop keeps while the player stays
/// ahead of it, centre to centre, in world units: a car length and a bit
/// between their bumpers, in view of the chase camera.
pub(crate) const COP_TRAIL_GAP: f32 = 6.5;

/// How much further back each other chasing cop keeps, in line behind the
/// first.
pub(crate) const COP_CONVOY_GAP: f32 = 7.0;

/// Where the cop's nose meets the player's car to run it off the road: this
/// share of the player's half length behind its middle, on its rear quarter.
pub(crate) const COP_PIT_ALONG: f32 = 0.6;

/// How far the cop's side overlaps the player's as it makes contact, in world
/// units: the push.
pub(crate) const COP_PIT_OVERLAP: f32 = 0.2;

/// How quickly a chasing cop closes on where it means to be, in radians a
/// second, along the road and across it: it eases in, with no overshoot.
pub(crate) const COP_RESPONSE: (f32, f32) = (2.6, 3.6);

/// The hardest a chasing cop speeds up or slows down against the player, in
/// world units a second squared: about one g.
pub(crate) const COP_ACCEL: f32 = 10.0;

/// The fastest a chasing cop closes on the player, or drops back, against the
/// player's speed, in world units a second.
pub(crate) const COP_CLOSING_SPEED: f32 = 18.0;

/// How far in front of the chase camera a chasing cop must be, in world
/// units, for it to be seen: the camera shows the road from about 5 in front
/// of it, and a cop's nose reaches about 1.5 ahead of its middle. Further
/// back than that a cop is out of view, and goes straight for its place: it
/// only drives round the traffic where it can be seen doing it.
pub(crate) const COP_SEEN_AHEAD_OF_CAMERA: f32 = 3.0;

/// How far back the player's wake is kept, in world units: further than any
/// chasing cop keeps behind it.
pub(crate) const COP_WAKE: f32 = 150.0;

/// How far ahead a chasing cop looks for traffic in its line, in world units.
pub(crate) const COP_LOOK_AHEAD: f32 = 20.0;

/// The fastest a chasing cop moves across the road, in world units a second:
/// a lane in about half a second, as the player's car changes lanes.
pub(crate) const COP_SIDE_SPEED: f32 = 6.0;

/// The room a chasing cop keeps from traffic, beside and ahead, in world units.
pub(crate) const COP_ROOM: f32 = 0.35;

/// How fast the cop's tap spins the player's car round, in radians a second,
/// turning it toward the cop's side: against the wreck's spin dying away
/// ([`CRASH_SPIN_DECEL`]), it turns about half way round...
pub(crate) const COP_PIT_SPIN: f32 = 6.5;

/// ...and how fast it shoves its back away from the cop, in world units a
/// second.
pub(crate) const COP_PIT_PUSH: f32 = 2.5;

/// The bonus for losing the cops, at the start's speed: paid like a near miss
/// ([`NEAR_MISS_POINTS`]), scaled up with the run's speed and doubled while Up
/// is held.
pub(crate) const COP_ESCAPE_POINTS: f32 = 1000.0;

/// Seconds a chasing cop's roof bar takes to flash red and then blue.
pub(crate) const COP_FLASH_PERIOD: f32 = 0.5;

/// Seconds its white lamp strobes each time the colours change.
pub(crate) const COP_STROBE_SECONDS: f32 = 0.08;

/// Emissive colours of the roof bar's red, blue and white lamps while they are
/// lit, day or night: bright enough to read as lights in sunlight.
pub(crate) const COP_BEACON_GLOW: [[f32; 3]; 3] =
    [[6.0, 0.15, 0.1], [0.1, 0.6, 6.0], [5.0, 5.0, 5.0]];

/// At night, the colour each flash throws on the road around the cop (red,
/// then blue)...
pub(crate) const COP_FLASH_COLORS: [[f32; 3]; 2] = [[1.0, 0.08, 0.05], [0.1, 0.3, 1.0]];

/// ...how bright it is...
pub(crate) const COP_FLASH_INTENSITY: f32 = 60.0;

/// ...and how far it reaches, in world units.
pub(crate) const COP_FLASH_RANGE: f32 = 9.0;

// ---------------------------------------------------------------------------
// The rival
// ---------------------------------------------------------------------------

/// The seconds between one rival and the next ([`crate::rival`]), on average,
/// unless `--rival-every` says otherwise: two minutes, give or take
/// [`COP_EVERY_JITTER`] of that, as the cops' gaps are.
pub(crate) const RIVAL_EVERY: f32 = 120.0;

/// The rival's index among the traffic's models, after
/// [`TRAFFIC_CAR_ASSETS`]: the player's car ([`PLAYER_CAR_ASSET`]) with its
/// colours turned inside out ([`RIVAL_SWAP_CELLS`]). It is never picked for
/// random traffic.
pub(crate) const RIVAL_CAR: usize = TRAFFIC_CAR_ASSETS.len();

// ---------------------------------------------------------------------------
// Ambulances
// ---------------------------------------------------------------------------
//
// Now and then an ambulance drives in the traffic, its roof lamps flashing.
// Passed as close as a car would honk at, it hands the player a spare life
// (`CarRunner::lives`), if the player holds none.

/// The committed ambulance model: Quaternius's Ambulance, from the Low Poly
/// Public Transport pack (CC0, public domain), converted from its OBJ with its
/// colours given and its lamps named for the glowing materials
/// ([`GLOW_MATERIALS`]).
pub(crate) const AMBULANCE_ASSET: &str = "ambulance.glb";
/// The ambulance's index among the traffic's models, after the rival's. It is
/// never picked for random traffic.
pub(crate) const AMBULANCE_CAR: usize = RIVAL_CAR + 1;
/// How long the ambulance is fitted to, nose to tail: a van, longer than the
/// cars ([`CAR_LEN`]).
pub(crate) const AMBULANCE_LEN: f32 = 3.4;
/// The seconds of driving between one ambulance and the next, unless
/// `--ambulance-every` says otherwise: five minutes, whatever else is on the
/// road, chases and all, and across runs.
pub(crate) const AMBULANCE_EVERY: f32 = 300.0;

// ---------------------------------------------------------------------------
// Long vehicles
// ---------------------------------------------------------------------------
//
// Buses, a box truck and two rigs with trailers drive in the traffic, slower
// than the rest of it, keeping to the right, never taking an exit.

/// The committed long vehicles, built at their size in world units, their
/// fronts toward +Z, so they are drawn as they are
/// ([`crate::assets::as_built_fit`]), all from Quaternius's Truck (CC0, Poly
/// Pizza): a city bus (its box drawn out long, with a flat front) and a
/// school bus (its cab and box drawn out long), in the colours of his
/// LowPoly Public Transport buses; the truck as it is; and the truck as the
/// tractor of a box trailer on a drawbar and of a long semi-trailer, the
/// trailers built in its colours. All of them are [`LONG_VEHICLE_WIDTH`]
/// wide.
pub(crate) const LONG_VEHICLE_ASSETS: [&str; 5] = [
    "long/bus.glb",
    "long/school_bus.glb",
    "long/box_truck.glb",
    "long/truck_trailer.glb",
    "long/semi.glb",
];
/// How wide every long vehicle is built: about half as wide again as a car,
/// as a lorry is. (The models are built at it; the tests hold them to it.)
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const LONG_VEHICLE_WIDTH: f32 = 1.9;
/// The first long vehicle's index among the traffic's models, after the
/// ambulance's; the rest follow it. `rng::civilian_for_slot` never picks
/// one: a lot's own roll makes its car one ([`LONG_VEHICLE_CHANCE`]).
pub(crate) const FIRST_LONG_VEHICLE: usize = AMBULANCE_CAR + 1;
/// The share of the traffic cars that spawn that are long vehicles, on
/// either carriageway (a cop, the rival or an ambulance that is due aside).
pub(crate) const LONG_VEHICLE_CHANCE: f32 = 0.15;
/// A long vehicle's cruising speed, as a share of the player's, at least and
/// at most: slower than any of the rest of the traffic
/// ([`TRAFFIC_SHARE_MIN`]).
pub(crate) const LONG_VEHICLE_SHARE: (f32, f32) = (0.3, 0.38);

/// The two cells of the player's car's colour atlas whose colours the rival
/// swaps, as (column, row) of [`RIVAL_ATLAS_CELL`]-pixel cells: its
/// bodywork's yellow, and its stripes' black. So the rival is black with a
/// yellow stripe, its windows, trim and wheels as the player's are.
pub(crate) const RIVAL_SWAP_CELLS: [[u32; 2]; 2] = [[0, 28], [2, 28]];

/// The side of one cell of the player's car's colour atlas, in pixels.
pub(crate) const RIVAL_ATLAS_CELL: u32 = 16;

/// The share of the run's speed the rival cruises at until the player gets
/// past it: faster than any of the traffic ([`TRAFFIC_SHARE_MAX`]), so it
/// passes the traffic, and still slower than the player, who comes up on it.
pub(crate) const RIVAL_SHARE: f32 = 0.85;
const _: () = assert!(RIVAL_SHARE > TRAFFIC_SHARE_MAX && RIVAL_SHARE < 1.0);

/// Points for making the rival crash, at the start's speed: scaled up with
/// the run's speed and doubled while Up is held, as a near miss is.
pub(crate) const RIVAL_CRASH_POINTS: f32 = 300.0;

/// Seconds the rival waits on the player's tail, at least, before it comes
/// past for a brake check: at the start of a chase, and after dropping back.
pub(crate) const RIVAL_WAIT_SECONDS: f32 = 1.0;

/// How far ahead of the player the rival cuts in, bumper to bumper, in
/// seconds of their speed: so at any speed a player who reacts in time can
/// brake or move over clear of its brake check, and one who does not drives
/// into it...
pub(crate) const RIVAL_HEADWAY: f32 = 0.25;

/// ...and at least this far, in world units.
pub(crate) const RIVAL_GAP_MIN: f32 = 2.5;

/// How far past where it cuts in the lane it comes past in, and the player's
/// lane, must be clear of traffic for it to come past, in world units.
pub(crate) const RIVAL_OPENING_AHEAD: f32 = 5.0;

/// The rival only begins to come past while the player keeps to its line:
/// moving across the road slower than this, in world units a second.
pub(crate) const RIVAL_STEADY: f32 = 1.0;

/// About how long the rival takes to come past the player, in seconds: the
/// traffic must stay out of its way for this long, as the player comes up on
/// it, for it to begin.
pub(crate) const RIVAL_PASS_SECONDS: f32 = 1.6;

/// Within this across the road of the player's line, and of its place along
/// the road ahead of it ([`RIVAL_HEADWAY`]), the rival in front of the player
/// is lined up with it, in world units.
pub(crate) const RIVAL_LINED_UP: f32 = 0.35;

/// Seconds the rival keeps lined up in front of the player before it brakes,
/// the first time...
pub(crate) const RIVAL_SETTLE_SECONDS: f32 = 0.5;

/// ...and after a brake check, long enough for the player's brakes to have
/// come back ([`BRAKE_UP_SECONDS`]), so a tap still clears the next.
pub(crate) const RIVAL_AGAIN_SECONDS: f32 = 1.25;

/// In a brake check the rival slows to this share of the speed it was
/// doing...
pub(crate) const RIVAL_BRAKE_TO: f32 = 0.7;

/// ...over this many seconds...
pub(crate) const RIVAL_BRAKE_DOWN: f32 = 0.5;

/// ...holds it this long...
pub(crate) const RIVAL_BRAKE_HOLD: f32 = 0.5;

/// ...and lets off over this many, back up to the speed it was doing.
pub(crate) const RIVAL_BRAKE_UP: f32 = 0.5;

/// How quickly the chasing rival closes on where it means to be, in radians a
/// second, along the road and across it: quicker than a cop
/// ([`COP_RESPONSE`]), a sports car driven hard.
pub(crate) const RIVAL_RESPONSE: (f32, f32) = (4.0, 5.5);

/// The hardest the chasing rival speeds up or slows down against the player,
/// in world units a second squared, but for the traffic
/// ([`RIVAL_TRAFFIC_BRAKE`]).
pub(crate) const RIVAL_ACCEL: f32 = 24.0;

/// The fastest the chasing rival closes on the player, or drops back, against
/// the player's speed, in world units a second: faster than a cop
/// ([`COP_CLOSING_SPEED`]).
pub(crate) const RIVAL_CLOSING_SPEED: f32 = 30.0;

/// The fastest the chasing rival moves across the road, in world units a
/// second: a lane in under half a second.
pub(crate) const RIVAL_SIDE_SPEED: f32 = 8.0;

/// The hardest the chasing rival brakes for a car in its way, in world units
/// a second squared: it never drives into one it can see, nor moves over
/// into a line it could not stop short of one in
/// ([`crate::rival::keep`]).
pub(crate) const RIVAL_TRAFFIC_BRAKE: f32 = 10.0;

/// How far ahead the chasing rival looks for traffic in its line, in seconds
/// until it would come up on it: in front of the player, it takes a line
/// clear for this long ([`crate::rival::clear_line`]).
pub(crate) const RIVAL_LOOK_SECONDS: f32 = 1.5;

/// How far ahead the chasing rival looks for the road's rails coming in, in
/// seconds of its speed: it keeps between the nearer of them there and where
/// it is, so it is out of a lane that ends (an exit's, at its gore) by the
/// time it ends, and never runs on past it onto the ramp.
pub(crate) const RIVAL_RAILS_LOOK: f32 = 1.2;

/// How loud the rival's horn is as it stands on its brakes in front of the
/// player.
pub(crate) const RIVAL_HORN_VOLUME: Volume = Volume(-8.0);

// ---------------------------------------------------------------------------
// Clear coat
// ---------------------------------------------------------------------------

/// How strongly a car's paint is clear-coated
/// ([`MaterialParams::clearcoat`](stickshift_render_api::MaterialParams::clearcoat)):
/// it mirrors the sky, most where the body is seen edge-on, so a dark car keeps
/// its shape in the shade, and catches the sun in a glint. Half a coat: a full
/// one washes the colours out to pastels in the shade.
pub(crate) const PAINT_CLEARCOAT: f32 = 0.5;

/// How strongly a traffic car's glass is clear-coated: it mirrors the sky like
/// the paint, so the windows read as glass rather than black holes.
pub(crate) const GLASS_CLEARCOAT: f32 = 0.8;

/// The car materials drawn with a clear coat, by the name the model's author
/// gave them, and how strongly: the traffic's paint (the Quaternius cars'
/// colour materials) and glass (`Windows`); and the player's car's body
/// (`Body`, its own copy of the colour atlas its wheels draw from too, so
/// the body is coated and the tyres are not), its paint, stripes, glass and
/// trim all in one, as a real car's are all under its clear coat (and so
/// the rival's, which is the same car). Lamps, tyres and trim stay matt.
pub(crate) const CLEARCOAT_MATERIALS: [(&str, f32); 6] = [
    ("LightBlue", PAINT_CLEARCOAT),
    ("Blue", PAINT_CLEARCOAT),
    ("White", PAINT_CLEARCOAT),
    ("Yellow", PAINT_CLEARCOAT),
    ("Windows", GLASS_CLEARCOAT),
    ("Body", PAINT_CLEARCOAT),
];

// ---------------------------------------------------------------------------
// Night lights
// ---------------------------------------------------------------------------
//
// Every glow and light below is at its full strength at night and is scaled by
// the look's `night` level, which is 0 in daylight, so the lights come up through
// dusk and go out as dawn comes in.

/// The materials that glow after dark, by the name the model's author gave them
/// (`MeshAsset::material_name`), and what each glows as. The Quaternius cars name
/// their lamps `Headlights` and `TailLights` (the sports car's rear lamp is
/// `BrakeLight`), and the police car its roof bar's blue and white lamps
/// `BlueLights` and `WhiteLights` (its red one shares the tail lights'
/// material, and is told apart by where it is: [`crate::assets::load_model`]).
/// The ambulance's roof lamps are `RedLights` and `WhiteLights`.
/// The City Kit's models have one material each, so their glass is found by
/// its colour instead ([`crate::assets::is_glass`]).
pub(crate) const GLOW_MATERIALS: [(&str, Glow); 6] = [
    ("Headlights", Glow::Headlamp),
    ("TailLights", Glow::TailLight),
    ("BrakeLight", Glow::TailLight),
    ("BlueLights", Glow::Beacon(Beacon::Blue)),
    ("WhiteLights", Glow::Beacon(Beacon::White)),
    ("RedLights", Glow::Beacon(Beacon::Red)),
];

/// Emissive colour of a car's headlamps. Well over `1.0`, so after the tonemap
/// they read as light sources rather than white paint.
pub(crate) const HEADLAMP_GLOW: [f32; 3] = [4.0, 3.7, 3.2];
/// Emissive colour of a car's tail lights.
pub(crate) const TAIL_LIGHT_GLOW: [f32; 3] = [3.0, 0.12, 0.06];
/// Emissive colour of a traffic car's tail lights while it brakes, day or
/// night. A moderate, pure red: the tonemap pales a strong red toward salmon
/// (as the tail lights glow at night), so a moderate one renders a deeper red
/// that reads as brakes against them, and stronger than the lamps' red by day.
pub(crate) const BRAKE_LIGHT_GLOW: [f32; 3] = [2.0, 0.0, 0.0];
/// A brake light's own colour while it is lit (multiplying its texture): a dark
/// red, so its lens reads red in daylight and in shadow rather than the pale
/// lamp lit pink by its glow.
pub(crate) const BRAKE_LIGHT_TINT: [f32; 4] = [0.45, 0.02, 0.02, 1.0];
/// A tail light's lens, where its model colours it per vertex rather than by
/// texture: red, lit or not, as a real one is, so its glow reads red (the
/// sports car's are pale in the model, and its glow would light them pink).
pub(crate) const TAIL_LENS_COLOR: [f32; 3] = [0.3, 0.015, 0.015];
/// Emissive colour of a lit blinker, day or night: amber once tonemapped,
/// clearly yellower than a tail or brake light.
pub(crate) const BLINKER_GLOW: [f32; 3] = [5.0, 0.35, 0.0];
/// A lamp counts as a corner lamp (one a blinker flashes) where it is at least
/// this share of the car's half length from its middle. Lamps nearer the middle
/// (a police car's roof bar) never blink: they flash in a chase instead.
pub(crate) const CORNER_LAMP_SHARE: f32 = 0.75;
/// Emissive colour of a lit building's windows, before its own brightness
/// ([`WINDOW_LIGHT_RANGE`]): warm interior light.
pub(crate) const WINDOW_GLOW: [f32; 3] = [1.6, 1.15, 0.62];
/// Share of buildings, in percent, whose windows stay dark all night.
pub(crate) const DARK_WINDOWS_PERCENT: u64 = 25;
/// How dim and how bright a lit building's windows get, as multiples of
/// [`WINDOW_GLOW`]; each building picks its own from its lot. A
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

/// Brightness of a traffic car's beam: one beam from between its two lamps,
/// standing in for both, so a little brighter than one of the player's.
pub(crate) const TRAFFIC_BEAM_INTENSITY: f32 = 320.0;
/// How far a traffic car's beam reaches. Shorter than the player's, which keeps
/// the frame inside the renderer's light budget: a beam that can reach the camera
/// covers the whole screen and costs as much as dozens of small ones, and with
/// this reach only oncoming cars right by the camera do.
pub(crate) const TRAFFIC_BEAM_RANGE: f32 = 24.0;
/// Half angle, in degrees, of a traffic beam's full-strength core: a little wider
/// than one of the player's, since it stands in for two lamps side by side.
pub(crate) const TRAFFIC_BEAM_INNER_DEG: f32 = 14.0;
/// Half angle, in degrees, past which a traffic beam is gone.
pub(crate) const TRAFFIC_BEAM_OUTER_DEG: f32 = 28.0;
/// The player's brake lights' glow on the road behind the car after dark: its
/// colour (a deep red)...
pub(crate) const BRAKE_CAST_COLOR: [f32; 3] = [1.0, 0.04, 0.02];
/// ...its brightness at full night...
pub(crate) const BRAKE_CAST_INTENSITY: f32 = 60.0;
/// ...how far it reaches...
pub(crate) const BRAKE_CAST_RANGE: f32 = 7.0;
/// ...and its cone's half angles, in degrees: a wide wash, angled this far down
/// from level ([`BRAKE_CAST_PITCH_DEG`]).
pub(crate) const BRAKE_CAST_CONE_DEG: (f32, f32) = (35.0, 65.0);
/// How far below level the brake lights' glow is aimed, in degrees.
pub(crate) const BRAKE_CAST_PITCH_DEG: f32 = 25.0;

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
/// ...and gone by here, short of the streaming edge ([`SPAWN_AHEAD`]). So a light
/// that streams in starts out unlit and comes up gradually as it approaches,
/// instead of switching on at full strength in view. Out here the fog is most of
/// the way to opaque at road level, so the change itself is never seen.
pub(crate) const NIGHT_LIGHT_FADE_END: f32 = 150.0;
const _: () = assert!(NIGHT_LIGHT_FADE_START < NIGHT_LIGHT_FADE_END);
const _: () = assert!(NIGHT_LIGHT_FADE_END < SPAWN_AHEAD);

// ---------------------------------------------------------------------------
// Audio mix
// ---------------------------------------------------------------------------
//
// Levels are in **decibels relative to each file's own recorded level**
// (`stickshift_core::Volume`), which is why none is above zero: every committed WAV
// is mastered close to full scale, and the mix is built by trimming down from
// there rather than by pushing anything up. The engine knows nothing about which
// sound is which — it takes a handle and a level — so the whole mixing policy is
// these numbers. Every sound file is peak-normalised as it is committed, so a
// level here is how far under full scale it plays.

/// Master level everything is mixed through.
///
/// A little headroom: the beds and a crash land on top of each other at the
/// exact moment a run ends, and two near-full-scale sources summing is precisely
/// when a mix clips. Trimming the master (rather than each source) keeps the
/// relative balance below intact.
pub(crate) const MASTER_VOLUME: Volume = Volume(-3.0);

/// The looping music, well **under** the crashes.
///
/// ~11 dB below [`CRASH_LOW_VOLUME`] — enough that the effect cuts through a busy
/// loop instead of fighting it, and that the music reads as a bed rather than the
/// thing you are listening to. The raw file is mastered hot (it is a finished
/// track, not a game asset), so this is a big trim by design.
pub(crate) const MUSIC_VOLUME: Volume = Volume(-14.0);

/// A low crash — with the high one, the loudest things in the mix. A crash is
/// the only *audible* signal that a run just ended, so it lands clearly over
/// the music; still trimmed a touch so that it plus the beds stay inside the
/// master's headroom.
pub(crate) const CRASH_LOW_VOLUME: Volume = Volume(-3.0);
/// A medium or high crash: untrimmed. Its file spreads its energy over a longer
/// pile-up than the low one's single crunch, so at full scale it still lands
/// only a little louder.
pub(crate) const CRASH_HIGH_VOLUME: Volume = Volume(0.0);
/// A bump: clearly heard, well under a crash.
pub(crate) const BUMP_VOLUME: Volume = Volume(-9.0);
/// The traffic ambience: noticeable, but about 11 dB under the music (its file
/// is a few dB quieter on average than the music's for the same peak).
pub(crate) const TRAFFIC_VOLUME: Volume = Volume(-22.0);
/// The engine hum: soft, but noticeable, about as far under the music as the
/// traffic.
pub(crate) const ENGINE_HUM_VOLUME: Volume = Volume(-24.0);
/// The engine roar while Up is held: clearly over the hum, nearly as loud as
/// the music.
pub(crate) const ENGINE_ROAR_VOLUME: Volume = Volume(-16.0);
/// Seconds the roar takes to come up when Up is pressed, and to die away when
/// it is let go.
pub(crate) const ENGINE_ROAR_FADE: (f32, f32) = (0.25, 0.6);
/// Seconds the engine takes to die away in a crash.
pub(crate) const ENGINE_STOP_FADE: f32 = 0.4;
/// A tyre chirp as Up is pressed: a little over the music.
pub(crate) const CHIRP_VOLUME: Volume = Volume(-14.0);
/// A tyre skid as the marks begin: a little over the music.
pub(crate) const SKID_VOLUME: Volume = Volume(-16.0);
/// The brakes' screech: a tyre skid, looped for as long as Down is held, a
/// little over the music...
pub(crate) const BRAKE_SCREECH_VOLUME: Volume = Volume(-14.0);
/// ...dying away over this many seconds once it is let go.
pub(crate) const BRAKE_SCREECH_FADE: f32 = 0.12;
/// The camera running into the car: the low crash's crunch, a little quieter.
pub(crate) const CAMERA_RAM_VOLUME: Volume = Volume(-6.0);
/// A traffic car's horn: about level with the music, under a crash.
pub(crate) const HORN_VOLUME: Volume = Volume(-16.0);
/// A chasing cop's siren, while it trails the player: under the music...
pub(crate) const SIREN_FAR_VOLUME: Volume = Volume(-24.0);
/// ...rising to over it as the cop comes up to run the player off the road.
pub(crate) const SIREN_NEAR_VOLUME: Volume = Volume(-13.0);
/// Seconds the siren takes to die away once the cops give up.
pub(crate) const SIREN_FADE: f32 = 1.2;

// The title's sound (see `title.rs`). It opens silent: the freeway's traffic
// comes up out of nothing, by the time the engine's logo is gone, to stand
// alone, not loud but plainly heard. At the start key the car's engine comes
// in from far off, louder and higher and louder, its crescendo topping out
// over the music's level as the car goes by the drone with a whoosh, while the
// traffic sinks to its level under the music. As the player takes the car the
// crescendo drops away and the music cuts in.

/// The traffic on the title: the freeway's sound on its own, about 3 dB under
/// where the music plays (and 8 dB over where the traffic sits under it).
pub(crate) const TITLE_TRAFFIC_VOLUME: Volume = Volume(-14.0);
/// The car's engine as it sets off to drive in from the title, far off: its
/// hum and its roar, each faint.
pub(crate) const ENGINE_FAR_VOLUME: (Volume, Volume) = (Volume(-40.0), Volume(-44.0));
/// ...coming up, in the second it takes, to its crescendo: the hum over its
/// cruising level and the roar about 8 dB over the music...
pub(crate) const ENGINE_CRESCENDO_VOLUME: (Volume, Volume) = (Volume(-16.0), Volume(-7.0));
/// ...its note rising all the while, from this playback rate to this.
pub(crate) const ENGINE_CRESCENDO_RATE: (f64, f64) = (0.7, 1.35);
/// Seconds the crescendo takes to drop away as the player takes the car: the
/// roar gone, the hum and its note back to cruising.
pub(crate) const ENGINE_DROP: f32 = 0.3;
/// The car going by the drone: its whoosh, about as loud as the crescendo...
pub(crate) const PASS_BY_VOLUME: Volume = Volume(-8.0);
/// ...begun this many seconds before the car reaches the drone: how far into
/// the sound its loudest moment is.
pub(crate) const PASS_BY_LEAD: f32 = 0.6;

// The title's mix, checked at compile time: its traffic plainly over where it
// sits under the music, the crescendo topping out over the music, its note
// rising from under the engine's own to over it, and the whoosh peaking inside
// the drive-in.
const _: () = assert!(TITLE_TRAFFIC_VOLUME.0 > TRAFFIC_VOLUME.0 + 5.0);
const _: () = assert!(ENGINE_CRESCENDO_VOLUME.1 .0 > MUSIC_VOLUME.0);
const _: () = assert!(ENGINE_FAR_VOLUME.1 .0 < ENGINE_CRESCENDO_VOLUME.1 .0 - 30.0);
const _: () = assert!(ENGINE_CRESCENDO_RATE.0 < 1.0 && ENGINE_CRESCENDO_RATE.1 > 1.0);
const _: () = assert!(PASS_BY_LEAD < TITLE_DRIVE_IN);

// The showroom's sound. The freeway's fades away as the camera rises off it;
// at the top, the showroom's music and the car's engine, idling, come in as
// it comes down to the car, and go again as it rises on the way back.

/// The showroom's music ([`SHOWROOM_MUSIC_ASSET`]): a little under where the
/// driving music plays (its file is about 3 dB quieter on average than the
/// driving music's, so it lands about 1.5 dB under it).
pub(crate) const SHOWROOM_MUSIC_VOLUME: Volume = Volume(-13.0);
/// The car's engine idling in the showroom: the engine's hum
/// ([`ENGINE_HUM_ASSET`]), soft, about 14 dB under the showroom's music...
pub(crate) const SHOWROOM_IDLE_VOLUME: Volume = Volume(-27.0);
/// ...played this much slower than it cruises, its note lower, as an engine
/// idles.
pub(crate) const SHOWROOM_IDLE_RATE: f64 = 0.65;

const _: () = assert!(SHOWROOM_IDLE_VOLUME.0 < SHOWROOM_MUSIC_VOLUME.0 - 10.0);
const _: () = assert!(SHOWROOM_MUSIC_VOLUME.0 <= MUSIC_VOLUME.0 + 1.0);
const _: () =
    assert!(SHOWROOM_IDLE_RATE < 1.0 && SHOWROOM_IDLE_RATE > ENGINE_CRESCENDO_RATE.0 - 0.1);
