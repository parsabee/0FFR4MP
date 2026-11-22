// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The demo's **HUD**: the title screen, the live score while playing, and the
//! game-over screen reporting the run with a replay prompt, all in the look of
//! freeway signage.
//!
//! This is the worked example of "the game draws its UI through the engine": the
//! HUD owns no game logic — it reads [`CarRunner`]'s state and turns it into
//! [`OverlayQuad`]s via the engine's 2D overlay seam. The engine draws
//! them after the 3D scene, orthographic and alpha-blended in the order they are
//! recorded, so the HUD always composites on top.
//!
//! # Signs
//!
//! Each screen is a few signs, built from the shapes in [`crate::signs`]:
//!
//! - **Title** (`Ready`): the logo, a green guide sign reading OFF-RAMP with an
//!   exit arrow, over the black title screen. Under it "PRESS [SPACE] TO START",
//!   the key drawn as a key cap, and at the foot a quiet
//!   "← → STEER  ↑ ACCELERATE" hint.
//! - **Playing**: the score on a small green plate in the top-left corner, like a
//!   mile marker. It is at least five digits wide, and the digits are tabular,
//!   so it holds still as the score counts up. Beside it while the score counts
//!   double, a white regulatory sign reading "×2" (its "×" drawn by the sign
//!   kit, the font being ASCII). Over the car, each near-miss bonus on a white
//!   informational sign with rounded corners, "+100" in black, rising and fading
//!   out.
//! - **GameOver**: a yellow GAME OVER warning plaque over a green board listing
//!   the run's score and the session's best, one to a row like the destinations
//!   on a guide sign. When the run beat an earlier best, a yellow NEW BEST strip
//!   runs along the board's foot, like a guide sign's EXIT ONLY panel. Then
//!   "PRESS [SPACE] TO REPLAY".
//!
//! Text is Overpass ExtraBold, the open-source descendant of Highway Gothic,
//! laid out with [`FontAtlas::layout`] one glyph at a time so short legends can be
//! letter-spaced the way signs space them. Every legend is capitals, so lines
//! are placed by the font's **cap height** (measured from the atlas), not by its
//! line box: a legend centred on a plate has as much plate above its capitals as
//! below them.
//!
//! # Night glow
//!
//! Signs are retroreflective: at night their white border and legend catch the
//! headlights. While the time of day's night level (the one that turns the
//! night lights on) is above zero, the green signs' borders and legends and the
//! badge's arrow glow warm white, scaled by that level, so the glow comes up
//! through dusk and is gone by morning. A legend's glow is drawn from a twin of
//! the font atlas, white with an alpha that falls off across the distance
//! field's padding outside each glyph; the shapes' glow comes from the sign
//! kit's glow atlas.
//!
//! # Allocation-free
//!
//! Numbers are formatted into a fixed [`StackStr`] buffer, and every glyph and
//! shape goes to the renderer as it is made. No per-frame heap allocation
//! happens anywhere on this path.
//!
//! # Safe area
//!
//! Positions are derived from [`RenderDevice::surface_size`][surface_size] shrunk
//! by [`RenderDevice::safe_area_insets`][insets], so the HUD stays clear of notches and
//! rounded corners. A plain macOS window has none; a phone has its own, and so
//! does a phone-sized window (`--device`), the engine passing them on.
//!
//! # UI scale
//!
//! Sizes and margins are authored in **points** (the `HUD_*` constants) and
//! multiplied by [`RenderDevice::surface_scale`][scale], the drawable pixels per
//! window point. The HUD therefore keeps the same on-screen size at every render
//! resolution the Graphics menu offers. At 100% on Retina it is drawn with twice
//! the pixels, not at half the size.
//!
//! # Any screen
//!
//! Its size follows the window too ([`hud_scale`]): the square root of the
//! window's shorter side over the one the HUD was laid out for, within bounds,
//! so smaller on a phone and larger on a full screen. Then each part fits the
//! safe area on its own: the title sign, its prompt and the key hints each to
//! its width, then all of them to its height, the sign and the prompt rising
//! above the hints when centring would crowd them; the game-over board and its
//! prompt the same. A device's tuning ([`HudTuning`], by its `--device` name)
//! sizes each part over all that.
//!
//! [surface_size]: stickshift_render_api::RenderDevice::surface_size
//! [insets]: stickshift_render_api::RenderDevice::safe_area_insets
//! [scale]: stickshift_render_api::RenderDevice::surface_scale

use std::fmt::Write as _;

use stickshift_core::Renderer;
use stickshift_math::glam::{Mat4, Vec3};
use stickshift_render_api::{
    ColorSpace, FontAtlas, Glyph, OverlayFill, OverlayQuad, TextureData, TextureHandle,
};

use crate::config::{
    HudTuning, HUD_BADGE_ARROW_PT, HUD_BADGE_FRAME, HUD_BADGE_GAP, HUD_BADGE_PAD, HUD_BADGE_PT,
    HUD_BEACON_GLOW, HUD_BEACON_LIT, HUD_BEACON_UNLIT, HUD_BLACK_COLOR, HUD_BLUE, HUD_BOARD_FRAME,
    HUD_BOARD_LABEL_PT, HUD_BOARD_PAD, HUD_BOARD_ROW_GAP, HUD_BOARD_VALUE_PT, HUD_BOARD_WIDTH,
    HUD_BONUS_ABOVE, HUD_BONUS_FADE, HUD_BONUS_FRAME, HUD_BONUS_PAD, HUD_BONUS_PT, HUD_BONUS_RISE,
    HUD_BONUS_SECONDS, HUD_CHASE_BEACON, HUD_CHASE_BEACON_RIM, HUD_CHASE_DROP, HUD_CHASE_FRAME,
    HUD_CHASE_LABEL, HUD_CHASE_LEGEND, HUD_CHASE_PAD, HUD_DESIGN_SHORT, HUD_DIM_COLOR,
    HUD_DOUBLE_ASPECT, HUD_DOUBLE_FRAME, HUD_DOUBLE_GAP, HUD_GLOW_MAX, HUD_GLOW_RGB, HUD_GREEN,
    HUD_HINT_ARROW_PT, HUD_HINT_BOTTOM, HUD_HINT_CLEARANCE, HUD_HINT_COLOR, HUD_HINT_GAP,
    HUD_HINT_GROUP_GAP, HUD_HINT_KEY, HUD_HINT_PT, HUD_INK, HUD_KEY_PAD, HUD_KEY_RADIUS,
    HUD_LIFE_ASPECT, HUD_LIFE_HEART, HUD_MARGIN, HUD_PLAQUE_FRAME, HUD_PLAQUE_PAD, HUD_PLAQUE_PT,
    HUD_PROMPT_GAP, HUD_PROMPT_PT, HUD_RAGE_LABEL, HUD_RAGE_LEGEND, HUD_REPLAY_GAP,
    HUD_SCALE_RANGE, HUD_SCORE_FRAME, HUD_SCORE_GAP, HUD_SCORE_LABEL_PT, HUD_SCORE_MIN_DIGITS,
    HUD_SCORE_PAD, HUD_SCORE_PT, HUD_STACK_GAP, HUD_STRIP_PAD, HUD_STRIP_PT, HUD_TITLE_GAP,
    HUD_TRACK_HINT, HUD_TRACK_KEY, HUD_TRACK_LABEL, HUD_TRACK_PROMPT, HUD_TRACK_ROW,
    HUD_TRACK_STRIP, HUD_TRACK_WORDMARK, HUD_WHITE, HUD_WORDMARK, HUD_YELLOW,
};
use crate::cops::Beacon;
use crate::game::{Bonus, CarRunner, GameState};
use crate::signs::{inset, Arrow, SignFrame, SignKit};

/// A tiny fixed-capacity string, so the HUD can format numbers each frame without
/// touching the heap. Writes past `N` bytes are dropped rather than panicking —
/// HUD text is short and cosmetic, and a truncated readout beats a crash.
pub(crate) struct StackStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackStr<N> {
    /// An empty buffer.
    pub(crate) fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    /// The bytes written so far, as a string slice.
    pub(crate) fn as_str(&self) -> &str {
        // SAFETY-equivalent: only whole `&str` chunks are appended in `write_str`,
        // so the buffer is always valid UTF-8 up to `len`.
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> std::fmt::Write for StackStr<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        // Append only if the whole chunk fits, keeping the buffer valid UTF-8.
        let end = self.len + s.len();
        if end <= N {
            self.buf[self.len..end].copy_from_slice(s.as_bytes());
            self.len = end;
        }
        Ok(())
    }
}

/// A number formatted on the stack.
fn number(value: u64) -> StackStr<24> {
    let mut s = StackStr::new();
    let _ = write!(s, "{value}");
    s
}

/// Magic bytes at the head of the committed font binary.
const FONT_MAGIC: &[u8; 4] = b"KFNT";
/// Number of `f32`s per glyph record in the font binary.
const GLYPH_FLOATS: usize = 9;

/// No glow: what everything that is not a reflective sign is drawn with.
const NO_GLOW: [f32; 4] = [0.0; 4];

/// Everything the HUD draws with, loaded once in `init`.
pub(crate) struct HudAssets {
    /// The SDF font atlas.
    pub(crate) font: FontAtlas,
    /// The font atlas's glow twin: white, alpha falling off outside each glyph.
    pub(crate) font_glow: TextureHandle,
    /// The font's cap height, in ems: how far its capitals rise above the
    /// baseline.
    pub(crate) cap: f32,
    /// The sign kit: plates, key caps, arrows and their glow.
    pub(crate) signs: SignKit,
}

impl HudAssets {
    /// Load the font atlas at `font_path`, generate the sign kit, and upload
    /// both through the render seam.
    pub(crate) fn load(renderer: &mut dyn Renderer, font_path: &str) -> Self {
        let (font, font_glow) = load_font(renderer, font_path);
        let cap = cap_height(&font);
        let signs = SignKit::new(renderer);
        Self {
            font,
            font_glow,
            cap,
            signs,
        }
    }
}

/// Load the committed SDF font atlas (baked by the `gen_font` example) and upload
/// its texture, returning the [`FontAtlas`] the HUD lays text out with, and the
/// handle of its glow twin.
///
/// The binary is self-contained — metrics plus a single-channel distance field —
/// so the runtime needs neither a font parser nor an image decoder. The distance
/// channel is expanded to RGBA for upload (the overlay's SDF mode reads `.r`).
/// The glow twin is the same field turned into alpha: zero at the padding's
/// outer edge, rising to full at the glyph's edge, so drawing a glyph's quad
/// with it in the overlay's textured mode gives a soft halo the glyph covers.
///
/// # Panics
/// If the file is missing or malformed: it is a committed asset, so a bad one is a
/// build error, not a runtime condition to recover from.
pub(crate) fn load_font(renderer: &mut dyn Renderer, path: &str) -> (FontAtlas, TextureHandle) {
    let data = std::fs::read(path).unwrap_or_else(|e| panic!("read font atlas {path}: {e}"));
    assert!(
        data.len() >= 28 && &data[..4] == FONT_MAGIC,
        "{path} is not a KFNT font atlas",
    );

    let u32_at =
        |off: usize| u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
    let f32_at = |off: usize| f32::from_bits(u32_at(off));

    let width = u32_at(8);
    let height = u32_at(12);
    let first_char = char::from_u32(u32_at(16)).expect("font atlas has a valid first char");
    let count = u32_at(20) as usize;
    let line_height = f32_at(24);

    let glyphs_off = 28;
    let pixels_off = glyphs_off + count * GLYPH_FLOATS * 4;
    assert!(
        data.len() >= pixels_off + (width * height) as usize,
        "{path} is truncated",
    );

    let mut glyphs = Vec::with_capacity(count);
    for i in 0..count {
        let base = glyphs_off + i * GLYPH_FLOATS * 4;
        let f = |k: usize| f32_at(base + k * 4);
        glyphs.push(Glyph {
            uv: [f(0), f(1), f(2), f(3)],
            size: [f(4), f(5)],
            bearing: [f(6), f(7)],
            advance: f(8),
        });
    }

    // Expand the single-channel distance field to RGBA for the seam's texture
    // upload; the overlay's SDF mode samples the red channel. The glow twin
    // eases in from the padding's edge (0) to the glyph's edge (128).
    let field = &data[pixels_off..pixels_off + (width * height) as usize];
    let mut rgba = Vec::with_capacity(field.len() * 4);
    let mut glow = Vec::with_capacity(field.len() * 4);
    for &d in field {
        rgba.extend_from_slice(&[d, d, d, 255]);
        let t = (f32::from(d) / 128.0).min(1.0);
        glow.extend_from_slice(&[255, 255, 255, (t * t * 255.0).round() as u8]);
    }
    // Distance and alpha are data, not colour: both are sampled as stored.
    let mut upload = |rgba8: &[u8]| {
        renderer.create_texture(&TextureData {
            width,
            height,
            rgba8,
            color_space: ColorSpace::Linear,
        })
    };
    let texture = upload(&rgba);
    let font_glow = upload(&glow);

    let font = FontAtlas {
        texture,
        first_char,
        glyphs,
        line_height,
        // Unknown characters advance like a space but draw nothing.
        fallback: Glyph {
            uv: [0.0; 4],
            size: [0.0, 0.0],
            bearing: [0.0, 0.0],
            advance: 0.25,
        },
    };
    (font, font_glow)
}

