//! The resonances of the voice, told apart from the pulses that excite them.
//!
//! Laying whole grains of the voice further apart lowers the pitch, but a grain is only two periods
//! long: an octave down, the grains no longer touch and the voice turns into a train of separate
//! bursts, which sounds like a robot. A real low voice rings between its pulses. To get that, the
//! voice is first stripped of its resonances (what is left is the "excitation", little more than
//! one pulse per period), the pulses are laid further apart, and the resonances are put back: each
//! pulse then rings for as long as the vocal tract lets it, whatever the distance to the next one.
//!
//! The resonances are estimated by linear prediction, frame by frame, and applied as a lattice
//! filter whose coefficients glide from one frame to the next. Removing them and putting them back
//! with the same coefficients gives the signal again, exactly.

/// Length of the window the resonances are estimated over.
const WINDOW_SECONDS: f32 = 0.030;
/// Time between two estimates.
const HOP_SECONDS: f32 = 0.005;
/// A coefficient never reaches one: the filter that puts the resonances back stays stable.
const STEEPEST: f32 = 0.999;
/// Width, in hertz, the spectrum of a frame is smoothed by before its resonances are read. On a
/// sung note the estimate otherwise locks each resonance onto the nearest harmonic and makes it
/// far too sharp: it then rings on at the pitch of the take, which stays audible under the new
/// one. Measured on a real voice an octave down: without smoothing, a quarter of the frames were
/// still heard at the pitch of the take; with it, about one in a hundred.
const SMOOTHING_HZ: f64 = 110.0;
/// Share of the energy of a frame added to its own correlation: keeps the estimate sane where
/// the spectrum is nearly empty (above what the microphone picks up).
const FLOOR: f64 = 1.0e-4;

/// The resonances of a stretch of the take.
pub struct Tract {
    /// First sample of the stretch, and the one after its last.
    pub start: usize,
    pub end: usize,
    hop: usize,
    order: usize,
    /// One row of `order` reflection coefficients per frame; frame `j` is centred on sample
    /// `start + j * hop`.
    coefficients: Vec<f32>,
}

/// The resonances each sample of a passage is given back; see [`Tract::timbre`].
pub struct Timbre {
    origin: Vec<f64>,
    scale: Vec<f32>,
    /// One row of coefficients per hop of the passage, and the gain that goes with it; empty if
    /// no resonance is moved.
    warped: Vec<f32>,
    gains: Vec<f32>,
}

/// Reflection coefficients of a windowed frame (Levinson-Durbin recursion).
fn reflection(frame: &[f32], order: usize, sample_rate: f32, out: &mut [f32]) {
    out.fill(0.0);
    let mut correlation = vec![0.0f64; order + 1];
    for (lag, slot) in correlation.iter_mut().enumerate() {
        *slot = frame[lag..].iter().zip(frame).map(|(&a, &b)| a as f64 * b as f64).sum();
    }
    if correlation[0] <= 1.0e-12 {
        return;
    }
    correlation[0] *= 1.0 + FLOOR;
    // The correlation is tapered towards the long lags, which smooths the spectrum the
    // resonances are read from.
    for (lag, slot) in correlation.iter_mut().enumerate() {
        let x = std::f64::consts::TAU * SMOOTHING_HZ * lag as f64 / sample_rate as f64;
        *slot *= (-0.5 * x * x).exp();
    }
    levinson(&correlation, out);
}

/// Reflection coefficients of the filter whose response has the correlation given, lag by lag
/// (Levinson-Durbin recursion). Returns the power the filter leaves unexplained.
fn levinson(correlation: &[f64], out: &mut [f32]) -> f64 {
    let order = out.len();
    out.fill(0.0);
    let mut predictor = vec![0.0f64; order + 1];
    let mut previous = vec![0.0f64; order + 1];
    let mut error = correlation[0];
    if error <= 1.0e-12 {
        return 0.0;
    }
    for stage in 1..=order {
        let mut sum = correlation[stage];
        for i in 1..stage {
            sum += predictor[i] * correlation[stage - i];
        }
        let k = (-sum / error).clamp(-STEEPEST as f64, STEEPEST as f64);
        previous[..stage].copy_from_slice(&predictor[..stage]);
        predictor[stage] = k;
        for i in 1..stage {
            predictor[i] = previous[i] + k * previous[stage - i];
        }
        out[stage - 1] = k as f32;
        error *= 1.0 - k * k;
        if error <= 1.0e-12 {
            break;
        }
    }
    error
}

