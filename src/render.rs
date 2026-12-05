// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The render pass: [`CarRunner`]'s half of the
//! [`Game::render`](stickshift_core::Game::render) hook.
//!
//! Each frame first pushes the time of day's sun and sky ([`crate::daytime`]) and
//! adds the night lights ([`crate::lighting`]), then draws grouped by pipeline,
//! in this order, so each pipeline switch and texture bind happens once per group
//! rather than once per entity:
//!
//! 1. The **road deck**, then every **textured** model part — car/building
//!    primitives whose material carries a base-color texture (textured
//!    pipeline).
//! 2. The **ground terrain**, then the **guardrails** and the **streetlights**,
//!    then every **untextured** model part — primitives with no base-color
//!    texture, drawn with the material color the importer packed as their vertex
//!    color (Phong pipeline).
//!
//! The deck, the guardrails and the terrain follow the road's curves, so each
//! lot of road (and each chunk of terrain) draws its own mesh, built when it
//! streamed in; everything else shares one mesh per kind.
//!
//! The model parts include the far city band ([`crate::city`]): the buildings of
//! the lots beyond the streamed edge, drawn exactly as they will be once they
//! stream in.
//!
//! After dark, the parts that glow (a car's lamps, a building's windows, a
//! streetlight's lamp head) are drawn with an emissive colour scaled by the
//! look's night level: light they give off themselves, which lights nothing
//! around them. By day it is zero and they draw as before.
//!
//! Every mesh, texture and pipeline is created elsewhere (in
//! [`Game::init`](stickshift_core::Game::init), or as the road streams in) and
//! only referenced here by handle; this module never allocates a GPU resource.

use stickshift_core::EngineCtx;
use stickshift_ecs::{RenderComponent, TransformComponent};
use stickshift_math::Transform;
use stickshift_render_api::{MaterialParams, MeshHandle};

use crate::assets::{pick_model, Glow, ModelPart};
use crate::components::{
    BuildingVariant, CarPaint, Chasing, GuardrailTag, LotMesh, Obstacle, PlacedModel, RoadTag,
    StreetlightTag, TrafficVariant, WearTag, WindowLight,
};
use crate::config::{
    BLINKER_GLOW, BRAKE_LIGHT_GLOW, BRAKE_LIGHT_TINT, COP_BEACON_GLOW, HEADLAMP_GLOW,
    SIGN_LEGEND_GLOW, STREETLAMP_GLOW, TAIL_LIGHT_GLOW, WINDOW_GLOW,
};
use crate::cops::{flash, Beacon};
use crate::game::CarRunner;
use crate::traffic::{Driver, Lamps};