/// The font's cap height in ems, measured from the atlas's `H`.
///
/// A glyph's quad is not its ink: the baker pads every cell so the distance field
/// has room to fall off. `H` stands on the baseline, so its quad reaches exactly
/// one padding below it, which measures the padding, and its ink is the quad
/// less a padding at the top and at the bottom.
fn cap_height(font: &FontAtlas) -> f32 {
    let h = font.glyph('H');
    let pad = h.bearing[1] + h.size[1];
    (h.size[1] - 2.0 * pad).max(0.0)
}

/// How much the HUD grows or shrinks for a drawable `points` across (width,
/// height, in points): the square root of its shorter side over the one the
/// HUD was laid out for ([`HUD_DESIGN_SHORT`]), within [`HUD_SCALE_RANGE`]. A
/// phone's is about 0.8, the default window's 1, a full screen's about 1.35.
fn hud_scale(points: [f32; 2]) -> f32 {
    let short = points[0].min(points[1]).max(1.0);
    let [least, most] = HUD_SCALE_RANGE;
    (short / HUD_DESIGN_SHORT).sqrt().clamp(least, most)
}

/// The glow a reflective sign gets at `night` (0 by day, 1 at night): warm
/// white, at a strength that follows the night level.
fn glow_color(night: f32) -> [f32; 4] {
    let [r, g, b] = HUD_GLOW_RGB;
    [r, g, b, HUD_GLOW_MAX * night.clamp(0.0, 1.0)]
}

/// What one frame's layout needs to know about the screen.
#[derive(Debug, Clone, Copy)]
struct Screen {
    /// The safe area, `[x, y, width, height]` in pixels.
    safe: [f32; 4],
    /// Drawable pixels per HUD point: the drawable's pixels per point, times
    /// the HUD's scale for the window's size ([`hud_scale`]) and the device's
    /// tuning (and, for a part, its own tuning and fit).
    ui: f32,
    /// The reflective signs' glow this frame (alpha 0 by day).
    glow: [f32; 4],
    /// The device's tuning ([`HudTuning`]).
    tuning: HudTuning,
}

impl Screen {
    /// `points` in pixels.
    fn pt(&self, points: f32) -> f32 {
        points * self.ui
    }

    /// The same screen, everything drawn on it `by` times the size: a part's
    /// tuning, or its fit to the safe area.
    fn scaled(&self, by: f32) -> Self {
        Self {
            ui: self.ui * by,
            ..*self
        }
    }

    /// The centre of the safe area.
    fn centre(&self) -> [f32; 2] {
        let [x, y, w, h] = self.safe;
        [x + w * 0.5, y + h * 0.5]
    }
}

/// How a line of text is set: its size, letter-spacing, colour and glow.
/// One of the alert signs that stand in the HUD's top-right corner while a
/// car chases the player: the POLICE PURSUIT sign and the ROAD RAGE sign
/// ([`HudAssets::alert_sign`]).
#[derive(Debug, Clone, Copy)]
struct AlertSign {
    /// Its small label...
    label: &'static str,
    /// ...and its large legend.
    legend: &'static str,
    /// Its plaque's colour...
    fill: [f32; 4],
    /// ...and its border's and lettering's.
    ink: [f32; 4],
    /// Whether it has beacons on its top edge, and if so which is lit.
    beacons: Option<Option<Beacon>>,
}

#[derive(Debug, Clone, Copy)]
struct Style {
    /// Em size, in pixels.
    px: f32,
    /// Letter-spacing between glyphs, in ems.
    tracking: f32,
    /// The legend's colour.
    color: [f32; 4],
    /// Its glow, drawn under it ([`NO_GLOW`] for none).
    glow: [f32; 4],
}

impl Style {
    /// Untracked text in `color` that does not glow.
    fn new(px: f32, color: [f32; 4]) -> Self {
        Self {
            px,
            tracking: 0.0,
            color,
            glow: NO_GLOW,
        }
    }

    /// The same, letter-spaced by `tracking` ems.
    fn tracked(self, tracking: f32) -> Self {
        Self { tracking, ..self }
    }

    /// The same, glowing with `glow`.
    fn glowing(self, glow: [f32; 4]) -> Self {
        Self { glow, ..self }
    }
}

impl HudAssets {
    /// Height of the capitals at `px` pixels per em.
    fn cap_px(&self, px: f32) -> f32 {
        self.cap * px
    }

    /// Width of `text` set in `style`: its advances plus the letter-spacing
    /// between its glyphs.
    fn width(&self, text: &str, style: Style) -> f32 {
        let gaps = text.chars().count().saturating_sub(1) as f32;
        self.font.measure(text, style.px) + gaps * style.tracking * style.px
    }

    /// One line of `text` set in `style`, its baseline's left end at `origin`;
    /// under it, its glow, when the style's glow is not [`NO_GLOW`].
    fn text(&self, text: &str, origin: [f32; 2], style: Style, emit: &mut impl FnMut(OverlayQuad)) {
        if style.glow[3] > 0.0 {
            let texture = self.font_glow;
            let glow = Style {
                color: style.glow,
                ..style
            };
            self.glyphs(text, origin, glow, &mut |mut quad: OverlayQuad| {
                quad.fill = OverlayFill::Textured(texture);
                emit(quad);
            });
        }
        self.glyphs(text, origin, style, emit);
    }

    /// [`text`](Self::text), centred on `centre_x`.
    fn centred(
        &self,
        text: &str,
        centre_x: f32,
        baseline: f32,
        style: Style,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let x = centre_x - self.width(text, style) * 0.5;
        self.text(text, [x, baseline], style, emit);
    }

    /// Lay `text` out a glyph at a time so it can be letter-spaced, which
    /// [`FontAtlas::layout`] alone does not do.
    fn glyphs(
        &self,
        text: &str,
        origin: [f32; 2],
        style: Style,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let mut pen = origin[0];
        let mut buf = [0u8; 4];
        for c in text.chars() {
            let one = c.encode_utf8(&mut buf);
            self.font
                .layout(one, [pen, origin[1]], style.px, style.color, &mut *emit);
            pen += (self.font.glyph(c).advance + style.tracking) * style.px;
        }
    }

    /// Height of a "PRESS [SPACE] …" prompt: its key cap's.
    fn prompt_height(&self, screen: &Screen) -> f32 {
        self.cap_px(screen.pt(HUD_PROMPT_PT)) + 2.0 * screen.pt(HUD_KEY_PAD[1])
    }

    /// Width of a "PRESS \[SPACE\] `tail`" prompt.
    fn prompt_width(&self, tail: &str, screen: &Screen) -> f32 {
        let words = Style::new(screen.pt(HUD_PROMPT_PT), HUD_WHITE).tracked(HUD_TRACK_PROMPT);
        let key_legend = words.tracked(HUD_TRACK_KEY);
        let gap = screen.pt(HUD_PROMPT_GAP);
        let key_w = self.width("SPACE", key_legend) + 2.0 * screen.pt(HUD_KEY_PAD[0]);
        self.width("PRESS", words) + gap + key_w + gap + self.width(tail, words)
    }

    /// "PRESS [SPACE] `tail`", centred on `centre_x`, its key cap's top at `top`.
    fn prompt(
        &self,
        tail: &str,
        centre_x: f32,
        top: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let words = Style::new(screen.pt(HUD_PROMPT_PT), HUD_WHITE).tracked(HUD_TRACK_PROMPT);
        let key_legend = words.tracked(HUD_TRACK_KEY);
        let gap = screen.pt(HUD_PROMPT_GAP);
        let [pad_x, pad_y] = HUD_KEY_PAD.map(|p| screen.pt(p));
        let press = self.width("PRESS", words);
        let key_w = self.width("SPACE", key_legend) + 2.0 * pad_x;
        let tail_w = self.width(tail, words);
        let baseline = top + pad_y + self.cap_px(words.px);

        let mut x = centre_x - self.prompt_width(tail, screen) * 0.5;
        debug_assert!(
            (self.prompt_width(tail, screen) - (press + gap + key_w + gap + tail_w)).abs() < 1e-3
        );
        self.text("PRESS", [x, baseline], words, emit);
        x += press + gap;
        let key = [x, top, key_w, self.prompt_height(screen)];
        self.signs
            .outline(key, screen.pt(HUD_KEY_RADIUS), HUD_WHITE, emit);
        self.text("SPACE", [x + pad_x, baseline], key_legend, emit);
        x += key_w + gap;
        self.text(tail, [x, baseline], words, emit);
    }

    /// The title sign's size at `screen`'s scale: width, height.
    fn badge_size(&self, screen: &Screen) -> [f32; 2] {
        let frame = HUD_BADGE_FRAME.scaled(screen.ui);
        let legend = Style::new(screen.pt(HUD_BADGE_PT), HUD_WHITE).tracked(HUD_TRACK_WORDMARK);
        let arrow = screen.pt(HUD_BADGE_ARROW_PT);
        let [pad_left, pad_right, pad_y] = HUD_BADGE_PAD.map(|p| screen.pt(p));
        let edge = frame.edge();
        let word = self.width(HUD_WORDMARK, legend);
        [
            pad_left + word + screen.pt(HUD_BADGE_GAP) + arrow + pad_right + 2.0 * edge,
            self.cap_px(legend.px).max(arrow) + 2.0 * (pad_y + edge),
        ]
    }

    /// The title sign at `screen`'s scale, its top left at `corner`.
    fn badge(&self, corner: [f32; 2], screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let frame = HUD_BADGE_FRAME.scaled(screen.ui);
        let legend = Style::new(screen.pt(HUD_BADGE_PT), HUD_WHITE)
            .tracked(HUD_TRACK_WORDMARK)
            .glowing(screen.glow);
        let arrow = screen.pt(HUD_BADGE_ARROW_PT);
        let pad_left = screen.pt(HUD_BADGE_PAD[0]);
        let cap = self.cap_px(legend.px);
        let word = self.width(HUD_WORDMARK, legend);
        let edge = frame.edge();
        let [badge_w, badge_h] = self.badge_size(screen);
        let badge = [corner[0], corner[1], badge_w, badge_h];
        self.signs
            .plate(badge, frame, HUD_GREEN, HUD_WHITE, screen.glow, emit);
        let mid = corner[1] + badge_h * 0.5;
        let x = badge[0] + edge + pad_left;
        self.text(HUD_WORDMARK, [x, mid + cap * 0.5], legend, emit);
        let arrow_centre = [x + word + screen.pt(HUD_BADGE_GAP) + arrow * 0.5, mid];
        if screen.glow[3] > 0.0 {
            self.signs
                .arrow_glow(arrow_centre, arrow, screen.glow, emit);
        }
        self.signs
            .arrow(arrow_centre, arrow, Arrow::UpRight, HUD_WHITE, emit);
    }

