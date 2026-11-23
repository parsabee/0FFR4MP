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
//! **the industrial district**, factories and warehouses set well back across
//! a field, and in their yards chimneys, tanks, water towers and stacks of
//! containers, kept well along the road from the other districts. They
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
//! row, its near face [`Layout::front_near`] from the centreline (give or take
//! [`CITY_JITTER`]), and may have a back row behind it. A building wider than
//! its plot is drawn smaller to fit: as long as the plot is where it stands,
//! which on the inside of a curve is shorter than along the road. Every
//! building faces the road. A plot is left empty where an interchange keeps
//! the ground clear on its side, if it would run on into the next district,
//! or within [`Layout::keep_off`] of either end of its own.
//!
//! In the industrial district, the field between the road and the
//! factories has something lying about in it now and then ([`field_props`]),
//! its kept-off ends too, clear of where its ground blends into the next
//! district's.
//!
//! # Walls
//!
//! A road on the ground is walled off from the city ([`wall_at`]): by the
//! suburbs' houses with brick, all along the industrial district with iron,
//! and everywhere else with the grey wall ([`Wall`]).
//!
//! # Dirt
//!
//! Where buildings stand, the grass is worn away ([`Dirt`]): a patch round
//! each plot's buildings, or each building's in a district of lawns, a little
//! past them, its edge ragged and soft. The patches come from the same plots
//! as the buildings, so the ground under every building is dirt, and they are
//! coloured into the terrain's own vertices, so they cost no draws.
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
    CityKit, CityPicks, CITY_BLOCKS, CITY_FRONT_NEAR, CITY_JITTER, CITY_PLOT_GAP, DIRT_COLOR,
    DIRT_CORNER, DIRT_FADE, DIRT_GRAIN, DIRT_RAGGED, DISTRICT_BLEND, DISTRICT_LENGTH,
    DOWNTOWN_BACK, DOWNTOWN_FRONT, FAR_CITY_AHEAD, FAR_CITY_RISE, FIELD_DIRT_MARGIN, FIELD_GAP,
    FIELD_NEAR, FIELD_SHARE, GROUND_Y, INDUSTRIAL, INDUSTRY_BACK, INDUSTRY_BACK_NEAR,
    INDUSTRY_FRONT, INDUSTRY_FRONT_NEAR, INDUSTRY_KEEP_OFF, RETRO, SPAWN_AHEAD, SUBURB_HOUSES,
    SUBURB_TREES, WALL_BRICK_SHARES, WALL_FACTORY_SHARES,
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
    /// Factories and warehouses, set well back, and their yards.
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
    /// The front row's buildings...
    front: CityPicks,
    /// ...and how far their near faces stand from the centreline, at least.
    front_near: f32,
    /// The back row, if it has one: its buildings, how far its near face
    /// stands from the centreline, and in what share of plots, in percent.
    back: Option<(CityPicks, f32, u64)>,
    /// The share of plots, in percent, whose front row is a yard instead: a
    /// factory's, of chimneys, tanks, a water tower or containers.
    yards: u64,
    /// Whether a street tree stands between each plot and the next.
    trees: bool,
    /// The share of plots, in percent, with something lying about in the
    /// field before the front row ([`field_props`]), its kept-off ends too.
    field: u64,
    /// How far along the road its plots keep from where it meets the next
    /// district either end: its factories from the rest of the city.
    keep_off: f64,
    /// Its dirt: a patch around each plot's buildings, or each building's,
    /// reaching this far past them.
    dirt: (DirtPatches, f32),
    /// How far the valley floor stays flat either side.
    flat_half: f32,
    /// The colour of its ground.
    ground: [f32; 3],
}

/// Where a district's ground is dirt ([`Dirt`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirtPatches {
    /// Around each plot's buildings together: built-up ground.
    Plot,
    /// Around each building on its own, with grass between: houses on their
    /// lawns.
    Each,
}

const DOWNTOWN: Layout = Layout {
    plot_lots: 2,
    front: DOWNTOWN_FRONT,
    front_near: CITY_FRONT_NEAR,
    back: Some((DOWNTOWN_BACK, 24.0, 85)),
    yards: 0,
    trees: false,
    field: 0,
    keep_off: 0.0,
    dirt: (DirtPatches::Plot, 3.0),
    flat_half: 36.0,
    ground: [0.21, 0.27, 0.17],
};