impl CarRunner {
    /// Record one frame: gather this frame's draw transforms from the ECS world,
    /// then issue the grouped draws described at the module level.
    pub(crate) fn render_frame(&mut self, ctx: &mut EngineCtx) {
        // Pick each entity's mesh(es) by role: the player draws the player car, an
        // obstacle (`Obstacle`) its `TrafficVariant` car in its `CarPaint`, a building its
        // `BuildingVariant` prefab, a lot's deck (`RoadTag`) and guardrails
        // (`GuardrailTag`) their own `LotMesh`, and a streetlight
        // (`StreetlightTag`) the shared pole and lamp head. An imported model is
        // several primitives, so one entity expands into one draw per part, at
        // the entity's transform composed with the part's baked node transform.
        let player_entity = self.player;
        let streetlight = self
            .streetlight_mesh
            .expect("streetlight mesh created in init");
        let streetlamp = self
            .streetlamp_mesh
            .expect("streetlamp mesh created in init");

        let road_draws: Vec<(Transform, MeshHandle)> = ctx
            .world()
            .query::<(&TransformComponent, &LotMesh, &RoadTag)>()
            .iter()
            .map(|(_, (t, mesh, _))| (t.transform, mesh.0))
            .collect();
        let wear_draws: Vec<(Transform, MeshHandle)> = ctx
            .world()
            .query::<(&TransformComponent, &LotMesh, &WearTag)>()
            .iter()
            .map(|(_, (t, mesh, _))| (t.transform, mesh.0))
            .collect();
        let guardrail_draws: Vec<(Transform, MeshHandle)> = ctx
            .world()
            .query::<(&TransformComponent, &LotMesh, &GuardrailTag)>()
            .iter()
            .map(|(_, (t, mesh, _))| (t.transform, mesh.0))
            .collect();
        // The terrain's chunks, each drawn from its anchor on the road, put into
        // the world now so a rebase moves them with everything else.
        let terrain_draws: Vec<(Transform, MeshHandle)> = self
            .terrain
            .iter()
            .chain(&self.old_terrain)
            .map(|chunk| {
                let at = self.road.world(chunk.anchor, 0.0);
                (Transform::from_position(at), chunk.mesh)
            })
            .collect();
        let streetlight_draws: Vec<Transform> = ctx
            .world()
            .query::<(&TransformComponent, &StreetlightTag)>()
            .iter()
            .map(|(_, (t, _))| t.transform)
            .collect();

        // Model placements: each imported-model entity's transform + which model it
        // draws — the player's car, a traffic car (obstacle), or a roadside building
        // — then the far city band's buildings beyond the streamed edge.
        let mut model_draws: Vec<(Transform, PlacedModel)> = ctx
            .world()
            .query::<(&TransformComponent, &RenderComponent)>()
            .iter()
            .filter_map(|(e, (t, _))| {
                if Some(e) == player_entity {
                    // Just revived by a spare life, it flickers.
                    if !self.player_shown() {
                        return None;
                    }
                    // In the showroom, while the paint shown is locked, the
                    // car stands blacked out.
                    if self.blacked_out() {
                        return Some((t.transform, PlacedModel::BlackedOut));
                    }
                    let lamps = Lamps {
                        braking: self.brake_lit,
                        ..Lamps::default()
                    };
                    Some((t.transform, PlacedModel::Player(lamps)))
                } else if ctx.world().get::<&Obstacle>(e).is_ok() {
                    let variant = ctx
                        .world()
                        .get::<&TrafficVariant>(e)
                        .map(|v| v.0)
                        .unwrap_or(0);
                    let paint = ctx.world().get::<&CarPaint>(e).map(|p| p.0).unwrap_or(0);
                    let lamps = ctx
                        .world()
                        .get::<&Driver>(e)
                        .map(|driver| driver.lamps())
                        .or_else(|_| {
                            ctx.world()
                                .get::<&crate::game::Oncoming>(e)
                                .map(|oncoming| oncoming.driver.lamps())
                        })
                        .unwrap_or_default();
                    // A car chasing the player, driven by the game, signals
                    // nothing: it has no lane to move into.
                    let chasing = ctx.world().get::<&Chasing>(e).is_ok();
                    let lamps = if chasing {
                        Lamps {
                            blinker: None,
                            ..lamps
                        }
                    } else {
                        lamps
                    };
                    // An ambulance's roof lamps flash, always.
                    let lamps = if ctx.world().get::<&crate::components::Ambulance>(e).is_ok() {
                        let (beacon, strobe) = flash(self.session_seconds());
                        Lamps {
                            beacon: Some(beacon),
                            strobe,
                            ..lamps
                        }
                    } else {
                        lamps
                    };
                    // A chasing cop's roof bar flashes.
                    let lamps = match &self.pursuit {
                        Some(chase) if chasing => {
                            let (beacon, strobe) = flash(chase.time);
                            Lamps {
                                beacon: Some(beacon),
                                strobe,
                                ..lamps
                            }
                        }
                        _ => lamps,
                    };
                    Some((t.transform, PlacedModel::Traffic(variant, paint, lamps)))
                } else if let Ok(wall) = ctx.world().get::<&crate::components::WallTag>(e) {
                    Some((t.transform, PlacedModel::Wall(wall.0)))
                } else if let Ok(b) = ctx.world().get::<&BuildingVariant>(e) {
                    let windows = ctx.world().get::<&WindowLight>(e).map_or(0.0, |w| w.0);
                    Some((t.transform, PlacedModel::Building(b.0, windows)))
                } else {
                    None
                }
            })
            .collect();
        model_draws.extend(self.far_city(ctx.scene().config()).into_iter().map(|far| {
            let b = far.building;
            (b.transform, PlacedModel::Building(b.prefab, b.windows))
        }));
        // The exit signs in sight, read off the road's crossings: each one's
        // gantry, and the arrow on its panel (mirrored with it for an exit on
        // the left).
        let signs = self.exit_signs();
        model_draws.extend(signs.iter().map(|sign| (sign.transform, PlacedModel::Sign)));
        let legend_draws: Vec<(Transform, MeshHandle)> = self
            .sign_legend
            .map(|legend| signs.iter().map(|sign| (sign.transform, legend)).collect())
            .unwrap_or_default();

        // The time of day: this frame's sun and sky, how far the night lights are
        // on, and the lights themselves (none by day).
        let look = self.look();
        let atmosphere = self.atmosphere();
        let glows = Glows::at(look.night);
        // A wet road is darker, and the water on it mirrors the sky.
        let wet = self.weather.wet();
        let shade = 1.0 - crate::config::WET_ROAD_DARKEN * wet;
        let road = MaterialParams {
            base_color: [shade, shade, shade, 1.0],
            clearcoat: crate::config::WET_ROAD_COAT * wet,
            ..MaterialParams::default()
        };
        let lights = self.night_lights(ctx.world(), look.night);

        let textured_pipeline = self.textured_pipeline.expect("textured pipeline in init");
        let pipeline = self.pipeline.expect("pipeline created in init");
        let asphalt = self.asphalt.expect("asphalt texture created in init");
        let road_wear = self.road_wear.expect("wear atlas created in init");
        // The HUD places the near-miss bonuses over the car through the camera.
        let view_projection = ctx.camera().view_projection_matrix();
        let renderer = ctx.renderer();

        // The sun is sticky, and whatever is in effect at the frame's first draw
        // lights it (the sky pass, the shading and the shadow fit alike), so push
        // the clock's before anything is drawn. Lights last this frame only.
        renderer.set_sun_sky(&look.sky);
        renderer.set_atmosphere(&atmosphere);
        renderer.begin_frame();
        for light in &lights {
            renderer.add_light(light);
        }

        renderer.set_pipeline(textured_pipeline);

        // Textured pass: the asphalt road, the worn pieces laid on it, then
        // every textured model part (each binds its own base-color texture).
        renderer.bind_texture(asphalt);
        for (transform, mesh) in &road_draws {
            renderer.draw_mesh(*mesh, transform, &road);
        }
        if !wear_draws.is_empty() {
            renderer.bind_texture(road_wear);
            for (transform, mesh) in &wear_draws {
                renderer.draw_mesh(*mesh, transform, &road);
            }
        }
        for (entity_transform, model) in &model_draws {
            for part in self.model_parts(*model) {
                if let Some(texture) = part.texture {
                    renderer.bind_texture(texture);
                    renderer.draw_mesh_matrix(
                        part.mesh_in(model.paint()),
                        entity_transform.to_matrix() * part.local,
                        &glows.material(part, *model),
                    );
                }
            }
        }

        // Untextured pass: the ground terrain first (it sits under/behind
        // everything; depth sorts it), then the guardrails and streetlights, then
        // any model part with no base-color texture (drawn on the Phong pipeline
        // with its vertex color).
        renderer.set_pipeline(pipeline);
        // The flat ground under everything, under the player wherever it is,
        // just below the valley floor: the ground anywhere the terrain does
        // not reach.
        if let Some(ground) = self.ground_mesh {
            let under = self.player_position();
            let at =
                stickshift_math::glam::Vec3::new(under.x, crate::config::GROUND_Y - 0.06, under.z);
            renderer.draw_mesh(
                ground,
                &Transform::from_position(at),
                &MaterialParams::default(),
            );
        }
        for (transform, mesh) in terrain_draws.iter().chain(&guardrail_draws) {
            renderer.draw_mesh(*mesh, transform, &MaterialParams::default());
        }
        let lamp_head = glows.streetlamp();
        for transform in &streetlight_draws {
            renderer.draw_mesh(streetlight, transform, &MaterialParams::default());
            renderer.draw_mesh(streetlamp, transform, &lamp_head);
        }
        let legend = glows.sign_legend();
        for (transform, mesh) in &legend_draws {
            renderer.draw_mesh(*mesh, transform, &legend);
        }
        for (entity_transform, model) in &model_draws {
            for part in self.model_parts(*model) {
                if part.texture.is_none() {
                    renderer.draw_mesh_matrix(
                        part.mesh_in(model.paint()),
                        entity_transform.to_matrix() * part.local,
                        &glows.material(part, *model),
                    );
                }
            }
        }
        // 4. The HUD. Recorded last, but the engine flushes the overlay
        //    in its own orthographic pass at `submit`, after every 3D draw — so it
        //    composites on top of the scene regardless of record order.
        self.draw_hud(renderer, view_projection);

        renderer.submit();
    }

