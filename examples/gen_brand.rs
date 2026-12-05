// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! One-shot generator for the committed **brand images**: the app icon and the
//! README banner.
//!
//! The brand is a freeway guide sign. The name is set **OFF-RAMP** in Overpass
//! ExtraBold (the HUD's face, `assets/font.ttf`), white on a guide-green plate
//! whose white border runs in from the plate's edge, followed by the up-right
//! exit arrow. The arrow is the HUD's own: the sign kit (`src/signs.rs`) is
//! compiled in here, so the badge in these images and the one on the title
//! screen are the same shape.
//!
//! It writes, under the crate root:
//!
//! ```text
//! docs/brand/icon.png        1024x1024 RGBA master app icon
//! docs/brand/AppIcon.icns    the macOS icon, every size resized from the master
//! docs/images/banner.png     1280x640 README / social banner
//! ```
//!
//! The icon is the badge squared up: a rounded square plate with the legend
//! stacked, "OFF" and the arrow over "RAMP". The banner is the badge itself
//! over a dimmed night frame from the game, glowing the way a retroreflective
//! sign does in headlights, with the tagline under it.
//!
//! Every shape is analytic (a rounded rectangle's or the arrow's signed
//! distance, antialiased by its pixel coverage) and the text is `fontdue`'s
//! coverage. Layers are composited straight-alpha source-over on the sRGB values
//! as stored, with no linearising, the way the game's display-referred overlay
//! blends, so the colours match the HUD's.
//!
//! The `.icns` comes from macOS's `iconutil`, so this runs on a Mac. The
//! deliverables are the committed images; this tool is an example, so normal
//! builds never run it and `fontdue`/`image` stay dev-dependencies.
//!
//! Run, with a 1280x720 night frame from the recorder (`record_demo` with the
//! `night` phase writes them):
//! ```sh
//! cargo run --release -p offramp --example gen_brand -- <night-frame.png>
//! ```

// The sign kit, compiled in for its arrow. The rest of it (the atlases, the
// overlay quads) is only used by the game, hence the allow.
#![allow(dead_code)]

#[path = "../src/signs.rs"]
mod signs;

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::process::{Command, ExitCode};

use fontdue::{Font, FontSettings};
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::{self, FilterType};
use image::{ImageBuffer, Luma, PixelWithColorType, Rgba, Rgba32FImage, RgbaImage};

use signs::{arrow_points, polygon_distance, Arrow};

/// Guide-sign green: the plate.
const GREEN: [u8; 3] = [0x00, 0x6B, 0x4F];
/// Sign white: the border and the legend.
const WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];
/// Drop shadows.
const BLACK: [u8; 3] = [0x00, 0x00, 0x00];
/// The warm white a retroreflective sign throws back at headlights.
const GLOW: [u8; 3] = [255, 252, 235];
/// The banner's credit line: white knocked back toward the plate's green.
const CREDIT: [u8; 3] = [0xD3, 0xD9, 0xD5];
/// The blue-black the banner's background is dimmed halfway toward.
const NIGHT: [u8; 3] = [4, 8, 10];

/// Side of the master icon, in pixels.
const ICON_SIDE: u32 = 1024;
/// The files of a macOS iconset, each resized from the master: (name, side in
/// pixels).
const ICONSET: [(&str, u32); 10] = [
    ("icon_16x16", 16),
    ("icon_16x16@2x", 32),
    ("icon_32x32", 32),
    ("icon_32x32@2x", 64),
    ("icon_128x128", 128),
    ("icon_128x128@2x", 256),
    ("icon_256x256", 256),
    ("icon_256x256@2x", 512),
    ("icon_512x512", 512),
    ("icon_512x512@2x", 1024),
];

/// The banner's size, in pixels.
const BANNER: (u32, u32) = (1280, 640);
/// The size of the night frame the banner is drawn over: the recorder's.
const FRAME: (u32, u32) = (1280, 720);
/// The part of the frame the banner shows (x, y, width, height), in the
/// banner's 2:1 shape. It crops away the frame's top-left, where the HUD's
/// score plate sits, and frames the road so the player's car, which the chase
/// camera always holds just below the frame's centre, sits wholly behind the
/// badge with its headlights spilling out above it, rather than half-hidden
/// with a sliver poking out underneath.
const FRAME_CROP: [u32; 4] = [70, 150, 1140, 570];

