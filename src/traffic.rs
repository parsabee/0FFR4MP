// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! Traffic that drives. Every traffic car cruises at its own speed, follows the
//! car ahead, changes lanes to pass a slower one (and now and then on a whim),
//! and never moves into the player. Each one drives the same car model as the
//! player ([`crate::vehicle`]), steering with its wheels.
//!
//! # Speed
//!
//! Each car cruises at its own share of the player's current speed, between
//! [`TRAFFIC_SHARE_MIN`] and [`TRAFFIC_SHARE_MAX`], so traffic speeds up as the
//! run does and the player always gains on it. No car is ever faster than the
//! player. Behind a slower car it keeps its distance by the intelligent driver
//! model ([`idm`]), the usual model of one driver following another: it
//! speeds up toward its cruising speed on an open road, and brakes as the gap
//! ahead shrinks below a safe time headway, the harder the faster it is
//! closing.
//!
//! # Lane changes
//!
//! A car stuck behind a slower one moves over to pass it when a lane beside it
//! would let it go faster, and now and then a car changes lanes on a whim. It
//! moves only into a safe gap: one where it would not have to brake hard for
//! the car ahead there, and the car behind there would not have to brake hard
//! for it. Three drivers in four signal first: blinker on, then the move a
//! second later, once the gap is still there.
//!
//! # Never into the player
//!
//! A car does not move into a lane the player is coming up on, and it goes back
//! if the player comes up while it is moving over. Underneath that is a hard
//! rule. The game tests for a crash after the player moves and before traffic
//! does, and a traffic car whose step would touch the player or another car does
//! not move that step. So any crash is the player driving into traffic, never
//! the other way round.
//!
//! # Lamps
//!
//! A car's tail lights brighten while it brakes, and a signalling driver's
//! blinker flashes the corner lamps on the side it is moving to
//! ([`Driver::lamps`]).
//!
//! # Curves
//!
//! Everything here happens in the road's frame: a car's position is how far
//! along the road it is and how far across, and its heading is against the
//! road's direction where it stands, so lanes, gaps and footprints mean the
//! same on a curve as on a straight. A [`Body`] is measured from a reference
//! point along the road (the game uses the player's), `X` across and `Y` back
//! down the road. In a curve a car steers to follow it too: on top of steering
//! for its lane, it turns its wheels by the angle that holds the curve
//! (`tan δ = κ L`).

use stickshift_math::glam::Vec2;

use crate::config::{
    BLINK_PERIOD, BRAKE_LIGHT_DECEL, BRAKE_LIGHT_HOLD, GRIP, LANES, LANE_WIDTH, TRAFFIC_ACCEL,
    TRAFFIC_BRAKE, TRAFFIC_BRAKE_MAX, TRAFFIC_HEADWAY, TRAFFIC_LANE_SPEED, TRAFFIC_LANE_TURN_DEG,
    TRAFFIC_MIN_GAP, TRAFFIC_PASS_GAIN, TRAFFIC_PASS_MARGIN, TRAFFIC_PLAYER_ROOM,
    TRAFFIC_PLAYER_SECONDS, TRAFFIC_SHARE_MAX, TRAFFIC_SHARE_MIN, TRAFFIC_SIGNALLERS,
    TRAFFIC_SIGNAL_LEAD, TRAFFIC_SIGNAL_PATIENCE, TRAFFIC_SPAWN_CHANCE, TRAFFIC_WHIM_SECONDS,
    WHEELBASE,
};
use crate::game::CarRunner;
use crate::rng::{hash_u64, Rng};
use crate::vehicle::{CarState, Footprint, Side};

