// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The touch pad**: the bottom half of the screen, while driving, as a
//! d-pad no one sees.
//!
//! The bottom half is split into four parts, one on each side, each the arrow
//! key it stands for ([`direction`]): a band across the top, Up (the gas); a
//! band across the bottom, Down (the brake); and between them the left half,
//! Left, and the right half, Right. The bands run the whole width, so a thumb
//! holding Left or Right and the other thumb on the gas never press the
//! opposite way, whichever side the gas thumb comes from. Every finger on the
//! pad presses the part it is in; the mouse, held down on it, presses one. The
//! pad is read each step ([`Pad::step`]) and the arrow keys and it are one
//! input: `game.rs` drives on either. Nothing is drawn.

use crate::config;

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
/// bottom half of the screen. Measured down the pad as a share of its height,
/// the top [`PAD_GAS_SHARE`](config::PAD_GAS_SHARE) is Up and the bottom
/// [`PAD_BRAKE_SHARE`](config::PAD_BRAKE_SHARE) Down, all the way across;
/// between them, the left half of the screen is Left and the right half Right.
pub(crate) fn direction(at: [f32; 2], size: [f32; 2]) -> Option<Dir> {
    let [width, height] = size;
    let [x, y] = at;
    if width <= 0.0 || height <= 0.0 || y < 0.5 * height || y > height || x < 0.0 || x > width {
        return None;
    }
    let down = (y - 0.5 * height) / (0.5 * height);
    Some(if down < config::PAD_GAS_SHARE {
        Dir::Up
    } else if down > 1.0 - config::PAD_BRAKE_SHARE {
        Dir::Down
    } else if x < 0.5 * width {
        Dir::Left
    } else {
        Dir::Right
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
    fn the_bottom_half_is_gas_across_the_top_brake_across_the_bottom_and_halves_between() {
        // A landscape screen, 1280 by 720: the pad is the bottom 360, the gas
        // its top 35% (y 360 to 486), the brake its bottom 15% (from 666).
        let wide = [1280.0, 720.0];
        let on = |x: f32, y: f32| direction([x, y], wide);
        // The top half: nothing, wherever.
        for at in [[640.0, 100.0], [10.0, 359.0], [1270.0, 300.0]] {
            assert_eq!(direction(at, wide), None, "{at:?}");
        }
        // The gas, all the way across, corners included.
        for x in [5.0, 300.0, 640.0, 1000.0, 1275.0] {
            assert_eq!(on(x, 370.0), Some(Dir::Up), "{x}");
            assert_eq!(on(x, 480.0), Some(Dir::Up), "{x}");
        }
        // The brake, all the way across.
        for x in [5.0, 640.0, 1275.0] {
            assert_eq!(on(x, 700.0), Some(Dir::Down), "{x}");
        }
        // Between them, the halves steer.
        assert_eq!(on(80.0, 600.0), Some(Dir::Left));
        assert_eq!(on(630.0, 500.0), Some(Dir::Left));
        assert_eq!(on(650.0, 650.0), Some(Dir::Right));
        assert_eq!(on(1200.0, 600.0), Some(Dir::Right));
        // Off the screen: nothing.
        assert_eq!(on(-5.0, 600.0), None);
        assert_eq!(on(640.0, 730.0), None);
        // An upright phone, 390 by 844: the same parts.
        let tall = [390.0, 844.0];
        assert_eq!(direction([30.0, 700.0], tall), Some(Dir::Left));
        assert_eq!(direction([360.0, 700.0], tall), Some(Dir::Right));
        assert_eq!(direction([360.0, 500.0], tall), Some(Dir::Up));
        assert_eq!(direction([30.0, 830.0], tall), Some(Dir::Down));
        // An empty screen has no pad.
        assert_eq!(direction([0.0, 0.0], [0.0, 0.0]), None);
    }

    #[test]
    fn the_parts_take_their_shares_of_the_pad() {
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
        let share = |dir: Dir| counts[dir.index()] as f32 / (n * n) as f32;
        let steering = (1.0 - config::PAD_GAS_SHARE - config::PAD_BRAKE_SHARE) / 2.0;
        for (dir, want) in [
            (Dir::Up, config::PAD_GAS_SHARE),
            (Dir::Down, config::PAD_BRAKE_SHARE),
            (Dir::Left, steering),
            (Dir::Right, steering),
        ] {
            assert!((share(dir) - want).abs() < 0.01, "{dir:?}: {counts:?}");
        }
    }

    #[test]
    fn a_thumb_on_either_side_holds_its_way_while_the_other_reaches_the_gas() {
        let size = [390.0, 844.0];
        // Left held low on the left; the gas from the right side, and from the
        // left of the middle: never Right.
        for gas in [[350.0, 520.0], [250.0, 470.0], [120.0, 500.0]] {
            let pad = Pad::default().step([[40.0, 720.0], gas], size);
            assert!(pad.held(Dir::Left) && pad.held(Dir::Up), "{gas:?}");
            assert!(!pad.held(Dir::Right), "{gas:?}");
        }
        // And the other way round.
        let pad = Pad::default().step([[350.0, 720.0], [40.0, 500.0]], size);
        assert!(pad.held(Dir::Right) && pad.held(Dir::Up) && !pad.held(Dir::Left));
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