/// An image being drawn: straight alpha, every channel 0..1, colour as sRGB
/// values (never linearised).
type Canvas = Rgba32FImage;
/// One layer's coverage (or alpha), 0..1 per pixel.
type Mask = ImageBuffer<Luma<f32>, Vec<f32>>;

/// A rounded rectangle: top-left corner, size and corner radius, in pixels.
#[derive(Debug, Clone, Copy)]
struct RoundRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl RoundRect {
    /// Shrunk by `by` on every side, its corner radius with it, so the edge
    /// stays parallel to this one's.
    fn inset(self, by: f32) -> Self {
        Self {
            x: self.x + by,
            y: self.y + by,
            w: self.w - 2.0 * by,
            h: self.h - 2.0 * by,
            r: (self.r - by).max(0.0),
        }
    }

    fn right(self) -> f32 {
        self.x + self.w
    }

    fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Signed distance from `p` to the edge: positive outside, negative inside.
    fn distance(self, p: [f32; 2]) -> f32 {
        let (hw, hh) = (self.w * 0.5, self.h * 0.5);
        let qx = (p[0] - self.x - hw).abs() - (hw - self.r);
        let qy = (p[1] - self.y - hh).abs() - (hh - self.r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - self.r
    }
}

/// How much of a pixel is inside an edge its centre is `d` pixels outside of.
fn coverage(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// A `width` x `height` mask holding `f` at every pixel's centre.
fn mask_from(width: u32, height: u32, f: impl Fn([f32; 2]) -> f32) -> Mask {
    Mask::from_fn(width, height, |x, y| {
        Luma([f([x as f32 + 0.5, y as f32 + 0.5])])
    })
}

/// Add `value` to `mask` at `(x, y)`, saturating; outside the mask is ignored.
fn add(mask: &mut Mask, x: i32, y: i32, value: f32) {
    if x >= 0 && y >= 0 && (x as u32) < mask.width() && (y as u32) < mask.height() {
        let m = &mut mask.get_pixel_mut(x as u32, y as u32)[0];
        *m = (*m + value).min(1.0);
    }
}

/// Straight-alpha source-over of `rgb` at `alpha` onto `dst`, on the colour
/// values as stored.
fn over(dst: &mut Rgba<f32>, rgb: [f32; 3], alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let below = dst[3] * (1.0 - alpha);
    let a = alpha + below;
    for (i, c) in rgb.iter().enumerate() {
        dst[i] = (c * alpha + dst[i] * below) / a;
    }
    dst[3] = a;
}

/// Composite `rgb` onto `canvas` through `mask` times `alpha`, the mask moved
/// `offset` pixels (a drop shadow's offset).
fn paint(canvas: &mut Canvas, mask: &Mask, offset: [i32; 2], rgb: [u8; 3], alpha: f32) {
    let rgb = rgb.map(|c| f32::from(c) / 255.0);
    let (mw, mh) = (mask.width() as i32, mask.height() as i32);
    for (x, y, px) in canvas.enumerate_pixels_mut() {
        let (mx, my) = (x as i32 - offset[0], y as i32 - offset[1]);
        if mx >= 0 && my >= 0 && mx < mw && my < mh {
            over(px, rgb, mask.get_pixel(mx as u32, my as u32)[0] * alpha);
        }
    }
}

/// `mask` blurred, scaled so its brightest pixel is 1: a glow whose `alpha`
/// in [`paint`] is then its peak.
fn glow_of(mask: &Mask, sigma: f32) -> Mask {
    let mut glow = imageops::blur(mask, sigma);
    let peak = glow.pixels().map(|p| p[0]).fold(0.0f32, f32::max);
    if peak > 0.0 {
        glow.pixels_mut().for_each(|p| p[0] /= peak);
    }
    glow
}

/// The face at one size and letter-spacing.
#[derive(Clone, Copy)]
struct Type<'a> {
    font: &'a Font,
    /// Size in pixels (the em).
    px: f32,
    /// Extra space after each glyph, in em.
    tracking: f32,
}

impl Type<'_> {
    /// The height of a capital, in pixels: the outline of 'H'.
    fn cap(self) -> f32 {
        self.font.metrics('H', self.px).bounds.height
    }

