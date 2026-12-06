// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! `offramp` — Stick Shift Engine's first title: a playable endless runner, and the
//! host for the headless smoke oracle.
//!
//! This binary is the *only* place game-specific code lives: it implements
//! [`stickshift_core::Game`] and is driven by the engine loop through the
//! [`EngineCtx`](stickshift_core::EngineCtx) seam. The engine crates never see any of
//! the car / road / lane / obstacle / score concepts modelled here — they are
//! composed entirely from the engine-generic ECS, physics, and scene-streaming
//! primitives. See `docs/ARCHITECTURE.md` for a guided walkthrough of how this
//! is built, and the engine's `docs/GETTING_STARTED.md` for writing a new title
//! on top of the same engine crates.
//!
//! # The game
//!
//! The player's car drives itself forward along the streaming axis (`-Z`),
//! accelerating over the run, and the arrow keys steer it across the road's
//! three lanes (a kinematic bicycle model in game code: the transform is set
//! directly, and the physics solver never drives the car). The road, traffic,
//! and roadside
//! scenery are produced by [`Scene::stream`](stickshift_scene::Scene::stream) with the
//! car as the focus, so the world scrolls endlessly and content behind the player
//! despawns. Traffic streams in ahead in deterministic (seeded) lanes and drives
//! on at speeds of its own, slower than the player, changing lanes as it goes;
//! driving into it ends the run, or early on, for a glancing hit, only slows it.
//! Buses and trucks among it drive slower still, keeping to the right, and never
//! take an exit.
//! The score counts the run's speed, double while Up is held, and threading
//! between two obstacles side by side pays a near-miss bonus.
//!
//! Police cars cruise in the traffic, one every minute or so, each in an edge
//! lane, seeing its own lane and the next. A cop the player passes in its
//! sight gives chase (in the far lane of three the player can slip past,
//! unseen, for a bonus). Off Up, with an opening beside the player, it comes
//! up and runs the player off the road; holding Up keeps it back, and ten
//! seconds of Up (or an exit) loses it, for a bonus. A chasing
//! cop that cannot get round a car crashes into it (and one on the player's
//! tail through a near miss cannot fit), for a bonus. `--cops <N>` sets the
//! most at once (`0` for none), and `--cop-every <SECONDS>` how often one
//! comes. `--chase` begins every run with one on the player's tail. While cops
//! give chase, a yellow POLICE PURSUIT sign stands in the HUD's top-right corner,
//! its beacons flashing.
//!
//! Every two minutes or so, when no cop is about, the rival comes: the
//! player's own car, black with a yellow stripe (yellow with black, if the
//! player drives its black), faster than the traffic. Once the player gets
//! past it, it chases it, a better driver than a cop, braking for the
//! traffic rather than hitting it, and when the moment is right it comes
//! past, cuts in front and brake-checks it, again and again: a tap of the
//! brakes or a move into another lane gets the player clear, driving into it
//! ends the run. It never gives up: only making it crash, or taking an exit
//! (which it follows the player into, hitting the barrels), ends its chase,
//! for a bonus. A black ROAD RAGE sign stands in the HUD's corner while it
//! chases. `--rival-every <SECONDS>` sets how often it comes, and `--road-rage`
//! begins every run with it on the player's tail.
//!
//! A spare life saves a run from its crash: the crash plays out, and then the
//! car is back on the road where it came to rest, flickering, the traffic
//! passing through it for a few seconds. A round blue sign with a white cross stands
//! beside the score while the player holds one. An ambulance comes every five
//! minutes of driving (`--ambulance-every <SECONDS>`), its roof lamps flashing,
//! and keeps to the road, never taking an exit:
//! pass it as close as a car would honk at and it hands over a spare life, if
//! the player holds none. `--extra-life` begins every run holding one.
//!
//! The day moves as you drive: six times of day (dawn, morning, noon, afternoon,
//! dusk, night), a minute of each and then a blend into the next, from the
//! afternoon on. After dark the headlights, streetlights and windows come on.
//! `--time-of-day <PHASE>` holds one of them instead.
//!
//! So does the weather: five to seven minutes clear (every run begins clear),
//! then one to five cloudy, then two to three of rain, more often than not, or
//! clear again; after rain, clear, with a little rainbow along the horizon if
//! the sun is out. Rain wets the road, and on a wet road the car slides, the
//! more the faster it goes; at night lightning flashes in the distance.
//! `--weather <WEATHER>` begins every run in one instead.
//!
//! The run starts on the elevated freeway, level 2. Interchanges cross it with
//! roads on the ground, level 1, and their ramps take the car down to them (and
//! from the ground, up to roads above). `--level 1` begins on the ground instead,
//! on a two-way road, or a one-way one with `--one-way`; `--level 2 --two-way`
//! begins on a two-way freeway. `--ramp <RAMP>` begins a few seconds short of an
//! exit of one kind instead, in its lane, named `ROAD-SIDE-DESTINATION`: the
//! road it leaves (`2`, `2w`, `1` or `1w`, `w` for two-way), the side its ramp
//! is on, and the road it leads to (`oneway` or `twoway`), as
//! `2-right-oneway`. `--descent` begins a few seconds short of where the
//! freeway, down to two lanes, comes down to the ground; `--ascent`, of where
//! a road on the ground splits, its right lane leaving and the rest rising.
//! `--speed <1-5>` begins each run faster: 1 is the usual 14, 5 the top speed.
//! Each launch lays a road of its own, and prints its seed; `--seed <SEED>`
//! drives that road again. `--record [FILE]` records the run to an H.264 movie
//! for diagnosis (`--record-res 480p` or `720p`, the default); without a file,
//! to `recordings/offramp-<time>.mp4`. The movie is finished when the window
//! closes, and where it went is printed. `--device <DEVICE>` runs in a window
//! the size and shape of an iPhone's or an iPad mini's screen
//! (`--list-devices` lists them: the iPhone 13 on, the iPad mini from 2021 on),
//! upright unless `--landscape`, its safe area given to the HUD.
//!
//! The engine's Graphics menu starts and stops a diagnostics capture
//! (Ctrl-Cmd-D) and marks the moment something goes wrong in one
//! (Ctrl-Cmd-M): footage, a log of every frame (the engine's figures, then the
//! run's state, the car's place in the world and on the road, the score, the
//! chases and the time of day) and a summary, in
//! `diagnostics/offramp-<time>/`. `--diagnostics` starts one at launch.
//!
//! # In a web page
//!
//! Built for `wasm32-unknown-unknown` (`scripts/web.sh`), the game runs in a
//! web page on WebGPU through the engine's browser host, `stickshift-web`. The
//! page fetches the files the game loads first; the page's address carries the
//! flags (`?road-rage&seed=42`); the save is kept in its `localStorage`; and
//! the main menu has no QUIT. Everything else, the smoke, sparks, flames and
//! rain included, draws as it does in the window.
//!
//! # Controls
//!
//! - **Left** — steer left, for as long as it is held.
//! - **Right** — steer right, for as long as it is held.
//! - **Up** — accelerate, for as long as it is held: up to twice the run's
//!   speed after a second, back down over half a second once let go. With a
//!   cop chasing, it keeps the cop from coming up to run the car off the road,
//!   and ten seconds of it loses the cop.
//! - **Down** — brake, the brake lights on: slowing at a rate that would halve
//!   the speed in half a second, back up over a second once let go. Held any
//!   longer than 0.3 s, the chase camera (which does not brake) runs into the
//!   car, its lens cracks, and the run is over; braking again before the speed
//!   is back leaves less time before it does.
//! - **Space** — press the highlighted button of the main menu (DRIVE: the car
//!   drives in, and a second later it is yours) or the pause menu, skip the
//!   rest of a crash, and replay after one. **Up** and **Down** move between a
//!   menu's buttons, and the mouse clicks them.
//!   It is ignored mid-run, so a stray press cannot throw away a good score.
//! - **Escape** — pause the run, and resume it (the pause button, top right,
//!   does too). Quit with Cmd-Q or the window's close button, or from the
//!   pause menu back to the main menu.
//! - **Touch** — a tap does what a click does. On the road, the touch
//!   controls ([`controls`]) at the foot of the screen, under the car: a
//!   steering wheel in the bottom-right corner, turned by a finger dragged
//!   across it (right turns it right, and a little turn steers a little), and
//!   the brake and gas pedals in the bottom-left, the brake the wider, held by
//!   a finger on them, never both at once. Each finger is its own, so one
//!   thumb steers while the other works the pedals; the mouse, held down on
//!   them, does too. They are drawn moving, the wheel turning and the pedals
//!   going down with the arrow keys as well.
//! - **Graphics menu** (menu bar) — shadows, shadow distance, draw distance,
//!   resolution, full screen. The engine's windowed entry provides it and saves
//!   the choices for the next launch; the demo adds no code for it.
//!
//! # Module map
//!
//! - [`config`] — every tuning constant, grouped by area (lanes/speed/camera,
//!   car fit, asset paths, buildings, guardrail, terrain, the far city, HUD,
//!   time of day, night lights, audio mix).
//! - [`rng`] — the seeded lane-obstacle PRNG and the independent per-slot
//!   scenery hash.
//! - [`asset_root`] — where `assets/` lives at runtime (`$OFFRAMP_ASSETS`, an
//!   installed `share/offramp/assets`, or the source checkout), resolved once.
//! - [`files`] — the game's files read by path (from disk, or in a web page
//!   from the files it fetched), a glTF imported from its bytes, and the
//!   load-once cache every model goes through.
//! - `web` (in a web page only) — the web build's entry: fetches the files,
//!   reads the flags from the page's address, and starts the game in its
//!   canvas.
//! - [`assets`] — glTF import through `stickshift-assets`, fit transforms, which
//!   parts glow after dark, and the vertex-layout helpers.
//! - [`scenery`] — procedural geometry (guardrails, streetlights, hill terrain)
//!   built once and streamed/positioned by transform.
//! - [`city`] — where each slot's roadside buildings stand, and the far city
//!   band that draws them before they stream in, so none ever pops into view.
//! - [`components`] — the game-side ECS components and the model-placement enum.
//! - [`daytime`] — the time of day: the six looks and the driving-time clock that
//!   blends between them.
//! - [`road`] — the road's centreline: straights and curves that ease in and
//!   out, laid ahead from the seed as the session goes, growing sharper over
//!   its first ten minutes of driving; its interchanges, and the ramp it takes.
//! - [`lanes`] — the lane plan through interchanges: the ramps' shape, which
//!   lanes are open, the deck's edges, the guardrails and the faces that stop
//!   a car, and taking an exit.
//! - [`game`] — [`game::CarRunner`], the [`stickshift_core::Game`] implementation:
//!   steering input, scoring, streaming, collision.
//! - [`cops`] — the cops' rules: when one is due, what it sees, a chase's
//!   counts, where each chasing cop means to be, and the roof bar's flash.
//! - [`rival`] — the rival's rules: when it is due, a chase's moves (on the
//!   tail, coming past, in front, braking), its openings and its brake check.
//! - [`crack`] — the chase camera's cracked lens, braked too long: the cracks
//!   drawn once into an image and laid over the screen from where the car is.
//! - [`crash`] — crashes: how hard a hit is, and the cars in a crash as boxes
//!   with mass, spin, tyres and tilt, thrown about harder the harder the hit,
//!   played out until they come to rest.
//! - [`traffic`] — traffic that drives: each car's speed, following, lane
//!   changes, blinkers and brake lights, and the rule that it never moves into
//!   the player.
//! - [`vehicle`] — the car in motion: a kinematic bicycle model in the road's
//!   frame, the guardrails, and the footprints the crash test compares.
//! - [`title`] — the title a session opens on: the engine's logo, the game's
//!   sign, the freeway from a drone beside it, and the car driving in.
//! - [`showroom`] — CARS: the camera up into the sky from the drone,
//!   down to the car turning on a road of its own with no traffic, and back.
//! - [`wheel`] — a menu as a wheel: its items round a drum turning through a
//!   band, turned by the keys and dragged by the mouse (the main menu, and the
//!   showroom's types of car).
//! - [`controls`] — the touch controls: on the road, a steering wheel and
//!   the brake and gas pedals at the foot of the screen, under the car, the
//!   fingers on them and how they are drawn moving.
//! - [`hud`] — the title screen, the live score and the game-over screen,
//!   drawn as freeway signs through the engine's 2D overlay seam.
//! - [`signs`] — the sign kit the HUD is built from: rounded plates, key caps
//!   and arrows as signed-distance fields generated at startup, and their
//!   night glow.
//! - [`lighting`] — the night lights each frame adds: headlights and
//!   streetlights.
//! - [`render`] — the render pass: how a frame is drawn from that state through
//!   the engine's render seam.
//!
//! # The smoke oracle
//!
//! Without a window the binary runs the `--smoke` oracle: it boots the
//! [`Game`](stickshift_core::Game) via the engine's headless driver, runs 120 frames
//! offscreen against a
//! `NullRenderer` with **no GPU / Metal device**, and exits 0. After the start
//! tap, headless input is empty, so the car runs straight down the middle lane:
//! a deterministic run valid on headless CI (the engine's `docs/INTEGRATION.md` §1).

