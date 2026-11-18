// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The render pass: [`CarRunner`]'s half of the
//! [`Game::render`](stickshift_core::Game::render) hook.
//!
//! Each frame first pushes the time of day's sun and sky ([`crate::daytime`]) and
//! adds the night lights ([`crate::lighting`]), then draws grouped by pipeline,
//! in this order, so each pipeline switch and texture bind happens once per group
//! rather than once per entity:
//!
//! 1. The distant skyline **backdrop** (textured pipeline).
//! 2. The **road tiles**, then every **textured** model part — car/building
//!    primitives whose material carries a base-color texture (textured
//!    pipeline).
//! 3. The **ground terrain**, then the **guardrails** and the **streetlights**,
//!    then every **untextured** model part — primitives with no base-color
//!    texture, drawn with the material color the importer packed as their vertex
//!    color (Phong pipeline).
//!
//! After dark, the parts that glow (a car's lamps, a building's windows, a
//! streetlight's lamp head) are drawn with an emissive colour scaled by the
//! look's night level: light they give off themselves, which lights nothing
//! around them. By day it is zero and they draw as before.
//!
//! All meshes/textures/pipelines are created once in
//! [`Game::init`](stickshift_core::Game::init) and only referenced here by
//! handle; this module never allocates a GPU resource.

use stickshift_core::EngineCtx;
use stickshift_ecs::{RenderComponent, TransformComponent};
use stickshift_math::glam::{Quat, Vec3};
use stickshift_math::Transform;
use stickshift_render_api::MaterialParams;

use crate::assets::{pick_model, Glow, ModelPart};
use crate::components::{
    BuildingVariant, GuardrailTag, Obstacle, PlacedModel, StreetlightTag, TrafficVariant,
    WindowLight,
};
use crate::config::{
    BACKDROP_DIST, BACKDROP_H, BACKDROP_SCALE, BACKDROP_W, BACKDROP_Y, CHASE_HEIGHT, HEADLAMP_GLOW,
    PLAYER_Y, STREETLAMP_GLOW, TAIL_LIGHT_GLOW, WINDOW_GLOW,
};
use crate::game::CarRunner;

