// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The weather: the Pacific Northwest, so as often cloudy or raining as not.
//!
//! # The spells
//!
//! The weather comes in spells, each of a length drawn from the session's seed:
//!
//! - **Clear**, [`CLEAR_SECONDS`] (five to seven minutes). Every run begins
//!   with one, the weather clearing to it quickly ([`RUN_CLEARS_SECONDS`])
//!   from whatever it was when the last run ended.
//! - **Cloudy**, [`CLOUDY_SECONDS`] (one to five minutes): the sky greys over
//!   and the sun goes in.
//! - Then **rain**, as often as not ([`RAIN_CHANCE`]), for [`RAIN_SECONDS`]
//!   (two to three minutes), or **clear** again. The road wets, and slides
//!   ([`crate::vehicle`]). At night lightning flashes in the distance.
//! - After rain, **clear**: and if the sun is out, a rainbow stands along the
//!   horizon for a while ([`RAINBOW_SECONDS`]).
//!
//! # Smoothly
//!
//! No spell switches the sky. How overcast it is (`cloud`) and how hard it
//! rains (`rain`), each `0` to `1`, move toward the spell's at a steady pace:
//! clouds roll in and clear over [`CLOUD_ROLL_SECONDS`], rain builds and eases
//! over [`RAIN_BUILD_SECONDS`], and both are eased in and out where they are
//! used, so nothing starts or stops with a kink. Rain falls only from a grey
//! sky and the sky clears only once the rain has stopped. The road (`wet`)
//! wets as the rain falls and dries slowly after it.
//!
//! Time is driving time, like the day's: the clock moves only while a run is
//! being driven.

use stickshift_render_api::{Atmosphere, Bolt, Rainbow, RAINBOW_RADIUS_DEG};

use crate::config::{
    CLEAR_SECONDS, CLOUDY_SECONDS, CLOUD_ROLL_SECONDS, LIGHTNING_EVERY, LIGHTNING_FLASH_FILL,
    LIGHTNING_FLASH_SKY, LIGHTNING_FLICKER, LIGHTNING_HEIGHT_DEG, LIGHTNING_LIGHT,
    LIGHTNING_SPREAD_DEG, OVERCAST_FILL, OVERCAST_HORIZON, OVERCAST_SUN, OVERCAST_VISIBILITY,
    OVERCAST_ZENITH, RAINBOW_FADE_SECONDS, RAINBOW_SECONDS, RAINBOW_TOP_DEG, RAIN_BUILD_SECONDS,
    RAIN_CHANCE, RAIN_DARKEN, RAIN_FILL, RAIN_LIGHTS, RAIN_SECONDS, RAIN_SUN, RAIN_VISIBILITY,
    ROAD_DRIES_SECONDS, ROAD_WETS_SECONDS, RUN_CLEARS_SECONDS,
};
use crate::daytime::{Body, Look};
use crate::rng::{hash_u64, Rng};

/// A spell of weather. The names are also the values of the `--weather` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Weather {
    /// Fine: blue sky and the sun out.
    Clear,
    /// Overcast: a grey sky, the sun in.
    Cloudy,
    /// Raining: a dark sky, the road wet, lightning at night.
    Rain,
}

impl Weather {
    /// How overcast it is, and how hard it rains, once this spell has set in.
    fn targets(self) -> (f32, f32) {
        match self {
            Weather::Clear => (0.0, 0.0),
            Weather::Cloudy => (1.0, 0.0),
            Weather::Rain => (1.0, 1.0),
        }
    }
}

/// A bolt of lightning striking: how long ago it struck, where along the
/// horizon, how high it reaches, and its shape's seed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Strike {
    pub(crate) age: f32,
    pub(crate) azimuth_deg: f32,
    pub(crate) height_deg: f32,
    pub(crate) seed: u32,
}

impl Strike {
    /// How bright it is now, `0` to `1`: the flicker of [`LIGHTNING_FLICKER`]
    /// at its age, and `0` once that is over.
    pub(crate) fn flash(&self) -> f32 {
        let table = &LIGHTNING_FLICKER;
        for pair in table.windows(2) {
            let ((t0, a), (t1, b)) = (pair[0], pair[1]);
            if self.age >= t0 && self.age < t1 {
                return a + (b - a) * (self.age - t0) / (t1 - t0);
            }
        }
        0.0
    }