#![deny(missing_docs)]
// This is a binary: cargo always documents its private items, so the module
// map's links to the private `mod`s above resolve. Cargo allows this lint for bin
// targets by default, but CI's explicit `-D rustdoc::private_intra_doc_links`
// (meant for the library crates) re-denies it and fails `cargo doc`.
#![allow(rustdoc::private_intra_doc_links)]
// In a web page there is no command line, window, recording or diagnostics:
// what only the native launch uses lies idle there.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use clap::Parser;

mod asset_root;
mod assets;
mod city;
mod components;
mod config;
mod controls;
mod cops;
mod crack;
mod crash;
mod daytime;
mod exit_signs;
mod files;
mod forest;
mod game;
mod handbook;
mod hud;
mod lanes;
mod lighting;
mod menu;
mod pager;
mod render;
mod rival;
mod rng;
mod road;
mod save;
mod scenery;
mod showroom;
mod signs;
mod title;
mod traffic;
mod vehicle;
mod weather;
#[cfg(target_arch = "wasm32")]
mod web;
mod wheel;

// The tests' and the demo recorder's driver; the game itself never uses it.
#[cfg(test)]
mod autopilot;

use daytime::{Phase, TimeOfDay};
use game::CarRunner;
use road::{Kind, Side};
use weather::Weather;

