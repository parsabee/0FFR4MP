// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The save**: what the game keeps from one launch to the next. The best
//! score of any run, which unlocks the car's paints
//! ([`crate::config::CAR_PAINTS`]), and the paint driven.
//!
//! A small text file, a `key value` line each (`best 23410`, `paint 1`), in
//! the user's application support folder ([`default_path`]). Read once as
//! the game is built; written when a run beats the best of any before it, and
//! when the showroom is left. A file that is missing or can't be read is a
//! fresh save; a line that can't be read is passed over. The tests and the
//! smoke run keep no save at all.

use std::path::{Path, PathBuf};

/// What is kept from one launch to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Save {
    /// The best score of any run.
    pub(crate) best: u64,
    /// The paint driven, by its row of [`crate::config::CAR_PAINTS`].
    pub(crate) paint: usize,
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
                _ => {}
            }
        }
        save
    }

    /// The save as its file keeps it.
    pub(crate) fn text(&self) -> String {
        format!("best {}\npaint {}\n", self.best, self.paint)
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
        };
        assert_eq!(Save::parse(&save.text()), save);
        assert_eq!(save.text(), "best 64210\npaint 3\n");
        assert_eq!(Save::parse(""), Save::default());
        assert_eq!(
            Save::parse("best lots\npaint 2\nspeed 9\n\nbest 120"),
            Save {
                best: 120,
                paint: 2
            }
        );
    }

    #[test]
    fn it_is_kept_in_a_file_of_its_own_and_a_missing_one_is_a_fresh_save() {
        let folder = std::env::temp_dir().join(format!("offramp-save-{}", std::process::id()));
        let path = folder.join("nested").join("save.txt");
        assert_eq!(Save::load(&path), Save::default(), "none yet");
        let save = Save {
            best: 20_000,
            paint: 1,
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
