// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The road's lanes and ramps: what the road is across, at every point along
//! it.
//!
//! The freeway has three lanes, but not through an interchange. Before each
//! crossing an exit takes its edge lane on the ramps' side ([`Crossing::side`]):
//! for [`EXIT_ONLY`] the lane is exit-only, then its ramp leaves the road,
//! turns a right angle and drops onto the crossing road below. The freeway
//! runs on in two lanes over the crossing, and after it an entrance ramp
//! rises from the crossing road, turns onto the freeway and becomes its third
//! lane again. So an exit only ever leaves three lanes, and two lanes get
//! their third back before the next one.
//!
//! # The ramps
//!
//! Every ramp has the same shape ([`RampShape`]): it leaves the edge lane
//! where it is, turns away on a spiral, an arc and a spiral, runs on along the
//! crossing road and narrows away into it. It stays level with the road until
//! its gore's nose, where it is clear of it, then drops to the crossing road's
//! level by the end of its run. It is placed so that it lands as the crossing road's outer lane. An
//! exit on the left is its mirror image across the road, and an entrance the
//! exit's mirror image across the crossing road, driven the other way. Each
//! is laid out in its interchange's frame: `u` forward along the road from the
//! crossing (the road runs straight through an interchange, so that is just
//! `s` less the crossing's) and `x` across it, as an offset is.
//!
//! # For now
//!
//! The player cannot take a ramp yet: a row of posts closes the exit lane to
//! the player where the ramp leaves, and the entrance lane until it has
//! joined. Traffic in the exit lane takes the ramp.

use std::f64::consts::FRAC_PI_2;
use std::sync::OnceLock;

use stickshift_math::glam::DVec2;

use crate::config::{
    CROSSING_LIFT, EXIT_ONLY, GORE_GAP, GROUND_Y, GUARDRAIL_DECK_Y, GUARDRAIL_POST_HALF,
    GUARDRAIL_X, LANES, LANE_WIDTH, RAMP_HALF, RAMP_RADIUS, RAMP_RAIL, RAMP_SPIRAL, ROAD_WIDTH,
};
use crate::road::{Crossing, Kind, Road, Side, Taken};

/// The guardrails' inner faces: where across the road (as an offset from its
/// centreline, positive to the right) a car's body stops, each side. On a ramp
/// both can lie on the same side of the centreline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rails {
    /// The left face.
    pub(crate) left: f32,
    /// The right face.
    pub(crate) right: f32,
}

impl Default for Rails {
    /// The rails of a road of all its lanes: [`GUARDRAIL_X`] each side.
    fn default() -> Self {
        let face = GUARDRAIL_X - GUARDRAIL_POST_HALF;
        Self {
            left: -face,
            right: face,
        }
    }
}

impl Rails {
    /// How far out from the centreline the face on `side` is, toward that
    /// side.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn face(&self, side: Side) -> f32 {
        match side {
            Side::Left => -self.left,
            Side::Right => self.right,
        }
    }

    /// The face on the side `toward` points to: the right for a positive
    /// value, the left for a negative one.
    pub(crate) fn toward(&self, toward: f32) -> f32 {
        if toward < 0.0 {
            self.left
        } else {
            self.right
        }
    }

    /// Whether a body centred `offset` across, reaching `reach` each way,
    /// stands clear of both faces.
    pub(crate) fn clears(&self, offset: f32, reach: f32) -> bool {
        offset - reach >= self.left && offset + reach <= self.right
    }

    /// The same, with the face on `side` `face` out from the centreline.
    fn with(self, side: Side, face: f32) -> Self {
        match side {
            Side::Left => Self {
                left: -face,
                ..self
            },
            Side::Right => Self {
                right: face,
                ..self
            },
        }
    }
}

/// Which way a ramp runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ramp {
    /// Off the road, onto the crossing road.
    Exit,
    /// Off the crossing road, onto the road.
    Entrance,
}

/// One point along a ramp's centreline, in its interchange's frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RampPoint {
    /// Forward along the road from the crossing.
    pub(crate) u: f64,
    /// Across the road from its centreline, positive to the right.
    pub(crate) x: f64,
    /// The height of its surface.
    pub(crate) y: f32,
    /// Its heading, from the road's forward toward its right.
    pub(crate) phi: f64,
}

/// The plane position `u` forward of the crossing at `crossing` on `road` and
/// `x` across: the interchange's frame.
pub(crate) fn frame(road: &Road, crossing: &Crossing, u: f64, x: f64) -> DVec2 {
    let pose = road.pose(crossing.s);
    let right = pose.right();
    let forward = DVec2::new(-right.y, right.x);
    pose.at + forward * u + right * x
}

impl RampPoint {
    /// Across the ramp to its right, in the interchange's frame (`u`, `x`).
    pub(crate) fn right(&self) -> DVec2 {
        DVec2::new(-self.phi.sin(), self.phi.cos())
    }
}

/// Spacing of a ramp shape's stored points along it.
const STEP: f64 = 0.5;

/// How far short of its end a ramp's inner guardrail stops, beside the
/// crossing road's carriageway it joins.
const RAMP_JOIN: f64 = 15.0;

/// Where a ramp runs beside the carriageway of the crossing road it joins or
/// leaves, short of that road's level, how far out from the carriageway's
/// centre the two meet: just past the outer line of its two lanes. A road
/// above reaches out no further, so the ramp never runs under it; a ramp
/// reaches in no further ([`ramp_inside`]), so it never runs over a road
/// below's lanes. The edge between them is the ramp's inner barrier.
pub(crate) const BESIDE_RAMP: f64 = 1.6;

/// How far a ramp's guardrails stand in from its deck's edges.
const RAIL_INSET: f64 = (RAMP_HALF - RAMP_RAIL) as f64;

/// How far in from the centre of its lane a ramp's deck reaches, and where
/// its inner guardrail stands, `t` along it as an exit: [`RAMP_HALF`] and
/// [`RAMP_RAIL`], but never over the deck of a road it runs alongside, which
/// it meets edge to edge (negative where its lane is still all on that deck):
/// the road it leaves, all three lanes wide until its gore's nose; down at a
/// road below, the one it merges into, all three lanes wide from the nose of
/// the gore where they meet; and up beside a road above (`above`), never
/// nearer that road's carriageway's centre than [`BESIDE_RAMP`], its
/// guardrail coming in with its deck's edge as far as its lane's line.
pub(crate) fn ramp_inside(t: f64, above: bool) -> (f32, f32) {
    let shape = shape();
    let full = f64::from(RAMP_HALF);
    let half = f64::from(0.5 * ROAD_WIDTH);
    let p = shape.at(t);
    let mut deck = full;
    // The road it leaves.
    if t < shape.meets {
        deck = deck.min((p.x - half) / p.phi.cos());
    }
    if above {
        if let Some(edge) = shape.across_to(t, -BESIDE_RAMP) {
            deck = deck.min(f64::from(LANE_WIDTH) - edge);
        }
    } else if t > shape.length - shape.meets {
        // The road below it merges into.
        let out = shape.centre(shape.length).u - p.u;
        deck = deck.min((out - half) / p.phi.sin());
    }
    let deck = deck.max(-full);
    let line = 0.5 * f64::from(LANE_WIDTH) + f64::from(GUARDRAIL_POST_HALF);
    let rail = (deck - RAIL_INSET).clamp(line, f64::from(RAMP_RAIL));
    (deck as f32, rail as f32)
}

/// Where along the road between `from` and `to` its lanes change at a stroke
/// rather than bit by bit: at the noses of its ramps' gores, and on a ramp
/// taken, where it leaves, where its inner guardrail begins and ends, and
/// where it joins the crossing road. A mesh bent along the road needs a row
/// at each, or it smears the change across its row.
pub(crate) fn breaks(road: &Road, from: f64, to: f64) -> Vec<f64> {
    let shape = shape();
    let mut at: Vec<f64> = road
        .crossings()
        .flat_map(|c| [c.s + shape.nose_u(), c.s - shape.nose_u()])
        .collect();
    if let Some(t) = road.taken() {
        at.extend([
            t.s,
            t.s + shape.meets,
            t.s + t.nose,
            t.s + shape.joins(t.up),
            t.s + t.length,
        ]);
        if !t.up {
            at.push(t.s + t.length - shape.meets);
        }
    }
    at.retain(|s| *s > from && *s < to);
    at.sort_by(f64::total_cmp);
    at
}

/// The shape every ramp follows, as an exit on the right: the centreline of
/// the road a ramp is the edge lane of. That road leaves the freeway along its
/// centreline (`t = 0`, where the ramp's lane leaves the freeway's edge lane),
/// turns a right angle on [`RAMP_RADIUS`] plus a lane, so its edge lane turns
/// on [`RAMP_RADIUS`], and ends square to the freeway on the centreline of the
/// crossing road's near carriageway, whose outer lane its edge lane becomes.
/// A ramp taken is exactly that road ([`Road::take_ramp`]).
#[derive(Debug, Clone)]
pub(crate) struct RampShape {
    /// The centreline every [`STEP`] along it.
    centre: Vec<RampPoint>,
    /// Its length: the length of its turn.
    pub(crate) length: f64,
    /// Where along it its gore's nose is: where the ramp's deck has drawn
    /// [`GORE_GAP`] clear of the freeway's two-lane edge. The ramp stays level
    /// with the freeway until here.
    pub(crate) nose: f64,
    /// Where along it the inner edge of its deck comes level with its gore's
    /// nose along the road: short of here the road's deck (all three lanes
    /// wide until the nose) runs under its lane and it meets that deck's edge;
    /// from here its own edge is clear of the road's ([`ramp_inside`]). Both
    /// decks so change width on the one line square across the road.
    pub(crate) meets: f64,
    /// The radius its centreline turns on.
    pub(crate) radius: f64,
    /// The spirals its turn eases in and out over.
    pub(crate) spiral: f64,
}

impl RampShape {
    /// The point of its centreline `t` along it.
    pub(crate) fn centre(&self, t: f64) -> RampPoint {
        let t = t.clamp(0.0, self.length);
        let i = ((t / STEP).floor() as usize).min(self.centre.len() - 2);
        let (a, b) = (self.centre[i], self.centre[i + 1]);
        let from = i as f64 * STEP;
        let gap = ((i + 1) as f64 * STEP).min(self.length) - from;
        let f = ((t - from) / gap.max(1e-12)).clamp(0.0, 1.0);
        RampPoint {
            u: a.u + (b.u - a.u) * f,
            x: a.x + (b.x - a.x) * f,
            y: a.y + (b.y - a.y) * f as f32,
            phi: a.phi + (b.phi - a.phi) * f,
        }
    }