impl CarRunner {
    /// Record one frame: gather this frame's draw transforms from the ECS world,
    /// then issue the grouped draws described at the module level.
    pub(crate) fn render_frame(&mut self, ctx: &mut EngineCtx) {
        // Pick each entity's mesh(es) by role: the player draws the player car, an
        // obstacle (`Obstacle`) its `TrafficVariant` car, a building its
        // `BuildingVariant` prefab, a guardrail (`GuardrailTag`) the shared rail
        // mesh, and a streetlight (`StreetlightTag`) the shared pole and lamp head;
        // any other renderable is a road tile. An imported model is several
        // primitives, so one entity expands into one draw per part, at the
        // entity's transform composed with the part's baked node transform.
        let player_entity = self.player;
        let road = self.road_mesh.expect("road mesh created in init");
        let guardrail = self.guardrail_mesh.expect("guardrail mesh created in init");
        let streetlight = self
            .streetlight_mesh
            .expect("streetlight mesh created in init");
        let streetlamp = self
            .streetlamp_mesh
            .expect("streetlamp mesh created in init");

        // Road-tile transforms (textured pass): every renderable that is not a car
        // (player / obstacle), not a building, not a guardrail and not a
        // streetlight — i.e. road tiles.
        let road_draws: Vec<Transform> = ctx
            .world()
            .query::<(&TransformComponent, &RenderComponent)>()
            .iter()
            .filter(|(e, _)| {
                Some(*e) != player_entity
                    && ctx.world().get::<&Obstacle>(*e).is_err()
                    && ctx.world().get::<&BuildingVariant>(*e).is_err()
                    && ctx.world().get::<&GuardrailTag>(*e).is_err()
                    && ctx.world().get::<&StreetlightTag>(*e).is_err()
            })
            .map(|(_, (t, _))| t.transform)
            .collect();

        // Guardrail segment and streetlight transforms (untextured pass).
        let guardrail_draws: Vec<Transform> = ctx
            .world()
            .query::<(&TransformComponent, &GuardrailTag)>()
            .iter()
            .map(|(_, (t, _))| t.transform)
            .collect();
        let streetlight_draws: Vec<Transform> = ctx
            .world()
            .query::<(&TransformComponent, &StreetlightTag)>()
            .iter()
            .map(|(_, (t, _))| t.transform)
            .collect();

        // Model placements: each imported-model entity's transform + which model it
        // draws — the player's car, a traffic car (obstacle), or a roadside building.
        let model_draws: Vec<(Transform, PlacedModel)> = ctx
            .world()
            .query::<(&TransformComponent, &RenderComponent)>()
            .iter()
            .filter_map(|(e, (t, _))| {
                if Some(e) == player_entity {
                    Some((t.transform, PlacedModel::Player))
                } else if ctx.world().get::<&Obstacle>(e).is_ok() {
                    let variant = ctx
                        .world()
                        .get::<&TrafficVariant>(e)
                        .map(|v| v.0)
                        .unwrap_or(0);
                    Some((t.transform, PlacedModel::Traffic(variant)))
                } else if let Ok(b) = ctx.world().get::<&BuildingVariant>(e) {
                    let windows = ctx.world().get::<&WindowLight>(e).map_or(0.0, |w| w.0);
                    Some((t.transform, PlacedModel::Building(b.0, windows)))
                } else {
                    None
                }
            })
            .collect();

        // The time of day: this frame's sun and sky, how far the night lights are
        // on, and the lights themselves (none by day).
        let look = self.look();
        let glows = Glows::at(look.night);
        let lights = self.night_lights(ctx.world(), look.night);

        let textured_pipeline = self.textured_pipeline.expect("textured pipeline in init");
        let pipeline = self.pipeline.expect("pipeline created in init");
        let asphalt = self.asphalt.expect("asphalt texture created in init");
        let backdrop = self.backdrop_mesh.expect("backdrop mesh created in init");
        let backdrop_texture = self
            .backdrop_texture
            .expect("backdrop texture created in init");
        let backdrop_transform = self.backdrop_transform();
        let terrain = self.hills_mesh.expect("terrain mesh created in init");
        let terrain_transform = self.terrain_transform();
        let renderer = ctx.renderer();

        // The sun is sticky, and whatever is in effect at the frame's first draw
        // lights it (the sky pass, the shading and the shadow fit alike), so push
        // the clock's before anything is drawn. Lights last this frame only.
        renderer.set_sun_sky(&look.sky);
        renderer.begin_frame();
        for light in &lights {
            renderer.add_light(light);
        }

        // Distant skyline backdrop first: far ahead and locked to the
        // camera's XZ, so it sits behind the gameplay and in front of the gradient
        // sky, blended toward the horizon by the distance fog.
        renderer.set_pipeline(textured_pipeline);
        renderer.bind_texture(backdrop_texture);
        renderer.draw_mesh(backdrop, &backdrop_transform, &MaterialParams::default());

        // Textured pass: the asphalt road, then every textured model part (each
        // binds its own base-color texture).
        renderer.bind_texture(asphalt);
        for transform in &road_draws {
            renderer.draw_mesh(road, transform, &MaterialParams::default());
        }
        for (entity_transform, model) in &model_draws {
            for part in self.model_parts(*model) {
                if let Some(texture) = part.texture {
                    renderer.bind_texture(texture);
                    renderer.draw_mesh_matrix(
                        part.mesh,
                        entity_transform.to_matrix() * part.local,
                        &glows.material(part.glow, model.windows()),
                    );
                }
            }
        }

        // Untextured pass: the ground terrain first (it sits under/behind
        // everything; depth sorts it), then the guardrails and streetlights, then
        // any model part with no base-color texture (drawn on the Phong pipeline
        // with its vertex color).
        renderer.set_pipeline(pipeline);
        renderer.draw_mesh(terrain, &terrain_transform, &MaterialParams::default());
        for transform in &guardrail_draws {
            renderer.draw_mesh(guardrail, transform, &MaterialParams::default());
        }
        let lamp_head = glows.streetlamp();
        for transform in &streetlight_draws {
            renderer.draw_mesh(streetlight, transform, &MaterialParams::default());
            renderer.draw_mesh(streetlamp, transform, &lamp_head);
        }
        for (entity_transform, model) in &model_draws {
            for part in self.model_parts(*model) {
                if part.texture.is_none() {
                    renderer.draw_mesh_matrix(
                        part.mesh,
                        entity_transform.to_matrix() * part.local,
                        &glows.material(part.glow, model.windows()),
                    );
                }
            }
        }
        // 4. The HUD. Recorded last, but the engine flushes the overlay
        //    in its own orthographic pass at `submit`, after every 3D draw — so it
        //    composites on top of the scene regardless of record order.
        self.draw_hud(renderer);

        renderer.submit();
    }

