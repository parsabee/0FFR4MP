// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **Crashes**: what happens when the player's car hits a car or a guardrail.
//!
//! The cars drive on the game's own model ([`crate::vehicle`]), which moves a
//! car where its wheels point and knows nothing of mass. A crash hands the cars
//! involved over to a small rigid-body simulation, the [`Wreck`]: each car
//! becomes a box with mass, a velocity, a spin, a height and a tilt, carrying
//! on from exactly how it was moving. The wreck plays out for a few seconds
//! before the game-over screen.
//!
//! # How hard a hit is
//!
//! Not every hit is a crash. A hit's [`magnitude`] is the run's speed, counted
//! in full for a car hit square nose to tail, in part for one hit glancingly
//! (side to side, or with a corner's worth of bumper:
//! [`CRASH_GLANCE_SHARE`]), and in smaller part for a guardrail
//! ([`CRASH_RAIL_SHARE`]). A hit at [`CRASH_MAGNITUDE`](crate::config::CRASH_MAGNITUDE) or over is a crash;
//! under it the cars bump apart and the run goes on (the game's to do). So at
//! the slow start of a run only a square hit crashes, and as the run speeds up
//! glancing hits, then the guardrails, crash too.
//!
//! # Impacts
//!
//! Two boxes that meet push each other apart with an impulse along the contact
//! normal, sized from how fast they were closing at the point of contact, with
//! [`CRASH_RESTITUTION`] of that bounced back, and shared by their masses and by
//! how far the contact is from each centre. So momentum is kept, a car hit
//! square on is shoved, and a car hit off its centre spins. A sliding contact
//! rubs too, with [`CRASH_CONTACT_FRICTION`]. The guardrails are walls along the
//! road's edges, following its curves: a corner that reaches one is pushed back
//! the same way, against a wall that does not move, with
//! [`CRASH_RAIL_RESTITUTION`].
//!
//! The harder the crash, the harder its first impact (the first impact of the
//! car whose crash it is: the player's, or a cop's that hit a traffic car,
//! [`Wreck::struck_by`]): a crash's *punch* is how
//! far its magnitude went over [`CRASH_MAGNITUDE`](crate::config::CRASH_MAGNITUDE), and the first impact adds
//! [`CRASH_PUNCH`] of shove and [`CRASH_LIFT`] of lift for each unit of it, at
//! the point of impact. So a crash at speed throws the cars apart faster than
//! they met and up off the road, and lifting a car anywhere but under its
//! centre tips it: a car hit in the back goes end over end, one hit in the side
//! rolls.
//!
//! # In the air
//!
//! A car thrown up falls under [`CRASH_GRAVITY`], tumbling as it was thrown,
//! and bounces off the road with [`CRASH_GROUND_BOUNCE`] when it lands. Its
//! lowest corner stands on the road, so a car rolling over its edge rises and
//! falls as a box does. On the road its tumbling dies away
//! ([`CRASH_TUMBLE_DECEL`]), and once it is slow it falls flat onto whichever
//! of its wheels, sides or roof it is nearest. Cars in the air pass over cars
//! they are clear above.
//!
//! # Tyres
//!
//! On its wheels, a car's tyres let it roll along its length far more easily
//! than slide across it: it slows at [`CRASH_ROLL_DECEL`] along its length (the
//! driver on the brakes) and at [`CRASH_SLIDE_DECEL`] across it, and its spin
//! dies away at [`CRASH_SPIN_DECEL`]. So a car knocked sideways skids to a stop,
//! and a car spun round slides on the way it now points. On its side or its
//! roof it scrapes to a stop at [`CRASH_SLIDE_DECEL`] every way. In the air
//! nothing slows it.
//!
//! # Sparks
//!
//! The wreck says where sparks fly, as [`Spark`]s the game turns into particle
//! bursts: an impact throws [`SPARKS_PER_SPEED`] per unit of the speed the cars
//! met at (or a car hit a guardrail at) from the point of contact, and a car
//! scraping along a guardrail, or along the road on its side or roof, throws
//! [`SPARKS_PER_SCRAPE`] a second per unit of its speed. A car rolling on its
//! wheels throws none.
//!
//! # Stepping
//!
//! Each fixed step is split into [`CRASH_SUBSTEPS`] substeps, so even at top
//! speed a car moves a fraction of a body width between contact tests and
//! nothing passes through anything. It is plain arithmetic on the fixed
//! timestep, so the same crash plays out the same way every time.

use stickshift_ecs::hecs::Entity;
use stickshift_math::glam::{DQuat, DVec2, DVec3, Quat, Vec2, Vec3};

use crate::config::{
    CAR_BOTTOM, CRASH_CONTACT_FRICTION, CRASH_GLANCE_SHARE, CRASH_GRAVITY, CRASH_GROUND_BOUNCE,
    CRASH_LIFT, CRASH_PUNCH, CRASH_RAIL_RESTITUTION, CRASH_RAIL_SHARE, CRASH_RESTITUTION,
    CRASH_ROLL_DECEL, CRASH_SETTLE_SECONDS, CRASH_SLIDE_DECEL, CRASH_SPIN_DECEL, CRASH_SUBSTEPS,
    CRASH_TUMBLE_DECEL, CRASH_TUMBLE_MAX, GUARDRAIL_H, PLAYER_Y, SPARKS_BUMPER_HEIGHT, SPARKS_MAX,
    SPARKS_MIN_SPEED, SPARKS_PER_SCRAPE, SPARKS_PER_SPEED,
};
use crate::lanes;
use crate::road::Road;

/// Every car's mass. The cars are all about one size, so they share one; the
/// impacts only ever depend on the ratio.
const MASS: f64 = 1.0;
/// Contact passes per substep: each pass pushes apart what the last left
/// touching, so a car between two others settles against both.
const PASSES: usize = 4;
/// Overlap left uncorrected, so cars resting together do not jitter.
const SLOP: f64 = 0.005;
/// Below this speed and this spin a car has come to rest.
const AT_REST: (f64, f64) = (0.3, 0.2);
/// A car whose lowest point is within this of the road is on it.
const ON_ROAD: f64 = 0.02;
/// A car landing faster than this bounces; slower, it stays down.
const LANDING: f64 = 0.5;
/// Of a car's tumbling, the share left after it lands.
const LANDING_KEEPS: f64 = 0.6;
/// A car on the road tumbling slower than this, in radians a second, falls
/// flat.
const TOPPLE: f64 = 1.5;
/// A car this close to lying flat, in radians, is flat.
const FLAT: f64 = 0.02;
/// A car whose up points at least this far up (the cosine of its tilt) is on
/// its wheels.
const UPRIGHT: f64 = 0.8;

