// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The roadside city: the districts the road runs through, what each lot of
//! road has beside it, and the far city band that draws it before it streams
//! in.
//!
//! # Districts
//!
//! The road runs through a district at a time, each [`DISTRICT_LENGTH`] long
//! or so ([`Districts`]): **downtown**, its towers packed close; **the city**,
//! its shops, offices and flats; **the suburbs**, houses on their lawns two
//! rows deep under the elevated road, with street trees between them; and
//! **the industrial district**, factories and warehouses on concrete, and in
//! their yards chimneys, tanks, water towers and stacks of containers. They
//! come in shuffled rounds of all four, so every run passes through most of
//! them, all drawn from the road's seed.
//!
//! Every model is Kenney's City Kit, all three kits at one scale
//! ([`crate::config::CITY_KIT_SCALE`]), and every one comes in each of its
//! kit's colourways (its own colour map, and two or three more): a colour
//! scheme picked per building.
//!
//! # Plots
//!
//! A district lays its side of the road out in plots, each a few lots long
//! ([`Layout::plot_lots`]), counted from where the district begins: the first
//! lot of each plot has the plot's buildings, the rest none. A plot has a front
//! row, its near face [`CITY_FRONT_NEAR`] from the centreline (give or take
//! [`CITY_JITTER`]), and may have a back row behind it. A building wider than
//! its plot is drawn smaller to fit. Every building faces the road. A plot is
//! left empty where an interchange keeps the ground clear on its side, or if
//! it would run on into the next district.
//!
//! # Why a far band
//!
//! The streamed world reaches [`SPAWN_AHEAD`] ahead. At road level the fog hides
//! whatever appears at that edge, but the renderer's fog hugs the ground (it is
//! nearly gone 20 units up), so a tall building streaming in would show its upper
//! floors appearing out of nothing. Open-world cities never let a building appear
//! from nothing: something cheaper always stands in its place first.
//!
//! Here the city is generated per lot from a hash, so the buildings a lot will
//! have are known long before it streams in. The band draws those buildings, the
//! real models at their real placements, from the first lot not yet streamed out
//! to [`FAR_CITY_AHEAD`] along the road. When a lot streams in, its entities
//! draw exactly what the band drew, so the hand-over changes nothing on screen.
//! The band is render-only: no entities and no physics, just draws.
//!
//! The band has a far end of its own, where its buildings first appear. There they
//! rise out of the ground over the last [`FAR_CITY_RISE`] units rather than pop
//! in: that far out a building is small, and it reads as the skyline coming up
//! over the horizon.
//!
//! The band starts where the stream has got to, not where it is configured to
//! reach, so it follows the Graphics menu's draw distance (which scales the
//! streaming reach); its own reach scales with the streaming reach too. It is
//! placed on the road, which carries the floating-origin rebase, so it stays
//! aligned across one.

use std::sync::Arc;

use stickshift_math::glam::{Quat, Vec2, Vec3};
use stickshift_math::Transform;
use stickshift_scene::StreamingConfig;

use crate::config::{
    CityKit, CityPicks, CITY_BLOCKS, CITY_FRONT_NEAR, CITY_JITTER, CITY_PLOT_GAP, DISTRICT_BLEND,
    DISTRICT_LENGTH, DOWNTOWN_BACK, DOWNTOWN_FRONT, FAR_CITY_AHEAD, FAR_CITY_RISE, GROUND_Y,
    INDUSTRIAL, INDUSTRY_BACK, INDUSTRY_FRONT, SPAWN_AHEAD, SUBURB_HOUSES, SUBURB_TREES,
};
use crate::game::CarRunner;
use crate::rng::{hash_u64, window_light_for_slot};
use crate::road::{Road, Side};

/// A kind of district the road runs through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum District {
    /// Towers packed close.
    Downtown,
    /// Shops, offices and flats, and now and then a tower.
    City,
    /// Houses on their lawns, with street trees.
    Suburbs,
    /// Factories and warehouses on concrete, and their yards.
    Industrial,
}

impl District {
    /// Every kind, in a fixed order.
    pub(crate) const ALL: [District; 4] = [
        District::Downtown,
        District::City,
        District::Suburbs,
        District::Industrial,
    ];

