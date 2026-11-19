// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The road's **centreline**: where the freeway goes.
//!
//! The road runs in straights and curves. A curve eases in and out: its
//! curvature ramps up linearly over a spiral, holds on an arc, and ramps back
//! down, the way real freeways are laid out (a clothoid transition), so the
//! steering a curve asks for builds and fades instead of switching on. Every
//! curve turns left or right by its own angle.
//!
//! # Wandering around one heading
//!
//! The road's heading never strays more than [`CURVE_HEADING_LIMIT_DEG`] from
//! the world's forward axis (`-Z`). A curve that would take it further turns
//! the other way, and the further the road already points off forward the
//! likelier the next curve bends it back. So the road wanders but keeps going
//! forward: its distance along the axis rises at least half as fast as its
//! length, which is what lets the engine's streaming, slotted along that axis,
//! carry on unchanged. The game streams the road in lots spaced along it, each
//! with the slot its middle falls in along the axis.
//!
//! # Curves grow over a session
//!
//! A session starts with long straights and gentle curves of about
//! [`CURVE_ANGLE_START_DEG`], and over [`CURVE_RAMP_SECONDS`] of driving the
//! curves come more often and turn further, up to [`CURVE_ANGLE_MAX_DEG`]. The
//! caller passes that progress when it asks for more road ([`Road::extend_to`]),
//! since the road is laid down ahead of the player as they go. Every curve is
//! wide enough to take at top speed with [`CURVE_GRIP_SHARE`] of the tyres'
//! grip, because the car has no brake: there is never a curve the player cannot
//! make.
//!
//! # Coordinates
//!
//! The road is laid out in its own plane coordinates, in `f64`: `x` across
//! (world `+X`) and `d` forward (world `-Z`), from where the session began. A
//! heading `θ` is measured from forward toward `+X`, so positive turns right,
//! and curvature is `dθ/ds` per unit of length `s`. World positions add the
//! floating-origin rebase's running shift ([`Road::rebase`]), which is why the
//! road itself never needs rebasing and why `s` is a plain number for the whole
//! session.
//!
//! # Determinism
//!
//! Each section (a straight and the curve after it) draws from its own
//! generator, seeded from the road's seed and the section's index, so the same
//! seed and the same progress lay the same road.

use std::collections::VecDeque;

use stickshift_math::glam::{DVec2, DVec3, Quat, Vec3};

use crate::config::{
    CURVE_ANGLE_MAX_DEG, CURVE_ANGLE_START_DEG, CURVE_GRIP_SHARE, CURVE_HEADING_LIMIT_DEG,
    CURVE_RADIUS_START_SCALE, CURVE_RAMP_SECONDS, CURVE_SPIRAL_MAX, CURVE_SPIRAL_MIN,
    CURVE_SPIRAL_SHARE, CURVE_START_STRAIGHT, CURVE_STRAIGHT_END, CURVE_STRAIGHT_START, GRIP,
    SPEED_MAX,
};
use crate::rng::{hash_u64, Rng};

/// Spacing of the stored samples along the road, in world units. Between
/// samples a position is integrated from the nearest one behind.
const STEP: f64 = 0.5;

/// How far the road reaches back from where the session begins: past
/// everything streamed or drawn behind the start (the terrain behind the
/// camera, the stream's first slot).
const START_BEHIND: f64 = 300.0;

/// The narrowest curve the road ever has: the radius a car at top speed takes
/// using [`CURVE_GRIP_SHARE`] of its grip (`v² / a`).
pub(crate) fn min_radius() -> f64 {
    f64::from(SPEED_MAX * SPEED_MAX / (CURVE_GRIP_SHARE * GRIP))
}

/// How far into the session's curve ramp `seconds` of driving is: `0` at the
/// start, `1` after [`CURVE_RAMP_SECONDS`].
pub(crate) fn ramp_progress(seconds: f32) -> f32 {
    if CURVE_RAMP_SECONDS <= 0.0 {
        return 1.0;
    }
    (seconds / CURVE_RAMP_SECONDS).clamp(0.0, 1.0)
}

/// A stretch of road whose curvature changes linearly along it: a straight
/// (`0 → 0`), an arc (`κ → κ`) or a spiral (`0 → κ` or `κ → 0`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    /// Where it starts along the road.
    s0: f64,
    /// Its length.
    len: f64,
    /// Curvature at its start and at its end.
    k0: f64,
    k1: f64,
    /// Heading at its start.
    theta0: f64,
}

impl Piece {
    fn end(&self) -> f64 {
        self.s0 + self.len
    }