    /// The title screen: the sign and the start prompt, centred together, and
    /// the steering hint at the foot.
    ///
    /// Each is measured at its tuned size, and shrinks, if it must, to fit the
    /// safe area's width on its own (so a sign too wide for a phone does not
    /// take the prompt and the hints down with it); then all of them shrink
    /// together, if they must, to fit its height with room between. The sign
    /// and the prompt are centred on the safe area, or where that would crowd
    /// the hints, in the room above them.
    fn title(&self, screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let title = screen.scaled(screen.tuning.title);
        let hints = screen.scaled(screen.tuning.hints);
        let margin = screen.pt(HUD_MARGIN);
        let [_, top, width, height] = screen.safe;
        let fits = |wide: f32| ((width - 2.0 * margin) / wide).min(1.0);
        let badge = title.scaled(fits(self.badge_size(&title)[0]));
        let prompt = title.scaled(fits(self.prompt_width("TO START", &title)));
        let hints = hints.scaled(fits(self.hint_size(&hints)[0]));
        let tall = self.badge_size(&badge)[1]
            + badge.pt(HUD_TITLE_GAP)
            + self.prompt_height(&prompt)
            + hints.pt(HUD_HINT_CLEARANCE)
            + self.hint_size(&hints)[1]
            + hints.pt(HUD_HINT_BOTTOM);
        let fit = ((height - margin) / tall).min(1.0);
        let (badge, prompt, hints) = (badge.scaled(fit), prompt.scaled(fit), hints.scaled(fit));

        let [badge_w, badge_h] = self.badge_size(&badge);
        let gap = badge.pt(HUD_TITLE_GAP);
        let foot_top = top + height - hints.pt(HUD_HINT_BOTTOM) - self.hint_size(&hints)[1];
        let stack = badge_h + gap + self.prompt_height(&prompt);
        let [cx, cy] = screen.centre();
        let stack_top = (cy - stack * 0.5)
            .min(foot_top - hints.pt(HUD_HINT_CLEARANCE) - stack)
            .max(top);
        self.badge([cx - badge_w * 0.5, stack_top], &badge, emit);
        self.prompt("TO START", cx, stack_top + badge_h + gap, &prompt, emit);
        self.steer_hint(foot_top, &hints, emit);
    }

    /// The controls of [`steer_hint`](Self::steer_hint): each's keys, and what
    /// they do.
    const CONTROLS: [(&'static [Arrow], &'static str); 3] = [
        (&[Arrow::Left, Arrow::Right], "STEER"),
        (&[Arrow::Up], "ACCELERATE"),
        (&[Arrow::Down], "BRAKE"),
    ];

    /// The width of one of [`Self::CONTROLS`] in the steering hint.
    fn control_width(&self, keys: &[Arrow], words: &str, screen: &Screen) -> f32 {
        let label = Style::new(screen.pt(HUD_HINT_PT), HUD_HINT_COLOR).tracked(HUD_TRACK_HINT);
        let step = screen.pt(HUD_HINT_KEY[0]) + screen.pt(HUD_HINT_GAP);
        keys.len() as f32 * step + self.width(words, label)
    }

    /// The steering hint's size at `screen`'s scale: width, height.
    fn hint_size(&self, screen: &Screen) -> [f32; 2] {
        let width = Self::CONTROLS
            .iter()
            .map(|(keys, words)| self.control_width(keys, words, screen))
            .sum::<f32>()
            + screen.pt(HUD_HINT_GROUP_GAP) * (Self::CONTROLS.len() - 1) as f32;
        [width, screen.pt(HUD_HINT_KEY[1])]
    }

    /// "← → STEER  ↑ ACCELERATE  ↓ BRAKE" in the hint colour, its top at `top`,
    /// centred: each control's keys as key caps, then what they do.
    fn steer_hint(&self, top: f32, screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let label = Style::new(screen.pt(HUD_HINT_PT), HUD_HINT_COLOR).tracked(HUD_TRACK_HINT);
        let [key_w, key_h] = HUD_HINT_KEY.map(|p| screen.pt(p));
        let gap = screen.pt(HUD_HINT_GAP);
        let between = screen.pt(HUD_HINT_GROUP_GAP);
        let radius = screen.pt(HUD_KEY_RADIUS);
        let arrow = screen.pt(HUD_HINT_ARROW_PT);
        let [cx, _] = screen.centre();
        let baseline = top + (key_h + self.cap_px(label.px)) * 0.5;

        let mut x = cx - self.hint_size(screen)[0] * 0.5;
        for (keys, words) in &Self::CONTROLS {
            let start = x;
            for &direction in *keys {
                let key = [x, top, key_w, key_h];
                self.signs.outline(key, radius, HUD_HINT_COLOR, emit);
                let centre = [x + key_w * 0.5, top + key_h * 0.5];
                self.signs
                    .arrow(centre, arrow, direction, HUD_HINT_COLOR, emit);
                x += key_w + gap;
            }
            self.text(words, [x, baseline], label, emit);
            x = start + self.control_width(keys, words, screen) + between;
        }
    }

    /// The live score on its plate in the top-left of the safe area; beside
    /// it, the spare life's sign while `life` (the lives held, and how far up
    /// its sign is) has it up; and beside those, the "×2" sign if `doubled`.
    fn score_plate(
        &self,
        score: u64,
        doubled: bool,
        life: (u32, f32),
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let screen = &screen.scaled(screen.tuning.score);
        let frame = HUD_SCORE_FRAME.scaled(screen.ui);
        let label = Style::new(screen.pt(HUD_SCORE_LABEL_PT), HUD_WHITE)
            .tracked(HUD_TRACK_LABEL)
            .glowing(screen.glow);
        let value = Style::new(screen.pt(HUD_SCORE_PT), HUD_WHITE).glowing(screen.glow);
        let [pad_x, pad_y] = HUD_SCORE_PAD.map(|p| screen.pt(p));
        let gap = screen.pt(HUD_SCORE_GAP);
        let digits = number(score);
        let content_w = self
            .width(digits.as_str(), value)
            .max(self.width(HUD_SCORE_MIN_DIGITS, value))
            .max(self.width("SCORE", label));
        let (label_cap, value_cap) = (self.cap_px(label.px), self.cap_px(value.px));
        let edge = frame.edge();
        let margin = screen.pt(HUD_MARGIN);
        let plate = [
            screen.safe[0] + margin,
            screen.safe[1] + margin,
            content_w + 2.0 * (pad_x + edge),
            label_cap + gap + value_cap + 2.0 * (pad_y + edge),
        ];
        self.signs
            .plate(plate, frame, HUD_GREEN, HUD_WHITE, screen.glow, emit);

        let x = plate[0] + edge + pad_x;
        let label_baseline = plate[1] + edge + pad_y + label_cap;
        self.text("SCORE", [x, label_baseline], label, emit);
        self.text(
            digits.as_str(),
            [x, label_baseline + gap + value_cap],
            value,
            emit,
        );
        let mut right = plate[0] + plate[2];
        let (lives, shown) = life;
        if shown > 0.0 {
            right = self.life_sign(plate, right, lives, shown, screen, emit);
        }
        if doubled {
            self.double_sign(plate, right, screen, emit);
        }
    }

    /// The spare life's sign, `shown` of the way up (`0` gone, `1` there),
    /// beside the score `plate` a gap past `after`: a blue motorist-services
    /// sign as tall as the plate, a white border and a white heart, and
    /// holding more than one life, how many beside the heart. Returns its
    /// right edge.
    fn life_sign(
        &self,
        plate: [f32; 4],
        after: f32,
        lives: u32,
        shown: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) -> f32 {
        let shown = shown.clamp(0.0, 1.0);
        let fade = |mut color: [f32; 4]| {
            color[3] *= shown;
            color
        };
        let frame = HUD_DOUBLE_FRAME.scaled(screen.ui);
        let height = plate[3];
        let heart = height * HUD_LIFE_HEART;
        let digit = Style::new(screen.pt(HUD_SCORE_PT), fade(HUD_WHITE));
        let count = (lives > 1).then(|| number(u64::from(lives)));
        let between = heart * 0.2;
        let extra = count
            .as_ref()
            .map_or(0.0, |n| between + self.width(n.as_str(), digit));
        let rect = [
            after + screen.pt(HUD_DOUBLE_GAP),
            plate[1],
            height * HUD_LIFE_ASPECT + extra,
            height,
        ];
        let mut glow = screen.glow;
        glow[3] *= shown;
        self.signs
            .plate(rect, frame, fade(HUD_BLUE), fade(HUD_WHITE), glow, emit);
        let left = rect[0] + (rect[2] - heart - extra) * 0.5;
        let middle = rect[1] + rect[3] * 0.5;
        self.signs
            .heart([left + heart * 0.5, middle], heart, fade(HUD_WHITE), emit);
        if let Some(n) = count {
            let cap = self.cap_px(digit.px);
            self.text(
                n.as_str(),
                [left + heart + between, middle + cap * 0.5],
                digit,
                emit,
            );
        }
        rect[0] + rect[2]
    }

    /// The "×2" sign while the score counts double, beside the score `plate`
    /// a gap past `after`: a white regulatory sign as tall as the plate, a
    /// black border and a black "×2" the size of the score's digits.
    fn double_sign(
        &self,
        plate: [f32; 4],
        after: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let frame = HUD_DOUBLE_FRAME.scaled(screen.ui);
        let height = plate[3];
        let rect = [
            after + screen.pt(HUD_DOUBLE_GAP),
            plate[1],
            height * HUD_DOUBLE_ASPECT,
            height,
        ];
        self.signs
            .plate(rect, frame, HUD_WHITE, HUD_INK, screen.glow, emit);
        let digit = Style::new(screen.pt(HUD_SCORE_PT), HUD_INK);
        let cap = self.cap_px(digit.px);
        let times = cap * 0.72;
        let between = cap * 0.1;
        let total = times + between + self.width("2", digit);
        let left = rect[0] + (rect[2] - total) * 0.5;
        let middle = rect[1] + rect[3] * 0.5;
        self.signs
            .times([left + times * 0.5, middle], times, HUD_INK, emit);
        self.text(
            "2",
            [left + times + between, middle + cap * 0.5],
            digit,
            emit,
        );
    }

    /// An alert sign, `shown` of the way up (`0` gone, `1` there), in the
    /// top-right corner of the safe area: an alert plaque as tall as the score
    /// plate opposite it, its small label over its large legend, and on its
    /// top edge, if it has them, two beacons, red and blue, the lit one
    /// glowing. As it comes up it drops into place and fades in.
    fn alert_sign(
        &self,
        shown: f32,
        sign: AlertSign,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let shown = shown.clamp(0.0, 1.0);
        let fade = |mut color: [f32; 4]| {
            color[3] *= shown;
            color
        };
        let screen = &screen.scaled(screen.tuning.score);
        let frame = HUD_CHASE_FRAME.scaled(screen.ui);
        let label =
            Style::new(screen.pt(HUD_SCORE_LABEL_PT), fade(sign.ink)).tracked(HUD_TRACK_LABEL);
        let legend = Style::new(screen.pt(HUD_SCORE_PT), fade(sign.ink));
        let pad_x = screen.pt(HUD_CHASE_PAD);
        let gap = screen.pt(HUD_SCORE_GAP);
        let (label_cap, legend_cap) = (self.cap_px(label.px), self.cap_px(legend.px));
        // As tall as the score plate: its lettering and its padding.
        let score_edge = HUD_SCORE_FRAME.scaled(screen.ui).edge();
        let height =
            label_cap + gap + legend_cap + 2.0 * (screen.pt(HUD_SCORE_PAD[1]) + score_edge);
        let (label_w, legend_w) = (
            self.width(sign.label, label),
            self.width(sign.legend, legend),
        );
        let width = label_w.max(legend_w) + 2.0 * (pad_x + frame.edge());
        let margin = screen.pt(HUD_MARGIN);
        let ease = shown * shown * (3.0 - 2.0 * shown);
        let drop = (1.0 - ease) * screen.pt(HUD_CHASE_DROP);
        let plate = [
            screen.safe[0] + screen.safe[2] - margin - width,
            screen.safe[1] + margin - drop,
            width,
            height,
        ];
        self.signs
            .plate(plate, frame, fade(sign.fill), fade(sign.ink), NO_GLOW, emit);
        // The lettering, centred in the plaque: the label over the legend.
        let middle = plate[0] + plate[2] * 0.5;
        let top = plate[1] + (plate[3] - label_cap - gap - legend_cap) * 0.5;
        self.text(
            sign.label,
            [middle - label_w * 0.5, top + label_cap],
            label,
            emit,
        );
        self.text(
            sign.legend,
            [middle - legend_w * 0.5, top + label_cap + gap + legend_cap],
            legend,
            emit,
        );
        let Some(lit) = sign.beacons else {
            return;
        };
        // The beacons, on the plaque's top edge over its left and right
        // quarters.
        let size = screen.pt(HUD_CHASE_BEACON);
        let rim = SignFrame {
            radius: size * 0.5,
            inset: 0.0,
            stroke: screen.pt(HUD_CHASE_BEACON_RIM),
        };
        let beacons = [(Beacon::Red, 0.25), (Beacon::Blue, 0.75)];
        for (i, (beacon, along)) in beacons.into_iter().enumerate() {
            let on = lit == Some(beacon);
            let lens = if on {
                HUD_BEACON_LIT[i]
            } else {
                HUD_BEACON_UNLIT[i]
            };
            let glow = if on {
                [lens[0], lens[1], lens[2], HUD_BEACON_GLOW * shown]
            } else {
                NO_GLOW
            };
            let centre = [plate[0] + plate[2] * along, plate[1]];
            let rect = [centre[0] - size * 0.5, centre[1] - size * 0.5, size, size];
            self.signs
                .plate(rect, rim, fade(lens), fade(HUD_INK), glow, emit);
        }
    }

