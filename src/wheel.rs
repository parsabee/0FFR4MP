// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! A **wheel**: a menu whose items stand round a drum, turning through a band
//! in its middle (the main menu's, the showroom's paints, the pause menu's
//! and the game-over screen's).
//!
//! The item in the band is the one picked. Those either side of it stand
//! above and below, smaller and fainter as the drum turns them away. A wheel
//! goes round (on past the last item is the first again); a short one, a
//! list ([`Wheel::list`]), stops at its first item and its last instead, so
//! its other item never jumps from one side of the band to the other. `Up` and
//! `Down` turn it an item at a time; the mouse drags it round, held and pulled
//! up or down, and lets it settle on the nearest item; a click on an item
//! above or below the band turns that one into it, and a click on the band
//! (or `Space`) presses the item in it. It eases from one item to the next
//! rather than jumping.
//!
//! This module is the wheel's state and motion, pure: [`crate::hud`] draws it
//! through [`place`], and [`crate::game`] feeds it the input ([`step`]).

use crate::config::{WHEEL_EASE, WHEEL_SPREAD_DEG, WHEEL_TAP};
use crate::menu::Pointer;

/// How far past its first item or its last a list can be dragged, in items.
const LIST_GIVE: f32 = 0.3;

/// A wheel of `count` items, where it is turned to and where it is turning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Wheel {
    /// How many items it has.
    count: usize,
    /// Where it stands, in items: the item picked at a whole number, between
    /// two as it turns. Not wrapped, so it turns the way it was turned.
    at: f32,
    /// Where it is turning to: always a whole number of items, but while it is
    /// dragged, when it follows the drag.
    target: f32,
    /// A drag, while the mouse holds it.
    drag: Option<Drag>,
    /// Whether it goes round, or stops at either end (a list).
    looping: bool,
}

/// The mouse holding the wheel: where the cursor and the wheel were as it
/// took hold, and whether it has moved it yet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    /// The cursor's height as it took hold, in pixels.
    from_y: f32,
    /// Where the wheel stood then.
    from_at: f32,
    /// Whether it has been pulled further than a tap.
    moved: bool,
}

impl Wheel {
    /// A wheel of `count` items standing at `picked`, going round.
    pub(crate) fn new(count: usize, picked: usize) -> Self {
        let at = picked as f32;
        Self {
            count: count.max(1),
            at,
            target: at,
            drag: None,
            looping: true,
        }
    }

    /// A list of `count` items standing at `picked`: a wheel that stops at
    /// its first item and its last.
    pub(crate) fn list(count: usize, picked: usize) -> Self {
        Self {
            looping: false,
            ..Self::new(count, picked)
        }
    }

    /// The last item's place.
    fn last(&self) -> f32 {
        (self.count - 1) as f32
    }

    /// The item picked: the one in the band, or as it turns, the one it is
    /// turning to.
    pub(crate) fn picked(&self) -> usize {
        if self.looping {
            (self.target.round() as isize).rem_euclid(self.count as isize) as usize
        } else {
            self.target.round().clamp(0.0, self.last()) as usize
        }
    }

    /// Turn `step` items on (back if negative): an item further down comes up
    /// into the band. A list stops at either end.
    pub(crate) fn turn(&mut self, step: isize) {
        if step != 0 {
            self.drag = None;
            self.target = self.settled_at(self.target.round() + step as f32);
        }
    }

    /// Where it comes to rest from `at`: there, or on a list, the item at
    /// its nearer end.
    fn settled_at(&self, at: f32) -> f32 {
        if self.looping {
            at
        } else {
            at.clamp(0.0, self.last())
        }
    }

    /// How far round from the band `item` stands, in items: negative above
    /// it, positive below; on a wheel that goes round, within half the wheel
    /// either way.
    pub(crate) fn offset(&self, item: usize) -> f32 {
        if self.looping {
            wrap(item as f32 - self.at, self.count)
        } else {
            item as f32 - self.at
        }
    }

    /// Whether it has come to rest.
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.drag.is_none() && self.at == self.target
    }

    /// Ease it `dt` seconds round toward where it is turning to, coming to
    /// rest there, unless it is held.
    pub(crate) fn advance(&mut self, dt: f32) {
        if self.drag.is_some() {
            return;
        }
        let left = self.target - self.at;
        self.at += left * (1.0 - (-dt / WHEEL_EASE).exp());
        if (self.target - self.at).abs() < 1e-3 {
            self.at = self.target;
        }
    }
}

/// `offset` items round a wheel of `count`, within half of it either way.
fn wrap(offset: f32, count: usize) -> f32 {
    let n = count as f32;
    (offset + n * 0.5).rem_euclid(n) - n * 0.5
}

