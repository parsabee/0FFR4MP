// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The **forest**: a Pacific Northwest wood filling the open ground of every
//! interchange, between the road, the road it crosses and their ramps, where
//! there would otherwise be bare grass.
//!
//! Its plants are Kenney's Nature Kit (CC0, the family of the city's models):
//! tall conifers for Douglas firs and hemlocks, young ones at the forest's
//! edge, salal, Oregon grape and sword ferns under them, and now and then a
//! nurse log, an old stump or a mossy boulder. The kit's bright stylised
//! palette is turned to a northwest wood's as they are loaded
//! ([`FOREST_COLORS`], [`FOREST_NEEDLES`]).
//!
//! # Where
//!
//! The ground is cut into a grid of squares [`FOREST_CELL`] across, along the
//! road and out across it. Each square has a place for a tree and two for
//! undergrowth, each somewhere in it and each there or not, chosen by a hash
//! of where the square is, so the same road always grows the same wood. A
//! place counts only on an interchange's levelled floor, on its ramps' side
//! (and on a two-way road beyond its other carriageway, whose ramps mirror
//! them), and only as far from every road there as its plant needs
//! ([`FOREST_ROOM`]): the road's deck, the crossing road, and each ramp. Tall
//! trees stand well back; the forest's edge is young trees and undergrowth,
//! so the roads and ramps stay in sight.
//!
//! # How it is drawn
//!
//! Not as models placed one by one: a dense wood is thousands of them. Each
//! plant's geometry is baked into the terrain chunk it stands in
//! ([`crate::scenery::terrain_geometry`]), on the same vertex-coloured
//! layout, so a chunk of forest is still the one draw it was as bare ground,
//! and it streams in and out with the ground, out as far as the hills.

use stickshift_math::glam::{DVec2, Vec3};

use crate::config::{
    FOREST_CELL, FOREST_COLORS, FOREST_FALLEN, FOREST_FALLEN_CHANCE, FOREST_FLOOR_FADE,
    FOREST_FLOOR_MARGIN, FOREST_NEEDLES, FOREST_ROOM, FOREST_SCALE, FOREST_TALL,
    FOREST_TREE_CHANCE, FOREST_UNDER, FOREST_UNDER_CHANCE, FOREST_YOUNG, GROUND_Y,
    INTERCHANGE_FLAT_HALF, INTERCHANGE_OPEN, INTERCHANGE_OPEN_BLEND, ROAD_WIDTH,
};
use crate::lanes::{self, Ramp};
use crate::rng::hash_u64;
use crate::road::{Crossing, Road, Side};
use crate::scenery::{terrain_geometry_under, Geometry, Lot};

/// The layers of the forest, from the canopy down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// Tall conifers.
    Tall = 0,
    /// Young conifers, at its edge.
    Young = 1,
    /// Ferns and bushes.
    Under = 2,
    /// Logs, stumps and boulders on its floor.
    Fallen = 3,
}

/// One of the forest's models, ready to bake: its vertices in its own units
/// (base at the origin, up `+Y`), each with its normal, its colour and
/// whether it is a conifer's needles (which take the tree's own green).
#[derive(Debug, Clone)]
struct Species {
    layer: Layer,
    vertices: Vec<(Vec3, Vec3, [f32; 3], bool)>,
    indices: Vec<u32>,
    /// How far out from its trunk it reaches, in its own units.
    radius: f32,
}

/// The forest's models, loaded once.
#[derive(Debug, Clone)]
pub(crate) struct Flora {
    species: Vec<Species>,
}

/// One plant: which species, where it stands on the road's plane, how it is
/// turned and sized, and its needles' green.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Plant {
    species: usize,
    at: DVec2,
    yaw: f32,
    scale: f32,
    needles: [f32; 3],
}

impl Flora {
    /// Load every model of the forest, each from where `path` finds it.
    pub(crate) fn load(path: impl Fn(&str) -> String) -> Self {
        let layers = [
            (Layer::Tall, &FOREST_TALL[..]),
            (Layer::Young, &FOREST_YOUNG[..]),
            (Layer::Under, &FOREST_UNDER[..]),
            (Layer::Fallen, &FOREST_FALLEN[..]),
        ];
        let species = layers
            .iter()
            .flat_map(|&(layer, names)| names.iter().map(move |name| (layer, name)))
            .map(|(layer, name)| {
                let scene = crate::files::import(&path(name))
                    .unwrap_or_else(|e| panic!("import forest model {name}: {e}"));
                Species::from_scene(layer, &scene)
            })
            .collect();
        Self { species }
    }

