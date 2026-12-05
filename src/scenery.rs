// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! Procedural geometry for the parts of the scene that aren't imported models:
//! the road deck, the guardrails, the streetlights and the hill terrain.
//!
//! The streetlight is built once (in [`Game::init`](stickshift_core::Game::init))
//! and placed by transform alone. The deck, the guardrails and the terrain follow
//! the road's curves, so they are built per stretch of road ([`Lot`]) as the road
//! streams in, bent along its centreline, and their meshes are freed again when
//! that stretch falls behind. All are raw vertex bytes ready for
//! [`RenderDevice::create_mesh`](stickshift_render_api::RenderDevice::create_mesh);
//! [`push_box`] and [`push_turned_box`] are the shared low-level primitives they
//! build on.

use stickshift_math::glam::{DVec2, Vec2, Vec3};

use crate::config::{
    ASPHALT_TILE, CROSSING_REACH, DECK_THICKNESS, FOREST_FLOOR, GROUND_Y, GUARDRAIL_DECK_Y,
    GUARDRAIL_H, GUARDRAIL_POST_HALF, GUARDRAIL_POST_SPACING, GUARDRAIL_X, HILL_CREST,
    INTERCHANGE_CUT, INTERCHANGE_FLAT_HALF, INTERCHANGE_OPEN, LANES, LANE_WIDTH, PIER_HALF,
    PIER_SPACING, RAMP_HALF, RAMP_RAIL, ROAD_MARKING_PERIOD, ROAD_WIDTH, SIGN_PANEL_FACE,
    SIGN_PANEL_SPAN, SIGN_PANEL_Y, SIGN_SCALE, STREETLIGHT_H, STREETLIGHT_REACH, TERRAIN_COLUMNS,
    TERRAIN_FLAT_HALF, TERRAIN_ROW, TERRAIN_W, WEAR_CHANCE, WEAR_PIECES, WEAR_PIECE_LENGTH,
};
use crate::lanes::{self, Ramp};
use crate::rng::hash_u64;
use crate::road::{Crossing, Kind, Road, Side};

/// Concrete: the deck's slab, the piers and the crossing road's barriers.
const CONCRETE: [f32; 3] = [0.52, 0.52, 0.50];

/// Vertex bytes and indices for one procedural mesh.
pub(crate) type Geometry = (Vec<u8>, Vec<u32>);

/// Append an axis-aligned box (6 outward-facing quads) at `center` with the given
/// `half`-extents and a flat `color`, packed onto the `[pos,normal,color]` layout.
pub(crate) fn push_box(
    bytes: &mut Vec<u8>,
    indices: &mut Vec<u32>,
    center: [f32; 3],
    half: [f32; 3],
    color: [f32; 3],
) {
    push_turned_box(bytes, indices, center, half, 0.0, color);
}

/// [`push_box`], turned about `+Y` to point along road heading `heading` (see
/// [`crate::road`]): its local `-Z` runs along the road there and its `+X` across
/// it to the right.
pub(crate) fn push_turned_box(
    bytes: &mut Vec<u8>,
    indices: &mut Vec<u32>,
    center: [f32; 3],
    half: [f32; 3],
    heading: f32,
    color: [f32; 3],
) {
    let (sin, cos) = heading.sin_cos();
    let turn = |v: [f32; 3]| [v[0] * cos - v[2] * sin, v[1], v[0] * sin + v[2] * cos];
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
    ];
    for (n, corners) in faces {
        let base = (bytes.len() / 36) as u32;
        let n = turn(n);
        for c in corners {
            let local = turn([c[0] * half[0], c[1] * half[1], c[2] * half[2]]);
            let pos = [
                center[0] + local[0],
                center[1] + local[1],
                center[2] + local[2],
            ];
            for f in pos {
                bytes.extend_from_slice(&f.to_ne_bytes());
            }
            for f in n {
                bytes.extend_from_slice(&f.to_ne_bytes());
            }
            for f in color {
                bytes.extend_from_slice(&f.to_ne_bytes());
            }
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// One lot of road: the stretch of road `length` long centred `centre` along
/// it, the unit the game streams the road in. Its meshes are built along the
/// road's centreline, with positions relative to the centreline at `centre` so
/// the entity that draws them stands there.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lot<'a> {
    /// The road.
    pub(crate) road: &'a Road,
    /// Where its middle is along the road.
    pub(crate) centre: f64,
    /// Its length along the road.
    pub(crate) length: f64,
}

impl Lot<'_> {
    /// Where its back end is along the road.
    pub(crate) fn back(&self) -> f64 {
        self.centre - 0.5 * self.length
    }

    /// The point `across` the road from the centreline at `s`, at height `y`,
    /// relative to the centreline at the lot's middle, in world axes.
    fn local(&self, s: f64, across: f32, y: f32) -> [f32; 3] {
        let anchor = self.road.pose(self.centre).at;
        let at = self.road.pose(s).beside(f64::from(across)) - anchor;
        [at.x as f32, y, -at.y as f32]
    }

    /// A plane point at height `y`, relative to the centreline at the lot's
    /// middle, in world axes.
    pub(crate) fn relative(&self, at: DVec2, y: f32) -> [f32; 3] {
        let at = at - self.road.pose(self.centre).at;
        [at.x as f32, y, -at.y as f32]
    }

    /// The road's heading at `s`.
    fn heading(&self, s: f64) -> f32 {
        self.road.heading(s) as f32
    }

    /// Whether `s` lies in this lot (its back end in, its front end out).
    pub(crate) fn holds(&self, s: f64) -> bool {
        s >= self.back() && s < self.back() + self.length
    }

    /// Rows across the lot every [`LOT_ROW`] along it, back to front: where
    /// each is along the road.
    fn rows(&self) -> impl Iterator<Item = f64> + '_ {
        let n = (self.length / LOT_ROW).round().max(1.0) as usize;
        (0..=n).map(move |i| self.back() + self.length * i as f64 / n as f64)
    }

    /// Its rows ([`Self::rows`]), and one more at each place within it where
    /// the road's lanes change at a stroke ([`lanes::breaks`]), in order. A
    /// mesh bent along them looks up what the road is like a hair
    /// ([`INSIDE`]) inside each pair of rows, so each pair has one side of a
    /// break.
    fn rows_with_breaks(&self) -> Vec<f64> {
        let mut rows: Vec<f64> = self.rows().collect();
        rows.extend(lanes::breaks(
            self.road,
            self.back(),
            self.back() + self.length,
        ));
        rows.sort_by(f64::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        rows
    }
}

/// How far inside a pair of rows the road is looked up at its ends
/// ([`Lot::rows_with_breaks`]).
const INSIDE: f64 = 1e-6;

/// Spacing of the rows a lot's meshes bend at, along the road. On the road's
/// tightest curve a straight unit strays under a millimetre from the arc.
const LOT_ROW: f64 = 1.0;

/// Append one textured vertex (`[pos,normal,uv]`).
fn push_textured(bytes: &mut Vec<u8>, pos: [f32; 3], normal: [f32; 3], uv: [f32; 2]) {
    for f in pos.into_iter().chain(normal).chain(uv) {
        bytes.extend_from_slice(&f.to_ne_bytes());
    }
}

/// The normal of a surface running along `along` and across `across` (any
/// lengths, in world axes): up out of it. Straight up, exactly, where both
/// are level, and tilted back where the surface climbs, so a lamp a little
/// above a slope lights it (a level normal on a climb puts the road ahead
/// above the headlights, and lights none of it).
fn surface_normal(along: [f32; 3], across: [f32; 3]) -> [f32; 3] {
    let n = Vec3::from_array(along)
        .cross(Vec3::from_array(across))
        .normalize_or_zero();
    match n.y {
        y if y > 0.0 => n.to_array(),
        y if y < 0.0 => (-n).to_array(),
        _ => [0.0, 1.0, 0.0],
    }
}

/// `a - b`, componentwise.
fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The normal of a lot's deck at `s`: along the road as it climbs or drops
/// there (not the hair a ramp taken is lifted by, [`deck_y`]), and level
/// across it.
fn deck_normal(lot: Lot<'_>, s: f64) -> [f32; 3] {
    let at = |s: f64, across: f32| lot.local(s, across, lot.road.rise(s));
    surface_normal(
        minus(at(s + 0.5, 0.0), at(s - 0.5, 0.0)),
        minus(at(s, 1.0), at(s, 0.0)),
    )
}

/// Build one lot's road deck: the asphalt strip across all the lanes and the
/// shoulders, on the textured `[pos,normal,uv]` layout.
///
/// It is bent along the road between its edges there ([`lanes::deck_edges`]),
/// at [`GUARDRAIL_DECK_Y`]: [`ROAD_WIDTH`] wide, but narrower through an
/// interchange and reaching out to a ramp where one leaves or joins. The
/// asphalt carries no markings ([`push_markings`] lays them); its texture runs
/// across the road at a fixed scale (`U` once every [`ROAD_WIDTH`], centred)
/// and down it every [`ROAD_MARKING_PERIOD`] (`V` rising toward the back).
pub(crate) fn deck_geometry(lot: Lot<'_>) -> Geometry {
    let mut bytes = Vec::new();
    let mut indices = Vec::new();
    let front = lot.centre + 0.5 * lot.length;
    let rows = lot.rows_with_breaks();
    let mut strip = |edges: &dyn Fn(f64) -> Option<(f32, f32)>| {
        for pair in rows.windows(2) {
            let (back, front_row) = (pair[0] + INSIDE, pair[1] - INSIDE);
            let (Some(a), Some(b)) = (edges(back), edges(front_row)) else {
                continue;
            };
            let base = (bytes.len() / 32) as u32;
            for (s, look, (left, right)) in [(pair[0], back, a), (pair[1], front_row, b)] {
                let v = ((front - s) / f64::from(ROAD_MARKING_PERIOD)) as f32;
                let y = deck_y(lot.road, look);
                let normal = deck_normal(lot, look);
                for x in [left, right] {
                    let tex = [x / ROAD_WIDTH + 0.5, v];
                    push_textured(&mut bytes, lot.local(s, x, y), normal, tex);
                }
            }
            // Back left, back right, front right, front left: the winding of
            // a box's top face.
            let (bl, br, fl, fr) = (base, base + 1, base + 2, base + 3);
            indices.extend_from_slice(&[bl, br, fr, bl, fr, fl]);
        }
    };
    strip(&|s| Some(lanes::deck_edges(lot.road, s)));
    // A two-way road's other carriageway, beyond its median: the mirror of
    // its own.
    strip(&|s| lanes::mirror_line(lot.road, s).map(|m| mirrored_edges(lot.road, s, m)));
    (bytes, indices)
}

/// The surface height of the road's deck at `s`: the freeway's, moved by
/// however far the road has climbed or dropped there, and a hair higher on a
/// ramp taken ([`TAKEN_LIFT`]), whose start overlaps the deck of the road it
/// left, and all of it the deck the ramp was drawn with before it was taken.
fn deck_y(road: &Road, s: f64) -> f32 {
    let lift = road.taken().map_or(0.0, |t| {
        if s >= t.s && s < t.s + t.length {
            TAKEN_LIFT
        } else {
            0.0
        }
    });
    GUARDRAIL_DECK_Y + road.rise(s) + lift
}

/// The edges of a two-way road's other carriageway at `s`, whose median runs
/// at `m` across: the mirror of its own deck's ([`lanes::mirror_line`]).
fn mirrored_edges(road: &Road, s: f64, m: f32) -> (f32, f32) {
    let (left, right) = lanes::deck_edges(road, s);
    let (a, b) = (2.0 * m - right, 2.0 * m - left);
    (a.min(b), a.max(b))
}

/// How far a worn piece of asphalt stands above the deck ([`wear_geometry`]):
/// under the markings' paint, so lines are painted over a crack or a patch.
const WEAR_LIFT: f32 = 0.005;
const _: () = assert!(WEAR_LIFT < PAINT_LIFT);

/// Where a worn piece of asphalt (a crack, a patch, a sealed crack) is laid on
/// a lot: one tile across ([`ASPHALT_TILE`]) and [`WEAR_PIECE_LENGTH`] along,
/// on the asphalt texture's tile grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WearSpot {
    /// Which of the wear atlas's [`WEAR_PIECES`] pieces it is.
    pub(crate) piece: usize,
    /// Its left edge across the road.
    pub(crate) left: f32,
    /// Where its front end is along the road.
    pub(crate) front: f64,
}

