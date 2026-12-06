// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The **sign kit**: the shapes the HUD is built from, drawn through the
//! engine's 2D overlay seam the same way the text is.
//!
//! The HUD looks like freeway signage: rounded green plates with a white border
//! run in from the edge, a yellow warning plaque, key caps outlined like the
//! keys they name, and a sign's arrow; and on the bonus signs, pictures
//! ([`Picture`]): a needle and its thread, a car side on and its stripe, a
//! beacon, a crash's burst and a curved arrow, each a shape of its own laid
//! over the others in a colour of its own; the slippery road sign's: a
//! warning diamond and its border, a car from behind skidding, and its tracks;
//! and the stop sign's octagon and its border. The spare life's sign is round,
//! a plate whose corners' radius is half its side, its cross a cell of its own.
//! The touch controls' steering wheel is discs and its rim ([`SignKit::rim`]),
//! the same at any turn, so the wheel turns by where its discs go: its spokes
//! a row of discs each, from its hub to its rim. The overlay only draws axis-aligned
//! quads, so every one of those shapes comes from a small **signed-distance
//! atlas** sampled in the overlay's SDF mode: the same mode, and the same crisp
//! edge at any size, as the font.
//!
//! # Generated, not baked
//!
//! Every shape here is analytic (a circle, a ring, a polygon), so the kit
//! computes its fields at startup, a few hundred thousand texels, instead of
//! shipping a baked file the way the font does. [`field_pixels`] and
//! [`glow_pixels`] are the whole of it.
//!
//! # Nine-slice
//!
//! A rounded rectangle of any size and corner radius is nine quads over one
//! atlas cell holding a disc. The four corners sample the disc's quadrants,
//! scaled so its radius is the corner radius. The edges sample the disc's centre
//! column or row, along which the field varies only across the edge, exactly as
//! a straight edge's does. The middle samples the disc's centre, fully inside.
//! Scaling a distance field leaves it a distance field (the overlay's SDF mode
//! derives its antialiasing from the field's screen-space gradient), so the
//! slices meet without seams. The ring cell does the same for an outline, whose
//! stroke is a third of its corner radius, and the glow atlas's halo cell for a
//! soft glow along an edge.
//!
//! # Night glow
//!
//! Real signs are retroreflective: at night their white border and legend catch
//! the headlights. The **glow atlas** is a second texture, drawn in the overlay's
//! plain textured mode: white, with alpha falling off either side of a shape's
//! edge. The HUD tints it with the night level from the time of day, so the glow
//! comes up at dusk and is gone by morning.

use stickshift_core::Renderer;
use stickshift_render_api::{ColorSpace, OverlayFill, OverlayQuad, TextureData, TextureHandle};

/// Side of one atlas cell, in texels. Every cell holds one shape, centred.
const CELL: usize = 128;
/// Half a cell: the distance from a cell's edge to its centre.
const HALF: f32 = CELL as f32 * 0.5;
/// Distance, in texels, from a shape's edge to where its field saturates (0
/// outside, 1 inside). The encoded value is `0.5 + d / (2 * SPREAD)`.
const SPREAD: f32 = 16.0;

/// Radius of the disc in [`DISC`]: a rounded rectangle's corner. The cell
/// leaves [`SPREAD`] texels outside it for the field to fall off in.
const DISC_RADIUS: f32 = HALF - SPREAD;
/// Stroke of the ring in [`RING`], in texels: a third of its outer radius, so an
/// outline drawn with corner radius `r` is `r / 3` wide.
const RING_STROKE: f32 = DISC_RADIUS / 3.0;

/// Radius of the edge the halo in [`HALO`] glows along. Small against the cell,
/// so the glow has room to spread outward: an edge with corner radius `r` glows
/// [`HALO_OUT`]` / `[`HALO_RADIUS`]` = 1.5 r` out from it.
const HALO_RADIUS: f32 = 24.0;
/// How far outside its edge the halo reaches, in texels.
const HALO_OUT: f32 = 36.0;
/// How far inside its edge the halo reaches, in texels: less than its radius, so
/// the middle of a glowing plate stays clear.
const HALO_IN: f32 = 18.0;

/// The larger side of an arrow's ink, in texels. The rest of its cell is room for
/// the field ([`SPREAD`]) and its glow ([`ARROW_GLOW`]) to fall off in.
const ARROW_INK: f32 = 88.0;
/// How far outside its edge an arrow's glow reaches, in texels.
const ARROW_GLOW: f32 = 12.0;
/// The share of a picture's quad (its atlas cell) its box fills, about its
/// middle: the rest is room for the field to fall off in.
#[cfg(test)]
pub(crate) const PICTURE_BOX: f32 = ARROW_INK / CELL as f32;

/// Whether `quad` draws the spare life's cross.
#[cfg(test)]
pub(crate) fn is_cross(quad: &OverlayQuad) -> bool {
    let u = (CROSS as f32 + 0.5) / FIELD_CELLS as f32;
    quad.uv[0] < u && quad.uv[2] > u
}

/// A sign arrow pointing **up**, in a 100-unit design box: a broad head on a
/// thick shaft, the shape guide signs use. [`arrow_points`] turns it.
const ARROW_UP: [[f32; 2]; 7] = [
    [50.0, 4.0],
    [88.0, 46.0],
    [64.0, 46.0],
    [64.0, 96.0],
    [36.0, 96.0],
    [36.0, 46.0],
    [12.0, 46.0],
];

/// Which shape an atlas cell holds, and the radius (in texels) that a nine-sliced
/// draw scales to the corner radius it is asked for.
#[derive(Debug, Clone, Copy)]
struct Cell {
    /// Position in its atlas's single row of cells.
    index: usize,
    /// The radius of the shape's corner edge, in texels.
    radius: f32,
}

/// Cells of the field atlas, in order.
const DISC: Cell = Cell {
    index: 0,
    radius: DISC_RADIUS,
};
const RING: Cell = Cell {
    index: 1,
    radius: DISC_RADIUS,
};
/// The arrows follow the disc and ring, in [`Arrow::ALL`] order.
const FIRST_ARROW: usize = 2;
/// The multiplication sign follows the arrows...
const TIMES: usize = FIRST_ARROW + Arrow::ALL.len();
/// ...and the cross, the spare life's, follows it...
const CROSS: usize = TIMES + 1;
/// ...and then the bonus signs' pictures, in [`Picture::ALL`] order...
const FIRST_PICTURE: usize = CROSS + 1;
/// ...and the steering wheel's rim, and its edging, last.
const RIM: usize = FIRST_PICTURE + Picture::ALL.len();
const RIM_BORDER: usize = RIM + 1;
/// Number of cells in the field atlas.
const FIELD_CELLS: usize = RIM_BORDER + 1;
/// The steering wheel's rim ([`SignKit::rim`]): how thick it is, a share of
/// its outer radius...
pub(crate) const RIM_STROKE: f32 = 0.17;
/// ...and how far its edging ([`SignKit::rim_edge`]) reaches past it on
/// either side, a share of its outer radius.
pub(crate) const RIM_EDGE: f32 = 0.035;
/// The edging's cell: a ring whose outer radius is the disc's and whose inner
/// one is where the rim's inner edge less its edging falls, drawn
/// `1 + RIM_EDGE` times the rim's size.
const RIM_BORDER_INNER: f32 = DISC_RADIUS * (1.0 - RIM_STROKE - RIM_EDGE) / (1.0 + RIM_EDGE);
/// How thick the spare life's cross's bars are, against its side.
const CROSS_BAR: f32 = 0.36;

