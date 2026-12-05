// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **Cops**: police cars that cruise in the traffic and chase the player.
//!
//! This module is the cops' rules, kept free of the world so they can be
//! tested alone; [`crate::game`] spawns the cops, drives them and plays the
//! chase out.
//!
//! # On the road
//!
//! Every police car is a cop: none is ever picked for random traffic. A new
//! one is due every [`COP_EVERY`] seconds on average (`--cop-every`), each gap
//! give or take [`COP_EVERY_JITTER`] of that ([`CopSettings::gap`]). It comes
//! in at the streaming edge as the next traffic car, unless [`COPS_MOST`] are
//! already on the road (`--cops`). Until it sees the player it drives as the
//! rest of the traffic does ([`crate::traffic`]).
//!
//! # Sight
//!
//! A cop sees ahead of it, inside a cone [`COP_SIGHT_HALF_ANGLE_DEG`] either
//! side of straight ahead and [`COP_SIGHT_RANGE`] long from its nose, but no
//! further across than the lanes beside its own ([`COP_SIGHT_LANES`]:
//! [`sees`]). The traffic is slower than the player, so the player comes up
//! behind a cop and passes it. Once any part of the player's car is in front
//! of the cop and in its sight, the cop has seen it, and the chase is on. The
//! cone is measured in the road's frame, as the traffic's places are, so on a
//! curve it bends with the road.
//!
//! A cop keeps to an edge lane, the left or the right ([`crate::traffic`]'s
//! home lane), leaving it only while it is an exit's (a cop never takes an
//! exit). So on a road of two lanes it sees them both, but on a road of three
//! the player can slip past it in the far lane, unseen: once past where it
//! can see, for a bonus ([`COP_SNEAK_POINTS`](crate::config::COP_SNEAK_POINTS)).
//!
//! # The chase
//!
//! A chase ([`Pursuit`]) keeps two counts:
//!
//! - **Closing.** The first cop comes up for the PIT maneuver only when the
//!   moment is right: the player is not holding Up, and it has an opening
//!   ([`opening`]: no traffic in the lane it would come up in, from where it is
//!   to well ahead of the player). Then it comes up over
//!   [`COP_RUN_IN_SECONDS`]; otherwise it backs off, all the way in
//!   [`COP_BACK_OFF_SECONDS`]. There is no deadline, and it never forces it:
//!   when it reaches the player's rear quarter, it runs the player off the
//!   road, and the run ends in a crash.
//! - **Lost.** Each second of Up adds a second; each second without it takes
//!   [`COP_ESCAPE_DRAIN`] away. At [`COP_ESCAPE_SECONDS`] the cops give up.
//!
//! The chasing cops drive perfectly. Each holds a place in a formation around
//! the player ([`formation`]): the first right behind it, the rest in line
//! behind that one. As it closes, the first moves out to the side
//! ([`pit_side`]: the side with an opening) and comes up level with the
//! player's rear quarter, and as it backs off it goes back the way it came.
//! Fully closed, its nose is against the player's car, where its tap spins it
//! out. Each cop eases into its place
//! along the road and across it ([`Follow`]), keeping up with a place that
//! moves without lagging behind it. It drives in the player's wake: its
//! place across the road is measured from where the player drove at its own
//! place along the road, a fraction of a second earlier at the chase's
//! speeds, so it threads the traffic where the player did. It goes round the
//! traffic, never into it ([`plan`]): where a car is in its way it comes up
//! on the other side, or right behind the player, or a lane over, whichever
//! gets it furthest, and it holds back behind any car it cannot get round
//! ([`held_back`]). The traffic in turn never moves into it. Out of the chase
//! camera's view (further back than it shows the road) a cop goes straight
//! for its place: no one sees it slip past the traffic there, and it is
//! always back in time to catch the player.
//!
//! # Losing them
//!
//! The cops give up once the lost count is full, or once the player takes
//! an exit: a cop never follows it off the road. Either way the player gets
//! a bonus ([`COP_ESCAPE_POINTS`](crate::config::COP_ESCAPE_POINTS)). A cop that has given up drives on as
//! traffic and never chases again.
//!
//! # The roof bar
//!
//! A chasing cop's roof bar flashes red, then blue, every
//! [`COP_FLASH_PERIOD`], its white lamp strobing as the colours change
//! ([`flash`]). Its siren wails, louder as it comes up to run the player off
//! the road.

use stickshift_math::glam::Vec2;

