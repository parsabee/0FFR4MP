// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later
//! **The rival**: the player's own car turned inside out, black with a yellow
//! stripe, which chases the player and brake-checks it.
//!
//! This module is the rival's rules, kept free of the world so they can be
//! tested alone; [`crate::game`] spawns the rival, drives it and plays the
//! chase out.
//!
//! # On the road
//!
//! A rival is due every [`RIVAL_EVERY`] seconds on average (`--rival-every`),
//! each gap give or take [`COP_EVERY_JITTER`] of that, as the cops' are
//! ([`gap`]). It comes in at the streaming edge as
//! the next traffic car, but never while a cop is on the road or chasing the
//! player, and no cop comes while it is about. It drives as the traffic does
//! ([`crate::traffic`]), but faster than any of it
//! ([`RIVAL_SHARE`](crate::config::RIVAL_SHARE)), still slower than the
//! player, so the player comes up behind it.
//!
//! # The chase
//!
//! Once the player has got past it, the rival gives chase ([`Rage`]). It
//! drives as a chasing cop does ([`crate::cops`]), but better: quicker, it
//! looks ahead for the traffic in time, not distance ([`clear_line`]), and
//! it keeps off it ([`keep`]), braking in time for a slower car in its way
//! and never moving over into one it could not stop for. Only a car cutting
//! in nearer than it can stop for, and one side of a gap the player threads
//! with it on its tail, does it hit. And rather than run the player off the
//! road, it brake-checks it, over and over:
//!
//! - **Tail.** It waits on the player's tail, [`RIVAL_WAIT_SECONDS`] at
//!   least, for its moment: an opening ([`opening`]), a lane beside the
//!   player clear from where it is to past where it would cut in for as long
//!   as coming past takes ([`RIVAL_PASS_SECONDS`]), the traffic coming back
//!   at it as the player outruns it, and the player's own lane clear where it
//!   would cut in, for a moment. It waits, too, while the player moves over
//!   ([`RIVAL_STEADY`](crate::config::RIVAL_STEADY)), its way past moving
//!   with it.
//! - **Pass.** It comes past the player in that lane ([`passing_line`]).
//!   Should a car be about to come into its way before it is level with the
//!   player, it drops back, and tries again soon.
//! - **Ahead.** Past the player, it moves into the player's line ahead of it,
//!   a short headway ahead ([`cut_ahead`]), and keeps there, round any car in
//!   its way. Boxed in behind a slower one, it brakes for it, and the player
//!   can drive into it. Once it has been lined up in front of the player for
//!   [`RIVAL_SETTLE_SECONDS`] (or [`RIVAL_AGAIN_SECONDS`] after a brake
//!   check), it brakes.
//! - **Brake.** It stands on its brakes, its brake lights lit, from the
//!   speed it was doing down to [`RIVAL_BRAKE_TO`] of it over
//!   [`RIVAL_BRAKE_DOWN`], holds that for [`RIVAL_BRAKE_HOLD`], and lets off
//!   over [`RIVAL_BRAKE_UP`] ([`brake_speed`]), holding its line. A player
//!   that does nothing drives into it, and the run ends in a crash. A tap of
//!   the brakes, or a move into another lane, gets the player clear. Then it
//!   goes back ahead to try again, or, if the player has got past it, back
//!   on its tail.
//!
//! It never gives up. Holding Up does not lose it: only a crash does. Taking
//! an exit makes it crash, for it follows the player into the exit's lane
//! and hits the crash cushion at the gore; so does threading a gap with it on
//! the player's tail. Either way the player gets a bonus
//! ([`RIVAL_CRASH_POINTS`](crate::config::RIVAL_CRASH_POINTS)).
//!
//! It is the player's car turned inside out, black with a yellow stripe; but
//! while the player drives the rival's own paint, it is the other way about,
//! yellow with black stripes ([`crate::game::CarRunner::rival_turned`]).

use stickshift_math::glam::Vec2;

use crate::config::{
    COP_EVERY_JITTER, COP_ROOM, LANE_WIDTH, RIVAL_AGAIN_SECONDS, RIVAL_BRAKE_DOWN,
    RIVAL_BRAKE_HOLD, RIVAL_BRAKE_TO, RIVAL_BRAKE_UP, RIVAL_EVERY, RIVAL_GAP_MIN, RIVAL_HEADWAY,
    RIVAL_LOOK_SECONDS, RIVAL_OPENING_AHEAD, RIVAL_PASS_SECONDS, RIVAL_SETTLE_SECONDS,
    RIVAL_TRAFFIC_BRAKE, RIVAL_WAIT_SECONDS,
};
use stickshift_core::FIXED_DT;

use crate::lanes::Rails;
use crate::rng::hash_u64;
use crate::traffic::Body;
use crate::vehicle::Side;

/// Within this of where it cuts in, along the road, a passing rival is far
/// enough ahead of the player to move over in front of it.
const IN_FRONT: f32 = 0.5;

/// Seconds ahead a passing rival looks for traffic coming into its way: a
/// car about to be in it, it drops back for.
const PASSING_LOOK: f32 = 0.5;

/// Seconds the rival waits on the player's tail after dropping back from
/// coming past, before it may come past again.
const RIVAL_RETRY_SECONDS: f32 = 0.3;

/// Seconds the player's own lane must stay clear where the rival would cut
/// in, as it begins to come past. A car further ahead in it the player will
/// have to get round anyway, and the rival, in front by then, follows it
/// round.
const RIVAL_CUT_IN_SECONDS: f32 = 0.6;

/// The hardest the rival can brake, in world units a second squared, for a
/// car that has cut in nearer than it meant to stop short of
/// ([`RIVAL_TRAFFIC_BRAKE`]): about three g, an arcade car's brakes.
const RIVAL_HARDEST_BRAKE: f32 = 32.0;

