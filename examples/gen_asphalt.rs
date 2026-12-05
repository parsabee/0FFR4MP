// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! One-shot generator for the committed **asphalt road** assets the offramp
//! imports: the road's asphalt texture and the wear atlas.
//!
//! The asphalt is a real, free **CC0** photographic texture — Poly Haven
//! `asphalt_02` diffuse (<https://polyhaven.com/a/asphalt_02>, CC0, no attribution
//! required) — committed as `assets/asphalt_src.jpg`. Each output is a
//! self-contained glTF 2.0 file whose mesh is a flat road-tile quad carrying an
//! embedded PNG. The game only takes the texture: it builds the deck itself,
//! per lot, bent along the road. The deliverable is the committed assets and
//! the import path, not this tool; normal builds never run it (it is an
//! example, and `image` is a dev-dependency only).
//!
//! # The road's asphalt (`assets/road.gltf`)
//!
//! The deck repeats one tile of asphalt every two units across the road and
//! along it (`V` once every two units, `U` once across the twelve-unit road,
//! which holds `H_TILES` tiles), so anything in the tile repeats down the whole
//! road. The photo has cracks, which repeated would run the length of the road,
//! so they are erased: [`crack_mask`] finds them (long runs of dark pixels;
//! stones are too short), [`erase_cracks`] fills each from clean asphalt beside
//! it in the same photo, and [`flatten`] evens out the photo's large-scale
//! shading so the repeat doesn't show as a checkerboard. The texture carries
//! no lane markings: the game paints those as geometry over it, since lanes
//! come and go through an interchange.
//!
//! # The wear atlas (`assets/road_wear.gltf`)
//!
//! The occasional crack or patch is laid on the road instead, where it won't
//! repeat. [`wear_png`] bakes four worn pieces side by side, each one tile
//! across and two along: clean asphalt worn only in its middle, with the
//! photo's own cracks laid back down (along the road, across it, sealed with
//! tar) and a patch of newer asphalt. Every piece's edges are the clean tile's,
//! so laid on the tile grid it meets the same asphalt round it with no seam.
//! Both textures are shrunk with wrap-around ([`shrink_seamless`]) so the tile
//! and the pieces come out the same at their edges, pixel for pixel.
//!
//! Run:
//! ```sh
//! cargo run -p offramp --example gen_asphalt
//! ```
//! (writes both into `assets/`), or pass an output directory holding
//! `asphalt_src.jpg`: `cargo run -p offramp --example gen_asphalt -- <out_dir>`.
//! With `GEN_ASPHALT_PREVIEW=<dir>` it also writes `clean.png`, `mask.png` and
//! `wear.png` there to look at.

use std::fmt::Write as _;
use std::path::Path;

use image::{ImageEncoder, ImageFormat};

/// Baked texture width in pixels (6× the height so the asphalt scale is isotropic:
/// 12 world units across the width vs 2 per V repeat).
const TEX_W: u32 = 1536;
/// Baked texture height in pixels (one V repeat ⇒ 2 world units of road length).
const TEX_H: u32 = 256;
/// How many times the seamless source photo is tiled across the width; each copy
/// is `TEX_W / H_TILES` px ≈ 2 world units of asphalt.
const H_TILES: u32 = 6;

/// How many integer texture repeats run along the tile's length (the V axis). The
/// road quad bakes `V = 0..V_REPEATS` so tile-to-tile seams land on wrap
/// boundaries. Kept in sync with the demo's `spawn_interval` (6.0): three repeats
/// over six units ⇒ a 2-unit texture period, a natural asphalt scale.
const V_REPEATS: f32 = 3.0;

/// The asphalt photo, or an image made from it, at full resolution: square,
/// `size` pixels a side, seamless, RGB in `0.0..=255.0` (sRGB values).
#[derive(Clone)]
struct Image {
    size: usize,
    px: Vec<[f32; 3]>,
}

impl Image {
    fn load(path: &Path) -> Self {
        let src = image::open(path)
            .unwrap_or_else(|e| panic!("open {}: {e}", path.display()))
            .to_rgb8();
        assert_eq!(src.width(), src.height(), "the asphalt photo is square");
        let px = src.pixels().map(|p| p.0.map(f32::from)).collect();
        Self {
            size: src.width() as usize,
            px,
        }
    }

