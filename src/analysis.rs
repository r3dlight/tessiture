//! Offline analysis of a monophonic take: pitch tracking (YIN), then segmentation into notes.
//! Nothing here depends on the plugin; this module is tested on its own.

use realfft::RealFftPlanner;
use std::sync::Arc;

/// Lowest and highest fundamentals looked for (Hz): roughly C1 to C6.
const F_MIN: f32 = 65.0;
const F_MAX: f32 = 1100.0;
/// Analysis hop and length of the integration window, in seconds.
const HOP_SECONDS: f32 = 0.005;
const WINDOW_SECONDS: f32 = 0.025;
/// YIN thresholds on the cumulative mean normalised difference.
const YIN_THRESHOLD: f32 = 0.12;
const YIN_VOICED_MAX: f32 = 0.30;
/// Level below which a frame counts as silence.
const ABSOLUTE_GATE: f32 = 1.0e-3;
const RELATIVE_GATE: f32 = 0.02;

/// Segmentation into notes.
const SPLIT_SEMITONES: f32 = 0.75;
const SPLIT_SECONDS: f32 = 0.040;
const MIN_NOTE_SECONDS: f32 = 0.060;
const MAX_GAP_SECONDS: f32 = 0.020;
/// A held note is split where the level drops below this fraction of what surrounds it (a note
/// repeated at the same pitch).
const DIP_RATIO: f32 = 0.5;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// First frame of the note.
    pub start: usize,
    /// Frame after the last one (exclusive).
    pub end: usize,
    /// Central pitch, as a fractional MIDI note number.
    pub pitch: f32,
    /// Mean RMS level.
    pub level: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub sample_rate: f32,
    /// Number of samples between two frames.
    pub hop: usize,
    pub n_samples: usize,
    /// Transport position (in samples) at the start of the take.
    pub start_pos: i64,
    /// Pitch of each frame as a fractional MIDI note, `NAN` if the frame is unvoiced.
    pub pitch: Vec<f32>,
    /// RMS level of each frame.
    pub rms: Vec<f32>,
    pub peak_rms: f32,
    /// Level below which a frame counts as silence in this take.
    pub gate: f32,
    pub notes: Vec<Note>,
    /// The take itself, so that its notes can be transposed: its only channel, or the mono mix of
    /// its two channels. Shared between versions of the analysis that only differ in their
    /// segmentation.
    pub samples: Arc<Vec<f32>>,
    /// The left and right channels of a stereo take; `None` if the take is mono.
    pub stereo: Option<Arc<[Vec<f32>; 2]>>,
}

impl Analysis {
    pub fn duration(&self) -> f32 {
        self.n_samples as f32 / self.sample_rate
    }

    /// The same take with another segmentation into notes.
    pub fn with_notes(&self, notes: Vec<Note>) -> Analysis {
        Analysis { notes, ..self.clone() }
    }

    /// The channels of the take, as they are played back: one for a mono take, two for a stereo one.
    pub fn channels(&self) -> Vec<&[f32]> {
        match &self.stereo {
            Some(sides) => sides.iter().map(Vec::as_slice).collect(),
            None => vec![self.samples.as_slice()],
        }
    }

    /// Mono mix of two channels: what the analysis listens to in a stereo take.
    pub fn mono_mix(left: &[f32], right: &[f32]) -> Vec<f32> {
        left.iter().zip(right).map(|(l, r)| (l + r) * 0.5).collect()
    }

    /// True if the frame holds a sound without a pitch (a consonant, a breath) rather than a note or
    /// silence.
    pub fn is_noise(&self, frame: usize) -> bool {
        match (self.pitch.get(frame), self.rms.get(frame)) {
            (Some(pitch), Some(&level)) => pitch.is_nan() && level >= self.gate,
            _ => false,
        }
    }

    /// The note that would cover frames `start..end`, or `None` if none of them has a pitch.
    pub fn note_over(&self, start: usize, end: usize) -> Option<Note> {
        if start >= end || end > self.pitch.len() {
            return None;
        }
        note_from(&self.pitch, &self.rms, start, end)
    }

    /// What a project keeps of the analysis; see [`Reading`].
    pub fn reading(&self) -> Reading {
        Reading {
            hop: self.hop,
            pitch: self.pitch.clone(),
            rms: self.rms.clone(),
            gate: self.gate,
            notes: self.notes.clone(),
        }
    }

    /// True if the other analysis is about the same take (only the notes may differ).
    pub fn same_take(&self, other: &Analysis) -> bool {
        Arc::ptr_eq(&self.samples, &other.samples)
    }

