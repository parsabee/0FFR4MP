#!/usr/bin/env bash
# Copyright (c) 2026 Parsa Bagheri
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Record Offramp and write the README's GIFs, docs/images/<scene>.gif: traffic,
# rival, chase and crash.
#
# Runs the real game offscreen through the Metal backend with a scripted autopilot
# (examples/record_demo.rs), so no window or screen capture is
# involved, then assembles each scene's frames into a GIF (examples/frames_to_gif.rs).
# Each scene drives a seeded road, so a run records the same clips. macOS only.
#
#   ./scripts/record-gif.sh [scene...]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
scenes=("$@")
if [[ ${#scenes[@]} -eq 0 ]]; then
    scenes=(traffic rival chase crash)
fi

cargo build --quiet --release --example record_demo --example frames_to_gif
for scene in "${scenes[@]}"; do
    frames="target/record-demo/$scene"
    out="docs/images/$scene.gif"
    rm -rf "$frames"
    ./target/release/examples/record_demo "$frames" "$scene"
    # 440 px wide (two side by side fill the README's column) at 15 frames per
    # second (the recorder keeps every fourth 60 Hz frame).
    ./target/release/examples/frames_to_gif "$out" 440 0.0667 "$frames"/frame_*.png
    echo "wrote $out ($(stat -f %z "$out") bytes)"
done
