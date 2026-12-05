// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The time of day: the six looks the day moves through, and the clock that
//! picks between them.
//!
//! The engine has no idea what time it is. It takes a [`SunSky`] each frame (an
//! elevation/azimuth pair, colours, intensities); what hour that is, and how the
//! day moves, is this module's policy, with every number in [`crate::config`].
//!
//! # The cycle
//!
//! The day is six [`Phase`]s: dawn, morning, noon, afternoon, dusk and night. The
//! clock holds each phase's [`Look`] for [`DAY_PHASE_HOLD_SECONDS`], then blends
//! it into the next phase's over [`DAY_PHASE_BLEND_SECONDS`], so a full day takes
//! [`DAY_CYCLE_SECONDS`]. A session opens on [`START_PHASE`].
//!
//! Time is counted in **driving** time only: the game advances the clock from
//! the `Playing` branch of `update`, so it stands still on the title and
//! game-over screens and carries on across a crash and a replay. Runs are short,
//! so this is how a session gets past its first phase at all: successive runs
//! move through the whole day.
//!
//! # The sun keeps moving
//!
//! Colours, the sky and the night lights hold and blend as above, but the sun
//! does not wait for a blend to move. Each look's angles are where the sun stands
//! as its phase begins, and through the whole phase, hold and blend alike, it
//! travels at a steady pace toward where the next phase begins. Crossing from
//! one look's angles to the next in the blend alone would swing it 50° to 66° in
//! 20 seconds, and every shadow with it, like a time-lapse; spread over the
//! phase it never moves faster than about a degree a second.
//!
//! # Sun and moon
//!
//! The engine has one sun. At night the moon stands in its slot: dimmer, cooler
//! and higher. Dusk and night hold their bodies still, since the next look is lit
//! by the other one, and a blend between a sun look and the moon's does not swing
//! the light across the sky: it fades the outgoing body to nothing at the blend's
//! midpoint, switches direction there, where nothing is lit by it, and fades the
//! incoming body up. That is what the minutes after sunset and before sunrise
//! look like anyway. The light's *colour* moves straight across the whole blend
//! instead of switching with the direction, because the renderer tints the sky
//! fill with it, and the fill is never dark.
//!
//! # Determinism
//!
//! The clock advances only by the fixed `dt` `update` is given, never by wall
//! time, so the same inputs give the same sky, frame for frame, on any machine.

use stickshift_render_api::SunSky;

use crate::config::{
    AFTERNOON, DAWN, DAY_CYCLE_SECONDS, DAY_PHASE_BLEND_SECONDS, DAY_PHASE_HOLD_SECONDS,
    DAY_PHASE_SECONDS, DUSK, MORNING, NIGHT, NOON, START_PHASE,
};

/// One of the six times of day the cycle moves through, in order.
///
/// The names are also the values of the `--time-of-day` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Phase {
    /// The sun just up in the east.
    Dawn,
    /// Mid-morning, the sun climbing in the east-southeast.
    Morning,
    /// Midday, the sun high in the south.
    Noon,
    /// About 4pm, the sun in the west: the demo's original look.
    Afternoon,
    /// The sun setting in the west-northwest.
    Dusk,
    /// The moon up, the night lights on.
    Night,
}

impl Phase {
    /// Every phase, in the order the day moves through them.
    pub(crate) const ALL: [Phase; 6] = [
        Phase::Dawn,
        Phase::Morning,
        Phase::Noon,
        Phase::Afternoon,
        Phase::Dusk,
        Phase::Night,
    ];

    /// This phase's position in [`ALL`](Self::ALL).
    fn index(self) -> usize {
        self as usize
    }

    /// The phase that follows this one; night is followed by dawn.
    pub(crate) fn next(self) -> Phase {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    /// The look the clock holds during this phase.
    pub(crate) fn look(self) -> Look {
        match self {
            Phase::Dawn => DAWN,
            Phase::Morning => MORNING,
            Phase::Noon => NOON,
            Phase::Afternoon => AFTERNOON,
            Phase::Dusk => DUSK,
            Phase::Night => NIGHT,
        }
    }

    /// Seconds into the cycle at which this phase's hold begins.
    pub(crate) fn start_seconds(self) -> f32 {
        self.index() as f32 * DAY_PHASE_SECONDS
    }
}

/// Which body stands in the engine's one sun slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Body {
    /// The sun.
    Sun,
    /// The moon, standing in for the sun at night.
    Moon,
}