    /// Whether its flicker is over.
    fn over(&self) -> bool {
        self.age >= LIGHTNING_FLICKER[LIGHTNING_FLICKER.len() - 1].0
    }
}

/// The session's weather, advanced by driving time.
#[derive(Debug, Clone)]
pub(crate) struct WeatherClock {
    /// What every run begins in (`--weather`), already set in; `None` for the
    /// usual: clear, cleared to.
    begin: Option<Weather>,
    /// The spell it is, and the seconds of it left.
    spell: Weather,
    left: f32,
    /// Whether this clear spell came after rain (so a rainbow may show).
    after_rain: bool,
    /// Whether the run's opening clearing is still under way (hurried).
    clearing: bool,
    /// How overcast it is, how hard it rains and how wet the road is, `0` to
    /// `1`, each moving steadily (eased where used).
    cloud: f32,
    rain: f32,
    wet: f32,
    /// How far the rainbow is shown, `0` to `1` (eased where used), the seconds
    /// of it left to show, and where it stands (the bearing it was first seen
    /// on).
    rainbow: f32,
    rainbow_left: f32,
    rainbow_azimuth: Option<f32>,
    /// The bolt of lightning striking, if one is, and the seconds to the next.
    strike: Option<Strike>,
    next_strike: f32,
    rng: Rng,
}

/// `t` (`0..=1`) eased in and out: no kink where a change starts or ends.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `value` moved toward `target` by no more than `step`.
fn toward(value: f32, target: f32, step: f32) -> f32 {
    value + (target - value).clamp(-step, step)
}

/// A number between `range.0` and `range.1` from `rng`.
fn between(rng: &mut Rng, range: (f32, f32)) -> f32 {
    range.0 + (range.1 - range.0) * rng.next_unit()
}

