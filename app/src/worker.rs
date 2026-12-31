//! Sends waiting recordings to the engine, one after another.

use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Mutex, MutexGuard},
    thread,
    time::Duration,
};

use ametist_core::protocol::{Event, Failure, Job};
use tauri::{AppHandle, Emitter, Manager, UserAttentionType};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

use crate::{
    export,
    library::{Library, Recording, State},
    model::Model,
    settings::SettingsFile,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY: u32 = 0x0000_4000;
/// The loaded model takes about a gigabyte of memory; give it back after a while.
const IDLE: Duration = Duration::from_secs(120);
const WITHOUT_MODEL: Duration = Duration::from_millis(500);

/// The engine and what it is doing.
#[derive(Default)]
pub struct Active(Mutex<Current>);

#[derive(Default)]
struct Current {
    engine: Option<Child>,
    /// `None` while the engine loads or has nothing to do.
    recording: Option<u64>,
    /// Ended on purpose, so its silence is not a crash.
    stopped: bool,
    closing: bool,
}

impl Current {
    fn stop(&mut self) {
        self.stopped = true;
        if let Some(engine) = &mut self.engine {
            let _ = engine.kill();
        }
    }
}

impl Active {
    fn lock(&self) -> MutexGuard<'_, Current> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, engine: Child) {
        let mut current = self.lock();
        *current = Current { engine: Some(engine), closing: current.closing, ..Default::default() };
        if current.closing {
            current.stop();
        }
    }

    /// `None` if the recording is no longer waiting.
    fn begin(&self, library: &Library, id: u64) -> Option<Recording> {
        let mut current = self.lock();
        let started = library.start(id)?;
        current.recording = Some(id);
        Some(started)
    }

    /// Returns whether the engine was left alone since it was started.
    fn finish(&self) -> bool {
        let mut current = self.lock();
        current.recording = None;
        !current.stopped
    }

    fn is_alive(&self) -> bool {
        self.lock().engine.as_mut().is_some_and(|engine| matches!(engine.try_wait(), Ok(None)))
    }

    fn is_closing(&self) -> bool {
        self.lock().closing
    }

    /// Makes a change that the engine must not go on after, and ends the engine
    /// if it is working on this very recording.
    pub fn interrupt<T>(&self, id: u64, change: impl FnOnce() -> T) -> T {
        let mut current = self.lock();
        let result = change();
        if current.recording == Some(id) {
            current.stop();
        }
        result
    }

    /// The program is closing.
    pub fn end(&self) {
        let mut current = self.lock();
        current.closing = true;
        current.stop();
    }
}

struct Engine {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    gpu: bool,
}

enum Outcome {
    Done,
    Failed(Failure),
    /// Stopped by the user or crashed.
    Gone,
}

fn engine_program() -> PathBuf {
    let folder = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
    folder.join("engine").join("engine.exe")
}

fn read(output: &mut BufReader<ChildStdout>) -> Option<Event> {
    let mut line = String::new();
    output.read_line(&mut line).ok().filter(|n| *n > 0)?;
    serde_json::from_str(&line).ok()
}

/// Starts the engine and waits until it has loaded the model.
fn start(app: &AppHandle, gpu: bool) -> Result<Engine, Failure> {
    let mut command = Command::new(engine_program());
    command.arg(app.state::<Model>().path());
    if !gpu {
        command.arg("--no-gpu");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY)
        .spawn()
        .map_err(|_| Failure::Engine)?;
    let input = child.stdin.take().expect("piped");
    let mut output = BufReader::new(child.stdout.take().expect("piped"));
    app.state::<Active>().set(child);
    match read(&mut output) {
        Some(Event::Ready { gpu }) => Ok(Engine { input, output, gpu }),
        Some(Event::Failed { reason }) => Err(reason),
        _ => Err(Failure::Engine),
    }
}

/// Tells the window about a recording.
pub fn show(app: &AppHandle, recording: Option<Recording>) {
    if let Some(recording) = recording {
        let _ = app.emit("recording", recording);
    }
}

fn work(app: &AppHandle, engine: &mut Engine, id: u64) -> Outcome {
    let library = app.state::<Library>();
    let settings = app.state::<SettingsFile>().get();
    // While the engine was loading it may have been removed or given another language.
    let Some(recording) = app.state::<Active>().begin(&library, id) else {
        return Outcome::Failed(Failure::Missing);
    };
    show(app, Some(recording.clone()));

    let job = Job {
        path: recording.path.to_string_lossy().into_owned(),
        language: recording.chosen_language.or(settings.language),
        names: settings.names,
    };
    let line = serde_json::to_string(&job).expect("plain data");
    if writeln!(engine.input, "{line}").is_err() {
        return Outcome::Gone;
    }
    loop {
        let change: Box<dyn FnOnce(&mut Recording)> = match read(&mut engine.output) {
            Some(Event::Audio { duration }) => Box::new(move |r| r.duration = Some(duration)),
            Some(Event::Language { code }) => Box::new(move |r| r.language = Some(code)),
            Some(Event::Words { words, position }) => {
                library.append(id, words);
                Box::new(move |r| r.state = State::Working { position })
            }
            Some(Event::Done) => return Outcome::Done,
            Some(Event::Failed { reason }) => return Outcome::Failed(reason),
            Some(Event::Ready { .. }) => continue,
            None => return Outcome::Gone,
        };
        show(app, library.progress(id, change));
    }
}

