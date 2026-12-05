// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The night lights: the point and spot lights a frame adds next to its sun.
//!
//! Lights last one frame in the engine (`FrameRecorder::add_light`), so the render
//! pass rebuilds them every frame from the game's state, scaled by the time of
//! day's [`night`](crate::daytime::Look::night) level. By day there are none.
//!
//! # Priority and budget
//!
//! A frame's lights are added in priority order, because a backend that runs out
//! of budget drops the lights added last: the player's own two headlight beams
//! (and its brake lights' glow behind it, while it brakes) first, then a
//! chasing cop's roof bar flashing on the road around it, then the streetlights nearest the player first, then one beam for each
//! traffic car, nearest first. That is a few dozen lights, well inside the
//! engine's [`MAX_LIGHTS`](stickshift_render_api::MAX_LIGHTS).
//!
//! No kind of light is capped at a count. A cap would switch a light on in view
//! the moment its car or lamp moved into the counted few. Instead every light
//! fades in with distance (below), out where the fog hides it doing so.
//!
//! The tighter budget is the Metal backend's count of screen regions the lights
//! cover: a light that can reach the camera covers the whole screen, and a
//! handful of those use it up. A beam is measured by its cone, not its range, so
//! one pointing away from the camera does not count, however near its lamp; one
//! pointing at it does (an oncoming car's). So every light here reaches only as
//! far as it has to (the streetlights a few units past the road below them, a
//! traffic car's beam less far than the player's), and a traffic car's two lamps
//! share one beam. (A light wholly behind the camera costs nothing: the backend
//! skips it.)
//!
//! # Fading out far ahead
//!
//! Far ahead, the lights fade out by how far ahead of the car their reach ends,
//! between [`NIGHT_LIGHT_FADE_START`] and [`NIGHT_LIGHT_FADE_END`], and a light
//! faded out entirely is not added at all. The fade ends short of the streaming
//! edge, so a streetlight that streams in starts out unlit and comes up gradually
//! as it approaches, instead of switching on at full strength in view. The fog
//! out there is most of the way to opaque at road level, so the fade itself is
//! never seen.
//!
//! The glow of lamps, windows and lamp heads is not here: that is each part's
//! emissive colour, which lights nothing around it (see [`crate::render`]).

use stickshift_ecs::hecs::World;
use stickshift_ecs::TransformComponent;
use stickshift_math::glam::{Quat, Vec3};
use stickshift_render_api::Light;

use crate::assets::pick_model;
use crate::components::{Chasing, Obstacle, StreetlightTag, TrafficVariant};
use crate::config::{
    BRAKE_CAST_COLOR, BRAKE_CAST_CONE_DEG, BRAKE_CAST_INTENSITY, BRAKE_CAST_PITCH_DEG,
    BRAKE_CAST_RANGE, CAR_BOTTOM, COP_FLASH_COLORS, COP_FLASH_INTENSITY, COP_FLASH_RANGE, FORWARD,
    HEADLIGHT_COLOR, HEADLIGHT_INNER_DEG, HEADLIGHT_INTENSITY, HEADLIGHT_OUTER_DEG,
    HEADLIGHT_PITCH_DEG, HEADLIGHT_RANGE, NIGHT_LIGHT_FADE_END, NIGHT_LIGHT_FADE_START, POLICE_CAR,
    STREETLIGHT_COLOR, STREETLIGHT_INNER_DEG, STREETLIGHT_INTENSITY, STREETLIGHT_OUTER_DEG,
    STREETLIGHT_RANGE, TRAFFIC_BEAM_INNER_DEG, TRAFFIC_BEAM_INTENSITY, TRAFFIC_BEAM_OUTER_DEG,
    TRAFFIC_BEAM_RANGE,
};
use crate::cops::{flash, Beacon};
use crate::game::CarRunner;
use crate::scenery::streetlamp_position;