/// Everything the time of day decides about a frame: the sun (or moon) and sky
/// pushed to the engine, and how far the night lights are on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look {
    /// The sun (or, at night, the moon in its slot) and the sky behind it.
    pub(crate) sky: SunSky,
    /// Which body [`sky`](Self::sky) describes.
    pub(crate) body: Body,
    /// How far the night lights are on: `0` in daylight, `1` at night. Scales
    /// every glow and light in [`crate::config`]'s night-lights section.
    pub(crate) night: f32,
}

impl Look {
    /// The look `t` of the way (`0..=1`) from `from` to `to`.
    ///
    /// Colours, the sky fill and the night level move straight across. Between
    /// two looks lit by the same body, its angles and intensity move straight
    /// across too, which carries the sun along its arc (the config lists the
    /// sun's looks with increasing azimuths, so this never wraps). Between a sun
    /// look and a moon look, the outgoing body fades to nothing over the first
    /// half and the incoming one fades up over the second, so the light switches
    /// direction only while it is dark. The light's colour moves straight across
    /// either way: the renderer tints the sky fill with it, so a colour that
    /// switched at the midpoint would flip the whole scene's ambient light in one
    /// frame.
    pub(crate) fn blend(from: &Look, to: &Look, t: f32) -> Look {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let lerp3 =
            |a: [f32; 3], b: [f32; 3]| [lerp(a[0], b[0]), lerp(a[1], b[1]), lerp(a[2], b[2])];
        let (a, b) = (&from.sky, &to.sky);

        let (elevation, azimuth, intensity, body) = if from.body == to.body {
            (
                lerp(a.sun_elevation_deg, b.sun_elevation_deg),
                lerp(a.sun_azimuth_deg, b.sun_azimuth_deg),
                lerp(a.sun_intensity, b.sun_intensity),
                from.body,
            )
        } else if t < 0.5 {
            (
                a.sun_elevation_deg,
                a.sun_azimuth_deg,
                a.sun_intensity * (1.0 - 2.0 * t),
                from.body,
            )
        } else {
            (
                b.sun_elevation_deg,
                b.sun_azimuth_deg,
                b.sun_intensity * (2.0 * t - 1.0),
                to.body,
            )
        };

        Look {
            sky: SunSky {
                sun_elevation_deg: elevation,
                sun_azimuth_deg: azimuth,
                sun_color: lerp3(a.sun_color, b.sun_color),
                sun_intensity: intensity,
                sky_fill: lerp(a.sky_fill, b.sky_fill),
                sky_zenith_color: lerp3(a.sky_zenith_color, b.sky_zenith_color),
                sky_horizon_color: lerp3(a.sky_horizon_color, b.sky_horizon_color),
            },
            body,
            night: lerp(from.night, to.night),
        }
    }
}

/// Where `seconds` into the cycle falls: the phase it is in, and how far that
/// phase has blended toward the next (`0` throughout its hold, rising to `1` at
/// the end of its blend). Wraps, so any number of seconds is a valid time.
pub(crate) fn phase_at(seconds: f32) -> (Phase, f32) {
    let s = seconds.rem_euclid(DAY_CYCLE_SECONDS);
    let index = ((s / DAY_PHASE_SECONDS) as usize).min(Phase::ALL.len() - 1);
    let into = s - index as f32 * DAY_PHASE_SECONDS;
    let blend = ((into - DAY_PHASE_HOLD_SECONDS) / DAY_PHASE_BLEND_SECONDS).clamp(0.0, 1.0);
    (Phase::ALL[index], blend)
}

/// The look at `seconds` into the cycle: a phase's own colours, sky and night
/// level during its hold and an eased blend toward the next phase's during its
/// blend, with the sun on its steady path ([`sun_path`]).
pub(crate) fn look_at(seconds: f32) -> Look {
    let (phase, blend) = phase_at(seconds);
    let mut look = if blend <= 0.0 {
        phase.look()
    } else {
        // Ease in and out, so a blend starts and ends without a visible kink.
        let eased = blend * blend * (3.0 - 2.0 * blend);
        Look::blend(&phase.look(), &phase.next().look(), eased)
    };
    if let Some((elevation, azimuth)) = sun_path(seconds) {
        look.sky.sun_elevation_deg = elevation;
        look.sky.sun_azimuth_deg = azimuth;
    }
    look
}