    /// Each glyph's pen position, relative to the start of `text`, and the
    /// text's width: its advances plus the tracking between its glyphs.
    fn layout(self, text: &str) -> (Vec<f32>, f32) {
        let (mut pens, mut pen, mut width) = (Vec::new(), 0.0, 0.0);
        for c in text.chars() {
            let advance = self.font.metrics(c, self.px).advance_width;
            pens.push(pen);
            width = pen + advance;
            pen += advance + self.tracking * self.px;
        }
        (pens, width)
    }

    fn width(self, text: &str) -> f32 {
        self.layout(text).1
    }

    /// Glyph origins of `text` set from `x`: whole pixels, so the
    /// rasteriser's antialiasing lands as it drew it.
    fn origins(self, text: &str, x: f32) -> impl Iterator<Item = (char, i32)> + '_ {
        let (pens, _) = self.layout(text);
        text.chars()
            .zip(pens)
            .map(move |(c, pen)| (c, (x + pen).round() as i32))
    }

    /// Where the ink of `text` set from `x` ends on the right.
    fn ink_right(self, text: &str, x: f32) -> f32 {
        self.origins(text, x)
            .map(|(c, origin)| {
                let m = self.font.metrics(c, self.px);
                (origin + m.xmin + m.width as i32) as f32
            })
            .fold(x, f32::max)
    }

    /// Add the coverage of `text` to `mask`, set from `x` on `baseline`.
    fn draw(self, mask: &mut Mask, text: &str, x: f32, baseline: f32) {
        let baseline = baseline.round() as i32;
        for (c, origin) in self.origins(text, x) {
            let (m, bitmap) = self.font.rasterize(c, self.px);
            let left = origin + m.xmin;
            let top = baseline - (m.ymin + m.height as i32);
            for (i, &v) in bitmap.iter().enumerate() {
                let (gx, gy) = ((i % m.width) as i32, (i / m.width) as i32);
                add(mask, left + gx, top + gy, f32::from(v) / 255.0);
            }
        }
    }
}

/// Width and height of the exit arrow's ink when its larger side is `size`.
fn arrow_extent(size: f32) -> [f32; 2] {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in arrow_points(Arrow::UpRight) {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    [(hi[0] - lo[0]) * size, (hi[1] - lo[1]) * size]
}

/// Add the exit arrow to `mask`, its ink `size` pixels on its larger side,
/// centred on `centre`.
fn draw_arrow(mask: &mut Mask, centre: [f32; 2], size: f32) {
    let points = arrow_points(Arrow::UpRight);
    let reach = size * 0.5 + 2.0;
    let (x0, x1) = ((centre[0] - reach) as i32, (centre[0] + reach) as i32);
    let (y0, y1) = ((centre[1] - reach) as i32, (centre[1] + reach) as i32);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let q = [
                (x as f32 + 0.5 - centre[0]) / size,
                (y as f32 + 0.5 - centre[1]) / size,
            ];
            // The polygon's distance is positive inside, in units of `size`.
            add(mask, x, y, coverage(-polygon_distance(q, &points) * size));
        }
    }
}

/// The white border of a sign: the ring between `outer` and `inner`.
fn ring(width: u32, height: u32, outer: RoundRect, inner: RoundRect) -> Mask {
    mask_from(width, height, |p| {
        (coverage(outer.distance(p)) - coverage(inner.distance(p))).max(0.0)
    })
}