    /// The index of pixel `(x, y)`, wrapping round the seamless edges.
    fn at(&self, x: isize, y: isize) -> usize {
        let n = self.size as isize;
        (y.rem_euclid(n) * n + x.rem_euclid(n)) as usize
    }

    fn luma(&self) -> Vec<f32> {
        self.px
            .iter()
            .map(|[r, g, b]| 0.2126 * r + 0.7152 * g + 0.0722 * b)
            .collect()
    }

    /// Shrunk to `size` pixels a side, as RGBA8 ([`shrink_seamless`]).
    fn shrunk(&self, size: u32) -> image::RgbaImage {
        shrink_seamless(
            &rgba(&self.px, self.size, self.size),
            self.size as u32 / size,
        )
    }
}

/// `px` (`w` by `h`) as RGBA8.
fn rgba(px: &[[f32; 3]], w: usize, h: usize) -> image::RgbaImage {
    image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let [r, g, b] = px[y as usize * w + x as usize];
        image::Rgba([r.round() as u8, g.round() as u8, b.round() as u8, 255])
    })
}

/// A seamless `image` shrunk `factor` times each way (Lanczos), still
/// seamless: it is padded with its own opposite edges before the filter runs,
/// so the filter reads across each edge what the image meets there when it
/// repeats, rather than stopping short. Shrunk this way, a tile and a stack of
/// the same tile come out the same, pixel for pixel.
fn shrink_seamless(image: &image::RgbaImage, factor: u32) -> image::RgbaImage {
    // Wider than the filter reaches (three output pixels), and a whole number
    // of output pixels.
    let pad = 4 * factor;
    let (w, h) = (image.width(), image.height());
    let padded = image::RgbaImage::from_fn(w + 2 * pad, h + 2 * pad, |x, y| {
        *image.get_pixel((x + w - pad) % w, (y + h - pad) % h)
    });
    let shrunk = image::imageops::resize(
        &padded,
        padded.width() / factor,
        padded.height() / factor,
        image::imageops::FilterType::Lanczos3,
    );
    image::imageops::crop_imm(&shrunk, pad / factor, pad / factor, w / factor, h / factor)
        .to_image()
}

/// A crack's core is at least this much darker than the asphalt around it:
/// its luma under this share of the local average.
const CRACK_CORE: f32 = 0.6;
/// A crack reaches out from its core through pixels at least this much darker
/// than the asphalt around them.
const CRACK_EDGE: f32 = 0.76;
/// The local average a pixel is compared with spans this many pixels either
/// way (at the photo's full 1024-pixel resolution, about 5 cm).
const CRACK_AVERAGE_RADIUS: isize = 24;
/// A hairline crack breaks up into short dark pieces. A piece reaching at
/// least this many pixels end to end (about 2.5 cm) is a piece of a line,
/// longer than a stone, and may join others ([`FRAGMENT_JOIN`]).
const FRAGMENT_MIN_LENGTH: isize = 9;
/// Pieces of a line this close join into one run, which is a crack if it
/// reaches [`CRACK_MIN_LENGTH`].
///
/// A hairline is fainter than a wide crack, so its pieces grow from a paler
/// core and edge than a crack's: [`PIECE_CORE`] and [`PIECE_EDGE`].
const FRAGMENT_JOIN: isize = 6;
/// See [`FRAGMENT_JOIN`].
const PIECE_CORE: f32 = 0.7;
/// See [`FRAGMENT_JOIN`].
const PIECE_EDGE: f32 = 0.78;
/// A dark run reaching at least this many pixels end to end (about 10 cm) is a
/// crack. Shorter ones are the stones in the asphalt, and stay.
const CRACK_MIN_LENGTH: isize = 50;
/// A crack is erased this many pixels beyond its dark run, to take its edges.
const CRACK_MARGIN: isize = 5;