/// Where the sun stands at `seconds` into the cycle, as `(elevation, azimuth)`
/// in degrees, when it is crossing from one sun look to the next: from where this
/// phase begins to where the next one begins, over the whole phase, along the
/// great circle between them at a constant angular speed. (Moving the two angles
/// straight across instead would speed the sun up as it sinks, because a degree
/// of azimuth is a longer way round near the horizon.) `None` during dusk and
/// night, whose next look is lit by the other body, so the blend between them
/// places the light (see [`Look::blend`]).
pub(crate) fn sun_path(seconds: f32) -> Option<(f32, f32)> {
    let (phase, _) = phase_at(seconds);
    let (from, to) = (phase.look(), phase.next().look());
    if from.body != to.body {
        return None;
    }
    let progress = ((seconds.rem_euclid(DAY_CYCLE_SECONDS) - phase.start_seconds())
        / DAY_PHASE_SECONDS)
        .clamp(0.0, 1.0);
    if progress <= 0.0 {
        // Exactly the look's own angles as its phase opens, not a round trip
        // through a vector.
        return Some((from.sky.sun_elevation_deg, from.sky.sun_azimuth_deg));
    }

    // Spherical interpolation between the two directions toward the sun.
    let (a, b) = (from.sky.toward_sun(), to.sky.toward_sun());
    let arc = a.cross(b).length().atan2(a.dot(b));
    let toward = if arc < 1e-6 {
        a
    } else {
        (a * ((1.0 - progress) * arc).sin() + b * (progress * arc).sin()) / arc.sin()
    };

    // Back to the seam's angles: `toward_sun` is
    // `(sin az · cos el, sin el, -cos az · cos el)`.
    let elevation = toward.y.clamp(-1.0, 1.0).asin().to_degrees();
    let azimuth = toward.x.atan2(-toward.z).to_degrees().rem_euclid(360.0);
    Some((elevation, azimuth))
}

/// Whether the day moves, or stands still at one phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimeOfDay {
    /// Move through the day, starting at
    /// [`START_PHASE`].
    Cycle,
    /// Hold one phase's look for the whole session.
    Fixed(Phase),
}

/// The session's clock: seconds into the day cycle, advanced by driving time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DayClock {
    /// Seconds into the cycle, always in `0..DAY_CYCLE_SECONDS`.
    seconds: f32,
    /// Whether [`advance`](Self::advance) moves the clock.
    mode: TimeOfDay,
}

impl DayClock {
    /// A clock at the start of [`START_PHASE`] for a
    /// cycling day, or at the start of the fixed phase.
    pub(crate) fn new(mode: TimeOfDay) -> Self {
        let phase = match mode {
            TimeOfDay::Cycle => START_PHASE,
            TimeOfDay::Fixed(phase) => phase,
        };
        Self {
            seconds: phase.start_seconds(),
            mode,
        }
    }

    /// Move the clock on by `dt` seconds of driving. A fixed time of day stays
    /// where it is.
    pub(crate) fn advance(&mut self, dt: f32) {
        if self.mode == TimeOfDay::Cycle {
            self.seconds = (self.seconds + dt).rem_euclid(DAY_CYCLE_SECONDS);
        }
    }

    /// Seconds into the cycle.
    pub(crate) fn seconds(&self) -> f32 {
        self.seconds
    }

    /// Whether the day cycles, or holds one phase.
    pub(crate) fn time_of_day(&self) -> TimeOfDay {
        self.mode
    }