impl WearSpot {
    /// Where its rows are along the road, back to front, every [`LOT_ROW`].
    fn rows(self) -> impl Iterator<Item = f64> {
        let length = f64::from(WEAR_PIECE_LENGTH);
        let n = (length / LOT_ROW).round().max(1.0) as usize;
        (0..=n).map(move |i| self.front - length + length * i as f64 / n as f64)
    }
}

/// The worn piece laid on `lot`, if any, chosen by `seed`: on about
/// [`WEAR_CHANCE`] of lots, a piece at a column of the asphalt texture's tile
/// grid across the road and a tile step along the lot. The grid is where the
/// texture repeats, so the piece's clean edges meet the same asphalt round it.
/// None where the piece would not lie wholly on the deck (through an
/// interchange, where the deck narrows).
pub(crate) fn wear_spot(lot: Lot<'_>, seed: u64) -> Option<WearSpot> {
    let roll = |k: u64| hash_u64(seed ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    if (roll(1) >> 40) as f32 / (1u64 << 24) as f32 >= WEAR_CHANCE {
        return None;
    }
    let tile = f64::from(ASPHALT_TILE);
    let steps = ((lot.length - f64::from(WEAR_PIECE_LENGTH)) / tile + 1e-9).floor();
    if steps < 0.0 {
        return None;
    }
    let columns = (ROAD_WIDTH / ASPHALT_TILE).round() as u64;
    let spot = WearSpot {
        piece: (roll(2) % WEAR_PIECES as u64) as usize,
        left: -0.5 * ROAD_WIDTH + (roll(3) % columns) as f32 * ASPHALT_TILE,
        front: lot.back() + lot.length - (roll(4) % (steps as u64 + 1)) as f64 * tile,
    };
    spot.rows()
        .all(|s| {
            let (left, right) = lanes::deck_edges(lot.road, s);
            left <= spot.left && spot.left + ASPHALT_TILE <= right
        })
        .then_some(spot)
}

/// Build the worn piece laid on `lot` ([`wear_spot`]), if any, on the textured
/// `[pos,normal,uv]` layout: a strip one tile across, bent along the road like
/// the deck and [`WEAR_LIFT`] above it, mapping its piece of the wear atlas.
pub(crate) fn wear_geometry(lot: Lot<'_>, seed: u64) -> Option<Geometry> {
    let spot = wear_spot(lot, seed)?;
    let mut bytes = Vec::new();
    let mut indices = Vec::new();
    let rows: Vec<f64> = spot.rows().collect();
    for pair in rows.windows(2) {
        let base = (bytes.len() / 32) as u32;
        for s in pair {
            let v = ((spot.front - s) / f64::from(WEAR_PIECE_LENGTH)) as f32;
            let y = deck_y(lot.road, *s) + WEAR_LIFT;
            let normal = deck_normal(lot, *s);
            for (x, across) in [(spot.left, 0.0), (spot.left + ASPHALT_TILE, 1.0)] {
                let u = (spot.piece as f32 + across) / WEAR_PIECES as f32;
                push_textured(&mut bytes, lot.local(*s, x, y), normal, [u, v]);
            }
        }
        // Back left, back right, front right, front left, as the deck.
        let (bl, br, fl, fr) = (base, base + 1, base + 2, base + 3);
        indices.extend_from_slice(&[bl, br, fr, bl, fr, fl]);
    }
    Some((bytes, indices))
}

/// The edges of a two-way road's other carriageway, whose median is on
/// `side`: beyond the median, a carriageway's width.
#[cfg(test)]
fn far_carriageway(side: Side) -> (f32, f32) {
    let sign = side.sign() as f32;
    let (near, far) = (lanes::median_x(), lanes::far_centre() + 0.5 * ROAD_WIDTH);
    let (a, b) = (sign * near, sign * far);
    (a.min(b), a.max(b))
}

/// Build one lot's guardrails, one along each road edge at ±[`GUARDRAIL_X`] on
/// the deck (where the road has one there, [`lanes::guardrail`]): two
/// horizontal metal rails, bent along the road in short straight pieces, and
/// posts every [`GUARDRAIL_POST_SPACING`] along the road (counted from the
/// road's start, so they keep their spacing from one lot to the next, where an
/// end post stands in both). Packed on the `[pos,normal,color]` layout
/// (untextured pipeline).
///
/// With them, the deck's concrete slab under its surface, [`DECK_THICKNESS`]
/// deep, across an interchange the piers that hold it up ([`push_piers`]),
/// and the markings painted on it ([`push_markings`]).
pub(crate) fn rail_geometry(lot: Lot<'_>) -> Geometry {
    let mut bytes = Vec::new();
    let mut indices = Vec::new();
    let rows = lot.rows_with_breaks();
    let spacing = f64::from(GUARDRAIL_POST_SPACING);

    // The slab: swept along under the surface, just below it so the two
    // never fight, a hair wider than the deck so its edge shows, and
    // following it up and down and round.
    let mut slab = Runs::new(true);
    for pair in rows.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let edges = |s: f64| {
            let (left, right) = lanes::deck_edges(lot.road, s);
            (f64::from(left), f64::from(right))
        };
        let ((la, ra), (lb, rb)) = (edges(a + INSIDE), edges(b - INSIDE));
        slab.piece((a, la, ra), (b, lb, rb));
    }
    let place = |s: f64, x: f64, y: f32| lot.local(s, x as f32, y);
    let top = |s: f64| deck_y(lot.road, s) - 0.03;
    slab.sweep_concrete(&mut bytes, &mut indices, &place, &top, &|_| DECK_THICKNESS);
    push_piers(&mut bytes, &mut indices, lot);
    push_ramp_piers(&mut bytes, &mut indices, lot);
    push_two_way(&mut bytes, &mut indices, lot);

    for side in [Side::Left, Side::Right] {
        // Its own, and on a two-way road its mirror along the other
        // carriageway: each swept along its runs.
        let mut rails = [Runs::new(false), Runs::new(false)];
        for pair in rows.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (Some(xa), Some(xb)) = (
                lanes::guardrail(lot.road, a + INSIDE, side),
                lanes::guardrail(lot.road, b - INSIDE, side),
            ) else {
                continue;
            };
            // A rail moving in or out along the road runs aslant.
            if (xa - xb).abs() > 1.0 {
                continue;
            }
            let mirror = lanes::mirror_line(lot.road, a + INSIDE)
                .zip(lanes::mirror_line(lot.road, b - INSIDE))
                .map(|(ma, mb)| (2.0 * ma - xa, 2.0 * mb - xb));
            for ((xa, xb), runs) in [(xa, xb)].into_iter().chain(mirror).zip(&mut rails) {
                let (xa, xb) = (f64::from(xa), f64::from(xb));
                runs.piece((a, xa, xa), (b, xb, xb));
            }
        }
        let place = |s: f64, x: f64, y: f32| lot.local(s, x as f32, y);
        let base = |s: f64| deck_y(lot.road, s);
        for runs in &rails {
            runs.sweep_rails(&mut bytes, &mut indices, &place, &base);
        }
        let first = (lot.back() / spacing).ceil() as i64;
        let last = ((lot.back() + lot.length) / spacing).floor() as i64;
        for post in first..=last {
            let s = post as f64 * spacing;
            let Some(x) = lanes::guardrail(lot.road, s, side) else {
                continue;
            };
            let mirror = lanes::mirror_line(lot.road, s).map(|m| 2.0 * m - x);
            for x in [x].into_iter().chain(mirror) {
                push_post(
                    &mut bytes,
                    &mut indices,
                    lot.local(s, x, 0.0),
                    deck_y(lot.road, s),
                    lot.heading(s),
                );
            }
        }
    }
    push_markings(&mut bytes, &mut indices, lot);
    (bytes, indices)
}

/// Guardrail metal.
const RAIL_COLOR: [f32; 3] = [0.62, 0.63, 0.66];
/// Guardrail posts.
const POST_COLOR: [f32; 3] = [0.40, 0.41, 0.44];
/// White paint, linear: the lane lines.
const PAINT_WHITE: [f32; 3] = [0.70, 0.70, 0.63];
/// Yellow paint, linear: the edge lines.
const PAINT_YELLOW: [f32; 3] = [0.79, 0.46, 0.012];
/// Width of a painted line.
const LINE_WIDTH: f32 = 0.14;
/// How far above its surface a road's paint lies, so the two never fight.
const PAINT_LIFT: f32 = 0.01;

/// How far a ramp's deck stands above the road's it leaves ([`ramp_geometry`]).
const RAMP_LIFT: f32 = 0.012;
/// How far a ramp taken's deck stands above the road's it left: over the deck
/// the ramp was drawn with before ([`RAMP_LIFT`]), which stays until it
/// streams out behind, and under that one's paint, its own above both.
const TAKEN_LIFT: f32 = 0.018;
const _: () = assert!(RAMP_LIFT < TAKEN_LIFT && TAKEN_LIFT < RAMP_LIFT + PAINT_LIFT);

/// A guardrail's two horizontal rails `half_len` either side of `centre`
/// (its `y` ignored), standing on a deck at `base`, along heading `heading`.
fn push_rail(
    bytes: &mut Vec<u8>,
    indices: &mut Vec<u32>,
    centre: [f32; 3],
    base: f32,
    half_len: f32,
    heading: f32,
) {
    for (y, half_y) in [(GUARDRAIL_H, 0.07), (GUARDRAIL_H * 0.6, 0.055)] {
        push_turned_box(
            bytes,
            indices,
            [centre[0], base + y, centre[2]],
            [0.05, half_y, half_len],
            heading,
            RAIL_COLOR,
        );
    }
}

/// A guardrail's two rails: how high each stands over the deck, and its
/// half height.
const RAILS: [(f32, f32); 2] = [(GUARDRAIL_H, 0.07), (GUARDRAIL_H * 0.6, 0.055)];
/// Half a rail's thickness.
const RAIL_HALF_THICK: f32 = 0.05;

/// Where to put a point of something laid along a road or a ramp: how far
/// along it, how far across it, and how high.
type Place<'a> = &'a dyn Fn(f64, f64, f32) -> [f32; 3];

/// Runs of something laid along a road or a ramp, gathered piece by piece
/// between its rows, each point as how far along it is and its two edges
/// across (the same for a rail). A piece goes on the run it carries on from
/// (beginning at the row that run ends at, and where it ends there; or, for a
/// solid run that `steps`, anywhere across there, stepping square across the
/// way), or begins a run of its own. Swept along its runs, a thing follows
/// the road's slopes and curves edge to edge, where a box to each piece would
/// step.
struct Runs {
    runs: Vec<Vec<(f64, f64, f64)>>,
    end: Option<f64>,
    steps: bool,
}

impl Runs {
    fn new(steps: bool) -> Self {
        Self {
            runs: Vec::new(),
            end: None,
            steps,
        }
    }

    /// The piece from `from` to `to`.
    fn piece(&mut self, from: (f64, f64, f64), to: (f64, f64, f64)) {
        let near = |p: &(f64, f64, f64), q: &(f64, f64, f64)| {
            (p.1 - q.1).abs() < 1e-3 && (p.2 - q.2).abs() < 1e-3
        };
        let steps = self.steps;
        let carries_on = self.end == Some(from.0)
            && self
                .runs
                .last()
                .and_then(|run| run.last())
                .is_some_and(|last| steps || near(last, &from));
        match self.runs.last_mut().filter(|_| carries_on) {
            Some(run) => {
                if !run.last().is_some_and(|last| near(last, &from)) {
                    run.push(from);
                }
                run.push(to);
            }
            None => self.runs.push(vec![from, to]),
        }
        self.end = Some(to.0);
    }