const CITY: Layout = Layout {
    plot_lots: 2,
    front: CITY_BLOCKS,
    front_near: CITY_FRONT_NEAR,
    back: Some((CITY_BLOCKS, 23.0, 55)),
    yards: 0,
    trees: false,
    field: 0,
    keep_off: 0.0,
    dirt: (DirtPatches::Plot, 3.0),
    flat_half: 36.0,
    ground: [0.20, 0.28, 0.17],
};

const SUBURBS: Layout = Layout {
    plot_lots: 2,
    front: SUBURB_HOUSES,
    front_near: CITY_FRONT_NEAR,
    back: Some((SUBURB_HOUSES, 22.0, 80)),
    yards: 0,
    trees: true,
    field: 0,
    keep_off: 0.0,
    dirt: (DirtPatches::Each, 1.5),
    flat_half: 35.0,
    ground: [0.23, 0.33, 0.17],
};

const INDUSTRY: Layout = Layout {
    plot_lots: 3,
    front: INDUSTRY_FRONT,
    front_near: INDUSTRY_FRONT_NEAR,
    back: Some((INDUSTRY_BACK, INDUSTRY_BACK_NEAR, 75)),
    yards: 30,
    trees: false,
    field: FIELD_SHARE,
    keep_off: INDUSTRY_KEEP_OFF,
    dirt: (DirtPatches::Plot, 4.0),
    flat_half: 58.0,
    ground: [0.24, 0.27, 0.16],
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
    /// Which of its plot's rows it is in: `0` the front, `1` the back, `2`
    /// a street tree, `3` the field before the factories. The render pass
    /// draws a building alone; the tests tell them apart by it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) row: u64,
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

/// One thing a plot stands beside the road, in the road's own terms.
#[derive(Debug, Clone, Copy)]
struct Placed {
    /// Its model.
    model: CityModel,
    /// Which of its colourways, before wrapping to how many it comes in.
    colourway: u64,
    /// Where its middle is along the road.
    at: f64,
    /// How far its middle is from the centreline, negative on the left.
    across: f32,
    /// How far along the road it reaches either side of its middle, in the
    /// road's own length (`at`'s), which is shorter than its width on the
    /// outside of a curve and longer on its inside.
    reach: f64,
    /// How much smaller than its kit it is drawn, to fit its plot.
    fit: f32,
    /// How far above the ground it stands.
    up: f32,
    /// Which of the plot's rows it is in: `0` the front, `1` the back, `2`
    /// the street tree where the plot gives way to the next.
    row: u64,
}

/// What a plot stands beside the road: the district's kind, and each thing.
#[derive(Debug)]
struct Plot {
    /// The kind of district it is in.
    kind: District,
    /// What stands on it.
    placed: Vec<Placed>,
}

/// How much longer the road is `across` from its centreline than along it,
/// about `s`: more on the outside of a curve, less on its inside.
fn stretch(road: &Road, s: f64, across: f32) -> f64 {
    let across = f64::from(across);
    road.pose(s - 0.5)
        .beside(across)
        .distance(road.pose(s + 0.5).beside(across))
}

/// The plot that begins at the road's `lot` on `side` (`0` left, `1` right),
/// lots being `interval` apart along the road, the city's models as `city`
/// has them, if one begins there: the district's lots in plots of
/// [`Layout::plot_lots`] from its first, none where an interchange keeps the
/// ground clear ([`Road::kept_clear`]) or where the plot would run into the
/// next district, nor within [`Layout::keep_off`] of either end of its own.
fn plot(lot: i64, side: u64, road: &Road, interval: f32, city: &CityModels) -> Option<Plot> {
    let interval = f64::from(interval);
    let s = lot as f64 * interval;
    let stretch_of = road.districts().at(s);
    let layout = stretch_of.kind.layout();
    let plot = layout.plot_lots;
    // The district's lots: its first is the first at or past its start.
    let first = (stretch_of.start / interval).ceil().max(-1.0e12) as i64;
    let past = (stretch_of.end / interval).ceil().min(1.0e12) as i64;
    if (lot - first).rem_euclid(plot) != 0 || lot + plot > past {
        return None;
    }
    let ends = (lot + plot) as f64 * interval;
    // Within its kept-off ends, no buildings; in a field, its things still,
    // clear of where the ground blends into the next district's.
    let kept_off =
        s < stretch_of.start + layout.keep_off || ends > stretch_of.end - layout.keep_off;
    let blend = f64::from(DISTRICT_BLEND);
    if kept_off
        && (layout.field == 0 || s < stretch_of.start + blend || ends > stretch_of.end - blend)
    {
        return None;
    }
    let road_side = if side == 0 { Side::Left } else { Side::Right };
    if (lot..lot + plot).any(|l| road.kept_clear(l as f64 * interval, road_side)) {
        return None;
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
    let mut placed = Vec::new();
    // Stand `model` in colourway `colourway` with its near face `near` from
    // the centreline, `along` from the plot's middle (in the road's length),
    // `up` off the ground, in `share` of the plot's room: drawn smaller to
    // fit it if it must, as long as the plot is where the model stands,
    // which on the inside of a curve is shorter than along the road.
    let mut place = |model: &CityModel,
                     colourway: u64,
                     near: f32,
                     along: f64,
                     up: f32,
                     row: u64,
                     share: f32| {
        let near = near + beyond - nearer;
        let far = near + 2.0 * model.half.y;
        let squeeze =
            stretch(road, centre, sign * near).min(stretch(road, centre, sign * far)) as f32;
        let fit = (share * room * squeeze / (2.0 * model.half.x)).min(1.0);
        let across = sign * (near + model.half.y * fit);
        placed.push(Placed {
            model: *model,
            colourway,
            at: centre + along,
            across,
            reach: f64::from(model.half.x * fit) / stretch(road, centre, across),
            fit,
            up,
            row,
        });
    };
    let jitter = |salt: u64| (roll(seed, lot, side, salt) % 1000) as f32 / 1000.0 * CITY_JITTER;

    // Something lying about in the field before the front row, or where
    // there is none, as far back as the back row would stand.
    if roll(seed, lot, side, 11) % 100 < layout.field {
        let far = match layout.back {
            Some((_, back, _)) if kept_off => back,
            _ => layout.front_near - FIELD_GAP,
        };
        let out = |a: f32| stretch(road, centre, sign * (a + beyond - nearer)) as f32;
        let squeeze = out(FIELD_NEAR).min(out(far));
        field_props(
            city,
            roll(seed, lot, side, 12),
            (FIELD_NEAR, far),
            room,
            squeeze,
            &mut place,
        );
    }
    if kept_off {
        return Some(Plot {
            kind: stretch_of.kind,
            placed,
        });
    }
    // The front row: a building, or a yard.
    let yard = roll(seed, lot, side, 1) % 100 < layout.yards;
    if yard {
        let near = layout.front_near + 1.0;
        let out = |a: f32| stretch(road, centre, sign * (near + beyond - nearer + a)) as f32;
        let squeeze = out(0.0).min(out(YARD_DEPTH));
        yard_props(
            city,
            roll(seed, lot, side, 2),
            near,
            room,
            squeeze,
            &mut place,
        );
    } else if let Some(model) = city.pick(layout.front, roll(seed, lot, side, 3)) {
        place(
            model,
            roll(seed, lot, side, 4),
            layout.front_near + jitter(5),
            0.0,
            0.0,
            0,
            1.0,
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
                    1.0,
                );
            }
        }
    }
    // A street tree, where this plot gives way to the next, just in front of
    // the row.
    if layout.trees {
        if let Some(model) = city.pick(SUBURB_TREES, roll(seed, lot, side, 10)) {
            // In the fall's colours: which, by a roll of its own.
            place(
                model,
                roll(seed, lot, side, 11),
                layout.front_near - 0.1 - 2.0 * model.half.y,
                0.5 * plot as f64 * interval,
                0.0,
                2,
                1.0,
            );
        }
    }
    Some(Plot {
        kind: stretch_of.kind,
        placed,
    })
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
    let Some(plot) = plot(lot, side, road, interval, city) else {
        return Vec::new();
    };
    let sign: f32 = if side == 0 { -1.0 } else { 1.0 };
    plot.placed
        .iter()
        .map(|p| {
            let pose = road.pose(p.at);
            let facing = Road::rotation(pose.theta)
                * Quat::from_rotation_y(-sign * std::f32::consts::FRAC_PI_2);
            let mut position = road.world(pose.beside(f64::from(p.across)), GROUND_Y);
            position.y += p.up;
            RoadsideBuilding {
                transform: Transform {
                    position,
                    rotation: facing,
                    scale: Vec3::splat(p.fit),
                },
                prefab: p.model.first + (p.colourway % p.model.colourways as u64) as usize,
                windows: if p.model.windows {
                    window_light_for_slot(lot, side * 8 + p.row)
                } else {
                    0.0
                },
                row: p.row,
            }
        })
        .collect()
}

