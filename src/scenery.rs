// Copyright (c) 2026 NoSlopWorks. All rights reserved.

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

use stickshift_math::glam::Vec3;

use crate::config::{
    GROUND_Y, GUARDRAIL_DECK_Y, GUARDRAIL_H, GUARDRAIL_POST_HALF, GUARDRAIL_POST_SPACING,
    GUARDRAIL_X, HILL_CREST, ROAD_MARKING_PERIOD, ROAD_WIDTH, STREETLIGHT_H, STREETLIGHT_REACH,
    TERRAIN_COLUMNS, TERRAIN_FLAT_HALF, TERRAIN_ROW, TERRAIN_W,
};
use crate::road::Road;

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
    fn back(&self) -> f64 {
        self.centre - 0.5 * self.length
    }

    /// The point `across` the road from the centreline at `s`, at height `y`,
    /// relative to the centreline at the lot's middle, in world axes.
    fn local(&self, s: f64, across: f32, y: f32) -> [f32; 3] {
        let anchor = self.road.pose(self.centre).at;
        let at = self.road.pose(s).beside(f64::from(across)) - anchor;
        [at.x as f32, y, -at.y as f32]
    }

    /// The road's heading at `s`.
    fn heading(&self, s: f64) -> f32 {
        self.road.heading(s) as f32
    }

    /// Rows across the lot every [`LOT_ROW`] along it, back to front: where
    /// each is along the road.
    fn rows(&self) -> impl Iterator<Item = f64> + '_ {
        let n = (self.length / LOT_ROW).round().max(1.0) as usize;
        (0..=n).map(move |i| self.back() + self.length * i as f64 / n as f64)
    }
}

/// Spacing of the rows a lot's meshes bend at, along the road. On the road's
/// tightest curve a straight unit strays under a millimetre from the arc.
const LOT_ROW: f64 = 1.0;

/// Append one textured vertex (`[pos,normal,uv]`).
fn push_textured(bytes: &mut Vec<u8>, pos: [f32; 3], normal: [f32; 3], uv: [f32; 2]) {
    for f in pos.into_iter().chain(normal).chain(uv) {
        bytes.extend_from_slice(&f.to_ne_bytes());
    }
}

/// Build one lot's road deck: the asphalt strip across all the lanes and the
/// shoulders, on the textured `[pos,normal,uv]` layout.
///
/// It is the road tile bent along the road: [`ROAD_WIDTH`] wide at
/// [`GUARDRAIL_DECK_Y`], with the texture across it once (`U` from the left edge
/// to the right) and its markings running down it every [`ROAD_MARKING_PERIOD`]
/// (`V` rising toward the back). A lot is a whole number of periods, so the
/// dashes run on unbroken from one lot to the next.
pub(crate) fn deck_geometry(lot: Lot<'_>) -> Geometry {
    let mut bytes = Vec::new();
    let mut indices = Vec::new();
    let half = ROAD_WIDTH * 0.5;
    let front = lot.centre + 0.5 * lot.length;
    let up = [0.0, 1.0, 0.0];
    for s in lot.rows() {
        let v = ((front - s) / f64::from(ROAD_MARKING_PERIOD)) as f32;
        push_textured(
            &mut bytes,
            lot.local(s, -half, GUARDRAIL_DECK_Y),
            up,
            [0.0, v],
        );
        push_textured(
            &mut bytes,
            lot.local(s, half, GUARDRAIL_DECK_Y),
            up,
            [1.0, v],
        );
    }
    let rows = (bytes.len() / 32 / 2) as u32;
    for r in 0..rows - 1 {
        // Back left, back right, front right, front left: the winding of a
        // box's top face.
        let (bl, br, fl, fr) = (2 * r, 2 * r + 1, 2 * r + 2, 2 * r + 3);
        indices.extend_from_slice(&[bl, br, fr, bl, fr, fl]);
    }
    (bytes, indices)
}