/// Which car a wrecked body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    /// The player's.
    Player,
    /// A traffic car's, by its entity.
    Traffic(Entity),
}

/// What the player's car hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Struck {
    /// A traffic car, hit as squarely as `square` ([`Touch::square`]).
    Car {
        /// How square the hit was, `0` (glancing) to `1` (nose to tail).
        square: f32,
    },
    /// A guardrail.
    Rail,
}

/// How hard a hit on `struck` is at the run's `speed`: the speed, counted in
/// full for a square hit on a car, as [`CRASH_GLANCE_SHARE`] of it for a
/// glancing one (and between for between), and as [`CRASH_RAIL_SHARE`] of it
/// for a guardrail. At [`crate::config::CRASH_MAGNITUDE`] or over, the hit is a
/// crash.
pub(crate) fn magnitude(speed: f32, struck: Struck) -> f32 {
    match struck {
        Struck::Car { square } => {
            let square = square.clamp(0.0, 1.0);
            speed * (CRASH_GLANCE_SHARE + (1.0 - CRASH_GLANCE_SHARE) * square)
        }
        Struck::Rail => speed * CRASH_RAIL_SHARE,
    }
}

/// How the player's car touches a traffic car: how squarely, which way, and
/// how far into it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Touch {
    /// How square the hit is: `1` for nose to tail with their bodies
    /// overlapping all the way across, less for less of them overlapping (a
    /// corner's worth of bumper), and `0` side to side. That is, how much the
    /// contact's direction lies along the player's car, times how much of the
    /// narrower body overlaps across it.
    pub(crate) square: f32,
    /// The way from the player's car into the other, in the road's plane.
    pub(crate) normal: DVec2,
    /// How far they overlap that way.
    pub(crate) depth: f64,
    /// Where they touch, in the road's plane.
    pub(crate) point: DVec2,
}

/// How `a` touches `b`, if it does ([`Touch`]).
pub(crate) fn touch(a: &Wrecked, b: &Wrecked) -> Option<Touch> {
    let c = contact(a, b)?;
    let along = c.normal.dot(a.forward()).abs();
    let across = DVec2::new(c.normal.y, -c.normal.x);
    let apart = (b.at - a.at).dot(across).abs();
    let (ra, rb) = (a.radius(across), b.radius(across));
    let overlap = (ra + rb - apart).max(0.0) / (2.0 * ra.min(rb)).max(1e-9);
    Some(Touch {
        square: (along * overlap.min(1.0)) as f32,
        normal: c.normal,
        depth: c.depth,
        point: c.point,
    })
}

/// Where sparks fly in a wreck, and how many: the game throws them as a
/// particle burst (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spark {
    /// Where, in the road's plane.
    pub(crate) at: DVec2,
    /// How high above the road.
    pub(crate) height: f32,
    /// How fast what threw them was moving, in the road's plane.
    pub(crate) velocity: DVec2,
    /// How many.
    pub(crate) count: u32,
}

/// The sparks an impact at `speed` throws, if it is fast enough to throw any.
fn sparks_for(speed: f64) -> Option<u32> {
    let speed = speed as f32;
    (speed >= SPARKS_MIN_SPEED).then(|| ((speed * SPARKS_PER_SPEED) as u32).min(SPARKS_MAX))
}

/// One car in a wreck: a box on the road, in the road's plane
/// ([`crate::road`]) and above it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Wrecked {
    /// Which car it is.
    pub(crate) who: Who,
    /// Its centre in the road's plane.
    pub(crate) at: DVec2,
    /// Its heading in the plane, from forward toward `+X`.
    pub(crate) heading: f64,
    /// Its velocity in the plane.
    pub(crate) velocity: DVec2,
    /// How fast it turns, in radians a second: positive turning right.
    pub(crate) spin: f64,
    /// Half its width and half its length.
    pub(crate) half: Vec2,
    /// Half its height.
    pub(crate) half_height: f32,
    /// How far along the road it is, kept up to date as it moves, to find the
    /// guardrails beside it.
    pub(crate) s: f64,
    /// How far its centre is above where it is on its wheels.
    pub(crate) height: f64,
    /// How fast it is rising: negative falling.
    pub(crate) rise: f64,
    /// How it is tipped over: a rotation in its own frame (`X` to its right,
    /// `Y` up, `Z` to its back), turned to its heading after. None on its
    /// wheels.
    pub(crate) tilt: DQuat,
    /// How fast it tips, in radians a second: end over end (`x`, its nose
    /// coming up) and rolling (`y`, its right side coming up).
    pub(crate) tumble: DVec2,
    /// The fraction of a spark its scraping owes.
    spark_owed: f32,
    /// Where it touched a guardrail this substep, if it did.
    on_rail: Option<DVec2>,
}

/// A vector turned a quarter turn the way a positive spin turns: what a point
/// `r` from a car's centre moves along per unit of spin.
fn turned(r: DVec2) -> DVec2 {
    DVec2::new(r.y, -r.x)
}

/// `x` brought `by` nearer zero, stopping there.
fn toward_zero(x: f64, by: f64) -> f64 {
    if x.abs() <= by {
        0.0
    } else {
        x - by * x.signum()
    }
}