    /// Curvature `t` along it.
    fn curvature(&self, t: f64) -> f64 {
        self.k0 + (self.k1 - self.k0) * (t / self.len)
    }

    /// Heading `t` along it: the integral of the curvature.
    fn heading(&self, t: f64) -> f64 {
        self.theta0 + self.k0 * t + (self.k1 - self.k0) * t * t / (2.0 * self.len)
    }
}

/// One stored point of the centreline.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    /// Plane position: `x` across, `d` forward.
    at: DVec2,
    /// Heading there.
    theta: f64,
}

/// The road's pose at a point along it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pose {
    /// Plane position: `x` across (world `+X`), `d` forward (world `-Z`).
    pub(crate) at: DVec2,
    /// Heading, from forward toward `+X`.
    pub(crate) theta: f64,
    /// Curvature: positive turns right.
    pub(crate) curvature: f64,
}

impl Pose {
    /// Across the road to the right, in the plane.
    pub(crate) fn right(&self) -> DVec2 {
        DVec2::new(self.theta.cos(), -self.theta.sin())
    }

    /// The plane point `across` to the right of the centreline here.
    pub(crate) fn beside(&self, across: f64) -> DVec2 {
        self.at + self.right() * across
    }
}

/// The plane direction a heading points.
fn direction(theta: f64) -> DVec2 {
    DVec2::new(theta.sin(), theta.cos())
}

/// The road: the pieces laid so far and the centreline sampled along them, from
/// a little behind the player to beyond everything the game draws.
#[derive(Debug, Clone)]
pub(crate) struct Road {
    /// Seed for the curves.
    seed: u64,
    /// The pieces still in use, in order along the road.
    pieces: VecDeque<Piece>,
    /// The centreline every [`STEP`] along the road, from `samples_from`.
    samples: VecDeque<Sample>,
    /// The global index of `samples[0]`: it sits at `samples_from * STEP`.
    samples_from: i64,
    /// Sections laid so far (a straight and the curve after it each).
    sections: u64,
    /// The floating-origin rebase's running shift: world = plane + shift.
    shift: DVec3,
}

