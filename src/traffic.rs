// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! Traffic that drives. Every traffic car cruises at its own speed, follows the
//! car ahead, changes lanes to pass a slower one (and now and then on a whim),
//! and never moves into the player. Each one drives the same car model as the
//! player ([`crate::vehicle`]), steering with its wheels.
//!
//! # Speed
//!
//! Each car cruises at its own share of the run's speed (the player's, before
//! any accelerating), between [`TRAFFIC_SHARE_MIN`] and [`TRAFFIC_SHARE_MAX`],
//! so traffic speeds up as the run does and the player always gains on it.
//! No car behind the player is ever faster than it, so none catches the player
//! up, even as it brakes; a car ahead keeps its own speed, and a braking player
//! falls back from it. Behind a slower car it keeps its distance by the intelligent driver
//! model ([`idm`]), the usual model of one driver following another: it
//! speeds up toward its cruising speed on an open road, and brakes as the gap
//! ahead shrinks below a safe time headway, the harder the faster it is
//! closing.
//!
//! # Places in the lane
//!
//! Drivers do not all keep to the middle of their lane: each has a place of
//! its own across it ([`Driver::bias`]), from hugging its left edge to hugging
//! its right, and keeps that place in whichever lane it is in. Toward a lane
//! line a car comes no nearer than [`TRAFFIC_LINE_ROOM`], which leaves two
//! cars hugging the same line from either side clear of each other. In an
//! outer lane the room outward runs right up to the yellow edge line, which a
//! car's body reaches but never crosses. So there is no place across the
//! road, the rails and the lane lines included, that traffic never drives
//! through.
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

use crate::config::TRAFFIC_LINE_ROOM;
use crate::config::{
    BLINK_PERIOD, BRAKE_LIGHT_DECEL, BRAKE_LIGHT_HOLD, GRIP, LANES, LANE_WIDTH, RAMP_PACE_ACCEL,
    TRAFFIC_ACCEL, TRAFFIC_BRAKE, TRAFFIC_BRAKE_MAX, TRAFFIC_HEADWAY, TRAFFIC_LANE_SPEED,
    TRAFFIC_LANE_TURN_DEG, TRAFFIC_MIN_GAP, TRAFFIC_PASS_GAIN, TRAFFIC_PASS_MARGIN,
    TRAFFIC_PLAYER_ROOM, TRAFFIC_PLAYER_SECONDS, TRAFFIC_SHARE_MAX, TRAFFIC_SHARE_MIN,
    TRAFFIC_SIGNALLERS, TRAFFIC_SIGNAL_LEAD, TRAFFIC_SIGNAL_PATIENCE, TRAFFIC_SPAWN_CHANCE,
    TRAFFIC_WHIM_SECONDS, WHEELBASE,
};
use crate::cops::Beacon;
use crate::game::CarRunner;
use crate::lanes::{Rails, Shift};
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
    /// Its place across a lane: from `-1`, hugging the lane's left edge, to
    /// `1`, hugging its right ([`lane_line`]).
    pub(crate) bias: f32,
    /// Half its car's width, which sets how near an edge its place can be.
    pub(crate) half_width: f32,
    /// Whether its car is in a crash ([`crate::crash`]): the wreck moves it
    /// then, not its driver.
    pub(crate) wrecked: bool,
    /// Whether it signals before changing lanes (three drivers in four).
    pub(crate) signals: bool,
    /// A lane it keeps to, if it has one (a cop's: [`crate::cops`], a long
    /// vehicle's, the right): it never changes lanes to pass or on a whim,
    /// moves out of it only while it is exit-only (never taking an exit), and
    /// moves back once it can.
    pub(crate) home: Option<usize>,
    /// Whether it takes an exit its lane becomes, as traffic does. One that
    /// does not (an ambulance, a long vehicle) leaves an exit-only lane for
    /// the nearest it may join: at the first safe gap, and once the lane has
    /// begun to bend away along the ramp, at any.
    pub(crate) exits: bool,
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
    /// A chasing police car's roof lamp lit this frame, red or blue, if any.
    pub(crate) beacon: Option<Beacon>,
    /// Whether a chasing police car's white roof lamp strobes this frame.
    pub(crate) strobe: bool,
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
    /// The lanes a traffic car is in: its lane, and while it moves over, the
    /// lane it is leaving too. A car follows any car in its lane, wherever
    /// each keeps across it, so two never pass inside one lane. The player has
    /// none: it is wherever it drives ([`in_way`]).
    pub(crate) lanes: [Option<usize>; 2],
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
    /// The guardrails' faces where it stands.
    pub(crate) rails: Rails,
    /// The lanes it may move into where it stands: not an exit-only lane, nor
    /// an entrance's lane until it has joined ([`crate::lanes::joinable`]).
    pub(crate) joinable: [bool; LANES],
    /// How far each lane's line is moved across where it stands: an exit
    /// lane's, out along its ramp leaving the road ([`crate::lanes::shift`]).
    pub(crate) shift: [Shift; LANES],
    /// If it is taking an exit, its ramp leaving the road, how far it has left
    /// to the gore's nose: it speeds up to be at the run's own speed by then
    /// ([`crate::lanes::nearing_exit`]).
    pub(crate) hurry: Option<f32>,
    /// Whether its lane closes within [`crate::config::TRAFFIC_CLOSING_LOOK`]
    /// of its driving on: an exit's ramp about to leave the road with it. Then
    /// as with the lane bending away along the ramp, a car that never takes
    /// exits moves over at any gap the traffic leaves. (The road's own
    /// traffic: the traffic coming the other way leaves by the entrances'
    /// ramps, mirrored, and goes by their bending alone.)
    pub(crate) closing: bool,
}

