// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! A driver for the tests and the demo recorder. It picks a traffic lane to be
//! in, and steers there by holding Left or Right as a player would, so
//! everything it does goes through the game's own input and the car's own
//! handling.
//!
//! It is not part of the game: the binary does not build it.
//!
//! # Choosing a lane
//!
//! Each step it tries a few plans over the next [`HORIZON`] seconds: head for
//! each lane, now or after a short wait. For each plan it predicts how the car
//! would move across the road (its sideways speed easing toward the target,
//! limited by the tyres' grip) and how the traffic would close in. It then
//! picks the plan that stays clear longest, preferring to keep its lane and to
//! move sooner. A plan that waits is not acted on yet; the next step plans
//! again.
//!
//! # Steering
//!
//! Toward the lane, it aims for a heading that closes on the lane's centre. It
//! steers toward that heading, allowing for the turn the wheels will still add
//! as they come back. Near the centre it lets go and the car's straightening
//! assist settles it.

use std::cmp::Reverse;

use stickshift_ecs::hecs::World;
use stickshift_math::glam::Vec2;

use crate::assets::pick_model;
use crate::components::{Obstacle, TrafficVariant};
use crate::config::{GRIP, LANES, STEER_RAMP_SECONDS, WHEELBASE};
use crate::game::CarRunner;
use crate::lanes;
use crate::traffic::{lane_speed, Driver};
use crate::vehicle::CarState;

/// How far ahead each plan is checked against the traffic, in seconds.
const HORIZON: f32 = 2.0;
/// The time step plans are checked at, in seconds.
const PLAN_STEP: f32 = 0.05;
/// The waits a plan may start with, in plan steps.
const WAITS: [u32; 7] = [0, 2, 4, 6, 9, 12, 16];
/// Room kept between the cars, in world units, on top of their bodies.
const ROOM: Vec2 = Vec2::new(0.3, 0.8);
/// How fast the autopilot closes on its lane's centre: the sideways speed it
/// aims for, per unit it is off the centre, per second.
const CLOSING_RATE: f32 = 4.0;
/// The sine of the steepest heading it steers to.
const STEEPEST: f32 = 0.35;
/// The share of the tyres' grip the plans count on.
const GRIP_SHARE: f32 = 0.7;
/// Within this many units of the lane's centre, the autopilot lets go.
const SETTLED: f32 = 0.2;
/// How far the car's heading may be from the one it wants, in radians,
/// before it steers further.
const SLACK: f32 = 0.01;

/// The autopilot's memory: the lane it is driving to.
#[derive(Debug, Clone)]
pub(crate) struct Autopilot {
    lane: usize,
}

/// A traffic car as the planner sees it: where it is across the road and
/// where it is heading across it, how far ahead of the player it is, its speed
/// and the half extents of its body.
struct Traffic {
    x: f32,
    lane_x: f32,
    ahead: f32,
    speed: f32,
    half: Vec2,
}

impl Autopilot {
    /// An autopilot heading for the middle lane.
    pub(crate) fn new() -> Self {
        Self { lane: LANES / 2 }
    }

    /// The lane it is driving to. (The demo recorder counts lane changes with
    /// it; the tests do not use it.)
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn lane(&self) -> usize {
        self.lane
    }

    /// The steering to hold this step for `game`'s car among the traffic in
    /// `world`: `-1` for Left, `1` for Right, `0` for neither.
    pub(crate) fn steer(&mut self, game: &CarRunner, world: &World) -> f32 {
        let traffic: Vec<Traffic> = world
            .query::<(&Obstacle, &TrafficVariant, &Driver)>()
            .iter()
            .filter_map(|(_, (_, variant, driver))| {
                let model = pick_model(&game.traffic_cars, variant.0)?;
                Some(Traffic {
                    x: driver.car.offset,
                    lane_x: driver.line(driver.lane),
                    ahead: (driver.s - game.s) as f32,
                    speed: driver.speed,
                    half: model.footprint,
                })
            })
            .collect();
        self.plan(game, &traffic);
        self.steering(game)
    }