    /// How it lays its side of the road out.
    fn layout(self) -> &'static Layout {
        match self {
            District::Downtown => &DOWNTOWN,
            District::City => &CITY,
            District::Suburbs => &SUBURBS,
            District::Industrial => &INDUSTRY,
        }
    }

    /// How far the valley floor stays flat either side of the road: out past
    /// its back row, so every building stands on level ground.
    pub(crate) fn flat_half(self) -> f32 {
        self.layout().flat_half
    }

    /// The colour of its ground on the valley floor.
    pub(crate) fn ground(self) -> [f32; 3] {
        self.layout().ground
    }
}

/// How a district lays its side of the road out.
#[derive(Debug)]
struct Layout {
    /// How many lots a plot runs along the road.
    plot_lots: i64,
    /// The front row's buildings.
    front: CityPicks,
    /// The back row, if it has one: its buildings, how far its near face
    /// stands from the centreline, and in what share of plots, in percent.
    back: Option<(CityPicks, f32, u64)>,
    /// The share of plots, in percent, whose front row is a yard instead: a
    /// factory's, of chimneys, tanks, a water tower or containers.
    yards: u64,
    /// Whether a street tree stands between each plot and the next.
    trees: bool,
    /// How far the valley floor stays flat either side.
    flat_half: f32,
    /// The colour of its ground.
    ground: [f32; 3],
}

const DOWNTOWN: Layout = Layout {
    plot_lots: 2,
    front: DOWNTOWN_FRONT,
    back: Some((DOWNTOWN_BACK, 24.0, 85)),
    yards: 0,
    trees: false,
    flat_half: 36.0,
    ground: [0.31, 0.30, 0.28],
};

const CITY: Layout = Layout {
    plot_lots: 2,
    front: CITY_BLOCKS,
    back: Some((CITY_BLOCKS, 23.0, 55)),
    yards: 0,
    trees: false,
    flat_half: 36.0,
    ground: [0.20, 0.28, 0.17],
};

const SUBURBS: Layout = Layout {
    plot_lots: 2,
    front: SUBURB_HOUSES,
    back: Some((SUBURB_HOUSES, 22.0, 80)),
    yards: 0,
    trees: true,
    flat_half: 35.0,
    ground: [0.23, 0.33, 0.17],
};

const INDUSTRY: Layout = Layout {
    plot_lots: 3,
    front: INDUSTRY_FRONT,
    back: Some((INDUSTRY_BACK, 27.0, 75)),
    yards: 30,
    trees: false,
    flat_half: 44.0,
    ground: [0.29, 0.29, 0.28],
};

/// How many districts a road lays out from its start: enough for thousands of
/// kilometres.
const DISTRICTS: usize = 4096;

/// Where the first district begins: well behind any road.
const FIRST_START: f64 = -1.0e9;

/// The road's districts, end to end from its start ([`DISTRICT_LENGTH`] each,
/// give or take), their kinds in shuffled rounds of all four, the first
/// round's first the city. All drawn from the road's seed, so a road and its
/// districts are the same every time it is laid. Cheap to clone.
#[derive(Debug, Clone)]
pub(crate) struct Districts {
    /// Where each begins along the road.
    starts: Arc<[f64]>,
    /// Each one's kind.
    kinds: Arc<[District]>,
}

/// One district, and where it runs along the road.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stretch {
    /// Its kind.
    pub(crate) kind: District,
    /// Where it begins along the road...
    pub(crate) start: f64,
    /// ...and where the next does.
    pub(crate) end: f64,
}

