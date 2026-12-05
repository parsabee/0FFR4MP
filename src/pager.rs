// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! A **pager**: pages side by side, one shown at a time, swiped from one to
//! the next (the driver's handbook's, [`crate::handbook`]).
//!
//! The page shown fills its place; the next stands off to its right and the
//! one before off to its left, a page's width (and a gap) away. `Left` and
//! `Right` turn a page at a time. The mouse (or a finger) takes hold of the
//! page and drags it across, the pages either side coming in with it, and let
//! go, it settles on the page nearest, or swiped far enough, on the next one
//! the way it was swiped. It stops at the first page and the last: dragged on
//! past either, it gives only a little, and springs back. It eases from one
//! page to the next rather than jumping.
//!
//! This module is the pager's state and motion, pure: [`crate::hud`] draws
//! the pages where [`Pager::offset`] has them, and [`crate::game`] feeds it the
//! input ([`step`]).

use crate::config::{PAGER_FLICK, PAGER_GIVE, WHEEL_EASE};
use crate::menu::Pointer;

/// Pages side by side, which one is shown, and where they are going.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pager {
    /// How many pages there are.
    count: usize,
    /// Where it stands, in pages: the page shown at a whole number, between
    /// two as they slide.
    at: f32,
    /// Where it is going: always a whole page, but while it is dragged,
    /// when it follows the drag.
    target: f32,
    /// A drag, while the mouse holds it.
    drag: Option<Drag>,
}

/// The mouse holding the pages: where the cursor and the pages were as it
/// took hold, and whether it has moved them yet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    /// The cursor across as it took hold, in pixels.
    from_x: f32,
    /// Where the pages stood then.
    from_at: f32,
    /// Whether it has been pulled further than a tap.
    moved: bool,
}

impl Pager {
    /// `count` pages, the first shown.
    pub(crate) fn new(count: usize) -> Self {
        Self {
            count: count.max(1),
            at: 0.0,
            target: 0.0,
            drag: None,
        }
    }

    /// How many pages there are.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// The page shown: the one in place, or as they slide, the one they are
    /// going to.
    pub(crate) fn page(&self) -> usize {
        self.target.round().clamp(0.0, self.last()) as usize
    }

    /// The last page's place.
    fn last(&self) -> f32 {
        (self.count - 1) as f32
    }

    /// Turn `step` pages on (back if negative), stopping at the first and
    /// the last.
    pub(crate) fn turn(&mut self, step: isize) {
        if step != 0 {
            self.drag = None;
            self.target = (self.target.round() + step as f32).clamp(0.0, self.last());
        }
    }

    /// How far across from its place page `page` stands, in pages: to the
    /// left, negative; to the right, positive.
    pub(crate) fn offset(&self, page: usize) -> f32 {
        page as f32 - self.at
    }

    /// Whether it has come to rest.
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.drag.is_none() && self.at == self.target
    }

    /// Ease it `dt` seconds toward the page it is going to, coming to rest
    /// there, unless it is held.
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

    /// Where a drag `at` pages stands it: as it is between the first page and
    /// the last; past either, only [`PAGER_GIVE`] as far.
    fn held_at(&self, at: f32) -> f32 {
        let last = self.last();
        if at < 0.0 {
            at * PAGER_GIVE
        } else if at > last {
            last + (at - last) * PAGER_GIVE
        } else {
            at
        }
    }
}

