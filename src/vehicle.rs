// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The player's car in motion: a kinematic bicycle model, kept in the road's
//! frame, and the footprints the crash test compares.
//!
//! # The model
//!
//! A car goes where its front wheels point. Turned by an angle `δ`, they turn
//! the car at `v · tan δ / L` radians a second, for a speed `v` and a wheelbase
//! `L` ([`WHEELBASE`]). The car's heading `θ` against the road then splits its
//! speed into progress along the road, `v cos θ`, and drift across it,
//! `v sin θ`. That is the kinematic bicycle model, the usual first model of a
//! car. On a dry road it has no tyre slip, so the car goes exactly where it
//! points.
//!
//! Three limits keep it handling like a car:
//!
//! - **The wheels turn at a limited rate.** A held steering key turns them to
//!   full lock over [`STEER_RAMP_SECONDS`], and they come back as smoothly.
//! - **Grip limits the lock.** Turning at `δ` and speed `v` asks the tyres for
//!   `v² tan δ / L` of sideways acceleration, and they hold only [`GRIP`]. So
//!   full lock narrows as the car speeds up, to about a degree at top speed,
//!   and the car takes about as long to move across the road at any speed.
//! - **An assist lines the car up with the road.** With no key held, the
//!   wheels steer the car back to pointing down the road over about
//!   [`STRAIGHTEN_SECONDS`], as a driver would by counter-steering, through the
//!   same rate and grip limits. In a curve the road turns under the car, so the
//!   assist turns the car with it as well: let go in a curve and the car lines
//!   up with the curve and follows it round. It is what keeps keyboard
//!   steering forgiving.
//!
//! # A wet road
//!
//! On a wet road the car slides: where it goes (its course) lags where it
//! points (its heading). The gap, its [`slide`](CarState::slide), opens as the
//! car turns and closes again as the tyres catch the car up, with a time
//! constant that grows with how wet the road is and the square of the speed
//! ([`WET_SLIDE_SECONDS`], up to [`WET_SLIDE_MAX_SECONDS`]): slowly the car
//! barely slides, flat out it keeps going the old way for a moment after it
//! has turned, and boosted it drifts for a second. Past a speed, the tail
//! swings out as it slides ([`WET_SWING`]), turning the car further, and the
//! driver (or the assist) has to catch it: a fishtail. The swing is always a
//! share of the catching up, so a slide always settles. The front tyres lose
//! some grip too ([`WET_LOCK_LOSS`]), so the steering is less sharp. A dry
//! road (`wet` of `0`) is exactly the plain model.
//!
//! # The road's frame
//!
//! The car's state is relative to the road: its offset across it from the
//! centreline and its heading against the road's direction where the car is.
//! The game turns that into a world position and rotation through the road's
//! centreline ([`crate::road`]). In a curve the road turns under the car, so
//! the step takes the road's curvature `κ` at the car: driving `ds` along the
//! road turns the road's direction by `κ ds`, and the car's heading against it
//! falls by as much. A car off the centreline on the inside of the curve covers
//! more of the road per unit it drives (`ds = v cos θ / (1 − κ · offset)`), one
//! on the outside less. On a straight (`κ = 0`) both terms vanish, and the step
//! is exactly the plain model above.
//!
//! # Guardrails
//!
//! The guardrails stop the car. When its body would reach past a rail's inner
//! face, the car is held at the rail, and if it is turned into the rail it
//! swings along it over [`SCRAPE_ALIGN_SECONDS`]. [`Step::scraping`] reports
//! the contact. For the player that is a hit, which bumps the car off the rail
//! or, at speed, ends the run (the game's rule, [`crate::crash`]); traffic
//! never steers into a rail, so the hold is only ever a backstop for it.

#[cfg(test)]
use stickshift_math::glam::Quat;
use stickshift_math::glam::Vec2;