/// Build one lot's guardrails, one along each road edge at ±[`GUARDRAIL_X`] on
/// the deck: two horizontal metal rails, bent along the road in short straight
/// pieces, and posts every [`GUARDRAIL_POST_SPACING`] along the road (counted
/// from the road's start, so they keep their spacing from one lot to the next,
/// where an end post stands in both). Packed on the `[pos,normal,color]` layout
/// (untextured pipeline).
pub(crate) fn rail_geometry(lot: Lot<'_>) -> Geometry {
    let rail_color = [0.62, 0.63, 0.66];
    let post_color = [0.40, 0.41, 0.44];
    let mut bytes = Vec::new();
    let mut indices = Vec::new();
    let rows: Vec<f64> = lot.rows().collect();
    let spacing = f64::from(GUARDRAIL_POST_SPACING);

    for sign in [-1.0f32, 1.0] {
        let across = sign * GUARDRAIL_X;
        for pair in rows.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let mid = 0.5 * (a + b);
            let (pa, pb) = (lot.local(a, across, 0.0), lot.local(b, across, 0.0));
            let half_len = 0.5 * ((pb[0] - pa[0]).hypot(pb[2] - pa[2]));
            let centre = lot.local(mid, across, 0.0);
            for (y, half_y) in [(GUARDRAIL_H, 0.07), (GUARDRAIL_H * 0.6, 0.055)] {
                push_turned_box(
                    &mut bytes,
                    &mut indices,
                    [centre[0], GUARDRAIL_DECK_Y + y, centre[2]],
                    [0.05, half_y, half_len],
                    lot.heading(mid),
                    rail_color,
                );
            }
        }
        let first = (lot.back() / spacing).ceil() as i64;
        let last = ((lot.back() + lot.length) / spacing).floor() as i64;
        for post in first..=last {
            let s = post as f64 * spacing;
            let at = lot.local(s, across, GUARDRAIL_DECK_Y + GUARDRAIL_H * 0.5);
            push_turned_box(
                &mut bytes,
                &mut indices,
                at,
                [GUARDRAIL_POST_HALF, GUARDRAIL_H * 0.5, GUARDRAIL_POST_HALF],
                lot.heading(s),
                post_color,
            );
        }
    }
    (bytes, indices)
}

/// Where a streetlight's light shines down from, in the streetlight's local
/// space: just under the middle of its lamp head.
pub(crate) fn streetlamp_position() -> Vec3 {
    Vec3::new(-STREETLIGHT_REACH + 0.2, STREETLIGHT_H - 0.3, 0.0)
}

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
    let ax = x.abs();
    let span = (TERRAIN_W * 0.5 - TERRAIN_FLAT_HALF).max(f32::EPSILON);
    let t = ((ax - TERRAIN_FLAT_HALF).max(0.0) / span).clamp(0.0, 1.0);
    // Ease in so the ground leaves the valley floor gently, then climbs.
    let climb = t.powf(1.4) * (HILL_CREST - GROUND_Y);
    // Rolling variation, faded in with the climb so the valley floor stays level.
    let roll = 2.2 * ((x * 0.11).sin() * 0.6 + (x * 0.29 + 1.3).sin() * 0.4);
    GROUND_Y + climb + t * roll
}

/// Build one chunk of the ground terrain: the stretch `lot.length` long
/// along the road centred `lot.centre`, bent along it in rows every
/// [`TERRAIN_ROW`], each row [`TERRAIN_W`] across with every column's height from
/// [`terrain_height`] (so the valley floor follows the road through every curve).
/// Colored green, lighter toward the hilltops. Packed on the `[pos,normal,color]`
/// layout (untextured pipeline), relative to the centreline at the chunk's middle.
///
/// The sheet is [`TERRAIN_W`] / 2 = 130 to each side, inside the road's tightest
/// radius, so its rows never cross on the inside of a curve.
pub(crate) fn terrain_geometry(lot: Lot<'_>) -> (Vec<u8>, Vec<u32>) {
    let valley_color = [0.20, 0.28, 0.17];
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
    let back = lot.centre - 0.5 * lot.length;
    for r in 0..=rows {
        let s = back + lot.length * f64::from(r) / f64::from(rows);
        for i in 0..=TERRAIN_COLUMNS {
            let u = i as f32 / TERRAIN_COLUMNS as f32;
            let x = (u - 0.5) * TERRAIN_W;
            let y = terrain_height(x);
            // Blend the color with how high this column climbed.
            let t = ((y - GROUND_Y) / (HILL_CREST - GROUND_Y)).clamp(0.0, 1.0);
            let color = [
                valley_color[0] + (hill_color[0] - valley_color[0]) * t,
                valley_color[1] + (hill_color[1] - valley_color[1]) * t,
                valley_color[2] + (hill_color[2] - valley_color[2]) * t,
            ];
            push_vertex(&mut bytes, lot.local(s, x, y), color);
        }
    }

    // Each quad: this row and the next one forward, this column and the next.
    let columns = TERRAIN_COLUMNS + 1;
    for r in 0..rows {
        for i in 0..TERRAIN_COLUMNS {
            let n = r * columns + i; // this row, this column
            let f = n + columns; // next row forward, this column
            indices.extend_from_slice(&[n, f, f + 1, n, f + 1, n + 1]);
        }
    }

    (bytes, indices)
}