    pub fn frame_time(&self, frame: usize) -> f32 {
        (frame * self.hop) as f32 / self.sample_rate
    }

    /// Range (min, max) of the detected pitches, if the take has voiced frames.
    pub fn pitch_range(&self) -> Option<(f32, f32)> {
        let mut range: Option<(f32, f32)> = None;
        for &p in self.pitch.iter().filter(|p| !p.is_nan()) {
            range = Some(match range {
                Some((lo, hi)) => (lo.min(p), hi.max(p)),
                None => (p, p),
            });
        }
        range
    }
}

pub fn hz_to_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// What the analysis found in a take, as a project keeps it: with it the take comes back with the
/// same notes whatever the analysis has become since.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub hop: usize,
    pub pitch: Vec<f32>,
    pub rms: Vec<f32>,
    pub gate: f32,
    pub notes: Vec<Note>,
}

impl Reading {
    /// True if the reading can be that of a take of `n_samples` samples: one value per frame,
    /// levels that are numbers, and notes in order inside the take.
    pub fn fits(&self, n_samples: usize) -> bool {
        let frames = self.pitch.len();
        self.hop > 0
            && frames == n_samples / self.hop + 1
            && self.rms.len() == frames
            && self.pitch.iter().all(|pitch| !pitch.is_infinite())
            && self.rms.iter().all(|level| level.is_finite() && *level >= 0.0)
            && self.gate.is_finite()
            && self.notes.iter().all(|note| {
                note.start < note.end && note.end <= frames && note.pitch.is_finite() && note.level.is_finite()
            })
            && self.notes.windows(2).all(|pair| pair[0].end <= pair[1].start)
    }
}

/// The signal the pitch is read on, and the two channels of a stereo take. Two channels that
/// carry the same signal make a mono take.
fn listen_to(mut channels: Vec<Vec<f32>>) -> (Vec<f32>, Option<[Vec<f32>; 2]>) {
    let right = if channels.len() > 1 { channels.pop() } else { None };
    let left = channels.pop().unwrap_or_default();
    match right {
        Some(right) if right != left => (Analysis::mono_mix(&left, &right), Some([left, right])),
        _ => (left, None),
    }
}

/// Full analysis of a take from its channels: one, or two of the same length. Two channels that
/// carry the same signal make a mono take.
pub fn analyze_channels(channels: Vec<Vec<f32>>, sample_rate: f32, start_pos: i64) -> Analysis {
    let (mono, stereo) = listen_to(channels);
    let mut analysis = analyze(&mono, sample_rate, start_pos);
    analysis.stereo = stereo.map(Arc::new);
    analysis
}

/// The analysis of a take as a project kept it: nothing is detected again. `reading` must fit
/// the take; see [`Reading::fits`].
pub fn from_reading(channels: Vec<Vec<f32>>, sample_rate: f32, start_pos: i64, reading: Reading) -> Analysis {
    let (mono, stereo) = listen_to(channels);
    let Reading {
        hop,
        pitch,
        rms,
        gate,
        notes,
    } = reading;
    Analysis {
        sample_rate,
        hop,
        n_samples: mono.len(),
        start_pos,
        peak_rms: rms.iter().copied().fold(0.0f32, f32::max),
        pitch,
        rms,
        gate,
        notes,
        samples: Arc::new(mono),
        stereo: stereo.map(Arc::new),
    }
}

/// Full analysis of a mono take.
pub fn analyze(samples: &[f32], sample_rate: f32, start_pos: i64) -> Analysis {
    let hop = ((sample_rate * HOP_SECONDS).round() as usize).max(1);
    let (mut pitch, rms) = track_pitch(samples, sample_rate, hop);

    let peak_rms = rms.iter().copied().fold(0.0f32, f32::max);
    let gate = ABSOLUTE_GATE.max(peak_rms * RELATIVE_GATE);
    for (p, &level) in pitch.iter_mut().zip(&rms) {
        if level < gate {
            *p = f32::NAN;
        }
    }

    median_filter(&mut pitch);
    let frames_per_second = sample_rate / hop as f32;
    bridge_gaps(&mut pitch, (MAX_GAP_SECONDS * frames_per_second).round() as usize);
    let notes = segment(&pitch, &rms, frames_per_second);

    Analysis {
        sample_rate,
        hop,
        n_samples: samples.len(),
        start_pos,
        pitch,
        rms,
        peak_rms,
        gate,
        notes,
        samples: Arc::new(samples.to_vec()),
        stereo: None,
    }
}