/// The wall beside a lot of road on the ground, between it and the city.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Wall {
    /// The grey wall: downtown, in the city, and wherever no house stands.
    Plain,
    /// Brick, by the suburbs' houses: the plain wall...
    Brick,
    /// ...the taller one...
    BrickTall,
    /// ...and the broken one.
    BrickBroken,
    /// Iron, by the factories: the fence on its posts...
    Fence,
    /// ...and the grates.
    Grate,
}

impl Wall {
    /// Every wall, in [`crate::config::WALL_ASSETS`]'s order.
    pub(crate) const ALL: [Wall; 6] = [
        Wall::Plain,
        Wall::Brick,
        Wall::BrickTall,
        Wall::BrickBroken,
        Wall::Fence,
        Wall::Grate,
    ];
}

// A wall's file for each wall, in its order.
const _: () = assert!(Wall::ALL.len() == crate::config::WALL_ASSETS.len());

/// The wall beside the road's `lot` on `side` (`0` left, `1` right), lots
/// `interval` apart, the city's models as `city` has them: iron all along
/// the industrial district ([`WALL_FACTORY_SHARES`]), brick by the suburbs'
/// houses ([`WALL_BRICK_SHARES`]), mostly the plain brick wall, and the grey
/// wall everywhere else (downtown, the city, and wherever no house stands).
/// Each lot's picked by a [`roll`] of it, so the same road always has the
/// same walls.
pub(crate) fn wall_at(lot: i64, side: u64, road: &Road, interval: f32, city: &CityModels) -> Wall {
    let step = f64::from(interval);
    let stretch_of = road.districts().at(lot as f64 * step);
    let pick = |walls: &[Wall], shares: &[u64]| {
        let total: u64 = shares.iter().sum();
        let mut r = roll(road.seed(), lot, side, 20) % total.max(1);
        for (wall, share) in walls.iter().zip(shares) {
            if r < *share {
                return *wall;
            }
            r -= share;
        }
        walls[0]
    };
    match stretch_of.kind {
        District::Industrial => return pick(&[Wall::Fence, Wall::Grate], &WALL_FACTORY_SHARES),
        District::Downtown | District::City => return Wall::Plain,
        District::Suburbs => {}
    }
    // Brick where the plot this lot is on has houses.
    let layout = stretch_of.kind.layout();
    let first = (stretch_of.start / step).ceil().max(-1.0e12) as i64;
    let start = first + (lot - first).div_euclid(layout.plot_lots) * layout.plot_lots;
    let built = plot(start, side, road, interval, city)
        .is_some_and(|plot| plot.placed.iter().any(|p| p.row < 2));
    if built {
        pick(
            &[Wall::Brick, Wall::BrickTall, Wall::BrickBroken],
            &WALL_BRICK_SHARES,
        )
    } else {
        Wall::Plain
    }
}

