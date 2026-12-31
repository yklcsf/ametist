//! From words with times to something people can read, save and share.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

/// Times are milliseconds from the start of the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub start: u32,
    pub end: u32,
    /// Includes the space before it, where the language uses spaces.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sentence {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Text,
    TimedText,
    Subtitles,
}

/// A pause that ends a sentence even without a full stop.
const SENTENCE_PAUSE: u32 = 1_500;
/// Beyond this length a comma is enough, beyond the second any word is.
const LONG_SENTENCE: usize = 260;
const LONGEST_SENTENCE: usize = 420;
const PARAGRAPH_PAUSE: u32 = 2_500;
const LONG_PARAGRAPH: usize = 560;
const SUBTITLE_LINE: usize = 42;
const SUBTITLE_TIME: u32 = 6_000;
const SUBTITLE_PAUSE: u32 = 700;
/// Full stops after these do not end a sentence.
const ABBREVIATIONS: [&str; 16] = [
    "dr.", "prof.", "doç.", "av.", "sn.", "vb.", "vs.", "örn.", "bkz.", "yy.", "mr.", "mrs.", "ms.", "st.", "no.",
    "cad.",
];

fn letters(text: &str) -> usize {
    text.chars().count()
}

fn join(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_owned()
}

fn ends_sentence(word: &Word, next: &Word) -> bool {
    let text = word.text.trim().trim_end_matches(['"', '\'', '”', '’', ')', '»']);
    match text.chars().last() {
        Some('?' | '!' | '…' | '。' | '？' | '！' | '؟' | '۔') => true,
        Some('.') => {
            let ordinal = text[..text.len() - 1].chars().all(|c| c.is_ascii_digit());
            let continues = next.text.trim().chars().next().is_some_and(char::is_lowercase);
            !(ordinal || continues || ABBREVIATIONS.contains(&text.to_lowercase().as_str()))
        }
        _ => false,
    }
}

pub fn sentences(words: &[Word]) -> Vec<Sentence> {
    let mut sentences = Vec::new();
    let (mut first, mut length) = (0, 0);
    for (i, word) in words.iter().enumerate() {
        length += letters(&word.text);
        let end = words.get(i + 1).is_none_or(|next| {
            next.start.saturating_sub(word.end) >= SENTENCE_PAUSE
                || ends_sentence(word, next)
                || (length >= LONG_SENTENCE && word.text.ends_with([',', ';', ':']))
                || length >= LONGEST_SENTENCE
        });
        if end {
            let text = join(&words[first..=i]);
            if !text.is_empty() {
                sentences.push(Sentence { start: words[first].start, end: word.end, text });
            }
            (first, length) = (i + 1, 0);
        }
    }
    sentences
}

pub fn paragraphs(words: &[Word]) -> Vec<Vec<Sentence>> {
    let mut paragraphs: Vec<Vec<Sentence>> = Vec::new();
    let mut length = 0;
    for sentence in sentences(words) {
        let joins = paragraphs
            .last()
            .and_then(|p| p.last())
            .is_some_and(|last| sentence.start.saturating_sub(last.end) < PARAGRAPH_PAUSE && length < LONG_PARAGRAPH);
        if !joins {
            paragraphs.push(Vec::new());
            length = 0;
        }
        length += letters(&sentence.text);
        paragraphs.last_mut().expect("pushed above").push(sentence);
    }
    paragraphs
}

fn clock(ms: u32) -> (u32, u32, u32) {
    let seconds = ms / 1000;
    (seconds / 3600, seconds / 60 % 60, seconds % 60)
}