    /// The parts of the model a placement draws: the player's car, a traffic-car
    /// variant, or a building prefab (each clamped to its loaded set).
    fn model_parts(&self, model: PlacedModel) -> &[ModelPart] {
        let model = match model {
            // In the paint driven (in CARS, the one shown).
            PlacedModel::Player(_) => self
                .player_paints
                .get(self.paint_drawn())
                .or(Some(&self.player_car)),
            PlacedModel::Traffic(i, ..) => self.traffic_model(i),
            PlacedModel::BlackedOut => self.blacked_out_car.as_ref(),
            PlacedModel::Building(i, _) => pick_model(&self.buildings, i),
            PlacedModel::Wall(i) => pick_model(&self.walls, i),
            PlacedModel::Sign => self.sign.as_ref(),
        };
        model.map_or(&[][..], |m| m.parts.as_slice())
    }
}

impl PlacedModel {
    /// How brightly this placement's windows are lit at night: a building's own
    /// [`WindowLight`], and `0` for a car (cars have no windows that glow).
    fn windows(self) -> f32 {
        match self {
            PlacedModel::Building(_, windows) => windows,
            PlacedModel::Player(_)
            | PlacedModel::Traffic(..)
            | PlacedModel::BlackedOut
            | PlacedModel::Wall(_)
            | PlacedModel::Sign => 0.0,
        }
    }