/// Seconds ahead the rival, setting out to come past, looks for a car moving
/// over into its way: one that would be in it by then shuts its opening.
const RIVAL_MERGE_LOOK: f32 = 1.0;

/// Seconds ahead the rival looks for a car moving over into its line, or for
/// its own moving over into a car's: it brakes for one already.
const RIVAL_ACROSS_LOOK: f32 = 0.4;

/// Dropping back faster than it wanted by more than this, a second, the
/// rival is braking for a car in its way ([`Keep::along`]): its brake lights
/// are lit.
const BRAKING: f32 = 0.5;

/// The seconds until the next rival is due, drawn from `salt`: `every`
/// (the `--rival-every` flag, [`RIVAL_EVERY`] by default), give or take
/// [`COP_EVERY_JITTER`] of it, as the cops' gaps are. The same salt gives the
/// same gap.
pub(crate) fn gap(every: f32, salt: u64) -> f32 {
    let unit = (hash_u64(salt ^ 0x0BAD_DA7A_5EED) >> 40) as f32 / (1u64 << 24) as f32;
    every * (1.0 + COP_EVERY_JITTER * (2.0 * unit - 1.0))
}

/// [`gap`] at the default [`RIVAL_EVERY`].
pub(crate) fn default_gap(salt: u64) -> f32 {
    gap(RIVAL_EVERY, salt)
}

/// What the rival is doing in a chase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Move {
    /// On the player's tail, in its wake, waiting for its moment.
    Tail,
    /// Coming past the player a lane over, on `side`.
    Pass,
    /// In front of the player: moving into its line, then keeping there.
    Ahead,
    /// Braking in front of the player, from the speed `from` it was doing,
    /// holding the line `line` across the road.
    Brake {
        /// Its speed as it began to brake.
        from: f32,
        /// Its line across the road (an offset).
        line: f32,
    },
}

/// What the rival sees this step, for its next move ([`Rage::step`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sight {
    /// How far behind the player it is, centre to centre: negative ahead.
    pub(crate) behind: f32,
    /// How far ahead of the player it cuts in ([`cut_ahead`]).
    pub(crate) ahead: f32,
    /// The side it has an opening to come past on ([`opening`]), if any.
    pub(crate) opening: Option<Side>,
    /// Whether it is lined up in front of the player: in its line, at its
    /// place ahead of it ([`cut_ahead`]).
    pub(crate) lined_up: bool,
    /// Whether it is wholly behind the player's car...
    pub(crate) behind_player: bool,
    /// ...or wholly in front of it.
    pub(crate) in_front: bool,
    /// Its speed.
    pub(crate) speed: f32,
    /// Its line across the road (an offset).
    pub(crate) line: f32,
}

/// A rival's chase: what it is doing, and for how long.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rage {
    /// What it is doing.
    pub(crate) now: Move,
    /// Seconds it has been doing it. In front of the player, the seconds it
    /// has been lined up there.
    pub(crate) time: f32,
    /// The side it comes past the player on.
    pub(crate) side: Side,
    /// Whether it has brake-checked the player yet, this time in front of it.
    pub(crate) again: bool,
    /// Seconds since the chase began.
    pub(crate) age: f32,
    /// The player's speed as it last saw it, if it has yet.
    pub(crate) player_speed: Option<f32>,
}

/// What a step of a chase came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Began {
    /// Nothing new.
    Nothing,
    /// It has just stood on its brakes in front of the player.
    Braking,
}

impl Rage {
    /// A chase just begun, the rival on the player's tail.
    pub(crate) fn new(side: Side) -> Self {
        Self {
            now: Move::Tail,
            time: 0.0,
            side,
            again: false,
            age: 0.0,
            player_speed: None,
        }
    }

    /// One step of `dt`, the rival seeing `sight`.
    pub(crate) fn step(&mut self, sight: Sight, dt: f32) -> Began {
        self.age += dt;
        self.time += dt;
        match self.now {
            Move::Tail => {
                if self.time >= RIVAL_WAIT_SECONDS && sight.behind_player {
                    if let Some(side) = sight.opening {
                        self.side = side;
                        self.go(Move::Pass);
                    }
                }
            }
            Move::Pass => {
                if sight.behind <= -sight.ahead + IN_FRONT {
                    self.again = false;
                    self.go(Move::Ahead);
                } else if sight.opening != Some(self.side) && sight.behind > 0.0 {
                    // A car is coming into its way: it drops back, and tries
                    // again soon. Once level with the player it carries on.
                    self.go(Move::Tail);
                    self.time = RIVAL_WAIT_SECONDS - RIVAL_RETRY_SECONDS;
                }
            }
            Move::Ahead => {
                if sight.behind_player {
                    // The player has got past it.
                    self.go(Move::Tail);
                } else if !sight.lined_up {
                    self.time = 0.0;
                } else {
                    let wait = if self.again {
                        RIVAL_AGAIN_SECONDS
                    } else {
                        RIVAL_SETTLE_SECONDS
                    };
                    if self.time >= wait {
                        self.go(Move::Brake {
                            from: sight.speed,
                            line: sight.line,
                        });
                        return Began::Braking;
                    }
                }
            }
            Move::Brake { .. } => {
                if self.time >= RIVAL_BRAKE_DOWN + RIVAL_BRAKE_HOLD + RIVAL_BRAKE_UP {
                    self.again = true;
                    if sight.behind_player {
                        self.go(Move::Tail);
                    } else {
                        self.go(Move::Ahead);
                    }
                }
            }
        }
        Began::Nothing
    }

    /// Begin `now`, its clock at zero.
    fn go(&mut self, now: Move) {
        self.now = now;
        self.time = 0.0;
    }

    /// Whether its brake lights are lit: while it slows and holds the speed
    /// it slowed to, until it lets off.
    pub(crate) fn braking(&self) -> bool {
        matches!(self.now, Move::Brake { .. }) && self.time < RIVAL_BRAKE_DOWN + RIVAL_BRAKE_HOLD
    }
}