/// How thick a multiplication sign's bars are, as a share of their length.
const TIMES_BAR: f32 = 0.26;

/// Cells of the glow atlas: the halo, then the glow of the up-right arrow (the
/// only arrow on a sign that glows; the key caps' arrows are not reflective).
const HALO: Cell = Cell {
    index: 0,
    radius: HALO_RADIUS,
};
const ARROW_GLOW_CELL: usize = 1;
/// Number of cells in the glow atlas.
const GLOW_CELLS: usize = 2;

/// Which way an arrow points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrow {
    /// The exit arrow on the title's badge.
    UpRight,
    /// Steer right, on the title's key cap.
    Right,
    /// Steer left, on the title's key cap.
    Left,
    /// Accelerate, on the title's key cap.
    Up,
    /// Brake, on the title's key cap.
    Down,
}

impl Arrow {
    /// Every arrow, in field-atlas order.
    const ALL: [Arrow; 5] = [
        Arrow::UpRight,
        Arrow::Right,
        Arrow::Left,
        Arrow::Up,
        Arrow::Down,
    ];

    /// This arrow's cell in the field atlas.
    fn cell(self) -> usize {
        FIRST_ARROW + Arrow::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }
}

/// The outline of `arrow`, centred on the origin with its larger side 1 long.
///
/// The up arrow is turned (45° clockwise for the exit arrow, 90° either way for
/// the steering arrows, not at all for the accelerator's) and then centred on its own bounding box, not on its
/// design box: turned 45°, the head's wide end pulls the box's centre away from
/// the ink's, and an arrow centred on the wrong one sits visibly low.
pub(crate) fn arrow_points(arrow: Arrow) -> [[f32; 2]; 7] {
    let turn_deg: f32 = match arrow {
        Arrow::UpRight => 45.0,
        Arrow::Right => 90.0,
        Arrow::Left => -90.0,
        Arrow::Up => 0.0,
        Arrow::Down => 180.0,
    };
    let (sin, cos) = turn_deg.to_radians().sin_cos();
    // Clockwise on screen (y grows downward), about the design box's centre.
    let mut points = ARROW_UP.map(|[x, y]| {
        let (dx, dy) = (x - 50.0, y - 50.0);
        [dx * cos - dy * sin, dx * sin + dy * cos]
    });
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in &points {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    let centre = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let side = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    for p in &mut points {
        *p = [(p[0] - centre[0]) / side, (p[1] - centre[1]) / side];
    }
    points
}

/// The outline of a multiplication sign, centred on the origin with its larger
/// side 1 long: two bars [`TIMES_BAR`] thick crossed at 45°, a plus sign turned.
pub(crate) fn times_points() -> [[f32; 2]; 12] {
    let (w, l) = (TIMES_BAR * 0.5, 0.5);
    let plus = [
        [-w, -l],
        [w, -l],
        [w, -w],
        [l, -w],
        [l, w],
        [w, w],
        [w, l],
        [-w, l],
        [-w, w],
        [-l, w],
        [-l, -w],
        [-w, -w],
    ];
    // Turned 45°, the bars' ends reach out to `(l + w) / √2` from the middle.
    let reach = (l + w) * std::f32::consts::FRAC_1_SQRT_2;
    plus.map(|[x, y]| {
        let turned = [(x - y), (x + y)].map(|v| v * std::f32::consts::FRAC_1_SQRT_2);
        turned.map(|v| v / (2.0 * reach))
    })
}

/// The outline of the spare life's cross, centred on the origin with its side
/// 1 long: two bars [`CROSS_BAR`] thick crossed square, a plus sign, the
/// medical cross.
pub(crate) fn cross_points() -> [[f32; 2]; 12] {
    let (w, l) = (CROSS_BAR * 0.5, 0.5);
    [
        [-w, -l],
        [w, -l],
        [w, -w],
        [l, -w],
        [l, w],
        [w, w],
        [w, l],
        [-w, l],
        [-w, w],
        [-l, w],
        [-l, -w],
        [-w, -w],
    ]
}

/// One of the shapes the bonus signs' pictures are drawn from, each in a
/// colour of its own, laid over each other ([`SignKit::picture`]). Each is
/// centred in a box 1 across (`x` right, `y` down), so drawn at a size it
/// fills that much; the car's stripe lines up with the car drawn at the same
/// centre and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picture {
    /// A sewing needle, its point bottom-left and its eye top-right.
    Needle,
    /// A thread through the needle's eye, curling away.
    Thread,
    /// A car, side on, facing right: its body and wheels, its windows and
    /// hubs cut out.
    Car,
    /// A stripe along the car's side.
    Stripe,
    /// A beacon's dome.
    Beacon,
    /// A crash's jagged burst.
    Burst,
    /// A curved arrow, sweeping over from the left and down to the right.
    Swoosh,
    /// A warning sign's diamond, its corners rounded, its points at the
    /// middle of its box's sides.
    Diamond,
    /// The diamond's border, inset from its edge.
    DiamondBorder,
    /// A car from behind, turned as it skids: its body and cabin, its back
    /// window cut out, and its wheels.
    SkidCar,
    /// The two wavy tracks a skidding car leaves behind it.
    SkidMarks,
    /// A stop sign's octagon, its corners rounded, its flat sides on its
    /// box's.
    Octagon,
    /// The octagon's border, inset from its edge.
    OctagonBorder,
    /// A U-turn sign's arrow: up on the right, over the top and down on the
    /// left to its head.
    UTurn,
}

impl Picture {
    /// Every picture, in the atlas's order.
    pub(crate) const ALL: [Picture; 14] = [
        Picture::Needle,
        Picture::Thread,
        Picture::Car,
        Picture::Stripe,
        Picture::Beacon,
        Picture::Burst,
        Picture::Swoosh,
        Picture::Diamond,
        Picture::DiamondBorder,
        Picture::SkidCar,
        Picture::SkidMarks,
        Picture::Octagon,
        Picture::OctagonBorder,
        Picture::UTurn,
    ];

