//! Transposition of notes without changing their duration or their timbre (TD-PSOLA).
//!
//! The signal is cut into grains two periods long, centred on marks placed at every period; the
//! grains are then laid back closer together (higher) or further apart (lower). As each grain keeps
//! its shape, the formants stay in place.
//!
//! Notes that follow each other closely are processed in one piece (a "group"): the phase of the
//! signal stays continuous from one note to the next, which avoids the clicks a crossfade between
//! two separately transposed notes would produce. At the end of a group, the transposed signal is
//! brought back in phase with the original before handing back to it.

use crate::analysis::{Analysis, Note};
use crate::tract::{Timbre, Tract};
use std::ops::Range;

/// Length of the fade between the original signal and a group of transposed notes.
const FADE_SECONDS: f32 = 0.010;
/// Two notes closer than this belong to the same group.
const GROUP_GAP_SECONDS: f32 = 0.100;
/// Time, after the last note of a group, over which the transposed signal returns to the pitch and
/// phase of the original.
const LANDING_SECONDS: f32 = 0.060;
/// Maximum time offset of a note, in seconds.
pub const MAX_TIME_SHIFT: f32 = 0.5;
/// What immediately precedes and follows a shifted note (attack consonant, end of the sound) moves
/// with it, over this duration at most.
const CARRY_SECONDS: f32 = 0.050;
/// Two notes closer than this are tied: they share their boundary.
const TIED_SECONDS: f32 = 2.0 * CARRY_SECONDS;
/// Two notes separated by a consonant are tied as well, up to this distance: the consonant then
/// travels between them as it is, and the notes take the stretch.
const TIED_BY_NOISE_SECONDS: f32 = 0.3;
/// Minimum length of the zone that stretches or shrinks to absorb an offset; otherwise it is twice
/// the offset, so that nothing is ever compressed by more than half.
const STRETCH_SECONDS: f32 = 0.080;
/// Minimum slope of the time map: nothing is compressed more than this.
const MIN_SLOPE: f64 = 0.4;
/// Where a passage is stretched or shrunk, its consonants and breaths are left out of it as long as
/// its vowels and silences can take it all without going past these slopes: stretched noise never
/// sounds quite like the consonant it was, while a vowel only repeats or drops a few periods. Past
/// them, the consonants take their share.
const SPARING_MIN_SLOPE: f64 = 0.6;
const SPARING_MAX_SLOPE: f64 = 1.6;
/// The zone that absorbs an offset reaches past the consonants and breaths it meets, to find vowels
/// or silence to stretch instead, over this duration at most.
const SPARING_REACH_SECONDS: f32 = 0.25;
/// The level of a retuned passage is compared with the take over this many periods on each side.
const LEVEL_PERIODS: f32 = 3.0;
/// Largest correction of the level of a retuned passage, as a ratio, up or down.
const MAX_LEVEL_GAIN: f32 = 4.0;
/// Maximum transposition of a note moved by hand, in semitones.
pub const MAX_SHIFT: f32 = 12.0;
/// Largest shift a note can hold once the whole take is transposed: an octave, plus the correction
/// of up to a semitone the note may already carry.
pub const MAX_TOTAL_SHIFT: f32 = MAX_SHIFT + 1.0;
/// Below this frequency ratio (three semitones down), whole grains of the voice laid further apart
/// leave audible gaps between them: the grains are then cut out of the excitation of the voice
/// instead, and its resonances are put back afterwards. See [`crate::tract`].
const TRACT_BELOW: f32 = 0.841;
/// How much of the way the resonances follow the pitch below that ratio, in the exponent: an octave
/// down, they come 25 % lower. A voice that sings an octave lower comes from a longer throat; with
/// the resonances left where they were, it is a small throat with slow vocal folds that is heard,
/// which sounds like a hoarse old voice.
const TIMBRE_FOLLOWS: f32 = 0.553;
/// Where the take is moved without being stretched, a grain that has no pitch recovers the distance
/// to its exact place by up to this share of the period at each step: nothing is heard of it, and
/// the grains are in place when the note starts.
const SETTLE: f64 = 0.25;
/// A grain that has a pitch is not moved, since that would bend the pitch for an instant: where the
/// take is not stretched, each grain simply takes the mark after the previous one, as long as it is
/// closer to its place than this share of the period.
const FOLLOW_WITHIN: f64 = 0.75;
/// Number of periods, on each side, over which the take must be moved without stretching for the
/// grains to settle.
const SETTLE_PERIODS: f32 = 4.0;
/// Unvoiced grains are scattered around their source by up to this many periods, so that stretched
/// noise does not repeat.
const SCATTER_PERIODS: f32 = 1.5;
/// The scattering is complete once the time map departs from plain playback by one part in this
/// many.
const SCATTER_ONSET: f32 = 4.0;
/// The drift of a note is the moving average of its curve over this duration; what oscillates
/// faster is its vibrato.
const DRIFT_WINDOW_SECONDS: f32 = 0.25;
/// Maximum correction of the shape of a note, so that an isolated detection error does not cause an
/// audible jump.
const MAX_RESHAPE: f32 = 3.0;

/// Where two notes follow each other without a silence and are not moved by the same interval,
/// the transposition glides from one interval to the other over this duration, centred on their
/// boundary. Stepping from one to the other within a frame bends the slide the voice made between
/// the two notes into a jump, which is the sound of an automatic tuner.
pub const JOIN_GLIDE_SECONDS: f32 = 0.040;
/// The glide never reaches further into a note than this share of its length: a short note keeps
/// most of its length at its own pitch.
pub const JOIN_GLIDE_SHARE: f32 = 0.25;
/// Smallest step, in semitones, worth a glide: a hundredth of a cent is far below what is heard.
const JOIN_GLIDE_LEAST: f32 = 1.0e-4;

/// Smooths the change of pitch, frame by frame, across the joins of the notes of a group; see
/// [`JOIN_GLIDE_SECONDS`]. `notes` gives the frames of each note in `change`. Two notes moved by
/// the same interval are left exactly as they are, and so are notes far enough apart for the
/// change to glide for at least as long between them already.
fn glide_joins(change: &mut [f32], notes: &[Range<usize>], frames_per_second: f32) {
    let original = change.to_vec();
    for pair in notes.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        if before.is_empty() || after.is_empty() || after.start < before.end || after.end > change.len() {
            continue;
        }
        let shorter = before.len().min(after.len()) as f32;
        let half = (JOIN_GLIDE_SECONDS * frames_per_second / 2.0).min(JOIN_GLIDE_SHARE * shorter);
        // The last frame of one note and the first of the next, and how far apart they are.
        let (last, first) = (before.end - 1, after.start);
        if (first - last) as f32 >= 2.0 * half {
            continue;
        }
        let (left, right) = (original[last], original[first]);
        // No step to smooth: the notes are left exactly as they are, a take transposed whole
        // included (its notes differ by the rounding of their curves at most).
        if (left - right).abs() < JOIN_GLIDE_LEAST {
            continue;
        }
        let centre = (last + first) as f32 / 2.0;
        let from = (centre - half).ceil().max(before.start as f32) as usize;
        let to = ((centre + half).floor() as usize).min(after.end - 1);
        for frame in from..=to {
            let along = ((frame as f32 - (centre - half)) / (2.0 * half)).clamp(0.0, 1.0);
            let weight = 0.5 - 0.5 * (std::f32::consts::PI * along).cos();
            // Each note keeps its own curve on its side, and holds its last value on the other.
            let leaving = if frame <= last { original[frame] } else { left };
            let entering = if frame >= first { original[frame] } else { right };
            change[frame] = leaving + (entering - leaving) * weight;
        }
    }
}

/// What the user did to a note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEdit {
    /// Transposition, in semitones.
    pub shift: f32,
    /// Share of the slow drift that is kept: 1 = unchanged, 0 = perfectly steady note.
    pub drift: f32,
    /// Share of the vibrato that is kept: 1 = unchanged, 0 = none.
    pub vibrato: f32,
    /// Time offset, in seconds: positive = later.
    pub time: f32,
    /// How a note taken far down sounds; these change nothing by themselves. How far its
    /// resonances follow its pitch, and how loud its breath is laid: 1 = as tuned by ear on a
    /// real voice, 0 = not at all, up to [`MAX_TONE`].
    pub timbre: f32,
    pub breath: f32,
}

/// Highest setting of the timbre and of the breath of a note.
pub const MAX_TONE: f32 = 2.0;

impl NoteEdit {
    pub const NONE: NoteEdit = NoteEdit {
        shift: 0.0,
        drift: 1.0,
        vibrato: 1.0,
        time: 0.0,
        timbre: 1.0,
        breath: 1.0,
    };

    /// True if the note is heard as it was sung. Its timbre and breath settings do not count:
    /// they only say how a transposition sounds.
    pub fn is_none(&self) -> bool {
        Self {
            timbre: 1.0,
            breath: 1.0,
            ..*self
        } == Self::NONE
    }

    /// True if the note sounds as tuned by ear: the timbre and the breath were left alone.
    pub fn default_tone(&self) -> bool {
        self.timbre == 1.0 && self.breath == 1.0
    }

    /// True if the timbre and the breath of the note are heard: it goes far enough down for its
    /// resonances and its breath to be told apart from its pulses.
    pub fn deep(&self) -> bool {
        2.0f32.powf(self.shift / 12.0) < TRACT_BELOW
    }

    /// True if the shape of the curve is changed, not just its pitch.
    pub fn reshapes(&self) -> bool {
        self.drift != 1.0 || self.vibrato != 1.0
    }
}

/// Pitch curve of a note, frame by frame; frames without a pitch take the note's.
fn source_curve(analysis: &Analysis, note: &Note) -> Vec<f32> {
    analysis.pitch[note.start..note.end]
        .iter()
        .map(|&pitch| if pitch.is_nan() { note.pitch } else { pitch })
        .collect()
}

/// Target pitch curve of a note after editing, frame by frame. The original curve is split into
/// central pitch, slow drift and vibrato; each is scaled separately.
pub fn target_curve(analysis: &Analysis, note: &Note, edit: NoteEdit) -> Vec<f32> {
    let source = source_curve(analysis, note);
    if !edit.reshapes() {
        return source.iter().map(|pitch| pitch + edit.shift).collect();
    }
    let frames_per_second = analysis.sample_rate / analysis.hop.max(1) as f32;
    let half = ((DRIFT_WINDOW_SECONDS * frames_per_second / 2.0).round() as usize).max(1);
    // Two moving averages in a row: a single one would let part of the vibrato through when the
    // window does not cover a whole number of its periods.
    let deviation: Vec<f32> = source.iter().map(|pitch| pitch - note.pitch).collect();
    let drift = moving_average(&moving_average(&deviation, half), half);
    (0..source.len())
        .map(|index| {
            let vibrato = deviation[index] - drift[index];
            let reshape = (edit.drift - 1.0) * drift[index] + (edit.vibrato - 1.0) * vibrato;
            source[index] + edit.shift + reshape.clamp(-MAX_RESHAPE, MAX_RESHAPE)
        })
        .collect()
}

/// Moving average over `2 * half + 1` values, shortened at the edges.
fn moving_average(values: &[f32], half: usize) -> Vec<f32> {
    let mut cumulative = Vec::with_capacity(values.len() + 1);
    cumulative.push(0.0f64);
    for &value in values {
        cumulative.push(cumulative.last().unwrap() + value as f64);
    }
    (0..values.len())
        .map(|index| {
            let from = index.saturating_sub(half);
            let to = (index + half + 1).min(values.len());
            ((cumulative[to] - cumulative[from]) / (to - from) as f64) as f32
        })
        .collect()
}

/// A group of transposed notes, fades and return to the original included.
#[derive(Clone, Debug)]
pub struct Segment {
    /// Position of the first sample in the take.
    pub start: usize,
    /// One signal per channel of the take, all of the same length.
    pub channels: Vec<Vec<f32>>,
}

