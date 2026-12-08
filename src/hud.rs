// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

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
//!   "← → STEER  ↑ ACCELERATE" hint. Opening on the title ([`crate::title`]):
//!   first Stick Shift Engine's logo alone on black; then the sign, high, over
//!   the drone's view as the black lifts, and low, the main menu's buttons
//!   (DRIVE over HANDBOOK: white lettering on nothing, a soft shadow
//!   under it to read over the scene, the highlighted one outlined in white),
//!   and no hint; all at the opacities the title gives them, the sign and the
//!   menu fading as the car comes in (`Arriving`).
//! - **Playing**: the score on a green plate in the top-left corner, like a
//!   mile marker, its digits tabular, so it holds still as the score counts up.
//!   Under it, two square signs side by side, each in a place of its own: on
//!   the left, while a spare life is held, a round blue sign with a white
//!   cross; on
//!   the right, while the score counts double, a white regulatory sign reading
//!   "×2" (its "×" drawn by the sign kit, the font being ASCII). The plate and
//!   the two make a square. The top right is its mirror: two squares, the pause
//!   button (a stop sign: a red octagon, white bordered, reading STOP) in the
//!   corner and beside it, while
//!   it rains, the slippery road sign (a yellow warning diamond, a car skidding
//!   on it, its wavy tracks behind it), over the POLICE PURSUIT or ROAD RAGE
//!   sign while a chase is on. At the foot of the screen, under the car, the
//!   touch controls ([`crate::controls`]): the steering wheel in the
//!   bottom-right corner, turning as the car's front wheels do or as a finger
//!   turns it, and the brake and gas pedals in the bottom-left, each going
//!   down while it is on; graphite, edged in sign white.
//! - **Settings** (on the title, SETTINGS): the OFF-RAMP sign and the main
//!   menu fade over to a green SETTINGS sign, as the PAUSED sign is, over a
//!   wheel of the settings' toggles, each reading its setting and ON or OFF
//!   (FULL SCREEN in a web page that can, FPS COUNT), and BACK. The FPS
//!   count, while it is on, stands small at the top of the screen, in its
//!   middle, over everything: "60 FPS", white on a dark see-through pill.
//! - **Paused**: the driving HUD dimmed, and over it a green PAUSED sign over
//!   two buttons, RESUME and QUIT. Over the car, each bonus on a sign with rounded
//!   corners picturing what it was for, "+points" beside the picture, rising and
//!   fading out: threading the needle a white sign, a needle and red thread;
//!   getting away from the cops a yellow one, a police car and an arrow sweeping
//!   past it; a cop crashed a yellow one, a police car in a crash's burst; the
//!   rival crashed a black one lettered in yellow, its car in a burst.
//! - **GameOver**: a yellow GAME OVER warning plaque over a green board listing
//!   the run's score and, under a white rule, the scoreboard (the four best
//!   scores of any runs, 1ST to 4TH, a short bar in a row still empty), one to
//!   a row like the destinations on a guide sign. The board is as tall however
//!   many rows are filled. The run's own row, when it made the scoreboard, is
//!   lit: lettered black on a yellow panel across the board. When the run beat
//!   an earlier best, a yellow NEW BEST strip runs along the board's foot, like
//!   a guide sign's EXIT ONLY panel. When the
//!   run unlocked a paint for the car, a blue NEW COLOR UNLOCKED banner under
//!   the board, and on it each paint's ribbon, as the showroom's wheel has it.
//!   Under them a wheel of RESTART (in its band to begin with) and QUIT, as the
//!   main menu's is a wheel.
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
//! # Clear of the road
//!
//! While driving, the signs along the top keep off the road ahead, so it stays
//! in view out to the horizon, and they never move. One layout serves every
//! screen, the one the narrowest phone upright needs: the score plate in the
//! top-left corner with the spare life's sign and the "×2" in a row under it,
//! and the alert sign in the top-right. It scales up with the screen as the
//! rest of the HUD does. For each screen (its size, safe area and scale) it is
//! worked out once ([`TopLayout`]) where the road runs across it with the
//! chase camera at rest down a straight road, the car in either outer lane
//! ([`RoadView`]), and only if the signs at their size would reach it are they
//! made smaller, the score's as much as they need and then the alert sign.
//! Room is made for every sign whether it is up or not, and for a six-digit
//! score, so nothing moves as one comes or goes, as the score climbs, as the
//! camera lags the car or swings through a curve, or through a crash.
//!
//! [surface_size]: stickshift_render_api::RenderDevice::surface_size
//! [insets]: stickshift_render_api::RenderDevice::safe_area_insets
//! [scale]: stickshift_render_api::RenderDevice::surface_scale

use std::cell::Cell;
use std::fmt::Write as _;

use stickshift_camera::{Camera, ChaseController};
use stickshift_core::Renderer;
use stickshift_math::glam::{Mat4, Vec3};
use stickshift_render_api::{
    ColorSpace, FontAtlas, Glyph, OverlayFill, OverlayQuad, TextureData, TextureHandle,
};

use crate::config::{
    HudTuning, CAMERA_FAR, CAMERA_NEAR, CHASE_DISTANCE, CHASE_HEIGHT, CHASE_LOOK_AT_HEIGHT,
    HUD_BADGE_ARROW_PT, HUD_BADGE_FRAME, HUD_BADGE_GAP, HUD_BADGE_PAD, HUD_BADGE_PT,
    HUD_BEACON_GLOW, HUD_BEACON_LIT, HUD_BEACON_UNLIT, HUD_BLACK_COLOR, HUD_BLUE, HUD_BOARD_FRAME,
    HUD_BOARD_LABEL_PT, HUD_BOARD_PAD, HUD_BOARD_RULE, HUD_BOARD_VALUE_PT, HUD_BOARD_WIDTH,
    HUD_BONUS_ABOVE, HUD_BONUS_FADE, HUD_BONUS_FRAME, HUD_BONUS_ICON, HUD_BONUS_ICON_GAP,
    HUD_BONUS_PAD, HUD_BONUS_PT, HUD_BONUS_RISE, HUD_BONUS_SECONDS, HUD_BURST, HUD_CHASE_BEACON,
    HUD_CHASE_BEACON_RIM, HUD_CHASE_DROP, HUD_CHASE_FRAME, HUD_CHASE_LABEL, HUD_CHASE_LEGEND,
    HUD_CHASE_PAD, HUD_DESIGN_SHORT, HUD_DIM_COLOR, HUD_DOUBLE_FRAME, HUD_DOUBLE_GAP,
    HUD_FIT_LEAST, HUD_FIT_STEP, HUD_GLOW_MAX, HUD_GLOW_RGB, HUD_GREEN, HUD_HINT_ARROW_PT,
    HUD_HINT_BOTTOM, HUD_HINT_CLEARANCE, HUD_HINT_COLOR, HUD_HINT_GAP, HUD_HINT_GROUP_GAP,
    HUD_HINT_KEY, HUD_HINT_PT, HUD_INK, HUD_KEY_PAD, HUD_KEY_RADIUS, HUD_LIFE_CROSS, HUD_MARGIN,
    HUD_PAUSED_PAD, HUD_PAUSED_PT, HUD_PLAQUE_FRAME, HUD_PLAQUE_PAD, HUD_PLAQUE_PT, HUD_PROMPT_GAP,
    HUD_PROMPT_PT, HUD_RAGE_LABEL, HUD_RAGE_LEGEND, HUD_REPLAY_GAP, HUD_ROAD_CLEAR, HUD_ROAD_HALF,
    HUD_ROAD_REACH, HUD_SCALE_RANGE, HUD_SCORE_FRAME, HUD_SCORE_GAP, HUD_SCORE_LABEL_PT,
    HUD_SCORE_MIN_DIGITS, HUD_SCORE_PAD, HUD_SCORE_PT, HUD_SCORE_ROOM, HUD_STACK_GAP, HUD_STOP_RED,
    HUD_STOP_WORD, HUD_STRIP_PAD, HUD_STRIP_PT, HUD_THREAD, HUD_TITLE_GAP, HUD_TRACK_BUTTON,
    HUD_TRACK_HINT, HUD_TRACK_KEY, HUD_TRACK_LABEL, HUD_TRACK_PROMPT, HUD_TRACK_ROW,
    HUD_TRACK_STOP, HUD_TRACK_STRIP, HUD_TRACK_WORDMARK, HUD_WHITE, HUD_WORDMARK, HUD_YELLOW,
    LANE_WIDTH, PLAYER_Y, TITLE_ENGINE_MOST, TITLE_ENGINE_SIZE, TITLE_STACK_AT,
};
use crate::config::{
    CAR_BOTTOM, CAR_LEN, HUD_CONTROL_BODY, HUD_CONTROL_SHADOW, HUD_CONTROL_TREAD, PEDAL_LIFT,
    PEDAL_TRAVEL, WHEEL_LOCK_DEG,
};
use crate::config::{
    CAR_PAINTS, HIDDEN_PAINT, HUD_BUTTON_FRAME, HUD_BUTTON_MAIN_PT, HUD_BUTTON_PAD,
    HUD_BUTTON_SHADOW, HUD_BUTTON_WASH, HUD_FPS_PAD, HUD_FPS_PILL, HUD_FPS_PT, HUD_FPS_TOP,
    HUD_MENU_BOTTOM, HUD_PAGE_DOT, HUD_PAGE_DOT_GAP, HUD_PAGE_FOOT_PT, HUD_PAGE_GAP, HUD_PAGE_GREY,
    HUD_PAGE_LEAST, HUD_PAGE_MOST, HUD_PAGE_PAD, HUD_PAGE_SECTION_PT, HUD_PAGE_TITLE_PT,
    HUD_PAGE_WIDE, HUD_PAINT_HINT_PAD, HUD_PAINT_HINT_PT, HUD_PAINT_PT, HUD_PAPER, HUD_RIBBON_HIGH,
    HUD_RIBBON_LONG, HUD_RIBBON_STRIPE, HUD_RULE_GAP, HUD_RULE_HEAD_PT, HUD_RULE_LEADING,
    HUD_RULE_PT, HUD_RULE_SIGN, HUD_RULE_SIGN_GAP, HUD_SHOWROOM_PT, HUD_UNLOCK_FRAME,
    HUD_UNLOCK_GAP, HUD_UNLOCK_MANY, HUD_UNLOCK_ONE, HUD_UNLOCK_PAD, HUD_UNLOCK_PT,
    HUD_UNLOCK_RIBBON, HUD_U_TURN, HUD_WHEEL_GAP, WHEEL_SPREAD_DEG,
};
use crate::config::{
    HUD_RANK_EMPTY, HUD_RANK_GAP, HUD_RANK_LABEL_PT, HUD_RANK_VALUE_PT, SCOREBOARD_RANKS,
    SCOREBOARD_ROWS,
};
use crate::controls::{ControlsLayout, Shown};
use crate::cops::Beacon;
use crate::game::{Bonus, BonusKind, CarRunner, GameState};
use crate::handbook::{Page, Sign, PAGES};
use crate::menu::{Choice, MainChoice, OverChoice, PauseChoice, SettingsChoice};
use crate::pager::Pager;
use crate::save::Scoreboard;
use crate::showroom::{Room, Showroom, Unlocks};
use crate::signs::{inset, Arrow, Picture, SignFrame, SignKit, RIM_EDGE, RIM_STROKE};
use crate::wheel::{place, Wheel, WheelRects};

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
    /// How big the signs along the top stand, and the screen that was worked
    /// out for ([`TopLayout`]): worked out again only when the screen changes.
    layout: Cell<Option<(ScreenKey, TopLayout)>>,
    /// Stick Shift Engine's logo, for the title's opening.
    pub(crate) engine_logo: EngineLogo,
}

/// Stick Shift Engine's logo, uploaded: its texture and its size in pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EngineLogo {
    /// Its texture: the logo's own colours on clear.
    pub(crate) texture: TextureHandle,
    /// How wide and tall it is, in pixels.
    pub(crate) size: [u32; 2],
}

impl HudAssets {
    /// Load the font atlas at `font_path` and the engine's logo at
    /// `logo_path`, generate the sign kit, and upload them all through the
    /// render seam.
    pub(crate) fn load(renderer: &mut dyn Renderer, font_path: &str, logo_path: &str) -> Self {
        let (font, font_glow) = load_font(renderer, font_path);
        let cap = cap_height(&font);
        let signs = SignKit::new(renderer);
        let engine_logo = load_engine_logo(renderer, logo_path);
        Self {
            font,
            font_glow,
            cap,
            signs,
            layout: Cell::new(None),
            engine_logo,
        }
    }
}

/// Load the engine's logo: a glTF quad wearing it, so the engine's importer
/// decodes its image (the game has no image decoder of its own), uploaded
/// as a texture.
///
/// # Panics
/// If the file is missing or wears no image: it is a committed asset.
fn load_engine_logo(renderer: &mut dyn Renderer, path: &str) -> EngineLogo {
    let scene = crate::files::import(path)
        .unwrap_or_else(|e| panic!("import the engine's logo {path}: {e}"));
    let image = scene
        .meshes
        .first()
        .and_then(|mesh| mesh.base_color.as_ref())
        .unwrap_or_else(|| panic!("{path} wears no image"));
    let texture = renderer.create_texture(&TextureData {
        width: image.width,
        height: image.height,
        rgba8: &image.rgba8,
        color_space: ColorSpace::Srgb,
    });
    EngineLogo {
        texture,
        size: [image.width, image.height],
    }
}

/// `emit`, each quad as opaque as it was times `alpha`.
fn faded(alpha: f32, emit: &mut impl FnMut(OverlayQuad)) -> impl FnMut(OverlayQuad) + '_ {
    move |mut quad| {
        quad.color[3] *= alpha;
        emit(quad);
    }
}

/// The colour `t` of the way from `a` to `b`.
fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The point a world position `p` stands at on a `size` (pixels) screen,
/// `[x, y]` in pixels, while driving down a straight road with the chase
/// camera at rest behind the car (at the origin, facing `-Z`): `None` if it
/// is behind the camera.
fn resting_project(size: [f32; 2], p: Vec3) -> Option<[f32; 2]> {
    let mut camera = Camera::new(size[0] / size[1].max(1.0));
    camera.set_clip_planes(CAMERA_NEAR, CAMERA_FAR);
    let chase = ChaseController::new(CHASE_DISTANCE, CHASE_HEIGHT)
        .with_look_at_height(CHASE_LOOK_AT_HEIGHT);
    let car = Vec3::new(0.0, PLAYER_Y, 0.0);
    camera.set_position(chase.desired_position(car, Vec3::NEG_Z));
    camera.set_target(chase.desired_target(car));
    let clip = camera.view_projection_matrix() * p.extend(1.0);
    (clip.w > 1e-4).then(|| {
        let ndc = clip.truncate() / clip.w;
        [(ndc.x + 1.0) * 0.5 * size[0], (1.0 - ndc.y) * 0.5 * size[1]]
    })
}

/// Where the road runs across the screen while driving, near the horizon:
/// the lines its edges run along (with a little to spare), each from a point
/// near the car to one far out toward the horizon, `[x, y]` in pixels. The
/// signs along the top keep off it, so the road ahead stays in view.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RoadView {
    left: [[f32; 2]; 2],
    right: [[f32; 2]; 2],
}

impl RoadView {
    /// Where across the screen the road runs at row `y`, its left edge and
    /// its right: along its edges' lines, and above their far points (where
    /// the horizon is), as narrow as there.
    fn span(&self, y: f32) -> (f32, f32) {
        let at = |[near, far]: [[f32; 2]; 2]| {
            if y <= far[1] || near[1] <= far[1] {
                return far[0];
            }
            far[0] + (near[0] - far[0]) * (y - far[1]) / (near[1] - far[1])
        };
        (at(self.left), at(self.right))
    }

    /// Whether `rect` (`[x, y, w, h]`), standing to the `left` of the road
    /// or to its right, keeps `clear` pixels off it, down to its foot (where
    /// the road is widest of the rows it spans).
    fn clear_of(&self, rect: [f32; 4], left: bool, clear: f32) -> bool {
        let (from, to) = self.span(rect[1] + rect[3]);
        if left {
            rect[0] + rect[2] + clear <= from
        } else {
            rect[0] >= to + clear
        }
    }
}

/// How big the signs along the top of the screen stand while driving, times
/// the HUD's size: the score's (its plate, and in a row under it its own two
/// signs, the spare life's and the "×2") and the alert sign. One layout, the
/// one the narrowest phone needs, on every screen, scaled up with it; on a
/// screen too tight for it at its size, smaller, as much as it takes to keep
/// them clear of the road and of each other. Worked out once for a screen
/// (its size, safe area and scale), never while driving, so nothing moves.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TopLayout {
    /// The score's signs' size, times the HUD's.
    score: f32,
    /// The alert sign's size, times the HUD's.
    alert: f32,
}

impl TopLayout {
    /// As they are.
    #[cfg(test)]
    const FULL: Self = Self {
        score: 1.0,
        alert: 1.0,
    };

    /// Every size, biggest first: as they are, then [`HUD_FIT_STEP`] smaller
    /// each time, down to [`HUD_FIT_LEAST`].
    fn scales() -> impl Iterator<Item = f32> {
        let steps = (HUD_FIT_LEAST.ln() / HUD_FIT_STEP.ln()).ceil() as i32;
        (0..=steps).map(|i| HUD_FIT_STEP.powi(i).max(HUD_FIT_LEAST))
    }
}

/// Where the main menu's parts stand over the title's drone view
/// ([`HudAssets::title_menu`]): each part's scale, and where it stands.
struct TitleMenu {
    /// The sign: its scale and its top-left corner.
    badge: (Screen, [f32; 2]),
    /// The wheel of its choices: its scale and where it stands.
    wheel: (Screen, WheelRects),
}

/// The main menu's choices' legends, in order round its wheel.
fn main_legends() -> Vec<&'static str> {
    MainChoice::ALL
        .iter()
        .map(|choice| choice.legend())
        .collect()
}

/// The settings' choices' legends, in order down their wheel, the FPS
/// count's as `fps` says, in the first of the slots: as many as are shown.
fn settings_legends(fps: bool) -> ([&'static str; SettingsChoice::MOST], usize) {
    let mut legends = [""; SettingsChoice::MOST];
    let shown = SettingsChoice::shown();
    for (slot, choice) in legends.iter_mut().zip(shown) {
        *slot = choice.legend(fps);
    }
    (legends, shown.len())
}
const _: () = assert!(SettingsChoice::ALL.len() <= SettingsChoice::MOST);

/// The pause menu's choices' legends, in order down its wheel.
fn pause_legends() -> [&'static str; 2] {
    [PauseChoice::Resume.legend(), PauseChoice::Quit.legend()]
}
const _: () = assert!(<PauseChoice as Choice>::ALL.len() == 2);

/// The game-over screen's choices' legends, in order down its wheel.
fn over_legends() -> [&'static str; 2] {
    [OverChoice::Restart.legend(), OverChoice::Quit.legend()]
}
const _: () = assert!(<OverChoice as Choice>::ALL.len() == 2);

/// The showroom's sign's lettering in `room`.
fn room_title(room: Room) -> &'static str {
    match room {
        Room::Unlockables => "CARS",
        Room::Handbook => "HANDBOOK",
    }
}

/// The sizes a handbook page is set in, in pixels
/// ([`HudAssets::page_type`]).
struct PageType {
    /// Its section's number.
    section: f32,
    /// Its section's title.
    title: f32,
    /// A rule's number and heading.
    head: f32,
    /// A rule's words.
    words: f32,
    /// Its foot.
    foot: f32,
    /// The paper round what is on it.
    pad: f32,
    /// Between one rule and the next.
    gap: f32,
    /// Between a rule's sign and its words.
    sign_gap: f32,
}

/// A piece of a handbook page as it is set ([`HudAssets::set_page`]), where
/// it stands from the paper's top-left.
enum Piece<'t> {
    /// The green band across the top, this far down.
    Band(f32),
    /// Text, from its baseline's left end, in its style.
    Text(&'t str, [f32; 2], Style),
    /// A rule's sign, filling its square.
    Sign(Sign, [f32; 4]),
}

/// A colour of a paint (sRGB bytes) as the overlay draws it, `opaque`.
fn paint_colour([r, g, b]: [u8; 3], opaque: f32) -> [f32; 4] {
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        opaque,
    ]
}

/// Where the showroom's buttons stand, in drawable pixels
/// ([`CarRunner::showroom_rects`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShowroomRects {
    /// The wheel of the paints.
    pub(crate) paints: WheelRects,
    /// Where the hint plate hangs while the paint shown is locked (not a
    /// button: it takes no clicks).
    pub(crate) hint: [f32; 4],
    /// Where the handbook's page shown stands, where the mouse takes hold
    /// of it to swipe it...
    pub(crate) page: [f32; 4],
    /// ...and how far one page stands from the next, in pixels.
    pub(crate) pitch: f32,
    /// The U-turn sign for going back, in the top-right corner.
    pub(crate) back: [f32; 4],
}

/// Where the showroom's parts stand ([`HudAssets::showroom_layout`]).
struct ShowroomLayout {
    /// The wheel's scale.
    screen: Screen,
    /// The score's signs' scale, which the CARS sign and the hint
    /// plate stand at, where those stand while driving.
    top: Screen,
    /// The CARS sign.
    sign: [f32; 4],
    /// The size of its lettering, in pixels.
    sign_px: f32,
    /// Its buttons.
    rects: ShowroomRects,
}

/// Where a sign over a wheel stands ([`HudAssets::sign_menu_layout`]): the
/// pause menu's, the settings'.
struct SignMenu {
    /// Its scale.
    screen: Screen,
    /// The sign: PAUSED, SETTINGS.
    sign: [f32; 4],
    /// The wheel of its choices.
    wheel: WheelRects,
}

/// The game-over board's rows at a screen's scale ([`HudAssets::board_rows`]):
/// the SCORE row, the rule under it and the scoreboard's rows.
struct BoardRows {
    /// Space inside the border across, above the rows and below them.
    pad: [f32; 3],
    /// The SCORE row.
    score: RowStyle,
    /// The rule's thickness and the space above and below it.
    rule: [f32; 3],
    /// A scoreboard row, and the gap between one and the next.
    rank: RowStyle,
    rank_gap: f32,
}

impl BoardRows {
    /// How tall the rows stand, with the space above and below them.
    fn height(&self) -> f32 {
        let [_, above, below] = self.pad;
        let [rule, over, under] = self.rule;
        let ranks = SCOREBOARD_ROWS as f32;
        above
            + self.score.cap
            + over
            + rule
            + under
            + ranks * self.rank.cap
            + (ranks - 1.0) * self.rank_gap
            + below
    }
}

/// How one of the game-over board's rows is lettered: its label, its number,
/// and the number's cap height.
#[derive(Clone, Copy)]
struct RowStyle {
    label: Style,
    value: Style,
    cap: f32,
}

impl RowStyle {
    /// The same in black, not glowing: on the run's own row's yellow panel.
    fn lit(self) -> Self {
        let ink = |style: Style| Style::new(style.px, HUD_INK).tracked(style.tracking);
        Self {
            label: ink(self.label),
            value: ink(self.value),
            ..self
        }
    }
}

/// What the game-over board lists ([`HudAssets::game_over_board`]).
struct Board<'b> {
    /// The run's score.
    score: u64,
    /// The best scores of any runs.
    scoreboard: &'b Scoreboard,
    /// The row of the scoreboard the run took, if it made it.
    placed: Option<usize>,
    /// Whether the run beat the best before it: the NEW BEST strip.
    new_best: bool,
}

/// Where the game-over screen's parts stand ([`HudAssets::game_over_layout`]).
struct GameOverLayout {
    /// The plaque's and the board's scale.
    board: Screen,
    /// The wheel's scale.
    menu: Screen,
    /// Where the plaque's top stands.
    top: f32,
    /// The wheel of RESTART and QUIT, under the board.
    wheel: WheelRects,
}

/// The screen a [`TopLayout`] was worked out for: its size and safe area in
/// pixels and its pixels per HUD point, as bits, so any change shows.
type ScreenKey = [u32; 8];

/// Where the signs along the top stand, `[x, y, w, h]` in pixels: in the
/// top left a square of the score's plate over its two signs, and in the top
/// right its mirror, two squares (one kept free, then the pause button) over
/// the alert sign.
#[derive(Debug, Clone, Copy)]
struct TopRects {
    plate: [f32; 4],
    life: [f32; 4],
    double: [f32; 4],
    /// The square kept free beside the pause button, for a button to come.
    spare: [f32; 4],
    /// The pause button.
    pause: [f32; 4],
    /// The alert sign, under the two.
    alert: [f32; 4],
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
    let data = crate::files::read(path).unwrap_or_else(|e| panic!("read font atlas {e}"));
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