impl Districts {
    /// The districts of the road laid from `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        let mut starts = Vec::with_capacity(DISTRICTS);
        let mut kinds: Vec<District> = Vec::with_capacity(DISTRICTS);
        let mut at = 0.0f64;
        let mut round = 0u64;
        while kinds.len() < DISTRICTS {
            // A round of all four, shuffled, not starting with the one the
            // last ended with.
            let mut order = District::ALL;
            for i in (1..order.len()).rev() {
                let h = hash_u64(seed ^ round.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ i as u64);
                order.swap(i, (h % (i as u64 + 1)) as usize);
            }
            if round == 0 {
                let city = order.iter().position(|k| *k == District::City).unwrap_or(0);
                order.swap(0, city);
            } else if kinds.last() == Some(&order[0]) {
                order.swap(0, 3);
            }
            for kind in order {
                let h =
                    hash_u64(seed ^ 0xD157_7C75 ^ (kinds.len() as u64).wrapping_mul(0x2545_F491));
                let unit = (h >> 11) as f64 / (1u64 << 53) as f64;
                let (short, long) = DISTRICT_LENGTH;
                let length = f64::from(short) + unit * f64::from(long - short);
                starts.push(if kinds.is_empty() { FIRST_START } else { at });
                kinds.push(kind);
                at += length;
            }
            round += 1;
        }
        Self {
            starts: starts.into(),
            kinds: kinds.into(),
        }
    }

    /// The district at `s` along the road.
    pub(crate) fn at(&self, s: f64) -> Stretch {
        let i = self.starts.partition_point(|start| *start <= s).max(1) - 1;
        Stretch {
            kind: self.kinds[i],
            start: self.starts[i],
            end: self.starts.get(i + 1).copied().unwrap_or(f64::INFINITY),
        }
    }

    /// How the ground at `s` blends between districts: the kind it is, the
    /// kind it blends toward, and how far, `0` to `0.5` at the boundary, over
    /// [`DISTRICT_BLEND`] either side of one.
    pub(crate) fn blend(&self, s: f64) -> (District, District, f32) {
        let here = self.at(s);
        let reach = f64::from(DISTRICT_BLEND);
        let to_end = here.end - s;
        let from_start = s - here.start;
        // Half and half at the boundary, easing to none `reach` from it.
        let smooth = |d: f64| {
            let u = (1.0 - d / reach).clamp(0.0, 1.0) as f32;
            0.5 * u * u * (3.0 - 2.0 * u)
        };
        if to_end < reach {
            (here.kind, self.at(here.end).kind, smooth(to_end))
        } else if from_start < reach && here.start > FIRST_START {
            (
                here.kind,
                self.at(here.start - 1.0).kind,
                smooth(from_start),
            )
        } else {
            (here.kind, here.kind, 0.0)
        }
    }

    /// How far the valley floor stays flat either side of the road at `s`,
    /// blended between districts.
    pub(crate) fn flat_half(&self, s: f64) -> f32 {
        let (here, there, t) = self.blend(s);
        here.flat_half() + (there.flat_half() - here.flat_half()) * t
    }

    /// The colour of the valley floor at `s`, blended between districts.
    pub(crate) fn ground(&self, s: f64) -> [f32; 3] {
        let (here, there, t) = self.blend(s);
        let (a, b) = (here.ground(), there.ground());
        [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * t)
    }
}

/// One of the city's models as loaded: where its colourways start among the
/// game's loaded models, how many there are, and its size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CityModel {
    /// Its kit.
    pub(crate) kit: &'static CityKit,
    /// Its file in the kit's folder.
    pub(crate) file: &'static str,
    /// Its own colour map's model, among the game's loaded ones; its
    /// colourways follow it.
    pub(crate) first: usize,
    /// How many colourways it comes in, its own included.
    pub(crate) colourways: usize,
    /// Half its width (along its `X`) and half its depth (along its `Z`), as
    /// fitted.
    pub(crate) half: Vec2,
    /// Its height, as fitted.
    pub(crate) height: f32,
    /// Whether it has windows that light at night.
    pub(crate) windows: bool,
}

/// The city's models as the game loaded them ([`CityModel`]), for placing them.
#[derive(Debug, Clone, Default)]
pub(crate) struct CityModels {
    /// Each one, in [`crate::config::CITY_MODELS`] order.
    pub(crate) models: Vec<CityModel>,
}

impl CityModels {
    /// The model of `kit` in `file`.
    fn find(&self, kit: &CityKit, file: &str) -> Option<&CityModel> {
        self.models
            .iter()
            .find(|m| m.kit.dir == kit.dir && m.file == file)
    }

    /// One of `picks`, by `roll`, weighted.
    fn pick(&self, picks: CityPicks, roll: u64) -> Option<&CityModel> {
        let total: u64 = picks.iter().map(|(_, _, w)| u64::from(*w)).sum();
        if total == 0 {
            return None;
        }
        let mut r = roll % total;
        for (kit, file, weight) in picks {
            let w = u64::from(*weight);
            if r < w {
                return self.find(kit, file);
            }
            r -= w;
        }
        None
    }
}