/// YIN, with the difference function computed by FFT. Returns the pitch (MIDI note, `NAN` if
/// unvoiced) and the RMS level of each frame; frame `i` is centred on sample `i * hop`.
fn track_pitch(samples: &[f32], sample_rate: f32, hop: usize) -> (Vec<f32>, Vec<f32>) {
    let tau_max = (sample_rate / F_MIN).ceil() as usize;
    let tau_min = ((sample_rate / F_MAX).floor() as usize).max(2);
    let window = (sample_rate * WINDOW_SECONDS).round() as usize;
    let frame_len = window + tau_max + 1;
    let fft_len = frame_len.next_power_of_two();

    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(fft_len);
    let inverse = planner.plan_fft_inverse(fft_len);
    let mut head = forward.make_input_vec();
    let mut full = forward.make_input_vec();
    let mut head_spectrum = forward.make_output_vec();
    let mut full_spectrum = forward.make_output_vec();
    let mut correlation = inverse.make_output_vec();
    let mut frame = vec![0.0f32; frame_len];
    let mut energy = vec![0.0f64; frame_len + 1];
    let mut cmnd = vec![1.0f32; tau_max + 1];

    let n_frames = samples.len() / hop + 1;
    let mut pitch = Vec::with_capacity(n_frames);
    let mut rms = Vec::with_capacity(n_frames);
    let half = (frame_len / 2) as isize;

    for index in 0..n_frames {
        // Centred frame, zero-padded at both ends of the take.
        let first = (index * hop) as isize - half;
        for (j, slot) in frame.iter_mut().enumerate() {
            let position = first + j as isize;
            *slot = if position >= 0 && (position as usize) < samples.len() {
                samples[position as usize]
            } else {
                0.0
            };
        }
        let mean = frame.iter().sum::<f32>() / frame_len as f32;
        for (j, slot) in frame.iter_mut().enumerate() {
            *slot -= mean;
            energy[j + 1] = energy[j] + (*slot as f64) * (*slot as f64);
        }
        rms.push(((energy[frame_len] / frame_len as f64) as f32).sqrt());

        // Correlation between the start of the frame and the whole frame.
        head.fill(0.0);
        head[..window].copy_from_slice(&frame[..window]);
        full.fill(0.0);
        full[..frame_len].copy_from_slice(&frame);
        forward.process(&mut head, &mut head_spectrum).unwrap();
        forward.process(&mut full, &mut full_spectrum).unwrap();
        for (h, f) in head_spectrum.iter_mut().zip(&full_spectrum) {
            *h = h.conj() * f;
        }
        inverse.process(&mut head_spectrum, &mut correlation).unwrap();
        let scale = 1.0 / fft_len as f64;

        // Cumulative mean normalised difference.
        let energy_head = energy[window];
        let mut running = 0.0f64;
        cmnd[0] = 1.0;
        for tau in 1..=tau_max {
            let energy_shifted = energy[tau + window] - energy[tau];
            let difference = (energy_head + energy_shifted - 2.0 * correlation[tau] as f64 * scale).max(0.0);
            running += difference;
            cmnd[tau] = if running > 0.0 {
                (difference * tau as f64 / running) as f32
            } else {
                1.0
            };
        }

        pitch.push(match pick_period(&cmnd, tau_min, tau_max) {
            Some(period) => hz_to_midi(sample_rate / period),
            None => f32::NAN,
        });
    }

    (pitch, rms)
}