impl Wrecked {
    /// A car `offset` across the road `s` along it, turned `heading` against
    /// the road there, driving at `speed` along its heading and turning at
    /// `spin`, with body `half` and `half_height`, on its wheels: how it was
    /// moving as it crashed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn driving(
        who: Who,
        road: &Road,
        s: f64,
        offset: f32,
        heading: f32,
        speed: f32,
        spin: f32,
        half: Vec2,
        half_height: f32,
    ) -> Self {
        let pose = road.pose(s);
        let heading = pose.theta + f64::from(heading);
        Self {
            who,
            at: pose.beside(f64::from(offset)),
            heading,
            velocity: DVec2::new(heading.sin(), heading.cos()) * f64::from(speed),
            spin: f64::from(spin),
            half,
            half_height,
            s,
            height: 0.0,
            rise: 0.0,
            tilt: DQuat::IDENTITY,
            tumble: DVec2::ZERO,
            spark_owed: 0.0,
            on_rail: None,
        }
    }

    /// Hit something that does not move at `point` (in the road's plane),
    /// whose face there points along `normal`: bounced off it as off a
    /// guardrail ([`CRASH_RAIL_RESTITUTION`]), and thrown by a crash `punch`
    /// harder than one only just hard enough to be one, as the first impact
    /// of a crash is (see the module docs). An exit's crash cushion, hit by a
    /// cop that will not take the ramp.
    pub(crate) fn crash_into(&mut self, normal: DVec2, point: DVec2, punch: f64) {
        let n = normal.normalize_or_zero();
        let r = point - self.at;
        let closing = self.velocity_at(r).dot(n);
        if closing < 0.0 {
            let j = -(1.0 + f64::from(CRASH_RAIL_RESTITUTION)) * closing / self.give(r, n);
            self.push(n * j, r);
        }
        if punch > 0.0 {
            self.push(n * f64::from(CRASH_PUNCH) * punch, r);
            self.lift(f64::from(CRASH_LIFT) * punch, r);
        }
    }

    /// Its direction.
    pub(crate) fn forward(&self) -> DVec2 {
        DVec2::new(self.heading.sin(), self.heading.cos())
    }

    /// Across it, to its right.
    fn right(&self) -> DVec2 {
        DVec2::new(self.heading.cos(), -self.heading.sin())
    }

    /// Its four corners.
    fn corners(&self) -> [DVec2; 4] {
        let (x, y) = (
            self.right() * f64::from(self.half.x),
            self.forward() * f64::from(self.half.y),
        );
        [
            self.at + x + y,
            self.at + x - y,
            self.at - x - y,
            self.at - x + y,
        ]
    }

    /// How far it reaches from its centre along unit `axis`.
    fn radius(&self, axis: DVec2) -> f64 {
        f64::from(self.half.x) * axis.dot(self.right()).abs()
            + f64::from(self.half.y) * axis.dot(self.forward()).abs()
    }

    /// Its moment of inertia about its height: a uniform box's.
    fn inertia(&self) -> f64 {
        let (w, l) = (2.0 * f64::from(self.half.x), 2.0 * f64::from(self.half.y));
        MASS * (w * w + l * l) / 12.0
    }

    /// Its moments of inertia end over end and rolling: a uniform box's.
    fn tumble_inertia(&self) -> DVec2 {
        let (w, l) = (2.0 * f64::from(self.half.x), 2.0 * f64::from(self.half.y));
        let h = 2.0 * f64::from(self.half_height);
        DVec2::new(l * l + h * h, w * w + h * h) * (MASS / 12.0)
    }

    /// How fast the point `r` from its centre is moving.
    fn velocity_at(&self, r: DVec2) -> DVec2 {
        self.velocity + turned(r) * self.spin
    }

    /// Give it `impulse` at the point `r` from its centre.
    fn push(&mut self, impulse: DVec2, r: DVec2) {
        self.velocity += impulse / MASS;
        self.spin += turned(r).dot(impulse) / self.inertia();
    }

    /// Throw it up with impulse `j` at the point `r` from its centre in the
    /// plane: up, and tipped about its centre by as much as `r` is off it.
    fn lift(&mut self, j: f64, r: DVec2) {
        self.rise += j / MASS;
        let lever = DVec2::new(r.dot(self.forward()), r.dot(self.right()));
        let most = f64::from(CRASH_TUMBLE_MAX);
        self.tumble = (self.tumble + lever * j / self.tumble_inertia())
            .clamp(-DVec2::splat(most), DVec2::splat(most));
    }

    /// How hard it is to change the speed of the point `r` from its centre
    /// along `n`: one over the mass that point seems to have.
    fn give(&self, r: DVec2, n: DVec2) -> f64 {
        let lever = turned(r).dot(n);
        1.0 / MASS + lever * lever / self.inertia()
    }

    /// The directions of its own axes in its heading's frame: to its right, up,
    /// and to its back, tipped by its tilt.
    fn axes(&self) -> [DVec3; 3] {
        [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| self.tilt * axis)
    }

    /// How far below its centre its lowest point is.
    fn depth(&self) -> f64 {
        let [x, y, z] = self.axes();
        f64::from(self.half.x) * x.y.abs()
            + f64::from(self.half_height) * y.y.abs()
            + f64::from(self.half.y) * z.y.abs()
    }

    /// Its centre's height above the road.
    fn centre(&self) -> f64 {
        f64::from(self.half_height) + self.height
    }

    /// The height of its lowest point above the road.
    pub(crate) fn low(&self) -> f64 {
        self.centre() - self.depth()
    }

    /// The height of its highest point above the road.
    fn top(&self) -> f64 {
        self.centre() + self.depth()
    }

    /// Whether it is on the road.
    fn grounded(&self) -> bool {
        self.low() < ON_ROAD
    }

    /// Whether it is on its wheels.
    pub(crate) fn upright(&self) -> bool {
        (self.tilt * DVec3::Y).y >= UPRIGHT
    }

    /// The way the face it is nearest lying on points, in its own frame: its
    /// underside, its roof or one of its sides. Never its nose or its tail: a
    /// car does not stand on end.
    fn resting_face(&self) -> DVec3 {
        [DVec3::NEG_Y, DVec3::Y, DVec3::X, DVec3::NEG_X]
            .into_iter()
            .min_by(|a, b| (self.tilt * *a).y.total_cmp(&(self.tilt * *b).y))
            .unwrap_or(DVec3::NEG_Y)
    }

    /// How far it is from lying flat on that face, in radians.
    fn unsettled(&self) -> f64 {
        (self.tilt * self.resting_face()).angle_between(DVec3::NEG_Y)
    }

    /// Whether it is still moving.
    pub(crate) fn moving(&self) -> bool {
        self.velocity.length() > AT_REST.0
            || self.spin.abs() > AT_REST.1
            || !self.grounded()
            || self.rise.abs() > AT_REST.0
            || self.tumble.length() > AT_REST.1
            || self.unsettled() > FLAT
    }

    /// Its drag on the road over `h` seconds (see the module docs): its
    /// tyres' on its wheels, its body's on its side or roof. None in the air.
    fn rub(&mut self, h: f64) {
        if !self.grounded() {
            return;
        }
        let (forward, right) = (self.forward(), self.right());
        let roll = if self.upright() {
            CRASH_ROLL_DECEL
        } else {
            CRASH_SLIDE_DECEL
        };
        let along = toward_zero(self.velocity.dot(forward), f64::from(roll) * h);
        let across = toward_zero(self.velocity.dot(right), f64::from(CRASH_SLIDE_DECEL) * h);
        self.velocity = forward * along + right * across;
        self.spin = toward_zero(self.spin, f64::from(CRASH_SPIN_DECEL) * h);
        let tumbling = self.tumble.length();
        if tumbling > 0.0 {
            let slower = toward_zero(tumbling, f64::from(CRASH_TUMBLE_DECEL) * h);
            self.tumble *= slower / tumbling;
        }
    }

    /// Move it on `h` seconds, keeping its place along the road.
    fn coast(&mut self, road: &Road, h: f64) {
        self.at += self.velocity * h;
        self.heading += self.spin * h;
        self.s = road.locate(self.at, self.s).0;
        self.fall(h);
    }

    /// Its rise and fall over `h` seconds: thrown up, falling under
    /// [`CRASH_GRAVITY`], tumbling as it goes, standing on its lowest point on
    /// the road and bouncing as it lands, and once slow on the road, falling
    /// flat.
    fn fall(&mut self, h: f64) {
        if !self.grounded() || self.rise > 0.0 {
            self.rise -= f64::from(CRASH_GRAVITY) * h;
        }
        self.height += self.rise * h;
        let turn = DVec3::new(self.tumble.x, 0.0, self.tumble.y) * h;
        self.tilt = (DQuat::from_scaled_axis(turn) * self.tilt).normalize();

        // The road holds up its lowest point.
        let under = -self.low();
        if under > 0.0 {
            self.height += under;
            if self.rise < -LANDING {
                self.rise *= -f64::from(CRASH_GROUND_BOUNCE);
                self.tumble *= LANDING_KEEPS;
            } else if self.rise < 0.0 {
                self.rise = 0.0;
            }
        }

        // Slow on the road, it falls flat.
        if self.grounded() && self.tumble.length() < TOPPLE {
            let face = self.tilt * self.resting_face();
            let flat = DQuat::from_rotation_arc(face, DVec3::NEG_Y) * self.tilt;
            let ease = 1.0 - (-h / f64::from(CRASH_SETTLE_SECONDS)).exp();
            self.tilt = self.tilt.slerp(flat, ease).normalize();
            self.tumble *= 1.0 - ease;
            if self.unsettled() <= FLAT {
                self.tilt = flat;
            }
            let under = -self.low();
            if under > 0.0 {
                self.height += under;
            }
        }
    }

    /// Bounce it off a guardrail any of its corners has reached, and put it
    /// back on the road's side of it. The `striker`'s first impact (the car
    /// whose crash it is) takes the crash's `punch` too.
    fn rails(&mut self, road: &Road, punch: &mut f64, striker: Who, sparks: &mut Vec<Spark>) {
        // No corner reaches further from the centre than the half diagonal:
        // a car that far clear of both rails touches neither.
        let reach = self.half.length();
        let centre = road.locate(self.at, self.s).1 as f32;
        if lanes::rails(road, self.s).clears(centre, reach) {
            return;
        }
        for corner in self.corners() {
            let (s, offset) = road.locate(corner, self.s);
            let rails = lanes::rails(road, s);
            let (right, left) = (f64::from(rails.right), f64::from(rails.left));
            let (over, toward) = if offset > right {
                (offset - right, 1.0)
            } else if offset < left {
                (left - offset, -1.0)
            } else {
                continue;
            };
            // Back toward the road, square to the rail there.
            let n = -road.pose(s).right() * toward;
            let r = corner - self.at;
            let closing = self.velocity_at(r).dot(n);
            self.on_rail = Some(corner);
            if let Some(count) = sparks_for(-closing) {
                sparks.push(Spark {
                    at: corner,
                    height: GUARDRAIL_H * 0.5,
                    velocity: self.velocity,
                    count,
                });
            }
            if closing < 0.0 {
                let j = -(1.0 + f64::from(CRASH_RAIL_RESTITUTION)) * closing / self.give(r, n);
                self.push(n * j, r);
                self.scrape(r, n, j);
                if self.who == striker && *punch > 0.0 {
                    self.push(n * f64::from(CRASH_PUNCH) * *punch, r);
                    self.lift(f64::from(CRASH_LIFT) * *punch, r);
                    *punch = 0.0;
                }
            }
            self.at += n * over;
        }
    }

    /// The rub of a contact at `r` with normal `n` that pushed with `j`:
    /// friction along the contact, up to [`CRASH_CONTACT_FRICTION`] of `j`,
    /// against a wall that does not move.
    fn scrape(&mut self, r: DVec2, n: DVec2, j: f64) {
        let v = self.velocity_at(r);
        let slide = v - n * v.dot(n);
        if slide.length() < 1e-9 {
            return;
        }
        let t = slide.normalize();
        let most = f64::from(CRASH_CONTACT_FRICTION) * j;
        let jt = (-v.dot(t) / self.give(r, t)).clamp(-most, most);
        self.push(t * jt, r);
    }

    /// The sparks its scraping throws over `h` seconds: along a guardrail it
    /// touched this substep, or along the road on its side or roof. A fraction
    /// of a spark is carried to the next substep.
    fn throw_sparks(&mut self, h: f64, sparks: &mut Vec<Spark>) {
        let (at, height) = match self.on_rail.take() {
            Some(corner) => (corner, GUARDRAIL_H * 0.5),
            None if self.grounded() && !self.upright() => (self.at, 0.05),
            None => return,
        };
        self.spark_owed += self.velocity.length() as f32 * h as f32 * SPARKS_PER_SCRAPE;
        let count = self.spark_owed.floor();
        if count >= 1.0 {
            self.spark_owed -= count;
            sparks.push(Spark {
                at,
                height,
                velocity: self.velocity,
                count: count as u32,
            });
        }
    }

    /// Where to draw it, on `road`: the position and rotation of its model's
    /// transform. The model's origin is under its centre, at the road's
    /// [`PLAYER_Y`] on its wheels, and its body's centre [`CAR_BOTTOM`] and
    /// half its height above that; it tips about its body's centre.
    pub(crate) fn transform(&self, road: &Road) -> (Vec3, Quat) {
        let rotation = Road::rotation(self.heading) * self.tilt.as_quat();
        let centre = Vec3::Y * (CAR_BOTTOM + self.half_height);
        let base = road.world(self.at, PLAYER_Y + road.rise(self.s) + self.height as f32);
        (base + centre - rotation * centre, rotation)
    }

    /// How high its body's centre is above where it is on its wheels.
    pub(crate) fn lifted(&self) -> f32 {
        self.height as f32
    }
}

