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
//! `device`, `diagnostics`) do nothing here.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use clap::Parser;
use js_sys::{Array, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{HtmlCanvasElement, Response, Window};

use crate::{rng, save, Cli};

/// Every file the game loads, by its path under `assets/`.
const FILES: &[&str] = &include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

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

    let mut cli = Cli::try_parse_from(args(&window)).unwrap_or_else(|error| {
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
    let running = stickshift_web::start(canvas.clone(), game, stickshift_web::WebConfig::default())
        .await
        .map_err(|error| error.to_string())?;
    // The keys go to the canvas from the first: no click needed to steer.
    let _ = canvas.focus();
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
/// --seed 7 --unlock blue,rival`.
fn args(window: &Window) -> Vec<String> {
    let search = window.location().search().unwrap_or_default();
    query_args(&search)
}

/// [`args`] from the address's query, `search` (with or without its `?`).
fn query_args(search: &str) -> Vec<String> {
    let mut args = vec!["offramp".to_owned()];
    for pair in search.trim_start_matches('?').split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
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