/// Within this many units of its lane's centre, a car has finished moving over.
const SETTLED: f32 = 0.15;
/// How fast a car closes on its lane's centre: the sideways speed it aims for,
/// per unit it is off the centre, per second (up to [`lane_speed`]).
const LANE_CLOSING: f32 = 3.0;
/// How quickly a car's heading follows the one it wants, in seconds.
const STEER_RESPONSE: f32 = 0.15;
/// Room a car keeps beside another's body when deciding whether that body is in
/// its way, in world units.
const SIDE_ROOM: f32 = 0.3;
/// The extra room beside the player, in world units: a car keeps further from
/// the player than from other traffic.
const PLAYER_SIDE_ROOM: f32 = 0.8;
/// How far ahead, in seconds, a car looks at where the player is steering.
const PLAYER_LOOK_SECONDS: f32 = 1.0;
/// A car stuck behind a slower one looks to pass it within this many seconds
/// of headway, plus [`PASS_LOOK_ROOM`] units.
const PASS_LOOK_SECONDS: f32 = 3.0;
/// See [`PASS_LOOK_SECONDS`].
const PASS_LOOK_ROOM: f32 = 12.0;
/// A whim that comes when no lane is free waits this long to try again, in
/// seconds.
const WHIM_RETRY: f32 = 1.0;
/// The room kept between a car whose step is being checked and the bodies
/// around it, in world units.
const CLEARANCE: f32 = 0.05;

/// A traffic car's driver: its car's state and what it means to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Driver {
    /// Its car on the road: its offset across the road, its heading against
    /// the road's direction, and its wheels.
    pub(crate) car: CarState,
    /// How far along the road it is: the same measure as the player's
    /// ([`crate::road`]), so the gap between two cars is a difference of these.
    pub(crate) s: f64,
    /// Its speed along its heading, in world units per second.
    pub(crate) speed: f32,
    /// Its cruising speed, as a share of the player's current speed.
    pub(crate) share: f32,
    /// The lane it is in, or moving into.
    pub(crate) lane: usize,
    /// The lane it last left.
    from: usize,
    /// Whether it signals before changing lanes (three drivers in four).
    pub(crate) signals: bool,
    /// A lane change it is signalling for: the lane, and the seconds until it
    /// moves (negative while it waits for a gap).
    pending: Option<(usize, f32)>,
    /// How long its blinker has been on, in seconds, for the flash.
    blinking: f32,
    /// Seconds until it next changes lanes on a whim.
    whim: f32,
    /// Seconds its brake lights stay on.
    braking: f32,
    /// Its own random sequence, for its whims.
    rng: Rng,
}

/// What a traffic car's lamps show this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Lamps {
    /// The side whose blinker is lit this frame, if any (it flashes).
    pub(crate) blinker: Option<Side>,
    /// Whether its brake lights are on.
    pub(crate) braking: bool,
}

/// A car on the road as traffic sees it: the player's or another traffic car.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Body {
    /// Its centre in the road's frame: `X` across the road from its centreline,
    /// `Y` back down the road from the reference point (so a car further ahead
    /// has a smaller `Y`).
    pub(crate) at: Vec2,
    /// Half its width and half its length.
    pub(crate) half: Vec2,
    /// Its heading against the road's direction, in radians.
    pub(crate) heading: f32,
    /// Its speed, in world units per second.
    pub(crate) speed: f32,
}

impl Body {
    /// Its footprint on the road.
    fn footprint(&self) -> Footprint {
        Footprint {
            centre: self.at,
            half: self.half,
            heading: self.heading,
        }
    }

    /// How far its body reaches across the road from its centre.
    fn reach(&self) -> f32 {
        self.half.x * self.heading.cos() + self.half.y * self.heading.sin().abs()
    }

    /// How far it is ahead of a body at `z` back down the road, bumper to
    /// bumper, for a body of half length `half_length` there: negative if it is
    /// behind, or alongside.
    fn gap_ahead_of(&self, z: f32, half_length: f32) -> f32 {
        z - self.at.y - self.half.y - half_length
    }
}

/// One traffic car to drive: its driver and its body.
#[derive(Debug, Clone)]
pub(crate) struct Car {
    /// The caller's own id for the car, so it can match the car back up after
    /// [`drive`] reorders them.
    pub(crate) id: usize,
    /// The driver.
    pub(crate) driver: Driver,
    /// The body it drives, as it stands.
    pub(crate) body: Body,
    /// The road's curvature where it stands (positive turning right).
    pub(crate) curvature: f32,
}

