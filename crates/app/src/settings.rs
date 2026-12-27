use crate::actions::Changes;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where the app keeps its own files. Tests use a temporary folder.
pub struct Folders {
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Folders {
    pub fn standard() -> Self {
        let or_temp = |dir: Option<PathBuf>| dir.unwrap_or_else(std::env::temp_dir).join(crate::APP_ID);
        Folders { config: or_temp(dirs::config_dir()), data: or_temp(dirs::data_local_dir()) }
    }

    /// Backups of unsaved work.
    pub fn recovery(&self) -> PathBuf {
        self.data.join("recovery")
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Preferences {
    pub dark: bool,
    pub grid: bool,
    pub onion: bool,
    /// Changed shortcuts.
    pub keys: Changes,
    /// Newest first.
    pub recent: Vec<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences { dark: true, grid: false, onion: true, keys: Changes::new(), recent: vec![] }
    }
}

impl Preferences {
    /// Falls back to defaults if there is no usable file.
    pub fn load(folders: &Folders) -> Self {
        let text = std::fs::read(Self::path(folders)).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    pub fn save(&self, folders: &Folders) {
        let json = serde_json::to_vec_pretty(self).expect("preferences are plain data");
        let result = std::fs::create_dir_all(&folders.config)
            .and_then(|_| pixel_io::write_atomically(&Self::path(folders), &json));
        if let Err(e) = result {
            eprintln!("Could not save preferences: {e}");
        }
    }

    fn path(folders: &Folders) -> PathBuf {
        folders.config.join("preferences.json")
    }

    pub fn add_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(8);
    }
}