/// Where an item `offset` items round from the band stands on the drum, as
/// it is drawn: how far down from the band's middle, in the distance between
/// one item and the next at rest; how big against the one in the band; and
/// how opaque. Fading out to nothing half way round to the next but one, so
/// an item going round the back of a small wheel is never seen to.
pub(crate) fn place(offset: f32) -> (f32, f32, f32) {
    let spread = WHEEL_SPREAD_DEG.to_radians();
    let angle = (offset * spread).clamp(-1.5, 1.5);
    let down = angle.sin() / spread.sin();
    let size = angle.cos().max(0.0);
    let opaque = ((1.5 - offset.abs()) / 0.8).clamp(0.0, 1.0);
    (down, size, opaque)
}

/// Where a wheel stands on the screen, in drawable pixels, for the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct WheelRects {
    /// The band in its middle.
    pub(crate) band: [f32; 4],
    /// All of it: where the mouse takes hold of it.
    pub(crate) area: [f32; 4],
    /// The distance between one item and the next, at rest.
    pub(crate) spacing: f32,
}

/// What a wheel's input does this step, the wheel standing at `rects`: `Up`
/// and `Down` (`up`, `down`, just pressed) turn it an item; the mouse,
/// taking hold of it, drags it round, and lets it go to settle on the nearest
/// item; a tap on an item above or below the band turns it there; and a tap
/// on the band, or `Space` (`space`, just pressed), presses the item picked,
/// which is returned.
pub(crate) fn step(
    wheel: &mut Wheel,
    rects: WheelRects,
    pointer: Pointer,
    (up, down, space): (bool, bool, bool),
) -> Option<usize> {
    wheel.turn(isize::from(down) - isize::from(up));
    let y = pointer.at.map_or(0.0, |[_, y]| y);
    if pointer.clicked && pointer.over(rects.area) {
        wheel.drag = Some(Drag {
            from_y: y,
            from_at: wheel.at,
            moved: false,
        });
    }
    let mut pressed = space.then(|| wheel.picked());
    if let Some(mut drag) = wheel.drag {
        let pulled = y - drag.from_y;
        drag.moved |= pulled.abs() > WHEEL_TAP * rects.spacing;
        if pointer.held && drag.moved {
            // Pulled down, the items above come down into the band; a list
            // gives only a little past either end.
            let at = drag.from_at - pulled / rects.spacing.max(1.0);
            wheel.at = if wheel.looping {
                at
            } else {
                at.clamp(-LIST_GIVE, wheel.last() + LIST_GIVE)
            };
            wheel.target = wheel.at;
            wheel.drag = Some(drag);
        } else if pointer.held {
            wheel.drag = Some(drag);
        } else {
            wheel.drag = None;
            if drag.moved {
                wheel.target = wheel.settled_at(wheel.at.round());
            } else if pointer.over(rects.band) {
                pressed = Some(wheel.picked());
            } else {
                // A tap on an item above or below: that one into the band.
                let middle = rects.band[1] + rects.band[3] * 0.5;
                let away = ((y - middle) / rects.spacing.max(1.0)).round() as isize;
                wheel.turn(away);
            }
        }
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    const RECTS: WheelRects = WheelRects {
        band: [100.0, 200.0, 300.0, 50.0],
        area: [100.0, 140.0, 300.0, 170.0],
        spacing: 60.0,
    };

    fn settle(wheel: &mut Wheel) -> u32 {
        let mut frames = 0;
        while !wheel.settled() {
            wheel.advance(DT);
            frames += 1;
            assert!(frames < 120, "it comes to rest");
        }
        frames
    }

    #[test]
    fn it_turns_an_item_at_a_time_round_and_round_easing_into_place() {
        let mut wheel = Wheel::new(3, 0);
        assert_eq!(
            (wheel.picked(), wheel.offset(1), wheel.offset(2)),
            (0, 1.0, -1.0)
        );
        wheel.turn(1);
        assert_eq!(wheel.picked(), 1, "picked at once");
        wheel.advance(DT);
        let between = wheel.offset(1);
        assert!(between > 0.0 && between < 1.0, "turning: {between}");
        let frames = settle(&mut wheel);
        assert!((6..30).contains(&frames), "briskly: {frames} frames");
        assert_eq!(wheel.offset(1), 0.0);
        // Round past the last to the first, and back the other way.
        wheel.turn(1);
        wheel.turn(1);
        assert_eq!(wheel.picked(), 0);
        wheel.turn(-1);
        assert_eq!(wheel.picked(), 2);
        settle(&mut wheel);
        // Turned on, the first comes up from below the band, round from the
        // last.
        wheel.turn(1);
        assert_eq!(wheel.picked(), 0);
        wheel.advance(DT);
        assert!(wheel.offset(0) > 0.0, "from below");
    }

    #[test]
    fn a_list_stops_at_either_end_its_other_item_staying_on_its_own_side() {
        let mut list = Wheel::list(2, 0);
        assert_eq!(
            (list.picked(), list.offset(1)),
            (0, 1.0),
            "the second under the band"
        );
        list.turn(-1);
        assert_eq!(list.picked(), 0, "no further up");
        list.turn(1);
        assert_eq!(list.picked(), 1);
        // As it turns, the first goes up over the band, never round below it.
        for _ in 0..30 {
            list.advance(DT);
            assert!(list.offset(0) <= 0.0 && list.offset(0) >= -1.0);
        }
        settle(&mut list);
        assert_eq!(list.offset(0), -1.0);
        list.turn(1);
        assert_eq!(list.picked(), 1, "no further down");
        // Dragged far past its end, it gives only a little, and settles back.
        let keys = (false, false, false);
        let mut pointer = Pointer {
            at: Some([200.0, 225.0]),
            moved: false,
            clicked: true,
            held: true,
        };
        step(&mut list, RECTS, pointer, keys);
        pointer.clicked = false;
        pointer.at = Some([200.0, 225.0 - 3.0 * RECTS.spacing]);
        step(&mut list, RECTS, pointer, keys);
        assert!((list.offset(1) + LIST_GIVE).abs() < 1e-3, "a little past");
        pointer.held = false;
        step(&mut list, RECTS, pointer, keys);
        settle(&mut list);
        assert_eq!((list.picked(), list.offset(1)), (1, 0.0));
    }

    #[test]
    fn on_the_drum_the_ones_either_side_are_smaller_and_fainter_and_round_the_back_unseen() {
        assert_eq!(place(0.0), (0.0, 1.0, 1.0));
        let (down, size, opaque) = place(1.0);
        assert!((down - 1.0).abs() < 1e-6 && size < 0.8 && (0.4..0.7).contains(&opaque));
        let (up, ..) = place(-1.0);
        assert!((up + 1.0).abs() < 1e-6);
        assert_eq!(place(1.5).2, 0.0, "gone half way to the next but one");
        // Further round, further and smaller, never back up.
        let mut was = place(0.0);
        for step in 1..=15 {
            let now = place(step as f32 * 0.1);
            assert!(now.0 > was.0 && now.1 < was.1 && now.2 <= was.2);
            was = now;
        }
    }

    #[test]
    fn the_mouse_drags_it_round_and_a_tap_turns_or_presses() {
        let at = |x: f32, y: f32| Some([x, y]);
        let keys = (false, false, false);
        let mut wheel = Wheel::new(3, 0);
        // Taken hold of in the band and pulled up an item and a half: the next
        // but one comes up toward it, and let go, it settles on the nearest.
        let mut pointer = Pointer {
            at: at(200.0, 225.0),
            moved: false,
            clicked: true,
            held: true,
        };
        assert_eq!(step(&mut wheel, RECTS, pointer, keys), None);
        pointer.clicked = false;
        pointer.at = at(200.0, 225.0 - 1.4 * RECTS.spacing);
        step(&mut wheel, RECTS, pointer, keys);
        assert!((wheel.offset(1) + 0.4).abs() < 1e-3, "following the drag");
        assert_eq!(wheel.picked(), 1);
        pointer.held = false;
        assert_eq!(
            step(&mut wheel, RECTS, pointer, keys),
            None,
            "a drag presses nothing"
        );
        settle(&mut wheel);
        assert_eq!((wheel.picked(), wheel.offset(1)), (1, 0.0));
        // A tap on the item below the band turns it into it.
        let tap = |y: f32| {
            [
                Pointer {
                    at: at(200.0, y),
                    moved: false,
                    clicked: true,
                    held: true,
                },
                Pointer {
                    at: at(200.0, y),
                    moved: false,
                    clicked: false,
                    held: false,
                },
            ]
        };
        for pointer in tap(225.0 + RECTS.spacing) {
            assert_eq!(step(&mut wheel, RECTS, pointer, keys), None);
        }
        assert_eq!(wheel.picked(), 2);
        // A tap on the band presses what is in it; so does Space.
        let pressed: Vec<_> = tap(225.0)
            .into_iter()
            .map(|pointer| step(&mut wheel, RECTS, pointer, keys))
            .collect();
        assert_eq!(pressed, [None, Some(2)]);
        let still = Pointer::default();
        assert_eq!(
            step(&mut wheel, RECTS, still, (false, false, true)),
            Some(2)
        );
        // The keys turn it; a click off it does nothing.
        step(&mut wheel, RECTS, still, (true, false, false));
        assert_eq!(wheel.picked(), 1);
        for pointer in tap(20.0) {
            assert_eq!(step(&mut wheel, RECTS, pointer, keys), None);
        }
        assert_eq!(wheel.picked(), 1);
    }
}