/// How deep a factory's yard is, out from its near edge, at most: its deepest
/// prop's depth.
const YARD_DEPTH: f32 = 11.0;

/// A factory's yard in the front row of a plot `room` long, its near edge
/// `near` from the centreline, the plot `squeeze` times as long out there as
/// along the road: its props picked by `roll` and stood with `place` (as
/// [`plot`]'s): tanks, chimneys, a water tower, or a stack of containers.
fn yard_props(
    city: &CityModels,
    roll: u64,
    near: f32,
    room: f32,
    squeeze: f32,
    place: &mut impl FnMut(&CityModel, u64, f32, f64, f32, u64, f32),
) {
    let model = |file: &str| city.find(&INDUSTRIAL, file);
    // Two props, each in its half of the plot...
    let quarter = f64::from(0.25 * room);
    let colourway = roll >> 8;
    let pair = match roll % 4 {
        0 => Some(("detail-tank-large.glb", "detail-tank.glb")),
        1 => Some(("chimney-large.glb", "chimney-medium.glb")),
        2 => Some(("water-tower.glb", "detail-tank.glb")),
        _ => None,
    };
    match pair {
        Some((first, second)) => {
            for (file, along) in [(first, -quarter), (second, quarter)] {
                if let Some(prop) = model(file) {
                    place(prop, colourway, near, along, 0.0, 0, 0.5);
                }
            }
        }
        // ...or a stack of containers.
        None => {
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
                        let along = f64::from(along / squeeze.max(0.1));
                        place(box_, 0, near, along, height * box_.height, 0, 1.0 / 3.0);
                    }
                }
            }
        }
    }
}