    /// The look for the clock's current time.
    pub(crate) fn look(&self) -> Look {
        look_at(self.seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stickshift_math::glam::Vec3;

    /// How far apart two looks are: the largest change in any term the renderer
    /// lights a frame with. The sun counts as its light vector and its colour
    /// times its intensity, so a body switching direction while unlit counts as no
    /// change. The sky fill counts as the renderer applies it, tinted by the sun's
    /// colour, so the sun's colour switching while unlit *does* count: the fill
    /// is never dark.
    fn distance(a: &Look, b: &Look) -> f32 {
        let light = |l: &Look| l.sky.direction() * l.sky.sun_intensity;
        let radiance = |l: &Look| Vec3::from(l.sky.sun_color) * l.sky.sun_intensity;
        let ambient = |l: &Look| Vec3::from(l.sky.sun_color) * l.sky.sky_fill;
        let colour = |x: [f32; 3], y: [f32; 3]| (Vec3::from(x) - Vec3::from(y)).length();
        [
            (light(a) - light(b)).length(),
            (radiance(a) - radiance(b)).length(),
            (ambient(a) - ambient(b)).length(),
            colour(a.sky.sky_zenith_color, b.sky.sky_zenith_color),
            colour(a.sky.sky_horizon_color, b.sky.sky_horizon_color),
            (a.night - b.night).abs(),
        ]
        .into_iter()
        .fold(0.0, f32::max)
    }

    #[test]
    fn a_day_is_six_phases_of_a_minute_and_a_blend_over_eight_minutes() {
        assert_eq!(Phase::ALL.len(), 6);
        assert_eq!(DAY_PHASE_HOLD_SECONDS, 60.0);
        assert_eq!(DAY_PHASE_BLEND_SECONDS, 20.0);
        assert_eq!(DAY_CYCLE_SECONDS, 8.0 * 60.0);

        for phase in Phase::ALL {
            let start = phase.start_seconds();
            assert_eq!(phase_at(start), (phase, 0.0), "{phase:?} starts its hold");
            assert_eq!(
                phase_at(start + DAY_PHASE_HOLD_SECONDS - 0.01),
                (phase, 0.0),
                "{phase:?} holds for a minute"
            );
            let (mid, blend) = phase_at(start + DAY_PHASE_HOLD_SECONDS + 10.0);
            assert_eq!(mid, phase, "the blend belongs to the phase it leaves");
            assert!(
                (blend - 0.5).abs() < 1e-4,
                "halfway through the blend: {blend}"
            );
            assert_eq!(
                phase_at(start + DAY_PHASE_SECONDS).0,
                phase.next(),
                "then the next phase begins"
            );
        }
        assert_eq!(
            phase_at(DAY_CYCLE_SECONDS),
            (Phase::Dawn, 0.0),
            "the day wraps"
        );
        assert_eq!(Phase::Night.next(), Phase::Dawn);
    }

    #[test]
    fn each_phase_opens_on_its_look_and_holds_its_colours() {
        for phase in Phase::ALL {
            let start = phase.start_seconds();
            assert_eq!(look_at(start), phase.look(), "{phase:?} opens on its look");
            // Through the hold, everything but the sun's position is the phase's.
            for into in [30.0, DAY_PHASE_HOLD_SECONDS - 0.01] {
                let held = look_at(start + into);
                let mut expected = phase.look();
                expected.sky.sun_elevation_deg = held.sky.sun_elevation_deg;
                expected.sky.sun_azimuth_deg = held.sky.sun_azimuth_deg;
                assert_eq!(held, expected, "{phase:?} holds its colours");
            }
        }
        // Dusk and night hold their bodies still too: the other body lights the
        // look after theirs.
        for phase in [Phase::Dusk, Phase::Night] {
            let late = phase.start_seconds() + DAY_PHASE_HOLD_SECONDS - 0.01;
            assert_eq!(look_at(late), phase.look());
        }
    }

    #[test]
    fn the_sun_crosses_the_sky_steadily_and_never_faster_than_a_degree_a_second() {
        // Per 60 Hz step, the angle the light turns through while it lights the
        // scene. (In the hand-over between sun and moon the direction switches,
        // but only while neither is lit, which the threshold leaves out.)
        let dt = stickshift_core::FIXED_DT;
        let steps = (DAY_CYCLE_SECONDS / dt).round() as u32;
        let mut fastest = (0.0f32, 0.0f32);
        for step in 0..steps {
            let t = step as f32 * dt;
            let (a, b) = (look_at(t).sky, look_at(t + dt).sky);
            if a.sun_intensity.min(b.sun_intensity) < 0.05 {
                continue;
            }
            // `atan2(|a×b|, a·b)` rather than `acos(a·b)`: a step's turn is a
            // hundredth of a degree, where `acos` near 1 is too coarse to measure.
            let (da, db) = (a.direction(), b.direction());
            let turn = da.cross(db).length().atan2(da.dot(db)).to_degrees() / dt;
            if turn > fastest.0 {
                fastest = (turn, t);
            }
        }
        assert!(
            fastest.0 < 1.0,
            "the sun turned {:.2}°/s at {:.1} s into the day",
            fastest.0,
            fastest.1
        );

        // And it reaches each sun look's angles just as that look's phase opens.
        for phase in [Phase::Morning, Phase::Noon, Phase::Afternoon, Phase::Dusk] {
            let arrive = phase.start_seconds();
            let (elevation, azimuth) = sun_path(arrive - 1e-3).expect("crossing");
            assert!((elevation - phase.look().sky.sun_elevation_deg).abs() < 0.01);
            assert!((azimuth - phase.look().sky.sun_azimuth_deg).abs() < 0.01);
        }
    }

    #[test]
    fn a_session_opens_on_the_afternoon_and_moves_only_with_driving_time() {
        let mut clock = DayClock::new(TimeOfDay::Cycle);
        assert_eq!(clock.look(), AFTERNOON);
        assert_eq!(clock.seconds(), Phase::Afternoon.start_seconds());

        // Two minutes of driving: past the afternoon hold and its blend, into dusk.
        for _ in 0..120 * 60 {
            clock.advance(stickshift_core::FIXED_DT);
        }
        assert_eq!(phase_at(clock.seconds()).0, Phase::Dusk);
    }

    #[test]
    fn a_fixed_time_of_day_never_moves() {
        let mut clock = DayClock::new(TimeOfDay::Fixed(Phase::Night));
        for _ in 0..10_000 {
            clock.advance(stickshift_core::FIXED_DT);
        }
        assert_eq!(clock.look(), NIGHT);
    }

    #[test]
    fn the_look_never_jumps_from_one_step_to_the_next() {
        // Walk a whole day at the fixed timestep. Across holds nothing changes;
        // across a blend the eased change per 60 Hz step is a few thousandths. A
        // seam (a blend that snapped, or a light switching direction while lit)
        // would show as a change of a tenth or more.
        let dt = stickshift_core::FIXED_DT;
        let steps = (DAY_CYCLE_SECONDS / dt).round() as u32;
        let mut worst = (0.0f32, 0.0f32);
        for step in 0..steps {
            let t = step as f32 * dt;
            let change = distance(&look_at(t), &look_at(t + dt));
            if change > worst.0 {
                worst = (change, t);
            }
        }
        assert!(
            worst.0 < 0.01,
            "the look jumped by {} at {} s into the day",
            worst.0,
            worst.1
        );
    }

    #[test]
    fn the_sun_hands_over_to_the_moon_in_the_dark() {
        // Halfway through dusk's blend into night (and night's into dawn) neither
        // body lights anything: that is where the light changes direction.
        for (from, to) in [(Phase::Dusk, Phase::Night), (Phase::Night, Phase::Dawn)] {
            let midpoint =
                from.start_seconds() + DAY_PHASE_HOLD_SECONDS + DAY_PHASE_BLEND_SECONDS / 2.0;
            let look = look_at(midpoint);
            assert!(
                look.sky.sun_intensity < 1e-3,
                "{from:?} → {to:?} is lit at its midpoint: {}",
                look.sky.sun_intensity
            );
        }
        assert_eq!(NIGHT.body, Body::Moon);
        assert!(Phase::ALL
            .iter()
            .filter(|p| **p != Phase::Night)
            .all(|p| p.look().body == Body::Sun));
    }

    #[test]
    fn the_sun_rises_in_the_east_peaks_in_the_south_and_sets_in_the_west() {
        let suns = [
            Phase::Dawn,
            Phase::Morning,
            Phase::Noon,
            Phase::Afternoon,
            Phase::Dusk,
        ]
        .map(|p| p.look().sky);
        // Along the arc, so a blend between neighbours never wraps through north.
        for pair in suns.windows(2) {
            assert!(pair[0].sun_azimuth_deg < pair[1].sun_azimuth_deg);
        }
        assert!(suns[0].sun_azimuth_deg < 90.0, "dawn is east-northeast");
        assert!(suns[4].sun_azimuth_deg > 270.0, "dusk is west-northwest");
        assert_eq!(suns[2].sun_azimuth_deg, 180.0, "noon is due south");
        let highest = suns
            .iter()
            .max_by(|a, b| a.sun_elevation_deg.total_cmp(&b.sun_elevation_deg))
            .expect("five suns");
        assert_eq!(*highest, NOON.sky, "the sun is highest at noon");
        for (phase, sun) in [(Phase::Dawn, suns[0]), (Phase::Dusk, suns[4])] {
            assert!(
                sun.sun_elevation_deg > 0.0 && sun.sun_elevation_deg < 10.0,
                "{phase:?}: the sun is just above the horizon"
            );
        }
    }

    #[test]
    fn the_night_lights_are_off_by_day_and_full_at_night() {
        for phase in [Phase::Dawn, Phase::Morning, Phase::Noon, Phase::Afternoon] {
            assert_eq!(phase.look().night, 0.0, "{phase:?} is daylight");
        }
        assert_eq!(NIGHT.night, 1.0);
        let dusk = DUSK.night;
        assert!(dusk > 0.0 && dusk < 1.0, "dusk is twilight: {dusk}");

        // The lights go out in the blend from night into dawn, steadily, and are
        // out by the time dawn holds.
        let night_starts =
            Phase::ALL.iter().position(|p| *p == Phase::Night).unwrap() as f32 * DAY_PHASE_SECONDS;
        let blend_starts = night_starts + DAY_PHASE_HOLD_SECONDS;
        let levels: Vec<f32> = (0..=100)
            .map(|i| look_at(blend_starts + DAY_PHASE_BLEND_SECONDS * i as f32 / 100.0).night)
            .collect();
        assert_eq!(levels[0], 1.0, "full until night's blend begins");
        assert_eq!(levels[100], 0.0, "out as dawn begins");
        assert!(
            levels
                .windows(2)
                .all(|w| w[1] <= w[0] && w[0] - w[1] < 0.05),
            "the lights go out gradually: {levels:?}"
        );
        // The moon is dimmer than any sun, and its sky darker than any day's.
        for phase in Phase::ALL.iter().filter(|p| **p != Phase::Night) {
            let day = phase.look().sky;
            assert!(NIGHT.sky.sun_intensity < day.sun_intensity);
            assert!(NIGHT.sky.sky_fill < day.sky_fill);
        }
    }

    #[test]
    fn the_days_light_is_warm_and_dawn_and_dusk_are_warmer() {
        // How warm a sun is: how much less blue than red it is.
        let warmth = |look: &Look| 1.0 - look.sky.sun_color[2] / look.sky.sun_color[0];
        let day = [MORNING, NOON, AFTERNOON];
        for look in &day {
            assert!(warmth(look) > 0.2, "{:?} is warm", look.sky.sun_color);
            assert!(
                warmth(look) < warmth(&DAWN) && warmth(look) < warmth(&DUSK),
                "{:?} is less warm than dawn and dusk",
                look.sky.sun_color
            );
            // Its haze warm too: the horizon no bluer than it is red.
            let [r, _, b] = look.sky.sky_horizon_color;
            assert!(b < r, "{:?}'s haze is warm", look.sky.sun_color);
        }
        // Warmest late in the day, on its way to dusk; least at noon.
        assert!(warmth(&NOON) < warmth(&MORNING) && warmth(&MORNING) < warmth(&AFTERNOON));
    }

    #[test]
    fn every_look_is_one_the_renderer_accepts() {
        for phase in Phase::ALL {
            let sky = phase.look().sky;
            let colours = [sky.sun_color, sky.sky_zenith_color, sky.sky_horizon_color];
            assert!(
                colours.iter().flatten().all(|c| (0.0..=1.0).contains(c)),
                "{phase:?} colours are linear RGB in 0..=1"
            );
            assert!(sky.sun_intensity > 0.0 && sky.sky_fill > 0.0);
            assert!(
                sky.sky_fill < sky.sun_intensity,
                "{phase:?}: fill is fill, not a second sun"
            );
            assert!((0.0..=90.0).contains(&sky.sun_elevation_deg));
        }
    }
}