/// How far ahead of the player the rival keeps when it cuts in, centre to
/// centre, at `speed`: the cars' half lengths `player` and `rival` apart, and
/// [`RIVAL_HEADWAY`] seconds of the speed between them (at least
/// [`RIVAL_GAP_MIN`]), so the brake check is as fair at any speed.
pub(crate) fn cut_ahead(player: Vec2, rival: Vec2, speed: f32) -> f32 {
    player.y + rival.y + (RIVAL_HEADWAY * speed).max(RIVAL_GAP_MIN)
}

/// How fast a rival braking from `from` goes `time` into its brake check:
/// down to [`RIVAL_BRAKE_TO`] of it over [`RIVAL_BRAKE_DOWN`], held there for
/// [`RIVAL_BRAKE_HOLD`], and back up over [`RIVAL_BRAKE_UP`].
pub(crate) fn brake_speed(from: f32, time: f32) -> f32 {
    let down = (time / RIVAL_BRAKE_DOWN).clamp(0.0, 1.0);
    let up = ((time - RIVAL_BRAKE_DOWN - RIVAL_BRAKE_HOLD) / RIVAL_BRAKE_UP).clamp(0.0, 1.0);
    from * (1.0 - (1.0 - RIVAL_BRAKE_TO) * (down - up))
}

/// The sign of `side`: `-1` for the left, `1` for the right.
fn sign(side: Side) -> f32 {
    crate::cops::sign(side)
}

/// The line across the road a rival of half extents `rival` comes past the
/// player in on `side`: a lane over from the player's car, `player_offset`
/// across the road. `None` if that is off the road between its `rails`.
pub(crate) fn passing_line(
    side: Side,
    player_offset: f32,
    rival: Vec2,
    rails: Rails,
) -> Option<f32> {
    let x = player_offset + sign(side) * LANE_WIDTH;
    (x >= rails.left + rival.x && x <= rails.right - rival.x).then_some(x)
}

/// Whether no car of `others` is on the line `x`, for a car of half extents
/// `half`, between `near` and `far` back down the road (as [`Body::at`]), now
/// or over the next `seconds`, as the player, at `speed`, comes up on it; nor
/// moving over into it within [`RIVAL_MERGE_LOOK`] of them.
fn clear(
    x: f32,
    half: Vec2,
    near: f32,
    far: f32,
    others: &[Body],
    speed: f32,
    seconds: f32,
) -> bool {
    others.iter().all(|other| {
        // Beside the line now, or soon, moving over into it.
        let room = half.x + other.half.x + COP_ROOM;
        let soon = other.at.x + other.heading.sin() * other.speed * seconds.min(RIVAL_MERGE_LOOK);
        let beside = (x - other.at.x).abs() < room
            || (x - soon).abs() < room
            || (other.at.x - x).signum() != (soon - x).signum();
        let coming = (speed - other.speed).max(0.0) * seconds;
        let between = other.at.y + coming + other.half.y + half.y + COP_ROOM > near
            && other.at.y - other.half.y - half.y - COP_ROOM < far;
        !(beside && between)
    })
}

/// Whether the rival, now `behind` the player (as [`Body::at`]), has an
/// opening to come past it on `side` and cut in `ahead` of it
/// ([`cut_ahead`]): its passing line there is on the road between its
/// `rails` ([`passing_line`]), and no car of `others` is on it from where the
/// rival is to [`RIVAL_OPENING_AHEAD`] past where it cuts in, nor on the
/// player's own line from the player's car to there, over the
/// [`RIVAL_PASS_SECONDS`] coming past takes, the traffic coming back at it as
/// the player, at `speed`, outruns it. Once `passing`, only a car about to
/// come into its way, to where it cuts in, closes it. The player's car is
/// `player_offset` across the road; the cars are `player` and `rival` in half
/// extents.
#[allow(clippy::too_many_arguments)]
pub(crate) fn opening(
    side: Side,
    player_offset: f32,
    player: Vec2,
    rival: Vec2,
    behind: f32,
    ahead: f32,
    speed: f32,
    passing: bool,
    others: &[Body],
    rails: Rails,
) -> bool {
    let Some(x) = passing_line(side, player_offset, rival, rails) else {
        return false;
    };
    let (margin, seconds) = if passing {
        (0.0, PASSING_LOOK)
    } else {
        (RIVAL_OPENING_AHEAD, RIVAL_PASS_SECONDS)
    };
    let far_ahead = -(ahead + margin);
    clear(x, rival, far_ahead, behind, others, speed, seconds)
        && (passing
            || clear(
                player_offset,
                rival,
                far_ahead,
                -player.y,
                others,
                speed,
                RIVAL_CUT_IN_SECONDS,
            ))
}

/// What the traffic around the rival leaves it this step ([`keep`]): along
/// the road, how close to the player and how far back it may be, and how fast
/// it must drop back or may, so as to stop short of a car in its line braking
/// no harder than [`RIVAL_TRAFFIC_BRAKE`]; and across it, how far it may go
/// either way past the cars beside it, and how far it may set out for, its
/// way clear of any car it could not stop short of in a line it moved into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Keep {
    /// The nearest it may be to the player, back down the road (as
    /// [`Body::at`]): bumper to bumper with the car ahead of it in its line,
    /// [`COP_ROOM`] between them.
    pub(crate) back_to: f32,
    /// The slowest it may drop back from the player, a second, to stop short
    /// of that car.
    pub(crate) back_rate: f32,
    /// The furthest back it may be, short of the car behind it in its line...
    pub(crate) up_to: f32,
    /// ...and the fastest it may drop back toward that car.
    pub(crate) up_rate: f32,
    /// How far across the road it may go, to its left and its right (as
    /// offsets), before it would touch a car beside it.
    pub(crate) side: [f32; 2],
    /// How far across the road it may set out for, to its left and its right:
    /// short of the line of any car beside it or ahead of it that it could
    /// not stop short of there.
    pub(crate) reach: [f32; 2],
}

