// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The save**: what the game keeps from one launch to the next. The best
//! score of any run, which unlocks the car's paints
//! ([`crate::config::CAR_PAINTS`]); the scoreboard, the best few scores of
//! any runs ([`Scoreboard`]); the paint driven; and whether the FPS count is
//! shown.
//!
//! A small text file, a `key value` line each (`best 23410`, `paint 1`,
//! `top 23410 18200 9050`, `fps 1`), in the user's application support folder
//! ([`default_path`]). Read once as the game is built; written when a run
//! makes the scoreboard (or beats the best of any before it), when the
//! showroom is left, and when the FPS count is turned on or off. A file that is missing or can't be read is a fresh save;
//! a line that can't be read is passed over. The tests and the smoke run keep
//! no save at all.

use std::path::{Path, PathBuf};

use crate::config::SCOREBOARD_ROWS;

/// What is kept from one launch to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Save {
    /// The best score of any run.
    pub(crate) best: u64,
    /// The paint driven, by its row of [`crate::config::CAR_PAINTS`].
    pub(crate) paint: usize,
    /// The best scores of any runs. A save from before there was a
    /// scoreboard has none, but its best ([`Scoreboard::with_best`]).
    pub(crate) top: Scoreboard,
    /// Whether the FPS count is shown (the settings' FPS COUNT).
    pub(crate) fps: bool,
}

/// The scoreboard: the [`SCOREBOARD_ROWS`] best scores of any runs, best
/// first. A row with no score yet is empty, and the empty rows are all at the
/// foot. Only a run that scored makes it, and a run must beat a score to take
/// its row: one that ties it goes under it, the earlier run keeping its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Scoreboard {
    /// The rows, best first; `0` for an empty one.
    rows: [u64; SCOREBOARD_ROWS],
}

impl Scoreboard {
    /// The scoreboard of `scores`, in any order: the best of them, as many as
    /// it keeps.
    pub(crate) fn of(scores: impl IntoIterator<Item = u64>) -> Self {
        let mut board = Self::default();
        for score in scores {
            board.enter(score);
        }
        board
    }

    /// Enter a run's `score`: the row it takes, best first, the rows under it
    /// moving down one and the last falling off; or `None` if it doesn't make
    /// the scoreboard (and leaves it as it was).
    pub(crate) fn enter(&mut self, score: u64) -> Option<usize> {
        let row = self.rows.iter().position(|&kept| score > kept)?;
        self.rows.copy_within(row..SCOREBOARD_ROWS - 1, row + 1);
        self.rows[row] = score;
        Some(row)
    }

    /// The scoreboard with `best` on it too, if it isn't already: for a save
    /// from before there was a scoreboard, which kept only the best.
    pub(crate) fn with_best(mut self, best: u64) -> Self {
        if best > self.best() {
            self.enter(best);
        }
        self
    }

    /// The best score on it (`0` with none).
    pub(crate) fn best(&self) -> u64 {
        self.rows[0]
    }

    /// Its rows, best first: each one's score, or `None` while it is empty.
    pub(crate) fn rows(&self) -> [Option<u64>; SCOREBOARD_ROWS] {
        self.rows.map(|score| (score > 0).then_some(score))
    }

    /// The scores on it, best first.
    fn scores(&self) -> impl Iterator<Item = u64> + '_ {
        self.rows.iter().copied().take_while(|&score| score > 0)
    }
}

impl Save {
    /// The save `text` keeps, a `key value` line each.
    pub(crate) fn parse(text: &str) -> Self {
        let mut save = Self::default();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match (words.next(), words.next().map(str::parse::<u64>)) {
                (Some("best"), Some(Ok(best))) => save.best = best,
                (Some("paint"), Some(Ok(paint))) => {
                    save.paint = usize::try_from(paint).unwrap_or(0);
                }
                (Some("top"), Some(Ok(first))) => {
                    let rest = words.map_while(|word| word.parse::<u64>().ok());
                    save.top = Scoreboard::of(std::iter::once(first).chain(rest));
                }
                (Some("fps"), Some(Ok(fps))) => save.fps = fps != 0,
                _ => {}
            }
        }
        save
    }

    /// The save as its file keeps it: the scoreboard's line only once a run
    /// has made it, and the FPS count's only while it is on.
    pub(crate) fn text(&self) -> String {
        let mut text = format!("best {}\npaint {}\n", self.best, self.paint);
        let top: Vec<String> = self.top.scores().map(|score| score.to_string()).collect();
        if !top.is_empty() {
            text += &format!("top {}\n", top.join(" "));
        }
        if self.fps {
            text += "fps 1\n";
        }
        text
    }

    /// The save kept at `path`, or a fresh one if there is none (or it can't
    /// be read).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// In a web page, the save kept under the key `path` in its
    /// `localStorage`, or a fresh one.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn load(path: &Path) -> Self {
        local_storage()
            .and_then(|storage| storage.get_item(&path.to_string_lossy()).ok().flatten())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// In a web page, keep the save under the key `path` in its
    /// `localStorage`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn store(&self, path: &Path) -> std::io::Result<()> {
        local_storage()
            .and_then(|storage| storage.set_item(&path.to_string_lossy(), &self.text()).ok())
            .ok_or_else(|| std::io::Error::other("the page keeps no local storage"))
    }

    /// Keep the save at `path`, its folder made if need be: written beside
    /// it first and then moved into its place, so a save is never left half
    /// written.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn store(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let beside = path.with_extension("tmp");
        std::fs::write(&beside, self.text())?;
        std::fs::rename(&beside, path)
    }
}