impl Road {
    /// A road through the origin, pointing forward: a straight from
    /// [`START_BEHIND`] behind it to [`CURVE_START_STRAIGHT`] ahead, before the
    /// first curve.
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            seed,
            pieces: VecDeque::from([Piece {
                s0: -START_BEHIND,
                len: START_BEHIND + f64::from(CURVE_START_STRAIGHT),
                k0: 0.0,
                k1: 0.0,
                theta0: 0.0,
            }]),
            samples: VecDeque::from([Sample {
                at: DVec2::new(0.0, -START_BEHIND),
                theta: 0.0,
            }]),
            samples_from: (-START_BEHIND / STEP).round() as i64,
            sections: 0,
            shift: DVec3::ZERO,
        }
        .sampled()
    }

    /// The same road with its samples covering every piece laid.
    fn sampled(mut self) -> Self {
        self.sample_to(self.end());
        self
    }

    /// Whether the stretch of road held covers `s`.
    pub(crate) fn holds(&self, s: f64) -> bool {
        s >= self.start() && s <= self.end()
    }

    /// Where the road laid so far ends.
    pub(crate) fn end(&self) -> f64 {
        self.pieces.back().map_or(0.0, Piece::end)
    }

    /// Where the road still held begins (the road behind it has been dropped).
    pub(crate) fn start(&self) -> f64 {
        self.samples_from as f64 * STEP
    }

    /// Lay road until it reaches `s`, drawing each new curve at `progress`
    /// through the session's ramp ([`ramp_progress`]).
    pub(crate) fn extend_to(&mut self, s: f64, progress: f32) {
        while self.end() < s {
            self.lay_section(progress);
        }
        self.sample_to(self.end());
    }

    /// Drop the road before `s`, keeping enough to answer for `s` onward.
    pub(crate) fn trim_before(&mut self, s: f64) {
        while self.pieces.len() > 1 && self.pieces[0].end() < s {
            self.pieces.pop_front();
        }
        let keep_from = ((s / STEP).floor() as i64).max(self.samples_from);
        while self.samples_from < keep_from && self.samples.len() > 2 {
            self.samples.pop_front();
            self.samples_from += 1;
        }
    }

    /// Carry the road through a floating-origin rebase that moved the world by
    /// `offset`.
    pub(crate) fn rebase(&mut self, offset: Vec3) {
        self.shift += offset.as_dvec3();
    }

    /// Append one piece at the end of the road.
    fn push(&mut self, k0: f64, k1: f64, len: f64) {
        if len <= 0.0 {
            return;
        }
        let (s0, theta0) = match self.pieces.back() {
            Some(last) => (last.end(), last.heading(last.len)),
            None => (0.0, 0.0),
        };
        self.pieces.push_back(Piece {
            s0,
            len,
            k0,
            k1,
            theta0,
        });
    }

    /// Lay a straight and the curve after it.
    fn lay_section(&mut self, progress: f32) {
        let u = f64::from(progress.clamp(0.0, 1.0));
        let mut rng = Rng::new(hash_u64(self.seed ^ hash_u64(self.sections)));
        self.sections += 1;
        let mut unit = || f64::from(rng.next_unit());
        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;

        // The straight: long at the start of a session, shorter as it goes on.
        let [start_lo, start_hi] = CURVE_STRAIGHT_START.map(f64::from);
        let [end_lo, end_hi] = CURVE_STRAIGHT_END.map(f64::from);
        let straight = lerp(
            lerp(start_lo, start_hi, unit()),
            lerp(end_lo, end_hi, unit()),
            u,
        );
        self.push(0.0, 0.0, straight);

        // The curve's angle: up to the session's current largest.
        let largest = lerp(
            f64::from(CURVE_ANGLE_START_DEG),
            f64::from(CURVE_ANGLE_MAX_DEG),
            u,
        )
        .to_radians();
        let angle = largest * lerp(0.6, 1.0, unit());

        // Its direction: away from the heading limit, and leaning back toward
        // forward the further the road already points off it.
        let heading = self.pieces.back().map_or(0.0, |p| p.heading(p.len));
        let limit = f64::from(CURVE_HEADING_LIMIT_DEG).to_radians();
        let pick = unit();
        let right = if heading + angle > limit {
            false
        } else if heading - angle < -limit {
            true
        } else {
            pick < 0.5 - 0.35 * (heading / limit)
        };
        let sign = if right { 1.0 } else { -1.0 };

        // Its radius: never under the top-speed minimum, wider early on.
        let radius = min_radius()
            * lerp(f64::from(CURVE_RADIUS_START_SCALE), 1.0, u)
            * lerp(1.0, 1.5, unit());
        let k = sign / radius;
        // Spirals in and out, then the arc between them. The turn is
        // `k · (arc + spiral)`: each spiral turns half of what an arc of its
        // length would.
        let length = angle * radius;
        let spiral = (f64::from(CURVE_SPIRAL_SHARE) * length)
            .clamp(f64::from(CURVE_SPIRAL_MIN), f64::from(CURVE_SPIRAL_MAX))
            .min(length);
        self.push(0.0, k, spiral);
        self.push(k, k, length - spiral);
        self.push(k, 0.0, spiral);
    }

    /// Extend the samples to cover `s`, integrating each step from the last
    /// with Simpson's rule on the pieces' exact headings.
    fn sample_to(&mut self, s: f64) {
        let wanted = (s / STEP).ceil() as i64;
        let mut index = self.samples_from + self.samples.len() as i64 - 1;
        while index < wanted {
            let last = *self
                .samples
                .back()
                .expect("the road keeps at least one sample");
            let (a, b) = (index as f64 * STEP, (index + 1) as f64 * STEP);
            let at = last.at + self.travel(a, b);
            self.samples.push_back(Sample {
                at,
                theta: self.heading(b),
            });
            index += 1;
        }
    }

    /// The plane displacement along the road from `a` to `b` (a short way).
    fn travel(&self, a: f64, b: f64) -> DVec2 {
        let mid = 0.5 * (a + b);
        (direction(self.heading(a))
            + 4.0 * direction(self.heading(mid))
            + direction(self.heading(b)))
            * ((b - a) / 6.0)
    }

    /// The piece that holds `s` (the first or last for a point off the road).
    fn piece(&self, s: f64) -> &Piece {
        let i = self
            .pieces
            .partition_point(|p| p.end() <= s)
            .min(self.pieces.len() - 1);
        &self.pieces[i]
    }

    /// The heading at `s`.
    pub(crate) fn heading(&self, s: f64) -> f64 {
        let p = self.piece(s);
        p.heading((s - p.s0).clamp(0.0, p.len))
    }

    /// The curvature at `s`.
    pub(crate) fn curvature(&self, s: f64) -> f64 {
        let p = self.piece(s);
        if s < p.s0 || s > p.end() {
            return 0.0;
        }
        p.curvature(s - p.s0)
    }

    /// The road's pose at `s`.
    ///
    /// # Panics
    /// If `s` is outside the stretch held ([`start`](Self::start) to
    /// [`end`](Self::end)): asking for road that is not there is a bug.
    pub(crate) fn pose(&self, s: f64) -> Pose {
        let i = (s / STEP).floor() as i64;
        let local = i - self.samples_from;
        assert!(
            local >= 0 && (local as usize) < self.samples.len(),
            "road asked for s = {s:.2}, but it holds {:.2}..{:.2}",
            self.start(),
            self.samples_from as f64 * STEP + (self.samples.len() - 1) as f64 * STEP,
        );
        let base = self.samples[local as usize];
        let from = i as f64 * STEP;
        Pose {
            at: base.at + self.travel(from, s),
            theta: self.heading(s),
            curvature: self.curvature(s),
        }
    }

    /// Where a plane point lies on the road: how far along it (`s`) and how far
    /// across it from the centreline, for a point near the road close to
    /// `near` along it. The point's foot on the centreline is found by stepping
    /// along the road by the point's distance ahead of the current guess, which
    /// closes in at once on a road this gently curved.
    pub(crate) fn locate(&self, at: DVec2, near: f64) -> (f64, f64) {
        let mut s = near;
        for _ in 0..8 {
            let pose = self.pose(s.clamp(self.start(), self.end()));
            let ahead = (at - pose.at).dot(direction(pose.theta));
            s += ahead;
            if ahead.abs() < 1e-9 {
                break;
            }
        }
        let pose = self.pose(s.clamp(self.start(), self.end()));
        (s, (at - pose.at).dot(pose.right()))
    }

    /// The world position of a plane point at height `y`.
    pub(crate) fn world(&self, at: DVec2, y: f32) -> Vec3 {
        (DVec3::new(at.x, f64::from(y), -at.y) + self.shift).as_vec3()
    }

    /// The plane point under a world position.
    pub(crate) fn plane(&self, world: Vec3) -> DVec2 {
        let p = world.as_dvec3() - self.shift;
        DVec2::new(p.x, -p.z)
    }

    /// The world rotation of something pointing along heading `theta`.
    pub(crate) fn rotation(theta: f64) -> Quat {
        // A positive heading turns right (toward +X), which is a negative turn
        // about +Y.
        Quat::from_rotation_y(-theta as f32)
    }

    /// The world direction of heading `theta`.
    pub(crate) fn forward(theta: f64) -> Vec3 {
        Vec3::new(theta.sin() as f32, 0.0, -theta.cos() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::SEED;

    /// A road laid out to `s` at a fixed point in the ramp.
    fn road_to(s: f64, progress: f32) -> Road {
        let mut road = Road::new(SEED);
        road.extend_to(s, progress);
        road
    }

    #[test]
    fn it_starts_straight_down_the_axis() {
        let road = road_to(2000.0, 0.0);
        let s = f64::from(CURVE_START_STRAIGHT) - 1.0;
        let pose = road.pose(s);
        assert!((pose.at.x).abs() < 1e-9 && (pose.at.y - s).abs() < 1e-9);
        assert_eq!(pose.theta, 0.0);
        assert_eq!(pose.curvature, 0.0);
    }

    #[test]
    fn the_heading_stays_within_the_limit_and_the_road_keeps_going_forward() {
        let road = road_to(60_000.0, 1.0);
        let limit = f64::from(CURVE_HEADING_LIMIT_DEG).to_radians() + 1e-9;
        let mut last_d = f64::MIN;
        let mut s = 0.0;
        while s < 60_000.0 {
            let pose = road.pose(s);
            assert!(
                pose.theta.abs() <= limit,
                "heading {} at {s}",
                pose.theta.to_degrees()
            );
            assert!(pose.at.y > last_d, "forward distance rises along the road");
            last_d = pose.at.y;
            s += 7.0;
        }
    }

    #[test]
    fn every_curve_can_be_taken_at_top_speed() {
        let road = road_to(60_000.0, 1.0);
        let tightest = 1.0 / min_radius() + 1e-12;
        let mut s = 0.0;
        while s < 60_000.0 {
            assert!(road.curvature(s).abs() <= tightest, "too tight at {s}");
            s += 3.0;
        }
    }

    /// Every curve's turn, in degrees: the heading change over each run of
    /// curved pieces between straights.
    fn turns(road: &Road) -> Vec<f64> {
        let mut turns = Vec::new();
        let mut turn = 0.0;
        for p in &road.pieces {
            if p.k0 == 0.0 && p.k1 == 0.0 {
                if turn != 0.0 {
                    turns.push(f64::to_degrees(turn));
                }
                turn = 0.0;
            } else {
                turn += 0.5 * (p.k0 + p.k1) * p.len;
            }
        }
        turns
    }

    #[test]
    fn curves_turn_further_and_come_sooner_as_the_session_goes_on() {
        let (early, late) = (road_to(40_000.0, 0.0), road_to(40_000.0, 1.0));
        let (early_turns, late_turns) = (turns(&early), turns(&late));
        let widest = |t: &[f64]| t.iter().fold(0.0f64, |m, a| m.max(a.abs()));
        let start = f64::from(CURVE_ANGLE_START_DEG);
        assert!(
            widest(&early_turns) <= start + 1e-6,
            "early curves stay gentle"
        );
        assert!(early_turns.iter().all(|a| a.abs() >= 0.6 * start - 1e-6));
        assert!(widest(&late_turns) > 0.9 * f64::from(CURVE_ANGLE_MAX_DEG));
        // Late curves are longer too, so per length of road they come about
        // half as often again; per second at the speeds by then, far more.
        assert!(
            2 * late_turns.len() > 3 * early_turns.len(),
            "late curves come more often ({} vs {} over the same road)",
            late_turns.len(),
            early_turns.len(),
        );
        // Both ways.
        assert!(late_turns.iter().any(|a| *a > 0.0) && late_turns.iter().any(|a| *a < 0.0));
    }

    #[test]
    fn positions_are_continuous_and_match_the_headings() {
        // Stepping along the road, each point is where the last one's heading
        // carries it, to well under a millimetre.
        let road = road_to(8000.0, 1.0);
        let mut s = 0.0;
        let h = 0.37;
        while s < 7000.0 {
            let (a, b) = (road.pose(s), road.pose(s + h));
            let mid = road.heading(s + 0.5 * h);
            let predicted = a.at + direction(mid) * h;
            assert!((b.at - predicted).length() < 1e-4, "jump at {s}");
            s += 13.1;
        }
    }

    #[test]
    fn the_same_seed_and_progress_lay_the_same_road() {
        let (a, b) = (road_to(20_000.0, 0.7), road_to(20_000.0, 0.7));
        for s in [100.0, 4321.0, 15_000.0] {
            assert_eq!(a.pose(s), b.pose(s));
        }
        let other = {
            let mut road = Road::new(SEED ^ 1);
            road.extend_to(20_000.0, 0.7);
            road
        };
        assert_ne!(
            a.pose(15_000.0),
            other.pose(15_000.0),
            "another seed, another road"
        );
    }

    #[test]
    fn trimming_keeps_the_road_ahead_exact() {
        let mut road = road_to(5000.0, 1.0);
        let before = road.pose(3210.0);
        road.trim_before(3000.0);
        assert!(road.start() <= 3000.0 && road.start() > 2990.0);
        assert_eq!(road.pose(3210.0), before);
        road.extend_to(9000.0, 1.0);
        assert_eq!(
            road.pose(3210.0),
            before,
            "laying more road changes none already laid"
        );
    }

    #[test]
    fn a_rebase_moves_the_world_not_the_road() {
        let mut road = road_to(3000.0, 1.0);
        let pose = road.pose(2500.0);
        let before = road.world(pose.at, 0.0);
        road.rebase(Vec3::new(0.0, 0.0, 1000.0));
        let after = road.world(pose.at, 0.0);
        assert!((after - before - Vec3::new(0.0, 0.0, 1000.0)).length() < 1e-3);
        assert!(
            (road.plane(after) - pose.at).length() < 1e-3,
            "plane and world round-trip"
        );
    }

    #[test]
    fn locate_finds_a_point_along_and_across_the_road() {
        let road = road_to(8000.0, 1.0);
        for s in [120.0, 1234.5, 4321.0, 7000.0] {
            for across in [-5.5f64, -1.0, 0.0, 2.5, 5.5] {
                let at = road.pose(s).beside(across);
                let (found, offset) = road.locate(at, s + 7.0);
                assert!((found - s).abs() < 1e-6, "along at {s}: {found}");
                assert!((offset - across).abs() < 1e-6, "across at {s}: {offset}");
            }
        }
    }

    #[test]
    fn rotation_and_forward_agree() {
        for theta in [-1.0f64, -0.3, 0.0, 0.4, 1.0] {
            let turned = Road::rotation(theta) * Vec3::NEG_Z;
            assert!((turned - Road::forward(theta)).length() < 1e-6);
        }
        // A right turn heads toward +X.
        assert!(Road::forward(0.5).x > 0.0);
    }

    #[test]
    fn the_ramp_runs_over_its_seconds() {
        assert_eq!(ramp_progress(0.0), 0.0);
        assert_eq!(ramp_progress(CURVE_RAMP_SECONDS * 0.5), 0.5);
        assert_eq!(ramp_progress(CURVE_RAMP_SECONDS * 3.0), 1.0);
    }
}
