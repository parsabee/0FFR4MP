// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The web build**: the game in a web page, on WebGPU, through the engine's
//! browser host ([`stickshift_web`]).
//!
//! The page (`web/index.html`) holds a `<canvas id="offramp">` and a status
//! line (`id="status"`). A page has no filesystem, so before the game starts
//! every file it loads is fetched from `assets/` beside the page ([`FILES`],
//! listed by `build.rs`), the status line counting them in, and handed to
//! [`crate::files`]. Then the game starts as the native one does, opening on
//! its title, its save kept in the page's `localStorage`
//! ([`crate::save::default_path`]).
//!
//! The page's address can carry the native flags: `?road-rage&seed=7` runs as
//! `--road-rage --seed 7` would ([`args`]). Those only a window has (`record`,
//! `device`, `diagnostics`) do nothing here. One is the page's own: `?perf`
//! shows the frame rate and what each frame drew, at the top of the page
//! ([`Metered`]).
//!
//! The canvas draws at no more than [`MAX_PIXEL_RATIO`] device pixels to a CSS
//! pixel: a phone's 3× display draws at 2× and the browser scales it up.
//!
//! The page goes **full screen** from the settings' FULL SCREEN toggle (the
//! main menu's SETTINGS), or with the F key, as a video player's does
//! ([`toggle_full_screen`]). Leaving it mid-run pauses the run: a browser takes
//! Escape, the pause key, to leave full screen, and the page never hears it
//! ([`left_full_screen`]). An iPhone's Safari has no full screen for a page, so
//! there the toggle is not shown ([`full_screen_available`]). A window has no
//! such toggle: macOS gives it its own.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use clap::Parser;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, HtmlCanvasElement, KeyboardEvent, Response, Window};

use stickshift_core::{DiagnosticsInfo, DiagnosticsSample, EngineCtx, Game, GraphicsSettings};

use crate::{rng, save, Cli};

/// Every file the game loads, by its path under `assets/`.
const FILES: &[&str] = &include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// The most device pixels to a CSS pixel the canvas draws at. A phone's 3×
/// display has more than twice the pixels of 2×, and drawing them all cost an
/// iPhone 13 its frame rate; at 2× the road looks as sharp from arm's length.
const MAX_PIXEL_RATIO: f64 = 2.0;

/// The address's option that shows the [`Metered`] readout: the page's own,
/// not a flag of the game's.
const PERF: &str = "perf";

/// How often the readout changes, in milliseconds.
const PERF_EVERY_MS: f64 = 500.0;

/// Fetch the game's files and start it in the page's canvas, saying on the
/// status line what went wrong if it can't.
pub(crate) async fn run() {
    if let Err(error) = start().await {
        say(&format!("Offramp couldn't start: {error}"));
        web_sys::console::error_1(&JsValue::from_str(&error));
    }
}

/// Fetch the game's files, build it as the page's address asks, and start it.
async fn start() -> Result<(), String> {
    let window = web_sys::window().ok_or("there is no window")?;
    let canvas: HtmlCanvasElement = window
        .document()
        .and_then(|document| document.get_element_by_id("offramp"))
        .and_then(|element| element.dyn_into().ok())
        .ok_or("the page has no <canvas id=\"offramp\">")?;

    crate::files::provide(fetch_all(&window).await?);

    let search = window.location().search().unwrap_or_default();
    let mut cli = Cli::try_parse_from(query_args(&search)).unwrap_or_else(|error| {
        web_sys::console::warn_1(&JsValue::from_str(&error.to_string()));
        Cli::parse_from(["offramp"])
    });
    // A road of its own each visit, unless the address asks for one; said, so
    // it can be driven again.
    let seed = *cli.seed.get_or_insert_with(launch_seed);
    web_sys::console::log_1(&JsValue::from_str(&format!(
        "seed: {seed} (drive this road again with ?seed={seed})"
    )));
    let game = cli.game().with_intro();
    let game = match cli.best {
        Some(best) => game.with_best(best),
        None => game.with_save(save::default_path()),
    };

    say("");
    let config = stickshift_web::WebConfig {
        max_pixel_ratio: Some(MAX_PIXEL_RATIO),
        ..stickshift_web::WebConfig::default()
    };
    let readout = has_option(&search, PERF)
        .then(|| window.document()?.get_element_by_id("perf"))
        .flatten();
    let running = match readout {
        Some(readout) => {
            let metered = Metered {
                game,
                readout,
                next: 0.0,
            };
            stickshift_web::start(canvas.clone(), metered, config).await
        }
        None => stickshift_web::start(canvas.clone(), game, config).await,
    }
    .map_err(|error| error.to_string())?;
    // The keys go to the canvas from the first: no click needed to steer.
    let _ = canvas.focus();
    // F toggles full screen, asked in the key's own event.
    if full_screen_available() {
        let on_key = Closure::<dyn FnMut(KeyboardEvent)>::new(|event: KeyboardEvent| {
            let plain =
                !(event.repeat() || event.ctrl_key() || event.meta_key() || event.alt_key());
            if plain && event.key().eq_ignore_ascii_case("f") {
                event.prevent_default();
                toggle_full_screen();
            }
        });
        let _ = window.add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
        // Heard for as long as the page is open.
        on_key.forget();
    }
    // The game runs for as long as the page is open.
    std::mem::forget(running);
    Ok(())
}