/// Number of frames the smoke oracle simulates before exiting.
const SMOKE_FRAMES: u32 = 120;

/// Command-line arguments for `offramp`.
#[derive(Parser, Debug)]
#[command(
    name = "offramp",
    about = "Offramp, an endless freeway runner, and its headless smoke oracle"
)]
struct Cli {
    /// Run the headless smoke oracle: boot the game and drive a fixed frame loop, then exit 0.
    ///
    /// Requires no GPU/Metal device — safe on headless CI runners.
    #[arg(long)]
    smoke: bool,

    /// Print the resolved assets directory and exit (see `OFFRAMP_ASSETS`).
    #[arg(long)]
    print_assets_dir: bool,

    /// Hold the time of day at one phase instead of moving through the day.
    ///
    /// Without it the day cycles from the afternoon: a minute of driving in each
    /// phase, then a blend into the next.
    #[arg(long, value_enum, value_name = "PHASE")]
    time_of_day: Option<Phase>,

    /// Begin every run in this weather, already set in, instead of clearing to
    /// fine: `clear`, `cloudy` or `rain`. The weather moves on from there as
    /// ever (rain clears after two to three minutes).
    #[arg(long, value_enum, value_name = "WEATHER")]
    weather: Option<Weather>,

    /// The road level to begin on: 2, the elevated freeway (one-way unless
    /// `--two-way`), or 1, the road on the ground below it (two-way unless
    /// `--one-way`).
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u8).range(1..=2))]
    level: u8,

    /// Begin on a one-way road: on level 1, rather than the two-way one.
    /// (The freeway on level 2 is one-way already.)
    #[arg(long, conflicts_with = "two_way")]
    one_way: bool,

    /// Begin on a two-way road: on level 2, a freeway with a median barrier
    /// and the traffic coming the other way beyond it, rather than the
    /// one-way one. (Level 1 is two-way already.)
    #[arg(long)]
    two_way: bool,

    /// How fast each run begins, from 1, the usual 14, to 5, the top speed of
    /// 45 (22, 30 and 37 between). It speeds up from there as ever.
    #[arg(long, value_name = "1-5", default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=5))]
    speed: u8,

    /// Begin a few seconds short of an exit of this kind, in its lane: the
    /// level it leaves, and the side its ramp is on.
    #[arg(
        long,
        value_enum,
        value_name = "RAMP",
        conflicts_with_all = ["level", "one_way", "two_way"]
    )]
    ramp: Option<StartRamp>,

    /// Begin a few seconds short of where the freeway, down to two lanes,
    /// comes down to the ground and a lane of the road it crosses merges in
    /// (on a two-way freeway with `--two-way`).
    #[arg(long, conflicts_with_all = ["level", "one_way", "ramp"])]
    descent: bool,

    /// Begin a few seconds short of where a road on the ground (two-way
    /// unless `--one-way`) splits: its right lane leaving onto the road it
    /// crosses, the other two rising to the freeway.
    #[arg(long, conflicts_with_all = ["level", "two_way", "ramp", "descent"])]
    ascent: bool,

    /// The road to drive: the same seed lays the same road (and traffic)
    /// every time. Without it, each launch lays a road of its own (the smoke
    /// oracle the same one every time); the window's launch prints its seed.
    #[arg(long, value_name = "SEED")]
    seed: Option<u64>,

    /// Record the run to an H.264 movie, HUD and all, for diagnosis: to FILE,
    /// or without one to `recordings/offramp-<time>.mp4`. It is finished when
    /// the window closes, and where it went is printed. No sound.
    #[arg(long, value_name = "FILE", num_args = 0..=1, conflicts_with = "smoke")]
    record: Option<Option<std::path::PathBuf>>,

    /// How tall the recording is: 480p or 720p (as wide as the window's
    /// shape makes it).
    #[arg(
        long,
        value_enum,
        value_name = "RES",
        default_value = "720p",
        requires = "record"
    )]
    record_res: RecordRes,

    /// Run in a window the size and shape of an iPhone's or an iPad mini's
    /// screen, in its points, its safe area (the notch or Dynamic Island, the
    /// home indicator, an iPad's status bar) given to the HUD. Upright unless
    /// `--landscape`. `--list-devices` lists them.
    #[arg(
        long,
        value_name = "DEVICE",
        value_parser = clap::builder::PossibleValuesParser::new(
            stickshift_core::DeviceScreen::all().map(|d| d.id)
        ),
        hide_possible_values = true,
        conflicts_with = "smoke"
    )]
    device: Option<String>,

    /// Hold the `--device` on its side.
    #[arg(long, requires = "device")]
    landscape: bool,

    /// List the screens `--device` takes (the iPhone 13 on, the iPad mini
    /// from 2021 on), and exit.
    #[arg(long)]
    list_devices: bool,

    /// The most cops on the road at once: police cars cruising in the traffic,
    /// which chase you once you pass in front of one, in its sight. 0 for none.
    #[arg(long, value_name = "N", default_value_t = config::COPS_MOST)]
    cops: u32,

    /// How often a cop comes: the seconds between one and the next, on
    /// average (each gap give or take half of that).
    #[arg(long, value_name = "SECONDS", default_value_t = config::COP_EVERY, value_parser = seconds)]
    cop_every: f32,

    /// Begin every run with a cop on your tail, chasing you.
    #[arg(long, conflicts_with = "road_rage")]
    chase: bool,

    /// How often the rival comes, the black car with the yellow stripe that
    /// brake-checks you (yellow with black, if you drive its black): the
    /// seconds between one and the next, on average
    /// (each gap give or take half of that). It never comes while a cop is
    /// about.
    #[arg(long, value_name = "SECONDS", default_value_t = config::RIVAL_EVERY, value_parser = seconds)]
    rival_every: f32,

    /// Begin every run with the rival on your tail, chasing you.
    #[arg(long)]
    road_rage: bool,

    /// Begin every run holding a spare life: your first crash plays out, and
    /// then you are back on the road, flickering, the traffic passing through
    /// you for a few seconds.
    #[arg(long)]
    extra_life: bool,

    /// How often an ambulance comes, its roof lamps flashing: the seconds of
    /// driving between one and the next, whatever else is on the road. Pass
    /// it close, as close as a car would honk at, and it hands you a spare
    /// life, if you hold none.
    #[arg(long, value_name = "SECONDS", default_value_t = config::AMBULANCE_EVERY, value_parser = seconds)]
    ambulance_every: f32,

    /// Begin a diagnostics capture as the game starts: footage, a log of every
    /// frame and a summary, in `diagnostics/offramp-<time>/`. Or start and stop
    /// one from the Graphics menu (Ctrl-Cmd-D), and mark the moment something
    /// goes wrong (Ctrl-Cmd-M).
    #[arg(long)]
    diagnostics: bool,

    /// Preview the showroom's paints as if SCORE were your best: the paints
    /// it unlocks are unlocked, for this launch only. Nothing is saved: not
    /// your scores nor the paint you pick.
    #[arg(long, value_name = "SCORE")]
    best: Option<u64>,

    /// Have these of the car's paints unlocked in CARS whatever your best,
    /// for this launch: their names on its wheel, comma separated (blue,
    /// red, green, rival), or `all`. Your scores and the paint you pick
    /// are still saved, but a paint given this way is yours to drive only
    /// while it is given.
    #[arg(long, value_name = "PAINTS", value_delimiter = ',', value_parser = paints_given)]
    unlock: Vec<Given>,

    /// The best score that unlocks each paint in CARS, for this launch, in
    /// place of its own: PAINT=SCORE, comma separated, the score a number or
    /// in thousands or millions (`--unlock-at blue=500,rival=2.5k`). A run
    /// that beats it shows NEW COLOR UNLOCKED at its end, as ever.
    #[arg(long, value_name = "PAINT=SCORE", value_delimiter = ',', value_parser = paint_at)]
    unlock_at: Vec<(usize, u64)>,
}

