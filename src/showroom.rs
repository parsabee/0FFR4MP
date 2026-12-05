// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The showroom**: where the main menu's CARS and
//! HANDBOOK go ([`Room`]). The move there and back is the same for both, and
//! so is the place: only what stands over it differs.
//!
//! **Unlockables**: the showroom the main menu's CARS goes to, where
//! the paints the car comes in are shown and picked ([`CAR_PAINTS`]): its
//! own, yellow with black stripes, to begin with, and the rest unlocked by
//! the best score of any run, each shown blacked out until then, a hint to
//! unlocking it hung under the sign; the last of them, the rival's, its name
//! hidden too.
//!
//! From the drone's view the camera looks up into the sky and rises into it.
//! At the top of its rise, out of its sight, the world moves on under it to a
//! stretch of three-lane road further along, picked at random, with no
//! traffic on it ([`crate::game`]). The camera comes down to the road there
//! still looking up, and looks down at the car: in the middle lane, floating
//! a hair over the road, turning slowly, the camera in front of it looking
//! back down the road at it as the drone looks back down the road at the
//! traffic. Up in the sky, where nothing on the ground is in its view, it
//! turns from the drone's way to the showroom's. The showroom's signs come up
//! over it: CARS, and at the foot a wheel of the paints
//! ([`crate::wheel`]), the one shown in its band; and in the top-right
//! corner, where the pause button stands while driving, a U-turn sign for
//! going back. The paint shown, if it is unlocked, is the paint driven. About two and a half
//! seconds from the key to the car ([`SHOWROOM_IN`]).
//!
//! The U-turn sign, or Escape, plays it the other way: the camera looks up and
//! rises, the world moves on to a freeway with its traffic and a drone's view
//! of its own, and it comes down to the drone's place and looks back down the
//! road at the main menu.
//!
//! This module is the timing and the motion, pure functions of a
//! [`Showroom`]: how far through the move it is, how far the camera has
//! looked up, risen, turned and looked down, how opaque the menus are, and how
//! the car floats and turns. [`crate::game`] moves the world and points the
//! camera; [`crate::hud`] draws the signs.

use crate::config::{
    CAR_PAINTS, SHOWROOM_BOB, SHOWROOM_FACING, SHOWROOM_FADE, SHOWROOM_FALL, SHOWROOM_HOVER,
    SHOWROOM_IN, SHOWROOM_LOOK_DOWN, SHOWROOM_LOOK_UP, SHOWROOM_RISE, SHOWROOM_SPIN,
};
use crate::handbook::PAGES;
use crate::pager::Pager;
use crate::title::{rise, Title};
use crate::wheel::Wheel;

/// What the showroom is for: which of the main menu's buttons went there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Room {
    /// CARS: the car's paints, picked on a wheel.
    Unlockables,
    /// HANDBOOK: the game's rules, a page at a time
    /// ([`crate::handbook`]).
    Handbook,
}

/// When, from the key, the world moves on under the camera: at the top of its
/// rise.
const SWAP: f32 = SHOWROOM_FALL[0];

/// The showroom, from CARS on the main menu until BACK has brought the
/// main menu back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Showroom {
    /// Seconds since CARS was pressed, up to [`SHOWROOM_IN`].
    pub(crate) going: f32,
    /// Seconds since BACK was pressed, up to [`SHOWROOM_IN`], once it has
    /// been.
    pub(crate) leaving: Option<f32>,
    /// Whether the world is at the showroom: from the top of the rise on the
    /// way there to the top of it on the way back.
    pub(crate) there: bool,
    /// Where along the road the car stands.
    pub(crate) s: f64,
    /// The ways the camera looks, level, as headings: the drone's (on the
    /// way back, the next drone's) and the showroom's, at the car.
    pub(crate) headings: [f64; 2],
    /// The view's width over its height.
    pub(crate) aspect: f32,
    /// Seconds since the world moved on to the showroom: the car's own clock.
    pub(crate) clock: f32,
    /// The paint shown, by its row of [`CAR_PAINTS`]: the one driven, if it
    /// is unlocked.
    pub(crate) shown: usize,
    /// The wheel of the paints ([`crate::wheel`]), the one shown in its
    /// band.
    pub(crate) wheel: Wheel,
    /// The main menu BACK goes back to, once it has been pressed: further on
    /// along the road, its drone's view and its traffic.
    pub(crate) next: Option<Title>,
    /// What it is for.
    pub(crate) room: Room,
    /// The handbook's pages ([`crate::pager`]), the one shown.
    pub(crate) pager: Pager,
}