impl CarRunner {
    /// This frame's lights for a night level of `night` (`0` by day, `1` at night),
    /// in the priority order described at the module level. Empty by day.
    pub(crate) fn night_lights(&self, world: &World, night: f32) -> Vec<Light> {
        let mut lights = Vec::new();
        if night <= 0.0 {
            return lights;
        }
        // Picked from the car, nearest first, or through the title from in
        // front of its camera ([`CarRunner::light_focus`]).
        let (focus, ahead) = self.light_focus();

        // 1. The player's headlights: a beam from each lamp, turned with the car
        //    (none while it waits, out of sight, for the title's start key, nor
        //    from a blacked-out car standing in for it in the showroom).
        let player = self.player_position();
        let turn = self.player_rotation();
        let shown = !self.car_hidden() && !self.blacked_out();
        lights.extend(
            self.player_car
                .headlamps
                .iter()
                .filter(|_| shown)
                .map(|lamp| {
                    beam(
                        player + turn * *lamp,
                        turn * FORWARD,
                        HEADLIGHT_INTENSITY * night,
                        HEADLIGHT_RANGE,
                        (HEADLIGHT_INNER_DEG, HEADLIGHT_OUTER_DEG),
                    )
                }),
        );

        // ...and while it brakes, its brake lights' red glow on the road
        // behind it, from the middle of its back at its lamps' height.
        if self.brake_lit && shown {
            let lamps = &self.player_car.headlamps;
            let height = if lamps.is_empty() {
                0.6
            } else {
                lamps.iter().map(|l| l.y).sum::<f32>() / lamps.len() as f32
            };
            let back = Vec3::new(0.0, height, self.player_car.footprint.y);
            let (down, level) = BRAKE_CAST_PITCH_DEG.to_radians().sin_cos();
            let (inner, outer) = BRAKE_CAST_CONE_DEG;
            lights.push(Light::spot(
                player + turn * back,
                -(turn * FORWARD) * level - Vec3::Y * down,
                BRAKE_CAST_COLOR,
                BRAKE_CAST_INTENSITY * night,
                BRAKE_CAST_RANGE,
                inner,
                outer,
            ));
        }

        // ...then each chasing cop's roof bar, flashing red and blue on the
        // road around it.
        if let Some(chase) = &self.pursuit {
            let colour = match flash(chase.time).0 {
                Beacon::Blue => COP_FLASH_COLORS[1],
                _ => COP_FLASH_COLORS[0],
            };
            let roof = pick_model(&self.traffic_cars, POLICE_CAR)
                .map_or(1.2, |m| CAR_BOTTOM + 2.0 * m.half_height);
            for (_, (t, _)) in world.query::<(&TransformComponent, &Chasing)>().iter() {
                let at =
                    t.transform.position + t.transform.rotation * Vec3::new(0.0, roof + 0.2, 0.0);
                lights.push(Light::point(
                    at,
                    colour,
                    COP_FLASH_INTENSITY * night,
                    COP_FLASH_RANGE,
                ));
            }
        }

        // 2. The streetlights, nearest first, each shining straight down.
        let lamp = streetlamp_position();
        let mut streetlights: Vec<Vec3> = world
            .query::<(&TransformComponent, &StreetlightTag)>()
            .iter()
            .map(|(_, (t, _))| t.transform.to_matrix().transform_point3(lamp))
            .collect();
        streetlights.sort_by(|a, b| a.distance(focus).total_cmp(&b.distance(focus)));
        for at in streetlights {
            let fade = far_fade(focus, ahead, at, STREETLIGHT_RANGE);
            if fade > 0.0 {
                lights.push(Light::spot(
                    at,
                    Vec3::NEG_Y,
                    STREETLIGHT_COLOR,
                    STREETLIGHT_INTENSITY * night * fade,
                    STREETLIGHT_RANGE,
                    STREETLIGHT_INNER_DEG,
                    STREETLIGHT_OUTER_DEG,
                ));
            }
        }

        // 3. The traffic, nearest first: one beam per car, from between its two
        //    lamps, turned with the car, fading in far ahead with every other
        //    light.
        let mut traffic: Vec<(Vec3, Quat, usize)> = world
            .query::<(&TransformComponent, &Obstacle, &TrafficVariant)>()
            .iter()
            .map(|(_, (t, _, variant))| (t.transform.position, t.transform.rotation, variant.0))
            .collect();
        traffic.sort_by(|a, b| a.0.distance(focus).total_cmp(&b.0.distance(focus)));
        for (at, turn, variant) in traffic {
            let Some(model) = self.traffic_model(variant) else {
                continue;
            };
            if model.headlamps.is_empty() {
                continue;
            }
            let centre = model.headlamps.iter().sum::<Vec3>() / model.headlamps.len() as f32;
            let from = at + turn * centre;
            let fade = far_fade(focus, ahead, from, TRAFFIC_BEAM_RANGE);
            if fade > 0.0 {
                lights.push(beam(
                    from,
                    turn * FORWARD,
                    TRAFFIC_BEAM_INTENSITY * night * fade,
                    TRAFFIC_BEAM_RANGE,
                    (TRAFFIC_BEAM_INNER_DEG, TRAFFIC_BEAM_OUTER_DEG),
                ));
            }
        }

        lights
    }
}

/// How much of a light at `at` reaching `range` is left after the far-ahead fade
/// (see the module docs): `1` while its reach ends no further than
/// [`NIGHT_LIGHT_FADE_START`] ahead of the car at `player` pointing along
/// `ahead`, easing to `0` by [`NIGHT_LIGHT_FADE_END`]. Measured along the car's
/// own forward, so in a curve it fades what lies far ahead of where the car and
/// the camera behind it look.
pub(crate) fn far_fade(player: Vec3, ahead: Vec3, at: Vec3, range: f32) -> f32 {
    let reach = (at - player).dot(ahead) + range;
    let t = ((reach - NIGHT_LIGHT_FADE_START) / (NIGHT_LIGHT_FADE_END - NIGHT_LIGHT_FADE_START))
        .clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// A headlight beam from `at`, aimed along the car's level `forward` and
/// [`HEADLIGHT_PITCH_DEG`] down, with its `(inner, outer)` half angles in
/// degrees.
fn beam(at: Vec3, forward: Vec3, intensity: f32, range: f32, (inner, outer): (f32, f32)) -> Light {
    let (down, ahead) = HEADLIGHT_PITCH_DEG.to_radians().sin_cos();
    Light::spot(
        at,
        forward * ahead - Vec3::Y * down,
        HEADLIGHT_COLOR,
        intensity,
        range,
        inner,
        outer,
    )
}
