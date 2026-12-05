// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! Records Offramp to numbered PNG frames, for the README's GIF.
//!
//! The real game (the same modules the binary builds) runs against an
//! **offscreen** Metal renderer at a fixed timestep, and every few frames the
//! rendered image is read back and written out. No window or screen capture is
//! involved, so it runs from a plain terminal. The tests' autopilot drives
//! (`src/autopilot.rs`): it keeps to a lane clear of the cars ahead, and steers
//! into another by holding Left or Right, as a player would, and steers
//! itself round the road's curves.
//! Traffic is seeded, so the same command records the same frames.
//!
//! The clip shows a curve. The session starts as far into the curves' ramp as
//! they go (`config::CURVE_RAMP_SECONDS`), so the road curves sharply and soon,
//! and recording starts once the car is about to turn into the first curve
//! after the opening fade, replaying after any crash along the way.
//!
//! ```sh
//! cargo run --release -p offramp --example record_demo -- <out-dir> [phase]
//! ```
//!
//! With a `phase` (`dawn`, `morning`, `noon`, `afternoon`, `dusk` or `night`, as
//! for the game's `--time-of-day` flag) the clip is recorded at that time of day;
//! without one the day cycles as in the game, from the afternoon.
//!
//! `scripts/record-gif.sh` runs this and assembles `docs/images/offramp.gif`.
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

use std::path::PathBuf;

use stickshift_core::driver::{drive_frame, Loop};
use stickshift_core::input::Key;
use stickshift_core::FIXED_DT_DURATION;
#[cfg(target_os = "macos")]
use stickshift_render::MetalRenderer;
#[cfg(target_os = "macos")]
use stickshift_render_api::RenderDevice;

use autopilot::Autopilot;
use daytime::{Phase, TimeOfDay};
use game::CarRunner;

/// Rendered frame size, in pixels (the GIF is scaled down from this).
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
/// Simulated frames before recording may start: past the title screen's
/// fade-in, once the speed has ramped up and traffic is busy.
const WARM_UP_FRAMES: u32 = 150;
/// Recording starts once the road this far ahead of the car curves: the car
/// turns into the curve a second or two into the clip.
const CURVE_LEAD: f64 = 40.0;
/// Give up waiting for a curve after this many frames, and record anyway.
const WARM_UP_LIMIT: u32 = 60 * 90;
/// Simulated frames to record (at 60 per second): a 4-second loop.
const RECORD_FRAMES: u32 = 60 * 4;
/// Keep every `STRIDE`th frame: 60 / 3 = 20 frames per second in the GIF.
const STRIDE: u32 = 3;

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
    let time_of_day = match std::env::args().nth(2) {
        None => TimeOfDay::Cycle,
        Some(name) => match <Phase as clap::ValueEnum>::from_str(&name, true) {
            Ok(phase) => TimeOfDay::Fixed(phase),
            Err(_) => {
                eprintln!("error: unknown phase `{name}`");
                std::process::exit(1);
            }
        },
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
    let mut game = CarRunner::new()
        .with_time_of_day(time_of_day)
        .with_session_seconds(config::CURVE_RAMP_SECONDS);
    lp.init_once(&mut game, &mut renderer);

    let mut pilot = Autopilot::new();
    let mut held: Option<Key> = None;
    let mut written = 0;
    let mut lane_changes = 0;
    let mut start: Option<u32> = None;
    for frame in 0.. {
        // Start recording once the warm-up is over and a curve is coming up.
        if start.is_none()
            && frame >= WARM_UP_FRAMES
            && game.state == game::GameState::Playing
            && (game.road.curvature(game.s + CURVE_LEAD) != 0.0 || frame >= WARM_UP_LIMIT)
        {
            start = Some(frame);
        }
        if start.is_some_and(|start| frame >= start + RECORD_FRAMES) {
            break;
        }
        // Tap Space on the first frame to start the run, and after a crash to
        // replay; otherwise hold the key the autopilot steers with, if any.
        let lane = pilot.lane();
        let key = if frame == 0 || game.state == game::GameState::GameOver {
            Some(Key::Space)
        } else {
            match pilot.steer(&game, lp.scene.world()) {
                s if s < 0.0 => Some(Key::Left),
                s if s > 0.0 => Some(Key::Right),
                _ => None,
            }
        };
        if start.is_some() && pilot.lane() != lane {
            lane_changes += 1;
        }
        if key != held {
            if let Some(old) = held {
                lp.input.release_key(old);
            }
            if let Some(new) = key {
                lp.input.press_key(new);
            }
            held = key;
        }

        drive_frame(&mut lp, &mut game, &mut renderer, FIXED_DT_DURATION);

        if start.is_some_and(|start| (frame - start).is_multiple_of(STRIDE)) {
            let mut pixels = renderer.read_pixels().expect("an offscreen frame");
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2); // BGRA -> RGBA
            }
            let path = out.join(format!("frame_{written:04}.png"));
            image::save_buffer(&path, &pixels, WIDTH, HEIGHT, image::ColorType::Rgba8)
                .expect("write a frame");
            written += 1;
        }
    }
    println!(
        "wrote {written} frames ({lane_changes} lane changes) to {}",
        out.display()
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