/// The master app icon, the legend size it ended up with, and how far the
/// legend's widest line stops short of the border.
fn icon(font: &Font) -> (RgbaImage, f32, f32) {
    let side = ICON_SIDE;
    let body = RoundRect {
        x: 100.0,
        y: 100.0,
        w: 824.0,
        h: 824.0,
        r: 184.0,
    };
    // The border's outer edge (radius 143) and inner edge (radius 126).
    let border = body.inset(41.0);
    let inner = border.inset(17.0);

    let mut canvas = Canvas::new(side, side);
    let plate = mask_from(side, side, |p| coverage(body.distance(p)));
    paint(
        &mut canvas,
        &imageops::blur(&plate, 18.0),
        [0, 12],
        BLACK,
        0.30,
    );
    paint(&mut canvas, &plate, [0, 0], GREEN, 1.0);
    paint(
        &mut canvas,
        &ring(side, side, border, inner),
        [0, 0],
        WHITE,
        1.0,
    );

    // The legend, left-aligned like a sign's: "OFF" and the arrow over "RAMP".
    // It is designed at 210 px; if "RAMP" (or the top line) would come within
    // 40 px of the border, the whole legend shrinks until it does not.
    const DESIGN_PX: f32 = 210.0;
    let left = inner.x + 64.0;
    let mut px = DESIGN_PX;
    let (ty, margin) = loop {
        let k = px / DESIGN_PX;
        let ty = Type {
            font,
            px,
            tracking: 0.0,
        };
        let top_line = left + ty.width("OFF") + 34.0 * k + arrow_extent(121.0 * k)[0];
        let margin = inner.right() - top_line.max(ty.ink_right("RAMP", left));
        if margin >= 40.0 || px <= 1.0 {
            break (ty, margin);
        }
        px -= 1.0;
    };
    let k = px / DESIGN_PX;
    let (cap, leading, gap, arrow) = (ty.cap(), 200.0 * k, 34.0 * k, 121.0 * k);

    // Centre the block, line 1's cap top to line 2's baseline, in the border.
    let top = inner.y + (inner.h - (cap + leading)) * 0.5;
    let first = (top + cap).round();
    let second = (first + leading).round();
    let mut legend = Mask::new(side, side);
    ty.draw(&mut legend, "OFF", left, first);
    let arrow_x = left + ty.width("OFF") + gap + arrow_extent(arrow)[0] * 0.5;
    draw_arrow(&mut legend, [arrow_x, first - cap * 0.5], arrow);
    ty.draw(&mut legend, "RAMP", left, second);
    paint(&mut canvas, &legend, [0, 0], WHITE, 1.0);

    (to_rgba8(&canvas), px, margin)
}

/// Write the `.icns` at `out`: every size of the iconset resized from the master
/// into `iconset`, then `iconutil`.
fn icns(master: &RgbaImage, iconset: &Path, out: &Path) {
    // Start clean, so a stale file never ends up in the icon.
    if iconset.exists() {
        fs::remove_dir_all(iconset).unwrap_or_else(|e| panic!("clear {}: {e}", iconset.display()));
    }
    fs::create_dir_all(iconset).unwrap_or_else(|e| panic!("create {}: {e}", iconset.display()));
    for (name, side) in ICONSET {
        let png = iconset.join(format!("{name}.png"));
        save_png(&resized(master, side), &png, false);
    }
    let status = Command::new("iconutil")
        .arg("-c")
        .arg("icns")
        .arg(iconset)
        .arg("-o")
        .arg(out)
        .status()
        .unwrap_or_else(|e| panic!("run iconutil (macOS only): {e}"));
    assert!(status.success(), "iconutil failed: {status}");
    report(out, ICON_SIDE, ICON_SIDE);
}