/// What the traffic `others` (as [`Body::at`], back from the player, which
/// is doing `speed`) leaves the rival of half extents `half`, now at `at`,
/// moving across the road at `rate.x` a second and dropping back from the
/// player at `rate.y` ([`Keep`]). A car is in its line where their bodies
/// would touch across the road, [`COP_ROOM`] kept between them, now or
/// [`RIVAL_ACROSS_LOOK`] on, either moving over; and beside it where they
/// would touch along it; it is
/// in its reach where, ahead of it, the rival could not stop short of it,
/// braking at [`RIVAL_TRAFFIC_BRAKE`], were it to move over into its line
/// (and as much behind it, dropping back).
pub(crate) fn keep(at: Vec2, rate: Vec2, half: Vec2, speed: f32, others: &[Body]) -> Keep {
    let (side_rate, rate) = (rate.x, rate.y);
    let mut keep = Keep {
        back_to: f32::NEG_INFINITY,
        back_rate: f32::NEG_INFINITY,
        up_to: f32::INFINITY,
        up_rate: f32::INFINITY,
        side: [f32::NEG_INFINITY, f32::INFINITY],
        reach: [f32::NEG_INFINITY, f32::INFINITY],
    };
    let stopping = |closing: f32| closing.max(0.0).powi(2) / (2.0 * RIVAL_TRAFFIC_BRAKE);
    // The fastest it may close on a car `gap` ahead and still stop short of
    // it, braking at that, a step at a time.
    let braking = |gap: f32| {
        let half_step = 0.5 * FIXED_DT;
        RIVAL_TRAFFIC_BRAKE
            * ((half_step * half_step + 2.0 * gap.max(0.0) / RIVAL_TRAFFIC_BRAKE).sqrt()
                - half_step)
    };
    for other in others {
        // How fast the car drops back from the player, and the room between
        // their bodies.
        let its_rate = speed - other.speed;
        let along = half.y + other.half.y + COP_ROOM;
        let across = half.x + other.half.x + COP_ROOM;
        // In its line now, or soon, the car or the rival moving over: it
        // keeps off it, and brakes for it already, ahead of it or behind.
        let soon = |x: f32, moving: f32| x + moving * RIVAL_ACROSS_LOOK;
        let its_side_rate = other.heading.sin() * other.speed;
        let now = (at.x - other.at.x).abs() < across;
        let soon = (soon(at.x, side_rate) - soon(other.at.x, its_side_rate)).abs() < across;
        let ahead_gap = at.y - other.at.y - along;
        let behind_gap = other.at.y - at.y - along;
        if now || (soon && ahead_gap > 0.0) {
            if other.at.y <= at.y {
                if now {
                    keep.back_to = keep.back_to.max(other.at.y + along);
                }
                keep.back_rate = keep.back_rate.max(its_rate - braking(ahead_gap));
            } else if now || behind_gap > 0.0 {
                if now {
                    keep.up_to = keep.up_to.min(other.at.y - along);
                }
                keep.up_rate = keep.up_rate.min(its_rate + braking(behind_gap));
            }
            if now {
                continue;
            }
        } else if soon && behind_gap > 0.0 {
            keep.up_rate = keep.up_rate.min(its_rate + braking(behind_gap));
        }
        let toward = usize::from(other.at.x > at.x);
        let edge = other.at.x - (2.0 * toward as f32 - 1.0) * across;
        let bound = |bounds: &mut [f32; 2]| {
            bounds[toward] = if toward == 0 {
                bounds[0].max(edge)
            } else {
                bounds[1].min(edge)
            };
        };
        if (at.y - other.at.y).abs() < along {
            bound(&mut keep.side);
        }
        let (front, back) = (
            along + stopping(its_rate - rate),
            along + stopping(rate - its_rate),
        );
        if other.at.y > at.y - front && other.at.y < at.y + back {
            bound(&mut keep.reach);
        }
    }
    keep
}

/// The rival's place along the road kept clear of the traffic
/// ([`Keep::along`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Along {
    /// How far behind the player it is (as [`Body::at`])...
    pub(crate) at: f32,
    /// ...and how fast it is dropping back from it, a second.
    pub(crate) rate: f32,
    /// Whether the car ahead of it holds it back: it would go faster.
    pub(crate) held: bool,
    /// Whether it is braking for that car: dropping back faster than it
    /// wanted, its brake lights lit.
    pub(crate) braking: bool,
}

impl Keep {
    /// The rival's place along the road, `behind` the player and dropping
    /// back at `rate`, kept to it after a step of `dt` from `was` that wanted
    /// that rate, the player's car `quicker` by: dropping back no slower than it
    /// must, nor faster than it may, the car ahead first, but changing its
    /// own speed no faster than [`RIVAL_HARDEST_BRAKE`], so a car that cuts
    /// in nearer than it can stop for, it hits.
    pub(crate) fn along(&self, behind: f32, [was, rate]: [f32; 2], quicker: f32, dt: f32) -> Along {
        let wanted = rate.min(self.up_rate).max(self.back_rate);
        let most = RIVAL_HARDEST_BRAKE * dt;
        let kept = wanted.clamp(was + quicker - most, was + quicker + most);
        Along {
            at: behind + (kept - rate) * dt,
            rate: kept,
            held: self.back_rate >= rate,
            braking: kept > rate + BRAKING,
        }
    }

    /// The rival's line across the road, `at` and moving across at `rate`,
    /// kept to it: clear of the cars beside it, its sideways speed stopped
    /// where it meets one. Unchanged with a car against it either side.
    pub(crate) fn across(&self, at: f32, rate: f32) -> (f32, f32) {
        let [left, right] = self.side;
        if left > right {
            return (at, rate);
        }
        let kept = at.clamp(left, right);
        if kept == at {
            (at, rate)
        } else {
            (kept, 0.0)
        }
    }