/// Average `values` (a `size`-square seamless image) over a box `radius` pixels
/// either way.
fn box_average(values: &[f32], size: usize, radius: isize) -> Vec<f32> {
    let n = size as isize;
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        for line in 0..n {
            let at = |i: isize| {
                let i = i.rem_euclid(n);
                (if horizontal {
                    line * n + i
                } else {
                    i * n + line
                }) as usize
            };
            let mut sum: f32 = (-radius..=radius).map(|i| src[at(i)]).sum();
            for i in 0..n {
                out[at(i)] = sum / (2 * radius + 1) as f32;
                sum += src[at(i + radius + 1)] - src[at(i - radius)];
            }
        }
        out
    };
    pass(&pass(values, true), false)
}

/// `mask` grown by `by` pixels every way (wrapping round the seamless edges).
fn grow(mask: &[bool], size: usize, by: isize) -> Vec<bool> {
    let n = size as isize;
    let mut out = mask.to_vec();
    for (j, _) in mask.iter().enumerate().filter(|(_, m)| **m) {
        let (x, y) = ((j as isize) % n, (j as isize) / n);
        for dy in -by..=by {
            for dx in -by..=by {
                out[((y + dy).rem_euclid(n) * n + (x + dx).rem_euclid(n)) as usize] = true;
            }
        }
    }
    out
}

/// The photo's cracks, and [`CRACK_MARGIN`] pixels round them. A crack is a
/// long dark run: pixels much darker than the asphalt around them, growing
/// from a dark core ([`CRACK_CORE`]) through paler edges ([`CRACK_EDGE`]), so
/// a crack's paler stretches go with it. A run reaching [`CRACK_MIN_LENGTH`]
/// end to end is a crack; a hairline, which breaks up, is the shorter pieces
/// that join up to that length ([`FRAGMENT_MIN_LENGTH`]). A stone is too short
/// to be either.
fn crack_mask(photo: &Image) -> Vec<bool> {
    let luma = photo.luma();
    let around = box_average(&luma, photo.size, CRACK_AVERAGE_RADIUS);
    let darker = |share: f32| -> Vec<bool> {
        luma.iter()
            .zip(&around)
            .map(|(l, a)| *l < a * share)
            .collect()
    };
    let (core, edge) = (darker(CRACK_CORE), darker(CRACK_EDGE));

    let mut cracks = vec![false; luma.len()];
    for run in runs(photo, &core, &edge) {
        if run.length() >= CRACK_MIN_LENGTH {
            run.pixels.iter().for_each(|&j| cracks[j] = true);
        }
    }
    let mut pieces = vec![false; luma.len()];
    for run in runs(photo, &darker(PIECE_CORE), &darker(PIECE_EDGE)) {
        if run.length() >= FRAGMENT_MIN_LENGTH {
            run.pixels.iter().for_each(|&j| pieces[j] = true);
        }
    }
    // Join the pieces of lines that come close, and keep the joined runs long
    // enough to be cracks.
    let joined = grow(&pieces, photo.size, FRAGMENT_JOIN / 2);
    for run in runs_of(photo, &joined) {
        if run.length() >= CRACK_MIN_LENGTH {
            run.pixels
                .iter()
                .filter(|&&j| pieces[j])
                .for_each(|&j| cracks[j] = true);
        }
    }
    grow(&cracks, photo.size, CRACK_MARGIN)
}

/// A run of pixels, and the box it reaches over (in unwrapped coordinates, so
/// a run across the seamless edge measures whole).
struct Run {
    pixels: Vec<usize>,
    lo: (isize, isize),
    hi: (isize, isize),
}

impl Run {
    /// How far it reaches end to end, along the longer side of its box.
    fn length(&self) -> isize {
        (self.hi.0 - self.lo.0).max(self.hi.1 - self.lo.1)
    }
}