/// The web page's `localStorage`, if it keeps one.
#[cfg(target_arch = "wasm32")]
fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// In a web page, where the save is kept: under this key in its
/// `localStorage`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn default_path() -> Option<PathBuf> {
    Some(PathBuf::from("offramp.save"))
}

/// Where the save is kept: `Offramp/save.txt` in the user's application
/// support folder (on an iPhone or an iPad, the app's own). `None` if there
/// is no home folder to keep it in.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Offramp")
            .join("save.txt"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_back_what_it_writes_and_passes_over_what_it_cannot_read() {
        let save = Save {
            best: 64_210,
            paint: 3,
            top: Scoreboard::default(),
            fps: false,
        };
        assert_eq!(Save::parse(&save.text()), save);
        assert_eq!(save.text(), "best 64210\npaint 3\n", "no scoreboard yet");
        let save = Save {
            top: Scoreboard::of([64_210, 980, 12_500]),
            ..save
        };
        assert_eq!(Save::parse(&save.text()), save);
        assert_eq!(save.text(), "best 64210\npaint 3\ntop 64210 12500 980\n");
        let save = Save { fps: true, ..save };
        assert_eq!(Save::parse(&save.text()), save);
        assert!(save.text().ends_with("\nfps 1\n"), "the FPS count on");
        assert!(!Save::parse("fps 0\n").fps);
        assert_eq!(Save::parse(""), Save::default());
        assert_eq!(
            Save::parse("best lots\npaint 2\nspeed 9\n\nbest 120\ntop 90 x 120\ntop"),
            Save {
                best: 120,
                paint: 2,
                top: Scoreboard::of([90]),
                fps: false,
            },
            "a scoreboard read as far as it can be",
        );
    }

    #[test]
    fn the_scoreboard_keeps_the_best_scores_best_first_a_tie_under_the_earlier_run() {
        let mut board = Scoreboard::default();
        assert_eq!(board.rows(), [None; SCOREBOARD_ROWS]);
        assert_eq!(board.enter(0), None, "a run that scored nothing");
        assert_eq!(board.enter(500), Some(0));
        assert_eq!(board.enter(900), Some(0), "the best now");
        assert_eq!(board.enter(500), Some(2), "a tie goes under");
        assert_eq!(board.rows(), [Some(900), Some(500), Some(500), None]);
        assert_eq!(board.enter(700), Some(1));
        assert_eq!(board.rows(), [Some(900), Some(700), Some(500), Some(500)]);
        assert_eq!(
            board.enter(500),
            None,
            "a tie with the last doesn't make it"
        );
        assert_eq!(board.enter(100), None, "nor less");
        assert_eq!(board.enter(600), Some(2), "the last falls off");
        assert_eq!(board.rows(), [Some(900), Some(700), Some(600), Some(500)]);
        assert_eq!(board.best(), 900);
        assert_eq!(
            Scoreboard::of([3, 9, 1, 7, 5]).rows().map(Option::unwrap),
            [9, 7, 5, 3]
        );
        // A save from before the scoreboard: its best on it.
        assert_eq!(Scoreboard::default().with_best(400).rows()[0], Some(400));
        let kept = Scoreboard::of([900, 700]);
        assert_eq!(kept.with_best(700), kept, "already on it");
        assert_eq!(kept.with_best(0), kept);
    }

    #[test]
    fn it_is_kept_in_a_file_of_its_own_and_a_missing_one_is_a_fresh_save() {
        let folder = std::env::temp_dir().join(format!("offramp-save-{}", std::process::id()));
        let path = folder.join("nested").join("save.txt");
        assert_eq!(Save::load(&path), Save::default(), "none yet");
        let save = Save {
            best: 20_000,
            paint: 1,
            top: Scoreboard::of([20_000, 4_100]),
            fps: true,
        };
        save.store(&path).expect("kept");
        assert_eq!(Save::load(&path), save);
        assert!(!path.with_extension("tmp").exists(), "moved into place");
        std::fs::remove_dir_all(&folder).expect("cleaned up");
    }

    #[test]
    fn it_is_kept_in_the_users_application_support_folder() {
        let path = default_path().expect("a home folder");
        assert!(path.ends_with("Library/Application Support/Offramp/save.txt"));
    }
}