    /// A guardrail's two rails swept along each run, standing on a deck
    /// `base` high along it.
    fn sweep_rails(
        &self,
        bytes: &mut Vec<u8>,
        indices: &mut Vec<u32>,
        place: Place<'_>,
        base: &dyn Fn(f64) -> f32,
    ) {
        let w = f64::from(RAIL_HALF_THICK);
        for run in &self.runs {
            for (y, half_y) in RAILS {
                let sections: Vec<[[f32; 3]; 4]> = run
                    .iter()
                    .map(|&(along, x, _)| {
                        let (low, high) = (base(along) + y - half_y, base(along) + y + half_y);
                        [
                            place(along, x - w, low),
                            place(along, x + w, low),
                            place(along, x + w, high),
                            place(along, x - w, high),
                        ]
                    })
                    .collect();
                push_swept(bytes, indices, &sections, RAIL_COLOR);
            }
        }
    }

    /// Concrete swept along each run (a slab under a deck, a barrier on
    /// one), a hair wider than its edges, from `top` down `depth`.
    fn sweep_concrete(
        &self,
        bytes: &mut Vec<u8>,
        indices: &mut Vec<u32>,
        place: Place<'_>,
        top: &dyn Fn(f64) -> f32,
        depth: &dyn Fn(f64) -> f32,
    ) {
        for run in &self.runs {
            let sections: Vec<[[f32; 3]; 4]> = run
                .iter()
                .map(|&(along, left, right)| {
                    let (high, low) = (top(along), top(along) - depth(along));
                    let (left, right) = (left - 0.05, right + 0.05);
                    [
                        place(along, left, low),
                        place(along, right, low),
                        place(along, right, high),
                        place(along, left, high),
                    ]
                })
                .collect();
            push_swept(bytes, indices, &sections, CONCRETE);
        }
    }
}

/// A beam swept along `sections`, each its four corners in order round it at
/// one place along it: its four sides from each to the next, edge to edge,
/// and its ends closed.
fn push_swept(
    bytes: &mut Vec<u8>,
    indices: &mut Vec<u32>,
    sections: &[[[f32; 3]; 4]],
    color: [f32; 3],
) {
    if sections.len() < 2 {
        return;
    }
    let centre =
        |section: &[[f32; 3]; 4]| section.iter().map(|&c| Vec3::from(c)).sum::<Vec3>() * 0.25;
    // Facing away from `inside`.
    let mut face = |corners: [[f32; 3]; 4], inside: Vec3| {
        let [a, b, c, d] = corners.map(Vec3::from);
        let normal = (c - a).cross(d - b).normalize_or_zero();
        let out = (a + b + c + d) * 0.25 - inside;
        let normal = if normal.dot(out) < 0.0 {
            -normal
        } else {
            normal
        };
        push_quad(bytes, indices, corners, normal.into(), color);
    };
    for pair in sections.windows(2) {
        let inside = 0.5 * (centre(&pair[0]) + centre(&pair[1]));
        for k in 0..4 {
            let next = (k + 1) % 4;
            face(
                [pair[0][k], pair[0][next], pair[1][next], pair[1][k]],
                inside,
            );
        }
    }
    let last = sections.len() - 1;
    face(sections[0], centre(&sections[1]));
    face(sections[last], centre(&sections[last - 1]));
}

/// A guardrail post at `at` (its `y` ignored), standing on a deck at `base`.
fn push_post(bytes: &mut Vec<u8>, indices: &mut Vec<u32>, at: [f32; 3], base: f32, heading: f32) {
    push_turned_box(
        bytes,
        indices,
        [at[0], base + GUARDRAIL_H * 0.5, at[2]],
        [GUARDRAIL_POST_HALF, GUARDRAIL_H * 0.5, GUARDRAIL_POST_HALF],
        heading,
        POST_COLOR,
    );
}

/// Append one flat quad facing up, its corners back left, back right, front
/// right, front left, in `color` (`[pos,normal,color]` layout).
fn push_flat_quad(
    bytes: &mut Vec<u8>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    color: [f32; 3],
) {
    // Up out of its own plane: straight up on the level, tilted on a slope.
    let normal = surface_normal(minus(corners[2], corners[0]), minus(corners[3], corners[1]));
    push_quad(bytes, indices, corners, normal, color);
}

/// A quad of `color` with the normal `normal`, its corners in order around it.
fn push_quad(
    bytes: &mut Vec<u8>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    color: [f32; 3],
) {
    let base = (bytes.len() / 36) as u32;
    for corner in corners {
        for f in corner.into_iter().chain(normal).chain(color) {
            bytes.extend_from_slice(&f.to_ne_bytes());
        }
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// A flat quad of `color`, its corners in order around it, facing whichever
/// way of its two is toward `toward`.
fn push_face(geometry: &mut Geometry, corners: [[f32; 3]; 4], toward: [f32; 3], color: [f32; 3]) {
    let [a, b, c, _] = corners.map(Vec3::from);
    let normal = (b - a).cross(c - a).normalize_or_zero();
    let normal = if normal.dot(Vec3::from(toward)) < 0.0 {
        -normal
    } else {
        normal
    };
    push_quad(
        &mut geometry.0,
        &mut geometry.1,
        corners,
        normal.into(),
        color,
    );
}

/// How a painted line runs: solid, or in dashes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    /// Unbroken.
    Solid,
    /// Dashes `on` long every `period`, counted from the road's start.
    Dashed { period: f64, on: f64 },
}

impl Paint {
    /// The lane lines: a dash every [`ROAD_MARKING_PERIOD`].
    const LANE: Self = Self::Dashed {
        period: ROAD_MARKING_PERIOD as f64,
        on: 0.72,
    };
    /// The line beside an exit-only lane: short dashes close together.
    const EXIT_ONLY: Self = Self::Dashed {
        period: 1.0,
        on: 0.45,
    };

    /// The painted stretches of it from `a` to `b` along whatever it is
    /// painted along.
    fn spans(self, a: f64, b: f64) -> Vec<(f64, f64)> {
        match self {
            Self::Solid => vec![(a, b)],
            Self::Dashed { period, on } => {
                let mut spans = Vec::new();
                let mut k = (a / period).floor();
                while k * period < b {
                    let (from, to) = ((k * period).max(a), (k * period + on).min(b));
                    if to > from {
                        spans.push((from, to));
                    }
                    k += 1.0;
                }
                spans
            }
        }
    }
}

/// The lines painted on one lot of road: a yellow line along each edge of
/// its lanes, and a dashed white one between each two, or a line of short
/// dashes beside an exit-only lane ([`lanes::painted`]).
fn push_markings(bytes: &mut Vec<u8>, indices: &mut Vec<u32>, lot: Lot<'_>) {
    let rows = lot.rows_with_breaks();
    let half = 0.5 * LINE_WIDTH;
    for pair in rows.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (painted, exit_only) = lanes::painted(lot.road, 0.5 * (a + b));
        let Some(first) = painted.iter().position(|p| *p) else {
            continue;
        };
        let last = painted.iter().rposition(|p| *p).unwrap_or(first);
        let line_x = |boundary: usize| (boundary as f32 - 0.5 * LANES as f32) * LANE_WIDTH;
        let mut lines = vec![
            (line_x(first), Paint::Solid, PAINT_YELLOW),
            (line_x(last + 1), Paint::Solid, PAINT_YELLOW),
        ];
        for boundary in first + 1..=last {
            let paint = if exit_only.is_some_and(|l| l == boundary || l + 1 == boundary) {
                Paint::EXIT_ONLY
            } else {
                Paint::LANE
            };
            lines.push((line_x(boundary), paint, PAINT_WHITE));
        }
        // And on a two-way road, their mirror on the other carriageway.
        let mirror = lanes::mirror_line(lot.road, 0.5 * (a + b));
        let mirrored: Vec<_> = mirror
            .map(|m| {
                lines
                    .iter()
                    .map(|&(x, paint, color)| (2.0 * m - x, paint, color))
                    .collect()
            })
            .unwrap_or_default();
        lines.extend(mirrored);
        for (x, paint, color) in lines {
            for (from, to) in paint.spans(a, b) {
                push_flat_quad(
                    bytes,
                    indices,
                    [
                        lot.local(from, x - half, deck_y(lot.road, from) + PAINT_LIFT),
                        lot.local(from, x + half, deck_y(lot.road, from) + PAINT_LIFT),
                        lot.local(to, x + half, deck_y(lot.road, to) + PAINT_LIFT),
                        lot.local(to, x - half, deck_y(lot.road, to) + PAINT_LIFT),
                    ],
                    color,
                );
            }
        }
    }
}

/// The piers under a ramp taken, in `lot`: one under its lane every
/// [`RAMP_PIER_SPACING`] while it stands clear of the ground.
fn push_ramp_piers(bytes: &mut Vec<u8>, indices: &mut Vec<u32>, lot: Lot<'_>) {
    let Some(t) = lot.road.taken() else {
        return;
    };
    let lane = t.side.sign() as f32 * LANE_WIDTH;
    let first = ((lot.back() - t.s) / RAMP_PIER_SPACING).ceil().max(1.0) as i64;
    let last = ((lot.back() + lot.length - t.s) / RAMP_PIER_SPACING).floor() as i64;
    for n in first..=last {
        let s = t.s + n as f64 * RAMP_PIER_SPACING;
        if s - t.s >= t.length || !lot.holds(s) {
            continue;
        }
        let bottom = deck_y(lot.road, s) - 0.02 - DECK_THICKNESS;
        if bottom - GROUND_Y < 1.5 {
            continue;
        }
        let column = 0.5 * (bottom - GROUND_Y);
        let at = lot.local(s, lane, GROUND_Y + column);
        push_turned_box(
            bytes,
            indices,
            at,
            [0.5, column, 0.5],
            lot.heading(s),
            CONCRETE,
        );
    }
}

/// A two-way road's median and other carriageway, in `lot`: the median
/// barrier, the barrier along the other carriageway's outer edge, and its
/// paint.
fn push_two_way(bytes: &mut Vec<u8>, indices: &mut Vec<u32>, lot: Lot<'_>) {
    let rows = lot.rows_with_breaks();
    // The other carriageway's slab, under it as the road's own is under its
    // (up on the freeway it stands clear of the ground); and the median
    // barrier on the deck. Both swept along the road, up and down and round.
    // (The other carriageway's guardrail and paint mirror the road's own:
    // [`rail_geometry`], [`push_markings`].)
    let (mut slab, mut barrier) = (Runs::new(true), Runs::new(false));
    for pair in rows.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (Some(side), Some(_)) = (lanes::two_way(lot.road, a), lanes::two_way(lot.road, b))
        else {
            continue;
        };
        let sign = side.sign() as f32;
        let edges = |s: f64| {
            let (near, far) = mirrored_edges(lot.road, s, sign * lanes::median_x());
            (f64::from(near), f64::from(far))
        };
        let ((na, fa), (nb, fb)) = (edges(a + INSIDE), edges(b - INSIDE));
        slab.piece((a, na, fa), (b, nb, fb));
        // Its concrete a hair wider than this, as the slab's is.
        let (x, w) = (
            f64::from(sign * lanes::median_x()),
            MEDIAN_HALF_WIDTH - 0.05,
        );
        barrier.piece((a, x - w, x + w), (b, x - w, x + w));
    }
    let place = |s: f64, x: f64, y: f32| lot.local(s, x as f32, y);
    let deck = |s: f64| deck_y(lot.road, s);
    slab.sweep_concrete(bytes, indices, &place, &|s| deck(s) - 0.03, &|_| {
        DECK_THICKNESS
    });
    barrier.sweep_concrete(
        bytes,
        indices,
        &place,
        &|s| deck(s) + MEDIAN_HEIGHT,
        &|_| MEDIAN_HEIGHT + 0.05,
    );
}

/// Half the width of a two-way road's median barrier.
const MEDIAN_HALF_WIDTH: f64 = 0.3;
/// How high a two-way road's median barrier stands over its deck.
const MEDIAN_HEIGHT: f32 = 0.9;

