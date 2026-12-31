//! The window. Recognising speech happens in the engine, a separate program.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod export;
mod library;
mod media;
mod model;
mod settings;
mod shell;
mod update;
mod web;
mod worker;

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use ametist_core::{
    audio,
    text::{self, Format, Sentence},
};
use serde::Serialize;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;

use library::{Library, Recording};
use model::Model;
use settings::{Settings, SettingsFile};
use worker::Active;

const WINDOW: &str = "main";

/// Everything the window needs when it opens.
#[derive(Serialize)]
struct Start {
    recordings: Vec<Recording>,
    model: model::Status,
    settings: Settings,
    version: String,
    update: Option<String>,
}

#[tauri::command]
fn start(app: AppHandle) -> Start {
    Start {
        recordings: app.state::<Library>().all(),
        model: app.state::<Model>().status(),
        settings: app.state::<SettingsFile>().get(),
        version: update::current(),
        update: app.state::<update::Found>().0.get().cloned(),
    }
}

/// The window stays hidden until its first picture is complete.
#[tauri::command]
fn show(app: AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Files as they are, folders with everything in them that can be heard.
fn find_recordings(path: &Path, found: &mut Vec<PathBuf>, inside_folder: bool) {
    if path.is_dir() {
        let mut entries: Vec<PathBuf> =
            fs::read_dir(path).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).collect();
        entries.sort();
        entries.iter().for_each(|entry| find_recordings(entry, found, true));
    } else if audio::is_recording(path) || !inside_folder {
        found.push(path.to_owned());
    }
}

fn add(app: &AppHandle, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut files = Vec::new();
        paths.iter().for_each(|path| find_recordings(path, &mut files, false));
        let library = app.state::<Library>();
        let now = library::now();
        let added: Vec<Recording> = files.iter().map(|file| library.add(file, now).0).collect();
        // Shows the first one, also when it was already there.
        let _ = app.emit("added", added);
    });
}

#[tauri::command]
fn choose_files(app: AppHandle) {
    let dialog = app.dialog().file().set_title("Kayıt seçin").add_filter("Ses ve video", &audio::EXTENSIONS);
    let dialog = match app.get_webview_window(WINDOW) {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    };
    dialog.pick_files(move |files| {
        add(&app, files.unwrap_or_default().into_iter().filter_map(|f| f.into_path().ok()).collect());
    });
}

#[tauri::command]
fn read(library: State<Library>, id: u64) -> Vec<Vec<Sentence>> {
    text::paragraphs(&library.words(id))
}

#[tauri::command]
fn plain_text(library: State<Library>, id: u64) -> String {
    text::write(&library.words(id), Format::Text).trim_end().to_owned()
}

#[tauri::command]
fn save(app: AppHandle, id: u64, format: Format) {
    let library = app.state::<Library>();
    let Some(recording) = library.get(id) else { return };
    let content = text::write(&library.words(id), format);
    let extension = export::extension(format);
    let kind = if format == Format::Subtitles { "Altyazı" } else { "Metin" };
    // A file name must not contain what a title may.
    let name = format!("{}.{extension}", recording.title.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], " "));
    let mut dialog = app.dialog().file().set_file_name(name).add_filter(kind, &[extension]);
    if let Some(folder) = recording.path.parent().filter(|f| f.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    if let Some(window) = app.get_webview_window(WINDOW) {
        dialog = dialog.set_parent(&window);
    }
    dialog.save_file(move |file| {
        if let Some(path) = file.and_then(|f| f.into_path().ok()) {
            let _ = app.emit("saved", fs::write(path, content).is_ok());
        }
    });
}

/// Transcribes a recording again, in the given language if there is one.
#[tauri::command]
fn again(app: AppHandle, id: u64, language: Option<String>) {
    let changed = app.state::<Active>().interrupt(id, || {
        app.state::<Library>().update(id, |r| {
            r.chosen_language = language;
            r.state = library::State::Waiting;
        })
    });
    worker::show(&app, changed);
}

#[tauri::command]
fn rename(app: AppHandle, id: u64, title: String) {
    worker::show(&app, app.state::<Library>().update(id, |r| r.title = title));
}

#[tauri::command]
fn remove(app: AppHandle, id: u64) {
    app.state::<Active>().interrupt(id, || app.state::<Library>().remove(id));
}

#[tauri::command]
fn reveal(library: State<Library>, id: u64) {
    if let Some(recording) = library.get(id) {
        shell::reveal(&recording.path);
    }
}

#[tauri::command]
fn change_settings(file: State<SettingsFile>, settings: Settings) {
    file.set(settings);
}

#[tauri::command]
fn download_model(app: AppHandle) {
    model::download(&app);
}

#[tauri::command]
fn stop_download(app: AppHandle) {
    model::stop(&app);
}

#[tauri::command]
fn open_update() {
    update::open_page();
}

fn files_in(arguments: impl IntoIterator<Item = OsString>, folder: &Path) -> Vec<PathBuf> {
    arguments.into_iter().skip(1).map(|a| folder.join(a)).filter(|p| p.exists()).collect()
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, arguments, folder| {
            if let Some(window) = app.get_webview_window(WINDOW) {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            add(app, files_in(arguments.into_iter().map(OsString::from), Path::new(&folder)));
        }))
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, |context, request, responder| {
            media::serve(context.app_handle().clone(), request, |response| responder.respond(response));
        })
        .invoke_handler(tauri::generate_handler![
            start,
            show,
            choose_files,
            read,
            plain_text,
            save,
            again,
            rename,
            remove,
            reveal,
            change_settings,
            download_model,
            stop_download,
            open_update
        ])
        .setup(|app| {
            #[cfg(debug_assertions)]
            let folder = std::env::var_os("AMETIST_DATA")
                .map(PathBuf::from)
                .map_or_else(|| app.path().app_local_data_dir(), Ok)?;
            #[cfg(not(debug_assertions))]
            let folder = app.path().app_local_data_dir()?;
            app.manage(Library::open(folder.join("library"))?);
            app.manage(Model::new(folder.join("model")));
            app.manage(SettingsFile::open(folder.join("settings.json")));
            app.manage(Active::default());
            app.manage(media::Converted::default());
            app.manage(update::Found::default());
            WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::default())
                .title("Ametist")
                .inner_size(1060.0, 720.0)
                .min_inner_size(720.0, 480.0)
                .visible(false)
                .build()?;
            worker::run(app.handle().clone());
            update::check(app.handle());
            add(app.handle(), files_in(std::env::args_os(), &std::env::current_dir().unwrap_or_default()));
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::DragDrop(DragDropEvent::Enter { .. }) => drop(window.emit("dragging", true)),
            WindowEvent::DragDrop(DragDropEvent::Leave) => drop(window.emit("dragging", false)),
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                let _ = window.emit("dragging", false);
                add(window.app_handle(), paths.clone());
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("tauri starts")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Active>().end();
            }
        });
}