/// A paint `--unlock` gives: one, by its row of [`config::CAR_PAINTS`], or
/// all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    /// This paint.
    One(usize),
    /// Every paint.
    All,
}

/// The paint named `name` on the showroom's wheel, by its row of
/// [`config::CAR_PAINTS`]: its name's first word, in any case (`white` for
/// WHITE/BLACK, `rival` for RIVAL).
fn paint_named(name: &str) -> Result<usize, String> {
    let name = name.trim().to_lowercase();
    let word = |paint: &config::CarPaint| paint.name.split('/').next().unwrap_or("").to_lowercase();
    config::CAR_PAINTS
        .iter()
        .position(|paint| word(paint) == name)
        .ok_or_else(|| {
            let names: Vec<String> = config::CAR_PAINTS.iter().map(word).collect();
            format!("`{name}` is not a paint: {}", names.join(", "))
        })
}

/// A paint for `--unlock`: one named on the wheel ([`paint_named`]), or
/// `all`.
fn paints_given(text: &str) -> Result<Given, String> {
    if text.trim().eq_ignore_ascii_case("all") {
        return Ok(Given::All);
    }
    paint_named(text).map(Given::One)
}

/// A paint and the best score that unlocks it, for `--unlock-at`:
/// `PAINT=SCORE`, the score a whole number, or in thousands (`k`) or
/// millions (`m`), to a fraction (`2.5k`). Not the car's own, which is
/// always unlocked.
fn paint_at(text: &str) -> Result<(usize, u64), String> {
    let (name, score) = text
        .split_once('=')
        .ok_or_else(|| format!("`{text}` is not PAINT=SCORE"))?;
    let paint = paint_named(name)?;
    if paint == 0 {
        return Err(format!(
            "`{}` is the car's own paint: it is always unlocked",
            name.trim()
        ));
    }
    let score = score.trim().to_lowercase();
    let (number, unit) = match score.strip_suffix('k') {
        Some(number) => (number, 1e3),
        None => match score.strip_suffix('m') {
            Some(number) => (number, 1e6),
            None => (score.as_str(), 1.0),
        },
    };
    let points = number
        .parse::<f64>()
        .ok()
        .map(|n| n * unit)
        .filter(|points| points.is_finite() && *points >= 0.0 && *points < 1e18)
        .ok_or_else(|| format!("`{score}` is not a score"))?;
    Ok((paint, points.round() as u64))
}

/// A number of seconds for a flag: more than none, and finite.
fn seconds(text: &str) -> Result<f32, String> {
    let seconds: f32 = text
        .parse()
        .map_err(|_| format!("`{text}` is not a number"))?;
    if seconds.is_finite() && seconds > 0.0 {
        Ok(seconds)
    } else {
        Err(format!("`{text}` is not a number of seconds above 0"))
    }
}

/// The heights a recording (`--record`) can be made at.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum RecordRes {
    /// 480 pixels high.
    #[value(name = "480p")]
    P480,
    /// 720 pixels high.
    #[value(name = "720p")]
    P720,
}

impl RecordRes {
    /// Its height in pixels.
    fn height(self) -> u32 {
        match self {
            Self::P480 => 480,
            Self::P720 => 720,
        }
    }
}

/// The exits `--ramp` can begin at, each named `ROAD-SIDE-DESTINATION`: the
/// road it leaves (`2`, the one-way freeway; `2w`, a two-way one; `1`, a
/// one-way road on the ground; `1w`, a two-way one), the side its ramp is on,
/// and whether the road it leads to (down from the freeway, up from the
/// ground) is one-way or two-way. A ramp on the left leads only to a one-way
/// road (a two-way one there would keep left), and a two-way road's ramps
/// are on the right.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum StartRamp {
    /// The one-way freeway's exit on the right, down to a two-way road.
    #[value(name = "2-right-twoway", alias = "2-right")]
    FreewayRightToTwo,
    /// The one-way freeway's exit on the right, down to a one-way road.
    #[value(name = "2-right-oneway")]
    FreewayRightToOne,
    /// The one-way freeway's exit on the left, down to a one-way road.
    #[value(name = "2-left-oneway", alias = "2-left")]
    FreewayLeftToOne,
    /// A two-way freeway's exit on the right, down to a two-way road.
    #[value(name = "2w-right-twoway", alias = "2w-two-way")]
    TwoWayFreewayToTwo,
    /// A two-way freeway's exit on the right, down to a one-way road.
    #[value(name = "2w-right-oneway", alias = "2w-one-way")]
    TwoWayFreewayToOne,
    /// A one-way road's exit on the ground, on the right, up to a two-way road.
    #[value(name = "1-right-twoway")]
    GroundRightToTwo,
    /// A one-way road's exit on the ground, on the right, up to a one-way road.
    #[value(name = "1-right-oneway")]
    GroundRightToOne,
    /// A one-way road's exit on the ground, on the left, up to a one-way road.
    #[value(name = "1-left-oneway", alias = "1-left")]
    GroundLeftToOne,
    /// A two-way road's exit on the ground (on the right), up to a two-way
    /// road.
    #[value(name = "1w-right-twoway")]
    TwoWayGroundToTwo,
    /// A two-way road's exit on the ground (on the right), up to a one-way
    /// road.
    #[value(name = "1w-right-oneway", alias = "1-right")]
    TwoWayGroundToOne,
}

