//! Persistent record of which campaign levels the player has completed.
//!
//! On desktop the progress is a RON file in the data directory. In the browser (wasm32) there is no
//! file system, so it lives in the page's local storage under [`STORAGE_KEY`].

use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// Name of the save file inside the data directory.
#[cfg(not(target_arch = "wasm32"))]
const FILE_NAME: &str = "progress.ron";
/// Sub-directory used under the platform data directory.
#[cfg(not(target_arch = "wasm32"))]
const APP_DIR: &str = "qubit-quest";
/// Environment variable that overrides the data directory (useful for tests).
#[cfg(not(target_arch = "wasm32"))]
const DATA_DIR_VAR: &str = "QUBIT_QUEST_DATA_DIR";
/// Local storage key used in the browser.
#[cfg(target_arch = "wasm32")]
const STORAGE_KEY: &str = "qubit-quest.progress";

/// Completed level ids. Saved whenever it changes.
#[derive(Resource, Default)]
pub struct Progress {
    completed: HashSet<String>,
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
}

/// On-disk form of [`Progress`].
#[derive(Serialize, Deserialize, Default)]
struct ProgressFile {
    #[serde(default)]
    completed: Vec<String>,
}

impl Progress {
    /// Loads progress from the default location. A missing or unreadable file gives empty progress.
    pub fn load() -> Self {
        let completed = read_saved()
            .and_then(|text| parse_completed(&text))
            .unwrap_or_default();
        Progress {
            completed,
            #[cfg(not(target_arch = "wasm32"))]
            path: data_file_path(),
        }
    }

    /// Whether the level with this id has been completed.
    pub fn is_completed(&self, id: &str) -> bool {
        self.completed.contains(id)
    }

    /// Records a level as completed. Does nothing if it already was.
    pub fn mark_completed(&mut self, id: &str) {
        if !self.completed.contains(id) {
            self.completed.insert(id.to_owned());
        }
    }

    /// Where progress is saved, or `None` if no data directory could be found (in-memory only).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn to_file(&self) -> ProgressFile {
        let mut completed: Vec<String> = self.completed.iter().cloned().collect();
        completed.sort();
        ProgressFile { completed }
    }
}

/// The file progress is saved to: `$QUBIT_QUEST_DATA_DIR/progress.ron` if that variable is set,
/// otherwise `$XDG_DATA_HOME/qubit-quest/progress.ron`, `$HOME/.local/share/qubit-quest/progress.ron`,
/// or `%APPDATA%\qubit-quest\progress.ron` on Windows. `None` if none of these can be determined.
#[cfg(not(target_arch = "wasm32"))]
pub fn data_file_path() -> Option<PathBuf> {
    if let Some(dir) = non_empty_env(DATA_DIR_VAR) {
        return Some(PathBuf::from(dir).join(FILE_NAME));
    }
    let base = if cfg!(windows) {
        non_empty_env("APPDATA").map(PathBuf::from)
    } else {
        non_empty_env("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| non_empty_env("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    base.map(|b| b.join(APP_DIR).join(FILE_NAME))
}

#[cfg(not(target_arch = "wasm32"))]
fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The saved text, or `None` if there is none or it could not be read.
#[cfg(not(target_arch = "wasm32"))]
fn read_saved() -> Option<String> {
    let path = data_file_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            warn!("could not read progress from {}: {e}", path.display());
            None
        }
    }
}

/// Writes the saved text. Does nothing if there is no data directory.
#[cfg(not(target_arch = "wasm32"))]
fn write_saved(text: &str) {
    let Some(path) = data_file_path() else {
        return;
    };
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| write_atomically(&path, text));
    if let Err(e) = result {
        warn!("could not save progress to {}: {e}", path.display());
    }
}

/// Writes `text` to a temporary file beside `path`, then renames it over `path`. A crash part-way
/// leaves the previous save intact instead of a truncated file.
#[cfg(not(target_arch = "wasm32"))]
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// The page's local storage, or `None` if the browser does not provide it (or refuses access).
#[cfg(target_arch = "wasm32")]
fn local_storage() -> Option<web_sys::Storage> {
    match web_sys::window()?.local_storage() {
        Ok(storage) => storage,
        Err(e) => {
            warn!("local storage is unavailable: {e:?}");
            None
        }
    }
}

/// The saved text, or `None` if there is none or it could not be read.
#[cfg(target_arch = "wasm32")]
fn read_saved() -> Option<String> {
    match local_storage()?.get_item(STORAGE_KEY) {
        Ok(text) => text,
        Err(e) => {
            warn!("could not read progress from local storage: {e:?}");
            None
        }
    }
}

/// Writes the saved text to local storage. Failures are logged, never panicked on.
#[cfg(target_arch = "wasm32")]
fn write_saved(text: &str) {
    let Some(storage) = local_storage() else {
        return;
    };
    if let Err(e) = storage.set_item(STORAGE_KEY, text) {
        warn!("could not save progress to local storage: {e:?}");
    }
}

/// Parses the saved text, or `None` (with a warning) if it is not valid progress.
fn parse_completed(text: &str) -> Option<HashSet<String>> {
    match ron::from_str::<ProgressFile>(text) {
        Ok(file) => Some(file.completed.into_iter().collect()),
        Err(e) => {
            warn!("ignoring unreadable saved progress: {e}");
            None
        }
    }
}

fn save(progress: &Progress) {
    let text = match ron::ser::to_string_pretty(&progress.to_file(), Default::default()) {
        Ok(text) => text,
        Err(e) => {
            warn!("could not serialise progress: {e}");
            return;
        }
    };
    write_saved(&text);
}

/// Loads [`Progress`] at startup and saves it whenever it changes.
pub struct ProgressPlugin;

impl Plugin for ProgressPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Progress::load())
            .add_systems(Update, save_on_change.run_if(resource_changed::<Progress>));
    }
}

fn save_on_change(progress: Res<Progress>) {
    // The resource is also "changed" the frame it is inserted; nothing to save then.
    if !progress.is_added() {
        save(&progress);
    }
}