/// Picks the period (in samples, fractional) from the cumulative mean normalised difference.
fn pick_period(cmnd: &[f32], tau_min: usize, tau_max: usize) -> Option<f32> {
    let mut chosen = None;
    let mut tau = tau_min;
    while tau < tau_max {
        if cmnd[tau] < YIN_THRESHOLD {
            while tau + 1 < tau_max && cmnd[tau + 1] < cmnd[tau] {
                tau += 1;
            }
            chosen = Some(tau);
            break;
        }
        tau += 1;
    }

    let tau = match chosen {
        Some(tau) => tau,
        None => {
            let best = (tau_min..tau_max).min_by(|&a, &b| cmnd[a].total_cmp(&cmnd[b]))?;
            if cmnd[best] > YIN_VOICED_MAX {
                return None;
            }
            best
        }
    };

    // Parabolic interpolation around the minimum.
    let (a, b, c) = (cmnd[tau - 1], cmnd[tau], cmnd[tau + 1]);
    let denominator = a - 2.0 * b + c;
    let offset = if denominator.abs() > 1.0e-12 {
        (0.5 * (a - c) / denominator).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    Some(tau as f32 + offset)
}

/// Median over 5 frames, to remove isolated octave jumps.
fn median_filter(pitch: &mut [f32]) {
    let source = pitch.to_vec();
    let mut neighbours = [0.0f32; 5];
    for (index, value) in pitch.iter_mut().enumerate() {
        if value.is_nan() {
            continue;
        }
        let lo = index.saturating_sub(2);
        let hi = (index + 3).min(source.len());
        let mut count = 0;
        for &p in source[lo..hi].iter().filter(|p| !p.is_nan()) {
            neighbours[count] = p;
            count += 1;
        }
        if count >= 3 {
            neighbours[..count].sort_by(f32::total_cmp);
            *value = neighbours[count / 2];
        }
    }
}

/// Fills very short unvoiced gaps when the pitch is the same on both sides.
fn bridge_gaps(pitch: &mut [f32], max_gap: usize) {
    let mut index = 1;
    while index < pitch.len() {
        if !pitch[index].is_nan() || pitch[index - 1].is_nan() {
            index += 1;
            continue;
        }
        let gap_start = index;
        while index < pitch.len() && pitch[index].is_nan() {
            index += 1;
        }
        if index == pitch.len() {
            break;
        }
        let (before, after) = (pitch[gap_start - 1], pitch[index]);
        let gap = index - gap_start;
        if gap <= max_gap && (before - after).abs() < 1.0 {
            for (k, slot) in pitch[gap_start..index].iter_mut().enumerate() {
                let t = (k + 1) as f32 / (gap + 1) as f32;
                *slot = before + (after - before) * t;
            }
        }
    }
}

/// Splits the pitch curve into notes: a note ends on an unvoiced frame, or when the pitch stays
/// away from the mean of the current note.
fn segment(pitch: &[f32], rms: &[f32], frames_per_second: f32) -> Vec<Note> {
    let split_frames = ((SPLIT_SECONDS * frames_per_second).round() as usize).max(1);
    let min_frames = ((MIN_NOTE_SECONDS * frames_per_second).round() as usize).max(1);

    let mut notes = Vec::new();
    let mut close_part = |start: usize, end: usize| {
        if end - start < min_frames {
            return;
        }
        notes.extend(note_from(pitch, rms, start, end));
    };

    // A re-attack at the same pitch does not change the curve: it shows as a dip in level.
    let mut close = |start: usize, end: usize| {
        let mut from = start;
        while let Some(dip) = level_dip(&rms[from..end], min_frames) {
            close_part(from, from + dip);
            from += dip;
        }
        close_part(from, end);
    };

    let mut start: Option<usize> = None;
    let mut sum = 0.0f32;
    let mut count = 0usize;
    let mut deviating = 0usize;

    for (index, &p) in pitch.iter().enumerate() {
        if p.is_nan() {
            if let Some(s) = start.take() {
                close(s, index);
            }
            continue;
        }
        let Some(s) = start else {
            start = Some(index);
            sum = p;
            count = 1;
            deviating = 0;
            continue;
        };

        let mean = sum / count as f32;
        if (p - mean).abs() > SPLIT_SEMITONES {
            deviating += 1;
            if deviating >= split_frames {
                let split = index + 1 - deviating;
                if split > s {
                    close(s, split);
                }
                start = Some(split);
                sum = pitch[split..=index].iter().sum();
                count = index + 1 - split;
                deviating = 0;
            }
        } else {
            // Deviating frames that did not last belong to the note (vibrato, slide).
            sum += pitch[index - deviating..=index].iter().sum::<f32>();
            count += deviating + 1;
            deviating = 0;
        }
    }
    if let Some(s) = start {
        close(s, pitch.len());
    }
    notes
}

/// Builds the note that covers frames `start..end`. Its central pitch is the median of the voiced
/// frames, ignoring the attack and the release; `None` if no frame is voiced.
fn note_from(pitch: &[f32], rms: &[f32], start: usize, end: usize) -> Option<Note> {
    let voiced =
        |range: std::ops::Range<usize>| -> Vec<f32> { pitch[range].iter().copied().filter(|p| !p.is_nan()).collect() };
    let margin = (end - start) / 10;
    let mut body = voiced(start + margin..end - margin);
    if body.is_empty() {
        body = voiced(start..end);
    }
    if body.is_empty() {
        return None;
    }
    body.sort_by(f32::total_cmp);
    Some(Note {
        start,
        end,
        pitch: body[body.len() / 2],
        level: rms[start..end].iter().sum::<f32>() / (end - start) as f32,
    })
}

/// Looks for the first marked dip in level, at least `margin` frames away from each edge.
fn level_dip(rms: &[f32], margin: usize) -> Option<usize> {
    if rms.len() < 2 * margin + 1 {
        return None;
    }
    let mut before = rms[..margin].iter().copied().fold(0.0f32, f32::max);
    for index in margin..rms.len() - margin {
        let level = rms[index];
        let is_minimum = level <= rms[index - 1] && level < rms[index + 1];
        if is_minimum {
            let after = rms[index + 1..].iter().copied().fold(0.0f32, f32::max);
            if level < DIP_RATIO * before.min(after) {
                return Some(index);
            }
        }
        before = before.max(level);
    }
    None
}

/// Synthetic signal for the tests and the demo: a sequence of `(MIDI note, duration, silence
/// after)` played with a few harmonics and a slight vibrato.
pub fn synth_melody(sample_rate: f32, melody: &[(f32, f32, f32)], vibrato_semitones: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let mut phase = 0.0f64;
    for &(midi, duration, rest) in melody {
        let n = (duration * sample_rate) as usize;
        for i in 0..n {
            let t = i as f32 / sample_rate;
            let vibrato = vibrato_semitones * (std::f32::consts::TAU * 5.5 * t).sin();
            let hz = 440.0 * 2.0f32.powf((midi + vibrato - 69.0) / 12.0);
            phase += (hz / sample_rate) as f64;
            let x = (phase * std::f64::consts::TAU) as f32;
            let fade = (i.min(n - 1 - i) as f32 / (0.02 * sample_rate)).min(1.0);
            let envelope = fade * (0.6 + 0.4 * (-3.0 * t).exp());
            let wave = x.sin() + 0.5 * (2.0 * x).sin() + 0.3 * (3.0 * x).sin() + 0.15 * (4.0 * x).sin();
            out.push(0.25 * envelope * wave);
        }
        out.extend(std::iter::repeat_n(0.0, (rest * sample_rate) as usize));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn sine_is_tracked_within_a_few_cents() {
        for &midi in &[40.0f32, 57.0, 69.0, 81.3] {
            let hz = 440.0 * 2.0f32.powf((midi - 69.0) / 12.0);
            let samples: Vec<f32> = (0..SR as usize)
                .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / SR).sin())
                .collect();
            let analysis = analyze(&samples, SR, 0);
            assert_eq!(analysis.notes.len(), 1, "midi {midi}: {:?}", analysis.notes);
            let error = (analysis.notes[0].pitch - midi).abs();
            assert!(error < 0.05, "midi {midi}: error of {error} semitone");
        }
    }

    #[test]
    fn melody_is_split_into_its_notes() {
        let melody = [(57.0, 0.5, 0.1), (60.0, 0.4, 0.0), (64.0, 0.6, 0.2), (62.0, 0.3, 0.0)];
        for &rate in &[44_100.0f32, 48_000.0, 96_000.0] {
            let samples = synth_melody(rate, &melody, 0.0);
            let analysis = analyze(&samples, rate, 0);
            let found: Vec<f32> = analysis.notes.iter().map(|n| n.pitch).collect();
            assert_eq!(found.len(), melody.len(), "{rate} Hz: {found:?}");
            for (note, &(midi, ..)) in analysis.notes.iter().zip(&melody) {
                assert!((note.pitch - midi).abs() < 0.1, "{rate} Hz: {found:?}");
            }
            // The notes are at the right place in time.
            let first = &analysis.notes[0];
            assert!(analysis.frame_time(first.start) < 0.03);
            assert!((analysis.frame_time(first.end) - 0.5).abs() < 0.03);
        }
    }

    #[test]
    fn vibrato_stays_in_one_note() {
        let samples = synth_melody(SR, &[(62.0, 1.5, 0.1)], 0.4);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1, "{:?}", analysis.notes);
        assert!((analysis.notes[0].pitch - 62.0).abs() < 0.3);
    }

    #[test]
    fn repeated_note_is_split_at_the_reattack() {
        let samples = synth_melody(SR, &[(60.0, 0.4, 0.0), (60.0, 0.5, 0.0), (60.0, 0.3, 0.1)], 0.2);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3, "{:?}", analysis.notes);
        assert!((analysis.frame_time(analysis.notes[1].start) - 0.4).abs() < 0.03);
        assert!((analysis.frame_time(analysis.notes[2].start) - 0.9).abs() < 0.03);
    }

    #[test]
    fn silence_and_noise_give_no_notes() {
        assert!(analyze(&vec![0.0; SR as usize], SR, 0).notes.is_empty());
        assert!(analyze(&[], SR, 0).notes.is_empty());

        let mut state = 0x1234_5678u32;
        let noise: Vec<f32> = (0..SR as usize)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            })
            .collect();
        let analysis = analyze(&noise, SR, 0);
        assert!(analysis.notes.is_empty(), "{:?}", analysis.notes);
    }
}