/// Every run that grows from a `core` pixel through `edge` pixels (8-connected).
fn runs(photo: &Image, core: &[bool], edge: &[bool]) -> Vec<Run> {
    let n = photo.size as isize;
    let mut seen = vec![false; edge.len()];
    let mut out = Vec::new();
    for start in 0..core.len() {
        if !core[start] || seen[start] {
            continue;
        }
        let start_xy = ((start as isize) % n, (start as isize) / n);
        let mut walk = vec![(start, start_xy)];
        seen[start] = true;
        let (mut lo, mut hi) = (start_xy, start_xy);
        let mut i = 0;
        while i < walk.len() {
            let (_, (x, y)) = walk[i];
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let j = photo.at(x + dx, y + dy);
                if edge[j] && !seen[j] {
                    seen[j] = true;
                    let xy = (x + dx, y + dy);
                    lo = (lo.0.min(xy.0), lo.1.min(xy.1));
                    hi = (hi.0.max(xy.0), hi.1.max(xy.1));
                    walk.push((j, xy));
                }
            }
            i += 1;
        }
        out.push(Run {
            pixels: walk.into_iter().map(|(j, _)| j).collect(),
            lo,
            hi,
        });
    }
    out
}

/// Every run of `mask` pixels.
fn runs_of(photo: &Image, mask: &[bool]) -> Vec<Run> {
    runs(photo, mask, mask)
}

/// How far inside `mask` each pixel is from its edge, in pixels (`0` outside),
/// up to `most`.
fn depth_inside(mask: &[bool], size: usize, most: isize) -> Vec<f32> {
    let n = size as isize;
    let at = |x: isize, y: isize| (y.rem_euclid(n) * n + x.rem_euclid(n)) as usize;
    let mut depth: Vec<f32> = mask
        .iter()
        .map(|m| if *m { most as f32 } else { 0.0 })
        .collect();
    for _ in 0..most {
        depth = (0..mask.len())
            .map(|j| {
                if !mask[j] {
                    return 0.0;
                }
                let (x, y) = ((j as isize) % n, (j as isize) / n);
                let near = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .map(|(dx, dy)| depth[at(x + dx, y + dy)])
                    .fold(f32::INFINITY, f32::min);
                depth[j].min(near + 1.0)
            })
            .collect();
    }
    depth
}

/// The photo with its cracks erased: each crack filled with clean asphalt from
/// beside it in the same photo (the first of a few offsets whose pixels are
/// all clean there), blended in over the crack's margin so no edge shows.
fn erase_cracks(photo: &Image, mask: &[bool]) -> Image {
    const OFFSETS: [(isize, isize); 8] = [
        (61, 7),
        (-67, 11),
        (97, -43),
        (-101, -37),
        (43, 131),
        (-149, 59),
        (173, 89),
        (-197, -113),
    ];
    let n = photo.size as isize;
    let depth = depth_inside(mask, photo.size, CRACK_MARGIN);
    let mut clean = photo.clone();
    let mut seen = vec![false; mask.len()];
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        // One crack (a run of masked pixels) at a time, so it is all filled from
        // the same place.
        let mut run = vec![start];
        seen[start] = true;
        let mut i = 0;
        while i < run.len() {
            let (x, y) = ((run[i] as isize) % n, (run[i] as isize) / n);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let j = photo.at(x + dx, y + dy);
                if mask[j] && !seen[j] {
                    seen[j] = true;
                    run.push(j);
                }
            }
            i += 1;
        }
        let clean_from = |(ox, oy): (isize, isize)| {
            run.iter()
                .filter(|&&j| {
                    let (x, y) = ((j as isize) % n, (j as isize) / n);
                    !mask[photo.at(x + ox, y + oy)]
                })
                .count()
        };
        let offset = OFFSETS
            .into_iter()
            .max_by_key(|&o| clean_from(o))
            .expect("offsets to try");
        for &j in &run {
            let (x, y) = ((j as isize) % n, (j as isize) / n);
            let from = photo.px[photo.at(x + offset.0, y + offset.1)];
            let blend = (depth[j] / CRACK_MARGIN as f32).clamp(0.0, 1.0);
            let here = photo.px[j];
            clean.px[j] = std::array::from_fn(|c| here[c] + (from[c] - here[c]) * blend);
        }
    }
    clean
}

/// The asphalt's large-scale shading evens out over this many pixels either
/// way (at the photo's full resolution, about 30 cm): see [`flatten`].
const FLATTEN_RADIUS: isize = 150;