impl Driver {
    /// The driver of a traffic car that spawns at the road's `lot` (at `s`
    /// along it) in `lane` while the player drives at `player_speed`.
    /// Everything about the driver comes from the lot, independent of the lane
    /// PRNG.
    pub(crate) fn for_lot(lot: i64, s: f64, lane: usize, player_speed: f32) -> Self {
        let mut rng = Rng::new(hash_u64(lot as u64 ^ 0x7AFF_1C00_D21F_E500));
        let share = TRAFFIC_SHARE_MIN + (TRAFFIC_SHARE_MAX - TRAFFIC_SHARE_MIN) * rng.next_unit();
        let signals = rng.next_unit() < TRAFFIC_SIGNALLERS;
        let whim = whim_wait(&mut rng);
        Self {
            car: CarState {
                offset: CarRunner::lane_x(lane),
                ..CarState::default()
            },
            s,
            speed: share * player_speed,
            share,
            lane,
            from: lane,
            signals,
            pending: None,
            blinking: 0.0,
            whim,
            braking: 0.0,
            rng,
        }
    }

    /// What its lamps show this frame.
    pub(crate) fn lamps(&self) -> Lamps {
        let lit = self.blinking % BLINK_PERIOD < BLINK_PERIOD / 2.0;
        Lamps {
            blinker: self.signalling().filter(|_| lit),
            braking: self.braking > 0.0,
        }
    }

    /// The side it is signalling toward, if any: while it waits to move over,
    /// and while it moves.
    pub(crate) fn signalling(&self) -> Option<Side> {
        if !self.signals {
            return None;
        }
        let toward = match self.pending {
            Some((lane, _)) => lane,
            None if self.moving() => self.lane,
            None => return None,
        };
        Some(if CarRunner::lane_x(toward) > self.car.offset {
            Side::Right
        } else {
            Side::Left
        })
    }

    /// Whether it is moving over into its lane.
    pub(crate) fn moving(&self) -> bool {
        (CarRunner::lane_x(self.lane) - self.car.offset).abs() > SETTLED
    }

    /// Its cruising speed, with the player driving at `player_speed`.
    fn cruise(&self, player_speed: f32) -> f32 {
        self.share * player_speed
    }
}

/// Whether a traffic lot spawns a car at all (see [`TRAFFIC_SPAWN_CHANCE`]).
/// Deterministic and independent of the lane PRNG.
pub(crate) fn spawns_at(lot: i64) -> bool {
    let roll = (hash_u64(lot as u64 ^ 0x5EED_0F7A_FF1C) >> 40) as f32 / (1u64 << 24) as f32;
    roll < TRAFFIC_SPAWN_CHANCE
}

/// The fastest a car at `speed` moves across the road while changing lanes:
/// turned [`TRAFFIC_LANE_TURN_DEG`] toward its new lane, or at
/// [`TRAFFIC_LANE_SPEED`] if that is faster (a slow car turns further).
pub(crate) fn lane_speed(speed: f32) -> f32 {
    (speed * TRAFFIC_LANE_TURN_DEG.to_radians().sin()).max(TRAFFIC_LANE_SPEED)
}

/// Seconds until a driver's next whim, from its own random sequence.
fn whim_wait(rng: &mut Rng) -> f32 {
    let (least, most) = TRAFFIC_WHIM_SECONDS;
    least + (most - least) * rng.next_unit()
}

/// The intelligent driver model: the acceleration of a car at `speed` that
/// cruises at `cruise`, with the car ahead (if any) `gap` units ahead, bumper
/// to bumper, at `lead_speed`. In world units per second².
pub(crate) fn idm(speed: f32, cruise: f32, ahead: Option<(f32, f32)>) -> f32 {
    let free = 1.0 - (speed / cruise.max(0.1)).powi(4);
    let crowded = ahead.map_or(0.0, |(gap, lead_speed)| {
        let closing = speed * (speed - lead_speed) / (2.0 * (TRAFFIC_ACCEL * TRAFFIC_BRAKE).sqrt());
        let wanted = TRAFFIC_MIN_GAP + (speed * TRAFFIC_HEADWAY + closing).max(0.0);
        (wanted / gap.max(0.01)).powi(2)
    });
    (TRAFFIC_ACCEL * (free - crowded)).max(-TRAFFIC_BRAKE_MAX)
}