    /// The point of the ramp itself (the centre of its lane) `t` along it: a
    /// lane to the right of the centreline, inside its turn.
    pub(crate) fn at(&self, t: f64) -> RampPoint {
        let c = self.centre(t);
        let right = c.right() * f64::from(LANE_WIDTH);
        RampPoint {
            u: c.u + right.x,
            x: c.x + right.y,
            ..c
        }
    }

    /// The ramp's lane's centre across the road at `u`, where it runs
    /// forward, short of its end.
    fn x_at(&self, u: f64) -> f64 {
        self.at_u(u).x
    }

    /// The ramp's lane where it is `u` along the road from the crossing,
    /// where it runs forward, short of its end.
    fn at_u(&self, u: f64) -> RampPoint {
        let mut t = 0.0;
        let mut last = self.at(0.0);
        while t < self.length {
            let next = self.at(t + STEP);
            if next.u >= u {
                let f = ((u - last.u) / (next.u - last.u).max(1e-9)).clamp(0.0, 1.0);
                return RampPoint {
                    u,
                    x: last.x + (next.x - last.x) * f,
                    y: last.y + (next.y - last.y) * f as f32,
                    phi: last.phi + (next.phi - last.phi) * f,
                };
            }
            last = next;
            t += STEP;
        }
        last
    }

    /// The face of the ramp's outer guardrail across the road at `u`, where
    /// it runs forward: the edge of the paved gore between the road and the
    /// ramp, up to the nose.
    fn outer_face_at(&self, u: f64) -> f32 {
        let p = self.at_u(u);
        (p.x + f64::from(RAMP_RAIL - GUARDRAIL_POST_HALF) * p.phi.cos()) as f32
    }

    /// How far across the road, at the nose, a car has to be to be on the
    /// ramp's side of the crash cushion there: halfway between the road's
    /// two-lane edge and the ramp's deck.
    pub(crate) fn split(&self) -> f32 {
        let p = self.at(self.nose);
        let ramp_edge = p.x - f64::from(RAMP_HALF) * p.phi.cos();
        (0.5 * (f64::from(LANE_WIDTH) + ramp_edge)) as f32
    }

    /// Where along it its inner guardrail stops, beside the crossing road's
    /// carriageway: down at a road below, at the nose of the gore where the
    /// two meet; up beside a road above, [`RAMP_JOIN`] short of its end, where
    /// the edge of that road's deck takes over.
    pub(crate) fn joins(&self, above: bool) -> f64 {
        if above {
            self.length - RAMP_JOIN
        } else {
            self.landed(false)
        }
    }

    /// How far across from its centreline (to its right, as an exit to the
    /// right) a barrier along the crossing road stands, `t` along it: the
    /// barrier `w` across from the centre of the carriageway it joins, toward
    /// that road's median. `None` where it does not yet run beside it.
    fn across_to(&self, t: f64, w: f64) -> Option<f64> {
        let c = self.centre(t);
        let end = self.centre(self.length);
        let sin = c.phi.sin();
        (sin > 0.5).then(|| (c.u - end.u - w) / sin)
    }

    /// Where the ramp leaves the road, forward from the crossing.
    pub(crate) fn diverge(&self) -> f64 {
        self.centre[0].u
    }

    /// Where its gore's nose is, forward from the crossing.
    pub(crate) fn nose_u(&self) -> f64 {
        self.at(self.nose).u
    }

    /// Where along it the ramp has reached the crossing road's level: down to
    /// a road below, by the nose of the gore where it meets that road (as far
    /// from the end as the nose it left by is from the start), so it merges
    /// at grade; up to a road above, by the end of the turn, beside that
    /// road's deck.
    pub(crate) fn landed(&self, above: bool) -> f64 {
        if above {
            self.length
        } else {
            self.length - self.nose
        }
    }

    /// How far the ramp's surface `t` along it has dropped from the freeway's
    /// on its way down a level, or (`above`) climbed from the road below's on
    /// its way up: level until the nose, then easing to the other level by
    /// where it lands ([`Self::landed`]).
    pub(crate) fn drop(&self, t: f64, above: bool) -> f32 {
        let fall = f64::from(crossing_y() - GUARDRAIL_DECK_Y);
        let q = (t - self.nose) / (self.landed(above) - self.nose);
        (fall * ease(q)) as f32
    }
}

/// The surface height of the crossing road.
pub(crate) fn crossing_y() -> f32 {
    GROUND_Y + CROSSING_LIFT
}

/// How far a ramp has dropped `q` of the way down: a linear grade with
/// parabolic ends, so it tips over and lands gently.
pub(crate) fn ease(q: f64) -> f64 {
    let b = 0.2;
    let q = q.clamp(0.0, 1.0);
    let scale = 1.0 / (2.0 * b * (1.0 - b));
    if q < b {
        q * q * scale
    } else if q > 1.0 - b {
        1.0 - (1.0 - q) * (1.0 - q) * scale
    } else {
        (q - 0.5 * b) / (1.0 - b)
    }
}

/// The ramp shape, laid out once.
pub(crate) fn shape() -> &'static RampShape {
    static SHAPE: OnceLock<RampShape> = OnceLock::new();
    SHAPE.get_or_init(lay_shape)
}

fn lay_shape() -> RampShape {
    let radius = f64::from(RAMP_RADIUS + LANE_WIDTH);
    let spiral = f64::from(RAMP_SPIRAL);
    // The turn's curvature `t` along it: a spiral each end. A spiral turns
    // half what an arc of its length does, so the two of them turn what one
    // spiral's length of arc would: `length` long turns a right angle.
    let length = FRAC_PI_2 * radius + spiral;
    let k = 1.0 / radius;
    // Its heading `t` along it, exactly: the integral of a curvature that
    // ramps up over a spiral, holds, and ramps down over another.
    let heading = |t: f64| {
        let t = t.clamp(0.0, length);
        if t < spiral {
            k * t * t / (2.0 * spiral)
        } else if t < length - spiral {
            k * (0.5 * spiral + t - spiral)
        } else {
            let left = length - t;
            FRAC_PI_2 - k * left * left / (2.0 * spiral)
        }
    };
    let n = (length / STEP).ceil() as usize;
    let mut centre = Vec::with_capacity(n + 1);
    let (mut u, mut x) = (0.0, 0.0);
    for i in 0..=n {
        let t = (i as f64 * STEP).min(length);
        if i > 0 {
            // Simpson's rule on the direction over the step.
            let a = ((i - 1) as f64 * STEP).min(length);
            let (pa, pm, pb) = (heading(a), heading(0.5 * (a + t)), heading(t));
            let h = (t - a) / 6.0;
            u += (pa.cos() + 4.0 * pm.cos() + pb.cos()) * h;
            x += (pa.sin() + 4.0 * pm.sin() + pb.sin()) * h;
        }
        centre.push(RampPoint {
            u,
            x,
            y: 0.0,
            phi: heading(t),
        });
    }
    // End on the centreline of the crossing road's near carriageway, beyond
    // the median.
    let end = centre[n].u;
    let carriageway = -f64::from(median_x());
    for p in &mut centre {
        p.u += carriageway - end;
    }
    let mut shape = RampShape {
        centre,
        length,
        nose: 0.0,
        meets: 0.0,
        radius,
        spiral,
    };
    let edge = f64::from(LANE_WIDTH + GORE_GAP);
    let mut t = 0.0;
    while t < length {
        let p = shape.at(t);
        if p.x - f64::from(RAMP_HALF) * p.phi.cos() >= edge {
            break;
        }
        t += STEP;
    }
    shape.nose = t;
    // Where its deck's inner edge is level with the nose, by halving.
    let nose_u = shape.at(shape.nose).u;
    let edge_u = |t: f64| {
        let p = shape.at(t);
        p.u + f64::from(RAMP_HALF) * p.phi.sin()
    };
    let (mut lo, mut hi) = (0.0, shape.nose);
    for _ in 0..50 {
        let mid = 0.5 * (lo + hi);
        if edge_u(mid) < nose_u {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    shape.meets = hi;
    let top = GUARDRAIL_DECK_Y;
    for (i, p) in shape.centre.clone().iter().enumerate() {
        let t = (i as f64 * STEP).min(length);
        shape.centre[i] = RampPoint {
            y: top + shape.drop(t, false),
            ..*p
        };
    }
    shape
}

/// The point `t` along the `ramp` of an interchange whose ramps are on
/// `side`, from where it starts (off the road for an exit, off the crossing
/// road for an entrance). With the crossing road `above`, the ramps climb
/// where they would drop, and drop where they would climb, landing at its
/// level by the end ([`RampShape::landed`]).
pub(crate) fn ramp_point(ramp: Ramp, side: Side, above: bool, t: f64) -> RampPoint {
    let shape = shape();
    let sign = side.sign();
    // How far along the exit's shape it is.
    let along = match ramp {
        Ramp::Exit => t,
        Ramp::Entrance => shape.length - t,
    };
    let p = match ramp {
        Ramp::Exit => shape.at(t),
        Ramp::Entrance => {
            let p = shape.at(along);
            RampPoint {
                u: -p.u,
                phi: -p.phi,
                ..p
            }
        }
    };
    let y = if above {
        crossing_y() - shape.drop(along, true)
    } else {
        p.y
    };
    RampPoint {
        x: sign * p.x,
        phi: sign * p.phi,
        y,
        ..p
    }
}

/// The point `t` along the `ramp` of an interchange of `kind` whose ramps are
/// on `side` ([`ramp_point`]): where the freeway comes down to the road it
/// crosses ([`Kind::Descent`]), the entrance from that road stays at its
/// level all the way, the freeway coming down to meet it; and where a road on
/// the ground splits and rises ([`Kind::Ascent`]), the exit onto that road
/// stays there too.
pub(crate) fn ramp_point_on(kind: Kind, ramp: Ramp, side: Side, t: f64) -> RampPoint {
    let p = ramp_point(ramp, side, kind.above(), t);
    if matches!(kind, Kind::Descent | Kind::Ascent) {
        RampPoint {
            y: crossing_y(),
            ..p
        }
    } else {
        p
    }
}

/// The lane on `side`: the edge lane a ramp leaves or joins.
pub(crate) fn edge_lane(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => LANES - 1,
    }
}

/// The interchange around `s`, if `s` lies in its stretch of road: the
/// crossing, and how far `s` is from it.
fn around(road: &Road, s: f64) -> Option<(Crossing, f64)> {
    let reach = -shape().diverge() + f64::from(EXIT_ONLY);
    road.crossing_near(s, reach).map(|c| (*c, s - c.s))
}

/// What the road is like `u` from a crossing on its ramps' side.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    /// All three lanes.
    Full,
    /// The edge lane is exit-only.
    ExitOnly,
    /// The exit's ramp is leaving the edge lane: `q` of the way to its nose.
    Leaving(f32),
    /// Two lanes.
    Narrow,
    /// The entrance's ramp is joining as the edge lane: `q` of the way from
    /// its nose to a full lane.
    Joining(f32),
}

