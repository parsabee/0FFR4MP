// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The chase camera's cracked lens: braking too long runs the camera into the
//! back of the car ([`config::BRAKE_LIMIT`]), and the glass cracks.
//!
//! [`crack_pixels`] draws the cracks once, as an image: a spider web in glass
//! from where it struck, jagged cracks running out from a frosted core with
//! branches off them, rings of shorter cracks joining them nearer the middle,
//! each line a bright edge with a faint shadow beside it, as cracked glass
//! catches the light. [`crack_quads`] lays it over the screen, its core where
//! the car is, sized to reach every corner, with a white flash as it cracks.

use std::sync::OnceLock;

use stickshift_render_api::{OverlayQuad, TextureHandle};

use crate::config;
use crate::rng::Rng;

/// The cracks' image, [`config::CRACK_TEXTURE_SIZE`] pixels square, RGBA8 with
/// straight alpha: white cracks over clear glass. Drawn once and kept, the
/// same each time (it does not depend on the run).
pub(crate) fn crack_pixels() -> &'static [u8] {
    static PIXELS: OnceLock<Vec<u8>> = OnceLock::new();
    PIXELS.get_or_init(|| draw(config::CRACK_TEXTURE_SIZE, 0x0c4a_c4ed))
}

/// The cracked lens over a `screen` (width, height in pixels) for `seconds`
/// after it cracked: the cracks' image (`texture`), centred on `core` (where
/// the car is on the screen) and large enough to cover every corner from
/// there; and over it, for [`config::CRACK_FLASH_SECONDS`], a white flash
/// dying away.
pub(crate) fn crack_quads(
    texture: TextureHandle,
    core: [f32; 2],
    screen: [f32; 2],
    seconds: f32,
) -> Vec<OverlayQuad> {
    let reach = [[0.0, 0.0], [screen[0], 0.0], [0.0, screen[1]], screen]
        .iter()
        .map(|c| ((c[0] - core[0]).powi(2) + (c[1] - core[1]).powi(2)).sqrt())
        .fold(0.0, f32::max);
    let side = 2.0 * reach;
    let mut quads = vec![OverlayQuad {
        fill: stickshift_render_api::OverlayFill::Textured(texture),
        ..OverlayQuad::solid(
            [core[0] - reach, core[1] - reach, side, side],
            [1.0, 1.0, 1.0, 1.0],
        )
    }];
    let flash = 1.0 - seconds / config::CRACK_FLASH_SECONDS;
    if flash > 0.0 {
        quads.push(OverlayQuad::solid(
            [0.0, 0.0, screen[0], screen[1]],
            [1.0, 1.0, 1.0, config::CRACK_FLASH * flash],
        ));
    }
    quads
}

/// A crack's coverage, two layers of it: the bright edge, and its shadow.
struct Glass {
    size: usize,
    light: Vec<f32>,
    shadow: Vec<f32>,
}

impl Glass {
    fn new(size: usize) -> Self {
        Self {
            size,
            light: vec![0.0; size * size],
            shadow: vec![0.0; size * size],
        }
    }

    /// A crack from `a` to `b` (in pixels), `width` across, its edge at
    /// opacity `alpha`, its shadow a little wider, below and to the right.
    fn crack(&mut self, a: [f32; 2], b: [f32; 2], width: f32, alpha: f32) {
        let off = 0.9;
        Self::line(
            &mut self.shadow,
            self.size,
            [a[0] + off, a[1] + off],
            [b[0] + off, b[1] + off],
            width + 0.8,
            alpha * 0.4,
        );
        Self::line(&mut self.light, self.size, a, b, width, alpha);
    }