/// Whether `other` is in the way of a body of half width `half_width` driving
/// down the middle of `lane`, with `room` to spare beside it.
fn in_lane(other: &Body, lane: usize, half_width: f32, room: f32) -> bool {
    (other.at.x - CarRunner::lane_x(lane)).abs() < half_width + other.reach() + room
}

/// The nearest of `others` ahead of `me` and in the way down `lane`: its gap
/// bumper to bumper, and its speed.
fn ahead_in(me: &Body, lane: usize, others: &[Body]) -> Option<(f32, f32)> {
    others
        .iter()
        .filter(|other| other.at.y < me.at.y && in_lane(other, lane, me.half.x, SIDE_ROOM))
        .map(|other| (other.gap_ahead_of(me.at.y, me.half.y), other.speed))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The nearest of `others` behind `me` and in the way down `lane`: its gap
/// bumper to bumper, and its speed.
fn behind_in(me: &Body, lane: usize, others: &[Body]) -> Option<(f32, f32)> {
    others
        .iter()
        .filter(|other| other.at.y >= me.at.y && in_lane(other, lane, me.half.x, SIDE_ROOM))
        .map(|other| (me.gap_ahead_of(other.at.y, other.half.y), other.speed))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Whether the player leaves `lane` free for a car with body `me` to move into:
/// the player is not in it or steering into it, near enough to come up on the
/// car while it moves over.
fn player_leaves(me: &Body, lane: usize, player: &Body) -> bool {
    let soon = Body {
        at: Vec2::new(
            player.at.x + player.speed * player.heading.sin() * PLAYER_LOOK_SECONDS,
            player.at.y,
        ),
        ..*player
    };
    if !in_lane(player, lane, me.half.x, PLAYER_SIDE_ROOM)
        && !in_lane(&soon, lane, me.half.x, PLAYER_SIDE_ROOM)
    {
        return true;
    }
    if player.at.y < me.at.y {
        // Ahead of the car, and pulling away from it.
        return player.gap_ahead_of(me.at.y, me.half.y) > TRAFFIC_MIN_GAP;
    }
    let behind = me.gap_ahead_of(player.at.y, player.half.y);
    let closing = (player.speed - me.speed).max(0.0);
    behind > TRAFFIC_PLAYER_ROOM + closing * TRAFFIC_PLAYER_SECONDS
}

/// Whether a car with body `me`, cruising at `cruise`, can move into `lane`
/// safely among the traffic `others` and the `player`.
fn safe(me: &Body, cruise: f32, lane: usize, others: &[Body], player: &Body) -> bool {
    if !player_leaves(me, lane, player) {
        return false;
    }
    let everyone: Vec<Body> = others.iter().copied().chain([*player]).collect();
    if let Some(ahead) = ahead_in(me, lane, &everyone) {
        if ahead.0 < TRAFFIC_MIN_GAP + me.speed * 0.3
            || idm(me.speed, cruise, Some(ahead)) < -TRAFFIC_BRAKE
        {
            return false;
        }
    }
    if let Some((gap, speed)) = behind_in(me, lane, others) {
        // The car behind there must not have to brake hard for this one.
        if gap < TRAFFIC_MIN_GAP + 1.0 || idm(speed, speed, Some((gap, me.speed))) < -TRAFFIC_BRAKE
        {
            return false;
        }
    }
    true
}

/// The lanes beside `lane`.
fn beside(lane: usize) -> impl Iterator<Item = usize> {
    [lane.checked_sub(1), (lane + 1 < LANES).then_some(lane + 1)]
        .into_iter()
        .flatten()
}

/// Drive every one of `cars` one step of `dt` seconds, with the `player`
/// (already moved this step) driving at its `speed`. The cars are driven
/// front to back, each against where the others stand by then; a car whose
/// step would touch the player or another car stays where it is.
pub(crate) fn drive(cars: &mut [Car], player: &Body, dt: f32) {
    cars.sort_by(|a, b| a.body.at.y.total_cmp(&b.body.at.y));
    for i in 0..cars.len() {
        let others: Vec<Body> = cars
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, car)| car.body)
            .collect();
        let car = &mut cars[i];
        decide(&mut car.driver, &car.body, &others, player, dt);
        step(car, &others, player, dt);
    }
}