impl Showroom {
    /// The showroom, the car to stand `s` along the road, the camera to turn
    /// from looking the drone's way to the showroom's (`headings`), the paint
    /// `shown` shown, for `room`.
    pub(crate) fn new(s: f64, headings: [f64; 2], shown: usize, room: Room) -> Self {
        Self {
            going: 0.0,
            leaving: None,
            there: false,
            s,
            headings,
            aspect: 16.0 / 9.0,
            clock: 0.0,
            shown,
            wheel: Wheel::new(CAR_PAINTS.len(), shown),
            next: None,
            room,
            pager: Pager::new(PAGES.len()),
        }
    }

    /// How far along the way there the camera is, in seconds from the key:
    /// forward on the way there, and back on the way back.
    pub(crate) fn along(&self) -> f32 {
        self.leaving
            .map_or(self.going, |seconds| SHOWROOM_IN - seconds)
            .clamp(0.0, SHOWROOM_IN)
    }

    /// When, along the way there, the world moves on under the camera.
    pub(crate) const fn swap_at() -> f32 {
        SWAP
    }

    /// Whether the world is due to move on under the camera: on the way there
    /// once it is at the top of its rise, and on the way back as it gets back
    /// up there.
    pub(crate) fn due(&self) -> bool {
        self.there == (self.along() < SWAP)
    }

    /// How far the camera has looked up from the drone's view into the sky.
    pub(crate) fn looked_up(&self) -> f32 {
        rise(self.along(), SHOWROOM_LOOK_UP[0], SHOWROOM_LOOK_UP[1])
    }

    /// How far up into the sky the camera is, of the way up: rising from the
    /// drone, all of it at the top, and falling to the road at the showroom.
    pub(crate) fn risen(&self) -> f32 {
        let along = self.along();
        if along < SWAP {
            rise(along, SHOWROOM_RISE[0], SHOWROOM_RISE[1])
        } else {
            1.0 - rise(along, SHOWROOM_FALL[0], SHOWROOM_FALL[1])
        }
    }

    /// How far the camera has turned from the drone's way to the showroom's:
    /// only up in the sky, from when it has looked up to when it begins to
    /// look down.
    pub(crate) fn turned(&self) -> f32 {
        let up = SHOWROOM_LOOK_UP[0] + SHOWROOM_LOOK_UP[1];
        rise(self.along(), up, SHOWROOM_LOOK_DOWN[0] - up)
    }

    /// The way the camera looks, level, as a heading: the drone's, turning
    /// the shorter way round to the showroom's ([`Self::turned`]).
    pub(crate) fn looking(&self) -> f64 {
        use std::f64::consts::{PI, TAU};
        let [drone, showroom] = self.headings;
        let turn = (showroom - drone + PI).rem_euclid(TAU) - PI;
        drone + turn * f64::from(self.turned())
    }

    /// How far it has looked down from the sky at the car.
    pub(crate) fn looked_down(&self) -> f32 {
        rise(self.along(), SHOWROOM_LOOK_DOWN[0], SHOWROOM_LOOK_DOWN[1])
    }

    /// How opaque the main menu is: fading away as the camera begins to look
    /// up, and back up as it has looked down again.
    pub(crate) fn menu(&self) -> f32 {
        1.0 - rise(self.along(), 0.0, SHOWROOM_FADE)
    }

    /// How opaque the showroom's signs are: fading up as the camera has
    /// looked down at the car, and away as it begins to look up again.
    pub(crate) fn signs(&self) -> f32 {
        rise(self.along(), SHOWROOM_IN - SHOWROOM_FADE, SHOWROOM_FADE)
    }

    /// Whether the showroom's keys are taken: once the camera has looked down
    /// at the car, until BACK.
    pub(crate) fn ready(&self) -> bool {
        self.going >= SHOWROOM_IN && self.leaving.is_none()
    }

    /// Whether BACK has brought the main menu back.
    pub(crate) fn gone(&self) -> bool {
        self.leaving.is_some_and(|seconds| seconds >= SHOWROOM_IN)
    }

    /// The car's heading against the road: turning slowly all the while it is
    /// there, at [`SHOWROOM_FACING`] as the camera has looked down at it.
    pub(crate) fn car_heading(&self) -> f32 {
        let since = self.clock - (SHOWROOM_IN - SWAP);
        (SHOWROOM_FACING + SHOWROOM_SPIN * since).rem_euclid(std::f32::consts::TAU)
    }

