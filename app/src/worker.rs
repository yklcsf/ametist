//! Sends waiting recordings to the engine, one after another.

use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Mutex,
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

/// The recording in the engine and the means to stop it.
#[derive(Default)]
pub struct Active(Mutex<Option<(u64, Child)>>);

impl Active {
    /// Ends the engine if it is working on this recording.
    pub fn stop(&self, id: u64) {
        if let Some((active, engine)) = &mut *self.0.lock().unwrap()
            && *active == id
        {
            let _ = engine.kill();
        }
    }

    /// Ends the engine whatever it is doing.
    pub fn end(&self) {
        if let Some((_, engine)) = &mut *self.0.lock().unwrap() {
            let _ = engine.kill();
        }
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
    *app.state::<Active>().0.lock().unwrap() = Some((0, child));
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

fn work(app: &AppHandle, engine: &mut Engine, recording: &Recording) -> Outcome {
    let library = app.state::<Library>();
    let settings = app.state::<SettingsFile>().get();
    let id = recording.id;
    if let Some((active, _)) = &mut *app.state::<Active>().0.lock().unwrap() {
        *active = id;
    }
    // Removed in the moment before the line above.
    let Some(started) = library.start(id) else { return Outcome::Failed(Failure::Missing) };
    show(app, Some(started));

    let job = Job {
        path: recording.path.to_string_lossy().into_owned(),
        language: recording.chosen_language.clone().or(settings.language),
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
        show(app, library.update(id, change));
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

fn keep_awake(on: bool) {
    // SAFETY: only sets a flag for this thread.
    unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
}

pub fn run(app: AppHandle) {
    thread::spawn(move || {
        let library = app.state::<Library>();
        let model = app.state::<Model>();
        let mut engine: Option<Engine> = None;
        // A graphics driver that crashed once is not asked again.
        let mut gpu = true;
        loop {
            if !model.is_ready() {
                engine = None;
                thread::sleep(WITHOUT_MODEL);
                continue;
            }
            let Some(recording) = library.next(IDLE) else {
                engine = None;
                continue;
            };
            keep_awake(true);
            let mut running = match engine.take().map_or_else(|| start(&app, gpu), Ok) {
                Ok(engine) => engine,
                Err(Failure::Model) => {
                    model.discard();
                    let _ = app.emit("model", model.status());
                    continue;
                }
                Err(_) if gpu => {
                    gpu = false;
                    continue;
                }
                Err(reason) => {
                    show(&app, library.update(recording.id, |r| r.state = State::Failed { reason }));
                    continue;
                }
            };
            match work(&app, &mut running, &recording) {
                Outcome::Done => {
                    let finished = library.finish(recording.id);
                    if finished.is_some() && app.state::<SettingsFile>().get().save_beside {
                        export::save_beside(&recording.path, &library.words(recording.id));
                    }
                    show(&app, finished);
                    call_user(&app);
                    engine = Some(running);
                }
                Outcome::Failed(reason) => {
                    show(&app, library.update(recording.id, |r| r.state = State::Failed { reason }));
                    engine = Some(running);
                }
                Outcome::Gone => {
                    // Still waiting for its text, so nobody stopped it: the engine crashed.
                    let crashed =
                        matches!(library.get(recording.id), Some(Recording { state: State::Working { .. }, .. }));
                    if crashed && running.gpu {
                        gpu = false;
                        show(&app, library.update(recording.id, |r| r.state = State::Waiting));
                    } else if crashed {
                        let failed = State::Failed { reason: Failure::Engine };
                        show(&app, library.update(recording.id, |r| r.state = failed));
                    }
                }
            }
            keep_awake(false);
        }
    });
}