use crate::config::{
    COPS_MOST, COP_BACK_OFF_SECONDS, COP_CONVOY_GAP, COP_ESCAPE_DRAIN, COP_ESCAPE_SECONDS,
    COP_EVERY, COP_EVERY_JITTER, COP_FLASH_PERIOD, COP_LOOK_AHEAD, COP_OPENING_AHEAD,
    COP_OPENING_ROOM, COP_PIT_ALONG, COP_PIT_OVERLAP, COP_ROOM, COP_RUN_IN_SECONDS,
    COP_SIGHT_HALF_ANGLE_DEG, COP_SIGHT_LANES, COP_SIGHT_RANGE, COP_STROBE_SECONDS, COP_TRAIL_GAP,
    LANE_WIDTH,
};
use crate::lanes::Rails;
use crate::rng::hash_u64;
use crate::traffic::Body;
use crate::vehicle::Side;

/// Within this of its place, along the road and across it, the first chasing
/// cop is there: all the way up, against the player's car.
const IN_PLACE: f32 = 0.25;

/// How far the first chasing cop has closed below which it is still right
/// behind the player, free to pick its side and its line round the traffic.
pub(crate) const STILL_BEHIND: f32 = 0.15;

/// How many cops there may be and how often they come: the `--cops` and
/// `--cop-every` flags.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CopSettings {
    /// The most cops on the road at once. `0`: none ever comes.
    pub(crate) most: u32,
    /// The seconds between one cop and the next, on average.
    pub(crate) every: f32,
}

impl Default for CopSettings {
    fn default() -> Self {
        Self {
            most: COPS_MOST,
            every: COP_EVERY,
        }
    }
}

impl CopSettings {
    /// The seconds until the next cop is due, drawn from `salt`: [`every`](Self::every),
    /// give or take [`COP_EVERY_JITTER`] of it. The same salt gives the same gap.
    pub(crate) fn gap(&self, salt: u64) -> f32 {
        let unit = (hash_u64(salt ^ 0x00C0_B50F_D0E5) >> 40) as f32 / (1u64 << 24) as f32;
        self.every * (1.0 + COP_EVERY_JITTER * (2.0 * unit - 1.0))
    }
}

/// One of a police car's roof lamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Beacon {
    /// The red lamp.
    Red,
    /// The blue lamp.
    Blue,
    /// The white lamp, which strobes.
    White,
}

/// What a chasing cop's roof bar shows `time` seconds into the chase: red for
/// the first half of each [`COP_FLASH_PERIOD`], blue for the second, and
/// whether the white lamp strobes (for the first [`COP_STROBE_SECONDS`] of
/// each).
pub(crate) fn flash(time: f32) -> (Beacon, bool) {
    let half = COP_FLASH_PERIOD / 2.0;
    let into = time.rem_euclid(COP_FLASH_PERIOD);
    let colour = if into < half {
        Beacon::Red
    } else {
        Beacon::Blue
    };
    (colour, into % half < COP_STROBE_SECONDS)
}

/// Whether a cop `cop_s` along the road and `cop_offset` across it, in the
/// lane whose middle is `cop_lane` across, half `cop_half_length` long, sees
/// the player's car, `player_s` along and `player_offset` across, half
/// `player_half_width` wide: whether any of it is in front of the cop's nose,
/// no further than [`COP_SIGHT_RANGE`], inside its cone of
/// [`COP_SIGHT_HALF_ANGLE_DEG`] either side, and on its lane or the lanes
/// beside it ([`COP_SIGHT_LANES`]).
pub(crate) fn sees(
    cop_s: f64,
    cop_offset: f32,
    cop_lane: f32,
    cop_half_length: f32,
    player_s: f64,
    player_offset: f32,
    player_half_width: f32,
) -> bool {
    let ahead = (player_s - cop_s) as f32 - cop_half_length;
    if ahead <= 0.0 || ahead > COP_SIGHT_RANGE {
        return false;
    }
    let across = (player_offset - cop_offset).abs() - player_half_width;
    let lanes = (player_offset - cop_lane).abs() - player_half_width;
    across <= ahead * COP_SIGHT_HALF_ANGLE_DEG.to_radians().tan()
        && lanes < (COP_SIGHT_LANES + 0.5) * LANE_WIDTH
}

/// Whether the player's car, `player_s` along the road, is past all a cop
/// `cop_s` along it, half `cop_half_length` long, can see: further ahead of its
/// nose than [`COP_SIGHT_RANGE`].
pub(crate) fn past_sight(cop_s: f64, cop_half_length: f32, player_s: f64) -> bool {
    (player_s - cop_s) as f32 - cop_half_length > COP_SIGHT_RANGE
}

/// How a chase step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It goes on.
    Chasing,
    /// The first cop has come all the way up: it has caught the player.
    Caught,
    /// The lost count is full: the cops give up.
    Escaped,
}