/// `clean` with its large-scale shading evened out, its grain kept: each pixel
/// scaled by how far its neighbourhood's brightness is from the whole tile's.
/// The road repeats the tile every two units, so a lighter or darker part of it
/// would show as a checkerboard down the road.
fn flatten(clean: &Image) -> Image {
    let luma = clean.luma();
    let mean = luma.iter().sum::<f32>() / luma.len() as f32;
    // Twice over, for a smooth falloff rather than a box's.
    let shading = box_average(
        &box_average(&luma, clean.size, FLATTEN_RADIUS),
        clean.size,
        FLATTEN_RADIUS,
    );
    Image {
        size: clean.size,
        px: clean
            .px
            .iter()
            .zip(&shading)
            .map(|(px, shade)| px.map(|c| (c * mean / shade).clamp(0.0, 255.0)))
            .collect(),
    }
}

/// Bake the asphalt base-color texture as PNG bytes: the committed CC0 asphalt
/// photo with its cracks erased ([`erase_cracks`]), tiled to the road aspect.
/// It repeats every two units both ways, so anything in it would repeat down
/// the whole road; the occasional crack or patch is laid on the road instead.
/// It carries no markings: the game paints the lines as geometry
/// (`scenery::push_markings`), so lanes can come and go.
fn asphalt_png(clean: &Image) -> Vec<u8> {
    let tile_px = TEX_W / H_TILES; // = TEX_H when TEX_W == H_TILES * TEX_H
    let tile = clean.shrunk(tile_px);
    let rgba = image::RgbaImage::from_fn(TEX_W, TEX_H, |x, y| *tile.get_pixel(x % tile_px, y));
    png_bytes(&rgba)
}

/// `rgba` encoded as PNG bytes.
fn png_bytes(rgba: &image::RgbaImage) -> Vec<u8> {
    let mut png: Vec<u8> = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )
        .expect("encode asphalt png");
    debug_assert_eq!(image::guess_format(&png).unwrap(), ImageFormat::Png);
    png
}

/// How many worn pieces the wear atlas holds, side by side.
const WEAR_PIECES: u32 = 4;
/// A worn piece is one asphalt tile across (two units) and this many along.
const WEAR_PIECE_TILES_ALONG: usize = 2;
/// A patch's sealed edge, in full-resolution pixels (about 2 cm).
const PATCH_SEAM: f32 = 10.0;
/// The colour of crack sealant (a "tar snake"): near black.
const TAR: [f32; 3] = [34.0, 34.0, 37.0];

/// A worn piece at full resolution: clean asphalt one tile across and
/// [`WEAR_PIECE_TILES_ALONG`] along, worn in its middle. Its edges stay clean,
/// so it matches the asphalt round it wherever the game lays it on the tile
/// grid.
struct Piece {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Piece {
    fn clean(clean: &Image) -> Self {
        let (w, h) = (clean.size, clean.size * WEAR_PIECE_TILES_ALONG);
        let px = (0..w * h)
            .map(|j| clean.px[(j / w % clean.size) * clean.size + j % w])
            .collect();
        Self { w, h, px }
    }

    /// Darken each pixel by `layer` (a photo-sized darkening layer, `1.0`
    /// where it leaves the asphalt alone), read at `at(x, y)`, as much as
    /// `weight(x, y)`.
    fn darken(
        &mut self,
        layer: &[f32],
        size: usize,
        at: impl Fn(isize, isize) -> (isize, isize),
        weight: impl Fn(f32, f32) -> f32,
    ) {
        let n = size as isize;
        for y in 0..self.h {
            for x in 0..self.w {
                let (lx, ly) = at(x as isize, y as isize);
                let dark = layer[(ly.rem_euclid(n) * n + lx.rem_euclid(n)) as usize];
                let factor = 1.0 - weight(x as f32, y as f32) * (1.0 - dark);
                let px = &mut self.px[y * self.w + x];
                *px = px.map(|c| c * factor);
            }
        }
    }