/// `master` resized to `side` with Lanczos3, through premultiplied alpha (the
/// resampler assumes it), so the transparent pixels around the plate do not
/// darken its edge.
fn resized(master: &RgbaImage, side: u32) -> RgbaImage {
    if side == master.width() {
        return master.clone();
    }
    let premultiplied = Rgba32FImage::from_fn(master.width(), master.height(), |x, y| {
        let p = master.get_pixel(x, y).0.map(|c| f32::from(c) / 255.0);
        Rgba([p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]])
    });
    let mut small = imageops::resize(&premultiplied, side, side, FilterType::Lanczos3);
    for p in small.pixels_mut() {
        let a = p[3].clamp(0.0, 1.0);
        let un = |c: f32| {
            if a > 0.0 {
                (c / a).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        *p = Rgba([un(p[0]), un(p[1]), un(p[2]), a]);
    }
    to_rgba8(&small)
}

/// The README banner over `frame`, a 1280x720 night frame from the game.
fn banner(font: &Font, frame: &RgbaImage) -> RgbaImage {
    let (width, height) = BANNER;

    // The frame, cropped and dimmed halfway toward the night.
    let [cx, cy, cw, ch] = FRAME_CROP;
    let crop = imageops::crop_imm(frame, cx, cy, cw, ch).to_image();
    let background = imageops::resize(&crop, width, height, FilterType::Lanczos3);
    let night = NIGHT.map(|c| f32::from(c) / 255.0);
    let mut canvas = Canvas::from_fn(width, height, |x, y| {
        let p = background.get_pixel(x, y).0;
        let dim = |i: usize| (f32::from(p[i]) / 255.0) * 0.5 + night[i] * 0.5;
        Rgba([dim(0), dim(1), dim(2), 1.0])
    });

    // The badge's legend, and the plate sized around it: inside the border, 48
    // px before the text, a 34 px gap, the arrow, 40 px after it, and 36 px above
    // and below the capitals.
    let legend = Type {
        font,
        px: 96.0,
        tracking: 0.01,
    };
    let cap = legend.cap();
    let text_w = legend.width("OFF-RAMP");
    let arrow = 68.0;
    let arrow_w = arrow_extent(arrow)[0];
    let (inset, stroke) = (10.0, 4.0);
    let edge = inset + stroke;
    let plate_w = (edge + 48.0 + text_w + 34.0 + arrow_w + 40.0 + edge).round();
    let plate_h = (edge + 36.0 + cap + 36.0 + edge).round();

    // The tagline and credit under the badge, and the whole block centred.
    let tagline = Type {
        font,
        px: 28.0,
        tracking: 0.05,
    };
    let credit = Type {
        font,
        px: 14.0,
        tracking: 0.22,
    };
    let block = plate_h + 30.0 + tagline.cap() + 14.0 + credit.cap();
    let plate = RoundRect {
        x: ((width as f32 - plate_w) * 0.5).round(),
        y: ((height as f32 - block) * 0.5).round(),
        w: plate_w,
        h: plate_h,
        r: 22.0,
    };
    let border = plate.inset(inset);
    let inner = border.inset(stroke);
    // Shadow, plate, the border's glow under the border, the border.
    let plate_mask = mask_from(width, height, |p| coverage(plate.distance(p)));
    let shadow = imageops::blur(&plate_mask, 24.0);
    paint(&mut canvas, &shadow, [0, 24], BLACK, 0.55);
    paint(&mut canvas, &plate_mask, [0, 0], GREEN, 1.0);
    let fall = |d: f32, reach: f32| (1.0 - d / reach).clamp(0.0, 1.0).powi(2);
    let halo = mask_from(width, height, |p| {
        let (outside, inside) = (border.distance(p), -inner.distance(p));
        if outside > 0.0 {
            fall(outside, 18.0)
        } else if inside > 0.0 {
            fall(inside, 6.0)
        } else {
            1.0
        }
    });
    paint(&mut canvas, &halo, [0, 0], GLOW, 0.45);
    paint(
        &mut canvas,
        &ring(width, height, border, inner),
        [0, 0],
        WHITE,
        1.0,
    );

    // The legend, over its own glow.
    let middle = plate.y + plate.h * 0.5;
    let text_x = inner.x + 48.0;
    let mut ink = Mask::new(width, height);
    legend.draw(&mut ink, "OFF-RAMP", text_x, middle + cap * 0.5);
    let arrow_x = text_x + text_w + 34.0 + arrow_w * 0.5;
    draw_arrow(&mut ink, [arrow_x, middle], arrow);
    paint(&mut canvas, &glow_of(&ink, 6.0), [0, 0], GLOW, 0.45);
    paint(&mut canvas, &ink, [0, 0], WHITE, 1.0);

    // The tagline and credit, centred, each over a soft shadow.
    let first = (plate.bottom() + 30.0 + tagline.cap()).round();
    let second = (first + 14.0 + credit.cap()).round();
    let centred = |ty: Type, text: &str| (width as f32 - ty.width(text)) * 0.5;
    let (mut words, mut small) = (Mask::new(width, height), Mask::new(width, height));
    let words_text = "An endless freeway runner";
    let small_text = "BUILT ON STICK SHIFT ENGINE";
    tagline.draw(&mut words, words_text, centred(tagline, words_text), first);
    credit.draw(&mut small, small_text, centred(credit, small_text), second);
    let both = Mask::from_fn(width, height, |x, y| {
        Luma([(words.get_pixel(x, y)[0] + small.get_pixel(x, y)[0]).min(1.0)])
    });
    paint(&mut canvas, &imageops::blur(&both, 6.0), [0, 2], BLACK, 0.7);
    paint(&mut canvas, &words, [0, 0], WHITE, 1.0);
    paint(&mut canvas, &small, [0, 0], CREDIT, 1.0);

    to_rgba8(&canvas)
}

/// A canvas quantised to bytes.
fn to_rgba8(canvas: &Canvas) -> RgbaImage {
    RgbaImage::from_fn(canvas.width(), canvas.height(), |x, y| {
        Rgba(
            canvas
                .get_pixel(x, y)
                .0
                .map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8),
        )
    })
}