impl StartRamp {
    /// The level it leaves, whether that road is two-way, the side its ramp
    /// is on, and the kind of interchange it leads through
    /// ([`CarRunner::at_ramp`]).
    fn start(self) -> (u8, bool, Side, Option<Kind>) {
        let (level, two_way, side, kind) = match self {
            Self::FreewayRightToTwo => (2, false, Side::Right, Kind::Below),
            Self::FreewayRightToOne => (2, false, Side::Right, Kind::BelowExit),
            Self::FreewayLeftToOne => (2, false, Side::Left, Kind::BelowExit),
            Self::TwoWayFreewayToTwo => (2, true, Side::Right, Kind::Below),
            Self::TwoWayFreewayToOne => (2, true, Side::Right, Kind::BelowExit),
            Self::GroundRightToTwo => (1, false, Side::Right, Kind::Above),
            Self::GroundRightToOne => (1, false, Side::Right, Kind::AboveExit),
            Self::GroundLeftToOne => (1, false, Side::Left, Kind::AboveExit),
            Self::TwoWayGroundToTwo => (1, true, Side::Right, Kind::Above),
            Self::TwoWayGroundToOne => (1, true, Side::Right, Kind::AboveExit),
        };
        (level, two_way, side, Some(kind))
    }
}

impl Cli {
    /// The device's window the flags ask for, if any (`--device`,
    /// `--landscape`).
    fn device_window(&self) -> Option<stickshift_core::DeviceWindow> {
        let screen = stickshift_core::DeviceScreen::find(self.device.as_deref()?)?;
        Some(stickshift_core::DeviceWindow {
            screen: *screen,
            orientation: if self.landscape {
                stickshift_core::Orientation::Landscape
            } else {
                stickshift_core::Orientation::Portrait
            },
        })
    }

    /// The recording the flags ask for, if any (`--record`, `--record-res`):
    /// to the file named, or to `recordings/offramp-<time>.mp4`.
    fn recording(&self) -> Option<stickshift_core::Recording> {
        let path = self.record.as_ref()?.clone().unwrap_or_else(|| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            std::path::PathBuf::from(format!("recordings/offramp-{now}.mp4"))
        });
        Some(stickshift_core::Recording::new(
            path,
            self.record_res.height(),
        ))
    }

    /// Where diagnostics captures go (`diagnostics/offramp-<time>/`, 720
    /// pixels of footage), and whether one starts at launch (`--diagnostics`).
    fn diagnostics_config(&self) -> stickshift_core::DiagnosticsConfig {
        stickshift_core::DiagnosticsConfig {
            dir: std::path::PathBuf::from("diagnostics"),
            name: String::from("offramp"),
            footage: Some(720),
            start_at_launch: self.diagnostics,
        }
    }

    /// The time of day the flags ask for: a fixed phase, or the cycling day.
    fn time_of_day(&self) -> TimeOfDay {
        self.time_of_day.map_or(TimeOfDay::Cycle, TimeOfDay::Fixed)
    }

    /// The game the flags ask for: its time of day, how fast and where it
    /// begins.
    /// How the paints unlock this launch: as ever, but for `--unlock-at`'s
    /// scores and `--unlock`'s paints.
    fn unlocks(&self) -> showroom::Unlocks {
        let mut unlocks = showroom::Unlocks::default();
        for &(paint, score) in &self.unlock_at {
            unlocks.at[paint] = score;
        }
        for given in &self.unlock {
            match *given {
                Given::One(paint) => unlocks.given[paint] = true,
                Given::All => unlocks.given = [true; showroom::PAINTS],
            }
        }
        unlocks
    }

    fn game(&self) -> CarRunner {
        let speed = config::START_SPEEDS[usize::from(self.speed - 1)];
        let game = CarRunner::new()
            .with_seed(self.seed.unwrap_or(config::SEED))
            .with_time_of_day(self.time_of_day())
            .with_weather(self.weather)
            .with_start_speed(speed)
            .with_device(self.device_window().map(|d| d.screen.id))
            .with_cops(cops::CopSettings {
                most: self.cops,
                every: self.cop_every,
            })
            .with_chase(self.chase)
            .with_rival_every(self.rival_every)
            .with_road_rage(self.road_rage)
            .with_extra_life(self.extra_life)
            .with_ambulance_every(self.ambulance_every)
            .with_unlocks(self.unlocks());
        if self.descent {
            return game.at_descent(self.two_way);
        }
        if self.ascent {
            return game.at_ascent(!self.one_way);
        }
        match self.ramp.map(StartRamp::start) {
            Some((level, two_way, side, onto)) => game.at_ramp(level, two_way, side, onto),
            None => {
                // Each level's own unless asked: the freeway one-way, the
                // ground two-way.
                let two_way = self.two_way || (self.level == 1 && !self.one_way);
                game.with_level(self.level, two_way)
            }
        }
    }
}

/// In a web page: fetch the game's files and run it in the page's canvas
/// ([`web`]).
#[cfg(target_arch = "wasm32")]
fn main() {
    wasm_bindgen_futures::spawn_local(web::run());
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let mut cli = Cli::parse();

    // Find `assets/` once, up front, so an installed binary with a missing or
    // misplaced asset dir says so plainly instead of panicking mid-boot.
    let assets = match asset_root::init() {
        Ok(root) => root,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    if cli.print_assets_dir {
        println!("{}", assets.display());
        return;
    }
    if cli.list_devices {
        print!("{}", device_list());
        return;
    }

    if cli.smoke {
        run_smoke(SMOKE_FRAMES, cli.game());
        return;
    }

    // A road of its own each launch, unless one is asked for; said, so it can
    // be driven again.
    let seed = *cli.seed.get_or_insert_with(launch_seed);
    eprintln!("seed: {seed} (drive this road again with --seed {seed})");

    // Recorded, if asked: said where, so the movie can be found.
    let recording = cli.recording();
    if let Some(recording) = &recording {
        eprintln!(
            "recording {}p to {} (finished when the window closes)",
            recording.height,
            recording.path.display()
        );
    }

    // In a phone's window, if asked: said which, and how big.
    let device = cli.device_window();
    if let Some(device) = &device {
        let (width, height) = device.points();
        eprintln!("{}: {width} x {height} points", device.screen.name);
    }

    // Windowed path: boots the same `Game` under the winit entry, driving a real
    // Metal backend. The backend is constructed below the render seam by
    // `stickshift-render` and injected via a factory, so `stickshift-core` never depends on
    // `metal` (ARCHITECTURE §2).
    // Opening on the title: the logos, the drone's view of the freeway and
    // the car driving in (`title.rs`). The smoke run and the tests start at
    // once.
    // Its save kept (the best score of any run, which unlocks the showroom's
    // paints, the scoreboard and the paint driven), but for a preview of the
    // paints.
    let game = cli.game().with_intro();
    let mut game = match cli.best {
        Some(best) => game.with_best(best),
        None => game.with_save(save::default_path()),
    };
    run_windowed(
        &mut game,
        stickshift_core::RunConfig {
            record: recording,
            device,
            diagnostics: cli.diagnostics_config(),
            // Escape pauses the run (`GameState::Paused`); Cmd-Q and the
            // window's close button quit.
            quit_on_escape: false,
            ..stickshift_core::RunConfig::default()
        },
    );
}

/// The screens `--device` takes, a line each: its name for the flag,
/// what it is, its size in points and pixels, and its safe area upright and on
/// its side (top, right, bottom, left, in points).
fn device_list() -> String {
    let insets = |[top, right, bottom, left]: [f32; 4]| format!("{top}/{right}/{bottom}/{left}");
    let mut list = String::new();
    for d in stickshift_core::DeviceScreen::all() {
        let (w, h) = d.points;
        let (pw, ph) = d.pixels;
        list.push_str(&format!(
            "{:<18} {:<26} {:>4} x {:<4} pt  @{}x  {:>4} x {:<4} px  safe area {:<11} landscape {}\n",
            d.id,
            d.name,
            w,
            h,
            d.scale,
            pw,
            ph,
            insets(d.portrait_insets),
            insets(d.landscape_insets),
        ));
    }
    list
}

/// A seed of the launch's own, from the clock: a different road each time.
fn launch_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    rng::hash_u64(nanos ^ u64::from(std::process::id()))
}