use crate::config::{
    GRIP, MAX_LOCK, SCRAPE_ALIGN_SECONDS, SPEED_MAX, STEER_RAMP_SECONDS, STRAIGHTEN_SECONDS,
    WET_LOCK_LOSS, WET_SLIDE_MAX_SECONDS, WET_SLIDE_SECONDS, WET_SWING, WET_SWING_SPEEDS,
    WHEELBASE,
};
use crate::lanes::Rails;

/// The car's state on the road. The default is a car at the centreline,
/// pointing down the road, with its wheels straight.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct CarState {
    /// How far the car's centre is across the road from its centreline, in
    /// world units: positive is right (`+X`).
    pub(crate) offset: f32,
    /// The car's heading against the road's direction, in radians: positive
    /// is turned right.
    pub(crate) heading: f32,
    /// How far the front wheels are turned, as a fraction of full lock at the
    /// current speed: `-1` full left, `1` full right.
    pub(crate) wheel: f32,
    /// How far the way it goes is turned from the way it points, in radians:
    /// positive is going right of where it points. Always `0` on a dry road;
    /// on a wet one it slides (see the module docs).
    pub(crate) slide: f32,
}

/// Which side of the road.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

/// What a [`CarState::step`] did besides change the state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Step {
    /// How far the car went along the road: along its centreline, which is
    /// the road's own measure of distance.
    pub(crate) progress: f32,
    /// The guardrail the car is against, if any.
    pub(crate) scraping: Option<Side>,
}

impl CarState {
    /// Full lock at `speed`, in radians: [`MAX_LOCK`], or less where the tyres
    /// could not hold the turn (see the module docs).
    pub(crate) fn lock(speed: f32) -> f32 {
        Self::lock_on(speed, 0.0)
    }

    /// Full lock at `speed` on a road `wet` (`0` dry to `1` soaked): less where
    /// the wet front tyres hold less ([`WET_LOCK_LOSS`]).
    pub(crate) fn lock_on(speed: f32, wet: f32) -> f32 {
        let grip = GRIP * (1.0 - WET_LOCK_LOSS * wet);
        let grip = (grip * WHEELBASE / (speed * speed).max(f32::EPSILON)).atan();
        grip.min(MAX_LOCK)
    }

    /// Which way the car is going against the road: its heading, turned by
    /// its slide.
    pub(crate) fn course(&self) -> f32 {
        self.heading + self.slide
    }

    /// Nudge the way the car is going by `angle` radians (positive to the
    /// right), as a puddle on a wet road does. It slides back into line as any
    /// slide does; on a dry road it never left it.
    pub(crate) fn nudge(&mut self, angle: f32) {
        self.slide += angle;
    }

    /// How fast the car is turning in the world at `speed`, in radians a
    /// second: positive turning right. Its wheels' turn alone, since the road
    /// turning under it changes its heading against the road, not in the world.
    pub(crate) fn turning(&self, speed: f32) -> f32 {
        speed * (self.wheel * Self::lock(speed)).tan() / WHEELBASE
    }

    /// The car's rotation against the road's direction, about `+Y`. The
    /// world rotation turns this by the road's own heading where the car is.
    #[cfg(test)]
    pub(crate) fn rotation(&self) -> Quat {
        // A positive rotation about `+Y` turns the forward `-Z` toward `-X`, to
        // the left; the heading is positive to the right.
        Quat::from_rotation_y(-self.heading)
    }

    /// Advance the car one step of `dt` seconds at `speed`, with `steer` held:
    /// `-1` for left, `1` for right, `0` for neither, on road of `curvature`
    /// (positive turning right, `0` on a straight). `half` is the car body's
    /// half width and half length, which the guardrails' faces `rails` stop.
    pub(crate) fn step(
        &mut self,
        steer: f32,
        speed: f32,
        curvature: f32,
        half: Vec2,
        rails: Rails,
        dt: f32,
    ) -> Step {
        self.step_aiming(steer, 0.0, speed, curvature, half, rails, 0.0, dt)
    }