/// Something lying about in a field beside the road, picked by `roll`: on a
/// plot `room` long, between `near` and `far` from the centreline (its near
/// side and its far side), the plot `squeeze` times as long out there as
/// along the road, stood with `place` (as [`plot`]'s): a stack of pallets,
/// planks or girders, a pile of bricks, concrete blocks, a pair of barriers,
/// a skip, a shipping container, a parked lorry, a solar array or a wind
/// turbine. As the road's [`roll`]s pick it, here and there.
fn field_props(
    city: &CityModels,
    roll: u64,
    (near, far): (f32, f32),
    room: f32,
    squeeze: f32,
    place: &mut impl FnMut(&CityModel, u64, f32, f64, f32, u64, f32),
) {
    let retro = |file: &str| city.find(&RETRO, file);
    let industrial = |file: &str| city.find(&INDUSTRIAL, file);
    let container = [
        "shipping-container-a.glb",
        "shipping-container-b.glb",
        "shipping-container-c.glb",
    ][(roll >> 40) as usize % 3];
    let high = 2 + (roll >> 44) % 2;
    // Each choice: its model, how many side by side, how many high, and how
    // often it is picked against the rest.
    let choices = [
        (retro("pallet.glb"), 2, high, 3),
        (retro("planks.glb"), 1, 2, 2),
        (retro("detail-bricks-type-a.glb"), 2, 1, 2),
        (retro("detail-block.glb"), 2, 1, 2),
        (retro("detail-barrier-strong-type-a.glb"), 2, 1, 1),
        (retro("detail-beam.glb"), 2, 2, 1),
        (retro("detail-dumpster-closed.glb"), 1, 1, 2),
        (industrial(container), 1, 1, 2),
        (retro("truck-grey.glb"), 1, 1, 1),
        (industrial("solar-panel-landscape-group.glb"), 1, 1, 2),
        (industrial("windmill.glb"), 1, 1, 1),
    ];
    // Only what fits in the field, across it.
    let fits =
        |c: &(Option<&CityModel>, u32, u64, u64)| c.0.is_some_and(|m| 2.0 * m.half.y <= far - near);
    let total: u64 = choices.iter().filter(|c| fits(c)).map(|c| c.3).sum();
    if total == 0 {
        return;
    }
    let mut pick = roll % total;
    let Some((Some(model), wide, high, _)) = choices.into_iter().filter(|c| fits(c)).find(|c| {
        let hit = pick < c.3;
        pick = pick.saturating_sub(c.3);
        hit
    }) else {
        return;
    };
    let unit = |shift: u32| ((roll >> shift) & 0xFFFF) as f32 / 65535.0;
    // Somewhere across the field, and somewhere along the plot.
    let depth = 2.0 * model.half.y;
    let near = near + unit(8) * (far - near - depth).max(0.0);
    let width = wide as f32 * 2.0 * model.half.x * 1.1;
    let slack = (room * squeeze - width).max(0.0);
    let along = (unit(24) - 0.5) * slack;
    let colourway = roll >> 48;
    for n in 0..wide {
        let side_by_side = (n as f32 - 0.5 * (wide - 1) as f32) * 2.0 * model.half.x * 1.1;
        let at = f64::from((along + side_by_side) / squeeze.max(0.1));
        for h in 0..high {
            place(
                model,
                colourway,
                near,
                at,
                h as f32 * model.height,
                3,
                1.0 / wide as f32,
            );
        }
    }
}