/// A chase: how near the cops are to catching the player, and how near it is
/// to losing them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pursuit {
    /// How far the first cop has come up for the PIT: `0` right behind the
    /// player, `1` against its rear quarter.
    pub(crate) closing: f32,
    /// Seconds toward losing the cops, up to [`COP_ESCAPE_SECONDS`]: up while
    /// the player accelerates, down [`COP_ESCAPE_DRAIN`] times as fast while
    /// it does not.
    pub(crate) escape: f32,
    /// Seconds since it began: the roof bars' flash.
    pub(crate) time: f32,
    /// The side the first cop comes up on to run the player off the road.
    pub(crate) side: Side,
}

impl Pursuit {
    /// A chase just begun, the first cop to come up on `side`.
    pub(crate) fn new(side: Side) -> Self {
        Self {
            closing: 0.0,
            escape: 0.0,
            time: 0.0,
            side,
        }
    }

    /// One step of `dt`, `accelerating` (Up held) or not, the first cop with
    /// an `opening` to come up beside the player or not.
    pub(crate) fn step(&mut self, accelerating: bool, opening: bool, dt: f32) -> Outcome {
        self.time += dt;
        if accelerating || !opening {
            self.closing = (self.closing - dt / COP_BACK_OFF_SECONDS).max(0.0);
        } else {
            self.closing = (self.closing + dt / COP_RUN_IN_SECONDS).min(1.0);
        }
        if accelerating {
            self.escape = (self.escape + dt).min(COP_ESCAPE_SECONDS);
        } else {
            self.escape = (self.escape - COP_ESCAPE_DRAIN * dt).max(0.0);
        }
        // A frame's worth of rounding short of the top still counts as there.
        if self.escape >= COP_ESCAPE_SECONDS - 1e-3 {
            Outcome::Escaped
        } else if self.closing >= 1.0 - 1e-4 {
            Outcome::Caught
        } else {
            Outcome::Chasing
        }
    }

    /// How far the first cop has come up: `0` right behind the player, `1`
    /// against its rear quarter.
    pub(crate) fn closing(&self) -> f32 {
        self.closing.clamp(0.0, 1.0)
    }
}

/// `-1` for the left, `1` for the right.
pub(crate) fn sign(side: Side) -> f32 {
    match side {
        Side::Left => -1.0,
        Side::Right => 1.0,
    }
}

/// `0` up to `from`, `1` from `to`, easing between.
fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the chasing cop of `rank` (`0` the first) means to be against the
/// player, `closing` of the way to catching it ([`Pursuit::closing`]), the
/// first coming up on `side`: `X` across the road from the player's car, `Y`
/// how far behind it, centre to centre. The cars are `player` and `cop` in
/// half extents.
///
/// The first starts [`COP_TRAIL_GAP`] right behind. It moves out to its side
/// over the first half of the count, and comes up beside the player's rear
/// over the rest, so it is out to the side before it is alongside. At the top
/// its nose is [`COP_PIT_ALONG`] of the player's half length behind the
/// player's middle, its side [`COP_PIT_OVERLAP`] into the player's: against
/// its rear quarter. The rest keep in line behind, [`COP_CONVOY_GAP`] apart.
pub(crate) fn formation(rank: usize, closing: f32, side: Side, player: Vec2, cop: Vec2) -> Vec2 {
    if rank > 0 {
        return Vec2::new(0.0, COP_TRAIL_GAP + rank as f32 * COP_CONVOY_GAP);
    }
    let out = smoothstep(STILL_BEHIND, 0.55, closing);
    let up = smoothstep(0.35, 1.0, closing);
    let across = player.x + cop.x - COP_PIT_OVERLAP;
    let level = player.y * COP_PIT_ALONG + cop.y;
    Vec2::new(
        sign(side) * across * out,
        COP_TRAIL_GAP + (level - COP_TRAIL_GAP) * up,
    )
}

/// Whether the first chasing cop, `at` against the player (as
/// [`formation`]), is in its place for catching it: against the player's
/// rear quarter on `side`.
pub(crate) fn in_place(at: Vec2, side: Side, player: Vec2, cop: Vec2) -> bool {
    let place = formation(0, 1.0, side, player, cop);
    (at - place).abs().max_element() <= IN_PLACE
}

/// One way a chasing cop moves, along the road or across it: where it is and
/// how fast that changes, easing toward where it means to be.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Follow {
    /// Where it is.
    pub(crate) at: f32,
    /// How fast that is changing, a second.
    pub(crate) rate: f32,
}