    /// [`Self::step`], but with no key held the assist straightens the car
    /// toward `aim` against the road rather than down it: along the lane of a
    /// ramp leaving the road, so the car follows it off as it follows the
    /// road's curves. And on a road `wet` from `0` (dry) to `1` (soaked), on
    /// which the car slides (see the module docs).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_aiming(
        &mut self,
        steer: f32,
        aim: f32,
        speed: f32,
        curvature: f32,
        half: Vec2,
        rails: Rails,
        wet: f32,
        dt: f32,
    ) -> Step {
        let lock = Self::lock_on(speed, wet);

        // Turn the wheels toward where the driver wants them: the held key's
        // full lock, or the assist's angle. They turn at a limited rate.
        let target = if steer != 0.0 {
            steer.clamp(-1.0, 1.0)
        } else {
            self.straightening(aim, speed, lock, curvature)
        };
        let most = dt / STEER_RAMP_SECONDS;
        self.wheel += (target - self.wheel).clamp(-most, most);

        // Turn the car. On a wet road the way it goes lags behind: the slide
        // opens as it turns, the tail swings it on, and the tyres close the
        // slide again. Then let the road turn under it as it drives along.
        let turn = speed * (self.wheel * lock).tan() / WHEELBASE * dt;
        self.heading += turn;
        let (catch_up, swing) = slide_response(speed, wet);
        if catch_up > 0.0 {
            self.slide -= turn;
            let tail = swing * (dt / catch_up).min(1.0) * self.slide;
            self.heading -= tail;
            self.slide += tail;
            self.slide *= (-dt / catch_up).exp();
        } else {
            self.slide = 0.0;
        }
        let along = speed * self.course().cos() / (1.0 - curvature * self.offset);
        self.heading -= curvature * along * dt;
        self.offset += speed * self.course().sin() * dt;
        let progress = along * dt;

        let scraping = self.guardrails(half, rails, dt);
        // A rail stops a slide into it.
        if scraping.is_some() {
            self.slide = 0.0;
        }
        Step { progress, scraping }
    }

    /// The wheel position, as a fraction of `lock`, that turns the car back to
    /// pointing `aim` against the road (`0`, down it) over
    /// [`STRAIGHTEN_SECONDS`] at `speed`, on road of `curvature`: the turn that
    /// straightens it against the road, plus the turn that keeps up with the
    /// road turning under it.
    fn straightening(&self, aim: f32, speed: f32, lock: f32, curvature: f32) -> f32 {
        let along = speed * self.heading.cos() / (1.0 - curvature * self.offset);
        let rate = (aim - self.heading) / STRAIGHTEN_SECONDS + curvature * along;
        let angle = (rate * WHEELBASE / speed.max(f32::EPSILON)).atan();
        (angle / lock).clamp(-1.0, 1.0)
    }

    /// Keep a car with body `half` (half width, half length) off the
    /// guardrails, whose faces are `rails`, swinging it along a rail it is
    /// turned into. Returns the rail it is against, if any.
    fn guardrails(&mut self, half: Vec2, rails: Rails, dt: f32) -> Option<Side> {
        let (side, toward, face) = if self.offset + reach(half, self.heading) > rails.right {
            (Side::Right, 1.0, rails.right)
        } else if self.offset - reach(half, self.heading) < rails.left {
            (Side::Left, -1.0, rails.left)
        } else {
            return None;
        };
        if self.heading * toward > 0.0 {
            self.heading *= (-dt / SCRAPE_ALIGN_SECONDS).exp();
        }
        self.offset = face - toward * reach(half, self.heading);
        Some(side)
    }
}

/// How a car at `speed` slides on a road `wet` (`0` dry to `1` soaked): the
/// time constant over which the tyres close a slide, in seconds (`0` on a dry
/// road: none opens), and the share of that closing the tail swings into
/// turning the car further instead (see the module docs).
pub(crate) fn slide_response(speed: f32, wet: f32) -> (f32, f32) {
    if wet <= 0.0 {
        return (0.0, 0.0);
    }
    let fast = speed / SPEED_MAX;
    let catch_up = (WET_SLIDE_SECONDS * wet * fast * fast).min(WET_SLIDE_MAX_SECONDS);
    let (slow, quick) = WET_SWING_SPEEDS;
    let swing = WET_SWING * wet * ((speed - slow) / (quick - slow)).clamp(0.0, 1.0);
    (catch_up, swing)
}