/// The piers across an interchange in `lot`: one under the deck every
/// [`PIER_SPACING`] along the road within [`INTERCHANGE_OPEN`] of a crossing,
/// standing on the ground with a cap beam under the slab, but none on the
/// crossing road but one in its median, right under the road's centreline.
fn push_piers(bytes: &mut Vec<u8>, indices: &mut Vec<u32>, lot: Lot<'_>) {
    // Only a deck over a road below stands on piers there.
    let Some(crossing) = lot
        .road
        .crossing_near(lot.centre, f64::from(INTERCHANGE_OPEN) + lot.length)
        .copied()
        .filter(|c| !c.kind.above())
    else {
        return;
    };
    let spacing = f64::from(PIER_SPACING);
    let road_half = f64::from(lanes::median_x() + 0.5 * ROAD_WIDTH) + 1.0;
    let open = f64::from(INTERCHANGE_OPEN);
    let mut at: Vec<f64> = Vec::new();
    let first = ((crossing.s - open) / spacing).ceil() as i64;
    let last = ((crossing.s + open) / spacing).floor() as i64;
    for n in first..=last {
        let s = n as f64 * spacing;
        if (s - crossing.s).abs() > road_half {
            at.push(s);
        }
    }
    at.push(crossing.s);
    for s in at.into_iter().filter(|s| lot.holds(*s)) {
        let heading = lot.heading(s);
        // Under its deck wherever it is: lower where the road comes down to
        // the ground, and none where it is down.
        let bottom = deck_y(lot.road, s) - 0.02 - DECK_THICKNESS;
        if bottom - GROUND_Y < 1.5 {
            continue;
        }
        let column = 0.5 * (bottom - GROUND_Y);
        // Under its carriageway, and a two-way road's other one.
        let mut under = vec![0.0];
        if let Some(median) = lanes::two_way(lot.road, s) {
            under.push(median.sign() as f32 * lanes::far_centre());
        }
        for across in under {
            let foot = lot.local(s, across, GROUND_Y + column);
            push_turned_box(
                bytes,
                indices,
                foot,
                [PIER_HALF, column, PIER_HALF],
                heading,
                CONCRETE,
            );
            let cap = lot.local(s, across, bottom - 0.4);
            push_turned_box(
                bytes,
                indices,
                cap,
                [0.5 * ROAD_WIDTH - 1.2, 0.4, PIER_HALF + 0.1],
                heading,
                CONCRETE,
            );
        }
    }
}

/// The crossing road at `crossing`, square to the road, out to
/// [`CROSSING_REACH`] each way (on the ramps' side only to `cut`, where a road
/// taken off the exit carries it on). Under the freeway it is on the ground,
/// through a cut in the hills: two-way, a carriageway either side of a median
/// barrier, or one-way, one carriageway beside where a median would stand.
/// Over a road on the ground it is one carriageway on a deck at the freeway's
/// level. As textured geometry its asphalt; as vertex-coloured geometry its
/// paint, the barriers or guardrails along its edges (open where the ramps
/// merge in and leave), and on a deck its slab and piers. Laid out in the
/// interchange's frame ([`lanes::frame`]): the crossing road runs across the
/// road, `x`, its carriageways either side of `u = 0`.
pub(crate) fn crossing_geometry(
    lot: Lot<'_>,
    crossing: &Crossing,
    cut: Option<f64>,
) -> (Geometry, Geometry) {
    let road = lot.road;
    let at = |u: f64, x: f64, y: f32| lot.relative(lanes::frame(road, crossing, u, x), y);
    let heading = (road.heading(crossing.s) + std::f64::consts::FRAC_PI_2) as f32;
    let reach = f64::from(CROSSING_REACH);
    // A road below runs on the ground; one above on a deck at the freeway's
    // level.
    let above = crossing.kind.above();
    let y = if above {
        GUARDRAIL_DECK_Y
    } else {
        lanes::crossing_y()
    };
    let up = [0.0, 1.0, 0.0];
    let half = f64::from(0.5 * ROAD_WIDTH);
    let middle = f64::from(lanes::median_x());
    // A two-way road's carriageways are either side of its median; a
    // one-way road is the carriageway its ramp joins or leaves.
    let centres = match crossing.kind {
        Kind::Below | Kind::Above => vec![-middle, middle],
        Kind::BelowExit | Kind::AboveExit | Kind::Ascent => vec![-middle],
        Kind::BelowEntrance | Kind::AboveEntrance | Kind::Descent => vec![middle],
    };

    // Where along `x` it runs: out to its reach each way, but on the ramps'
    // side only to `cut`, if it is cut there (where a road taken off the
    // exit carries it on).
    let sign = crossing.side.sign();
    let cut = cut.unwrap_or(reach);
    let (from_x, to_x) = if sign > 0.0 {
        (-reach, cut)
    } else {
        (-cut, reach)
    };
    let clamp = |(lo, hi): (f64, f64)| (lo.max(from_x), hi.min(to_x));

    // Above or below, it is two lanes wide, as the freeway is past an exit,
    // until the nose of the gore where its ramp, at its level there, meets
    // it ([`carriageway_edge`]); from there out to the ramp's lane, which it
    // merges into as the freeway's ramps do, and from where the ramp joins
    // it, all three. How far out from its centre its outer edge is, `x`
    // along it:
    let shape = lanes::shape();
    let joined = shape.at(shape.length).x;
    let merge = shape.at(shape.landed()).x;
    let narrow = half - f64::from(LANE_WIDTH);
    // Out along it on the ramps' side (`xs`), and where a two-way road's
    // other carriageway mirrors the road's ramps, the same out along it from
    // that side's mirror: the one place `xs` mirrors to there.
    let mirror = lanes::mirror_line(road, crossing.s).map(|m| 2.0 * sign * f64::from(m));
    let mirrored = |xs: f64| mirror.map(|twice| twice - xs);
    // From out along it on the ramps' side to along `x`.
    let span = |a: f64, b: f64| if sign > 0.0 { (a, b) } else { (-b, -a) };
    let outer_edge = |x: f64| {
        let xs = sign * x;
        let edge = |xs: f64| carriageway_edge(xs, merge, half);
        match mirrored(xs) {
            Some(xm) => edge(xs).max(edge(xm)),
            None => edge(xs),
        }
    };
    // Its rows across, every 2 along `x`, and two at each place its width
    // steps: where its ramp joins it, and at its gore's nose (and their
    // mirrors).
    let mut steps = vec![joined, merge];
    let mirrored_steps: Vec<f64> = steps.iter().filter_map(|xs| mirrored(*xs)).collect();
    steps.extend(mirrored_steps);
    let mut steps: Vec<f64> = steps.into_iter().map(|xs| sign * xs).collect();
    steps.sort_by(f64::total_cmp);
    let count = ((to_x - from_x) / 2.0).round().max(1.0) as u32;
    let rows_of = || {
        let mut rows: Vec<(f64, f64)> = Vec::new();
        for r in 0..=count {
            let x = from_x + (to_x - from_x) * f64::from(r) / f64::from(count);
            if let Some(&(last, _)) = rows.last() {
                for &step in steps.iter().filter(|step| last < **step && x > **step) {
                    rows.push((step, outer_edge(step - 1e-6)));
                    rows.push((step, outer_edge(step + 1e-6)));
                }
            }
            rows.push((x, outer_edge(x)));
        }
        rows
    };

    let mut deck = (Vec::new(), Vec::new());
    let mut concrete = (Vec::new(), Vec::new());
    for &centre in &centres {
        let rows = rows_of();
        let g = centre.signum();
        let first = (deck.0.len() / 32) as u32;
        for &(x, outer) in &rows {
            let v = (x / f64::from(ROAD_MARKING_PERIOD)) as f32;
            // Along `+x`, its left is forward (`+u`); its outer edge is away
            // from `u = 0`.
            let (plus, minus) = if g > 0.0 {
                (outer, half)
            } else {
                (half, outer)
            };
            for edge in [plus, -minus] {
                let tex = [(edge / f64::from(ROAD_WIDTH)) as f32 + 0.5, v];
                push_textured(&mut deck.0, at(centre + edge, x, y), up, tex);
            }
        }
        for r in 0..rows.len() as u32 - 1 {
            let (bl, br, fl, fr) = (
                first + 2 * r,
                first + 2 * r + 1,
                first + 2 * r + 2,
                first + 2 * r + 3,
            );
            deck.1.extend_from_slice(&[bl, br, fr, bl, fr, fl]);
        }
        // Its paint: yellow edges, dashed white lane lines, along `x`. Two
        // lanes near the freeway; past where the exit ramp joins as its
        // outer lane, on the ramps' side (and the mirror of that), three.
        let inf = f64::INFINITY;
        let two = vec![span(mirrored(joined).unwrap_or(-inf), joined)];
        let mut three = vec![span(joined, inf)];
        three.extend(mirrored(joined).map(|xm| span(-inf, xm)));
        let lines = [
            (centre - g * 4.5, Paint::Solid, PAINT_YELLOW, &two),
            (centre + g * 1.5, Paint::Solid, PAINT_YELLOW, &two),
            (centre - g * 1.5, Paint::LANE, PAINT_WHITE, &two),
            (centre - 4.5, Paint::Solid, PAINT_YELLOW, &three),
            (centre + 4.5, Paint::Solid, PAINT_YELLOW, &three),
            (centre - 1.5, Paint::LANE, PAINT_WHITE, &three),
            (centre + 1.5, Paint::LANE, PAINT_WHITE, &three),
        ];
        let w = f64::from(0.5 * LINE_WIDTH);
        for (u, paint, color, range) in lines
            .into_iter()
            .flat_map(|(u, paint, color, ranges)| ranges.iter().map(move |r| (u, paint, color, *r)))
        {
            let (lo, hi) = clamp(range);
            for (from, to) in paint.spans(lo, hi) {
                push_flat_quad(
                    &mut concrete.0,
                    &mut concrete.1,
                    [
                        at(u + w, from, y + PAINT_LIFT),
                        at(u - w, from, y + PAINT_LIFT),
                        at(u - w, to, y + PAINT_LIFT),
                        at(u + w, to, y + PAINT_LIFT),
                    ],
                    color,
                );
            }
        }
    }

    // Along its edges, a guardrail, as along the roads it leads to: each
    // side of a one-way road, and along a two-way road's outer edges, its
    // median a concrete barrier. Out along `x` on the ramps' side, the
    // outer one is open where a ramp runs along the carriageway, from the
    // gore's nose, the rail along the two lanes there meeting the ramp's
    // inner rail at the crash cushion. Each as `(u, from, to)` along `x`.
    let inf = f64::INFINITY;
    let guardrails: Vec<(f64, f64, f64)> = if crossing.kind.two_way() {
        let (from, to) = clamp((-reach, reach));
        push_turned_box(
            &mut concrete.0,
            &mut concrete.1,
            at(0.0, 0.5 * (from + to), y + 0.45),
            [0.3, 0.45, (0.5 * (to - from)) as f32],
            heading,
            CONCRETE,
        );
        Vec::new()
    } else {
        let centre = centres[0];
        let g = centre.signum();
        vec![(centre - g * f64::from(GUARDRAIL_X), -inf, inf)]
    }
    .into_iter()
    .chain(centres.iter().flat_map(|&centre| {
        let g = centre.signum();
        let (full, in_by_a_lane) = (
            centre + g * f64::from(GUARDRAIL_X),
            centre + g * f64::from(GUARDRAIL_X - LANE_WIDTH),
        );
        // Out along it on the ramps' side, and mirrored: in by a lane
        // between the gores' noses, and out beyond where the ramps join.
        let mut runs = vec![
            (in_by_a_lane, mirrored(merge).unwrap_or(-inf), merge),
            (full, joined, inf),
        ];
        runs.extend(mirrored(joined).map(|xm| (full, -inf, xm)));
        runs.into_iter().map(|(u, a, b)| {
            let (from, to) = span(a, b);
            (u, from, to)
        })
    }))
    .collect();
    let mut rail = |u: f64, from: f64, to: f64| {
        let (from, to) = clamp((from, to));
        if to <= from {
            return;
        }
        let pieces = ((to - from) / 6.0).ceil().max(1.0);
        let half_len = (0.5 * (to - from) / pieces) as f32;
        for i in 0..pieces as u32 {
            let mid = from + (to - from) * (f64::from(i) + 0.5) / pieces;
            push_rail(
                &mut concrete.0,
                &mut concrete.1,
                at(u, mid, 0.0),
                y,
                half_len,
                heading,
            );
        }
    };
    for &(u, from, to) in &guardrails {
        rail(u, from, to);
    }
    // A crash cushion at the nose of each gore where a ramp meets a
    // carriageway, between the edge of its two lanes and the ramp's deck:
    // the exit's on the near one, the entrance's on the far.
    for &centre in &centres {
        let g = centre.signum();
        let (ramp, t) = if g < 0.0 {
            (Ramp::Exit, shape.landed())
        } else {
            (Ramp::Entrance, shape.length - shape.landed())
        };
        let nose = lanes::ramp_point_on(crossing.kind, ramp, crossing.side, t);
        let edge = narrow;
        let ramp_edge = g * (nose.u - centre) - f64::from(RAMP_HALF) * nose.phi.sin().abs();
        // And its mirror's.
        let mirror = lanes::mirror_line(road, crossing.s).map(|m| 2.0 * f64::from(m) - nose.x);
        for x in [nose.x].into_iter().chain(mirror) {
            if !(from_x..=to_x).contains(&x) {
                continue;
            }
            push_turned_box(
                &mut concrete.0,
                &mut concrete.1,
                at(centre + g * 0.5 * (edge + ramp_edge), x, y + 0.4),
                [(0.5 * (ramp_edge - edge)) as f32, 0.4, 1.0],
                heading,
                CUSHION_COLOR,
            );
        }
    }
    let mut x = (from_x / 2.0).ceil() * 2.0;
    while x <= to_x {
        for &(u, from, to) in &guardrails {
            if (from..=to).contains(&x) {
                push_post(&mut concrete.0, &mut concrete.1, at(u, x, 0.0), y, heading);
            }
        }
        x += 2.0;
    }
    if !above {
        return (deck, concrete);
    }

    // On a deck, each carriageway's slab, under its deck's edges wherever
    // they are, and piers down to the ground, but none on the road it
    // crosses.
    for &centre in &centres {
        let rows = rows_of();
        let g = centre.signum();
        let (top, bottom) = (y - 0.005, y - 0.02 - DECK_THICKNESS);
        let corner = |x: f64, out: f64, h: f32| at(centre + g * out, x, h);
        let along = |x: f64| {
            let (a, b) = (at(centre, x, y), at(centre, x + 1.0, y));
            [b[0] - a[0], 0.0, b[2] - a[2]]
        };
        let outward = |x: f64| {
            let (a, b) = (at(centre, x, y), at(centre + g, x, y));
            [b[0] - a[0], 0.0, b[2] - a[2]]
        };
        let back = |v: [f32; 3]| [-v[0], -v[1], -v[2]];
        for pair in rows.windows(2) {
            let ((x0, e0), (x1, e1)) = (pair[0], pair[1]);
            if x1 - x0 < 1e-9 {
                // Where its width steps: a face across the step.
                let toward = if e1 > e0 { along(x0) } else { back(along(x0)) };
                push_face(
                    &mut concrete,
                    [
                        corner(x0, e0, top),
                        corner(x0, e1, top),
                        corner(x0, e1, bottom),
                        corner(x0, e0, bottom),
                    ],
                    toward,
                    CONCRETE,
                );
                continue;
            }
            let faces = [
                (
                    [
                        corner(x0, e0, bottom),
                        corner(x0, -half, bottom),
                        corner(x1, -half, bottom),
                        corner(x1, e1, bottom),
                    ],
                    [0.0, -1.0, 0.0],
                ),
                (
                    [
                        corner(x0, e0, top),
                        corner(x0, e0, bottom),
                        corner(x1, e1, bottom),
                        corner(x1, e1, top),
                    ],
                    outward(x0),
                ),
                (
                    [
                        corner(x0, -half, top),
                        corner(x0, -half, bottom),
                        corner(x1, -half, bottom),
                        corner(x1, -half, top),
                    ],
                    back(outward(x0)),
                ),
            ];
            for (corners, toward) in faces {
                push_face(&mut concrete, corners, toward, CONCRETE);
            }
        }
        // Its ends.
        for (&(x, e), toward) in [
            (rows.first(), back(along(from_x))),
            (rows.last(), along(to_x)),
        ]
        .iter()
        .filter_map(|(row, toward)| row.map(|row| (row, *toward)))
        {
            push_face(
                &mut concrete,
                [
                    corner(x, e, top),
                    corner(x, -half, top),
                    corner(x, -half, bottom),
                    corner(x, e, bottom),
                ],
                toward,
                CONCRETE,
            );
        }
        let mut x = (from_x / OVERPASS_PIER_SPACING).ceil() * OVERPASS_PIER_SPACING;
        while x <= to_x {
            if x.abs() > OVERPASS_CLEAR {
                let column = 0.5 * (bottom - GROUND_Y);
                push_turned_box(
                    &mut concrete.0,
                    &mut concrete.1,
                    at(centre, x, GROUND_Y + column),
                    [PIER_HALF, column, PIER_HALF],
                    heading,
                    CONCRETE,
                );
            }
            x += OVERPASS_PIER_SPACING;
        }
    }
    (deck, concrete)
}

