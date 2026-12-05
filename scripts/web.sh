#!/usr/bin/env bash
# Copyright (c) 2026 Parsa Bagheri
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build Offramp for the web into target/web: the game as WebAssembly
# (`wasm32-unknown-unknown`, run by the engine's browser host on WebGPU), its
# JavaScript glue, the page (web/index.html) and the files the game loads.
# Serve that folder over HTTP and open it in a browser with WebGPU.
#
# Needs the wasm32 target and the wasm-bindgen CLI matching Cargo.lock's
# wasm-bindgen:
#
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version <Cargo.lock's wasm-bindgen> --locked
#
#   ./scripts/web.sh          # build
#   ./scripts/web.sh serve    # build, then serve it at http://localhost:8000
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
out="target/web"

cargo build --locked --release --target wasm32-unknown-unknown
rm -rf "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" \
    target/wasm32-unknown-unknown/release/offramp.wasm
cp web/index.html "$out/"
# The files the game loads (build.rs lists the same ones for it to fetch).
(cd assets && find . -type f \( -name '*.glb' -o -name '*.gltf' -o -name '*.wav' -o -name '*.bin' \) \
    -exec rsync -R {} "$root/$out/assets/" \;)
echo "built $out ($(du -sh "$out" | cut -f1))"

if [[ "${1:-}" == "serve" ]]; then
    echo "serving at http://localhost:8000"
    python3 -m http.server 8000 --directory "$out"
fi
