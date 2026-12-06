// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! Records Offramp to numbered PNG frames, for the README's GIFs.
//!
//! The real game (the same modules the binary builds) runs against an
//! **offscreen** Metal renderer at a fixed timestep, and every few frames the
//! rendered image is read back and written out. No window or screen capture is
//! involved, so it runs from a plain terminal. The tests' autopilot drives
//! (`src/autopilot.rs`): it keeps to a lane clear of the cars ahead, and steers
//! into another by holding Left or Right, as a player would, and steers
//! itself round the road's curves. Traffic is seeded, so the same command
//! records the same frames.
//!
//! ```sh
//! cargo run --release -p offramp --example record_demo -- <out-dir> [scene] [seed]
//! ```
//!
//! Each scene drives its own road; a `seed` drives another.
//!
//! Each scene is a clip of a few seconds ([`Scene`]):
//!
//! - `traffic` (the default): weaving through the city's traffic at speed,
//!   `Up` held, into a curve, on an afternoon. The session starts as far into
//!   the curves' ramp as they go (`config::CURVE_RAMP_SECONDS`), so the road
//!   curves sharply and soon.
//! - `rival`: at noon, the rival comes past, cuts in and brake-checks, and the
//!   player taps the brakes clear of it.
//! - `chase`: a police chase at night in the rain, the cop on the tail from
//!   the start, its roof bar flashing, `Up` held to keep it off the PIT.
//! - `crash`: a crash into the traffic at top speed, `Up` held, from just
//!   before it.
//!
//! `scripts/record-gif.sh` records each and assembles `docs/images/<scene>.gif`.
//! macOS only (it needs a Metal device).

// The game's modules, compiled into this example exactly as the binary does.
// Some of their items are only used by the binary, hence the allow.
#![allow(dead_code)]

#[path = "../src/asset_root.rs"]
mod asset_root;
#[path = "../src/assets.rs"]
mod assets;
#[path = "../src/autopilot.rs"]
mod autopilot;
#[path = "../src/city.rs"]
mod city;
#[path = "../src/components.rs"]
mod components;
#[path = "../src/config.rs"]
mod config;
#[path = "../src/controls.rs"]
mod controls;
#[path = "../src/cops.rs"]
mod cops;
#[path = "../src/crack.rs"]
mod crack;
#[path = "../src/crash.rs"]
mod crash;
#[path = "../src/daytime.rs"]
mod daytime;
#[path = "../src/exit_signs.rs"]
mod exit_signs;
#[path = "../src/files.rs"]
mod files;
#[path = "../src/forest.rs"]
mod forest;
#[path = "../src/game.rs"]
mod game;
#[path = "../src/handbook.rs"]
mod handbook;
#[path = "../src/hud.rs"]
mod hud;
#[path = "../src/lanes.rs"]
mod lanes;
#[path = "../src/lighting.rs"]
mod lighting;
#[path = "../src/menu.rs"]
mod menu;
#[path = "../src/pager.rs"]
mod pager;
#[path = "../src/render.rs"]
mod render;
#[path = "../src/rival.rs"]
mod rival;
#[path = "../src/rng.rs"]
mod rng;
#[path = "../src/road.rs"]
mod road;
#[path = "../src/save.rs"]
mod save;
#[path = "../src/scenery.rs"]
mod scenery;
#[path = "../src/showroom.rs"]
mod showroom;
#[path = "../src/signs.rs"]
mod signs;
#[path = "../src/title.rs"]
mod title;
#[path = "../src/traffic.rs"]
mod traffic;
#[path = "../src/vehicle.rs"]
mod vehicle;
#[path = "../src/weather.rs"]
mod weather;
#[path = "../src/wheel.rs"]
mod wheel;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use stickshift_core::driver::{drive_frame, Loop};
use stickshift_core::input::Key;
use stickshift_core::FIXED_DT_DURATION;
#[cfg(target_os = "macos")]
use stickshift_render::MetalRenderer;
#[cfg(target_os = "macos")]
use stickshift_render_api::RenderDevice;

use autopilot::Autopilot;
use cops::CopSettings;
use daytime::{Phase, TimeOfDay};
use game::{CarRunner, GameState};
use rival::Move;
use weather::Weather;

