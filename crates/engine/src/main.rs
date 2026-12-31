//! Turns recordings into words. The app starts it in the background, sends one
//! job per line and reads events back.
//!
//! It is a separate program so that a crash in a graphics driver does not take
//! the window with it, and so that stopping means simply ending it.
//!
//!   engine <model> [--no-gpu]

mod whisper;

use std::{
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
};

use ametist_core::{
    audio,
    protocol::{Event, Failure, Job},
    speech::{self, Part},
    text::Word,
};
use whisper::Whisper;

const VAD: &str = "speech.bin";
/// Libraries that also work without Vulkan.
const PROCESSOR_ONLY: &str = "cpu";
/// How many parts of a recording are heard to find its language.
const LANGUAGE_SAMPLES: usize = 3;
/// The model writes the way its example is written. Without one it sometimes
/// leaves out all punctuation.
const EXAMPLES: [(&str, &str); 6] = [
    ("tr", "Herkese merhaba. Başlayalım mı? Evet, tabii."),
    ("en", "Hello, everyone. Shall we begin? Yes, of course."),
    ("de", "Hallo zusammen. Sollen wir anfangen? Ja, natürlich."),
    ("fr", "Bonjour à tous. On commence ? Oui, bien sûr."),
    ("es", "Hola a todos. ¿Empezamos? Sí, claro."),
    ("ru", "Всем привет. Начнём? Да, конечно."),
];
/// The same sentence this often in a row was not said by anyone.
const REPEATS: usize = 4;

fn send(event: &Event) {
    let line = serde_json::to_string(event).expect("events are plain data");
    let mut out = io::stdout().lock();
    // Without a reader there is nobody left to work for.
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn open(folder: &Path, model: &Path, gpu: bool) -> Option<(Whisper, bool)> {
    let vad = folder.join(VAD);
    let cpu = folder.join(PROCESSOR_ONLY);
    if gpu && let Some(whisper) = Whisper::open(folder, model, &vad, true) {
        return Some((whisper, true));
    }
    Whisper::open(&cpu, model, &vad, false).map(|whisper| (whisper, false))
}

fn find_language(whisper: &mut Whisper, parts: &[Part], recording: &[f32]) -> Option<String> {
    let step = parts.len().div_ceil(LANGUAGE_SAMPLES).max(1);
    let samples: Vec<Vec<f32>> = parts.iter().step_by(step).map(|p| p.samples(recording)).collect();
    whisper.language(samples.iter().map(Vec::as_slice))
}

fn prompt(language: &str, names: &str) -> String {
    let example = EXAMPLES.iter().find(|(code, _)| *code == language).map_or("", |(_, text)| text);
    format!("{example} {}", names.trim()).trim().to_owned()
}

/// Removes sentences that the model repeats over and over.
fn without_repeats(words: Vec<Word>) -> Vec<Word> {
    let sentences = ametist_core::text::sentences(&words);
    let mut dropped: Vec<(u32, u32)> = Vec::new();
    let mut first = 0;
    for i in 1..=sentences.len() {
        if i < sentences.len() && sentences[i].text == sentences[first].text {
            continue;
        }
        if i - first >= REPEATS {
            dropped.push((sentences[first + 1].start, sentences[i - 1].end));
        }
        first = i;
    }
    words.into_iter().filter(|w| !dropped.iter().any(|(start, end)| w.start >= *start && w.end <= *end)).collect()
}

fn work(whisper: &mut Whisper, job: &Job) -> Result<(), Failure> {
    let recording = audio::decode(Path::new(&job.path))?;
    send(&Event::Audio { duration: audio::milliseconds(recording.len()) });
    let parts = speech::plan(&whisper.speech(&recording).ok_or(Failure::Engine)?);
    if parts.is_empty() {
        return Ok(());
    }
    let language = match &job.language {
        Some(code) => code.clone(),
        None => find_language(whisper, &parts, &recording).ok_or(Failure::Engine)?,
    };
    send(&Event::Language { code: language.clone() });
    let prompt = prompt(&language, &job.names);
    for part in parts {
        let mut words = whisper.transcribe(&part.samples(&recording), &language, &prompt).ok_or(Failure::Engine)?;
        for word in &mut words {
            word.start = part.source_time(word.start);
            word.end = part.source_time(word.end).max(word.start);
        }
        send(&Event::Words { words: without_repeats(words), position: part.end() });
    }
    Ok(())
}

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let model = PathBuf::from(arguments.next().expect("usage: engine <model> [--no-gpu]"));
    let gpu = !arguments.any(|a| a == "--no-gpu");
    let folder = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default();

    let Some((mut whisper, gpu)) = open(&folder, &model, gpu) else {
        send(&Event::Failed { reason: Failure::Model });
        return;
    };
    send(&Event::Ready { gpu });

    for line in io::stdin().lock().lines() {
        let Ok(job) = line.map_err(drop).and_then(|l| serde_json::from_str::<Job>(&l).map_err(drop)) else { break };
        match work(&mut whisper, &job) {
            Ok(()) => send(&Event::Done),
            Err(reason) => send(&Event::Failed { reason }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(text: &str, times: usize) -> Vec<Word> {
        let words = text.split(' ').collect::<Vec<_>>().repeat(times);
        let words = words.into_iter().zip((0..).step_by(100));
        words.map(|(w, start)| Word { start, end: start + 90, text: format!(" {w}") }).collect()
    }

    #[test]
    fn drops_only_endless_repetition() {
        let kept = |words: Vec<Word>| without_repeats(words).len();
        assert_eq!(kept(say("İzlediğiniz için teşekkürler.", 12)), 3);
        assert_eq!(kept(say("Hayır.", 3)), 3);
        assert_eq!(kept(say("Bir şey. Başka şey.", 5)), 20);
    }
}