/// How far out from its carriageway's centre the outer edge of a crossing
/// road's deck is, `xs` out along it on its ramps' side, above or below: two
/// lanes wide (and a shoulder) short of the nose of the gore where its ramp,
/// at its level there, meets it (`merge` out), and its full `half` width from
/// there, the ramp merging in as its outer lane. Short of the nose, the gore
/// runs between the two, so a ramp still climbing to a road above never runs
/// under its deck, nor one still dropping to a road below over its lanes.
fn carriageway_edge(xs: f64, merge: f64, half: f64) -> f64 {
    if xs >= merge {
        half
    } else {
        half - f64::from(LANE_WIDTH)
    }
}

/// Spacing of the piers under a crossing road above, along it.
const OVERPASS_PIER_SPACING: f64 = 18.0;
/// How far either side of the road it crosses a crossing road above has no
/// piers: past both of a two-way road's carriageways and its walls.
const OVERPASS_CLEAR: f64 = 21.0;

/// Thickness of a ramp's slab.
const RAMP_SLAB: f32 = 0.8;
/// Spacing of a ramp's piers along it.
const RAMP_PIER_SPACING: f64 = 12.0;
/// The crash cushion at a gore's nose.
const CUSHION_COLOR: [f32; 3] = [0.85, 0.62, 0.05];

/// One `ramp` of the interchange at `crossing` ([`lanes::ramp_point`]): its
/// deck (textured, lifted a hair above the road's where they overlap), and as
/// vertex-coloured geometry its paint, guardrails, slab and piers, and the
/// crash cushion at its gore's nose. If `mirror`, its mirror across a
/// two-way road's median instead, for its other carriageway.
pub(crate) fn ramp_geometry(
    lot: Lot<'_>,
    crossing: &Crossing,
    ramp: Ramp,
    mirror: bool,
) -> (Geometry, Geometry) {
    let road = lot.road;
    let shape = lanes::shape();
    // Mirrored across the median: on the other side, and moved across by
    // twice the median's offset.
    let (side, moved) = match lanes::mirror_line(road, crossing.s).filter(|_| mirror) {
        Some(m) => (crossing.side.other(), 2.0 * f64::from(m)),
        None => (crossing.side, 0.0),
    };
    let sign = side.sign();
    let theta = road.heading(crossing.s);
    let at = |u: f64, x: f64, y: f32| lot.relative(lanes::frame(road, crossing, u, x + moved), y);
    // `te`: how far along the exit's shape a point `t` along this ramp is.
    let te = |t: f64| match ramp {
        Ramp::Exit => t,
        Ramp::Entrance => shape.length - t,
    };
    // The inner side faces the road, and at the bottom the crossing road.
    let inner = -sign;
    // How far its deck reaches either side of its lane's centre, as `across`
    // runs (to its right), and where its inner guardrail stands.
    let edges = |t: f64| {
        let (inside, _) = lanes::ramp_inside(te(t));
        let (inside, outside) = (f64::from(inside), f64::from(RAMP_HALF));
        if inner < 0.0 {
            (-inside, outside)
        } else {
            (-outside, inside)
        }
    };
    let inner_rail = |t: f64| f64::from(lanes::ramp_inside(te(t)).1);
    let lift = RAMP_LIFT;

    let mut deck = (Vec::new(), Vec::new());
    let mut colored = (Vec::new(), Vec::new());
    // Its rows along it, a unit apart, and where its deck's inner edge stops
    // meeting a road's deck and runs clear of it (or the other way about), a
    // row each side of the change: then its deck changes width square across
    // the road, where the road's does at the gore's nose. Each row as the
    // `t` it stands at and the `t` its deck's width is taken at.
    let steps = shape.length.ceil() as u32;
    let changes = vec![shape.meets, shape.length - shape.meets];
    // Along this ramp, which an entrance runs the other way.
    let mut changes: Vec<f64> = changes.into_iter().map(te).collect();
    changes.sort_by(f64::total_cmp);
    let mut rows: Vec<(f64, f64)> = Vec::new();
    for i in 0..=steps {
        let t = f64::from(i).min(shape.length);
        if let Some(&(last, _)) = rows.last() {
            for &at in changes.iter().filter(|at| last < **at && t > **at) {
                rows.push((at, at - 1e-6));
                rows.push((at, at + 1e-6));
            }
        }
        rows.push((t, t));
    }
    let ts: Vec<f64> = rows.iter().map(|&(t, _)| t).collect();
    // Up out of the deck where it is: tilted back as it climbs (or forward
    // as it drops), level across it.
    let centre = |t: f64| {
        let p = lanes::ramp_point_on(crossing.kind, ramp, side, t.clamp(0.0, shape.length));
        at(p.u, p.x, p.y)
    };
    for &(t, look) in &rows {
        let p = lanes::ramp_point_on(crossing.kind, ramp, side, t);
        let right = p.right();
        let (left_edge, right_edge) = edges(look);
        let v = (t / f64::from(ROAD_MARKING_PERIOD)) as f32;
        let normal = surface_normal(
            minus(centre(t + 0.5), centre(t - 0.5)),
            minus(at(p.u + right.x, p.x + right.y, p.y), at(p.u, p.x, p.y)),
        );
        for edge in [left_edge, right_edge] {
            let (u, x) = (p.u + right.x * edge, p.x + right.y * edge);
            let tex = [(edge / f64::from(ROAD_WIDTH)) as f32 + 0.5, v];
            push_textured(&mut deck.0, at(u, x, p.y + lift), normal, tex);
        }
    }
    for r in 0..rows.len() as u32 - 1 {
        let (bl, br, fl, fr) = (2 * r, 2 * r + 1, 2 * r + 2, 2 * r + 3);
        deck.1.extend_from_slice(&[bl, br, fr, bl, fr, fl]);
    }

    let heading_at = |p: &lanes::RampPoint| (theta + p.phi) as f32;
    let point = |t: f64, across: f64, dy: f32| {
        let p = lanes::ramp_point_on(crossing.kind, ramp, side, t);
        let right = p.right();
        at(
            p.u + right.x * across,
            p.x + right.y * across,
            p.y + lift + dy,
        )
    };
    let ground = GROUND_Y;
    let landed = shape.length;
    // Its inner rail stops beside the crossing road's carriageway, at the
    // nose of the gore where it meets it, at its level.
    let joins = shape.landed();
    // Its lines run on to where it is a lane of the crossing road, as they
    // do from where it left the road.
    let painted = shape.length - 3.0;
    for pair in ts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b - a < 1e-9 {
            continue;
        }
        // Paint: yellow along both edges of its lane.
        if (3.0..painted).contains(&te(0.5 * (a + b))) {
            for across in [-1.5, 1.5] {
                let w = f64::from(0.5 * LINE_WIDTH);
                push_flat_quad(
                    &mut colored.0,
                    &mut colored.1,
                    [
                        point(a, across - w, PAINT_LIFT),
                        point(a, across + w, PAINT_LIFT),
                        point(b, across + w, PAINT_LIFT),
                        point(b, across - w, PAINT_LIFT),
                    ],
                    PAINT_YELLOW,
                );
            }
        }
    }
    // Rails: the outer from the start down to where it merges; the inner from
    // the gore's nose to where it lands beside the crossing road. Under its
    // deck: its slab, where it stands clear of the ground, and lower down,
    // solid to the road under it. Each swept along it, up and down and round.
    let rail_at = |rail_side: f64, t: f64| {
        if rail_side == inner {
            inner * inner_rail(t)
        } else {
            rail_side * f64::from(RAMP_RAIL)
        }
    };
    let surface = |t: f64| lanes::ramp_point_on(crossing.kind, ramp, side, t).y + lift;
    let top = |t: f64| surface(t) - 0.03;
    let depth = |t: f64| {
        if surface(t) - lift - RAMP_SLAB > ground + 0.2 {
            RAMP_SLAB
        } else {
            (top(t) - (lanes::crossing_y() - 0.02)).max(0.0)
        }
    };
    let rail_runs = [(-inner, 0.0, landed), (inner, shape.nose, joins)];
    let mut rails = [Runs::new(false), Runs::new(false)];
    let mut slab = Runs::new(true);
    for pair in rows.windows(2) {
        let ((a, look_a), (b, look_b)) = (pair[0], pair[1]);
        if b - a < 1e-9 {
            continue;
        }
        let (ea, eb) = (te(a), te(b));
        for (&(rail_side, from, to), runs) in rail_runs.iter().zip(&mut rails) {
            if ea.min(eb) >= from && ea.max(eb) <= to {
                let (xa, xb) = (rail_at(rail_side, a), rail_at(rail_side, b));
                runs.piece((a, xa, xa), (b, xb, xb));
            }
        }
        let mid = 0.5 * (a + b);
        if te(mid) < shape.length && depth(mid) > 0.05 {
            let ((la, ra), (lb, rb)) = (edges(look_a), edges(look_b));
            slab.piece((a, la, ra), (b, lb, rb));
        }
    }
    let place = |t: f64, across: f64, y: f32| {
        let p = lanes::ramp_point_on(crossing.kind, ramp, side, t);
        let right = p.right();
        at(p.u + right.x * across, p.x + right.y * across, y)
    };
    for runs in &rails {
        runs.sweep_rails(&mut colored.0, &mut colored.1, &place, &surface);
    }
    slab.sweep_concrete(&mut colored.0, &mut colored.1, &place, &top, &depth);
    // Posts along the rails, and piers.
    let mut t = 0.0;
    while t <= shape.length {
        let p = lanes::ramp_point_on(crossing.kind, ramp, side, t);
        let e = te(t);
        for (rail_side, from, to) in [(-inner, 0.0, landed), (inner, shape.nose, joins)] {
            if (from..=to).contains(&e) {
                let across = if rail_side == inner {
                    inner * inner_rail(t)
                } else {
                    rail_side * f64::from(RAMP_RAIL)
                };
                let c = point(t, across, 0.0);
                push_post(
                    &mut colored.0,
                    &mut colored.1,
                    c,
                    p.y + lift,
                    heading_at(&p),
                );
            }
        }
        let bottom = p.y - 0.02 - RAMP_SLAB;
        if bottom - ground > 1.5 && (t / RAMP_PIER_SPACING).fract() < 1e-9 && t > 0.0 {
            let column = 0.5 * (bottom - ground);
            let c = point(t, 0.0, 0.0);
            push_turned_box(
                &mut colored.0,
                &mut colored.1,
                [c[0], ground + column, c[2]],
                [0.5, column, 0.5],
                heading_at(&p),
                CONCRETE,
            );
        }
        t += f64::from(GUARDRAIL_POST_SPACING);
    }

    // The crash cushion at the gore's nose, between the road's two-lane edge
    // and the ramp's deck.
    let nose = lanes::ramp_point_on(crossing.kind, ramp, side, te(shape.nose));
    let (edge, ramp_edge) = (
        f64::from(LANE_WIDTH),
        nose.x.abs() - f64::from(RAMP_HALF) * nose.phi.cos(),
    );
    push_turned_box(
        &mut colored.0,
        &mut colored.1,
        at(nose.u, sign * 0.5 * (edge + ramp_edge), nose.y + 0.4),
        [(0.5 * (ramp_edge - edge)) as f32, 0.4, 1.0],
        theta as f32,
        CUSHION_COLOR,
    );
    (deck, colored)
}