    /// Shrunk `factor` times each way, as RGBA8 ([`shrink_seamless`]).
    fn shrunk(&self, factor: u32) -> image::RgbaImage {
        shrink_seamless(&rgba(&self.px, self.w, self.h), factor)
    }
}

/// `0` at or below `0`, `1` at or above `1`, eased between.
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A soft window: `1` well inside `lo..hi`, easing to `0` over `fade` at
/// either end.
fn window(v: f32, lo: f32, hi: f32, fade: f32) -> f32 {
    smoothstep((v - lo) / fade) * smoothstep((hi - v) / fade)
}

/// The darkening layer of the photo's cracks in `pixels`: how much each
/// darkens the clean asphalt under it (its luma over the clean luma), and
/// `1.0` (no change) everywhere else.
fn crack_layer(photo: &Image, clean: &Image, pixels: &[usize]) -> Vec<f32> {
    let (luma, clean_luma) = (photo.luma(), clean.luma());
    let mut layer = vec![1.0; luma.len()];
    for &j in pixels {
        layer[j] = (luma[j] / clean_luma[j].max(1.0)).clamp(0.1, 1.0);
    }
    layer
}

/// Bake the wear atlas as PNG bytes: [`WEAR_PIECES`] worn pieces side by side,
/// each clean asphalt (as the road texture is) worn in its middle, at the road
/// texture's scale. The cracks are the photo's own: its biggest crack, laid
/// along the road, across it, and sealed with tar, and its hairlines. The game
/// lays a piece here and there on the road's tile grid, where its clean edges
/// meet the same asphalt round it.
fn wear_png(photo: &Image, clean: &Image, mask: &[bool]) -> Vec<u8> {
    let n = clean.size;
    let mut cracks = runs_of(photo, mask);
    cracks.sort_by_key(|run| std::cmp::Reverse(run.pixels.len()));
    let (main, rest) = cracks.split_first().expect("the photo has cracks");
    let centre_x = |runs: &[&Run]| {
        let (lo, hi) = runs.iter().fold((isize::MAX, isize::MIN), |(lo, hi), r| {
            (lo.min(r.lo.0), hi.max(r.hi.0))
        });
        (lo + hi) / 2
    };
    let main_x = centre_x(&[main]);
    let main_layer = crack_layer(photo, clean, &main.pixels);
    let hairlines: Vec<usize> = rest.iter().flat_map(|r| r.pixels.iter().copied()).collect();
    let hairline_layer = crack_layer(photo, clean, &hairlines);
    let hairline_x = centre_x(&rest.iter().collect::<Vec<_>>());

    let mut pieces = Vec::new();
    let (w, h) = (n as f32, (n * WEAR_PIECE_TILES_ALONG) as f32);
    let middle = (n / 2) as isize;

    // 1. A crack along the road: the photo's biggest, in the middle of the piece.
    let mut along = Piece::clean(clean);
    along.darken(
        &main_layer,
        n,
        |x, y| (x + main_x - middle, y),
        |x, y| window(y, 0.12 * h, 0.88 * h, 0.08 * h) * window(x, 0.1 * w, 0.9 * w, 0.05 * w),
    );
    pieces.push(along);

    // 2. A crack across the road (the same crack, turned), and hairlines.
    let mut across = Piece::clean(clean);
    let row = (0.3 * h) as isize;
    across.darken(
        &main_layer,
        n,
        |x, y| (main_x + y - row, x),
        |x, y| {
            window(x, 0.12 * w, 0.88 * w, 0.1 * w)
                * window(y, row as f32 - 0.06 * h, row as f32 + 0.06 * h, 0.02 * h)
        },
    );
    across.darken(
        &hairline_layer,
        n,
        |x, y| (x + hairline_x - middle, y),
        |x, y| window(y, 0.55 * h, 0.92 * h, 0.04 * h) * window(x, 0.1 * w, 0.9 * w, 0.05 * w),
    );
    pieces.push(across);

    // 3. A patch: a rectangle of newer asphalt, darker and smoother, with a
    //    sealed edge.
    let mut patch = Piece::clean(clean);
    let luma: Vec<f32> = patch
        .px
        .iter()
        .map(|[r, g, b]| 0.2126 * r + 0.7152 * g + 0.0722 * b)
        .collect();
    let (x0, x1, y0, y1) = (0.2 * w, 0.8 * w, 0.22 * h, 0.72 * h);
    for y in 0..patch.h {
        for x in 0..patch.w {
            let (fx, fy) = (x as f32, y as f32);
            let inside = (fx - x0).min(x1 - fx).min(fy - y0).min(y1 - fy);
            if inside <= 0.0 {
                continue;
            }
            // Smoother: pulled toward its own grey; darker; darkest at the seam.
            let px = patch.px[y * patch.w + x];
            let grey = luma[y * patch.w + x];
            let smooth: [f32; 3] = std::array::from_fn(|c| 0.75 * px[c] + 0.25 * grey);
            let seam = 1.0 - smoothstep((inside - PATCH_SEAM) / 3.0);
            let shade = 0.84 * (1.0 - 0.35 * seam);
            let blend = smoothstep(inside / 2.0);
            patch.px[y * patch.w + x] =
                std::array::from_fn(|c| px[c] + (smooth[c] * shade - px[c]) * blend);
        }
    }
    pieces.push(patch);

    // 4. A sealed crack: the biggest crack again, turned end to end and filled
    //    with tar over its width, soft at the edges.
    let mut sealed = Piece::clean(clean);
    let mut tar = vec![0.0f32; n * n];
    main.pixels.iter().for_each(|&j| tar[j] = 1.0);
    let coverage = box_average(&tar, n, 3);
    let nn = n as isize;
    for y in 0..sealed.h {
        for x in 0..sealed.w {
            let (fx, fy) = (x as f32, y as f32);
            let weight =
                window(fy, 0.15 * h, 0.85 * h, 0.06 * h) * window(fx, 0.1 * w, 0.9 * w, 0.05 * w);
            let lx = (x as isize + main_x - middle).rem_euclid(nn);
            let ly = (sealed.h as isize - 1 - y as isize).rem_euclid(nn);
            let cover = coverage[(ly * nn + lx) as usize] * weight * 0.92;
            let px = &mut sealed.px[y * sealed.w + x];
            *px = std::array::from_fn(|c| px[c] + (TAR[c] - px[c]) * cover);
        }
    }
    pieces.push(sealed);

    // Side by side, each shrunk to the road texture's scale.
    let (pw, ph) = (TEX_H, TEX_H * WEAR_PIECE_TILES_ALONG as u32);
    let mut atlas = image::RgbaImage::new(pw * WEAR_PIECES, ph);
    for (i, piece) in pieces.iter().enumerate() {
        let shrunk = piece.shrunk(n as u32 / TEX_H);
        image::imageops::replace(&mut atlas, &shrunk, (i as u32 * pw) as i64, 0);
    }
    png_bytes(&atlas)
}

/// The flat road-tile quad: 4 vertices (unit tile in X/Z at local `y = +0.5`),
/// `+Y` normals, tiling UVs, 6 indices (two triangles, CCW when viewed from
/// above).
#[allow(clippy::type_complexity)]
fn road_quad() -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u16>) {
    // Corners in the X/Z plane. U runs across X (full width once), V runs across Z
    // (V_REPEATS integer repeats) so streaming seams land on wrap boundaries.
    let positions = vec![
        [-0.5, 0.5, -0.5],
        [0.5, 0.5, -0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let normals = vec![[0.0, 1.0, 0.0]; 4];
    let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, V_REPEATS], [0.0, V_REPEATS]];
    // CCW from above (+Y) so the surface faces up.
    let indices = vec![0u16, 2, 1, 0, 3, 2];
    (positions, normals, uvs, indices)
}