/// One thing standing beside the road: where it stands, which of the game's
/// loaded models it is, and how brightly its windows are lit at night.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoadsideBuilding {
    /// Its placement: on the ground, turned to face the road.
    pub(crate) transform: Transform,
    /// Index into the game's loaded city models (a [`CityModel`]'s colourway).
    pub(crate) prefab: usize,
    /// Window brightness at night (see [`crate::components::WindowLight`]).
    pub(crate) windows: f32,
}

/// A hash of `lot`, `side` and `salt`, salted with the road's `seed`.
fn roll(seed: u64, lot: i64, side: u64, salt: u64) -> u64 {
    hash_u64(
        seed.wrapping_mul(0xA24B_AED4_963E_E407)
            ^ (lot as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25)
            ^ (side << 56)
            ^ salt.wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
    )
}

/// What stands on `side` (`0` left, `1` right) of the road's `lot`, lots
/// being `interval` apart along the road, the city's models as `city` has
/// them: the buildings of the plot that begins at this lot, if one does (see
/// the [module docs](self)), and none on the plot's other lots, nor where the
/// ground is kept clear around an interchange ([`Road::kept_clear`]).
///
/// A pure function of its arguments and the road, independent of the lane
/// PRNG: the same lot and side give the same buildings whenever they are asked
/// for, which is what lets the far band draw them before they stream in.
pub(crate) fn roadside(
    lot: i64,
    side: u64,
    road: &Road,
    interval: f32,
    city: &CityModels,
) -> Vec<RoadsideBuilding> {
    let interval = f64::from(interval);
    let s = lot as f64 * interval;
    let stretch = road.districts().at(s);
    let layout = stretch.kind.layout();
    let plot = layout.plot_lots;
    // The district's lots: its first is the first at or past its start.
    let first = (stretch.start / interval).ceil().max(-1.0e12) as i64;
    let past = (stretch.end / interval).ceil().min(1.0e12) as i64;
    if (lot - first).rem_euclid(plot) != 0 || lot + plot > past {
        return Vec::new();
    }
    let road_side = if side == 0 { Side::Left } else { Side::Right };
    if (lot..lot + plot).any(|l| road.kept_clear(l as f64 * interval, road_side)) {
        return Vec::new();
    }
    let centre = (lot as f64 + 0.5 * (plot - 1) as f64) * interval;
    let sign: f32 = if side == 0 { -1.0 } else { 1.0 };
    // Beyond a two-way road's other carriageway, on its median's side.
    let beyond = match crate::lanes::two_way(road, centre) {
        Some(median) if median == road_side => crate::lanes::far_centre(),
        _ => 0.0,
    };
    // Along a stretch of two lanes, in by the lane that is gone.
    let nearer = if crate::lanes::narrowed_on(road, centre, road_side) {
        crate::config::LANE_WIDTH
    } else {
        0.0
    };
    let room = plot as f32 * interval as f32 - CITY_PLOT_GAP;
    let seed = road.seed();
    let mut out = Vec::new();
    // Stand `model` in colourway `roll` with its near face `near` from the
    // centreline, `along` from the plot's middle, `up` off the ground, drawn
    // smaller to fit the plot if it must.
    let mut place =
        |model: &CityModel, colourway: u64, near: f32, along: f32, up: f32, row: u64| {
            let fit = (room / (2.0 * model.half.x)).min(1.0);
            let across = sign * (near + beyond - nearer + model.half.y * fit);
            let at = centre + f64::from(along);
            let pose = road.pose(at);
            let facing = Road::rotation(pose.theta)
                * Quat::from_rotation_y(-sign * std::f32::consts::FRAC_PI_2);
            let mut position = road.world(pose.beside(f64::from(across)), GROUND_Y);
            position.y += up;
            out.push(RoadsideBuilding {
                transform: Transform {
                    position,
                    rotation: facing,
                    scale: Vec3::splat(fit),
                },
                prefab: model.first + (colourway % model.colourways as u64) as usize,
                windows: if model.windows {
                    window_light_for_slot(lot, side * 8 + row)
                } else {
                    0.0
                },
            });
        };
    let jitter = |salt: u64| (roll(seed, lot, side, salt) % 1000) as f32 / 1000.0 * CITY_JITTER;

    // The front row: a building, or a yard.
    let yard = roll(seed, lot, side, 1) % 100 < layout.yards;
    if yard {
        yard_props(city, roll(seed, lot, side, 2), room, &mut place);
    } else if let Some(model) = city.pick(layout.front, roll(seed, lot, side, 3)) {
        place(
            model,
            roll(seed, lot, side, 4),
            CITY_FRONT_NEAR + jitter(5),
            0.0,
            0.0,
            0,
        );
    }
    // The back row.
    if let Some((picks, near, share)) = layout.back {
        if roll(seed, lot, side, 6) % 100 < share {
            if let Some(model) = city.pick(picks, roll(seed, lot, side, 7)) {
                place(
                    model,
                    roll(seed, lot, side, 8),
                    near + jitter(9),
                    0.0,
                    0.0,
                    1,
                );
            }
        }
    }
    // A street tree, where this plot gives way to the next, just in front of
    // the row.
    if layout.trees {
        if let Some(model) = city.pick(SUBURB_TREES, roll(seed, lot, side, 10)) {
            let along = 0.5 * plot as f32 * interval as f32;
            place(
                model,
                0,
                CITY_FRONT_NEAR - 0.1 - 2.0 * model.half.y,
                along,
                0.0,
                2,
            );
        }
    }
    out
}

