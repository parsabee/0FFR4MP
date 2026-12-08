// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The **title**: how a session opens, up to the moment the player has the car.
//!
//! On black, Stick Shift Engine's logo fades up and away; then OFF-RAMP's
//! sign fades up. The black then lifts on the freeway seen from a drone
//! hovering beside it, swaying a little, looking back down the road at the
//! traffic coming up it toward it and past. Low on the screen the main menu
//! comes up (DRIVE, HANDBOOK, CARS, SETTINGS), and from then on its keys are
//! taken. Nothing skips any of it. SETTINGS fades the sign and the main menu
//! over to the settings, a green SETTINGS sign over a list of their toggles,
//! and BACK (or Escape) fades back.
//!
//! DRIVE sends the car in. It comes up its lane from far back down the
//! road, fast, passes the drone and slows to the run's speed, while the drone
//! swings round and falls in behind it as the chase camera. One second after
//! the key ([`TITLE_DRIVE_IN`]) the run begins and the player has the car.
//!
//! This module is the timing and the motion, pure functions of a [`Title`]:
//! how opaque each part is when, where the drone sways, where the car is along
//! the road through the drive-in and how far the camera has gone over from the
//! drone to the chase. [`crate::game`] keeps the world for the drone's view and
//! the traffic moving through it, and draws the camera through the motion
//! here; [`crate::hud`] draws the logos and the main menu at the opacities
//! here.
//!
//! Only a session's first run opens with it. A replay after a crash starts
//! straight away, as it always has; and the tests and the smoke run, which
//! want a run at once, are built without it.

use crate::menu::{Choice, MainChoice, SettingsChoice};
use crate::wheel::Wheel;

use crate::config::{
    DRONE_ENTRY, DRONE_FOLLOW_FROM, DRONE_PASS, DRONE_SWAY, DRONE_VIEW, TITLE_BETWEEN,
    TITLE_DRIVE_IN, TITLE_ENGINE, TITLE_LEAD, TITLE_LOGO_IN, TITLE_OUT, TITLE_PROMPT, TITLE_REVEAL,
    TITLE_SETTINGS_FADE,
};

/// When the engine's logo begins to fade up.
const ENGINE_UP: f32 = TITLE_LEAD;
/// When it begins to fade away.
const ENGINE_AWAY: f32 = ENGINE_UP + TITLE_ENGINE[0] + TITLE_ENGINE[1];
/// When the game's sign begins to fade up.
const SIGN_UP: f32 = ENGINE_AWAY + TITLE_ENGINE[2] + TITLE_BETWEEN;
/// When the black begins to lift on the drone's view.
const REVEAL: f32 = SIGN_UP + TITLE_LOGO_IN + TITLE_REVEAL[0];
/// When the main menu begins to fade up, and its keys are taken.
const PROMPT: f32 = REVEAL + TITLE_REVEAL[1] + TITLE_PROMPT[0];

/// `0` before `from`, `1` from `over` after it, easing in and out between.
pub(crate) fn rise(time: f32, from: f32, over: f32) -> f32 {
    if over <= 0.0 {
        return if time >= from { 1.0 } else { 0.0 };
    }
    let t = ((time - from) / over).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The title of a session's first run: how far along it is, and where along
/// the road the run will begin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Title {
    /// Seconds since the game came up.
    pub(crate) clock: f32,
    /// Where along the road the run begins: where the car is as the player
    /// takes it.
    pub(crate) start: f64,
    /// The lane the car comes in down, and drives on from.
    pub(crate) lane: usize,
    /// Seconds since the start key, once it has been pressed.
    pub(crate) drive_in: Option<f32>,
    /// How many traffic cars have been brought back to the far end of the
    /// drone's view, each from its own hash.
    pub(crate) loops: u64,
    /// Whether the whoosh of the car going by the drone has been played.
    pub(crate) whooshed: bool,
    /// The main menu: a wheel of its choices ([`crate::wheel`]).
    pub(crate) wheel: Wheel,
    /// The settings: a list of their choices, kept as it was turned while
    /// they fade away.
    pub(crate) settings: Wheel,
    /// Whether the settings are open, in the main menu's place.
    pub(crate) settings_open: bool,
    /// How far over to the settings the main menu has faded, `0` to `1`,
    /// evenly.
    pub(crate) settings_fade: f32,
}

impl Title {
    /// The title of a run that begins `start` along the road in `lane`.
    pub(crate) fn new(start: f64, lane: usize) -> Self {
        Self {
            clock: 0.0,
            start,
            lane,
            drive_in: None,
            loops: 0,
            whooshed: false,
            wheel: Wheel::new(MainChoice::ALL.len(), 0),
            settings: Wheel::list(SettingsChoice::shown().len(), 0),
            settings_open: false,
            settings_fade: 0.0,
        }
    }