    /// The paint a placement is drawn in: a traffic car's own ([`CarPaint`]),
    /// and the first for anything else (which has no paint to change).
    fn paint(self) -> usize {
        match self {
            PlacedModel::Traffic(_, paint, _) => paint,
            PlacedModel::Player(_)
            | PlacedModel::BlackedOut
            | PlacedModel::Building(..)
            | PlacedModel::Wall(_)
            | PlacedModel::Sign => 0,
        }
    }

    /// What this placement's lamps show beyond the time of day's glow: a traffic
    /// car's blinker and brake lights, the player's brake lights, and nothing
    /// for anything else.
    fn lamps(self) -> Lamps {
        match self {
            PlacedModel::Traffic(.., lamps) | PlacedModel::Player(lamps) => lamps,
            PlacedModel::Building(..)
            | PlacedModel::Wall(_)
            | PlacedModel::Sign
            | PlacedModel::BlackedOut => Lamps::default(),
        }
    }
}

/// The emissive colour each kind of glowing part is drawn with this frame: its
/// full-night glow from [`crate::config`], scaled by the look's night level.
struct Glows {
    /// A car's headlamps.
    headlamp: [f32; 3],
    /// A car's tail lights.
    tail_light: [f32; 3],
    /// A building's windows, before the building's own brightness.
    window: [f32; 3],
    /// A streetlight's lamp head.
    streetlamp: [f32; 3],
    /// An exit sign's legend, catching the headlights.
    sign_legend: [f32; 3],
}

impl Glows {
    /// The glows at a night level of `night` (`0` by day, `1` at night).
    fn at(night: f32) -> Self {
        let scale = |glow: [f32; 3]| glow.map(|c| c * night);
        Self {
            headlamp: scale(HEADLAMP_GLOW),
            tail_light: scale(TAIL_LIGHT_GLOW),
            window: scale(WINDOW_GLOW),
            streetlamp: scale(STREETLAMP_GLOW),
            sign_legend: scale(SIGN_LEGEND_GLOW),
        }
    }

    /// The material `part` of a `model` is drawn with: its glow
    /// ([`Glows::glow`]) and its clear coat ([`ModelPart::clearcoat`]).
    fn material(&self, part: &ModelPart, model: PlacedModel) -> MaterialParams {
        // Blacked out, all of it, its lamps too: only its shape shows.
        if let PlacedModel::BlackedOut = model {
            let (base_color, clearcoat) = crate::config::SHOWROOM_BLACKED_OUT;
            return MaterialParams {
                base_color,
                clearcoat,
                ..MaterialParams::default()
            };
        }
        MaterialParams {
            clearcoat: part.clearcoat,
            ..self.glow(part, model)
        }
    }

    /// The material `part` of a `model` glows with: a lit blinker turns the
    /// corner lamps on its side amber, braking brightens the tail lights, and a
    /// chasing police car's roof lamps flash, day or night; otherwise a part
    /// glows as the time of day has it.
    fn glow(&self, part: &ModelPart, model: PlacedModel) -> MaterialParams {
        let lamps = model.lamps();
        let blinking = part.corner.is_some() && part.corner == lamps.blinker;
        let emissive = match part.glow {
            Glow::None => return MaterialParams::default(),
            Glow::Headlamp | Glow::TailLight if blinking => BLINKER_GLOW,
            // A lit brake light's lens is red as well as glowing red.
            Glow::TailLight if lamps.braking => {
                return MaterialParams {
                    base_color: BRAKE_LIGHT_TINT,
                    emissive: BRAKE_LIGHT_GLOW,
                    ..MaterialParams::default()
                };
            }
            Glow::Headlamp => self.headlamp,
            Glow::TailLight => self.tail_light,
            Glow::Window => self.window.map(|c| c * model.windows()),
            Glow::Beacon(lamp) => {
                let lit = match lamp {
                    Beacon::White => lamps.strobe,
                    colour => lamps.beacon == Some(colour),
                };
                if !lit {
                    return MaterialParams::default();
                }
                COP_BEACON_GLOW[lamp as usize]
            }
        };
        MaterialParams {
            emissive,
            ..MaterialParams::default()
        }
    }

    /// The material a streetlight's lamp head is drawn with.
    fn streetlamp(&self) -> MaterialParams {
        MaterialParams {
            emissive: self.streetlamp,
            ..MaterialParams::default()
        }
    }

    /// The material an exit sign's legend is drawn with.
    fn sign_legend(&self) -> MaterialParams {
        MaterialParams {
            emissive: self.sign_legend,
            ..MaterialParams::default()
        }
    }
}
