use std::{fs, path::PathBuf, sync::Mutex};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whisper's language code; `None` finds the language of each recording.
    pub language: Option<String>,
    /// Names and terms the engine should know.
    pub names: String,
    /// Also write a text file next to the recording.
    pub save_beside: bool,
}

pub struct SettingsFile {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl SettingsFile {
    pub fn open(path: PathBuf) -> Self {
        let current = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { path, current: Mutex::new(current) }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, settings: Settings) {
        let content = serde_json::to_vec_pretty(&settings).expect("plain data");
        let _ = crate::library::write_safely(&self.path, &content);
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }
}
