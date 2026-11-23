// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! The menus: the main menu's choices (DRIVE, DRIVING SCHOOL, which does
//! nothing yet, and UNLOCKABLES) on the title, and the pause menu's (RESUME
//! and QUIT), and how the keys and the mouse move between them and press one.
//!
//! Each menu is its buttons one over another, one of them highlighted. Up and
//! Down move the highlight; the cursor highlights a button as it moves over
//! it; Space presses the highlighted button and a click the one under the
//! cursor. [`crate::hud`] draws them and says where each stands;
//! [`crate::game`] reads the input and does what was pressed.

/// The main menu's choices, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MainChoice {
    /// The run: the car drives in, and it is the player's.
    #[default]
    Drive,
    /// Driving School: nothing yet.
    School,
    /// The showroom of the cars to drive ([`crate::showroom`]).
    Unlockables,
}

/// The pause menu's choices, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PauseChoice {
    /// Back to the run where it was.
    #[default]
    Resume,
    /// The run ends, its score not kept, and back to the main menu.
    Quit,
}

/// A menu's choices, in order, each with the legend on its button.
pub(crate) trait Choice: Copy + PartialEq + Sized + 'static {
    /// Every choice, top to bottom.
    const ALL: &'static [Self];
    /// Its button's legend.
    fn legend(self) -> &'static str;

    /// Where it stands among [`Self::ALL`], from the top.
    fn index(self) -> usize {
        Self::ALL.iter().position(|&c| c == self).unwrap_or(0)
    }

    /// The choice `step` buttons down from it (up if negative), held at the
    /// top and the bottom.
    fn moved(self, step: isize) -> Self {
        let last = Self::ALL.len() as isize - 1;
        let at = (self.index() as isize + step).clamp(0, last);
        Self::ALL[at as usize]
    }
}

impl Choice for MainChoice {
    const ALL: &'static [Self] = &[Self::Drive, Self::School, Self::Unlockables];

    fn legend(self) -> &'static str {
        match self {
            Self::Drive => "DRIVE",
            Self::School => "DRIVING SCHOOL",
            Self::Unlockables => "UNLOCKABLES",
        }
    }
}

impl Choice for PauseChoice {
    const ALL: &'static [Self] = &[Self::Resume, Self::Quit];

    fn legend(self) -> &'static str {
        match self {
            Self::Resume => "RESUME",
            Self::Quit => "QUIT",
        }
    }
}

/// The mouse this step: where the cursor is, in drawable pixels, whether it
/// moved since the last step, and whether the left button went down.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Pointer {
    /// Where the cursor is, if it has been seen, in drawable pixels.
    pub(crate) at: Option<[f32; 2]>,
    /// Whether it moved since the last step.
    pub(crate) moved: bool,
    /// Whether the left button went down this step.
    pub(crate) clicked: bool,
    /// Whether the left button is down.
    pub(crate) held: bool,
}

impl Pointer {
    /// Whether the cursor is over `rect` (`[x, y, w, h]`, drawable pixels).
    pub(crate) fn over(&self, rect: [f32; 4]) -> bool {
        self.at.is_some_and(|[x, y]| {
            x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3]
        })
    }
}

/// What a menu's input does this step, from `highlighted` among buttons
/// standing at `rects` (one per choice, top to bottom): Up and Down (`up`,
/// `down`, just pressed) move the highlight, the cursor moving over a button
/// highlights it, and Space (`space`, just pressed) presses the highlighted
/// button or a click the one under the cursor. The highlight after it, and
/// what was pressed, if anything.
pub(crate) fn step<C: Choice>(
    highlighted: C,
    rects: &[[f32; 4]],
    pointer: Pointer,
    (up, down, space): (bool, bool, bool),
) -> (C, Option<C>) {
    let mut now = highlighted;
    if up {
        now = now.moved(-1);
    }
    if down {
        now = now.moved(1);
    }
    let under = C::ALL
        .iter()
        .zip(rects)
        .find(|(_, &rect)| pointer.over(rect))
        .map(|(&c, _)| c);
    if let Some(c) = under.filter(|_| pointer.moved || pointer.clicked) {
        now = c;
    }
    let pressed = if pointer.clicked {
        under
    } else if space {
        Some(now)
    } else {
        None
    };
    (now, pressed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECTS: [[f32; 4]; 2] = [[100.0, 100.0, 200.0, 50.0], [100.0, 160.0, 200.0, 40.0]];

    #[test]
    fn up_and_down_move_the_highlight_held_at_the_ends_and_space_presses_it() {
        let still = Pointer::default();
        let (now, pressed) = step(MainChoice::Drive, &RECTS, still, (false, true, false));
        assert_eq!((now, pressed), (MainChoice::School, None));
        let (now, _) = step(now, &RECTS, still, (false, true, false));
        assert_eq!(now, MainChoice::Unlockables);
        let (now, _) = step(now, &RECTS, still, (false, true, false));
        assert_eq!(now, MainChoice::Unlockables, "held at the bottom");
        let (now, _) = step(now, &RECTS, still, (true, false, false));
        assert_eq!(now, MainChoice::School);
        let (now, _) = step(now, &RECTS, still, (true, false, false));
        assert_eq!(now, MainChoice::Drive);
        let (now, _) = step(now, &RECTS, still, (true, false, false));
        assert_eq!(now, MainChoice::Drive, "held at the top");
        let (_, pressed) = step(PauseChoice::Quit, &RECTS, still, (false, false, true));
        assert_eq!(pressed, Some(PauseChoice::Quit));
    }

    #[test]
    fn the_cursor_highlights_what_it_moves_over_and_a_click_presses_what_it_is_over() {
        let over_school = Pointer {
            at: Some([150.0, 180.0]),
            moved: true,
            ..Pointer::default()
        };
        let (now, pressed) = step(
            MainChoice::Drive,
            &RECTS,
            over_school,
            (false, false, false),
        );
        assert_eq!((now, pressed), (MainChoice::School, None));
        // Resting over a button, the keys still move the highlight.
        let resting = Pointer {
            moved: false,
            ..over_school
        };
        let (now, _) = step(now, &RECTS, resting, (true, false, false));
        assert_eq!(now, MainChoice::Drive);
        // A click presses what it is over, and only that.
        let click = Pointer {
            clicked: true,
            held: true,
            ..resting
        };
        let (now, pressed) = step(MainChoice::Drive, &RECTS, click, (false, false, false));
        assert_eq!(
            (now, pressed),
            (MainChoice::School, Some(MainChoice::School))
        );
        let off = Pointer {
            at: Some([10.0, 10.0]),
            moved: true,
            clicked: true,
            held: true,
        };
        let (now, pressed) = step(MainChoice::Drive, &RECTS, off, (false, false, false));
        assert_eq!(
            (now, pressed),
            (MainChoice::Drive, None),
            "a click off them is nothing"
        );
        assert_eq!(MainChoice::School.legend(), "DRIVING SCHOOL");
        assert_eq!(MainChoice::ALL.last(), Some(&MainChoice::Unlockables));
        assert_eq!(MainChoice::Unlockables.legend(), "UNLOCKABLES");
        assert_eq!(PauseChoice::ALL.len(), 2);
    }
}