    /// The indices of its species in `layer`.
    fn of(&self, layer: Layer) -> Vec<usize> {
        (0..self.species.len())
            .filter(|&i| self.species[i].layer == layer)
            .collect()
    }
}

impl Species {
    /// A model's every mesh, put where its nodes put it and coloured for the
    /// wood by its material's name.
    fn from_scene(layer: Layer, scene: &stickshift_assets::SceneAsset) -> Self {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for (_, node) in scene.mesh_nodes() {
            let mesh = &scene.meshes[node.mesh.expect("a mesh node")];
            let name = mesh.material_name.as_deref().unwrap_or("");
            let needles = name.starts_with("leafs") && name != "leafsGreen";
            let factor = mesh.base_color_factor;
            let color = FOREST_COLORS
                .iter()
                .find(|(material, _)| *material == name)
                .map_or([factor[0], factor[1], factor[2]], |(_, color)| *color);
            // Needles take their own tree's green as they are baked.
            let color = if needles { FOREST_NEEDLES[0] } else { color };
            let base = vertices.len() as u32;
            for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
                let p = node.world.transform_point3(Vec3::from_array(*p));
                let n = node
                    .world
                    .transform_vector3(Vec3::from_array(*n))
                    .normalize_or_zero();
                vertices.push((p, n, color, needles));
            }
            indices.extend(mesh.indices.iter().map(|i| base + i));
        }
        let radius = vertices
            .iter()
            .map(|(p, ..)| p.x.hypot(p.z))
            .fold(0.0, f32::max);
        Self {
            layer,
            vertices,
            indices,
            radius,
        }
    }
}

/// The terrain chunk of `lot` ([`terrain_geometry_under`]), its ground's
/// colour where the grass is not as `soil` says, with the forest standing in
/// it baked in: its floor dark under the forest, and every plant, on the same
/// `[pos,normal,color]` layout, relative to the centreline at the lot's
/// middle.
pub(crate) fn forested_terrain(
    lot: Lot<'_>,
    flora: &Flora,
    soil: &dyn Fn(f64, f32, [f32; 3]) -> [f32; 3],
) -> Geometry {
    let ground = Clearings::near(lot);
    if ground.crossings.is_empty() {
        return crate::scenery::terrain_geometry(lot, soil);
    }
    let mut geometry = terrain_geometry_under(lot, &|s, x| ground.cover(s, f64::from(x)), soil);
    for plant in plants(lot, &ground, flora) {
        push_plant(&mut geometry, lot, &flora.species[plant.species], plant);
    }
    geometry
}

/// One plant's geometry, turned, sized and stood on the ground where it is.
fn push_plant(geometry: &mut Geometry, lot: Lot<'_>, species: &Species, plant: Plant) {
    let (bytes, indices) = geometry;
    let base = (bytes.len() / 36) as u32;
    let (sin, cos) = plant.yaw.sin_cos();
    let turn = |v: Vec3| Vec3::new(v.x * cos - v.z * sin, v.y, v.x * sin + v.z * cos);
    let origin = Vec3::from_array(lot.relative(plant.at, GROUND_Y - 0.05));
    for &(p, n, color, needles) in &species.vertices {
        let position = origin + turn(p) * plant.scale;
        let color = if needles { plant.needles } else { color };
        for f in position
            .to_array()
            .into_iter()
            .chain(turn(n).to_array())
            .chain(color)
        {
            bytes.extend_from_slice(&f.to_ne_bytes());
        }
    }
    indices.extend(species.indices.iter().map(|i| base + i));
}

