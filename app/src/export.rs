//! Text files.

use std::{
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::Path,
};

use ametist_core::text::{self, Format, Word};

pub fn extension(format: Format) -> &'static str {
    if format == Format::Subtitles { "srt" } else { "txt" }
}

/// Writes the text next to the recording, never over a file that is already there.
pub fn save_beside(recording: &Path, words: &[Word]) {
    let content = text::write(words, Format::Text);
    let stem = recording.file_stem().unwrap_or_default().to_string_lossy();
    for number in 1..100 {
        let name = if number == 1 { format!("{stem}.txt") } else { format!("{stem} ({number}).txt") };
        match OpenOptions::new().write(true).create_new(true).open(recording.with_file_name(name)) {
            Ok(mut file) => {
                let _ = file.write_all(content.as_bytes());
                return;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            // A folder that cannot be written to; the text is still in the window.
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn never_replaces_a_file() {
        let folder = std::env::temp_dir().join(format!("ametist-test-export-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("ders.txt"), "elle yazılmış not").unwrap();
        let words = [Word { start: 0, end: 1, text: " Merhaba.".into() }];
        save_beside(&folder.join("ders.m4a"), &words);
        save_beside(&folder.join("ders.mp4"), &words);
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(read("ders.txt"), "elle yazılmış not");
        assert_eq!(read("ders (2).txt"), "Merhaba.\r\n");
        assert_eq!(read("ders (3).txt"), "Merhaba.\r\n");
        fs::remove_dir_all(folder).unwrap();
    }
}