    /// Where the main menu's parts stand over the title's drone view on
    /// `screen` ([`TitleMenu`]): the sign high, over the sky; the wheel of its
    /// choices low, at the foot ([`HUD_MENU_BOTTOM`]), leaving the road coming
    /// at the drone clear between them. Each is measured at its tuned size and
    /// shrinks, if it must, to fit the safe area's width on its own; then both
    /// shrink together, if they must, to fit its height.
    fn title_menu(&self, screen: &Screen) -> TitleMenu {
        let title = screen.scaled(screen.tuning.title);
        let margin = screen.pt(HUD_MARGIN);
        let [_, top, width, height] = screen.safe;
        let fits = |wide: f32| ((width - 2.0 * margin) / wide).min(1.0);
        let legends = main_legends();
        let pt = HUD_BUTTON_MAIN_PT;
        let badge = title.scaled(fits(self.badge_size(&title)[0]));
        let wheel = title.scaled(fits(self.wheel_width(&legends, pt, &title)));
        let tall = self.badge_size(&badge)[1]
            + badge.pt(HUD_TITLE_GAP)
            + self.wheel_height(pt, &wheel)
            + wheel.pt(HUD_MENU_BOTTOM);
        let fit = ((height - margin) / tall).min(1.0);
        let (badge, wheel) = (badge.scaled(fit), wheel.scaled(fit));

        let [badge_w, badge_h] = self.badge_size(&badge);
        let [cx, _] = screen.centre();
        let badge_top = (top + height * TITLE_STACK_AT - badge_h * 0.5).max(top);
        let wheel_top = (top + height - wheel.pt(HUD_MENU_BOTTOM) - self.wheel_height(pt, &wheel))
            .max(badge_top + badge_h + badge.pt(HUD_TITLE_GAP));
        let rects = self.wheel_rects(&legends, pt, cx, wheel_top, &wheel);
        TitleMenu {
            badge: (badge, [cx - badge_w * 0.5, badge_top]),
            wheel: (wheel, rects),
        }
    }

    /// The main menu over the title's drone view ([`Self::title_menu`]): the
    /// sign `sign` opaque, and the wheel of its choices, turned as `wheel` is,
    /// `menu` opaque.
    fn main_menu(
        &self,
        screen: &Screen,
        sign: f32,
        menu: f32,
        wheel: &Wheel,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let layout = self.title_menu(screen);
        if sign > 0.0 {
            let (badge, corner) = &layout.badge;
            self.badge(*corner, badge, &mut faded(sign, emit));
        }
        if menu <= 0.0 {
            return;
        }
        let (scale, rects) = &layout.wheel;
        let legends = main_legends();
        let mut emit = faded(menu, emit);
        self.wheel(
            *rects,
            &legends,
            wheel,
            HUD_BUTTON_MAIN_PT,
            scale,
            &mut emit,
        );
    }

    /// How wide a wheel of `legends` stands at `screen`'s scale, the one in
    /// its band lettered `pt` points: as wide as a button for the widest.
    fn wheel_width(&self, legends: &[&str], pt: f32, screen: &Screen) -> f32 {
        self.buttons_width(legends.iter().map(|&legend| (legend, pt)), screen)
    }

    /// The distance between one item of a wheel and the next, at rest, at
    /// `screen`'s scale, the one in its band lettered `pt` points: from the
    /// middle of its band to that of the lettering beside it.
    fn wheel_spacing(&self, pt: f32, screen: &Screen) -> f32 {
        let side = self.cap_px(screen.pt(pt) * WHEEL_SPREAD_DEG.to_radians().cos());
        self.button_height(pt, screen) * 0.5 + screen.pt(HUD_WHEEL_GAP) + side * 0.5
    }

    /// How tall a wheel stands at `screen`'s scale, the one in its band
    /// lettered `pt` points: from the top of the lettering over its band to
    /// the foot of that under it, at rest.
    fn wheel_height(&self, pt: f32, screen: &Screen) -> f32 {
        let side = self.cap_px(screen.pt(pt) * WHEEL_SPREAD_DEG.to_radians().cos());
        2.0 * self.wheel_spacing(pt, screen) + side
    }

    /// Where a wheel of `legends` stands ([`WheelRects`]), centred on
    /// `centre_x` from `top` down, at `screen`'s scale, the one in its band
    /// lettered `pt` points.
    fn wheel_rects(
        &self,
        legends: &[&str],
        pt: f32,
        centre_x: f32,
        top: f32,
        screen: &Screen,
    ) -> WheelRects {
        self.wheel_rects_wide(
            self.wheel_width(legends, pt, screen),
            pt,
            centre_x,
            top,
            screen,
        )
    }

    /// Where a wheel `wide` wide stands ([`WheelRects`]), centred on
    /// `centre_x` from `top` down, at `screen`'s scale, its band as tall as a
    /// button lettered `pt` points.
    fn wheel_rects_wide(
        &self,
        wide: f32,
        pt: f32,
        centre_x: f32,
        top: f32,
        screen: &Screen,
    ) -> WheelRects {
        let tall = self.wheel_height(pt, screen);
        let band_h = self.button_height(pt, screen);
        let left = centre_x - wide * 0.5;
        WheelRects {
            band: [left, top + (tall - band_h) * 0.5, wide, band_h],
            area: [left, top, wide, tall],
            spacing: self.wheel_spacing(pt, screen),
        }
    }

    /// A wheel of `legends` at `rects` ([`crate::wheel`]), turned as `wheel`
    /// is: its band highlighted as a menu's button is, and each item where the
    /// drum has it, smaller and fainter round from the band, white on nothing
    /// over a soft dark shadow, the one in it `pt` points.
    fn wheel(
        &self,
        rects: WheelRects,
        legends: &[&str],
        wheel: &Wheel,
        pt: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let band = rects.band;
        self.wheel_band(band, screen, emit);
        let [cx, middle] = [band[0] + band[2] * 0.5, band[1] + band[3] * 0.5];
        for (i, legend) in legends.iter().enumerate() {
            let (down, size, opaque) = place(wheel.offset(i));
            if opaque <= 0.0 || size <= 0.0 {
                continue;
            }
            let mut shadow = HUD_BUTTON_SHADOW;
            shadow[3] *= opaque;
            let style = Style::new(screen.pt(pt) * size, [1.0, 1.0, 1.0, opaque])
                .tracked(HUD_TRACK_BUTTON)
                .glowing(shadow);
            let cap = self.cap_px(style.px);
            let baseline = middle + down * rects.spacing + cap * 0.5;
            self.centred(legend, cx, baseline, style, emit);
        }
    }

    /// A wheel's band at `band`, highlighted as a menu's button is.
    fn wheel_band(&self, band: [f32; 4], screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let radius = HUD_BUTTON_FRAME.scaled(screen.ui).radius;
        self.signs.rounded_rect(band, radius, HUD_BUTTON_WASH, emit);
        if screen.glow[3] > 0.0 {
            self.signs.halo(band, radius, screen.glow, emit);
        }
        self.signs.outline(band, radius, HUD_WHITE, emit);
    }

    /// A button's height at `screen`'s scale, its lettering `pt` points.
    fn button_height(&self, pt: f32, screen: &Screen) -> f32 {
        let frame = HUD_BUTTON_FRAME.scaled(screen.ui);
        self.cap_px(screen.pt(pt)) + 2.0 * (screen.pt(HUD_BUTTON_PAD[1]) + frame.edge())
    }

    /// The width buttons share at `screen`'s scale, each legend's lettering
    /// its own size: as wide as the widest needs.
    fn buttons_width<'a>(
        &self,
        legends: impl Iterator<Item = (&'a str, f32)>,
        screen: &Screen,
    ) -> f32 {
        let frame = HUD_BUTTON_FRAME.scaled(screen.ui);
        legends
            .map(|(legend, pt)| {
                let style = Style::new(screen.pt(pt), HUD_WHITE).tracked(HUD_TRACK_BUTTON);
                self.width(legend, style)
            })
            .fold(0.0, f32::max)
            + 2.0 * (screen.pt(HUD_BUTTON_PAD[0]) + frame.edge())
    }

    /// Where the pause menu's parts stand on `screen`
    /// ([`Self::sign_menu_layout`]): the PAUSED sign over RESUME and QUIT.
    fn pause_menu_layout(&self, screen: &Screen) -> SignMenu {
        self.sign_menu_layout(screen, &pause_legends())
    }

    /// Where the settings' parts stand on `screen`, their FPS count's toggle
    /// as `fps` says ([`Self::sign_menu_layout`]): the SETTINGS sign over
    /// their toggles and BACK.
    fn settings_menu_layout(&self, screen: &Screen, fps: bool) -> SignMenu {
        let (legends, shown) = settings_legends(fps);
        self.sign_menu_layout(screen, &legends[..shown])
    }

    /// Where a sign over a wheel of `legends` stands on `screen`
    /// ([`SignMenu`]), centred on the safe area: a green sign, as wide as the
    /// game-over board, and under it the wheel; at their tuned size, or
    /// smaller, if they must be, to fit the safe area.
    fn sign_menu_layout(&self, screen: &Screen, legends: &[&str]) -> SignMenu {
        let tuned = screen.scaled(screen.tuning.board);
        let margin = screen.pt(HUD_MARGIN);
        let [_, _, safe_w, safe_h] = screen.safe;
        let wide = tuned.scaled(((safe_w - 2.0 * margin) / tuned.pt(HUD_BOARD_WIDTH)).min(1.0));
        let tall = |s: &Screen| {
            self.paused_height(s) + s.pt(HUD_STACK_GAP) + self.wheel_height(HUD_BUTTON_MAIN_PT, s)
        };
        let s = wide.scaled(((safe_h - 2.0 * margin) / tall(&wide)).min(1.0));
        let width = s.pt(HUD_BOARD_WIDTH);
        let [cx, cy] = screen.centre();
        let top = cy - tall(&s) * 0.5;
        let sign = [cx - width * 0.5, top, width, self.paused_height(&s)];
        let below = top + sign[3] + s.pt(HUD_STACK_GAP);
        let wheel = self.wheel_rects(legends, HUD_BUTTON_MAIN_PT, cx, below, &s);
        SignMenu {
            screen: s,
            sign,
            wheel,
        }
    }

    /// The PAUSED sign's height at `screen`'s scale.
    fn paused_height(&self, screen: &Screen) -> f32 {
        let frame = HUD_PLAQUE_FRAME.scaled(screen.ui);
        self.cap_px(screen.pt(HUD_PAUSED_PT)) + 2.0 * (screen.pt(HUD_PAUSED_PAD) + frame.edge())
    }

    /// The pause menu ([`Self::pause_menu_layout`]), its wheel turned as
    /// `wheel` is.
    fn pause_menu(&self, screen: &Screen, wheel: &Wheel, emit: &mut impl FnMut(OverlayQuad)) {
        let layout = self.pause_menu_layout(screen);
        self.sign_menu(&layout, "PAUSED", &pause_legends(), wheel, emit);
    }

    /// The settings ([`Self::settings_menu_layout`]), their FPS count's
    /// toggle as `fps` says, their wheel turned as `wheel` is.
    fn settings_menu(
        &self,
        screen: &Screen,
        fps: bool,
        wheel: &Wheel,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let layout = self.settings_menu_layout(screen, fps);
        let (legends, shown) = settings_legends(fps);
        self.sign_menu(&layout, "SETTINGS", &legends[..shown], wheel, emit);
    }

    /// A sign reading `word` over a wheel of `legends` turned as `wheel` is,
    /// where `layout` has them.
    fn sign_menu(
        &self,
        layout: &SignMenu,
        word: &str,
        legends: &[&str],
        wheel: &Wheel,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let s = &layout.screen;
        let frame = HUD_PLAQUE_FRAME.scaled(s.ui);
        self.signs
            .plate(layout.sign, frame, HUD_GREEN, HUD_WHITE, s.glow, emit);
        let legend = Style::new(s.pt(HUD_PAUSED_PT), HUD_WHITE)
            .tracked(HUD_TRACK_WORDMARK)
            .glowing(s.glow);
        let cap = self.cap_px(legend.px);
        let [x, y, w, h] = layout.sign;
        self.centred(word, x + w * 0.5, y + (h + cap) * 0.5, legend, emit);
        self.wheel(layout.wheel, legends, wheel, HUD_BUTTON_MAIN_PT, s, emit);
    }

    /// The FPS count, `fps`, small at the top of the safe area, in its
    /// middle: white on a dark see-through pill.
    fn fps_count(&self, screen: &Screen, fps: u32, emit: &mut impl FnMut(OverlayQuad)) {
        let mut text = StackStr::<16>::new();
        let _ = write!(text, "{fps} FPS");
        let style = Style::new(screen.pt(HUD_FPS_PT), HUD_WHITE).tracked(HUD_TRACK_BUTTON);
        let [left, top, width, _] = screen.safe;
        let [pad_x, pad_y] = HUD_FPS_PAD.map(|pad| screen.pt(pad));
        let cap = self.cap_px(style.px);
        let (wide, high) = (
            self.width(text.as_str(), style) + 2.0 * pad_x,
            cap + 2.0 * pad_y,
        );
        let cx = left + width * 0.5;
        let pill = [cx - wide * 0.5, top + screen.pt(HUD_FPS_TOP), wide, high];
        self.signs
            .rounded_rect(pill, high * 0.5, HUD_FPS_PILL, emit);
        self.centred(text.as_str(), cx, pill[1] + pad_y + cap, style, emit);
    }

    /// The paints' wheel's band at `screen`'s scale: as tall as a menu's
    /// button lettered [`HUD_PAINT_PT`], and as wide as a ribbon needs.
    fn paints_band(&self, screen: &Screen) -> [f32; 2] {
        let frame = HUD_BUTTON_FRAME.scaled(screen.ui);
        let high = self.button_height(HUD_PAINT_PT, screen);
        let ribbon = high * HUD_RIBBON_HIGH * HUD_RIBBON_LONG;
        [
            ribbon + 2.0 * (screen.pt(HUD_BUTTON_PAD[0]) + frame.edge()),
            high,
        ]
    }

    /// The lettering of the hint plate's hint at `screen`'s scale: black.
    fn hint_legend(&self, screen: &Screen) -> Style {
        Style::new(screen.pt(HUD_PAINT_HINT_PT), HUD_INK).tracked(HUD_TRACK_STRIP)
    }

    /// The hint plate's width at `screen`'s scale: as wide as the widest hint
    /// the paints can show this launch needs ([`Unlocks::hints`]), so that
    /// it stands the same whichever it shows, and at least `square` wide.
    fn paint_hint_width(&self, screen: &Screen, square: f32, unlocks: &Unlocks) -> f32 {
        let frame = HUD_SCORE_FRAME.scaled(screen.ui);
        let legend = self.hint_legend(screen);
        let room = 2.0 * (screen.pt(HUD_PAINT_HINT_PAD) + frame.edge());
        let widest = unlocks
            .hints()
            .map(|hint| self.width(&hint, legend))
            .fold(0.0, f32::max);
        (widest + room).max(square)
    }

    /// Where the showroom's parts stand on `screen` ([`ShowroomLayout`]),
    /// the signs along the top laid out as `layout` has them while driving,
    /// its sign lettered `title`: that sign where the score's plate stands,
    /// as tall, and as wide as its lettering needs (its lettering smaller, if
    /// it must be, to stand clear of the U-turn sign); under it, where the
    /// spare life's sign and the "×2" stand, Unlockables' hint plate's place,
    /// and the handbook's page, down to its dots; the U-turn sign in the
    /// pause button's corner square; and low, at the foot, where the main
    /// menu's wheel stands, the wheel of the paints, leaving the car clear.
    /// The wheel shrinks, if it must, to fit the safe area's width, and under
    /// the hint, its height.
    fn showroom_layout(
        &self,
        screen: &Screen,
        layout: TopLayout,
        title: &str,
        unlocks: &Unlocks,
    ) -> ShowroomLayout {
        let tops = self.top_rects(HUD_SCORE_ROOM, layout, screen);
        let top = screen.scaled(screen.tuning.score * layout.score);
        let back = tops.pause;
        // The sign.
        let frame = HUD_SCORE_FRAME.scaled(top.ui);
        let room = 2.0 * (top.pt(HUD_SCORE_PAD[0]) + frame.edge());
        let tuned = Style::new(top.pt(HUD_SHOWROOM_PT), HUD_WHITE).tracked(HUD_TRACK_WORDMARK);
        let clear = back[0] - top.pt(HUD_DOUBLE_GAP) - tops.plate[0];
        let wide = self.width(title, tuned) + room;
        let sign_px = tuned.px * ((clear - room) / (wide - room)).min(1.0);
        let sign_w = wide.min(clear);
        let sign = [tops.plate[0], tops.plate[1], sign_w, tops.plate[3]];
        // The hint plate's place, under it, where the spare life's sign
        // stands: as tall as it.
        let square = tops.life[3];
        let hint = [
            sign[0],
            tops.life[1],
            self.paint_hint_width(&top, square, unlocks),
            square,
        ];
        // The wheel.
        let tuned = screen.scaled(screen.tuning.title);
        let margin = screen.pt(HUD_MARGIN);
        let [safe_left, safe_top, width, height] = screen.safe;
        let wide = tuned.scaled(((width - 2.0 * margin) / self.paints_band(&tuned)[0]).min(1.0));
        let under = hint[1] + hint[3] - safe_top + screen.pt(HUD_TITLE_GAP);
        let tall = |s: &Screen| self.wheel_height(HUD_PAINT_PT, s) + s.pt(HUD_MENU_BOTTOM);
        let s = wide.scaled(((height - under) / tall(&wide)).min(1.0));
        let [cx, _] = screen.centre();
        let wheel_top =
            safe_top + height - s.pt(HUD_MENU_BOTTOM) - self.wheel_height(HUD_PAINT_PT, &s);
        let paints =
            self.wheel_rects_wide(self.paints_band(&s)[0], HUD_PAINT_PT, cx, wheel_top, &s);
        // The handbook's page: under the sign, as wide as the safe area
        // allows up to its widest, down to its dots at the foot. The next
        // page stands just off the screen to its right.
        let page_w = (width - 2.0 * margin).min(s.pt(HUD_PAGE_WIDE));
        let dots = s.pt(HUD_PAGE_DOT);
        let page_top = sign[1] + sign[3] + s.pt(HUD_PAGE_GAP);
        let page_bottom = safe_top + height - margin - dots - s.pt(HUD_PAGE_GAP);
        let page = [
            cx - page_w * 0.5,
            page_top,
            page_w,
            (page_bottom - page_top).max(0.0),
        ];
        let pitch = (width + page_w) * 0.5 + safe_left.max(margin) + s.pt(HUD_PAGE_GAP);
        ShowroomLayout {
            screen: s,
            top,
            sign,
            sign_px,
            rects: ShowroomRects {
                paints,
                hint,
                page,
                pitch,
                back,
            },
        }
    }

    /// The showroom's signs ([`Self::showroom_layout`], the signs along the
    /// top as `layout` has them): its green sign, CARS or
    /// HANDBOOK by its room; in Unlockables, under it, while the paint shown
    /// is locked (with a best score of `best`), a yellow plate with the word
    /// hinting how to unlock it, and at the foot, the wheel of the paints,
    /// turned as `show`'s is ([`Self::paint_wheel`]); in the handbook, its
    /// pages, the one shown in its place ([`Self::handbook`]); and in the
    /// corner, the U-turn sign: a white regulatory sign, black bordered, its
    /// black arrow turning back.
    fn showroom(
        &self,
        screen: &Screen,
        layout: TopLayout,
        show: &Showroom,
        unlocks: &Unlocks,
        best: u64,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let title = room_title(show.room);
        let layout = self.showroom_layout(screen, layout, title, unlocks);
        let top = &layout.top;
        let frame = HUD_SCORE_FRAME.scaled(top.ui);
        self.signs
            .plate(layout.sign, frame, HUD_GREEN, HUD_WHITE, top.glow, emit);
        let legend = Style {
            px: layout.sign_px,
            ..Style::new(top.pt(HUD_SHOWROOM_PT), HUD_WHITE)
                .tracked(HUD_TRACK_WORDMARK)
                .glowing(top.glow)
        };
        let cap = self.cap_px(legend.px);
        let [x, y, w, h] = layout.sign;
        self.centred(title, x + w * 0.5, y + (h + cap) * 0.5, legend, emit);

        match show.room {
            Room::Unlockables => {
                if let Some(word) = unlocks.hint(show.shown, best) {
                    let plate = layout.rects.hint;
                    self.signs
                        .plate(plate, frame, HUD_YELLOW, HUD_INK, NO_GLOW, emit);
                    let legend = self.hint_legend(top);
                    let cap = self.cap_px(legend.px);
                    let [x, y, w, h] = plate;
                    self.centred(&word, x + w * 0.5, y + (h + cap) * 0.5, legend, emit);
                }
                self.paint_wheel(
                    layout.rects.paints,
                    &show.wheel,
                    unlocks,
                    best,
                    &layout.screen,
                    emit,
                );
            }
            Room::Handbook => self.handbook(&layout, &show.pager, emit),
        }
        self.u_turn_sign(layout.rects.back, screen, emit);
    }

    /// The handbook's pages ([`crate::handbook`]) where `pager` has them,
    /// each a page's pitch from the next, the one shown in the layout's page
    /// place ([`Self::page`]); and under them a dot for each, the one shown
    /// white and the rest faint.
    fn handbook(&self, layout: &ShowroomLayout, pager: &Pager, emit: &mut impl FnMut(OverlayQuad)) {
        let s = &layout.screen;
        let [x, y, w, h] = layout.rects.page;
        for (i, page) in PAGES.iter().enumerate() {
            // Only a page at least partly in its place: at rest, the shown
            // one alone.
            let offset = pager.offset(i);
            if offset.abs() > 0.999 {
                continue;
            }
            let rect = [x + offset * layout.rects.pitch, y, w, h];
            self.page(rect, page, i, s, emit);
        }
        let (d, gap) = (s.pt(HUD_PAGE_DOT), s.pt(HUD_PAGE_DOT_GAP));
        let n = pager.count() as f32;
        let row = n * d + (n - 1.0) * gap;
        let left = x + (w - row) * 0.5;
        let top = y + h + s.pt(HUD_PAGE_GAP);
        for i in 0..pager.count() {
            let alpha = if i == pager.page() { 1.0 } else { 0.4 };
            let dot = [left + i as f32 * (d + gap), top, d, d];
            self.signs
                .halo(dot, d * 0.5, [0.0, 0.0, 0.0, 0.35 * alpha], emit);
            self.signs
                .rounded_rect(dot, d * 0.5, [1.0, 1.0, 1.0, alpha], emit);
        }
    }

    /// The sizes of a handbook page's lettering at `screen`'s scale, times
    /// `k`: its section's, its title's, a rule's heading's and its words',
    /// and its foot's, in pixels.
    fn page_type(&self, screen: &Screen, k: f32) -> PageType {
        PageType {
            section: screen.pt(HUD_PAGE_SECTION_PT) * k,
            title: screen.pt(HUD_PAGE_TITLE_PT) * k,
            head: screen.pt(HUD_RULE_HEAD_PT) * k,
            words: screen.pt(HUD_RULE_PT) * k,
            foot: screen.pt(HUD_PAGE_FOOT_PT) * k,
            pad: screen.pt(HUD_PAGE_PAD) * k,
            gap: screen.pt(HUD_RULE_GAP) * k,
            sign_gap: screen.pt(HUD_RULE_SIGN_GAP) * k,
        }
    }