impl Driver {
    /// The driver of a traffic car `half_width` wide each side that spawns at
    /// the road's `lot` (at `s` along it) in `lane` while the player drives at
    /// `player_speed`, at its place in the lane. Everything about the driver
    /// comes from the lot, independent of the lane PRNG.
    pub(crate) fn for_lot(
        lot: i64,
        s: f64,
        lane: usize,
        half_width: f32,
        player_speed: f32,
    ) -> Self {
        let mut rng = Rng::new(hash_u64(lot as u64 ^ 0x7AFF_1C00_D21F_E500));
        let share = TRAFFIC_SHARE_MIN + (TRAFFIC_SHARE_MAX - TRAFFIC_SHARE_MIN) * rng.next_unit();
        let signals = rng.next_unit() < TRAFFIC_SIGNALLERS;
        let whim = whim_wait(&mut rng);
        // Its place in the lane, from a hash of its own so the random sequence
        // above (and every driver's whims) is unchanged by it.
        let roll = (hash_u64(lot as u64 ^ 0x00B1_A50F_1A4E) >> 40) as f32 / (1u64 << 24) as f32;
        let bias = 2.0 * roll - 1.0;
        Self {
            car: CarState {
                offset: lane_line(lane, bias, half_width),
                ..CarState::default()
            },
            s,
            speed: share * player_speed,
            share,
            lane,
            from: lane,
            bias,
            half_width,
            wrecked: false,
            signals,
            home: None,
            exits: true,
            pending: None,
            blinking: 0.0,
            whim,
            braking: 0.0,
            rng,
        }
    }

    /// The same driver at the wheel of a long vehicle, a bus or a truck: at
    /// `share` of the player's `player_speed`, slower than any of the rest of
    /// the traffic, in the middle of its lane, keeping to the right and
    /// never taking an exit.
    pub(crate) fn long_vehicle(self, share: f32, player_speed: f32) -> Self {
        let mut driver = Self {
            share,
            speed: share * player_speed,
            bias: 0.0,
            home: Some(LANES - 1),
            exits: false,
            ..self
        };
        driver.car.offset = driver.line(driver.lane);
        driver
    }

    /// Put it in `lane`, settled: not moving over, nor waiting to.
    pub(crate) fn settle_in(&mut self, lane: usize) {
        self.lane = lane;
        self.from = lane;
        self.pending = None;
    }