/// The plants standing in `lot`: in each grid square whose places fall in it
/// (along the road), each place that has room for its plant.
fn plants(lot: Lot<'_>, ground: &Clearings<'_>, flora: &Flora) -> Vec<Plant> {
    let layers = [Layer::Tall, Layer::Young, Layer::Under, Layer::Fallen].map(|l| flora.of(l));
    let cell = f64::from(FOREST_CELL);
    let front = lot.back() + lot.length;
    let (first, last) = (
        (lot.back() / cell).floor() as i64,
        (front / cell).ceil() as i64,
    );
    let reach = (f64::from(INTERCHANGE_FLAT_HALF + lanes::far_centre()) / cell).ceil() as i64;
    let mut plants = Vec::new();
    for row in first..=last {
        for column in -reach..=reach {
            for place in 0..3u64 {
                let roll = Roll::new(row, column, place);
                let s = (row as f64 + roll.unit(1)) * cell;
                if !lot.holds(s) {
                    continue;
                }
                let x = (column as f64 + roll.unit(2)) * cell;
                let Some(room) = ground.room(s, x) else {
                    continue;
                };
                let layer = if place > 0 {
                    (roll.unit(3) < f64::from(FOREST_UNDER_CHANCE)).then_some(Layer::Under)
                } else if roll.unit(3) >= f64::from(FOREST_TREE_CHANCE) {
                    None
                } else if roll.unit(4) < f64::from(FOREST_FALLEN_CHANCE) {
                    Some(Layer::Fallen)
                } else if room >= f64::from(FOREST_ROOM[0]) {
                    Some(Layer::Tall)
                } else {
                    Some(Layer::Young)
                };
                let Some(layer) = layer else {
                    continue;
                };
                let species = &layers[layer as usize];
                let pick = species[roll.index(5, species.len())];
                let [least, most] = FOREST_SCALE[layer as usize];
                let scale = least + (most - least) * roll.unit(6) as f32;
                // Room for its reach, beyond the room its layer stands back.
                let needed = match layer {
                    Layer::Tall => FOREST_ROOM[0],
                    Layer::Young | Layer::Fallen => FOREST_ROOM[1],
                    Layer::Under => FOREST_ROOM[2],
                };
                let reach = flora.species[pick].radius * scale;
                if room < f64::from(needed.max(reach + 0.5)) {
                    continue;
                }
                let tint = 0.85 + 0.3 * roll.unit(8) as f32;
                plants.push(Plant {
                    species: pick,
                    at: lot.road.pose(s).beside(x),
                    yaw: (roll.unit(7) * std::f64::consts::TAU) as f32,
                    scale,
                    needles: FOREST_NEEDLES[roll.index(9, FOREST_NEEDLES.len())].map(|c| c * tint),
                });
            }
        }
    }
    plants
}

/// A place's rolls: independent numbers from a hash of which square and
/// which place in it.
struct Roll(u64);

impl Roll {
    fn new(row: i64, column: i64, place: u64) -> Self {
        Self(hash_u64(
            (row as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (column as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ place.wrapping_mul(0x1656_67B1_9E37_79F9)
                ^ 0xF0_4E57,
        ))
    }

    /// Its `k`th number, from `0` up to `1`.
    fn unit(&self, k: u64) -> f64 {
        (hash_u64(self.0 ^ k.wrapping_mul(0xD6E8_FEB8_6659_FD93)) >> 11) as f64
            / (1u64 << 53) as f64
    }

    /// Its `k`th number, as one of `n`.
    fn index(&self, k: u64, n: usize) -> usize {
        ((self.unit(k) * n as f64) as usize).min(n.saturating_sub(1))
    }
}

/// The interchanges near a stretch of road, and what stands on their open
/// ground: the crossing roads, and every ramp's path.
struct Clearings<'a> {
    road: &'a Road,
    crossings: Vec<Crossing>,
    /// Each ramp's centreline, a point every few units along it.
    ramps: Vec<Vec<DVec2>>,
}

/// How far from its centreline a crossing road reaches along the road, its
/// carriageway (or both, either side of its median) and its shoulders.
fn crossing_half() -> f64 {
    f64::from(lanes::median_x() + 0.5 * ROAD_WIDTH)
}

impl<'a> Clearings<'a> {
    /// The interchanges whose open ground reaches into `lot`.
    fn near(lot: Lot<'a>) -> Self {
        let road = lot.road;
        let reach = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        let (back, front) = (lot.back() - reach, lot.back() + lot.length + reach);
        let crossings: Vec<Crossing> = road
            .crossings()
            .filter(|c| c.s >= back && c.s <= front && c.s >= road.start())
            .copied()
            .collect();
        let shape = lanes::shape();
        let mut ramps = Vec::new();
        for c in &crossings {
            let mirror = lanes::mirror_line(road, c.s);
            let here = [(c.side, 0.0)];
            let mirrored = mirror.map(|m| (c.side.other(), 2.0 * f64::from(m)));
            for (side, moved) in here.into_iter().chain(mirrored) {
                for (ramp, there) in [
                    (Ramp::Exit, c.kind.has_exit()),
                    (Ramp::Entrance, c.kind.has_entrance()),
                ] {
                    if !there {
                        continue;
                    }
                    let steps = (shape.length / 2.0).ceil() as usize;
                    ramps.push(
                        (0..=steps)
                            .map(|i| {
                                let t = shape.length * i as f64 / steps as f64;
                                let p = lanes::ramp_point_on(c.kind, ramp, side, t);
                                lanes::frame(road, c, p.u, p.x + moved)
                            })
                            .collect(),
                    );
                }
            }
        }
        Self {
            road,
            crossings,
            ramps,
        }
    }