/// Launch the windowed engine with the Metal backend on macOS.
#[cfg(target_os = "macos")]
fn run_windowed(game: &mut CarRunner, config: stickshift_core::RunConfig) {
    use stickshift_core::Renderer;
    stickshift_core::run_with_config(
        game,
        Some(Box::new(|window, width, height| {
            Box::new(stickshift_render::MetalRenderer::new(window, width, height))
                as Box<dyn Renderer>
        })),
        config,
    );
}

/// Non-macOS fallback: no Metal backend, run against the null seam. (A web
/// page runs the game through [`web`] instead.)
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
fn run_windowed(game: &mut CarRunner, config: stickshift_core::RunConfig) {
    stickshift_core::run_with_config(game, None, config);
}

/// Boot `game` (the `offramp` [`Game`](stickshift_core::Game), as the flags ask
/// for it) and drive `frames` frames headlessly, then report success.
fn run_smoke(frames: u32, mut game: CarRunner) {
    use stickshift_core::headless::Headless;
    use stickshift_core::input::Key;

    let mut harness = Headless::new();

    // The demo opens frozen on its title prompt, so tap the start key on the first
    // frame — otherwise the oracle would replay 120 frames of a motionless title
    // screen and assert nothing about the game. Headless input is otherwise empty,
    // so the car then runs straight down the middle lane: a fully deterministic run.
    harness.input_mut().press_key(Key::Space);
    harness.run(&mut game, 1);
    harness.input_mut().release_key(Key::Space);
    harness.run(&mut game, frames - 1);

    // The engine must have driven the game for exactly the requested frame count.
    assert_eq!(
        harness.frames_run(),
        frames,
        "driver ran the wrong frame count"
    );

    println!("{}", smoke_report(frames));
}

