// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! **Crashes**: what happens when a run ends against a car or a guardrail.
//!
//! The cars drive on the game's own model ([`crate::vehicle`]), which moves a
//! car where its wheels point and knows nothing of mass. A crash hands the cars
//! involved over to a small rigid-body simulation in the road's plane, the
//! [`Wreck`]: each car becomes a box with mass, a moment of inertia, a velocity
//! and a spin, carrying on from exactly how it was moving. The wreck plays out
//! for a few seconds before the game-over screen.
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
//! # Tyres
//!
//! A car's tyres let it roll along its length far more easily than slide
//! across it: it slows at [`CRASH_ROLL_DECEL`] along its length (the driver on
//! the brakes) and at [`CRASH_SLIDE_DECEL`] across it, and its spin dies away at
//! [`CRASH_SPIN_DECEL`]. So a car knocked sideways skids to a stop, and a car
//! spun round slides on the way it now points.
//!
//! # Stepping
//!
//! Each fixed step is split into [`CRASH_SUBSTEPS`] substeps, so even at top
//! speed a car moves a fraction of a body width between contact tests and
//! nothing passes through anything. It is plain arithmetic on the fixed
//! timestep, so the same crash plays out the same way every time.

use stickshift_ecs::hecs::Entity;
use stickshift_math::glam::{DVec2, Vec2};

use crate::config::{
    CRASH_CONTACT_FRICTION, CRASH_RAIL_RESTITUTION, CRASH_RESTITUTION, CRASH_ROLL_DECEL,
    CRASH_SLIDE_DECEL, CRASH_SPIN_DECEL, CRASH_SUBSTEPS, GUARDRAIL_POST_HALF, GUARDRAIL_X,
};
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

/// Which car a wrecked body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    /// The player's.
    Player,
    /// A traffic car's, by its entity.
    Traffic(Entity),
}