/// How far a car body of `half` (half width, half length) turned to `heading`
/// reaches across the road from its centre.
pub(crate) fn reach(half: Vec2, heading: f32) -> f32 {
    half.x * heading.cos() + half.y * heading.sin().abs()
}

/// A car's footprint on the road: a box around its centre, turned with it.
/// The crash test asks whether two footprints overlap.
///
/// Footprints live in the road's frame, where the cars' states do: `X` across
/// the road from its centreline and `Y` back down the road (so the car ahead
/// has the smaller `Y`, as world `Z` does on a straight road toward `-Z`). In a
/// curve that frame bends with the road, which shifts a car's corners by about
/// `κ ℓ² / 2` for a car of length `ℓ`: under a centimetre on the road's
/// tightest curve, far inside the room traffic keeps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Footprint {
    /// The car's centre in the road's frame: `(offset, back down the road)`.
    pub(crate) centre: Vec2,
    /// Half its width and half its length.
    pub(crate) half: Vec2,
    /// Its heading against the road's direction, in radians: positive is
    /// turned right.
    pub(crate) heading: f32,
}

impl Footprint {
    /// The footprint of a car `offset` across the road and `ahead` along it
    /// (from wherever the frame is measured), with body `half`, turned to
    /// `heading` against the road.
    pub(crate) fn at(offset: f32, ahead: f32, half: Vec2, heading: f32) -> Self {
        Self {
            centre: Vec2::new(offset, -ahead),
            half,
            heading,
        }
    }

    /// The footprint's own axes in the road's frame: across it to its right,
    /// and along it toward its front.
    fn axes(&self) -> (Vec2, Vec2) {
        let (sin, cos) = self.heading.sin_cos();
        (Vec2::new(cos, sin), Vec2::new(sin, -cos))
    }

    /// How far the footprint reaches from its centre along unit `axis`.
    fn radius(&self, axis: Vec2) -> f32 {
        let (across, along) = self.axes();
        self.half.x * axis.dot(across).abs() + self.half.y * axis.dot(along).abs()
    }

    /// Whether this footprint overlaps `other`. Two boxes are apart exactly
    /// when one of their four axes separates them (the separating axis
    /// theorem); touching edges do not count as overlapping.
    pub(crate) fn overlaps(&self, other: &Footprint) -> bool {
        let (a1, a2) = self.axes();
        let (b1, b2) = other.axes();
        let between = other.centre - self.centre;
        [a1, a2, b1, b2]
            .into_iter()
            .all(|axis| between.dot(axis).abs() < self.radius(axis) + other.radius(axis))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GUARDRAIL_POST_HALF, GUARDRAIL_X};
    use crate::config::{SPEED, SPEED_MAX};
    use stickshift_core::FIXED_DT;

    /// A car body about the size of the game's: 0.65 by 1.425 half extents.
    const HALF: Vec2 = Vec2::new(0.65, 1.425);
    /// Speeds across the run's range, from its start to its cap.
    const SPEEDS: [f32; 4] = [SPEED, 22.0, 30.0, SPEED_MAX];

    /// Run `car` for `seconds` at `speed` with `steer` held, returning every
    /// step's report.
    fn drive(car: &mut CarState, steer: f32, speed: f32, seconds: f32) -> Vec<Step> {
        let steps = (seconds / FIXED_DT).round() as usize;
        (0..steps)
            .map(|_| car.step(steer, speed, 0.0, HALF, Rails::default(), FIXED_DT))
            .collect()
    }