/// Number of frequencies the response of a filter is read at when its resonances are moved.
const WARP_POINTS: usize = 512;

/// Moves every resonance of a filter to `scale` times its frequency: below one, the voice gets
/// the resonances of a longer throat. Returns what the excitation must be multiplied by for the
/// moved response to keep its level.
fn warp(reflection: &[f32], scale: f32, out: &mut [f32]) -> f32 {
    let order = reflection.len();
    let predictor = predictor_of(reflection);
    let mut correlation = vec![0.0f64; order + 1];
    for point in 0..WARP_POINTS {
        let frequency = std::f64::consts::PI * (point as f64 + 0.5) / WARP_POINTS as f64;
        // The response wanted here is the one the filter had at this other frequency; past the
        // top of the spectrum, the one it had at the top.
        let read = (frequency / scale.max(0.1) as f64).min(std::f64::consts::PI);
        let (step_re, step_im) = (read.cos(), -read.sin());
        let (mut turn_re, mut turn_im) = (1.0f64, 0.0f64);
        let (mut re, mut im) = (1.0f64, 0.0f64);
        for &a in &predictor[1..] {
            (turn_re, turn_im) = (
                turn_re * step_re - turn_im * step_im,
                turn_re * step_im + turn_im * step_re,
            );
            re += a * turn_re;
            im += a * turn_im;
        }
        let power = 1.0 / (re * re + im * im).max(1.0e-12);
        // cos(lag × frequency), from one lag to the next.
        let twice = 2.0 * frequency.cos();
        let (mut before, mut current) = (frequency.cos(), 1.0f64);
        for slot in correlation.iter_mut() {
            *slot += power * current;
            (before, current) = (current, twice * current - before);
        }
    }
    correlation.iter_mut().for_each(|slot| *slot /= WARP_POINTS as f64);
    levinson(&correlation, out).max(0.0).sqrt() as f32
}

/// Predictor of a set of reflection coefficients; `out[0]` is one.
fn predictor_of(reflection: &[f32]) -> Vec<f64> {
    let order = reflection.len();
    let mut predictor = vec![0.0f64; order + 1];
    let mut previous = vec![0.0f64; order + 1];
    predictor[0] = 1.0;
    for stage in 1..=order {
        let k = reflection[stage - 1] as f64;
        previous[..stage].copy_from_slice(&predictor[..stage]);
        predictor[stage] = k;
        for i in 1..stage {
            predictor[i] = previous[i] + k * previous[stage - i];
        }
    }
    predictor
}

/// One step of the filter that removes the resonances. `state` holds one value per stage, in
/// double precision: in single precision the rounding errors of the two filters, amplified by the
/// resonances, would keep a passage from coming out exactly as it went in.
#[inline]
fn remove(sample: f32, coefficients: &[f32], state: &mut [f64]) -> f64 {
    let mut forward = sample as f64;
    let mut backward = forward;
    for (&k, slot) in coefficients.iter().zip(state.iter_mut()) {
        let k = k as f64;
        let delayed = std::mem::replace(slot, backward);
        backward = delayed + k * forward;
        forward += k * delayed;
    }
    forward
}

/// One step of the filter that puts the resonances back: the exact inverse of [`remove`] when it
/// is given the same coefficients and starts from the same state.
#[inline]
fn restore(excitation: f64, coefficients: &[f32], state: &mut [f64], scratch: &mut [f64]) -> f64 {
    let mut forward = excitation;
    for stage in (0..coefficients.len()).rev() {
        let k = coefficients[stage] as f64;
        forward -= k * state[stage];
        scratch[stage] = state[stage] + k * forward;
    }
    for stage in (1..coefficients.len()).rev() {
        state[stage] = scratch[stage - 1];
    }
    if let Some(first) = state.first_mut() {
        *first = forward;
    }
    forward
}