fn stamp(ms: u32) -> String {
    let (h, m, s) = clock(ms);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn write(words: &[Word], format: Format) -> String {
    match format {
        Format::Text => text(words, false),
        Format::TimedText => text(words, true),
        Format::Subtitles => subtitles(words),
    }
}

fn text(words: &[Word], timed: bool) -> String {
    let mut out = String::new();
    for paragraph in paragraphs(words) {
        if !out.is_empty() {
            out.push_str("\r\n\r\n");
        }
        if timed {
            let _ = write!(out, "[{}] ", stamp(paragraph[0].start));
        }
        let sentences: Vec<&str> = paragraph.iter().map(|s| s.text.as_str()).collect();
        out.push_str(&sentences.join(" "));
    }
    out.push_str("\r\n");
    out
}

/// Two short lines at a time, changing where a speaker would breathe.
fn subtitles(words: &[Word]) -> String {
    // Some players take a file without this mark for an old Windows encoding.
    let mut out = String::from("\u{feff}");
    let mut number = 0;
    let mut first = 0;
    for i in 0..words.len() {
        let last = words.get(i + 1).is_none_or(|next| {
            let cue = &words[first..=i];
            let long = letters(&join(cue)) + letters(&next.text) > 2 * SUBTITLE_LINE;
            let comma = words[i].text.ends_with(',') && letters(&join(cue)) > SUBTITLE_LINE;
            long || comma
                || next.end.saturating_sub(words[first].start) > SUBTITLE_TIME
                || next.start.saturating_sub(words[i].end) >= SUBTITLE_PAUSE
                || ends_sentence(&words[i], next)
        });
        if last {
            let cue = &words[first..=i];
            number += 1;
            let time = |ms: u32| {
                let (h, m, s) = clock(ms);
                format!("{h:02}:{m:02}:{s:02},{:03}", ms % 1000)
            };
            let _ = write!(
                out,
                "{number}\r\n{} --> {}\r\n{}\r\n\r\n",
                time(cue[0].start),
                time(words[i].end.max(cue[0].start + 1)),
                two_lines(&join(cue))
            );
            first = i + 1;
        }
    }
    out
}

fn two_lines(text: &str) -> String {
    let total = letters(text);
    if total <= SUBTITLE_LINE {
        return text.to_owned();
    }
    let middle = text
        .char_indices()
        .enumerate()
        .filter(|(_, (_, c))| *c == ' ')
        .min_by_key(|(n, _)| (2 * n).abs_diff(total))
        .map(|(_, (at, _))| at);
    match middle {
        Some(at) => format!("{}\r\n{}", &text[..at], &text[at + 1..]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word every 400 ms; "|" is a pause of three seconds.
    fn speak(text: &str) -> Vec<Word> {
        let mut time = 0;
        let mut words = Vec::new();
        for word in text.split(' ') {
            if word == "|" {
                time += 3_000;
                continue;
            }
            words.push(Word { start: time, end: time + 350, text: format!(" {word}") });
            time += 400;
        }
        words
    }

    fn texts(words: &[Word]) -> Vec<String> {
        sentences(words).into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn finds_sentences() {
        let words = speak("Dr. Kaya 3. sınıfa girdi. Ne dedi? “Olmaz.” dedi | peki sonra");
        assert_eq!(texts(&words), ["Dr. Kaya 3. sınıfa girdi.", "Ne dedi?", "“Olmaz.” dedi", "peki sonra"]);
        assert_eq!(sentences(&words)[1].start, 5 * 400);
        assert!(sentences(&[]).is_empty());
    }

    #[test]
    fn breaks_up_speech_without_full_stops() {
        let words = speak(&vec!["kelime"; 400].join(" "));
        assert!(sentences(&words).iter().all(|s| letters(&s.text) <= LONGEST_SENTENCE + 10));
    }

    #[test]
    fn pauses_and_length_make_paragraphs() {
        let words = speak("Bir. İki. | Üç.");
        let shape: Vec<usize> = paragraphs(&words).iter().map(Vec::len).collect();
        assert_eq!(shape, [2, 1]);
        assert_eq!(write(&words, Format::Text), "Bir. İki.\r\n\r\nÜç.\r\n");
        assert_eq!(write(&words, Format::TimedText), "[0:00] Bir. İki.\r\n\r\n[0:03] Üç.\r\n");
        let long = speak(&vec!["Bu cümle kısa."; 100].join(" "));
        assert!(paragraphs(&long).len() > 1);
    }

    #[test]
    fn subtitles_fit_the_screen() {
        let words = speak(
            "Bugün yazı sistemlerinin tarihinden söz edeceğiz ve bunların en az üç yerde birbirinden bağımsız \
             olarak ortaya çıktığını göreceğiz. Peki neden?",
        );
        let srt = write(&words, Format::Subtitles);
        assert!(srt.starts_with("\u{feff}1\r\n00:00:00,000 --> "));
        for cue in srt.trim_start_matches('\u{feff}').split("\r\n\r\n").filter(|c| !c.is_empty()) {
            let lines: Vec<&str> = cue.split("\r\n").skip(2).collect();
            assert!(lines.len() <= 2, "{cue}");
            assert!(lines.iter().all(|l| letters(l) <= SUBTITLE_LINE + 8), "{cue}");
        }
        assert!(srt.trim_end().ends_with("Peki neden?"));
    }

    #[test]
    fn stamps_show_hours_only_when_needed() {
        assert_eq!(stamp(65_000), "1:05");
        assert_eq!(stamp(3_725_500), "1:02:05");
    }
}