impl Follow {
    /// One step of `dt` toward `target`, which is itself moving at
    /// `target_rate`: critically damped at `omega` radians a second, so it
    /// eases in with no overshoot, and matching the target's rate as it goes,
    /// so it keeps up with a moving target rather than trailing it. Its rate
    /// changes by no more than `accel` a second, and stays within `most`.
    pub(crate) fn step(
        &mut self,
        target: f32,
        target_rate: f32,
        omega: f32,
        accel: f32,
        most: f32,
        dt: f32,
    ) {
        let push = omega * omega * (target - self.at) + 2.0 * omega * (target_rate - self.rate);
        self.rate = (self.rate + push.clamp(-accel, accel) * dt).clamp(-most, most);
        self.at += self.rate * dt;
    }
}

/// The other side.
fn other(side: Side) -> Side {
    match side {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}

/// How far a cop of half extents `cop`, now `from` back down the road (as
/// [`Body::at`]), gets driving `x` across the road toward `to` before the
/// first traffic car of `others` in its way: all the way (`from - to`, or
/// none if `to` is not ahead) if nothing is. `None` if `x` is off the road
/// between its `rails`, or a car is on that line beside the cop now, so it
/// cannot move over.
fn free_run(x: f32, cop: Vec2, from: f32, to: f32, others: &[Body], rails: Rails) -> Option<f32> {
    if x < rails.left + cop.x - 1e-4 || x > rails.right - cop.x + 1e-4 {
        return None;
    }
    let mut run = (from - to).max(0.0);
    for other in others {
        if (x - other.at.x).abs() >= cop.x + other.half.x + COP_ROOM {
            continue;
        }
        // How far ahead of the cop the car's back is, bumper to bumper.
        let gap = from - other.at.y - other.half.y - cop.y - COP_ROOM;
        if gap < 0.0 && other.at.y - other.half.y - cop.y - COP_ROOM < from {
            // Beside it now.
            return None;
        }
        if gap >= 0.0 {
            run = run.min(gap);
        }
    }
    Some(run)
}

/// Where the chasing cop of `rank` heads this step, and the side the first
/// comes up on: `X` its line across the road (an offset), `Y` how far behind
/// the player it means to be. It is now `behind` the player, where the player
/// drove `wake` across the road; the cars are `player` and `cop` in half
/// extents, the chase `closing` of the way to catching the player on `side`
/// ([`formation`], measured across from the wake), the traffic `others` (as
/// [`Body::at`]), between the road's `rails`.
///
/// The first goes for its place on its side if the way there is clear. If
/// not, it takes whichever way gets it furthest before a car is in it
/// ([`free_run`]): its place on the other side (which it then comes up on),
/// right behind the player (as close as it comes without touching), or a
/// lane either way of its place. The rest keep in line behind the player, a
/// lane over where a car is in the way ([`clear_line`]). Also returns whether
/// it took its own way (its place, in the wake), rather than one round a car.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan(
    rank: usize,
    closing: f32,
    side: Side,
    wake: f32,
    player: Vec2,
    cop: Vec2,
    behind: f32,
    others: &[Body],
    rails: Rails,
) -> (Vec2, Side, bool) {
    let player_offset = wake;
    if rank > 0 {
        let place = formation(rank, closing, side, player, cop);
        let want = (player_offset + place.x).clamp(
            rails.left + cop.x,
            (rails.right - cop.x).max(rails.left + cop.x),
        );
        let x = clear_line(want, cop, behind, place.y, others, rails);
        return (Vec2::new(x, place.y), side, x == want);
    }
    let mine = formation(0, closing, side, player, cop);
    let theirs = formation(0, closing, other(side), player, cop);
    let tail = mine.y.max(player.y + cop.y + COP_ROOM);
    let mut ways = vec![
        (Vec2::new(player_offset + mine.x, mine.y), side),
        (Vec2::new(player_offset + theirs.x, theirs.y), other(side)),
        (Vec2::new(player_offset, tail), side),
    ];
    for lanes in [-1.0, 1.0, -2.0, 2.0] {
        ways.push((
            Vec2::new(player_offset + mine.x + lanes * LANE_WIDTH, mine.y),
            side,
        ));
    }
    let runs: Vec<Option<f32>> = ways
        .iter()
        .map(|(place, _)| free_run(place.x, cop, behind, place.y, others, rails))
        .collect();
    // Its own way, if nothing is in it.
    if runs[0].is_some_and(|run| run >= (behind - mine.y).max(0.0) - 1e-3) {
        return (ways[0].0, ways[0].1, true);
    }
    // Otherwise the way that gets it furthest, the earlier on a tie.
    let mut best = None;
    for (i, (way, run)) in ways.iter().zip(&runs).enumerate() {
        if let Some(run) = run {
            if best.is_none_or(|(_, _, longest)| *run > longest + 1e-3) {
                best = Some((i, *way, *run));
            }
        }
    }
    let (i, (place, side)) = best.map_or((0, ways[0]), |(i, way, _)| (i, way));
    (place, side, i == 0)
}

