//! Splits a recording into parts for the speech engine.
//!
//! The engine looks at half a minute at a time. Left alone, it cuts wherever the
//! half minute ends and invents text for silent stretches. We cut at pauses
//! instead and leave the silence out, and remember where everything came from.

use crate::audio::RATE;

/// A stretch of speech, in samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

const SECOND: usize = RATE as usize;
/// Slightly below the engine's window of 30 seconds.
const LONGEST: usize = 28 * SECOND;
/// Pauses are shortened to this; it still sounds like the end of a sentence.
const PAUSE: usize = SECOND / 2;

/// Audio for one run of the engine: stretches of speech with short pauses between them.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    spans: Vec<Span>,
}

fn pause(before: Span, after: Span) -> usize {
    after.start.saturating_sub(before.end).min(PAUSE)
}

fn length(spans: &[Span]) -> usize {
    let speech: usize = spans.iter().map(|s| s.end - s.start).sum();
    speech + spans.windows(2).map(|w| pause(w[0], w[1])).sum::<usize>()
}

impl Part {
    pub fn samples(&self, recording: &[f32]) -> Vec<f32> {
        let mut samples = Vec::with_capacity(length(&self.spans));
        for (i, span) in self.spans.iter().enumerate() {
            if i > 0 {
                samples.resize(samples.len() + pause(self.spans[i - 1], *span), 0.0);
            }
            samples.extend_from_slice(&recording[span.start..span.end]);
        }
        samples
    }

    /// Where a moment of this part is in the recording, both in milliseconds.
    pub fn source_time(&self, ms: u32) -> u32 {
        let mut left = ms as usize * SECOND / 1000;
        let mut place = self.spans[0].start;
        for (i, span) in self.spans.iter().enumerate() {
            if i > 0 {
                let pause = pause(self.spans[i - 1], *span);
                if left < pause {
                    break;
                }
                left -= pause;
            }
            let speech = span.end - span.start;
            if left <= speech {
                place = span.start + left;
                break;
            }
            left -= speech;
            place = span.end;
        }
        crate::audio::milliseconds(place)
    }

    pub fn end(&self) -> u32 {
        crate::audio::milliseconds(self.spans.last().map_or(0, |s| s.end))
    }
}

/// Fills each part as far as it goes, then cuts at the longest pause near its end.
pub fn plan(speech: &[Span]) -> Vec<Part> {
    let mut rest: Vec<Span> = speech.iter().flat_map(|s| split(*s)).collect();
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let mut fits = 1;
        while fits < rest.len() && length(&rest[..=fits]) <= LONGEST {
            fits += 1;
        }
        let cut = if fits == rest.len() {
            fits
        } else {
            (1..=fits)
                .filter(|&n| n == fits || length(&rest[..n]) >= LONGEST * 6 / 10)
                .max_by_key(|&n| (rest[n].start - rest[n - 1].end, n))
                .unwrap_or(fits)
        };
        let remaining = rest.split_off(cut);
        parts.push(Part { spans: rest });
        rest = remaining;
    }
    parts
}

fn split(span: Span) -> impl Iterator<Item = Span> {
    (span.start..span.end).step_by(LONGEST).map(move |start| Span { start, end: (start + LONGEST).min(span.end) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(start: f64, end: f64) -> Span {
        Span { start: (start * SECOND as f64) as usize, end: (end * SECOND as f64) as usize }
    }

    #[test]
    fn short_recordings_stay_whole() {
        let parts = plan(&[seconds(1.0, 4.0), seconds(10.0, 12.0)]);
        assert_eq!(parts.len(), 1);
        assert_eq!(length(&parts[0].spans), 5 * SECOND + PAUSE);
        assert!(plan(&[]).is_empty());
    }

    #[test]
    fn cuts_at_the_longest_late_pause() {
        let parts = plan(&[
            seconds(0.0, 5.0),
            seconds(9.0, 18.0), // The pause before this is long, but far too early to cut.
            seconds(20.0, 25.0),
            seconds(25.2, 30.0),
            seconds(30.1, 40.0),
        ]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].spans.last(), Some(&seconds(20.0, 25.0)));
        assert_eq!(parts[1].spans[0], seconds(25.2, 30.0));
    }

    #[test]
    fn never_exceeds_the_window() {
        let parts = plan(&[seconds(0.0, 100.0), seconds(101.0, 129.0), seconds(129.5, 130.0)]);
        assert!(parts.iter().all(|p| length(&p.spans) <= LONGEST));
        let total: usize = parts.iter().flat_map(|p| &p.spans).map(|s| s.end - s.start).sum();
        assert_eq!(total, seconds(0.0, 128.5).end);
    }

    #[test]
    fn finds_the_way_back_to_the_recording() {
        let part = Part { spans: vec![seconds(2.0, 4.0), seconds(10.0, 12.0)] };
        assert_eq!(part.source_time(0), 2_000);
        assert_eq!(part.source_time(1_500), 3_500);
        assert_eq!(part.source_time(2_200), 4_000); // inside the shortened pause
        assert_eq!(part.source_time(2_500), 10_000);
        assert_eq!(part.source_time(3_500), 11_000);
        assert_eq!(part.source_time(60_000), 12_000);
        let recording: Vec<f32> = (0..13 * SECOND).map(|i| i as f32).collect();
        let samples = part.samples(&recording);
        assert_eq!(samples.len(), 4 * SECOND + PAUSE);
        assert_eq!(samples[2 * SECOND + PAUSE], (10 * SECOND) as f32);
    }
}
