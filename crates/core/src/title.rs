//! Names for recordings. Files from messengers are called things like
//! "WhatsApp Ptt 2026-12-31 at 02.10.11"; people know them by day and hour.

use std::path::Path;

const MONTHS: [&str; 12] =
    ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];

pub fn title(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    messenger(&stem).unwrap_or(stem)
}

fn messenger(stem: &str) -> Option<String> {
    let kind = |word: &str| match word {
        "ptt" | "audio" | "aud" => Some("WhatsApp sesi"),
        "video" | "vid" => Some("WhatsApp videosu"),
        _ => None,
    };
    let lower = stem.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("whatsapp ") {
        // whatsapp ptt 2026-12-31 at 02.10.11
        let (word, rest) = rest.split_once(' ')?;
        let (date, time) = rest.split_once(" at ")?;
        let mut parts = time.split(['.', ' ']);
        let (hour, minute) = (number(parts.next()?, 23)?, number(parts.next()?, 59)?);
        return Some(format!("{}, {} {hour:02}.{minute:02}", kind(word)?, day(&date.replace('-', ""))?));
    }
    // ptt-20261231-wa0007
    let mut parts = lower.split('-');
    let (word, date, mark) = (parts.next()?, parts.next()?, parts.next()?);
    mark.starts_with("wa").then_some(())?;
    Some(format!("{}, {}", kind(word)?, day(date)?))
}

fn number(text: &str, most: usize) -> Option<usize> {
    text.parse().ok().filter(|n| *n <= most)
}

/// "20261231" to "31 Aralık".
fn day(date: &str) -> Option<String> {
    if date.len() != 8 || !date.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let month = MONTHS.get(number(&date[4..6], 12)?.checked_sub(1)?)?;
    Some(format!("{} {month}", number(&date[6..], 31)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_messages_by_day() {
        for (file, shown) in [
            ("WhatsApp Ptt 2026-12-31 at 02.10.11.ogg", "WhatsApp sesi, 31 Aralık 02.10"),
            ("WhatsApp Audio 2026-02-03 at 14.05.09 (1).mpeg", "WhatsApp sesi, 3 Şubat 14.05"),
            ("PTT-20260105-WA0007.opus", "WhatsApp sesi, 5 Ocak"),
            ("VID-20260501-WA0001.mp4", "WhatsApp videosu, 1 Mayıs"),
        ] {
            assert_eq!(title(Path::new(file)), shown);
        }
    }

    #[test]
    fn leaves_other_names_alone() {
        for name in ["GLS 01", "WhatsApp Ptt bir gün", "PTT-20261331-WA0007", "aud-1-2", "WhatsApp", "şğü-20260101-wa1"]
        {
            assert_eq!(title(Path::new(&format!("{name}.m4a"))), name);
        }
    }
}