    /// Open the settings in the main menu's place, their first choice in the
    /// band.
    pub(crate) fn open_settings(&mut self) {
        self.settings = Wheel::list(SettingsChoice::shown().len(), 0);
        self.settings_open = true;
    }

    /// Close the settings, back to the main menu.
    pub(crate) fn close_settings(&mut self) {
        self.settings_open = false;
    }

    /// Fade `dt` seconds on toward whichever is open, the settings or the
    /// main menu, and turn the settings' wheel.
    pub(crate) fn step_settings(&mut self, dt: f32) {
        let toward = if self.settings_open { 1.0 } else { 0.0 };
        let step = dt / TITLE_SETTINGS_FADE;
        self.settings_fade += (toward - self.settings_fade).clamp(-step, step);
        self.settings.advance(dt);
    }

    /// How far over to the settings the main menu has faded: `0` the main
    /// menu, `1` the settings, easing in and out between.
    pub(crate) fn settings_shown(&self) -> f32 {
        rise(self.settings_fade, 0.0, 1.0)
    }

    /// The settings' choice picked: the one in their wheel's band.
    #[cfg(test)]
    pub(crate) fn setting(&self) -> SettingsChoice {
        SettingsChoice::shown()[self.settings.picked()]
    }

    /// The main menu's choice picked: the one in its wheel's band.
    #[cfg(test)]
    pub(crate) fn choice(&self) -> MainChoice {
        MainChoice::ALL[self.wheel.picked()]
    }

    /// Where along the road the drone hovers: [`DRONE_PASS`] short of where
    /// the run begins, so the car is that far past it as the player takes it.
    pub(crate) fn drone_s(&self) -> f64 {
        self.start - f64::from(DRONE_PASS)
    }

    /// Where along the road the car comes in from, and waits, unseen, until
    /// the start key: [`DRONE_ENTRY`] back down the road from the drone.
    pub(crate) fn entry_s(&self) -> f64 {
        self.drone_s() - f64::from(DRONE_ENTRY)
    }

    /// The far end of the drone's view down the road, past the fog: where
    /// the world it sees is kept from, and where traffic comes in.
    pub(crate) fn far_s(&self) -> f64 {
        self.drone_s() - f64::from(DRONE_VIEW)
    }

    /// How opaque the engine's logo is.
    pub(crate) fn engine_logo(&self) -> f32 {
        rise(self.clock, ENGINE_UP, TITLE_ENGINE[0])
            * (1.0 - rise(self.clock, ENGINE_AWAY, TITLE_ENGINE[2]))
    }

    /// How opaque the black over the drone's view is: all of it until the
    /// sign is up, then lifting.
    pub(crate) fn black(&self) -> f32 {
        1.0 - rise(self.clock, REVEAL, TITLE_REVEAL[1])
    }

    /// How opaque the game's sign is: fading up on black, and away as the car
    /// comes in.
    pub(crate) fn sign(&self) -> f32 {
        rise(self.clock, SIGN_UP, TITLE_LOGO_IN) * self.staying()
    }

    /// How opaque the main menu is: fading up once the view is clear, and
    /// away as the car comes in.
    pub(crate) fn prompt(&self) -> f32 {
        rise(self.clock, PROMPT, TITLE_PROMPT[1]) * self.staying()
    }

    /// How much of the sign and the main menu is left as the car comes in:
    /// all of it until the start key, then fading over [`TITLE_OUT`].
    fn staying(&self) -> f32 {
        self.drive_in
            .map_or(1.0, |seconds| 1.0 - rise(seconds, 0.0, TITLE_OUT))
    }

    /// Whether the start key is taken: once the main menu begins to come
    /// up, and not again once it has been.
    pub(crate) fn ready(&self) -> bool {
        self.clock >= PROMPT && self.drive_in.is_none()
    }

    /// How far through the drive-in it is, `0` at the start key to `1` as the
    /// player takes the car; `None` before the key.
    pub(crate) fn progress(&self) -> Option<f32> {
        self.drive_in
            .map(|seconds| (seconds / TITLE_DRIVE_IN).clamp(0.0, 1.0))
    }