/// Whether a car at `at` (half extents `half`) and a traffic car `other` would
/// touch, with [`COP_ROOM`] kept between them: `Y` back down the road, as
/// [`Body::at`].
fn touching(at: Vec2, half: Vec2, other: &Body) -> bool {
    let gap = (at - other.at).abs() - half - other.half;
    gap.x < COP_ROOM && gap.y < COP_ROOM
}

/// Whether a car at `at` (half extents `half`) is touching a traffic car
/// `other`: their bodies overlap. `Y` back down the road, as [`Body::at`].
pub(crate) fn hits(at: Vec2, half: Vec2, other: &Body) -> bool {
    let gap = (at - other.at).abs() - half - other.half;
    gap.x < 0.0 && gap.y < 0.0
}

/// The line across the road a chasing cop of half extents `cop` takes for the
/// one it wants, `want`, through the traffic `others`: `want` itself, or the
/// nearest of a lane's width either way of it (and two), within the road's
/// `rails`, that no traffic car is on between where the cop is (`from` back
/// down the road, as [`Body::at`]) and where it is going (`to`), as far as it
/// looks ahead ([`COP_LOOK_AHEAD`]). `want`, if none is clear.
pub(crate) fn clear_line(
    want: f32,
    cop: Vec2,
    from: f32,
    to: f32,
    others: &[Body],
    rails: Rails,
) -> f32 {
    let needed = (from - to).max(0.0);
    [0.0, -1.0, 1.0, -2.0, 2.0]
        .iter()
        .map(|lanes| want + lanes * LANE_WIDTH)
        .find(|x| {
            free_run(*x, cop, from, to, others, rails)
                .is_some_and(|run| run >= needed.min(COP_LOOK_AHEAD) - 1e-3)
        })
        .unwrap_or(want)
}

/// How far back down the road (as [`Body::at`]) a chasing cop of half extents
/// `cop`, `across` the road, must be to keep clear of the traffic `others`:
/// `behind`, or further back behind any car it would otherwise touch ahead
/// of it or alongside.
pub(crate) fn held_back(behind: f32, across: f32, cop: Vec2, others: &[Body]) -> f32 {
    let mut ahead: Vec<&Body> = others.iter().collect();
    ahead.sort_by(|a, b| a.at.y.total_cmp(&b.at.y));
    let mut at = Vec2::new(across, behind);
    for other in ahead {
        if other.at.y <= at.y && touching(at, cop, other) {
            at.y = other.at.y + other.half.y + cop.y + COP_ROOM;
        }
    }
    at.y
}

/// Whether the first chasing cop, now `behind` the player (as [`Body::at`]),
/// has an opening to come up for the PIT on `side`: its place against the
/// player's rear quarter there is on the road between its `rails`, and no
/// traffic car of `others` is on that line, or within [`COP_OPENING_ROOM`] of
/// it, from where the cop is to [`COP_OPENING_AHEAD`] ahead of the player,
/// which the player would reach while it comes up. The player's car is `player_offset` across the road;
/// the cars are `player` and `cop` in half extents.
pub(crate) fn opening(
    side: Side,
    player_offset: f32,
    player: Vec2,
    cop: Vec2,
    behind: f32,
    others: &[Body],
    rails: Rails,
) -> bool {
    let place = formation(0, 1.0, side, player, cop);
    let x = player_offset + place.x;
    let (near, far) = (-COP_OPENING_AHEAD, behind.max(place.y));
    x >= rails.left + cop.x
        && x <= rails.right - cop.x
        && others.iter().all(|other| {
            let beside = (x - other.at.x).abs() < cop.x + other.half.x + COP_OPENING_ROOM;
            let between = other.at.y + other.half.y + cop.y + COP_ROOM > near
                && other.at.y - other.half.y - cop.y - COP_ROOM < far;
            !(beside && between)
        })
}