/// The flat ground under everything: one square [`GROUND_SPAN`] across,
/// level, the valley's green, drawn under the player wherever it is. It is the
/// ground wherever the terrain does not reach.
pub(crate) fn ground_geometry() -> Geometry {
    let half = 0.5 * GROUND_SPAN;
    let mut ground = (Vec::new(), Vec::new());
    push_flat_quad(
        &mut ground.0,
        &mut ground.1,
        [
            [-half, 0.0, half],
            [half, 0.0, half],
            [half, 0.0, -half],
            [-half, 0.0, -half],
        ],
        VALLEY_COLOR,
    );
    ground
}

/// How far across the flat ground reaches: past the far plane every way.
const GROUND_SPAN: f32 = 1200.0;

/// The valley floor's green.
const VALLEY_COLOR: [f32; 3] = [0.20, 0.28, 0.17];

/// Where a streetlight's light shines down from, in the streetlight's local
/// space: just under the middle of its lamp head.
pub(crate) fn streetlamp_position() -> Vec3 {
    Vec3::new(-STREETLIGHT_REACH + 0.2, STREETLIGHT_H - 0.3, 0.0)
}

/// The arrow on an exit sign's panel ([`crate::exit_signs`]), in its
/// placement's frame (across `+X`, up `+Y`, facing `+Z`, back down the road):
/// the panel over the lanes on its right, and on it, slanting up and off
/// toward the exit there (mirrored with the sign for an exit on the left).
/// White, a hair in front of the panel's face.
pub(crate) fn exit_sign_legend() -> Geometry {
    let [depth, height, span] = SIGN_SCALE;
    let face = -SIGN_PANEL_FACE * depth + 0.03;
    let (bottom, top) = (SIGN_PANEL_Y[0] * height, SIGN_PANEL_Y[1] * height);
    let (inner, outer) = (SIGN_PANEL_SPAN[0] * span, SIGN_PANEL_SPAN[1] * span);
    let tall = top - bottom;
    // The arrow's length, its shaft's half width, and its head's half width
    // and length, against the panel's height.
    let (length, shaft, head_half, head) = (0.72 * tall, 0.085 * tall, 0.25 * tall, 0.32 * tall);
    let centre = Vec2::new(0.5 * (inner + outer), 0.5 * (bottom + top));
    // Half a right angle off straight up, toward the exit.
    let along = Vec2::new(1.0, 1.0).normalize();
    let across = along.perp();
    let (tail, neck, tip) = (
        centre - along * (0.5 * length),
        centre + along * (0.5 * length - head),
        centre + along * (0.5 * length),
    );
    let at = |p: Vec2| [p.x, p.y, face];
    let mut legend = (Vec::new(), Vec::new());
    for corners in [
        [
            at(tail - across * shaft),
            at(tail + across * shaft),
            at(neck + across * shaft),
            at(neck - across * shaft),
        ],
        [
            at(neck - across * head_half),
            at(neck + across * head_half),
            at(tip),
            at(tip),
        ],
    ] {
        push_quad(
            &mut legend.0,
            &mut legend.1,
            corners,
            [0.0, 0.0, 1.0],
            LEGEND_WHITE,
        );
    }
    legend
}

/// The white of an exit sign's legend, linear.
const LEGEND_WHITE: [f32; 3] = [0.88, 0.88, 0.86];

/// Build one streetlight, local origin at the foot of its pole so a spawn
/// transform stands it on the road deck: a pole [`STREETLIGHT_H`] tall and an arm
/// reaching [`STREETLIGHT_REACH`] toward local `-X`, and the lamp head at the
/// arm's end, around [`streetlamp_position`].
///
/// Returned as two meshes, `(pole and arm, lamp head)`, so the lamp head can be
/// drawn glowing at night on its own. Built for the right-hand row, whose arm
/// reaches in over the road; the left-hand row stands turned half a turn about
/// `Y`. Packed on the `[pos,normal,color]` layout (untextured pipeline).
pub(crate) fn streetlight_geometry() -> (Geometry, Geometry) {
    let pole_color = [0.34, 0.35, 0.37];
    let lamp_color = [0.82, 0.82, 0.78];

    let mut pole = (Vec::new(), Vec::new());
    // The pole, and the arm along its top reaching over the road.
    push_box(
        &mut pole.0,
        &mut pole.1,
        [0.0, STREETLIGHT_H * 0.5, 0.0],
        [0.09, STREETLIGHT_H * 0.5, 0.09],
        pole_color,
    );
    push_box(
        &mut pole.0,
        &mut pole.1,
        [-STREETLIGHT_REACH * 0.5, STREETLIGHT_H - 0.06, 0.0],
        [STREETLIGHT_REACH * 0.5, 0.05, 0.05],
        pole_color,
    );

    // The lamp head under the end of the arm, just above where its light sits: a
    // flat box, longer along the road than across it.
    let mut lamp = (Vec::new(), Vec::new());
    let light = streetlamp_position();
    push_box(
        &mut lamp.0,
        &mut lamp.1,
        [light.x, STREETLIGHT_H - 0.16, light.z],
        [0.2, 0.06, 0.36],
        lamp_color,
    );

    (pole, lamp)
}

/// Ground height at lateral position `x`: a flat valley floor at [`GROUND_Y`] out to
/// [`TERRAIN_FLAT_HALF`] (so the road platform and the building rows sit on level
/// ground), then rising into rolling hills that crest near [`HILL_CREST`] at the
/// sheet's edges.
pub(crate) fn terrain_height(x: f32) -> f32 {
    terrain_height_beyond(x, TERRAIN_FLAT_HALF)
}

/// [`terrain_height`], its valley floor flat out to `flat_half` either side:
/// a district's ([`crate::city::Districts::flat_half`]), out past its back
/// row. The hills climb from there to the same crest at the sheet's edge.
pub(crate) fn terrain_height_beyond(x: f32, flat_half: f32) -> f32 {
    let ax = x.abs();
    let span = (TERRAIN_W * 0.5 - flat_half).max(f32::EPSILON);
    let t = ((ax - flat_half).max(0.0) / span).clamp(0.0, 1.0);
    // Ease in so the ground leaves the valley floor gently, then climbs.
    let climb = t.powf(1.4) * (HILL_CREST - GROUND_Y);
    // Rolling variation, faded in with the climb so the valley floor stays level.
    let roll = 2.2 * ((x * 0.11).sin() * 0.6 + (x * 0.29 + 1.3).sin() * 0.4);
    GROUND_Y + climb + t * roll
}

/// Ground height at lateral position `x` around an interchange: level at
/// [`GROUND_Y`] out to [`INTERCHANGE_FLAT_HALF`], then climbing back up to the
/// hills ([`terrain_height`]) over [`INTERCHANGE_CUT`].
pub(crate) fn interchange_floor(x: f32) -> f32 {
    let t = ((x.abs() - INTERCHANGE_FLAT_HALF) / INTERCHANGE_CUT).clamp(0.0, 1.0);
    let rise = t * t * (3.0 - 2.0 * t);
    GROUND_Y + rise * (terrain_height(x) - GROUND_Y)
}

/// Build one chunk of the ground terrain: the stretch `lot.length` long
/// along the road centred `lot.centre`, bent along it in rows every
/// [`TERRAIN_ROW`], each row [`TERRAIN_W`] across with every column's height from
/// [`terrain_height`] (so the valley floor follows the road through every curve).
/// Colored green, lighter toward the hilltops, and as `soil` says where the
/// grass gives way (given where along the road and across it, and the grass's
/// colour there). Packed on the `[pos,normal,color]` layout (untextured
/// pipeline), relative to the centreline at the chunk's middle.
///
/// The sheet is [`TERRAIN_W`] / 2 = 130 to each side, inside the road's tightest
/// radius, so its rows never cross on the inside of a curve.
pub(crate) fn terrain_geometry(
    lot: Lot<'_>,
    soil: &dyn Fn(f64, f32, [f32; 3]) -> [f32; 3],
) -> (Vec<u8>, Vec<u32>) {
    terrain_geometry_under(lot, &|_, _| 0.0, soil)
}