    /// Its signed distance at `p`, positive inside, in its box's units.
    pub(crate) fn distance(self, p: [f32; 2]) -> f32 {
        match self {
            Picture::Needle => {
                // Along a line from the point to the head, its eye a slot.
                let (tip, head) = ([-0.42, 0.42], [0.4, -0.4]);
                let along = norm(sub(head, tip));
                let across = [-along[1], along[0]];
                let body = 0.075;
                let start = add(tip, scale(along, 0.3));
                let shank = capsule(p, start, head, body);
                let point = polygon_distance(
                    p,
                    &[
                        tip,
                        add(start, scale(across, body)),
                        add(start, scale(across, -body)),
                    ],
                );
                let eye = capsule(
                    p,
                    add(head, scale(along, -0.25)),
                    add(head, scale(along, -0.07)),
                    0.028,
                );
                shank.max(point).min(-eye)
            }
            Picture::Thread => polyline(p, &THREAD_PATH, 0.032),
            Picture::Car => {
                let wheels = [[-0.27, 0.15], [0.27, 0.15]];
                let body = polygon_distance(p, &CAR_BODY);
                let tyres = wheels
                    .iter()
                    .map(|&c| disc(p, c, 0.105))
                    .fold(f32::MIN, f32::max);
                let windows = CAR_WINDOWS
                    .iter()
                    .map(|w| polygon_distance(p, w))
                    .fold(f32::MIN, f32::max);
                let hubs = wheels
                    .iter()
                    .map(|&c| disc(p, c, 0.035))
                    .fold(f32::MIN, f32::max);
                body.max(tyres).min(-windows).min(-hubs)
            }
            Picture::Stripe => polygon_distance(
                p,
                &[[-0.46, 0.015], [0.46, 0.015], [0.46, 0.06], [-0.46, 0.06]],
            ),
            Picture::Beacon => {
                let dome = disc(p, [0.0, 0.1], 0.38).min(0.1 - p[1]);
                let base =
                    polygon_distance(p, &[[-0.46, 0.1], [0.46, 0.1], [0.46, 0.26], [-0.46, 0.26]]);
                dome.max(base)
            }
            Picture::Burst => {
                let points: [[f32; 2]; 2 * BURST_SPIKES] = std::array::from_fn(|i| {
                    let angle = i as f32 / (2 * BURST_SPIKES) as f32 * std::f32::consts::TAU;
                    let r = if i % 2 == 0 {
                        0.48 * BURST_REACH[i / 2 % BURST_REACH.len()]
                    } else {
                        0.22
                    };
                    [r * angle.cos(), r * angle.sin()]
                });
                polygon_distance(p, &points)
            }
            Picture::Swoosh => {
                let arc: [[f32; 2]; 9] = std::array::from_fn(|i| {
                    let angle = (195.0 + 115.0 * i as f32 / 8.0).to_radians();
                    [0.38 * angle.cos(), 0.22 + 0.38 * angle.sin()]
                });
                let line = polyline(p, &arc, 0.06);
                let end = arc[8];
                let before = arc[7];
                let along = norm(sub(end, before));
                let across = [-along[1], along[0]];
                let head = polygon_distance(
                    p,
                    &[
                        add(end, scale(along, 0.2)),
                        add(end, scale(across, 0.14)),
                        add(end, scale(across, -0.14)),
                    ],
                );
                line.max(head)
            }
            Picture::Diamond => diamond(p),
            Picture::DiamondBorder => {
                let (inset, stroke) = DIAMOND_BORDER;
                stroke * 0.5 - (diamond(p) - inset - stroke * 0.5).abs()
            }
            Picture::SkidCar => {
                // Turned about its middle, as it skids.
                let q = turned(sub(p, SKID_CAR_AT), SKID_CAR_TURN);
                let body = polygon_distance(q, &SKID_CAR_BODY);
                let cabin = polygon_distance(q, &SKID_CAR_CABIN);
                let window = polygon_distance(q, &SKID_CAR_WINDOW);
                let wheels = [-1.0f32, 1.0]
                    .iter()
                    .map(|&side| {
                        let x = side * 0.155;
                        polygon_distance(
                            q,
                            &[
                                [x - 0.04, 0.05],
                                [x + 0.04, 0.05],
                                [x + 0.04, 0.11],
                                [x - 0.04, 0.11],
                            ],
                        )
                    })
                    .fold(f32::MIN, f32::max);
                body.max(cabin).min(-window).max(wheels)
            }
            Picture::Octagon => octagon(p),
            Picture::UTurn => u_turn(p),
            Picture::OctagonBorder => {
                let (inset, stroke) = OCTAGON_BORDER;
                stroke * 0.5 - (octagon(p) - inset - stroke * 0.5).abs()
            }
            Picture::SkidMarks => {
                let tracks: [[[f32; 2]; 13]; 2] = [-1.0f32, 1.0].map(|side| {
                    std::array::from_fn(|i| {
                        let t = i as f32 / 12.0;
                        let wave = 0.045 * (t * std::f32::consts::TAU).sin();
                        [side * 0.09 + wave, 0.1 + 0.17 * t]
                    })
                });
                tracks
                    .iter()
                    .map(|track| polyline(p, track, 0.022))
                    .fold(f32::MIN, f32::max)
            }
        }
    }
}

/// A warning sign's diamond's signed distance at `p`, in a picture's box: its
/// points at the middle of the box's sides, its corners rounded.
fn diamond(p: [f32; 2]) -> f32 {
    let round = 0.06;
    let reach = 0.5 - round * std::f32::consts::SQRT_2;
    polygon_distance(
        p,
        &[[0.0, -reach], [reach, 0.0], [0.0, reach], [-reach, 0.0]],
    ) + round
}

/// A stop sign's octagon's signed distance at `p`, in a picture's box: its
/// flat sides on the box's, its corners rounded.
fn octagon(p: [f32; 2]) -> f32 {
    let round = 0.04;
    // A regular octagon `0.5 - round` from its middle to each side, rounded
    // out by `round`: its sides on the box's.
    let apothem = 0.5 - round;
    let reach = apothem / (std::f32::consts::PI / 8.0).cos();
    let corners: [[f32; 2]; 8] = std::array::from_fn(|i| {
        let angle = (22.5 + 45.0 * i as f32).to_radians();
        [reach * angle.cos(), reach * angle.sin()]
    });
    polygon_distance(p, &corners) + round
}

/// A U-turn sign's arrow's signed distance at `p`, in a picture's box,
/// centred in it: a stroke up the right, cut square at its foot, over the top
/// in a half circle, and down the left to an arrowhead pointing down, its
/// tip level with the right's foot.
fn u_turn(p: [f32; 2]) -> f32 {
    let [radius, stroke, reach, head, head_half] = U_TURN;
    let q = add(p, u_turn_middle());
    let mut path = [[0.0f32; 2]; 15];
    path[0] = [radius, reach + stroke];
    for (i, point) in path[1..14].iter_mut().enumerate() {
        let angle = std::f32::consts::PI * i as f32 / 12.0;
        *point = [radius * angle.cos(), -radius * angle.sin()];
    }
    path[14] = [-radius, reach - head + stroke];
    let line = polyline(q, &path, stroke).min(reach - q[1]);
    let tip = polygon_distance(
        q,
        &[
            [-radius - head_half, reach - head],
            [-radius + head_half, reach - head],
            [-radius, reach],
        ],
    );
    line.max(tip)
}