    #[test]
    fn with_no_key_held_the_car_drives_straight_down_the_middle() {
        let mut car = CarState::default();
        let steps = drive(&mut car, 0.0, 14.0, 5.0);
        assert_eq!(car, CarState::default());
        for step in steps {
            assert!((step.progress - 14.0 * FIXED_DT).abs() < 1e-6);
            assert_eq!(step.scraping, None);
        }
    }

    #[test]
    fn a_held_key_turns_the_wheels_over_a_moment_and_the_car_that_way() {
        for (steer, sign) in [(1.0, 1.0), (-1.0, -1.0)] {
            let mut car = CarState::default();
            car.step(steer, 14.0, 0.0, HALF, Rails::default(), FIXED_DT);
            assert!(
                car.wheel * sign > 0.0 && car.wheel.abs() < 0.2,
                "the wheels start to turn, not snap: {}",
                car.wheel
            );
            drive(&mut car, steer, 14.0, STEER_RAMP_SECONDS);
            assert_eq!(car.wheel, steer, "full lock after the ramp");
            drive(&mut car, steer, 14.0, 0.2);
            assert!(car.heading * sign > 0.0, "turned that way");
            assert!(car.offset * sign > 0.0, "and moving that way");
        }
    }

    #[test]
    fn steering_left_and_right_mirror_each_other() {
        let (mut left, mut right) = (CarState::default(), CarState::default());
        for frame in 0..90 {
            let steer = if frame < 40 { 1.0 } else { 0.0 };
            left.step(-steer, 20.0, 0.0, HALF, Rails::default(), FIXED_DT);
            right.step(steer, 20.0, 0.0, HALF, Rails::default(), FIXED_DT);
            assert!((left.offset + right.offset).abs() < 1e-5);
            assert!((left.heading + right.heading).abs() < 1e-6);
        }
    }

    #[test]
    fn grip_caps_the_turn_at_every_speed() {
        for speed in SPEEDS {
            let lock = CarState::lock(speed);
            assert!(lock > 0.0 && lock <= MAX_LOCK);
            let sideways = speed * speed * lock.tan() / WHEELBASE;
            assert!(
                sideways <= GRIP + 1e-3,
                "at {speed} u/s full lock asks {sideways} of the tyres"
            );
        }
        assert!(
            CarState::lock(45.0) < CarState::lock(14.0),
            "less lock at speed"
        );
        assert_eq!(
            CarState::lock(1.0),
            MAX_LOCK,
            "when slow, the wheels' own limit"
        );
    }

    #[test]
    fn crossing_a_lane_takes_about_as_long_at_any_speed() {
        // Grip, not speed, sets how fast the car can move across the road, so a
        // lane change stays possible as the run speeds up.
        let mut times = Vec::new();
        for speed in SPEEDS {
            let mut car = CarState::default();
            let mut t = 0.0;
            while car.offset < 3.0 {
                car.step(1.0, speed, 0.0, HALF, Rails::default(), FIXED_DT);
                t += FIXED_DT;
            }
            times.push(t);
        }
        let (fast, slow) = (
            times.iter().copied().fold(f32::INFINITY, f32::min),
            times.iter().copied().fold(0.0, f32::max),
        );
        assert!(slow < 1.0, "a lane takes {times:?} seconds");
        assert!(slow < fast * 1.5, "a lane takes {times:?} seconds");
    }

    #[test]
    fn let_go_and_the_car_straightens_up_without_swinging_past() {
        for speed in SPEEDS {
            let mut car = CarState::default();
            drive(&mut car, 1.0, speed, 0.3);
            let turned = car.heading;
            assert!(turned > 0.0);
            let mut least = turned;
            for _ in 0..(1.5 / FIXED_DT) as usize {
                car.step(0.0, speed, 0.0, HALF, Rails::default(), FIXED_DT);
                least = least.min(car.heading);
            }
            assert!(
                car.heading.abs() < 0.01 * turned,
                "at {speed} u/s the car is still turned {}",
                car.heading
            );
            assert!(
                least > -0.1 * turned,
                "at {speed} u/s it swung past straight to {least}"
            );
            assert!(car.wheel.abs() < 0.01, "and the wheels are straight");
        }
    }

