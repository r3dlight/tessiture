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
pub const TIED_SECONDS: f32 = 2.0 * CARRY_SECONDS;
/// Minimum length of the zone that stretches or shrinks to absorb an offset; otherwise it is twice
/// the offset, so that nothing is ever compressed by more than half.
const STRETCH_SECONDS: f32 = 0.080;
/// Minimum slope of the time map: nothing is compressed more than this.
const MIN_SLOPE: f64 = 0.4;
/// Maximum transposition, in semitones.
pub const MAX_SHIFT: f32 = 12.0;
/// Share of the distance to its exact place that a grain recovers at each step, where the take is
/// moved without being stretched.
const SETTLE: f32 = 0.5;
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
}

impl NoteEdit {
    pub const NONE: NoteEdit = NoteEdit {
        shift: 0.0,
        drift: 1.0,
        vibrato: 1.0,
        time: 0.0,
    };

    pub fn is_none(&self) -> bool {
        *self == Self::NONE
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
            let offset =
                |index: usize| (edits[index].time.clamp(-MAX_TIME_SHIFT, MAX_TIME_SHIFT) as f64 * rate).round();
            let span = |index: usize| {
                let (start, end) = note_span(analysis, &analysis.notes[index]);
                (start as f64, end as f64)
            };
            // Two notes closer than twice the carried duration are tied: they only have one point
            // between them, halfway.
            let tied = |index: usize| index + 1 < count && span(index + 1).0 - span(index).1 < 2.0 * carry;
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
                        push(input - stretch(moved), input - stretch(moved), true, &mut points);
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
                                next_input - stretch(next)
                            }
                        } else {
                            end
                        };
                        let resume = input + stretch(moved);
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
        Self { points }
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
    let mut cursor = 0;
    let mut previous_change = 0.0f32;
    let mut previous_retuned = 0.0f32;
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
        }
        for (offset, (&pitch, &target)) in note_source.iter().zip(&note_target).enumerate() {
            source[begin + offset] = pitch;
            change[begin + offset] = target - pitch;
            retuned[begin + offset] = note_retuned;
        }
        cursor = begin + note_source.len();
        previous_change = change[cursor - 1];
        previous_retuned = note_retuned;
    }
    // After the last note, the change fades out during the return to the original.
    let landing_frames = (landing_len(analysis.sample_rate) / analysis.hop.max(1)).max(1);
    for frame in cursor..frames {
        let detected = analysis.pitch.get(first_frame + frame).copied().unwrap_or(f32::NAN);
        source[frame] = if detected.is_nan() { source[frame - 1] } else { detected };
        let t = (frame - cursor + 1) as f32 / landing_frames as f32;
        change[frame] = previous_change * (1.0 - t).max(0.0);
        retuned[frame] = previous_retuned * (1.0 - t).max(0.0);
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
        let ratio = 2.0f32.powf(semitones.clamp(-MAX_SHIFT - MAX_RESHAPE, MAX_SHIFT + MAX_RESHAPE) / 12.0);
        (ratio, read(&retuned, sample))
    };
    let landing = Landing {
        start: group.landing.min(to),
        len: landing_len(analysis.sample_rate).max(1),
    };
    let source_of = |output: f32| map.inverse(output as f64) as f32;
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
        &period_at,
        &source_of,
        &voiced_at,
        Some(landing),
    );
    Segment {
        start: from,
        channels: analysis
            .channels()
            .into_iter()
            .map(|channel| match &grains {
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
    source_of: &dyn Fn(f32) -> f32,
    voiced_at: &dyn Fn(usize) -> bool,
    landing: Option<Landing>,
) -> Vec<f32> {
    match place_grains(samples, from, to, ratio_at, period_at, source_of, voiced_at, landing) {
        Some(grains) => grains.lay(samples),
        None => samples[from..to].to_vec(),
    }
}

/// A grain: the two periods of the take around `centre`, laid back around `position`.
struct Grain {
    position: f32,
    centre: f32,
    period: f32,
}

/// Where the grains of `from..to` are taken and laid back. Nothing here depends on the channel:
/// the same grains serve all the channels of a take.
struct Grains {
    from: usize,
    to: usize,
    grains: Vec<Grain>,
    /// For each sample, the sum of the windows of the grains that cover it.
    weights: Vec<f32>,
    /// For each sample, what the sum of the grains is divided by.
    scale: Vec<f32>,
}

impl Grains {
    /// Cuts the grains out of a channel of the take and lays them back.
    fn lay(&self, samples: &[f32]) -> Vec<f32> {
        let (from, to) = (self.from, self.to);
        let at = |position: f32| -> f32 {
            // Interpolated read, zero outside the take.
            let floor = position.floor();
            let index = floor as isize;
            let fraction = position - floor;
            let read = |i: isize| {
                if i >= 0 && (i as usize) < samples.len() {
                    samples[i as usize]
                } else {
                    0.0
                }
            };
            read(index) * (1.0 - fraction) + read(index + 1) * fraction
        };
        let mut sum = vec![0.0f32; to - from];
        for grain in &self.grains {
            let first = (grain.position - grain.period).ceil().max(from as f32) as usize;
            let last = ((grain.position + grain.period).floor() as isize).min(to as isize - 1);
            let mut n = first;
            while (n as isize) <= last {
                let offset = n as f32 - grain.position;
                let window = 0.5 * (1.0 + (std::f32::consts::PI * offset / grain.period).cos());
                sum[n - from] += window * at(grain.centre + offset);
                n += 1;
            }
        }
        // Where no grain lands (before the first mark), the original is recovered smoothly.
        (0..to - from)
            .map(|i| {
                let blend = (self.weights[i] / 0.5).min(1.0);
                let shifted = if self.weights[i] > 1.0e-6 {
                    sum[i] / self.scale[i]
                } else {
                    0.0
                };
                samples[from + i] + blend * (shifted - samples[from + i])
            })
            .collect()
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
    period_at: &dyn Fn(usize) -> f32,
    source_of: &dyn Fn(f32) -> f32,
    voiced_at: &dyn Fn(usize) -> bool,
    landing: Option<Landing>,
) -> Option<Grains> {
    let length = to - from;
    let marks = pitch_marks(samples, from, to, period_at);
    if marks.len() < 2 {
        return None;
    }
    let nearest_mark = |position: f32, mut index: usize| -> usize {
        while index + 1 < marks.len()
            && (marks[index + 1] as f32 - position).abs() <= (marks[index] as f32 - position).abs()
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
    let mut random = from as u32 ^ 0x9E37_79B9;
    let mut position = marks[0] as f32;
    let mut nearest = 0;
    let limit = *marks.last().unwrap() as f32;
    while position <= limit {
        // The grain laid here is the one that was, in the take, at the matching instant: stretching
        // amounts to repeating grains, shrinking to skipping some.
        let origin = source_of(position);
        nearest = nearest_mark(origin, nearest);
        let mark = marks[nearest];
        let period = period_at(mark).max(2.0);
        // How far the map is from plain playback around here: 0 where the take is only moved, 1
        // where it is clearly stretched or shrunk.
        let advance = (source_of(position + period) - origin) / period;
        let warped = (SCATTER_ONSET * (1.0 - advance).abs()).min(1.0);
        let (centre, scatter) = if voiced_at(origin.max(0.0) as usize) {
            (mark as f32, 0.0)
        } else {
            let scatter = warped;
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let draw = (random >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
            (origin + scatter * SCATTER_PERIODS * period * draw, scatter)
        };
        grains.push(Grain {
            position,
            centre,
            period,
        });
        let first = (position - period).ceil().max(from as f32) as usize;
        let last = ((position + period).floor() as isize).min(to as isize - 1);
        let mut n = first;
        while (n as isize) <= last {
            let offset = n as f32 - position;
            let window = 0.5 * (1.0 + (std::f32::consts::PI * offset / period).cos());
            weights[n - from] += window;
            squares[n - from] += window * window;
            scattered[n - from] += window * scatter;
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
        let (ratio, edited) = ratio_at(mark);
        let ratio = ratio.max(0.1);
        let previous = position;
        position += spacing as f32 * (1.0 - edited) + period / ratio * edited;
        // Where the take is only moved, the grains settle exactly where the map sends their marks:
        // the passage then comes out sample for sample, instead of hovering between two marks and
        // repeating or skipping a grain now and then.
        // This must only happen where the map has a slope of exactly one, or it would turn a slight
        // stretch into a change of pitch: the slope is measured over several periods, to the
        // sample.
        let reach = SETTLE_PERIODS * period;
        let covered = source_of(position + reach) - source_of(position - reach);
        if (covered - 2.0 * reach).abs() < 1.5 {
            position += (mark as f32 - origin) * SETTLE * (1.0 - edited);
        }
        position = position.max(previous + 1.0);
        if let Some(landing) = landing {
            if position >= landing.start as f32 {
                // The next grain is pulled towards the place it was taken from, more and more
                // firmly: at the end of the zone, it is exactly there.
                let pull = ((position - landing.start as f32) / landing.len as f32).clamp(0.0, 1.0);
                let home = marks[nearest_mark(position, nearest)] as f32;
                position += (home - position) * pull;
                position = position.max(previous + 1.0);
            }
        }
    }

    let scale = (0..length)
        .map(|i| {
            if weights[i] > 1.0e-6 {
                let scatter = scattered[i] / weights[i];
                weights[i] * (1.0 - scatter) + squares[i].sqrt() * scatter
            } else {
                1.0
            }
        })
        .collect();
    Some(Grains {
        from,
        to,
        grains,
        weights,
        scale,
    })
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
                time: 0.0,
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
    fn with_consonant() -> (Vec<f32>, Analysis) {
        let mut samples = synth_melody(SR, &[(57.0, 0.5, 0.25), (60.0, 0.5, 0.4)], 0.0);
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

    #[test]
    fn a_stretched_consonant_stays_noise() {
        let (samples, analysis) = with_consonant();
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