/// Where the middle of the U-turn's arrow is, from its half circle's middle,
/// which it is drawn about.
fn u_turn_middle() -> [f32; 2] {
    let [radius, stroke, reach, _, head_half] = U_TURN;
    [0.5 * (stroke - head_half), 0.5 * (reach - radius - stroke)]
}

/// The U-turn's arrow: its half circle's radius, its stroke's half width, how
/// far down from the half circle's middle its ends reach, its head's length
/// and its head's half width.
const U_TURN: [f32; 5] = [0.17, 0.065, 0.45, 0.22, 0.155];

/// The octagon's border: how far in from its edge it starts, and how wide.
const OCTAGON_BORDER: (f32, f32) = (0.03, 0.04);

/// `p` turned by `angle` radians about the origin.
fn turned(p: [f32; 2], angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos]
}

/// The diamond's border: how far in from its edge it starts, and how wide.
const DIAMOND_BORDER: (f32, f32) = (0.035, 0.035);
/// The skidding car's middle in its box (`y` down), and how far it is turned.
const SKID_CAR_AT: [f32; 2] = [0.0, -0.07];
const SKID_CAR_TURN: f32 = -0.26;
/// The skidding car from behind, about its middle: its body...
const SKID_CAR_BODY: [[f32; 2]; 6] = [
    [-0.2, 0.08],
    [-0.2, -0.01],
    [-0.17, -0.04],
    [0.17, -0.04],
    [0.2, -0.01],
    [0.2, 0.08],
];
/// ...its cabin over it...
const SKID_CAR_CABIN: [[f32; 2]; 4] =
    [[-0.16, -0.03], [-0.11, -0.15], [0.11, -0.15], [0.16, -0.03]];
/// ...and its back window in that.
const SKID_CAR_WINDOW: [[f32; 2]; 4] = [
    [-0.12, -0.05],
    [-0.085, -0.125],
    [0.085, -0.125],
    [0.12, -0.05],
];

/// The car's body, side on, facing right (`x` right, `y` down): its bonnet,
/// cabin and boot.
const CAR_BODY: [[f32; 2]; 10] = [
    [-0.48, 0.14],
    [-0.48, 0.0],
    [-0.4, -0.04],
    [-0.22, -0.07],
    [-0.12, -0.24],
    [0.14, -0.24],
    [0.26, -0.07],
    [0.44, -0.04],
    [0.48, 0.02],
    [0.48, 0.14],
];
/// Its two side windows.
const CAR_WINDOWS: [[[f32; 2]; 4]; 2] = [
    [[-0.09, -0.2], [0.0, -0.2], [0.0, -0.09], [-0.18, -0.09]],
    [[0.04, -0.2], [0.12, -0.2], [0.21, -0.09], [0.04, -0.09]],
];
/// The thread's path: from over the needle, through its eye, and curling away.
const THREAD_PATH: [[f32; 2]; 9] = [
    [-0.06, -0.48],
    [0.1, -0.4],
    [0.29, -0.29],
    [0.42, -0.2],
    [0.47, -0.04],
    [0.42, 0.12],
    [0.3, 0.2],
    [0.17, 0.17],
    [0.13, 0.06],
];
/// How many spikes a crash's burst has, and how far each reaches, as a share
/// of its longest, so it is jagged rather than a star.
const BURST_SPIKES: usize = 9;
const BURST_REACH: [f32; 5] = [1.0, 0.78, 0.92, 0.7, 0.86];

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale(a: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] * k, a[1] * k]
}

fn norm(a: [f32; 2]) -> [f32; 2] {
    let length = (a[0] * a[0] + a[1] * a[1]).sqrt().max(f32::EPSILON);
    scale(a, length.recip())
}

/// Signed distance from `p` to a disc at `centre` of `radius`.
fn disc(p: [f32; 2], centre: [f32; 2], radius: f32) -> f32 {
    let d = sub(p, centre);
    radius - (d[0] * d[0] + d[1] * d[1]).sqrt()
}