    #[test]
    fn the_guardrail_stops_the_car_and_the_drive_goes_on() {
        for (steer, side) in [(1.0, Side::Right), (-1.0, Side::Left)] {
            for speed in SPEEDS {
                let mut car = CarState::default();
                let steps = drive(&mut car, steer, speed, 4.0);
                let inner = GUARDRAIL_X - GUARDRAIL_POST_HALF;
                assert!(
                    car.offset.abs() + reach(HALF, car.heading) <= inner + 1e-4,
                    "the body stays inside the rail"
                );
                assert_eq!(steps.last().unwrap().scraping, Some(side));
                assert!(
                    steps.iter().all(|s| s.progress > 0.0),
                    "the car keeps going down the road at {speed} u/s"
                );
                // Pressed into the rail, the car runs nearly along it.
                assert!(
                    car.heading.abs() < 0.25,
                    "at {speed} u/s the car is turned {} into the rail",
                    car.heading
                );
            }
        }
    }

    /// Run `car` on a road `wet` for `seconds` at `speed`, `steer` held for
    /// the first `held` of them and then let go, returning every step's
    /// state.
    fn drive_wet(
        car: &mut CarState,
        steer: f32,
        held: f32,
        speed: f32,
        wet: f32,
        seconds: f32,
    ) -> Vec<CarState> {
        let steps = (seconds / FIXED_DT).round() as usize;
        let wide = Rails {
            left: -100.0,
            right: 100.0,
        };
        (0..steps)
            .map(|i| {
                let key = if (i as f32) * FIXED_DT < held {
                    steer
                } else {
                    0.0
                };
                car.step_aiming(key, 0.0, speed, 0.0, HALF, wide, wet, FIXED_DT);
                *car
            })
            .collect()
    }

    #[test]
    fn on_a_dry_road_the_car_goes_exactly_where_it_points() {
        // Wet of zero is the plain model, bit for bit.
        for speed in SPEEDS {
            let (mut plain, mut dry) = (CarState::default(), CarState::default());
            for i in 0..240 {
                let steer = if i < 20 { 1.0 } else { 0.0 };
                let a = plain.step(steer, speed, 0.01, HALF, Rails::default(), FIXED_DT);
                let b = dry.step_aiming(
                    steer,
                    0.0,
                    speed,
                    0.01,
                    HALF,
                    Rails::default(),
                    0.0,
                    FIXED_DT,
                );
                assert_eq!(a, b);
                assert_eq!(plain, dry);
                assert_eq!(dry.slide, 0.0);
            }
        }
        // And a nudge on a dry road is gone at once.
        let mut car = CarState::default();
        car.nudge(0.05);
        car.step(0.0, SPEED_MAX, 0.0, HALF, Rails::default(), FIXED_DT);
        assert_eq!(car.slide, 0.0);
    }

    #[test]
    fn on_a_wet_road_the_car_slides_on_after_turning_the_more_the_faster() {
        // A lane change's tap of the key, then let go: the car points down
        // the road again, but on a wet road it is still going the old way,
        // and for longer the faster it goes.
        let drift_after = |speed: f32, wet: f32| {
            let mut car = CarState::default();
            let states = drive_wet(&mut car, 1.0, 0.2, speed, wet, 6.0);
            // From the moment, once the key is let go, it points within a
            // degree of down the road.
            let released = (0.2 / FIXED_DT).round() as usize;
            let straight = released
                + states[released..]
                    .iter()
                    .position(|s| s.heading.abs() < 0.0175 && s.wheel.abs() < 0.5)
                    .expect("straightens");
            let then = states[straight].offset;
            let most = states[straight..]
                .iter()
                .map(|s| (s.offset - then).abs())
                .fold(0.0, f32::max);
            let slide = states.iter().map(|s| s.slide.abs()).fold(0.0, f32::max);
            (most, slide)
        };
        let (slow, _) = drift_after(SPEED, 1.0);
        let (flat_out, slid) = drift_after(SPEED_MAX, 1.0);
        let (boosted, _) = drift_after(2.0 * SPEED_MAX, 1.0);
        let (dry, _) = drift_after(SPEED_MAX, 0.0);
        let (damp, _) = drift_after(SPEED_MAX, 0.4);
        assert!(slow < 0.25, "barely any slowly: {slow}");
        assert!(flat_out > 0.6, "flat out it slides on: {flat_out}");
        assert!(
            boosted > flat_out,
            "boosted, further: {boosted} vs {flat_out}"
        );
        assert!(dry < flat_out * 0.5, "dry, it stops where it points: {dry}");
        assert!(dry < damp && damp < flat_out, "damp, between: {damp}");
        assert!(
            slid.to_degrees() > 2.0,
            "a visible slide: {}°",
            slid.to_degrees()
        );
    }

