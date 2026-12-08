// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! The menus' choices: the main menu's (DRIVE, HANDBOOK, CARS, SETTINGS and
//! QUIT, no QUIT in a web page) on the title, the settings' (FULL SCREEN in a
//! web page, FPS COUNT and BACK), the pause menu's (RESUME and QUIT), and the
//! game-over screen's (RESTART and QUIT); and the mouse, as a step sees it.
//!
//! Each menu is a wheel of its choices ([`crate::wheel`]), the one in its
//! band picked: the main menu's goes round, the two others are lists.
//! [`crate::hud`] draws them and says where each stands; [`crate::game`]
//! reads the input and does what was pressed.

/// The main menu's choices, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MainChoice {
    /// The run: the car drives in, and it is the player's.
    #[default]
    Drive,
    /// The driver's handbook: the game's rules, a page at a time, in the
    /// showroom's place ([`crate::handbook`]).
    Handbook,
    /// The showroom of the car's paints ([`crate::showroom`]).
    Unlockables,
    /// The settings, in the main menu's place ([`SettingsChoice`]).
    Settings,
    /// The game closes, back to the desktop.
    Quit,
}

/// The settings' choices, top to bottom: each setting's toggle, and BACK.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsChoice {
    /// The page full screen, or not ([`crate::web::toggle_full_screen`]). A
    /// web page's only: a window has its own.
    #[cfg(target_arch = "wasm32")]
    FullScreen,
    /// The frame rate at the top of the screen, or not.
    #[default]
    FpsCount,
    /// Back to the main menu.
    Back,
}

impl SettingsChoice {
    /// Every choice, top to bottom.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) const ALL: &'static [Self] = &[Self::FpsCount, Self::Back];
    /// In a web page, full screen first.
    #[cfg(target_arch = "wasm32")]
    pub(crate) const ALL: &'static [Self] = &[Self::FullScreen, Self::FpsCount, Self::Back];
    /// The most choices there are.
    pub(crate) const MOST: usize = 3;

    /// The settings' choices as they are shown: all of them, but FULL SCREEN
    /// in a browser with no full screen for a page (an iPhone's).
    pub(crate) fn shown() -> &'static [Self] {
        #[cfg(target_arch = "wasm32")]
        if !crate::web::full_screen_available() {
            return &Self::ALL[1..];
        }
        Self::ALL
    }

    /// Its button's legend: a setting's name and whether it is on, the frame
    /// rate's as `fps` says.
    pub(crate) fn legend(self, fps: bool) -> &'static str {
        match self {
            #[cfg(target_arch = "wasm32")]
            Self::FullScreen if crate::web::is_full_screen() => "FULL SCREEN: ON",
            #[cfg(target_arch = "wasm32")]
            Self::FullScreen => "FULL SCREEN: OFF",
            Self::FpsCount if fps => "FPS COUNT: ON",
            Self::FpsCount => "FPS COUNT: OFF",
            Self::Back => "BACK",
        }
    }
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

/// The game-over screen's choices, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum OverChoice {
    /// Another run, from the start.
    #[default]
    Restart,
    /// Back to the main menu.
    Quit,
}

/// A menu's choices, in order, each with the legend on its button.
pub(crate) trait Choice: Copy + PartialEq + Sized + 'static {
    /// Every choice, top to bottom.
    const ALL: &'static [Self];
    /// Its button's legend.
    fn legend(self) -> &'static str;
}

impl Choice for MainChoice {
    #[cfg(not(target_arch = "wasm32"))]
    const ALL: &'static [Self] = &[
        Self::Drive,
        Self::Handbook,
        Self::Unlockables,
        Self::Settings,
        Self::Quit,
    ];
    /// In a web page there is nothing to quit to: the page is the game.
    #[cfg(target_arch = "wasm32")]
    const ALL: &'static [Self] = &[
        Self::Drive,
        Self::Handbook,
        Self::Unlockables,
        Self::Settings,
    ];

    fn legend(self) -> &'static str {
        match self {
            Self::Drive => "DRIVE",
            Self::Handbook => "HANDBOOK",
            Self::Unlockables => "CARS",
            Self::Settings => "SETTINGS",
            Self::Quit => "QUIT",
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

impl Choice for OverChoice {
    const ALL: &'static [Self] = &[Self::Restart, Self::Quit];

    fn legend(self) -> &'static str {
        match self {
            Self::Restart => "RESTART",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_menu_has_its_choices_in_order_each_lettered() {
        let legends = |all: &[&'static str]| all.to_vec();
        assert_eq!(
            legends(
                &MainChoice::ALL
                    .iter()
                    .map(|c| c.legend())
                    .collect::<Vec<_>>()
            ),
            ["DRIVE", "HANDBOOK", "CARS", "SETTINGS", "QUIT"]
        );
        assert_eq!(SettingsChoice::shown(), SettingsChoice::ALL);
        assert_eq!(
            SettingsChoice::ALL
                .iter()
                .map(|c| c.legend(false))
                .collect::<Vec<_>>(),
            ["FPS COUNT: OFF", "BACK"]
        );
        assert_eq!(SettingsChoice::FpsCount.legend(true), "FPS COUNT: ON");
        assert_eq!(
            legends(
                &PauseChoice::ALL
                    .iter()
                    .map(|c| c.legend())
                    .collect::<Vec<_>>()
            ),
            ["RESUME", "QUIT"]
        );
        assert_eq!(
            legends(
                &OverChoice::ALL
                    .iter()
                    .map(|c| c.legend())
                    .collect::<Vec<_>>()
            ),
            ["RESTART", "QUIT"]
        );
        assert_eq!(MainChoice::default(), MainChoice::Drive);
        assert_eq!(SettingsChoice::default(), SettingsChoice::FpsCount);
        assert_eq!(PauseChoice::default(), PauseChoice::Resume);
        assert_eq!(OverChoice::default(), OverChoice::Restart);
    }

    #[test]
    fn the_pointer_is_over_what_its_cursor_is_in() {
        let pointer = Pointer {
            at: Some([150.0, 120.0]),
            ..Pointer::default()
        };
        assert!(pointer.over([100.0, 100.0, 100.0, 50.0]));
        assert!(!pointer.over([0.0, 0.0, 100.0, 50.0]));
        assert!(
            !Pointer::default().over([0.0, 0.0, 1e6, 1e6]),
            "no cursor yet"
        );
    }
}