/// Where two cars touch: the push's direction (from the first toward the
/// second), the point it acts at, and how far they overlap.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Contact {
    normal: DVec2,
    point: DVec2,
    depth: f64,
}

/// The corners of `corners` reaching furthest along `toward`, averaged when two
/// reach about as far (an edge pressed flat against a side).
fn deepest(corners: [DVec2; 4], toward: DVec2) -> DVec2 {
    let reach = corners.map(|c| c.dot(toward));
    let most = reach.iter().copied().fold(f64::MIN, f64::max);
    let (sum, n) = corners
        .iter()
        .zip(reach)
        .filter(|(_, r)| *r >= most - 0.02)
        .fold((DVec2::ZERO, 0.0), |(sum, n), (c, _)| (sum + *c, n + 1.0));
    sum / n
}

/// Whether `a` and `b` overlap in the road's plane, and if so where (the
/// separating axis theorem: the boxes are apart exactly when one of their four
/// axes separates them; overlapping, the axis they overlap least on is the way
/// to push them apart).
fn contact(a: &Wrecked, b: &Wrecked) -> Option<Contact> {
    let between = b.at - a.at;
    let mut best: Option<(f64, DVec2, bool)> = None;
    for (axis, on_a) in [
        (a.right(), true),
        (a.forward(), true),
        (b.right(), false),
        (b.forward(), false),
    ] {
        let d = between.dot(axis);
        let depth = a.radius(axis) + b.radius(axis) - d.abs();
        if depth <= 0.0 {
            return None;
        }
        if best.is_none_or(|(least, _, _)| depth < least) {
            let toward = if d < 0.0 { -axis } else { axis };
            best = Some((depth, toward, on_a));
        }
    }
    let (depth, normal, on_a) = best?;
    // The corner that went in: the other car's, against this one's side.
    let point = if on_a {
        deepest(b.corners(), -normal)
    } else {
        deepest(a.corners(), normal)
    };
    Some(Contact {
        normal,
        point,
        depth,
    })
}