    #[test]
    fn a_slide_always_settles_even_boosted_on_a_soaked_road() {
        for speed in SPEEDS.into_iter().chain([2.0 * SPEED_MAX]) {
            for held in [0.1, 0.3, 0.6] {
                let mut car = CarState::default();
                let states = drive_wet(&mut car, -1.0, held, speed, 1.0, 8.0);
                assert!(states
                    .iter()
                    .all(|s| s.slide.is_finite() && s.heading.abs() < 1.0));
                assert!(car.slide.abs() < 0.002, "at {speed}: slide {}", car.slide);
                assert!(
                    car.heading.abs() < 0.002,
                    "at {speed}: heading {}",
                    car.heading
                );
            }
        }
        // A puddle's nudge, with no key held: it drifts, and settles.
        let mut car = CarState::default();
        car.nudge(2f32.to_radians());
        let states = drive_wet(&mut car, 0.0, 0.0, SPEED_MAX, 1.0, 6.0);
        assert!(states[30].offset > 0.1, "nudged right, it drifts right");
        assert!(car.slide.abs() < 0.002 && car.heading.abs() < 0.002);
    }

    #[test]
    fn a_rail_stops_a_slide_into_it() {
        let mut car = CarState {
            offset: 3.8,
            slide: 0.1,
            ..CarState::default()
        };
        let mut scraped = false;
        for _ in 0..30 {
            let step = car.step_aiming(
                0.0,
                0.0,
                SPEED_MAX,
                0.0,
                HALF,
                Rails::default(),
                1.0,
                FIXED_DT,
            );
            if step.scraping == Some(Side::Right) {
                scraped = true;
                assert_eq!(car.slide, 0.0, "held at the rail, it slides no further");
            }
        }
        assert!(scraped);
    }

    #[test]
    fn a_car_turned_into_the_rail_swings_along_it() {
        let mut car = CarState {
            offset: 3.5,
            heading: 0.6,
            wheel: 0.0,
            ..CarState::default()
        };
        let steps = drive(&mut car, 0.0, 14.0, 0.5);
        assert!(steps.iter().any(|s| s.scraping == Some(Side::Right)));
        assert!(car.heading.abs() < 0.05, "still turned {}", car.heading);
        let inner = GUARDRAIL_X - GUARDRAIL_POST_HALF;
        assert!(
            (car.offset + reach(HALF, car.heading) - inner).abs() < 0.05,
            "running along the rail"
        );
    }