    /// Whether the rival can set out for line `x` across the road.
    pub(crate) fn reaches(&self, x: f32) -> bool {
        x >= self.reach[0] - 1e-3 && x <= self.reach[1] + 1e-3
    }

    /// The line `x` it means to take, kept within its reach
    /// ([`Self::reach`]): as far toward it as it may set out for, so it never
    /// moves over into the line of a car it could not stop for. Unchanged if
    /// there is no reach either way.
    pub(crate) fn reaching(&self, x: f32) -> f32 {
        let [left, right] = self.reach;
        if left > right {
            x
        } else {
            x.clamp(left, right)
        }
    }
}

/// The line across the road the rival of half extents `half` takes for the
/// one it wants, `want`, through the traffic `others`, now at `at` and
/// dropping back from the player (doing `speed`) at `rate`: `want` itself,
/// if it would not come up on a car in it for [`RIVAL_LOOK_SECONDS`], or else
/// the nearest of a lane's width either way of it (and two), within the
/// road's `rails`, that it would not; and if none, whichever it would come up
/// on a car in latest, `want` on a tie. It sets out for no line out of its
/// reach ([`Keep::reach`]), nor one with a car beside it there; with none
/// to take, it takes the nearest.
#[allow(clippy::too_many_arguments)]
pub(crate) fn clear_line(
    want: f32,
    at: Vec2,
    half: Vec2,
    rate: f32,
    speed: f32,
    others: &[Body],
    rails: Rails,
    keep: &Keep,
) -> f32 {
    let on_road = |x: f32| x >= rails.left + half.x - 1e-4 && x <= rails.right - half.x + 1e-4;
    // Seconds until it comes up on a car in line `x`: none if it cannot set
    // out for it, or a car is beside it there now.
    let time_to = |x: f32| -> Option<f32> {
        if !on_road(x) || !keep.reaches(x) {
            return None;
        }
        let mut soonest = f32::INFINITY;
        for other in others {
            if (x - other.at.x).abs() >= half.x + other.half.x + COP_ROOM {
                continue;
            }
            let gap = at.y - other.at.y - half.y - other.half.y - COP_ROOM;
            if other.at.y - other.half.y - half.y - COP_ROOM < at.y && gap < 0.0 {
                return None;
            }
            let closing = (speed - other.speed) - rate;
            if gap >= 0.0 && closing > 0.0 {
                soonest = soonest.min(gap / closing);
            }
        }
        Some(soonest)
    };
    let lines = [0.0, -1.0, 1.0, -2.0, 2.0].map(|lanes| want + lanes * LANE_WIDTH);
    let times = lines.map(time_to);
    if let Some(i) = times
        .iter()
        .position(|time| time.is_some_and(|t| t >= RIVAL_LOOK_SECONDS))
    {
        return lines[i];
    }
    let mut best: Option<(f32, f32)> = None;
    for (x, time) in lines.iter().zip(times) {
        if let Some(t) = time {
            if best.is_none_or(|(latest, _)| t > latest + 1e-3) {
                best = Some((t, *x));
            }
        }
    }
    best.map_or_else(
        || {
            // Nowhere to set out for: the nearest line on the road.
            lines
                .into_iter()
                .filter(|x| on_road(*x))
                .min_by(|a, b| (a - at.x).abs().total_cmp(&(b - at.x).abs()))
                .unwrap_or(at.x)
        },
        |(_, x)| x,
    )
}