    /// A near-miss bonus's sign: a white informational sign with rounded
    /// corners reading "+points" in black, centred over `anchor` and risen
    /// `rise` pixels from it, drawn at `alpha`.
    fn bonus_sign(
        &self,
        points: u32,
        anchor: [f32; 2],
        rise: f32,
        alpha: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fade = |mut color: [f32; 4]| {
            color[3] *= alpha;
            color
        };
        let mut legend = StackStr::<24>::new();
        let _ = write!(legend, "+{points}");
        let frame = HUD_BONUS_FRAME.scaled(screen.ui);
        let style = Style::new(screen.pt(HUD_BONUS_PT), fade(HUD_INK));
        let [pad_x, pad_y] = HUD_BONUS_PAD.map(|p| screen.pt(p));
        let edge = frame.edge();
        let cap = self.cap_px(style.px);
        let width = self.width(legend.as_str(), style) + 2.0 * (pad_x + edge);
        let height = cap + 2.0 * (pad_y + edge);
        let rect = [
            anchor[0] - width * 0.5,
            anchor[1] - rise - height,
            width,
            height,
        ];
        let mut glow = screen.glow;
        glow[3] *= alpha;
        self.signs
            .plate(rect, frame, fade(HUD_WHITE), fade(HUD_INK), glow, emit);
        let baseline = rect[1] + edge + pad_y + cap;
        self.text(
            legend.as_str(),
            [rect[0] + edge + pad_x, baseline],
            style,
            emit,
        );
    }

    /// A spare life picked up from an ambulance: the spare life's sign, a blue
    /// sign with a white heart, as big as a bonus's sign, centred over
    /// `anchor` and risen `rise` pixels from it, drawn at `alpha`, as a bonus
    /// rises and fades.
    fn life_bonus_sign(
        &self,
        anchor: [f32; 2],
        rise: f32,
        alpha: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let fade = |mut color: [f32; 4]| {
            color[3] *= alpha;
            color
        };
        let frame = HUD_BONUS_FRAME.scaled(screen.ui);
        let style = Style::new(screen.pt(HUD_BONUS_PT), HUD_WHITE);
        let [_, pad_y] = HUD_BONUS_PAD.map(|p| screen.pt(p));
        let height = self.cap_px(style.px) + 2.0 * (pad_y + frame.edge());
        let rect = [
            anchor[0] - height * 0.5,
            anchor[1] - rise - height,
            height,
            height,
        ];
        let mut glow = screen.glow;
        glow[3] *= alpha;
        self.signs
            .plate(rect, frame, fade(HUD_BLUE), fade(HUD_WHITE), glow, emit);
        let heart = height * HUD_LIFE_HEART;
        self.signs.heart(
            [rect[0] + height * 0.5, rect[1] + height * 0.5],
            heart,
            fade(HUD_WHITE),
            emit,
        );
    }

    /// The game-over screen: the plaque, the board (with the NEW BEST strip when
    /// `new_best`) and the replay prompt, centred together: at their tuned
    /// size, or smaller, if they must be, to fit the safe area.
    fn game_over(
        &self,
        score: u64,
        best: u64,
        new_best: bool,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let tuned = screen.scaled(screen.tuning.board);
        let margin = screen.pt(HUD_MARGIN);
        let [_, _, safe_w, safe_h] = screen.safe;
        let fits = |wide: f32| ((safe_w - 2.0 * margin) / wide).min(1.0);
        let board = tuned.scaled(fits(tuned.pt(HUD_BOARD_WIDTH)));
        let prompt = tuned.scaled(fits(self.prompt_width("TO REPLAY", &tuned)));
        let tall = self.board_height(new_best, &board)
            + board.pt(HUD_REPLAY_GAP)
            + self.prompt_height(&prompt);
        let fit = ((safe_h - 2.0 * margin) / tall).min(1.0);
        self.game_over_board(
            score,
            best,
            new_best,
            &board.scaled(fit),
            &prompt.scaled(fit),
            emit,
        );
    }

    /// The height of the game-over plaque and the board under it (with the
    /// NEW BEST strip when `new_best`) at `screen`'s scale.
    fn board_height(&self, new_best: bool, screen: &Screen) -> f32 {
        let plaque_frame = HUD_PLAQUE_FRAME.scaled(screen.ui);
        let plaque_cap = self.cap_px(screen.pt(HUD_PLAQUE_PT));
        let plaque_h = plaque_cap + 2.0 * (screen.pt(HUD_PLAQUE_PAD) + plaque_frame.edge());
        let board_frame = HUD_BOARD_FRAME.scaled(screen.ui);
        let [_, pad_top, pad_bottom] = HUD_BOARD_PAD.map(|p| screen.pt(p));
        let value_cap = self.cap_px(screen.pt(HUD_BOARD_VALUE_PT));
        let rows_h = pad_top + value_cap + screen.pt(HUD_BOARD_ROW_GAP) + value_cap + pad_bottom;
        let strip_h = if new_best {
            self.cap_px(screen.pt(HUD_STRIP_PT)) + 2.0 * screen.pt(HUD_STRIP_PAD)
        } else {
            0.0
        };
        let board_h = rows_h + strip_h + 2.0 * board_frame.edge();
        plaque_h + screen.pt(HUD_STACK_GAP) + board_h
    }

    /// The game-over screen, centred on the safe area: the plaque and the
    /// board at `screen`'s scale, the replay prompt at `prompt`'s.
    fn game_over_board(
        &self,
        score: u64,
        best: u64,
        new_best: bool,
        screen: &Screen,
        prompt: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let width = screen.pt(HUD_BOARD_WIDTH);

        let plaque_frame = HUD_PLAQUE_FRAME.scaled(screen.ui);
        let plaque_legend = Style::new(screen.pt(HUD_PLAQUE_PT), HUD_INK);
        let plaque_cap = self.cap_px(plaque_legend.px);
        let plaque_h = plaque_cap + 2.0 * (screen.pt(HUD_PLAQUE_PAD) + plaque_frame.edge());

        let board_frame = HUD_BOARD_FRAME.scaled(screen.ui);
        let [pad_x, pad_top, pad_bottom] = HUD_BOARD_PAD.map(|p| screen.pt(p));
        let label = Style::new(screen.pt(HUD_BOARD_LABEL_PT), HUD_WHITE)
            .tracked(HUD_TRACK_ROW)
            .glowing(screen.glow);
        let value = Style::new(screen.pt(HUD_BOARD_VALUE_PT), HUD_WHITE).glowing(screen.glow);
        let value_cap = self.cap_px(value.px);
        let row_gap = screen.pt(HUD_BOARD_ROW_GAP);
        let rows_h = pad_top + value_cap + row_gap + value_cap + pad_bottom;
        let strip_legend = Style::new(screen.pt(HUD_STRIP_PT), HUD_INK).tracked(HUD_TRACK_STRIP);
        let strip_cap = self.cap_px(strip_legend.px);
        let strip_h = if new_best {
            strip_cap + 2.0 * screen.pt(HUD_STRIP_PAD)
        } else {
            0.0
        };
        let board_h = rows_h + strip_h + 2.0 * board_frame.edge();

        let (stack_gap, replay_gap) = (screen.pt(HUD_STACK_GAP), screen.pt(HUD_REPLAY_GAP));
        let block_h = self.board_height(new_best, screen) + replay_gap + self.prompt_height(prompt);
        let [cx, cy] = screen.centre();
        let left = cx - width * 0.5;
        let mut top = cy - block_h * 0.5;

        // The warning plaque: black on yellow, never glowing.
        let plaque = [left, top, width, plaque_h];
        self.signs
            .plate(plaque, plaque_frame, HUD_YELLOW, HUD_INK, NO_GLOW, emit);
        let baseline = top + (plaque_h + plaque_cap) * 0.5;
        self.centred("GAME OVER", cx, baseline, plaque_legend, emit);
        top += plaque_h + stack_gap;

        // The board: one row each for the score and the best, label on the left
        // and number on the right, on a shared baseline.
        let board = [left, top, width, board_h];
        self.signs
            .plate(board, board_frame, HUD_GREEN, HUD_WHITE, screen.glow, emit);
        let inner = inset(board, board_frame.edge());
        let mut baseline = inner[1] + pad_top + value_cap;
        for (name, amount) in [("SCORE", score), ("BEST", best)] {
            self.text(name, [inner[0] + pad_x, baseline], label, emit);
            let digits = number(amount);
            let x = inner[0] + inner[2] - pad_x - self.width(digits.as_str(), value);
            self.text(digits.as_str(), [x, baseline], value, emit);
            baseline += row_gap + value_cap;
        }
        if new_best {
            // The strip hangs from the rows, square along its top and rounded
            // only at the foot, where it follows the border's inside corners.
            let strip = [inner[0], inner[1] + rows_h, inner[2], strip_h];
            let radius = (board_frame.radius - board_frame.edge()).max(0.0);
            self.signs.rounded_rect(strip, radius, HUD_YELLOW, emit);
            let squared = [strip[0], strip[1], strip[2], radius.min(strip_h * 0.5)];
            self.signs.fill(squared, HUD_YELLOW, emit);
            let baseline = strip[1] + (strip_h + strip_cap) * 0.5;
            self.centred("NEW BEST", cx, baseline, strip_legend, emit);
        }
        top += board_h + replay_gap;

        self.prompt("TO REPLAY", cx, top, prompt, emit);
    }
}

/// How far a near-miss `bonus`'s sign has risen, in points, and how opaque it
/// is: rising steadily over [`HUD_BONUS_SECONDS`] by [`HUD_BONUS_RISE`],
/// easing out, and fading over the last [`HUD_BONUS_FADE`] of it.
fn bonus_motion(bonus: &Bonus) -> (f32, f32) {
    let t = (bonus.age / HUD_BONUS_SECONDS).clamp(0.0, 1.0);
    let rise = HUD_BONUS_RISE * (1.0 - (1.0 - t) * (1.0 - t));
    let alpha = ((1.0 - t) / HUD_BONUS_FADE).min(1.0);
    (rise, alpha)
}