    /// The parts of the model a placement draws: the player's car, a traffic-car
    /// variant, or a building prefab (each clamped to its loaded set).
    fn model_parts(&self, model: PlacedModel) -> &[ModelPart] {
        let model = match model {
            PlacedModel::Player => Some(&self.player_car),
            PlacedModel::Traffic(i) => pick_model(&self.traffic_cars, i),
            PlacedModel::Building(i, _) => pick_model(&self.buildings, i),
        };
        model.map_or(&[][..], |m| m.parts.as_slice())
    }

    /// The world transform for the ground terrain this frame: the sheet is
    /// baked in player-relative `Z`, so translating it to the player's `Z` keeps it
    /// camera-locked — the ground always fills the view and a stream/rebase never
    /// slides it.
    fn terrain_transform(&self) -> Transform {
        Transform::from_position(Vec3::new(0.0, 0.0, self.player_position().z))
    }

    /// The world transform for the skyline backdrop billboard this frame:
    /// a wide, tall quad placed [`BACKDROP_DIST`] units ahead of the player along
    /// the travel axis and **locked to the player's XZ** (centered on `x = 0`) so a
    /// world stream/rebase never shifts it — it reads as a fixed far skyline. Sits
    /// inside the camera far plane ([`CAMERA_FAR`](crate::config::CAMERA_FAR)) so
    /// it is not clipped.
    ///
    /// Drawn [`BACKDROP_SCALE`]× its authored size, scaled about the chase camera's
    /// eye height, so it covers the same part of the screen it was authored for.
    /// `scale.z` scales the depth of the mesh's curve along with it.
    fn backdrop_transform(&self) -> Transform {
        let player = self.player_position();
        let eye_y = PLAYER_Y + CHASE_HEIGHT;
        Transform {
            position: Vec3::new(
                0.0,
                eye_y + (BACKDROP_Y - eye_y) * BACKDROP_SCALE,
                player.z - BACKDROP_DIST,
            ),
            rotation: Quat::IDENTITY,
            scale: Vec3::new(BACKDROP_W, BACKDROP_H, 1.0) * BACKDROP_SCALE,
        }
    }
}

impl PlacedModel {
    /// How brightly this placement's windows are lit at night: a building's own
    /// [`WindowLight`], and `0` for a car (cars have no windows that glow).
    fn windows(self) -> f32 {
        match self {
            PlacedModel::Building(_, windows) => windows,
            PlacedModel::Player | PlacedModel::Traffic(_) => 0.0,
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
        }
    }

    /// The material a part that glows as `glow` is drawn with. `windows` is how
    /// brightly the part's building has its windows lit.
    fn material(&self, glow: Glow, windows: f32) -> MaterialParams {
        let emissive = match glow {
            Glow::None => return MaterialParams::default(),
            Glow::Headlamp => self.headlamp,
            Glow::TailLight => self.tail_light,
            Glow::Window => self.window.map(|c| c * windows),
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
}