    #[test]
    fn footprints_overlap_only_where_the_bodies_meet() {
        let car = |x: f32, z: f32, heading: f32| Footprint::at(x, -z, HALF, heading);
        let here = car(0.0, 0.0, 0.0);
        assert!(here.overlaps(&car(0.0, 0.0, 0.0)), "the same spot");
        assert!(here.overlaps(&car(1.2, 2.5, 0.0)), "a corner each");
        assert!(!here.overlaps(&car(1.4, 0.0, 0.0)), "side by side, apart");
        assert!(!here.overlaps(&car(0.0, -2.9, 0.0)), "one behind the other");
        assert!(!here.overlaps(&car(3.0, 0.0, 0.0)), "a lane apart");

        // Turned, a car reaches across further: side by side and clear when
        // straight, its front corner meets the other car when turned toward it.
        let beside = car(1.4, 0.0, 0.0);
        assert!(!car(0.0, 0.0, 0.0).overlaps(&beside));
        assert!(car(0.0, 0.0, 0.4).overlaps(&beside));

        // And the test is the same either way round.
        for (a, b) in [
            (car(0.0, 0.0, 0.4), beside),
            (here, car(1.2, 2.5, 0.0)),
            (here, car(0.0, -2.9, 0.0)),
        ] {
            assert_eq!(a.overlaps(&b), b.overlaps(&a));
        }
    }

    /// The road's tightest curve, turning right.
    fn tight() -> f32 {
        crate::road::min_radius().recip() as f32
    }

    #[test]
    fn in_a_curve_letting_go_follows_it_round() {
        // Through the road's tightest curve, either way, a car lined up with the
        // road and left alone follows the curve round: the assist turns it with
        // the road, so it keeps its place across it and points along it.
        for speed in SPEEDS {
            for k in [tight(), -tight()] {
                let mut car = CarState::default();
                drive_curve(&mut car, 0.0, speed, k, 3.0);
                assert!(
                    car.offset.abs() < 0.1,
                    "held its line at {speed}: {}",
                    car.offset
                );
                assert!(
                    car.heading.abs() < 0.005,
                    "points along the road at {speed}"
                );
            }
        }
    }

    #[test]
    fn in_a_curve_letting_go_lines_the_car_up_with_it() {
        // Let go turned against the road in a curve, either way: the car turns
        // back to point along the curve, as it would on a straight.
        for speed in SPEEDS {
            for turned in [-0.08f32, 0.08] {
                let mut car = CarState {
                    heading: turned,
                    ..CarState::default()
                };
                drive_curve(&mut car, 0.0, speed, tight(), 2.0);
                assert!(
                    car.heading.abs() < 0.005,
                    "lined up at {speed} from {turned}"
                );
                assert!(
                    car.offset.abs() < 2.0,
                    "without wandering off: {}",
                    car.offset
                );
            }
        }
    }

    #[test]
    fn the_wheel_that_matches_the_curve_holds_the_line() {
        // Turned just enough to follow the road (tan δ = κ L), the car keeps
        // its place across the road through the curve.
        for speed in SPEEDS {
            let k = tight();
            let wheel = (k * WHEELBASE).atan() / CarState::lock(speed);
            assert!(wheel <= 1.0, "the curve is within the grip at {speed}");
            let mut car = CarState {
                wheel,
                ..CarState::default()
            };
            drive_curve(&mut car, wheel, speed, k, 2.0);
            assert!(
                car.offset.abs() < 0.05,
                "held its line at {speed}: {}",
                car.offset
            );
            assert!(car.heading.abs() < 0.01);
        }
    }

    #[test]
    fn the_inside_of_a_curve_covers_more_road() {
        let k = tight();
        let progress = |offset: f32| {
            let mut car = CarState {
                offset,
                wheel: (k * WHEELBASE).atan() / CarState::lock(20.0),
                ..CarState::default()
            };
            car.step(car.wheel, 20.0, k, HALF, Rails::default(), FIXED_DT)
                .progress
        };
        let (inside, centre, outside) = (progress(3.0), progress(0.0), progress(-3.0));
        assert!(inside > centre && centre > outside);
        // By the ratio of the radii.
        assert!((inside / centre - 1.0 / (1.0 - k * 3.0)).abs() < 1e-3);
    }

    /// Run `car` for `seconds` at `speed` with `steer` held on road of
    /// `curvature`.
    fn drive_curve(car: &mut CarState, steer: f32, speed: f32, curvature: f32, seconds: f32) {
        for _ in 0..(seconds / FIXED_DT).round() as usize {
            car.step(steer, speed, curvature, HALF, Rails::default(), FIXED_DT);
        }
    }
}