/// The side the first chasing cop, now `behind` the player, comes up on to
/// catch it: `current`, unless only the other has an opening ([`opening`]).
/// The player's car is `player_offset` across the road, both cars of half
/// extents `player` and `cop`, between the road's `rails`, among the traffic
/// `others` (as [`Body::at`], back from the player). If neither has, the side
/// with more road.
pub(crate) fn pit_side(
    current: Side,
    player_offset: f32,
    player: Vec2,
    cop: Vec2,
    behind: f32,
    rails: Rails,
    others: &[Body],
) -> Side {
    let room = |side: Side| opening(side, player_offset, player, cop, behind, others, rails);
    match (room(current), room(other(current))) {
        (true, _) => current,
        (false, true) => other(current),
        (false, false) => {
            if rails.right - player_offset >= player_offset - rails.left {
                Side::Right
            } else {
                Side::Left
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn the_gaps_between_cops_spread_around_the_average() {
        let settings = CopSettings::default();
        let gaps: Vec<f32> = (0..2000u64).map(|salt| settings.gap(salt)).collect();
        let (low, high) = (
            COP_EVERY * (1.0 - COP_EVERY_JITTER),
            COP_EVERY * (1.0 + COP_EVERY_JITTER),
        );
        assert!(
            gaps.iter().all(|g| *g >= low && *g <= high),
            "{low}..{high}"
        );
        let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
        assert!((mean - COP_EVERY).abs() < 1.5, "mean gap {mean}");
        assert_eq!(settings.gap(7), settings.gap(7));
    }

    #[test]
    fn a_cop_sees_only_ahead_inside_its_cone_and_range() {
        let seen = |ahead: f32, across: f32| {
            sees(
                100.0,
                0.0,
                0.0,
                1.4,
                100.0 + 1.4 + f64::from(ahead),
                across,
                0.7,
            )
        };
        // Straight ahead, near and far.
        assert!(seen(1.0, 0.0));
        assert!(seen(COP_SIGHT_RANGE - 0.5, 0.0));
        assert!(!seen(COP_SIGHT_RANGE + 0.5, 0.0), "out of range");
        // Behind or alongside: never.
        assert!(!seen(-0.5, 0.0));
        assert!(!seen(-3.0, 0.0));
        // A lane over: not yet just ahead, then once the cone has widened.
        let lane = 3.0;
        let widens = (lane - 0.7) / COP_SIGHT_HALF_ANGLE_DEG.to_radians().tan();
        assert!(!seen(widens - 0.5, lane));
        assert!(seen(widens + 0.5, lane));
        assert!(seen(widens + 0.5, -lane), "either side");
        let range = f64::from(COP_SIGHT_RANGE);
        assert!(past_sight(100.0, 1.4, 101.4 + range + 0.1));
        assert!(!past_sight(100.0, 1.4, 101.4 + range - 0.1));
    }

    #[test]
    fn a_cop_in_an_edge_lane_sees_the_lane_beside_it_but_not_the_far_one() {
        // In the left lane of three: lanes at -3, 0 and 3.
        let seen = |across: f32| sees(100.0, -LANE_WIDTH, -LANE_WIDTH, 1.4, 130.0, across, 0.7);
        assert!(seen(-LANE_WIDTH), "its own lane");
        assert!(seen(0.0), "the lane beside it");
        assert!(!seen(LANE_WIDTH), "the far lane, however far ahead");
        assert!(!seen(LANE_WIDTH - 0.4), "keeping to the far lane");
        // Straying over the far lane's line toward it, it is seen.
        assert!(seen(0.5 * LANE_WIDTH + 0.5));
    }

    #[test]
    fn the_cop_comes_up_only_with_an_opening_and_without_up_and_backs_off_otherwise() {
        let frames = |seconds: f32| (seconds / FIXED_DT).round() as usize;
        // An opening, and no Up: it comes all the way up, and has caught the
        // player.
        let mut chase = Pursuit::new(Side::Left);
        for _ in 0..frames(COP_RUN_IN_SECONDS) - 1 {
            assert_eq!(chase.step(false, true, FIXED_DT), Outcome::Chasing);
        }
        assert_eq!(chase.step(false, true, FIXED_DT), Outcome::Caught);

        // Up held, or no opening: never, however long.
        for (up, opening) in [(true, true), (false, false), (true, false)] {
            let mut chase = Pursuit::new(Side::Left);
            for _ in 0..frames(8.0) {
                let outcome = chase.step(up, opening, FIXED_DT);
                assert_ne!(outcome, Outcome::Caught, "up {up}, opening {opening}");
                if outcome == Outcome::Escaped {
                    break;
                }
            }
            assert_eq!(chase.closing(), 0.0);
        }

        // Half way up, then Up: it backs off, all the way in its time.
        let mut chase = Pursuit::new(Side::Left);
        for _ in 0..frames(COP_RUN_IN_SECONDS / 2.0) {
            chase.step(false, true, FIXED_DT);
        }
        assert!((chase.closing() - 0.5).abs() < 0.02, "{}", chase.closing());
        for _ in 0..frames(COP_BACK_OFF_SECONDS / 4.0) {
            chase.step(true, true, FIXED_DT);
        }
        assert!((chase.closing() - 0.25).abs() < 0.02, "{}", chase.closing());
        // And the opening closing does the same.
        for _ in 0..frames(COP_BACK_OFF_SECONDS / 4.0) {
            chase.step(false, false, FIXED_DT);
        }
        assert!(chase.closing() < 0.02, "{}", chase.closing());
    }

    #[test]
    fn the_cop_has_an_opening_where_no_car_is_in_the_lane_it_would_come_up_in() {
        let rails = Rails {
            left: -5.0,
            right: 5.0,
        };
        let open = |side, others: &[Body]| opening(side, 0.0, CAR, CAR, 6.5, others, rails);
        assert!(open(Side::Left, &[]) && open(Side::Right, &[]));
        // In the lane it would come up in on the left: a car alongside the
        // player, one ahead that the player would reach as it comes up, one
        // between the cop and the player.
        let x = -LANE_WIDTH;
        for y in [0.0, -18.0, 4.0] {
            let car = [body(x, y)];
            assert!(!open(Side::Left, &car), "a car {y} back");
            assert!(open(Side::Right, &car), "the other side is open");
        }
        // Further ahead than that, or behind the cop: no matter.
        assert!(open(Side::Left, &[body(x, -40.0)]));
        assert!(open(Side::Left, &[body(x, 15.0)]));
        // Against a rail: no room on that side.
        let tight = |side| opening(side, 4.0, CAR, CAR, 6.5, &[], rails);
        assert!(!tight(Side::Right) && tight(Side::Left));
    }

    #[test]
    fn ten_seconds_of_up_loses_them_and_letting_go_drains_it_twice_as_fast() {
        let frames = |seconds: f32| (seconds / FIXED_DT).round() as usize;
        let mut chase = Pursuit::new(Side::Right);
        for _ in 0..frames(8.0) {
            chase.step(true, true, FIXED_DT);
        }
        for _ in 0..frames(1.0) {
            chase.step(false, true, FIXED_DT);
        }
        assert!(
            (chase.escape - 6.0).abs() < 0.02,
            "8 - 1 x 2 = {}",
            chase.escape
        );
        // Four more seconds of Up, and they give up.
        for _ in 0..frames(4.0) - 1 {
            assert_eq!(chase.step(true, true, FIXED_DT), Outcome::Chasing);
        }
        assert_eq!(chase.step(true, true, FIXED_DT), Outcome::Escaped);

        // Ten straight seconds from the start.
        let mut chase = Pursuit::new(Side::Right);
        for _ in 0..frames(COP_ESCAPE_SECONDS) - 1 {
            assert_eq!(chase.step(true, true, FIXED_DT), Outcome::Chasing);
        }
        assert_eq!(chase.step(true, true, FIXED_DT), Outcome::Escaped);
    }

    #[test]
    fn the_first_cop_moves_out_to_its_side_before_it_comes_up_level() {
        for side in [Side::Left, Side::Right] {
            let start = formation(0, 0.0, side, CAR, CAR);
            assert_eq!(start, Vec2::new(0.0, COP_TRAIL_GAP));
            let mut steps = (0..=100).map(|i| formation(0, i as f32 / 100.0, side, CAR, CAR));
            let (mut last, mut overlapped) = (start, false);
            for at in steps.by_ref() {
                // Out toward its side, and up, never back.
                assert!(at.x * sign(side) >= last.x * sign(side) - 1e-5);
                assert!(at.y <= last.y + 1e-5);
                // It only reaches the player's car once fully out beside it.
                let touching = at.x.abs() < 2.0 * CAR.x && at.y < 2.0 * CAR.y;
                if touching {
                    assert!(at.x.abs() >= 2.0 * CAR.x - COP_PIT_OVERLAP - 1e-4, "{at}");
                    overlapped = true;
                }
                last = at;
            }
            assert!(overlapped, "at the top it is against the player's car");
            // Against the rear quarter: its nose behind the player's middle,
            // ahead of its back.
            let nose = last.y - CAR.y;
            assert!(nose > 0.0 && nose < CAR.y, "{last}");
            assert!(in_place(last, side, CAR, CAR));
        }
        // The others keep in line behind.
        assert_eq!(formation(2, 1.0, Side::Left, CAR, CAR).x, 0.0);
        assert!(formation(1, 1.0, Side::Left, CAR, CAR).y > COP_TRAIL_GAP);
    }

    #[test]
    fn following_eases_in_without_overshoot_and_keeps_up_with_a_moving_place() {
        let mut follow = Follow {
            at: 20.0,
            rate: 0.0,
        };
        let mut lowest = f32::INFINITY;
        for _ in 0..240 {
            follow.step(5.0, 0.0, 3.0, 100.0, 100.0, FIXED_DT);
            lowest = lowest.min(follow.at);
        }
        assert!((follow.at - 5.0).abs() < 0.05, "{}", follow.at);
        assert!(lowest > 5.0 - 0.05, "no overshoot: {lowest}");

        // A place moving at 4 a second: caught up to, not trailed. (It aims
        // for where the place is by the end of its step, so it can be up to a
        // step's travel ahead of it.)
        let mut follow = Follow {
            at: -3.0,
            rate: 0.0,
        };
        let mut place = 0.0;
        for _ in 0..240 {
            place += 4.0 * FIXED_DT;
            follow.step(place, 4.0, 3.0, 100.0, 100.0, FIXED_DT);
        }
        assert!(
            (follow.at - place).abs() <= 4.0 * FIXED_DT + 1e-3,
            "{} vs {place}",
            follow.at
        );
        assert!(
            (follow.rate - 4.0).abs() < 0.01,
            "at its pace: {}",
            follow.rate
        );

        // Its speeding up is held to its limit.
        let mut follow = Follow::default();
        follow.step(100.0, 0.0, 10.0, 24.0, 100.0, FIXED_DT);
        assert!((follow.rate - 24.0 * FIXED_DT).abs() < 1e-5);
    }

    #[test]
    fn a_cop_goes_round_traffic_in_its_way_and_holds_back_behind_what_it_cannot() {
        let rails = Rails {
            left: -5.0,
            right: 5.0,
        };
        // A car between the cop (12 back) and its place (6 back), in its line.
        let blocker = [body(0.0, 9.0)];
        let line = clear_line(0.0, CAR, 12.0, 6.0, &blocker, rails);
        assert!(
            (line.abs() - LANE_WIDTH).abs() < 1e-5,
            "a lane over: {line}"
        );
        // Nothing in the way: its own line.
        assert_eq!(
            clear_line(0.0, CAR, 12.0, 6.0, &[body(0.0, 30.0)], rails),
            0.0
        );
        // Hemmed in on every lane: its own line.
        let wall: Vec<Body> = [-6.0, -3.0, 0.0, 3.0, 6.0]
            .iter()
            .map(|x| body(*x, 9.0))
            .collect();
        assert_eq!(clear_line(0.0, CAR, 12.0, 6.0, &wall, rails), 0.0);

        // Held back behind the car it would touch, with room.
        let back = held_back(9.5, 0.0, CAR, &blocker);
        assert!(
            (back - (9.0 + 2.0 * CAR.y + COP_ROOM)).abs() < 1e-5,
            "{back}"
        );
        // A car a lane over, or behind the cop, holds it back not at all.
        assert_eq!(held_back(9.5, 0.0, CAR, &[body(3.0, 9.0)]), 9.5);
        assert_eq!(held_back(6.0, 0.0, CAR, &[body(0.0, 15.0)]), 6.0);
    }

    #[test]
    fn the_cop_comes_up_on_a_side_with_room() {
        let rails = Rails {
            left: -5.0,
            right: 5.0,
        };
        // In the middle of the road, either side does: it keeps its own.
        assert_eq!(
            pit_side(Side::Left, 0.0, CAR, CAR, 6.5, rails, &[]),
            Side::Left
        );
        assert_eq!(
            pit_side(Side::Right, 0.0, CAR, CAR, 6.5, rails, &[]),
            Side::Right
        );
        // Against the left rail, the right.
        assert_eq!(
            pit_side(Side::Left, -4.2, CAR, CAR, 6.5, rails, &[]),
            Side::Right
        );
        // A car where it would come up on the left: the right.
        let place = formation(0, 1.0, Side::Left, CAR, CAR);
        let beside = [body(place.x, place.y)];
        assert_eq!(
            pit_side(Side::Left, 0.0, CAR, CAR, 6.5, rails, &beside),
            Side::Right
        );
    }

    #[test]
    fn the_roof_bar_flashes_red_then_blue_and_strobes_white_as_they_change() {
        let half = COP_FLASH_PERIOD / 2.0;
        assert_eq!(flash(0.0), (Beacon::Red, true));
        assert_eq!(flash(COP_STROBE_SECONDS + 0.01).0, Beacon::Red);
        assert!(!flash(COP_STROBE_SECONDS + 0.01).1);
        assert_eq!(flash(half + 0.001), (Beacon::Blue, true));
        assert_eq!(
            flash(half + COP_STROBE_SECONDS + 0.01),
            (Beacon::Blue, false)
        );
        assert_eq!(flash(COP_FLASH_PERIOD * 7.0 + 0.01).0, Beacon::Red);
    }
}