/// What the pager's input does this step, its pages standing in `area` and
/// a page's `pitch` apart (its width and the gap to the next), in pixels:
/// `Left` and `Right` (`left`, `right`, just pressed) turn a page; the mouse,
/// taking hold of a page, drags them across, and let go, they settle on the
/// nearest page, or swiped [`PAGER_FLICK`] of a page or more, on the next
/// one the way it went.
pub(crate) fn step(
    pager: &mut Pager,
    area: [f32; 4],
    pitch: f32,
    pointer: Pointer,
    (left, right): (bool, bool),
) {
    pager.turn(isize::from(right) - isize::from(left));
    let x = pointer.at.map_or(0.0, |[x, _]| x);
    if pointer.clicked && pointer.over(area) {
        pager.drag = Some(Drag {
            from_x: x,
            from_at: pager.at,
            moved: false,
        });
    }
    let Some(mut drag) = pager.drag else {
        return;
    };
    let pitch = pitch.max(1.0);
    let pulled = x - drag.from_x;
    drag.moved |= pulled.abs() > 0.02 * pitch;
    if pointer.held {
        if drag.moved {
            // Pulled left, the next page comes in from the right.
            pager.at = pager.held_at(drag.from_at - pulled / pitch);
            pager.target = pager.at;
        }
        pager.drag = Some(drag);
        return;
    }
    pager.drag = None;
    if drag.moved {
        let from = drag.from_at.round();
        let swiped = -pulled / pitch;
        let to = if swiped >= PAGER_FLICK {
            from + 1.0
        } else if swiped <= -PAGER_FLICK {
            from - 1.0
        } else {
            pager.at.round()
        };
        pager.target = to.clamp(0.0, pager.last());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    const AREA: [f32; 4] = [100.0, 100.0, 400.0, 600.0];
    const PITCH: f32 = 420.0;

    fn settle(pager: &mut Pager) -> u32 {
        let mut frames = 0;
        while !pager.settled() {
            pager.advance(DT);
            frames += 1;
            assert!(frames < 120, "it comes to rest");
        }
        frames
    }

    fn pointer(x: f32, clicked: bool, held: bool) -> Pointer {
        Pointer {
            at: Some([x, 300.0]),
            moved: false,
            clicked,
            held,
        }
    }

    #[test]
    fn the_keys_turn_a_page_at_a_time_easing_across_and_stop_at_either_end() {
        let mut pager = Pager::new(3);
        assert_eq!(
            (pager.page(), pager.offset(0), pager.offset(1)),
            (0, 0.0, 1.0)
        );
        step(&mut pager, AREA, PITCH, Pointer::default(), (false, true));
        assert_eq!(pager.page(), 1, "on at once");
        pager.advance(DT);
        let between = pager.offset(1);
        assert!(between > 0.0 && between < 1.0, "sliding: {between}");
        let frames = settle(&mut pager);
        assert!((6..30).contains(&frames), "briskly: {frames} frames");
        assert_eq!(pager.offset(1), 0.0);
        for _ in 0..3 {
            step(&mut pager, AREA, PITCH, Pointer::default(), (false, true));
        }
        assert_eq!(pager.page(), 2, "the last, no further");
        for _ in 0..5 {
            step(&mut pager, AREA, PITCH, Pointer::default(), (true, false));
        }
        assert_eq!(pager.page(), 0, "the first, no further back");
    }

    #[test]
    fn a_swipe_turns_the_page_and_a_short_drag_springs_back() {
        let mut pager = Pager::new(3);
        // Taken hold of and dragged left a third of a page: the next comes
        // in with it; let go, it turns.
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(400.0, true, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(400.0 - PITCH / 3.0, false, true),
            (false, false),
        );
        assert!((pager.offset(1) - 2.0 / 3.0).abs() < 1e-3, "following it");
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(400.0 - PITCH / 3.0, false, false),
            (false, false),
        );
        assert_eq!(pager.page(), 1);
        settle(&mut pager);
        // Dragged right only a tenth: back where it was.
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0, true, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0 + PITCH / 10.0, false, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0 + PITCH / 10.0, false, false),
            (false, false),
        );
        assert_eq!(pager.page(), 1, "springs back");
        // Swiped right, back a page.
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0, true, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0 + PITCH / 4.0, false, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0 + PITCH / 4.0, false, false),
            (false, false),
        );
        assert_eq!(pager.page(), 0);
        settle(&mut pager);
        // Dragged on past the first: it gives only a little, and springs back.
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0, true, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0 + PITCH, false, true),
            (false, false),
        );
        let give = pager.offset(0);
        assert!(give > 0.0 && give <= PAGER_GIVE + 1e-3, "a little: {give}");
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(300.0 + PITCH, false, false),
            (false, false),
        );
        assert_eq!(pager.page(), 0);
        settle(&mut pager);
        // A click off the pages takes no hold.
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(20.0, true, true),
            (false, false),
        );
        step(
            &mut pager,
            AREA,
            PITCH,
            pointer(20.0 - PITCH, false, true),
            (false, false),
        );
        assert_eq!(pager.offset(0), 0.0);
    }
}