/// Linear RGB's brightness (Rec. 709 luma).
fn brightness(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// `a` moved `t` of the way to `b`, channel by channel.
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

impl WeatherClock {
    /// The session's weather, drawn from its `seed`: clear, set in, until the
    /// first run begins ([`begin_run`](Self::begin_run)). `begin`, if given, is
    /// what every run begins in instead (`--weather`).
    pub(crate) fn new(seed: u64, begin: Option<Weather>) -> Self {
        let mut rng = Rng::new(hash_u64(seed ^ 0x00EA_7E2B_C10D_5EED));
        let left = between(&mut rng, CLEAR_SECONDS);
        let next_strike = between(&mut rng, LIGHTNING_EVERY);
        Self {
            begin,
            spell: Weather::Clear,
            left,
            after_rain: false,
            clearing: false,
            cloud: 0.0,
            rain: 0.0,
            wet: 0.0,
            rainbow: 0.0,
            rainbow_left: 0.0,
            rainbow_azimuth: None,
            strike: None,
            next_strike,
            rng,
        }
    }

    /// A run begins: the weather clears to fine, quickly, for a whole clear
    /// spell. Or, given `--weather`, it is that weather, already set in.
    pub(crate) fn begin_run(&mut self) {
        let spell = self.begin.unwrap_or(Weather::Clear);
        self.spell = spell;
        self.left = self.length_of(spell);
        self.after_rain = false;
        self.rainbow_left = 0.0;
        self.strike = None;
        match self.begin {
            Some(weather) => {
                (self.cloud, self.rain) = weather.targets();
                self.wet = self.rain;
                self.rainbow = 0.0;
                self.clearing = false;
            }
            None => self.clearing = true,
        }
    }

    /// `weather`, set in now as if it had been for a while (for tests).
    #[cfg(test)]
    pub(crate) fn set_in(&mut self, weather: Weather) {
        self.spell = weather;
        self.left = self.length_of(weather);
        (self.cloud, self.rain) = weather.targets();
        self.wet = self.rain;
        self.clearing = false;
    }

    /// How long a spell of `weather` lasts this time.
    fn length_of(&mut self, weather: Weather) -> f32 {
        let range = match weather {
            Weather::Clear => CLEAR_SECONDS,
            Weather::Cloudy => CLOUDY_SECONDS,
            Weather::Rain => RAIN_SECONDS,
        };
        between(&mut self.rng, range)
    }

    /// Move the weather on by `dt` seconds of driving under the day's `look`
    /// (before the weather: whether the sun is out, whether it is night),
    /// the camera looking along `view_azimuth` (degrees from north toward
    /// east), where a rainbow first seen stands and lightning strikes.
    pub(crate) fn advance(&mut self, dt: f32, look: &Look, view_azimuth: f32) {
        // The spell, and when it is over, the next.
        self.left -= dt;
        if self.left <= 0.0 {
            let next = match self.spell {
                Weather::Clear => Weather::Cloudy,
                Weather::Cloudy if self.rng.next_unit() < RAIN_CHANCE => Weather::Rain,
                Weather::Cloudy => Weather::Clear,
                Weather::Rain => Weather::Clear,
            };
            self.after_rain = self.spell == Weather::Rain;
            if self.after_rain {
                self.rainbow_left = RAINBOW_SECONDS;
                self.rainbow_azimuth = None;
            }
            self.spell = next;
            self.left = self.length_of(next);
        }

        // The sky and the rain, toward the spell's: rain falls only from a grey
        // sky, and the sky clears only once it has stopped (but a run's opening
        // clearing clears both at once).
        let (cloud_to, rain_to) = self.spell.targets();
        let cloud_to = if self.rain > 0.0 && !self.clearing {
            1.0
        } else {
            cloud_to
        };
        let rain_to = if self.cloud >= 1.0 { rain_to } else { 0.0 };
        let (cloud_rate, rain_rate, dry_rate) = if self.clearing {
            let hurry = 1.0 / RUN_CLEARS_SECONDS;
            (hurry, hurry, hurry)
        } else {
            (
                1.0 / CLOUD_ROLL_SECONDS,
                1.0 / RAIN_BUILD_SECONDS,
                1.0 / ROAD_DRIES_SECONDS,
            )
        };
        self.cloud = toward(self.cloud, cloud_to, cloud_rate * dt);
        self.rain = toward(self.rain, rain_to, rain_rate * dt);
        // The road wets with the rain and dries after it.
        self.wet = if self.rain > self.wet {
            toward(self.wet, self.rain, dt / ROAD_WETS_SECONDS)
        } else {
            toward(self.wet, self.rain, dry_rate * dt)
        };
        if self.clearing && self.cloud == 0.0 && self.rain == 0.0 && self.wet == 0.0 {
            self.clearing = false;
        }

        // A rainbow, after rain, once it has stopped and while the sun is out:
        // where the camera looks when it first shows.
        let sun_out = sun_out(look) > 0.0;
        let showing = self.after_rain
            && self.spell == Weather::Clear
            && !self.clearing
            && self.rainbow_left > 0.0
            && self.rain <= 0.0
            && sun_out;
        if showing {
            self.rainbow_left -= dt;
            if self.rainbow_azimuth.is_none() {
                self.rainbow_azimuth = Some(view_azimuth);
            }
        }
        let fade = dt
            / if self.clearing {
                RUN_CLEARS_SECONDS
            } else {
                RAINBOW_FADE_SECONDS
            };
        self.rainbow = toward(self.rainbow, if showing { 1.0 } else { 0.0 }, fade);

        // Lightning, in hard rain at night: now and then, somewhere ahead.
        if let Some(strike) = &mut self.strike {
            strike.age += dt;
            if strike.over() {
                self.strike = None;
            }
        }
        if ease(self.rain) > 0.7 && look.night >= 0.5 {
            self.next_strike -= dt;
            if self.next_strike <= 0.0 {
                self.next_strike = between(&mut self.rng, LIGHTNING_EVERY);
                let spread = LIGHTNING_SPREAD_DEG * (2.0 * self.rng.next_unit() - 1.0);
                self.strike = Some(Strike {
                    age: 0.0,
                    azimuth_deg: (view_azimuth + spread).rem_euclid(360.0),
                    height_deg: between(&mut self.rng, LIGHTNING_HEIGHT_DEG),
                    seed: self.rng.next_below(u32::MAX),
                });
            }
        }
    }

    /// The spell of weather it is.
    pub(crate) fn weather(&self) -> Weather {
        self.spell
    }

    /// Seconds left of this spell.
    pub(crate) fn left(&self) -> f32 {
        self.left
    }

    /// How overcast it is, `0` (clear) to `1` (overcast), eased.
    pub(crate) fn cloud(&self) -> f32 {
        ease(self.cloud)
    }

    /// How hard it rains, `0` to `1`, eased.
    pub(crate) fn rain(&self) -> f32 {
        ease(self.rain)
    }

    /// How wet the road is, `0` (dry) to `1` (soaked), eased: how much it
    /// slides ([`crate::vehicle`]) and shines.
    pub(crate) fn wet(&self) -> f32 {
        ease(self.wet)
    }

    /// The bolt of lightning striking, if one is.
    #[cfg(test)]
    pub(crate) fn strike(&self) -> Option<Strike> {
        self.strike
    }

    /// How bright lightning is flashing now, `0` to `1`.
    pub(crate) fn flash(&self) -> f32 {
        self.strike.map_or(0.0, |s| s.flash())
    }

    /// How strongly the rainbow shows, `0` to `1`, under the day's `look`.
    pub(crate) fn rainbow(&self, look: &Look) -> f32 {
        ease(self.rainbow) * sun_out(look)
    }

    /// The day's `look` under this weather: under cloud the sky greys and
    /// flattens toward its horizon's brightness, the sun goes in and the sky's
    /// fill lights the scene more evenly; rain darkens it all and brings the
    /// lights on, as on a dark day; lightning flashes the sky and the scene.
    pub(crate) fn look(&self, look: Look) -> Look {
        let (cloud, rain, flash) = (self.cloud(), self.rain(), self.flash());
        let mut out = look;
        let sky = &mut out.sky;
        let grey = brightness(look.sky.sky_horizon_color);
        let darken = 1.0 - RAIN_DARKEN * rain;
        // A touch cool, as a rain sky is.
        let overcast = |share: f32| {
            let level = grey * share * darken;
            [level * 0.97, level, level * 1.05]
        };
        sky.sky_horizon_color = mix3(
            look.sky.sky_horizon_color,
            overcast(OVERCAST_HORIZON),
            cloud,
        );
        sky.sky_zenith_color = mix3(look.sky.sky_zenith_color, overcast(OVERCAST_ZENITH), cloud);
        let sun = look.sky.sun_color;
        sky.sun_color = mix3(sun, [brightness(sun); 3], cloud * 0.6);
        sky.sun_intensity *= (1.0 - (1.0 - OVERCAST_SUN) * cloud) * (1.0 - (1.0 - RAIN_SUN) * rain);
        sky.sky_fill *= (1.0 + (OVERCAST_FILL - 1.0) * cloud) * (1.0 - (1.0 - RAIN_FILL) * rain);
        if flash > 0.0 {
            let lit = LIGHTNING_FLASH_SKY.map(|c| c * flash);
            for ((horizon, zenith), lit) in sky
                .sky_horizon_color
                .iter_mut()
                .zip(sky.sky_zenith_color.iter_mut())
                .zip(lit)
            {
                *horizon += lit;
                *zenith += lit * 0.8;
            }
            sky.sky_fill += LIGHTNING_FLASH_FILL * flash;
        }
        out.night = look.night.max(RAIN_LIGHTS * rain);
        out
    }

    /// The air and sky under this weather and the day's `look`: how far one
    /// sees through cloud and rain, the rainbow after rain, and the bolt of
    /// lightning striking.
    pub(crate) fn atmosphere(&self, look: &Look) -> Atmosphere {
        let (cloud, rain) = (self.cloud(), self.rain());
        let visibility =
            (1.0 - (1.0 - OVERCAST_VISIBILITY) * cloud) * (1.0 - (1.0 - RAIN_VISIBILITY) * rain);
        let strength = self.rainbow(look);
        let rainbow = self
            .rainbow_azimuth
            .filter(|_| strength > 0.0)
            .map(|azimuth_deg| Rainbow {
                elevation_deg: rainbow_elevation(look),
                azimuth_deg,
                strength,
            });
        let bolt = self.strike.map(|s| Bolt {
            azimuth_deg: s.azimuth_deg,
            height_deg: s.height_deg,
            seed: s.seed,
            light: LIGHTNING_LIGHT.map(|c| c * s.flash()),
        });
        Atmosphere {
            visibility,
            rainbow,
            bolt,
        }
    }
}

/// How far the sun is out under the day's `look`, `0` to `1`: up, and not
/// the moon, fading as it nears the horizon.
fn sun_out(look: &Look) -> f32 {
    if look.body != Body::Sun || look.night >= 0.5 {
        return 0.0;
    }
    ease(look.sky.sun_elevation_deg / 4.0)
}

/// Where a rainbow's centre stands under the day's `look`, in degrees above
/// the horizon: as far below it as the sun is above, as in nature, but always
/// with its top between the two heights of [`RAINBOW_TOP_DEG`] above the
/// horizon: a little rainbow along the horizon.
fn rainbow_elevation(look: &Look) -> f32 {
    let (lowest, highest) = RAINBOW_TOP_DEG;
    (-look.sky.sun_elevation_deg).clamp(lowest - RAINBOW_RADIUS_DEG, highest - RAINBOW_RADIUS_DEG)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AFTERNOON, NIGHT};
    use stickshift_core::FIXED_DT;

    /// Drive `clock` on for `seconds` under `look`, looking north.
    fn drive(clock: &mut WeatherClock, look: &Look, seconds: f32) {
        for _ in 0..(seconds / FIXED_DT).round() as usize {
            clock.advance(FIXED_DT, look, 0.0);
        }
    }

    /// The spells `clock` goes through over `seconds`, each once, in order.
    fn spells(clock: &mut WeatherClock, look: &Look, seconds: f32) -> Vec<(Weather, f32)> {
        let mut out: Vec<(Weather, f32)> = Vec::new();
        for _ in 0..(seconds / FIXED_DT).round() as usize {
            clock.advance(FIXED_DT, look, 0.0);
            match out.last_mut() {
                Some((spell, length)) if *spell == clock.weather() => *length += FIXED_DT,
                _ => out.push((clock.weather(), FIXED_DT)),
            }
        }
        out
    }

    #[test]
    fn a_run_begins_with_five_to_seven_minutes_of_clear_weather() {
        for seed in 0..20 {
            let mut clock = WeatherClock::new(seed, None);
            clock.begin_run();
            let spells = spells(&mut clock, &AFTERNOON, 2.0 * 3600.0);
            let (first, length) = spells[0];
            assert_eq!(first, Weather::Clear);
            assert!((300.0..=420.0 + 0.1).contains(&length), "{length}");
        }
    }

    #[test]
    fn clear_turns_cloudy_then_rain_or_clear_and_rain_always_clears() {
        let (mut rains, mut clears_after_cloud) = (0, 0);
        for seed in 0..40 {
            let mut clock = WeatherClock::new(seed, None);
            clock.begin_run();
            let spells = spells(&mut clock, &AFTERNOON, 3.0 * 3600.0);
            // Every spell but the last (still going) lasts as long as its kind.
            for &(spell, length) in &spells[..spells.len() - 1] {
                let (lo, hi) = match spell {
                    Weather::Clear => CLEAR_SECONDS,
                    Weather::Cloudy => CLOUDY_SECONDS,
                    Weather::Rain => RAIN_SECONDS,
                };
                assert!(
                    length >= lo - 0.1 && length <= hi + 0.1,
                    "{spell:?} for {length}"
                );
            }
            for pair in spells.windows(2) {
                match (pair[0].0, pair[1].0) {
                    (Weather::Clear, next) => assert_eq!(next, Weather::Cloudy),
                    (Weather::Cloudy, Weather::Rain) => rains += 1,
                    (Weather::Cloudy, Weather::Clear) => clears_after_cloud += 1,
                    (Weather::Rain, next) => assert_eq!(next, Weather::Clear),
                    pair => panic!("{pair:?}"),
                }
            }
        }
        assert!(
            rains > 0 && clears_after_cloud > 0,
            "{rains} {clears_after_cloud}"
        );
        assert!(
            rains > clears_after_cloud,
            "as often raining as not, and then some"
        );
    }

    #[test]
    fn the_weather_moves_smoothly_and_rain_falls_only_from_a_grey_sky() {
        let mut clock = WeatherClock::new(3, None);
        clock.begin_run();
        let (mut cloud, mut rain, mut wet) = (clock.cloud(), clock.rain(), clock.wet());
        let mut rained = false;
        for _ in 0..(4.0 * 3600.0 / FIXED_DT) as usize {
            clock.advance(FIXED_DT, &AFTERNOON, 0.0);
            // No step moves anything more than its steady pace allows (eased,
            // at most half as fast again at its middle).
            let most = |seconds: f32| 1.5 * FIXED_DT / seconds + 1e-6;
            assert!((clock.cloud() - cloud).abs() <= most(CLOUD_ROLL_SECONDS));
            assert!((clock.rain() - rain).abs() <= most(RAIN_BUILD_SECONDS));
            assert!((clock.wet() - wet).abs() <= most(ROAD_WETS_SECONDS));
            if clock.rain() > 0.0 {
                assert_eq!(clock.cloud(), 1.0, "rain only from a grey sky");
                rained = true;
            }
            (cloud, rain, wet) = (clock.cloud(), clock.rain(), clock.wet());
        }
        assert!(rained);
    }

    #[test]
    fn a_new_run_clears_the_weather_quickly_and_smoothly() {
        // Mid-rain when the run ends: the next begins with the weather clearing
        // over a few seconds, not at a stroke, and then a whole clear spell.
        let mut clock = WeatherClock::new(1, Some(Weather::Rain));
        clock.begin_run();
        clock.begin = None;
        assert_eq!((clock.cloud(), clock.rain(), clock.wet()), (1.0, 1.0, 1.0));
        clock.begin_run();
        assert_eq!(clock.weather(), Weather::Clear);
        clock.advance(FIXED_DT, &AFTERNOON, 0.0);
        assert!(clock.rain() > 0.99, "not at a stroke");
        drive(&mut clock, &AFTERNOON, RUN_CLEARS_SECONDS + 0.1);
        assert_eq!((clock.cloud(), clock.rain(), clock.wet()), (0.0, 0.0, 0.0));
        assert!(clock.left() > 300.0 - RUN_CLEARS_SECONDS - 1.0);
    }

    #[test]
    fn under_cloud_the_sky_greys_and_the_sun_goes_in_and_rain_darkens_it() {
        let clear = WeatherClock::new(0, None);
        assert_eq!(
            clear.look(AFTERNOON),
            AFTERNOON,
            "clear weather changes nothing"
        );
        let mut cloudy = WeatherClock::new(0, Some(Weather::Cloudy));
        cloudy.begin_run();
        let mut rain = WeatherClock::new(0, Some(Weather::Rain));
        rain.begin_run();
        let (c, r) = (cloudy.look(AFTERNOON), rain.look(AFTERNOON));
        let sky = |l: &Look| brightness(l.sky.sky_horizon_color);
        let blue = |l: &Look| l.sky.sky_zenith_color[2] - l.sky.sky_zenith_color[0];
        assert!(blue(&c) < 0.1 * blue(&AFTERNOON), "grey, not blue");
        assert!(c.sky.sun_intensity < 0.5 * AFTERNOON.sky.sun_intensity);
        assert!(c.sky.sky_fill > AFTERNOON.sky.sky_fill, "evenly lit");
        assert!(sky(&r) < 0.75 * sky(&c), "rain darkens it");
        assert!(r.sky.sun_intensity < c.sky.sun_intensity);
        assert_eq!(c.night, 0.0);
        assert!(r.night > 0.3, "the lights come on in the rain");
        // And it draws the fog in.
        let vis = |w: &WeatherClock| w.atmosphere(&AFTERNOON).visibility;
        assert!(vis(&rain) < vis(&cloudy) && vis(&cloudy) < vis(&clear));
        assert_eq!(vis(&clear), 1.0);
    }

    #[test]
    fn lightning_strikes_ahead_in_hard_rain_at_night_and_flashes_the_sky() {
        let mut storm = WeatherClock::new(5, Some(Weather::Rain));
        storm.begin_run();
        let (mut strikes, mut flashed) = (0, false);
        let mut last = None;
        for _ in 0..(120.0 / FIXED_DT) as usize {
            storm.advance(FIXED_DT, &NIGHT, 40.0);
            if let Some(strike) = storm.strike() {
                if last != Some(strike.seed) {
                    strikes += 1;
                    last = Some(strike.seed);
                    let off = (strike.azimuth_deg - 40.0 + 540.0).rem_euclid(360.0) - 180.0;
                    assert!(off.abs() <= LIGHTNING_SPREAD_DEG + 1e-3, "ahead: {off}");
                }
                let look = storm.look(NIGHT);
                let bolt = storm.atmosphere(&NIGHT).bolt.expect("drawn");
                if storm.flash() > 0.5 {
                    flashed = true;
                    let calm = WeatherClock {
                        strike: None,
                        ..storm.clone()
                    };
                    assert!(look.sky.sky_fill > calm.look(NIGHT).sky.sky_fill);
                    assert!(bolt.light[0] > 1.0, "the bolt glows");
                }
            }
        }
        assert!(strikes >= 120 / 16, "{strikes} strikes in two minutes");
        assert!(flashed);
        // None by day, nor in light rain or none at night.
        let mut day = WeatherClock::new(5, Some(Weather::Rain));
        day.begin_run();
        let mut dry = WeatherClock::new(5, Some(Weather::Cloudy));
        dry.begin_run();
        for _ in 0..(120.0 / FIXED_DT) as usize {
            day.advance(FIXED_DT, &AFTERNOON, 0.0);
            dry.advance(FIXED_DT, &NIGHT, 0.0);
            assert!(day.strike().is_none() && dry.strike().is_none());
        }
    }

    #[test]
    fn after_rain_with_the_sun_out_a_little_rainbow_stands_along_the_horizon() {
        let mut clock = WeatherClock::new(2, Some(Weather::Rain));
        clock.begin_run();
        assert_eq!(clock.atmosphere(&AFTERNOON).rainbow, None);
        // The rain runs out: once it has stopped, the rainbow fades in where
        // the camera looks, and later fades out.
        let left = clock.left();
        drive(&mut clock, &AFTERNOON, left + 0.1);
        assert_eq!(clock.weather(), Weather::Clear);
        let mut seen = 0.0;
        let mut strongest: f32 = 0.0;
        for _ in 0..((RAINBOW_SECONDS + 4.0 * RAINBOW_FADE_SECONDS + 60.0) / FIXED_DT) as usize {
            clock.advance(FIXED_DT, &AFTERNOON, 90.0);
            if let Some(rainbow) = clock.atmosphere(&AFTERNOON).rainbow {
                assert_eq!(clock.rain(), 0.0, "only once the rain has stopped");
                assert_eq!(rainbow.azimuth_deg, 90.0, "where the camera looked");
                let top = rainbow.elevation_deg + RAINBOW_RADIUS_DEG;
                let (lo, hi) = RAINBOW_TOP_DEG;
                assert!((lo..=hi).contains(&top), "along the horizon: {top}");
                strongest = strongest.max(rainbow.strength);
                seen += FIXED_DT;
            }
        }
        assert!(strongest > 0.99);
        assert!(
            (RAINBOW_SECONDS..RAINBOW_SECONDS + 3.0 * RAINBOW_FADE_SECONDS).contains(&seen),
            "{seen}"
        );
        // At night, none.
        let mut night = WeatherClock::new(2, Some(Weather::Rain));
        night.begin_run();
        let left = night.left();
        drive(&mut night, &NIGHT, left + 30.0);
        assert_eq!(night.atmosphere(&NIGHT).rainbow, None);
    }

    #[test]
    fn the_same_seed_brings_the_same_weather() {
        let run = |seed| {
            let mut clock = WeatherClock::new(seed, None);
            clock.begin_run();
            spells(&mut clock, &AFTERNOON, 3600.0)
        };
        assert_eq!(run(9), run(9));
        assert_ne!(run(9), run(10));
    }
}