    /// What its lamps show this frame.
    pub(crate) fn lamps(&self) -> Lamps {
        let lit = self.blinking % BLINK_PERIOD < BLINK_PERIOD / 2.0;
        Lamps {
            blinker: self.signalling().filter(|_| lit),
            braking: self.braking > 0.0,
            ..Lamps::default()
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
        Some(if self.line(toward) > self.car.offset {
            Side::Right
        } else {
            Side::Left
        })
    }

    /// Light its brake lights: a driver in a crash stands on the brakes.
    pub(crate) fn hold_brakes(&mut self) {
        self.braking = BRAKE_LIGHT_HOLD;
    }

    /// Put its brake lights out: the rival, driven by the game, letting off
    /// its brakes.
    pub(crate) fn release_brakes(&mut self) {
        self.braking = 0.0;
    }

    /// Keep it in its lane for the next `seconds`: no lane change under way,
    /// none signalled, and no whim for one until then. For the tests that
    /// need a car to stay put.
    #[cfg(test)]
    pub(crate) fn keep_lane(&mut self, seconds: f32) {
        self.from = self.lane;
        self.pending = None;
        self.whim = self.whim.max(seconds);
    }

    /// Whether it is moving over into its lane.
    pub(crate) fn moving(&self) -> bool {
        (self.line(self.lane) - self.car.offset).abs() > SETTLED
    }

    /// Where across the road it drives in `lane`: its place there.
    pub(crate) fn line(&self, lane: usize) -> f32 {
        lane_line(lane, self.bias, self.half_width)
    }

    /// The lanes it is in ([`Body::lanes`]).
    pub(crate) fn lanes(&self) -> [Option<usize>; 2] {
        [
            Some(self.lane),
            (self.moving() && self.from != self.lane).then_some(self.from),
        ]
    }

    /// Its cruising speed, on a run going at `pace`.
    fn cruise(&self, pace: f32) -> f32 {
        self.share * pace
    }
}

/// Where across the road a car `half_width` wide each side drives in `lane`
/// with place `bias` (`-1` to `1`): the lane's centre, moved that share of the
/// way toward the edge on that side. Toward a lane line the edge is the line
/// less [`TRAFFIC_LINE_ROOM`]; outward from an outer lane, the yellow edge
/// line itself (the road's lanes end there).
pub(crate) fn lane_line(lane: usize, bias: f32, half_width: f32) -> f32 {
    let centre = CarRunner::lane_x(lane);
    let to_line = LANE_WIDTH / 2.0 - half_width - TRAFFIC_LINE_ROOM;
    let edge = LANES as f32 * LANE_WIDTH / 2.0;
    let to_edge = edge - centre.abs() - half_width;
    let outward = |right: bool| {
        if right {
            lane + 1 == LANES
        } else {
            lane == 0
        }
    };
    let room = |right: bool| if outward(right) { to_edge } else { to_line }.max(0.0);
    if bias >= 0.0 {
        centre + bias * room(true)
    } else {
        centre + bias * room(false)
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
/// down the road `line` across it, with `room` to spare beside it.
fn in_way(other: &Body, line: f32, half_width: f32, room: f32) -> bool {
    in_path(other, line, line, half_width, room)
}

/// Whether `other` is in the way of a body of half width `half_width` moving
/// across the road from `from` to `to`, with `room` to spare beside it: whether
/// it is anywhere in the band the body sweeps.
fn in_path(other: &Body, from: f32, to: f32, half_width: f32, room: f32) -> bool {
    let reach = half_width + other.reach() + room;
    other.at.x > from.min(to) - reach && other.at.x < from.max(to) + reach
}

/// Whether `other` is in `lane`, or in the way down `line` there: what a car
/// driving `line` in `lane` follows.
fn in_lane(other: &Body, lane: usize, line: f32, half_width: f32) -> bool {
    other.lanes.contains(&Some(lane)) || in_way(other, line, half_width, SIDE_ROOM)
}

/// The nearest of `others` ahead of `me` and in its way down `line` in
/// `lane`: its gap bumper to bumper, and its speed.
fn ahead_in(me: &Body, lane: usize, line: f32, others: &[Body]) -> Option<(f32, f32)> {
    others
        .iter()
        .filter(|other| other.at.y < me.at.y && in_lane(other, lane, line, me.half.x))
        .map(|other| (other.gap_ahead_of(me.at.y, me.half.y), other.speed))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The nearest of `others` behind `me` and in its way down `line` in `lane`:
/// its gap bumper to bumper, and its speed.
fn behind_in(me: &Body, lane: usize, line: f32, others: &[Body]) -> Option<(f32, f32)> {
    others
        .iter()
        .filter(|other| other.at.y >= me.at.y && in_lane(other, lane, line, me.half.x))
        .map(|other| (me.gap_ahead_of(other.at.y, other.half.y), other.speed))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Whether the player leaves the way to `line` free for a car with body `me` to
/// move over to it: the player is not in the band the car sweeps across on its
/// way there, or steering into it, near enough to come up on the car while it
/// moves over. The player can drive beside a car in the same lane, so the way
/// over matters as much as where it ends.
fn player_leaves(me: &Body, line: f32, player: &Body) -> bool {
    let soon = Body {
        at: Vec2::new(
            player.at.x + player.speed * player.heading.sin() * PLAYER_LOOK_SECONDS,
            player.at.y,
        ),
        ..*player
    };
    if !in_path(player, me.at.x, line, me.half.x, PLAYER_SIDE_ROOM)
        && !in_path(&soon, me.at.x, line, me.half.x, PLAYER_SIDE_ROOM)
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

/// Whether a car with body `me`, cruising at `cruise`, can move over to `line`
/// in `lane` safely among the traffic `others` and the `player`.
fn safe(me: &Body, cruise: f32, lane: usize, line: f32, others: &[Body], player: &Body) -> bool {
    if !player_leaves(me, line, player) {
        return false;
    }
    let everyone: Vec<Body> = others.iter().copied().chain([*player]).collect();
    if let Some(ahead) = ahead_in(me, lane, line, &everyone) {
        if ahead.0 < TRAFFIC_MIN_GAP + me.speed * 0.3
            || idm(me.speed, cruise, Some(ahead)) < -TRAFFIC_BRAKE
        {
            return false;
        }
    }
    if let Some((gap, speed)) = behind_in(me, lane, line, others) {
        // The car behind there must not have to brake hard for this one.
        if gap < TRAFFIC_MIN_GAP + 1.0 || idm(speed, speed, Some((gap, me.speed))) < -TRAFFIC_BRAKE
        {
            return false;
        }
    }
    true
}

/// Whether a car of `others` in no lane of its own (a chasing cop, the rival,
/// driven by the game) is coming up behind `me` in its way down `line` in
/// `lane` so fast that it would have to brake hard for it: one a car moving
/// over into that lane goes back for.
fn chaser_coming(me: &Body, lane: usize, line: f32, others: &[Body]) -> bool {
    let chasers: Vec<Body> = others
        .iter()
        .filter(|other| other.lanes == [None, None] && other.speed > me.speed)
        .copied()
        .collect();
    behind_in(me, lane, line, &chasers)
        .is_some_and(|(gap, speed)| idm(speed, speed, Some((gap, me.speed))) < -TRAFFIC_BRAKE)
}

/// The lanes beside `lane`.
fn beside(lane: usize) -> impl Iterator<Item = usize> {
    [lane.checked_sub(1), (lane + 1 < LANES).then_some(lane + 1)]
        .into_iter()
        .flatten()
}

/// Drive every one of `cars` one step of `dt` seconds, with the `player`
/// (already moved this step) driving at its `speed`, among `obstacles` (the
/// cars in a crash, which traffic brakes for like any car stopped ahead), on a
/// run going at `pace`: the speed traffic cruises at its share of, which is
/// the player's own unless the player is accelerating. The cars are driven
/// front to back, each against where the others stand by then; a car whose
/// step would touch the player or another car stays where it is.
pub(crate) fn drive(cars: &mut [Car], player: &Body, obstacles: &[Body], pace: f32, dt: f32) {
    cars.sort_by(|a, b| a.body.at.y.total_cmp(&b.body.at.y));
    for i in 0..cars.len() {
        let others: Vec<Body> = cars
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, car)| car.body)
            .chain(obstacles.iter().copied())
            .collect();
        let car = &mut cars[i];
        let bending = car.shift[car.driver.lane].by != 0.0 || car.closing;
        decide(
            &mut car.driver,
            &car.body,
            car.joinable,
            bending,
            &others,
            player,
            pace,
            dt,
        );
        step(car, &others, player, pace, dt);
    }
}

/// Decide whether `driver`, driving `me`, starts, waits on, goes on with or
/// gives up a lane change this step, on a run going at `pace`, into only the
/// lanes that are `joinable` there, its own lane `bending` away along a ramp
/// or not.
#[allow(clippy::too_many_arguments)]
fn decide(
    driver: &mut Driver,
    me: &Body,
    joinable: [bool; LANES],
    bending: bool,
    others: &[Body],
    player: &Body,
    pace: f32,
    dt: f32,
) {
    let cruise = driver.cruise(pace);
    driver.whim -= dt;

    // Moving over: go back if the player comes up, or a car in no lane of its
    // own (a chasing cop, the rival) comes up fast behind it there, while the
    // car is still on the side of the lane line it left. (Back in its lane,
    // it has nothing to go back to.)
    if driver.moving() && driver.lane != driver.from {
        let between = 0.5 * (CarRunner::lane_x(driver.from) + CarRunner::lane_x(driver.lane));
        let still_back = (driver.car.offset - between).signum()
            == (CarRunner::lane_x(driver.from) - between).signum();
        let line = driver.line(driver.lane);
        if still_back
            && (!player_leaves(me, line, player) || chaser_coming(me, driver.lane, line, others))
        {
            driver.lane = driver.from;
        }
        return;
    }

    // Signalling: move once the wait is over and the gap is there; give up if
    // no gap comes. But signalling out of an exit-only lane it never takes,
    // once the lane is bending away along the ramp, it goes at once, at any gap
    // the traffic leaves, as it would unsignalled (below).
    if let Some((lane, wait)) = driver.pending {
        let wait = wait - dt;
        let carried_off = bending && !driver.exits && !joinable[driver.lane];
        let line = driver.line(lane);
        if !joinable[lane] {
            driver.pending = None;
        } else if (carried_off && player_leaves(me, line, player))
            || (wait <= 0.0 && safe(me, cruise, lane, line, others, player))
        {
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

    // Never taking an exit: out of an exit-only lane for the nearest lane it
    // may join, at the first safe gap, and with the lane bending away along
    // the ramp, at any gap the traffic leaves (never into a lane the player is
    // coming up on, and a step that would touch a car is still not taken).
    if !driver.exits && !joinable[driver.lane] {
        let lane = beside(driver.lane)
            .find(|&lane| joinable[lane])
            .filter(|&lane| {
                let line = driver.line(lane);
                if bending {
                    player_leaves(me, line, player)
                } else {
                    safe(me, cruise, lane, line, others, player)
                }
            });
        if let Some(lane) = lane {
            if driver.signals && !bending {
                driver.pending = Some((lane, TRAFFIC_SIGNAL_LEAD));
                driver.blinking = 0.0;
            } else {
                driver.from = driver.lane;
                driver.lane = lane;
            }
        }
        return;
    }

    // Keeping to a lane of its own: out of it while it is exit-only, to the
    // nearest lane it may join, and back into it once it may again.
    if let Some(home) = driver.home {
        let want = if joinable[home] {
            Some(home)
        } else {
            beside(home).find(|&lane| joinable[lane])
        };
        let lane = want.filter(|&lane| {
            lane != driver.lane && safe(me, cruise, lane, driver.line(lane), others, player)
        });
        if let Some(lane) = lane {
            if driver.signals {
                driver.pending = Some((lane, TRAFFIC_SIGNAL_LEAD));
                driver.blinking = 0.0;
            } else {
                driver.from = driver.lane;
                driver.lane = lane;
            }
        }
        return;
    }

    let everyone: Vec<Body> = others.iter().copied().chain([*player]).collect();
    let here = ahead_in(me, driver.lane, driver.line(driver.lane), &everyone);
    let stuck = here.is_some_and(|(gap, speed)| {
        speed < cruise * (1.0 - TRAFFIC_PASS_MARGIN)
            && gap < me.speed * PASS_LOOK_SECONDS + PASS_LOOK_ROOM
    });
    let mut choice = None;
    if stuck {
        let now = idm(me.speed, cruise, here);
        choice = beside(driver.lane)
            .filter(|&lane| joinable[lane])
            .filter(|&lane| safe(me, cruise, lane, driver.line(lane), others, player))
            .map(|lane| {
                let ahead = ahead_in(me, lane, driver.line(lane), &everyone);
                (lane, idm(me.speed, cruise, ahead))
            })
            .filter(|&(_, then)| then > now + TRAFFIC_PASS_GAIN)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(lane, _)| lane);
    }
    if choice.is_none() && driver.whim <= 0.0 {
        let lanes: Vec<usize> = beside(driver.lane).filter(|&lane| joinable[lane]).collect();
        let lane = lanes
            .get(driver.rng.next_below(lanes.len().max(1) as u32) as usize)
            .copied();
        if let Some(lane) =
            lane.filter(|&lane| safe(me, cruise, lane, driver.line(lane), others, player))
        {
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

/// Move `car` one step on a run going at `pace`: brake or speed up for the car
/// ahead, steer for its lane, and stay put if the step would touch the
/// `player` or any of `others`.
fn step(car: &mut Car, others: &[Body], player: &Body, pace: f32, dt: f32) {
    let driver = &mut car.driver;
    let me = car.body;
    let everyone: Vec<Body> = others.iter().copied().chain([*player]).collect();

    // Follow the slower of the cars ahead in the lanes the car is in: while it
    // moves over, both. Taking an exit, its ramp leaving, it cruises at the
    // run's own speed, and speeds up as hard as it takes to be at it by the
    // gore's nose (up to `RAMP_PACE_ACCEL`), unless the car ahead says
    // otherwise.
    let cruise = if car.hurry.is_some() {
        pace
    } else {
        driver.cruise(pace)
    };
    // (Taking an exit, only its own lane: the one it is leaving is no longer
    // its way, and the lane bending off along the ramp keeps it moving over
    // all the way to the gore. The hard rule below still keeps it off any car
    // it would touch.)
    let ahead = [driver.from, driver.lane]
        .into_iter()
        .filter(|&lane| lane == driver.lane || (driver.moving() && car.hurry.is_none()))
        .filter_map(|lane| ahead_in(&me, lane, driver.line(lane) + car.shift[lane].by, &everyone))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let mut accel = idm(me.speed, cruise, ahead);
    if let Some(left) = car.hurry {
        if accel > 0.0 {
            let needed = (pace * pace - me.speed * me.speed) / (2.0 * left.max(1.0));
            accel = accel.max(needed.min(RAMP_PACE_ACCEL));
        }
    }
    // Behind the player (further along `+y`: the road's forward is `-y`),
    // never faster: it cannot catch the player up, even braking. Ahead, it
    // keeps its own speed, and the player braking falls back from it.
    let most = if me.at.y > player.at.y {
        player.speed
    } else {
        f32::INFINITY
    };
    let speed = (me.speed + accel * dt).clamp(0.0, most);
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

    // Steer for its place in the lane: a sideways speed that closes on it, a
    // heading that gives it, and the wheel that turns the car to that heading,
    // on top of the wheel that follows the curve.
    // A lane turning off the road (an exit's, along its ramp) turns the car
    // with it.
    let shift = car.shift[driver.lane];
    let off = driver.line(driver.lane) + shift.by - driver.car.offset;
    let most = lane_speed(speed);
    let sideways = (off * LANE_CLOSING).clamp(-most, most);
    let want = (sideways / speed.max(1.0)).clamp(-0.5, 0.5).asin() + shift.slope.atan();
    let follow = (car.curvature * WHEELBASE).atan() / CarState::lock(speed.max(1.0));
    let wheel = follow + (want - driver.car.heading) * speed / (GRIP * STEER_RESPONSE);

    let mut moved = driver.car;
    let progress = moved
        .step(
            wheel.clamp(-1.0, 1.0),
            speed,
            car.curvature,
            me.half,
            car.rails,
            dt,
        )
        .progress;
    let next = Body {
        at: Vec2::new(moved.offset, me.at.y - progress),
        heading: moved.heading,
        speed,
        lanes: driver.lanes(),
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
    use crate::config::{GUARDRAIL_POST_HALF, GUARDRAIL_X};
    use stickshift_core::FIXED_DT;

    const HALF: Vec2 = Vec2::new(0.6, 1.425);

    /// A body `x` across the road and `z` back down it, in no lane (as the
    /// player is).
    fn body(x: f32, z: f32, speed: f32) -> Body {
        Body {
            at: Vec2::new(x, z),
            half: HALF,
            heading: 0.0,
            speed,
            lanes: [None, None],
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
            bias: 0.0,
            car: CarState {
                offset: CarRunner::lane_x(lane),
                ..CarState::default()
            },
            ..Driver::for_lot(1, 0.0, lane, HALF.x, speed)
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
            body: Body {
                lanes: [Some(lane), None],
                ..body(CarRunner::lane_x(lane), z, speed)
            },
            curvature: 0.0,
            rails: Rails::default(),
            joinable: [true; LANES],
            shift: [Shift::default(); LANES],
            closing: false,
            hurry: None,
        }
    }

    /// A player far behind, out of everyone's way, at `speed`.
    fn player_far_behind(speed: f32) -> Body {
        body(0.0, 500.0, speed)
    }

    #[test]
    fn a_driver_keeping_to_its_lane_leaves_it_only_while_it_is_an_exits_and_comes_back() {
        let mut cars = vec![car(2, -20.0, 0.5, false, 10.0)];
        cars[0].driver.home = Some(2);
        // It would change lanes on a whim at once, but keeps to its own.
        cars[0].driver.whim = 0.0;
        let player = player_far_behind(20.0);
        let lane = |cars: &[Car]| cars[0].driver.lane;
        for _ in 0..300 {
            drive(&mut cars, &player, &[], 20.0, FIXED_DT);
        }
        assert_eq!(lane(&cars), 2, "keeps to its lane");
        // Its lane exit-only: out of it, into the one beside it...
        cars[0].joinable = [true, true, false];
        for _ in 0..300 {
            drive(&mut cars, &player, &[], 20.0, FIXED_DT);
        }
        assert_eq!(lane(&cars), 1, "out of the exit's lane");
        assert!(!cars[0].driver.moving(), "settled in it");
        // ...and back once it may.
        cars[0].joinable = [true; LANES];
        for _ in 0..300 {
            drive(&mut cars, &player, &[], 20.0, FIXED_DT);
        }
        assert_eq!(lane(&cars), 2, "back in its own lane");
    }

    #[test]
    fn about_to_take_an_exit_a_car_is_at_the_runs_speed_by_the_gore() {
        // On an open road, from 40% of the run's speed, a car with 30 units to
        // its exit's nose is at the run's speed by then, however briefly
        // that leaves it.
        let pace = 40.0;
        let player = player_far_behind(pace);
        let mut cars = vec![car(2, 0.0, 0.4, false, 0.4 * pace)];
        cars[0].driver.whim = 100.0;
        let start = cars[0].driver.s;
        while cars[0].driver.s - start < 30.0 {
            let left = 30.0 - (cars[0].driver.s - start) as f32;
            cars[0].hurry = Some(left);
            drive(&mut cars, &player, &[], pace, FIXED_DT);
        }
        assert!(
            cars[0].driver.speed > 0.97 * pace,
            "{}",
            cars[0].driver.speed
        );
        assert!(
            cars[0].driver.speed <= pace + 1e-3,
            "never past the run's speed"
        );
        // Without a hurry it takes its time.
        let mut slow = vec![car(2, 0.0, 0.4, false, 0.4 * pace)];
        slow[0].driver.share = 1.0;
        slow[0].driver.whim = 100.0;
        while slow[0].driver.s - start < 30.0 {
            drive(&mut slow, &player, &[], pace, FIXED_DT);
        }
        assert!(
            slow[0].driver.speed < 0.7 * pace,
            "{}",
            slow[0].driver.speed
        );
        // But a slower car close ahead still holds it back. (`drive` sorts the
        // cars front to back, so they are told apart by their ids.)
        let mut queue = vec![
            car(2, 0.0, 0.4, false, 0.4 * pace),
            Car {
                id: 1,
                ..car(2, -9.0, 0.3, false, 0.3 * pace)
            },
        ];
        // (In an exit's lane, the others closed to it, so it cannot pass.)
        for car in &mut queue {
            car.driver.whim = 100.0;
            car.joinable = [false, false, true];
        }
        for _ in 0..60 {
            for car in &mut queue {
                car.hurry = (car.id == 0 && car.driver.lane == 2).then_some(20.0);
            }
            drive(&mut queue, &player, &[], pace, FIXED_DT);
        }
        let of = |id: usize| &queue.iter().find(|c| c.id == id).expect("car").driver;
        let (me, ahead) = (of(0), of(1));
        assert!(
            ahead.s - me.s > 4.0,
            "kept off the car ahead: {}",
            ahead.s - me.s
        );
    }

    #[test]
    fn a_driver_that_never_takes_an_exit_leaves_its_lane_for_the_next() {
        // Its lane exit-only: a driver that takes exits stays in it, one that
        // does not moves out of it, at the first safe gap.
        let player = player_far_behind(20.0);
        for exits in [true, false] {
            let mut cars = vec![car(2, -20.0, 0.5, false, 10.0)];
            cars[0].driver.exits = exits;
            cars[0].driver.whim = 100.0;
            cars[0].joinable = [true, true, false];
            for _ in 0..300 {
                drive(&mut cars, &player, &[], 20.0, FIXED_DT);
            }
            let want = if exits { 2 } else { 1 };
            assert_eq!(cars[0].driver.lane, want, "taking exits {exits}");
        }

        // A gap too tight to be comfortable for the car behind it there: it
        // waits for a better one, but with its lane bending away along the
        // ramp, it moves over into it.
        let tight = |bending: bool| {
            let mut cars = vec![
                car(2, -20.0, 0.5, false, 10.0),
                car(1, -15.5, 0.5, false, 10.0),
            ];
            cars[0].driver.exits = false;
            cars[0].driver.whim = 100.0;
            cars[1].driver.whim = 100.0;
            cars[0].joinable = [true, true, false];
            if bending {
                cars[0].shift[2] = Shift {
                    by: 0.4,
                    slope: 0.1,
                };
            }
            drive(&mut cars, &player, &[], 20.0, FIXED_DT);
            cars.iter().any(|c| !c.driver.exits && c.driver.lane == 1)
        };
        assert!(!tight(false), "it waits for a safe gap");
        assert!(tight(true), "out of the exit's lane at once");
        // ...and so it does as its lane is about to close, the ramp about to
        // leave with it, before it has bent away at all: it is out as it goes.
        let closing = |signalling: bool| {
            let mut cars = vec![
                car(2, -20.0, 0.5, signalling, 10.0),
                car(1, -15.5, 0.5, false, 10.0),
            ];
            cars[0].driver.exits = false;
            cars[0].driver.whim = 100.0;
            cars[1].driver.whim = 100.0;
            cars[0].joinable = [true, true, false];
            // Signalling already, its wait not yet over.
            if signalling {
                cars[0].driver.pending = Some((1, TRAFFIC_SIGNAL_LEAD));
            }
            cars[0].closing = true;
            drive(&mut cars, &player, &[], 20.0, FIXED_DT);
            cars.iter().any(|c| !c.driver.exits && c.driver.lane == 1)
        };
        assert!(closing(false), "out of a closing lane at once");
        assert!(closing(true), "signalling or not");
        // ...but never into a lane the player is coming up on.
        let player_coming = body(CarRunner::lane_x(1), -10.0, 30.0);
        let mut cars = vec![car(2, -20.0, 0.5, false, 10.0)];
        cars[0].driver.exits = false;
        cars[0].driver.whim = 100.0;
        cars[0].joinable = [true, true, false];
        cars[0].shift[2] = Shift {
            by: 0.4,
            slope: 0.1,
        };
        drive(&mut cars, &player_coming, &[], 20.0, FIXED_DT);
        assert_eq!(cars[0].driver.lane, 2, "not across the player");
    }

    #[test]
    fn on_an_open_road_a_car_settles_at_its_cruising_speed() {
        let mut cars = vec![car(1, -50.0, 0.6, true, 0.0)];
        let player = player_far_behind(20.0);
        for _ in 0..(20.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
        let mut player = body(1.5, 20.0, 40.0);
        for _ in 0..(1.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
                let player = body(x, cars[0].body.at.y, 10.0);
                drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
                drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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
            .map(|lot| Driver::for_lot(lot, 0.0, 1, HALF.x, 20.0))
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
    fn no_car_behind_the_player_is_ever_faster_than_it() {
        // The player slows (braking, or a fresh run at the base speed): a car
        // behind it is held to its speed, and one ahead keeps its own.
        let mut cars = vec![
            car(1, 50.0, 0.8, true, 40.0),
            car(1, -50.0, 0.8, true, 40.0),
        ];
        cars[1].id = 1;
        let player = body(0.0, 0.0, 14.0);
        drive(&mut cars, &player, &[], player.speed, FIXED_DT);
        let speed = |id: usize| {
            cars.iter()
                .find(|c| c.id == id)
                .expect("driven")
                .driver
                .speed
        };
        assert!(speed(0) <= 14.0, "behind: {}", speed(0));
        assert!(speed(1) > 30.0, "ahead: {}", speed(1));
    }

    #[test]
    fn traffic_follows_its_lane_out_along_a_ramp_leaving_the_road() {
        // An exit lane running out along its ramp as an exit's does to its
        // gore's nose: the car in it keeps to it, turning with it.
        let mut cars = vec![car(2, 0.0, 1.0, false, 20.0)];
        cars[0].rails = Rails {
            left: -5.64,
            right: 12.0,
        };
        let player = player_far_behind(20.0);
        let (length, out) = (32.0f32, 3.9f32);
        let (start, line) = (cars[0].driver.s, cars[0].driver.line(2));
        let mut worst = 0.0f32;
        loop {
            let along = (cars[0].driver.s - start) as f32;
            if along >= length {
                break;
            }
            let q = along / length;
            let by = out * q * q;
            cars[0].shift[2] = Shift {
                by,
                slope: 2.0 * out * q / length,
            };
            worst = worst.max((cars[0].driver.car.offset - (line + by)).abs());
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
        }
        assert!(worst < 0.5, "{worst} off its lane");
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
                drive(&mut cars, &player, &[], player.speed, FIXED_DT);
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

    #[test]
    fn drivers_keep_to_places_of_their_own_across_the_lane() {
        // Places spread over the whole lane, either side of its middle.
        let biases: Vec<f32> = (0..4000)
            .map(|lot| Driver::for_lot(lot, 0.0, 1, HALF.x, 20.0).bias)
            .collect();
        let mean = biases.iter().sum::<f32>() / biases.len() as f32;
        assert!(biases.iter().all(|b| (-1.0..=1.0).contains(b)));
        assert!(biases.iter().any(|b| *b < -0.95) && biases.iter().any(|b| *b > 0.95));
        assert!(mean.abs() < 0.05, "centred on the middle: {mean}");

        // Every place, for the widest car, stays inside its lane's lines, with
        // the room each asks, and inside the yellow edge lines: at most on them.
        let half = 0.75;
        for lane in 0..LANES {
            for bias in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
                let x = lane_line(lane, bias, half);
                let centre = CarRunner::lane_x(lane);
                let (left, right) = (x - half, x + half);
                let edge = LANES as f32 * LANE_WIDTH / 2.0 + 1e-4;
                let line = LANE_WIDTH / 2.0 - TRAFFIC_LINE_ROOM + 1e-4;
                assert!(
                    left >= -edge && right <= edge,
                    "lane {lane} at {bias}: inside the edge lines"
                );
                if lane > 0 {
                    assert!(
                        left >= centre - line,
                        "lane {lane} at {bias}: inside its left line"
                    );
                }
                if lane + 1 < LANES {
                    assert!(
                        right <= centre + line,
                        "lane {lane} at {bias}: inside its right line"
                    );
                }
            }
        }

        // The outermost places run over the spot a player hugging the rail holds.
        let hug = GUARDRAIL_X - GUARDRAIL_POST_HALF - HALF.x;
        assert!(lane_line(LANES - 1, 1.0, HALF.x) + HALF.x > hug - HALF.x);
        assert!(lane_line(0, -1.0, HALF.x) - HALF.x < -(hug - HALF.x));
    }

    #[test]
    fn a_car_keeps_its_place_in_its_lane_and_in_the_next() {
        // A car whose place is near its lane's right edge settles there, and
        // after changing lanes, settles at the same place in the new one.
        let mut cars = vec![car(1, 0.0, 1.0, false, 20.0)];
        cars[0].driver.bias = 0.8;
        let player = player_far_behind(20.0);
        for _ in 0..(3.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
        }
        let driver = &cars[0].driver;
        assert!(
            (driver.car.offset - driver.line(1)).abs() < 0.05,
            "settled at its place"
        );
        assert!(
            driver.line(1) > CarRunner::lane_x(1) + 0.5,
            "near the lane's right edge"
        );

        cars[0].driver.lane = 0;
        for _ in 0..(4.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
        }
        let driver = &cars[0].driver;
        assert!(
            (driver.car.offset - driver.line(0)).abs() < 0.05,
            "at its place in lane 0"
        );
        assert!(driver.line(0) > CarRunner::lane_x(0) + 0.5);
    }

    #[test]
    fn cars_in_one_lane_never_pass_side_by_side() {
        // A fast car comes up behind a slow one in the same lane, the two keeping
        // to opposite edges of it. Their bodies would clear each other, but the
        // fast car follows the slow one rather than squeezing past inside the
        // lane: while both are in it, it never draws level.
        let mut slow = car(1, 0.0, 0.4, false, 20.0);
        slow.driver.bias = -1.0;
        let mut fast = car(1, 30.0, 1.0, false, 20.0);
        fast.driver.bias = 1.0;
        fast.id = 1;
        for car in [&mut slow, &mut fast] {
            car.driver.car.offset = car.driver.line(1);
            car.body.at.x = car.driver.car.offset;
        }
        let mut cars = vec![slow, fast];
        let player = player_far_behind(30.0);
        for _ in 0..(10.0 / FIXED_DT) as usize {
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
            let (a, b) = (
                &cars.iter().find(|c| c.id == 0).unwrap(),
                &cars.iter().find(|c| c.id == 1).unwrap(),
            );
            if a.body.lanes.contains(&Some(1)) && b.body.lanes.contains(&Some(1)) {
                assert!(
                    b.body.at.y > a.body.at.y + a.body.half.y + b.body.half.y,
                    "the fast car drew level inside the lane"
                );
            }
        }
    }

    #[test]
    fn a_lane_change_never_sweeps_across_the_player_alongside() {
        // A car at the outer edge of the left lane, with the player driving
        // beside it nearer that lane's inner line: the way over to the next lane
        // runs through the player, so however much it wants to move, it stays.
        let mut cars = vec![car(0, 0.0, 1.0, false, 20.0)];
        cars[0].driver.bias = -1.0;
        cars[0].driver.car.offset = cars[0].driver.line(0);
        cars[0].body.at.x = cars[0].driver.car.offset;
        cars[0].driver.whim = 0.0;
        for _ in 0..(3.0 / FIXED_DT) as usize {
            let beside = cars[0].driver.line(0) + 2.0 * HALF.x + SIDE_ROOM;
            let player = body(beside, cars[0].body.at.y, 20.0);
            drive(&mut cars, &player, &[], player.speed, FIXED_DT);
            assert_eq!(cars[0].driver.lane, 0, "set off across the player");
            assert!(!cars[0].body.footprint().overlaps(&player.footprint()));
        }
    }
}
