// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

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
//! # Interchanges
//!
//! Every so often ([`INTERCHANGE_SPACING`]) a road on the level below crosses
//! under this one, square to it: a [`Crossing`]. The road lines up for each
//! first. It bends to [`INTERCHANGE_HEADING_DEG`] off the forward axis, toward
//! the side it already leans, and runs straight through the crossing. The
//! crossing road is square to it, so it heads as far off the axis the other way:
//! both stay within the heading limit, so either could be the road the engine
//! streams along. The interchange's ramps turn away on the [`Side`] the road
//! leans toward, onto the crossing road headed back across the axis.
//!
//! # Determinism
//!
//! Each section (a straight and the curve after it, or an interchange) draws
//! from its own generator, seeded from the road's seed and the section's
//! index, so the same seed and the same progress lay the same road.

use std::collections::VecDeque;

use stickshift_math::glam::{DVec2, DVec3, Quat, Vec3};

use crate::config::{
    CROSSING_CUT_BLEND, CROSSING_CUT_HALF, CROSSING_LIFT, CURVE_ANGLE_MAX_DEG,
    CURVE_ANGLE_START_DEG, CURVE_GRIP_SHARE, CURVE_HEADING_LIMIT_DEG, CURVE_RADIUS_START_SCALE,
    CURVE_RAMP_SECONDS, CURVE_SPIRAL_MAX, CURVE_SPIRAL_MIN, CURVE_SPIRAL_SHARE,
    CURVE_START_STRAIGHT, CURVE_STRAIGHT_END, CURVE_STRAIGHT_START, DESCENT_FROM, GRIP, GROUND_Y,
    GUARDRAIL_DECK_Y, INTERCHANGE_AFTER, INTERCHANGE_BEFORE, INTERCHANGE_BEND_SCALE,
    INTERCHANGE_FIRST, INTERCHANGE_HEADING_DEG, INTERCHANGE_LEAD, INTERCHANGE_OPEN,
    INTERCHANGE_OPEN_BLEND, INTERCHANGE_SPACING, SPEED_MAX,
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

/// Every interchange a road on `level` (two-way if `two_way`) may lay where
/// it has no lane to give back, by side and kind. Down from the freeway, or
/// up from the ground, an exit on the right leads to a two-way road or a
/// one-way one, on the left only to a one-way one (a two-way one there would
/// keep left); a two-way road's are on the right. On the ground, the road may
/// split there instead, its right lane leaving and the rest rising.
fn in_turn(level: u8, two_way: bool) -> &'static [(Side, Kind)] {
    use Kind::{Above, AboveExit, Ascent, Below, BelowExit};
    use Side::{Left, Right};
    match (level, two_way) {
        (2, false) => &[(Right, Below), (Right, BelowExit), (Left, BelowExit)],
        (2, true) => &[(Right, Below), (Right, BelowExit)],
        (_, false) => &[
            (Right, Above),
            (Right, AboveExit),
            (Left, AboveExit),
            (Right, Ascent),
        ],
        (_, true) => &[(Right, Above), (Right, AboveExit), (Right, Ascent)],
    }
}

/// Shuffle `items` in place with `rng`.
fn shuffle<T>(items: &mut [T], rng: &mut Rng) {
    for i in (1..items.len()).rev() {
        let j = ((rng.next_unit() * (i + 1) as f32) as usize).min(i);
        items.swap(i, j);
    }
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

/// A side of the road.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// The left, toward `-X` on a road heading forward.
    Left,
    /// The right.
    Right,
}

impl Side {
    /// The other side.
    pub(crate) fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// `-1` on the left, `+1` on the right: which way across the road it is.
    pub(crate) fn sign(self) -> f64 {
        match self {
            Self::Left => -1.0,
            Self::Right => 1.0,
        }
    }
}

/// What crosses the road at an interchange, and which ramps join them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A two-way road on the level below: an exit down to it before the
    /// crossing, and an entrance up from it after. Its ramps are on the
    /// right, so its traffic keeps right.
    Below,
    /// A one-way road on the level below, headed the way the ramps turn: an
    /// exit down onto it before the crossing, and no way back. An exit on the
    /// left leads down to one: a two-way road there would keep left.
    BelowExit,
    /// A one-way road on the level below, headed back the other way: an
    /// entrance up from it after the crossing.
    BelowEntrance,
    /// A two-way road on the level above: an exit up onto it before the
    /// crossing, and an entrance down from it after. Its ramps are on the
    /// right, so its traffic keeps right.
    Above,
    /// A one-way road on the level above, headed the way the ramps turn: an
    /// exit up onto it before the crossing, and no way back. An exit on the
    /// left leads up to one: a two-way road there would keep left.
    AboveExit,
    /// A one-way road on the level above, headed back the other way: an
    /// entrance down from it after the crossing.
    AboveEntrance,
    /// A one-way road on the level below, headed back the other way, as
    /// [`Self::BelowEntrance`]; but the freeway comes down to it, passing
    /// over it and down by the gore past it, and the entrance from it, at its
    /// level all the way, merges in there. The freeway goes on on the ground.
    Descent,
    /// The other end of a [`Self::Descent`]: a one-way road on the ground,
    /// headed the way the ramps turn, as [`Self::BelowExit`], that the road
    /// (on the ground too) splits at: its right lane leaves, at the ground's
    /// level all the way, onto that road, and the other two rise from the
    /// gore's nose, passing over it, to the freeway's level past it. The road
    /// goes on up there, two lanes until an entrance gives the lane back.
    Ascent,
}