/// A factory's yard in the front row of a plot `room` long, its props picked
/// by `roll` and stood with `place` (as [`roadside`]'s): tanks, chimneys, a
/// water tower, or a stack of containers.
fn yard_props(
    city: &CityModels,
    roll: u64,
    room: f32,
    place: &mut impl FnMut(&CityModel, u64, f32, f32, f32, u64),
) {
    let model = |file: &str| city.find(&INDUSTRIAL, file);
    let near = CITY_FRONT_NEAR + 1.0;
    let quarter = 0.25 * room;
    let colourway = roll >> 8;
    match roll % 4 {
        0 => {
            if let Some(tank) = model("detail-tank-large.glb") {
                place(tank, colourway, near, -quarter, 0.0, 0);
            }
            if let Some(tank) = model("detail-tank.glb") {
                place(tank, colourway, near, quarter, 0.0, 0);
            }
        }
        1 => {
            if let Some(tower) = model("chimney-large.glb") {
                place(tower, colourway, near, -quarter, 0.0, 0);
            }
            if let Some(stack) = model("chimney-medium.glb") {
                place(stack, colourway, near, quarter, 0.0, 0);
            }
        }
        2 => {
            if let Some(tower) = model("water-tower.glb") {
                place(tower, colourway, near, -quarter, 0.0, 0);
            }
            if let Some(tank) = model("detail-tank.glb") {
                place(tank, colourway, near, quarter, 0.0, 0);
            }
        }
        _ => {
            // Three containers side by side, and two on top.
            let files = [
                "shipping-container-a.glb",
                "shipping-container-b.glb",
                "shipping-container-c.glb",
            ];
            for (i, layer) in [(0..3, 0.0f32), (0..2, 1.0)].into_iter().enumerate() {
                let (count, height) = layer;
                for n in count {
                    let file = files[(roll as usize >> (4 + 2 * (n + 3 * i))) % 3];
                    if let Some(box_) = model(file) {
                        let along = (n as f32 - 1.0 + 0.5 * height) * 2.0 * box_.half.x * 1.15;
                        place(box_, 0, near, along, height * box_.height, 0);
                    }
                }
            }
        }
    }
}

/// A building of the far city band, as drawn this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FarBuilding {
    /// The lot it belongs to. The render pass draws the building alone; the
    /// tests match a band building to the entity its lot streams in.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) slot: i64,
    /// The building, its height scaled down by however far it has yet to rise.
    pub(crate) building: RoadsideBuilding,
}