/// Write `image` to `path` as a PNG, compressed hard (these are committed),
/// and say so if `announce`.
fn save_png<P: PixelWithColorType<Subpixel = u8>>(
    image: &ImageBuffer<P, Vec<u8>>,
    path: &Path,
    announce: bool,
) {
    let file = File::create(path).unwrap_or_else(|e| panic!("create {}: {e}", path.display()));
    let encoder = PngEncoder::new_with_quality(
        BufWriter::new(file),
        CompressionType::Best,
        PngFilter::Adaptive,
    );
    image
        .write_with_encoder(encoder)
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    if announce {
        report(path, image.width(), image.height());
    }
}

fn report(path: &Path, width: u32, height: u32) {
    let bytes = fs::metadata(path).map_or(0, |m| m.len());
    println!("wrote {}: {width}x{height}, {bytes} bytes", path.display());
}

fn main() -> ExitCode {
    let Some(frame_path) = std::env::args_os().nth(1) else {
        eprintln!("usage: gen_brand <night-frame.png>");
        return ExitCode::from(2);
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    let ttf_path = root.join("assets/font.ttf");
    let ttf = fs::read(&ttf_path).unwrap_or_else(|e| panic!("read {}: {e}", ttf_path.display()));
    let font = Font::from_bytes(ttf.as_slice(), FontSettings::default()).expect("parse font");
    let em = Type {
        font: &font,
        px: 1000.0,
        tracking: 0.0,
    };
    println!("cap height {:.3} em", em.cap() / em.px);

    let frame = image::open(&frame_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", Path::new(&frame_path).display()))
        .to_rgba8();
    if frame.dimensions() != FRAME {
        eprintln!(
            "error: the night frame is {}x{}; expected {}x{}",
            frame.width(),
            frame.height(),
            FRAME.0,
            FRAME.1
        );
        return ExitCode::FAILURE;
    }

    let brand = root.join("docs/brand");
    let images = root.join("docs/images");
    for dir in [&brand, &images] {
        fs::create_dir_all(dir).unwrap_or_else(|e| panic!("create {}: {e}", dir.display()));
    }

    let (master, legend_px, margin) = icon(&font);
    println!("icon legend at {legend_px} px, {margin:.0} px short of the border");
    save_png(&master, &brand.join("icon.png"), true);
    icns(
        &master,
        &root.join("target/gen_brand/AppIcon.iconset"),
        &brand.join("AppIcon.icns"),
    );

    // The banner is opaque: stored as RGB.
    let rgb = image::DynamicImage::ImageRgba8(banner(&font, &frame)).to_rgb8();
    save_png(&rgb, &images.join("banner.png"), true);
    ExitCode::SUCCESS
}
