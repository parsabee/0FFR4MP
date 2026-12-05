// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lists the game's runtime files for the web build: every model (`.glb`,
//! `.gltf`), sound (`.wav`) and the font atlas (`.bin`) under `assets/`, by
//! its path there. A web page has no filesystem, so it fetches these before
//! the game starts (`src/web.rs`). The baker sources (`font.ttf`,
//! `asphalt_src.jpg`) and the licence texts are left out.

use std::path::Path;

/// The extensions of the files the game loads.
const RUNTIME: [&str; 4] = ["glb", "gltf", "wav", "bin"];

fn main() {
    let assets = Path::new("assets");
    println!("cargo:rerun-if-changed=assets");
    let mut files = Vec::new();
    collect(assets, assets, &mut files);
    files.sort();
    let list: String = files.iter().map(|f| format!("    {f:?},\n")).collect();
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("web_files.rs");
    std::fs::write(out, format!("[\n{list}]\n")).expect("write the web build's file list");
}

/// Every runtime file under `dir`, by its path relative to `root`, with `/`
/// between its parts.
fn collect(root: &Path, dir: &Path, files: &mut Vec<String>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            collect(root, &path, files);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| RUNTIME.contains(&e))
        {
            let relative = path.strip_prefix(root).expect("under the root");
            let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
            files.push(parts.join("/"));
        }
    }
}