/// A patch of bare dirt on the ground, in the road's own terms: under and
/// around a plot's buildings, or one building's.
#[derive(Debug, Clone, Copy)]
struct Patch {
    /// Its middle along the road...
    s: f64,
    /// ...and how far it reaches either way, in the road's length.
    half_s: f64,
    /// Its middle across the road, negative on the left...
    x: f32,
    /// ...and how far it reaches either way.
    half_x: f32,
    /// How much its corners are rounded: no more than its margin past what
    /// it is round allows, so their corners stay on it.
    corner: f32,
}

/// How far along the road a plot's dirt reaches from the lot it begins at,
/// at most: its plot, and its margin and ragged edge beyond.
pub(crate) const DIRT_REACH: f64 = 30.0;

/// The dirt on the ground near a stretch of road, where the city's plots have
/// worn the grass away: one patch around each plot's buildings, or around
/// each building on its own in a district of lawns ([`DirtPatches::Each`]),
/// its edge ragged and soft. A pure function of the road and the city's
/// models, like [`roadside`], so a stretch of ground gets the same dirt
/// whenever it is built.
#[derive(Debug, Clone, Default)]
pub(crate) struct Dirt {
    /// Each patch.
    patches: Vec<Patch>,
    /// The road's seed, for the patches' ragged edges.
    seed: u64,
}

impl Dirt {
    /// The dirt on the ground from `from` to `to` along `road`, its lots
    /// `interval` apart, the city's models as `city` has them.
    pub(crate) fn near(road: &Road, from: f64, to: f64, interval: f32, city: &CityModels) -> Self {
        let step = f64::from(interval);
        let first = ((from - DIRT_REACH) / step).floor() as i64;
        let last = ((to + DIRT_REACH) / step).ceil() as i64;
        let mut patches = Vec::new();
        for lot in first..=last {
            for side in 0..2u64 {
                let Some(plot) = plot(lot, side, road, interval, city) else {
                    continue;
                };
                let layout = plot.kind.layout();
                let (kind, margin) = layout.dirt;
                // What stands on the ground (not a street tree, nor a
                // container stacked on another), each as a patch of its own:
                // a thing lying in the field on a little one of its own.
                let patch = |p: &Placed, margin: f32| {
                    let out = stretch(road, p.at, p.across);
                    Patch {
                        s: p.at,
                        half_s: p.reach + f64::from(margin) / out,
                        x: p.across,
                        half_x: p.model.half.y * p.fit + margin,
                        corner: DIRT_CORNER.min(3.0 * margin),
                    }
                };
                let on_ground = |p: &&Placed| p.up == 0.0;
                patches.extend(
                    plot.placed
                        .iter()
                        .filter(|p| p.row == 3)
                        .filter(on_ground)
                        .map(|p| patch(p, FIELD_DIRT_MARGIN)),
                );
                let each = plot
                    .placed
                    .iter()
                    .filter(|p| p.row < 2)
                    .filter(on_ground)
                    .map(|p| patch(p, margin));
                match kind {
                    DirtPatches::Each => patches.extend(each),
                    DirtPatches::Plot => {
                        // One around them all.
                        let mut bounds: Option<(f64, f64, f32, f32)> = None;
                        for p in each {
                            let (back, front) = (p.s - p.half_s, p.s + p.half_s);
                            let (near, far) = (p.x - p.half_x, p.x + p.half_x);
                            bounds = Some(match bounds {
                                None => (back, front, near, far),
                                Some((b, f, n, r)) => {
                                    (b.min(back), f.max(front), n.min(near), r.max(far))
                                }
                            });
                        }
                        if let Some((back, front, near, far)) = bounds {
                            patches.push(Patch {
                                s: 0.5 * (back + front),
                                half_s: 0.5 * (front - back),
                                x: 0.5 * (near + far),
                                half_x: 0.5 * (far - near),
                                corner: DIRT_CORNER.min(3.0 * margin),
                            });
                        }
                    }
                }
            }
        }
        Self {
            patches,
            seed: road.seed(),
        }
    }

