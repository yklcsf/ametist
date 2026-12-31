//! Turns any recording into what the speech engine reads: 16 kHz, one channel.
//!
//! Windows opens most formats itself. It does not know Ogg, which WhatsApp and
//! Telegram use for voice messages, so a second set of decoders comes with us.

mod bundled;
mod resample;
mod system;

use std::path::Path;

use resample::Resampler;

/// Samples per second of decoded audio.
pub const RATE: u32 = 16_000;
/// Quiet recordings are raised to this level, but by no more than `MAX_GAIN`.
const PEAK: f32 = 0.9;
const MAX_GAIN: f32 = 12.0;

/// Files the open dialog shows and folders are searched for.
pub const EXTENSIONS: [&str; 23] = [
    "ogg", "opus", "oga", "m4a", "mp3", "wav", "aac", "flac", "wma", "amr", "m4b", "mp4", "mov", "mkv", "webm", "m4v",
    "avi", "wmv", "3gp", "ts", "mts", "mpeg", "mpga",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioError {
    Missing,
    Unsupported,
    /// The file opens but has no sound in it.
    Silent,
}

/// Collects decoded audio in whatever shape the decoder delivers it.
#[derive(Default)]
struct Sink {
    samples: Vec<f32>,
    resampler: Option<(u32, Resampler)>,
}

impl Sink {
    fn push(&mut self, interleaved: &[f32], channels: usize, rate: u32) {
        if channels == 0 || rate == 0 {
            return;
        }
        // The rate can change in the middle of a stream.
        if self.resampler.as_ref().is_none_or(|(current, _)| *current != rate) {
            self.finish();
            self.resampler = Some((rate, Resampler::new(rate, RATE)));
        }
        let (_, resampler) = self.resampler.as_mut().expect("set above");
        let scale = 1.0 / channels as f32;
        resampler.push(interleaved.chunks_exact(channels).map(|f| f.iter().sum::<f32>() * scale), &mut self.samples);
    }

    fn finish(&mut self) {
        if let Some((_, mut resampler)) = self.resampler.take() {
            resampler.finish(&mut self.samples);
        }
    }
}

pub fn decode(path: &Path) -> Result<Vec<f32>, AudioError> {
    if !path.is_file() {
        return Err(AudioError::Missing);
    }
    let decoders =
        if prefers_bundled(path) { [bundled::decode, system::decode] } else { [system::decode, bundled::decode] };
    let mut outcome = AudioError::Unsupported;
    for decoder in decoders {
        let mut sink = Sink::default();
        match decoder(path, &mut sink) {
            Ok(()) => {
                sink.finish();
                if sink.samples.is_empty() {
                    outcome = AudioError::Silent;
                    continue;
                }
                raise(&mut sink.samples);
                return Ok(sink.samples);
            }
            Err(AudioError::Silent) => outcome = AudioError::Silent,
            Err(_) => {}
        }
    }
    Err(outcome)
}

pub fn milliseconds(samples: usize) -> u32 {
    (samples as u64 * 1000 / u64::from(RATE)) as u32
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_recording(path: &Path) -> bool {
    EXTENSIONS.contains(&extension(path).as_str())
}

fn prefers_bundled(path: &Path) -> bool {
    matches!(extension(path).as_str(), "ogg" | "opus" | "oga" | "webm" | "flac")
}

fn raise(samples: &mut [f32]) {
    let peak = samples.iter().fold(0f32, |peak, s| peak.max(s.abs()));
    if peak > 0.0 && peak < PEAK {
        let gain = (PEAK / peak).min(MAX_GAIN);
        samples.iter_mut().for_each(|s| *s *= gain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_recordings_by_extension() {
        for name in ["PTT-20261230-WA0007.opus", "WhatsApp Ptt.OGG", "ders.m4a", "toplantı.MKV"] {
            assert!(is_recording(Path::new(name)), "{name}");
        }
        for name in ["not.txt", "ogg", "resim.jpg"] {
            assert!(!is_recording(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn mixes_channels_and_changes_rate() {
        let mut sink = Sink::default();
        let stereo: Vec<f32> = (0..48_000).flat_map(|_| [0.8, 0.2]).collect();
        sink.push(&stereo, 2, 48_000);
        sink.push(&vec![0.5; 8_000], 1, 8_000);
        sink.finish();
        assert!((sink.samples.len() as i64 - 32_000).abs() <= 2, "{}", sink.samples.len());
        assert!((sink.samples[8_000] - 0.5).abs() < 0.01);
        assert!((sink.samples[24_000] - 0.5).abs() < 0.01);
    }

    #[test]
    fn raises_quiet_audio_within_limits() {
        let mut quiet = [0.1, -0.3];
        raise(&mut quiet);
        assert!((quiet[1] + 0.9).abs() < 1e-6);
        let mut whisper = [0.001];
        raise(&mut whisper);
        assert!((whisper[0] - 0.012).abs() < 1e-6);
        let mut silence = [0.0];
        raise(&mut silence);
        assert_eq!(silence, [0.0]);
    }

    #[test]
    fn reports_files_that_cannot_be_read() {
        assert_eq!(decode(Path::new("yok.ogg")), Err(AudioError::Missing));
        assert_eq!(decode(Path::new("Cargo.toml")), Err(AudioError::Unsupported));
    }
}