    /// Choose the lane to drive to (see the module docs).
    fn plan(&mut self, game: &CarRunner, traffic: &[Traffic]) {
        // Ranked by how long the plan stays clear, then by keeping the lane, then
        // by moving sooner.
        let rank = |lane: usize, wait: u32| {
            let clear = self.clear_for(game, traffic, lane, wait);
            (clear, lane == self.lane, Reverse(wait))
        };
        // An exit-only lane is no place to be: out of it, and never into it.
        let joinable = lanes::joinable(&game.road, game.s + 40.0);
        let mut best = (rank(self.lane, 0), self.lane);
        if !joinable[self.lane] {
            best.0 .0 = 0;
        }
        for lane in (0..LANES).filter(|lane| joinable[*lane]) {
            for wait in WAITS {
                let candidate = (rank(lane, wait), lane);
                if candidate.0 > best.0 {
                    best = candidate;
                }
            }
        }
        // Act only on a plan that moves now; one that waits is planned again
        // next step.
        let ((_, _, Reverse(wait)), lane) = best;
        if wait == 0 {
            self.lane = lane;
        }
    }
}

impl Autopilot {
    /// How many plan steps the car stays clear of every traffic car if it
    /// keeps heading for its current lane for `wait` steps and then heads for
    /// `lane` (up to the whole [`HORIZON`]).
    fn clear_for(&self, game: &CarRunner, traffic: &[Traffic], lane: usize, wait: u32) -> u32 {
        let speed = game.current_speed();
        let body = game.player_car.footprint;
        let mut x = game.car.offset;
        let mut sideways = speed * game.car.heading.sin();
        let steps = (HORIZON / PLAN_STEP) as u32;
        for step in 0..steps {
            let target = CarRunner::lane_x(if step < wait { self.lane } else { lane });
            let want = (CLOSING_RATE * (target - x)).clamp(-STEEPEST * speed, STEEPEST * speed);
            let most = GRIP * GRIP_SHARE * PLAN_STEP;
            sideways += (want - sideways).clamp(-most, most);
            x += sideways * PLAN_STEP;

            // Turned, the car reaches further across the road.
            let sin = (sideways / speed).clamp(-1.0, 1.0);
            let reach = body.x * (1.0 - sin * sin).sqrt() + body.y * sin.abs();
            let t = (step + 1) as f32 * PLAN_STEP;
            // The rails close in through an interchange: running into them
            // ends the plan as a car would.
            let rails = lanes::rails(&game.road, game.s + f64::from(speed * t));
            if !rails.clears(x, reach) {
                return step;
            }
            // Traffic drives on at its speed, and drifts toward its lane.
            let hit = traffic.iter().any(|car| {
                let ahead = car.ahead - (speed - car.speed) * t;
                let drift = lane_speed(car.speed) * t;
                let car_x = car.x + (car.lane_x - car.x).clamp(-drift, drift);
                ahead.abs() < body.y + car.half.y + ROOM.y
                    && (car_x - x).abs() < reach + car.half.x + ROOM.x
            });
            if hit {
                return step;
            }
        }
        steps
    }

    /// The steering that takes the car to its lane (see the module docs).
    fn steering(&self, game: &CarRunner) -> f32 {
        let speed = game.current_speed();
        let off = CarRunner::lane_x(self.lane) - game.car.offset;
        let car = &game.car;
        if off.abs() < SETTLED && car.heading.abs() < 0.05 {
            return 0.0;
        }
        let want = (CLOSING_RATE * off / speed)
            .clamp(-STEEPEST, STEEPEST)
            .asin();
        // The turn against the road the wheels will still add while they come
        // back to where letting go settles them: straight on a straight, and in
        // a curve the angle that follows it.
        let lock = CarState::lock(speed);
        let curvature = game.road.curvature(game.s) as f32;
        let follow = (curvature * WHEELBASE).atan() / lock;
        let turning = |wheel: f32| speed * (wheel * lock).tan() / WHEELBASE;
        let coming = car.heading
            + (turning(car.wheel) - turning(follow))
                * (car.wheel - follow).abs()
                * STEER_RAMP_SECONDS
                / 2.0;
        let error = want - coming;
        if error > SLACK {
            1.0
        } else if error < -SLACK {
            -1.0
        } else {
            0.0
        }
    }
}