fn part(u: f64, kind: Kind) -> Part {
    let shape = shape();
    let (diverge, nose) = (shape.diverge(), shape.nose_u());
    let q = |from: f64, to: f64| ((u - from) / (to - from)).clamp(0.0, 1.0) as f32;
    // Before the crossing, an exit (or, without one, two lanes still from
    // the last exit up); after it, an entrance (or, without one, two lanes
    // until the next entrance down).
    let before = if !kind.has_exit() {
        Part::Narrow
    } else if u < diverge - f64::from(EXIT_ONLY) {
        Part::Full
    } else if u < diverge {
        Part::ExitOnly
    } else if u < nose {
        Part::Leaving(q(diverge, nose))
    } else {
        Part::Narrow
    };
    let after = if !kind.has_entrance() {
        Part::Narrow
    } else if u > -diverge {
        Part::Full
    } else if u > -nose {
        Part::Joining(q(-nose, -diverge))
    } else {
        Part::Narrow
    };
    if u < nose {
        before
    } else if u > -nose {
        after
    } else {
        Part::Narrow
    }
}

/// The interchange at `s` and the part of it there, if any.
fn here(road: &Road, s: f64) -> Option<(Crossing, f64, Part)> {
    around(road, s).map(|(c, u)| (c, u, part(u, c.kind)))
}

/// The side of the road whose edge lane is not a plain lane at `s`, how far
/// `s` is from the interchange there (if there is one), and what that lane
/// is doing: through an interchange as [`here`]; between an exit with no
/// way back and the entrance after it, gone on their side.
fn section(road: &Road, s: f64) -> Option<(Side, f64, Part)> {
    if let Some((c, u, part)) = here(road, s) {
        return Some((c.side, u, part));
    }
    let nose = shape().nose_u();
    road.narrowed(s, nose, nose)
        .map(|side| (side, 0.0, Part::Narrow))
}

/// The side of the road at `s` whose edge lane is gone for a stretch of two
/// lanes ([`Part::Narrow`]), if it is: walls, buildings and lamps come in to
/// the narrower road there.
pub(crate) fn narrow_side(road: &Road, s: f64) -> Option<Side> {
    if taken(road, s).is_some_and(|(_, on)| on == OnTaken::Ramp) {
        return None;
    }
    section(road, s).and_then(|(side, _, part)| (part == Part::Narrow).then_some(side))
}

/// Where the road at `s` is on a ramp it took ([`Road::take_ramp`]).
#[derive(Debug, Clone, Copy, PartialEq)]
enum OnTaken {
    /// On the ramp: one lane, the edge lane on its side.
    Ramp,
    /// Past it, on the crossing road's carriageway: three lanes, the median
    /// on the other side.
    Carriageway,
}

/// The ramp the road took and where `s` is on it, if `s` is past where it
/// left.
fn taken(road: &Road, s: f64) -> Option<(Taken, OnTaken)> {
    let t = road.taken()?;
    let v = s - t.s;
    if v < 0.0 {
        None
    } else if v < t.length {
        Some((t, OnTaken::Ramp))
    } else {
        Some((t, OnTaken::Carriageway))
    }
}

/// The side of the road its median is on at `s`, if it is two-way there: the
/// crossing road a ramp taken leads to is, its other carriageway beyond the
/// median.
pub(crate) fn two_way(road: &Road, s: f64) -> Option<Side> {
    road.two_way(s)
}

/// Where across the road at `s` a two-way road's median runs, if it is
/// two-way there. Its other carriageway is the mirror of its own across that
/// line: lanes narrowing and coming back, ramps leaving and joining, as its
/// own do. (The mirror of its exit is where the traffic coming the other way
/// joins it, and of its entrance, where that traffic leaves.)
pub(crate) fn mirror_line(road: &Road, s: f64) -> Option<f32> {
    two_way(road, s).map(|side| side.sign() as f32 * median_x())
}

/// Whether the road at `s` is in by a lane on `side` ([`narrow_side`]): its
/// own edge lane gone, or on a two-way road's median side, its other
/// carriageway's, the mirror of its own.
pub(crate) fn narrowed_on(road: &Road, s: f64, side: Side) -> bool {
    let narrow = narrow_side(road, s);
    narrow == Some(side) || (two_way(road, s) == Some(side) && narrow == Some(side.other()))
}

/// How far out from the centreline a two-way road's median barrier stands: as
/// far as its guardrail on the other side, so the gap from the yellow line to
/// either is the same.
pub(crate) fn median_x() -> f32 {
    GUARDRAIL_X
}

/// How far out from the centreline the centre of a two-way road's other
/// carriageway is: past the median, as far again as the road's own centre
/// is from it.
pub(crate) fn far_centre() -> f32 {
    2.0 * median_x()
}

/// Where car bodies stop across the road at `s`: the guardrails, and only
/// those. Through an interchange, on its ramps' side, the paved gore runs on
/// out to the ramp's own outer guardrail until the nose, where a car goes one
/// side of the crash cushion or the other; past it, the road's rail at its
/// two-lane edge. On a ramp taken, its own rails either side of its lane;
/// past it, the rail on the outside and the median on the other.
pub(crate) fn rails(road: &Road, s: f64) -> Rails {
    let full = Rails::default();
    if let Some((t, OnTaken::Ramp)) = taken(road, s) {
        // Across toward the ramp's side: its rails' faces.
        let outer = LANE_WIDTH + RAMP_RAIL - GUARDRAIL_POST_HALF;
        let along = s - t.s;
        // Inside: its guardrail, up to where it stops. Past it, up beside a
        // road above, the edge of that road's deck; down at a road below,
        // landed, nothing until that road's median (or a one-way road's
        // guardrail where a median would stand).
        let (deck, rail) = ramp_inside(along, t.up);
        let inner = if along < shape().joins(t.up) {
            LANE_WIDTH - rail + GUARDRAIL_POST_HALF
        } else if t.up {
            LANE_WIDTH - deck
        } else {
            let median = if road.two_way(t.s + t.length).is_some() {
                median_x() - 0.3
            } else {
                GUARDRAIL_X - GUARDRAIL_POST_HALF
            };
            shape()
                .across_to(along, f64::from(median))
                .map_or(-0.5 * ROAD_WIDTH, |at| at as f32)
        };
        let sign = t.side.sign() as f32;
        let (a, b) = (sign * inner, sign * outer);
        return Rails {
            left: a.min(b),
            right: a.max(b),
        };
    }
    let base = match two_way(road, s) {
        Some(median) => full.with(median, median_x() - 0.3),
        None => full,
    };
    let Some((side, u, part)) = section(road, s) else {
        return base;
    };
    let wide = GUARDRAIL_X - GUARDRAIL_POST_HALF;
    let narrow = wide - LANE_WIDTH;
    let shape = shape();
    let face = match part {
        Part::Full | Part::ExitOnly => wide,
        Part::Leaving(_) => wide.max(shape.outer_face_at(u)),
        Part::Narrow => narrow,
        Part::Joining(_) => wide.max(shape.outer_face_at(-u)),
    };
    base.with(side, face)
}

/// The road's own guardrail on `side` at `s`, as an offset from the
/// centreline, if it has one there: none where a ramp leaves or joins. On a
/// ramp taken its rails stand either side of its lane (the inner one from its
/// gore's nose), and past it the median barrier stands in for the rail on the
/// median's side.
pub(crate) fn guardrail(road: &Road, s: f64, side: Side) -> Option<f32> {
    let sign = side.sign() as f32;
    let wide = GUARDRAIL_X;
    if let Some((t, OnTaken::Ramp)) = taken(road, s) {
        let out = t.side.sign() as f32;
        let along = s - t.s;
        return if side == t.side {
            Some(out * (LANE_WIDTH + RAMP_RAIL))
        } else {
            (along >= t.nose && along < shape().joins(t.up))
                .then(|| out * (LANE_WIDTH - ramp_inside(along, t.up).1))
        };
    }
    if two_way(road, s) == Some(side) {
        return None;
    }
    match section(road, s) {
        Some((ramps, _, part)) if ramps == side => match part {
            Part::Full | Part::ExitOnly => Some(sign * wide),
            Part::Leaving(_) | Part::Joining(_) => None,
            Part::Narrow => Some(sign * (wide - LANE_WIDTH)),
        },
        _ => Some(sign * wide),
    }
}

/// The edges of the road's deck across from its centreline at `s`, left and
/// right (the left negative). Where a ramp leaves or joins, the deck on its
/// side reaches out to the ramp's centreline, which the ramp's own deck
/// carries on from.
pub(crate) fn deck_edges(road: &Road, s: f64) -> (f32, f32) {
    let half = 0.5 * ROAD_WIDTH;
    if let Some((t, OnTaken::Ramp)) = taken(road, s) {
        let sign = t.side.sign() as f32;
        let (inside, _) = ramp_inside(s - t.s, t.up);
        let (a, b) = (
            sign * (LANE_WIDTH - inside),
            sign * (LANE_WIDTH + RAMP_HALF),
        );
        return (a.min(b), a.max(b));
    }
    // A two-way road's surface runs on under its median barrier.
    let (left, right) = match two_way(road, s) {
        Some(Side::Left) => (-median_x(), half),
        Some(Side::Right) => (-half, median_x()),
        None => (-half, half),
    };
    let Some((side, _, part)) = section(road, s) else {
        return (left, right);
    };
    let edge = match part {
        // All three lanes wide where a ramp leaves or joins: its own deck
        // carries on from the edge ([`ramp_inside`]).
        Part::Full | Part::ExitOnly | Part::Leaving(_) | Part::Joining(_) => half,
        Part::Narrow => half - LANE_WIDTH,
    };
    match side {
        Side::Left => (-edge, right),
        Side::Right => (left, edge),
    }
}