/// Rendered frame size, in pixels (the GIF is scaled down from this).
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
/// Simulated frames before recording may start: past the title screen's
/// fade-in, once the speed has ramped up and traffic is busy.
const WARM_UP_FRAMES: u32 = 150;
/// The traffic scene starts once the road this far ahead of the car curves:
/// the car turns into the curve a second or two into the clip.
const CURVE_LEAD: f64 = 40.0;
/// Give up waiting for a scene's moment after this many frames, and record
/// anyway.
const WARM_UP_LIMIT: u32 = 60 * 90;
/// Keep every `STRIDE`th frame: 60 / 4 = 15 frames per second in the GIF.
const STRIDE: u32 = 4;
/// Seconds after the rival's brake lights come on that the player taps the
/// brakes, and for how long: clear of it, as a quick player would be.
const BRAKE_TAP: (f32, f32) = (0.3, 0.27);

/// A clip the recorder makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scene {
    /// Weaving through traffic at speed, into a curve.
    Traffic,
    /// The rival's pass and brake check.
    Rival,
    /// A police chase at night in the rain.
    Chase,
    /// A crash at top speed.
    Crash,
}

impl Scene {
    /// The scene named `name`.
    fn named(name: &str) -> Option<Self> {
        match name {
            "traffic" => Some(Self::Traffic),
            "rival" => Some(Self::Rival),
            "chase" => Some(Self::Chase),
            "crash" => Some(Self::Crash),
            _ => None,
        }
    }

    /// The road each scene drives, unless another is asked for.
    fn seed(self) -> u64 {
        match self {
            Self::Traffic => 6,
            Self::Rival => 5,
            Self::Chase => 3,
            Self::Crash => 6,
        }
    }

    /// The game the scene is recorded in, on the road `seed` lays.
    fn game(self, seed: u64) -> CarRunner {
        let quiet = CopSettings {
            most: 0,
            every: 600.0,
        };
        let fixed = |phase| TimeOfDay::Fixed(phase);
        match self {
            Self::Traffic => CarRunner::new()
                .with_seed(seed)
                .with_time_of_day(fixed(Phase::Afternoon))
                .with_session_seconds(config::CURVE_RAMP_SECONDS)
                .with_cops(quiet)
                .with_rival_every(600.0),
            Self::Rival => CarRunner::new()
                .with_seed(seed)
                .with_time_of_day(fixed(Phase::Noon))
                .with_cops(quiet)
                .with_road_rage(true),
            Self::Chase => CarRunner::new()
                .with_seed(seed)
                .with_time_of_day(fixed(Phase::Night))
                .with_weather(Some(Weather::Rain))
                .with_rival_every(600.0)
                .with_chase(true),
            Self::Crash => CarRunner::new()
                .with_seed(seed)
                .with_time_of_day(fixed(Phase::Morning))
                .with_session_seconds(config::CURVE_RAMP_SECONDS)
                .with_cops(quiet)
                .with_rival_every(600.0)
                .with_start_speed(config::START_SPEEDS[4]),
        }
    }

    /// Seconds of frames kept from before the scene's moment, and recorded
    /// after it.
    fn around(self) -> (f32, f32) {
        match self {
            Self::Traffic => (0.0, 4.5),
            Self::Rival => (0.4, 4.6),
            Self::Chase => (0.0, 4.5),
            Self::Crash => (1.6, 3.0),
        }
    }
}