impl CarRunner {
    /// The far city band this frame: the buildings of every lot beyond the
    /// streamed edge, out to the band's reach along the road, under the
    /// streaming `config` in effect.
    pub(crate) fn far_city(&self, config: StreamingConfig) -> Vec<FarBuilding> {
        let scale = config.spawn_ahead / SPAWN_AHEAD;
        let (reach, rise) = (FAR_CITY_AHEAD * scale, FAR_CITY_RISE * scale);
        let interval = f64::from(config.spawn_interval);

        let mut band = Vec::new();
        for slot in self.next_lot.. {
            let ahead = (slot as f64 * interval - self.s) as f32;
            if ahead > reach {
                break;
            }
            // Fully up until the last `rise` units of the reach, then lower and
            // lower toward its end.
            let t = ((ahead - (reach - rise)) / rise).clamp(0.0, 1.0);
            let height = 1.0 - t * t * (3.0 - 2.0 * t);
            if height <= 0.0 {
                continue;
            }
            for side in 0..2u64 {
                for mut building in
                    roadside(slot, side, &self.road, config.spawn_interval, &self.city)
                {
                    building.transform.scale.y *= height;
                    band.push(FarBuilding { slot, building });
                }
            }
        }
        band
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn districts_run_end_to_end_in_rounds_of_all_four_and_the_same_every_time() {
        let districts = Districts::new(17);
        assert_eq!(
            districts.at(0.0).kind,
            District::City,
            "the run begins in the city"
        );
        let mut s = 0.0;
        let mut seen = Vec::new();
        for _ in 0..40 {
            let here = districts.at(s);
            assert!(here.start <= s && s < here.end);
            let length = here.end - here.start.max(0.0);
            if here.start > FIRST_START {
                let (short, long) = DISTRICT_LENGTH;
                assert!(
                    length >= f64::from(short) - 1e-6 && length <= f64::from(long) + 1e-6,
                    "{length}"
                );
            }
            if let Some(last) = seen.last() {
                assert_ne!(*last, here.kind, "never the same twice running");
            }
            seen.push(here.kind);
            s = here.end;
        }
        for round in seen.chunks(4).take(9) {
            for kind in District::ALL {
                assert!(round.contains(&kind), "{kind:?} in every round: {round:?}");
            }
        }
        // The same seed lays the same districts; another, others.
        let again = Districts::new(17);
        let other = Districts::new(18);
        let kinds = |d: &Districts| {
            (0..40)
                .map(|i| d.at(f64::from(i) * 500.0).kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(&districts), kinds(&again));
        assert_ne!(kinds(&districts), kinds(&other));
    }

    #[test]
    fn the_ground_blends_between_districts_and_is_each_ones_own_away_from_a_boundary() {
        let districts = Districts::new(3);
        let first = districts.at(0.0);
        let next = districts.at(first.end).kind;
        let middle = 0.5 * (first.end - f64::from(DISTRICT_BLEND));
        assert_eq!(districts.ground(middle), first.kind.ground());
        assert_eq!(districts.flat_half(middle), first.kind.flat_half());
        // At the boundary, half and half, both sides alike.
        let half = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|c| 0.5 * (a[c] + b[c]));
        for s in [first.end - 1e-6, first.end + 1e-6] {
            let ground = districts.ground(s);
            let want = half(first.kind.ground(), next.ground());
            assert!(
                (0..3).all(|c| (ground[c] - want[c]).abs() < 1e-3),
                "{ground:?} {want:?}"
            );
        }
        // And it moves steadily from one to the other.
        let mut last = districts.flat_half(first.end - f64::from(DISTRICT_BLEND));
        let step = if next.flat_half() > first.kind.flat_half() {
            1.0
        } else {
            -1.0
        };
        let mut s = first.end - f64::from(DISTRICT_BLEND);
        while s < first.end + f64::from(DISTRICT_BLEND) {
            let flat = districts.flat_half(s);
            assert!((flat - last) * step >= -1e-4, "steady at {s}");
            last = flat;
            s += 2.0;
        }
    }

    #[test]
    fn every_back_row_stands_on_its_districts_level_ground_behind_its_front_row() {
        for kind in District::ALL {
            let layout = kind.layout();
            if let Some((_, near, _)) = layout.back {
                assert!(near > CITY_FRONT_NEAR + CITY_JITTER, "{kind:?}");
                assert!(layout.flat_half > near + CITY_JITTER, "{kind:?}");
            }
        }
    }
}