/// The lanes painted on the road at `s`, and the one marked exit-only, if
/// any. The edge lane on a ramp's side is not, where its ramp is leaving or
/// joining: the ramp's own lines carry it.
pub(crate) fn painted(road: &Road, s: f64) -> ([bool; LANES], Option<usize>) {
    let mut lanes = [true; LANES];
    if let Some((t, OnTaken::Ramp)) = taken(road, s) {
        return (ramp_lane(t), None);
    }
    let Some((side, _, part)) = section(road, s) else {
        return (lanes, None);
    };
    let lane = edge_lane(side);
    match part {
        Part::Full => (lanes, None),
        Part::ExitOnly => (lanes, Some(lane)),
        Part::Leaving(_) | Part::Narrow | Part::Joining(_) => {
            lanes[lane] = false;
            (lanes, None)
        }
    }
}

/// The lane open at `s` whose centre is nearest `offset`: where a car begins
/// again across the road after a crash there, so it never begins outside the
/// road's rails (on a ramp taken, it is the ramp's lane).
pub(crate) fn nearest_open(road: &Road, s: f64, offset: f32) -> usize {
    let open = open(road, s);
    let centre = |lane: usize| (lane as f32 - 0.5 * (LANES - 1) as f32) * LANE_WIDTH;
    (0..LANES)
        .filter(|lane| open[*lane])
        .min_by(|a, b| {
            (centre(*a) - offset)
                .abs()
                .total_cmp(&(centre(*b) - offset).abs())
        })
        .unwrap_or(LANES / 2)
}

/// Whether a car `offset` across the road at `s` is going along a ramp: on
/// one taken, or in the lane of an exit's ramp leaving the road, past the
/// line into it, following it off. It slows to what the ramp's turn allows
/// there.
pub(crate) fn on_ramp(road: &Road, s: f64, offset: f32) -> bool {
    if let Some((_, OnTaken::Ramp)) = taken(road, s) {
        return true;
    }
    leaving(road, s).is_some_and(|(c, _)| offset * c.side.sign() as f32 > 0.5 * LANE_WIDTH)
}

/// The lanes traffic may drive in at `s`. The exit lane closes where its ramp
/// leaves (the cars in it have taken the ramp), and opens again where the
/// entrance's ramp joins, for the cars coming up it.
pub(crate) fn open(road: &Road, s: f64) -> [bool; LANES] {
    let mut lanes = [true; LANES];
    if let Some((t, OnTaken::Ramp)) = taken(road, s) {
        return ramp_lane(t);
    }
    if let Some((side, _, part)) = section(road, s) {
        if matches!(part, Part::Leaving(_) | Part::Narrow) {
            lanes[edge_lane(side)] = false;
        }
    }
    lanes
}

/// The lanes traffic may move into at `s`: not the exit lane once it is
/// exit-only, nor the entrance lane until it is a lane of its own.
pub(crate) fn joinable(road: &Road, s: f64) -> [bool; LANES] {
    let mut lanes = [true; LANES];
    if let Some((t, OnTaken::Ramp)) = taken(road, s) {
        return ramp_lane(t);
    }
    if let Some((side, _, part)) = section(road, s) {
        if !matches!(part, Part::Full) {
            lanes[edge_lane(side)] = false;
        }
    }
    lanes
}

/// The exit whose ramp is leaving the road at `s`, between its diverge and
/// its gore's nose, and the lane it leaves: a car in that lane there follows
/// the ramp off the road ([`shift`], [`aim`]).
pub(crate) fn leaving(road: &Road, s: f64) -> Option<(Crossing, usize)> {
    match here(road, s) {
        Some((c, _, Part::Leaving(_))) => Some((c, edge_lane(c.side))),
        _ => None,
    }
}

/// The exit a car in its ramp's lane at `s` has just taken, and that lane:
/// past its gore's nose, by less than [`TAKING`].
pub(crate) fn taking(road: &Road, s: f64) -> Option<(Crossing, usize)> {
    let nose = shape().nose_u();
    let (c, u) = around(road, s)?;
    (c.kind.has_exit() && (nose..nose + TAKING).contains(&u)).then(|| (c, edge_lane(c.side)))
}

/// How far past an exit's gore's nose a car still in its ramp's lane is
/// taken off the road onto the ramp.
const TAKING: f64 = 10.0;

/// Where a lane's line runs at some point along the road, against where it
/// runs on a plain road: moved across, and turned off the road's line.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Shift {
    /// How far across it is moved, signed as an offset.
    pub(crate) by: f32,
    /// How fast it moves across, per unit along the road.
    pub(crate) slope: f32,
}

/// Where each lane's line runs at `s` ([`Shift`]): where an exit's ramp is
/// leaving the road, the lane it leaves from runs out along the ramp, so the
/// cars in it follow the ramp off.
pub(crate) fn shift(road: &Road, s: f64) -> [Shift; LANES] {
    let mut shift = [Shift::default(); LANES];
    if let Some((c, u, Part::Leaving(_))) = here(road, s) {
        let sign = c.side.sign() as f32;
        let p = shape().at_u(u);
        shift[edge_lane(c.side)] = Shift {
            by: sign * (p.x as f32 - LANE_WIDTH),
            slope: sign * p.phi.tan() as f32,
        };
    }
    shift
}

/// The heading against the road of the lane a car `offset` across it at `s`
/// keeps to: along the road, but where an exit's ramp is leaving it, turned
/// with the ramp's lane as far as the car is into that lane, from none at the
/// line into it to all of it on the lane's centre. The chase camera looks
/// that way, so it turns with the car going off along the ramp, and is
/// already looking down the ramp when the car takes it.
pub(crate) fn lane_heading(road: &Road, s: f64, offset: f32) -> f64 {
    let Some((c, u, Part::Leaving(_))) = here(road, s) else {
        return 0.0;
    };
    let sign = c.side.sign();
    let p = shape().at_u(u);
    let line = 0.5 * f64::from(LANE_WIDTH);
    let into = ((f64::from(offset) * sign - line) / (p.x - line)).clamp(0.0, 1.0);
    into * sign * p.phi
}

/// Where each lane's line runs at `s` for the traffic coming the other way
/// on a two-way road's other carriageway, in its own frame (its right
/// toward that carriageway's outer edge): where it leaves by the mirror of
/// the road's entrance, the lane it leaves from runs out along that ramp.
pub(crate) fn oncoming_shift(road: &Road, s: f64) -> [Shift; LANES] {
    let mut shift = [Shift::default(); LANES];
    if let Some((c, u, Part::Joining(_))) = here(road, s) {
        // Driving back down the road, out along the entrance's ramp the way
        // a car comes up it.
        let p = shape().at_u(-u);
        shift[edge_lane(c.side)] = Shift {
            by: p.x as f32 - LANE_WIDTH,
            slope: p.phi.tan() as f32,
        };
    }
    shift
}

/// The exit a car coming the other way on a two-way road's other
/// carriageway, in its edge lane at `s`, has just taken, and that lane: the
/// mirror of the road's entrance, past its gore's nose (from its side) by
/// less than [`TAKING`].
pub(crate) fn oncoming_taking(road: &Road, s: f64) -> Option<(Crossing, usize)> {
    let nose = -shape().nose_u();
    let (c, u) = around(road, s)?;
    (c.kind.has_entrance() && (nose - TAKING..=nose).contains(&u)).then(|| (c, edge_lane(c.side)))
}

/// How far along an exit's ramp a car in its lane `u` along the road from
/// its crossing is, where the ramp runs forward of the crossing.
pub(crate) fn along_ramp(u: f64) -> f64 {
    let shape = shape();
    let mut t = 0.0;
    let mut last = shape.at(0.0).u;
    while t < shape.length {
        let next = shape.at(t + STEP).u;
        if next >= u {
            let f = ((u - last) / (next - last).max(1e-9)).clamp(0.0, 1.0);
            return t + STEP * f;
        }
        last = next;
        t += STEP;
    }
    shape.length
}

/// The heading against the road a car `offset` across it at `s` straightens
/// toward with no key held: down the road (`0`), but in the lane of an exit's
/// ramp leaving it, past the line into that lane, toward the point of the
/// ramp's lane [`AIM_AHEAD`] on, so it follows the ramp off the road.
pub(crate) fn aim(road: &Road, s: f64, offset: f32) -> f32 {
    let Some((c, _)) = leaving(road, s) else {
        return 0.0;
    };
    let sign = c.side.sign() as f32;
    if offset * sign <= 0.5 * LANE_WIDTH {
        return 0.0;
    }
    let ahead = sign * shape().x_at(s - c.s + AIM_AHEAD) as f32;
    ((ahead - offset) / AIM_AHEAD as f32).atan()
}

/// How far ahead along a ramp's lane a car following it off the road aims.
const AIM_AHEAD: f64 = 10.0;

/// The one lane of a ramp taken.
fn ramp_lane(t: Taken) -> [bool; LANES] {
    let mut lanes = [false; LANES];
    lanes[edge_lane(t.side)] = true;
    lanes
}

/// Take the exit of the interchange at `crossing` on `road`: from where its
/// ramp leaves, the road is the ramp's road ([`RampShape`]), dropping (or
/// climbing, to a crossing road above) to the crossing road's level and
/// going on along it.
pub(crate) fn take_exit(road: &mut Road, crossing: &Crossing) {
    let shape = shape();
    let end = shape.centre(shape.length);
    // Its own ground and buildings begin where it leaves the ground the road
    // it came off laid around the interchange: the edge of that road's
    // terrain, and a building's depth past it.
    let edge = shape.length + f64::from(0.5 * crate::config::TERRAIN_W) - end.x.abs();
    road.take_ramp(
        crossing.s + shape.diverge(),
        crossing.side,
        shape.radius,
        shape.spiral,
        shape.length,
        shape.nose,
        crossing.kind,
        edge,
    );
}

/// Where along the road the exit ramp of the interchange at `crossing`
/// leaves it, and where the entrance ramp's merge has become a full lane.
pub(crate) fn span(crossing: &Crossing) -> (f64, f64) {
    let d = shape().diverge();
    (crossing.s + d, crossing.s - d)
}