    /// How far the place `x` across the road at `s` is from the edge of the
    /// nearest road on an interchange's open ground (its deck, the crossing
    /// road, a ramp), if it is on that ground's levelled floor at all.
    fn room(&self, s: f64, x: f64) -> Option<f64> {
        let side = if x < 0.0 { Side::Left } else { Side::Right };
        if self.road.openness(s, side) < 0.999 || self.floor(s, x) < 1.0 {
            return None;
        }
        Some(self.clear(s, x))
    }

    /// How much the place `x` across the road at `s` is the forest's floor,
    /// `0` to `1`: on an interchange's levelled floor, fading out toward the
    /// hills and toward any road there.
    fn cover(&self, s: f64, x: f64) -> f32 {
        let side = if x < 0.0 { Side::Left } else { Side::Right };
        let open = f64::from(self.road.openness(s, side));
        let floor = self.floor(s, x);
        if open <= 0.0 || floor <= 0.0 {
            return 0.0;
        }
        let near = ((self.clear(s, x) - 0.5) / f64::from(FOREST_FLOOR_FADE)).clamp(0.0, 1.0);
        let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
        (smooth(open) * smooth(floor) * smooth(near)) as f32
    }

    /// How far into the levelled floor the place `x` across the road at `s`
    /// is, from where the forest's edge toward the hills fades out to where
    /// it is whole: `0` to `1`.
    fn floor(&self, s: f64, x: f64) -> f64 {
        let side = if x < 0.0 { Side::Left } else { Side::Right };
        let out = x.abs() - beyond(self.road, s, side);
        let edge = f64::from(INTERCHANGE_FLAT_HALF - FOREST_FLOOR_MARGIN);
        ((edge - out) / f64::from(FOREST_FLOOR_FADE)).clamp(0.0, 1.0)
    }