/// Fetch every one of [`FILES`] from `assets/` beside the page, all at once,
/// counting them in on the status line; by the paths the game reads them by.
async fn fetch_all(window: &Window) -> Result<HashMap<String, Vec<u8>>, String> {
    let total = FILES.len();
    let done = Rc::new(Cell::new(0usize));
    let tell = move |done: usize| say(&format!("Loading… {done} / {total}"));
    tell(0);
    let paths: Vec<String> = FILES.iter().map(|name| format!("assets/{name}")).collect();

    // Their answers...
    let asked: Array = paths
        .iter()
        .map(|path| window.fetch_with_str(path))
        .collect();
    let answers: Array = JsFuture::from(Promise::all(&asked))
        .await
        .map_err(describe)?
        .into();
    // ...each, if it is the file, read through, counted in as it comes.
    let mut counters = Vec::with_capacity(total);
    let bodies = Array::new();
    for (path, answer) in paths.iter().zip(answers.iter()) {
        let answer: Response = answer.dyn_into().map_err(describe)?;
        if !answer.ok() {
            return Err(format!("{path}: HTTP {}", answer.status()));
        }
        let body = answer.array_buffer().map_err(describe)?;
        let done = done.clone();
        let counter = Closure::<dyn FnMut(JsValue)>::new(move |_| {
            done.set(done.get() + 1);
            tell(done.get());
        });
        let _ = body.then(&counter);
        counters.push(counter);
        bodies.push(&body);
    }
    let bodies: Array = JsFuture::from(Promise::all(&bodies))
        .await
        .map_err(describe)?
        .into();
    drop(counters);
    Ok(paths
        .into_iter()
        .zip(bodies.iter())
        .map(|(path, body)| (path, Uint8Array::new(&body).to_vec()))
        .collect())
}

/// The flags the page's address carries, as the native command line would
/// have them: `?road-rage&seed=7&unlock=blue,rival` is `offramp --road-rage
/// --seed 7 --unlock blue,rival`. `search` is the address's query, with or
/// without its `?`. The page's own option, [`PERF`], is left out.
fn query_args(search: &str) -> Vec<String> {
    let mut args = vec!["offramp".to_owned()];
    for pair in search.trim_start_matches('?').split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == PERF {
            continue;
        }
        let decode = |text: &str| {
            js_sys::decode_uri_component(&text.replace('+', " "))
                .map(String::from)
                .unwrap_or_else(|_| text.to_owned())
        };
        args.push(format!("--{}", decode(key)));
        if !value.is_empty() {
            args.push(decode(value));
        }
    }
    args
}

/// Whether the address's query, `search`, names `option` (with a value or
/// without).
fn has_option(search: &str, option: &str) -> bool {
    search
        .trim_start_matches('?')
        .split('&')
        .any(|pair| pair.split_once('=').map_or(pair, |(key, _)| key) == option)
}

/// The game, with a readout of how it runs (`?perf`): every
/// [`PERF_EVERY_MS`], `readout`'s text becomes the frame rate, the frame
/// times and the main thread's share of them over the last 60 frames, the
/// drawing buffer's size, and what the last frame drew.
struct Metered<G> {
    game: G,
    readout: web_sys::Element,
    /// When the readout next changes, on the page's clock (milliseconds).
    next: f64,
}

impl<G: Game> Game for Metered<G> {
    fn init(&mut self, ctx: &mut EngineCtx) {
        self.game.init(ctx);
    }

    fn update(&mut self, ctx: &mut EngineCtx, dt: f32) {
        self.game.update(ctx, dt);
    }