/// Decide whether `driver`, driving `me`, starts, waits on, goes on with or
/// gives up a lane change this step.
fn decide(driver: &mut Driver, me: &Body, others: &[Body], player: &Body, dt: f32) {
    let cruise = driver.cruise(player.speed);
    driver.whim -= dt;

    // Moving over: go back if the player comes up, while the car is still on the
    // side of the lane it left. (Back in its lane, it has nothing to go back to.)
    if driver.moving() && driver.lane != driver.from {
        let still_back =
            (driver.car.offset - CarRunner::lane_x(driver.from)).abs() < LANE_WIDTH / 2.0;
        if still_back && !player_leaves(me, driver.lane, player) {
            driver.lane = driver.from;
        }
        return;
    }

    // Signalling: move once the wait is over and the gap is there; give up if
    // no gap comes.
    if let Some((lane, wait)) = driver.pending {
        let wait = wait - dt;
        if wait <= 0.0 && safe(me, cruise, lane, others, player) {
            driver.from = driver.lane;
            driver.lane = lane;
            driver.pending = None;
        } else if wait < -TRAFFIC_SIGNAL_PATIENCE {
            driver.pending = None;
        } else {
            driver.pending = Some((lane, wait));
        }
        return;
    }
    if driver.moving() {
        return;
    }

    let everyone: Vec<Body> = others.iter().copied().chain([*player]).collect();
    let here = ahead_in(me, driver.lane, &everyone);
    let stuck = here.is_some_and(|(gap, speed)| {
        speed < cruise * (1.0 - TRAFFIC_PASS_MARGIN)
            && gap < me.speed * PASS_LOOK_SECONDS + PASS_LOOK_ROOM
    });
    let mut choice = None;
    if stuck {
        let now = idm(me.speed, cruise, here);
        choice = beside(driver.lane)
            .filter(|&lane| safe(me, cruise, lane, others, player))
            .map(|lane| (lane, idm(me.speed, cruise, ahead_in(me, lane, &everyone))))
            .filter(|&(_, then)| then > now + TRAFFIC_PASS_GAIN)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(lane, _)| lane);
    }
    if choice.is_none() && driver.whim <= 0.0 {
        let lanes: Vec<usize> = beside(driver.lane).collect();
        let lane = lanes[driver.rng.next_below(lanes.len() as u32) as usize];
        if safe(me, cruise, lane, others, player) {
            choice = Some(lane);
            driver.whim = whim_wait(&mut driver.rng);
        } else {
            driver.whim = WHIM_RETRY;
        }
    }
    if let Some(lane) = choice {
        if driver.signals {
            driver.pending = Some((lane, TRAFFIC_SIGNAL_LEAD));
            driver.blinking = 0.0;
        } else {
            driver.from = driver.lane;
            driver.lane = lane;
        }
    }
}