/// Where along its ramp a car coming up the entrance becomes one of the road's
/// traffic: its nose, where the lane it joins as opens to traffic.
pub(crate) fn entrance_join() -> f64 {
    let shape = shape();
    shape.length - shape.nose
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::SEED;

    /// The interchanges a freeway (two-way if `two_way`) lays, from each of a
    /// dozen seeds, up to where it comes down to the ground (if it does),
    /// past which it is a road on the ground.
    fn on_the_freeway(two_way: bool) -> Vec<Vec<Crossing>> {
        (0..12)
            .map(|seed| {
                let road = Road::new(seed);
                let mut road = if two_way { road.with_median() } else { road };
                road.extend_to(20000.0, 0.5);
                let mut laid = Vec::new();
                for c in road.crossings() {
                    laid.push(*c);
                    if c.kind == Kind::Descent {
                        break;
                    }
                }
                laid
            })
            .collect()
    }

    /// The freeway's rules for each interchange of `crossings` after an exit
    /// to a one-way road: the next on the same side gives its lane back, by
    /// an entrance up from below or coming down to the ground; and only then.
    fn exits_to_one_way_roads_end_in_an_entrance(crossings: &[Crossing]) {
        for (i, c) in crossings.iter().enumerate() {
            match c.kind {
                Kind::BelowExit => {
                    if let Some(next) = crossings.get(i + 1) {
                        assert_eq!(next.side, c.side);
                        assert!(matches!(next.kind, Kind::BelowEntrance | Kind::Descent));
                    }
                }
                Kind::BelowEntrance | Kind::Descent => {
                    assert_eq!(
                        (crossings[i - 1].side, crossings[i - 1].kind),
                        (c.side, Kind::BelowExit)
                    );
                }
                _ => {}
            }
        }
    }

    /// A freeway and its first interchange with both an exit and an
    /// entrance: a two-way road below, on the right.
    fn road() -> (Road, Crossing) {
        let mut road = Road::new(SEED)
            .with_first_exit(Side::Right)
            .with_first_kind(Kind::Below);
        road.extend_to(6000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        assert_eq!(c.kind, Kind::Below);
        (road, c)
    }

    #[test]
    fn the_ramp_turns_a_right_angle_drops_to_the_crossing_road_and_lands_in_its_outer_lane() {
        let shape = shape();
        let start = shape.at(0.0);
        assert!((start.x - f64::from(LANE_WIDTH)).abs() < 1e-9 && start.phi == 0.0);
        assert!((start.y - GUARDRAIL_DECK_Y).abs() < 1e-6);
        assert_eq!(
            shape.centre(0.0).x,
            0.0,
            "its road leaves along the freeway's centreline"
        );
        let end = shape.at(shape.length);
        assert!((end.y - crossing_y()).abs() < 1e-4, "down at {}", end.y);
        assert!((end.phi - FRAC_PI_2).abs() < 1e-6, "square at {}", end.phi);
        // In the near carriageway's outer lane, its road on its centreline.
        let lane = -f64::from(median_x() + LANE_WIDTH);
        assert!((end.u - lane).abs() < 1e-6, "in lane at {}", end.u);
        assert!((shape.centre(shape.length).u - lane - f64::from(LANE_WIDTH)).abs() < 1e-6);
        // Short of the crossing road's far end.
        assert!(end.x < f64::from(crate::config::CROSSING_REACH) - 20.0);
        // It turns smoothly the whole way: no kink.
        let mut t = 0.0;
        while t < shape.length - STEP {
            let (a, b) = (shape.at(t), shape.at(t + STEP));
            assert!(
                (b.phi - a.phi).abs() < 0.02,
                "a kink at {t}: {} to {}",
                a.phi,
                b.phi
            );
            t += STEP;
        }
        // It falls steadily, never steeper than about one in four and a
        // half, and is down by the nose of the gore at the bottom, as far
        // from the end as the one at the top is from the start: level from
        // there as it merges.
        let mut t = 0.0;
        while t < shape.length - 1.0 {
            let (a, b) = (shape.at(t), shape.at(t + 1.0));
            assert!(b.y <= a.y + 1e-6);
            assert!(a.y - b.y < 0.22, "at {t}: {}", a.y - b.y);
            t += 1.0;
        }
        assert!((shape.landed(false) - (shape.length - shape.nose)).abs() < 1e-9);
        let mut t = shape.landed(false);
        while t <= shape.length {
            assert!(
                (shape.at(t).y - crossing_y()).abs() < 0.01,
                "not down at {t}"
            );
            t += 1.0;
        }
        // Up to a road above, it climbs all the way to the end instead.
        let up = |t: f64| ramp_point(Ramp::Exit, Side::Right, true, t).y;
        assert!(up(shape.landed(false)) < GUARDRAIL_DECK_Y - 0.5);
        assert!((up(shape.length) - GUARDRAIL_DECK_Y).abs() < 1e-4);
    }

    #[test]
    fn the_gore_nose_is_where_the_ramps_deck_clears_the_two_lane_edge() {
        let shape = shape();
        let nose = shape.at(shape.nose);
        let inner = nose.x - f64::from(RAMP_HALF) * nose.phi.cos();
        assert!(inner >= f64::from(LANE_WIDTH + GORE_GAP) - 1e-9);
        let before = shape.at(shape.nose - 1.0);
        assert!(
            before.x - f64::from(RAMP_HALF) * before.phi.cos() < f64::from(LANE_WIDTH + GORE_GAP)
        );
        assert!(shape.nose > 10.0 && shape.nose < shape.length);
    }

    #[test]
    fn an_entrance_is_the_exit_mirrored_across_the_crossing_road_and_driven_the_other_way() {
        let shape = shape();
        for side in [Side::Left, Side::Right] {
            let sign = side.sign();
            let start = ramp_point(Ramp::Entrance, side, false, 0.0);
            let end = ramp_point(Ramp::Entrance, side, false, shape.length);
            // It ends heading down the road, in the edge lane, past the crossing.
            assert!((end.x - sign * f64::from(LANE_WIDTH)).abs() < 1e-9);
            assert_eq!(end.phi, 0.0);
            assert!(end.u > 0.0 && (end.u + shape.diverge()).abs() < 1e-9);
            // It starts on the crossing road, headed back toward the road.
            assert!((start.phi + sign * FRAC_PI_2).abs() < 1e-9);
            assert!(start.u > 0.0 && start.x * sign > 0.0);
            assert!((start.y - crossing_y()).abs() < 1e-4);
        }
    }

    #[test]
    fn the_lanes_go_three_two_three_through_an_interchange() {
        let (road, c) = road();
        let lane = edge_lane(c.side);
        let (diverge, rejoined) = span(&c);
        let nose = c.s + shape().nose_u();
        let count = |s: f64| open(&road, s).iter().filter(|o| **o).count();
        assert_eq!(count(diverge - f64::from(EXIT_ONLY) - 1.0), 3);
        assert_eq!(count(diverge - 1.0), 3, "exit-only, still open");
        assert!(
            !joinable(&road, diverge - 1.0)[lane],
            "but not to move into"
        );
        assert_eq!(count(diverge + 1.0), 2, "the ramp has left");
        assert_eq!(count(c.s), 2);
        assert_eq!(count(2.0 * c.s - nose + 1.0), 3, "the entrance has joined");
        assert!(!joinable(&road, 2.0 * c.s - nose + 1.0)[lane]);
        assert!(joinable(&road, rejoined + 1.0)[lane]);
        assert!(leaving(&road, diverge + 0.5).is_some_and(|(_, l)| l == lane));
        assert!(leaving(&road, diverge - 0.5).is_none());
    }

    #[test]
    fn the_rail_on_the_ramps_side_closes_in_and_opens_out_again() {
        let (road, c) = road();
        let (diverge, rejoined) = span(&c);
        let wide = GUARDRAIL_X - GUARDRAIL_POST_HALF;
        let face = |s: f64| rails(&road, s).face(c.side);
        assert_eq!(face(diverge - 1.0), wide);
        assert!((face(c.s) - (wide - LANE_WIDTH)).abs() < 1e-6);
        assert_eq!(face(rejoined + 1.0), wide);
        let other = if c.side == Side::Left {
            Side::Right
        } else {
            Side::Left
        };
        assert_eq!(
            rails(&road, c.s).face(other),
            wide,
            "the other side is untouched"
        );
        // Out along the ramp's outer guardrail to its gore's nose, where the
        // crash cushion stands; in to the two-lane rail past it; and out
        // along the entrance's from its nose.
        let shape = shape();
        let nose = shape.at(shape.nose);
        let rail = nose.x + f64::from(RAMP_RAIL - GUARDRAIL_POST_HALF) * nose.phi.cos();
        let noses = [c.s + shape.nose_u(), c.s - shape.nose_u()];
        for (at, there) in noses
            .into_iter()
            .zip([c.kind.has_exit(), c.kind.has_entrance()])
        {
            let by = if at < c.s { -0.01 } else { 0.01 };
            if there {
                let open = f64::from(face(at + by));
                assert!((open - rail).abs() < 0.05, "{open} at a nose, not {rail}");
            }
            assert!((face(at - by) - (wide - LANE_WIDTH)).abs() < 1e-6);
        }
        // Steady between, stepping only at the noses.
        let mut s = diverge - 5.0;
        while s < rejoined + 5.0 {
            if !noses.iter().any(|n| (s..=s + 0.5).contains(n)) {
                assert!((face(s + 0.5) - face(s)).abs() < 0.2, "a step at {s}");
            }
            s += 0.5;
        }
        let sign = c.side.sign() as f32;
        assert_eq!(
            guardrail(&road, c.s, c.side),
            Some(sign * (GUARDRAIL_X - LANE_WIDTH))
        );
        assert_eq!(guardrail(&road, diverge + 1.0, c.side), None);
    }

    /// The faces of the rails `along` a ramp taken off `road` at `t`, across
    /// toward the ramp's side: its inner barrier's, and its outer.
    fn ramp_faces(road: &Road, t: Taken, along: f64) -> (f32, f32) {
        let faces = rails(road, t.s + along);
        (-faces.face(t.side.other()), faces.face(t.side))
    }

    #[test]
    fn on_a_ramp_taken_the_rails_stop_the_car_where_its_barriers_stand() {
        let shape = shape();
        let face = RAMP_RAIL - GUARDRAIL_POST_HALF;
        let lane = LANE_WIDTH;
        for up in [false, true] {
            let mut road = if up {
                Road::new(SEED).on_ground(true)
            } else {
                Road::new(SEED)
            };
            road.extend_to(12000.0, 0.5);
            // An exit up from the ground or down from the freeway (not the
            // right lane leaving where the road splits, which stays on the
            // ground).
            let c = *road
                .crossings()
                .find(|c| c.kind.has_exit() && c.kind.above() == up && c.kind != Kind::Ascent)
                .expect("an exit");
            take_exit(&mut road, &c);
            let t = road.taken().expect("taken");
            assert_eq!(t.up, up);
            let inner_rail = |along: f64| guardrail(&road, t.s + along, t.side.other());
            // Its outer guardrail all the way; its inner one from the gore's
            // nose to where it stops beside the crossing road, as drawn.
            let mut along = shape.nose;
            while along < shape.length {
                let (inner, outer) = ramp_faces(&road, t, along);
                assert!(
                    (outer - (lane + face)).abs() < 1e-5,
                    "{outer} out at {along}"
                );
                let railed = along < shape.joins(up);
                assert_eq!(inner_rail(along).is_some(), railed, "{along} along");
                if railed {
                    assert!(inner >= lane - face - 1e-5, "{inner} in at {along}");
                }
                along += 0.5;
            }
            let (inner, _) = ramp_faces(&road, t, shape.length - 0.5);
            if up {
                // Up beside a road above: past its guardrail, that road's deck,
                // never stepping in on the car.
                let edge = shape
                    .across_to(shape.length - 0.5, -BESIDE_RAMP)
                    .expect("beside");
                assert!((f64::from(inner) - edge).abs() < 1e-4);
                let mut along = shape.nose;
                while along < shape.length - 0.5 {
                    let (a, _) = ramp_faces(&road, t, along);
                    let (b, _) = ramp_faces(&road, t, along + 0.5);
                    assert!(b - a < 0.2, "the barrier stepped in {} at {along}", b - a);
                    along += 0.5;
                }
            } else {
                // Down beside a road below: open onto it, out to its median.
                assert!(inner < 0.0, "{inner}");
            }
        }
    }

    #[test]
    fn the_lane_an_exit_leaves_runs_out_along_its_ramp_to_its_nose() {
        let (road, c) = road();
        let shape = shape();
        let lane = edge_lane(c.side);
        let sign = c.side.sign() as f32;
        assert_eq!(
            shift(&road, c.s + shape.diverge() - 1.0),
            [Shift::default(); LANES]
        );
        let mut s = c.s + shape.diverge() + 0.5;
        let mut last = 0.0;
        while s < c.s + shape.nose_u() {
            let here = shift(&road, s)[lane];
            assert!(here.by * sign >= last, "back in at {s}");
            assert!(here.slope * sign >= 0.0);
            last = here.by * sign;
            s += 0.5;
        }
        // Out to the ramp's lane at its nose, past the split there.
        let nose = shape.at(shape.nose);
        assert!((f64::from(last + LANE_WIDTH) - nose.x).abs() < 0.1);
        assert!(last + LANE_WIDTH > shape.split());
        assert_eq!(
            shift(&road, c.s + shape.nose_u() + 1.0)[lane],
            Shift::default()
        );
        // A car in that lane is taken onto the ramp just past its nose.
        assert!(taking(&road, c.s + shape.nose_u() - 0.1).is_none());
        assert_eq!(
            taking(&road, c.s + shape.nose_u() + 0.1).map(|(_, l)| l),
            Some(lane)
        );
    }

    #[test]
    fn a_road_that_takes_the_exit_follows_the_ramp_down_and_on_along_the_crossing_road() {
        let (mut road, c) = road();
        let shape = shape();
        let left = c.s + shape.diverge();
        let before = road.pose(left - 3.0);
        let was = road.clone();
        take_exit(&mut road, &c);
        road.extend_to(left + 2000.0, 0.5);
        // Nothing behind where it left has moved, and it carries straight on.
        assert_eq!(road.pose(left - 3.0), before);
        let (a, b) = (road.pose(left - 0.25), road.pose(left + 0.25));
        assert!((b.at - a.at).length() < 0.51, "no jump where it leaves");
        // Its centreline follows the ramp's road: the ramp is its edge lane.
        let sign = c.side.sign();
        for t in [0.0, 20.0, shape.nose, 80.0, shape.length] {
            let lane = ramp_point(Ramp::Exit, c.side, false, t);
            let on = road.pose(left + t).beside(sign * f64::from(LANE_WIDTH));
            let want = frame(&was, &c, lane.u, lane.x);
            assert!((on - want).length() < 0.05, "at {t}: {on} vs {want}");
        }
        // Down a level by the end of the turn, level until the nose.
        assert_eq!(road.rise(left + shape.nose - 1.0), 0.0);
        let down = crossing_y() - GUARDRAIL_DECK_Y;
        assert!((road.rise(left + shape.length) - down).abs() < 1e-4);
        assert!((road.rise(left + 1500.0) - down).abs() < 1e-4);
        // One lane on the ramp, its rails either side of it; three past it,
        // two-way, the median on the other side.
        let ramp = left + 50.0;
        let lane = edge_lane(c.side);
        assert_eq!(open(&road, ramp).iter().filter(|o| **o).count(), 1);
        assert!(open(&road, ramp)[lane]);
        let faces = rails(&road, ramp);
        let centre = sign as f32 * LANE_WIDTH;
        assert!(faces.left < centre && faces.right > centre);
        assert!(faces.right - faces.left < 2.0 * LANE_WIDTH);
        let on = left + shape.length + 10.0;
        assert_eq!(open(&road, on), [true; LANES]);
        assert_eq!(two_way(&road, on), Some(c.side.other()));
        // The median as far from its yellow line as the rail from the other.
        let median = rails(&road, on).face(c.side.other());
        assert!((median - (median_x() - 0.3)).abs() < 1e-6);
        assert_eq!(median_x(), GUARDRAIL_X);
        // On the level below, interchanges with roads above (an exit up
        // first), or one where it splits and rises to the freeway again.
        let ahead: Vec<Crossing> = road.crossings().filter(|k| k.s > left).copied().collect();
        assert!(!ahead.is_empty());
        assert!(matches!(
            ahead[0].kind,
            Kind::Above | Kind::AboveExit | Kind::Ascent
        ));
        for k in ahead.iter().take_while(|k| k.kind != Kind::Ascent) {
            assert!(k.kind.above(), "{k:?} on the ground");
        }
        assert_eq!(
            ahead[0].side,
            Side::Right,
            "two-way: its ramps on the right"
        );
        // No buildings, nor ground of its own, until clear of the interchange
        // it left.
        assert!(road.kept_clear(on, c.side) && road.kept_clear(on, c.side.other()));
        assert!(road.ground_from() > left + shape.length);
        assert!(!road.kept_clear(road.ground_from() + 50.0, c.side));
    }

    #[test]
    fn on_the_ground_an_exit_up_leaves_two_lanes_until_the_entrance_down_after_it() {
        let mut road = Road::new(SEED)
            .on_ground(true)
            .with_first_kind(Kind::AboveExit);
        road.extend_to(9000.0, 0.5);
        let crossings: Vec<Crossing> = road.crossings().copied().collect();
        assert!(crossings.len() >= 3);
        // On the ground (until it rises), each exit up's entrance down next.
        for pair in crossings
            .windows(2)
            .take_while(|pair| pair[0].kind != Kind::Ascent)
        {
            if pair[0].kind == Kind::AboveExit {
                assert_eq!(pair[1].kind, Kind::AboveEntrance, "its entrance next");
            }
        }
        let up = crossings[0];
        let down = crossings[1];
        assert_eq!((up.kind, down.kind), (Kind::AboveExit, Kind::AboveEntrance));
        // The ramp climbs from the ground road to the road above.
        let start = ramp_point(Ramp::Exit, up.side, true, 0.0);
        let end = ramp_point(Ramp::Exit, up.side, true, shape().length);
        assert!((start.y - crossing_y()).abs() < 1e-4 && (end.y - GUARDRAIL_DECK_Y).abs() < 1e-4);
        // Three lanes before it; two from its nose all the way to the
        // entrance down; three again once that has joined.
        let lanes = |s: f64| open(&road, s).iter().filter(|o| **o).count();
        let (diverge, _) = span(&up);
        assert_eq!(lanes(diverge - f64::from(EXIT_ONLY) - 10.0), 3);
        let between = 0.5 * (up.s + down.s);
        assert_eq!(lanes(between), 2);
        assert_eq!(narrow_side(&road, between), Some(Side::Right));
        assert_eq!(deck_edges(&road, between).1, 0.5 * ROAD_WIDTH - LANE_WIDTH);
        assert_eq!(
            rails(&road, between).right,
            GUARDRAIL_X - GUARDRAIL_POST_HALF - LANE_WIDTH
        );
        assert_eq!(
            rails(&road, between).left,
            -(median_x() - 0.3),
            "the median as ever"
        );
        let (_, rejoined) = span(&down);
        assert_eq!(lanes(rejoined + 10.0), 3);
        assert_eq!(narrow_side(&road, rejoined + 10.0), None);
        assert!(
            leaving(&road, between).is_none(),
            "no one takes a ramp there"
        );
    }

    #[test]
    fn a_road_that_takes_the_exit_up_to_a_two_way_road_is_a_two_way_freeway() {
        for two_way_below in [false, true] {
            let mut road = Road::new(SEED)
                .on_ground(two_way_below)
                .with_first_exit(Side::Right)
                .with_first_kind(Kind::Above);
            road.extend_to(4000.0, 0.5);
            let c = *road.crossings().next().expect("an exit up");
            // Both ramps: an exit up, and an entrance down after the crossing.
            let count = |s: f64| open(&road, s).iter().filter(|o| **o).count();
            let (diverge, rejoined) = span(&c);
            assert_eq!(count(c.s), 2);
            assert_eq!(count(rejoined + 1.0), 3);
            let left = diverge;
            take_exit(&mut road, &c);
            road.extend_to(left + 3000.0, 0.5);
            let on = left + shape().length + 10.0;
            assert!(road.rise(on).abs() < 1e-4, "up on the freeway's level");
            assert_eq!(
                two_way(&road, on),
                Some(Side::Left),
                "two-way, its median left"
            );
            assert_eq!(open(&road, on), [true; LANES]);
            assert_eq!(two_way(&road, left - 10.0).is_some(), two_way_below);
            let next = road
                .crossings()
                .find(|k| k.s > left)
                .expect("an interchange ahead");
            assert_eq!(
                next.side,
                Side::Right,
                "a two-way freeway's ramps on the right"
            );
            assert!(!next.kind.above());
        }
    }

    #[test]
    fn a_road_that_takes_the_exit_up_climbs_to_a_one_way_freeway() {
        let mut road = Road::new(SEED)
            .on_ground(true)
            .with_first_kind(Kind::AboveExit);
        road.extend_to(4000.0, 0.5);
        let c = *road.crossings().next().expect("an exit up");
        assert_eq!(c.kind, Kind::AboveExit);
        let left = c.s + shape().diverge();
        take_exit(&mut road, &c);
        road.extend_to(left + 2000.0, 0.5);
        let on = left + shape().length + 10.0;
        assert!(road.rise(on).abs() < 1e-4, "up on the freeway's level");
        assert_eq!(road.two_way(on), None, "one-way");
        assert!(
            road.two_way(left - 10.0).is_some(),
            "the ground road behind still two-way"
        );
        assert_eq!(open(&road, on), [true; LANES]);
        let next = road
            .crossings()
            .find(|k| k.s > left)
            .expect("an interchange ahead");
        assert!(
            !next.kind.above() && next.kind.has_exit(),
            "the freeway's own: an exit down to a road below"
        );
    }

    #[test]
    fn on_the_freeway_an_exit_on_the_left_goes_down_to_a_one_way_road() {
        // On the right, a two-way road below with both ramps, or a one-way
        // one; on the left, only a one-way one. To a one-way road, an exit
        // down to it, then two lanes until the next interchange, on the same
        // side, gives the lane back.
        let mut seen = Vec::new();
        for crossings in on_the_freeway(false) {
            exits_to_one_way_roads_end_in_an_entrance(&crossings);
            for c in &crossings {
                assert!(
                    matches!(
                        (c.side, c.kind),
                        (Side::Right, Kind::Below)
                            | (_, Kind::BelowExit | Kind::BelowEntrance | Kind::Descent)
                    ),
                    "{c:?} on the freeway"
                );
                seen.push((c.side, c.kind));
            }
        }
        assert!(
            seen.contains(&(Side::Left, Kind::BelowExit)),
            "none on the left"
        );
        // On the right, as likely either kind of road.
        let mut right = Vec::new();
        for seed in 0..12 {
            let mut road = Road::new(seed).with_first_exit(Side::Right);
            road.extend_to(3000.0, 0.5);
            right.push(road.crossings().next().expect("an interchange").kind);
        }
        for kind in [Kind::Below, Kind::BelowExit] {
            assert!(right.contains(&kind), "no {kind:?} on the right");
        }
        let mut road = Road::new(SEED)
            .with_first_exit(Side::Left)
            .with_first_kind(Kind::BelowExit);
        road.extend_to(8000.0, 0.5);
        let crossings: Vec<Crossing> = road.crossings().copied().collect();
        let (exit, entrance) = (crossings[0], crossings[1]);
        let lanes = |road: &Road, s: f64| open(road, s).iter().filter(|o| **o).count();
        let between = 0.5 * (exit.s + entrance.s);
        assert_eq!(lanes(&road, between), 2);
        assert_eq!(narrow_side(&road, between), Some(Side::Left));
        let wide = GUARDRAIL_X - GUARDRAIL_POST_HALF;
        assert_eq!(rails(&road, between).face(Side::Left), wide - LANE_WIDTH);
        assert_eq!(rails(&road, between).face(Side::Right), wide);
        let (_, rejoined) = span(&entrance);
        assert_eq!(lanes(&road, rejoined + 10.0), 3);
        assert_eq!(narrow_side(&road, rejoined + 10.0), None);
        // Taken, it goes down onto a one-way road on the ground: three lanes,
        // no median, and next an exit up.
        let left = exit.s + shape().diverge();
        take_exit(&mut road, &exit);
        road.extend_to(left + 3000.0, 0.5);
        let on = left + shape().length + 10.0;
        let down = crossing_y() - GUARDRAIL_DECK_Y;
        assert!((road.rise(on) - down).abs() < 1e-4, "down on the ground");
        assert_eq!(road.two_way(on), None, "one-way");
        assert_eq!(lanes(&road, on), 3);
        assert_eq!(rails(&road, on), Rails::default());
        let next = road
            .crossings()
            .find(|k| k.s > left)
            .expect("an interchange ahead");
        assert!(next.kind.above(), "an exit up from the ground");
    }

    #[test]
    fn a_freeway_down_to_two_lanes_comes_down_to_the_ground_and_takes_a_lane_in() {
        for two_way in [false, true] {
            let road = Road::new(SEED);
            let road = if two_way { road.with_median() } else { road };
            let mut road = road
                .with_first_exit(Side::Right)
                .with_first_kind(Kind::BelowExit)
                .with_descent_next();
            road.extend_to(20000.0, 0.5);
            let crossings: Vec<Crossing> = road.crossings().copied().collect();
            let (exit, descent) = (crossings[0], crossings[1]);
            assert_eq!((descent.kind, descent.side), (Kind::Descent, exit.side));
            let down = crossing_y() - GUARDRAIL_DECK_Y;
            let from = descent.s - f64::from(crate::config::DESCENT_FROM);
            let nose = descent.s - shape().nose_u();
            // Up on the freeway's level until a little short of the crossing,
            // still clear of the road it passes over, and down on the ground
            // by the nose of the gore where that road's lane merges in.
            assert!(road.rise(from - 1.0).abs() < 1e-6);
            let deck_over_it = road.rise(descent.s + 12.0) - down;
            assert!(
                deck_over_it > 4.0,
                "only {deck_over_it} over the road it crosses"
            );
            assert!((road.rise(nose) - down).abs() < 1e-3);
            assert!(
                (road.rise(nose + 500.0) - down).abs() < 1e-6,
                "on the ground on"
            );
            // Two lanes until the lane merges in, three after.
            let count = |s: f64| open(&road, s).iter().filter(|o| **o).count();
            assert_eq!(count(descent.s), 2);
            let (_, rejoined) = span(&descent);
            assert_eq!(count(rejoined + 1.0), 3);
            assert_eq!(narrow_side(&road, rejoined + 1.0), None);
            // The entrance is at the ground's level all the way.
            let mut t = 0.0;
            while t <= shape().length {
                let p = ramp_point_on(Kind::Descent, Ramp::Entrance, descent.side, t);
                assert!((p.y - crossing_y()).abs() < 1e-6);
                t += 5.0;
            }
            // Two-way still, or one-way still; and on the ground, its
            // interchanges are with roads above, or where it rises again.
            assert_eq!(road.two_way(nose + 100.0).is_some(), two_way);
            let next = crossings.get(2).expect("an interchange past it");
            assert!(
                next.kind.above() || next.kind == Kind::Ascent,
                "{next:?} on the ground"
            );
        }
    }

    #[test]
    fn a_two_way_freeway_exits_on_the_right_to_two_way_and_one_way_roads() {
        // All on the right: to a two-way road below with an entrance back
        // up, or to a one-way one, its lane given back at the next.
        let mut seen = Vec::new();
        for crossings in on_the_freeway(true) {
            exits_to_one_way_roads_end_in_an_entrance(&crossings);
            for c in &crossings {
                assert_eq!(
                    c.side,
                    Side::Right,
                    "a two-way road's ramps are on the right"
                );
                assert!(!c.kind.above(), "{c:?} on the freeway");
                seen.push(c.kind);
            }
        }
        for kind in [Kind::Below, Kind::BelowExit] {
            assert!(seen.contains(&kind), "no {kind:?}");
        }
        let mut road = Road::new(SEED)
            .with_median()
            .with_first_exit(Side::Right)
            .with_first_kind(Kind::BelowExit);
        road.extend_to(8000.0, 0.5);
        assert_eq!(road.two_way(100.0), Some(Side::Left));
        assert!((road.rise(100.0)).abs() < 1e-6, "up on the freeway's level");
        let crossings: Vec<Crossing> = road.crossings().copied().collect();
        // Its median as on the ground, and two lanes on the right between an
        // exit to a one-way road and its entrance.
        assert!((rails(&road, 100.0).left + (median_x() - 0.3)).abs() < 1e-6);
        let i = 0;
        let between = 0.5 * (crossings[i].s + crossings[i + 1].s);
        assert_eq!(narrow_side(&road, between), Some(Side::Right));
        // Taken, it goes down onto a one-way road: no median past it.
        let exit = crossings[i];
        let left = exit.s + shape().diverge();
        take_exit(&mut road, &exit);
        road.extend_to(left + 3000.0, 0.5);
        assert!(
            road.two_way(left - 10.0).is_some(),
            "two-way up to the ramp"
        );
        assert_eq!(
            road.two_way(left + shape().length + 10.0),
            None,
            "one-way below"
        );
    }

    #[test]
    fn a_two_way_roads_other_carriageway_mirrors_its_own_through_an_interchange() {
        for road in [
            Road::new(SEED).with_median(),
            Road::new(SEED).on_ground(true),
        ] {
            let mut road = road;
            road.extend_to(6000.0, 0.5);
            let c = *road.crossings().next().expect("an interchange");
            let m = mirror_line(&road, c.s).expect("two-way");
            assert_eq!(m, -median_x(), "its median on the left");
            let (diverge, _) = span(&c);
            let shape = shape();
            // Narrowed on the median side wherever it is on the ramps' side.
            let mut s = diverge - 50.0;
            while s < c.s - diverge + 50.0 {
                assert_eq!(
                    narrowed_on(&road, s, Side::Left),
                    narrowed_on(&road, s, Side::Right),
                    "at {s}"
                );
                s += 2.0;
            }
            // The traffic coming the other way leaves by the mirror of the
            // entrance: its edge lane runs out along it, and past its nose (from
            // its side, before the crossing's) it has taken it.
            let lane = edge_lane(c.side);
            if c.kind.has_entrance() {
                let leaving = c.s - shape.diverge() - 5.0;
                assert!(oncoming_shift(&road, leaving)[lane].by > 0.0);
                let nose = c.s - shape.nose_u();
                assert!(oncoming_taking(&road, nose + 0.5).is_none());
                assert_eq!(
                    oncoming_taking(&road, nose - 0.5).map(|(_, l)| l),
                    Some(lane)
                );
            }
            assert_eq!(oncoming_shift(&road, c.s), [Shift::default(); LANES]);
        }
        // A one-way road mirrors nothing.
        let road = Road::new(SEED);
        assert_eq!(mirror_line(&road, 100.0), None);
    }

    #[test]
    fn a_one_way_road_on_the_ground_has_no_median_and_ramps_either_side() {
        let road = Road::new(SEED).on_ground(false);
        assert_eq!(road.two_way(100.0), None);
        assert_eq!(rails(&road, 100.0), Rails::default());
        // On the right, an exit up to a two-way road and an entrance down
        // from it; or on either side, an exit up to a one-way road, then an
        // entrance down from one on the same side, two lanes between; or on
        // the right, splitting and rising to the freeway (past which it is
        // the freeway).
        let mut seen = Vec::new();
        for seed in 0..12 {
            let mut road = Road::new(seed).on_ground(false);
            road.extend_to(20000.0, 0.5);
            let crossings: Vec<Crossing> = road.crossings().copied().collect();
            for (i, c) in crossings.iter().enumerate() {
                seen.push((c.side, c.kind));
                match c.kind {
                    Kind::Above | Kind::Ascent => assert_eq!(c.side, Side::Right),
                    Kind::AboveExit => {
                        let Some(next) = crossings.get(i + 1) else {
                            continue;
                        };
                        assert_eq!((next.side, next.kind), (c.side, Kind::AboveEntrance));
                        let between = 0.5 * (c.s + next.s);
                        assert_eq!(narrow_side(&road, between), Some(c.side));
                        let wide = GUARDRAIL_X - GUARDRAIL_POST_HALF;
                        assert_eq!(rails(&road, between).face(c.side), wide - LANE_WIDTH);
                        assert_eq!(rails(&road, between).face(c.side.other()), wide);
                    }
                    Kind::AboveEntrance => assert_eq!(crossings[i - 1].kind, Kind::AboveExit),
                    other => panic!("{other:?} on the ground"),
                }
                if c.kind == Kind::Ascent {
                    break;
                }
            }
        }
        for (side, kind) in [
            (Side::Right, Kind::Above),
            (Side::Right, Kind::Ascent),
            (Side::Left, Kind::AboveExit),
            (Side::Right, Kind::AboveExit),
        ] {
            assert!(seen.contains(&(side, kind)), "no {kind:?} on the {side:?}");
        }
    }

    #[test]
    fn a_road_on_the_ground_splits_its_right_lane_off_and_rises_to_the_freeway() {
        for both_ways in [true, false] {
            let mut road = Road::new(SEED).on_ground(both_ways).with_ascent_next();
            road.extend_to(20000.0, 0.5);
            let crossings: Vec<Crossing> = road.crossings().copied().collect();
            let ascent = crossings[0];
            assert_eq!((ascent.kind, ascent.side), (Kind::Ascent, Side::Right));
            let down = crossing_y() - GUARDRAIL_DECK_Y;
            let nose = ascent.s + shape().nose_u();
            let up = ascent.s + f64::from(crate::config::DESCENT_FROM);
            // On the ground until the nose of the gore where its right lane has
            // left, already clear of the road it crosses by the time it is over
            // it, and up on the freeway's level a little past.
            assert!((road.rise(nose) - down).abs() < 1e-6);
            let deck_over_it = road.rise(ascent.s - 12.0) - down;
            assert!(
                deck_over_it > 4.0,
                "only {deck_over_it} over the road it crosses"
            );
            assert!(road.rise(up).abs() < 1e-3);
            assert!(road.rise(up + 500.0).abs() < 1e-6, "up there on");
            // Three lanes, the right exit-only, then two, the right one gone,
            // until an entrance on the freeway gives it back.
            let count = |s: f64| open(&road, s).iter().filter(|o| **o).count();
            let (diverge, _) = span(&ascent);
            assert_eq!(count(diverge - f64::from(EXIT_ONLY) - 10.0), 3);
            assert_eq!(count(ascent.s), 2);
            assert_eq!(narrow_side(&road, up + 100.0), Some(Side::Right));
            let next = crossings[1];
            assert_eq!(next.side, Side::Right);
            assert!(
                matches!(next.kind, Kind::BelowEntrance | Kind::Descent),
                "{next:?}"
            );
            // The exit stays on the ground all the way.
            let mut t = 0.0;
            while t <= shape().length {
                let p = ramp_point_on(Kind::Ascent, Ramp::Exit, Side::Right, t);
                assert!((p.y - crossing_y()).abs() < 1e-6);
                t += 5.0;
            }
            // Two-way still, or one-way still, up there.
            assert_eq!(road.two_way(up + 100.0).is_some(), both_ways);
            // Taken, the exit leads onto a one-way road on the ground: no
            // climb, three lanes.
            let left = diverge;
            take_exit(&mut road, &ascent);
            road.extend_to(left + 3000.0, 0.5);
            let on = left + shape().length + 10.0;
            assert!((road.rise(on) - down).abs() < 1e-4, "on the ground");
            assert!(
                (road.rise(on + 500.0) - down).abs() < 1e-4,
                "no rise laid ahead"
            );
            assert_eq!(two_way(&road, on), None, "one-way");
            assert_eq!(open(&road, on), [true; LANES]);
        }
    }

    #[test]
    fn the_deck_reaches_out_to_the_ramp_and_narrows_past_the_nose() {
        let (road, c) = road();
        let (diverge, _) = span(&c);
        let sign = c.side.sign() as f32;
        let edge = |s: f64| {
            let (l, r) = deck_edges(&road, s);
            if sign > 0.0 {
                r
            } else {
                -l
            }
        };
        assert_eq!(edge(diverge - 1.0), 0.5 * ROAD_WIDTH);
        let nose = c.s + shape().nose_u();
        assert_eq!(edge(nose - 1.0), 0.5 * ROAD_WIDTH);
        assert_eq!(edge(c.s), 0.5 * ROAD_WIDTH - LANE_WIDTH);
        // The ramp's deck carries on from its edge, never over it: nothing
        // of it where its lane is still on the road's, and all of it once its
        // own edge is clear of the road's, which is three lanes wide up to
        // the nose and two from there, across the road.
        let shape = shape();
        let nose_u = shape.at(shape.nose).u;
        let inner_edge = |t: f64| {
            let p = shape.at(t);
            let inside = f64::from(ramp_inside(t, false).0);
            (p.u + inside * p.phi.sin(), p.x - inside * p.phi.cos())
        };
        assert_eq!(ramp_inside(0.0, false).0, -RAMP_HALF);
        let mut t = 0.0;
        while t < shape.nose + 5.0 {
            let (u, x) = inner_edge(t);
            let road = if u < nose_u {
                0.5 * ROAD_WIDTH
            } else {
                0.5 * ROAD_WIDTH - LANE_WIDTH
            };
            assert!(x >= f64::from(road) - 1e-6, "over the road at {t}: {x}");
            t += 0.25;
        }
        assert_eq!(ramp_inside(shape.nose, false).0, RAMP_HALF);
        // It changes from meeting the road's edge to running clear of it on
        // the line where the road's deck changes width, square across it at
        // the nose.
        let (u, _) = inner_edge(shape.meets);
        assert!((u - nose_u).abs() < 1e-3, "{u} against {nose_u}");
        // Mirrored where it merges into a road below: none of it left by
        // where it is that road's outer lane.
        assert_eq!(ramp_inside(shape.length, false).0, -RAMP_HALF);
    }

    /// Every kind of interchange a session met on a default run's road
    /// ([`Road::new`] with the game's seed), driving on past each, or taking
    /// its exit, to every depth up to `depth` interchanges: the road's level
    /// there, whether it is two-way, the side, and the kind.
    fn met_on_a_default_run(depth: usize) -> std::collections::BTreeSet<(u8, bool, i8, String)> {
        let mut met = std::collections::BTreeSet::new();
        let mut paths = vec![(Road::new(SEED), 0.0, 0)];
        while let Some((mut road, from, deep)) = paths.pop() {
            if deep == depth {
                continue;
            }
            road.extend_to(from + 4000.0, 0.5);
            let c = *road
                .crossings()
                .find(|c| c.s > from)
                .expect("an interchange ahead");
            let level = match c.kind {
                Kind::Ascent | Kind::Above | Kind::AboveExit | Kind::AboveEntrance => 1,
                _ => 2,
            };
            let both_ways = road.two_way(c.s).is_some();
            met.insert((
                level,
                both_ways,
                c.side.sign() as i8,
                format!("{:?}", c.kind),
            ));
            if c.kind.has_exit() {
                let mut took = road.clone();
                take_exit(&mut took, &c);
                paths.push((took, c.s, deep + 1));
            }
            paths.push((road, c.s, deep + 1));
        }
        met
    }

    #[test]
    fn a_default_run_meets_every_kind_of_road_and_ramp() {
        let met = met_on_a_default_run(9);
        for row in &met {
            eprintln!("{row:?}");
        }
        let (r, l) = (1, -1);
        let want = [
            // The one-way freeway: down to either kind of road on the right,
            // a one-way one on the left, lanes back, and down to the ground.
            (2, false, r, "Below"),
            (2, false, r, "BelowExit"),
            (2, false, l, "BelowExit"),
            (2, false, r, "BelowEntrance"),
            (2, false, l, "BelowEntrance"),
            (2, false, r, "Descent"),
            // A two-way freeway: on the right only.
            (2, true, r, "Below"),
            (2, true, r, "BelowExit"),
            (2, true, r, "BelowEntrance"),
            (2, true, r, "Descent"),
            // A one-way road on the ground: up to either kind of road on the
            // right, a one-way one on the left, lanes back, and rising.
            (1, false, r, "Above"),
            (1, false, r, "AboveExit"),
            (1, false, l, "AboveExit"),
            (1, false, r, "AboveEntrance"),
            (1, false, l, "AboveEntrance"),
            (1, false, r, "Ascent"),
            // A two-way road on the ground.
            (1, true, r, "Above"),
            (1, true, r, "AboveExit"),
            (1, true, r, "AboveEntrance"),
            (1, true, r, "Ascent"),
        ];
        let missing: Vec<_> = want
            .iter()
            .filter(|(level, both, side, kind)| {
                !met.contains(&(*level, *both, *side, (*kind).to_string()))
            })
            .collect();
        assert!(missing.is_empty(), "never met: {missing:?}");
    }
}