    /// How far over the road the car floats: a hair, bobbing gently.
    pub(crate) fn lift(&self) -> f32 {
        let [reach, period] = SHOWROOM_BOB;
        SHOWROOM_HOVER + reach * (std::f32::consts::TAU * self.clock / period).sin()
    }

    /// Advance its clocks `dt` seconds: the way there or the way back, each
    /// counted in steps so that the whole of it always gets there exactly,
    /// and the car's, while it is there.
    pub(crate) fn advance(&mut self, dt: f32) {
        let on = |seconds: f32| {
            let now = seconds + dt;
            if now >= SHOWROOM_IN - 1e-4 {
                SHOWROOM_IN
            } else {
                now
            }
        };
        match self.leaving {
            Some(seconds) => self.leaving = Some(on(seconds)),
            None => self.going = on(self.going),
        }
        if self.there {
            self.clock += dt;
        }
        self.wheel.advance(dt);
        self.pager.advance(dt);
    }
}

/// How many paints the car comes in ([`CAR_PAINTS`]).
pub(crate) const PAINTS: usize = CAR_PAINTS.len();

/// How the car's paints unlock this launch: each at the best score
/// [`CAR_PAINTS`] gives it, unless `--unlock-at` gives it another, and any
/// `--unlock` names unlocked whatever the best.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unlocks {
    /// The best score that unlocks each paint, by its row of [`CAR_PAINTS`].
    pub(crate) at: [u64; PAINTS],
    /// Whether each is unlocked whatever the best.
    pub(crate) given: [bool; PAINTS],
}

impl Default for Unlocks {
    fn default() -> Self {
        Self {
            at: CAR_PAINTS.map(|paint| paint.unlock_at),
            given: [false; PAINTS],
        }
    }
}

impl Unlocks {
    /// Whether the paint `paint` (its row of [`CAR_PAINTS`]) is unlocked with
    /// a best score of `best`.
    pub(crate) fn unlocked(&self, paint: usize, best: u64) -> bool {
        paint < PAINTS && (self.given[paint] || best >= self.at[paint])
    }

    /// Whether the paint `paint` is hidden, with a best score of `best`: a
    /// hidden one, still locked, stands on the wheel as
    /// [`HIDDEN_PAINT`](crate::config::HIDDEN_PAINT), not as its ribbon.
    pub(crate) fn hidden(&self, paint: usize, best: u64) -> bool {
        CAR_PAINTS
            .get(paint)
            .is_some_and(|row| row.hidden && !self.unlocked(paint, best))
    }

    /// While the paint `paint` is locked, with a best score of `best`, the
    /// word hinting how to unlock it: the score it takes ([`score_word`]).
    /// None for a hidden one.
    pub(crate) fn hint(&self, paint: usize, best: u64) -> Option<String> {
        CAR_PAINTS
            .get(paint)
            .filter(|row| !row.hidden && !self.unlocked(paint, best))
            .map(|_| score_word(self.at[paint]))
    }

    /// Every hint the paints can show this launch, whatever the best.
    pub(crate) fn hints(&self) -> impl Iterator<Item = String> + '_ {
        (0..PAINTS)
            .filter(|&paint| !CAR_PAINTS[paint].hidden && !self.given[paint] && self.at[paint] > 0)
            .map(|paint| score_word(self.at[paint]))
    }
}