/// The exact stdout contract line the smoke oracle prints on success.
fn smoke_report(frames: u32) -> String {
    format!("smoke: {frames} frames OK")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_runs_without_panicking() {
        // The oracle must complete for the fixed frame count without requiring a GPU.
        run_smoke(SMOKE_FRAMES, CarRunner::new());
    }

    #[test]
    fn smoke_runs_at_night_too() {
        // The night path adds lights and glowing parts every frame; it must run
        // headlessly just the same.
        let night = || CarRunner::new().with_time_of_day(TimeOfDay::Fixed(Phase::Night));
        run_smoke(SMOKE_FRAMES, night());
        run_smoke(SMOKE_FRAMES, night().with_level(1, true));
        run_smoke(SMOKE_FRAMES, night().with_level(1, false));
    }

    #[test]
    fn the_time_of_day_flag_takes_every_phase_by_name() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(args)
                .expect("valid flags")
                .time_of_day()
        };
        assert_eq!(
            parse(&["offramp"]),
            TimeOfDay::Cycle,
            "the day cycles by default"
        );
        for (name, phase) in [
            ("dawn", Phase::Dawn),
            ("morning", Phase::Morning),
            ("noon", Phase::Noon),
            ("afternoon", Phase::Afternoon),
            ("dusk", Phase::Dusk),
            ("night", Phase::Night),
        ] {
            assert_eq!(
                parse(&["offramp", "--time-of-day", name]),
                TimeOfDay::Fixed(phase)
            );
        }
        assert!(Cli::try_parse_from(["offramp", "--time-of-day", "midnight"]).is_err());
    }

    #[test]
    fn the_ramp_flag_begins_at_each_kind_of_exit() {
        for name in [
            "2-left",
            "2-right",
            "2w-two-way",
            "2w-one-way",
            "1-right",
            "1-left",
        ] {
            let cli = Cli::try_parse_from(["offramp", "--ramp", name]).expect("valid flag");
            // Headlessly too.
            run_smoke(SMOKE_FRAMES, cli.game());
        }
        assert!(Cli::try_parse_from(["offramp", "--ramp", "3-left"]).is_err());
        // It says where the run begins, so it takes no level of its own.
        assert!(Cli::try_parse_from(["offramp", "--ramp", "2-left", "--level", "1"]).is_err());
        assert!(Cli::try_parse_from(["offramp", "--ramp", "1-left", "--one-way"]).is_err());
        assert!(Cli::try_parse_from(["offramp", "--ramp", "2-left", "--two-way"]).is_err());
    }

    #[test]
    fn the_road_flags_pick_one_way_or_two_way_on_either_level() {
        let two_way = |args: &[&str]| {
            let game = Cli::try_parse_from(args).expect("valid flags").game();
            game.road.two_way(0.0).is_some()
        };
        assert!(!two_way(&["offramp"]), "the freeway is one-way by default");
        assert!(two_way(&["offramp", "--two-way"]));
        assert!(two_way(&["offramp", "--level", "2", "--two-way"]));
        assert!(
            two_way(&["offramp", "--level", "1"]),
            "the ground two-way by default"
        );
        assert!(!two_way(&["offramp", "--level", "1", "--one-way"]));
        assert!(Cli::try_parse_from(["offramp", "--one-way", "--two-way"]).is_err());
        let night = || CarRunner::new().with_time_of_day(TimeOfDay::Fixed(Phase::Night));
        run_smoke(SMOKE_FRAMES, night().with_level(2, true));
    }

    #[test]
    fn the_speed_flag_takes_five_presets() {
        for speed in 1..=5u8 {
            let flag = speed.to_string();
            let cli = Cli::try_parse_from(["offramp", "--speed", flag.as_str()]).expect("valid");
            let game = cli.game();
            let want = config::START_SPEEDS[usize::from(speed - 1)];
            assert!(
                (game.run_speed() - want).abs() < 1e-3,
                "{speed}: {}",
                game.run_speed()
            );
            run_smoke(SMOKE_FRAMES, game);
        }
        let usual = Cli::try_parse_from(["offramp"]).expect("valid").game();
        assert!(
            (usual.run_speed() - config::SPEED).abs() < 1e-6,
            "the usual start by default"
        );
        for bad in ["0", "6", "fast"] {
            assert!(Cli::try_parse_from(["offramp", "--speed", bad]).is_err());
        }
        // With the others.
        assert!(Cli::try_parse_from(["offramp", "--speed", "3", "--ramp", "2-left"]).is_ok());
    }

    #[test]
    fn the_descent_flag_begins_short_of_where_the_freeway_comes_down() {
        for args in [
            &["offramp", "--descent"][..],
            &["offramp", "--descent", "--two-way"],
        ] {
            let cli = Cli::try_parse_from(args).expect("valid flags");
            let game = cli.game();
            let descent = game
                .road
                .crossings()
                .find(|c| c.kind == Kind::Descent)
                .expect("a descent ahead");
            assert!(descent.s > game.s, "ahead of where it begins");
            assert_eq!(game.road.two_way(game.s).is_some(), args.len() == 3);
            run_smoke(SMOKE_FRAMES, cli.game());
        }
        assert!(Cli::try_parse_from(["offramp", "--descent", "--ramp", "2-left"]).is_err());
        assert!(Cli::try_parse_from(["offramp", "--descent", "--level", "1"]).is_err());
    }

    #[test]
    fn the_ascent_flag_begins_short_of_where_a_road_on_the_ground_splits() {
        for args in [
            &["offramp", "--ascent"][..],
            &["offramp", "--ascent", "--one-way"],
        ] {
            let cli = Cli::try_parse_from(args).expect("valid flags");
            let game = cli.game();
            let ascent = game
                .road
                .crossings()
                .find(|c| c.kind == Kind::Ascent)
                .expect("an ascent ahead");
            assert!(ascent.s > game.s, "ahead of where it begins");
            assert_eq!(game.road.two_way(game.s).is_some(), args.len() == 2);
            run_smoke(SMOKE_FRAMES, cli.game());
        }
        for clash in ["--descent", "--two-way", "--ramp=2-left"] {
            assert!(Cli::try_parse_from(["offramp", "--ascent", clash]).is_err());
        }
    }

    #[test]
    fn the_seed_flag_lays_the_road_from_it_and_each_seed_lays_its_own() {
        use crate::road::{Kind, Side};
        let first = |args: &[&str]| {
            let cli = Cli::try_parse_from(args).expect("valid flags");
            let mut game = cli.game();
            game.road.extend_to(3000.0, 0.0);
            let c = *game.road.crossings().next().expect("an interchange");
            (c.side, c.kind, c.s)
        };
        // The same seed, the same road; without one (as the smoke oracle
        // runs), the fixed one.
        assert_eq!(
            first(&["offramp", "--seed", "7"]),
            first(&["offramp", "--seed", "7"])
        );
        assert_eq!(
            first(&["offramp"]),
            first(&["offramp", "--seed", &config::SEED.to_string()])
        );
        // From one seed to the next, the first exit is any of the freeway's.
        let mut seen = Vec::new();
        for seed in 0..24 {
            let (side, kind, _) = first(&["offramp", "--seed", &seed.to_string()]);
            if !seen.contains(&(side, kind)) {
                seen.push((side, kind));
            }
        }
        for each in [
            (Side::Right, Kind::Below),
            (Side::Right, Kind::BelowExit),
            (Side::Left, Kind::BelowExit),
        ] {
            assert!(seen.contains(&each), "never first: {each:?}");
        }
        // And a start asked for is laid on that seed's road.
        let (side, kind, _) = first(&["offramp", "--seed", "7", "--ramp", "2-left-oneway"]);
        assert_eq!((side, kind), (Side::Left, Kind::BelowExit));
    }

    #[test]
    fn the_record_flag_records_the_run_at_the_height_asked_for() {
        let recording = |args: &[&str]| Cli::try_parse_from(args).expect("valid flags").recording();
        // Not asked for, none.
        assert_eq!(recording(&["offramp"]), None);
        // To the file named, 720 high unless 480 is asked for.
        let named = recording(&["offramp", "--record", "out/run.mp4"]).expect("recording");
        assert_eq!(named.path, std::path::Path::new("out/run.mp4"));
        assert_eq!(named.height, 720);
        let low = recording(&["offramp", "--record", "run.mp4", "--record-res", "480p"])
            .expect("recording");
        assert_eq!(low.height, 480);
        // Without a file, to one of its own in `recordings/`.
        let own = recording(&["offramp", "--record"]).expect("recording");
        let name = own.path.to_string_lossy().into_owned();
        assert!(
            name.starts_with("recordings/offramp-") && name.ends_with(".mp4"),
            "{name}"
        );
        // A resolution without a recording, an unknown one, or a recording of
        // the headless oracle, is refused.
        for args in [
            &["offramp", "--record-res", "480p"][..],
            &["offramp", "--record", "a.mp4", "--record-res", "1080p"],
            &["offramp", "--smoke", "--record"],
        ] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn the_device_flag_runs_in_a_devices_window_upright_or_on_its_side() {
        let window = |args: &[&str]| {
            Cli::try_parse_from(args)
                .expect("valid flags")
                .device_window()
        };
        assert_eq!(window(&["offramp"]), None);
        let upright = window(&["offramp", "--device", "iphone-15-pro"]).expect("a phone");
        assert_eq!(upright.screen.name, "iPhone 15 Pro");
        assert_eq!(upright.points(), (393, 852));
        assert_eq!(upright.safe_area(), [59.0, 0.0, 34.0, 0.0]);
        let side =
            window(&["offramp", "--device", "iphone-17-pro-max", "--landscape"]).expect("a phone");
        assert_eq!(side.points(), (956, 440));
        // Every one of the engine's devices, from the 13 mini to the Duo, and
        // the iPad minis.
        let mini = window(&["offramp", "--device", "ipad-mini-a20-pro"]).expect("an iPad");
        assert_eq!(mini.points(), (756, 1158));
        for d in stickshift_core::DeviceScreen::all() {
            assert!(window(&["offramp", "--device", d.id]).is_some(), "{}", d.id);
        }
        for args in [
            &["offramp", "--device", "iphone-12"][..],
            &["offramp", "--landscape"],
            &["offramp", "--smoke", "--device", "iphone-16"],
        ] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }
        // The list names each, a line apiece.
        let list = device_list();
        assert_eq!(
            list.lines().count(),
            stickshift_core::DeviceScreen::all().count()
        );
        assert!(list.contains("ipad-mini-6") && list.contains("744 x 1133"));
        assert!(list.contains("iphone-air") && list.contains("420 x 912"));
        assert!(Cli::try_parse_from(["offramp", "--list-devices"]).is_ok());
    }

    #[test]
    fn smoke_prints_the_expected_contract_line() {
        // Guards the exact `--smoke` stdout contract (`smoke: 120 frames OK`).
        assert_eq!(smoke_report(SMOKE_FRAMES), "smoke: 120 frames OK");
    }

    #[test]
    fn the_cop_flags_set_how_many_cops_and_how_often_and_default_to_one_a_minute() {
        let cops = |args: &[&str]| {
            let game = Cli::try_parse_from(args).expect("valid flags").game();
            game.cops
        };
        let defaults = cops(&["offramp"]);
        assert_eq!(defaults.most, config::COPS_MOST);
        assert_eq!(defaults.every, config::COP_EVERY);
        let busy = cops(&["offramp", "--cops", "3", "--cop-every", "12.5"]);
        assert_eq!((busy.most, busy.every), (3, 12.5));
        assert_eq!(cops(&["offramp", "--cops", "0"]).most, 0, "none at all");
        for bad in ["0", "-5", "nan", "inf", "soon"] {
            assert!(
                Cli::try_parse_from(["offramp", "--cop-every", bad]).is_err(),
                "--cop-every {bad}"
            );
        }
        assert!(Cli::try_parse_from(["offramp", "--cops", "-1"]).is_err());
    }

    #[test]
    fn the_rival_flags_set_how_often_it_comes_and_begin_every_run_with_it() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.game());
        let plain = parse(&["offramp"]).expect("valid");
        assert_eq!(plain.rival_every, config::RIVAL_EVERY);
        assert!(!plain.rage_start);
        let rage = parse(&["offramp", "--road-rage", "--rival-every", "30"]).expect("valid");
        assert!(rage.rage_start);
        assert_eq!(rage.rival_every, 30.0);
        for bad in ["0", "-5", "nan", "inf", "soon"] {
            assert!(parse(&["offramp", "--rival-every", bad]).is_err(), "{bad}");
        }
        // One chase or the other.
        assert!(parse(&["offramp", "--road-rage", "--chase"]).is_err());
    }

    #[test]
    fn the_unlock_flags_give_paints_and_set_the_scores_that_unlock_them() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.game().unlocks);
        let plain = parse(&["offramp"]).expect("valid");
        assert_eq!(plain, showroom::Unlocks::default());
        // Given, by name, in any case.
        let given = parse(&["offramp", "--unlock", "White,rival"]).expect("valid");
        assert_eq!(given.given, [false, true, false, false, false, true]);
        assert!(given.unlocked(5, 0) && !given.unlocked(2, 0));
        let all = parse(&["offramp", "--unlock", "all"]).expect("valid");
        assert!((0..showroom::PAINTS).all(|paint| all.unlocked(paint, 0)));
        // Their scores, the rest as ever.
        let at = parse(&[
            "offramp",
            "--unlock-at",
            "blue=500,rival=2.5k",
            "--unlock-at",
            "green=1M",
        ])
        .expect("valid");
        assert_eq!(at.at, [0, 0, 500, 20_000, 1_000_000, 2_500]);
        assert_eq!(at.hint(2, 0).as_deref(), Some("500"));
        // Both at once: a given paint is unlocked whatever its score.
        let both =
            parse(&["offramp", "--unlock", "red", "--unlock-at", "red=5000"]).expect("valid");
        assert!(both.unlocked(3, 0));
        for bad in [
            "purple=10",
            "blue",
            "blue=",
            "blue=-5",
            "blue=lots",
            "yellow=100",
        ] {
            assert!(parse(&["offramp", "--unlock-at", bad]).is_err(), "{bad}");
        }
        assert!(parse(&["offramp", "--unlock", "purple"]).is_err());
    }

    #[test]
    fn the_extra_life_flag_begins_every_run_holding_a_spare_life() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.game());
        let plain = parse(&["offramp"]).expect("valid");
        assert_eq!((plain.lives, plain.start_lives), (0, 0));
        let spare = parse(&["offramp", "--extra-life"]).expect("valid");
        assert_eq!((spare.lives, spare.start_lives), (1, 1));
    }

    #[test]
    fn the_weather_flag_begins_every_run_in_that_weather() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.game());
        let start = |args: &[&str]| {
            let mut game = parse(args).expect("valid");
            game.weather.begin_run();
            (
                game.weather.weather(),
                game.weather.rain(),
                game.weather.wet(),
            )
        };
        // Without it a run clears to fine.
        assert_eq!(start(&["offramp"]), (Weather::Clear, 0.0, 0.0));
        assert_eq!(start(&["offramp", "--weather", "clear"]).0, Weather::Clear);
        assert_eq!(
            start(&["offramp", "--weather", "cloudy"]).0,
            Weather::Cloudy
        );
        assert_eq!(
            start(&["offramp", "--weather", "rain"]),
            (Weather::Rain, 1.0, 1.0),
            "raining, the road soaked, from the off"
        );
        // Whichever order it comes in with the seed.
        assert_eq!(
            start(&["offramp", "--weather", "rain", "--seed", "4"]).0,
            Weather::Rain
        );
        assert!(parse(&["offramp", "--weather", "snow"]).is_err());
    }

    #[test]
    fn the_ambulance_flag_sets_how_often_one_comes() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.game());
        let plain = parse(&["offramp"]).expect("valid");
        assert_eq!(plain.ambulance_every, config::AMBULANCE_EVERY);
        assert_eq!(plain.ambulance_due, config::AMBULANCE_EVERY);
        let often = parse(&["offramp", "--ambulance-every", "20"]).expect("valid");
        assert_eq!((often.ambulance_every, often.ambulance_due), (20.0, 20.0));
        for bad in ["0", "-5", "nan", "inf", "soon"] {
            assert!(
                parse(&["offramp", "--ambulance-every", bad]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn diagnostics_captures_go_in_their_own_folder_and_the_flag_starts_one_at_launch() {
        let config = |args: &[&str]| {
            Cli::try_parse_from(args)
                .expect("valid flags")
                .diagnostics_config()
        };
        let plain = config(&["offramp"]);
        assert_eq!(plain.dir, std::path::PathBuf::from("diagnostics"));
        assert_eq!(plain.name, "offramp");
        assert_eq!(plain.footage, Some(720));
        assert!(!plain.start_at_launch);
        assert!(config(&["offramp", "--diagnostics"]).start_at_launch);
    }

    #[test]
    fn the_chase_flag_begins_every_run_with_a_cop_on_the_tail() {
        let chase = |args: &[&str]| {
            Cli::try_parse_from(args)
                .expect("valid flags")
                .game()
                .chase_start
        };
        assert!(!chase(&["offramp"]));
        assert!(chase(&["offramp", "--chase"]));
        assert!(chase(&[
            "offramp",
            "--chase",
            "--time-of-day",
            "night",
            "--cops",
            "0"
        ]));
    }
}
