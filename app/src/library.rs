//! The recordings and their text, kept until the user removes them.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use ametist_core::{protocol::Failure, text::Word, title::title};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum State {
    Waiting,
    /// `position` is in milliseconds of the recording.
    Working {
        position: u32,
    },
    Done,
    Failed {
        reason: Failure,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recording {
    pub id: u64,
    pub path: PathBuf,
    pub title: String,
    /// Milliseconds since 1970.
    pub added: u64,
    pub duration: Option<u32>,
    /// The language the engine found or was told to use.
    pub language: Option<String>,
    /// Set when the user picked a language for this recording.
    pub chosen_language: Option<String>,
    pub state: State,
}

struct Inner {
    recordings: Vec<Recording>,
    /// Text of the recording the engine is working on; not on disk yet.
    unsaved: Option<(u64, Vec<Word>)>,
}

pub struct Library {
    folder: PathBuf,
    inner: Mutex<Inner>,
    changed: Condvar,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Writes beside the file first, so that a power cut leaves the old one.
pub fn write_safely(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, content)?;
    fs::rename(new, path)
}

impl Library {
    pub fn open(folder: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        let mut recordings: Vec<Recording> = fs::read_dir(&folder)?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .filter_map(|path| serde_json::from_slice(&fs::read(path).ok()?).ok())
            .collect();
        for recording in &mut recordings {
            // The program was closed in the middle; start this one again.
            if matches!(recording.state, State::Working { .. }) {
                recording.state = State::Waiting;
            }
        }
        recordings.sort_by_key(|r| r.id);
        Ok(Self { folder, inner: Mutex::new(Inner { recordings, unsaved: None }), changed: Condvar::new() })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn head(&self, id: u64) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    fn text(&self, id: u64) -> PathBuf {
        self.folder.join(format!("{id}.words"))
    }

    fn save(&self, recording: &Recording) {
        let content = serde_json::to_vec(recording).expect("plain data");
        // On a full disk the text is still on screen and can be copied.
        let _ = write_safely(&self.head(recording.id), &content);
    }

    pub fn all(&self) -> Vec<Recording> {
        self.lock().recordings.clone()
    }

    pub fn get(&self, id: u64) -> Option<Recording> {
        self.lock().recordings.iter().find(|r| r.id == id).cloned()
    }

    /// Returns the recording and whether it is new. Files that come together
    /// share one `added` time.
    pub fn add(&self, path: &Path, added: u64) -> (Recording, bool) {
        let mut inner = self.lock();
        if let Some(known) = inner.recordings.iter().find(|r| r.path == path) {
            return (known.clone(), false);
        }
        let recording = Recording {
            id: added.max(inner.recordings.last().map_or(0, |r| r.id + 1)),
            path: path.to_owned(),
            title: title(path),
            added,
            duration: None,
            language: None,
            chosen_language: None,
            state: State::Waiting,
        };
        self.save(&recording);
        inner.recordings.push(recording.clone());
        self.changed.notify_all();
        (recording, true)
    }

    pub fn remove(&self, id: u64) {
        let mut inner = self.lock();
        inner.recordings.retain(|r| r.id != id);
        inner.unsaved.take_if(|(unsaved, _)| *unsaved == id);
        let _ = fs::remove_file(self.head(id));
        let _ = fs::remove_file(self.text(id));
    }

    fn change_if(
        &self,
        id: u64,
        fits: impl FnOnce(State) -> bool,
        change: impl FnOnce(&mut Recording),
    ) -> Option<Recording> {
        let mut inner = self.lock();
        let recording = inner.recordings.iter_mut().find(|r| r.id == id).filter(|r| fits(r.state))?;
        let before = recording.state;
        change(recording);
        let recording = recording.clone();
        // Progress alone is not worth writing down.
        if !matches!((before, recording.state), (State::Working { .. }, State::Working { .. })) {
            self.save(&recording);
        }
        self.changed.notify_all();
        Some(recording)
    }

    /// Changes a recording and returns the result; `None` if it was removed meanwhile.
    pub fn update(&self, id: u64, change: impl FnOnce(&mut Recording)) -> Option<Recording> {
        self.change_if(id, |_| true, change)
    }

    /// The same for news from the engine: `None` also if the user has sent the
    /// recording back to the queue.
    pub fn progress(&self, id: u64, change: impl FnOnce(&mut Recording)) -> Option<Recording> {
        self.change_if(id, |state| matches!(state, State::Working { .. }), change)
    }

    pub fn start(&self, id: u64) -> Option<Recording> {
        let started =
            self.change_if(id, |state| state == State::Waiting, |r| r.state = State::Working { position: 0 })?;
        self.lock().unsaved = Some((id, Vec::new()));
        Some(started)
    }

    pub fn append(&self, id: u64, words: Vec<Word>) {
        if let Some((unsaved, text)) = &mut self.lock().unsaved
            && *unsaved == id
        {
            text.extend(words);
        }
    }

    pub fn finish(&self, id: u64) -> Option<Recording> {
        let mut inner = self.lock();
        let Inner { recordings, unsaved } = &mut *inner;
        let recording =
            recordings.iter_mut().find(|r| r.id == id).filter(|r| matches!(r.state, State::Working { .. }))?;
        let (_, words) = unsaved.take_if(|(unsaved, _)| *unsaved == id)?;
        let _ = write_safely(&self.text(id), &serde_json::to_vec(&words).expect("plain data"));
        recording.state = State::Done;
        self.save(recording);
        Some(recording.clone())
    }

    pub fn words(&self, id: u64) -> Vec<Word> {
        if let Some((unsaved, words)) = &self.lock().unsaved
            && *unsaved == id
        {
            return words.clone();
        }
        fs::read(self.text(id)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    /// Blocks until there is something to do; `None` after `patience`.
    pub fn next(&self, patience: Duration) -> Option<Recording> {
        let waiting = |inner: &Inner| inner.recordings.iter().find(|r| r.state == State::Waiting).cloned();
        let (inner, _) = self
            .changed
            .wait_timeout_while(self.lock(), patience, |inner| waiting(inner).is_none())
            .unwrap_or_else(|e| e.into_inner());
        waiting(&inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("ametist-test-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn word(text: &str) -> Word {
        Word { start: 0, end: 10, text: text.into() }
    }

    #[test]
    fn keeps_text_between_starts() {
        let folder = Folder::new("keep");
        let library = Library::open(folder.0.clone()).unwrap();
        let (first, new) = library.add(Path::new("a.ogg"), 1);
        assert!(new);
        assert!(!library.add(Path::new("a.ogg"), 1).1);
        let (second, _) = library.add(Path::new("b.ogg"), 1);
        assert!(second.id > first.id);
        library.start(first.id);
        library.append(first.id, vec![word(" merhaba")]);
        assert_eq!(library.words(first.id).len(), 1);
        library.finish(first.id);
        library.start(second.id);
        library.append(second.id, vec![word(" yarım")]);

        let library = Library::open(folder.0.clone()).unwrap();
        assert_eq!(library.get(first.id).unwrap().state, State::Done);
        assert_eq!(library.words(first.id), [word(" merhaba")]);
        assert_eq!(library.get(second.id).unwrap().state, State::Waiting);
        assert!(library.words(second.id).is_empty());
    }

    #[test]
    fn removing_leaves_nothing_behind() {
        let folder = Folder::new("remove");
        let library = Library::open(folder.0.clone()).unwrap();
        let (recording, _) = library.add(Path::new("a.ogg"), 1);
        library.start(recording.id);
        library.append(recording.id, vec![word(" bir")]);
        library.remove(recording.id);
        // The engine may still deliver something.
        library.append(recording.id, vec![word(" iki")]);
        assert!(library.finish(recording.id).is_none());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    #[test]
    fn hands_out_recordings_in_order() {
        let folder = Folder::new("order");
        let library = Library::open(folder.0.clone()).unwrap();
        assert!(library.next(Duration::ZERO).is_none());
        let (first, _) = library.add(Path::new("a.ogg"), 1);
        let (second, _) = library.add(Path::new("b.ogg"), 1);
        assert_eq!(library.next(Duration::ZERO).unwrap().id, first.id);
        library.update(first.id, |r| r.state = State::Failed { reason: Failure::Unsupported });
        assert_eq!(library.next(Duration::ZERO).unwrap().id, second.id);
    }
}