impl Kind {
    /// Whether the road can leave by a ramp here.
    pub(crate) fn has_exit(self) -> bool {
        matches!(
            self,
            Self::Below | Self::BelowExit | Self::Above | Self::AboveExit | Self::Ascent
        )
    }

    /// Whether a ramp joins the road here.
    pub(crate) fn has_entrance(self) -> bool {
        matches!(
            self,
            Self::Below | Self::BelowEntrance | Self::Above | Self::AboveEntrance | Self::Descent
        )
    }

    /// Whether the crossing road is on the level above.
    pub(crate) fn above(self) -> bool {
        matches!(self, Self::Above | Self::AboveExit | Self::AboveEntrance)
    }

    /// Whether the crossing road is two-way.
    pub(crate) fn two_way(self) -> bool {
        matches!(self, Self::Below | Self::Above)
    }
}

/// Where a road on another level crosses this one, square to it, at an
/// interchange. The crossing road runs straight through the point on this
/// road's centreline at [`s`](Self::s), along its normal there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Crossing {
    /// Which interchange it is, counted from the session's first.
    pub(crate) index: u64,
    /// Where it crosses, along this road.
    pub(crate) s: f64,
    /// The side its ramps are on: the side the road leans toward through the
    /// interchange, and turns to onto the crossing road.
    pub(crate) side: Side,
    /// What crosses, and which ramps it has.
    pub(crate) kind: Kind,
}

/// Where the road changes level: from `from` to `to` along it its surface
/// moves `by` (from where it was), easing in and out ([`crate::lanes::ease`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rise {
    /// Where it starts along the road.
    pub(crate) from: f64,
    /// Where it ends.
    pub(crate) to: f64,
    /// How far the surface moves over it (negative down).
    pub(crate) by: f32,
}

/// A ramp the road took off the road it came along: from `s` it is the ramp
/// (the edge lane on `side` of the road it is the centreline of, see
/// [`crate::lanes::RampShape`]), and past it the crossing road's near
/// carriageway, two-way, its median on the other side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Taken {
    /// Where the ramp leaves, along this road.
    pub(crate) s: f64,
    /// The side its lane is on, and its turn turns to.
    pub(crate) side: Side,
    /// How long its turn is.
    pub(crate) length: f64,
    /// Where along it its gore's nose is.
    pub(crate) nose: f64,
    /// How far along it the road is still within the interchange it left,
    /// its ground already laid by the road it came off: no ground of its
    /// own, and no buildings until a building's depth past it.
    pub(crate) clear: f64,
    /// Whether it climbs, to a crossing road above (else it drops to one
    /// below). Either way it is at that road's level by the nose of the gore
    /// where it meets it, and merges flat.
    pub(crate) up: bool,
}