    /// Cover the pixels within `width / 2` of the segment `a`–`b` in `layer` up
    /// to `alpha`, antialiased over a pixel at its edge.
    fn line(layer: &mut [f32], size: usize, a: [f32; 2], b: [f32; 2], width: f32, alpha: f32) {
        let half = 0.5 * width;
        let reach = half + 1.0;
        let lo = |v: f32, w: f32| ((v.min(w) - reach).floor().max(0.0)) as usize;
        let hi =
            |v: f32, w: f32| ((v.max(w) + reach).ceil().min(size as f32 - 1.0)).max(0.0) as usize;
        let (x0, x1, y0, y1) = (
            lo(a[0], b[0]),
            hi(a[0], b[0]),
            lo(a[1], b[1]),
            hi(a[1], b[1]),
        );
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - a[0]) * dx + (py - a[1]) * dy) / len2).clamp(0.0, 1.0);
                let (cx, cy) = (a[0] + t * dx - px, a[1] + t * dy - py);
                let d = (cx * cx + cy * cy).sqrt();
                let cover = (half + 0.5 - d).clamp(0.0, 1.0) * alpha;
                let at = &mut layer[y * size + x];
                *at = at.max(cover);
            }
        }
    }

    /// The glass frosted white around `core`, out to about `radius`, at
    /// `alpha` in the middle.
    fn frost(&mut self, core: [f32; 2], radius: f32, alpha: f32) {
        let reach = (3.0 * radius) as isize;
        let (cx, cy) = (core[0] as isize, core[1] as isize);
        for y in (cy - reach).max(0)..(cy + reach).min(self.size as isize) {
            for x in (cx - reach).max(0)..(cx + reach).min(self.size as isize) {
                let d = ((x - cx).pow(2) + (y - cy).pow(2)) as f32;
                let at = &mut self.light[y as usize * self.size + x as usize];
                *at = at.max(alpha * (-d / (radius * radius)).exp());
            }
        }
    }

    /// The two layers as RGBA8, straight alpha: the bright edges white over
    /// their black shadows.
    fn pixels(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.light.len() * 4);
        for (&w, &s) in self.light.iter().zip(&self.shadow) {
            let a = w + s * (1.0 - w);
            let grey = if a > 0.0 { w / a } else { 0.0 };
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.extend_from_slice(&[byte(grey), byte(grey), byte(grey), byte(a)]);
        }
        out
    }
}

