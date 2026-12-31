//! Gives the window's audio player access to the recordings, under
//! http://recording.localhost/<id>, or <id>/wav for formats it cannot play.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use ametist_core::audio;
use tauri::{
    AppHandle, Manager,
    http::{Request, Response, StatusCode, header},
};

use crate::library::Library;

pub const SCHEME: &str = "recording";
/// The player asks again for the next piece.
const PIECE: u64 = 2 * 1024 * 1024;

/// The last recording that the player could not open itself, as WAV.
#[derive(Default)]
pub struct Converted(Mutex<Option<(u64, Arc<Vec<u8>>)>>);

fn content_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    Some(match extension.as_str() {
        "ogg" | "opus" | "oga" => "audio/ogg",
        "m4a" | "m4b" | "mp4" | "m4v" | "mov" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "webm" => "audio/webm",
        _ => return None,
    })
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let length = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + length as usize);
    out.extend(b"RIFF");
    out.extend((36 + length).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // one channel
    out.extend(audio::RATE.to_le_bytes());
    out.extend((audio::RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(length.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    out
}

/// "bytes=100-" or "bytes=100-199" to the first and last byte to send.
fn range(header: Option<&str>, size: u64) -> Option<(u64, u64)> {
    let last = size.checked_sub(1)?;
    let Some(header) = header else { return Some((0, last)) };
    let (start, end) = header.strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = match (start.parse::<u64>(), end.parse::<u64>()) {
        (Ok(start), Ok(end)) => (start, end.min(last)),
        (Ok(start), Err(_)) => (start, last),
        // The last bytes of the file.
        (Err(_), Ok(count)) => (size.saturating_sub(count), last),
        _ => return None,
    };
    (start <= end).then_some((start, end.min(start + PIECE - 1)))
}

fn converted(app: &AppHandle, id: u64, path: &Path) -> Option<Arc<Vec<u8>>> {
    let state = app.state::<Converted>();
    let mut last = state.0.lock().unwrap();
    if let Some((known, data)) = &*last
        && *known == id
    {
        return Some(data.clone());
    }
    let data = Arc::new(wav(&audio::decode(path).ok()?));
    *last = Some((id, data.clone()));
    Some(data)
}

fn answer(app: &AppHandle, request: &Request<Vec<u8>>) -> Option<Response<Vec<u8>>> {
    let address = request.uri().path().trim_matches('/');
    let (id, plain) = address.split_once('/').map_or((address, false), |(id, kind)| (id, kind == "wav"));
    let id = id.parse().ok()?;
    let path = app.state::<Library>().get(id)?.path;
    let asked = request.headers().get(header::RANGE).and_then(|h| h.to_str().ok());
    let (kind, size, start, end, body) = if let Some(kind) = content_type(&path).filter(|_| !plain) {
        let mut file = File::open(&path).ok()?;
        let size = file.metadata().ok()?.len();
        let (start, end) = range(asked, size)?;
        let mut body = Vec::new();
        file.seek(SeekFrom::Start(start)).ok()?;
        file.take(end - start + 1).read_to_end(&mut body).ok()?;
        (kind, size, start, end, body)
    } else {
        let data = converted(app, id, &path)?;
        let (start, end) = range(asked, data.len() as u64)?;
        ("audio/wav", data.len() as u64, start, end, data[start as usize..=end as usize].to_vec())
    };
    let response = Response::builder().header(header::CONTENT_TYPE, kind).header(header::ACCEPT_RANGES, "bytes");
    let response = if asked.is_some() {
        response
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
    } else {
        response
    };
    response.body(body).ok()
}

pub fn serve(app: AppHandle, request: Request<Vec<u8>>, respond: impl FnOnce(Response<Vec<u8>>) + Send + 'static) {
    thread::spawn(move || {
        let missing = || Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()).expect("valid response");
        respond(answer(&app, &request).unwrap_or_else(missing));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges() {
        assert_eq!(range(None, 100), Some((0, 99)));
        assert_eq!(range(Some("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(range(Some("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(range(Some("bytes=-10"), 100), Some((90, 99)));
        assert_eq!(range(Some("bytes=5-"), 10 * PIECE), Some((5, 4 + PIECE)));
        for bad in ["bytes=100-", "bytes=x-y", "pages=1-2", "bytes=9-3"] {
            assert_eq!(range(Some(bad), 100), None, "{bad}");
        }
        assert_eq!(range(None, 0), None);
    }

    #[test]
    fn writes_a_valid_wav() {
        let bytes = wav(&[0.0, 1.0, -1.0]);
        assert_eq!(bytes.len(), 50);
        assert_eq!(&bytes[40..44], 6u32.to_le_bytes());
        assert_eq!(&bytes[46..48], 32767i16.to_le_bytes());
    }
}
