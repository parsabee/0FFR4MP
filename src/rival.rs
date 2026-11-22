// Copyright (c) 2026 NoSlopWorks. All rights reserved.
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
//! drives as a chasing cop does ([`crate::cops`]): in the player's wake,
//! round the traffic, crashing into any car it cannot get round in view, and
//! into one side of a gap the player threads with it on its tail. But rather
//! than run the player off the road, it brake-checks it, over and over:
//!
//! - **Tail.** It waits on the player's tail, [`RIVAL_WAIT_SECONDS`] at
//!   least, for its moment: an opening ([`opening`]), a lane beside the
//!   player clear from where it is to past where it would cut in, and the
//!   player's own lane clear ahead of it, where it would cut in, for as long
//!   as coming past takes ([`RIVAL_PASS_SECONDS`]), the traffic coming back
//!   at it as the player outruns it. It waits, too, while the player moves
//!   over ([`RIVAL_STEADY`](crate::config::RIVAL_STEADY)), its way past
//!   moving with it.
//! - **Pass.** It comes past the player in that lane ([`passing_line`]).
//!   Should a car be about to come into its way before it is in front of the
//!   player, it drops back and waits again.
//! - **Ahead.** Past the player, it moves into the player's line ahead of it,
//!   a short headway ahead ([`cut_ahead`]), and keeps there, round any car in
//!   its way. Once it has been lined up in front of the player for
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
//! It never gives up. Holding Up does not lose it: only a crash does. The
//! player can make it crash as it would a cop, and taking an exit does too,
//! for it follows the player into the exit's lane and hits the crash cushion
//! at the gore. Either way the player gets a bonus
//! ([`RIVAL_CRASH_POINTS`](crate::config::RIVAL_CRASH_POINTS)).

use stickshift_math::glam::Vec2;

use crate::config::{
    COP_EVERY_JITTER, COP_ROOM, LANE_WIDTH, RIVAL_AGAIN_SECONDS, RIVAL_BRAKE_DOWN,
    RIVAL_BRAKE_HOLD, RIVAL_BRAKE_TO, RIVAL_BRAKE_UP, RIVAL_EVERY, RIVAL_GAP_MIN, RIVAL_HEADWAY,
    RIVAL_OPENING_AHEAD, RIVAL_PASS_SECONDS, RIVAL_SETTLE_SECONDS, RIVAL_WAIT_SECONDS,
};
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
                } else if sight.opening != Some(self.side) && !sight.in_front {
                    // A car is coming into its way: it drops back. Once in
                    // front of the player it carries on.
                    self.go(Move::Tail);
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
/// or over the next `seconds`, as the player, at `speed`, comes up on it.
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
        let beside = (x - other.at.x).abs() < half.x + other.half.x + COP_ROOM;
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
        && clear(
            player_offset,
            rival,
            far_ahead,
            -player.y,
            others,
            speed,
            seconds,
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
    use stickshift_core::FIXED_DT;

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
        // Then a car is in the way: back to the tail, to wait again.
        rage.step(shut, FIXED_DT);
        assert_eq!(rage.now, Move::Tail);
        rage.step(sight(8.0), FIXED_DT);
        assert_eq!(rage.now, Move::Tail, "waits again first");
        // But once in front of the player, it carries on.
        let mut rage = Rage {
            now: Move::Pass,
            ..Rage::new(Side::Left)
        };
        rage.step(
            Sight {
                opening: None,
                ..sight(-4.0)
            },
            FIXED_DT,
        );
        assert_eq!(rage.now, Move::Pass, "carries on");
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
        for _ in 0..200 {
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
}