/// A score as a locked paint's hint has it: in thousands (`10K`, `2.5K`),
/// millions (`1.2M`) or billions, to a tenth, rounded up so it never asks
/// for less than it takes; or as it is, under a thousand.
pub(crate) fn score_word(score: u64) -> String {
    for (unit, letter) in [(1_000_000_000, 'B'), (1_000_000, 'M'), (1_000, 'K')] {
        if score >= unit {
            let tenths = score.div_ceil(unit / 10);
            return if tenths.is_multiple_of(10) {
                format!("{}{letter}", tenths / 10)
            } else {
                format!("{}.{}{letter}", tenths / 10, tenths % 10)
            };
        }
    }
    score.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    /// The showroom `going` seconds on the way there.
    fn at(going: f32) -> Showroom {
        Showroom {
            going,
            ..Showroom::new(0.0, [0.0; 2], 0, Room::Unlockables)
        }
    }

    #[test]
    fn it_looks_up_rises_comes_down_and_looks_down_in_two_and_a_half_seconds() {
        let start = at(0.0);
        assert_eq!(
            (start.looked_up(), start.risen(), start.looked_down()),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(start.menu(), 1.0);
        assert_eq!(start.signs(), 0.0);
        // Looking up before it rises, and well up before it is any height.
        let early = at(SHOWROOM_RISE[0]);
        assert!(early.looked_up() > 0.4 && early.risen() == 0.0);
        // At the top, all the way up, looking up, nothing of the menus.
        let top = at(SWAP);
        assert_eq!((top.looked_up(), top.risen()), (1.0, 1.0));
        assert_eq!(top.looked_down(), 0.0);
        assert_eq!((top.menu(), top.signs()), (0.0, 0.0));
        // Down to the road still looking up, more up than down, before it
        // looks down at the car.
        let down = at(SHOWROOM_FALL[0] + SHOWROOM_FALL[1]);
        assert_eq!(down.risen(), 0.0);
        assert!(down.looked_down() < 0.4, "{}", down.looked_down());
        let end = at(SHOWROOM_IN);
        assert_eq!(
            (end.looked_down(), end.turned(), end.signs()),
            (1.0, 1.0, 1.0)
        );
        assert!((SHOWROOM_IN - 2.5).abs() < 1e-6);
        // Its height never jumps: the world moves on at the top, standing still.
        let mut was = 0.0;
        for step in 1..=150 {
            let now = at(step as f32 * DT).risen();
            assert!((now - was).abs() < 0.05, "at step {step}: {was} to {now}");
            was = now;
        }
    }

    #[test]
    fn the_world_moves_on_at_the_top_both_ways_and_back_plays_it_backwards() {
        let mut show = Showroom::new(0.0, [0.0; 2], 0, Room::Handbook);
        let mut swaps = 0;
        while !show.ready() {
            show.advance(DT);
            if show.due() {
                assert!((show.along() - SWAP).abs() <= DT + 1e-5);
                assert!(show.risen() > 0.995, "at the top");
                show.there = true;
                swaps += 1;
            }
        }
        assert_eq!((swaps, show.going), (1, SHOWROOM_IN), "there, exactly");
        assert!(show.there);
        let coming = |going: f32| at(going);
        show.leaving = Some(0.0);
        assert!(!show.ready(), "BACK pressed");
        let mut seconds = 0.0;
        while !show.gone() {
            show.advance(DT);
            seconds += DT;
            if show.due() {
                assert!(show.risen() > 0.995, "at the top");
                show.there = false;
                swaps += 1;
            }
            // The same move, the other way.
            let same = coming(SHOWROOM_IN - seconds.min(SHOWROOM_IN));
            assert!((show.risen() - same.risen()).abs() < 1e-3);
            assert!((show.looked_up() - same.looked_up()).abs() < 1e-3);
            assert!((show.menu() - same.menu()).abs() < 1e-3);
        }
        assert_eq!(swaps, 2);
        assert!(!show.there);
        assert_eq!((show.menu(), show.signs()), (1.0, 0.0));
    }

    #[test]
    fn the_car_floats_a_hair_over_the_road_and_turns_slowly() {
        let mut show = at(SWAP);
        show.there = true;
        let mut least = f32::MAX;
        let mut most = 0.0f32;
        let mut turn = 0.0f32;
        let mut was = show.car_heading();
        while show.clock < 20.0 {
            show.advance(DT);
            least = least.min(show.lift());
            most = most.max(show.lift());
            let step = (show.car_heading() - was).rem_euclid(std::f32::consts::TAU);
            assert!(step < 0.01, "gently: {step} a step");
            turn += step;
            was = show.car_heading();
            if show.going == SHOWROOM_IN && show.clock - DT < SHOWROOM_IN - SWAP {
                // As the camera has looked down at it, its front three
                // quarters to the camera behind it.
                assert!((show.car_heading() - SHOWROOM_FACING).abs() < 0.01);
            }
        }
        assert!(least > 0.05 && most < 0.2, "a hair over: {least}..{most}");
        assert!(turn > std::f32::consts::TAU, "once round in 20 s: {turn}");
    }

    #[test]
    fn each_paint_unlocks_at_its_best_score_and_the_last_is_the_rivals_hidden_till_then() {
        // Its own and white to begin with; then one at each of 15,000,
        // 20,000 and 30,000.
        let names: Vec<&str> = CAR_PAINTS.iter().map(|p| p.name).collect();
        assert_eq!(
            names,
            [
                "YELLOW/BLACK",
                "WHITE/BLACK",
                "BLUE/WHITE",
                "RED/WHITE",
                "GREEN/WHITE",
                "RIVAL"
            ]
        );
        let unlocks = Unlocks::default();
        assert_eq!(unlocks.at, [0, 0, 15_000, 20_000, 30_000, 50_000]);
        for (paint, row) in CAR_PAINTS.iter().enumerate() {
            assert!(unlocks.unlocked(paint, row.unlock_at), "{}", row.name);
            if row.unlock_at > 0 {
                assert!(!unlocks.unlocked(paint, row.unlock_at - 1), "{}", row.name);
                // While locked, a hint of one word; but the hidden one, none.
                match unlocks.hint(paint, row.unlock_at - 1) {
                    Some(word) => assert!(!word.is_empty() && !word.contains(' '), "{word:?}"),
                    None => assert!(row.hidden, "{}", row.name),
                }
            }
            assert_eq!(unlocks.hint(paint, row.unlock_at), None);
        }
        assert!(unlocks.unlocked(0, 0) && unlocks.unlocked(1, 0));
        assert!(!unlocks.unlocked(2, 14_999) && unlocks.unlocked(2, 15_000));
        let hints: Vec<Option<String>> = (0..PAINTS).map(|p| unlocks.hint(p, 0)).collect();
        assert_eq!(
            hints,
            [None, None, Some("15K"), Some("20K"), Some("30K"), None].map(|h| h.map(String::from))
        );
        // The last, the rival's (black, a yellow stripe), hidden until it is
        // unlocked, with no hint.
        let rival = PAINTS - 1;
        assert!(unlocks.hidden(rival, 49_999) && !unlocks.hidden(rival, 50_000));
        assert_eq!(unlocks.hint(rival, 0), None, "no hint");
        assert_eq!(CAR_PAINTS[rival].swatch(), ([31, 31, 31], [218, 167, 0]));
        assert!(
            (0..rival).all(|paint| !unlocks.hidden(paint, 0)),
            "the rest show"
        );
        // The car's own: yellow, black stripes.
        assert_eq!(CAR_PAINTS[0].swatch(), crate::config::CAR_OWN_COLOURS);
        assert!(!unlocks.unlocked(PAINTS, u64::MAX), "no such paint");
    }

    #[test]
    fn paints_can_be_given_and_their_scores_changed_and_the_hints_follow() {
        // Blue at 500, the rival's given (`--unlock-at blue=500 --unlock rival`).
        let mut unlocks = Unlocks::default();
        unlocks.at[2] = 500;
        unlocks.given[5] = true;
        assert!(!unlocks.unlocked(2, 499) && unlocks.unlocked(2, 500));
        assert_eq!(unlocks.hint(2, 0).as_deref(), Some("500"));
        assert!(
            unlocks.unlocked(5, 0) && !unlocks.hidden(5, 0),
            "given, so shown"
        );
        assert_eq!(unlocks.hint(5, 0), None);
        // The others as ever.
        assert!(!unlocks.unlocked(3, 19_999) && unlocks.unlocked(3, 20_000));
        // The hints the plate must fit: the locked, unhidden ones' scores.
        let hints: Vec<String> = unlocks.hints().collect();
        assert_eq!(hints, ["500", "20K", "30K"]);
    }

    #[test]
    fn a_hint_puts_the_score_in_thousands_or_millions_rounded_up() {
        for (score, word) in [
            (0, "0"),
            (500, "500"),
            (999, "999"),
            (1_000, "1K"),
            (2_500, "2.5K"),
            (2_501, "2.6K"),
            (10_000, "10K"),
            (70_000, "70K"),
            (100_000, "100K"),
            (1_000_000, "1M"),
            (1_250_000, "1.3M"),
            (3_000_000_000, "3B"),
        ] {
            assert_eq!(score_word(score), word, "{score}");
        }
    }

    #[test]
    fn it_turns_only_up_in_the_sky_and_the_shorter_way_round() {
        for step in 0..=150 {
            let show = at(step as f32 * DT);
            let turned = show.turned();
            if turned > 0.0 && turned < 1.0 {
                assert_eq!((show.looked_up(), show.looked_down()), (1.0, 0.0));
            }
        }
        let up = SHOWROOM_LOOK_UP[0] + SHOWROOM_LOOK_UP[1];
        assert_eq!(
            (at(up).turned(), at(SHOWROOM_LOOK_DOWN[0]).turned()),
            (0.0, 1.0)
        );
        // From just short of a whole turn round to just past none: a little,
        // the shorter way.
        let mut show = at(SHOWROOM_IN);
        show.headings = [6.2, 0.1];
        assert!((show.looking() - (6.2 + (0.1 + std::f64::consts::TAU - 6.2))).abs() < 1e-9);
        show.going = 0.0;
        assert_eq!(show.looking(), 6.2);
    }
}