/// Off macOS there is no Metal backend to record with.
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("record_demo needs macOS and a Metal device");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
fn main() {
    let out: PathBuf = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("target/record-demo"), PathBuf::from);
    std::fs::create_dir_all(&out).expect("create the output directory");
    let scene = match std::env::args().nth(2) {
        None => Scene::Traffic,
        Some(name) => Scene::named(&name).unwrap_or_else(|| {
            eprintln!("error: unknown scene `{name}` (traffic, rival, chase or crash)");
            std::process::exit(1);
        }),
    };
    if let Err(e) = asset_root::init() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }

    let mut renderer =
        MetalRenderer::new_offscreen(WIDTH, HEIGHT).expect("a Metal device is required");
    renderer.resize_surface(WIDTH, HEIGHT, 1.0);
    let mut lp = Loop::new();
    lp.camera.set_aspect_ratio(WIDTH as f32 / HEIGHT as f32);
    let seed = std::env::args().nth(3).map_or(scene.seed(), |text| {
        text.parse().expect("a seed is a number")
    });
    let mut game = scene.game(seed);
    lp.init_once(&mut game, &mut renderer);

    let (before, after) = scene.around();
    let kept_before = (before * 60.0 / STRIDE as f32).round() as usize;
    let after_frames = (after * 60.0).round() as u32;
    // The frames kept from before the moment, oldest first, and those since.
    let mut earlier: VecDeque<Vec<u8>> = VecDeque::new();
    let mut clip: Vec<Vec<u8>> = Vec::new();

    let mut pilot = Autopilot::new();
    let mut held: Vec<Key> = Vec::new();
    let mut moment: Option<u32> = None;
    let mut braking_since: Option<u32> = None;
    let mut crashed_in_clip = false;
    let mut wrecked_cars = 0;
    for frame in 0.. {
        let playing = game.state == GameState::Playing;
        // The scene's moment: when the clip's own part begins.
        if moment.is_none() && frame >= WARM_UP_FRAMES {
            let now = match scene {
                Scene::Traffic => playing && game.road.curvature(game.s + CURVE_LEAD) != 0.0,
                Scene::Rival => playing && game.rage.is_some_and(|r| r.now == Move::Pass),
                Scene::Chase => playing && game.pursuit.is_some(),
                Scene::Crash => game.state == GameState::Crashing,
            };
            if now || frame >= WARM_UP_LIMIT {
                moment = Some(frame);
            }
        }
        if moment.is_some_and(|m| frame >= m + after_frames) {
            break;
        }

        // The keys: Space to start, and to replay after a crash before the
        // moment; otherwise the autopilot's steering, and the scene's own.
        let mut keys = Vec::new();
        if frame == 0 || (game.state == GameState::GameOver && moment.is_none()) {
            keys.push(Key::Space);
        } else if playing {
            let steer = pilot.steer(&game, lp.scene.world());
            if steer < 0.0 {
                keys.push(Key::Left);
            } else if steer > 0.0 {
                keys.push(Key::Right);
            }
            match scene {
                // Up held, as fast as the car goes: the autopilot weaves at
                // twice the speed, and at top speed, in the end, it can't.
                Scene::Traffic if moment.is_some() => keys.push(Key::Up),
                Scene::Chase if moment.is_some() => keys.push(Key::Up),
                Scene::Crash if frame >= WARM_UP_FRAMES => keys.push(Key::Up),
                Scene::Rival => {
                    let braking = game
                        .rage
                        .is_some_and(|r| matches!(r.now, Move::Brake { .. }));
                    braking_since = match (braking, braking_since) {
                        (true, None) => Some(frame),
                        (true, since) => since,
                        (false, _) => None,
                    };
                    let (at, held_for) = BRAKE_TAP;
                    if braking_since.is_some_and(|since| {
                        let t = (frame - since) as f32 / 60.0;
                        t >= at && t < at + held_for
                    }) {
                        keys.push(Key::Down);
                    }
                }
                _ => {}
            }
        }
        for key in held.iter().filter(|k| !keys.contains(k)) {
            lp.input.release_key(*key);
        }
        for key in keys.iter().filter(|k| !held.contains(k)) {
            lp.input.press_key(*key);
        }
        held = keys;

        drive_frame(&mut lp, &mut game, &mut renderer, FIXED_DT_DURATION);
        if moment.is_some() && game.state == GameState::Crashing {
            crashed_in_clip = true;
            wrecked_cars = wrecked_cars.max(game.wreck.as_ref().map_or(0, |w| w.cars.len()));
        }

        if frame % STRIDE == 0 && (moment.is_some() || kept_before > 0) {
            let mut pixels = renderer.read_pixels().expect("an offscreen frame");
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2); // BGRA -> RGBA
            }
            if moment.is_some() {
                clip.push(pixels);
            } else {
                earlier.push_back(pixels);
                if earlier.len() > kept_before {
                    earlier.pop_front();
                }
            }
        }
    }
    let frames: Vec<Vec<u8>> = earlier.into_iter().chain(clip).collect();
    for (i, pixels) in frames.iter().enumerate() {
        write_frame(&out, i, pixels);
    }
    println!(
        "{scene:?} on road {seed}: wrote {} frames to {}{}{}",
        frames.len(),
        out.display(),
        if moment.is_some() {
            ""
        } else {
            " (its moment never came)"
        },
        if crashed_in_clip {
            format!(", a crash of {wrecked_cars} cars in it")
        } else {
            String::new()
        }
    );
    // Lights the backend could not draw: invalid ones, and ones past a frame's
    // budget. Either means the clip does not show every light the game added.
    let (rejected, dropped) = (
        renderer.rejected_light_count(),
        renderer.dropped_light_count(),
    );
    if rejected + dropped > 0 {
        println!("lights not drawn: {rejected} invalid, {dropped} over budget");
    }
}

/// Write frame `i`, RGBA `pixels`, into `out`.
fn write_frame(out: &Path, i: usize, pixels: &[u8]) {
    let path = out.join(format!("frame_{i:04}.png"));
    image::save_buffer(&path, pixels, WIDTH, HEIGHT, image::ColorType::Rgba8)
        .expect("write a frame");
}
