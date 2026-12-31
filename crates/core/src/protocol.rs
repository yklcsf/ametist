//! What the app and the engine say to each other: one JSON object per line.

use serde::{Deserialize, Serialize};

use crate::{audio::AudioError, text::Word};

#[derive(Debug, Serialize, Deserialize)]
pub struct Job {
    pub path: String,
    /// Whisper's language code; `None` lets the engine find out.
    pub language: Option<String>,
    /// Names and terms that are likely to come up.
    pub names: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// The model is loaded.
    Ready {
        gpu: bool,
    },
    Audio {
        duration: u32,
    },
    Language {
        code: String,
    },
    /// Text of the next part; `position` is how far the engine has come.
    Words {
        words: Vec<Word>,
        position: u32,
    },
    Done,
    Failed {
        reason: Failure,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// The file is gone or cannot be read.
    Missing,
    /// Neither decoder knows the format.
    Unsupported,
    /// A video without sound.
    Silent,
    /// The model could not be opened, with or without the graphics card.
    Model,
    Engine,
}

impl From<AudioError> for Failure {
    fn from(error: AudioError) -> Self {
        match error {
            AudioError::Missing => Self::Missing,
            AudioError::Unsupported => Self::Unsupported,
            AudioError::Silent => Self::Silent,
        }
    }
}