/// Move `car` one step: brake or speed up for the car ahead, steer for its lane,
/// and stay put if the step would touch the `player` or any of `others`.
fn step(car: &mut Car, others: &[Body], player: &Body, dt: f32) {
    let driver = &mut car.driver;
    let me = car.body;
    let everyone: Vec<Body> = others.iter().copied().chain([*player]).collect();

    // Follow the slower of the cars ahead in the lanes the car is in: while it
    // moves over, both.
    let cruise = driver.cruise(player.speed);
    let ahead = [driver.from, driver.lane]
        .into_iter()
        .filter(|&lane| lane == driver.lane || driver.moving())
        .filter_map(|lane| ahead_in(&me, lane, &everyone))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let accel = idm(me.speed, cruise, ahead);
    let speed = (me.speed + accel * dt).clamp(0.0, player.speed);
    if (speed - me.speed) / dt < -BRAKE_LIGHT_DECEL {
        driver.braking = BRAKE_LIGHT_HOLD;
    } else {
        driver.braking = (driver.braking - dt).max(0.0);
    }
    if driver.signalling().is_some() {
        driver.blinking += dt;
    } else {
        driver.blinking = 0.0;
    }

    // Steer for the lane: a sideways speed that closes on its centre, a heading
    // that gives it, and the wheel that turns the car to that heading, on top
    // of the wheel that follows the curve.
    let off = CarRunner::lane_x(driver.lane) - driver.car.offset;
    let most = lane_speed(speed);
    let sideways = (off * LANE_CLOSING).clamp(-most, most);
    let want = (sideways / speed.max(1.0)).clamp(-0.5, 0.5).asin();
    let follow = (car.curvature * WHEELBASE).atan() / CarState::lock(speed.max(1.0));
    let wheel = follow + (want - driver.car.heading) * speed / (GRIP * STEER_RESPONSE);

    let mut moved = driver.car;
    let progress = moved
        .step(wheel.clamp(-1.0, 1.0), speed, car.curvature, me.half, dt)
        .progress;
    let next = Body {
        at: Vec2::new(moved.offset, me.at.y - progress),
        heading: moved.heading,
        speed,
        ..me
    };
    let mut clear = next.footprint();
    clear.half += Vec2::splat(CLEARANCE);
    if everyone
        .iter()
        .any(|other| clear.overlaps(&other.footprint()))
    {
        // Stay put this step, and pick up speed again from a standstill.
        driver.speed = 0.0;
        driver.braking = BRAKE_LIGHT_HOLD;
        car.body.speed = 0.0;
        return;
    }
    driver.car = moved;
    driver.s += f64::from(progress);
    driver.speed = speed;
    car.body = next;
}

#[cfg(test)]
mod tests {
    use super::*;
    use stickshift_core::FIXED_DT;

    const HALF: Vec2 = Vec2::new(0.6, 1.425);

    fn body(x: f32, z: f32, speed: f32) -> Body {
        Body {
            at: Vec2::new(x, z),
            half: HALF,
            heading: 0.0,
            speed,
        }
    }

    /// A driver in `lane` cruising at `share` of the player's speed, who never
    /// acts on a whim and signals as told.
    fn driver(lane: usize, share: f32, signals: bool, speed: f32) -> Driver {
        Driver {
            share,
            signals,
            whim: f32::INFINITY,
            speed,
            ..Driver::for_lot(1, 0.0, lane, speed)
        }
    }

    /// A car in `lane`, `z` back down the road from the reference point, on a
    /// straight.
    fn car(lane: usize, z: f32, share: f32, signals: bool, speed: f32) -> Car {
        Car {
            id: 0,
            driver: Driver {
                s: -f64::from(z),
                ..driver(lane, share, signals, speed)
            },
            body: body(CarRunner::lane_x(lane), z, speed),
            curvature: 0.0,
        }
    }

    /// A player far behind, out of everyone's way, at `speed`.
    fn player_far_behind(speed: f32) -> Body {
        body(0.0, 500.0, speed)
    }