/// Draw the cracks into an image `size` pixels square, laid out by `seed`.
fn draw(size: u32, seed: u64) -> Vec<u8> {
    let n = size as f32;
    let mut rng = Rng::new(seed);
    let mut between = |lo: f32, hi: f32| lo + (hi - lo) * rng.next_unit();
    let mut glass = Glass::new(size as usize);
    let core = [0.5 * n, 0.5 * n];
    // Thicker and brighter at the core, finer and fainter out at the edges.
    let width_at = |p: [f32; 2]| {
        let d = ((p[0] - core[0]).powi(2) + (p[1] - core[1]).powi(2)).sqrt() / (0.5 * n);
        (0.0028 * n * (1.0 - 0.55 * d.min(1.0))).max(1.0)
    };
    let alpha_at = |p: [f32; 2]| {
        let d = ((p[0] - core[0]).powi(2) + (p[1] - core[1]).powi(2)).sqrt() / (0.5 * n);
        0.85 - 0.35 * d.min(1.0)
    };

    // The cracks running out from the core, each a jagged line, some out to
    // the edge and some stopping short, now and then a branch off them.
    let rays = 16 + (between(0.0, 7.99) as usize);
    let mut spokes: Vec<Vec<[f32; 2]>> = Vec::new();
    for i in 0..rays {
        let mut angle = std::f32::consts::TAU * (i as f32 + between(-0.3, 0.3)) / rays as f32;
        let length = if between(0.0, 1.0) < 0.7 {
            0.75 * n
        } else {
            between(0.18, 0.45) * n
        };
        let start = between(0.008, 0.02) * n;
        let mut p = [core[0] + angle.cos() * start, core[1] + angle.sin() * start];
        let mut points = vec![p];
        let step = 0.028 * n;
        let mut gone = start;
        while gone < length {
            angle += between(-0.16, 0.16);
            let q = [p[0] + angle.cos() * step, p[1] + angle.sin() * step];
            glass.crack(p, q, width_at(p), alpha_at(p));
            if between(0.0, 1.0) < 0.1 {
                // A branch: off to one side, shorter and finer.
                let mut turn =
                    angle + between(0.35, 0.7) * if between(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 };
                let mut b = q;
                for _ in 0..(2 + (between(0.0, 4.0) as usize)) {
                    turn += between(-0.2, 0.2);
                    let c = [
                        b[0] + turn.cos() * step * 0.7,
                        b[1] + turn.sin() * step * 0.7,
                    ];
                    glass.crack(b, c, 0.7 * width_at(b), 0.8 * alpha_at(b));
                    b = c;
                }
            }
            p = q;
            points.push(p);
            gone += step;
        }
        spokes.push(points);
    }

    // Rings of cracks across the spokes nearer the core, fewer further out:
    // each a slightly bowed line from one spoke to the next.
    let rings = [(0.05, 0.95), (0.1, 0.75), (0.17, 0.55), (0.28, 0.35)];
    for (radius, chance) in rings {
        let r = radius * n;
        for i in 0..spokes.len() {
            let (a, b) = (&spokes[i], &spokes[(i + 1) % spokes.len()]);
            let at = |points: &[[f32; 2]]| {
                points
                    .iter()
                    .copied()
                    .find(|p| ((p[0] - core[0]).powi(2) + (p[1] - core[1]).powi(2)).sqrt() >= r)
            };
            let (Some(pa), Some(pb)) = (at(a), at(b)) else {
                continue;
            };
            if between(0.0, 1.0) > chance {
                continue;
            }
            // Bowed in toward the core a little, through a jittered middle.
            let mid = [0.5 * (pa[0] + pb[0]), 0.5 * (pa[1] + pb[1])];
            let inward = 0.94 + between(-0.03, 0.03);
            let m = [
                core[0] + (mid[0] - core[0]) * inward,
                core[1] + (mid[1] - core[1]) * inward,
            ];
            glass.crack(pa, m, 0.8 * width_at(m), 0.85 * alpha_at(m));
            glass.crack(m, pb, 0.8 * width_at(m), 0.85 * alpha_at(m));
        }
    }

    // The core: shattered, a little frosted.
    for _ in 0..14 {
        let angle = between(0.0, std::f32::consts::TAU);
        let (r0, r1) = (between(0.0, 0.012) * n, between(0.012, 0.035) * n);
        let a = [core[0] + angle.cos() * r0, core[1] + angle.sin() * r0];
        let b = [core[0] + angle.cos() * r1, core[1] + angle.sin() * r1];
        glass.crack(a, b, width_at(core), 0.9);
    }
    glass.frost(core, 0.018 * n, 0.45);
    glass.pixels()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cracks_spread_from_a_frosted_core_over_clear_glass() {
        let size = config::CRACK_TEXTURE_SIZE as usize;
        let pixels = crack_pixels();
        assert_eq!(pixels.len(), size * size * 4);
        let alpha = |x: usize, y: usize| pixels[(y * size + x) * 4 + 3];
        // The core is frosted white.
        let c = size / 2;
        assert!(alpha(c, c) > 150, "{}", alpha(c, c));
        assert!(pixels[(c * size + c) * 4] > 200, "white at the core");
        // Most of the glass is clear, but cracks reach out across it: a ring
        // part way out crosses several.
        let clear = pixels.chunks_exact(4).filter(|p| p[3] == 0).count();
        assert!(clear * 10 > size * size * 8, "only {clear} clear");
        let r = size as f32 * 0.4;
        let mut crossed = 0;
        let mut on = false;
        for k in 0..3600 {
            let a = std::f32::consts::TAU * k as f32 / 3600.0;
            let (x, y) = (
                (c as f32 + a.cos() * r) as usize,
                (c as f32 + a.sin() * r) as usize,
            );
            let now = alpha(x, y) > 60;
            crossed += usize::from(now && !on);
            on = now;
        }
        assert!(crossed >= 8, "the ring crosses only {crossed} cracks");
        // The same every time.
        assert_eq!(crack_pixels().as_ptr(), pixels.as_ptr());
    }

    #[test]
    fn the_crack_covers_the_screen_from_the_car_and_flashes_as_it_cracks() {
        let texture = TextureHandle(9);
        let screen = [800.0, 600.0];
        let quads = crack_quads(texture, [400.0, 420.0], screen, 0.0);
        assert_eq!(quads.len(), 2, "the cracks and the flash");
        let [x, y, w, h] = quads[0].rect;
        assert!(x <= 0.0 && y <= 0.0 && x + w >= 800.0 && y + h >= 600.0);
        assert!((x + w * 0.5 - 400.0).abs() < 1e-3 && (y + h * 0.5 - 420.0).abs() < 1e-3);
        assert_eq!(
            quads[0].fill,
            stickshift_render_api::OverlayFill::Textured(texture)
        );
        // The flash dies away; the cracks stay.
        let later = crack_quads(texture, [400.0, 420.0], screen, config::CRACK_FLASH_SECONDS);
        assert_eq!(later.len(), 1);
    }
}
