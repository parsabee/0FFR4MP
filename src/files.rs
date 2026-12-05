// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The game's files**: its committed assets, read by their paths
//! ([`crate::asset_root::asset_path`]).
//!
//! Natively they are read from disk. A web page has no filesystem: the page
//! fetches every file before the game starts (`web.rs`) and hands them over
//! (`provide`), and they are read from memory by the same paths. Everything
//! that loads an asset goes through here and loads it from bytes, so the two
//! builds load alike.

use std::collections::HashMap;
use std::sync::Arc;

use stickshift_assets::{import_slice, upload_scene, CachedAsset, SceneAsset};
use stickshift_render_api::RenderDevice;

/// The bytes of the file at `path`.
///
/// # Errors
/// A message naming the path, if there is no such file (or, natively, it can't
/// be read).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

/// The files the page fetched, by their paths, once handed over ([`provide`]).
#[cfg(target_arch = "wasm32")]
static FILES: std::sync::OnceLock<HashMap<String, Vec<u8>>> = std::sync::OnceLock::new();

/// Hand over the files the page fetched, keyed by the paths the game reads
/// them by (`assets/…`), before the game starts. Only the first hand-over
/// counts.
#[cfg(target_arch = "wasm32")]
pub(crate) fn provide(files: HashMap<String, Vec<u8>>) {
    let _ = FILES.set(files);
}

/// The bytes of the file at `path`, from those the page fetched.
///
/// # Errors
/// A message naming the path, if the page fetched no such file.
#[cfg(target_arch = "wasm32")]
pub(crate) fn read(path: &str) -> Result<Vec<u8>, String> {
    FILES
        .get()
        .and_then(|files| files.get(path))
        .cloned()
        .ok_or_else(|| format!("{path}: not among the files the page fetched"))
}

/// The glTF scene in the file at `path`: a GLB, or a `.gltf` with everything
/// embedded in it.
///
/// # Errors
/// A message naming the path, if it can't be read or imported.
pub(crate) fn import(path: &str) -> Result<SceneAsset, String> {
    let bytes = read(path)?;
    import_slice(&bytes).map_err(|e| format!("{path}: {e}"))
}

/// A load-once cache of imported glTF scenes and their uploaded meshes, keyed
/// by path, as `stickshift_assets::AssetCache` is, but reading its files
/// through [`read`].
#[derive(Default)]
pub(crate) struct AssetCache {
    entries: HashMap<String, CachedAsset>,
}

impl AssetCache {
    /// An empty cache.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The scene in the file at `path`, imported and its meshes uploaded into
    /// `device` the first time it is asked for, and shared from then on.
    ///
    /// # Errors
    /// A message naming the path, if a first import fails.
    pub(crate) fn load<D: RenderDevice + ?Sized>(
        &mut self,
        device: &mut D,
        path: &str,
    ) -> Result<CachedAsset, String> {
        if let Some(cached) = self.entries.get(path) {
            return Ok(cached.clone());
        }
        let scene = Arc::new(import(path)?);
        let mesh_handles = upload_scene(device, &scene);
        let cached = CachedAsset {
            scene,
            mesh_handles,
        };
        self.entries.insert(path.to_owned(), cached.clone());
        Ok(cached)
    }

    /// How many files it holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_root::asset_path;
    use stickshift_render_api::NullRenderer;

    #[test]
    fn a_file_is_read_imported_and_uploaded_once_whoever_asks() {
        let path = asset_path(crate::config::PLAYER_CAR_ASSET);
        assert!(!read(&path).expect("the car's file").is_empty());
        let mut renderer = NullRenderer::new();
        let mut cache = AssetCache::new();
        let first = cache.load(&mut renderer, &path).expect("imported");
        assert!(!first.mesh_handles.is_empty());
        assert_eq!(first.mesh_handles.len(), first.scene.meshes.len());
        let again = cache.load(&mut renderer, &path).expect("cached");
        assert_eq!(again.mesh_handles, first.mesh_handles, "not uploaded again");
        assert!(
            Arc::ptr_eq(&again.scene, &first.scene),
            "nor imported again"
        );
        assert_eq!(cache.len(), 1);
        // A missing file says which.
        let missing = asset_path("no-such-model.glb");
        let error = cache
            .load(&mut renderer, &missing)
            .expect_err("no such file");
        assert!(error.contains("no-such-model.glb"), "{error}");
    }

    #[test]
    fn every_gltf_the_game_loads_carries_its_buffers_and_images_inside_it() {
        // A page has no folder to look beside a file in, so a `.gltf` must
        // embed everything it refers to.
        for name in [
            crate::config::ROAD_ASSET,
            crate::config::ROAD_WEAR_ASSET,
            crate::config::ENGINE_LOGO_ASSET,
        ] {
            import(&asset_path(name)).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}
