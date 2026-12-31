//! Streaming sample rate conversion with a windowed sinc filter.

use std::f64::consts::PI;

/// Zero crossings of the filter on each side; more is sharper and slower.
const CROSSINGS: f64 = 16.0;
/// Share of the target's bandwidth that is kept, so that the filter's slope
/// does not fold back into the audible range.
const PASSBAND: f64 = 0.94;

pub struct Resampler {
    /// The rates divided by their greatest common divisor.
    from: usize,
    to: usize,
    /// One filter for each position an output sample can have between two input samples.
    phases: Vec<Vec<f32>>,
    /// Input that is still needed, starting `half` samples before `next`.
    input: Vec<f32>,
    half: usize,
    /// Position of the next output sample, in steps of 1/`to` input samples from `input[half]`.
    position: usize,
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let divisor = gcd(from as usize, to as usize);
        let (from, to) = (from as usize / divisor, to as usize / divisor);
        let phases;
        let half;
        if from == to {
            half = 0;
            phases = vec![vec![1.0]];
        } else {
            let cutoff = PASSBAND * (to as f64 / from as f64).min(1.0);
            half = (CROSSINGS / cutoff).ceil() as usize;
            phases = (0..to).map(|phase| filter(half, phase as f64 / to as f64, cutoff)).collect();
        }
        // Silence before the start, so that the first sample has a left side.
        Self { from, to, phases, input: vec![0.0; half], half, position: 0 }
    }

    pub fn push(&mut self, samples: impl Iterator<Item = f32>, output: &mut Vec<f32>) {
        self.input.extend(samples);
        self.run(output);
    }

    pub fn finish(&mut self, output: &mut Vec<f32>) {
        self.input.extend(std::iter::repeat_n(0.0, self.half));
        self.run(output);
    }

    fn run(&mut self, output: &mut Vec<f32>) {
        let taps = 2 * self.half + 1;
        loop {
            let start = self.position / self.to;
            let Some(window) = self.input.get(start..start + taps) else { break };
            let filter = &self.phases[self.position % self.to];
            output.push(dot(window, filter));
            self.position += self.from;
        }
        let used = (self.position / self.to).min(self.input.len());
        self.input.drain(..used);
        self.position -= used * self.to;
    }
}

/// Adds up in lanes, which the compiler turns into vector instructions.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0f32; 16];
    let (a, a_rest) = a.as_chunks::<16>();
    let (b, b_rest) = b.as_chunks::<16>();
    for (a, b) in a.iter().zip(b) {
        for i in 0..16 {
            lanes[i] += a[i] * b[i];
        }
    }
    lanes.iter().sum::<f32>() + a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum::<f32>()
}

fn filter(half: usize, offset: f64, cutoff: f64) -> Vec<f32> {
    let taps: Vec<f64> = (0..=2 * half)
        .map(|i| {
            let x = i as f64 - half as f64 - offset;
            let sinc = if x == 0.0 { cutoff } else { (PI * cutoff * x).sin() / (PI * x) };
            let window = (PI * x / (2.0 * (half as f64 + 1.0))).cos().powi(2);
            sinc * window
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    taps.iter().map(|t| (t / sum) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, frequency: f64) -> Vec<f32> {
        (0..rate).map(|i| (2.0 * PI * frequency * f64::from(i) / f64::from(rate)).sin() as f32).collect()
    }

    fn convert(input: &[f32], from: u32, block: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(from, 16_000);
        let mut output = Vec::new();
        for part in input.chunks(block) {
            resampler.push(part.iter().copied(), &mut output);
        }
        resampler.finish(&mut output);
        output
    }

    #[test]
    fn keeps_speech_and_removes_what_does_not_fit() {
        for rate in [8_000, 16_000, 22_050, 24_000, 44_100, 48_000] {
            let output = convert(&tone(rate, 1_000.0), rate, 4_096);
            assert!((output.len() as i64 - 16_000).abs() <= 1, "{rate}: {}", output.len());
            let expected = tone(16_000, 1_000.0);
            let worst = (1_000..15_000).map(|i| (output[i] - expected[i]).abs()).fold(0f32, f32::max);
            assert!(worst < 0.01, "{rate}: {worst}");
        }
        // 11 kHz would come back as a false 5 kHz tone.
        let output = convert(&tone(48_000, 11_000.0), 48_000, 4_096);
        assert!(output[1_000..15_000].iter().all(|s| s.abs() < 0.01));
    }

    #[test]
    fn block_size_makes_no_difference() {
        let input = tone(44_100, 440.0);
        assert_eq!(convert(&input, 44_100, 1), convert(&input, 44_100, 10_000));
    }
}