    /// How far the place `x` across the road at `s` is from the edge of the
    /// nearest road: its deck, the crossing roads near, their ramps.
    fn clear(&self, s: f64, x: f64) -> f64 {
        let road = self.road;
        let side = if x < 0.0 { Side::Left } else { Side::Right };
        let mut room = x.abs() - beyond(road, s, side) - f64::from(0.5 * ROAD_WIDTH);
        let at = road.pose(s).beside(x);
        for c in &self.crossings {
            let pose = road.pose(c.s);
            let right = pose.right();
            let forward = DVec2::new(-right.y, right.x);
            room = room.min((at - pose.at).dot(forward).abs() - crossing_half());
        }
        let ramp_half = f64::from(crate::config::RAMP_HALF);
        for path in &self.ramps {
            let nearest = path
                .windows(2)
                .map(|pair| distance_to_segment(at, pair[0], pair[1]))
                .fold(f64::INFINITY, f64::min);
            room = room.min(nearest - ramp_half);
        }
        room
    }
}

/// How far out from the centreline the road's own deck reaches on `side`,
/// beyond its middle: on a two-way road's median side, past its other
/// carriageway (whose own deck is as wide again).
fn beyond(road: &Road, s: f64, side: Side) -> f64 {
    if lanes::two_way(road, s) == Some(side) {
        f64::from(lanes::far_centre())
    } else {
        0.0
    }
}

/// How far `p` is from the segment from `a` to `b`.
fn distance_to_segment(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SEED;

    fn flora() -> Flora {
        Flora::load(|name| format!("{}/assets/{name}", env!("CARGO_MANIFEST_DIR")))
    }

    /// The plants of the chunks `length` long from `from` to `to` along
    /// `road`, each with how far along and across it stands and its layer.
    fn grown(
        road: &Road,
        flora: &Flora,
        from: f64,
        to: f64,
        length: f64,
    ) -> Vec<(f64, f64, Layer)> {
        let mut all = Vec::new();
        let mut back = from;
        while back < to {
            let lot = Lot {
                road,
                centre: back + 0.5 * length,
                length,
            };
            let ground = Clearings::near(lot);
            for plant in plants(lot, &ground, flora) {
                let (s, x) = road.locate(plant.at, lot.centre);
                assert!(lot.holds(s), "{s} out of its chunk");
                all.push((s, x, flora.species[plant.species].layer));
            }
            back += length;
        }
        all
    }

    #[test]
    fn a_wood_fills_each_interchanges_open_ground_clear_of_its_roads() {
        let flora = flora();
        let mut road = Road::new(SEED);
        road.extend_to(3000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        let reach = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        let wood = grown(&road, &flora, c.s - reach, c.s + reach, 24.0);
        let lot = Lot {
            road: &road,
            centre: c.s,
            length: 2.0 * reach,
        };
        let ground = Clearings::near(lot);
        let count = |layer: Layer| wood.iter().filter(|p| p.2 == layer).count();
        // Dense: a tree to every few squares of its ground, and undergrowth.
        assert!(
            count(Layer::Tall) > 400,
            "{} tall trees",
            count(Layer::Tall)
        );
        assert!(count(Layer::Young) > 50 && count(Layer::Under) > 1000);
        let cut = f64::from(crate::config::CROSSING_CUT_HALF + crate::config::CROSSING_CUT_BLEND);
        for &(s, x, layer) in &wood {
            // On the levelled floor of its ramps' side (or on the other, in
            // the cut the crossing road runs through), as far from every road
            // as its layer stands back.
            let side = if x < 0.0 { Side::Left } else { Side::Right };
            assert!(
                side == c.side || (s - c.s).abs() < cut,
                "{x} off the ramps' side"
            );
            let room = ground.room(s, x).expect("on the open floor");
            let needed = match layer {
                Layer::Tall => FOREST_ROOM[0],
                Layer::Young | Layer::Fallen => FOREST_ROOM[1],
                Layer::Under => FOREST_ROOM[2],
            };
            assert!(
                room >= f64::from(needed) - 1e-6,
                "{layer:?} {room} from a road"
            );
        }
        // And grown the same each time.
        assert_eq!(wood, grown(&road, &flora, c.s - reach, c.s + reach, 24.0));
        // Grown in other chunks, the same wood.
        let other = grown(&road, &flora, c.s - reach - 7.0, c.s + reach + 30.0, 31.0);
        for plant in &wood {
            assert!(other
                .iter()
                .any(|o| (o.0 - plant.0).abs() < 1e-6 && (o.1 - plant.1).abs() < 1e-6));
        }
    }

    #[test]
    fn away_from_the_interchanges_no_wood_grows() {
        let flora = flora();
        let mut road = Road::new(SEED);
        road.extend_to(3000.0, 0.5);
        let reach = f64::from(INTERCHANGE_OPEN + INTERCHANGE_OPEN_BLEND);
        let first = road.crossings().next().expect("an interchange").s;
        assert!(grown(&road, &flora, 0.0, first - reach - 24.0, 24.0).is_empty());
    }

    #[test]
    fn a_two_way_road_has_its_wood_both_sides() {
        let flora = flora();
        let mut road = Road::new(SEED).with_median();
        road.extend_to(3000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        let wood = grown(&road, &flora, c.s - 150.0, c.s + 150.0, 24.0);
        let far = f64::from(lanes::far_centre() + 0.5 * ROAD_WIDTH);
        // Beyond its other carriageway, on the median's side, too.
        assert!(wood.iter().any(|p| p.0 > 0.0 && p.1 > 0.0));
        assert!(wood.iter().filter(|p| p.1 < 0.0).count() > 100);
        assert!(wood.iter().filter(|p| p.1 < 0.0).all(|p| -p.1 > far));
    }

    #[test]
    fn the_wood_is_coloured_as_a_northwest_ones_is() {
        let flora = flora();
        // None of the kit's bright palette left: every colour as dark as a
        // wood's.
        for species in &flora.species {
            for &(_, _, color, _) in &species.vertices {
                assert!(
                    color.iter().all(|c| *c < 0.35),
                    "{color:?} brighter than the wood's"
                );
            }
        }
        // The tall trees' needles take one of the wood's greens.
        let tall = &flora.species[flora.of(Layer::Tall)[0]];
        assert!(tall.vertices.iter().any(|v| v.3));
        // And the floor under it is darker than the open valley's grass.
        let mut road = Road::new(SEED);
        road.extend_to(3000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        let lot = Lot {
            road: &road,
            centre: c.s,
            length: 48.0,
        };
        let ground = Clearings::near(lot);
        let deep = c.side.sign() * 90.0;
        assert!(ground.cover(c.s - 60.0, deep) > 0.99);
        assert_eq!(ground.cover(c.s - 60.0, 0.0), 0.0, "none on the road");
    }
}