    /// How much of the ground at `s` along the road and `x` across it is
    /// dirt: `1` well inside a patch, `0` clear of every one, between at a
    /// patch's soft edge.
    pub(crate) fn cover(&self, s: f64, x: f32) -> f32 {
        let edge = DIRT_FADE + DIRT_RAGGED;
        let mut cover = 0.0f32;
        for patch in &self.patches {
            let along = ((s - patch.s).abs() - patch.half_s) as f32;
            let out = (x - patch.x).abs() - patch.half_x;
            if along > edge || out > edge {
                continue;
            }
            // How far outside the patch's rounded rectangle, its edge made
            // ragged by wandering out past it (never in, so whatever the
            // patch is around stays on dirt).
            let r = patch.corner.min(patch.half_x).min(patch.half_s as f32);
            let (a, o) = (along + r, out + r);
            let outside = a.max(0.0).hypot(o.max(0.0)) + a.max(o).min(0.0) - r;
            let wander = 0.5 + 0.5 * grain(self.seed, s, x, DIRT_GRAIN);
            let outside = outside - DIRT_RAGGED * wander;
            let t = (1.0 - outside / DIRT_FADE).clamp(0.0, 1.0);
            cover = cover.max(t * t * (3.0 - 2.0 * t));
        }
        cover
    }

    /// The ground's colour at `s` along the road and `x` across it, where
    /// the grass there would be `grass`: the dirt's, mottled, where there is
    /// dirt.
    pub(crate) fn ground(&self, s: f64, x: f32, grass: [f32; 3]) -> [f32; 3] {
        let cover = self.cover(s, x);
        if cover <= 0.0 {
            return grass;
        }
        // Thinner in places, where a little grass shows through, and lighter
        // and darker here and there.
        let seed = self.seed ^ 0xD127;
        let cover = cover * (0.88 + 0.12 * grain(seed, s, x, 5.0));
        let shade = 1.0 + 0.12 * grain(seed ^ 1, s, x, 2.5);
        [0, 1, 2].map(|c| grass[c] + (DIRT_COLOR[c] * shade - grass[c]) * cover)
    }
}

/// Smooth noise over the ground, `-1` to `1`, varying over about `size`:
/// a hash of the corners of the `size` square `s` and `x` fall in, eased
/// between them. The same `seed`, `s` and `x` always give the same value.
fn grain(seed: u64, s: f64, x: f32, size: f32) -> f32 {
    let (u, v) = (s / f64::from(size), f64::from(x / size));
    let (i, j) = (u.floor(), v.floor());
    let corner = |di: i64, dj: i64| {
        let h = hash_u64(
            seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ ((i as i64 + di) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ ((j as i64 + dj) as u64).wrapping_mul(0x1656_67B1_9E37_79F9),
        );
        ((h >> 11) as f64 / (1u64 << 53) as f64) as f32 * 2.0 - 1.0
    };
    let ease = |t: f64| (t * t * (3.0 - 2.0 * t)) as f32;
    let (a, b) = (ease(u - i), ease(v - j));
    let near = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * a;
    let far = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * a;
    near + (far - near) * b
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
                assert!(near > layout.front_near + CITY_JITTER, "{kind:?}");
                assert!(layout.flat_half > near + CITY_JITTER, "{kind:?}");
            }
            // Its factories kept from its ends past where its ground blends
            // into the next district's, so they stand on its own.
            assert!(
                layout.keep_off == 0.0 || layout.keep_off > f64::from(DISTRICT_BLEND),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn every_districts_ground_is_grass_and_its_dirt_is_brown() {
        for kind in District::ALL {
            let [r, g, b] = kind.ground();
            assert!(
                g > r && g > b,
                "{kind:?}'s ground is green: {:?}",
                kind.ground()
            );
        }
        let [r, g, b] = DIRT_COLOR;
        assert!(r > g && g > b, "dirt is brown");
    }

    #[test]
    fn grain_is_smooth_and_the_same_every_time() {
        let mut last = grain(7, 0.0, 3.0, 4.0);
        for i in 1..400 {
            let s = f64::from(i) * 0.05;
            let here = grain(7, s, 3.0, 4.0);
            assert!((-1.0..=1.0).contains(&here));
            assert!((here - last).abs() < 0.1, "smooth at {s}");
            assert_eq!(here, grain(7, s, 3.0, 4.0));
            last = here;
        }
        assert_ne!(grain(7, 1.3, 3.0, 4.0), grain(8, 1.3, 3.0, 4.0));
    }
}