/// One car in a wreck: a box in the road's plane ([`crate::road`]).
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
    /// How far along the road it is, kept up to date as it moves, to find the
    /// guardrails beside it.
    pub(crate) s: f64,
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
    /// `spin`, with body `half`: how it was moving as it crashed.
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
            s,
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

    /// Its moment of inertia: a uniform box's.
    fn inertia(&self) -> f64 {
        let (w, l) = (2.0 * f64::from(self.half.x), 2.0 * f64::from(self.half.y));
        MASS * (w * w + l * l) / 12.0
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

    /// How hard it is to change the speed of the point `r` from its centre
    /// along `n`: one over the mass that point seems to have.
    fn give(&self, r: DVec2, n: DVec2) -> f64 {
        let lever = turned(r).dot(n);
        1.0 / MASS + lever * lever / self.inertia()
    }

    /// Whether it is still moving.
    pub(crate) fn moving(&self) -> bool {
        self.velocity.length() > AT_REST.0 || self.spin.abs() > AT_REST.1
    }

    /// Its tyres' drag over `h` seconds (see the module docs).
    fn rub(&mut self, h: f64) {
        let (forward, right) = (self.forward(), self.right());
        let along = toward_zero(self.velocity.dot(forward), f64::from(CRASH_ROLL_DECEL) * h);
        let across = toward_zero(self.velocity.dot(right), f64::from(CRASH_SLIDE_DECEL) * h);
        self.velocity = forward * along + right * across;
        self.spin = toward_zero(self.spin, f64::from(CRASH_SPIN_DECEL) * h);
    }

    /// Move it on `h` seconds, keeping its place along the road.
    fn coast(&mut self, road: &Road, h: f64) {
        self.at += self.velocity * h;
        self.heading += self.spin * h;
        self.s = road.locate(self.at, self.s).0;
    }

    /// Bounce it off a guardrail any of its corners has reached, and put it
    /// back on the road's side of it.
    fn rails(&mut self, road: &Road) {
        let face = f64::from(GUARDRAIL_X - GUARDRAIL_POST_HALF);
        // No corner reaches further from the centre than the half diagonal:
        // a car that far clear of both rails touches neither.
        let reach = f64::from(self.half.length());
        if road.locate(self.at, self.s).1.abs() + reach < face {
            return;
        }
        for corner in self.corners() {
            let (s, offset) = road.locate(corner, self.s);
            let over = offset.abs() - face;
            if over <= 0.0 {
                continue;
            }
            // Back toward the road, square to the rail there.
            let n = -road.pose(s).right() * offset.signum();
            let r = corner - self.at;
            let closing = self.velocity_at(r).dot(n);
            if closing < 0.0 {
                let j = -(1.0 + f64::from(CRASH_RAIL_RESTITUTION)) * closing / self.give(r, n);
                self.push(n * j, r);
                self.scrape(r, n, j);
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

/// Whether `a` and `b` overlap, and if so where (the separating axis theorem:
/// the boxes are apart exactly when one of their four axes separates them;
/// overlapping, the axis they overlap least on is the way to push them apart).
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

/// Push `a` and `b` apart if they touch (see the module docs).
fn collide(a: &mut Wrecked, b: &mut Wrecked) {
    let Some(c) = contact(a, b) else {
        return;
    };
    let n = c.normal;
    let (ra, rb) = (c.point - a.at, c.point - b.at);
    let closing = (b.velocity_at(rb) - a.velocity_at(ra)).dot(n);
    if closing < 0.0 {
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
}

impl Wreck {
    /// A crash between `cars`, as they were moving when it happened.
    pub(crate) fn new(cars: Vec<Wrecked>) -> Self {
        Self {
            cars,
            time: 0.0,
            still: 0.0,
        }
    }

    /// Bring another car into the crash: one the wreck has reached.
    pub(crate) fn join(&mut self, car: Wrecked) {
        self.cars.push(car);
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
                        collide(&mut head[i], &mut tail[0]);
                    }
                }
                for car in &mut self.cars {
                    car.rails(road);
                }
            }
        }
    }

    /// Whether a car of body `half` at `at` (in the road's plane), turned to
    /// `heading` there, touches any car in the wreck.
    pub(crate) fn reaches(&self, at: DVec2, heading: f64, half: Vec2) -> bool {
        let probe = Wrecked {
            who: Who::Player,
            at,
            heading,
            velocity: DVec2::ZERO,
            spin: 0.0,
            half,
            s: 0.0,
        };
        self.cars.iter().any(|car| contact(car, &probe).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::{CRASH_SECONDS, SEED, SPEED_MAX};
    use stickshift_core::FIXED_DT;

    /// A car body about the size of the game's.
    const HALF: Vec2 = Vec2::new(0.65, 1.425);

    /// The road's opening straight: room to crash on, well before its first
    /// curve.
    fn road() -> Road {
        Road::new(SEED)
    }

    /// A car `offset` across the road `s` along it, pointing down the road,
    /// driving at `speed`.
    fn car(road: &Road, s: f64, offset: f32, speed: f32) -> Wrecked {
        Wrecked::driving(Who::Player, road, s, offset, 0.0, speed, 0.0, HALF)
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
    fn an_impact_keeps_momentum_and_never_makes_energy() {
        // A fast car runs into the back of a slow one, square and off-centre.
        let road = road();
        for across in [0.0f32, 0.4, 0.9] {
            let mut a = car(&road, 100.0, 0.0, 40.0);
            let mut b = car(&road, 102.8, across, 15.0);
            let (p, e) = (momentum(&[&a, &b]), energy(&[&a, &b]));
            collide(&mut a, &mut b);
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
        collide(&mut a, &mut b);
        assert!(
            a.spin.abs() < 1e-9 && b.spin.abs() < 1e-9,
            "square on: no spin"
        );

        let mut a = car(&road, 100.0, 0.0, 40.0);
        let mut b = car(&road, 102.8, 0.9, 15.0);
        collide(&mut a, &mut b);
        assert!(
            a.spin.abs() > 0.1 && b.spin.abs() > 0.1,
            "off centre: both spin"
        );
        assert!(a.spin * b.spin < 0.0, "the opposite ways");
    }

    #[test]
    fn two_cars_in_a_wreck_never_stay_inside_each_other() {
        let road = road();
        let mut wreck = Wreck::new(vec![
            car(&road, 100.0, 0.0, 40.0),
            car(&road, 103.5, 0.6, 12.0),
        ]);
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
        let mut wreck = Wreck::new(vec![sliding]);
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
        let mut rolling = Wreck::new(vec![car(&road, 100.0, 0.0, SPEED_MAX)]);
        let mut skidding = car(&road, 100.0, 0.0, 0.0);
        skidding.velocity = DVec2::new(SPEED_MAX as f64 * 0.3, 0.0);
        let mut skidding = Wreck::new(vec![skidding]);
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
        let wreck = Wreck::new(vec![car(&road, 100.0, 0.0, 10.0)]);
        let ahead = road.pose(102.5).at;
        assert!(wreck.reaches(ahead, 0.0, HALF), "nose to tail");
        let clear = road.pose(104.0).at;
        assert!(!wreck.reaches(clear, 0.0, HALF), "a car length clear");
        let beside = road.pose(100.0).beside(3.0);
        assert!(!wreck.reaches(beside, 0.0, HALF), "a lane over");
    }
}