impl Segment {
    pub fn len(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub fn fade_len(sample_rate: f32) -> usize {
    ((sample_rate * FADE_SECONDS) as usize).max(2)
}

fn landing_len(sample_rate: f32) -> usize {
    (sample_rate * LANDING_SECONDS) as usize
}

/// Extent of a note in samples.
pub fn note_span(analysis: &Analysis, note: &Note) -> (usize, usize) {
    let end = (note.end * analysis.hop).min(analysis.n_samples);
    ((note.start * analysis.hop).min(end), end)
}

/// True if note `index` and the next one are tied: they are close, or all that separates them is a
/// consonant or a breath, with less than the tying distance of vowel and silence around it. Tied
/// notes share their boundary, so a time shift lengthens one and shortens the other instead of
/// stretching what lies between them.
pub fn tied(analysis: &Analysis, index: usize) -> bool {
    let (Some(note), Some(next)) = (analysis.notes.get(index), analysis.notes.get(index + 1)) else {
        return false;
    };
    let seconds = |frames: usize| analysis.frame_time(frames);
    let gap = next.start.saturating_sub(note.end);
    let other = (note.end..next.start)
        .filter(|&frame| !analysis.is_noise(frame))
        .count();
    seconds(gap) < TIED_SECONDS || (seconds(gap) < TIED_BY_NOISE_SECONDS && seconds(other) < TIED_SECONDS)
}

/// Map between the time of the take ("input") and the time after the notes are shifted ("output"),
/// in samples. Piecewise linear, increasing, and equal to the identity wherever no note was
/// shifted.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeMap {
    /// Sorted (input, output) points; the first is (0, 0), the last (end, end).
    points: Vec<(f64, f64)>,
}

impl TimeMap {
    /// Builds the map from the offset of each note.
    ///
    /// A shifted note carries with it a short moment before its start and after its end; the offset
    /// is absorbed further away, in a zone that stretches or shrinks. Two notes that touch share
    /// their boundary: it follows the offset of the second one if it has one, otherwise that of the
    /// first. A tied note therefore moves whole, lengthening one neighbour and shortening the
    /// other.
    pub fn new(analysis: &Analysis, edits: &[NoteEdit]) -> Self {
        let end = analysis.n_samples as f64;
        let mut points: Vec<(f64, f64)> = vec![(0.0, 0.0)];
        // Points where the map must stay the identity do not move when the minimum slope is
        // enforced.
        let mut fixed = vec![true];
        let count = analysis.notes.len().min(edits.len());
        {
            let rate = analysis.sample_rate as f64;
            let carry = CARRY_SECONDS as f64 * rate;
            let stretch = |offset: f64| (STRETCH_SECONDS as f64 * rate).max(2.0 * offset.abs());
            // Length of the zone that absorbs an offset before or after `input`: what a plain zone
            // would be, plus the consonants and breaths it holds, so that there is as much left to
            // stretch once they are spared.
            let hop = analysis.hop.max(1) as f64;
            let zone = |input: f64, offset: f64, backwards: bool| -> f64 {
                let wanted = stretch(offset);
                let most = wanted + SPARING_REACH_SECONDS as f64 * rate;
                let (mut length, mut noise) = (0.0, 0.0);
                while length - noise < wanted && length < most {
                    let position = if backwards {
                        input - length - hop / 2.0
                    } else {
                        input + length + hop / 2.0
                    };
                    if position < 0.0 || position > end {
                        break;
                    }
                    if analysis.is_noise((position / hop + 0.5).floor() as usize) {
                        noise += hop;
                    }
                    length += hop;
                }
                wanted + noise
            };
            let offset =
                |index: usize| (edits[index].time.clamp(-MAX_TIME_SHIFT, MAX_TIME_SHIFT) as f64 * rate).round();
            let span = |index: usize| {
                let (start, end) = note_span(analysis, &analysis.notes[index]);
                (start as f64, end as f64)
            };
            // Tied notes only have one point between them, halfway.
            let tied = |index: usize| index + 1 < count && tied(analysis, index);
            // A shifted note carries a moment before and after it, unless the gap to its neighbour
            // is too short to absorb the difference of their offsets gently: the carried moment
            // then shrinks, down to nothing, to leave the gap room to stretch.
            let carried = |index: usize| -> f64 {
                let gap = span(index + 1).0 - span(index).1;
                let (this, next) = (offset(index), offset(index + 1));
                let room = gap - 2.0 * (next - this).abs();
                let sides = if this != 0.0 && next != 0.0 { 2.0 } else { 1.0 };
                (room / sides).clamp(0.0, carry)
            };
            let carry_before = |index: usize| if index == 0 { carry } else { carried(index - 1) };
            let carry_after = |index: usize| if index + 1 < count { carried(index) } else { carry };
            let mut push = |input: f64, output: f64, is_fixed: bool, points: &mut Vec<(f64, f64)>| {
                let input = input.clamp(0.0, end);
                if input > points.last().unwrap().0 {
                    points.push((input, output));
                    fixed.push(is_fixed);
                }
            };

            for index in 0..count {
                let (start, stop) = span(index);
                let moved = offset(index);
                if index == 0 || !tied(index - 1) {
                    // A note that does not move is anchored exactly at its start.
                    let input = if moved == 0.0 {
                        start
                    } else {
                        start - carry_before(index)
                    };
                    if moved != 0.0 {
                        let before = input - zone(input, moved, true);
                        push(before, before, true, &mut points);
                    }
                    push(input, input + moved, moved == 0.0, &mut points);
                }
                if tied(index) {
                    let (next_start, _) = span(index + 1);
                    let input = (stop + next_start) / 2.0;
                    // The boundary follows the next note if it is shifted, otherwise this one: a
                    // tied note therefore moves whole, at the expense of its neighbours.
                    let next = offset(index + 1);
                    let follow = if next != 0.0 { next } else { moved };
                    push(input, input + follow, follow == 0.0, &mut points);
                } else {
                    let input = if moved == 0.0 { stop } else { stop + carry_after(index) };
                    push(input, input + moved, moved == 0.0, &mut points);
                    if moved != 0.0 {
                        // The absorption zone must not overlap that of the next note.
                        let limit = if index + 1 < count {
                            let next = offset(index + 1);
                            let next_input = if next == 0.0 {
                                span(index + 1).0
                            } else {
                                span(index + 1).0 - carry_before(index + 1)
                            };
                            if next == 0.0 {
                                next_input
                            } else {
                                next_input - zone(next_input, next, true)
                            }
                        } else {
                            end
                        };
                        let resume = input + zone(input, moved, false);
                        if resume <= limit {
                            push(resume, resume, true, &mut points);
                        }
                    }
                }
            }
            drop(push);
        }
        if points.last().unwrap().0 < end {
            points.push((end, end));
            fixed.push(true);
        } else {
            *points.last_mut().unwrap() = (end, end);
            *fixed.last_mut().unwrap() = true;
        }

        // Minimum slope: push to the right what is too tight, then pull back to the left what would
        // go past a fixed point.
        for index in 1..points.len() {
            if !fixed[index] {
                let least = points[index - 1].1 + MIN_SLOPE * (points[index].0 - points[index - 1].0);
                points[index].1 = points[index].1.max(least);
            }
        }
        for index in (0..points.len() - 1).rev() {
            if !fixed[index] {
                let most = points[index + 1].1 - MIN_SLOPE * (points[index + 1].0 - points[index].0);
                points[index].1 = points[index].1.min(most);
            }
        }
        Self {
            points: spare_noise(analysis, points),
        }
    }

    pub fn is_identity(&self) -> bool {
        self.points.iter().all(|&(input, output)| input == output)
    }

    fn interpolate(&self, value: f64, from: fn(&(f64, f64)) -> f64, to: fn(&(f64, f64)) -> f64) -> f64 {
        let after = self.points.partition_point(|point| from(point) <= value);
        if after == 0 || after == self.points.len() {
            return value;
        }
        let (a, b) = (&self.points[after - 1], &self.points[after]);
        let width = from(b) - from(a);
        if width <= 0.0 {
            return to(a);
        }
        to(a) + (to(b) - to(a)) * (value - from(a)) / width
    }

    /// Where an instant of the take ends up after shifting (in samples).
    pub fn forward(&self, input: f64) -> f64 {
        self.interpolate(input, |point| point.0, |point| point.1)
    }

    /// Which instant of the take what is heard at a given instant comes from (in samples).
    pub fn inverse(&self, output: f64) -> f64 {
        self.interpolate(output, |point| point.1, |point| point.0)
    }

    /// Like [`forward`](Self::forward), in seconds.
    pub fn forward_seconds(&self, sample_rate: f32, seconds: f32) -> f32 {
        (self.forward(seconds as f64 * sample_rate as f64) / sample_rate as f64) as f32
    }

    /// Like [`inverse`](Self::inverse), in seconds.
    pub fn inverse_seconds(&self, sample_rate: f32, seconds: f32) -> f32 {
        (self.inverse(seconds as f64 * sample_rate as f64) / sample_rate as f64) as f32
    }

    /// Intervals of at least `least` samples where the map is the identity.
    fn identity_spans(&self, least: f64) -> Vec<(f64, f64)> {
        self.points
            .windows(2)
            .filter(|pair| pair[0].0 == pair[0].1 && pair[1].0 == pair[1].1 && pair[1].0 - pair[0].0 >= least)
            .map(|pair| (pair[0].0, pair[1].0))
            .collect()
    }
}

/// Inside every stretched or shrunk interval of a time map, moves the stretch away from the frames
/// that hold a consonant or a breath, towards the vowels and the silences. The ends of the interval
/// stay where they are.
fn spare_noise(analysis: &Analysis, points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let hop = analysis.hop.max(1) as f64;
    let mut spared = Vec::with_capacity(points.len());
    spared.push(points[0]);
    for pair in points.windows(2) {
        let ((from, from_output), (to, to_output)) = (pair[0], pair[1]);
        let extra = (to_output - from_output) - (to - from);
        if extra != 0.0 {
            // The interval, cut where it goes from noise to something else (frame `i` covers half a
            // hop on each side of sample `i * hop`): the end of each piece and whether it is noise.
            let mut pieces: Vec<(f64, bool)> = Vec::new();
            let mut lengths = [0.0f64; 2];
            let mut start = from;
            let mut frame = (from / hop + 0.5).floor() as usize;
            while start < to {
                let end = ((frame as f64 + 0.5) * hop).min(to);
                let noise = analysis.is_noise(frame);
                if end > start {
                    lengths[noise as usize] += end - start;
                    match pieces.last_mut() {
                        Some(last) if last.1 == noise => last.0 = end,
                        _ => pieces.push((end, noise)),
                    }
                    start = end;
                }
                frame += 1;
            }
            let [soft, noise] = lengths;
            if soft > 0.0 && noise > 0.0 {
                let most = if extra < 0.0 {
                    1.0 - SPARING_MIN_SLOPE
                } else {
                    SPARING_MAX_SLOPE - 1.0
                };
                let share = ((extra.abs() / most - soft) / noise).clamp(0.0, 1.0);
                let total = soft + share * noise;
                let (mut input, mut output) = (from, from_output);
                for &(end, noise) in &pieces[..pieces.len() - 1] {
                    let weight = if noise { share } else { 1.0 };
                    output += (end - input) * (1.0 + extra * weight / total);
                    input = end;
                    spared.push((input, output));
                }
            }
        }
        spared.push((to, to_output));
    }
    spared
}

/// A group of notes to render in one piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Indices of the notes of the group.
    pub notes: Range<usize>,
    /// Extent in samples over which the group replaces the signal, fades included.
    pub from: usize,
    pub to: usize,
    /// Sample from which the corrected signal rejoins the original.
    landing: usize,
}

/// What has to be computed for a set of edits: the time map and the groups of notes involved.
pub struct Plan {
    pub map: TimeMap,
    pub groups: Vec<Group>,
}

/// Groups the notes that cannot be processed separately (too close, or linked by a time shift) and
/// only keeps the groups where at least one note is edited.
pub fn plan(analysis: &Analysis, edits: &[NoteEdit]) -> Plan {
    let map = TimeMap::new(analysis, edits);
    let fade = fade_len(analysis.sample_rate);
    let landing = landing_len(analysis.sample_rate);
    // To separate two groups, an untouched interval is needed between them, long enough for the
    // first one's return to the original and the second one's fade-in.
    let gap = (GROUP_GAP_SECONDS * analysis.sample_rate) as usize;
    let least = gap.max(landing + 2 * fade) as f64;
    let spans = map.identity_spans(least);
    let count = analysis.notes.len().min(edits.len());
    let span = |index: usize| note_span(analysis, &analysis.notes[index]);
    // Untouched interval between the end of note `index` and the start of the next one.
    let cut_after = |index: usize| -> Option<(f64, f64)> {
        let stop = span(index).1 as f64;
        let limit = if index + 1 < count {
            span(index + 1).0 as f64
        } else {
            analysis.n_samples as f64
        };
        spans.iter().copied().find(|&(from, to)| from >= stop && to <= limit)
    };

    let mut groups = Vec::new();
    let mut first = 0;
    // End of the untouched interval that precedes the current group.
    let mut lead = match spans.first() {
        Some(&(from, to)) if count > 0 && from == 0.0 && to <= span(0).0 as f64 => to,
        _ => 0.0,
    };
    for index in 0..count {
        let cut = cut_after(index);
        if index + 1 < count && cut.is_none() {
            continue;
        }
        let trail = cut.map_or(analysis.n_samples as f64, |(from, _)| from);
        if edits[first..=index].iter().any(|edit| !edit.is_none()) {
            groups.push(Group {
                notes: first..index + 1,
                from: (lead as usize).saturating_sub(fade),
                to: (trail as usize + landing + fade).min(analysis.n_samples),
                landing: (trail as usize).min(analysis.n_samples),
            });
        }
        first = index + 1;
        lead = cut.map_or(0.0, |(_, to)| to);
    }
    Plan { map, groups }
}

/// Transposes a single note, as a group of its own.
pub fn shift_note(analysis: &Analysis, index: usize, edit: NoteEdit) -> Segment {
    let mut edits = vec![NoteEdit::NONE; analysis.notes.len()];
    edits[index] = edit;
    let plan = plan(analysis, &edits);
    let group = plan.groups.iter().find(|group| group.notes.contains(&index));
    match group {
        Some(group) => render_group(analysis, group, &edits, &plan.map),
        None => Segment {
            start: 0,
            channels: Vec::new(),
        },
    }
}

/// Applies their edits to the notes of a group, in one piece.
pub fn render_group(analysis: &Analysis, group: &Group, edits: &[NoteEdit], map: &TimeMap) -> Segment {
    render_group_reusing(analysis, group, edits, map, true)
}

