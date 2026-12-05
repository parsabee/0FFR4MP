// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The touch pad**: the bottom half of the screen, while driving, as a
//! d-pad no one sees.
//!
//! The bottom half is split along its diagonals into four triangles, each the
//! arrow key it stands for ([`direction`]): the top one Up (the gas), the left
//! one Left, the right one Right, and the bottom one Down (the brake). Every
//! finger on it presses the direction it is in, so one thumb can steer while
//! the other holds the gas; the mouse, held down on it, presses one. The pad
//! is read each step ([`Pad::step`]) and the arrow keys and it are one input:
//! `game.rs` drives on either. Nothing is drawn.

/// A direction of the pad, as the arrow key it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dir {
    /// The gas, as `Up`.
    Up,
    /// The brake, as `Down`.
    Down,
    /// Steering left, as `Left`.
    Left,
    /// Steering right, as `Right`.
    Right,
}

impl Dir {
    /// Its place in [`Pad`]'s order.
    fn index(self) -> usize {
        self as usize
    }
}

/// The direction a press at `at` stands for on a screen `size` across and
/// down (in the same units, from its top-left), if it is on the pad: the
/// bottom half of the screen, split along its diagonals. Measured from the
/// middle of the bottom half, as a share of its half width across and its
/// half height down, a press further across than down is Left or Right, and
/// one further down than across is Up above the middle or Down below it.
/// Each of the four is a quarter of the pad, whatever the screen's shape.
pub(crate) fn direction(at: [f32; 2], size: [f32; 2]) -> Option<Dir> {
    let [width, height] = size;
    let [x, y] = at;
    if width <= 0.0 || height <= 0.0 || y < 0.5 * height || y > height || x < 0.0 || x > width {
        return None;
    }
    let across = (x - 0.5 * width) / (0.5 * width);
    let down = (y - 0.75 * height) / (0.25 * height);
    Some(if across.abs() >= down.abs() {
        if across < 0.0 {
            Dir::Left
        } else {
            Dir::Right
        }
    } else if down < 0.0 {
        Dir::Up
    } else {
        Dir::Down
    })
}

/// The pad's directions held this step, and those held the step before, so a
/// press has its edge as a key's does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pad {
    held: [bool; 4],
    was: [bool; 4],
}

impl Pad {
    /// The pad after a step with `presses` down (each a place on a screen
    /// `size`, as [`direction`] takes them): each direction a press is in
    /// held, and what was held, held the step before.
    pub(crate) fn step(self, presses: impl IntoIterator<Item = [f32; 2]>, size: [f32; 2]) -> Self {
        let mut held = [false; 4];
        for at in presses {
            if let Some(dir) = direction(at, size) {
                held[dir.index()] = true;
            }
        }
        Self {
            held,
            was: self.held,
        }
    }

    /// Whether `dir` is held this step.
    pub(crate) fn held(&self, dir: Dir) -> bool {
        self.held[dir.index()]
    }

    /// Whether `dir` was pressed this step: held now and not the step before.
    pub(crate) fn pressed(&self, dir: Dir) -> bool {
        self.held(dir) && !self.was[dir.index()]
    }

    /// Whether any direction is held.
    #[cfg(test)]
    pub(crate) fn any(&self) -> bool {
        self.held.iter().any(|held| *held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bottom_half_is_a_d_pad_split_on_its_diagonals_and_the_top_half_nothing() {
        // A landscape screen, 1280 by 720: the pad is the bottom 360.
        let wide = [1280.0, 720.0];
        let on = |x: f32, y: f32| direction([x, y], wide);
        // The top half: nothing, wherever.
        for at in [[640.0, 100.0], [10.0, 359.0], [1270.0, 300.0]] {
            assert_eq!(direction(at, wide), None, "{at:?}");
        }
        // Thumbs in the bottom corners steer.
        assert_eq!(on(80.0, 650.0), Some(Dir::Left));
        assert_eq!(on(1200.0, 650.0), Some(Dir::Right));
        assert_eq!(on(10.0, 380.0), Some(Dir::Left), "up the left edge");
        // The middle: the gas above, the brake below.
        assert_eq!(on(640.0, 400.0), Some(Dir::Up));
        assert_eq!(on(640.0, 700.0), Some(Dir::Down));
        assert_eq!(on(500.0, 380.0), Some(Dir::Up));
        assert_eq!(on(800.0, 710.0), Some(Dir::Down));
        // Off the screen: nothing.
        assert_eq!(on(-5.0, 600.0), None);
        assert_eq!(on(640.0, 730.0), None);
        // An upright phone, 390 by 844: the same split.
        let tall = [390.0, 844.0];
        assert_eq!(direction([30.0, 640.0], tall), Some(Dir::Left));
        assert_eq!(direction([360.0, 640.0], tall), Some(Dir::Right));
        assert_eq!(direction([195.0, 450.0], tall), Some(Dir::Up));
        assert_eq!(direction([195.0, 830.0], tall), Some(Dir::Down));
        // An empty screen has no pad.
        assert_eq!(direction([0.0, 0.0], [0.0, 0.0]), None);
    }

    #[test]
    fn each_triangle_is_a_quarter_of_the_pad() {
        let size = [1280.0, 720.0];
        let mut counts = [0usize; 4];
        let n = 200;
        for i in 0..n {
            for j in 0..n {
                let at = [
                    (i as f32 + 0.5) / n as f32 * size[0],
                    360.0 + (j as f32 + 0.5) / n as f32 * 360.0,
                ];
                counts[direction(at, size).expect("on the pad").index()] += 1;
            }
        }
        for count in counts {
            let share = count as f32 / (n * n) as f32;
            assert!((share - 0.25).abs() < 0.01, "{counts:?}");
        }
    }

    #[test]
    fn every_finger_presses_its_own_and_a_press_has_its_edge() {
        let size = [1280.0, 720.0];
        let pad = Pad::default();
        assert!(!pad.any());
        // A thumb on the left and one on the gas, at once.
        let pad = pad.step([[80.0, 650.0], [640.0, 400.0]], size);
        assert!(pad.held(Dir::Left) && pad.held(Dir::Up));
        assert!(!pad.held(Dir::Right) && !pad.held(Dir::Down));
        assert!(pad.pressed(Dir::Left) && pad.pressed(Dir::Up), "just now");
        // Held on: no longer just pressed.
        let pad = pad.step([[80.0, 650.0], [640.0, 400.0]], size);
        assert!(pad.held(Dir::Up) && !pad.pressed(Dir::Up));
        // The gas let go; the left slid to the right.
        let pad = pad.step([[1200.0, 650.0]], size);
        assert!(!pad.held(Dir::Up) && !pad.held(Dir::Left));
        assert!(pad.pressed(Dir::Right));
        // A finger on the top half presses nothing; none at all, nothing.
        assert!(!pad.step([[640.0, 100.0]], size).any());
        assert!(!pad.step([], size).any());
    }
}