/// [`terrain_geometry`], its ground the forest's floor ([`FOREST_FLOOR`])
/// as much as `cover` says at each place along the road and across it, `0`
/// to `1` ([`crate::forest`]).
pub(crate) fn terrain_geometry_under(
    lot: Lot<'_>,
    cover: &dyn Fn(f64, f32) -> f32,
    soil: &dyn Fn(f64, f32, [f32; 3]) -> [f32; 3],
) -> (Vec<u8>, Vec<u32>) {
    let hill_color = [0.36, 0.42, 0.33];

    let mut bytes: Vec<u8> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    let push_vertex = |bytes: &mut Vec<u8>, pos: [f32; 3], color: [f32; 3]| {
        for f in pos {
            bytes.extend_from_slice(&f.to_ne_bytes());
        }
        for f in [0.0f32, 1.0, 0.0] {
            bytes.extend_from_slice(&f.to_ne_bytes());
        }
        for f in color {
            bytes.extend_from_slice(&f.to_ne_bytes());
        }
    };

    let rows = (lot.length / f64::from(TERRAIN_ROW)).round().max(1.0) as u32;
    let columns = TERRAIN_COLUMNS as usize + 1;
    bytes.reserve((rows as usize + 1) * columns * 36);
    indices.reserve(rows as usize * TERRAIN_COLUMNS as usize * 6);
    let back = lot.centre - 0.5 * lot.length;
    // Where the chunk is drawn from, and each row's place on the road: the
    // road asked once a row, not once a vertex.
    let anchor = lot.road.pose(lot.centre).at;
    for r in 0..=rows {
        let s = back + lot.length * f64::from(r) / f64::from(rows);
        let pose = lot.road.pose(s);
        // The district's ground: its colour, and how far it stays level.
        let districts = lot.road.districts();
        let (valley_color, flat) = (districts.ground(s), districts.flat_half(s));
        // What holds all along the row, either side of the road: how open an
        // interchange leaves the ground, and on a two-way road's median side,
        // how far the valley floor reaches on past its other carriageway.
        let two_way = lanes::two_way(lot.road, s);
        let [left, right] = [Side::Left, Side::Right].map(|side| {
            let shift = if two_way == Some(side) {
                lanes::far_centre()
            } else {
                0.0
            };
            (lot.road.openness(s, side), shift)
        });
        let corridor = lot.road.corridor(s);
        for i in 0..=TERRAIN_COLUMNS {
            let u = i as f32 / TERRAIN_COLUMNS as f32;
            let x = (u - 0.5) * TERRAIN_W;
            let (open, shift) = if x < 0.0 { left } else { right };
            let from_valley = x.signum() * (x.abs() - shift).max(0.0);
            let hills = terrain_height_beyond(from_valley, flat);
            let y = hills + open * (interchange_floor(from_valley) - hills);
            // Along a crossing road, level right out to the edge.
            let y = y + corridor * (GROUND_Y - y);
            // Blend the color with how high this column climbed. An
            // interchange's open ground is grass whatever the district.
            let t = ((y - GROUND_Y) / (HILL_CREST - GROUND_Y)).clamp(0.0, 1.0);
            let floor =
                [0, 1, 2].map(|c| valley_color[c] + (VALLEY_COLOR[c] - valley_color[c]) * open);
            let grass = [0, 1, 2].map(|c| floor[c] + (hill_color[c] - floor[c]) * t);
            // Dirt where the city has worn the grass away, and under the
            // forest, its floor.
            let ground = soil(s, x, grass);
            let under = cover(s, x);
            let color = [0, 1, 2].map(|c| ground[c] + (FOREST_FLOOR[c] - ground[c]) * under);
            let at = pose.beside(f64::from(x)) - anchor;
            push_vertex(&mut bytes, [at.x as f32, y, -at.y as f32], color);
        }
    }

    // Each quad: this row and the next one forward, this column and the next.
    let columns = columns as u32;
    for r in 0..rows {
        for i in 0..TERRAIN_COLUMNS {
            let n = r * columns + i; // this row, this column
            let f = n + columns; // next row forward, this column
            indices.extend_from_slice(&[n, f, f + 1, n, f + 1, n + 1]);
        }
    }

    (bytes, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::SEED;

    /// The positions and normals of a `[pos,normal,color]` mesh's vertices.
    fn colored_vertices(bytes: &[u8]) -> Vec<(Vec3, Vec3)> {
        bytes
            .chunks_exact(36)
            .map(|v| {
                let f = |i: usize| f32::from_ne_bytes(v[4 * i..4 * i + 4].try_into().expect("f32"));
                (Vec3::new(f(0), f(1), f(2)), Vec3::new(f(3), f(4), f(5)))
            })
            .collect()
    }

    #[test]
    fn an_exit_signs_arrow_points_up_and_off_toward_its_exit() {
        let [depth, height, span] = SIGN_SCALE;
        let face = -SIGN_PANEL_FACE * depth;
        let (bottom, top) = (SIGN_PANEL_Y[0] * height, SIGN_PANEL_Y[1] * height);
        let (inner, outer) = (SIGN_PANEL_SPAN[0] * span, SIGN_PANEL_SPAN[1] * span);
        let (bytes, _) = exit_sign_legend();
        let vertices = colored_vertices(&bytes);
        // One arrow, its shaft and its head, on the panel's face, facing back
        // down the road, and within it.
        assert_eq!(vertices.len(), 2 * 4);
        for (p, normal) in &vertices {
            assert!(p.z > face && p.z < face + 0.05, "{p} off the face");
            assert_eq!(*normal, Vec3::Z);
            assert!(
                (inner..outer).contains(&p.x) && (bottom..top).contains(&p.y),
                "{p}"
            );
        }
        // From its tail (the middle of its shaft's first edge) to its tip
        // (its head's last corner): up and off to the right, toward the exit
        // on that side (the sign, arrow and all, mirrored for one on the
        // left).
        let tail = 0.5 * (vertices[0].0 + vertices[1].0);
        let tip = vertices[7].0;
        let way = (tip - tail).normalize();
        assert!((way.x - way.y).abs() < 1e-4 && way.x > 0.7, "{way}");
    }

    #[test]
    fn runs_carry_on_where_they_end_and_begin_anew_past_a_gap_or_a_jump() {
        // A rail goes on along its rows; past a row it skips, or where it
        // moves across at a stroke, it begins again.
        let mut rail = Runs::new(false);
        rail.piece((0.0, 1.0, 1.0), (1.0, 1.0, 1.0));
        rail.piece((1.0, 1.0, 1.0), (2.0, 1.2, 1.2));
        rail.piece((3.0, 1.2, 1.2), (4.0, 1.2, 1.2));
        rail.piece((4.0, 4.9, 4.9), (5.0, 4.9, 4.9));
        let lengths: Vec<usize> = rail.runs.iter().map(Vec::len).collect();
        assert_eq!(lengths, [3, 2, 2]);
        // A slab steps square across where it widens, and goes on.
        let mut slab = Runs::new(true);
        slab.piece((0.0, -5.0, 5.0), (1.0, -5.0, 5.0));
        slab.piece((1.0, -5.0, 8.0), (2.0, -5.0, 8.0));
        assert_eq!(
            slab.runs,
            [vec![
                (0.0, -5.0, 5.0),
                (1.0, -5.0, 5.0),
                (1.0, -5.0, 8.0),
                (2.0, -5.0, 8.0)
            ]]
        );
    }

    #[test]
    fn a_swept_beam_runs_edge_to_edge_through_its_sections() {
        // A rail's beam dropping and drifting across as it goes, as one does
        // down a ramp's curve.
        let section = |i: usize| {
            let (along, y, x) = (-(i as f32), -0.2 * i as f32, 0.05 * i as f32);
            [
                [x - 0.05, y, along],
                [x + 0.05, y, along],
                [x + 0.05, y + 0.1, along],
                [x - 0.05, y + 0.1, along],
            ]
        };
        let sections: Vec<_> = (0..5).map(section).collect();
        let (mut bytes, mut indices) = (Vec::new(), Vec::new());
        push_swept(&mut bytes, &mut indices, &sections, RAIL_COLOR);
        // Four sides from each section to the next, and its two ends.
        assert_eq!(indices.len(), (4 * 4 + 2) * 6);
        // Every corner one of the sections': none standing proud, as a box
        // to each piece would on a slope.
        let corners: Vec<Vec3> = sections.iter().flatten().map(|&c| Vec3::from(c)).collect();
        let vertices = colored_vertices(&bytes);
        for (p, _) in &vertices {
            assert!(corners.iter().any(|c| c.distance(*p) < 1e-6), "{p}");
        }
        // Each side facing out: under, right, over and left, piece by piece.
        for (piece, quads) in vertices.chunks_exact(16).take(4).enumerate() {
            let normal = |k: usize| quads[4 * k].1;
            assert!(normal(0).y < -0.9, "{piece}: under {}", normal(0));
            assert!(normal(1).x > 0.9, "{piece}: right {}", normal(1));
            assert!(normal(2).y > 0.9, "{piece}: over {}", normal(2));
            assert!(normal(3).x < -0.9, "{piece}: left {}", normal(3));
        }
        // And its ends facing away along it.
        let ends = &vertices[64..];
        assert!(ends[0].1.z > 0.9 && ends[4].1.z < -0.9);
    }

    #[test]
    fn a_surfaces_normal_is_straight_up_on_the_level_and_tilts_back_on_a_climb() {
        // Level: exactly up, whichever way it runs.
        for along in [[0.0, 0.0, -1.0], [3.0, 0.0, 1.0], [-1.0, 0.0, 0.2]] {
            let across = [-along[2], 0.0, along[0]];
            assert_eq!(surface_normal(along, across), [0.0, 1.0, 0.0]);
            assert_eq!(
                surface_normal(across, along),
                [0.0, 1.0, 0.0],
                "either order"
            );
        }
        // Climbing along -Z at one in five: tilted back toward +Z by its grade.
        let n = Vec3::from_array(surface_normal([0.0, 0.2, -1.0], [1.0, 0.0, 0.0]));
        assert!((n.length() - 1.0).abs() < 1e-6);
        assert!(n.z > 0.0 && n.y > 0.0);
        assert!((n.z / n.y - 0.2).abs() < 1e-6, "{n}");
    }

    /// The vertices' positions and normals in a textured mesh's bytes.
    fn textured_vertices(bytes: &[u8]) -> Vec<(Vec3, Vec3)> {
        let f = |b: &[u8]| f32::from_ne_bytes(b.try_into().expect("4 bytes"));
        bytes
            .chunks_exact(32)
            .map(|v| {
                let at = |o: usize| {
                    Vec3::new(f(&v[o..o + 4]), f(&v[o + 4..o + 8]), f(&v[o + 8..o + 12]))
                };
                (at(0), at(12))
            })
            .collect()
    }

    #[test]
    fn a_deck_climbing_a_ramp_faces_back_along_its_grade_and_a_headlight_lights_it() {
        let mut road = Road::new(SEED).on_ground(true);
        road.extend_to(12_000.0, 0.5);
        let c = *road
            .crossings()
            .find(|c| c.kind.above() && c.kind.has_exit() && c.kind != Kind::Ascent)
            .expect("an exit up");
        lanes::take_exit(&mut road, &c);
        let t = road.taken().expect("taken");
        road.extend_to(t.s + t.length + 100.0, 0.5);
        let mut checked = 0;
        let mut s = t.s - 30.0;
        while s < t.s + t.length + 30.0 {
            // A short lot, so its rows' grades are all about the grade at `s`.
            let lot = Lot {
                road: &road,
                centre: s,
                length: 1.0,
            };
            let slope = road.rise(s + 0.5) - road.rise(s - 0.5);
            let forward = Road::forward(road.heading(s));
            for (_, n) in textured_vertices(&deck_geometry(lot).0) {
                if (road.rise(s + 1.0) - road.rise(s - 1.0)).abs() < 1e-5 {
                    assert_eq!(n, Vec3::Y, "level at {s}");
                } else {
                    // Facing back down the climb, by about its grade.
                    let tilt = (-n.dot(forward)).atan2(n.y).to_degrees();
                    let grade = slope.atan().to_degrees();
                    assert!(
                        (tilt - grade).abs() < 2.0,
                        "{tilt:.1} against {grade:.1} at {s}"
                    );
                }
            }
            let ahead_slope = road.rise(s + 8.5) - road.rise(s + 7.5);
            if slope > 0.15 && (ahead_slope - slope).abs() < 0.01 {
                // On a steady climb, a lamp 0.6 over the road lights it 8
                // ahead: the road there faces it. (Straight up, it faced away:
                // the road 8 ahead is above the lamp.)
                let ahead = lot.local(s + 8.0, 0.0, deck_y(&road, s + 8.0));
                let lamp = Vec3::from_array(lot.local(s, 0.0, deck_y(&road, s) + 0.6));
                let n = Vec3::from_array(deck_normal(lot, s + 8.0));
                assert!((lamp - Vec3::from_array(ahead)).dot(n) > 0.0, "at {s}");
                assert!(
                    (lamp - Vec3::from_array(ahead)).dot(Vec3::Y) < 0.0,
                    "the road ahead is above the lamp"
                );
                checked += 1;
            }
            s += 1.5;
        }
        assert!(checked > 5, "only {checked} climbing lots");
    }

    #[test]
    fn a_ramps_deck_faces_back_where_it_climbs_and_straight_up_where_it_is_level() {
        let mut road = Road::new(SEED).on_ground(true);
        road.extend_to(12_000.0, 0.5);
        let c = *road
            .crossings()
            .find(|c| c.kind.above() && c.kind.has_exit() && c.kind != Kind::Ascent)
            .expect("an exit up");
        let lot = Lot {
            road: &road,
            centre: c.s,
            length: 6.0,
        };
        let (deck, _) = ramp_geometry(lot, &c, Ramp::Exit, false);
        let vertices = textured_vertices(&deck.0);
        let tilted = vertices.iter().filter(|(_, n)| n.y < 0.995).count();
        let level = vertices.iter().filter(|(_, n)| *n == Vec3::Y).count();
        assert!(tilted > 40 && level > 20, "{tilted} tilted, {level} level");
        // The steepest tilts by about the ramp's steepest grade.
        let steepest = vertices
            .iter()
            .map(|(_, n)| n.y.acos().to_degrees())
            .fold(0.0, f32::max);
        assert!(steepest > 10.0 && steepest < 14.0, "{steepest:.1}°");
    }

    /// The lots of the first `count` slots of a road laid `length` along.
    fn lots(road: &Road, count: i64) -> impl Iterator<Item = (i64, Lot<'_>)> {
        (1..=count).map(move |i| {
            (
                i,
                Lot {
                    road,
                    centre: i as f64 * 6.0,
                    length: 6.0,
                },
            )
        })
    }

    #[test]
    fn worn_pieces_lie_on_the_asphalt_grid_and_only_on_the_deck() {
        let mut road = Road::new(SEED);
        road.extend_to(6000.0, 0.5);
        let mut worn = 0;
        for (i, lot) in lots(&road, 900) {
            let Some(spot) = wear_spot(lot, hash_u64(i as u64)) else {
                continue;
            };
            worn += 1;
            // On the grid the texture repeats on: across the road from its left
            // edge, and along the lot from its front, where the deck's texture
            // starts over.
            let across = (spot.left + 0.5 * ROAD_WIDTH) / ASPHALT_TILE;
            assert!((across - across.round()).abs() < 1e-5, "{}", spot.left);
            let front = lot.back() + lot.length;
            let along = (front - spot.front) / f64::from(ASPHALT_TILE);
            assert!((along - along.round()).abs() < 1e-9);
            assert!(
                spot.front <= front
                    && spot.front - f64::from(WEAR_PIECE_LENGTH) >= lot.back() - 1e-9
            );
            assert!(spot.piece < WEAR_PIECES);
            for s in spot.rows() {
                let (left, right) = lanes::deck_edges(&road, s);
                assert!(
                    left <= spot.left && spot.left + ASPHALT_TILE <= right,
                    "off the deck at {s}"
                );
            }
            // The same seed lays the same piece in the same place.
            assert_eq!(wear_spot(lot, hash_u64(i as u64)), Some(spot));
        }
        let share = worn as f32 / 900.0;
        assert!(
            (share - WEAR_CHANCE).abs() < 0.06,
            "{share} of lots worn, for a chance of {WEAR_CHANCE}"
        );
    }

    #[test]
    fn a_worn_piece_maps_its_own_piece_of_the_atlas_just_above_the_deck() {
        let mut road = Road::new(SEED);
        road.extend_to(6000.0, 0.5);
        let (i, lot, spot) = lots(&road, 900)
            .find_map(|(i, lot)| wear_spot(lot, hash_u64(i as u64)).map(|s| (i, lot, s)))
            .expect("a worn lot");
        let (bytes, indices) = wear_geometry(lot, hash_u64(i as u64)).expect("its piece");
        let vertex = |k: usize| -> [f32; 8] {
            std::array::from_fn(|f| {
                let at = k * 32 + f * 4;
                f32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())
            })
        };
        let count = bytes.len() / 32;
        assert_eq!(indices.len(), (count / 4) * 6);
        let deck = deck_y(&road, spot.front);
        for k in 0..count {
            let v = vertex(k);
            let (u, tex_v) = (v[6], v[7]);
            let piece = spot.piece as f32 / WEAR_PIECES as f32;
            assert!(u >= piece - 1e-6 && u <= piece + 1.0 / WEAR_PIECES as f32 + 1e-6);
            assert!((-1e-6..=1.0 + 1e-6).contains(&tex_v));
            assert!(v[1] > deck - 0.5 && v[1] < deck + 0.5);
        }
        // The two ends of the strip map the top and bottom of the atlas.
        let vs: Vec<f32> = (0..count).map(|k| vertex(k)[7]).collect();
        assert!(vs.iter().any(|v| v.abs() < 1e-6) && vs.iter().any(|v| (v - 1.0).abs() < 1e-6));
    }

    #[test]
    fn a_two_way_roads_other_carriageway_is_the_mirror_of_its_own_deck() {
        let mut road = Road::new(SEED).with_median();
        road.extend_to(6000.0, 0.5);
        let c = *road.crossings().next().expect("an interchange");
        let m = lanes::mirror_line(&road, c.s).expect("two-way");
        let mut s = c.s - 300.0;
        while s < c.s + 300.0 {
            let (left, right) = lanes::deck_edges(&road, s);
            let (far_out, far_in) = mirrored_edges(&road, s, m);
            // Meeting at the median, and as far out beyond it as the road's
            // own reaches on its other side, narrowing where it narrows.
            assert!(
                (far_in - left).abs() < 1e-5 && (left - m).abs() < 1e-5,
                "at {s}"
            );
            assert!(((m - far_out) - (right - m)).abs() < 1e-5, "at {s}");
            s += 1.0;
        }
        assert_eq!(
            mirrored_edges(&road, c.s - 1000.0, m),
            far_carriageway(Side::Left),
            "a carriageway's width away from an interchange"
        );
    }

    #[test]
    fn a_ramp_lands_before_the_gore_where_it_meets_the_crossing_road() {
        // Down to a road below or up to one above, the same: at that road's
        // level by the nose of the gore where they meet, a gore's gap clear
        // of its two lanes there, and level from there as it merges.
        let shape = lanes::shape();
        let at = shape.landed();
        for above in [false, true] {
            let level = if above {
                GUARDRAIL_DECK_Y
            } else {
                lanes::crossing_y()
            };
            for (side, ramp) in [
                (Side::Right, Ramp::Exit),
                (Side::Left, Ramp::Exit),
                (Side::Right, Ramp::Entrance),
            ] {
                let t = if ramp == Ramp::Exit {
                    at
                } else {
                    shape.length - at
                };
                let nose = lanes::ramp_point(ramp, side, above, t);
                // At the road's level there, and from there on.
                assert!((nose.y - level).abs() < 0.01, "{above}: {}", nose.y);
                let mut on = at;
                while on <= shape.length {
                    let t = if ramp == Ramp::Exit {
                        on
                    } else {
                        shape.length - on
                    };
                    let p = lanes::ramp_point(ramp, side, above, t);
                    assert!((p.y - level).abs() < 0.01, "{above}: {} at {on}", p.y);
                    on += 1.0;
                }
                // Its deck a gore's gap clear of the edge of the road's two
                // lanes, as at the gore where it left the road it came along.
                let centre =
                    f64::from(lanes::median_x()) * if ramp == Ramp::Exit { -1.0 } else { 1.0 };
                let out = centre.signum() * (nose.u - centre);
                let ramp_edge = out - f64::from(RAMP_HALF) * nose.phi.sin().abs();
                let gap = ramp_edge - f64::from(0.5 * ROAD_WIDTH - LANE_WIDTH);
                assert!(
                    (gap - f64::from(crate::config::GORE_GAP)).abs() < 0.3,
                    "{gap}"
                );
            }
        }
        // Along it the crossing road is three lanes wide from there (two
        // before), and the ramp's deck meets its edge, never over it (nor,
        // above, under it), until none of it is left where it is the road's
        // outer lane.
        let half = f64::from(0.5 * ROAD_WIDTH);
        let (merge, end_u) = (shape.at(at).x, shape.centre(shape.length).u);
        let mut t = at - 5.0;
        while t <= shape.length {
            let p = shape.at(t);
            let inside = f64::from(lanes::ramp_inside(t).0);
            let x = p.x - inside * p.phi.cos();
            let out = end_u - p.u - inside * p.phi.sin();
            let road = carriageway_edge(x, merge, half);
            assert!(out >= road - 1e-6, "over the crossing road at {t}: {out}");
            t += 0.25;
        }
        assert_eq!(lanes::ramp_inside(shape.length).0, -RAMP_HALF);
    }

    #[test]
    fn a_crossing_road_above_never_overhangs_its_ramp_short_of_its_level() {
        // Wherever a ramp to or from the crossing road above is any lower
        // than that road's deck, a car in its lane is clear of that deck's
        // edge: the road is two lanes wide there, a gore between, and the
        // ramp only comes alongside it once it is up at its level. (It is
        // nearest at the nose of the gore, where it is up.)
        let half = f64::from(0.5 * ROAD_WIDTH);
        let shape = lanes::shape();
        let merge = shape.at(shape.landed()).x;
        let car = 1.0;
        for side in [Side::Left, Side::Right] {
            for ramp in [Ramp::Exit, Ramp::Entrance] {
                let centre =
                    f64::from(lanes::median_x()) * if ramp == Ramp::Exit { -1.0 } else { 1.0 };
                let mut checked = 0;
                let mut t = 0.0;
                while t <= shape.length {
                    let p = lanes::ramp_point(ramp, side, true, t);
                    if p.y < GUARDRAIL_DECK_Y - 0.05 {
                        let out = centre.signum() * (p.u - centre);
                        let edge = carriageway_edge(side.sign() * p.x, merge, half);
                        assert!(
                            out - car >= edge,
                            "{side:?} {ramp:?}: the deck reaches {edge} out over a car {out} \
                             out, {t} along its ramp"
                        );
                        checked += 1;
                    }
                    t += 0.5;
                }
                assert!(checked > 100, "the ramp climbed for only {checked} steps");
            }
        }
    }

    #[test]
    fn on_a_two_way_road_the_ground_stays_under_both_carriageways() {
        let mut road = Road::new(SEED).on_ground(true);
        road.extend_to(2000.0, 0.5);
        for centre in [300.0, 900.0, 1500.0] {
            let lot = Lot {
                road: &road,
                centre,
                length: f64::from(TERRAIN_ROW) * 4.0,
            };
            let (bytes, _) = terrain_geometry(lot, &|_, _, grass| grass);
            let anchor = road.pose(centre).at;
            let floats: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            let (far_lo, far_hi) = far_carriageway(Side::Left);
            let mut checked = 0;
            for vertex in floats.chunks_exact(9) {
                let plane = anchor + DVec2::new(f64::from(vertex[0]), -f64::from(vertex[2]));
                let (_, across) = road.locate(plane, centre);
                let across = across as f32;
                if (far_lo - 1.0..0.5 * ROAD_WIDTH + 1.0).contains(&across) {
                    checked += 1;
                    assert!(
                        vertex[1] <= GROUND_Y + 1e-4,
                        "ground at {} above the valley floor {across} across",
                        vertex[1]
                    );
                }
            }
            assert!(checked > 10, "only {checked} vertices under the road");
            assert!(far_hi < 0.0);
        }
    }
}