    /// Set `page` on paper `width` wide at type `t`, calling `place` for
    /// each piece of it in order, where it stands from the paper's top-left:
    /// the band across the top, each line of its title, each rule's sign and
    /// each of its lines; and returning how tall it all stands, down to the
    /// foot's baseline.
    fn set_page(
        &self,
        page: &Page,
        width: f32,
        t: &PageType,
        mut place: impl FnMut(Piece<'_>),
    ) -> f32 {
        let leading = HUD_RULE_LEADING;
        // The band: the section over its title, the title wrapped to fit;
        // set first, so the band can go under them.
        let section = Style::new(t.section, HUD_WHITE).tracked(HUD_TRACK_LABEL);
        let title = Style::new(t.title, HUD_WHITE).tracked(HUD_TRACK_BUTTON);
        let inner = width - 2.0 * t.pad;
        let mut lines = 0;
        self.each_line(page.title, title, inner, |_| lines += 1);
        let first = t.pad * 0.8 + self.cap_px(section.px);
        let band =
            first + self.cap_px(section.px) * 0.9 + lines as f32 * title.px * 1.15 + t.pad * 0.8;
        place(Piece::Band(band));
        let mut y = first;
        place(Piece::Text(page.section, [t.pad, y], section));
        y += self.cap_px(section.px) * 0.9;
        self.each_line(page.title, title, inner, |line| {
            y += title.px * 1.15;
            place(Piece::Text(line, [t.pad, y], title));
        });
        // The rules: a sign column, then the words.
        let words = Style::new(t.words, HUD_INK);
        let head = Style::new(t.head, HUD_GREEN).tracked(HUD_TRACK_BUTTON);
        let line = t.words * leading;
        let sign = HUD_RULE_SIGN * line;
        let column = t.pad + sign + t.sign_gap;
        let text_w = width - column - t.pad;
        let mut y = band + t.pad;
        for rule in page.rules {
            let top = y;
            if let Some(kind) = rule.sign {
                place(Piece::Sign(kind, [t.pad, top, sign, sign]));
            }
            let mut heading = StackStr::<48>::new();
            let _ = write!(heading, "{} {}", rule.number, rule.heading);
            let mut first = true;
            self.each_line(heading.as_str(), head, text_w, |text| {
                y += if first {
                    self.cap_px(head.px)
                } else {
                    t.head * 1.2
                };
                first = false;
                place(Piece::Text(text, [column, y], head));
            });
            y += t.head * 0.55;
            self.each_line(rule.text, words, text_w, |text| {
                y += line;
                place(Piece::Text(text, [column, y], words));
            });
            y = y.max(top + sign) + t.gap;
        }
        y + self.cap_px(t.foot)
    }

    /// A handbook page at `rect`: `page`, the `number`th, set on paper at
    /// `screen`'s scale, its type as big as fits, from [`HUD_PAGE_MOST`]
    /// times its size down to [`HUD_PAGE_LEAST`]: its section in a green band across
    /// the top, its rules each beside its sign, and at its foot, in grey, the
    /// handbook's name and which page of how many it is.
    fn page(
        &self,
        rect: [f32; 4],
        page: &Page,
        number: usize,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let [x, y, w, h] = rect;
        let fits = |k: f32| {
            let t = self.page_type(screen, k);
            self.set_page(page, w, &t, |_| {}) + t.pad <= h
        };
        let mut k = HUD_PAGE_MOST;
        while k > HUD_PAGE_LEAST && !fits(k) {
            k = (k * 0.95).max(HUD_PAGE_LEAST);
        }
        let t = self.page_type(screen, k);
        let radius = screen.pt(6.0);
        self.signs.halo(rect, radius, [0.0, 0.0, 0.0, 0.35], emit);
        self.signs.rounded_rect(rect, radius, HUD_PAPER, emit);
        self.set_page(page, w, &t, |piece| match piece {
            Piece::Band(bottom) => {
                self.signs
                    .rounded_rect([x, y, w, bottom], radius, HUD_GREEN, emit);
                // Square under the band's lower corners.
                let corner = radius.min(bottom);
                self.signs
                    .fill([x, y + bottom - corner, w, corner], HUD_GREEN, emit);
            }
            Piece::Text(text, [dx, dy], style) => self.text(text, [x + dx, y + dy], style, emit),
            Piece::Sign(kind, [dx, dy, sw, sh]) => {
                self.rule_sign(kind, [x + dx, y + dy, sw, sh], screen, emit);
            }
        });
        // The foot.
        let foot = Style::new(t.foot, HUD_PAGE_GREY).tracked(HUD_TRACK_LABEL);
        let baseline = y + h - t.pad;
        self.text("DRIVER'S HANDBOOK", [x + t.pad, baseline], foot, emit);
        let mut of = StackStr::<24>::new();
        let _ = write!(of, "PAGE {} OF {}", number + 1, PAGES.len());
        let of_w = self.width(of.as_str(), foot);
        self.text(of.as_str(), [x + w - t.pad - of_w, baseline], foot, emit);
    }

    /// Call `line` with each line of `text` set in `style` and broken
    /// between words to fit `width` (a word wider than it on a line of its
    /// own).
    fn each_line<'t>(
        &self,
        text: &'t str,
        style: Style,
        width: f32,
        mut line: impl FnMut(&'t str),
    ) {
        let mut start = 0;
        let mut end = 0;
        for (at, _) in text
            .match_indices(' ')
            .chain(std::iter::once((text.len(), "")))
        {
            if end > start && self.width(&text[start..at], style) > width {
                line(&text[start..end]);
                start = end + 1;
            }
            end = at;
        }
        if start < text.len() {
            line(&text[start..]);
        }
    }

    /// The road sign `kind` filling the square `rect`, as the game draws it.
    fn rule_sign(
        &self,
        kind: Sign,
        rect: [f32; 4],
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let [x, y, side, _] = rect;
        let centre = [x + side * 0.5, y + side * 0.5];
        let frame = HUD_DOUBLE_FRAME.scaled(screen.ui);
        let plate = |fill: [f32; 4], border: [f32; 4], emit: &mut dyn FnMut(OverlayQuad)| {
            let mut emit = |q| emit(q);
            self.signs
                .plate(rect, frame, fill, border, NO_GLOW, &mut emit);
        };
        let same = |c: [f32; 4]| c;
        let inner = [x + side * 0.14, y + side * 0.14];
        let box_size = [side * 0.72, side * 0.72];
        let wide_at = [x + side * 0.08, y + side * 0.2];
        let wide_box = [side * 0.84, side * 0.56];
        match kind {
            Sign::Double => {
                plate(HUD_WHITE, HUD_INK, emit);
                let digit = Style::new(side * 0.62, HUD_INK);
                let cap = self.cap_px(digit.px);
                let times = cap * 0.72;
                let between = cap * 0.1;
                let total = times + between + self.width("2", digit);
                let left = x + (side - total) * 0.5;
                self.signs
                    .times([left + times * 0.5, centre[1]], times, HUD_INK, emit);
                self.text(
                    "2",
                    [left + times + between, centre[1] + cap * 0.5],
                    digit,
                    emit,
                );
            }
            Sign::Stop => self.stop_sign(rect, NO_GLOW, emit),
            Sign::Needle => {
                plate(HUD_WHITE, HUD_INK, emit);
                self.bonus_picture(BonusKind::Needle, inner, box_size, HUD_INK, &same, emit);
            }
            Sign::Crash => {
                plate(HUD_YELLOW, HUD_INK, emit);
                self.signs.picture(
                    Picture::Burst,
                    [x + side * 0.7, centre[1]],
                    side * 0.6,
                    HUD_BURST,
                    emit,
                );
                self.car_picture(
                    [x + side * 0.42, y + side * 0.56],
                    side * 0.66,
                    HUD_INK,
                    false,
                    emit,
                );
            }
            Sign::Exit => {
                plate(HUD_GREEN, HUD_WHITE, emit);
                self.signs
                    .arrow(centre, side * 0.55, Arrow::UpRight, HUD_WHITE, emit);
            }
            Sign::Slippery => {
                self.signs
                    .picture(Picture::Diamond, centre, side, HUD_YELLOW, emit);
                for picture in [Picture::DiamondBorder, Picture::SkidCar, Picture::SkidMarks] {
                    self.signs.picture(picture, centre, side, HUD_INK, emit);
                }
            }
            Sign::Police => {
                plate(HUD_YELLOW, HUD_INK, emit);
                self.car_picture(
                    [centre[0], y + side * 0.6],
                    side * 0.72,
                    HUD_INK,
                    true,
                    emit,
                );
            }
            Sign::Evaded => {
                plate(HUD_YELLOW, HUD_INK, emit);
                self.bonus_picture(BonusKind::Evaded, wide_at, wide_box, HUD_INK, &same, emit);
            }
            Sign::Rival => {
                plate(HUD_INK, HUD_YELLOW, emit);
                let (at, size) = ([centre[0], y + side * 0.58], side * 0.72);
                self.car_picture(at, size, HUD_YELLOW, false, emit);
                self.signs.picture(Picture::Stripe, at, size, HUD_INK, emit);
            }
            Sign::Life => {
                self.round_sign(rect, HUD_BLUE, HUD_WHITE, NO_GLOW, screen, emit);
                self.signs
                    .cross(centre, side * HUD_LIFE_CROSS, HUD_WHITE, emit);
            }
        }
    }

    /// The wheel of the car's paints at `rects`, turned as `wheel` is: its
    /// band highlighted as a menu's button is, and round it each paint as a
    /// ribbon, in its bodywork's colour with one stripe along it in its
    /// stripes', edged in white, smaller and fainter round from the band. A
    /// hidden one still locked, with a best score of `best`, stands as its
    /// name ([`HIDDEN_PAINT`]) instead.
    fn paint_wheel(
        &self,
        rects: WheelRects,
        wheel: &Wheel,
        unlocks: &Unlocks,
        best: u64,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        self.wheel_band(rects.band, screen, emit);
        let band = rects.band;
        let [cx, middle] = [band[0] + band[2] * 0.5, band[1] + band[3] * 0.5];
        let high = band[3] * HUD_RIBBON_HIGH;
        for (i, paint) in CAR_PAINTS.iter().enumerate() {
            let (down, size, opaque) = place(wheel.offset(i));
            if opaque <= 0.0 || size <= 0.0 {
                continue;
            }
            let y = middle + down * rects.spacing;
            if unlocks.hidden(i, best) {
                let mut shadow = HUD_BUTTON_SHADOW;
                shadow[3] *= opaque;
                let style = Style::new(screen.pt(HUD_PAINT_PT) * size, [1.0, 1.0, 1.0, opaque])
                    .tracked(HUD_TRACK_BUTTON)
                    .glowing(shadow);
                let cap = self.cap_px(style.px);
                self.centred(HIDDEN_PAINT, cx, y + cap * 0.5, style, emit);
                continue;
            }
            let (body, stripe) = paint.swatch();
            let h = high * size;
            self.ribbon(
                [cx, y],
                [h * HUD_RIBBON_LONG, h],
                body,
                stripe,
                opaque,
                emit,
            );
        }
    }

    /// A paint's ribbon `size` (`[w, h]`) centred on `centre`: a rounded bar
    /// of `body` with one stripe of `stripe` along its middle, edged in
    /// white over a soft shadow, `opaque`.
    fn ribbon(
        &self,
        centre: [f32; 2],
        size: [f32; 2],
        body: [u8; 3],
        stripe: [u8; 3],
        opaque: f32,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let [w, h] = size;
        let ribbon = [centre[0] - w * 0.5, centre[1] - h * 0.5, w, h];
        let radius = h * 0.25;
        let mut shadow = HUD_BUTTON_SHADOW;
        shadow[3] *= opaque;
        self.signs.halo(ribbon, radius, shadow, emit);
        self.signs
            .rounded_rect(ribbon, radius, paint_colour(body, opaque), emit);
        let thick = h * HUD_RIBBON_STRIPE;
        self.signs.fill(
            [ribbon[0], centre[1] - thick * 0.5, w, thick],
            paint_colour(stripe, opaque),
            emit,
        );
        self.signs
            .outline(ribbon, radius, [1.0, 1.0, 1.0, 0.9 * opaque], emit);
    }

    /// The U-turn sign filling `rect`: a white regulatory sign, its corners
    /// rounded and its border black, as the ×2 sign is, and on it the black
    /// arrow of a U-turn.
    fn u_turn_sign(&self, rect: [f32; 4], screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let frame = HUD_DOUBLE_FRAME.scaled(screen.ui);
        self.signs
            .plate(rect, frame, HUD_WHITE, HUD_INK, screen.glow, emit);
        let side = rect[2].min(rect[3]) - 2.0 * frame.edge();
        let centre = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        self.signs
            .picture(Picture::UTurn, centre, side * HUD_U_TURN, HUD_INK, emit);
    }

    /// Stick Shift Engine's logo, `alpha` opaque, in the middle of the safe
    /// area: as wide as [`TITLE_ENGINE_SIZE`] of its shorter side, and no
    /// wider than [`TITLE_ENGINE_MOST`] of its width.
    fn engine_logo(&self, screen: &Screen, alpha: f32, emit: &mut impl FnMut(OverlayQuad)) {
        let [_, _, width, height] = screen.safe;
        let [w, h] = self.engine_logo.size.map(|px| px.max(1) as f32);
        let wide = (width.min(height) * TITLE_ENGINE_SIZE).min(width * TITLE_ENGINE_MOST);
        let tall = wide * h / w;
        let [cx, cy] = screen.centre();
        emit(OverlayQuad {
            rect: [cx - wide * 0.5, cy - tall * 0.5, wide, tall],
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [1.0, 1.0, 1.0, alpha],
            fill: OverlayFill::Textured(self.engine_logo.texture),
        });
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

    /// The score plate's size, `[w, h]` in pixels, for `score` on `screen`
    /// (as the score's tuning and the layout scale it).
    fn plate_size(&self, score: u64, screen: &Screen) -> [f32; 2] {
        let frame = HUD_SCORE_FRAME.scaled(screen.ui);
        let label = Style::new(screen.pt(HUD_SCORE_LABEL_PT), HUD_WHITE).tracked(HUD_TRACK_LABEL);
        let value = Style::new(screen.pt(HUD_SCORE_PT), HUD_WHITE);
        let [pad_x, pad_y] = HUD_SCORE_PAD.map(|p| screen.pt(p));
        let content_w = self
            .width(number(score).as_str(), value)
            .max(self.width(HUD_SCORE_MIN_DIGITS, value))
            .max(self.width("SCORE", label));
        let edge = frame.edge();
        [
            content_w + 2.0 * (pad_x + edge),
            self.cap_px(label.px)
                + screen.pt(HUD_SCORE_GAP)
                + self.cap_px(value.px)
                + 2.0 * (pad_y + edge),
        ]
    }

    /// The height of the score plate (and of each of the two signs under it,
    /// and in the top right, of the pause button, the square beside it and
    /// the alert sign) on `screen`: half the side of the square each corner's
    /// signs stand in, less the gap ([`HudAssets::top_rects`]). The square is
    /// as wide as the score plate needs, or the wider of the alert signs, so
    /// the two corners stand the same.
    fn row_height(&self, screen: &Screen) -> f32 {
        let [w, h] = self.plate_size(HUD_SCORE_ROOM, screen);
        let alert = self
            .alert_width(HUD_CHASE_LABEL, HUD_CHASE_LEGEND, screen)
            .max(self.alert_width(HUD_RAGE_LABEL, HUD_RAGE_LEGEND, screen));
        let gap = screen.pt(HUD_DOUBLE_GAP);
        (w.max(alert).max(2.0 * h + gap) - gap) * 0.5
    }

    /// An alert sign's width on `screen`, the wider of its label and legend
    /// and its padding.
    fn alert_width(&self, label: &str, legend: &str, screen: &Screen) -> f32 {
        let frame = HUD_CHASE_FRAME.scaled(screen.ui);
        let label_style =
            Style::new(screen.pt(HUD_SCORE_LABEL_PT), HUD_WHITE).tracked(HUD_TRACK_LABEL);
        let legend_style = Style::new(screen.pt(HUD_SCORE_PT), HUD_WHITE);
        self.width(label, label_style)
            .max(self.width(legend, legend_style))
            + 2.0 * (screen.pt(HUD_CHASE_PAD) + frame.edge())
    }

    /// Where the signs along the top stand under `layout`, for `score` on
    /// `screen`: in the top-left corner of the safe area a square of the
    /// score's plate over the spare life's sign and the "×2" sign (each a
    /// square, side by side, each in a place of its own); and in the top
    /// right its mirror, the same size, two squares (one kept free, then the
    /// pause button in the corner) over the alert sign.
    fn top_rects(&self, score: u64, layout: TopLayout, screen: &Screen) -> TopRects {
        let alert_screen = &screen.scaled(screen.tuning.score * layout.alert);
        let screen = &screen.scaled(screen.tuning.score * layout.score);
        // A square: the plate across its top, and under it the two signs, two
        // squares a gap apart, as wide together as the plate and as tall. Its
        // side is what the plate needs for the score room is kept for, or its
        // two signs at the plate's height side by side, if more; so it stands
        // the same however the score climbs.
        let _ = score;
        let margin = screen.pt(HUD_MARGIN);
        let gap = screen.pt(HUD_DOUBLE_GAP);
        let square = self.row_height(screen);
        let side = 2.0 * square + gap;
        let plate = [
            screen.safe[0] + margin,
            screen.safe[1] + margin,
            side,
            square,
        ];
        let row_y = plate[1] + square + gap;
        let life = [plate[0], row_y, square, square];
        let double = [plate[0] + square + gap, row_y, square, square];
        // The top right, the same square turned over: two squares a gap
        // apart (the pause button in the corner) over the alert sign.
        let gap = alert_screen.pt(HUD_DOUBLE_GAP);
        let square = self.row_height(alert_screen);
        let side = 2.0 * square + gap;
        let margin = alert_screen.pt(HUD_MARGIN);
        let right = alert_screen.safe[0] + alert_screen.safe[2] - margin;
        let top = alert_screen.safe[1] + margin;
        TopRects {
            plate,
            life,
            double,
            spare: [right - side, top, square, square],
            pause: [right - square, top, square, square],
            alert: [right - side, top + square + gap, side, square],
        }
    }

    /// Whether the score's signs stand within the safe area and clear of
    /// the `road` (if known), under `layout`.
    fn score_fits(&self, layout: TopLayout, road: Option<RoadView>, screen: &Screen) -> bool {
        let r = self.top_rects(HUD_SCORE_ROOM, layout, screen);
        let clear = screen.pt(HUD_ROAD_CLEAR);
        let lefts = [r.plate, r.life, r.double];
        let [x, y, w, h] = screen.safe;
        lefts
            .iter()
            .all(|q| q[0] + q[2] <= x + w && q[1] + q[3] <= y + h)
            && road.is_none_or(|road| lefts.iter().all(|q| road.clear_of(*q, true, clear)))
    }

    /// Whether the top right's signs (the pause button, the square beside
    /// it and the alert sign) stand within the safe area, clear of the
    /// score's signs and of the `road` (if known), under `layout`.
    fn alert_fits(&self, layout: TopLayout, road: Option<RoadView>, screen: &Screen) -> bool {
        let r = self.top_rects(HUD_SCORE_ROOM, layout, screen);
        let clear = screen.pt(HUD_ROAD_CLEAR);
        let past = [r.plate, r.life, r.double]
            .iter()
            .map(|q| q[0] + q[2])
            .fold(0.0, f32::max)
            + screen.pt(HUD_DOUBLE_GAP);
        let [x, y, _, h] = screen.safe;
        [r.spare, r.pause, r.alert].iter().all(|q| {
            q[0] >= past.max(x)
                && q[1] + q[3] <= y + h
                && road.is_none_or(|road| road.clear_of(*q, false, clear))
        })
    }

    /// How big the signs along the top stand on `screen` ([`TopLayout`]),
    /// with the road where it runs at rest down a straight road
    /// (`road`, called only if the screen is new): the score's as big as
    /// keeps them clear of it, then the alert sign as big as keeps it clear
    /// of it and of them. Worked out once for a screen, and again only when
    /// it changes.
    fn top_layout(
        &self,
        key: ScreenKey,
        road: impl FnOnce() -> Option<RoadView>,
        screen: &Screen,
    ) -> TopLayout {
        if let Some((was, layout)) = self.layout.get() {
            if was == key {
                return layout;
            }
        }
        let road = road();
        let score = TopLayout::scales()
            .find(|&score| {
                self.score_fits(
                    TopLayout {
                        score,
                        alert: HUD_FIT_LEAST,
                    },
                    road,
                    screen,
                )
            })
            .unwrap_or(HUD_FIT_LEAST);
        let alert = TopLayout::scales()
            .find(|&alert| self.alert_fits(TopLayout { score, alert }, road, screen))
            .unwrap_or(HUD_FIT_LEAST);
        let layout = TopLayout { score, alert };
        self.layout.set(Some((key, layout)));
        layout
    }

    /// The live score on its plate in the top-left of the safe area; in a row
    /// under it, the spare life's sign while `life` (the lives held, and how
    /// far up its sign is) has it up, and beside that (or in its place), the
    /// "×2" sign if `doubled`; all as big as `layout` has them.
    fn score_plate(
        &self,
        score: u64,
        doubled: bool,
        life: (u32, f32),
        layout: TopLayout,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let rects = self.top_rects(score, layout, screen);
        let screen = &screen.scaled(screen.tuning.score * layout.score);
        let frame = HUD_SCORE_FRAME.scaled(screen.ui);
        let label = Style::new(screen.pt(HUD_SCORE_LABEL_PT), HUD_WHITE)
            .tracked(HUD_TRACK_LABEL)
            .glowing(screen.glow);
        let value = Style::new(screen.pt(HUD_SCORE_PT), HUD_WHITE).glowing(screen.glow);
        let pad_x = screen.pt(HUD_SCORE_PAD[0]);
        let gap = screen.pt(HUD_SCORE_GAP);
        let digits = number(score);
        let (label_cap, value_cap) = (self.cap_px(label.px), self.cap_px(value.px));
        let edge = frame.edge();
        let plate = rects.plate;
        self.signs
            .plate(plate, frame, HUD_GREEN, HUD_WHITE, screen.glow, emit);

        // The label over the score, the two set as a block in the plate's
        // middle, from its left.
        let x = plate[0] + edge + pad_x;
        let label_baseline = plate[1] + (plate[3] - label_cap - gap - value_cap) * 0.5 + label_cap;
        self.text("SCORE", [x, label_baseline], label, emit);
        self.text(
            digits.as_str(),
            [x, label_baseline + gap + value_cap],
            value,
            emit,
        );
        // Under the plate, each in its own place: the spare life's sign on
        // the left, the "×2" on the right.
        let (lives, shown) = life;
        if shown > 0.0 {
            self.life_sign(rects.life, lives, shown, screen, emit);
        }
        if doubled {
            self.double_sign(rects.double, screen, emit);
        }
    }

    /// The spare life's sign, `shown` of the way up (`0` gone, `1` there),
    /// filling `rect` (a square under the score plate): a round blue
    /// motorist-services sign, a white border and a white cross, and holding
    /// more than one life, how many beside the cross.
    fn life_sign(
        &self,
        rect: [f32; 4],
        lives: u32,
        shown: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let shown = shown.clamp(0.0, 1.0);
        let fade = |mut color: [f32; 4]| {
            color[3] *= shown;
            color
        };
        let digit = Style::new(screen.pt(HUD_SCORE_PT) * 0.75, fade(HUD_WHITE));
        let count = (lives > 1).then(|| number(u64::from(lives)));
        // The cross, and a count beside it if there is one, both within the
        // circle: the cross smaller to make room.
        let full = rect[3] * HUD_LIFE_CROSS;
        let count_w = count
            .as_ref()
            .map_or(0.0, |n| self.width(n.as_str(), digit));
        let cross = if count.is_some() {
            (full - count_w).clamp(full * 0.5, full) / 1.2
        } else {
            full
        };
        let between = cross * 0.2;
        let extra = count.as_ref().map_or(0.0, |_| between + count_w);
        let mut glow = screen.glow;
        glow[3] *= shown;
        self.round_sign(rect, fade(HUD_BLUE), fade(HUD_WHITE), glow, screen, emit);
        let left = rect[0] + (rect[2] - cross - extra) * 0.5;
        let middle = rect[1] + rect[3] * 0.5;
        self.signs
            .cross([left + cross * 0.5, middle], cross, fade(HUD_WHITE), emit);
        if let Some(n) = count {
            let cap = self.cap_px(digit.px);
            self.text(
                n.as_str(),
                [left + cross + between, middle + cap * 0.5],
                digit,
                emit,
            );
        }
    }

    /// A round sign filling `rect` (a square): a disc of `fill`, its border
    /// in `border`, the "×2" sign's, inset from its edge, glowing `glow`.
    fn round_sign(
        &self,
        rect: [f32; 4],
        fill: [f32; 4],
        border: [f32; 4],
        glow: [f32; 4],
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        // A plate whose corners' radius is half its side is a disc.
        let frame = SignFrame {
            radius: rect[2].min(rect[3]) * 0.5,
            ..HUD_DOUBLE_FRAME.scaled(screen.ui)
        };
        self.signs.plate(rect, frame, fill, border, glow, emit);
    }

    /// The "×2" sign while the score counts double, filling `rect` (a square
    /// under the score plate, beside the spare life's): a white regulatory
    /// sign, a black border and a black "×2" the size of the score's digits.
    fn double_sign(&self, rect: [f32; 4], screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let frame = HUD_DOUBLE_FRAME.scaled(screen.ui);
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
    /// top-right corner of the safe area, under the pause button and the
    /// square beside it: an alert plaque as wide as the two and as tall as the
    /// score plate opposite it, its small label over its large legend, and on
    /// its top edge, if it has them, two beacons, red and blue, the lit one
    /// glowing. As it comes up it rises into place and fades in.
    fn alert_sign(
        &self,
        shown: f32,
        sign: AlertSign,
        layout: TopLayout,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let shown = shown.clamp(0.0, 1.0);
        let fade = |mut color: [f32; 4]| {
            color[3] *= shown;
            color
        };
        let place = self.top_rects(HUD_SCORE_ROOM, layout, screen).alert;
        let screen = &screen.scaled(screen.tuning.score * layout.alert);
        let frame = HUD_CHASE_FRAME.scaled(screen.ui);
        let label =
            Style::new(screen.pt(HUD_SCORE_LABEL_PT), fade(sign.ink)).tracked(HUD_TRACK_LABEL);
        let legend = Style::new(screen.pt(HUD_SCORE_PT), fade(sign.ink));
        let gap = screen.pt(HUD_SCORE_GAP);
        let (label_cap, legend_cap) = (self.cap_px(label.px), self.cap_px(legend.px));
        let (label_w, legend_w) = (
            self.width(sign.label, label),
            self.width(sign.legend, legend),
        );
        // Under the pause button and the square beside it, as wide as the
        // two: it rises into its place as it comes up.
        let ease = shown * shown * (3.0 - 2.0 * shown);
        let rise = (1.0 - ease) * screen.pt(HUD_CHASE_DROP);
        let plate = [place[0], place[1] + rise, place[2], place[3]];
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

    /// The slippery road sign, `shown` of the way up (`0` gone, `1` there),
    /// in the square beside the pause button under `layout`: a yellow warning
    /// diamond filling it, a black border inset from its edge, and on it a car
    /// from behind, skidding, its two wavy tracks behind it. As it comes up it
    /// rises into place and fades in, as the alert sign does.
    fn slippery_sign(
        &self,
        shown: f32,
        layout: TopLayout,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let shown = shown.clamp(0.0, 1.0);
        let fade = |mut color: [f32; 4]| {
            color[3] *= shown;
            color
        };
        let rect = self.top_rects(HUD_SCORE_ROOM, layout, screen).spare;
        let screen = &screen.scaled(screen.tuning.score * layout.alert);
        let ease = shown * shown * (3.0 - 2.0 * shown);
        let rise = (1.0 - ease) * screen.pt(HUD_CHASE_DROP);
        let side = rect[2].min(rect[3]);
        let centre = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5 + rise];
        self.signs
            .picture(Picture::Diamond, centre, side, fade(HUD_YELLOW), emit);
        for picture in [Picture::DiamondBorder, Picture::SkidCar, Picture::SkidMarks] {
            self.signs
                .picture(picture, centre, side, fade(HUD_INK), emit);
        }
    }

    /// The pause button, in the top right's corner square under `layout`: a
    /// stop sign, a red octagon filling the square, its white border inset
    /// from its edge, and on it STOP in white, glowing as the night has the
    /// signs' lettering glow.
    /// The touch controls where they stand (`layout`), as they are drawn this
    /// moment (`shown`): the brake pedal and the gas in the bottom-left, each
    /// as far down as it is, and the steering wheel in the bottom-right,
    /// turned as far as it is.
    fn controls(&self, layout: &ControlsLayout, shown: Shown, emit: &mut impl FnMut(OverlayQuad)) {
        if layout.size <= 0.0 {
            return;
        }
        self.pedal(layout.brake, layout.size, shown.brake, false, emit);
        self.pedal(layout.gas, layout.size, shown.gas, true, emit);
        self.steering_wheel(layout.centre, layout.radius(), shown.wheel, emit);
    }

    /// A pedal standing on `rect` (the floor under it), the controls `size`
    /// pixels, `down` of the way pressed (`0` up, `1` all the way down): its
    /// shadow on the floor, and over it its face, lifted off the floor let
    /// go and tipping away as it goes down (its top coming down, its foot
    /// staying), graphite edged in white, the edging turning warning yellow
    /// and the face darkening as it goes down. On the face, its treads:
    /// running `along` it (the gas's) or across it (the brake's).
    fn pedal(
        &self,
        rect: [f32; 4],
        size: f32,
        down: f32,
        along: bool,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let down = down.clamp(0.0, 1.0);
        let [x, y, w, h] = rect;
        let radius = 0.22 * w.min(h);
        self.signs
            .rounded_rect(rect, radius, HUD_CONTROL_SHADOW, emit);
        let lift = size * PEDAL_LIFT * (1.0 - down);
        let drop = h * PEDAL_TRAVEL * down;
        let pinch = w * 0.03 * down;
        let face = [x + pinch, y + drop - lift, w - 2.0 * pinch, h - drop];
        let edge = (size * 0.018).max(1.0);
        self.signs
            .rounded_rect(face, radius, mix(HUD_WHITE, HUD_YELLOW, down), emit);
        let body = inset(face, edge);
        let shade = 1.0 - 0.3 * down;
        let [r, g, b, a] = HUD_CONTROL_BODY;
        self.signs.rounded_rect(
            body,
            (radius - edge).max(0.0),
            [r * shade, g * shade, b * shade, a],
            emit,
        );
        // The treads, standing in from the face's edge.
        let [bx, by, bw, bh] = inset(body, 0.16 * body[2].min(body[3]));
        let (count, thick) = if along { (3, 0.16) } else { (4, 0.12) };
        let span = if along { bw } else { bh };
        let bar = span * thick;
        let step = (span - bar) / (count - 1) as f32;
        for i in 0..count {
            let at = i as f32 * step;
            let tread = if along {
                [bx + at, by, bar, bh]
            } else {
                [bx, by + at, bw, bar]
            };
            self.signs
                .rounded_rect(tread, bar * 0.5, HUD_CONTROL_TREAD, emit);
        }
    }

    /// The steering wheel, its rim `radius` pixels round `centre`, turned
    /// `turn` of full lock ([`WHEEL_LOCK_DEG`]), right positive: its rim,
    /// its hub (a guide-green badge on it) and three spokes out to the rim,
    /// left, right and down, and at the top of its rim a yellow mark, graphite
    /// edged in white. Discs and a rim, the same at any turn: each spoke a row
    /// of discs, tapering from the hub out, and the mark three, placed by the
    /// turn.
    fn steering_wheel(
        &self,
        centre: [f32; 2],
        radius: f32,
        turn: f32,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let edge = radius * RIM_EDGE;
        let turned = (turn.clamp(-1.0, 1.0) * WHEEL_LOCK_DEG).to_radians();
        // `r` out from the centre at `angle` clockwise from the top.
        let at = |angle: f32, r: f32| {
            let (sin, cos) = angle.sin_cos();
            [centre[0] + r * sin, centre[1] - r * cos]
        };
        let spokes = [90.0f32, -90.0, 180.0].map(|deg| turned + deg.to_radians());
        let (from, to) = (0.22 * radius, (1.0 - 0.5 * RIM_STROKE) * radius);
        let (thick, thin) = (0.14 * radius, 0.085 * radius);
        // Close enough together that a row of discs reads as one bar.
        let gap = (1.8 * thin.max(1.0).sqrt()).max(1.0);
        let discs = ((to - from) / gap).ceil().max(1.0) as usize;
        let spoke = |angle: f32, grow: f32, color: [f32; 4], emit: &mut dyn FnMut(OverlayQuad)| {
            for i in 0..=discs {
                let t = i as f32 / discs as f32;
                let r = thick + (thin - thick) * t;
                self.signs.disc(
                    at(angle, from + (to - from) * t),
                    r + grow,
                    color,
                    &mut |q| emit(q),
                );
            }
        };
        let hub = 0.3 * radius;
        // The white edging under everything, so it only shows round the
        // whole wheel's outline...
        for &angle in &spokes {
            spoke(angle, edge, HUD_WHITE, &mut |q| emit(q));
        }
        self.signs.rim_edge(centre, radius, HUD_WHITE, emit);
        self.signs.disc(centre, hub + edge, HUD_WHITE, emit);
        // ...then the wheel over it...
        for &angle in &spokes {
            spoke(angle, 0.0, HUD_CONTROL_TREAD, &mut |q| emit(q));
        }
        self.signs.rim(centre, radius, HUD_CONTROL_BODY, emit);
        self.signs.disc(centre, hub, HUD_CONTROL_BODY, emit);
        // ...and on it the hub's badge and the mark at the rim's top.
        self.signs.disc(centre, 0.6 * hub + edge, HUD_WHITE, emit);
        self.signs.disc(centre, 0.6 * hub, HUD_GREEN, emit);
        let mark = 0.5 * RIM_STROKE * radius * 0.9;
        let mid = (1.0 - 0.5 * RIM_STROKE) * radius;
        for deg in [-2.2f32, 0.0, 2.2] {
            self.signs
                .disc(at(turned + deg.to_radians(), mid), mark, HUD_YELLOW, emit);
        }
    }

    fn pause_button(&self, layout: TopLayout, screen: &Screen, emit: &mut impl FnMut(OverlayQuad)) {
        let rect = self.top_rects(HUD_SCORE_ROOM, layout, screen).pause;
        self.stop_sign(rect, screen.glow, emit);
    }

    /// A stop sign filling `rect`: a red octagon, its white border inset
    /// from its edge, and on it STOP in white, glowing `glow`.
    fn stop_sign(&self, rect: [f32; 4], glow: [f32; 4], emit: &mut impl FnMut(OverlayQuad)) {
        let side = rect[2].min(rect[3]);
        let centre = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        self.signs
            .picture(Picture::Octagon, centre, side, HUD_STOP_RED, emit);
        self.signs
            .picture(Picture::OctagonBorder, centre, side, HUD_WHITE, emit);
        // STOP across its middle, as wide as its share of the side.
        let unit = self.width("STOP", Style::new(1.0, HUD_WHITE).tracked(HUD_TRACK_STOP));
        let legend = Style::new(side * HUD_STOP_WORD / unit.max(f32::EPSILON), HUD_WHITE)
            .tracked(HUD_TRACK_STOP)
            .glowing(glow);
        let cap = self.cap_px(legend.px);
        self.centred("STOP", centre[0], centre[1] + cap * 0.5, legend, emit);
    }

    /// A bonus's sign, for `points` paid for `kind`: a sign with rounded
    /// corners, a picture of what it was paid for and "+points" beside it,
    /// centred over `anchor` and risen `rise` pixels from it, drawn at
    /// `alpha`. Threading the needle a white sign, a needle and red thread;
    /// getting away from the cops a yellow one, a police car and an arrow
    /// sweeping past it; a cop crashed a yellow one, a police car in a crash's
    /// burst; the rival crashed a black one lettered in yellow, its car (in
    /// yellow, its stripe black: the rival's turned inside out) in a burst.
    #[allow(clippy::too_many_arguments)]
    fn bonus_sign(
        &self,
        points: u32,
        kind: BonusKind,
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
        let (fill, ink) = match kind {
            BonusKind::Needle | BonusKind::Life => (HUD_WHITE, HUD_INK),
            BonusKind::Evaded | BonusKind::CopCrash => (HUD_YELLOW, HUD_INK),
            BonusKind::RivalCrash => (HUD_INK, HUD_YELLOW),
        };
        let mut legend = StackStr::<24>::new();
        let _ = write!(legend, "+{points}");
        let frame = HUD_BONUS_FRAME.scaled(screen.ui);
        let style = Style::new(screen.pt(HUD_BONUS_PT), fade(ink));
        let [pad_x, pad_y] = HUD_BONUS_PAD.map(|p| screen.pt(p));
        let edge = frame.edge();
        let cap = self.cap_px(style.px);
        let icon = cap * HUD_BONUS_ICON;
        // A car's picture is wide: half as wide again as it is tall.
        let picture_w = match kind {
            BonusKind::Needle | BonusKind::Life => icon,
            _ => icon * 1.5,
        };
        let gap = screen.pt(HUD_BONUS_ICON_GAP);
        let text_w = self.width(legend.as_str(), style);
        let width = picture_w + gap + text_w + 2.0 * (pad_x + edge);
        let height = icon + 2.0 * (pad_y * 0.5 + edge);
        let rect = [
            anchor[0] - width * 0.5,
            anchor[1] - rise - height,
            width,
            height,
        ];
        let glow = if fill == HUD_WHITE {
            let mut glow = screen.glow;
            glow[3] *= alpha;
            glow
        } else {
            NO_GLOW
        };
        self.signs
            .plate(rect, frame, fade(fill), fade(ink), glow, emit);
        let box_at = [rect[0] + edge + pad_x, rect[1] + (height - icon) * 0.5];
        self.bonus_picture(kind, box_at, [picture_w, icon], ink, &fade, emit);
        let baseline = rect[1] + (height + cap) * 0.5;
        self.text(
            legend.as_str(),
            [box_at[0] + picture_w + gap, baseline],
            style,
            emit,
        );
    }

    /// The picture on a bonus's sign for `kind`, filling the box `size`
    /// (`[w, h]`) from `at` (its top-left corner), its lines in `ink`, each
    /// colour through `fade`.
    fn bonus_picture(
        &self,
        kind: BonusKind,
        at: [f32; 2],
        size: [f32; 2],
        ink: [f32; 4],
        fade: &impl Fn([f32; 4]) -> [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let [w, side] = size;
        let point = |x: f32, y: f32| [at[0] + w * x, at[1] + side * y];
        let signs = &self.signs;
        let car = |centre: [f32; 2],
                   size: f32,
                   body: [f32; 4],
                   police: bool,
                   emit: &mut dyn FnMut(OverlayQuad)| {
            let mut emit = |q| emit(q);
            self.car_picture_faded(centre, size, body, police, fade, &mut emit);
        };
        match kind {
            BonusKind::Needle | BonusKind::Life => {
                let middle = point(0.5, 0.5);
                signs.picture(Picture::Needle, middle, side, fade(ink), emit);
                signs.picture(Picture::Thread, middle, side, fade(HUD_THREAD), emit);
            }
            BonusKind::Evaded => {
                car(point(0.36, 0.72), w * 0.66, ink, true, emit);
                signs.picture(
                    Picture::Swoosh,
                    point(0.58, 0.4),
                    side * 1.05,
                    fade(ink),
                    emit,
                );
            }
            BonusKind::CopCrash | BonusKind::RivalCrash => {
                let rival = kind == BonusKind::RivalCrash;
                signs.picture(
                    Picture::Burst,
                    point(0.8, 0.5),
                    side * 0.95,
                    fade(HUD_BURST),
                    emit,
                );
                let (centre, size) = (point(0.42, 0.56), w * 0.8);
                car(centre, size, ink, !rival, emit);
                if rival {
                    let stripe = if ink == HUD_YELLOW {
                        HUD_INK
                    } else {
                        HUD_YELLOW
                    };
                    signs.picture(Picture::Stripe, centre, size, fade(stripe), emit);
                }
            }
        }
    }

    /// A car, side on, `size` across centred on `centre`, in `body`, its
    /// beacons on its roof, lit, if it is a police car.
    fn car_picture(
        &self,
        centre: [f32; 2],
        size: f32,
        body: [f32; 4],
        police: bool,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        self.car_picture_faded(centre, size, body, police, &|c| c, emit);
    }

    /// [`Self::car_picture`], each colour through `fade`.
    fn car_picture_faded(
        &self,
        centre: [f32; 2],
        size: f32,
        body: [f32; 4],
        police: bool,
        fade: &impl Fn([f32; 4]) -> [f32; 4],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        self.signs
            .picture(Picture::Car, centre, size, fade(body), emit);
        if police {
            let beacon = size * 0.17;
            let roof = centre[1] - size * 0.24;
            let y = roof - beacon * 0.26;
            let [red, blue] = HUD_BEACON_LIT;
            for (x, color) in [(-0.07, red), (0.09, blue)] {
                self.signs.picture(
                    Picture::Beacon,
                    [centre[0] + size * x, y],
                    beacon,
                    fade(color),
                    emit,
                );
            }
        }
    }

    /// A spare life picked up from an ambulance: the spare life's sign, a
    /// round blue sign with a white cross, as big as a bonus's sign, centred over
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
        self.round_sign(rect, fade(HUD_BLUE), fade(HUD_WHITE), glow, screen, emit);
        let cross = height * HUD_LIFE_CROSS;
        self.signs.cross(
            [rect[0] + height * 0.5, rect[1] + height * 0.5],
            cross,
            fade(HUD_WHITE),
            emit,
        );
    }

    /// Where the game-over screen's parts stand on `screen`
    /// ([`GameOverLayout`]), centred together on the safe area: the plaque,
    /// the board (with the NEW BEST strip when `new_best`), the NEW COLOR
    /// UNLOCKED banner when the run unlocked any paints (`unlocked` of them),
    /// and under them the wheel of RESTART and QUIT; at their tuned size, or
    /// smaller, if they must be, to fit the safe area.
    fn game_over_layout(&self, new_best: bool, unlocked: usize, screen: &Screen) -> GameOverLayout {
        let tuned = screen.scaled(screen.tuning.board);
        let margin = screen.pt(HUD_MARGIN);
        let [_, _, safe_w, safe_h] = screen.safe;
        let fits = |wide: f32| ((safe_w - 2.0 * margin) / wide).min(1.0);
        let legends = over_legends();
        let board = tuned.scaled(fits(tuned.pt(HUD_BOARD_WIDTH)));
        let menu = tuned.scaled(fits(self.wheel_width(&legends, HUD_BUTTON_MAIN_PT, &tuned)));
        let tall = |board: &Screen, menu: &Screen| {
            self.board_height(new_best, board)
                + self.unlock_height(unlocked, board)
                + board.pt(HUD_REPLAY_GAP)
                + self.wheel_height(HUD_BUTTON_MAIN_PT, menu)
        };
        let fit = ((safe_h - 2.0 * margin) / tall(&board, &menu)).min(1.0);
        let (board, menu) = (board.scaled(fit), menu.scaled(fit));
        let [cx, cy] = screen.centre();
        let top = cy - tall(&board, &menu) * 0.5;
        let below = top
            + self.board_height(new_best, &board)
            + self.unlock_height(unlocked, &board)
            + board.pt(HUD_REPLAY_GAP);
        let wheel = self.wheel_rects(&legends, HUD_BUTTON_MAIN_PT, cx, below, &menu);
        GameOverLayout {
            board,
            menu,
            top,
            wheel,
        }
    }

    /// The game-over screen ([`Self::game_over_layout`]): the plaque, the
    /// board (the run's `score`, and the `scoreboard` with the row the run
    /// `placed` in lit), the banner of the paints the run `unlocked` (if any),
    /// and under them the wheel of RESTART and QUIT, turned as `wheel` is.
    #[allow(clippy::too_many_arguments)]
    fn game_over(
        &self,
        score: u64,
        scoreboard: &Scoreboard,
        placed: Option<usize>,
        new_best: bool,
        unlocked: &[usize],
        wheel: &Wheel,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let layout = self.game_over_layout(new_best, unlocked.len(), screen);
        let board = Board {
            score,
            scoreboard,
            placed,
            new_best,
        };
        self.game_over_board(&board, &layout.board, layout.top, emit);
        let below = layout.top + self.board_height(new_best, &layout.board);
        self.unlock_banner(unlocked, below, &layout.board, emit);
        self.wheel(
            layout.wheel,
            &over_legends(),
            wheel,
            HUD_BUTTON_MAIN_PT,
            &layout.menu,
            emit,
        );
    }

    /// The game-over board's rows at `screen`'s scale ([`BoardRows`]).
    fn board_rows(&self, screen: &Screen) -> BoardRows {
        let label = Style::new(screen.pt(HUD_BOARD_LABEL_PT), HUD_WHITE)
            .tracked(HUD_TRACK_ROW)
            .glowing(screen.glow);
        let value = Style::new(screen.pt(HUD_BOARD_VALUE_PT), HUD_WHITE).glowing(screen.glow);
        let rank_label = Style::new(screen.pt(HUD_RANK_LABEL_PT), HUD_WHITE)
            .tracked(HUD_TRACK_ROW)
            .glowing(screen.glow);
        let rank_value = Style::new(screen.pt(HUD_RANK_VALUE_PT), HUD_WHITE).glowing(screen.glow);
        BoardRows {
            pad: HUD_BOARD_PAD.map(|p| screen.pt(p)),
            score: RowStyle {
                label,
                value,
                cap: self.cap_px(value.px),
            },
            rule: HUD_BOARD_RULE.map(|p| screen.pt(p)),
            rank: RowStyle {
                label: rank_label,
                value: rank_value,
                cap: self.cap_px(rank_value.px),
            },
            rank_gap: screen.pt(HUD_RANK_GAP),
        }
    }

    /// The height of the game-over plaque and the board under it (with the
    /// NEW BEST strip when `new_best`) at `screen`'s scale: as tall however
    /// many of the scoreboard's rows are filled.
    fn board_height(&self, new_best: bool, screen: &Screen) -> f32 {
        let plaque_frame = HUD_PLAQUE_FRAME.scaled(screen.ui);
        let plaque_cap = self.cap_px(screen.pt(HUD_PLAQUE_PT));
        let plaque_h = plaque_cap + 2.0 * (screen.pt(HUD_PLAQUE_PAD) + plaque_frame.edge());
        let board_frame = HUD_BOARD_FRAME.scaled(screen.ui);
        let rows_h = self.board_rows(screen).height();
        let strip_h = if new_best {
            self.cap_px(screen.pt(HUD_STRIP_PT)) + 2.0 * screen.pt(HUD_STRIP_PAD)
        } else {
            0.0
        };
        let board_h = rows_h + strip_h + 2.0 * board_frame.edge();
        plaque_h + screen.pt(HUD_STACK_GAP) + board_h
    }

    /// The height of the NEW COLOR UNLOCKED banner and the gap over it, at
    /// `screen`'s scale, for `unlocked` paints: none for none. The row of
    /// ribbons is as tall however many there are, so the banner is too.
    fn unlock_height(&self, unlocked: usize, screen: &Screen) -> f32 {
        if unlocked == 0 {
            return 0.0;
        }
        let frame = HUD_UNLOCK_FRAME.scaled(screen.ui);
        let [_, above, below] = HUD_UNLOCK_PAD.map(|p| screen.pt(p));
        let cap = self.cap_px(screen.pt(HUD_UNLOCK_PT));
        screen.pt(HUD_STACK_GAP)
            + 2.0 * frame.edge()
            + above
            + cap
            + screen.pt(HUD_UNLOCK_GAP)
            + screen.pt(HUD_UNLOCK_RIBBON)
            + below
    }

    /// The NEW COLOR UNLOCKED banner at `screen`'s scale, under the board
    /// (whose foot is at `top`), for the paints `unlocked` (rows of
    /// [`CAR_PAINTS`]): a blue sign as wide as the board, its legend in white,
    /// and under it each paint's ribbon side by side, as the showroom's wheel
    /// draws it (narrower, if they must be, to fit). Nothing for none.
    fn unlock_banner(
        &self,
        unlocked: &[usize],
        top: f32,
        screen: &Screen,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let swatches: Vec<_> = unlocked
            .iter()
            .filter_map(|&paint| CAR_PAINTS.get(paint).map(|row| row.swatch()))
            .collect();
        if swatches.is_empty() {
            return;
        }
        let gap_over = screen.pt(HUD_STACK_GAP);
        let height = self.unlock_height(unlocked.len(), screen) - gap_over;
        let width = screen.pt(HUD_BOARD_WIDTH);
        let [cx, _] = screen.centre();
        let banner = [cx - width * 0.5, top + gap_over, width, height];
        let frame = HUD_UNLOCK_FRAME.scaled(screen.ui);
        self.signs
            .plate(banner, frame, HUD_BLUE, HUD_WHITE, screen.glow, emit);
        let inner = inset(banner, frame.edge());
        let [pad_x, above, _] = HUD_UNLOCK_PAD.map(|p| screen.pt(p));
        let room = inner[2] - 2.0 * pad_x;

        // The legend, smaller if it must be to fit across, on the baseline it
        // would have at its size.
        let legend = if swatches.len() > 1 {
            HUD_UNLOCK_MANY
        } else {
            HUD_UNLOCK_ONE
        };
        let mut style = Style::new(screen.pt(HUD_UNLOCK_PT), HUD_WHITE)
            .tracked(HUD_TRACK_STRIP)
            .glowing(screen.glow);
        let cap = self.cap_px(style.px);
        let wide = self.width(legend, style);
        if wide > room {
            style.px *= room / wide;
        }
        let baseline = inner[1] + above + cap;
        self.centred(legend, cx, baseline, style, emit);

        // The ribbons, side by side, centred under it.
        let gap = screen.pt(HUD_UNLOCK_GAP);
        let row = screen.pt(HUD_UNLOCK_RIBBON);
        let n = swatches.len() as f32;
        let long = (row * HUD_RIBBON_LONG).min((room - gap * (n - 1.0)) / n);
        let high = long / HUD_RIBBON_LONG;
        let middle = baseline + gap + row * 0.5;
        let mut x = cx - (n * long + (n - 1.0) * gap) * 0.5 + long * 0.5;
        for (body, stripe) in swatches {
            self.ribbon([x, middle], [long, high], body, stripe, 1.0, emit);
            x += long + gap;
        }
    }

    /// The game-over plaque and the `board` under it at `screen`'s scale, the
    /// plaque's top at `top`, centred across the safe area.
    fn game_over_board(
        &self,
        board: &Board,
        screen: &Screen,
        top: f32,
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let width = screen.pt(HUD_BOARD_WIDTH);

        let plaque_frame = HUD_PLAQUE_FRAME.scaled(screen.ui);
        let plaque_legend = Style::new(screen.pt(HUD_PLAQUE_PT), HUD_INK);
        let plaque_cap = self.cap_px(plaque_legend.px);
        let plaque_h = plaque_cap + 2.0 * (screen.pt(HUD_PLAQUE_PAD) + plaque_frame.edge());

        let board_frame = HUD_BOARD_FRAME.scaled(screen.ui);
        let rows = self.board_rows(screen);
        let rows_h = rows.height();
        let strip_legend = Style::new(screen.pt(HUD_STRIP_PT), HUD_INK).tracked(HUD_TRACK_STRIP);
        let strip_cap = self.cap_px(strip_legend.px);
        let strip_h = if board.new_best {
            strip_cap + 2.0 * screen.pt(HUD_STRIP_PAD)
        } else {
            0.0
        };
        let board_h = rows_h + strip_h + 2.0 * board_frame.edge();

        let stack_gap = screen.pt(HUD_STACK_GAP);
        let [cx, _] = screen.centre();
        let left = cx - width * 0.5;
        let mut top = top;

        // The warning plaque: black on yellow, never glowing.
        let plaque = [left, top, width, plaque_h];
        self.signs
            .plate(plaque, plaque_frame, HUD_YELLOW, HUD_INK, NO_GLOW, emit);
        let baseline = top + (plaque_h + plaque_cap) * 0.5;
        self.centred("GAME OVER", cx, baseline, plaque_legend, emit);
        top += plaque_h + stack_gap;

        // The board: the run's score, a rule, and the scoreboard's rows, each
        // a label on the left and a number on the right, on a shared baseline.
        let sign = [left, top, width, board_h];
        self.signs
            .plate(sign, board_frame, HUD_GREEN, HUD_WHITE, screen.glow, emit);
        let inner = inset(sign, board_frame.edge());
        let [pad_x, pad_top, _] = rows.pad;
        let [row_left, row_right] = [inner[0] + pad_x, inner[0] + inner[2] - pad_x];
        let across = [row_left, row_right];
        let mut baseline = inner[1] + pad_top + rows.score.cap;
        self.board_row(
            "SCORE",
            Some(board.score),
            baseline,
            rows.score,
            across,
            emit,
        );

        let [rule, over, under] = rows.rule;
        let rule_top = baseline + over;
        self.signs.fill(
            [row_left, rule_top, row_right - row_left, rule],
            HUD_WHITE,
            emit,
        );
        baseline = rule_top + rule + under + rows.rank.cap;
        for (row, (rank, score)) in SCOREBOARD_RANKS
            .iter()
            .zip(board.scoreboard.rows())
            .enumerate()
        {
            let mut style = rows.rank;
            if board.placed == Some(row) {
                // The run's own row, lit like the NEW BEST strip: a yellow
                // panel from one side of the border to the other.
                let half_gap = rows.rank_gap * 0.5;
                let panel_top = baseline - style.cap - half_gap;
                let panel = [inner[0], panel_top, inner[2], style.cap + 2.0 * half_gap];
                self.signs.fill(panel, HUD_YELLOW, emit);
                style = style.lit();
            }
            self.board_row(rank, score, baseline, style, across, emit);
            baseline += rows.rank_gap + style.cap;
        }

        if board.new_best {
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
    }

    /// One of the board's rows on `baseline`, lettered in `style`, between
    /// `across`'s left and right: its `label` on the left and its `score` on
    /// the right, or a short bar there for a scoreboard row still empty.
    fn board_row(
        &self,
        label: &str,
        score: Option<u64>,
        baseline: f32,
        style: RowStyle,
        across: [f32; 2],
        emit: &mut impl FnMut(OverlayQuad),
    ) {
        let [left, right] = across;
        self.text(label, [left, baseline], style.label, emit);
        match score {
            Some(score) => {
                let digits = number(score);
                let x = right - self.width(digits.as_str(), style.value);
                self.text(digits.as_str(), [x, baseline], style.value, emit);
            }
            None => {
                let [long, thick] = HUD_RANK_EMPTY.map(|em| em * style.value.px);
                let bar = [
                    right - long,
                    baseline - (style.cap + thick) * 0.5,
                    long,
                    thick,
                ];
                self.signs
                    .rounded_rect(bar, thick * 0.5, style.value.color, emit);
            }
        }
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
    /// Where the road runs across a `size` (pixels) screen while driving
    /// down a straight one, the chase camera at rest behind the car: its edges
    /// (with [`HUD_ROAD_HALF`] either side of its centreline) from
    /// [`HUD_ROAD_REACH`]'s near end out to its far one, as far left as they
    /// run with the car in the right lane and as far right with it in the
    /// left. Not the camera as it is (lagging the car as it speeds up,
    /// swinging through a curve), so the signs laid out clear of it never
    /// move. `None` if they are not all in front of the camera.
    fn resting_road_view(&self, size: [f32; 2]) -> Option<RoadView> {
        let project = |p: Vec3| resting_project(size, p);
        let [near, far] = HUD_ROAD_REACH;
        let edge = |x: f32| -> Option<[[f32; 2]; 2]> {
            Some([
                project(Vec3::new(x, PLAYER_Y, -near))?,
                project(Vec3::new(x, PLAYER_Y, -far))?,
            ])
        };
        Some(RoadView {
            left: edge(-LANE_WIDTH - HUD_ROAD_HALF)?,
            right: edge(LANE_WIDTH + HUD_ROAD_HALF)?,
        })
    }

    /// The HUD's screen on `renderer` as it is now ([`Screen`]): its safe
    /// area, sized for the window (its points, whatever the render scale) and
    /// tuned for the device, if it is one; and its key, for the signs along
    /// the top's layout.
    fn hud_screen(&self, renderer: &dyn Renderer) -> (Screen, ScreenKey) {
        let (surface_w, surface_h) = renderer.surface_size();
        let (screen_w, screen_h) = (surface_w as f32, surface_h as f32);
        let [inset_top, inset_right, inset_bottom, inset_left] = renderer.safe_area_insets();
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
        let key: ScreenKey = [
            surface_w,
            surface_h,
            inset_top.to_bits(),
            inset_right.to_bits(),
            inset_bottom.to_bits(),
            inset_left.to_bits(),
            screen.ui.to_bits(),
            0,
        ];
        (screen, key)
    }

    /// How big the signs along the top stand on `renderer`'s screen
    /// ([`TopLayout`]), worked out once for it.
    fn top_layout_on(&self, hud: &HudAssets, renderer: &dyn Renderer) -> (Screen, TopLayout) {
        let (screen, key) = self.hud_screen(renderer);
        let (w, h) = renderer.surface_size();
        let layout = hud.top_layout(
            key,
            || self.resting_road_view([w as f32, h as f32]),
            &screen,
        );
        (screen, layout)
    }

    /// Where the pause button stands on `renderer`'s screen, in drawable
    /// pixels.
    pub(crate) fn pause_button_rect(&self, renderer: &dyn Renderer) -> Option<[f32; 4]> {
        let hud = self.hud.as_ref()?;
        let (screen, layout) = self.top_layout_on(hud, renderer);
        Some(hud.top_rects(HUD_SCORE_ROOM, layout, &screen).pause)
    }

    /// Where the touch controls stand on `renderer`'s screen
    /// ([`ControlsLayout`]), in drawable pixels: in the room under the car's
    /// foot as it stands driving down a straight road, the chase camera at
    /// rest behind it (the bottom of its back end, on the road), so they
    /// never move.
    pub(crate) fn controls_layout(&self, renderer: &dyn Renderer) -> ControlsLayout {
        let (screen, _) = self.hud_screen(renderer);
        let (w, h) = renderer.surface_size();
        let size = [w as f32, h as f32];
        let back = Vec3::new(0.0, PLAYER_Y + CAR_BOTTOM, CAR_LEN * 0.5);
        let foot = resting_project(size, back).map_or(size[1] * 0.75, |[_, y]| y);
        ControlsLayout::fit(screen.safe, screen.ui, foot)
    }

    /// Where the main menu's buttons stand on `renderer`'s screen, DRIVE,
    /// HANDBOOK and CARS, in drawable pixels.
    pub(crate) fn main_menu_rects(&self, renderer: &dyn Renderer) -> Option<WheelRects> {
        let hud = self.hud.as_ref()?;
        let (screen, _) = self.hud_screen(renderer);
        Some(hud.title_menu(&screen).wheel.1)
    }

    /// Where the showroom's buttons stand on `renderer`'s screen
    /// ([`ShowroomRects`]): the wheel of the paints, the hint plate's place,
    /// the handbook's page, and the U-turn sign in the pause button's corner
    /// square.
    pub(crate) fn showroom_rects(&self, renderer: &dyn Renderer) -> Option<ShowroomRects> {
        let hud = self.hud.as_ref()?;
        let (screen, layout) = self.top_layout_on(hud, renderer);
        let room = self.showroom.map_or(Room::Unlockables, |show| show.room);
        Some(
            hud.showroom_layout(&screen, layout, room_title(room), &self.unlocks)
                .rects,
        )
    }

    /// Where the pause menu's wheel (RESUME, QUIT) stands on `renderer`'s
    /// screen, in drawable pixels.
    pub(crate) fn pause_menu_rects(&self, renderer: &dyn Renderer) -> Option<WheelRects> {
        let hud = self.hud.as_ref()?;
        let (screen, _) = self.hud_screen(renderer);
        Some(hud.pause_menu_layout(&screen).wheel)
    }

    /// Where the settings' wheel (their toggles and BACK) stands on
    /// `renderer`'s screen, in drawable pixels.
    pub(crate) fn settings_menu_rects(&self, renderer: &dyn Renderer) -> Option<WheelRects> {
        let hud = self.hud.as_ref()?;
        let (screen, _) = self.hud_screen(renderer);
        Some(hud.settings_menu_layout(&screen, self.show_fps).wheel)
    }

    /// Where the game-over screen's wheel (RESTART, QUIT) stands on
    /// `renderer`'s screen, in drawable pixels.
    pub(crate) fn game_over_rects(&self, renderer: &dyn Renderer) -> Option<WheelRects> {
        let hud = self.hud.as_ref()?;
        let (screen, _) = self.hud_screen(renderer);
        Some(
            hud.game_over_layout(self.new_best, self.unlocked_now.len(), &screen)
                .wheel,
        )
    }

    pub(crate) fn draw_hud(&self, renderer: &mut dyn Renderer, view_projection: Mat4) {
        let Some(hud) = self.hud.as_ref() else {
            return;
        };

        let (screen, _) = self.hud_screen(renderer);
        let (_, layout) = self.top_layout_on(hud, renderer);
        let controls = self.controls_layout(renderer);
        let (surface_w, surface_h) = renderer.surface_size();
        let (screen_w, screen_h) = (surface_w as f32, surface_h as f32);
        // As the run begins from the title, the signs fade up over the scene.
        let signs = match self.state {
            GameState::Playing | GameState::Crashing => self.signs_alpha(),
            _ => 1.0,
        };
        let mut emit = |mut quad: OverlayQuad| {
            quad.color[3] *= signs;
            renderer.draw_overlay_quad(&quad);
        };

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
            // Opening on the title, black that lifts on the drone's view.
            GameState::Ready => match &self.title {
                Some(title) => (title.black() > 0.0).then(|| {
                    let mut c = HUD_BLACK_COLOR;
                    c[3] = title.black();
                    c
                }),
                None => Some(HUD_BLACK_COLOR),
            },
            GameState::Arriving | GameState::Showroom => None,
            GameState::Playing | GameState::Crashing => {
                let alpha = self.fade_alpha();
                (alpha > 0.0).then(|| {
                    let mut c = HUD_BLACK_COLOR;
                    c[3] = alpha;
                    c
                })
            }
            GameState::GameOver => Some(HUD_DIM_COLOR),
            // Paused, the dim goes over the driving HUD, under the menu.
            GameState::Paused => None,
        };
        if let Some(color) = wash {
            emit(OverlayQuad::solid([0.0, 0.0, screen_w, screen_h], color));
        }

        match self.state {
            // The title's opening: the engine's logo, then the game's sign and
            // the main menu, each at its own opacity of the moment, the sign
            // and the menu fading away as the car comes in.
            GameState::Ready | GameState::Arriving if self.title.is_some() => {
                if let Some(title) = &self.title {
                    let engine = title.engine_logo();
                    if engine > 0.0 {
                        hud.engine_logo(&screen, engine, &mut emit);
                    }
                    // SETTINGS fades the sign and the main menu over to the
                    // settings, and BACK fades them back.
                    let (sign, menu) = (title.sign(), title.prompt());
                    let settings = title.settings_shown();
                    let main = 1.0 - settings;
                    hud.main_menu(&screen, sign * main, menu * main, &title.wheel, &mut emit);
                    if settings > 0.0 {
                        let mut emit = faded(menu * settings, &mut emit);
                        hud.settings_menu(&screen, self.show_fps, &title.settings, &mut emit);
                    }
                }
            }
            // The showroom: the main menu fading away as the camera looks up
            // from it (and back as it comes down to it again), and the
            // showroom's signs fading up as the camera looks down at the car.
            GameState::Showroom => {
                if let Some(show) = &self.showroom {
                    let menu = show.menu();
                    if let Some(title) = self.title.as_ref().filter(|_| menu > 0.0) {
                        let (sign, buttons) = (title.sign() * menu, title.prompt() * menu);
                        hud.main_menu(&screen, sign, buttons, &title.wheel, &mut emit);
                    }
                    let signs = show.signs();
                    if signs > 0.0 {
                        let mut emit = faded(signs, &mut emit);
                        hud.showroom(
                            &screen,
                            layout,
                            show,
                            &self.unlocks,
                            self.best_ever,
                            &mut emit,
                        );
                    }
                }
            }
            GameState::Ready => hud.title(&screen, &mut emit),
            GameState::Arriving => {}
            GameState::Playing | GameState::Crashing | GameState::Paused => {
                // The touch controls at the foot of the screen, under the car,
                // as they are drawn this moment.
                hud.controls(&controls, self.controls.shown(), &mut emit);
                // The signs along the top: as big as this screen allows them
                // clear of the road and of each other, worked out once for it
                // (`layout`).
                hud.score_plate(
                    self.score(),
                    self.doubled,
                    (self.lives, self.life_sign),
                    layout,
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
                    hud.alert_sign(self.chase_sign, sign, layout, &screen, &mut emit);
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
                    hud.alert_sign(self.rage_sign, sign, layout, &screen, &mut emit);
                }
                // The pause button, while driving, and beside it while it
                // rains, the slippery road sign.
                if self.state != GameState::Crashing {
                    hud.pause_button(layout, &screen, &mut emit);
                }
                if self.wet_sign > 0.0 {
                    hud.slippery_sign(self.wet_sign, layout, &screen, &mut emit);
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
                        if bonus.kind == BonusKind::Life {
                            hud.life_bonus_sign(anchor, screen.pt(rise), alpha, &screen, &mut emit);
                        } else {
                            hud.bonus_sign(
                                bonus.points,
                                bonus.kind,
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
                &self.scoreboard,
                self.placed,
                self.new_best,
                &self.unlocked_now,
                &self.over_wheel,
                &screen,
                &mut emit,
            ),
        }
        // Paused: the scene and the driving HUD dimmed, and the pause menu
        // over them.
        if self.state == GameState::Paused {
            emit(OverlayQuad::solid(
                [0.0, 0.0, screen_w, screen_h],
                HUD_DIM_COLOR,
            ));
            hud.pause_menu(&screen, &self.pause_wheel, &mut emit);
        }
        // The FPS count, while it is on: over everything, and not faded with
        // the signs.
        if let Some(fps) = self.fps.filter(|_| self.show_fps) {
            hud.fps_count(&screen, fps, &mut |quad| renderer.draw_overlay_quad(&quad));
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
    use crate::config::{HUD_INK, SHOWROOM_IN};
    use crate::daytime::{Phase, TimeOfDay};
    use crate::menu::PauseChoice;
    use crate::title::Title;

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
    /// in record order, the touch controls' left out while they are drawn
    /// (they are tested on their own: [`frame_quads`], [`is_control`]).
    fn hud_frame(game: &mut CarRunner, h: &mut Headless) -> Vec<OverlayQuad> {
        let quads = frame_quads(game, h);
        if !matches!(
            game.state,
            GameState::Playing | GameState::Crashing | GameState::Paused
        ) {
            return quads;
        }
        let layout = game.controls_layout(h.renderer());
        quads
            .into_iter()
            .filter(|q| !is_control(&layout, q))
            .collect()
    }

    /// Drive exactly one frame and return every overlay quad *that frame*
    /// recorded, in record order.
    fn frame_quads(game: &mut CarRunner, h: &mut Headless) -> Vec<OverlayQuad> {
        let before = h.renderer().overlay_quad_count();
        h.run(game, 1);
        h.renderer().overlay_quads()[before..].to_vec()
    }

    /// Whether `q` is one of the touch controls' (standing at `layout`):
    /// centred on the wheel, or over a pedal's floor.
    fn is_control(layout: &ControlsLayout, q: &OverlayQuad) -> bool {
        let [x, y, w, h] = q.rect;
        let c = [x + w * 0.5, y + h * 0.5];
        let (dx, dy) = (c[0] - layout.centre[0], c[1] - layout.centre[1]);
        let on_pedal = |[px, py, pw, ph]: [f32; 4]| {
            c[0] >= px - 1.0
                && c[0] <= px + pw + 1.0
                && c[1] >= py - 0.1 * layout.size
                && c[1] <= py + ph + 1.0
        };
        (dx * dx + dy * dy).sqrt() <= layout.radius() * 1.1
            || on_pedal(layout.brake)
            || on_pedal(layout.gas)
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
            glyphs_in(&game, &["SCORE", &digits, "STOP"]),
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
        let pause = sign_bounds(&game, &quads, HUD_STOP_RED).expect("the pause button");
        let in_pause = |q: &OverlayQuad| {
            let [x, y, w, ht] = q.rect;
            x >= pause[0] - 1.0
                && y >= pause[1] - 1.0
                && x + w <= pause[2] + 1.0
                && y + ht <= pause[3] + 1.0
        };
        assert!(
            pause[0] > surface.0 as f32 * 0.5 && pause[3] < surface.1 as f32 * 0.25,
            "the pause button in the top-right corner: {pause:?}",
        );
        assert!(
            quads.iter().all(|q| in_score_corner(q, surface) || in_pause(q)),
            "the score plate in the top-left safe corner, the pause button in the top right, and nothing else",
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
            glyphs_in(&game, &["SCORE", &digits, "STOP"]),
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

        // Exactly: the plaque, the board's SCORE row and the scoreboard's
        // rows (the run on the first, the only one filled), and the wheel of
        // RESTART and QUIT. The score plate is gone (the board reports the
        // score now), so nothing is left in its corner.
        assert!(game.score() > 0);
        assert_eq!(game.placed, Some(0), "the session's first run tops it");
        let score = game.score().to_string();
        let expected = glyphs_in(
            &game,
            &[
                "GAME OVER",
                "SCORE",
                &score,
                "1ST",
                &score,
                "2ND",
                "3RD",
                "4TH",
                "RESTART",
                "QUIT",
            ],
        );
        assert_eq!(
            text_quads(&game, &quads).len(),
            expected,
            "GameOver draws the plaque, the board's rows and its wheel",
        );
        // The wheel under the board: RESTART in its band, QUIT under it.
        let wheel = game.game_over_rects(h.renderer()).expect("its wheel");
        let board = sign_bounds(&game, &quads, HUD_GREEN).expect("the board");
        assert!(board[3] <= wheel.area[1] + 1.0, "under the board");
        assert_highlights(&game, &quads, wheel.band);
        assert_wheel(&game, &quads, wheel, ["", "RESTART", "QUIT"]);
        let plate = top_rects_of(&game, &h).plate;
        assert!(
            !quads[1..].iter().any(|q| middle_in(q.rect, plate)),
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
    fn the_board_lists_the_scoreboard_lights_the_runs_row_and_is_as_tall_however_full() {
        let (mut game, mut h, _, first) = drive_to_game_over();
        let surface = h.renderer().surface_size();
        let score = game.score().to_string();
        // The board's rect, `[x, y, w, h]`.
        let board_of = |game: &CarRunner, quads: &[OverlayQuad]| {
            let [l, t, r, b] = sign_bounds(game, quads, HUD_GREEN).expect("the board");
            [l, t, r - l, b - t]
        };
        // The black lettering inside the board: the run's own row's.
        let ink_on_board = |game: &CarRunner, quads: &[OverlayQuad]| {
            let board = board_of(game, quads);
            text_quads(game, quads)
                .into_iter()
                .filter(|q| q.color == HUD_INK && middle_in(q.rect, board))
                .map(|q| q.rect)
                .collect::<Vec<_>>()
        };

        // A full scoreboard, the run third on it.
        game.scoreboard = Scoreboard::of([90_000, 60_000, 40_000, 20_000]);
        game.placed = Some(2);
        let full = hud_frame(&mut game, &mut h);
        assert_within_surface(&full, surface, "GameOver, a full scoreboard");
        let rows = [
            "GAME OVER",
            "SCORE",
            &score,
            "1ST",
            "90000",
            "2ND",
            "60000",
            "3RD",
            "40000",
            "4TH",
            "20000",
            "RESTART",
            "QUIT",
        ];
        assert_eq!(text_quads(&game, &full).len(), glyphs_in(&game, &rows));
        let lit = ink_on_board(&game, &full);
        assert_eq!(
            lit.len(),
            glyphs_in(&game, &["3RD", "40000"]),
            "its row lit"
        );
        let board = board_of(&game, &full);
        let panel = sign_quads(&game, &full, HUD_YELLOW)
            .into_iter()
            .find(|q| middle_in(q.rect, board))
            .expect("a yellow panel on the board")
            .rect;
        assert!(
            lit.iter().all(|&glyph| middle_in(glyph, panel)),
            "its lettering on the panel"
        );
        // From the border's inside on one side to the other's.
        assert!(
            panel[2] > board[2] * 0.9
                && ((panel[0] + panel[2] * 0.5) - (board[0] + board[2] * 0.5)).abs() < 1.0,
            "across the board ({panel:?} on {board:?})"
        );

        // A run that didn't make it lights none.
        game.placed = None;
        let unplaced = hud_frame(&mut game, &mut h);
        assert!(ink_on_board(&game, &unplaced).is_empty());

        // An empty scoreboard: its ranks with a bar each, and the board as
        // tall as with one row filled or all of them, so it never jumps.
        game.scoreboard = Scoreboard::default();
        let empty = hud_frame(&mut game, &mut h);
        let rows = [
            "GAME OVER",
            "SCORE",
            &score,
            "1ST",
            "2ND",
            "3RD",
            "4TH",
            "RESTART",
            "QUIT",
        ];
        assert_eq!(text_quads(&game, &empty).len(), glyphs_in(&game, &rows));
        let tall = |quads: &[OverlayQuad]| board_of(&game, quads)[3];
        for (what, quads) in [("one row", &first), ("all four", &full)] {
            assert!(
                (tall(quads) - tall(&empty)).abs() < 0.5,
                "as tall with {what} filled as with none"
            );
        }
        assert_centred(&empty, surface, "GameOver, an empty scoreboard");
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

    #[test]
    fn a_paint_unlocked_hangs_a_banner_under_the_board_with_its_ribbon() {
        let (mut game, mut h, _, _) = drive_to_game_over();
        let surface = h.renderer().surface_size();
        game.unlocked_now.clear();
        let plain = hud_frame(&mut game, &mut h);
        let wheel_top = |game: &CarRunner, h: &Headless| {
            game.game_over_rects(h.renderer()).expect("the wheel").band[1]
        };
        let plain_wheel = wheel_top(&game, &h);
        let ribbon_in = |game: &CarRunner, quads: &[OverlayQuad], paint: usize| {
            let (body, stripe) = CAR_PAINTS[paint].swatch();
            let banner = bounds(sign_quads(game, quads, HUD_BLUE));
            let ribbon = bounds(quads.iter().filter(|q| {
                [body, stripe]
                    .map(|c| paint_colour(c, 1.0))
                    .contains(&q.color)
            }));
            ribbon[0] >= banner[0]
                && ribbon[2] <= banner[2]
                && ribbon[1] >= banner[1]
                && ribbon[3] <= banner[3]
        };

        // One paint: a blue banner under the board, its legend, and the
        // paint's ribbon on it; the block taller, still centred, the wheel
        // moved down under it.
        game.unlocked_now = vec![2];
        let one = hud_frame(&mut game, &mut h);
        assert_within_surface(&one, surface, "GameOver, a paint unlocked");
        assert_eq!(
            text_quads(&game, &one).len(),
            text_quads(&game, &plain).len() + glyphs_in(&game, &[HUD_UNLOCK_ONE]),
            "the banner adds its legend",
        );
        assert!(
            sign_quads(&game, &plain, HUD_BLUE).is_empty()
                && !sign_quads(&game, &one, HUD_BLUE).is_empty(),
            "the banner is blue",
        );
        assert!(ribbon_in(&game, &one, 2), "blue with a white stripe, on it");
        let (with, without) = (bounds(&one[1..]), bounds(&plain[1..]));
        assert!(with[3] - with[1] > without[3] - without[1], "taller");
        assert_centred(&one, surface, "GameOver, a paint unlocked");
        assert!(wheel_top(&game, &h) > plain_wheel, "the wheel under it");

        // All four at once, the rival's too: the legend says so, and every
        // ribbon fits on the banner, which is as tall as for one.
        game.unlocked_now = (2..CAR_PAINTS.len()).collect();
        let all = hud_frame(&mut game, &mut h);
        assert_within_surface(&all, surface, "GameOver, every paint unlocked");
        assert_eq!(
            text_quads(&game, &all).len(),
            text_quads(&game, &plain).len() + glyphs_in(&game, &[HUD_UNLOCK_MANY]),
        );
        for (paint, row) in CAR_PAINTS.iter().enumerate().skip(2) {
            assert!(ribbon_in(&game, &all, paint), "{} on it", row.name);
        }
        let (all_b, one_b) = (bounds(&all[1..]), bounds(&one[1..]));
        assert!(((all_b[3] - all_b[1]) - (one_b[3] - one_b[1])).abs() < 1.0);
        assert_centred(&all, surface, "GameOver, every paint unlocked");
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

    /// The bounds of the frame's sign shapes whose colour is `color` at any
    /// alpha (a sign fading in or out is drawn at less).
    fn sign_bounds(game: &CarRunner, quads: &[OverlayQuad], color: [f32; 4]) -> Option<[f32; 4]> {
        sign_bounds_outside(game, quads, color, &[])
    }

    /// A driving frame's green sign shapes on one side of its middle: on the
    /// left the score plate's, on the right the pause button's.
    fn green_quads<'q>(h: &Headless, quads: &'q [OverlayQuad], left: bool) -> Vec<&'q OverlayQuad> {
        let middle = h.renderer().surface_size().0 as f32 * 0.5;
        quads
            .iter()
            .filter(|q| q.color[..3] == HUD_GREEN[..3] && q.fill != OverlayFill::Solid)
            .filter(|q| (q.rect[0] + q.rect[2] * 0.5 < middle) == left)
            .collect()
    }

    /// The score plate's bounds in a driving frame: the green sign shapes on
    /// the left (the pause button's are on the right).
    fn plate_bounds(game: &CarRunner, h: &Headless, quads: &[OverlayQuad]) -> Option<[f32; 4]> {
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        let found: Vec<&OverlayQuad> = green_quads(h, quads, true)
            .into_iter()
            .filter(|q| q.fill == field)
            .collect();
        (!found.is_empty()).then(|| bounds(found))
    }

    /// A picture's box: its quad (its atlas cell) less the room around the
    /// picture for its field to fall off in.
    fn picture_box(q: &OverlayQuad) -> OverlayQuad {
        let [x, y, w, ht] = q.rect;
        let k = crate::signs::PICTURE_BOX;
        let mut inner = *q;
        inner.rect = [
            x + w * (1.0 - k) * 0.5,
            y + ht * (1.0 - k) * 0.5,
            w * k,
            ht * k,
        ];
        inner
    }

    /// The pause button's bounds in a driving frame: the stop sign's red
    /// octagon's box.
    fn pause_bounds(game: &CarRunner, _h: &Headless, quads: &[OverlayQuad]) -> Option<[f32; 4]> {
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        let found: Vec<OverlayQuad> = quads
            .iter()
            .filter(|q| q.fill == field && q.color[..3] == HUD_STOP_RED[..3])
            .map(picture_box)
            .collect();
        (!found.is_empty()).then(|| bounds(&found))
    }

    /// [`sign_bounds`], leaving out any shape centred within one of `within`
    /// (another sign's border in that colour: a sign's shapes are centred on
    /// it, however far past it they reach).
    fn sign_bounds_outside(
        game: &CarRunner,
        quads: &[OverlayQuad],
        color: [f32; 4],
        within: &[[f32; 4]],
    ) -> Option<[f32; 4]> {
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        let inside = |q: &OverlayQuad, b: &[f32; 4]| {
            let [x, y, w, h] = q.rect;
            let c = [x + w * 0.5, y + h * 0.5];
            c[0] >= b[0] && c[1] >= b[1] && c[0] <= b[2] && c[1] <= b[3]
        };
        let found: Vec<&OverlayQuad> = quads
            .iter()
            .filter(|q| q.fill == field && q.color[..3] == color[..3])
            .filter(|q| !within.iter().any(|b| inside(q, b)))
            .collect();
        (!found.is_empty()).then(|| bounds(found))
    }

    /// The spare life's sign's bounds: its square. It is round, a plate whose
    /// corners' radius is half its side, and a plate's quads reach a third of
    /// its corners' radius past it: a sixth of its side each way.
    fn life_bounds(game: &CarRunner, quads: &[OverlayQuad]) -> Option<[f32; 4]> {
        sign_bounds(game, quads, HUD_BLUE).map(|[l, t, r, b]| {
            let (w, h) = ((r - l) / 8.0, (b - t) / 8.0);
            [l + w, t + h, r - w, b - h]
        })
    }

    /// The "×2" sign's bounds: the white sign shapes outside the score
    /// plate's, the spare life's sign's and the stop sign's (whose borders are
    /// white too, and the spare life's cross).
    fn double_bounds(game: &CarRunner, h: &Headless, quads: &[OverlayQuad]) -> Option<[f32; 4]> {
        let others: Vec<[f32; 4]> = [
            plate_bounds(game, h, quads),
            pause_bounds(game, h, quads),
            life_bounds(game, quads),
        ]
        .into_iter()
        .flatten()
        .collect();
        sign_bounds_outside(game, quads, HUD_WHITE, &others)
    }

    /// Where on the screen the road ahead of the car runs, out toward the
    /// horizon: points along its lanes' outer edges and its middle from 60 to
    /// 400 units ahead, through the frame's camera, in pixels. The road as
    /// it is, curves and all, not the HUD's own idea of it.
    fn road_ahead_on_screen(game: &CarRunner, h: &Headless) -> Vec<[f32; 2]> {
        let (w, ht) = h.renderer().surface_size();
        let view = h.camera().view_projection_matrix();
        let mut points = Vec::new();
        for ahead in (60..=400).step_by(10) {
            let s = game.s + f64::from(ahead);
            let pose = game.road.pose(s);
            for across in [-4.5, 0.0, 4.5] {
                let at = game.road.world(
                    pose.beside(across),
                    crate::config::PLAYER_Y + game.road.rise(s),
                );
                let clip = view * at.extend(1.0);
                if clip.w > 0.0 {
                    let ndc = clip.truncate() / clip.w;
                    points.push([
                        (ndc.x + 1.0) * 0.5 * w as f32,
                        (1.0 - ndc.y) * 0.5 * ht as f32,
                    ]);
                }
            }
        }
        points
    }

    /// That an alert sign bounded by `alert` stands in the top right as the
    /// score's square's mirror: under the pause button (its right edge with
    /// it), as tall as the score plate (`plate`) and as wide. Compared loosely:
    /// the quads reach past a plate by an amount that grows with its radius.
    fn assert_under_the_pause_button(
        alert: [f32; 4],
        plate: [f32; 4],
        game: &CarRunner,
        h: &Headless,
        quads: &[OverlayQuad],
    ) {
        let pause = pause_bounds(game, h, quads).expect("the pause button");
        let (tall, wide) = (|b: [f32; 4]| b[3] - b[1], |b: [f32; 4]| b[2] - b[0]);
        assert!(
            alert[1] > pause[3] - 4.0,
            "under the pause button: {alert:?} {pause:?}"
        );
        assert!(
            (alert[2] - pause[2]).abs() < 3.0,
            "its right edge with it: {alert:?} {pause:?}"
        );
        assert!(
            (tall(alert) - tall(plate)).abs() < 6.0,
            "as tall as the score plate: {alert:?} {plate:?}"
        );
        assert!(
            (wide(alert) - wide(plate)).abs() < 6.0,
            "as wide: {alert:?} {plate:?}"
        );
    }

    /// Where the signs along the top stand on `h`'s screen, as the HUD lays
    /// them out ([`HudAssets::top_rects`]).
    fn top_rects_of(game: &CarRunner, h: &Headless) -> TopRects {
        let hud = hud_of(game);
        let (screen, layout) = game.top_layout_on(hud, h.renderer());
        hud.top_rects(HUD_SCORE_ROOM, layout, &screen)
    }

    /// That the blue sign drawn in `quads` is round, filling `rect`: a plate
    /// whose corners' radius is half its side, its quads reaching a sixth of
    /// its side past it each way, every one of them a corner (no straight
    /// edge between).
    fn assert_round(game: &CarRunner, quads: &[OverlayQuad], rect: [f32; 4]) {
        let drawn = sign_bounds(game, quads, HUD_BLUE).expect("the blue sign");
        let side = rect[3];
        let reach = side / 6.0;
        let want = [
            rect[0] - reach,
            rect[1] - reach,
            rect[0] + side + reach,
            rect[1] + side + reach,
        ];
        for (d, w) in drawn.iter().zip(want) {
            assert!(
                (d - w).abs() < 1.0,
                "round, filling its square: {drawn:?} for {rect:?}"
            );
        }
    }

    /// A driving frame's yellow sign shapes in the top right: in its top row,
    /// beside the pause button (`top_row`), the slippery road sign's; under
    /// it, the alert sign's.
    fn yellow_bounds(
        game: &CarRunner,
        h: &Headless,
        quads: &[OverlayQuad],
        top_row: bool,
    ) -> Option<[f32; 4]> {
        let pause = pause_bounds(game, h, quads)?;
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        let found: Vec<OverlayQuad> = quads
            .iter()
            .filter(|q| q.fill == field && q.color[..3] == HUD_YELLOW[..3])
            .filter(|q| (q.rect[1] + q.rect[3] * 0.5 < pause[3]) == top_row)
            // The slippery road sign is a picture: its quad is its atlas
            // cell, its box the middle of it.
            .map(|q| if top_row { picture_box(q) } else { *q })
            .collect();
        (!found.is_empty()).then(|| bounds(&found))
    }

    /// The signs along the top of a driving frame, `quads`: the score plate,
    /// the spare life's sign, the "×2" sign, the pause button, the slippery
    /// road sign and the alert sign, all there and none overlapping another,
    /// none covering the road ahead out toward the horizon, and all inside the
    /// safe area.
    fn assert_top_signs_clear(game: &CarRunner, h: &Headless, quads: &[OverlayQuad], what: &str) {
        let named = [
            ("score plate", plate_bounds(game, h, quads)),
            ("spare life", life_bounds(game, quads)),
            ("×2", double_bounds(game, h, quads)),
            ("pause", pause_bounds(game, h, quads)),
            ("slippery road", yellow_bounds(game, h, quads, true)),
            ("alert", yellow_bounds(game, h, quads, false)),
        ];
        let signs: Vec<(&str, [f32; 4])> = named
            .iter()
            .map(|&(name, found)| {
                (
                    name,
                    found.unwrap_or_else(|| panic!("{what}: no {name} sign")),
                )
            })
            .collect();
        for (i, (a, ra)) in signs.iter().enumerate() {
            for (b, rb) in &signs[i + 1..] {
                let apart = ra[2] <= rb[0] || rb[2] <= ra[0] || ra[3] <= rb[1] || rb[3] <= ra[1];
                assert!(
                    apart,
                    "{what}: the {a} sign {ra:?} overlaps the {b} sign {rb:?}"
                );
            }
        }
        let road = road_ahead_on_screen(game, h);
        assert!(!road.is_empty(), "{what}: the road ahead is on screen");
        for (name, r) in &signs {
            if let Some(p) = road
                .iter()
                .find(|p| p[0] > r[0] && p[0] < r[2] && p[1] > r[1] && p[1] < r[3])
            {
                panic!("{what}: the {name} sign {r:?} covers the road ahead at {p:?}");
            }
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

                // Driving, Up held, a spare life held, a chase on and rain: the
                // score plate, the spare life's sign and the "×2" sign along the
                // top left, the pause button, the slippery road sign and the
                // POLICE PURSUIT sign in the top right, clear of them.
                let (mut game, mut h) = start((game, h));
                game.lives = 1;
                let _ = past_the_fade(&mut game, &mut h);
                game.chase_sign = 1.0;
                game.wet_sign = 1.0;
                game.bonuses.clear();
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
                assert_top_signs_clear(&game, &h, &playing, &what);

                // Game over with a new best and every paint unlocked: the
                // tallest board.
                game.state = GameState::GameOver;
                game.new_best = true;
                game.unlocked_now = (2..CAR_PAINTS.len()).collect();
                let over = hud_frame(&mut game, &mut h);
                assert_within_safe(&over[1..], safe, &format!("{what} game over"));
            }
        }
    }

    #[test]
    fn on_every_device_either_way_up_the_touch_controls_stand_at_its_foot_under_the_car() {
        use stickshift_core::Orientation;
        for device in stickshift_core::DeviceScreen::all() {
            for orientation in [Orientation::Portrait, Orientation::Landscape] {
                let what = format!("{} {orientation:?}", device.id);
                let (game, h) = as_device(device, orientation);
                let (w, ht) = h.renderer().surface_size();
                let [top, right, bottom, left] = h.renderer().safe_area_insets();
                let safe = [left, top, w as f32 - left - right, ht as f32 - top - bottom];
                // Driving, every sign along the top up.
                let (mut game, mut h) = start((game, h));
                game.lives = 1;
                let _ = past_the_fade(&mut game, &mut h);
                (game.chase_sign, game.wet_sign) = (1.0, 1.0);
                game.bonuses.clear();
                h.input_mut().press_key(Key::Up);
                let all = frame_quads(&mut game, &mut h);
                h.input_mut().release_key(Key::Up);
                let layout = game.controls_layout(h.renderer());
                let (controls, signs): (Vec<OverlayQuad>, Vec<OverlayQuad>) =
                    all.into_iter().partition(|q| is_control(&layout, q));
                assert!(
                    controls.len() > 30,
                    "{what}: the wheel and the pedals drawn"
                );
                assert_within_safe(&controls, safe, &format!("{what} controls"));
                // Below every sign along the top.
                let signs_foot = signs
                    .iter()
                    .filter(|q| q.fill != OverlayFill::Solid && q.rect[1] < 0.5 * ht as f32)
                    .map(|q| q.rect[1] + q.rect[3])
                    .fold(0.0, f32::max);
                let controls_top = controls
                    .iter()
                    .map(|q| q.rect[1])
                    .fold(f32::INFINITY, f32::min);
                assert!(
                    controls_top > signs_foot,
                    "{what}: {controls_top} under {signs_foot}"
                );
                // A thumb's width at least, and under the car where there is
                // room for them at their least.
                let points = layout.size / 3.0;
                assert!(points >= 88.0, "{what}: {points} points");
                let back = Vec3::new(0.0, PLAYER_Y + CAR_BOTTOM, CAR_LEN * 0.5);
                let foot = resting_project([w as f32, ht as f32], back).expect("in view")[1];
                let wheel_top = layout.centre[1] - layout.radius();
                let pedal_top = layout.brake[1].min(layout.gas[1]);
                if safe[1] + safe[3] - foot >= crate::config::CONTROLS_SIZE[0] * 3.0 {
                    assert!(
                        wheel_top >= foot && pedal_top >= foot,
                        "{what}: under the car"
                    );
                }
            }
        }
    }

    #[test]
    fn the_wheel_is_drawn_turned_as_it_turns_and_a_pedal_down_as_it_goes_down() {
        let (mut game, mut h) = started();
        let _ = past_the_fade(&mut game, &mut h);
        let layout = game.controls_layout(h.renderer());
        // The yellow mark at the top of the wheel's rim: where it stands
        // across the wheel's centre, and the pedals' edging.
        let frame = |game: &mut CarRunner, h: &mut Headless| {
            let quads: Vec<OverlayQuad> = frame_quads(game, h)
                .into_iter()
                .filter(|q| is_control(&layout, q))
                .collect();
            let mark: Vec<&OverlayQuad> = quads
                .iter()
                .filter(|q| q.color[..3] == HUD_YELLOW[..3] && q.rect[2] < layout.radius() * 0.3)
                .collect();
            assert_eq!(mark.len(), 3, "the mark's three discs");
            let [x, _, w, _] = bounds(mark);
            let across = (x + w) * 0.5 - layout.centre[0];
            // Each pedal's face: the widest quad drawn over its floor not in
            // the shadow's colour, and its colour.
            let face = |pedal: [f32; 4]| {
                quads
                    .iter()
                    .filter(|q| {
                        let c = q.rect[0] + q.rect[2] * 0.5;
                        c >= pedal[0] && c <= pedal[0] + pedal[2]
                    })
                    .find(|q| q.color[3] == 1.0 && q.color[2] < 1.0 || q.color == HUD_WHITE)
                    .map(|q| q.color)
                    .expect("its face")
            };
            (across, face(layout.brake), face(layout.gas))
        };
        let (across, brake, gas) = frame(&mut game, &mut h);
        assert!(across.abs() < 1.0, "straight: {across}");
        assert_eq!((brake, gas), (HUD_WHITE, HUD_WHITE), "both up, edged white");
        // Right held: the mark turns round to the right; Up: the gas goes
        // down, its edging yellowing.
        h.input_mut().press_key(Key::Right);
        h.input_mut().press_key(Key::Up);
        for _ in 0..20 {
            h.run(&mut game, 1);
        }
        let (across, brake, gas) = frame(&mut game, &mut h);
        assert!(across > 0.5 * layout.radius(), "turned right: {across}");
        assert_eq!(brake, HUD_WHITE, "the brake still up");
        assert!(gas[2] < 0.5, "the gas edged yellow: {gas:?}");
        h.input_mut().release_key(Key::Right);
        h.input_mut().release_key(Key::Up);
        // Left: round to the left.
        h.input_mut().press_key(Key::Left);
        for _ in 0..40 {
            h.run(&mut game, 1);
        }
        let (across, _, gas) = frame(&mut game, &mut h);
        assert!(across < -0.5 * layout.radius(), "turned left: {across}");
        assert!(gas[2] > 0.99, "the gas back up, edged white again: {gas:?}");
    }

    #[test]
    fn in_a_window_of_any_shape_the_signs_along_the_top_keep_off_the_road_and_each_other() {
        // Resized to anything from a phone-narrow strip to an ultra-wide one,
        // at either scale, with every sign along the top up.
        for (w, ht) in [
            (1280, 720),
            (800, 600),
            (600, 900),
            (420, 900),
            (360, 640),
            (1000, 1000),
            (2560, 1080),
            (1920, 1200),
        ] {
            for scale in [1.0, 2.0] {
                let what = format!("{w}x{ht} @{scale}x");
                let (game, mut h) = boot(CarRunner::new());
                h.renderer_mut().resize_surface(
                    (w as f32 * scale) as u32,
                    (ht as f32 * scale) as u32,
                    scale,
                );
                let (mut game, mut h) = start((game, h));
                game.lives = 1;
                let _ = past_the_fade(&mut game, &mut h);
                game.chase_sign = 1.0;
                game.wet_sign = 1.0;
                game.bonuses.clear();
                h.input_mut().press_key(Key::Up);
                let playing = hud_frame(&mut game, &mut h);
                h.input_mut().release_key(Key::Up);
                assert_top_signs_clear(&game, &h, &playing, &what);
            }
        }
    }

    #[test]
    fn with_room_the_signs_along_the_top_stand_at_their_size_the_score_s_stacked() {
        // A desktop window has room for them clear of the road as they are:
        // the score's plate with its two signs in a row under it, as on every
        // screen.
        let (mut game, mut h) = started();
        game.lives = 1;
        let _ = past_the_fade(&mut game, &mut h);
        game.chase_sign = 1.0;
        game.bonuses.clear();
        h.input_mut().press_key(Key::Up);
        let playing = hud_frame(&mut game, &mut h);
        let layout = hud_of(&game).layout.get().map(|(_, layout)| layout);
        assert_eq!(layout, Some(TopLayout::FULL));
        let plate = plate_bounds(&game, &h, &playing).expect("plate");
        let life = life_bounds(&game, &playing).expect("spare life");
        let double = double_bounds(&game, &h, &playing).expect("×2");
        assert!(
            life[1] >= plate[3] && double[1] >= plate[3],
            "under the plate"
        );
        let r = top_rects_of(&game, &h);
        assert!(
            (r.life[0] - r.plate[0]).abs() < 0.01 && (r.life[1] - r.double[1]).abs() < 0.01,
            "in a row: {:?} {:?}",
            r.life,
            r.double
        );
        assert!(
            double[0] > (life[0] + life[2]) * 0.5,
            "the ×2 beside the spare life's"
        );
    }

    #[test]
    fn the_signs_along_the_top_never_move_while_driving() {
        // Through curves, speeding up and braking, a crash and a replay, on a
        // phone upright (the tightest screen), the score plate and the alert
        // sign stand exactly where they stood and as big.
        let device = stickshift_core::DeviceScreen::find("iphone-13-mini").expect("device");
        let (game, h) = as_device(device, stickshift_core::Orientation::Portrait);
        let (mut game, mut h) = start((game, h));
        let _ = past_the_fade(&mut game, &mut h);
        let mut pilot = crate::autopilot::Autopilot::new();
        let (mut plate_at, mut alert_at) = (None, None);
        for frame in 0..60 * 40 {
            game.chase_sign = 1.0;
            if game.state == GameState::GameOver {
                h.input_mut().press_key(Key::Space);
            } else {
                h.input_mut().release_key(Key::Space);
                let input = h.input_mut();
                input.release_key(Key::Up);
                input.release_key(Key::Down);
                match (frame / 120) % 3 {
                    0 => input.press_key(Key::Up),
                    1 if frame % 120 < 10 => input.press_key(Key::Down),
                    _ => {}
                }
                let steer = pilot.steer(&game, h.world());
                let input = h.input_mut();
                for (key, held) in [(Key::Left, steer < 0.0), (Key::Right, steer > 0.0)] {
                    if held {
                        input.press_key(key);
                    } else {
                        input.release_key(key);
                    }
                }
            }
            let quads = hud_frame(&mut game, &mut h);
            if !matches!(game.state, GameState::Playing | GameState::Crashing) {
                continue;
            }
            let plate = plate_bounds(&game, &h, &quads).expect("plate");
            assert_eq!(
                *plate_at.get_or_insert(plate),
                plate,
                "the score plate moved"
            );
            if let Some(alert) = sign_bounds(&game, &quads, HUD_YELLOW) {
                // Settled (it drops into place as it first comes up).
                if game.chase_sign >= 0.95 {
                    let at = *alert_at.get_or_insert(alert);
                    assert!(
                        (at[0] - alert[0]).abs() < 0.01 && (at[2] - alert[2]).abs() < 0.01,
                        "the alert sign moved"
                    );
                }
            }
        }
        assert!(plate_at.is_some() && alert_at.is_some());
    }

    #[test]
    fn the_signs_along_the_top_scale_up_with_the_screen_in_the_same_arrangement() {
        let plate_on = |w: u32, ht: u32| {
            let (game, mut h) = boot(CarRunner::new());
            h.renderer_mut().resize_surface(w, ht, 1.0);
            let (mut game, mut h) = start((game, h));
            game.lives = 1;
            let _ = past_the_fade(&mut game, &mut h);
            game.bonuses.clear();
            h.input_mut().press_key(Key::Up);
            let quads = hud_frame(&mut game, &mut h);
            let plate = plate_bounds(&game, &h, &quads).expect("plate");
            let double = double_bounds(&game, &h, &quads).expect("×2");
            assert!(double[1] >= plate[3], "{w}x{ht}: the ×2 under the plate");
            plate[2] - plate[0]
        };
        let sizes = [(375, 812), (800, 600), (1280, 720), (2560, 1440)];
        let widths: Vec<f32> = sizes.iter().map(|&(w, ht)| plate_on(w, ht)).collect();
        for pair in widths.windows(2) {
            assert!(
                pair[1] >= pair[0] - 0.5,
                "bigger screens, bigger signs: {widths:?}"
            );
        }
        assert!(widths[3] > 1.3 * widths[0], "{widths:?}");
    }

    #[test]
    fn a_round_blue_cross_sign_stands_beside_the_score_while_a_spare_life_is_held() {
        use crate::config::{HUD_LIFE_IN, HUD_LIFE_OUT};
        let (mut game, mut h) = start(boot(CarRunner::new().with_extra_life(true)));
        past_the_fade(&mut game, &mut h);
        for _ in 0..(HUD_LIFE_IN / stickshift_core::FIXED_DT).ceil() as usize {
            hud_frame(&mut game, &mut h);
        }
        let quads = hud_frame(&mut game, &mut h);
        let plate = plate_bounds(&game, &h, &quads).expect("plate");
        assert!(
            !sign_quads(&game, &quads, HUD_BLUE).is_empty(),
            "the spare life's sign"
        );
        let sign = life_bounds(&game, &quads).expect("its square");
        // Under the score plate at its left, as tall as it, round, and a
        // white cross on it.
        assert!(sign[1] > plate[3], "under the score plate");
        let rects = top_rects_of(&game, &h);
        assert_round(&game, &quads, rects.life);
        // (Each reaching past its rect by its own corner's falloff.)
        let slack = 0.1 * (plate[3] - plate[1]);
        assert!(
            (sign[0] - plate[0]).abs() < slack
                && ((sign[3] - sign[1]) - (plate[3] - plate[1])).abs() < slack,
            "at the plate's left, as tall as it: {sign:?} against {plate:?}"
        );
        let inside = |q: &&OverlayQuad| {
            let middle = [q.rect[0] + q.rect[2] * 0.5, q.rect[1] + q.rect[3] * 0.5];
            middle[0] > sign[0] && middle[0] < sign[2] && middle[1] > sign[1] && middle[1] < sign[3]
        };
        let cross: Vec<_> = sign_quads(&game, &quads, HUD_WHITE)
            .into_iter()
            .filter(inside)
            .filter(|q| crate::signs::is_cross(q))
            .collect();
        assert_eq!(cross.len(), 1, "a white cross on it");

        // Up held, the "×2" sign stands beside it.
        h.input_mut().press_key(Key::Up);
        let doubled = hud_frame(&mut game, &mut h);
        h.input_mut().release_key(Key::Up);
        let times = bounds(ink_quads(&game, &doubled));
        assert!(times[0] > sign[2], "the ×2 beyond the cross");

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
            let green = plate_bounds(&game, &h, &quads).expect("plate");
            green[2] - green[0]
        };
        // (On screens with room for it as it is, where nothing else sizes it.)
        let window = plate(CarRunner::new(), (1280, 720));
        let big = plate(CarRunner::new(), (2560, 1440));
        assert!(
            (big / window - 2.0f32.sqrt()).abs() < 0.01,
            "{window} then {big}"
        );
        // And no larger past the most it grows.
        let huge = plate(CarRunner::new(), (4000, 3000));
        let most = HUD_SCALE_RANGE[1] / hud_scale([1280.0, 720.0]);
        assert!((huge / window - most).abs() < 0.01, "{huge}");
        // (On a screen with room for it, where nothing else sizes it.)
        let mini = plate(CarRunner::new(), (1280, 720));
        let tuned = plate(
            CarRunner::new().with_device(Some("iphone-13-mini")),
            (1280, 720),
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
            glyphs_in(
                &game,
                &["SCORE", &digits, "STOP", HUD_RAGE_LABEL, HUD_RAGE_LEGEND]
            ),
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
        // top-right corner under the pause button, as tall as the score plate
        // and as wide.
        let surface = h.renderer().surface_size();
        let border = bounds(sign_quads(&game, &quads, HUD_YELLOW));
        let plaque = bounds(sign_quads(&game, &quads, HUD_INK));
        let green = plate_bounds(&game, &h, &quads).expect("plate");
        assert!(
            plaque[0] > surface.0 as f32 * 0.5,
            "on the right: {plaque:?}"
        );
        assert!(plaque[2] <= surface.0 as f32);
        assert!(
            border[0] > plaque[0] && border[2] < plaque[2] && border[1] > plaque[1],
            "the yellow border inside the black: {border:?} in {plaque:?}"
        );
        assert_under_the_pause_button(plaque, green, &game, &h, &quads);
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
                &["SCORE", &digits, "STOP", HUD_CHASE_LABEL, HUD_CHASE_LEGEND]
            ),
            "the score plate, and the sign's lettering"
        );
        let surface = h.renderer().surface_size();
        let yellow = bounds(sign_quads(&game, &quads, HUD_YELLOW));
        let green = plate_bounds(&game, &h, &quads).expect("plate");
        assert!(
            yellow[0] > surface.0 as f32 * 0.5,
            "on the right: {yellow:?}"
        );
        assert!(yellow[2] <= surface.0 as f32, "on the screen");
        // Under the pause button, as tall as the score plate and as wide.
        assert_under_the_pause_button(yellow, green, &game, &h, &quads);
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
            glyphs_in(&game, &["SCORE", &digits, "STOP", "2"]),
            "the score plate, and the sign's 2"
        );
        let green = plate_bounds(&game, &h, &quads).expect("plate");
        let ink = bounds(ink_quads(&game, &quads));
        assert!(ink[1] > green[3], "under the score plate");
        // Its white plate, outer edge to outer edge against the green one's.
        let white = bounds(
            sign_quads(&game, &quads, HUD_WHITE)
                .into_iter()
                .filter(|q| q.rect[1] > green[3]),
        );
        // The quads reach past a plate by an amount that grows with its corner
        // radius, and the two radii differ: compare heights loosely.
        assert!(
            ((white[3] - white[1]) - (green[3] - green[1])).abs() < 5.0,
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
    fn a_spare_life_picked_up_rises_over_the_car_as_a_round_blue_cross_sign() {
        let (mut game, mut h) = started();
        past_the_fade(&mut game, &mut h);
        game.bonuses.push(Bonus {
            kind: BonusKind::Life,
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
        // The spare life's round blue sign, centred over the car and above
        // it, a white cross on it and no points.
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
            glyphs_in(&game, &["SCORE", &digits, "STOP"]),
            "no points on it"
        );
        let cross = sign_quads(&game, &quads, HUD_WHITE).into_iter().any(|q| {
            let middle = [q.rect[0] + q.rect[2] * 0.5, q.rect[1] + q.rect[3] * 0.5];
            crate::signs::is_cross(q)
                && middle[0] > sign[0]
                && middle[0] < sign[2]
                && middle[1] > sign[1]
                && middle[1] < sign[3]
        });
        assert!(cross, "a white cross on it");
        let [l, t, r, b] = sign;
        assert!(((r - l) - (b - t)).abs() < 0.5, "round: as wide as tall");
    }

    #[test]
    fn the_score_plate_and_its_two_signs_stand_as_a_square() {
        // Both signs up: the plate across the top, the spare life's sign and
        // the "×2" under it, each a square, as wide together as the plate,
        // the whole a square.
        let (mut game, mut h) = started();
        game.lives = 1;
        let _ = past_the_fade(&mut game, &mut h);
        game.bonuses.clear();
        h.input_mut().press_key(Key::Up);
        let quads = hud_frame(&mut game, &mut h);
        let plate = plate_bounds(&game, &h, &quads).expect("plate");
        let life = life_bounds(&game, &quads).expect("spare life");
        let double = double_bounds(&game, &h, &quads).expect("×2");
        // Where they stand: the two signs squares of one size, in a row under
        // the plate's left and right edges, the plate as tall as they are, the
        // whole a square.
        let r = top_rects_of(&game, &h);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(
            near(r.life[2], r.double[2]) && near(r.life[3], r.double[3]),
            "the same size"
        );
        assert!(near(r.life[2], r.life[3]), "square: {:?}", r.life);
        assert!(
            near(r.life[0], r.plate[0]),
            "the spare life's under the plate's left edge"
        );
        assert!(
            near(r.double[0] + r.double[2], r.plate[0] + r.plate[2]),
            "the ×2 under its right edge"
        );
        assert!(near(r.life[1], r.double[1]), "in a row");
        assert!(
            near(r.plate[3], r.life[3]),
            "the plate as tall as the signs"
        );
        let foot = r.life[1] + r.life[3] - r.plate[1];
        assert!(
            near(foot, r.plate[2]),
            "the whole a square: {} by {foot}",
            r.plate[2]
        );
        // And each drawn where it stands: its shapes centred on its rect.
        let middle = |b: [f32; 4]| [(b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5];
        let centre = |r: [f32; 4]| [r[0] + r[2] * 0.5, r[1] + r[3] * 0.5];
        for (drawn, rect) in [(plate, r.plate), (life, r.life), (double, r.double)] {
            let (a, b) = (middle(drawn), centre(rect));
            assert!(
                (a[0] - b[0]).abs() < 1.0 && (a[1] - b[1]).abs() < 1.0,
                "{drawn:?} at {rect:?}"
            );
        }

        // Up let go: the "×2" goes, the spare life's sign stays where it was;
        // with no spare life, the "×2" still stands in its own place.
        h.input_mut().release_key(Key::Up);
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(life_bounds(&game, &quads), Some(life));
        game.lives = 0;
        game.life_sign = 0.0;
        h.input_mut().press_key(Key::Up);
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(
            double_bounds(&game, &h, &quads),
            Some(double),
            "the ×2 keeps its place"
        );
    }

    #[test]
    fn each_bonus_has_a_sign_picturing_what_it_was_for() {
        // One bonus of each kind over the car in turn: its sign's colours and
        // its picture's.
        use crate::config::{HUD_BEACON_LIT, HUD_BURST, HUD_THREAD};
        let (mut game, mut h) = started();
        let _ = past_the_fade(&mut game, &mut h);
        let field = OverlayFill::Sdf(hud_of(&game).signs.field);
        let has = |quads: &[OverlayQuad], color: [f32; 4]| {
            quads
                .iter()
                .any(|q| q.fill == field && q.color[..3] == color[..3])
        };
        let [red, blue] = HUD_BEACON_LIT;
        // (kind, the sign's fill, colours its picture has, colours it hasn't)
        type Look = (BonusKind, [f32; 4], Vec<[f32; 4]>, Vec<[f32; 4]>);
        let looks: [Look; 4] = [
            (
                BonusKind::Needle,
                HUD_WHITE,
                vec![HUD_THREAD, HUD_INK],
                vec![HUD_BURST, red],
            ),
            (
                BonusKind::Evaded,
                HUD_YELLOW,
                vec![red, blue, HUD_INK],
                vec![HUD_BURST, HUD_THREAD],
            ),
            (
                BonusKind::CopCrash,
                HUD_YELLOW,
                vec![red, blue, HUD_BURST],
                vec![HUD_THREAD],
            ),
            (
                BonusKind::RivalCrash,
                HUD_INK,
                vec![HUD_YELLOW, HUD_BURST],
                vec![red, HUD_THREAD],
            ),
        ];
        for (kind, fill, with, without) in looks {
            game.bonuses.clear();
            game.chase_sign = 0.0;
            game.rage_sign = 0.0;
            game.bonuses.push(Bonus {
                kind,
                points: 120,
                age: 0.3,
            });
            let quads = hud_frame(&mut game, &mut h);
            assert!(has(&quads, fill), "{kind:?}: its sign's colour");
            for color in with {
                assert!(has(&quads, color), "{kind:?}: has {color:?}");
            }
            for color in without {
                assert!(!has(&quads, color), "{kind:?}: has no {color:?}");
            }
            let digits = game.score().to_string();
            assert_eq!(
                text_quads(&game, &quads).len(),
                glyphs_in(&game, &["SCORE", &digits, "STOP", "+120"]),
                "{kind:?}: its points"
            );
        }
    }

    #[test]
    fn a_near_miss_bonus_rises_over_the_car_and_fades() {
        let (mut game, mut h) = started();
        past_the_fade(&mut game, &mut h);
        game.bonuses.push(Bonus {
            kind: BonusKind::Needle,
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
            glyphs_in(&game, &["SCORE", &digits, "STOP", "+140"]),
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

    /// Boot a game opening on its title, and run it to `seconds` from launch,
    /// the next [`hud_frame`] being the frame after.
    fn opening_at(seconds: f32) -> (CarRunner, Headless) {
        let (mut game, mut h) = boot(CarRunner::new().with_intro());
        let frames = (seconds / stickshift_core::FIXED_DT).round() as u32;
        h.run(&mut game, frames.saturating_sub(1));
        (game, h)
    }

    #[test]
    fn the_settings_are_a_green_sign_over_their_toggles_and_the_fps_count_stands_at_the_top() {
        let (mut game, mut h) = opening_at(Title::prompt_at() + 1.0);
        game.title.as_mut().expect("on the title").open_settings();
        h.run(&mut game, 30);
        let quads = hud_frame(&mut game, &mut h);
        let surface = h.renderer().surface_size();
        assert_within_surface(&quads, surface, "Settings");
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["SETTINGS", "FPS COUNT: OFF", "BACK"]),
            "the sign and its wheel: the OFF-RAMP sign and the main menu faded away",
        );
        // A list: FPS COUNT in its band, BACK under it, nothing over it; and
        // the SETTINGS sign green over the wheel.
        let wheel = game.settings_menu_rects(h.renderer()).expect("their wheel");
        assert_highlights(&game, &quads, wheel.band);
        assert_wheel(&game, &quads, wheel, ["", "FPS COUNT: OFF", "BACK"]);
        let green = sign_bounds(&game, &quads, HUD_GREEN).expect("the SETTINGS sign");
        assert!(green[3] <= wheel.area[1] + 1.0, "{green:?} over the wheel");

        // The FPS count on: its toggle says so, and the count stands small at
        // the top of the screen, in its middle, drawn last, over everything.
        game.show_fps = true;
        game.fps = Some(60);
        let quads = hud_frame(&mut game, &mut h);
        assert_within_surface(&quads, surface, "Settings, the FPS count on");
        let label = format!("{} FPS", game.fps.expect("a count"));
        let count = glyphs_in(&game, &[&label]);
        let text = text_quads(&game, &quads);
        assert_eq!(
            text.len(),
            glyphs_in(&game, &["SETTINGS", "FPS COUNT: ON", "BACK"]) + count,
        );
        let wheel = game.settings_menu_rects(h.renderer()).expect("their wheel");
        assert_wheel(&game, &quads, wheel, ["", "FPS COUNT: ON", "BACK"]);
        let last = &text[text.len() - count..];
        let left = last.iter().map(|q| q.rect[0]).fold(f32::MAX, f32::min);
        let right = last
            .iter()
            .map(|q| q.rect[0] + q.rect[2])
            .fold(0.0, f32::max);
        let bottom = last
            .iter()
            .map(|q| q.rect[1] + q.rect[3])
            .fold(0.0, f32::max);
        let (w, ht) = (surface.0 as f32, surface.1 as f32);
        assert!(
            ((left + right) * 0.5 - w * 0.5).abs() < 0.02 * w,
            "in the middle"
        );
        assert!(right - left < 0.2 * w, "small: {left}..{right} of {w}");
        assert!(
            bottom < 0.08 * ht && bottom < green[1],
            "at the top: {bottom} of {ht}"
        );
        assert!(quads
            .last()
            .is_some_and(|q| std::ptr::eq(q, *last.last().unwrap())));

        // It stands there through a run too, and nowhere while it is off.
        let (mut game, mut h) = started();
        let _ = past_the_fade(&mut game, &mut h);
        game.show_fps = true;
        game.fps = Some(60);
        let quads = hud_frame(&mut game, &mut h);
        let label = format!("{} FPS", game.fps.expect("a count"));
        let count = glyphs_in(&game, &[&label]);
        let text = text_quads(&game, &quads);
        let last = &text[text.len() - count..];
        assert!(
            last.iter().all(|q| q.rect[1] + q.rect[3] < 0.08 * ht),
            "on the road too"
        );
        game.show_fps = false;
        let quads = hud_frame(&mut game, &mut h);
        let text = text_quads(&game, &quads);
        let top = text.iter().filter(|q| q.rect[1] + q.rect[3] < 0.08 * ht);
        assert!(
            top.clone()
                .all(|q| q.rect[0] < 0.3 * w || q.rect[0] > 0.7 * w),
            "off"
        );
    }

    /// The frame's quads drawing the engine's logo.
    fn engine_logo_quads<'q>(game: &CarRunner, quads: &'q [OverlayQuad]) -> Vec<&'q OverlayQuad> {
        let logo = OverlayFill::Textured(hud_of(game).engine_logo.texture);
        quads.iter().filter(|q| q.fill == logo).collect()
    }

    #[test]
    fn the_title_opens_on_the_engines_logo_then_the_sign_then_the_drones_view_and_main_menu() {
        // The engine's logo, alone on black, in the middle of the screen.
        let (mut game, mut h) = opening_at(1.6);
        let (w, ht) = h.renderer().surface_size();
        let (w, ht) = (w as f32, ht as f32);
        let quads = hud_frame(&mut game, &mut h);
        let wash = assert_wash_first(&quads, (w as u32, ht as u32), "the engine's logo");
        assert_eq!(wash, HUD_BLACK_COLOR, "on black");
        let logo = engine_logo_quads(&game, &quads);
        assert_eq!(logo.len(), 1, "the engine's logo, once");
        assert_eq!(logo[0].color, [1.0; 4], "in its own colours, all there");
        let [x, y, lw, lh] = logo[0].rect;
        assert!(((x + lw * 0.5) - w * 0.5).abs() < 1.0 && ((y + lh * 0.5) - ht * 0.5).abs() < 1.0);
        let [iw, ih] = hud_of(&game).engine_logo.size;
        assert!(
            (lw / lh - iw as f32 / ih as f32).abs() < 1e-3,
            "not stretched"
        );
        assert!(lw > 0.3 * w && lw < 0.9 * w, "{lw} of {w}");
        assert!(text_quads(&game, &quads).is_empty(), "and nothing else");
        assert!(sign_quads(&game, &quads, HUD_GREEN).is_empty());

        // Then the game's sign, alone on black.
        let (mut game, mut h) = opening_at(Title::reveal_at() - 0.05);
        let quads = hud_frame(&mut game, &mut h);
        let wash = assert_wash_first(&quads, (w as u32, ht as u32), "the sign");
        assert_eq!(wash, HUD_BLACK_COLOR, "still on black");
        assert!(
            engine_logo_quads(&game, &quads).is_empty(),
            "the engine's logo gone"
        );
        assert!(
            !sign_quads(&game, &quads, HUD_GREEN).is_empty(),
            "the sign up"
        );
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &[HUD_WORDMARK]),
            "the sign's legend alone: no menu yet",
        );

        // Then the drone's view, no black over it: the sign high over it and
        // the main menu low, the middle of the screen clear.
        let (mut game, mut h) = opening_at(Title::prompt_at() + 1.0);
        let quads = hud_frame(&mut game, &mut h);
        assert!(
            !quads
                .iter()
                .any(|q| q.fill == OverlayFill::Solid && q.rect == [0.0, 0.0, w, ht]),
            "no black over the drone's view",
        );
        let expected = glyphs_in(&game, &[HUD_WORDMARK, "QUIT", "DRIVE", "HANDBOOK"]);
        assert_eq!(
            text_quads(&game, &quads).len(),
            expected,
            "the sign and the menu's buttons, and no hint"
        );
        let high = |q: &&OverlayQuad| q.rect[1] + q.rect[3] * 0.5 < 0.5 * ht;
        let sign = bounds(
            sign_quads(&game, &quads, HUD_GREEN)
                .into_iter()
                .filter(high),
        );
        assert!(sign[3] < 0.5 * ht, "the sign high: {sign:?}");
        // The wheel on nothing: no green but the sign's. Low on the screen,
        // its band highlighted, DRIVE in it, HANDBOOK under it and
        // QUIT over it, round the wheel, each smaller and fainter (CARS,
        // round the back, unseen).
        assert!(
            sign_quads(&game, &quads, HUD_GREEN).iter().all(high),
            "only the sign is green"
        );
        let wheel = game.main_menu_rects(h.renderer()).expect("its wheel");
        assert_highlights(&game, &quads, wheel.band);
        assert!(wheel.area[1] > 0.55 * ht, "the wheel low: {:?}", wheel.area);
        assert!(wheel.area[1] + wheel.area[3] < ht, "on the screen");
        assert_wheel(&game, &quads, wheel, ["QUIT", "DRIVE", "HANDBOOK"]);
        let font = OverlayFill::Sdf(hud_of(&game).font.texture);
        let legends: Vec<&OverlayQuad> = quads
            .iter()
            .filter(|q| q.fill == font && q.rect[1] > sign[3])
            .collect();
        let prompt = bounds(legends);
        assert!(prompt[1] > 0.6 * ht, "the menu low: {prompt:?}");
    }

    /// That the wheel at `rects` in `quads` reads `[over, in, under]` its
    /// band: the item in it full size and white, those over and under it
    /// smaller and fainter, as the drum turns them away.
    fn assert_wheel(
        game: &CarRunner,
        quads: &[OverlayQuad],
        rects: crate::wheel::WheelRects,
        [over, band, under]: [&str; 3],
    ) {
        let text = text_quads(game, quads);
        let [_, top, _, tall] = rects.band;
        let within = |from: f32, to: f32| -> Vec<&&OverlayQuad> {
            text.iter()
                .filter(|q| {
                    let middle = q.rect[1] + q.rect[3] * 0.5;
                    middle >= from
                        && middle < to
                        && q.rect[0] >= rects.area[0]
                        && q.rect[0] <= rects.area[0] + rects.area[2]
                })
                .collect()
        };
        let (above, inside, below) = (
            within(rects.area[1] - 2.0, top),
            within(top, top + tall),
            within(top + tall, rects.area[1] + rects.area[3] + 2.0),
        );
        assert_eq!(inside.len(), glyphs_in(game, &[band]), "{band} in the band");
        assert_eq!(above.len(), glyphs_in(game, &[over]), "{over} over it");
        assert_eq!(below.len(), glyphs_in(game, &[under]), "{under} under it");
        assert!(inside.iter().all(|q| q.color == HUD_WHITE));
        // Each one's letters' usual height (the middle one's): a Q's tail
        // makes its glyph taller than the other capitals'.
        let usual = |qs: &[&&OverlayQuad]| {
            let mut tall: Vec<f32> = qs.iter().map(|q| q.rect[3]).collect();
            tall.sort_by(f32::total_cmp);
            tall.get(tall.len() / 2).copied().unwrap_or(0.0)
        };
        for side in [&above, &below] {
            assert!(side.iter().all(|q| q.color[3] < 0.8), "fainter");
            assert!(usual(side) < 0.85 * usual(&inside), "smaller");
        }
    }

    /// That the one button highlighted in `quads` is the one at `rect`: the
    /// faint white wash under its lettering filling it.
    fn assert_highlights(game: &CarRunner, quads: &[OverlayQuad], rect: [f32; 4]) {
        let field = OverlayFill::Sdf(hud_of(game).signs.field);
        let washes: Vec<&OverlayQuad> = quads
            .iter()
            .filter(|q| q.fill == field && q.color == crate::config::HUD_BUTTON_WASH)
            .collect();
        assert!(!washes.is_empty(), "a highlight");
        let wash = bounds(washes);
        let middle = [(wash[0] + wash[2]) * 0.5, (wash[1] + wash[3]) * 0.5];
        assert!(
            (middle[0] - (rect[0] + rect[2] * 0.5)).abs() < 1.0
                && (middle[1] - (rect[1] + rect[3] * 0.5)).abs() < 1.0,
            "the highlight {wash:?} on {rect:?}",
        );
    }

    #[test]
    fn the_sign_and_main_menu_fade_away_as_the_car_comes_in_and_the_score_fades_up() {
        let (mut game, mut h) = opening_at(Title::prompt_at() + 0.5);
        h.input_mut().press_key(Key::Space);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Space);
        assert_eq!(game.state, GameState::Arriving);
        // Going as the car comes in.
        let fading = hud_frame(&mut game, &mut h);
        let alphas: Vec<f32> = text_quads(&game, &fading)
            .iter()
            .map(|q| q.color[3])
            .collect();
        assert!(
            !alphas.is_empty() && alphas.iter().all(|&a| a > 0.0 && a < 1.0),
            "{alphas:?}"
        );
        h.run(
            &mut game,
            (crate::config::TITLE_OUT / stickshift_core::FIXED_DT) as u32,
        );
        let gone = hud_frame(&mut game, &mut h);
        assert!(text_quads(&game, &gone).is_empty(), "the menu gone");
        assert!(gone.is_empty(), "and nothing at all over the car coming in");
        // The player has it: the score up over the scene, fading up.
        while game.state == GameState::Arriving {
            h.run(&mut game, 1);
        }
        let first = hud_frame(&mut game, &mut h);
        let surface = h.renderer().surface_size();
        let plate: Vec<&OverlayQuad> = first
            .iter()
            .filter(|q| in_score_corner(q, surface))
            .collect();
        assert!(!plate.is_empty(), "the score is up");
        assert!(plate.iter().all(|q| q.color[3] < 0.5), "fading up");
        assert!(
            !first.iter().any(|q| q.fill == OverlayFill::Solid
                && q.color[3] > 0.0
                && q.rect[2] == surface.0 as f32),
            "no black to fade from",
        );
        h.run(
            &mut game,
            (HUD_FADE_SECONDS / stickshift_core::FIXED_DT) as u32,
        );
        let up = hud_frame(&mut game, &mut h);
        let plate: Vec<&OverlayQuad> = up.iter().filter(|q| in_score_corner(q, surface)).collect();
        assert!(plate.iter().any(|q| q.color[3] == 1.0), "all there");
    }

    #[test]
    fn the_title_fits_an_upright_phone_and_a_wide_window() {
        for (w, ht) in [(393u32, 852u32), (2560, 1080), (800, 600)] {
            let (mut game, mut h) = opening_at(Title::prompt_at() + 1.0);
            h.renderer_mut().resize_surface(w, ht, 1.0);
            let quads = hud_frame(&mut game, &mut h);
            assert_within_surface(&quads, (w, ht), "the title");
            let sign = bounds(sign_quads(&game, &quads, HUD_GREEN));
            let font = OverlayFill::Sdf(hud_of(&game).font.texture);
            let below = bounds(
                quads
                    .iter()
                    .filter(|q| q.fill == font && q.rect[1] > sign[3]),
            );
            assert!(below[1] > sign[3], "{w}x{ht}: the menu under the sign");
            let (mut game, mut h) = opening_at(1.6);
            h.renderer_mut().resize_surface(w, ht, 1.0);
            let quads = hud_frame(&mut game, &mut h);
            assert_within_surface(&quads, (w, ht), "the engine's logo");
            assert_eq!(engine_logo_quads(&game, &quads).len(), 1);
        }
    }

    #[test]
    fn the_pause_button_and_the_alert_sign_stand_as_the_score_squares_mirror() {
        // Everything up: a spare life, Up held, a chase on.
        let (mut game, mut h) = started();
        game.lives = 1;
        let _ = past_the_fade(&mut game, &mut h);
        game.chase_sign = 1.0;
        game.bonuses.clear();
        h.input_mut().press_key(Key::Up);
        let quads = hud_frame(&mut game, &mut h);
        // Where they stand: the pause button a square the size of the spare
        // life's, level with the score plate, in the corner; the square beside
        // it; and the alert sign under the two, as wide and as tall as the
        // plate: the whole a square the size of the score's, its foot level.
        let r = top_rects_of(&game, &h);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(
            near(r.pause[2], r.pause[3]) && near(r.pause[2], r.life[2]),
            "{:?}",
            r.pause
        );
        assert!(near(r.pause[1], r.plate[1]), "level with the plate's top");
        assert!(
            near(r.spare[1], r.pause[1]) && near(r.spare[2], r.pause[2]),
            "the square beside it"
        );
        assert!(r.spare[0] + r.spare[2] < r.pause[0], "left of it");
        assert!(
            near(r.alert[0], r.spare[0]),
            "under them, from the square's left"
        );
        assert!(
            near(r.alert[0] + r.alert[2], r.pause[0] + r.pause[2]),
            "to the pause's right"
        );
        assert!(
            near(r.alert[2], r.plate[2]) && near(r.alert[3], r.plate[3]),
            "the plate's size"
        );
        assert!(
            near(r.alert[1] + r.alert[3], r.life[1] + r.life[3]),
            "its foot level with the left's"
        );
        // Drawn where they stand: the stop sign's octagon filling its square,
        // the alert sign centred on its rect.
        let pause = pause_bounds(&game, &h, &quads).expect("pause");
        let alert = sign_bounds(&game, &quads, HUD_YELLOW).expect("alert");
        let rect = |b: [f32; 4]| [b[0], b[1], b[2] - b[0], b[3] - b[1]];
        for (a, b) in rect(pause).iter().zip(r.pause) {
            assert!(
                (a - b).abs() < 1.0,
                "the stop sign filling its square: {pause:?} {:?}",
                r.pause
            );
        }
        let middle = (alert[0] + alert[2]) * 0.5;
        assert!(
            (middle - (r.alert[0] + r.alert[2] * 0.5)).abs() < 1.0,
            "{alert:?} {:?}",
            r.alert
        );
        // And the pause button's rect, as the game hit-tests it, is that.
        let hit = game.pause_button_rect(h.renderer()).expect("its rect");
        assert_eq!(hit, r.pause);
    }

    #[test]
    fn paused_the_scene_and_the_hud_dim_under_the_pause_menu() {
        let (mut game, mut h) = started();
        let _ = past_the_fade(&mut game, &mut h);
        h.input_mut().press_key(Key::Escape);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Escape);
        assert_eq!(game.state, GameState::Paused);
        let quads = hud_frame(&mut game, &mut h);
        let surface = h.renderer().surface_size();
        assert_within_surface(&quads, surface, "Paused");
        // The driving HUD first, then the dim over it, then the menu.
        let (w, ht) = (surface.0 as f32, surface.1 as f32);
        let dim = quads
            .iter()
            .position(|q| q.fill == OverlayFill::Solid && q.rect == [0.0, 0.0, w, ht])
            .expect("a dim");
        assert_eq!(quads[dim].color, HUD_DIM_COLOR);
        assert!(
            plate_bounds(&game, &h, &quads[..dim]).is_some(),
            "the score under it"
        );
        assert!(
            pause_bounds(&game, &h, &quads[..dim]).is_some(),
            "the pause button too"
        );
        let menu = &quads[dim + 1..];
        let digits = game.score().to_string();
        assert_eq!(
            text_quads(&game, menu).len(),
            glyphs_in(&game, &["PAUSED", "RESUME", "QUIT"]),
            "the sign and the two buttons over it",
        );
        assert_eq!(
            text_quads(&game, &quads[..dim]).len(),
            glyphs_in(&game, &["SCORE", &digits, "STOP"]),
        );
        // A wheel: RESUME in its band, QUIT under it, nothing over it (a
        // list, not going round), in the middle; nothing green but the
        // PAUSED sign, over the wheel.
        let wheel = game.pause_menu_rects(h.renderer()).expect("its wheel");
        assert_highlights(&game, menu, wheel.band);
        assert_wheel(&game, menu, wheel, ["", "RESUME", "QUIT"]);
        let green = sign_bounds(&game, menu, HUD_GREEN).expect("the PAUSED sign");
        assert!(
            green[3] <= wheel.area[1] + 1.0,
            "only the PAUSED sign green, over the wheel: {green:?}"
        );
        let middle = wheel.band[0] + wheel.band[2] * 0.5;
        assert!((middle - w * 0.5).abs() < 1.0, "centred: {wheel:?}");
        // Down turns QUIT up into the band, RESUME over it, the band standing
        // still.
        h.input_mut().press_key(Key::Down);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Down);
        h.run(&mut game, 30);
        assert_eq!(
            PauseChoice::ALL[game.pause_wheel.picked()],
            PauseChoice::Quit
        );
        let quads = hud_frame(&mut game, &mut h);
        let dim = quads
            .iter()
            .position(|q| q.fill == OverlayFill::Solid && q.rect == [0.0, 0.0, w, ht])
            .expect("a dim");
        let menu = &quads[dim + 1..];
        assert_eq!(game.pause_menu_rects(h.renderer()), Some(wheel));
        assert_highlights(&game, menu, wheel.band);
        assert_wheel(&game, menu, wheel, ["RESUME", "QUIT", ""]);
    }

    #[test]
    fn the_main_menu_the_showroom_the_handbook_and_the_pause_menu_fit_every_device_either_way_up() {
        use stickshift_core::Orientation;
        // One game on its main menu, one in the showroom and one paused, each
        // put on every screen in turn.
        let (mut showroom, mut sh) = in_the_showroom();
        let (mut handbook, mut bh) = in_the_handbook();
        let (mut menu, mut mh) = boot(CarRunner::new().with_intro());
        if let Some(title) = menu.title.as_mut() {
            title.clock = Title::prompt_at() + 1.0;
        }
        let (mut paused, mut ph) = started();
        let _ = past_the_fade(&mut paused, &mut ph);
        ph.input_mut().press_key(Key::Escape);
        ph.run(&mut paused, 1);
        ph.input_mut().release_key(Key::Escape);
        assert_eq!(paused.state, GameState::Paused);
        for device in stickshift_core::DeviceScreen::all() {
            for orientation in [Orientation::Portrait, Orientation::Landscape] {
                let what = format!("{} {orientation:?}", device.id);
                let (w, ht) = device.size(orientation);
                let insets = device.safe_area(orientation).map(|i| i * 3.0);
                let fit = |game: &mut CarRunner, h: &mut Headless| {
                    game.device = Some(device.id);
                    let renderer = h.renderer_mut();
                    renderer.resize_surface(w * 3, ht * 3, 3.0);
                    renderer.set_safe_area_insets(insets);
                };
                let [top, right, bottom, left] = insets;
                let safe = [
                    left,
                    top,
                    (w * 3) as f32 - left - right,
                    (ht * 3) as f32 - top - bottom,
                ];
                // The main menu: within the safe area, its wheel clear of the
                // sign.
                fit(&mut menu, &mut mh);
                let quads = hud_frame(&mut menu, &mut mh);
                assert_within_safe(&quads, safe, &format!("{what} main menu"));
                let wheel = menu.main_menu_rects(mh.renderer()).expect("its wheel");
                let high = |q: &&OverlayQuad| q.rect[1] + q.rect[3] * 0.5 < wheel.area[1];
                let sign = bounds(
                    sign_quads(&menu, &quads, HUD_GREEN)
                        .into_iter()
                        .filter(high),
                );
                assert!(
                    sign[3] <= wheel.area[1] + 4.0,
                    "{what}: the sign over the wheel"
                );
                // The showroom: within the safe area, its sign clear of the
                // U-turn sign, the hint plate's place under it, and the wheel
                // of the paints under that.
                fit(&mut showroom, &mut sh);
                let quads = hud_frame(&mut showroom, &mut sh);
                assert_within_safe(&quads, safe, &format!("{what} showroom"));
                let rects = showroom.showroom_rects(sh.renderer()).expect("arrows");
                let sign = bounds(sign_quads(&showroom, &quads, HUD_GREEN));
                let back = rects.back;
                assert!(
                    sign[2] <= back[0],
                    "{what}: the sign clear of the U-turn sign"
                );
                let (hint, area) = (rects.hint, rects.paints.area);
                assert!(hint[1] > sign[1], "{what}: the hint under the sign");
                assert!(
                    hint[1] + hint[3] <= area[1],
                    "{what}: the wheel under the hint"
                );
                let [_, top, width, _] = safe;
                assert!(
                    hint[0] >= safe[0] && hint[0] + hint[2] <= safe[0] + width && hint[1] >= top,
                    "{what}: the hint within the safe area"
                );
                // The handbook: within the safe area, every page set whole
                // on its paper.
                fit(&mut handbook, &mut bh);
                for number in 0..PAGES.len() {
                    let quads = hud_frame(&mut handbook, &mut bh);
                    assert_within_safe(&quads, safe, &format!("{what} handbook"));
                    let page = handbook.showroom_rects(bh.renderer()).expect("a page").page;
                    assert_page(&handbook, &quads, page, number, &what);
                    bh.input_mut().press_key(Key::Right);
                    bh.run(&mut handbook, 1);
                    bh.input_mut().release_key(Key::Right);
                    bh.run(&mut handbook, 40);
                }
                for _ in 0..PAGES.len() {
                    bh.input_mut().press_key(Key::Left);
                    bh.run(&mut handbook, 1);
                    bh.input_mut().release_key(Key::Left);
                }
                bh.run(&mut handbook, 40);
                // Paused: the pause menu within the safe area.
                fit(&mut paused, &mut ph);
                let quads = hud_frame(&mut paused, &mut ph);
                let dim = quads
                    .iter()
                    .position(|q| q.color == HUD_DIM_COLOR)
                    .expect("the dim");
                assert_within_safe(&quads[dim + 1..], safe, &format!("{what} pause menu"));
            }
        }
    }

    /// A game on its main menu gone to the showroom, its car shown.
    fn in_the_showroom() -> (CarRunner, Headless) {
        let (mut game, mut h) = boot(CarRunner::new().with_intro());
        if let Some(title) = game.title.as_mut() {
            title.clock = Title::prompt_at() + 1.0;
        }
        for key in [Key::Down, Key::Down, Key::Space] {
            h.input_mut().press_key(key);
            h.run(&mut game, 1);
            h.input_mut().release_key(key);
        }
        assert_eq!(game.state, GameState::Showroom);
        h.run(
            &mut game,
            (SHOWROOM_IN / stickshift_core::FIXED_DT).ceil() as u32 + 1,
        );
        assert!(game.showroom.is_some_and(|show| show.ready()));
        (game, h)
    }

    /// A game on its main menu gone to the driver's handbook, its first page
    /// shown.
    fn in_the_handbook() -> (CarRunner, Headless) {
        let (mut game, mut h) = boot(CarRunner::new().with_intro());
        if let Some(title) = game.title.as_mut() {
            title.clock = Title::prompt_at() + 1.0;
        }
        for key in [Key::Down, Key::Space] {
            h.input_mut().press_key(key);
            h.run(&mut game, 1);
            h.input_mut().release_key(key);
        }
        assert_eq!(game.state, GameState::Showroom);
        h.run(
            &mut game,
            (SHOWROOM_IN / stickshift_core::FIXED_DT).ceil() as u32 + 1,
        );
        assert!(game.showroom.is_some_and(|show| show.ready()));
        (game, h)
    }

    /// Every piece of lettering on handbook page `page`: its rules', their
    /// signs' (the "×2" sign's 2, the stop sign's STOP), and its foot's.
    fn page_lines(page: &Page, number: usize) -> Vec<String> {
        let mut lines = vec![page.section.to_string(), page.title.to_string()];
        for rule in page.rules {
            lines.push(format!("{} {}", rule.number, rule.heading));
            lines.push(rule.text.to_string());
            match rule.sign {
                Some(Sign::Double) => lines.push("2".to_string()),
                Some(Sign::Stop) => lines.push("STOP".to_string()),
                _ => {}
            }
        }
        lines.push("DRIVER'S HANDBOOK".to_string());
        lines.push(format!("PAGE {} OF {}", number + 1, PAGES.len()));
        lines
    }

    /// That the lettering in `quads` is the handbook's sign's and page
    /// `number`'s, all of it, and the page's lies within `page`.
    fn assert_page(
        game: &CarRunner,
        quads: &[OverlayQuad],
        page: [f32; 4],
        number: usize,
        what: &str,
    ) {
        let lines = page_lines(&PAGES[number], number);
        let mut all: Vec<&str> = lines.iter().map(String::as_str).collect();
        all.push("HANDBOOK");
        assert_eq!(
            text_quads(game, quads).len(),
            glyphs_in(game, &all),
            "{what}: page {number}'s lettering, and the sign's"
        );
        let on_page = text_quads(game, quads)
            .into_iter()
            .filter(|q| q.rect[1] > page[1] - 1.0);
        for q in on_page {
            let middle = [q.rect[0] + q.rect[2] * 0.5, q.rect[1] + q.rect[3] * 0.5];
            assert!(
                middle[0] > page[0]
                    && middle[0] < page[0] + page[2]
                    && middle[1] < page[1] + page[3],
                "{what}: on the page: {:?} in {page:?}",
                q.rect
            );
        }
    }

    /// Whether `rect`'s middle is inside `within` (`[x, y, w, h]`).
    fn middle_in(rect: [f32; 4], within: [f32; 4]) -> bool {
        let [x, y] = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        x >= within[0] && x <= within[0] + within[2] && y >= within[1] && y <= within[1] + within[3]
    }

    /// How many of `quads` are drawn in `colour` with their middles in
    /// `rect`.
    fn coloured_in(quads: &[OverlayQuad], colour: [f32; 4], rect: [f32; 4]) -> usize {
        quads
            .iter()
            .filter(|q| q.color == colour && middle_in(q.rect, rect))
            .count()
    }

    #[test]
    fn the_showroom_has_its_sign_where_the_score_stands_a_wheel_of_ribbons_and_a_u_turn_sign() {
        let (mut game, mut h) = in_the_showroom();
        let quads = hud_frame(&mut game, &mut h);
        let (sw, sh) = h.renderer().surface_size();
        let (w, ht) = (sw as f32, sh as f32);
        assert!(
            !quads
                .iter()
                .any(|q| q.fill == OverlayFill::Solid && q.rect == [0.0, 0.0, w, ht]),
            "nothing over the scene"
        );
        // Its lettering: the sign, and over the wheel's band the hidden
        // paint, round from the last; no hint, the car's own paint shown.
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["CARS", "..."]),
        );
        assert!(sign_quads(&game, &quads, HUD_YELLOW).is_empty(), "no hint");
        // The green sign where the score's plate stands while driving, as
        // tall, clear of the U-turn sign, which stands where the pause button
        // does: a white sign, its arrow in ink.
        let tops = top_rects_of(&game, &h);
        let rects = game.showroom_rects(h.renderer()).expect("its buttons");
        let sign = bounds(sign_quads(&game, &quads, HUD_GREEN));
        let plate = tops.plate;
        let outset = (sign[3] - sign[1] - plate[3]) * 0.5;
        assert!(
            (0.0..8.0).contains(&outset)
                && (sign[0] + outset - plate[0]).abs() < 1.0
                && (sign[1] + outset - plate[1]).abs() < 1.0,
            "where the score stands: {sign:?} {plate:?}"
        );
        assert!(sign[2] < rects.back[0], "clear of the U-turn sign");
        assert_eq!(Some(rects.back), game.pause_button_rect(h.renderer()));
        let in_corner = |q: &&&OverlayQuad| middle_in(q.rect, rects.back);
        assert!(sign_quads(&game, &quads, HUD_WHITE)
            .iter()
            .any(|q| in_corner(&q)));
        assert!(sign_quads(&game, &quads, HUD_INK)
            .iter()
            .any(|q| in_corner(&q)));
        assert!(rects.back[0] > 0.75 * w && rects.back[1] < 0.2 * ht);
        // The wheel low, where the main menu's stands, the middle of the
        // screen clear for the car; in its band the car's own paint as a
        // ribbon, yellow with a black stripe; under it, fainter, white's.
        let wheel = rects.paints;
        assert!(wheel.area[1] > 0.55 * ht, "the wheel low: {wheel:?}");
        assert!(wheel.area[1] + wheel.area[3] < ht, "on the screen");
        assert_highlights(&game, &quads, wheel.band);
        let ribbon = |paint: usize, opaque: f32| {
            let (body, stripe) = CAR_PAINTS[paint].swatch();
            (paint_colour(body, opaque), paint_colour(stripe, opaque))
        };
        let (yellow, black) = ribbon(0, 1.0);
        assert!(
            coloured_in(&quads, yellow, wheel.band) > 0,
            "a yellow ribbon"
        );
        assert!(coloured_in(&quads, black, wheel.band) > 0, "a black stripe");
        let under = [
            wheel.area[0],
            wheel.band[1] + wheel.band[3],
            wheel.area[2],
            wheel.area[1] + wheel.area[3] - wheel.band[1] - wheel.band[3],
        ];
        let (white, _) = CAR_PAINTS[1].swatch();
        assert!(
            quads
                .iter()
                .any(|q| q.color[..3] == paint_colour(white, 1.0)[..3]
                    && q.color[3] < 0.8
                    && middle_in(q.rect, under)),
            "white under it, fainter"
        );
        // Down: white's ribbon turns up into the band, the band standing
        // still; white is unlocked from the start, so no hint. Down again:
        // blue's, locked, and its hint hangs under the sign, where the spare
        // life's sign stands while driving, on a yellow plate, in black.
        let turn = |game: &mut CarRunner, h: &mut Headless, key: Key| {
            h.input_mut().press_key(key);
            h.run(game, 1);
            h.input_mut().release_key(key);
            h.run(game, 30);
        };
        turn(&mut game, &mut h, Key::Down);
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(
            game.showroom_rects(h.renderer()),
            Some(rects),
            "standing still"
        );
        let (white, black) = ribbon(1, 1.0);
        assert!(
            coloured_in(&quads, white, wheel.band) > 0
                && coloured_in(&quads, black, wheel.band) > 0
        );
        assert!(sign_quads(&game, &quads, HUD_YELLOW).is_empty(), "no hint");
        turn(&mut game, &mut h, Key::Down);
        let quads = hud_frame(&mut game, &mut h);
        let (blue, white) = ribbon(2, 1.0);
        assert!(
            coloured_in(&quads, blue, wheel.band) > 0 && coloured_in(&quads, white, wheel.band) > 0
        );
        let hint = rects.hint;
        assert_eq!(
            [hint[0], hint[1], hint[3]],
            [plate[0], tops.life[1], tops.life[3]]
        );
        let drawn = bounds(sign_quads(&game, &quads, HUD_YELLOW));
        let centre = |b: [f32; 4]| [(b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5];
        let [px, py] = centre(drawn);
        assert!(
            (px - (hint[0] + hint[2] * 0.5)).abs() < 1.0
                && (py - (hint[1] + hint[3] * 0.5)).abs() < 1.0,
            "the plate where it hangs: {drawn:?} {hint:?}"
        );
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["CARS", "15K"]),
        );
        // On round to the hidden one, in the band as its name: no hint.
        for _ in 0..3 {
            turn(&mut game, &mut h, Key::Down);
        }
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(game.showroom.map(|s| s.shown), Some(CAR_PAINTS.len() - 1));
        assert!(sign_quads(&game, &quads, HUD_YELLOW).is_empty(), "no hint");
        assert_eq!(
            text_quads(&game, &quads).len(),
            glyphs_in(&game, &["CARS", "..."]),
        );
        // With a best of 50,000, it is unlocked: the rival's ribbon, black
        // with a yellow stripe, and no name.
        game.best_ever = 50_000;
        let quads = hud_frame(&mut game, &mut h);
        let (black, yellow) = ribbon(CAR_PAINTS.len() - 1, 1.0);
        assert!(
            coloured_in(&quads, black, wheel.band) > 0
                && coloured_in(&quads, yellow, wheel.band) > 0
        );
        assert_eq!(text_quads(&game, &quads).len(), glyphs_in(&game, &["CARS"]),);
    }

    #[test]
    fn the_handbook_shows_a_page_of_paper_at_a_time_its_rules_beside_their_signs() {
        let (mut game, mut h) = in_the_handbook();
        let quads = hud_frame(&mut game, &mut h);
        let rects = game.showroom_rects(h.renderer()).expect("its page");
        let page = rects.page;
        // Its sign where the score stands, reading HANDBOOK; the
        // first page, all of it on the paper; no wheel, no hint.
        let tops = top_rects_of(&game, &h);
        let sign = bounds(
            sign_quads(&game, &quads, HUD_GREEN)
                .into_iter()
                .filter(|q| q.rect[1] + q.rect[3] < page[1]),
        );
        assert!((sign[0] - tops.plate[0]).abs() < 8.0 && (sign[1] - tops.plate[1]).abs() < 8.0);
        assert_page(&game, &quads, page, 0, "the first");
        assert!(sign_quads(&game, &quads, HUD_YELLOW)
            .iter()
            .all(|q| middle_in(q.rect, page)));
        // The paper, filling the page's place, under the sign, its section's
        // green band across its top.
        let paper = bounds(quads.iter().filter(|q| q.color == crate::config::HUD_PAPER));
        assert!(
            (paper[0] - page[0]).abs() < 4.0 && (paper[2] - page[0] - page[2]).abs() < 4.0,
            "{paper:?} {page:?}"
        );
        assert!(paper[1] > tops.plate[1] + tops.plate[3], "under the sign");
        assert!(sign_quads(&game, &quads, HUD_GREEN)
            .iter()
            .any(|q| middle_in(q.rect, [page[0], page[1], page[2], page[3] * 0.25])));
        // Its rules' signs: the stop sign's red among them.
        assert!(quads
            .iter()
            .any(|q| q.color == crate::config::HUD_STOP_RED && middle_in(q.rect, page)));
        // Under it, a dot for each page, the first white, the rest faint.
        let under = [
            page[0],
            page[1] + page[3],
            page[2],
            h.renderer().surface_size().1 as f32,
        ];
        let dots = |alpha: f32| {
            bounds(
                sign_quads(&game, &quads, [1.0, 1.0, 1.0, alpha])
                    .into_iter()
                    .filter(|q| middle_in(q.rect, under)),
            )
        };
        let (white, faint) = (dots(1.0), dots(0.4));
        let across = |b: [f32; 4]| b[2] - b[0];
        assert!(
            across(faint) > 2.5 * across(white) && white[2] < faint[2],
            "one white dot, the first, and two faint: {white:?} {faint:?}"
        );
        // Right: the next page, all of it, in the same place.
        h.input_mut().press_key(Key::Right);
        h.run(&mut game, 1);
        h.input_mut().release_key(Key::Right);
        h.run(&mut game, 30);
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(game.showroom_rects(h.renderer()), Some(rects));
        assert_page(&game, &quads, page, 1, "the second");
    }

    #[test]
    fn a_slippery_road_sign_stands_beside_the_pause_button_while_it_rains() {
        use crate::config::{HUD_WET_IN, HUD_WET_OUT};
        use crate::weather::Weather;
        let (mut game, mut h) = start(boot(CarRunner::new().with_weather(Some(Weather::Rain))));
        let _ = past_the_fade(&mut game, &mut h);
        for _ in 0..(HUD_WET_IN / stickshift_core::FIXED_DT).ceil() as usize {
            hud_frame(&mut game, &mut h);
        }
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(game.wet_sign, 1.0, "up in the rain");
        let sign = yellow_bounds(&game, &h, &quads, true).expect("the slippery road sign");
        let pause = pause_bounds(&game, &h, &quads).expect("the pause button");
        // A diamond the size of the pause button's square, beside it, level.
        let size = |b: [f32; 4]| [b[2] - b[0], b[3] - b[1]];
        let [sw, sh] = size(sign);
        assert!((sw - sh).abs() < 0.5, "as wide as tall: {sign:?}");
        assert!(
            sign[2] <= pause[0] + 2.0,
            "left of the pause button: {sign:?} {pause:?}"
        );
        let middle = |b: [f32; 4]| (b[1] + b[3]) * 0.5;
        assert!((middle(sign) - middle(pause)).abs() < 1.0, "level with it");
        // In black on it, its border and a car skidding.
        let field = OverlayFill::Sdf(hud_of(&game).signs.field);
        let ink: Vec<&OverlayQuad> = quads
            .iter()
            .filter(|q| q.fill == field && q.color[..3] == HUD_INK[..3])
            .filter(|q| {
                let c = [q.rect[0] + q.rect[2] * 0.5, q.rect[1] + q.rect[3] * 0.5];
                c[0] > sign[0] && c[0] < sign[2] && c[1] > sign[1] && c[1] < sign[3]
            })
            .collect();
        assert_eq!(ink.len(), 3, "its border, the car and its tracks");
        // Fine weather, and it goes.
        game.weather.set_in(Weather::Clear);
        for _ in 0..(HUD_WET_OUT / stickshift_core::FIXED_DT).ceil() as usize + 1 {
            hud_frame(&mut game, &mut h);
        }
        let quads = hud_frame(&mut game, &mut h);
        assert_eq!(game.wet_sign, 0.0);
        assert!(yellow_bounds(&game, &h, &quads, true).is_none(), "gone");
        // And never in fine weather.
        let (mut game, mut h) = start(boot(CarRunner::new().with_weather(Some(Weather::Clear))));
        let _ = past_the_fade(&mut game, &mut h);
        for _ in 0..60 {
            let quads = hud_frame(&mut game, &mut h);
            assert!(yellow_bounds(&game, &h, &quads, true).is_none());
        }
    }
}