/// Push `a` and `b` apart if they touch (see the module docs). An impact
/// involving the `striker` (the car whose crash it is) takes the crash's
/// `punch`, the first time.
fn collide(
    a: &mut Wrecked,
    b: &mut Wrecked,
    punch: &mut f64,
    striker: Who,
    sparks: &mut Vec<Spark>,
) {
    // One clear above the other passes over it.
    if a.low() > b.top() || b.low() > a.top() {
        return;
    }
    let Some(c) = contact(a, b) else {
        return;
    };
    let n = c.normal;
    let (ra, rb) = (c.point - a.at, c.point - b.at);
    let closing = (b.velocity_at(rb) - a.velocity_at(ra)).dot(n);
    if closing < 0.0 {
        // The punch flies with the first impact's sparks too.
        let punched = if a.who == striker || b.who == striker {
            *punch
        } else {
            0.0
        };
        if let Some(count) = sparks_for(-closing + punched) {
            sparks.push(Spark {
                at: c.point,
                height: SPARKS_BUMPER_HEIGHT + ((a.height + b.height) * 0.5) as f32,
                velocity: (a.velocity + b.velocity) * 0.5,
                count,
            });
        }
        let j = -(1.0 + f64::from(CRASH_RESTITUTION)) * closing / (a.give(ra, n) + b.give(rb, n));
        a.push(-n * j, ra);
        b.push(n * j, rb);

        // The rub along the contact.
        let rel = b.velocity_at(rb) - a.velocity_at(ra);
        let slide = rel - n * rel.dot(n);
        if slide.length() > 1e-9 {
            let t = slide.normalize();
            let most = f64::from(CRASH_CONTACT_FRICTION) * j;
            let jt = (-rel.dot(t) / (a.give(ra, t) + b.give(rb, t))).clamp(-most, most);
            a.push(-t * jt, ra);
            b.push(t * jt, rb);
        }

        // The crash's punch, on its first impact.
        if *punch > 0.0 && (a.who == striker || b.who == striker) {
            let shove = f64::from(CRASH_PUNCH) * *punch;
            a.push(-n * shove, ra);
            b.push(n * shove, rb);
            let lift = f64::from(CRASH_LIFT) * *punch;
            a.lift(lift, ra);
            b.lift(lift, rb);
            *punch = 0.0;
        }
    }
    // Out of each other, half each.
    let fix = n * ((c.depth - SLOP).max(0.0) * 0.5);
    a.at -= fix;
    b.at += fix;
}

/// A crash as it plays out: the cars in it, and how long it has run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wreck {
    /// The cars in it.
    pub(crate) cars: Vec<Wrecked>,
    /// Seconds since the crash.
    pub(crate) time: f32,
    /// Seconds every car in it has been at rest.
    pub(crate) still: f32,
    /// The punch its first impact has still to take (see the module docs).
    punch: f64,
    /// The car whose crash it is, whose first impact takes the punch: the
    /// player's, unless it is a crash among the traffic ([`Self::struck_by`]).
    striker: Who,
    /// The sparks thrown since the game last took them.
    pub(crate) sparks: Vec<Spark>,
}

impl Wreck {
    /// A crash between `cars`, as they were moving when it happened, `punch`
    /// harder than a crash only just hard enough to be one: how far its
    /// [`magnitude`] went over [`crate::config::CRASH_MAGNITUDE`].
    pub(crate) fn new(cars: Vec<Wrecked>, punch: f32) -> Self {
        Self {
            cars,
            time: 0.0,
            still: 0.0,
            punch: f64::from(punch.max(0.0)),
            striker: Who::Player,
            sparks: Vec::new(),
        }
    }

    /// The same crash, but `who`'s: its first impact, not the player's car's,
    /// takes the punch. A crash among the traffic (a cop that hits a car) is
    /// thrown about as hard as the player's would be.
    pub(crate) fn struck_by(mut self, who: Who) -> Self {
        self.striker = who;
        self
    }

    /// Bring another car into the crash: one the wreck has reached.
    pub(crate) fn join(&mut self, car: Wrecked) {
        self.cars.push(car);
    }

    /// The player's car in it.
    pub(crate) fn player(&self) -> Option<&Wrecked> {
        self.cars.iter().find(|car| car.who == Who::Player)
    }

    /// Whether every car in it has come to rest.
    pub(crate) fn settled(&self) -> bool {
        self.cars.iter().all(|car| !car.moving())
    }

    /// Play the crash on `dt` seconds on `road`.
    pub(crate) fn step(&mut self, road: &Road, dt: f32) {
        self.time += dt;
        self.still = if self.settled() { self.still + dt } else { 0.0 };
        let h = f64::from(dt) / f64::from(CRASH_SUBSTEPS);
        for _ in 0..CRASH_SUBSTEPS {
            for car in &mut self.cars {
                car.rub(h);
                car.coast(road, h);
            }
            for _ in 0..PASSES {
                for i in 0..self.cars.len() {
                    for j in i + 1..self.cars.len() {
                        let (head, tail) = self.cars.split_at_mut(j);
                        collide(
                            &mut head[i],
                            &mut tail[0],
                            &mut self.punch,
                            self.striker,
                            &mut self.sparks,
                        );
                    }
                }
                for car in &mut self.cars {
                    car.rails(road, &mut self.punch, self.striker, &mut self.sparks);
                }
            }
            for car in &mut self.cars {
                car.throw_sparks(h, &mut self.sparks);
            }
        }
    }

