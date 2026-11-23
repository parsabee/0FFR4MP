// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! **Unlockables**: the showroom the main menu's UNLOCKABLES goes to, where
//! the types of car to drive are shown and picked: sports cars (so far only
//! the one, in its own paint), and muscle cars and crossovers, none of which
//! can be driven yet, each shown blacked out.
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
//! over it: UNLOCKABLES, and at the foot a wheel of the types of car
//! ([`crate::wheel`]), the one shown in its band, with arrows either side of
//! it for its paints, Left and Right; and in the top-right corner, where the
//! pause button stands while driving, a U-turn sign for going back. The car
//! shown, if it can be driven, is the car driven. About two and a half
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
    ShowroomCar, SHOWROOM_BOB, SHOWROOM_CARS, SHOWROOM_FACING, SHOWROOM_FADE, SHOWROOM_FALL,
    SHOWROOM_HOVER, SHOWROOM_IN, SHOWROOM_LOOK_DOWN, SHOWROOM_LOOK_UP, SHOWROOM_RISE,
    SHOWROOM_SPIN,
};
use crate::title::{rise, Title};
use crate::wheel::Wheel;

/// When, from the key, the world moves on under the camera: at the top of its
/// rise.
const SWAP: f32 = SHOWROOM_FALL[0];

/// The showroom, from UNLOCKABLES on the main menu until BACK has brought the
/// main menu back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Showroom {
    /// Seconds since UNLOCKABLES was pressed, up to [`SHOWROOM_IN`].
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
    /// The car shown, in its paint: the one driven, if it can be.
    pub(crate) shown: Pick,
    /// The wheel of the types of car ([`crate::wheel`]), the one shown in
    /// its band.
    pub(crate) wheel: Wheel,
    /// The main menu BACK goes back to, once it has been pressed: further on
    /// along the road, its drone's view and its traffic.
    pub(crate) next: Option<Title>,
}

impl Showroom {
    /// The showroom, the car to stand `s` along the road, the camera to turn
    /// from looking the drone's way to the showroom's (`headings`), the car
    /// `shown` shown.
    pub(crate) fn new(s: f64, headings: [f64; 2], shown: Pick) -> Self {
        Self {
            going: 0.0,
            leaving: None,
            there: false,
            s,
            headings,
            aspect: 16.0 / 9.0,
            clock: 0.0,
            shown,
            wheel: Wheel::new(SHOWROOM_CARS.len(), shown.car),
            next: None,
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
    }
}

/// A car to drive in a paint of its own: which type of [`SHOWROOM_CARS`],
/// and which of its paints. To begin with, the first type that can be
/// driven (the muscle car), in its own paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pick {
    /// The type of car.
    pub(crate) car: usize,
    /// Its paint.
    pub(crate) paint: usize,
}

impl Default for Pick {
    fn default() -> Self {
        let car = SHOWROOM_CARS
            .iter()
            .position(|car| car.locked.is_none())
            .unwrap_or(0);
        Self { car, paint: 0 }
    }
}

impl Pick {
    /// The type of car's row in [`SHOWROOM_CARS`].
    fn row(self) -> Option<&'static ShowroomCar> {
        SHOWROOM_CARS.get(self.car)
    }

    /// How many paints the type comes in.
    pub(crate) fn paints(self) -> usize {
        self.row().map_or(1, |car| car.paints.max(1))
    }

    /// Whether none of the type can be driven yet.
    pub(crate) fn locked(self) -> bool {
        self.row().is_some_and(|car| car.locked.is_some())
    }

    /// The type `car` in its first paint, or this pick if it is that type.
    pub(crate) fn to(self, car: usize) -> Self {
        if car == self.car {
            self
        } else {
            Self { car, paint: 0 }
        }
    }

    /// The same type `step` paints on (back if negative), round from the
    /// last to the first.
    pub(crate) fn repainted(self, step: isize) -> Self {
        let paint = (self.paint as isize + step).rem_euclid(self.paints() as isize);
        Self {
            paint: paint as usize,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    /// The showroom `going` seconds on the way there.
    fn at(going: f32) -> Showroom {
        Showroom {
            going,
            ..Showroom::new(0.0, [0.0; 2], Pick::default())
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
        let mut show = Showroom::new(0.0, [0.0; 2], Pick::default());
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
        // To begin with, the muscle car, the one that can be driven, in its
        // own paint; another type in its first; and through their paints: so
        // far only the one each.
        let muscle = Pick::default();
        assert_eq!(muscle, Pick { car: 1, paint: 0 });
        assert_eq!(muscle.to(0), Pick { car: 0, paint: 0 });
        assert_eq!(muscle.to(1), muscle);
        assert_eq!(
            (muscle.repainted(1), muscle.repainted(-1)),
            (muscle, muscle)
        );
        // The sports cars and the crossovers stand in blacked out, each a
        // shape of its own.
        assert!(!muscle.locked() && muscle.to(0).locked() && muscle.to(2).locked());
        let stand_ins: Vec<_> = SHOWROOM_CARS.iter().map(|car| car.locked).collect();
        assert_eq!(stand_ins, [Some("sports_car2.glb"), None, Some("suv.glb")]);
        let names: Vec<&str> = SHOWROOM_CARS.iter().map(|car| car.name).collect();
        assert_eq!(names, ["SPORTS CARS", "MUSCLE CARS", "CROSSOVERS"]);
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