/// Lights up the taskbar button when the last text is ready and the user is elsewhere.
fn call_user(app: &AppHandle) {
    if app.state::<Library>().next(Duration::ZERO).is_none()
        && let Some(window) = app.get_webview_window(crate::WINDOW)
        && !window.is_focused().unwrap_or(true)
    {
        let _ = window.request_user_attention(Some(UserAttentionType::Informational));
    }
}

/// Keeps the computer from going to sleep.
struct Awake;

impl Awake {
    fn new() -> Self {
        // SAFETY: only sets a flag for this thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

pub fn run(app: AppHandle) {
    thread::spawn(move || {
        let library = app.state::<Library>();
        let model = app.state::<Model>();
        let active = app.state::<Active>();
        let mut engine: Option<Engine> = None;
        // A graphics driver that crashed once is not asked again.
        let mut gpu = true;
        while !active.is_closing() {
            if !model.is_ready() {
                engine = None;
                thread::sleep(WITHOUT_MODEL);
                continue;
            }
            let Some(Recording { id, path, .. }) = library.next(IDLE) else {
                engine = None;
                continue;
            };
            let _awake = Awake::new();
            // It can also end while it has nothing to do, as when the graphics driver is updated.
            let rested = engine.take().filter(|_| active.is_alive());
            let mut running = match rested.map_or_else(|| start(&app, gpu), Ok) {
                Ok(engine) => engine,
                Err(_) if active.is_closing() => return,
                Err(Failure::Model) if model.is_damaged() => {
                    model.discard();
                    let _ = app.emit("model", model.status());
                    continue;
                }
                // `Model` means that the engine has already tried without the graphics card.
                Err(reason) if gpu && reason != Failure::Model => {
                    gpu = false;
                    continue;
                }
                Err(_) => {
                    let failed = State::Failed { reason: Failure::Engine };
                    show(&app, library.update(id, |r| r.state = failed));
                    continue;
                }
            };
            let outcome = work(&app, &mut running, id);
            let left_alone = active.finish();
            let next_state = match outcome {
                Outcome::Done => {
                    let finished = library.finish(id);
                    if finished.is_some() && app.state::<SettingsFile>().get().save_beside {
                        export::save_beside(&path, &library.words(id));
                    }
                    show(&app, finished);
                    call_user(&app);
                    None
                }
                Outcome::Failed(reason) => Some(State::Failed { reason }),
                Outcome::Gone if left_alone && running.gpu => {
                    gpu = false;
                    Some(State::Waiting)
                }
                Outcome::Gone if left_alone => Some(State::Failed { reason: Failure::Engine }),
                Outcome::Gone => None,
            };
            if let Some(state) = next_state {
                show(&app, library.progress(id, |r| r.state = state));
            }
            if left_alone && !matches!(outcome, Outcome::Gone) {
                engine = Some(running);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// A program that waits for input, as the engine does.
    fn engine() -> Child {
        Command::new("cmd").arg("/q").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
    }

    fn setup(name: &str) -> (PathBuf, Library, Active, u64) {
        let folder = std::env::temp_dir().join(format!("ametist-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let library = Library::open(folder.clone()).unwrap();
        let id = library.add(Path::new("a.ogg"), 1).0.id;
        let active = Active::default();
        active.set(engine());
        (folder, library, active, id)
    }

    fn again(library: &Library, active: &Active, id: u64) {
        active.interrupt(id, || library.update(id, |r| r.state = State::Waiting));
    }

    #[test]
    fn idle_engine_survives_changes_to_the_last_recording() {
        let (folder, library, active, id) = setup("idle");
        for _ in 0..2 {
            assert!(active.begin(&library, id).is_some());
            assert!(active.finish());
            assert!(library.finish(id).is_some());
            again(&library, &active, id);
            assert!(active.is_alive());
        }
        active.interrupt(id, || library.remove(id));
        assert!(active.is_alive());
        assert!(active.begin(&library, id).is_none());
        active.end();
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn stopping_is_not_a_crash() {
        let (folder, library, active, id) = setup("stop");
        active.begin(&library, id).unwrap();
        again(&library, &active, id);
        // What the engine had already said must not count any more.
        assert!(library.progress(id, |r| r.state = State::Working { position: 5 }).is_none());
        assert!(!active.finish());
        assert!(library.finish(id).is_none());
        assert_eq!(library.get(id).unwrap().state, State::Waiting);

        active.set(engine());
        active.begin(&library, id).unwrap();
        active.end();
        assert!(!active.finish());
        // One that starts while the program closes must not stay behind.
        active.set(engine());
        assert!(!active.finish());
        let _ = std::fs::remove_dir_all(folder);
    }
}
