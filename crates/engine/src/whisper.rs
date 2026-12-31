//! Safe wrapper around the shim. There is one model per process.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_longlong, c_void},
    os::windows::ffi::OsStrExt,
    path::Path,
};

use ametist_core::{audio::RATE, speech::Span, text::Word};

unsafe extern "C" {
    fn shim_load(library: *const u16, threads: c_int) -> bool;
    fn shim_open(model: *const c_char, vad: *const c_char, gpu: bool) -> bool;
    fn shim_speech(
        samples: *const f32,
        count: c_int,
        found: extern "C" fn(*mut c_void, f32, f32),
        user: *mut c_void,
    ) -> bool;
    fn shim_language_count() -> c_int;
    fn shim_language_code(id: c_int) -> *const c_char;
    fn shim_language(samples: *const f32, count: c_int, scores: *mut f32) -> bool;
    fn shim_transcribe(
        samples: *const f32,
        count: c_int,
        language: *const c_char,
        prompt: *const c_char,
        token: extern "C" fn(*mut c_void, *const c_char, c_longlong, c_longlong),
        user: *mut c_void,
    ) -> bool;
}

/// Languages written without spaces: every piece of text counts as a word.
const WITHOUT_SPACES: [&str; 7] = ["zh", "ja", "yue", "th", "lo", "my", "km"];

pub struct Whisper;

#[derive(Default)]
struct Pieces {
    /// Bytes, because a letter such as "ş" can be split between two pieces.
    words: Vec<(u32, u32, Vec<u8>)>,
    split_everywhere: bool,
}

fn text(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("NULs were removed")
}

impl Whisper {
    pub fn open(libraries: &Path, model: &Path, vad: &Path, gpu: bool) -> Option<Self> {
        let library: Vec<u16> = libraries.join("whisper.dll").as_os_str().encode_wide().chain([0]).collect();
        // The other half of the processor stays free for whatever else is going on.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 8);
        let (model, vad) = (text(model.to_str()?), text(vad.to_str()?));
        // SAFETY: all strings are NUL-terminated and outlive the calls.
        let opened =
            unsafe { shim_load(library.as_ptr(), threads as c_int) && shim_open(model.as_ptr(), vad.as_ptr(), gpu) };
        opened.then_some(Self)
    }

    pub fn speech(&mut self, samples: &[f32]) -> Option<Vec<Span>> {
        extern "C" fn found(user: *mut c_void, start: f32, end: f32) {
            // SAFETY: `user` is the vector below, which outlives the call.
            unsafe { &mut *user.cast::<Vec<(f32, f32)>>() }.push((start, end));
        }
        let mut times: Vec<(f32, f32)> = Vec::new();
        // SAFETY: the callback only runs during the call.
        unsafe { shim_speech(samples.as_ptr(), samples.len() as c_int, found, (&raw mut times).cast()) }.then(|| {
            let sample = |t: f32| ((f64::from(t) * f64::from(RATE) / 100.0) as usize).min(samples.len());
            let mut spans: Vec<Span> = Vec::new();
            for (start, end) in times {
                // Padding can make neighbours overlap.
                let start = sample(start).max(spans.last().map_or(0, |s| s.end));
                if sample(end) > start {
                    spans.push(Span { start, end: sample(end) });
                }
            }
            spans
        })
    }

    /// The most likely language over all given stretches of speech.
    pub fn language<'a>(&mut self, stretches: impl Iterator<Item = &'a [f32]>) -> Option<String> {
        // SAFETY: `scores` has room for every language.
        unsafe {
            let mut scores = vec![0f32; shim_language_count() as usize];
            for samples in stretches {
                if !shim_language(samples.as_ptr(), samples.len() as c_int, scores.as_mut_ptr()) {
                    return None;
                }
            }
            let best = (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b]))?;
            Some(CStr::from_ptr(shim_language_code(best as c_int)).to_string_lossy().into_owned())
        }
    }

    /// Words with their times within `samples`.
    pub fn transcribe(&mut self, samples: &[f32], language: &str, prompt: &str) -> Option<Vec<Word>> {
        extern "C" fn token(user: *mut c_void, piece: *const c_char, start: c_longlong, end: c_longlong) {
            // SAFETY: `user` is the struct below; the library's string is valid during the callback.
            let (pieces, piece) = unsafe { (&mut *user.cast::<Pieces>(), CStr::from_ptr(piece).to_bytes()) };
            pieces.add(piece, (start.max(0) * 10) as u32, (end.max(0) * 10) as u32);
        }
        let mut pieces = Pieces { split_everywhere: WITHOUT_SPACES.contains(&language), ..Default::default() };
        let (language, prompt) = (text(language), text(prompt));
        // SAFETY: strings are NUL-terminated and outlive the call, the callback only runs during it.
        unsafe {
            shim_transcribe(
                samples.as_ptr(),
                samples.len() as c_int,
                language.as_ptr(),
                prompt.as_ptr(),
                token,
                (&raw mut pieces).cast(),
            )
        }
        .then(|| pieces.finish())
    }
}

impl Pieces {
    fn add(&mut self, piece: &[u8], start: u32, end: u32) {
        let complete = self.words.last().is_none_or(|(_, _, w)| std::str::from_utf8(w).is_ok());
        let new = piece.starts_with(b" ") || (self.split_everywhere && complete);
        match self.words.last_mut() {
            Some((_, word_end, word)) if !new => {
                *word_end = end.max(*word_end);
                word.extend_from_slice(piece);
            }
            _ => self.words.push((start, end.max(start), piece.to_vec())),
        }
    }

    fn finish(self) -> Vec<Word> {
        let words = self.words.into_iter();
        words
            .map(|(start, end, bytes)| Word { start, end, text: String::from_utf8_lossy(&bytes).into_owned() })
            .filter(|w| !w.text.trim().is_empty())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_pieces_into_words() {
        let mut pieces = Pieces::default();
        // "ş" arrives in two halves.
        for (piece, time) in
            [(&b" i"[..], 0), (b"\xc5", 100), (b"\x9f", 150), (b".", 200), (b" ", 210), (b" tamam", 300)]
        {
            pieces.add(piece, time, time + 50);
        }
        let words = pieces.finish();
        assert_eq!(words[0], Word { start: 0, end: 250, text: " iş.".into() });
        assert_eq!(words[1].text, " tamam");
        assert_eq!(words.len(), 2);
    }

    #[test]
    fn splits_languages_without_spaces() {
        let mut pieces = Pieces { split_everywhere: true, ..Default::default() };
        for piece in ["你".as_bytes(), &"好".as_bytes()[..2], &"好".as_bytes()[2..], "吗".as_bytes()] {
            pieces.add(piece, 0, 10);
        }
        let words: Vec<String> = pieces.finish().into_iter().map(|w| w.text).collect();
        assert_eq!(words, ["你", "好", "吗"]);
    }
}