impl CarRunner {
    /// Draw this frame's HUD through the engine's overlay seam.
    ///
    /// A full-screen wash first (black on the title, the retiring fade as a run
    /// starts, a dim on game over), then the state's signs: the title badge and
    /// prompts on [`GameState::Ready`], the score plate while
    /// [`GameState::Playing`] and while the crash plays out
    /// ([`GameState::Crashing`]), and the game-over plaque, board and replay prompt
    /// on [`GameState::GameOver`]. While driving, the "×2" sign beside the score
    /// while it counts double, and each near-miss bonus's sign rising over the
    /// car, placed through the frame's `view_projection`. Called from the
    /// render pass with the frame already open.
    pub(crate) fn draw_hud(&self, renderer: &mut dyn Renderer, view_projection: Mat4) {
        let Some(hud) = self.hud.as_ref() else {
            return;
        };

        let (surface_w, surface_h) = renderer.surface_size();
        let (screen_w, screen_h) = (surface_w as f32, surface_h as f32);
        let [inset_top, inset_right, inset_bottom, inset_left] = renderer.safe_area_insets();
        // Sized for the window (its points, whatever the render scale) and
        // tuned for the device, if it is one.
        let pixels_per_point = renderer.surface_scale().max(f32::EPSILON);
        let tuning = HudTuning::for_device(self.device);
        let scale = hud_scale([screen_w / pixels_per_point, screen_h / pixels_per_point]);
        let screen = Screen {
            safe: [
                inset_left,
                inset_top,
                screen_w - inset_left - inset_right,
                screen_h - inset_top - inset_bottom,
            ],
            ui: pixels_per_point * scale * tuning.scale,
            glow: glow_color(self.day.look().night),
            tuning,
        };
        let mut emit = |quad: OverlayQuad| renderer.draw_overlay_quad(&quad);

        // The camera's cracked lens, braked too long: first of all, over the
        // scene and under everything else, its core where the car is.
        if let (Some(seconds), Some(texture)) = (self.cracked(), self.crack_texture) {
            let car = self.player_position() + Vec3::Y * 0.6;
            let clip = view_projection * car.extend(1.0);
            let core = if clip.w > 0.0 {
                let ndc = clip.truncate() / clip.w;
                [
                    (ndc.x + 1.0) * 0.5 * screen_w,
                    (1.0 - ndc.y) * 0.5 * screen_h,
                ]
            } else {
                screen.centre()
            };
            for quad in crate::crack::crack_quads(texture, core, [screen_w, screen_h], seconds) {
                emit(quad);
            }
        }

        // Background wash, drawn FIRST so everything else composites over it
        // (overlay quads blend in record order):
        //   Ready    — opaque black, so the title screen hides the scene entirely.
        //   Playing  — the opening fade retiring that black over HUD_FADE_SECONDS.
        //   GameOver — a partial dim that keeps the crashed scene readable behind.
        let wash = match self.state {
            GameState::Ready => Some(HUD_BLACK_COLOR),
            GameState::Playing | GameState::Crashing => {
                let alpha = self.fade_alpha();
                (alpha > 0.0).then(|| {
                    let mut c = HUD_BLACK_COLOR;
                    c[3] = alpha;
                    c
                })
            }
            GameState::GameOver => Some(HUD_DIM_COLOR),
        };
        if let Some(color) = wash {
            emit(OverlayQuad::solid([0.0, 0.0, screen_w, screen_h], color));
        }

        match self.state {
            GameState::Ready => hud.title(&screen, &mut emit),
            GameState::Playing | GameState::Crashing => {
                hud.score_plate(
                    self.score(),
                    self.doubled,
                    (self.lives, self.life_sign),
                    &screen,
                    &mut emit,
                );
                // Cops on the player's tail: the POLICE PURSUIT sign, its
                // beacons flashing as the chasing cop's roof bar does.
                if self.chase_sign > 0.0 {
                    let lit = self.pursuit.map(|chase| crate::cops::flash(chase.time).0);
                    let sign = AlertSign {
                        label: HUD_CHASE_LABEL,
                        legend: HUD_CHASE_LEGEND,
                        fill: HUD_YELLOW,
                        ink: HUD_INK,
                        beacons: Some(lit),
                    };
                    hud.alert_sign(self.chase_sign, sign, &screen, &mut emit);
                }
                // The rival on its tail: the ROAD RAGE sign, the same plaque
                // turned inside out.
                if self.rage_sign > 0.0 {
                    let sign = AlertSign {
                        label: HUD_RAGE_LABEL,
                        legend: HUD_RAGE_LEGEND,
                        fill: HUD_INK,
                        ink: HUD_YELLOW,
                        beacons: None,
                    };
                    hud.alert_sign(self.rage_sign, sign, &screen, &mut emit);
                }
                // Over the car, where it is on the screen.
                let over = self.player_position() + Vec3::Y * HUD_BONUS_ABOVE;
                let clip = view_projection * over.extend(1.0);
                if clip.w > 0.0 {
                    let ndc = clip.truncate() / clip.w;
                    let anchor = [
                        (ndc.x + 1.0) * 0.5 * screen_w,
                        (1.0 - ndc.y) * 0.5 * screen_h,
                    ];
                    for bonus in &self.bonuses {
                        let (rise, alpha) = bonus_motion(bonus);
                        let screen = screen.scaled(screen.tuning.score);
                        if bonus.life {
                            hud.life_bonus_sign(anchor, screen.pt(rise), alpha, &screen, &mut emit);
                        } else {
                            hud.bonus_sign(
                                bonus.points,
                                anchor,
                                screen.pt(rise),
                                alpha,
                                &screen,
                                &mut emit,
                            );
                        }
                    }
                }
            }
            GameState::GameOver => hud.game_over(
                self.score(),
                self.best_score(),
                self.new_best,
                &screen,
                &mut emit,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use stickshift_core::headless::Headless;
    use stickshift_core::input::Key;
    use stickshift_render_api::RenderDevice as _;

    use crate::config::HUD_FADE_SECONDS;
    use crate::daytime::{Phase, TimeOfDay};

    #[test]
    fn stack_str_formats_without_allocating() {
        let mut s = StackStr::<32>::new();
        let _ = write!(s, "SCORE {}", 1234);
        assert_eq!(s.as_str(), "SCORE 1234");
    }

    #[test]
    fn stack_str_drops_overflow_instead_of_panicking() {
        // Capacity 8: the first write fits, the second does not and is dropped.
        let mut s = StackStr::<8>::new();
        let _ = write!(s, "12345678");
        let _ = write!(s, "overflow");
        assert_eq!(s.as_str(), "12345678", "the overflowing chunk is dropped");
    }

    #[test]
    fn the_glow_follows_the_night_level() {
        assert_eq!(glow_color(0.0)[3], 0.0, "no glow by day");
        assert_eq!(glow_color(1.0)[3], HUD_GLOW_MAX, "full glow at night");
        assert!((glow_color(0.5)[3] - HUD_GLOW_MAX * 0.5).abs() < 1e-6);
    }

    // -----------------------------------------------------------------------
    // Headless HUD assertions
    //
    // These drive the *real* demo through `stickshift_core::headless::Headless` and read
    // back what `draw_hud` recorded on the `NullRenderer`'s overlay stream — no GPU,
    // no window, fixed timestep, seeded PRNG, so every run is identical.
    //
    // `NullRenderer` accumulates overlay quads across every frame and never resets
    // them, so a single frame's HUD is the *tail* it appended. Every observation
    // therefore snapshots the count, drives exactly one frame, and takes what is
    // new (`hud_frame`) — the assertions are about per-frame structure, not a
    // running total.
    // -----------------------------------------------------------------------

    /// Drive exactly one frame and return the overlay quads *that frame* recorded,
    /// in record order.
    fn hud_frame(game: &mut CarRunner, h: &mut Headless) -> Vec<OverlayQuad> {
        let before = h.renderer().overlay_quad_count();
        h.run(game, 1);
        h.renderer().overlay_quads()[before..].to_vec()
    }

    /// Boot `game` headlessly and leave it on its title screen.
    ///
    /// Zero frames still runs [`stickshift_core::Game::init`] (which loads the HUD's
    /// assets), so nothing has been rendered yet and the first `hud_frame` after
    /// this is genuinely the demo's first HUD frame.
    fn boot(mut game: CarRunner) -> (CarRunner, Headless) {
        let mut h = Headless::new();
        h.run(&mut game, 0);
        assert_eq!(
            game.state,
            GameState::Ready,
            "the demo opens on its title screen",
        );
        (game, h)
    }

    /// Boot a new game (the day cycling from the afternoon) on its title screen.
    fn booted() -> (CarRunner, Headless) {
        boot(CarRunner::new())
    }

    /// Tap the start key, leaving the demo in [`GameState::Playing`] — mirroring
    /// `game.rs`'s `started()` helper, and what a player does.
    fn start((mut game, mut h): (CarRunner, Headless)) -> (CarRunner, Headless) {
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(
            game.state,
            GameState::Playing,
            "the start key begins the run",
        );
        (game, h)
    }

    /// Boot and start a new game.
    fn started() -> (CarRunner, Headless) {
        start(booted())
    }

    /// The loaded HUD assets, or a loud failure.
    ///
    /// `draw_hud` returns early when they are missing, so every assertion below
    /// would "pass" by observing nothing. Failing here instead keeps that
    /// impossible.
    fn hud_of(game: &CarRunner) -> &HudAssets {
        game.hud
            .as_ref()
            .expect("init loads the HUD's assets; without them draw_hud is a no-op")
    }

    /// How many quads laying `text` out emits: one per glyph with a non-empty quad.
    ///
    /// Mirrors [`FontAtlas::layout`]'s own skip rule (whitespace and zero-area
    /// glyphs emit nothing), so the expected counts below are *derived from the
    /// atlas* rather than hardcoded — they stay correct if the font is re-baked.
    fn visible_glyphs(font: &FontAtlas, text: &str) -> usize {
        text.chars()
            .filter(|&c| {
                let g = font.glyph(c);
                g.size[0] > 0.0 && g.size[1] > 0.0
            })
            .count()
    }

    /// The glyph count of all of `lines` together.
    fn glyphs_in(game: &CarRunner, lines: &[&str]) -> usize {
        let font = &hud_of(game).font;
        lines.iter().map(|line| visible_glyphs(font, line)).sum()
    }

    /// The frame's text: quads sampling the font atlas.
    fn text_quads<'q>(game: &CarRunner, quads: &'q [OverlayQuad]) -> Vec<&'q OverlayQuad> {
        let font = OverlayFill::Sdf(hud_of(game).font.texture);
        quads.iter().filter(|q| q.fill == font).collect()
    }

    /// The frame's sign shapes in `color`: quads sampling the sign kit's field.
    fn sign_quads<'q>(
        game: &CarRunner,
        quads: &'q [OverlayQuad],
        color: [f32; 4],
    ) -> Vec<&'q OverlayQuad> {
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        quads
            .iter()
            .filter(|q| q.fill == field && q.color == color)
            .collect()
    }

    /// The frame's glow: quads drawn in the overlay's plain textured mode.
    fn glow_quads(quads: &[OverlayQuad]) -> Vec<&OverlayQuad> {
        quads
            .iter()
            .filter(|q| matches!(q.fill, OverlayFill::Textured(_)))
            .collect()
    }

    /// Assert the frame's **first** recorded quad is the full-screen wash, and
    /// return its color.
    ///
    /// Record order *is* composite order for the overlay (it blends source-over in
    /// the order recorded), so the wash must come first or it paints over the signs
    /// instead of behind them. Nothing about a single quad reveals that, and a
    /// reordering of `draw_hud` would break it silently — hence an explicit check
    /// in every state that draws a wash.
    fn assert_wash_first(quads: &[OverlayQuad], surface: (u32, u32), state: &str) -> [f32; 4] {
        assert!(!quads.is_empty(), "{state} records a background wash quad",);
        let wash = quads[0];
        assert_eq!(
            wash.fill,
            OverlayFill::Solid,
            "{state}: the wash is an untextured quad",
        );
        assert_eq!(
            wash.rect,
            [0.0, 0.0, surface.0 as f32, surface.1 as f32],
            "{state}: the wash covers the whole drawable",
        );
        assert!(
            quads[1..].iter().all(|q| q.fill != OverlayFill::Solid),
            "{state}: only the leading quad is the wash; every sign is drawn from an atlas",
        );
        wash.color
    }

    /// Assert every quad lands inside the drawable.
    ///
    /// The HUD derives its layout from `surface_size` shrunk by the safe-area
    /// insets, so a sign error there — or a sign that outgrows the screen — pushes
    /// it off the edge where a unit test of the layout helpers would never see it.
    fn assert_within_surface(quads: &[OverlayQuad], surface: (u32, u32), state: &str) {
        let (w, h) = (surface.0 as f32, surface.1 as f32);
        for (i, q) in quads.iter().enumerate() {
            let [x, y, qw, qh] = q.rect;
            assert!(
                qw > 0.0 && qh > 0.0,
                "{state}: quad {i} has an empty rect {:?}",
                q.rect,
            );
            assert!(
                x >= 0.0 && y >= 0.0 && x + qw <= w && y + qh <= h,
                "{state}: quad {i} at {:?} falls outside the {w}x{h} drawable",
                q.rect,
            );
        }
    }

    /// Whether `quad` sits in the top-left corner the score plate is drawn in
    /// (the left half of the screen, its top quarter).
    ///
    /// The bound is a *region*, not exact layout math: glyph quads carry the
    /// atlas's padding and sign quads reach past their shapes for the distance
    /// field's falloff, so neither is the ink. The region still distinguishes
    /// what matters: a score drawn centred, or a banner glyph, lands nowhere near
    /// here.
    fn in_score_corner(quad: &OverlayQuad, surface: (u32, u32)) -> bool {
        let [x, y, _, h] = quad.rect;
        x >= 0.0 && x < surface.0 as f32 * 0.5 && y >= 0.0 && y + h <= surface.1 as f32 * 0.25
    }

    /// The box around `quads`: `[left, top, right, bottom]`.
    fn bounds<'q>(quads: impl IntoIterator<Item = &'q OverlayQuad>) -> [f32; 4] {
        quads.into_iter().fold(
            [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            |[l, t, r, b], q| {
                let [x, y, w, h] = q.rect;
                [l.min(x), t.min(y), r.max(x + w), b.max(y + h)]
            },
        )
    }

    #[test]
    fn the_hud_assets_load_against_the_headless_renderer() {
        // `draw_hud` bails out when `hud` is `None`, so if the committed atlas did
        // not load headlessly every HUD test here would pass by drawing nothing.
        // `init` loads it unconditionally through the seam's `create_texture`, which
        // `NullRenderer` implements, so it *does* load — pinned here so the rest of
        // this module can never degrade into vacuous assertions unnoticed.
        let (mut game, mut h) = booted();
        {
            let hud = hud_of(&game);
            assert!(
                !hud.font.glyphs.is_empty(),
                "the atlas carries glyph metrics"
            );
            assert!(hud.font.line_height > 0.0, "the atlas carries line metrics");
            assert!(
                hud.cap > 0.5 && hud.cap < 0.9,
                "the cap height measured from the atlas is a plausible {} em",
                hud.cap,
            );
            assert!(
                visible_glyphs(&hud.font, "SCORE 0") > 0,
                "the atlas can actually draw the score readout",
            );
            // And every texture really went across the seam, so the quads the HUD
            // records name textures the backend handed out.
            let created = h.renderer().created_textures();
            for (texture, what) in [
                (hud.font.texture, "font atlas"),
                (hud.font_glow, "font glow"),
                (hud.signs.field, "sign field atlas"),
                (hud.signs.glow, "sign glow atlas"),
            ] {
                assert!(
                    created.contains(&texture),
                    "the {what} was uploaded through the render seam",
                );
            }
        }

        let quads = hud_frame(&mut game, &mut h);
        assert!(
            quads.len() > 1,
            "the title screen records a wash plus its signs, not nothing",
        );
    }

    #[test]
    fn the_digits_are_tabular() {
        // The score plate holds its width as the score counts up only if every
        // digit advances the same distance: `gen_font` bakes them that way.
        let (game, _h) = booted();
        let font = &hud_of(&game).font;
        let zero = font.glyph('0').advance;
        for c in '1'..='9' {
            assert_eq!(font.glyph(c).advance, zero, "{c} advances like 0");
        }
    }

    #[test]
    fn hud_keeps_its_on_screen_size_at_every_render_scale() {
        // At 2 drawable pixels per point (100% on Retina) the drawable is
        // twice as large and every glyph and shape must be too, so the title
        // covers the same fraction of the window as at 1 pixel per point.
        let sizes = |scale: f32| -> Vec<[f32; 2]> {
            let (mut game, mut h) = booted();
            let (w, ht) = h.renderer().surface_size();
            h.renderer_mut().resize_surface(
                (w as f32 * scale) as u32,
                (ht as f32 * scale) as u32,
                scale,
            );
            hud_frame(&mut game, &mut h)
                .iter()
                .filter(|q| q.fill != OverlayFill::Solid)
                .map(|q| [q.rect[2], q.rect[3]])
                .collect()
        };
        let one = sizes(1.0);
        let two = sizes(2.0);
        assert!(!one.is_empty());
        assert_eq!(one.len(), two.len(), "the same glyphs and shapes are drawn");
        for (a, b) in one.iter().zip(&two) {
            for axis in 0..2 {
                assert!(
                    (b[axis] - 2.0 * a[axis]).abs() <= 1e-4 * b[axis].max(1.0),
                    "a {a:?}px quad became {b:?}px",
                );
            }
        }
    }

    #[test]
    fn ready_washes_the_scene_black_and_draws_the_title_without_a_score() {
        let (mut game, mut h) = booted();
        let surface = h.renderer().surface_size();
        let quads = hud_frame(&mut game, &mut h);

        // The title screen must hide the scene *entirely*, so its wash is opaque
        // black; anything less and the frozen world shows through the menu.
        let wash = assert_wash_first(&quads, surface, "Ready");
        assert_eq!(wash, HUD_BLACK_COLOR, "Ready washes to opaque black");
        assert_within_surface(&quads, surface, "Ready");

        // Exactly the badge's legend, the start prompt and the controls' hint, and
        // so no score: an exact count is stable because the strings are fixed and
        // the expected value is derived from the atlas rather than hardcoded.
        let expected = glyphs_in(
            &game,
            &[
                HUD_WORDMARK,
                "PRESS",
                "SPACE",
                "TO START",
                "STEER",
                "ACCELERATE",
                "BRAKE",
            ],
        );
        assert_eq!(
            text_quads(&game, &quads).len(),
            expected,
            "Ready draws exactly the title's legends, and no score",
        );
        assert!(
            !quads[1..].iter().any(|q| in_score_corner(q, surface)),
            "Ready draws nothing in the score plate's corner",
        );

        // The badge is a green plate with a white border, legend and arrow, and
        // the title is centred: the green plate straddles the middle of the screen.
        let green = bounds(sign_quads(&game, &quads, HUD_GREEN));
        assert!(green[0] < green[2], "the badge's plate is drawn");
        let mid_x = surface.0 as f32 * 0.5;
        assert!(
            ((green[0] + green[2]) * 0.5 - mid_x).abs() < 1.0,
            "the badge is centred across the screen",
        );
        assert!(
            !sign_quads(&game, &quads, HUD_WHITE).is_empty(),
            "the badge's border, arrow and the key cap are white",
        );
        assert!(
            !sign_quads(&game, &quads, HUD_HINT_COLOR).is_empty(),
            "the steering hint's key caps are drawn",
        );
        assert!(
            glow_quads(&quads).is_empty(),
            "the afternoon title does not glow"
        );
    }

    #[test]
    fn playing_past_the_fade_draws_the_score_plate_and_no_wash() {
        let (mut game, mut h) = started();
        let surface = h.renderer().surface_size();

        // Drive until the opening fade has fully retired (HUD_FADE_SECONDS of
        // simulated time on the fixed timestep) and take the first genuinely
        // fade-free frame. Stepping one frame at a time, rather than guessing a
        // frame count, keeps the run as short as possible: the demo's traffic is
        // deterministic and a longer drive eventually crashes into it.
        let mut frames = 0u32;
        let quads = loop {
            let frame = hud_frame(&mut game, &mut h);
            frames += 1;
            assert_eq!(
                game.state,
                GameState::Playing,
                "the run ended after {frames} frames, before the {}s opening fade retired — \
                 so this is not the fade-free Playing HUD under test",
                HUD_FADE_SECONDS,
            );
            if game.fade_alpha() == 0.0 {
                break frame;
            }
            assert!(
                frames < 600,
                "the fade never retired in {frames} frames (HUD_FADE_SECONDS = {})",
                HUD_FADE_SECONDS,
            );
        };

        // Fade gone ⇒ no wash at all: while driving, the scene must be fully visible.
        assert!(
            quads.iter().all(|q| q.fill != OverlayFill::Solid),
            "a fade-free Playing frame records no wash quad",
        );
        assert_within_surface(&quads, surface, "Playing");

        // The live score IS drawn — its label and digits, in the top-left safe
        // corner, on a green plate with a white border. `draw_hud` reads `score()`
        // after this frame's update, so the score the frame drew is exactly the
        // one the game holds now.
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["SCORE", &digits]),
            "Playing draws exactly the score plate's label and number ({digits})",
        );
        assert!(
            !sign_quads(&game, &quads, HUD_GREEN).is_empty(),
            "a green plate"
        );
        assert!(
            !sign_quads(&game, &quads, HUD_WHITE).is_empty(),
            "a white border"
        );
        assert!(
            quads.iter().all(|q| in_score_corner(q, surface)),
            "the score plate, and only it, sits in the top-left safe corner",
        );
        assert!(glow_quads(&quads).is_empty(), "no glow in the afternoon");
    }

    #[test]
    fn the_opening_fade_wash_is_partial_and_retiring() {
        // Starting a run hands the title screen's black over to a timed fade. While
        // it plays there must still be a wash, but a *partial* one that weakens every
        // frame: one stuck at 1.0 leaves the player staring at black, and one that
        // jumped straight to 0 would pop.
        let (mut game, mut h) = started();
        let surface = h.renderer().surface_size();
        assert_eq!(game.fade_alpha(), 1.0, "the fade starts fully black");

        let mut previous = 1.0f32;
        for frame in 0..3 {
            let quads = hud_frame(&mut game, &mut h);
            assert_eq!(
                game.state,
                GameState::Playing,
                "still driving at fade frame {frame}",
            );

            let wash = assert_wash_first(&quads, surface, "Playing (mid-fade)");
            assert_within_surface(&quads, surface, "Playing (mid-fade)");
            assert_eq!(
                [wash[0], wash[1], wash[2]],
                [HUD_BLACK_COLOR[0], HUD_BLACK_COLOR[1], HUD_BLACK_COLOR[2]],
                "the fade varies only black's alpha, never its color",
            );
            assert!(
                wash[3] > 0.0 && wash[3] < 1.0,
                "fade frame {frame}: alpha is partial, got {}",
                wash[3],
            );
            assert!(
                wash[3] < previous,
                "fade frame {frame}: the fade retires ({} is not below {previous})",
                wash[3],
            );
            previous = wash[3];

            // The score plate is already live under the fade — it is the wash that
            // is temporary, not the score.
            assert!(
                quads[1..].iter().any(|q| in_score_corner(q, surface)),
                "fade frame {frame}: the score plate draws under the fade",
            );
        }
    }

    #[test]
    fn the_signs_glow_at_night_and_not_by_day() {
        // At night the score plate's border and legend glow, at the full night
        // strength; the glow is extra quads drawn under them, so the legend
        // itself is unchanged.
        let (mut game, mut h) = start(boot(
            CarRunner::new().with_time_of_day(TimeOfDay::Fixed(Phase::Night)),
        ));
        let surface = h.renderer().surface_size();
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(game.state, GameState::Playing);
        assert_within_surface(&quads, surface, "Playing at night");

        let glow = glow_quads(&quads);
        assert!(!glow.is_empty(), "the score plate glows at night");
        assert!(
            glow.iter().all(|q| q.color[3] == HUD_GLOW_MAX),
            "full night glows at full strength",
        );
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["SCORE", &digits]),
            "the legend is drawn once, over its glow",
        );
        // Every glow quad comes before the white legend it lights.
        let first_text = quads
            .iter()
            .position(|q| q.fill == OverlayFill::Sdf(hud_of(&game).font.texture))
            .expect("the legend is drawn");
        let first_glow = quads
            .iter()
            .position(|q| matches!(q.fill, OverlayFill::Textured(_)))
            .expect("the glow is drawn");
        assert!(first_glow < first_text, "glow first, legend over it");
    }

    /// Drive from the first `Playing` frame until the deterministic traffic ends the
    /// run; return the game, the harness, the **last `Playing` frame's** quads and
    /// the **`GameOver` frame's** quads.
    ///
    /// The crash frame's `update` flips the state before `render` runs, so the frame
    /// the run ends on already draws the game-over screen.
    fn drive_to_game_over() -> (CarRunner, Headless, Vec<OverlayQuad>, Vec<OverlayQuad>) {
        let (mut game, mut h) = started();
        let mut playing: Option<Vec<OverlayQuad>> = None;
        for _ in 0..3000 {
            let quads = hud_frame(&mut game, &mut h);
            if game.state == GameState::GameOver {
                let playing = playing.expect("a Playing frame always precedes the crash frame");
                return (game, h, playing, quads);
            }
            playing = Some(quads);
        }
        panic!("the center runner never crashed in 3000 frames");
    }

    /// Assert the non-wash quads form one block centred in the drawable.
    fn assert_centred(quads: &[OverlayQuad], surface: (u32, u32), state: &str) {
        let [l, t, r, b] = bounds(&quads[1..]);
        let (w, h) = (surface.0 as f32, surface.1 as f32);
        // The block's quads reach a little past its shapes for the distance
        // field's falloff, more at the plaque's rounded top than at the key
        // cap's foot, so allow a few points either way.
        assert!(
            ((l + r) * 0.5 - w * 0.5).abs() < 4.0,
            "{state}: the block is centred across ({l}..{r} on {w})",
        );
        assert!(
            ((t + b) * 0.5 - h * 0.5).abs() < 4.0,
            "{state}: the block is centred down ({t}..{b} on {h})",
        );
    }

    #[test]
    fn game_over_dims_the_scene_and_shows_the_plaque_and_board() {
        let (game, h, playing, quads) = drive_to_game_over();
        let surface = h.renderer().surface_size();

        // A *dim*, not the title screen's blackout: the crashed car has to stay
        // visible behind the signs, which is what the partial alpha buys.
        let wash = assert_wash_first(&quads, surface, "GameOver");
        assert_eq!(wash, HUD_DIM_COLOR, "GameOver dims rather than blacks out");
        assert!(
            wash[3] > 0.0 && wash[3] < 1.0,
            "the game-over wash is partial so the scene reads through it, got {}",
            wash[3],
        );
        assert_within_surface(&quads, surface, "GameOver");
        assert!(
            playing.iter().any(|q| in_score_corner(q, surface)),
            "the frame before the crash drew the score plate",
        );

        // The first run of a session has no earlier best to beat.
        assert!(!game.new_best, "the session's first run is not a new best");

        // Exactly: the plaque, the board's two rows and the replay prompt. The
        // score plate is gone (the board reports the score now), so nothing is
        // left in its corner.
        let score = game.score().to_string();
        let best = game.best_score().to_string();
        let expected = glyphs_in(
            &game,
            &[
                "GAME OVER",
                "SCORE",
                &score,
                "BEST",
                &best,
                "PRESS",
                "SPACE",
                "TO REPLAY",
            ],
        );
        assert_eq!(
            text_quads(&game, &quads).len(),
            expected,
            "GameOver draws the plaque, the board's rows and the replay prompt",
        );
        assert!(
            !quads[1..].iter().any(|q| in_score_corner(q, surface)),
            "the score plate makes way for the board",
        );
        assert!(
            !sign_quads(&game, &quads, HUD_YELLOW).is_empty(),
            "the plaque is yellow",
        );
        assert!(
            !sign_quads(&game, &quads, HUD_INK).is_empty(),
            "with a black border",
        );
        assert!(
            !sign_quads(&game, &quads, HUD_GREEN).is_empty(),
            "the board is green",
        );
        assert_centred(&quads, surface, "GameOver");
    }

    #[test]
    fn a_new_best_hangs_a_strip_from_the_board() {
        let (mut game, mut h, _, plain) = drive_to_game_over();
        let surface = h.renderer().surface_size();
        assert!(!game.new_best);

        // The game-over screen is redrawn every frame while it waits for the
        // replay key, so flipping the flag shows what a run that beat the best
        // gets: the strip's legend, more yellow, and a taller (still centred) block.
        game.new_best = true;
        let strip = hud_frame(&mut game, &mut h);
        assert_eq!(game.state, GameState::GameOver);
        assert_within_surface(&strip, surface, "GameOver with a new best");
        assert_eq!(
            text_quads(&game, &strip).len(),
            text_quads(&game, &plain).len() + glyphs_in(&game, &["NEW BEST"]),
            "the strip adds its legend",
        );
        assert!(
            sign_quads(&game, &strip, HUD_YELLOW).len()
                > sign_quads(&game, &plain, HUD_YELLOW).len(),
            "the strip is yellow",
        );
        let (with, without) = (bounds(&strip[1..]), bounds(&plain[1..]));
        assert!(
            with[3] - with[1] > without[3] - without[1],
            "the board grows to hold the strip",
        );
        assert_centred(&strip, surface, "GameOver with a new best");
    }

    /// Drive on until the opening fade has gone, then one more frame.
    fn past_the_fade(game: &mut CarRunner, h: &mut Headless) -> Vec<OverlayQuad> {
        while game.fade_alpha() > 0.0 {
            hud_frame(game, h);
        }
        hud_frame(game, h)
    }

    /// The frame's sign shapes in ink (any alpha): the "×2" and bonus signs'
    /// borders and the "×".
    fn ink_quads<'q>(game: &CarRunner, quads: &'q [OverlayQuad]) -> Vec<&'q OverlayQuad> {
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        quads
            .iter()
            .filter(|q| q.fill == field && q.color[..3] == HUD_INK[..3])
            .collect()
    }

    /// A booted game run as `device` held `orientation`: its points at three
    /// pixels each (as the phone draws them), and its safe area.
    fn as_device(
        device: &stickshift_core::DeviceScreen,
        orientation: stickshift_core::Orientation,
    ) -> (CarRunner, Headless) {
        let (game, mut h) = boot(CarRunner::new().with_device(Some(device.id)));
        let (w, ht) = device.size(orientation);
        let renderer = h.renderer_mut();
        renderer.resize_surface(w * 3, ht * 3, 3.0);
        renderer.set_safe_area_insets(device.safe_area(orientation).map(|i| i * 3.0));
        (game, h)
    }

    /// Assert every one of `quads` lies within the safe area, `[x, y, w, h]`
    /// in pixels (give or take a pixel for rounding).
    fn assert_within_safe(quads: &[OverlayQuad], safe: [f32; 4], what: &str) {
        let [sx, sy, sw, sh] = safe;
        for q in quads {
            let [x, y, w, h] = q.rect;
            assert!(
                x >= sx - 1.0 && y >= sy - 1.0 && x + w <= sx + sw + 1.0 && y + h <= sy + sh + 1.0,
                "{what}: {:?} out of the safe area {safe:?}",
                q.rect
            );
        }
    }

    #[test]
    fn on_every_device_either_way_up_the_hud_fits_its_safe_area_and_nothing_overlaps() {
        use stickshift_core::Orientation;
        for device in stickshift_core::DeviceScreen::all() {
            for orientation in [Orientation::Portrait, Orientation::Landscape] {
                let what = format!("{} {orientation:?}", device.id);
                let (mut game, mut h) = as_device(device, orientation);
                let (w, ht) = h.renderer().surface_size();
                let [top, right, bottom, left] = h.renderer().safe_area_insets();
                let safe = [left, top, w as f32 - left - right, ht as f32 - top - bottom];

                // The title: inside the safe area, past its wash; the start
                // prompt (white, under the sign) clear of the hints (grey).
                let title = hud_frame(&mut game, &mut h);
                assert_within_safe(&title[1..], safe, &format!("{what} title"));
                let hints_top = title
                    .iter()
                    .filter(|q| q.color == HUD_HINT_COLOR)
                    .map(|q| q.rect[1])
                    .fold(f32::INFINITY, f32::min);
                let prompt_bottom = title[1..]
                    .iter()
                    .filter(|q| q.color == HUD_WHITE)
                    .map(|q| q.rect[1] + q.rect[3])
                    .fold(0.0, f32::max);
                assert!(
                    prompt_bottom <= hints_top,
                    "{what}: the prompt ({prompt_bottom}) over the hints ({hints_top})"
                );

                // Driving, Up held, a spare life held and a chase on: the score
                // plate, the spare life's sign and the "×2" sign along the top
                // left, the POLICE PURSUIT sign in the top right, clear of
                // them.
                let (mut game, mut h) = start((game, h));
                game.lives = 1;
                let _ = past_the_fade(&mut game, &mut h);
                game.chase_sign = 1.0;
                h.input_mut().press_key(Key::Up);
                let playing = hud_frame(&mut game, &mut h);
                h.input_mut().release_key(Key::Up);
                assert!(
                    !ink_quads(&game, &playing).is_empty(),
                    "{what}: the ×2 sign"
                );
                assert!(
                    !sign_quads(&game, &playing, HUD_BLUE).is_empty(),
                    "{what}: the spare life's sign"
                );
                assert_within_safe(&playing, safe, &format!("{what} playing"));
                let left = bounds(
                    [HUD_GREEN, HUD_BLUE, HUD_WHITE]
                        .iter()
                        .flat_map(|colour| sign_quads(&game, &playing, *colour)),
                );
                let alert = bounds(sign_quads(&game, &playing, HUD_YELLOW));
                assert!(
                    left[2] < alert[0],
                    "{what}: the score's signs reach {} past the alert sign's {}",
                    left[2],
                    alert[0]
                );

                // Game over with a new best: the tallest board.
                game.state = GameState::GameOver;
                game.new_best = true;
                let over = hud_frame(&mut game, &mut h);
                assert_within_safe(&over[1..], safe, &format!("{what} game over"));
            }
        }
    }

    #[test]
    fn a_blue_heart_sign_stands_beside_the_score_while_a_spare_life_is_held() {
        use crate::config::{HUD_LIFE_IN, HUD_LIFE_OUT};
        let (mut game, mut h) = start(boot(CarRunner::new().with_extra_life(true)));
        past_the_fade(&mut game, &mut h);
        for _ in 0..(HUD_LIFE_IN / stickshift_core::FIXED_DT).ceil() as usize {
            hud_frame(&mut game, &mut h);
        }
        let quads = hud_frame(&mut game, &mut h);
        let plate = bounds(sign_quads(&game, &quads, HUD_GREEN));
        let blue = sign_quads(&game, &quads, HUD_BLUE);
        assert!(!blue.is_empty(), "the spare life's sign");
        let sign = bounds(blue.iter().copied());
        // Beside the score plate, as tall as it, and a white heart on it.
        assert!(sign[0] > plate[2], "to the right of the score");
        // (Each reaching past its rect by its own corner's falloff.)
        let slack = 0.1 * (plate[3] - plate[1]);
        assert!(
            (sign[1] - plate[1]).abs() < slack && (sign[3] - plate[3]).abs() < slack,
            "as tall as the score: {sign:?} against {plate:?}"
        );
        let inside = |q: &&OverlayQuad| {
            let middle = [q.rect[0] + q.rect[2] * 0.5, q.rect[1] + q.rect[3] * 0.5];
            middle[0] > sign[0] && middle[0] < sign[2] && middle[1] > sign[1] && middle[1] < sign[3]
        };
        let heart: Vec<_> = sign_quads(&game, &quads, HUD_WHITE)
            .into_iter()
            .filter(inside)
            .filter(|q| q.rect[2] > 0.3 * (sign[2] - sign[0]))
            .collect();
        assert!(!heart.is_empty(), "a white heart on it");

        // Up held, the "×2" sign stands beyond it.
        h.input_mut().press_key(Key::Up);
        let doubled = hud_frame(&mut game, &mut h);
        h.input_mut().release_key(Key::Up);
        let times = bounds(ink_quads(&game, &doubled));
        assert!(times[0] > sign[2], "the ×2 beyond the heart");

        // Spent, it goes.
        game.lives = 0;
        for _ in 0..(HUD_LIFE_OUT / stickshift_core::FIXED_DT).ceil() as usize + 1 {
            hud_frame(&mut game, &mut h);
        }
        let gone = hud_frame(&mut game, &mut h);
        assert!(
            sign_quads(&game, &gone, HUD_BLUE).is_empty(),
            "gone once spent"
        );

        // Without one, there is none.
        let (mut game, mut h) = started();
        past_the_fade(&mut game, &mut h);
        let plain = hud_frame(&mut game, &mut h);
        assert!(sign_quads(&game, &plain, HUD_BLUE).is_empty());
    }

    #[test]
    fn the_hud_grows_and_shrinks_with_the_window_and_takes_a_devices_tuning() {
        // Its sizes as laid out on the window it was laid out for; smaller on
        // a phone, larger on a full screen, within bounds.
        assert_eq!(hud_scale([800.0, 600.0]), 1.0);
        assert!((hud_scale([393.0, 852.0]) - (393.0f32 / 600.0).sqrt()).abs() < 1e-6);
        assert!((hud_scale([1728.0, 1117.0]) - (1117.0f32 / 600.0).sqrt()).abs() < 1e-6);
        assert_eq!(hud_scale([100.0, 100.0]), HUD_SCALE_RANGE[0]);
        assert_eq!(hud_scale([8000.0, 8000.0]), HUD_SCALE_RANGE[1]);

        // The score plate's size on two windows, and on one as a tuned device.
        let plate = |game: CarRunner, size: (u32, u32)| {
            let (game, mut h) = boot(game);
            h.renderer_mut().resize_surface(size.0, size.1, 1.0);
            let (mut game, mut h) = start((game, h));
            let quads = past_the_fade(&mut game, &mut h);
            let green = bounds(sign_quads(&game, &quads, HUD_GREEN));
            green[2] - green[0]
        };
        let window = plate(CarRunner::new(), (800, 600));
        let big = plate(CarRunner::new(), (1600, 1200));
        assert!(
            (big / window - 2.0f32.sqrt()).abs() < 0.01,
            "{window} then {big}"
        );
        // And no larger past the most it grows.
        let huge = plate(CarRunner::new(), (4000, 3000));
        assert!((huge / window - HUD_SCALE_RANGE[1]).abs() < 0.01, "{huge}");
        let mini = plate(CarRunner::new(), (375, 812));
        let tuned = plate(
            CarRunner::new().with_device(Some("iphone-13-mini")),
            (375, 812),
        );
        let score = HudTuning::for_device(Some("iphone-13-mini")).score;
        assert!((tuned / mini - score).abs() < 0.01, "{mini} then {tuned}");
        assert_eq!(HudTuning::for_device(Some("iphone-16")), HudTuning::NONE);
        assert_eq!(HudTuning::for_device(None), HudTuning::NONE);
        // Every device tuned is one the engine knows.
        for (id, _) in crate::config::HUD_DEVICE_TUNING {
            assert!(stickshift_core::DeviceScreen::find(id).is_some(), "{id}");
        }
    }

    #[test]
    fn a_black_road_rage_sign_stands_top_right_while_the_rival_chases() {
        use crate::config::{
            HUD_BEACON_LIT, HUD_BEACON_UNLIT, HUD_CHASE_IN, HUD_CHASE_OUT, HUD_RAGE_LABEL,
            HUD_RAGE_LEGEND,
        };
        let (mut game, mut h) = start(boot(
            CarRunner::new()
                .with_cops(crate::cops::CopSettings {
                    most: 0,
                    every: 60.0,
                })
                .with_road_rage(true),
        ));
        past_the_fade(&mut game, &mut h);
        for _ in 0..(HUD_CHASE_IN / stickshift_core::FIXED_DT).ceil() as usize {
            hud_frame(&mut game, &mut h);
        }
        assert!(game.rage.is_some(), "the rival chases");
        assert!(game.pursuit.is_none());
        let quads = hud_frame(&mut game, &mut h);
        // Lettered ROAD over RAGE beside the score, in yellow.
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["SCORE", &digits, HUD_RAGE_LABEL, HUD_RAGE_LEGEND]),
        );
        let yellow_letters = text_quads(&game, &quads)
            .into_iter()
            .filter(|q| q.color == HUD_YELLOW)
            .count();
        assert_eq!(
            yellow_letters,
            glyphs_in(&game, &[HUD_RAGE_LABEL, HUD_RAGE_LEGEND])
        );
        // A black plaque, its yellow border inset from its edge, in the
        // top-right corner, level with the score plate and as tall.
        let surface = h.renderer().surface_size();
        let border = bounds(sign_quads(&game, &quads, HUD_YELLOW));
        let plaque = bounds(sign_quads(&game, &quads, HUD_INK));
        let green = bounds(sign_quads(&game, &quads, HUD_GREEN));
        assert!(
            plaque[0] > surface.0 as f32 * 0.5,
            "on the right: {plaque:?}"
        );
        assert!(plaque[2] <= surface.0 as f32);
        assert!(
            border[0] > plaque[0] && border[2] < plaque[2] && border[1] > plaque[1],
            "the yellow border inside the black: {border:?} in {plaque:?}"
        );
        let middle = |b: [f32; 4]| (b[1] + b[3]) * 0.5;
        let tall = |b: [f32; 4]| b[3] - b[1];
        assert!((middle(plaque) - middle(green)).abs() < 3.0);
        assert!((tall(plaque) - tall(green)).abs() < 6.0);
        // And no beacons.
        for colour in HUD_BEACON_LIT.iter().chain(&HUD_BEACON_UNLIT) {
            assert!(sign_quads(&game, &quads, *colour).is_empty(), "no beacons");
        }
        // The chase over, it goes.
        game.rage = None;
        for _ in 0..(HUD_CHASE_OUT / stickshift_core::FIXED_DT).ceil() as usize + 1 {
            hud_frame(&mut game, &mut h);
        }
        let after = hud_frame(&mut game, &mut h);
        assert!(sign_quads(&game, &after, HUD_YELLOW).is_empty(), "gone");
    }

    #[test]
    fn a_police_pursuit_sign_stands_top_right_while_a_cop_chases_its_beacons_flashing() {
        use crate::config::{HUD_BEACON_LIT, HUD_CHASE_IN, HUD_CHASE_LABEL, HUD_CHASE_LEGEND};
        // No chase: no sign.
        let (mut game, mut h) = started();
        let plain = past_the_fade(&mut game, &mut h);
        assert!(game.pursuit.is_none());
        assert!(sign_quads(&game, &plain, HUD_YELLOW).is_empty(), "no sign");

        // Begun in a chase: once it is up, a yellow plaque in the top-right,
        // lettered POLICE over PURSUIT beside the score.
        let (mut game, mut h) = start(boot(CarRunner::new().with_chase(true)));
        past_the_fade(&mut game, &mut h);
        for _ in 0..(HUD_CHASE_IN / stickshift_core::FIXED_DT).ceil() as usize {
            hud_frame(&mut game, &mut h);
        }
        assert!(game.pursuit.is_some(), "chased");
        let quads = hud_frame(&mut game, &mut h);
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(
                &game,
                &["SCORE", &digits, HUD_CHASE_LABEL, HUD_CHASE_LEGEND]
            ),
            "the score plate, and the sign's lettering"
        );
        let surface = h.renderer().surface_size();
        let yellow = bounds(sign_quads(&game, &quads, HUD_YELLOW));
        let green = bounds(sign_quads(&game, &quads, HUD_GREEN));
        assert!(
            yellow[0] > surface.0 as f32 * 0.5,
            "on the right: {yellow:?}"
        );
        assert!(yellow[2] <= surface.0 as f32, "on the screen");
        // Level with the score plate, and as tall (compared loosely: the
        // quads reach past a plate by an amount that grows with its radius).
        let middle = |b: [f32; 4]| (b[1] + b[3]) * 0.5;
        let tall = |b: [f32; 4]| b[3] - b[1];
        assert!(
            (middle(yellow) - middle(green)).abs() < 3.0,
            "level with the score plate: {yellow:?} against {green:?}"
        );
        assert!(
            (tall(yellow) - tall(green)).abs() < 6.0,
            "as tall as the score plate: {yellow:?} against {green:?}"
        );
        // Over a flash, each beacon lights.
        let mut lit = [false; 2];
        for _ in 0..(crate::config::COP_FLASH_PERIOD / stickshift_core::FIXED_DT).ceil() as usize {
            let quads = hud_frame(&mut game, &mut h);
            for (i, colour) in HUD_BEACON_LIT.iter().enumerate() {
                lit[i] |= !sign_quads(&game, &quads, *colour).is_empty();
            }
        }
        assert_eq!(lit, [true, true], "red, then blue");
        // The chase over, it goes.
        game.pursuit = None;
        for _ in 0..(crate::config::HUD_CHASE_OUT / stickshift_core::FIXED_DT).ceil() as usize + 1 {
            hud_frame(&mut game, &mut h);
        }
        let after = hud_frame(&mut game, &mut h);
        assert!(sign_quads(&game, &after, HUD_YELLOW).is_empty(), "gone");
    }

    #[test]
    fn holding_up_stands_a_white_x2_sign_beside_the_score() {
        let (mut game, mut h) = started();
        let plain = past_the_fade(&mut game, &mut h);
        assert!(ink_quads(&game, &plain).is_empty(), "no ×2 sign without Up");

        h.input_mut().press_key(Key::Up);
        let quads = hud_frame(&mut game, &mut h);
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["SCORE", &digits, "2"]),
            "the score plate, and the sign's 2"
        );
        let green = bounds(sign_quads(&game, &quads, HUD_GREEN));
        let ink = bounds(ink_quads(&game, &quads));
        assert!(ink[0] > green[2], "beside the score plate, to its right");
        // Its white plate, outer edge to outer edge against the green one's.
        let white = bounds(
            sign_quads(&game, &quads, HUD_WHITE)
                .into_iter()
                .filter(|q| q.rect[0] > green[2]),
        );
        // The quads reach past a plate by an amount that grows with its corner
        // radius, and the two radii differ: compare middles, and heights loosely.
        let middle = |b: [f32; 4]| (b[1] + b[3]) * 0.5;
        assert!(
            (middle(white) - middle(green)).abs() < 0.5
                && ((white[3] - white[1]) - (green[3] - green[1])).abs() < 5.0,
            "a white sign as tall as the plate: {white:?} against {green:?}"
        );
        assert!(
            white[0] < ink[0] && ink[2] < white[2],
            "with a black border inside it"
        );
        h.input_mut().release_key(Key::Up);
        let after = hud_frame(&mut game, &mut h);
        assert!(
            ink_quads(&game, &after).is_empty(),
            "gone once Up is let go"
        );
    }

    #[test]
    fn a_spare_life_picked_up_rises_over_the_car_as_a_blue_heart_sign() {
        let (mut game, mut h) = started();
        past_the_fade(&mut game, &mut h);
        game.bonuses.push(Bonus {
            life: true,
            points: 0,
            age: 0.0,
        });
        let quads = hud_frame(&mut game, &mut h);
        let (w, hgt) = h.renderer().surface_size();
        let clip = h.camera().view_projection_matrix()
            * (game.player_position() + Vec3::Y * HUD_BONUS_ABOVE).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        let anchor = [
            (ndc.x + 1.0) * 0.5 * w as f32,
            (1.0 - ndc.y) * 0.5 * hgt as f32,
        ];
        // The spare life's blue sign, centred over the car and above it, a
        // white heart on it and no points.
        let blue = sign_quads(&game, &quads, HUD_BLUE);
        assert!(!blue.is_empty(), "a blue sign");
        let sign = bounds(blue.iter().copied());
        assert!(
            ((sign[0] + sign[2]) * 0.5 - anchor[0]).abs() < 2.0,
            "centred over the car"
        );
        assert!((sign[1] + sign[3]) * 0.5 < anchor[1], "above it");
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["SCORE", &digits]),
            "no points on it"
        );
        let heart = sign_quads(&game, &quads, HUD_WHITE).into_iter().any(|q| {
            let middle = [q.rect[0] + q.rect[2] * 0.5, q.rect[1] + q.rect[3] * 0.5];
            middle[0] > sign[0] && middle[0] < sign[2] && middle[1] > sign[1] && middle[1] < sign[3]
        });
        assert!(heart, "a white heart on it");
    }

    #[test]
    fn a_near_miss_bonus_rises_over_the_car_and_fades() {
        let (mut game, mut h) = started();
        past_the_fade(&mut game, &mut h);
        game.bonuses.push(Bonus {
            life: false,
            points: 140,
            age: 0.0,
        });
        let over_the_car = |game: &CarRunner, h: &Headless| {
            let (w, hgt) = h.renderer().surface_size();
            let clip = h.camera().view_projection_matrix()
                * (game.player_position() + Vec3::Y * HUD_BONUS_ABOVE).extend(1.0);
            let ndc = clip.truncate() / clip.w;
            [
                (ndc.x + 1.0) * 0.5 * w as f32,
                (1.0 - ndc.y) * 0.5 * hgt as f32,
            ]
        };
        let first = hud_frame(&mut game, &mut h);
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, &first).len(),
            glyphs_in(&game, &["SCORE", &digits, "+140"]),
            "the score, and the bonus's +140"
        );
        let anchor = over_the_car(&game, &h);
        let sign = bounds(ink_quads(&game, &first));
        assert!(
            ((sign[0] + sign[2]) * 0.5 - anchor[0]).abs() < 2.0,
            "centred over the car"
        );
        assert!(sign[3] <= anchor[1] + 1.0, "above it");

        // Most of the way through its time it has risen and is fading.
        for _ in 0..(0.8 * HUD_BONUS_SECONDS * 60.0) as usize {
            hud_frame(&mut game, &mut h);
        }
        let later = hud_frame(&mut game, &mut h);
        let risen = bounds(ink_quads(&game, &later));
        let anchor = over_the_car(&game, &h);
        assert!(
            anchor[1] - risen[3] > anchor[1] - sign[3] + 20.0,
            "risen from the car"
        );
        assert!(
            ink_quads(&game, &later).iter().all(|q| q.color[3] < 1.0),
            "and fading"
        );

        // Past its time, it is gone.
        for _ in 0..30 {
            hud_frame(&mut game, &mut h);
        }
        assert!(game.bonuses.is_empty());
        let gone = hud_frame(&mut game, &mut h);
        assert!(ink_quads(&game, &gone).is_empty());
    }
}