/// The side the rival on the player's tail comes past it on, if it has an
/// opening ([`opening`]): `current` if it has one there, or else the other.
#[allow(clippy::too_many_arguments)]
pub(crate) fn opening_side(
    current: Side,
    player_offset: f32,
    player: Vec2,
    rival: Vec2,
    behind: f32,
    ahead: f32,
    speed: f32,
    others: &[Body],
    rails: Rails,
) -> Option<Side> {
    let other = match current {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    };
    [current, other].into_iter().find(|side| {
        opening(
            *side,
            player_offset,
            player,
            rival,
            behind,
            ahead,
            speed,
            false,
            others,
            rails,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{RIVAL_GAP_MIN, RIVAL_HEADWAY, RIVAL_OPENING_AHEAD, RIVAL_PASS_SECONDS};

    const CAR: Vec2 = Vec2::new(0.7, 1.43);

    fn body(x: f32, y: f32) -> Body {
        Body {
            at: Vec2::new(x, y),
            half: CAR,
            heading: 0.0,
            speed: 10.0,
            lanes: [None, None],
        }
    }

    fn sight(behind: f32) -> Sight {
        Sight {
            behind,
            ahead: cut_ahead(CAR, CAR, 20.0),
            opening: Some(Side::Left),
            lined_up: false,
            behind_player: behind > 2.0 * CAR.y,
            in_front: behind < -2.0 * CAR.y,
            speed: 20.0,
            line: 0.0,
        }
    }

    #[test]
    fn the_gaps_between_rivals_spread_around_the_average() {
        let gaps: Vec<f32> = (0..2000).map(|salt| gap(120.0, salt)).collect();
        let (low, high) = (
            120.0 * (1.0 - COP_EVERY_JITTER),
            120.0 * (1.0 + COP_EVERY_JITTER),
        );
        assert!(gaps.iter().all(|g| (low..=high).contains(g)));
        let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
        assert!((mean - 120.0).abs() < 3.0, "{mean}");
        assert_eq!(gap(120.0, 7), gap(120.0, 7), "the same salt, the same gap");
    }

    #[test]
    fn it_cuts_in_a_headway_ahead_that_grows_with_speed() {
        let slow = cut_ahead(CAR, CAR, 1.0);
        assert!((slow - (2.0 * CAR.y + RIVAL_GAP_MIN)).abs() < 1e-5);
        let fast = cut_ahead(CAR, CAR, 40.0);
        assert!((fast - (2.0 * CAR.y + RIVAL_HEADWAY * 40.0)).abs() < 1e-5);
    }

    #[test]
    fn its_brake_check_slows_holds_and_lets_off() {
        let from = 30.0;
        assert_eq!(brake_speed(from, 0.0), from);
        let low = from * RIVAL_BRAKE_TO;
        assert!((brake_speed(from, RIVAL_BRAKE_DOWN) - low).abs() < 1e-4);
        assert!((brake_speed(from, RIVAL_BRAKE_DOWN + RIVAL_BRAKE_HOLD) - low).abs() < 1e-4);
        let end = RIVAL_BRAKE_DOWN + RIVAL_BRAKE_HOLD + RIVAL_BRAKE_UP;
        assert!((brake_speed(from, end) - from).abs() < 1e-4);
        // Never faster than it was, never slower than the hold.
        let mut t = 0.0;
        while t < end + 0.5 {
            let v = brake_speed(from, t);
            assert!(v <= from + 1e-4 && v >= low - 1e-4, "{t}: {v}");
            t += FIXED_DT;
        }
    }

    #[test]
    fn a_player_who_does_nothing_drives_into_it_and_a_tap_of_the_brakes_clears_it() {
        // In the player's frame: the gap bumper to bumper at the headway, the
        // rival braking from the player's speed. The player's own brake halves
        // its speed over 0.5 s (the game's `BRAKE_DOWN_SECONDS`, `BRAKE_MIN`),
        // can be held no more than 0.3 s (its `BRAKE_LIMIT`), and comes back at
        // half that rate (`BRAKE_UP_SECONDS`). A tap of most of that, up to
        // 0.6 s after the rival's brake lights come on, clears it.
        let closest = |speed: f32, tap: Option<(f32, f32)>| {
            let mut gap = (RIVAL_HEADWAY * speed).max(RIVAL_GAP_MIN);
            let (mut brake, mut t, mut least) = (0.0f32, 0.0f32, f32::MAX);
            let end = RIVAL_BRAKE_DOWN + RIVAL_BRAKE_HOLD + RIVAL_BRAKE_UP + 1.0;
            while t < end {
                let pressing = tap.is_some_and(|(at, held)| t >= at && t < at + held);
                brake = if pressing {
                    (brake + FIXED_DT / 0.5).min(1.0)
                } else {
                    (brake - FIXED_DT / 1.0).max(0.0)
                };
                let player = speed * (1.0 - 0.5 * brake);
                gap -= (player - brake_speed(speed, t)) * FIXED_DT;
                least = least.min(gap);
                t += FIXED_DT;
            }
            least
        };
        for speed in [14.0, 25.0, 45.0] {
            assert!(
                closest(speed, None) < 0.0,
                "doing nothing hits it at {speed}"
            );
            for at in [0.15, 0.3, 0.45, 0.6] {
                for held in [0.27, 0.3] {
                    let least = closest(speed, Some((at, held)));
                    assert!(
                        least > 0.0,
                        "a {held} s tap {at} s in clears it at {speed}: {least}"
                    );
                }
            }
        }
    }

    #[test]
    fn it_waits_on_the_tail_then_comes_past_and_drops_back_if_a_car_gets_in_its_way() {
        let mut rage = Rage::new(Side::Right);
        // Waiting its time, even with an opening.
        let mut t = 0.0;
        while t + FIXED_DT < RIVAL_WAIT_SECONDS {
            rage.step(sight(8.0), FIXED_DT);
            assert_eq!(rage.now, Move::Tail, "{t}");
            t += FIXED_DT;
        }
        // No opening: it waits on.
        let shut = Sight {
            opening: None,
            ..sight(8.0)
        };
        for _ in 0..30 {
            rage.step(shut, FIXED_DT);
        }
        assert_eq!(rage.now, Move::Tail);
        // An opening on the left: it comes past there.
        rage.step(sight(8.0), FIXED_DT);
        assert_eq!((rage.now, rage.side), (Move::Pass, Side::Left));
        // Then a car is in the way: back to the tail, to wait again, but
        // only a moment.
        rage.step(shut, FIXED_DT);
        assert_eq!(rage.now, Move::Tail);
        rage.step(sight(8.0), FIXED_DT);
        assert_eq!(rage.now, Move::Tail, "waits again first");
        let mut waited = FIXED_DT;
        while rage.now == Move::Tail {
            rage.step(sight(8.0), FIXED_DT);
            waited += FIXED_DT;
        }
        assert!(
            (waited - RIVAL_RETRY_SECONDS).abs() < 2.0 * FIXED_DT,
            "{waited}"
        );
        // But once level with the player, it carries on.
        for behind in [0.0, -1.0, -4.0] {
            let mut rage = Rage {
                now: Move::Pass,
                ..Rage::new(Side::Left)
            };
            rage.step(
                Sight {
                    opening: None,
                    ..sight(behind)
                },
                FIXED_DT,
            );
            assert_eq!(rage.now, Move::Pass, "carries on at {behind}");
        }
    }

    #[test]
    fn past_the_player_it_lines_up_settles_and_brakes_then_tries_again() {
        let mut rage = Rage {
            now: Move::Pass,
            ..Rage::new(Side::Left)
        };
        let ahead = cut_ahead(CAR, CAR, 20.0);
        rage.step(sight(-ahead), FIXED_DT);
        assert_eq!(rage.now, Move::Ahead);
        // Not yet lined up: it doesn't brake, however long.
        for _ in 0..120 {
            assert_eq!(rage.step(sight(-ahead), FIXED_DT), Began::Nothing);
        }
        assert_eq!(rage.now, Move::Ahead);
        // Lined up: it brakes once it has settled.
        let lined = Sight {
            lined_up: true,
            line: 1.5,
            ..sight(-ahead)
        };
        let mut steps = 0;
        while rage.step(lined, FIXED_DT) == Began::Nothing {
            steps += 1;
            assert!(steps < 120, "it brakes");
        }
        let settled = steps as f32 * FIXED_DT;
        assert!(
            (settled - RIVAL_SETTLE_SECONDS).abs() < 2.0 * FIXED_DT,
            "{settled}"
        );
        assert_eq!(
            rage.now,
            Move::Brake {
                from: 20.0,
                line: 1.5
            }
        );
        assert!(rage.braking(), "brake lights");
        // Through the brake check, lights off as it lets off...
        let mut lit_off = false;
        while matches!(rage.now, Move::Brake { .. }) {
            lit_off |= !rage.braking();
            rage.step(lined, FIXED_DT);
        }
        assert!(lit_off);
        // ...and in front still, it settles longer before the next.
        assert_eq!(rage.now, Move::Ahead);
        let mut steps = 0;
        while rage.step(lined, FIXED_DT) == Began::Nothing {
            steps += 1;
        }
        let again = steps as f32 * FIXED_DT;
        assert!(
            (again - RIVAL_AGAIN_SECONDS).abs() < 2.0 * FIXED_DT,
            "{again}"
        );
    }

    #[test]
    fn a_player_who_gets_past_it_has_it_back_on_the_tail() {
        let mut rage = Rage {
            now: Move::Ahead,
            ..Rage::new(Side::Left)
        };
        rage.step(sight(8.0), FIXED_DT);
        assert_eq!(rage.now, Move::Tail);
        // And out of a brake check the player swerved past.
        let mut rage = Rage {
            now: Move::Brake {
                from: 20.0,
                line: 0.0,
            },
            ..Rage::new(Side::Left)
        };
        while matches!(rage.now, Move::Brake { .. }) {
            rage.step(sight(8.0), FIXED_DT);
        }
        assert_eq!(rage.now, Move::Tail);
    }

    #[test]
    fn it_has_an_opening_where_its_lane_and_the_players_ahead_are_clear() {
        let rails = Rails::default();
        let ahead = cut_ahead(CAR, CAR, 20.0);
        let open = |others: &[Body]| {
            opening(
                Side::Left,
                0.0,
                CAR,
                CAR,
                6.5,
                ahead,
                20.0,
                false,
                others,
                rails,
            )
        };
        assert!(open(&[]));
        // A car in the lane it would come past in.
        assert!(!open(&[body(-LANE_WIDTH, -10.0)]));
        assert!(!open(&[body(-LANE_WIDTH, 5.0)]), "beside it");
        // A car in the player's lane, where it would cut in.
        assert!(!open(&[body(0.0, -ahead)]));
        // Cars well clear: far enough ahead that it is past before the
        // player comes up on them, or in the other lane.
        let coming = (20.0 - 10.0) * RIVAL_PASS_SECONDS;
        assert!(open(&[body(
            -LANE_WIDTH,
            -ahead - RIVAL_OPENING_AHEAD - coming - 4.0
        )]));
        assert!(open(&[body(LANE_WIDTH, -ahead)]));
        // A car that far ahead coming back at the player as quickly is not.
        let quick = Body {
            speed: 0.0,
            ..body(-LANE_WIDTH, -ahead - RIVAL_OPENING_AHEAD - coming - 4.0)
        };
        assert!(!open(&[quick]));
        // A car behind the player in its lane is no matter.
        assert!(open(&[body(0.0, 12.0)]));
        // Coming past already, it looks no further than where it cuts in, and
        // not as long.
        let ahead_of_the_cut = body(-LANE_WIDTH, -ahead - 12.0);
        assert!(!open(&[ahead_of_the_cut]));
        assert!(opening(
            Side::Left,
            0.0,
            CAR,
            CAR,
            6.5,
            ahead,
            20.0,
            true,
            &[ahead_of_the_cut],
            rails
        ));
        // Nor, coming past, the player's own lane: the player gets round
        // what is in it, and the rival follows.
        assert!(opening(
            Side::Left,
            0.0,
            CAR,
            CAR,
            6.5,
            ahead,
            20.0,
            true,
            &[body(0.0, -ahead)],
            rails
        ));
        // And setting out, the player's lane need only be clear where it
        // cuts in for a moment: a car further ahead in it is no matter.
        let later = (20.0 - 10.0) * RIVAL_CUT_IN_SECONDS;
        assert!(open(&[body(
            0.0,
            -ahead - RIVAL_OPENING_AHEAD - later - 4.0
        )]));
        // And no lane beyond the rail.
        assert!(!opening(
            Side::Left,
            -LANE_WIDTH,
            CAR,
            CAR,
            6.5,
            ahead,
            20.0,
            false,
            &[],
            rails
        ));
        assert_eq!(
            opening_side(
                Side::Left,
                -LANE_WIDTH,
                CAR,
                CAR,
                6.5,
                ahead,
                20.0,
                &[],
                rails
            ),
            Some(Side::Right)
        );
    }

    /// The rival of [`CAR`]'s half extents chasing a player doing 20, in
    /// the player's frame: from `at`, wanting to keep its place there (each
    /// step easing back to no rate of dropping back), among `others` keeping
    /// their speeds, for `seconds`. Returns the least room left between it
    /// and any car in its line, and its hardest braking against the road, a
    /// second squared.
    fn follow(at: Vec2, others: &[Body], seconds: f32) -> (f32, f32) {
        let speed = 20.0;
        let (mut at, mut rate) = (at, 0.0f32);
        let mut cars = others.to_vec();
        let (mut least, mut hardest) = (f32::MAX, 0.0f32);
        let mut t = 0.0;
        while t < seconds {
            let keep = keep(at, Vec2::new(0.0, rate), CAR, speed, &cars);
            let kept = keep.along(at.y, [rate, 0.0], 0.0, FIXED_DT);
            hardest = hardest.max((kept.rate - rate) / FIXED_DT);
            (at.y, rate) = (kept.at, kept.rate);
            for car in &mut cars {
                car.at.y += (speed - car.speed) * FIXED_DT;
                if (car.at.x - at.x).abs() < 2.0 * CAR.x {
                    least = least.min((at.y - car.at.y).abs() - 2.0 * CAR.y);
                }
            }
            t += FIXED_DT;
        }
        (least, hardest)
    }

    #[test]
    fn it_brakes_in_time_for_a_slower_car_in_its_line_and_follows_it() {
        // A car at half the player's speed, 14 ahead in its line.
        let slow = Body {
            speed: 10.0,
            ..body(0.0, -8.0)
        };
        let (least, hardest) = follow(Vec2::new(0.0, 6.0), &[slow], 4.0);
        assert!(least > 0.0, "it never touches the car: {least}");
        assert!(
            hardest <= RIVAL_TRAFFIC_BRAKE + 0.5,
            "it brakes no harder than it means to: {hardest}"
        );
        // A car in the next lane it passes without braking.
        let beside = Body {
            speed: 10.0,
            ..body(LANE_WIDTH, -8.0)
        };
        let (_, hardest) = follow(Vec2::new(0.0, 6.0), &[beside], 4.0);
        assert!(hardest < 1e-3, "{hardest}");
    }

    #[test]
    fn a_car_cutting_in_nearer_than_it_can_stop_for_it_hits() {
        // Just ahead of it, at a third of the player's speed: it brakes as
        // hard as it can, and still hits it.
        let near = Body {
            speed: 6.0,
            ..body(0.0, 6.0 - 2.0 * CAR.y - COP_ROOM - 0.2)
        };
        let keep = keep(Vec2::new(0.0, 6.0), Vec2::ZERO, CAR, 20.0, &[near]);
        let kept = keep.along(6.0, [0.0, 0.0], 0.0, FIXED_DT);
        assert!(
            (kept.rate - RIVAL_HARDEST_BRAKE * FIXED_DT).abs() < 1e-4,
            "{}",
            kept.rate
        );
        assert!(kept.held, "held back by it");
        let (least, _) = follow(Vec2::new(0.0, 6.0), &[near], 1.0);
        assert!(least < 0.0, "it hits it");
        // But as the player speeds up, it keeps pace without braking.
        let kept = keep.along(6.0, [0.0, 0.0], 0.5, FIXED_DT);
        assert!(kept.rate > 0.5, "{}", kept.rate);
    }

    #[test]
    fn it_keeps_off_a_car_beside_it_and_sets_out_for_no_line_it_could_not_stop_in() {
        let at = Vec2::new(0.0, 6.0);
        // A car alongside, in the next lane right: it goes no nearer it than
        // the room between them.
        let alongside = body(LANE_WIDTH, 6.5);
        let keep_beside = keep(at, Vec2::ZERO, CAR, 20.0, &[alongside]);
        let edge = LANE_WIDTH - 2.0 * CAR.x - COP_ROOM;
        assert!((keep_beside.side[1] - edge).abs() < 1e-5);
        assert_eq!(keep_beside.across(edge + 0.4, 3.0), (edge, 0.0));
        assert_eq!(
            keep_beside.across(-0.5, -3.0),
            (-0.5, -3.0),
            "the other way"
        );
        // A slow car a little way ahead in the next lane: it could not stop
        // short of it there, so it does not set out for that lane...
        let slow = Body {
            speed: 5.0,
            ..body(LANE_WIDTH, 0.0)
        };
        let keep_slow = keep(at, Vec2::ZERO, CAR, 20.0, &[slow]);
        assert_eq!(
            keep_slow.side,
            [f32::NEG_INFINITY, f32::INFINITY],
            "not beside it"
        );
        assert!((keep_slow.reach[1] - edge).abs() < 1e-5);
        let rails = Rails::default();
        assert_eq!(
            clear_line(LANE_WIDTH, at, CAR, 0.0, 20.0, &[slow], rails, &keep_slow),
            0.0,
            "it keeps its own"
        );
        // ...but far ahead, it does.
        let far = Body {
            speed: 5.0,
            ..body(LANE_WIDTH, -60.0)
        };
        let keep_far = keep(at, Vec2::ZERO, CAR, 20.0, &[far]);
        assert_eq!(keep_far.reach, [f32::NEG_INFINITY, f32::INFINITY]);
    }

    #[test]
    fn it_takes_the_line_it_wants_or_the_nearest_clear_for_a_while_ahead() {
        let rails = Rails::default();
        let at = Vec2::new(0.0, -8.0);
        let line = |others: &[Body]| {
            let keep = keep(at, Vec2::ZERO, CAR, 20.0, others);
            clear_line(0.0, at, CAR, 0.0, 20.0, others, rails, &keep)
        };
        assert_eq!(line(&[]), 0.0, "its own, clear");
        // A slow car in its line it would come up on within the look ahead:
        // the nearest lane clear, the left first.
        let closing = 20.0 - 10.0;
        let slow = Body {
            speed: 10.0,
            ..body(
                0.0,
                -8.0 - 2.0 * CAR.y - COP_ROOM - closing * 0.5 * RIVAL_LOOK_SECONDS,
            )
        };
        assert_eq!(line(&[slow]), -LANE_WIDTH);
        // That far ahead, as fast, it keeps on in its own.
        let far = Body {
            speed: 10.0,
            ..body(
                0.0,
                -8.0 - 2.0 * CAR.y - COP_ROOM - closing * 2.0 * RIVAL_LOOK_SECONDS,
            )
        };
        assert_eq!(line(&[far]), 0.0);
        // The left as near, the right it is.
        let left = Body {
            speed: 10.0,
            ..body(-LANE_WIDTH, slow.at.y)
        };
        assert_eq!(line(&[slow, left]), LANE_WIDTH);
        // Every lane as near: whichever it would come up on latest.
        let right = Body {
            speed: 10.0,
            ..body(LANE_WIDTH, slow.at.y - 4.0)
        };
        assert_eq!(line(&[slow, left, right]), LANE_WIDTH);
    }
}
