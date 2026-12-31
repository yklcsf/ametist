//! The file the engine recognises speech with. Too large to ship, so it is
//! downloaded once.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};

use crate::web;

const NAME: &str = "ggml-large-v3-turbo-q8_0.bin";
const ADDRESS: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin";
const SIZE: u64 = 874_188_075;
const SHA256: &str = "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1";
/// Each request ends after this time and the next one continues, so that a
/// connection that has gone silent does not hold up the download.
const STRETCH: Duration = Duration::from_secs(60);
const RETRIES: u32 = 5;
const REPORT_EVERY: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Status {
    Missing,
    Downloading {
        done: u64,
    },
    /// Stopped by the user or by closing the program.
    Paused {
        done: u64,
    },
    /// Shown with a button to try again.
    Interrupted,
    DiskFull,
    Ready,
}

pub struct Model {
    folder: PathBuf,
    status: Mutex<Status>,
    /// Changes whenever a download starts or stops; older ones then give up.
    round: AtomicU32,
}

enum Problem {
    Stopped,
    Connection,
    DiskFull,
}

impl Model {
    pub fn new(folder: PathBuf) -> Self {
        let model = Self { folder, status: Mutex::new(Status::Missing), round: AtomicU32::new(0) };
        let ready = fs::metadata(model.path()).is_ok_and(|m| m.len() == SIZE);
        *model.status.lock().unwrap() = if ready { Status::Ready } else { model.at_rest() };
        model
    }

    pub fn path(&self) -> PathBuf {
        self.folder.join(NAME)
    }

    /// Size of what an earlier download left.
    fn begun(&self) -> u64 {
        fs::metadata(self.path().with_extension("part")).map_or(0, |m| m.len())
    }

    fn at_rest(&self) -> Status {
        match self.begun() {
            0 => Status::Missing,
            done => Status::Paused { done },
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn is_ready(&self) -> bool {
        self.status() == Status::Ready
    }

    /// Reads the whole file, which takes a few seconds. One that cannot be read
    /// just now is not called damaged, because that would mean downloading it again.
    pub fn is_damaged(&self) -> bool {
        match digest(&self.path()) {
            Ok(digest) => digest != SHA256,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }

    pub fn discard(&self) {
        let _ = fs::remove_file(self.path());
        *self.status.lock().unwrap() = Status::Missing;
    }

    fn fetch(&self, round: u32, report: impl Fn(u64)) -> Result<(), Problem> {
        fs::create_dir_all(&self.folder).map_err(|_| Problem::DiskFull)?;
        let part = self.path().with_extension("part");
        let agent = web::agent(|config| config.timeout_recv_body(Some(STRETCH)));
        let mut attempt = 0;
        loop {
            let before = fs::metadata(&part).map_or(0, |m| m.len());
            match self.fetch_rest(&agent, &part, before, round, &report) {
                Ok(()) => break,
                Err(Problem::Connection) => {
                    let progressed = fs::metadata(&part).map_or(0, |m| m.len()) > before;
                    attempt = if progressed { 0 } else { attempt + 1 };
                    if attempt >= RETRIES {
                        return Err(Problem::Connection);
                    }
                    if !progressed {
                        thread::sleep(Duration::from_secs(u64::from(attempt)));
                    }
                }
                Err(problem) => return Err(problem),
            }
        }
        if digest(&part).is_ok_and(|d| d == SHA256) {
            fs::rename(&part, self.path()).map_err(|_| Problem::DiskFull)
        } else {
            let _ = fs::remove_file(&part);
            Err(Problem::Connection)
        }
    }

    /// Continues where an earlier download ended.
    fn fetch_rest(
        &self,
        agent: &ureq::Agent,
        part: &PathBuf,
        have: u64,
        round: u32,
        report: &impl Fn(u64),
    ) -> Result<(), Problem> {
        if have >= SIZE {
            return Ok(());
        }
        let mut response =
            agent.get(ADDRESS).header("Range", format!("bytes={have}-")).call().map_err(|_| Problem::Connection)?;
        let continues = response.status() == 206;
        let mut done = if continues { have } else { 0 };
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(continues)
            .truncate(!continues)
            .open(part)
            .map_err(|_| Problem::DiskFull)?;
        let mut body = response.body_mut().as_reader();
        let mut buffer = vec![0; 256 * 1024];
        let mut reported = Instant::now();
        while done < SIZE {
            let read = body.read(&mut buffer).map_err(|_| Problem::Connection)?;
            if self.round.load(Ordering::Relaxed) != round {
                return Err(Problem::Stopped);
            }
            if read == 0 {
                return Err(Problem::Connection);
            }
            file.write_all(&buffer[..read]).map_err(|_| Problem::DiskFull)?;
            done += read as u64;
            if reported.elapsed() >= REPORT_EVERY {
                reported = Instant::now();
                report(done);
            }
        }
        Ok(())
    }
}

fn digest(path: &PathBuf) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            read => hash.update(&buffer[..read]),
        }
    }
}

fn show(app: &AppHandle, status: Status) {
    *app.state::<Model>().status.lock().unwrap() = status.clone();
    let _ = app.emit("model", status);
}

pub fn download(app: &AppHandle) {
    let model = app.state::<Model>();
    {
        let mut status = model.status.lock().unwrap();
        if matches!(*status, Status::Downloading { .. } | Status::Ready) {
            return;
        }
        *status = Status::Downloading { done: model.begun() };
    }
    let round = model.round.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    thread::spawn(move || {
        let result = app.state::<Model>().fetch(round, |done| show(&app, Status::Downloading { done }));
        match result {
            Ok(()) => show(&app, Status::Ready),
            Err(Problem::Stopped) => {}
            Err(Problem::Connection) => show(&app, Status::Interrupted),
            Err(Problem::DiskFull) => show(&app, Status::DiskFull),
        }
    });
}

/// What has arrived so far is kept for the next attempt.
pub fn stop(app: &AppHandle) {
    let model = app.state::<Model>();
    model.round.fetch_add(1, Ordering::Relaxed);
    show(app, model.at_rest());
}