    /// Whether a car of body `half` and `half_height` at `at` (in the road's
    /// plane), on its wheels and turned to `heading` there, touches any car in
    /// the wreck: one in the air clear above it does not.
    pub(crate) fn reaches(&self, at: DVec2, heading: f64, half: Vec2, half_height: f32) -> bool {
        let probe = Wrecked {
            who: Who::Player,
            at,
            heading,
            velocity: DVec2::ZERO,
            spin: 0.0,
            half,
            half_height,
            s: 0.0,
            height: 0.0,
            rise: 0.0,
            tilt: DQuat::IDENTITY,
            tumble: DVec2::ZERO,
            spark_owed: 0.0,
            on_rail: None,
        };
        self.cars
            .iter()
            .any(|car| car.low() < probe.top() && contact(car, &probe).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GUARDRAIL_POST_HALF, GUARDRAIL_X};

    use crate::config::{CRASH_MAGNITUDE, CRASH_SECONDS, SEED, SPEED, SPEED_MAX};
    use stickshift_core::FIXED_DT;

    /// A car body about the size of the game's.
    const HALF: Vec2 = Vec2::new(0.65, 1.425);
    const HALF_HEIGHT: f32 = 0.55;

    /// The road's opening straight: room to crash on, well before its first
    /// curve.
    fn road() -> Road {
        Road::new(SEED)
    }

    /// A car `offset` across the road `s` along it, pointing down the road,
    /// driving at `speed`.
    fn car(road: &Road, s: f64, offset: f32, speed: f32) -> Wrecked {
        Wrecked::driving(
            Who::Player,
            road,
            s,
            offset,
            0.0,
            speed,
            0.0,
            HALF,
            HALF_HEIGHT,
        )
    }

    fn momentum(cars: &[&Wrecked]) -> DVec2 {
        cars.iter().map(|c| c.velocity * MASS).sum()
    }

    fn energy(cars: &[&Wrecked]) -> f64 {
        cars.iter()
            .map(|c| 0.5 * MASS * c.velocity.length_squared() + 0.5 * c.inertia() * c.spin * c.spin)
            .sum()
    }

    #[test]
    fn a_crash_among_the_traffic_is_thrown_about_as_hard_as_the_players() {
        // A fast car into the back of a slow one, as a cop into a car: struck
        // by the fast one, its first impact takes the punch, and throws them
        // up as the player's crash would; with no striker in it, none does.
        let road = road();
        let mut world = stickshift_ecs::hecs::World::new();
        let (fast, slow) = (world.spawn(()), world.spawn(()));
        let speed = SPEED_MAX;
        let ahead = f64::from(2.0 * HALF.y) + 0.05;
        let highest = |striker: Option<Who>| {
            let mut a = car(&road, 100.0, 0.0, speed);
            a.who = Who::Traffic(fast);
            let mut b = car(&road, 100.0 + ahead, 0.2, speed * 0.3);
            b.who = Who::Traffic(slow);
            let mut wreck = Wreck::new(vec![a, b], speed - CRASH_MAGNITUDE);
            if let Some(who) = striker {
                wreck = wreck.struck_by(who);
            }
            let mut top: f64 = 0.0;
            for _ in 0..120 {
                wreck.step(&road, FIXED_DT);
                top = wreck.cars.iter().map(|car| car.height).fold(top, f64::max);
            }
            top
        };
        let struck = highest(Some(Who::Traffic(fast)));
        assert!(struck > 0.5, "thrown up {struck}");
        assert!(highest(None) < 0.05, "no punch without the striker in it");
    }

    #[test]
    fn hitting_something_that_does_not_move_bounces_off_it_and_throws_the_car() {
        let road = road();
        let mut cushion = car(&road, 100.0, 0.0, SPEED_MAX);
        let forward = cushion.forward();
        let nose = cushion.at + forward * f64::from(HALF.y);
        cushion.crash_into(-forward, nose, f64::from(SPEED_MAX - CRASH_MAGNITUDE));
        assert!(cushion.velocity.dot(forward) < 0.0, "bounced back");
        assert!(cushion.rise > 0.0, "thrown up");
        assert!(cushion.tumble.x.abs() > 0.0, "tipped over its nose");
    }

    #[test]
    fn an_impact_keeps_momentum_and_never_makes_energy() {
        // A fast car runs into the back of a slow one, square and off-centre.
        let road = road();
        for across in [0.0f32, 0.4, 0.9] {
            let mut a = car(&road, 100.0, 0.0, 40.0);
            let mut b = car(&road, 102.8, across, 15.0);
            let (p, e) = (momentum(&[&a, &b]), energy(&[&a, &b]));
            collide(&mut a, &mut b, &mut 0.0, Who::Player, &mut Vec::new());
            assert!(
                (momentum(&[&a, &b]) - p).length() < 1e-9,
                "momentum kept at {across}"
            );
            assert!(energy(&[&a, &b]) <= e + 1e-9, "no energy made at {across}");
            assert!(
                a.velocity.y < 40.0 && b.velocity.y > 15.0,
                "the fast car pushes the slow one"
            );
        }
    }

    #[test]
    fn a_square_hit_shoves_and_an_off_centre_hit_spins() {
        let road = road();
        let mut a = car(&road, 100.0, 0.0, 40.0);
        let mut b = car(&road, 102.8, 0.0, 15.0);
        collide(&mut a, &mut b, &mut 0.0, Who::Player, &mut Vec::new());
        assert!(
            a.spin.abs() < 1e-9 && b.spin.abs() < 1e-9,
            "square on: no spin"
        );

        let mut a = car(&road, 100.0, 0.0, 40.0);
        let mut b = car(&road, 102.8, 0.9, 15.0);
        collide(&mut a, &mut b, &mut 0.0, Who::Player, &mut Vec::new());
        assert!(
            a.spin.abs() > 0.1 && b.spin.abs() > 0.1,
            "off centre: both spin"
        );
        assert!(a.spin * b.spin < 0.0, "the opposite ways");
    }

    #[test]
    fn two_cars_in_a_wreck_never_stay_inside_each_other() {
        let road = road();
        let mut wreck = Wreck::new(
            vec![car(&road, 100.0, 0.0, 40.0), car(&road, 103.5, 0.6, 12.0)],
            0.0,
        );
        for _ in 0..(2.0 / FIXED_DT) as usize {
            wreck.step(&road, FIXED_DT);
            let depth = contact(&wreck.cars[0], &wreck.cars[1]).map_or(0.0, |c| c.depth);
            assert!(depth < 0.05, "still {depth:.3} inside each other");
        }
    }

    #[test]
    fn a_car_bounces_off_a_guardrail_and_stays_inside_it() {
        // Knocked sideways toward the right-hand rail at 12 a second.
        let road = road();
        let mut sliding = car(&road, 100.0, 3.5, 20.0);
        sliding.velocity += DVec2::new(12.0, 0.0);
        let mut wreck = Wreck::new(vec![sliding], 0.0);
        let face = f64::from(GUARDRAIL_X - GUARDRAIL_POST_HALF);
        let mut bounced = false;
        for _ in 0..(2.0 / FIXED_DT) as usize {
            wreck.step(&road, FIXED_DT);
            let car = &wreck.cars[0];
            bounced |= car.velocity.x < 0.0;
            for corner in car.corners() {
                let offset = road.locate(corner, car.s).1;
                assert!(
                    offset.abs() <= face + 1e-3,
                    "a corner {offset:.3} through the rail"
                );
            }
        }
        assert!(bounced, "came back off the rail");
    }

    #[test]
    fn a_wreck_at_top_speed_comes_to_rest_in_time_and_a_skid_stops_sooner() {
        let road = road();
        let mut rolling = Wreck::new(vec![car(&road, 100.0, 0.0, SPEED_MAX)], 0.0);
        let mut skidding = car(&road, 100.0, 0.0, 0.0);
        skidding.velocity = DVec2::new(SPEED_MAX as f64 * 0.3, 0.0);
        let mut skidding = Wreck::new(vec![skidding], 0.0);
        let (mut rolled, mut skid) = (None, None);
        for frame in 0..(2.0 * CRASH_SECONDS / FIXED_DT) as usize {
            rolling.step(&road, FIXED_DT);
            skidding.step(&road, FIXED_DT);
            if rolled.is_none() && rolling.settled() {
                rolled = Some(frame);
            }
            if skid.is_none() && skidding.settled() {
                skid = Some(frame);
            }
        }
        let seconds = |f: Option<usize>| f.expect("came to rest") as f32 * FIXED_DT;
        assert!(
            seconds(rolled) <= CRASH_SECONDS + 0.1,
            "top speed rests in {}",
            seconds(rolled)
        );
        assert!(
            seconds(skid) < seconds(rolled),
            "sliding sideways stops sooner"
        );
    }

    #[test]
    fn reaches_finds_a_car_the_wreck_has_come_up_against() {
        let road = road();
        let wreck = Wreck::new(vec![car(&road, 100.0, 0.0, 10.0)], 0.0);
        let ahead = road.pose(102.5).at;
        assert!(wreck.reaches(ahead, 0.0, HALF, HALF_HEIGHT), "nose to tail");
        let clear = road.pose(104.0).at;
        assert!(
            !wreck.reaches(clear, 0.0, HALF, HALF_HEIGHT),
            "a car length clear"
        );
        let beside = road.pose(100.0).beside(3.0);
        assert!(
            !wreck.reaches(beside, 0.0, HALF, HALF_HEIGHT),
            "a lane over"
        );
    }

    #[test]
    fn a_square_hit_counts_the_whole_speed_and_a_glancing_one_less() {
        let road = road();
        let player = car(&road, 100.0, 0.0, 20.0);
        let square = |ahead: &Wrecked| touch(&player, ahead).expect("touching").square;
        let nose_to_tail = car(&road, 102.8, 0.0, 10.0);
        assert!(
            (square(&nose_to_tail) - 1.0).abs() < 1e-4,
            "nose to tail: 1"
        );
        // Half the bumper across: half as square.
        let half_on = car(&road, 102.8, HALF.x, 10.0);
        assert!(
            (square(&half_on) - 0.5).abs() < 1e-3,
            "half on: {}",
            square(&half_on)
        );
        // Side by side, a hair inside each other: glancing.
        let beside = car(&road, 100.5, 2.0 * HALF.x - 0.05, 10.0);
        assert!(square(&beside) < 1e-4, "side to side: 0");
        assert_eq!(
            touch(&player, &car(&road, 104.0, 0.0, 10.0)),
            None,
            "clear of each other"
        );
    }

    #[test]
    fn at_the_start_only_a_square_hit_crashes_and_at_top_speed_everything_does() {
        let crashes = |speed: f32, struck: Struck| magnitude(speed, struck) >= CRASH_MAGNITUDE;
        let (square, glancing) = (Struck::Car { square: 1.0 }, Struck::Car { square: 0.0 });
        assert!(crashes(SPEED, square), "nose to tail, from the start");
        assert!(
            !crashes(SPEED, glancing),
            "a glancing hit is forgiven at the start"
        );
        assert!(
            !crashes(SPEED, Struck::Car { square: 0.5 }),
            "and half a bumper"
        );
        assert!(!crashes(SPEED, Struck::Rail), "and the rails");
        assert!(crashes(20.0, glancing), "a glancing hit crashes from 20");
        assert!(!crashes(30.0, Struck::Rail), "the rails forgive longer");
        for struck in [square, glancing, Struck::Rail] {
            assert!(
                crashes(SPEED_MAX, struck),
                "at top speed, everything: {struck:?}"
            );
        }
        // Harder the squarer, and the faster.
        assert!(magnitude(25.0, square) > magnitude(25.0, Struck::Car { square: 0.5 }));
        assert!(magnitude(25.0, Struck::Car { square: 0.5 }) > magnitude(25.0, glancing));
        assert!(magnitude(25.0, glancing) > magnitude(25.0, Struck::Rail));
        assert!(magnitude(40.0, glancing) > magnitude(25.0, glancing));
    }

    /// Play `wreck` on for `seconds`, calling `each` after every step.
    fn play(wreck: &mut Wreck, road: &Road, seconds: f32, mut each: impl FnMut(&Wreck)) {
        for _ in 0..(seconds / FIXED_DT) as usize {
            wreck.step(road, FIXED_DT);
            each(wreck);
        }
    }

    /// A crash into the back of a slower car `across` off centre at
    /// `speed`, with the punch a hit that square at that speed would have.
    fn rear_end(road: &Road, speed: f32, across: f32) -> Wreck {
        let a = car(road, 100.0, 0.0, speed);
        let b = car(road, 103.0, across, speed * 0.4);
        let square = touch(&a, &car(road, 102.8, across, 0.0))
            .expect("lined up")
            .square;
        let punch = magnitude(speed, Struck::Car { square }) - CRASH_MAGNITUDE;
        Wreck::new(vec![a, b], punch)
    }

    #[test]
    fn a_crash_at_speed_throws_the_cars_up_and_they_land_and_lie_flat() {
        let road = road();
        let mut wreck = rear_end(&road, SPEED_MAX, 0.3);
        let (mut highest, mut tipped) = (0.0f64, 0.0f64);
        play(&mut wreck, &road, 2.0 * CRASH_SECONDS, |wreck| {
            for car in &wreck.cars {
                highest = highest.max(car.height);
                tipped = tipped.max((car.tilt * DVec3::Y).angle_between(DVec3::Y));
                assert!(car.low() > -1e-6, "a car {:.3} into the road", car.low());
            }
        });
        assert!(highest > 1.0, "thrown up: {highest:.2} at the highest");
        assert!(tipped > 1.0, "and tipped over: {tipped:.2} rad");
        assert!(wreck.settled(), "and every car came to rest");
        for car in &wreck.cars {
            assert!(car.low().abs() < ON_ROAD, "on the road: {:.3}", car.low());
            assert!(car.unsettled() <= FLAT, "lying flat");
        }
    }

    #[test]
    fn a_harder_crash_throws_the_cars_further_and_higher() {
        let road = road();
        let throw = |speed: f32| {
            let mut wreck = rear_end(&road, speed, 0.0);
            let mut highest = 0.0f64;
            play(&mut wreck, &road, CRASH_SECONDS, |wreck| {
                highest = wreck.cars.iter().map(|c| c.height).fold(highest, f64::max);
            });
            (wreck.cars[1].at.y - wreck.cars[0].at.y, highest)
        };
        let (gentle, hard) = (throw(SPEED), throw(SPEED_MAX));
        assert!(
            hard.0 > gentle.0 * 2.0,
            "further apart: {:.1} against {:.1}",
            hard.0,
            gentle.0
        );
        assert!(
            hard.1 > gentle.1 + 0.5,
            "higher: {:.2} against {:.2}",
            hard.1,
            gentle.1
        );
        assert!(
            gentle.1 < 0.1,
            "a crash only just one stays on the road: {:.2}",
            gentle.1
        );
    }

    #[test]
    fn hit_in_the_back_a_car_goes_end_over_end_and_hit_in_the_side_it_rolls() {
        let road = road();
        let mut back = Wreck::new(
            vec![car(&road, 100.0, 0.0, 40.0), car(&road, 102.9, 0.0, 10.0)],
            20.0,
        );
        back.step(&road, FIXED_DT);
        let hit = back.cars[1];
        assert!(hit.tumble.x < -1.0, "its tail up: {:?}", hit.tumble);
        assert!(hit.tumble.y.abs() < 1e-6, "no roll");
        assert!(back.cars[0].tumble.x > 1.0, "the player's nose up");

        let mut player = car(&road, 100.0, 0.0, 20.0);
        player.velocity.x = 8.0;
        let mut side = Wreck::new(
            vec![player, car(&road, 100.0, 2.0 * HALF.x + 0.05, 20.0)],
            20.0,
        );
        side.step(&road, FIXED_DT);
        let hit = side.cars[1];
        assert!(hit.tumble.y < -1.0, "its left side up: {:?}", hit.tumble);
    }

    #[test]
    fn a_car_in_the_air_passes_over_a_car_on_the_road() {
        let road = road();
        let mut flying = car(&road, 100.0, 0.0, 10.0);
        flying.height = 2.5;
        let mut below = car(&road, 100.5, 0.0, 0.0);
        let before = below.velocity;
        collide(
            &mut flying,
            &mut below,
            &mut 0.0,
            Who::Player,
            &mut Vec::new(),
        );
        assert_eq!(below.velocity, before, "untouched");
        assert!(!Wreck::new(vec![flying], 0.0).reaches(below.at, 0.0, HALF, HALF_HEIGHT));
    }

    /// Every spark `wreck` throws over `seconds`, and the steps it threw them in.
    fn sparks_over(wreck: &mut Wreck, road: &Road, seconds: f32) -> Vec<Spark> {
        let mut all = Vec::new();
        play(wreck, road, seconds, |_| {});
        all.append(&mut wreck.sparks);
        all
    }

    fn count(sparks: &[Spark]) -> u32 {
        sparks.iter().map(|s| s.count).sum()
    }

    #[test]
    fn an_impact_throws_sparks_where_the_cars_meet_and_more_the_harder_it_is() {
        let road = road();
        let impact = |speed: f32| {
            let mut wreck = Wreck::new(
                vec![car(&road, 100.0, 0.0, speed), car(&road, 102.9, 0.0, 5.0)],
                0.0,
            );
            wreck.step(&road, FIXED_DT);
            std::mem::take(&mut wreck.sparks)
        };
        let gentle = impact(12.0);
        let hard = impact(40.0);
        assert!(!gentle.is_empty(), "a hit throws sparks");
        let first = gentle[0];
        assert!(
            (first.at.y - road.pose(101.45).at.y).abs() < 0.3,
            "from between the cars, where they meet: {:?}",
            first.at
        );
        assert!(
            (first.height - SPARKS_BUMPER_HEIGHT).abs() < 1e-3,
            "at bumper height"
        );
        assert!(
            count(&hard) > 2 * count(&gentle),
            "{} against {}",
            count(&hard),
            count(&gentle)
        );
    }

    #[test]
    fn a_car_sliding_on_its_roof_throws_sparks_and_one_on_its_wheels_does_not() {
        let road = road();
        let mut on_roof = car(&road, 100.0, 0.0, 15.0);
        on_roof.tilt = DQuat::from_rotation_z(std::f64::consts::PI);
        let mut flipped = Wreck::new(vec![on_roof], 0.0);
        let mut rolling = Wreck::new(vec![car(&road, 100.0, 0.0, 15.0)], 0.0);
        let scraped = sparks_over(&mut flipped, &road, 0.5);
        assert!(
            count(&scraped) > 20,
            "{} sparks off the roof",
            count(&scraped)
        );
        assert!(scraped.iter().all(|s| s.height < 0.1), "from the road");
        assert!(
            sparks_over(&mut rolling, &road, 0.5).is_empty(),
            "tyres throw none"
        );
        // Once it has scraped to a stop, no more.
        sparks_over(&mut flipped, &road, 3.0);
        assert!(
            sparks_over(&mut flipped, &road, 0.5).is_empty(),
            "at rest, none"
        );
    }

    #[test]
    fn grinding_along_a_guardrail_throws_sparks() {
        let road = road();
        let face = GUARDRAIL_X - GUARDRAIL_POST_HALF;
        let mut grinding = car(&road, 100.0, face - HALF.x, 25.0);
        grinding.velocity.x += 1.0;
        let mut wreck = Wreck::new(vec![grinding], 0.0);
        let sparks = sparks_over(&mut wreck, &road, 0.25);
        assert!(
            count(&sparks) > 10,
            "{} sparks along the rail",
            count(&sparks)
        );
        assert!(
            sparks
                .iter()
                .all(|s| (road.locate(s.at, 100.0).1 as f32 - face).abs() < 0.05),
            "from the rail's face"
        );
    }
}