    fn render(&mut self, ctx: &mut EngineCtx) {
        let now = js_sys::Date::now();
        if now >= self.next {
            self.next = now + PERF_EVERY_MS;
            let perf = ctx.perf();
            // Read before the game opens this frame: the last frame's counts.
            let renderer = ctx.renderer();
            let stats = renderer.frame_stats().unwrap_or_default();
            let (width, height) = renderer.surface_size();
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            let text = format!(
                "{:.0} fps  {:.1} ms (max {:.0})  cpu {:.1} ms\n\
                 {width}×{height}  draws {}  lights {}  meshes {}  textures {}",
                perf.avg_fps,
                ms(perf.avg_frame_time),
                ms(perf.max_frame_time),
                ms(perf.avg_cpu_time),
                stats.draws,
                stats.lights,
                stats.meshes,
                stats.textures,
            );
            self.readout.set_text_content(Some(&text));
        }
        self.game.render(ctx);
    }

    fn graphics_settings_changed(&mut self, ctx: &mut EngineCtx, settings: &GraphicsSettings) {
        self.game.graphics_settings_changed(ctx, settings);
    }

    fn diagnostics(&self, sample: &mut DiagnosticsSample) {
        self.game.diagnostics(sample);
    }

    fn diagnostics_info(&self, info: &mut DiagnosticsInfo) {
        self.game.diagnostics_info(info);
    }
}

/// Whether the page can go full screen. Not on an iPhone: its Safari has full
/// screen only for a video. Asked once, so the settings' choices stay put.
pub(crate) fn full_screen_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        document().is_some_and(|document| {
            Reflect::get(&document, &JsValue::from_str("fullscreenEnabled"))
                .is_ok_and(|enabled| enabled.as_bool() == Some(true))
        })
    })
}

/// Whether the page is full screen.
pub(crate) fn is_full_screen() -> bool {
    document().is_some_and(|document| document.fullscreen_element().is_some())
}

/// Ask the browser for full screen, the whole page (so the `?perf` readout
/// stays), or out of it if it is. Only in an input's event, or the step just
/// after: a browser grants it only just after the player pressed something.
/// If it refuses, the console says why.
pub(crate) fn toggle_full_screen() {
    let Some(document) = document() else {
        return;
    };
    let asked = if is_full_screen() {
        call(&document, "exitFullscreen", None)
    } else {
        let Some(page) = document.document_element() else {
            return;
        };
        // No browser bar over the road on a phone that would keep one.
        let options = Object::new();
        let _ = Reflect::set(
            &options,
            &JsValue::from_str("navigationUI"),
            &JsValue::from_str("hide"),
        );
        call(&page, "requestFullscreen", Some(&options))
    };
    match asked {
        Ok(promise) => wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = JsFuture::from(promise).await {
                warn_full_screen(error);
            }
        }),
        Err(error) => warn_full_screen(error),
    }
}

/// Whether the page has left full screen since the last time this was asked.
/// Asked every step, so each time it leaves is told once, whatever the game
/// is doing then.
pub(crate) fn left_full_screen() -> bool {
    thread_local! {
        static WAS_FULL: Cell<bool> = const { Cell::new(false) };
    }
    let now = is_full_screen();
    WAS_FULL.with(|was| was.replace(now)) && !now
}

/// Call `target`'s method `name`, with `argument` if any, for the promise it
/// returns.
fn call(target: &JsValue, name: &str, argument: Option<&JsValue>) -> Result<Promise, JsValue> {
    let method: Function = Reflect::get(target, &JsValue::from_str(name))?.dyn_into()?;
    let returned = match argument {
        Some(argument) => method.call1(target, argument)?,
        None => method.call0(target)?,
    };
    // A browser from before the method returned a promise: done already.
    Ok(returned
        .dyn_into()
        .unwrap_or_else(|_| Promise::resolve(&JsValue::UNDEFINED)))
}

/// Say on the console that full screen was refused, and why.
fn warn_full_screen(error: JsValue) {
    web_sys::console::warn_1(&JsValue::from_str(&format!(
        "full screen refused: {}",
        describe(error)
    )));
}

/// The page's document.
fn document() -> Option<Document> {
    web_sys::window()?.document()
}

/// A seed of the visit's own: a different road each time.
fn launch_seed() -> u64 {
    let random = (js_sys::Math::random() * (1u64 << 53) as f64) as u64;
    rng::hash_u64(random ^ js_sys::Date::now() as u64)
}

/// Say `text` on the page's status line (nothing, to clear it).
fn say(text: &str) {
    if let Some(status) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id("status"))
    {
        status.set_text_content(Some(text));
    }
}

/// A JavaScript error's message.
fn describe(error: JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|error| String::from(error.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}