    /// Where along the road the car is at `progress` through the drive-in,
    /// and how fast it goes there, coming in to `speed` as the player takes
    /// it: from [`Self::entry_s`] to [`Self::start`], slowing evenly all the
    /// way. It comes in fast, out of the haze far down the road at well over a
    /// hundred units a second, and slows as hard as it takes to be at `speed`
    /// as it gets there.
    pub(crate) fn car(&self, progress: f32, speed: f32) -> (f64, f32) {
        let t = f64::from(progress.clamp(0.0, 1.0));
        let seconds = f64::from(TITLE_DRIVE_IN);
        let cruise = f64::from(speed) * seconds;
        let rest = (self.start - self.entry_s()) - cruise;
        let s = self.entry_s() + cruise * t + rest * (1.0 - (1.0 - t) * (1.0 - t));
        let rate = f64::from(speed) + rest * 2.0 * (1.0 - t) / seconds;
        (s, rate as f32)
    }

    /// How far through the drive-in the car goes by the drone, coming in to
    /// `speed` ([`Self::car`]): where it is level with it.
    pub(crate) fn passing(&self, speed: f32) -> f32 {
        let cruise = f64::from(speed) * f64::from(TITLE_DRIVE_IN);
        let rest = (self.start - self.entry_s()) - cruise;
        let to = self.drone_s() - self.entry_s();
        // `entry + cruise·t + rest·(2t − t²) = drone`, the root in `0..1`.
        let t = if rest.abs() < 1e-9 {
            to / cruise
        } else {
            let b = cruise + 2.0 * rest;
            (b - (b * b - 4.0 * rest * to).max(0.0).sqrt()) / (2.0 * rest)
        };
        t.clamp(0.0, 1.0) as f32
    }

    /// When, from launch, the engine's logo is gone: the title's traffic is up
    /// by then.
    pub(crate) const fn engine_gone_at() -> f32 {
        ENGINE_AWAY + TITLE_ENGINE[2]
    }

    /// How far the camera has gone over from the drone to the chase camera's
    /// place behind the car at `progress` through the drive-in: none until
    /// [`DRONE_FOLLOW_FROM`], easing over to all of it at the end, where it
    /// is moving with the chase camera.
    pub(crate) fn follow(progress: f32) -> f32 {
        rise(progress, DRONE_FOLLOW_FROM, 1.0 - DRONE_FOLLOW_FROM)
    }

    /// How far the drone's long lens has widened to the chase camera's at
    /// `progress`: from as the car sets off to a little past halfway, so the
    /// car is never drawn huge as it comes by the drone, all of it well before
    /// the end, where the chase camera takes over.
    pub(crate) fn widen(progress: f32) -> f32 {
        rise(progress, 0.1, 0.5)
    }

    /// How far the drone's look has turned from the road to the car at
    /// `progress`: quickly, as the car is the first thing that moves, and
    /// already about where it looks.
    pub(crate) fn on_the_car(progress: f32) -> f32 {
        rise(progress, 0.0, 0.15)
    }

    /// The drone's sway as it hovers, now: how far along the road, across it
    /// and up from where it hovers ([`DRONE_SWAY`]).
    pub(crate) fn sway(&self) -> [f32; 3] {
        DRONE_SWAY.map(|[reach, period, phase]| {
            reach * (std::f32::consts::TAU * self.clock / period + phase).sin()
        })
    }

    /// When, from launch, the start key is first taken.
    #[cfg(test)]
    pub(crate) const fn prompt_at() -> f32 {
        PROMPT
    }