/// Like [`render_group`]. The level of the result is measured on the signal the pitch was read
/// on, which has to be transposed for that; with `reuse`, a channel that is that very signal (the
/// only channel of a mono take) is not transposed a second time. The result is the same either
/// way, sample for sample.
fn render_group_reusing(analysis: &Analysis, group: &Group, edits: &[NoteEdit], map: &TimeMap, reuse: bool) -> Segment {
    let (from, to) = (group.from, group.to);
    let notes = &analysis.notes[group.notes.clone()];
    let first_frame = notes[0].start;
    let last_note_end = notes[notes.len() - 1].end;
    let frames = (to / analysis.hop.max(1) + 2).max(last_note_end) - first_frame;

    // For each frame of the group: the original pitch, and by how many semitones to change it.
    let mut source = vec![notes[0].pitch; frames];
    let mut change = vec![0.0f32; frames];
    // 1 where the pitch of the take is edited, 0 where it is at most moved in time.
    let mut retuned = vec![0.0f32; frames];
    // The timbre and breath settings of the note each frame belongs to.
    let mut timbre = vec![1.0f32; frames];
    let mut breath = vec![1.0f32; frames];
    let mut cursor = 0;
    let mut previous_change = 0.0f32;
    let mut previous_retuned = 0.0f32;
    let mut previous_tone = (edits[group.notes.start].timbre, edits[group.notes.start].breath);
    let mut spans: Vec<Range<usize>> = Vec::with_capacity(notes.len());
    for (note, &edit) in notes.iter().zip(&edits[group.notes.clone()]) {
        let begin = note.start - first_frame;
        let note_source = source_curve(analysis, note);
        let note_target = target_curve(analysis, note, edit);
        // Between two notes, the pitch follows what was detected and the change glides from one to
        // the other.
        let entering = note_target[0] - note_source[0];
        let note_retuned = if edit.shift != 0.0 || edit.reshapes() { 1.0 } else { 0.0 };
        for frame in cursor..begin {
            let detected = analysis.pitch[first_frame + frame];
            source[frame] = if detected.is_nan() {
                source[frame.saturating_sub(1)]
            } else {
                detected
            };
            let t = (frame - cursor + 1) as f32 / (begin - cursor + 1) as f32;
            change[frame] = previous_change + (entering - previous_change) * t;
            retuned[frame] = previous_retuned + (note_retuned - previous_retuned) * t;
            timbre[frame] = previous_tone.0 + (edit.timbre - previous_tone.0) * t;
            breath[frame] = previous_tone.1 + (edit.breath - previous_tone.1) * t;
        }
        for (offset, (&pitch, &target)) in note_source.iter().zip(&note_target).enumerate() {
            source[begin + offset] = pitch;
            change[begin + offset] = target - pitch;
            retuned[begin + offset] = note_retuned;
            timbre[begin + offset] = edit.timbre;
            breath[begin + offset] = edit.breath;
        }
        cursor = begin + note_source.len();
        spans.push(begin..cursor);
        previous_change = change[cursor - 1];
        previous_retuned = note_retuned;
        previous_tone = (edit.timbre, edit.breath);
    }
    // From one tied note to the next, the change glides instead of stepping.
    glide_joins(&mut change, &spans, analysis.sample_rate / analysis.hop.max(1) as f32);
    // After the last note, the change fades out during the return to the original.
    let landing_frames = (landing_len(analysis.sample_rate) / analysis.hop.max(1)).max(1);
    for frame in cursor..frames {
        let detected = analysis.pitch.get(first_frame + frame).copied().unwrap_or(f32::NAN);
        source[frame] = if detected.is_nan() { source[frame - 1] } else { detected };
        let t = (frame - cursor + 1) as f32 / landing_frames as f32;
        change[frame] = previous_change * (1.0 - t).max(0.0);
        retuned[frame] = previous_retuned * (1.0 - t).max(0.0);
        timbre[frame] = previous_tone.0;
        breath[frame] = previous_tone.1;
    }

    // Reads a curve at a given sample, interpolated between frames (frame `i` is centred on sample
    // `i * hop`).
    let read = |curve: &[f32], sample: usize| -> f32 {
        let position = (sample as f32 / analysis.hop as f32 - first_frame as f32).clamp(0.0, (curve.len() - 1) as f32);
        let index = (position as usize).min(curve.len() - 1);
        let next = (index + 1).min(curve.len() - 1);
        curve[index] + (curve[next] - curve[index]) * (position - index as f32)
    };
    let period_at = |sample: usize| analysis.sample_rate / midi_to_hz(read(&source, sample));
    let ratio_at = |sample: usize| {
        let semitones = read(&change, sample);
        let ratio = 2.0f32.powf(semitones.clamp(-MAX_TOTAL_SHIFT - MAX_RESHAPE, MAX_TOTAL_SHIFT + MAX_RESHAPE) / 12.0);
        (ratio, read(&retuned, sample))
    };
    let tone_at = |sample: usize| {
        (
            read(&timbre, sample).clamp(0.0, MAX_TONE),
            read(&breath, sample).clamp(0.0, MAX_TONE),
        )
    };
    let landing = Landing {
        start: group.landing.min(to),
        len: landing_len(analysis.sample_rate).max(1),
    };
    let source_of = |output: f64| map.inverse(output);
    let voiced_at = |sample: usize| {
        let frame = (sample + analysis.hop / 2) / analysis.hop.max(1);
        analysis.pitch.get(frame).is_some_and(|pitch| !pitch.is_nan())
    };
    // The grains are placed once, on the mono mix the pitch was detected on, then every channel is
    // cut and laid back at the same places: the channels stay in phase with each other, and the
    // stereo image is the one of the take.
    let grains = place_grains(
        &analysis.samples,
        from,
        to,
        &ratio_at,
        &tone_at,
        &period_at,
        &source_of,
        &voiced_at,
        Some(landing),
        Some(analysis.sample_rate),
    );
    Segment {
        start: from,
        channels: analysis
            .channels()
            .into_iter()
            .map(|channel| match &grains {
                // The same slice as the one the grains were placed on, not just the same values.
                Some(grains) if reuse && std::ptr::eq(channel, analysis.samples.as_slice()) => {
                    grains.lay_source(channel)
                }
                Some(grains) => grains.lay(channel),
                None => channel[from..to].to_vec(),
            })
            .collect(),
    }
}

fn midi_to_hz(midi: f32) -> f32 {
    440.0 * 2.0f32.powf((midi - 69.0) / 12.0)
}

/// Zone of return to the original: from `start`, the grains are gradually put back where they were
/// taken, so that after `len` samples the result is the original.
#[derive(Clone, Copy)]
pub struct Landing {
    pub start: usize,
    pub len: usize,
}

/// Transposes `samples[from..to]`. Around a position of the take, `ratio_at` gives the wanted
/// frequency ratio, along with how much the pitch is edited there (from 0, not at all, to 1), and
/// `period_at` the original period, in samples. `source_of` tells which
/// position of the take what should be heard at a given position comes from: the identity when
/// nothing is shifted in time. `voiced_at` tells whether the take has a pitch at a position.
///
/// Voiced grains are taken on the pitch marks, so that repeating or skipping one keeps the phase.
/// Where the take has no pitch (consonants, breaths), repeating a grain at regular intervals would
/// turn the noise into a buzz: those grains are read straight from the place the time map points
/// to, and scattered around it when the map stretches or shrinks.
#[allow(clippy::too_many_arguments)]
pub fn shift_segment(
    samples: &[f32],
    from: usize,
    to: usize,
    ratio_at: &dyn Fn(usize) -> (f32, f32),
    period_at: &dyn Fn(usize) -> f32,
    source_of: &dyn Fn(f64) -> f64,
    voiced_at: &dyn Fn(usize) -> bool,
    landing: Option<Landing>,
) -> Vec<f32> {
    match place_grains(
        samples,
        from,
        to,
        ratio_at,
        &|_| (1.0, 1.0),
        period_at,
        source_of,
        voiced_at,
        landing,
        None,
    ) {
        Some(grains) => grains.lay_source(samples),
        None => samples[from..to].to_vec(),
    }
}

/// A grain: the two periods of the take around `centre`, laid back around `position`. Positions
/// are kept in double precision: in single precision they would be rounded to a quarter of a sample
/// after 45 seconds of take at 48 kHz, and to a whole sample after three minutes, which blurs the
/// top of the spectrum.
struct Grain {
    position: f64,
    centre: f64,
    period: f32,
}

/// Where the grains of `from..to` are taken and laid back. Nothing here depends on the channel:
/// the same grains serve all the channels of a take.
struct Grains {
    from: usize,
    to: usize,
    grains: Vec<Grain>,
    /// For each sample, what the sum of the grains is divided by; zero where no grain lands.
    scale: Vec<f32>,
    /// For each sample, the gain that gives a retuned passage the level it had in the take.
    gain: Vec<f32>,
    /// The transposed passage of the signal the grains were placed on, before any gain: it was
    /// computed to measure that gain, and is kept for [`Grains::lay_source`].
    source: Vec<f32>,
    /// For each sample, the share of the result in what is heard; the rest is the take as it was.
    blend: Vec<f32>,
    /// Set where the pitch goes far down: the resonances of the passage, and for each sample the
    /// position of the take whose resonances are heard there, and what their frequencies are
    /// multiplied by.
    tract: Option<(Tract, Timbre, Breath)>,
}

/// The breath of a voice: what its excitation holds besides the pulses that come back period after
/// period. Laid further apart with the pulses, it would be heard in bursts at the new pitch; it is
/// laid on its own instead, as steadily as it was.
struct Breath {
    /// The pitch marks of the passage, and for each whether the voice is steady around it: only
    /// there can a period be told from the next.
    marks: Vec<usize>,
    steady: Vec<bool>,
    /// For each sample of the stretch the resonances were estimated over, the share of the breath
    /// that is told apart.
    share: Vec<f32>,
    /// What the breath is multiplied by when it is laid back, every `step` samples of that
    /// stretch.
    level: Vec<f32>,
    step: usize,
    /// For each sample of the passage, the position of the take heard there.
    origin: Vec<f64>,
    seed: u32,
}

/// What the breath is multiplied by when it is laid back, at its default setting. Left at its own level under pulses that
/// come half as often, it is too faint for the voice to stop sounding like a machine on held
/// notes; this is the amount preferred by ear on a real take.
const BREATH_GAIN: f32 = 1.8;
/// Half the length of the grains the breath is laid in.
const BREATH_GRAIN: usize = 64;

impl Breath {
    /// Takes the breath out of an excitation that starts at sample `start` of the take, and
    /// returns it. What comes back in each period is the mean of three periods in a row; the
    /// breath is what a period holds besides.
    fn split(&self, excitation: &mut [f32], start: usize) -> Vec<f32> {
        let mut noise = vec![0.0f32; excitation.len()];
        let read = |position: isize| -> f32 {
            let local = position - start as isize;
            if local >= 0 && (local as usize) < excitation.len() {
                excitation[local as usize]
            } else {
                0.0
            }
        };
        // The mean period around mark `index`, read `offset` samples from the mark.
        let mean = |index: usize, offset: isize| -> f32 {
            (index - 1..=index + 1)
                .map(|near| read(self.marks[near] as isize + offset))
                .sum::<f32>()
                / 3.0
        };
        for index in 0..self.marks.len().saturating_sub(1) {
            if !(self.steady[index] && self.steady[index + 1]) {
                continue;
            }
            let (a, b) = (self.marks[index], self.marks[index + 1]);
            for position in a..b {
                if position < start || position - start >= noise.len() {
                    continue;
                }
                let along = (position - a) as f32 / (b - a) as f32;
                let later = 0.5 - 0.5 * (std::f32::consts::PI * along).cos();
                let periodic = (1.0 - later) * mean(index, (position - a) as isize)
                    + later * mean(index + 1, position as isize - b as isize);
                let local = position - start;
                noise[local] = (excitation[local] - periodic) * self.share[local.min(self.share.len() - 1)];
            }
        }
        for (local, (sample, noise)) in excitation.iter_mut().zip(&mut noise).enumerate() {
            *sample -= *noise;
            let (index, along) = (local / self.step, (local % self.step) as f32 / self.step as f32);
            let last = self.level.len().saturating_sub(1);
            let (a, b) = (self.level[index.min(last)], self.level[(index + 1).min(last)]);
            *noise *= a + (b - a) * along;
        }
        noise
    }

    /// Adds the breath to the excitation laid for the passage. It is laid in short grains,
    /// each taken a little before or after its place: what is left in it of the periods of the
    /// take is not heard as a pitch any more.
    fn lay(&self, noise: &[f32], start: usize, laid: &mut [f32]) {
        let length = laid.len().min(self.origin.len());
        if length == 0 {
            return;
        }
        let half = BREATH_GRAIN as isize;
        let mut random = self.seed;
        let mut nearest = 0;
        let mut centre = 0;
        while centre < length + BREATH_GRAIN {
            let source = self.origin[centre.min(length - 1)] + (centre as f64 - centre.min(length - 1) as f64);
            while nearest + 1 < self.marks.len() && (self.marks[nearest + 1] as f64) < source {
                nearest += 1;
            }
            let period = if nearest + 1 < self.marks.len() {
                (self.marks[nearest + 1] - self.marks[nearest]) as f32
            } else {
                0.0
            };
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let draw = (random >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
            let taken = (source + (SCATTER_PERIODS * period * draw) as f64).round() as isize - start as isize;
            for k in -half..half {
                let at = centre as isize + k;
                let read = taken + k;
                if at < 0 || at as usize >= length || read < 0 || read as usize >= noise.len() {
                    continue;
                }
                // Grains unrelated to each other add up in power: with this window the power
                // stays what it was.
                let window = (std::f32::consts::FRAC_PI_2 * k as f32 / half as f32).cos();
                laid[at as usize] += window * noise[read as usize];
            }
            centre += BREATH_GRAIN;
        }
    }
}

impl Grains {
    /// Cuts the grains out of a channel of the take and lays them back.
    fn lay(&self, samples: &[f32]) -> Vec<f32> {
        self.blend(samples, &self.shifted(samples))
    }