/// Signed distance from `p` to a capsule: the segment `a`–`b`, `radius` thick
/// either side.
fn capsule(p: [f32; 2], a: [f32; 2], b: [f32; 2], radius: f32) -> f32 {
    let (e, q) = (sub(b, a), sub(p, a));
    let t = ((q[0] * e[0] + q[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
    let d = sub(q, scale(e, t));
    radius - (d[0] * d[0] + d[1] * d[1]).sqrt()
}

/// Signed distance from `p` to a line through `points`, `radius` thick either
/// side.
fn polyline(p: [f32; 2], points: &[[f32; 2]], radius: f32) -> f32 {
    points
        .windows(2)
        .map(|pair| capsule(p, pair[0], pair[1], radius))
        .fold(f32::MIN, f32::max)
}

/// Signed distance from `p` to the closed polygon `points`: positive inside,
/// negative outside, in the polygon's own units.
pub(crate) fn polygon_distance(p: [f32; 2], points: &[[f32; 2]]) -> f32 {
    let mut nearest = f32::MAX;
    let mut inside = false;
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        // Distance to the segment a→b.
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let (px, py) = (p[0] - a[0], p[1] - a[1]);
        let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        let (dx, dy) = (px - ex * t, py - ey * t);
        nearest = nearest.min((dx * dx + dy * dy).sqrt());
        // Even-odd rule: count edges crossing a ray toward +x.
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x_cross = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * ex;
            if p[0] < x_cross {
                inside = !inside;
            }
        }
    }
    if inside {
        nearest
    } else {
        -nearest
    }
}

/// A distance in texels, encoded the way the overlay's SDF mode reads it: 0.5 at
/// the edge, saturating [`SPREAD`] texels either side.
fn encode(d: f32) -> u8 {
    ((0.5 + d / (2.0 * SPREAD)).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Visit every texel of a one-row atlas of `cells` cells: its byte offset, the
/// cell it is in, and its centre relative to that cell's centre, in texels.
fn each_texel(cells: usize, mut visit: impl FnMut(usize, usize, [f32; 2])) {
    let width = cells * CELL;
    for y in 0..CELL {
        for x in 0..width {
            let p = [(x % CELL) as f32 + 0.5 - HALF, y as f32 + 0.5 - HALF];
            visit((y * width + x) * 4, x / CELL, p);
        }
    }
}

/// The field atlas's RGBA pixels and size: one row of cells (disc, ring, each
/// arrow, the multiplication sign, the cross, then the bonus signs'
/// pictures), signed distance in every channel, opaque.
pub(crate) fn field_pixels() -> (u32, u32, Vec<u8>) {
    let arrows = Arrow::ALL.map(arrow_points);
    let times = times_points();
    let cross = cross_points();
    let mut rgba = vec![0u8; FIELD_CELLS * CELL * CELL * 4];
    each_texel(FIELD_CELLS, |at, cell, p| {
        let from_centre = (p[0] * p[0] + p[1] * p[1]).sqrt();
        let d = match cell {
            c if c == DISC.index => DISC_RADIUS - from_centre,
            c if c == RING.index => {
                let mid = DISC_RADIUS - RING_STROKE * 0.5;
                RING_STROKE * 0.5 - (from_centre - mid).abs()
            }
            TIMES => polygon_distance([p[0] / ARROW_INK, p[1] / ARROW_INK], &times) * ARROW_INK,
            CROSS => polygon_distance([p[0] / ARROW_INK, p[1] / ARROW_INK], &cross) * ARROW_INK,
            RIM => ring_distance(from_centre, DISC_RADIUS, DISC_RADIUS * (1.0 - RIM_STROKE)),
            RIM_BORDER => ring_distance(from_centre, DISC_RADIUS, RIM_BORDER_INNER),
            c if c >= FIRST_PICTURE => {
                let picture = Picture::ALL[c - FIRST_PICTURE];
                picture.distance([p[0] / ARROW_INK, p[1] / ARROW_INK]) * ARROW_INK
            }
            c => {
                let arrow = &arrows[c - FIRST_ARROW];
                polygon_distance([p[0] / ARROW_INK, p[1] / ARROW_INK], arrow) * ARROW_INK
            }
        };
        let v = encode(d);
        rgba[at..at + 4].copy_from_slice(&[v, v, v, 255]);
    });
    ((FIELD_CELLS * CELL) as u32, CELL as u32, rgba)
}

/// The signed distance, positive inside, `from_centre` out from the centre of
/// a ring between radii `outer` and `inner`.
fn ring_distance(from_centre: f32, outer: f32, inner: f32) -> f32 {
    (outer - inner) * 0.5 - (from_centre - (outer + inner) * 0.5).abs()
}

/// The glow atlas's RGBA pixels and size: white, with the alpha of a soft glow
/// along the halo's edge and around the exit arrow.
pub(crate) fn glow_pixels() -> (u32, u32, Vec<u8>) {
    let arrow = arrow_points(Arrow::UpRight);
    // A falloff that is 1 at the edge and eases to 0 `reach` away.
    let fall = |d: f32, reach: f32| (1.0 - d / reach).max(0.0).powi(2);
    let mut rgba = vec![0u8; GLOW_CELLS * CELL * CELL * 4];
    each_texel(GLOW_CELLS, |at, cell, p| {
        let alpha = if cell == HALO.index {
            // Positive inside the halo's circle.
            let d = HALO_RADIUS - (p[0] * p[0] + p[1] * p[1]).sqrt();
            if d >= 0.0 {
                fall(d, HALO_IN)
            } else {
                fall(-d, HALO_OUT)
            }
        } else {
            let d = polygon_distance([p[0] / ARROW_INK, p[1] / ARROW_INK], &arrow) * ARROW_INK;
            // Under the arrow the glow is hidden by the arrow itself.
            if d >= 0.0 {
                1.0
            } else {
                fall(-d, ARROW_GLOW)
            }
        };
        let a = (alpha * 255.0).round() as u8;
        rgba[at..at + 4].copy_from_slice(&[255, 255, 255, a]);
    });
    ((GLOW_CELLS * CELL) as u32, CELL as u32, rgba)
}

/// A sign's frame, in pixels: the plate's corner radius, how far in from the
/// plate's edge its border runs, and how wide the border is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SignFrame {
    /// Corner radius of the plate.
    pub(crate) radius: f32,
    /// Plate showing between the plate's edge and the border.
    pub(crate) inset: f32,
    /// Width of the border.
    pub(crate) stroke: f32,
}

impl SignFrame {
    /// The same frame `k` times the size: points to pixels.
    pub(crate) fn scaled(self, k: f32) -> Self {
        Self {
            radius: self.radius * k,
            inset: self.inset * k,
            stroke: self.stroke * k,
        }
    }

    /// How far in from the plate's edge the legend's area begins.
    pub(crate) fn edge(self) -> f32 {
        self.inset + self.stroke
    }
}

/// `rect` shrunk by `by` on every side.
pub(crate) fn inset(rect: [f32; 4], by: f32) -> [f32; 4] {
    [
        rect[0] + by,
        rect[1] + by,
        rect[2] - 2.0 * by,
        rect[3] - 2.0 * by,
    ]
}

/// The kit's two uploaded textures. Drawing allocates nothing: each shape is a
/// handful of quads handed to `emit`, like [`FontAtlas::layout`]'s glyphs.
///
/// [`FontAtlas::layout`]: stickshift_render_api::FontAtlas::layout
#[derive(Debug, Clone, Copy)]
pub(crate) struct SignKit {
    /// The field atlas, sampled in the overlay's SDF mode.
    pub(crate) field: TextureHandle,
    /// The glow atlas, sampled as plain RGBA.
    pub(crate) glow: TextureHandle,
}

impl SignKit {
    /// Generate both atlases and upload them through the render seam.
    pub(crate) fn new(renderer: &mut dyn Renderer) -> Self {
        // Distance and alpha are data, not colour: both are sampled as stored.
        let mut upload = |(width, height, rgba): (u32, u32, Vec<u8>)| {
            renderer.create_texture(&TextureData {
                width,
                height,
                rgba8: &rgba,
                color_space: ColorSpace::Linear,
            })
        };
        let field = upload(field_pixels());
        let glow = upload(glow_pixels());
        Self { field, glow }
    }

    /// A filled rounded rectangle.
    pub(crate) fn rounded_rect(
        &self,
        rect: [f32; 4],
        radius: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        nine_slice(fill, FIELD_CELLS, DISC, rect, radius, color, emit);
    }

    /// A rounded rectangle's outline, drawn inside `rect`, `radius / 3` wide.
    pub(crate) fn outline(
        &self,
        rect: [f32; 4],
        radius: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        nine_slice(fill, FIELD_CELLS, RING, rect, radius, color, emit);
    }

    /// A square-cornered filled rectangle: one quad sampling the disc's centre.
    pub(crate) fn fill(&self, rect: [f32; 4], color: [f32; 4], emit: &mut impl FnMut(OverlayQuad)) {
        if rect[2] <= 0.0 || rect[3] <= 0.0 {
            return;
        }
        let u = (DISC.index as f32 + 0.5) / FIELD_CELLS as f32;
        emit(OverlayQuad {
            rect,
            uv: [u, 0.5, u, 0.5],
            color,
            fill: OverlayFill::Sdf(self.field),
        });
    }

    /// A soft glow either side of a rounded rectangle's edge, reaching `1.5 ×
    /// radius` out from it. `color`'s alpha is the glow's strength.
    pub(crate) fn halo(
        &self,
        rect: [f32; 4],
        radius: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Textured(self.glow);
        nine_slice(fill, GLOW_CELLS, HALO, rect, radius, color, emit);
    }

    /// `arrow`, its ink `size` pixels on its larger side, centred on `centre`.
    pub(crate) fn arrow(
        &self,
        centre: [f32; 2],
        size: f32,
        arrow: Arrow,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        emit_cell(fill, FIELD_CELLS, arrow.cell(), centre, size, color, emit);
    }

    /// A multiplication sign `size` across, centred on `centre`.
    pub(crate) fn times(
        &self,
        centre: [f32; 2],
        size: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        emit_cell(fill, FIELD_CELLS, TIMES, centre, size, color, emit);
    }

    /// The spare life's cross `size` across, centred on `centre`.
    pub(crate) fn cross(
        &self,
        centre: [f32; 2],
        size: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        emit_cell(fill, FIELD_CELLS, CROSS, centre, size, color, emit);
    }

    /// A `picture` `size` across (its box's side), centred on `centre`.
    pub(crate) fn picture(
        &self,
        picture: Picture,
        centre: [f32; 2],
        size: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        let index = FIRST_PICTURE + picture as usize;
        emit_cell(fill, FIELD_CELLS, index, centre, size, color, emit);
    }

    /// A disc `radius` pixels round, centred on `centre`: one quad over the
    /// disc's cell, the same at any turn.
    pub(crate) fn disc(
        &self,
        centre: [f32; 2],
        radius: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        emit_round(fill, DISC.index, centre, radius, color, emit);
    }

    /// The steering wheel's rim: a ring, its outer edge `radius` pixels from
    /// `centre`, [`RIM_STROKE`] of that thick.
    pub(crate) fn rim(
        &self,
        centre: [f32; 2],
        radius: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        emit_round(fill, RIM, centre, radius, color, emit);
    }

    /// The edging round the rim [`rim`](Self::rim) draws with the same
    /// `centre` and `radius`: a ring reaching [`RIM_EDGE`] of `radius` past
    /// the rim on either side, drawn under it.
    pub(crate) fn rim_edge(
        &self,
        centre: [f32; 2],
        radius: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Sdf(self.field);
        emit_round(
            fill,
            RIM_BORDER,
            centre,
            radius * (1.0 + RIM_EDGE),
            color,
            emit,
        );
    }

    /// The glow around the exit arrow drawn by [`arrow`](Self::arrow) with the
    /// same `centre` and `size`. `color`'s alpha is the glow's strength.
    pub(crate) fn arrow_glow(
        &self,
        centre: [f32; 2],
        size: f32,
        color: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fill = OverlayFill::Textured(self.glow);
        emit_cell(fill, GLOW_CELLS, ARROW_GLOW_CELL, centre, size, color, emit);
    }

    /// A sign plate: the plate, its border, and the plate again inside the
    /// border, where the legend goes ([`SignFrame::edge`] in from `rect`).
    ///
    /// With a `glow` alpha above zero the border glows: a halo along its outer
    /// edge, under it, spilling onto the plate's rim, and one along its inner
    /// edge, over the inner plate. The text on the plate glows separately.
    pub(crate) fn plate(
        &self,
        rect: [f32; 4],
        frame: SignFrame,
        plate: [f32; 4],
        border: [f32; 4],
        glow: [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        self.rounded_rect(rect, frame.radius, plate, emit);
        let outer = inset(rect, frame.inset);
        let outer_radius = (frame.radius - frame.inset).max(0.0);
        if glow[3] > 0.0 {
            self.halo(outer, outer_radius, glow, emit);
        }
        self.rounded_rect(outer, outer_radius, border, emit);
        let inner = inset(rect, frame.edge());
        let inner_radius = (frame.radius - frame.edge()).max(0.0);
        self.rounded_rect(inner, inner_radius, plate, emit);
        if glow[3] > 0.0 {
            self.halo(inner, inner_radius, glow, emit);
        }
    }
}

/// One quad covering a whole cell, scaled so the cell's arrow ink is `size`
/// pixels on its larger side, centred on `centre`.
fn emit_cell(
    fill: OverlayFill,
    cells: usize,
    index: usize,
    centre: [f32; 2],
    size: f32,
    color: [f32; 4],
    emit: &mut impl FnMut(OverlayQuad),
) {
    let side = size * CELL as f32 / ARROW_INK;
    if side <= 0.0 {
        return;
    }
    let cw = 1.0 / cells as f32;
    emit(OverlayQuad {
        rect: [centre[0] - side * 0.5, centre[1] - side * 0.5, side, side],
        uv: [index as f32 * cw, 0.0, (index + 1) as f32 * cw, 1.0],
        color,
        fill,
    });
}

/// How far past a round shape's outer edge, in texels, its quad reaches
/// ([`emit_round`]): enough of the field's falloff for its edge to be
/// smoothed, not all of it, so a wheel in a corner reaches no further past
/// its rim than it must.
const ROUND_REACH: f32 = 3.0;

/// One quad over the field cell `index`, a round shape whose outer edge is
/// [`DISC_RADIUS`] texels from the cell's centre, scaled so that edge is
/// `radius` pixels from `centre`: the shape and [`ROUND_REACH`] texels round
/// it.
fn emit_round(
    fill: OverlayFill,
    index: usize,
    centre: [f32; 2],
    radius: f32,
    color: [f32; 4],
    emit: &mut impl FnMut(OverlayQuad),
) {
    if radius <= 0.0 {
        return;
    }
    let reach = DISC_RADIUS + ROUND_REACH;
    let half = radius * reach / DISC_RADIUS;
    let cw = 1.0 / FIELD_CELLS as f32;
    let (u, v) = ((index as f32 + 0.5) * cw, 0.5);
    let (du, dv) = (reach / CELL as f32 * cw, reach / CELL as f32);
    emit(OverlayQuad {
        rect: [centre[0] - half, centre[1] - half, 2.0 * half, 2.0 * half],
        uv: [u - du, v - dv, u + du, v + dv],
        color,
        fill,
    });
}

/// Draw `rect` with corner `radius` as nine slices of `cell` (see the module
/// docs). The quads reach past `rect` by the room the cell leaves outside its
/// shape, scaled like the shape, so the field's falloff is never cut off.
fn nine_slice(
    fill: OverlayFill,
    cells: usize,
    cell: Cell,
    rect: [f32; 4],
    radius: f32,
    color: [f32; 4],
    emit: &mut impl FnMut(OverlayQuad),
) {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = radius.clamp(0.0, 0.5 * w.min(h));
    // Screen pixels per texel in the corners.
    let k = r / cell.radius;
    let reach = (HALF - cell.radius) * k;
    let xs = [x - reach, x + r, x + w - r, x + w + reach];
    let ys = [y - reach, y + r, y + h - r, y + h + reach];
    // Each column's texture span: the left half of the cell, its centre line,
    // the right half. Rows likewise.
    let cw = 1.0 / cells as f32;
    let (u0, um, u1) = (
        cell.index as f32 * cw,
        (cell.index as f32 + 0.5) * cw,
        (cell.index + 1) as f32 * cw,
    );
    let us = [(u0, um), (um, um), (um, u1)];
    let vs = [(0.0, 0.5), (0.5, 0.5), (0.5, 1.0)];
    for row in 0..3 {
        for col in 0..3 {
            let (qw, qh) = (xs[col + 1] - xs[col], ys[row + 1] - ys[row]);
            if qw <= 0.0 || qh <= 0.0 {
                continue;
            }
            emit(OverlayQuad {
                rect: [xs[col], ys[row], qw, qh],
                uv: [us[col].0, vs[row].0, us[col].1, vs[row].1],
                color,
                fill,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The field's encoded value at texel `(x, y)` of `cell`.
    fn field_at(cell: usize, x: usize, y: usize) -> u8 {
        let (w, _, rgba) = field_pixels();
        rgba[(y * w as usize + cell * CELL + x) * 4]
    }

    #[test]
    fn the_disc_is_inside_at_its_centre_and_outside_at_its_corner() {
        let mid = CELL / 2;
        assert_eq!(field_at(DISC.index, mid, mid), 255, "deep inside saturates");
        assert_eq!(
            field_at(DISC.index, 0, 0),
            0,
            "the cell's corner is far outside"
        );
        // The edge crosses the centre row DISC_RADIUS from the centre: the texels
        // either side of it straddle the 0.5 threshold.
        let edge = mid - DISC_RADIUS as usize;
        assert!(field_at(DISC.index, edge - 1, mid) < 128);
        assert!(field_at(DISC.index, edge + 1, mid) > 128);
    }

    #[test]
    fn the_rim_is_a_hollow_ring_its_edging_reaching_past_it_on_both_sides() {
        let mid = CELL / 2;
        assert_eq!(field_at(RIM, mid, mid), 0, "hollow");
        assert_eq!(field_at(RIM_BORDER, mid, mid), 0, "hollow");
        // Along the centre row, in texels out from the centre, at the rim's
        // size: the edging is drawn 1 + RIM_EDGE times the rim's size.
        let at = |cell: usize, r: f32, scale: f32| {
            field_at(cell, (mid as f32 + r / scale).round() as usize, mid)
        };
        let edged = 1.0 + RIM_EDGE;
        let middle = DISC_RADIUS * (1.0 - RIM_STROKE * 0.5);
        assert!(at(RIM, middle, 1.0) > 128 && at(RIM_BORDER, middle, edged) > 128);
        // Just past the rim on either side: off it, on its edging.
        let outside = DISC_RADIUS * (1.0 + RIM_EDGE * 0.5);
        let inside = DISC_RADIUS * (1.0 - RIM_STROKE - RIM_EDGE * 0.5);
        for r in [outside, inside] {
            assert!(at(RIM, r, 1.0) < 128, "{r}: off the rim");
            assert!(at(RIM_BORDER, r, edged) > 128, "{r}: on its edging");
        }
        // Further out and in: off both.
        for r in [DISC_RADIUS * (1.0 + 2.5 * RIM_EDGE), DISC_RADIUS * 0.55] {
            assert!(at(RIM_BORDER, r, edged) < 128, "{r}");
        }
    }

    #[test]
    fn the_ring_is_hollow() {
        let mid = CELL / 2;
        assert_eq!(
            field_at(RING.index, mid, mid),
            0,
            "the ring's middle is outside"
        );
        // Halfway through the stroke, on the centre row, is as far inside as the
        // stroke goes: half its width, 0.5 + 8 / 32 encoded.
        let in_stroke = mid - (DISC_RADIUS - RING_STROKE * 0.5) as usize;
        assert!(field_at(RING.index, in_stroke, mid) > 180);
    }

    #[test]
    fn the_multiplication_sign_is_centred_fills_its_box_and_is_an_x() {
        let points = times_points();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in &points {
            for axis in 0..2 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
        assert!((hi[0] - lo[0] - 1.0).abs() < 1e-5 && (hi[1] - lo[1] - 1.0).abs() < 1e-5);
        assert!((lo[0] + hi[0]).abs() < 1e-5 && (lo[1] + hi[1]).abs() < 1e-5);
        // Inked at its middle and out along its diagonals, clear between them.
        assert!(polygon_distance([0.0, 0.0], &points) > 0.0, "the crossing");
        assert!(polygon_distance([0.35, 0.35], &points) > 0.0, "a bar");
        assert!(
            polygon_distance([0.0, 0.4], &points) < 0.0,
            "between the bars"
        );
        assert!(
            polygon_distance([0.4, 0.0], &points) < 0.0,
            "between the bars"
        );
    }

    #[test]
    fn the_cross_is_centred_fills_its_box_and_is_square() {
        let points = cross_points();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in &points {
            for axis in 0..2 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
        assert_eq!((lo, hi), ([-0.5, -0.5], [0.5, 0.5]));
        // Inked along both bars, clear in its corners.
        for p in [
            [0.0, 0.0],
            [0.45, 0.0],
            [-0.45, 0.0],
            [0.0, 0.45],
            [0.0, -0.45],
        ] {
            assert!(polygon_distance(p, &points) > 0.0, "{p:?} on a bar");
        }
        for p in [[0.35, 0.35], [-0.35, 0.35], [0.35, -0.35], [-0.35, -0.35]] {
            assert!(polygon_distance(p, &points) < 0.0, "{p:?} a corner");
        }
    }

    #[test]
    fn the_u_turn_is_centred_fills_its_box_and_turns_back_down_on_the_left() {
        // Where it is inked, sampled across its box.
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for i in 0..=200 {
            for j in 0..=200 {
                let p = [i as f32 / 200.0 - 0.5, j as f32 / 200.0 - 0.5];
                if u_turn(p) > 0.0 {
                    for axis in 0..2 {
                        lo[axis] = lo[axis].min(p[axis]);
                        hi[axis] = hi[axis].max(p[axis]);
                    }
                }
            }
        }
        for axis in 0..2 {
            assert!((lo[axis] + hi[axis]).abs() < 0.02, "centred: {lo:?} {hi:?}");
        }
        assert!(hi[1] - lo[1] > 0.65 && hi[0] - lo[0] > 0.5, "{lo:?} {hi:?}");
        // From its half circle's middle: up the right and down the left, over
        // the top, open under it, its head at the bottom on the left broader
        // than its stroke, and the right's foot cut square.
        let [radius, stroke, reach, head, head_half] = U_TURN;
        let middle = u_turn_middle();
        let at = |x: f32, y: f32| u_turn([x - middle[0], y - middle[1]]);
        assert!(at(radius, 0.25) > 0.0, "the right stroke");
        assert!(at(-radius, 0.05) > 0.0, "the left stroke");
        assert!(at(0.0, -radius) > 0.0, "over the top");
        assert!(at(0.0, 0.15) < 0.0, "open under it");
        assert!(
            at(-radius - head_half + 0.04, reach - head + 0.02) > 0.0,
            "its head"
        );
        assert!(
            at(-radius - stroke - 0.02, 0.05) < 0.0,
            "its stroke narrower"
        );
        assert!(at(radius + stroke - 0.01, reach - 0.01) > 0.0, "cut square");
        assert!(at(radius, reach + 0.01) < 0.0, "at its foot");
    }

    #[test]
    fn arrows_are_centred_and_fill_their_box() {
        for arrow in Arrow::ALL {
            let points = arrow_points(arrow);
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for p in &points {
                for axis in 0..2 {
                    lo[axis] = lo[axis].min(p[axis]);
                    hi[axis] = hi[axis].max(p[axis]);
                }
            }
            let side = (hi[0] - lo[0]).max(hi[1] - lo[1]);
            assert!((side - 1.0).abs() < 1e-5, "{arrow:?}: larger side is 1");
            assert!((lo[0] + hi[0]).abs() < 1e-5, "{arrow:?}: centred across");
            assert!((lo[1] + hi[1]).abs() < 1e-5, "{arrow:?}: centred down");
        }
    }

    #[test]
    fn arrows_point_the_way_they_say() {
        // The head's tip is the point furthest along the arrow's direction.
        let tip = |arrow: Arrow, dir: [f32; 2]| {
            arrow_points(arrow)
                .iter()
                .map(|p| p[0] * dir[0] + p[1] * dir[1])
                .fold(f32::MIN, f32::max)
        };
        let reach = |arrow: Arrow, dir: [f32; 2]| tip(arrow, dir) + tip(arrow, [-dir[0], -dir[1]]);
        // A head out in front reaches further than the shaft's end behind.
        assert!(tip(Arrow::Right, [1.0, 0.0]) > 0.0 && reach(Arrow::Right, [1.0, 0.0]) > 0.99);
        assert!(polygon_distance([0.45, 0.0], &arrow_points(Arrow::Right)) > 0.0);
        assert!(polygon_distance([-0.45, 0.0], &arrow_points(Arrow::Left)) > 0.0);
        // Up-right: the tip is up (negative y on screen) and right.
        let up_right = arrow_points(Arrow::UpRight);
        let tip_point = up_right
            .iter()
            .max_by(|a, b| (a[0] - a[1]).total_cmp(&(b[0] - b[1])))
            .copied()
            .unwrap_or_default();
        assert!(
            tip_point[0] > 0.3 && tip_point[1] < -0.3,
            "tip at {tip_point:?}"
        );
    }

    #[test]
    fn polygon_distance_is_signed() {
        let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        assert!((polygon_distance([1.0, 1.0], &square) - 1.0).abs() < 1e-6);
        assert!((polygon_distance([3.0, 1.0], &square) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_halo_glows_at_its_edge_and_not_at_its_middle_or_far_out() {
        let (w, _, rgba) = glow_pixels();
        let alpha = |x: usize, y: usize| rgba[(y * w as usize + HALO.index * CELL + x) * 4 + 3];
        let mid = CELL / 2;
        assert_eq!(alpha(mid, mid), 0, "the plate's middle stays clear");
        assert_eq!(alpha(0, 0), 0, "nothing past the glow's reach");
        let edge = mid - HALO_RADIUS as usize;
        assert!(alpha(edge, mid) > 230, "full strength on the edge");
    }

    /// Collect the quads one draw emits.
    fn quads(draw: impl FnOnce(&mut dyn FnMut(OverlayQuad))) -> Vec<OverlayQuad> {
        let mut out = Vec::new();
        draw(&mut |q| out.push(q));
        out
    }

    fn kit() -> SignKit {
        SignKit {
            field: TextureHandle(7),
            glow: TextureHandle(8),
        }
    }

    #[test]
    fn a_rounded_rect_is_nine_seamless_slices_reaching_past_it() {
        let rect = [100.0, 50.0, 200.0, 80.0];
        let r = 12.0;
        let qs = quads(|e| kit().rounded_rect(rect, r, [1.0; 4], &mut |q| e(q)));
        assert_eq!(qs.len(), 9);
        // The slices tile a box `reach` larger than the rect on every side.
        let reach = (HALF - DISC_RADIUS) * r / DISC_RADIUS;
        let area: f32 = qs.iter().map(|q| q.rect[2] * q.rect[3]).sum();
        let (bw, bh) = (rect[2] + 2.0 * reach, rect[3] + 2.0 * reach);
        assert!((area - bw * bh).abs() < 1e-2, "no gaps or overlaps");
        let left = qs.iter().map(|q| q.rect[0]).fold(f32::MAX, f32::min);
        assert!((left - (rect[0] - reach)).abs() < 1e-4);
        // The middle samples a single point: the disc's centre.
        let middle = qs[4];
        assert_eq!(middle.uv[0], middle.uv[2]);
        assert_eq!(middle.uv[1], middle.uv[3]);
        assert!(qs
            .iter()
            .all(|q| q.fill == OverlayFill::Sdf(TextureHandle(7))));
    }

    #[test]
    fn a_corner_radius_too_big_for_the_rect_is_clamped() {
        // A 20-tall rect cannot have corners rounder than 10: the middle row of
        // slices vanishes rather than turning inside out.
        let qs =
            quads(|e| kit().rounded_rect([0.0, 0.0, 100.0, 20.0], 50.0, [1.0; 4], &mut |q| e(q)));
        assert_eq!(qs.len(), 6, "corners and the top and bottom edges only");
        assert!(qs.iter().all(|q| q.rect[2] > 0.0 && q.rect[3] > 0.0));
    }

    #[test]
    fn a_plate_glows_only_when_asked() {
        let frame = SignFrame {
            radius: 10.0,
            inset: 4.0,
            stroke: 2.0,
        };
        let rect = [0.0, 0.0, 120.0, 60.0];
        let plain = quads(|e| {
            kit().plate(
                rect,
                frame,
                [0.0; 4],
                [1.0; 4],
                [1.0, 1.0, 1.0, 0.0],
                &mut |q| e(q),
            )
        });
        let lit = quads(|e| {
            kit().plate(
                rect,
                frame,
                [0.0; 4],
                [1.0; 4],
                [1.0, 1.0, 1.0, 0.5],
                &mut |q| e(q),
            )
        });
        assert!(plain.iter().all(|q| q.fill.is_sdf()), "no glow by day");
        let glows = lit
            .iter()
            .filter(|q| q.fill == OverlayFill::Textured(TextureHandle(8)));
        assert_eq!(glows.count(), 18, "two nine-sliced halos at night");
    }
}