/// How open the ground is `along` the road from a crossing: `1` within
/// [`INTERCHANGE_OPEN`] of it, easing to `0` over [`INTERCHANGE_OPEN_BLEND`]
/// past that.
pub(crate) fn openness(along: f64) -> f32 {
    let past = (along.abs() - f64::from(INTERCHANGE_OPEN)) / f64::from(INTERCHANGE_OPEN_BLEND);
    let t = past.clamp(0.0, 1.0) as f32;
    1.0 - t * t * (3.0 - 2.0 * t)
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
    /// The districts the city along it runs through ([`crate::city`]),
    /// from its seed.
    districts: crate::city::Districts,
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
    /// The crossings laid and still held, in order along the road.
    crossings: VecDeque<Crossing>,
    /// Interchanges laid so far.
    interchanges: u64,
    /// Where the next interchange begins: the first section laid at or past
    /// here is one.
    next_interchange: f64,
    /// Where the road has changed level, in order along it.
    rises: Vec<Rise>,
    /// The ramp it last took, if it has taken one.
    taken: Option<Taken>,
    /// The stretches where the road is two-way, from and to, and the side
    /// its median is on, in order: all along a road begun two-way, and past
    /// a ramp taken onto a two-way road. The last may run on to infinity.
    two_way: VecDeque<(f64, f64, Side)>,
    /// The level the road is on where it is being laid: `2`, the freeway, or
    /// `1`, the ground. It decides what its interchanges cross.
    level: u8,
    /// The stretches of road between an exit with no way back (three lanes
    /// lose one to it) and the entrance after it that gives it back, by those
    /// two crossings, and the side whose lane is gone; the last still open
    /// (to infinity) until that entrance is laid.
    narrows: VecDeque<(f64, f64, Side)>,
    /// How far the whole road's surface is moved from the freeway deck's
    /// level: down a level for a road begun on the ground.
    base: f32,
    /// The side its first interchange's ramps are on, if it is set
    /// ([`Self::with_first_exit`]), until that interchange is laid.
    first_side: Option<Side>,
    /// What its first interchange's exit leads to, if it is set
    /// ([`Self::with_first_kind`]), until that interchange is laid.
    first_kind: Option<Kind>,
    /// Whether the first entrance that ends a two-lane stretch of the
    /// freeway brings it down to the ground ([`Self::with_descent_next`]).
    descent_next: bool,
    /// Whether the first interchange on the ground that may splits the road
    /// and rises ([`Self::with_ascent_next`]).
    ascent_next: bool,
    /// What is left of the round of interchanges a road like this one lays
    /// in turn where it has no lane to give back, one for each level and
    /// whether it is two-way ([`Self::draw`]).
    in_turn: [Vec<(Side, Kind)>; 4],
    /// What is left of the round of ways a two-lane stretch of the freeway
    /// gets its lane back: whether it comes down to the ground, or an
    /// entrance up from below.
    lane_back: Vec<bool>,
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
            crossings: VecDeque::new(),
            interchanges: 0,
            next_interchange: f64::from(INTERCHANGE_FIRST),
            rises: Vec::new(),
            taken: None,
            two_way: VecDeque::new(),
            level: 2,
            narrows: VecDeque::new(),
            districts: crate::city::Districts::new(seed),
            base: 0.0,
            first_side: None,
            first_kind: None,
            descent_next: false,
            ascent_next: false,
            in_turn: Default::default(),
            lane_back: Vec::new(),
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
        // A stretch of two lanes goes once it is wholly behind `s`.
        let reach = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        while self
            .narrows
            .front()
            .is_some_and(|(_, to, _)| to + reach < s)
        {
            self.narrows.pop_front();
        }
        // A crossing goes once its open ground is wholly behind `s`.
        while self.crossings.front().is_some_and(|c| c.s + reach < s) {
            self.crossings.pop_front();
        }
        let keep_from = ((s / STEP).floor() as i64).max(self.samples_from);
        while self.samples_from < keep_from && self.samples.len() > 2 {
            self.samples.pop_front();
            self.samples_from += 1;
        }
    }

    /// Carry the road through a floating-origin rebase that moved the world by
    /// `offset`.
    /// The districts the city along it runs through ([`crate::city`]).
    pub(crate) fn districts(&self) -> &crate::city::Districts {
        &self.districts
    }

    /// The seed it was laid from.
    pub(crate) fn seed(&self) -> u64 {
        self.seed
    }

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

    /// How far the road's surface at `s` is above the freeway deck's level
    /// (negative below): `0` on the freeway, down a level past a ramp taken
    /// down.
    pub(crate) fn rise(&self, s: f64) -> f32 {
        let mut y = self.base;
        for r in &self.rises {
            if s <= r.from {
                break;
            }
            let q = (s - r.from) / (r.to - r.from).max(1e-9);
            y += r.by * crate::lanes::ease(q) as f32;
        }
        y
    }

    /// The same road, begun on the ground instead: a level down, and if
    /// `two_way`, two-way all along ([`Self::with_median`]).
    pub(crate) fn on_ground(mut self, two_way: bool) -> Self {
        self.base = GROUND_Y + CROSSING_LIFT - GUARDRAIL_DECK_Y;
        self.level = 1;
        if two_way {
            self.with_median()
        } else {
            self
        }
    }

    /// The same road two-way all along: its median barrier on the left, and
    /// beyond it its other carriageway, the traffic on it coming the other
    /// way. Its ramps are all on the right.
    pub(crate) fn with_median(mut self) -> Self {
        self.two_way = VecDeque::from([(f64::NEG_INFINITY, f64::INFINITY, Side::Left)]);
        self
    }

    /// The same road with the ramps of its first interchange on `side`: an
    /// exit down to a road below (on the left, a one-way one), or on the
    /// ground, up to one above. A two-way road's ramps are on the right all
    /// the same.
    pub(crate) fn with_first_exit(mut self, side: Side) -> Self {
        self.first_side = Some(side);
        self
    }

    /// The same road with its first interchange's exit leading onto a road
    /// of `kind` (for `--ramp`): down from the freeway, to a two-way road
    /// ([`Kind::Below`]) or a one-way one ([`Kind::BelowExit`]).
    pub(crate) fn with_first_kind(mut self, kind: Kind) -> Self {
        self.first_kind = Some(kind);
        self
    }

    /// The same road with the first entrance that gives a two-lane stretch
    /// of the freeway its lane back bringing it down to the ground
    /// ([`Kind::Descent`]), for `--descent`.
    pub(crate) fn with_descent_next(mut self) -> Self {
        self.descent_next = true;
        self
    }

    /// The same road with its first interchange on the ground that may split
    /// it, its right lane leaving at the ground's level and the rest rising to
    /// the freeway's ([`Kind::Ascent`]), for `--ascent`.
    pub(crate) fn with_ascent_next(mut self) -> Self {
        self.ascent_next = true;
        self
    }

    /// The side of the road its median is on at `s`, if it is two-way there.
    pub(crate) fn two_way(&self, s: f64) -> Option<Side> {
        self.two_way
            .iter()
            .find(|(from, to, _)| s >= *from && s < *to)
            .map(|(_, _, median)| *median)
    }

    /// The side whose lane is gone, if the road at `s` is in a stretch of
    /// two lanes: from `after` past an exit with no way back to `before`
    /// short of the entrance that gives the lane back.
    pub(crate) fn narrowed(&self, s: f64, after: f64, before: f64) -> Option<Side> {
        self.narrows
            .iter()
            .find(|(from, to, _)| s >= from + after && s <= to - before)
            .map(|(_, _, side)| *side)
    }

    /// The ramp the road last took, if any.
    pub(crate) fn taken(&self) -> Option<Taken> {
        self.taken
    }

    /// Take a ramp: from `s` on, the road is the ramp's road instead of
    /// what was laid ahead. Its centreline leaves along the centreline here,
    /// turns `angle` (a right angle, positive right) on `radius` easing in
    /// and out over `spiral`, `length` long in all, and climbs or drops a
    /// level between `nose` and the end of the turn, onto the road crossing
    /// at an interchange of `kind`: two-way only past a ramp down to a
    /// two-way road. Past it the road goes on as before, laid as it is
    /// reached.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take_ramp(
        &mut self,
        s: f64,
        side: Side,
        radius: f64,
        spiral: f64,
        length: f64,
        nose: f64,
        kind: Kind,
        clear: f64,
    ) {
        let level = GROUND_Y + CROSSING_LIFT - GUARDRAIL_DECK_Y;
        // Off a road splitting on the ground, it stays on the ground.
        let by = match kind {
            Kind::Ascent => 0.0,
            kind if kind.above() => -level,
            _ => level,
        };
        // Drop what was laid past `s`.
        while self.pieces.len() > 1 && self.pieces.back().is_some_and(|p| p.s0 >= s) {
            self.pieces.pop_back();
        }
        if let Some(last) = self.pieces.back_mut() {
            if last.end() > s {
                let len = s - last.s0;
                last.k1 = last.curvature(len);
                last.len = len;
            }
        }
        let keep = ((s / STEP).floor() as i64 - self.samples_from + 1).max(1) as usize;
        self.samples.truncate(keep);
        self.crossings.retain(|c| c.s < s);
        // The turn.
        let k = side.sign() / radius;
        self.push(0.0, k, spiral);
        self.push(k, k, length - 2.0 * spiral);
        self.push(k, 0.0, spiral);
        // Down to a road below or up to one above, at its level by the nose
        // of the gore where it meets it, as far from the end as the one it
        // left by is from the start.
        // Laid ahead, a freeway coming down to the ground goes with the rest.
        self.rises.retain(|r| r.from < s);
        self.rises.push(Rise {
            from: s + nose,
            to: s + length - nose,
            by,
        });
        // Onto the other level, three lanes with the ramp's: two-way no more
        // from where it leaves, and past the ramp, onto a two-way road, its
        // median on the side the ramp turned away from; or a one-way one.
        self.two_way.retain(|(from, _, _)| *from < s);
        if let Some(last) = self.two_way.back_mut() {
            last.1 = last.1.min(s);
        }
        if kind.two_way() {
            self.two_way
                .push_back((s + length, f64::INFINITY, side.other()));
        }
        self.level = if kind.above() { 2 } else { 1 };
        self.narrows.retain(|(from, _, _)| *from < s);
        self.taken = Some(Taken {
            s,
            side,
            length,
            nose,
            clear,
            up: kind.above(),
        });
        let [lo, hi] = INTERCHANGE_SPACING.map(f64::from);
        self.next_interchange = self.end() + 0.5 * (lo + hi);
        self.sample_to(self.end());
    }

    /// The crossings held, in order along the road.
    pub(crate) fn crossings(&self) -> impl Iterator<Item = &Crossing> {
        self.crossings.iter()
    }

    /// The crossing nearest `s` along the road, if one is within `reach` of it.
    pub(crate) fn crossing_near(&self, s: f64, reach: f64) -> Option<&Crossing> {
        self.crossings
            .iter()
            .filter(|c| (c.s - s).abs() <= reach)
            .min_by(|a, b| (a.s - s).abs().total_cmp(&(b.s - s).abs()))
    }

    /// How open the ground is at `s` on `side` of the road: `1` where it is
    /// levelled for an interchange, `0` away from every one. On the side of a
    /// crossing's ramps that is the wide open ground around it ([`openness`]);
    /// on the other only the cut the crossing road runs through
    /// ([`CROSSING_CUT_HALF`]).
    pub(crate) fn openness(&self, s: f64, side: Side) -> f32 {
        let reach = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        let mirrored = self.two_way(s) == Some(side);
        self.crossing_near(s, reach).map_or(0.0, |c| {
            if c.side == side || mirrored {
                openness(s - c.s)
            } else {
                let past = ((s - c.s).abs() - f64::from(CROSSING_CUT_HALF))
                    / f64::from(CROSSING_CUT_BLEND);
                let t = past.clamp(0.0, 1.0) as f32;
                1.0 - t * t * (3.0 - 2.0 * t)
            }
        })
    }

    /// How much of the ground at `s` lies in a crossing road's corridor, levelled
    /// across the whole width of the ground: `1` within [`CROSSING_CUT_HALF`]
    /// of a crossing, easing to `0` over [`CROSSING_CUT_BLEND`].
    pub(crate) fn corridor(&self, s: f64) -> f32 {
        let reach = f64::from(CROSSING_CUT_HALF + CROSSING_CUT_BLEND);
        self.crossing_near(s, reach).map_or(0.0, |c| {
            let past =
                ((s - c.s).abs() - f64::from(CROSSING_CUT_HALF)) / f64::from(CROSSING_CUT_BLEND);
            let t = past.clamp(0.0, 1.0) as f32;
            1.0 - t * t * (3.0 - 2.0 * t)
        })
    }

    /// Whether the ground at `s` on `side` is kept clear of buildings for an
    /// interchange: within [`INTERCHANGE_OPEN`] of a crossing on its ramps'
    /// side, and on the other within the crossing road's cut.
    pub(crate) fn kept_clear(&self, s: f64, side: Side) -> bool {
        // On a two-way road's median side too, its other carriageway's
        // ramps mirroring its own.
        let mirrored = self.two_way(s) == Some(side);
        let interchange = self
            .crossing_near(s, f64::from(INTERCHANGE_OPEN))
            .is_some_and(|c| {
                c.side == side || mirrored || (s - c.s).abs() < f64::from(CROSSING_CUT_HALF)
            });
        let depth = f64::from(crate::config::BUILDING_FOOTPRINT);
        let left = self
            .taken
            .is_some_and(|t| s >= t.s && s < t.s + t.clear + depth);
        interchange || left
    }

    /// Where along the road its ground begins, past the interchange a ramp
    /// taken left (whose ground the road it came off laid).
    pub(crate) fn ground_from(&self) -> f64 {
        self.taken.map_or(f64::NEG_INFINITY, |t| t.s + t.clear)
    }

    /// Append a curve turning `angle` (positive right) at `radius`: spirals in
    /// and out, and the arc between them. The turn is `k · (arc + spiral)`:
    /// each spiral turns half of what an arc of its length would.
    fn push_curve(&mut self, angle: f64, radius: f64) {
        if angle.abs() < 1e-6 {
            return;
        }
        let k = angle.signum() / radius;
        let length = angle.abs() * radius;
        let spiral = (f64::from(CURVE_SPIRAL_SHARE) * length)
            .clamp(f64::from(CURVE_SPIRAL_MIN), f64::from(CURVE_SPIRAL_MAX))
            .min(length);
        self.push(0.0, k, spiral);
        self.push(k, k, length - spiral);
        self.push(k, 0.0, spiral);
    }

    /// The radius of a curve laid at `u` through the session's ramp, `wide`
    /// (`0` to `1`) of the way from the narrowest it may be then to half as
    /// wide again: never under the top-speed minimum, wider early on.
    fn curve_radius(u: f64, wide: f64) -> f64 {
        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
        min_radius() * lerp(f64::from(CURVE_RADIUS_START_SCALE), 1.0, u) * lerp(1.0, 1.5, wide)
    }

    /// The radius of the bend into an interchange laid at `u` through the
    /// session's ramp, `wide` (`0` to `1`) of the way from the narrowest to
    /// half as wide again: as a curve's ([`Self::curve_radius`]), but only
    /// [`INTERCHANGE_BEND_SCALE`] as much wider early on, so interchanges can
    /// come close together.
    fn bend_radius(u: f64, wide: f64) -> f64 {
        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
        min_radius() * lerp(f64::from(INTERCHANGE_BEND_SCALE), 1.0, u) * lerp(1.0, 1.5, wide)
    }

    /// Lay an interchange: a straight lead-in, a bend to
    /// [`INTERCHANGE_HEADING_DEG`] toward its ramps' side, and the straight
    /// through the crossing. Which it is, and on which side, is the next a
    /// road like this one has in turn ([`Self::draw`]), but for one asked
    /// for at the start.
    fn lay_interchange(&mut self, progress: f32) {
        let u = f64::from(progress.clamp(0.0, 1.0));
        let mut rng = Rng::new(hash_u64(self.seed ^ hash_u64(self.sections)));
        self.sections += 1;

        let heading = self.pieces.back().map_or(0.0, |p| p.heading(p.len));
        let two_way = self
            .two_way
            .back()
            .is_some_and(|(_, to, _)| *to == f64::INFINITY);
        let open = self
            .narrows
            .back()
            .filter(|(_, to, _)| *to == f64::INFINITY)
            .map(|(_, _, side)| *side);
        let (side, kind) = match open {
            // Two lanes since an exit with no way back: the entrance that
            // gives the lane back, on its side; on the freeway, as often one
            // that brings it down to the ground there, the two in turn.
            Some(side) if self.level == 2 => {
                let down = std::mem::take(&mut self.descent_next) || {
                    if self.lane_back.is_empty() {
                        self.lane_back = vec![true, false];
                        shuffle(&mut self.lane_back, &mut rng);
                    }
                    self.lane_back.pop() == Some(true)
                };
                (
                    side,
                    if down {
                        Kind::Descent
                    } else {
                        Kind::BelowEntrance
                    },
                )
            }
            Some(side) => (side, Kind::AboveEntrance),
            // Begun short of where a road on the ground splits, that first.
            None if self.level == 1 && std::mem::take(&mut self.ascent_next) => {
                (Side::Right, Kind::Ascent)
            }
            // Begun at an exit of one kind, that one, on the side asked for
            // (a two-way road's on the right).
            None if self.first_kind.is_some() => {
                let asked = self.first_side.take().unwrap_or(Side::Right);
                let side = if two_way { Side::Right } else { asked };
                (side, self.first_kind.take().expect("asked for"))
            }
            // Otherwise the next in turn, on the side asked for if one is.
            None => {
                let side = self.first_side.take();
                self.draw(two_way, side, &mut rng)
            }
        };
        let target = -side.sign() * f64::from(INTERCHANGE_HEADING_DEG).to_radians();
        self.push(0.0, 0.0, f64::from(INTERCHANGE_LEAD));
        self.push_curve(
            target - heading,
            Self::bend_radius(u, f64::from(rng.next_unit())),
        );
        self.push(0.0, 0.0, f64::from(INTERCHANGE_BEFORE + INTERCHANGE_AFTER));
        let at = self.end() - f64::from(INTERCHANGE_AFTER);
        self.crossings.push_back(Crossing {
            index: self.interchanges,
            s: at,
            side,
            kind,
        });
        if !kind.has_entrance() {
            self.narrows.push_back((at, f64::INFINITY, side));
        } else if !kind.has_exit() {
            if let Some(open) = self.narrows.back_mut() {
                open.1 = at;
            }
        }
        if kind == Kind::Descent {
            // Down to the ground: from a little short of the crossing to the
            // nose of the gore past it, where the lane merges in.
            let nose = -crate::lanes::shape().nose_u();
            self.rises.push(Rise {
                from: at - f64::from(DESCENT_FROM),
                to: at + nose,
                by: GROUND_Y + CROSSING_LIFT - GUARDRAIL_DECK_Y,
            });
            self.level = 1;
        }
        if kind == Kind::Ascent {
            // Up to the freeway: from the nose of the gore where its right lane
            // has left to a little past the crossing, as a road comes down.
            let nose = crate::lanes::shape().nose_u();
            self.rises.push(Rise {
                from: at + nose,
                to: at + f64::from(DESCENT_FROM),
                by: GUARDRAIL_DECK_Y - GROUND_Y - CROSSING_LIFT,
            });
            self.level = 2;
        }
        self.interchanges += 1;
        let [lo, hi] = INTERCHANGE_SPACING.map(f64::from);
        self.next_interchange = self.end() + lo + (hi - lo) * f64::from(rng.next_unit());
    }

    /// The next interchange a road like this one (on its level, two-way if
    /// `two_way`) has in turn where it has no lane to give back: its round of
    /// them all ([`in_turn`]) is dealt shuffled, and each is laid once before
    /// any comes round again, so every road meets every kind it may lay. On
    /// `side` if asked (not a split, which a road lays only left to itself);
    /// a fresh round is dealt after what is left if nothing there fits.
    fn draw(&mut self, two_way: bool, side: Option<Side>, rng: &mut Rng) -> (Side, Kind) {
        let side = side.filter(|_| !two_way);
        let fits = |&(s, k): &(Side, Kind)| side.is_none_or(|want| s == want && k != Kind::Ascent);
        let level = self.level;
        let left = &mut self.in_turn[usize::from(level == 1) * 2 + usize::from(two_way)];
        if !left.iter().any(fits) {
            let mut round = in_turn(level, two_way).to_vec();
            shuffle(&mut round, rng);
            left.splice(0..0, round);
        }
        let at = left
            .iter()
            .rposition(fits)
            .expect("a fresh round has one on either side");
        left.remove(at)
    }

    /// Lay a straight and the curve after it, or an interchange when one is
    /// due.
    fn lay_section(&mut self, progress: f32) {
        if self.end() >= self.next_interchange {
            self.lay_interchange(progress);
            return;
        }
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
        // But no further than where the next interchange is due: then the
        // road runs straight on to it, and it comes next.
        let due = self.next_interchange - self.end();
        if straight >= due {
            self.push(0.0, 0.0, due);
            return;
        }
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
        let radius = Self::curve_radius(u, unit());
        self.push_curve(sign * angle, radius);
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
    /// curved pieces between straights. Not the bends that line the road up
    /// for an interchange, which turn as far as the interchange needs.
    fn turns(road: &Road) -> Vec<f64> {
        let mut turns = Vec::new();
        let mut turn = 0.0;
        let into_interchange = |s: f64| {
            road.crossings()
                .any(|c| (c.s - f64::from(INTERCHANGE_BEFORE) - s).abs() < 1e-6)
        };
        for p in &road.pieces {
            if p.k0 == 0.0 && p.k1 == 0.0 {
                if turn != 0.0 && !into_interchange(p.s0) {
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
    fn interchanges_line_up_at_45_degrees_and_cross_on_a_straight() {
        let road = road_to(30_000.0, 1.0);
        let crossings: Vec<Crossing> = road.crossings().copied().collect();
        assert!(crossings.len() >= 10, "{} interchanges", crossings.len());
        let first = crossings[0].s;
        assert!(first < 1500.0, "the first comes early on: {first}");
        let limit = f64::from(CURVE_HEADING_LIMIT_DEG).to_radians() + 1e-9;
        for pair in crossings.windows(2) {
            let gap = pair[1].s - pair[0].s;
            let spacing = f64::from(INTERCHANGE_SPACING[0] + INTERCHANGE_AFTER);
            assert!(gap > spacing, "interchanges {gap} apart");
        }
        for c in &crossings {
            // Straight from the end of the bend to well past the crossing.
            let from = c.s - f64::from(INTERCHANGE_BEFORE) + 1e-6;
            let to = c.s + f64::from(INTERCHANGE_AFTER) - 1e-6;
            let mut s = from;
            while s < to {
                assert_eq!(road.curvature(s), 0.0, "straight through {} at {s}", c.s);
                s += 5.0;
            }
            // Leaning toward its ramps' side, 45° off the axis...
            let heading = road.heading(c.s);
            let lean = -c.side.sign() * f64::from(INTERCHANGE_HEADING_DEG).to_radians();
            assert!(
                (heading - lean).abs() < 1e-9,
                "heading {}",
                heading.to_degrees()
            );
            // ...so the crossing road its ramps turn onto heads as far off it
            // the other way, within the limit too.
            let crossing_road = heading + c.side.sign() * std::f64::consts::FRAC_PI_2;
            assert!(crossing_road.abs() <= limit);
            assert!((crossing_road + heading).abs() < 1e-9);
        }
    }

    #[test]
    fn the_ground_opens_on_the_ramps_side_and_only_for_the_cut_on_the_other() {
        let road = road_to(4000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        let other = if c.side == Side::Left {
            Side::Right
        } else {
            Side::Left
        };
        assert_eq!(road.openness(c.s + 100.0, c.side), 1.0);
        assert!(road.kept_clear(c.s + 100.0, c.side));
        assert_eq!(road.openness(c.s + 100.0, other), 0.0);
        assert!(!road.kept_clear(c.s + 100.0, other));
        assert_eq!(road.openness(c.s + 5.0, other), 1.0);
        assert!(road.kept_clear(c.s + 5.0, other));
        let far = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND) + 1.0;
        assert_eq!(road.openness(c.s - far, c.side), 0.0);
        assert!(!road.kept_clear(c.s - far, c.side));
    }

    #[test]
    fn interchanges_come_every_700_or_so_and_never_crowd_each_other() {
        let open = 2.0 * f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        for seed in 0..8 {
            for progress in [0.0, 1.0] {
                let mut road = Road::new(seed);
                road.extend_to(40_000.0, progress);
                let at: Vec<f64> = road.crossings().map(|c| c.s).collect();
                assert!(at[0] < 1000.0, "the first at {}", at[0]);
                let gaps: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
                let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
                assert!(
                    (550.0..900.0).contains(&mean),
                    "seed {seed} at {progress}: one every {mean:.0}"
                );
                // Each one's open ground clear of the next's.
                let closest = gaps.iter().copied().fold(f64::INFINITY, f64::min);
                assert!(closest > open, "seed {seed}: two {closest:.0} apart");
            }
        }
    }

    #[test]
    fn each_road_lays_every_interchange_it_may_before_any_comes_round_again() {
        for (start, two_way) in [
            (Road::new(SEED), false),
            (Road::new(SEED).with_median(), true),
            (Road::new(SEED).on_ground(false), false),
            (Road::new(SEED).on_ground(true), true),
        ] {
            let mut road = start;
            road.extend_to(150_000.0, 0.5);
            // What the road laid on each level (the way it began) where it
            // had no lane to give back, in order; and how the freeway's
            // two-lane stretches got their lane back.
            let mut laid: [Vec<(Side, Kind)>; 2] = Default::default();
            let mut backs = Vec::new();
            for c in road.crossings() {
                let ground = c.kind.above() || c.kind == Kind::Ascent;
                assert_eq!(road.two_way(c.s).is_some(), two_way, "the way it began");
                match c.kind {
                    Kind::Descent => backs.push(true),
                    Kind::BelowEntrance => backs.push(false),
                    Kind::AboveEntrance => {}
                    kind => laid[usize::from(ground)].push((c.side, kind)),
                }
            }
            // Up and down, on both levels.
            for (picks, level) in laid.iter().zip([2, 1]) {
                let round = in_turn(level, two_way);
                assert!(picks.len() >= 2 * round.len(), "{level}: {picks:?}");
                for dealt in picks.chunks_exact(round.len()) {
                    for each in round {
                        assert!(dealt.contains(each), "{each:?} not in {dealt:?}");
                    }
                }
            }
            assert!(backs.len() >= 4);
            for dealt in backs.chunks_exact(2) {
                assert_ne!(dealt[0], dealt[1], "down to the ground as often");
            }
        }
    }

    #[test]
    fn the_first_interchange_can_be_set_on_either_side() {
        let first = |road: Road| {
            let mut road = road;
            road.extend_to(3000.0, 0.0);
            let c = *road.crossings().next().expect("an interchange");
            (c.side, c.kind)
        };
        let freeway = || Road::new(SEED);
        // On the left, only to a one-way road; on the right, to either, or
        // to the one asked for.
        assert_eq!(
            first(freeway().with_first_exit(Side::Left)),
            (Side::Left, Kind::BelowExit)
        );
        let (side, kind) = first(freeway().with_first_exit(Side::Right));
        assert!(side == Side::Right && matches!(kind, Kind::Below | Kind::BelowExit));
        for kind in [Kind::Below, Kind::BelowExit] {
            let road = freeway().with_first_exit(Side::Right).with_first_kind(kind);
            assert_eq!(first(road), (Side::Right, kind));
        }
        let one_way = || Road::new(SEED).on_ground(false);
        assert_eq!(
            first(one_way().with_first_exit(Side::Left)),
            (Side::Left, Kind::AboveExit)
        );
        for kind in [Kind::Above, Kind::AboveExit] {
            let road = one_way().with_first_exit(Side::Right).with_first_kind(kind);
            assert_eq!(first(road), (Side::Right, kind));
        }
        // A two-way road's ramps are on the right all the same.
        let two_way = Road::new(SEED).on_ground(true).with_first_exit(Side::Left);
        assert_eq!(first(two_way).0, Side::Right);
    }

    #[test]
    fn a_crossing_is_dropped_once_its_open_ground_is_behind() {
        let mut road = road_to(4000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        let reach = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        road.trim_before(c.s + reach - 1.0);
        assert_eq!(road.crossings().next().map(|k| k.s), Some(c.s));
        road.trim_before(c.s + reach + 1.0);
        assert_ne!(road.crossings().next().map(|k| k.s), Some(c.s));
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