impl Tract {
    /// Estimates the resonances of `samples[start..end]`.
    pub fn new(samples: &[f32], start: usize, end: usize, sample_rate: f32) -> Self {
        let end = end.min(samples.len());
        let start = start.min(end);
        let hop = ((sample_rate * HOP_SECONDS) as usize).max(1);
        let window = ((sample_rate * WINDOW_SECONDS) as usize).max(8) | 1;
        // Two coefficients per kilohertz of bandwidth: enough for the resonances, too few to
        // follow the harmonics one by one.
        let order = ((sample_rate / 1_000.0) as usize + 2).clamp(8, 64).min(window / 2);
        let frames = (end - start) / hop + 2;
        let half = (window / 2) as isize;
        let shape: Vec<f32> = (0..window)
            .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * (n as f32 + 0.5) / window as f32).cos())
            .collect();
        let mut frame = vec![0.0f32; window];
        let mut coefficients = vec![0.0f32; frames * order];
        for (index, row) in coefficients.chunks_exact_mut(order).enumerate() {
            let centre = (start + index * hop) as isize;
            for (n, slot) in frame.iter_mut().enumerate() {
                let at = centre - half + n as isize;
                *slot = if at >= 0 && (at as usize) < samples.len() {
                    samples[at as usize] * shape[n]
                } else {
                    0.0
                };
            }
            reflection(&frame, order, sample_rate, row);
        }
        Self {
            start,
            end,
            hop,
            order,
            coefficients,
        }
    }

    /// The coefficients at a position of the take, gliding from one frame to the next.
    fn at(&self, position: f64, out: &mut [f32]) {
        let frames = self.coefficients.len() / self.order;
        let along = ((position - self.start as f64) / self.hop as f64).clamp(0.0, (frames - 1) as f64);
        let index = (along as usize).min(frames - 1);
        let next = (index + 1).min(frames - 1);
        let share = (along - index as f64) as f32;
        let (a, b) = (
            &self.coefficients[index * self.order..(index + 1) * self.order],
            &self.coefficients[next * self.order..(next + 1) * self.order],
        );
        for ((slot, &a), &b) in out.iter_mut().zip(a).zip(b) {
            *slot = a + (b - a) * share;
        }
    }

    /// State of the filters just before sample `at` of `samples`, from what precedes it.
    fn state_before(&self, samples: &[f32], at: usize) -> Vec<f64> {
        let mut state = vec![0.0f64; self.order];
        let mut coefficients = vec![0.0f32; self.order];
        let at = at.min(samples.len());
        let first = at.saturating_sub(4 * self.order);
        for (offset, &sample) in samples[first..at].iter().enumerate() {
            self.at((first + offset) as f64, &mut coefficients);
            remove(sample, &coefficients, &mut state);
        }
        state
    }

    /// The excitation of `samples[start..end]`: the channel with the resonances removed.
    pub fn excitation(&self, samples: &[f32]) -> Vec<f32> {
        let end = self.end.min(samples.len());
        let mut state = self.state_before(samples, self.start);
        let mut coefficients = vec![0.0f32; self.order];
        (self.start.min(end)..end)
            .map(|position| {
                self.at(position as f64, &mut coefficients);
                remove(samples[position], &coefficients, &mut state) as f32
            })
            .collect()
    }

    /// Prepares what [`Tract::resonate`] needs: `origin` tells, for each sample to come out, which
    /// position of the take it comes from, and `scale` what the frequencies of the resonances the
    /// take had there are multiplied by. Nothing here depends on the channel.
    pub fn timbre(&self, origin: Vec<f64>, scale: Vec<f32>) -> Timbre {
        let length = origin.len().min(scale.len());
        let mut coefficients = vec![0.0f32; self.order];
        // Moved resonances are worked out once per hop, and glide in between like the others.
        let moved = scale[..length].iter().any(|&scale| scale != 1.0);
        let rows = if moved { length / self.hop + 2 } else { 0 };
        let mut warped = vec![0.0f32; rows * self.order];
        let mut gains = vec![1.0f32; rows];
        for (row, (slot, gain)) in warped.chunks_exact_mut(self.order).zip(&mut gains).enumerate() {
            let i = (row * self.hop).min(length - 1);
            self.at(origin[i], &mut coefficients);
            if scale[i] != 1.0 {
                *gain = warp(&coefficients, scale[i], slot);
            } else {
                slot.copy_from_slice(&coefficients);
            }
        }
        Timbre {
            origin,
            scale,
            warped,
            gains,
        }
    }

    /// Puts the resonances back on an excitation that starts at sample `from` of the take, as
    /// `timbre` says. `samples` is the channel the excitation was taken from, for what comes
    /// before `from`.
    pub fn resonate(&self, excitation: &[f32], from: usize, timbre: &Timbre, samples: &[f32]) -> Vec<f32> {
        let Timbre {
            origin,
            scale,
            warped,
            gains,
        } = timbre;
        let mut state = self.state_before(samples, from);
        let mut coefficients = vec![0.0f32; self.order];
        let mut scratch = vec![0.0f64; self.order];
        let length = excitation.len().min(origin.len()).min(scale.len());
        (0..length)
            .map(|i| {
                let mut pulse = excitation[i] as f64;
                if scale[i] == 1.0 {
                    // Untouched resonances are read exactly where they were estimated: a passage
                    // that is not transposed comes out as it went in.
                    self.at(origin[i], &mut coefficients);
                } else {
                    let row = i / self.hop;
                    let share = (i - row * self.hop) as f32 / self.hop as f32;
                    let (a, b) = warped[row * self.order..(row + 2) * self.order].split_at(self.order);
                    for ((slot, &a), &b) in coefficients.iter_mut().zip(a).zip(b) {
                        *slot = a + (b - a) * share;
                    }
                    pulse *= (gains[row] + (gains[row + 1] - gains[row]) * share) as f64;
                }
                let sample = restore(pulse, &coefficients, &mut state, &mut scratch) as f32;
                // A filter pushed to its limit by a sudden change of coefficients must not leave
                // a value that is not a number behind it.
                if sample.is_finite() {
                    sample
                } else {
                    state.fill(0.0);
                    0.0
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like signal: one pulse per period through two resonances.
    fn vowel(rate: f32, frequency: f32, seconds: f32) -> Vec<f32> {
        let length = (rate * seconds) as usize;
        let period = rate / frequency;
        let mut out = vec![0.0f32; length];
        let mut next = 0.0f32;
        // Two resonators in a row, at 700 Hz and 1200 Hz.
        let mut memory = [[0.0f32; 2]; 2];
        let poles = [700.0f32, 1_200.0].map(|formant| {
            let radius = (-std::f32::consts::PI * 90.0 / rate).exp();
            let angle = std::f32::consts::TAU * formant / rate;
            (2.0 * radius * angle.cos(), -radius * radius)
        });
        for (n, slot) in out.iter_mut().enumerate() {
            let mut sample = 0.0;
            if n as f32 >= next {
                sample = 1.0;
                next += period;
            }
            for (state, &(a, b)) in memory.iter_mut().zip(&poles) {
                let output = sample + a * state[0] + b * state[1];
                *state = [output, state[0]];
                sample = output;
            }
            *slot = 0.05 * sample;
        }
        out
    }

    fn energy(samples: &[f32]) -> f64 {
        samples.iter().map(|&sample| sample as f64 * sample as f64).sum()
    }

    #[test]
    fn removing_the_resonances_leaves_little_more_than_the_pulses() {
        let rate = 48_000.0;
        let voice = vowel(rate, 200.0, 0.5);
        let tract = Tract::new(&voice, 2_000, 20_000, rate);
        let excitation = tract.excitation(&voice);
        assert_eq!(excitation.len(), 18_000);
        assert!(energy(&excitation) < 0.05 * energy(&voice[2_000..20_000]));
        // What is left is concentrated in one burst per period: the loudest hundredth of the
        // samples holds most of the energy.
        let mut squares: Vec<f64> = excitation.iter().map(|&e| e as f64 * e as f64).collect();
        squares.sort_by(|a, b| b.total_cmp(a));
        let top: f64 = squares[..squares.len() / 50].iter().sum();
        assert!(top > 0.6 * energy(&excitation), "{}", top / energy(&excitation));
    }

    #[test]
    fn putting_the_resonances_back_gives_the_voice_again() {
        let rate = 44_100.0;
        let voice = vowel(rate, 140.0, 0.4);
        let (from, to) = (3_000, 15_000);
        let tract = Tract::new(&voice, 1_000, 17_000, rate);
        let excitation = tract.excitation(&voice);
        let origin: Vec<f64> = (from..to).map(|position| position as f64).collect();
        let still = tract.timbre(origin.clone(), vec![1.0; origin.len()]);
        let back = tract.resonate(&excitation[from - 1_000..to - 1_000], from, &still, &voice);
        let worst = back
            .iter()
            .zip(&voice[from..to])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1.0e-4, "worst gap {worst}");
    }

    #[test]
    fn pulses_laid_twice_as_far_ring_in_between() {
        let rate = 48_000.0;
        let voice = vowel(rate, 200.0, 0.5);
        let (from, to) = (4_800, 19_200);
        let tract = Tract::new(&voice, 2_400, 21_600, rate);
        let excitation = tract.excitation(&voice);
        // Every other pulse is dropped: the pitch goes down an octave.
        let period = 240;
        let sparse: Vec<f32> = (from..to)
            .map(|position| {
                if (position / period) % 2 == 0 {
                    excitation[position - 2_400]
                } else {
                    0.0
                }
            })
            .collect();
        let origin: Vec<f64> = (from..to).map(|position| position as f64).collect();
        let still = tract.timbre(origin.clone(), vec![1.0; origin.len()]);
        let low = tract.resonate(&sparse, from, &still, &voice);
        assert!(low.iter().all(|sample| sample.is_finite()));
        // In the periods whose pulse is gone, the resonances are still ringing: there is sound
        // where bare grains would have left silence.
        let silent: f64 = (0..low.len())
            .filter(|i| ((from + i) / period) % 2 == 1)
            .map(|i| low[i] as f64 * low[i] as f64)
            .sum();
        assert!(silent > 0.02 * energy(&low), "{}", silent / energy(&low));
    }

    /// Level of a signal at one frequency.
    fn level_at(samples: &[f32], rate: f32, frequency: f32) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (n, &sample) in samples.iter().enumerate() {
            let phase = std::f64::consts::TAU * frequency as f64 * n as f64 / rate as f64;
            re += sample as f64 * phase.cos();
            im += sample as f64 * phase.sin();
        }
        re.hypot(im)
    }

    #[test]
    fn the_resonances_can_be_moved_down() {
        let rate = 48_000.0;
        // Harmonics every 200 Hz under resonances at 700 Hz and 1200 Hz: once the upper one is
        // brought to 1020 Hz, the harmonic at 1000 Hz gains on those at 1200 Hz and 1400 Hz.
        let voice = vowel(rate, 200.0, 0.5);
        let (from, to) = (4_800, 19_200);
        let tract = Tract::new(&voice, 2_400, 21_600, rate);
        let excitation = tract.excitation(&voice);
        let origin: Vec<f64> = (from..to).map(|position| position as f64).collect();
        let lower = tract.timbre(origin.clone(), vec![0.85; origin.len()]);
        let low = tract.resonate(&excitation[from - 2_400..to - 2_400], from, &lower, &voice);
        assert!(low.iter().all(|sample| sample.is_finite()));
        let balance = |signal: &[f32], a: f32, b: f32| level_at(signal, rate, a) / level_at(signal, rate, b);
        let before = &voice[from..to];
        assert!(balance(&low, 1_000.0, 1_200.0) > 2.0 * balance(before, 1_000.0, 1_200.0));
        assert!(balance(&low, 1_000.0, 1_400.0) > 2.0 * balance(before, 1_000.0, 1_400.0));
        // The level stays about what it was.
        let change = energy(&low) / energy(before);
        assert!((0.5..2.0).contains(&change), "level changed by {change}");
    }

    #[test]
    fn silence_and_tiny_stretches_are_harmless() {
        let rate = 48_000.0;
        let silence = vec![0.0f32; 4_000];
        let tract = Tract::new(&silence, 500, 3_500, rate);
        assert!(tract.excitation(&silence).iter().all(|&sample| sample == 0.0));
        let empty = Tract::new(&silence, 5_000, 9_000, rate);
        assert!(empty.excitation(&silence).is_empty());
        assert!(empty
            .resonate(&[], 4_000, &empty.timbre(Vec::new(), Vec::new()), &silence)
            .is_empty());
    }
}