/// Minimal standard base64 (no external crate) so the fixture generator has no
/// extra dependency surface for the buffer/image URIs — mirrors the cube/car gens.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Write a self-contained glTF 2.0 file to `out`: the road-tile quad with
/// `png` embedded as its base-color texture, named `name`.
fn write_quad_gltf(out: &Path, name: &str, png: &[u8]) {
    let (positions, normals, uvs, indices) = road_quad();

    // Interleave-free buffer: indices, then positions, then normals, then UVs.
    let mut buf: Vec<u8> = Vec::new();
    for &i in &indices {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
    let pos_off = buf.len();
    for p in &positions {
        for f in p {
            buf.extend_from_slice(&f.to_le_bytes());
        }
    }
    let nrm_off = buf.len();
    for n in &normals {
        for f in n {
            buf.extend_from_slice(&f.to_le_bytes());
        }
    }
    let uv_off = buf.len();
    for uv in &uvs {
        for f in uv {
            buf.extend_from_slice(&f.to_le_bytes());
        }
    }

    let idx_len = indices.len() * 2;
    let pos_len = positions.len() * 12;
    let nrm_len = normals.len() * 12;
    let uv_len = uvs.len() * 8;
    let b64 = base64(&buf);
    let png_b64 = base64(png);

    // Position accessor bounds (the quad's model-space extents).
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in &positions {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }

    let mut json = String::new();
    write!(
        json,
        r#"{{
  "asset": {{ "version": "2.0", "generator": "Stick Shift Engine asphalt road generator" }},
  "scene": 0,
  "scenes": [{{ "name": "{name}_scene", "nodes": [0] }}],
  "nodes": [{{ "name": "{name}", "mesh": 0 }}],
  "meshes": [{{ "name": "{name}", "primitives": [{{ "attributes": {{ "POSITION": 1, "NORMAL": 2, "TEXCOORD_0": 3 }}, "indices": 0, "material": 0, "mode": 4 }}] }}],
  "materials": [{{
    "name": "asphalt",
    "pbrMetallicRoughness": {{
      "baseColorTexture": {{ "index": 0 }},
      "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
      "metallicFactor": 0.0,
      "roughnessFactor": 1.0
    }}
  }}],
  "textures": [{{ "source": 0, "sampler": 0 }}],
  "samplers": [{{ "magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497 }}],
  "images": [{{ "mimeType": "image/png", "uri": "data:image/png;base64,{png_b64}" }}],
  "buffers": [{{ "byteLength": {buflen}, "uri": "data:application/octet-stream;base64,{b64}" }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {idx_len}, "target": 34963 }},
    {{ "buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {nrm_off}, "byteLength": {nrm_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {uv_off}, "byteLength": {uv_len}, "target": 34962 }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5123, "count": {idx_count}, "type": "SCALAR" }},
    {{ "bufferView": 1, "componentType": 5126, "count": {vcount}, "type": "VEC3", "min": [{min0}, {min1}, {min2}], "max": [{max0}, {max1}, {max2}] }},
    {{ "bufferView": 2, "componentType": 5126, "count": {vcount}, "type": "VEC3" }},
    {{ "bufferView": 3, "componentType": 5126, "count": {vcount}, "type": "VEC2" }}
  ]
}}
"#,
        buflen = buf.len(),
        idx_count = indices.len(),
        vcount = positions.len(),
        min0 = min[0], min1 = min[1], min2 = min[2],
        max0 = max[0], max1 = max[1], max2 = max[2],
    )
    .unwrap();
    std::fs::write(out, json).unwrap_or_else(|e| panic!("write {}: {e}", out.display()));
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "assets".to_string());
    let dir = Path::new(&out_dir);
    let src = dir.join("asphalt_src.jpg");

    let photo = Image::load(&src);
    let mask = crack_mask(&photo);
    let clean = flatten(&erase_cracks(&photo, &mask));
    let road = asphalt_png(&clean);
    let wear = wear_png(&photo, &clean, &mask);
    if let Some(preview) = std::env::var_os("GEN_ASPHALT_PREVIEW") {
        let preview = Path::new(&preview);
        clean
            .shrunk(512)
            .save(preview.join("clean.png"))
            .expect("write preview");
        let masked = Image {
            size: photo.size,
            px: mask
                .iter()
                .map(|m| if *m { [255.0, 0.0, 0.0] } else { [0.0; 3] })
                .collect(),
        };
        masked
            .shrunk(512)
            .save(preview.join("mask.png"))
            .expect("write preview");
        std::fs::write(preview.join("wear.png"), &wear).expect("write preview");
    }

    for (file, name, png, size) in [
        ("road.gltf", "road", &road, (TEX_W, TEX_H)),
        (
            "road_wear.gltf",
            "road_wear",
            &wear,
            (TEX_H * WEAR_PIECES, TEX_H * WEAR_PIECE_TILES_ALONG as u32),
        ),
    ] {
        let out = dir.join(file);
        write_quad_gltf(&out, name, png);
        println!(
            "wrote {}: a {}x{} texture, {} PNG bytes",
            out.display(),
            size.0,
            size.1,
            png.len()
        );
    }
}