    /// Like [`lay`](Self::lay), for the signal the grains were placed on: its transposed passage
    /// is already there.
    fn lay_source(&self, samples: &[f32]) -> Vec<f32> {
        self.blend(samples, &self.source)
    }

    /// The transposed passage at its level, blended with the take where no grain lands.
    fn blend(&self, samples: &[f32], shifted: &[f32]) -> Vec<f32> {
        (0..self.to - self.from)
            .map(|i| {
                let dry = samples[self.from + i];
                dry + self.blend[i] * (shifted[i] * self.gain[i] - dry)
            })
            .collect()
    }

    /// The transposed passage of a channel, before any gain.
    fn shifted(&self, samples: &[f32]) -> Vec<f32> {
        let Some((tract, timbre, breath)) = &self.tract else {
            return self.overlap(&|i| {
                if i >= 0 && (i as usize) < samples.len() {
                    samples[i as usize]
                } else {
                    0.0
                }
            });
        };
        // Far down, the grains are cut out of the excitation, and the resonances put back on the
        // result: each pulse rings on its own, however far the next one is.
        let mut excitation = tract.excitation(samples);
        let start = tract.start as isize;
        // The breath of the voice is taken out first and laid on its own: cut into grains with the
        // pulses, it would stop between two of them, and a voice that falls silent between its
        // pulses buzzes like a machine.
        let noise = breath.split(&mut excitation, tract.start);
        let mut laid = self.overlap(&|i| {
            if i >= start && ((i - start) as usize) < excitation.len() {
                excitation[(i - start) as usize]
            } else {
                0.0
            }
        });
        breath.lay(&noise, tract.start, &mut laid);
        tract.resonate(&laid, self.from, timbre, samples)
    }