    #[test]
    fn on_an_open_road_a_car_settles_at_its_cruising_speed() {
        let mut cars = vec![car(1, -50.0, 0.6, true, 0.0)];
        let player = player_far_behind(20.0);
        for _ in 0..(20.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, FIXED_DT);
        }
        assert!(
            (cars[0].driver.speed - 12.0).abs() < 0.2,
            "{}",
            cars[0].driver.speed
        );
    }

    #[test]
    fn a_car_behind_a_slower_one_brakes_and_keeps_its_distance() {
        // Nowhere to pass (both other lanes blocked well ahead and behind), so it
        // follows.
        let player = player_far_behind(30.0);
        let mut cars = vec![
            car(1, -40.0, 0.4, true, 12.0),
            car(1, 0.0, 0.8, true, 24.0),
            car(0, -20.0, 0.4, true, 12.0),
            car(2, -20.0, 0.4, true, 12.0),
        ];
        for driver in cars.iter_mut().map(|c| &mut c.driver) {
            driver.whim = f32::INFINITY;
        }
        let mut least = f32::INFINITY;
        let mut braked = false;
        for _ in 0..(15.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, FIXED_DT);
            let lead = cars
                .iter()
                .find(|c| c.driver.share == 0.4 && c.driver.lane == 1)
                .unwrap()
                .body;
            let follow = cars.iter().find(|c| c.driver.share == 0.8).unwrap();
            braked |= follow.driver.lamps().braking;
            if follow.driver.lane == 1 && !follow.driver.moving() {
                least = least.min(lead.gap_ahead_of(follow.body.at.y, follow.body.half.y));
            }
        }
        assert!(least > TRAFFIC_MIN_GAP * 0.9, "closed to {least}");
        assert!(braked, "its brake lights came on");
    }

    #[test]
    fn a_car_stuck_behind_a_slower_one_moves_over_to_pass() {
        let player = player_far_behind(30.0);
        let mut cars = vec![
            car(1, -30.0, 0.4, true, 12.0),
            car(1, 0.0, 0.8, false, 24.0),
        ];
        let mut passed = false;
        for _ in 0..(10.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, FIXED_DT);
            let fast = cars.iter().find(|c| c.driver.share == 0.8).unwrap();
            let slow = cars.iter().find(|c| c.driver.share == 0.4).unwrap();
            passed |= fast.body.at.y < slow.body.at.y - 5.0;
        }
        assert!(passed, "the faster car went past the slower one");
    }

    #[test]
    fn no_car_moves_into_a_lane_the_player_is_coming_up_on() {
        // Stuck behind a slow car in the middle lane, with the player closing in
        // both other lanes' ways: it stays put until the player has gone by.
        let mut cars = vec![
            car(1, -20.0, 0.4, false, 12.0),
            car(1, 0.0, 0.8, false, 24.0),
        ];
        // The player straddles the middle and right lanes' edge, coming up fast.
        let mut player = Body {
            at: Vec2::new(1.5, 20.0),
            half: HALF,
            heading: 0.0,
            speed: 40.0,
        };
        for _ in 0..(1.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, FIXED_DT);
            player.at.y -= player.speed * FIXED_DT;
            let fast = cars.iter().find(|c| c.driver.share == 0.8).unwrap();
            assert_ne!(fast.driver.lane, 2, "moved into the player's way");
        }
    }

    #[test]
    fn a_car_never_steps_into_the_player() {
        // The player drives right alongside a car that wants to move over on a
        // whim: whatever it decides, its body never touches the player's.
        for x in [1.3, 1.9, -1.3, -1.9] {
            let mut cars = vec![car(1, 0.0, 0.8, false, 10.0)];
            cars[0].driver.whim = 0.0;
            for _ in 0..240 {
                let player = Body {
                    at: Vec2::new(x, cars[0].body.at.y),
                    half: HALF,
                    heading: 0.0,
                    speed: 10.0,
                };
                drive(&mut cars, &player, FIXED_DT);
                assert!(
                    !cars[0].body.footprint().overlaps(&player.footprint()),
                    "the car stepped into the player beside it at {x}"
                );
            }
        }
    }

    #[test]
    fn signallers_blink_on_the_side_they_move_to_before_they_move() {
        let player = player_far_behind(30.0);
        let mut cars = vec![car(1, -30.0, 0.4, true, 12.0), car(1, 0.0, 0.8, true, 24.0)];
        let mut lit = 0.0;
        let mut side = None;
        let mut flashed_off = false;
        for _ in 0..(6.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, FIXED_DT);
            let fast = &cars.iter().find(|c| c.driver.share == 0.8).unwrap().driver;
            if fast.lane == 1 && !fast.moving() {
                if let Some(s) = fast.signalling() {
                    lit += FIXED_DT;
                    side = Some(s);
                    flashed_off |= fast.lamps().blinker.is_none();
                }
            } else {
                // Moving over: toward the side it signalled.
                let toward = if fast.lane == 2 {
                    Side::Right
                } else {
                    Side::Left
                };
                assert_eq!(side, Some(toward));
                break;
            }
        }
        assert!(
            lit >= TRAFFIC_SIGNAL_LEAD - 2.0 * FIXED_DT,
            "signalled for {lit}"
        );
        assert!(flashed_off, "the blinker flashes");
    }

    #[test]
    fn a_car_turns_into_its_new_lane_and_settles_there() {
        // Changing lanes, a car visibly turns toward its new lane, then straightens
        // up in it without swinging past.
        for speed in [8.0, 14.0, 22.0, 30.0] {
            let player = player_far_behind(speed / 0.6);
            let mut cars = vec![car(1, 0.0, 0.6, false, speed)];
            cars[0].driver.lane = 2;
            let (mut most, mut furthest, mut settled) = (0.0f32, 0.0f32, None);
            for frame in 0..(4.0 / FIXED_DT) as usize {
                drive(&mut cars, &player, FIXED_DT);
                let car = &cars[0].driver.car;
                most = most.max(car.heading);
                furthest = furthest.max(car.offset);
                if settled.is_none() && !cars[0].driver.moving() {
                    settled = Some(frame as f32 * FIXED_DT);
                }
            }
            println!(
                "{speed} u/s: turned {:.1} deg, settled after {:.2} s, overshot {:.2}",
                most.to_degrees(),
                settled.unwrap_or(f32::NAN),
                furthest - LANE_WIDTH
            );
            assert!(
                most.to_degrees() >= 10.0,
                "at {speed} u/s it turned only {:.1} deg",
                most.to_degrees()
            );
            assert!(
                settled.is_some_and(|t| t < 2.5),
                "at {speed} u/s it took {settled:?} s"
            );
            assert!(
                furthest - LANE_WIDTH < 0.2,
                "at {speed} u/s it swung {} past",
                furthest - LANE_WIDTH
            );
        }
    }

    #[test]
    fn three_drivers_in_four_signal_and_cruising_speeds_spread_out() {
        let drivers: Vec<Driver> = (0..4000)
            .map(|lot| Driver::for_lot(lot, 0.0, 1, 20.0))
            .collect();
        let signallers = drivers.iter().filter(|d| d.signals).count() as f32 / 4000.0;
        assert!(
            (signallers - TRAFFIC_SIGNALLERS).abs() < 0.03,
            "{signallers}"
        );
        let (low, high) = drivers.iter().fold((1.0f32, 0.0f32), |(l, h), d| {
            (l.min(d.share), h.max(d.share))
        });
        assert!((TRAFFIC_SHARE_MIN..TRAFFIC_SHARE_MIN + 0.01).contains(&low));
        assert!((TRAFFIC_SHARE_MAX - 0.01..TRAFFIC_SHARE_MAX).contains(&high));
        let spawning = (0..4000).filter(|&slot| spawns_at(slot)).count() as f32 / 4000.0;
        assert!((spawning - TRAFFIC_SPAWN_CHANCE).abs() < 0.03, "{spawning}");
    }

    #[test]
    fn no_car_is_ever_faster_than_the_player() {
        let mut cars = vec![car(1, -50.0, 0.8, true, 40.0)];
        // The player slows (a fresh run starts at the base speed).
        let player = player_far_behind(14.0);
        drive(&mut cars, &player, FIXED_DT);
        assert!(cars[0].driver.speed <= 14.0);
    }

    #[test]
    fn traffic_follows_a_curve_and_keeps_its_lane() {
        // Through the road's tightest curve, either way, a car steers round with
        // the road and stays on its lane's centre.
        for sign in [1.0f32, -1.0] {
            let k = sign * crate::road::min_radius().recip() as f32;
            let mut cars = vec![Car {
                curvature: k,
                ..car(2, 0.0, 1.0, false, 30.0)
            }];
            let player = player_far_behind(30.0);
            for _ in 0..(6.0 / FIXED_DT) as usize {
                drive(&mut cars, &player, FIXED_DT);
            }
            let driver = &cars[0].driver;
            assert!(
                (driver.car.offset - CarRunner::lane_x(2)).abs() < 0.1,
                "kept its lane through the curve ({}): {}",
                sign,
                driver.car.offset,
            );
            assert!(driver.car.heading.abs() < 0.02, "points down the road");
            assert!(driver.s > 100.0, "drove on round the curve: {}", driver.s);
        }
    }
}