    /// When, from launch, the black begins to lift: where a title quit back
    /// to from a run begins, the sign up on black.
    pub(crate) const fn reveal_at() -> f32 {
        REVEAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title at `clock` seconds from launch.
    fn at(clock: f32) -> Title {
        Title {
            clock,
            ..Title::new(0.0, 1)
        }
    }

    #[test]
    fn the_engines_logo_then_the_games_sign_on_black_then_the_view_then_the_main_menu() {
        // Black to begin with.
        let first = at(0.0);
        assert_eq!(first.black(), 1.0);
        assert_eq!(
            (first.engine_logo(), first.sign(), first.prompt()),
            (0.0, 0.0, 0.0)
        );
        // The engine's logo up and held, on black, nothing else.
        let held = at(ENGINE_UP + TITLE_ENGINE[0] + 0.5 * TITLE_ENGINE[1]);
        assert_eq!(held.engine_logo(), 1.0);
        assert_eq!((held.black(), held.sign(), held.prompt()), (1.0, 0.0, 0.0));
        // Gone before the game's sign comes up: never the two at once.
        for step in 0..2000 {
            let title = at(step as f32 * 0.005);
            assert!(
                title.engine_logo() == 0.0 || title.sign() == 0.0,
                "at {}: both logos at once",
                title.clock
            );
            assert!(
                title.black() == 1.0 || title.engine_logo() == 0.0,
                "at {}: the engine's logo over the view",
                title.clock
            );
        }
        // The sign up on black before the black begins to lift.
        let sign = at(REVEAL);
        assert_eq!((sign.sign(), sign.black(), sign.prompt()), (1.0, 1.0, 0.0));
        // Then the view, clear before the main menu comes up.
        let clear = at(PROMPT);
        assert_eq!(
            (clear.black(), clear.sign(), clear.prompt()),
            (0.0, 1.0, 0.0)
        );
        let up = at(PROMPT + TITLE_PROMPT[1]);
        assert_eq!(up.prompt(), 1.0);
        // About six seconds in all.
        assert!((5.0..7.5).contains(&(PROMPT + TITLE_PROMPT[1])), "{PROMPT}");
    }

    #[test]
    fn the_start_key_is_taken_once_the_main_menu_comes_up_and_only_once() {
        assert!(!at(PROMPT - 0.01).ready(), "nothing skips the opening");
        assert!(at(PROMPT).ready());
        let mut title = at(PROMPT + 3.0);
        assert!(title.ready());
        title.drive_in = Some(0.0);
        assert!(!title.ready(), "the car is already coming");
        // The sign and the main menu fade away as it comes in.
        title.drive_in = Some(TITLE_OUT * 0.5);
        assert!((0.0..1.0).contains(&title.sign()) && title.sign() > 0.0);
        title.drive_in = Some(TITLE_OUT);
        assert_eq!((title.sign(), title.prompt()), (0.0, 0.0));
    }

    #[test]
    fn the_car_comes_in_from_behind_the_drone_past_it_to_the_start_at_the_runs_speed() {
        let title = Title::new(500.0, 1);
        for speed in crate::config::START_SPEEDS {
            let (from, fast) = title.car(0.0, speed);
            assert_eq!(from, title.entry_s());
            assert!(from < title.drone_s(), "from back down the road");
            assert!(fast > 2.0 * speed, "{speed}: in fast ({fast})");
            let (to, arrived) = title.car(1.0, speed);
            assert!((to - title.start).abs() < 1e-9, "{speed}: to the start");
            assert!(to > title.drone_s(), "past the drone");
            assert!(
                (arrived - speed).abs() < 1e-4,
                "{speed}: at the run's speed"
            );
            // Forward all the way, slowing all the way.
            let (mut was, mut rate) = (from, fast);
            for step in 1..=100 {
                let (s, now) = title.car(step as f32 / 100.0, speed);
                assert!(s > was, "{speed}: forward");
                assert!(now <= rate + 1e-4, "{speed}: never faster");
                (was, rate) = (s, now);
            }
        }
    }

    #[test]
    fn it_goes_by_the_drone_where_it_is_level_with_it() {
        let title = Title::new(500.0, 1);
        for speed in crate::config::START_SPEEDS {
            let at = title.passing(speed);
            assert!((0.3..0.95).contains(&at), "{speed}: at {at}");
            let (s, _) = title.car(at, speed);
            assert!(
                (s - title.drone_s()).abs() < 1e-3,
                "{speed}: {s} for {}",
                title.drone_s()
            );
        }
        // The engine's logo is gone before the game's sign comes up.
        assert!(Title::engine_gone_at() < SIGN_UP && Title::engine_gone_at() > ENGINE_AWAY);
        assert_eq!(at(Title::engine_gone_at()).engine_logo(), 0.0);
    }

    #[test]
    fn the_camera_leaves_the_drone_late_and_arrives_moving_with_the_chase() {
        assert_eq!(Title::follow(0.0), 0.0);
        assert_eq!(Title::follow(DRONE_FOLLOW_FROM), 0.0);
        assert_eq!(Title::follow(1.0), 1.0);
        // Easing in at the end: no jolt as the chase camera takes over.
        let near = Title::follow(0.999);
        assert!(1.0 - near < 1e-4, "{near}");
        assert_eq!(Title::on_the_car(0.15), 1.0);
        assert_eq!(Title::widen(0.0), 0.0);
        assert_eq!(Title::widen(0.6), 1.0);
    }

    #[test]
    fn the_drone_sways_a_little_and_never_still() {
        let mut moved = 0.0f32;
        let mut was = at(0.0).sway();
        for step in 1..600 {
            let sway = at(step as f32 * 0.05).sway();
            for (axis, (now, before)) in sway.iter().zip(was).enumerate() {
                assert!(now.abs() <= DRONE_SWAY[axis][0] + 1e-6);
                moved = moved.max((now - before).abs());
            }
            was = sway;
        }
        assert!(moved > 0.0 && moved < 0.05, "gently: {moved} a step");
    }
}