    /// The grains of a signal, overlapped and added. `read` gives the signal at a position of the
    /// take, zero outside it.
    fn overlap(&self, read: &dyn Fn(isize) -> f32) -> Vec<f32> {
        let (from, to) = (self.from, self.to);
        let at = |position: f64| -> f32 {
            // Interpolated read.
            let floor = position.floor();
            let index = floor as isize;
            let fraction = (position - floor) as f32;
            read(index) * (1.0 - fraction) + read(index + 1) * fraction
        };
        let mut sum = vec![0.0f32; to - from];
        for grain in &self.grains {
            let reach = grain.period as f64;
            let first = (grain.position - reach).ceil().max(from as f64) as usize;
            let last = ((grain.position + reach).floor() as isize).min(to as isize - 1);
            let mut n = first;
            while (n as isize) <= last {
                let offset = n as f64 - grain.position;
                let window = 0.5 * (1.0 + (std::f32::consts::PI * offset as f32 / grain.period).cos());
                sum[n - from] += window * at(grain.centre + offset);
                n += 1;
            }
        }
        for (sum, &scale) in sum.iter_mut().zip(&self.scale) {
            *sum = if scale > 0.0 { *sum / scale } else { 0.0 };
        }
        sum
    }
}

/// Decides where the grains of `samples[from..to]` are taken and laid back; see [`shift_segment`].
/// `None` if the passage is too short to hold two pitch marks.
#[allow(clippy::too_many_arguments)]
fn place_grains(
    samples: &[f32],
    from: usize,
    to: usize,
    ratio_at: &dyn Fn(usize) -> (f32, f32),
    tone_at: &dyn Fn(usize) -> (f32, f32),
    period_at: &dyn Fn(usize) -> f32,
    source_of: &dyn Fn(f64) -> f64,
    voiced_at: &dyn Fn(usize) -> bool,
    landing: Option<Landing>,
    sample_rate: Option<f32>,
) -> Option<Grains> {
    let length = to - from;
    // Where the pitch goes far down, the grains are taken from the excitation of the voice; this
    // needs the sample rate, which a caller that only has a bare signal does not give.
    let deep = (from..to).step_by(64).any(|sample| {
        let (ratio, edited) = ratio_at(sample);
        edited > 0.5 && ratio < TRACT_BELOW
    });
    let tract = sample_rate.filter(|_| deep).map(|rate| {
        // Grains may be read as far as a note can be moved in time.
        let reach = (rate * (MAX_TIME_SHIFT + 0.1)) as usize;
        Tract::new(
            samples,
            from.saturating_sub(reach),
            (to + reach).min(samples.len()),
            rate,
        )
    });
    let marks = match &tract {
        Some(tract) => pulse_marks(tract, samples, from, to, period_at, voiced_at),
        None => pitch_marks(samples, from, to, period_at),
    };
    if marks.len() < 2 {
        return None;
    }
    let nearest_mark = |position: f64, mut index: usize| -> usize {
        while index + 1 < marks.len()
            && (marks[index + 1] as f64 - position).abs() <= (marks[index] as f64 - position).abs()
        {
            index += 1;
        }
        index
    };

    let mut grains = Vec::new();
    let mut weights = vec![0.0f32; length];
    // Scattered grains are unrelated to each other: they add up in power, not in amplitude.
    let mut squares = vec![0.0f32; length];
    let mut scattered = vec![0.0f32; length];
    // How much the pitch is edited at each sample, weighted like the grains.
    let mut retuned = vec![0.0f32; length];
    let mut random = from as u32 ^ 0x9E37_79B9;
    let mut position = marks[0] as f64;
    let mut nearest = 0;
    // Set where the grains follow the marks one by one: how far from its place the next one may be.
    let mut following: Option<f64> = None;
    let limit = *marks.last().unwrap() as f64;
    while position <= limit {
        // The grain laid here is the one that was, in the take, at the matching instant: stretching
        // amounts to repeating grains, shrinking to skipping some.
        let origin = source_of(position);
        nearest = match following {
            Some(reach) if nearest + 1 < marks.len() && (marks[nearest + 1] as f64 - origin).abs() < reach => {
                nearest + 1
            }
            _ => nearest_mark(origin, nearest),
        };
        let mark = marks[nearest];
        let period = period_at(mark).max(2.0);
        // How far the map is from plain playback around here: 0 where the take is only moved, 1
        // where it is clearly stretched or shrunk.
        let advance = ((source_of(position + period as f64) - origin) / period as f64) as f32;
        let warped = (SCATTER_ONSET * (1.0 - advance).abs()).min(1.0);
        let voiced = voiced_at(origin.max(0.0) as usize);
        let (centre, scatter) = if voiced {
            (mark as f64, 0.0)
        } else {
            let scatter = warped;
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let draw = (random >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
            (origin + (scatter * SCATTER_PERIODS * period * draw) as f64, scatter)
        };
        grains.push(Grain {
            position,
            centre,
            period,
        });
        let (ratio, edited) = ratio_at(mark);
        // A grain without a pitch is laid where it was taken: there is nothing to make up for.
        let pitched = if voiced { edited } else { 0.0 };
        let first = (position - period as f64).ceil().max(from as f64) as usize;
        let last = ((position + period as f64).floor() as isize).min(to as isize - 1);
        let mut n = first;
        while (n as isize) <= last {
            let offset = (n as f64 - position) as f32;
            let window = 0.5 * (1.0 + (std::f32::consts::PI * offset / period).cos());
            weights[n - from] += window;
            squares[n - from] += window * window;
            scattered[n - from] += window * scatter;
            retuned[n - from] += window * pitched;
            n += 1;
        }
        // The step follows the spacing the marks really have, not the detected pitch: a note that
        // is only moved keeps every irregularity of the voice, and comes out as it went in.
        let spacing = if nearest + 1 < marks.len() {
            marks[nearest + 1] - mark
        } else {
            mark - marks[nearest - 1]
        };
        // As soon as the pitch is edited, the step is the wanted period instead, which follows the
        // target curve exactly.
        let ratio = ratio.max(0.1);
        let previous = position;
        position += (spacing as f32 * (1.0 - edited) + period / ratio * edited) as f64;
        // Where the take is only moved, the grains settle where the map sends their marks: the
        // passage then comes out sample for sample, instead of hovering between two marks and
        // repeating or skipping a grain now and then. They do so in a consonant or a silence, where
        // it cannot be heard. Inside a note they keep their distance and follow the marks one by
        // one, which gives the same passage, at most a fraction of a period early or late.
        // This must only happen where the map has a slope of exactly one, or it would turn a slight
        // stretch into a change of pitch: the slope is measured over several periods, to the
        // sample.
        let reach = (SETTLE_PERIODS * period) as f64;
        let covered = source_of(position + reach) - source_of(position - reach);
        let unstretched = (covered - 2.0 * reach).abs() < 1.5;
        following = (unstretched && voiced && edited == 0.0).then_some(FOLLOW_WITHIN * period as f64);
        if unstretched && !voiced {
            let most = SETTLE * period as f64;
            position += (mark as f64 - origin).clamp(-most, most) * (1.0 - edited) as f64;
        }
        position = position.max(previous + 1.0);
        if let Some(landing) = landing {
            if position >= landing.start as f64 {
                // The next grain is pulled towards the place it was taken from, more and more
                // firmly: at the end of the zone, it is exactly there.
                let pull = ((position - landing.start as f64) / landing.len as f64).clamp(0.0, 1.0);
                let home = marks[nearest_mark(position, nearest)] as f64;
                position += (home - position) * pull;
                position = position.max(previous + 1.0);
            }
        }
    }

    for i in 0..length {
        retuned[i] = if weights[i] > 1.0e-6 {
            (retuned[i] / weights[i]).clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    let scale = (0..length)
        .map(|i| {
            if weights[i] > 1.0e-6 {
                let scatter = scattered[i] / weights[i];
                // Grains laid further apart than they were taken (a note moved down) leave dips
                // between them. Dividing by the sum of the windows there would undo the windows and
                // bring back the periods of the take, at its pitch: the grains are then left as
                // they are. Where the pitch is not edited, the division is what makes the passage
                // come out exactly.
                let voiced = weights[i] + (weights[i].max(1.0) - weights[i]) * retuned[i];
                voiced * (1.0 - scatter) + squares[i].sqrt() * scatter
            } else {
                0.0
            }
        })
        .collect();
    // Where no grain lands (before the first one, after the last one), the take is recovered
    // smoothly. Between the grains, however far apart, only the result is heard.
    let covered = match (grains.first(), grains.last()) {
        (Some(first), Some(last)) => first.position..=last.position,
        _ => 0.0..=0.0,
    };
    let blend = (0..length)
        .map(|i| {
            if covered.contains(&((from + i) as f64)) {
                1.0
            } else {
                (weights[i] / 0.5).min(1.0)
            }
        })
        .collect();
    let mut grains = Grains {
        from,
        to,
        grains,
        scale,
        gain: vec![1.0; length],
        source: Vec::new(),
        blend,
        tract: tract.map(|tract| {
            let origin: Vec<f64> = (0..length).map(|i| source_of((from + i) as f64)).collect();
            // The timbre follows the pitch part of the way; it is worked out every few samples
            // and glides in between.
            const STEP: usize = 32;
            let coarse: Vec<f32> = (0..length / STEP + 2)
                .map(|step| {
                    let at = origin[(step * STEP).min(length - 1)].round().max(0.0) as usize;
                    let (ratio, edited) = ratio_at(at);
                    let timbre = (ratio / TRACT_BELOW).min(1.0).powf(TIMBRE_FOLLOWS * tone_at(at).0);
                    1.0 + (timbre - 1.0) * edited
                })
                .collect();
            let timbre = (0..length)
                .map(|i| {
                    let share = (i % STEP) as f32 / STEP as f32;
                    coarse[i / STEP] + (coarse[i / STEP + 1] - coarse[i / STEP]) * share
                })
                .collect();
            // How much of the breath is told apart from the pulses, at each sample of the take:
            // all of it where the pitch goes far down, none of it where the take is left alone.
            let coarse: Vec<f32> = (0..(tract.end - tract.start) / STEP + 2)
                .map(|step| {
                    let (ratio, edited) = ratio_at(tract.start + step * STEP);
                    edited * ((1.0 - ratio) / (1.0 - TRACT_BELOW)).clamp(0.0, 1.0)
                })
                .collect();
            let share = (0..tract.end - tract.start)
                .map(|i| {
                    let along = (i % STEP) as f32 / STEP as f32;
                    coarse[i / STEP] + (coarse[i / STEP + 1] - coarse[i / STEP]) * along
                })
                .collect();
            let level = (0..(tract.end - tract.start) / STEP + 2)
                .map(|step| BREATH_GAIN * tone_at(tract.start + step * STEP).1)
                .collect();
            let steady = (0..marks.len())
                .map(|index| {
                    index > 0
                        && index + 1 < marks.len()
                        && (index - 1..=index + 1).all(|near| voiced_at(marks[near]))
                        && {
                            let period = period_at(marks[index]).max(2.0);
                            let (before, after) = (
                                (marks[index] - marks[index - 1]) as f32,
                                (marks[index + 1] - marks[index]) as f32,
                            );
                            before > 0.6 * period
                                && before < 1.6 * period
                                && after > 0.6 * period
                                && after < 1.6 * period
                        }
                })
                .collect();
            let breath = Breath {
                marks: marks.clone(),
                steady,
                share,
                level,
                step: STEP,
                origin: origin.clone(),
                seed: from as u32 ^ 0x51ED_270B,
            };
            let timbre = tract.timbre(origin, timbre);
            (tract, timbre, breath)
        }),
    };
    grains.source = grains.shifted(samples);
    grains.gain = level_gain(&grains, samples, source_of, &retuned);
    Some(grains)
}

/// Gain that gives the retuned passages the level they had in the take. Grains laid closer together
/// or further apart do not add up to the same level: without it a voice gets quieter as it goes up.
/// The level is compared over a few periods, around each sample and around the place of the take it
/// comes from; passages whose pitch is not edited are left alone.
fn level_gain(grains: &Grains, samples: &[f32], source_of: &dyn Fn(f64) -> f64, retuned: &[f32]) -> Vec<f32> {
    let length = grains.to - grains.from;
    let longest = grains.grains.iter().map(|grain| grain.period).fold(2.0, f32::max);
    let half = (LEVEL_PERIODS * longest) as usize;
    let energy = |signal: &[f32]| -> Vec<f64> {
        let mut total = Vec::with_capacity(signal.len() + 1);
        total.push(0.0f64);
        for &sample in signal {
            total.push(total.last().unwrap() + (sample as f64) * (sample as f64));
        }
        total
    };
    // Mean energy of a signal around a position, from its running total.
    let mean = |total: &[f64], centre: usize| -> f64 {
        let last = total.len() - 1;
        let (first, end) = (centre.saturating_sub(half).min(last), (centre + half + 1).min(last));
        if end > first {
            (total[end] - total[first]) / (end - first) as f64
        } else {
            0.0
        }
    };
    let (after, before) = (energy(&grains.source), energy(samples));
    (0..length)
        .map(|i| {
            if retuned[i] <= 0.0 {
                return 1.0;
            }
            let origin = source_of((grains.from + i) as f64).round().max(0.0) as usize;
            let (was, is) = (mean(&before, origin), mean(&after, i));
            let gain = if was > 0.0 && is > 0.0 {
                ((was / is).sqrt() as f32).clamp(1.0 / MAX_LEVEL_GAIN, MAX_LEVEL_GAIN)
            } else {
                1.0
            };
            1.0 + (gain - 1.0) * retuned[i]
        })
        .collect()
}

/// Places one mark per period, from two periods before `from` to two periods after `to`. Each mark
/// is placed where the signal looks most like what it was at the previous mark, so that all grains
/// are taken at the same phase.
fn pitch_marks(samples: &[f32], from: usize, to: usize, period_at: &dyn Fn(usize) -> f32) -> Vec<usize> {
    let lead = (2.0 * period_at(from)) as usize;
    let begin = from.saturating_sub(lead);
    let end = (to + (2.0 * period_at(to)) as usize).min(samples.len());
    if end <= begin + 4 {
        return Vec::new();
    }

    // First mark: the peak of the first period.
    let first_period = (period_at(begin).max(2.0) as usize).min(end - begin);
    let mut mark = (begin..begin + first_period)
        .max_by(|&a, &b| samples[a].total_cmp(&samples[b]))
        .unwrap_or(begin);
    let mut marks = vec![mark];

    let read = |i: isize| {
        if i >= 0 && (i as usize) < samples.len() {
            samples[i as usize]
        } else {
            0.0
        }
    };
    loop {
        let period = period_at(mark).max(2.0);
        let expected = mark as f32 + period;
        if expected >= end as f32 {
            break;
        }
        let half = (period / 2.0) as isize;
        let slack = (period * 0.2) as isize;
        let centre = expected.round() as isize;
        let mut best = centre;
        let mut best_score = f32::NEG_INFINITY;
        for candidate in centre - slack..=centre + slack {
            let mut dot = 0.0f32;
            let mut energy = 0.0f32;
            for k in -half..=half {
                let value = read(candidate + k);
                dot += read(mark as isize + k) * value;
                energy += value * value;
            }
            if energy > 1.0e-12 {
                let score = dot / energy.sqrt();
                if score > best_score {
                    best_score = score;
                    best = candidate;
                }
            }
        }
        // Always move forward, even in a silent passage.
        mark = (best.max(mark as isize + 1)) as usize;
        if mark >= samples.len() {
            break;
        }
        marks.push(mark);
    }
    marks
}

/// Pitch marks for grains cut out of the excitation: one per period, each on the pulse of its
/// period. A grain centred between two pulses would hold half of each, and laying such grains
/// further apart would keep both, that is the pitch of the take.
fn pulse_marks(
    tract: &Tract,
    samples: &[f32],
    from: usize,
    to: usize,
    period_at: &dyn Fn(usize) -> f32,
    voiced_at: &dyn Fn(usize) -> bool,
) -> Vec<usize> {
    let start = tract.start;
    let excitation = tract.excitation(samples);
    // The marks are found on the voice itself, where one period looks most like the next; they
    // are then moved, all by about the same share of a period, onto the pulses.
    let marks: Vec<usize> = pitch_marks(samples, from, to, period_at)
        .into_iter()
        .map(|mark| mark.saturating_sub(start))
        .collect();
    // For each mark, how strong the excitation is at each place of its period, from half a period
    // before the mark to half a period after it.
    const PLACES: usize = 32;
    let level = |centre: isize, half: isize| -> f32 {
        (centre - half..=centre + half)
            .filter(|&i| i >= 0 && (i as usize) < excitation.len())
            .map(|i| excitation[i as usize].abs())
            .sum()
    };
    let profiles: Vec<Option<[f32; PLACES]>> = marks
        .iter()
        .map(|&mark| {
            if !voiced_at(mark + start) {
                return None;
            }
            let period = period_at(mark + start).max(2.0);
            let half = (period / 32.0).max(1.0) as isize;
            let mut profile = [0.0f32; PLACES];
            let mut total = 0.0;
            for (place, slot) in profile.iter_mut().enumerate() {
                let offset = (place as f32 / PLACES as f32 - 0.5) * period;
                *slot = level(mark as isize + offset.round() as isize, half);
                total += *slot;
            }
            // Every period weighs the same, loud or quiet.
            if total > 0.0 {
                profile.iter_mut().for_each(|slot| *slot /= total);
            }
            Some(profile)
        })
        .collect();
    // The marks keep their phase from one to the next, so the pulse is at about the same place in
    // neighbouring periods: the place is chosen on a dozen periods together, which sets aside the
    // ones where noise or a second, weaker pulse is louder. A place close to the previous choice is
    // preferred, so that the grains do not hop between two pulses of similar strength.
    const NEIGHBOURS: usize = 6;
    let mut moved: Vec<usize> = Vec::with_capacity(marks.len());
    let mut chosen: Option<usize> = None;
    for (index, &mark) in marks.iter().enumerate() {
        let target = if profiles[index].is_some() {
            let mut sum = [0.0f32; PLACES];
            for profile in profiles[index.saturating_sub(NEIGHBOURS)..(index + NEIGHBOURS + 1).min(profiles.len())]
                .iter()
                .flatten()
            {
                sum.iter_mut().zip(profile).for_each(|(sum, level)| *sum += level);
            }
            let score = |place: usize| {
                let near = chosen.is_some_and(|previous| {
                    let apart = place.abs_diff(previous);
                    apart.min(PLACES - apart) <= 2
                });
                sum[place] * if near { 1.25 } else { 1.0 }
            };
            let place = (0..PLACES)
                .max_by(|&a, &b| score(a).total_cmp(&score(b)))
                .unwrap_or(PLACES / 2);
            chosen = Some(place);
            let period = period_at(mark + start).max(2.0);
            // The place is refined to a fraction of a step, from how the strength is spread over
            // the steps next to it: in whole steps the pulses would come out unevenly spaced. It
            // is read on the neighbouring periods together, so it does not follow the noise of
            // each one.
            let (mut weight, mut lean) = (0.0f32, 0.0f32);
            for step in -2i32..=2 {
                let level = sum[(place as i32 + step).rem_euclid(PLACES as i32) as usize];
                weight += level;
                lean += level * step as f32;
            }
            let exact = place as f32 + if weight > 0.0 { lean / weight } else { 0.0 };
            let mut target = mark as f32 + (exact / PLACES as f32 - 0.5) * period;
            // A pulse half a period away from its mark can be reached from either side. The side
            // is the one that keeps the distance to the previous mark: otherwise two marks would
            // land on the same pulse, or one pulse would be left out.
            if let (Some(&previous), true) = (moved.last(), index > 0 && profiles[index - 1].is_some()) {
                let expected = previous as f32 + (mark - marks[index - 1]) as f32;
                if target - expected > 0.5 * period {
                    target -= period;
                } else if expected - target > 0.5 * period {
                    target += period;
                }
            }
            target.round().max(0.0) as usize
        } else {
            chosen = None;
            mark
        };
        // Marks always move forward.
        let after = moved.last().map_or(0, |&previous| previous + 1);
        moved.push(target.max(after));
    }
    // How far each mark was moved changes little from one period to the next. What does change is
    // mostly the noise of the reading, and it would be heard: marks that wander by a couple of
    // samples make the pulses come unevenly, which is what a hoarse voice does. Each move is
    // therefore replaced by the mean of the moves around it that agree with it.
    let moves: Vec<Option<f32>> = (0..marks.len())
        .map(|index| profiles[index].map(|_| moved[index] as f32 - marks[index] as f32))
        .collect();
    let mut steady: Vec<usize> = Vec::with_capacity(marks.len());
    for (index, &mark) in marks.iter().enumerate() {
        let target = match moves[index] {
            Some(own) => {
                let close = period_at(mark + start).max(2.0) / 8.0;
                let around = moves[index.saturating_sub(NEIGHBOURS)..(index + NEIGHBOURS + 1).min(moves.len())]
                    .iter()
                    .flatten()
                    .filter(|&&other| (other - own).abs() <= close);
                let (sum, count) = around.fold((0.0f32, 0u32), |(sum, count), &other| (sum + other, count + 1));
                (mark as f32 + sum / count.max(1) as f32).round().max(0.0) as usize
            }
            None => moved[index],
        };
        let after = steady.last().map_or(0, |&previous| previous + 1);
        steady.push(target.max(after));
    }
    steady.into_iter().map(|mark| mark + start).collect()
}

/// Mixes the rendered groups into the original signal. Returns the full signal, channel by channel,
/// and the ranges (sorted, disjoint) where it differs from the original; nothing if there is no
/// group.
pub fn mix(analysis: &Analysis, segments: &[&Segment]) -> (Vec<Vec<f32>>, Vec<(usize, usize)>) {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    if segments.is_empty() {
        return (Vec::new(), ranges);
    }
    let fade = fade_len(analysis.sample_rate) as f32;
    let mut wet: Vec<Vec<f32>> = analysis.channels().into_iter().map(<[f32]>::to_vec).collect();
    for segment in segments {
        let (from, to) = (segment.start, segment.start + segment.len());
        for (wet, rendered) in wet.iter_mut().zip(&segment.channels) {
            for t in from..to.min(wet.len()) {
                let weight = ((t - from).min(to - t) as f32 / fade).min(1.0);
                wet[t] += weight * (rendered[t - from] - wet[t]);
            }
        }
        match ranges.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => ranges.push((from, to)),
        }
    }
    (wet, ranges)
}

#[cfg(test)]
// The expected groups are lists of ranges, sometimes of a single one.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::analysis::{analyze, synth_melody};

    const SR: f32 = 48_000.0;

    /// The mix of a mono take, as a single signal.
    fn mix(analysis: &Analysis, segments: &[&Segment]) -> (Vec<f32>, Vec<(usize, usize)>) {
        let (mut wet, ranges) = super::mix(analysis, segments);
        (wet.pop().unwrap_or_default(), ranges)
    }

    /// Note indices of each group.
    fn groups(analysis: &Analysis, edits: &[NoteEdit]) -> Vec<Range<usize>> {
        plan(analysis, edits)
            .groups
            .into_iter()
            .map(|group| group.notes)
            .collect()
    }

    /// Extent of group number `index`.
    fn span_of(analysis: &Analysis, edits: &[NoteEdit], index: usize) -> (usize, usize) {
        let group = &plan(analysis, edits).groups[index];
        (group.from, group.to)
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Transposes the single note of a signal and analyses the result again.
    fn shifted_pitch(midi: f32, vibrato: f32, semitones: f32) -> (f32, f32, f32) {
        let samples = synth_melody(SR, &[(midi, 0.8, 0.1)], vibrato);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1);
        let note = &analysis.notes[0];
        let edit = NoteEdit {
            shift: semitones,
            ..NoteEdit::NONE
        };
        let segment = shift_note(&analysis, 0, edit);
        let (wet, ranges) = mix(&analysis, &[&segment]);
        assert_eq!(wet.len(), samples.len());
        assert_eq!(ranges, vec![span_of(&analysis, &[edit], 0)]);

        let after = analyze(&wet, SR, 0);
        assert_eq!(after.notes.len(), 1, "{:?}", after.notes);
        let (start, end) = note_span(&analysis, note);
        (
            after.notes[0].pitch - note.pitch,
            rms(&samples[start..end]),
            rms(&wet[start..end]),
        )
    }

    #[test]
    fn a_note_is_shifted_by_the_requested_interval() {
        for &(midi, semitones) in &[
            (57.0f32, 2.0f32),
            (57.0, -3.0),
            (69.0, 0.35),
            (48.0, 5.0),
            (76.0, -7.0),
            (64.0, 12.0),
        ] {
            let (moved, before, after) = shifted_pitch(midi, 0.0, semitones);
            assert!(
                (moved - semitones).abs() < 0.08,
                "{midi} {semitones:+}: moved by {moved}"
            );
            // Over a large interval, the preserved spectral envelope changes the level of this
            // four-harmonic synthetic signal: it is only checked on small ones.
            let gain = after / before;
            if semitones.abs() <= 5.0 {
                assert!((0.7..1.4).contains(&gain), "{midi} {semitones:+}: level × {gain}");
            }
        }
    }

    #[test]
    fn vibrato_survives_a_shift() {
        let (moved, ..) = shifted_pitch(62.0, 0.3, -2.0);
        assert!((moved + 2.0).abs() < 0.12, "moved by {moved}");
    }

    #[test]
    fn only_the_group_of_the_shifted_note_changes() {
        // Three notes separated by real silences: three groups.
        let samples = synth_melody(SR, &[(57.0, 0.5, 0.3), (60.0, 0.5, 0.3), (64.0, 0.5, 0.3)], 0.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3);
        let mut edits = vec![NoteEdit::NONE; 3];
        edits[1].shift = 1.0;
        assert_eq!(groups(&analysis, &edits), vec![1..2]);
        let found = plan(&analysis, &edits);
        let segment = render_group(&analysis, &found.groups[0], &edits, &found.map);
        let (wet, ranges) = mix(&analysis, &[&segment]);
        let (from, to) = ranges[0];
        assert_eq!(ranges, vec![span_of(&analysis, &edits, 0)]);
        // Without a time shift, the note keeps its extent plus fades and return.
        let (start, end) = note_span(&analysis, &analysis.notes[1]);
        let fade = fade_len(SR);
        assert_eq!((from, to), (start - fade, end + landing_len(SR) + fade));
        assert_eq!(wet[..from], samples[..from]);
        assert_eq!(wet[to..], samples[to..]);
        assert_ne!(wet[from..to], samples[from..to]);

        let after = analyze(&wet, SR, 0);
        let pitches: Vec<f32> = after.notes.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches.len(), 3, "{pitches:?}");
        assert!(
            (pitches[0] - 57.0).abs() < 0.1 && (pitches[1] - 61.0).abs() < 0.1 && (pitches[2] - 64.0).abs() < 0.1,
            "{pitches:?}"
        );
    }

    #[test]
    fn close_notes_form_one_group_and_untouched_groups_are_skipped() {
        // The first two notes touch, the third one is far away.
        let samples = synth_melody(SR, &[(57.0, 0.5, 0.0), (60.0, 0.5, 0.4), (64.0, 0.5, 0.2)], 0.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3);
        let mut edits = vec![NoteEdit::NONE; 3];
        assert!(groups(&analysis, &edits).is_empty());
        edits[0].shift = 0.3;
        assert_eq!(groups(&analysis, &edits), vec![0..2]);
        edits[2].vibrato = 0.5;
        assert_eq!(groups(&analysis, &edits), vec![0..2, 2..3]);
        let (a, b) = (span_of(&analysis, &edits, 0), span_of(&analysis, &edits, 1));
        assert!(a.1 < b.0, "{a:?} {b:?}");
    }

    /// Range (max − min) of the pitch curve in the core of the first note.
    fn pitch_spread(analysis: &Analysis) -> f32 {
        let note = &analysis.notes[0];
        let margin = (note.end - note.start) / 6;
        let body = &analysis.pitch[note.start + margin..note.end - margin];
        let lo = body.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = body.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        hi - lo
    }

    fn reshaped(samples: &[f32], edit: NoteEdit) -> (Analysis, Analysis) {
        let analysis = analyze(samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1, "{:?}", analysis.notes);
        let segment = shift_note(&analysis, 0, edit);
        let (wet, _) = mix(&analysis, &[&segment]);
        let after = analyze(&wet, SR, 0);
        assert_eq!(after.notes.len(), 1, "{:?}", after.notes);
        (analysis, after)
    }

    #[test]
    fn vibrato_can_be_reduced_or_removed() {
        let samples = synth_melody(SR, &[(62.0, 1.5, 0.1)], 0.4);
        let (before, flat) = reshaped(
            &samples,
            NoteEdit {
                vibrato: 0.0,
                ..NoteEdit::NONE
            },
        );
        let wide = pitch_spread(&before);
        assert!(wide > 0.6, "vibrato d'origine : {wide}");
        assert!(pitch_spread(&flat) < 0.15, "after removal: {}", pitch_spread(&flat));
        assert!((flat.notes[0].pitch - before.notes[0].pitch).abs() < 0.06);

        let (_, half) = reshaped(
            &samples,
            NoteEdit {
                vibrato: 0.5,
                ..NoteEdit::NONE
            },
        );
        let spread = pitch_spread(&half);
        assert!((spread - wide / 2.0).abs() < 0.12, "half: {spread} for {wide}");
    }

    #[test]
    fn drift_can_be_removed_without_touching_the_vibrato() {
        // A note that slowly rises by 0.6 semitone, with a slight vibrato on top.
        let n = (1.5 * SR) as usize;
        let mut phase = 0.0f64;
        let samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let midi = 60.0 + 0.6 * t / 1.5 + 0.1 * (std::f32::consts::TAU * 5.5 * t).sin();
                phase += (440.0 * 2.0f32.powf((midi - 69.0) / 12.0) / SR) as f64;
                let x = (phase * std::f64::consts::TAU) as f32;
                let fade = (i.min(n - 1 - i) as f32 / (0.02 * SR)).min(1.0);
                0.25 * fade * (x.sin() + 0.5 * (2.0 * x).sin() + 0.3 * (3.0 * x).sin())
            })
            .collect();
        let (before, after) = reshaped(
            &samples,
            NoteEdit {
                drift: 0.0,
                ..NoteEdit::NONE
            },
        );
        assert!(pitch_spread(&before) > 0.5, "{}", pitch_spread(&before));
        // The vibrato remains (0.2 semitone peak to peak), plus the drift.
        let spread = pitch_spread(&after);
        assert!((0.1..0.32).contains(&spread), "after correction: {spread}");
    }

    #[test]
    fn the_target_curve_follows_the_edit() {
        let samples = synth_melody(SR, &[(62.0, 1.0, 0.1)], 0.4);
        let analysis = analyze(&samples, SR, 0);
        let note = &analysis.notes[0];
        let source = &analysis.pitch[note.start..note.end];

        let moved = target_curve(
            &analysis,
            note,
            NoteEdit {
                shift: 2.0,
                ..NoteEdit::NONE
            },
        );
        assert!(moved
            .iter()
            .zip(source)
            .all(|(target, pitch)| (target - pitch - 2.0).abs() < 1.0e-4));

        let flat = target_curve(
            &analysis,
            note,
            NoteEdit {
                shift: -1.0,
                drift: 0.0,
                vibrato: 0.0,
                ..NoteEdit::NONE
            },
        );
        assert_eq!(flat.len(), note.end - note.start);
        assert!(
            flat.iter().all(|target| (target - (note.pitch - 1.0)).abs() < 1.0e-3),
            "{flat:?}"
        );
        assert!(NoteEdit::NONE.is_none() && !NoteEdit::NONE.reshapes());
        assert!(NoteEdit {
            vibrato: 0.5,
            ..NoteEdit::NONE
        }
        .reshapes());
    }

    #[test]
    fn nothing_shifted_means_nothing_to_play() {
        let samples = synth_melody(SR, &[(57.0, 0.5, 0.1)], 0.0);
        let analysis = analyze(&samples, SR, 0);
        assert!(groups(&analysis, &[NoteEdit::NONE]).is_empty());
        let (wet, ranges) = mix(&analysis, &[]);
        assert!(wet.is_empty() && ranges.is_empty());
    }

    /// Two tied notes at constant level, with no silence between them.
    fn legato(a: f32, b: f32) -> Vec<f32> {
        let n = SR as usize;
        let mut phase = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let glide = ((t - 0.5) / 0.02).clamp(0.0, 1.0);
                let midi = a + (b - a) * glide;
                phase += (440.0 * 2.0f32.powf((midi - 69.0) / 12.0) / SR) as f64;
                let x = (phase * std::f64::consts::TAU) as f32;
                let fade = (i.min(n - 1 - i) as f32 / (0.02 * SR)).min(1.0);
                0.25 * fade * (x.sin() + 0.5 * (2.0 * x).sin() + 0.3 * (3.0 * x).sin())
            })
            .collect()
    }

    /// Lowest level (RMS over 4 ms) between two instants, relative to the median level: a click
    /// caused by two signals in phase opposition digs a hole in it.
    fn worst_dip(signal: &[f32], from: f32, to: f32) -> f32 {
        let window = (0.004 * SR) as usize;
        let mut levels: Vec<f32> = ((from * SR) as usize..(to * SR) as usize)
            .step_by(window / 4)
            .map(|start| rms(&signal[start..start + window]))
            .collect();
        let lowest = levels.iter().copied().fold(f32::INFINITY, f32::min);
        levels.sort_by(f32::total_cmp);
        lowest / levels[levels.len() / 2]
    }

    /// Largest jump between two neighbouring samples, relative to that of the original.
    fn roughness(signal: &[f32], reference: &[f32]) -> f32 {
        let jump = |x: &[f32]| {
            x.windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0f32, f32::max)
        };
        jump(signal) / jump(reference)
    }

    #[test]
    fn joined_notes_are_corrected_without_a_click() {
        let samples = legato(57.0, 59.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 2, "{:?}", analysis.notes);
        let before = worst_dip(&samples, 0.3, 0.7);
        for &(first, second) in &[
            (0.37f32, -0.41f32),
            (0.2, 0.3),
            (-0.45, 0.25),
            (0.5, 0.5),
            (0.1, -0.3),
            (0.33, 0.0),
            (0.0, -0.5),
            (2.0, -3.0),
        ] {
            let edits = [
                NoteEdit {
                    shift: first,
                    ..NoteEdit::NONE
                },
                NoteEdit {
                    shift: second,
                    ..NoteEdit::NONE
                },
            ];
            assert_eq!(groups(&analysis, &edits), vec![0..2]);
            let found = plan(&analysis, &edits);
            let segment = render_group(&analysis, &found.groups[0], &edits, &found.map);
            let (wet, _) = mix(&analysis, &[&segment]);
            let dip = worst_dip(&wet, 0.3, 0.7);
            assert!(
                dip > before - 0.12,
                "{first:+} {second:+}: dip to {dip} (original {before})"
            );
            let rough = roughness(&wet, &samples);
            assert!(rough < 1.6, "{first:+} {second:+}: saut × {rough}");

            let after = analyze(&wet, SR, 0);
            assert_eq!(after.notes.len(), 2, "{first:+} {second:+}: {:?}", after.notes);
            assert!(
                (after.notes[0].pitch - 57.0 - first).abs() < 0.1,
                "{first:+}: {}",
                after.notes[0].pitch
            );
            assert!(
                (after.notes[1].pitch - 59.0 - second).abs() < 0.1,
                "{second:+}: {}",
                after.notes[1].pitch
            );
        }
    }

    /// A corrected note that stops in the middle of a held sound: the return to the original must
    /// happen in phase, with no dip and no jump.
    #[test]
    fn a_group_hands_back_to_the_original_in_phase() {
        let samples = synth_melody(SR, &[(57.0, 1.0, 0.1)], 0.0);
        let mut analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1);
        analysis.notes[0].end = 100; // the note stops at 0.5 s, the sound goes on
        let before = worst_dip(&samples, 0.3, 0.8);
        for &shift in &[0.13f32, 0.29, -0.37, 0.5, -0.5, 1.0, -2.0] {
            let segment = shift_note(
                &analysis,
                0,
                NoteEdit {
                    shift,
                    ..NoteEdit::NONE
                },
            );
            let (wet, ranges) = mix(&analysis, &[&segment]);
            let (_, to) = ranges[0];
            assert!(to < (0.6 * SR) as usize);
            assert_eq!(wet[to..], samples[to..]);
            let dip = worst_dip(&wet, 0.3, 0.8);
            assert!(dip > before - 0.12, "{shift:+}: dip to {dip} (original {before})");
            let rough = roughness(&wet, &samples);
            assert!(rough < 1.6, "{shift:+}: saut × {rough}");
            // Just before handing back, the corrected signal has rejoined the original.
            let fade = fade_len(SR);
            let last = &wet[to - 2 * fade..to - fade];
            let dry = &samples[to - 2 * fade..to - fade];
            let error = rms(&last.iter().zip(dry).map(|(a, b)| a - b).collect::<Vec<f32>>()) / rms(dry);
            assert!(error < 0.2, "{shift:+}: {error} away from the original");
        }
    }

    /// Three notes separated by silences, to shift the middle one.
    fn spaced() -> (Vec<f32>, Analysis) {
        let samples = synth_melody(SR, &[(57.0, 0.5, 0.4), (60.0, 0.5, 0.4), (64.0, 0.5, 0.4)], 0.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3);
        (samples, analysis)
    }

    #[test]
    fn without_time_edits_the_map_is_the_identity() {
        let (_, analysis) = spaced();
        let mut edits = vec![NoteEdit::NONE; 3];
        edits[1].shift = 2.0;
        let map = TimeMap::new(&analysis, &edits);
        assert!(map.is_identity());
        assert_eq!(map.forward(12345.0), 12345.0);
    }

    #[test]
    fn a_moved_note_keeps_its_length_and_its_neighbours_stay_put() {
        let (_, analysis) = spaced();
        for &seconds in &[0.08f32, -0.08, 0.2, -0.2, 0.03] {
            let mut edits = vec![NoteEdit::NONE; 3];
            edits[1].time = seconds;
            let map = TimeMap::new(&analysis, &edits);
            assert!(!map.is_identity());
            let moved = (seconds * SR).round() as f64;
            let (start, end) = note_span(&analysis, &analysis.notes[1]);
            assert_eq!(map.forward(start as f64), start as f64 + moved, "{seconds}");
            assert_eq!(map.forward(end as f64), end as f64 + moved, "{seconds}");
            // The neighbours do not move.
            for other in [0, 2] {
                let (start, end) = note_span(&analysis, &analysis.notes[other]);
                assert_eq!(map.forward(start as f64), start as f64, "{seconds}");
                assert_eq!(map.forward(end as f64), end as f64, "{seconds}");
            }
            // Increasing, and invertible.
            let mut last = -1.0;
            for input in (0..analysis.n_samples).step_by(97) {
                let output = map.forward(input as f64);
                assert!(output > last, "{seconds}: {input}");
                assert!(
                    (map.inverse(output) - input as f64).abs() < 1.0e-6,
                    "{seconds}: {input}"
                );
                last = output;
            }
        }
    }

    #[test]
    fn joined_notes_share_the_boundary_that_moves() {
        let samples = legato(57.0, 59.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 2);
        // Moving the second note earlier shortens the first one, whose start does not move.
        let edits = [
            NoteEdit::NONE,
            NoteEdit {
                time: -0.06,
                ..NoteEdit::NONE
            },
        ];
        let map = TimeMap::new(&analysis, &edits);
        let (first_start, first_end) = note_span(&analysis, &analysis.notes[0]);
        let (second_start, _) = note_span(&analysis, &analysis.notes[1]);
        assert_eq!(map.forward(first_start as f64), first_start as f64);
        let boundary = (first_end + second_start) as f64 / 2.0;
        assert!((map.forward(boundary) - (boundary - 0.06 * SR as f64)).abs() < 1.0);
        assert_eq!(groups(&analysis, &edits), vec![0..2]);

        // Moving the first one later also delays its end, which shortens the second one, whose end
        // does not move. (Its start, right at the beginning of the take, has no room to move back.)
        let edits = [
            NoteEdit {
                time: 0.05,
                ..NoteEdit::NONE
            },
            NoteEdit::NONE,
        ];
        let map = TimeMap::new(&analysis, &edits);
        let late = 0.05 * SR as f64;
        assert!((map.forward(boundary) - (boundary + late)).abs() < 1.0);
        let (_, second_end) = note_span(&analysis, &analysis.notes[1]);
        assert_eq!(map.forward(second_end as f64), second_end as f64);
    }

    /// Applies the edits and analyses what would be heard.
    fn heard(samples: &[f32], analysis: &Analysis, edits: &[NoteEdit]) -> (Vec<f32>, Analysis) {
        let found = plan(analysis, edits);
        let segments: Vec<Segment> = found
            .groups
            .iter()
            .map(|group| render_group(analysis, group, edits, &found.map))
            .collect();
        let (wet, ranges) = mix(analysis, &segments.iter().collect::<Vec<_>>());
        let mut out = samples.to_vec();
        for (from, to) in ranges {
            out[from..to].copy_from_slice(&wet[from..to]);
        }
        let after = analyze(&out, SR, 0);
        (out, after)
    }

    #[test]
    fn a_note_is_heard_earlier_or_later() {
        let (samples, analysis) = spaced();
        for &(seconds, shift) in &[
            (0.08f32, 0.0f32),
            (-0.08, 0.0),
            (0.15, 0.0),
            (-0.15, 0.0),
            (0.06, 1.0),
            (-0.1, -0.4),
        ] {
            let mut edits = vec![NoteEdit::NONE; 3];
            edits[1].time = seconds;
            edits[1].shift = shift;
            // A small shift leaves the neighbours out of the computation; a large one drags them
            // in, for lack of a long enough untouched silence between them.
            let alone = seconds.abs() < 0.12;
            assert_eq!(groups(&analysis, &edits), if alone { vec![1..2] } else { vec![0..3] });
            let (out, after) = heard(&samples, &analysis, &edits);
            assert_eq!(after.notes.len(), 3, "{seconds}: {:?}", after.notes);
            let (was, is) = (&analysis.notes[1], &after.notes[1]);
            let onset = after.frame_time(is.start) - analysis.frame_time(was.start);
            let release = after.frame_time(is.end) - analysis.frame_time(was.end);
            assert!((onset - seconds).abs() < 0.012, "{seconds}: start moved by {onset}");
            assert!((release - seconds).abs() < 0.012, "{seconds}: end moved by {release}");
            assert!(
                (is.pitch - was.pitch - shift).abs() < 0.08,
                "{seconds}: pitch {}",
                is.pitch
            );
            // The neighbours do not move; outside the computation, they are intact to the sample.
            for other in [0, 2] {
                let (start, end) = note_span(&analysis, &analysis.notes[other]);
                if alone {
                    assert_eq!(out[start..end], samples[start..end], "{seconds}");
                }
                let (was, is) = (&analysis.notes[other], &after.notes[other]);
                assert!(
                    (is.pitch - was.pitch).abs() < 0.05,
                    "{seconds}: neighbour at {}",
                    is.pitch
                );
                assert!(
                    is.start.abs_diff(was.start) <= 1 && is.end.abs_diff(was.end) <= 1,
                    "{seconds}: {is:?} {was:?}"
                );
                let level = rms(&out[start..end]) / rms(&samples[start..end]);
                assert!((0.9..1.1).contains(&level), "{seconds}: neighbour level × {level}");
            }
            // The body of the note keeps its level, with no hole.
            let (start, end) = note_span(&analysis, was);
            let moved = (seconds * SR) as isize;
            let body = |x: &[f32], offset: isize| {
                let from = (start as isize + offset) as usize + 2000;
                let to = (end as isize + offset) as usize - 2000;
                (rms(&x[from..to]), from as f32 / SR, to as f32 / SR)
            };
            let (before, from, to) = body(&samples, 0);
            let (now, moved_from, moved_to) = body(&out, moved);
            assert!(
                (0.85..1.18).contains(&(now / before)),
                "{seconds}: level × {}",
                now / before
            );
            let dip = worst_dip(&out, moved_from, moved_to);
            let reference = worst_dip(&samples, from, to);
            assert!(dip > reference - 0.12, "{seconds}: dip to {dip} (original {reference})");
        }
    }

    #[test]
    fn the_second_of_two_joined_notes_can_come_earlier() {
        let samples = legato(57.0, 59.0);
        let analysis = analyze(&samples, SR, 0);
        let before = worst_dip(&samples, 0.2, 0.8);
        for &seconds in &[-0.08f32, 0.08, -0.15] {
            let edits = [
                NoteEdit::NONE,
                NoteEdit {
                    time: seconds,
                    ..NoteEdit::NONE
                },
            ];
            let (out, after) = heard(&samples, &analysis, &edits);
            assert_eq!(after.notes.len(), 2, "{seconds}: {:?}", after.notes);
            let change = after.frame_time(after.notes[1].start) - analysis.frame_time(analysis.notes[1].start);
            assert!((change - seconds).abs() < 0.015, "{seconds}: change moved by {change}");
            assert!((after.notes[0].pitch - 57.0).abs() < 0.1 && (after.notes[1].pitch - 59.0).abs() < 0.1);
            let dip = worst_dip(&out, 0.2, 0.8);
            assert!(dip > before - 0.15, "{seconds}: dip to {dip} (original {before})");
        }
    }

    #[test]
    fn a_short_note_between_two_others_moves_whole() {
        let samples = synth_melody(SR, &[(57.0, 0.5, 0.0), (60.0, 0.25, 0.0), (64.0, 0.5, 0.2)], 0.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3, "{:?}", analysis.notes);
        for &seconds in &[0.06f32, -0.06, 0.12, -0.12] {
            let mut edits = vec![NoteEdit::NONE; 3];
            edits[1].time = seconds;
            let (_, after) = heard(&samples, &analysis, &edits);
            assert_eq!(after.notes.len(), 3, "{seconds}: {:?}", after.notes);
            let (was, is) = (&analysis.notes[1], &after.notes[1]);
            let onset = after.frame_time(is.start) - analysis.frame_time(was.start);
            let release = after.frame_time(is.end) - analysis.frame_time(was.end);
            assert!((onset - seconds).abs() < 0.015, "{seconds}: start moved by {onset}");
            // The moved note starts at its pitch, as it did.
            for &pitch in &after.pitch[is.start + 1..is.start + 12] {
                assert!((pitch - was.pitch).abs() < 0.1, "{seconds}: starts at {pitch}");
            }
            assert!((release - seconds).abs() < 0.015, "{seconds}: end moved by {release}");
            for (was, is) in analysis.notes.iter().zip(&after.notes) {
                assert!(
                    (is.pitch - was.pitch).abs() < 0.08,
                    "{seconds}: {} became {}",
                    was.pitch,
                    is.pitch
                );
            }
            // The ends of the phrase do not move.
            assert!(after.notes[0].start.abs_diff(analysis.notes[0].start) <= 1, "{seconds}");
            assert!(after.notes[2].end.abs_diff(analysis.notes[2].end) <= 1, "{seconds}");
        }
    }

    /// Two notes with a noisy consonant between them, like a sung "s".
    fn with_consonant(seconds: f32) -> (Vec<f32>, Analysis) {
        let mut samples = synth_melody(SR, &[(57.0, 0.5, seconds), (60.0, 0.5, 0.4)], 0.0);
        let clean = analyze(&samples, SR, 0);
        assert_eq!(clean.notes.len(), 2);
        let from = note_span(&clean, &clean.notes[0]).1 + 480;
        let to = note_span(&clean, &clean.notes[1]).0 - 480;
        let mut state = 12345u32;
        for sample in &mut samples[from..to] {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *sample += 0.1 * ((state >> 8) as f32 / (1u32 << 23) as f32 - 1.0);
        }
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 2, "{:?}", analysis.notes);
        (samples, analysis)
    }

    /// Strongest self-similarity of a signal at the lags of a sung pitch: close to zero for noise,
    /// close to one for a tone or for noise that repeats.
    fn buzz(signal: &[f32]) -> f32 {
        let energy: f32 = signal.iter().map(|x| x * x).sum();
        (60..700)
            .map(|lag| {
                let dot: f32 = signal.iter().zip(&signal[lag..]).map(|(a, b)| a * b).sum();
                dot / energy
            })
            .fold(0.0, f32::max)
    }

    /// A voice-like note: a train of pulses, every harmonic as strong as the others.
    fn pulses(midi: f32, seconds: f32) -> Vec<f32> {
        let hz = midi_to_hz(midi) as f64;
        let harmonics = (5_000.0 / hz) as usize;
        let n = (seconds * SR) as usize;
        let mut out: Vec<f32> = (0..n)
            .map(|i| {
                let phase = std::f64::consts::TAU * hz * i as f64 / SR as f64;
                let wave: f64 = (1..=harmonics).map(|k| (k as f64 * phase).cos()).sum();
                let fade = (i.min(n - 1 - i) as f32 / (0.02 * SR)).min(1.0);
                0.5 * fade * wave as f32 / harmonics as f32
            })
            .collect();
        out.extend(std::iter::repeat_n(0.0, (0.2 * SR) as usize));
        out
    }

    /// A note moved by a large interval lands on the wanted pitch and keeps its level, up as well
    /// as down. Downwards, the grains end up apart from each other: nothing of the pitch of the
    /// take must come back between them.
    #[test]
    fn a_large_interval_keeps_the_pitch_and_the_level() {
        let samples = pulses(50.0, 0.8);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1, "{:?}", analysis.notes);
        let (start, end) = note_span(&analysis, &analysis.notes[0]);
        let body = start + 4_800..end - 4_800;
        for semitones in [-12.0f32, -7.0, -3.0, 3.0, 7.0, 12.0] {
            let edits = [NoteEdit {
                shift: semitones,
                ..NoteEdit::NONE
            }];
            let (out, after) = heard(&samples, &analysis, &edits);
            assert_eq!(after.notes.len(), 1, "{semitones}: {:?}", after.notes);
            let moved = after.notes[0].pitch - analysis.notes[0].pitch;
            assert!((moved - semitones).abs() < 0.1, "{semitones}: moved by {moved}");
            let level = rms(&out[body.clone()]) / rms(&samples[body.clone()]);
            assert!((0.9..1.1).contains(&level), "{semitones}: level {level}");
        }
    }

    /// A voice with some breath in it: pulses and a steady hiss.
    fn breathy(midi: f32, seconds: f32) -> Vec<f32> {
        let mut random = 0x1234_5678u32;
        let mut samples = pulses(midi, seconds);
        let voiced = (seconds * SR) as usize;
        for sample in &mut samples[..voiced] {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *sample += 0.004 * ((random >> 8) as f32 / (1u32 << 23) as f32 - 1.0);
        }
        samples
    }

    /// How bright a sound is: the energy of its changes from one sample to the next, against its
    /// own.
    fn brightness(signal: &[f32]) -> f32 {
        let changes: f32 = signal.windows(2).map(|pair| (pair[1] - pair[0]).powi(2)).sum();
        changes / signal.iter().map(|x| x * x).sum::<f32>()
    }

    /// How much one period of a sound is like the next, from 0 to 1.
    fn periodicity(signal: &[f32], period: usize) -> f32 {
        let (a, b) = (&signal[..signal.len() - period], &signal[period..]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>()).sqrt()
    }

    /// Between two tied notes moved by different intervals, the change of pitch glides over 40 ms
    /// around their boundary instead of stepping within a frame; elsewhere nothing changes.
    #[test]
    fn the_change_of_pitch_glides_between_tied_notes() {
        let per_second = 200.0;
        let step = |change: &[f32]| {
            change
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0f32, f32::max)
        };
        // Two notes of half a second that touch, one moved up and the other down.
        let mut change = vec![2.0f32; 100];
        change.extend(vec![-3.0f32; 100]);
        let stepped = change.clone();
        glide_joins(&mut change, &[0..100, 100..200], per_second);
        assert!(step(&stepped) == 5.0 && step(&change) < 1.5, "{}", step(&change));
        // Over 40 ms, half on each side, in one direction, and through the middle at the boundary.
        let moved: Vec<usize> = (0..200).filter(|&frame| change[frame] != stepped[frame]).collect();
        assert_eq!((moved[0], moved[moved.len() - 1]), (96, 103), "{moved:?}");
        assert!(change.windows(2).all(|pair| pair[1] <= pair[0]));
        assert!(((change[99] + change[100]) / 2.0 + 0.5).abs() < 1.0e-4);

        // A short note gives a quarter of its length at most.
        let mut change = vec![1.0f32; 100];
        change.extend(vec![-1.0f32; 12]);
        change.extend(vec![1.0f32; 100]);
        let stepped = change.clone();
        glide_joins(&mut change, &[0..100, 100..112, 112..212], per_second);
        let moved: Vec<usize> = (0..212).filter(|&frame| change[frame] != stepped[frame]).collect();
        assert_eq!((moved[0], moved[moved.len() - 1]), (97, 114), "{moved:?}");
        assert_eq!(change[103..109], stepped[103..109]);

        // The same interval on both sides, or notes far enough apart: nothing moves, to the bit.
        let mut change = vec![-12.0f32; 300];
        change[100..140]
            .iter_mut()
            .enumerate()
            .for_each(|(i, c)| *c = i as f32 / 40.0);
        let untouched = change.clone();
        glide_joins(&mut change, &[0..100, 140..300], per_second);
        assert_eq!(change, untouched);
        let mut same = vec![0.37f32; 200];
        glide_joins(&mut same, &[0..100, 100..200], per_second);
        assert!(same.iter().all(|value| value.to_bits() == 0.37f32.to_bits()));
        // A note that keeps some of its own curve glides from it.
        let mut curved: Vec<f32> = (0..200)
            .map(|frame| if frame < 100 { 0.01 * frame as f32 } else { -1.0 })
            .collect();
        glide_joins(&mut curved, &[0..100, 100..200], per_second);
        assert!(step(&curved) < 0.6 && curved[90] == 0.9 && curved[110] == -1.0);
    }

    /// In what is heard, the pitch no longer jumps from one tied note to the next: around the
    /// boundary of two notes moved apart by five semitones, it takes several frames to get there.
    #[test]
    fn tied_notes_moved_apart_are_joined_by_a_glide() {
        let samples = legato(57.0, 59.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 2);
        let mut edits = vec![NoteEdit::NONE; 2];
        edits[0].shift = 2.0;
        edits[1].shift = -3.0;
        let (_, after) = heard(&samples, &analysis, &edits);
        assert_eq!(after.notes.len(), 2, "{:?}", after.notes);
        assert!((after.notes[0].pitch - 59.0).abs() < 0.1 && (after.notes[1].pitch - 56.0).abs() < 0.1);
        // Frames between the two pitches, well away from both: the way from one to the other.
        let boundary = analysis.notes[0].end;
        let between = after.pitch[boundary - 12..boundary + 12]
            .iter()
            .filter(|pitch| (56.4..58.6).contains(*pitch))
            .count();
        assert!(
            between >= 3,
            "{between} frames on the way: {:?}",
            &after.pitch[boundary - 12..boundary + 12]
        );
    }

    /// A mono take is transposed once, not once to measure its level and once more to be heard:
    /// the result is the same, bit for bit, on the plain path and on the one for large intervals
    /// downwards, with or without a time shift.
    #[test]
    fn reusing_the_transposed_signal_changes_nothing() {
        let mut samples = breathy(52.0, 0.6);
        samples.extend(synth_melody(SR, &[(57.0, 0.4, 0.0), (60.0, 0.5, 0.3)], 0.3));
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3, "{:?}", analysis.notes);
        for (shift, time) in [(2.0f32, 0.0f32), (-12.0, 0.0), (-5.0, 0.04), (0.0, -0.05), (7.0, 0.03)] {
            let mut edits = vec![NoteEdit::NONE; 3];
            edits[0].shift = shift;
            edits[1].time = time;
            edits[2].shift = -shift / 2.0;
            edits[2].vibrato = 0.5;
            let found = plan(&analysis, &edits);
            assert!(!found.groups.is_empty());
            for group in &found.groups {
                let reused = render_group_reusing(&analysis, group, &edits, &found.map, true);
                let again = render_group_reusing(&analysis, group, &edits, &found.map, false);
                assert_eq!(reused.channels.len(), 1);
                let same = reused.channels[0]
                    .iter()
                    .zip(&again.channels[0])
                    .all(|(a, b)| a.to_bits() == b.to_bits());
                assert!(
                    same && reused.len() == again.len(),
                    "{shift} {time}: the result changed"
                );
                assert_ne!(reused.channels[0], samples[group.from..group.to]);
            }
        }
    }

    /// An octave down, the timbre setting darkens the voice and the breath setting makes it
    /// breathier, while the pitch stays where it was asked. On a note that does not go far down,
    /// neither changes a sample.
    #[test]
    fn the_timbre_and_the_breath_shape_a_note_taken_far_down() {
        let samples = breathy(57.0, 0.8);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1, "{:?}", analysis.notes);
        let (start, end) = note_span(&analysis, &analysis.notes[0]);
        let body = start + 4_800..end - 4_800;
        let render = |shift: f32, timbre: f32, breath: f32| {
            let edits = [NoteEdit {
                shift,
                timbre,
                breath,
                ..NoteEdit::NONE
            }];
            let (out, after) = heard(&samples, &analysis, &edits);
            assert_eq!(after.notes.len(), 1, "{timbre} {breath}: {:?}", after.notes);
            let moved = after.notes[0].pitch - analysis.notes[0].pitch;
            assert!((moved - shift).abs() < 0.15, "{timbre} {breath}: moved by {moved}");
            out
        };
        let bright = |out: &[f32]| brightness(&out[body.clone()]);
        let (none, usual, most) = (
            render(-12.0, 0.0, 1.0),
            render(-12.0, 1.0, 1.0),
            render(-12.0, MAX_TONE, 1.0),
        );
        assert!(
            bright(&none) > 1.15 * bright(&usual) && bright(&usual) > 1.15 * bright(&most),
            "{} {} {}",
            bright(&none),
            bright(&usual),
            bright(&most)
        );
        let period = (SR / midi_to_hz(57.0 - 12.0)).round() as usize;
        let steady = |out: &[f32]| periodicity(&out[body.clone()], period);
        let (dry, breathy) = (render(-12.0, 1.0, 0.0), render(-12.0, 1.0, MAX_TONE));
        assert!(
            steady(&dry) > steady(&usual) && steady(&usual) > steady(&breathy),
            "{} {} {}",
            steady(&dry),
            steady(&usual),
            steady(&breathy)
        );
        assert_eq!(render(-2.0, 1.0, 1.0), render(-2.0, MAX_TONE, 0.0));
    }

    /// Correcting the pitch of the notes leaves the consonant between them exactly as it was, even
    /// far into a long take, where positions kept in single precision would no longer be exact.
    #[test]
    fn retuning_leaves_a_consonant_untouched() {
        let (melody, _) = with_consonant(0.25);
        let lead = (90.0 * SR) as usize;
        let mut samples = vec![0.0f32; lead];
        samples.extend(&melody);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 2, "{:?}", analysis.notes);
        let edits = [
            NoteEdit {
                shift: -1.0,
                ..NoteEdit::NONE
            },
            NoteEdit {
                shift: 2.0,
                ..NoteEdit::NONE
            },
        ];
        let (out, after) = heard(&samples, &analysis, &edits);
        assert!((after.notes[1].pitch - analysis.notes[1].pitch - 2.0).abs() < 0.1);
        // Two frames away from the notes, where no grain of theirs reaches.
        let from = note_span(&analysis, &analysis.notes[0]).1 + 1_440;
        let to = note_span(&analysis, &analysis.notes[1]).0 - 1_440;
        let error: Vec<f32> = (from..to).map(|t| out[t] - samples[t]).collect();
        let relative = rms(&error) / rms(&samples[from..to]);
        assert!(relative < 1.0e-4, "the consonant changed ({relative})");
    }

    /// Two notes with only a consonant between them are tied: when one of them moves, the consonant
    /// goes along as it is, and it is the other note that gets longer or shorter.
    #[test]
    fn a_consonant_between_two_notes_is_moved_not_stretched() {
        let (samples, analysis) = with_consonant(0.25);
        assert!(tied(&analysis, 0));
        let gap = (
            note_span(&analysis, &analysis.notes[0]).1 + 960,
            note_span(&analysis, &analysis.notes[1]).0 - 960,
        );
        for seconds in [0.1f32, 0.05, -0.05] {
            let mut edits = vec![NoteEdit::NONE; 2];
            edits[1].time = seconds;
            let map = TimeMap::new(&analysis, &edits);
            // The consonant keeps its length.
            let length = map.forward(gap.1 as f64) - map.forward(gap.0 as f64);
            assert!(
                (length - (gap.1 - gap.0) as f64).abs() < 1.0e-6,
                "{seconds} s: {length}"
            );
            // The first note takes the rest.
            let (start, end) = note_span(&analysis, &analysis.notes[0]);
            let note = map.forward(end as f64) - map.forward(start as f64) - (end - start) as f64;
            assert!(
                (note - (seconds * SR) as f64).abs() < 0.15 * (seconds.abs() * SR) as f64,
                "{note}"
            );

            let (out, _) = heard(&samples, &analysis, &edits);
            let (from, to) = (map.forward(gap.0 as f64) as usize, map.forward(gap.1 as f64) as usize);
            // It comes out sample for sample, at its new place.
            let error: Vec<f32> = (from..to).map(|t| out[t] - samples[t - from + gap.0]).collect();
            let relative = rms(&error) / rms(&samples[gap.0..gap.1]);
            assert!(relative < 1.0e-3, "{seconds} s: the consonant changed ({relative})");
        }
    }

    #[test]
    fn a_stretched_consonant_stays_noise() {
        // Too long a consonant for the notes to be tied: it has to take the stretch.
        let (samples, analysis) = with_consonant(0.5);
        assert!(!tied(&analysis, 0));
        let gap = (
            note_span(&analysis, &analysis.notes[0]).1 + 960,
            note_span(&analysis, &analysis.notes[1]).0 - 960,
        );
        assert!(buzz(&samples[gap.0..gap.1]) < 0.15);
        for seconds in [0.1f32, 0.05, -0.05] {
            let mut edits = vec![NoteEdit::NONE; 2];
            edits[1].time = seconds;
            let (out, _) = heard(&samples, &analysis, &edits);
            let moved = (seconds * SR) as isize;
            let to = (gap.1 as isize + moved) as usize;
            let level = rms(&out[gap.0..to]) / rms(&samples[gap.0..gap.1]);
            assert!((0.7..1.4).contains(&level), "{seconds} s: level {level}");
            let buzz = buzz(&out[gap.0..to]);
            assert!(buzz < 0.25, "{seconds} s: the consonant buzzes ({buzz})");
        }
    }

    #[test]
    fn a_note_that_is_only_moved_is_a_copy_of_itself() {
        // With vibrato, the detected pitch lags a little behind the voice: laying the grains at
        // the detected period would redraw the note instead of moving it.
        let samples = synth_melody(SR, &[(50.0, 0.5, 0.4), (53.0, 0.6, 0.4), (57.0, 0.5, 0.4)], 0.3);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 3);
        let mut edits = vec![NoteEdit::NONE; 3];
        edits[1].time = 0.07;
        let (out, _) = heard(&samples, &analysis, &edits);
        let (start, end) = note_span(&analysis, &analysis.notes[1]);
        let moved = (0.07 * SR) as usize;
        let error: Vec<f32> = (start..end).map(|n| out[n + moved] - samples[n]).collect();
        let relative = rms(&error) / rms(&samples[start..end]);
        assert!(
            relative < 0.02,
            "the moved note differs from the original by {relative}"
        );
    }

    #[test]
    fn a_short_gap_gives_up_the_carried_moment_rather_than_stretch_hard() {
        let samples = synth_melody(SR, &[(57.0, 0.5, 0.13), (60.0, 0.5, 0.4)], 0.0);
        let analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 2);
        let gap = note_span(&analysis, &analysis.notes[1]).0 - note_span(&analysis, &analysis.notes[0]).1;
        assert!(gap as f32 > TIED_SECONDS * SR, "the notes must not be tied");
        for seconds in [0.04f32, -0.04] {
            let mut edits = vec![NoteEdit::NONE; 2];
            edits[1].time = seconds;
            let map = TimeMap::new(&analysis, &edits);
            for pair in map.points.windows(2) {
                let slope = (pair[1].1 - pair[0].1) / (pair[1].0 - pair[0].0);
                assert!(
                    (0.45..=1.7).contains(&slope),
                    "{seconds} s: slope {slope} in {:?}",
                    map.points
                );
            }
        }
    }
}
