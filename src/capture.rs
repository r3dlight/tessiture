//! State shared between the audio thread, the analysis task and the interface.

use crate::analysis::{Analysis, Note};
use crate::grid::Tempo;
use crate::persist::{self, SavedTake};
use crate::scale::Scale;
use crate::shift::{self, NoteEdit, Segment, MAX_SHIFT, MAX_TIME_SHIFT};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// Maximum length of a take.
pub const MAX_CAPTURE_SECONDS: f32 = 300.0;

/// Preallocated mono buffer. The audio thread writes to it without locking or allocating; the other
/// threads read it back up to `len()`.
pub struct CaptureBuffer {
    data: Box<[AtomicU32]>,
    len: AtomicUsize,
    start_pos: AtomicI64,
    pub sample_rate: f32,
}

impl CaptureBuffer {
    pub fn new(sample_rate: f32, seconds: f32) -> Self {
        let capacity = (sample_rate * seconds) as usize;
        Self {
            data: (0..capacity).map(|_| AtomicU32::new(0)).collect(),
            len: AtomicUsize::new(0),
            start_pos: AtomicI64::new(0),
            sample_rate,
        }
    }

    /// Starts a new take, which replaces the previous one.
    pub fn restart(&self, start_pos: i64) {
        self.len.store(0, Ordering::Release);
        self.start_pos.store(start_pos, Ordering::Relaxed);
    }

    /// Appends a sample. Returns `false` when the buffer is full.
    #[inline]
    pub fn push(&self, sample: f32) -> bool {
        let len = self.len.load(Ordering::Relaxed);
        match self.data.get(len) {
            Some(slot) => {
                slot.store(sample.to_bits(), Ordering::Relaxed);
                self.len.store(len + 1, Ordering::Release);
                true
            }
            None => false,
        }
    }

    pub fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    /// Number of samples the buffer can hold.
    pub fn capacity(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn start_pos(&self) -> i64 {
        self.start_pos.load(Ordering::Relaxed)
    }

    pub fn seconds(&self) -> f32 {
        self.len() as f32 / self.sample_rate
    }

    /// Largest absolute value over a range of samples already written.
    pub fn peak(&self, from: usize, to: usize) -> f32 {
        let to = to.min(self.len());
        self.data[from.min(to)..to]
            .iter()
            .map(|slot| f32::from_bits(slot.load(Ordering::Relaxed)).abs())
            .fold(0.0, f32::max)
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.data[..self.len()]
            .iter()
            .map(|slot| f32::from_bits(slot.load(Ordering::Relaxed)))
            .collect()
    }
}

/// The note moves decided by the user.
#[derive(Default)]
pub struct Edits {
    /// Transposition of each note of the analysis, in semitones.
    pub shifts: Vec<f32>,
    /// Share of the drift and of the vibrato kept for each note (1 = unchanged).
    pub drift: Vec<f32>,
    pub vibrato: Vec<f32>,
    /// Time offset of each note, in seconds.
    pub time: Vec<f32>,
    /// Previous states, for undo.
    undo: Vec<Snapshot>,
}

/// State restored by undo: the segmentation into notes and their edits.
#[derive(Clone, PartialEq)]
struct Snapshot {
    notes: Vec<Note>,
    shifts: Vec<f32>,
    drift: Vec<f32>,
    vibrato: Vec<f32>,
    time: Vec<f32>,
}

/// Shortest note a split may leave, in seconds.
const MIN_PIECE_SECONDS: f32 = 0.030;
/// Longest silence across which two notes can be merged, in seconds.
const MAX_MERGE_GAP_SECONDS: f32 = 0.150;

impl Edits {
    fn untouched(notes: usize) -> Self {
        Self {
            shifts: vec![0.0; notes],
            drift: vec![1.0; notes],
            vibrato: vec![1.0; notes],
            time: vec![0.0; notes],
            undo: Vec::new(),
        }
    }

    fn snapshot(&self, notes: &[Note]) -> Snapshot {
        Snapshot {
            notes: notes.to_vec(),
            shifts: self.shifts.clone(),
            drift: self.drift.clone(),
            vibrato: self.vibrato.clone(),
            time: self.time.clone(),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// The edit of note `index`.
    pub fn note(&self, index: usize) -> NoteEdit {
        NoteEdit {
            shift: self.shifts.get(index).copied().unwrap_or(0.0),
            drift: self.drift.get(index).copied().unwrap_or(1.0),
            vibrato: self.vibrato.get(index).copied().unwrap_or(1.0),
            time: self.time.get(index).copied().unwrap_or(0.0),
        }
    }

    pub fn any(&self) -> bool {
        (0..self.shifts.len()).any(|index| !self.note(index).is_none())
    }
}

/// What the audio thread plays instead of the input, where notes were moved.
#[derive(Default)]
pub struct Playback {
    /// The take with its notes transposed; empty if nothing moved.
    pub wet: Vec<f32>,
    /// Ranges of `wet` (sorted, disjoint) that differ from the take.
    pub ranges: Vec<(usize, usize)>,
    /// Length of the fade at the edges of each range.
    pub fade: usize,
    /// Transport position at the start of the take.
    pub start_pos: i64,
}

impl Playback {
    /// Replaces the input with the transposed version inside the modified ranges, for a block that
    /// starts at transport position `position`. Elsewhere the input passes through.
    pub fn process(&self, position: i64, channels: &mut [&mut [f32]]) {
        let block = channels.first().map_or(0, |channel| channel.len()) as i64;
        let first = position - self.start_pos;
        if self.ranges.is_empty() || first + block <= 0 {
            return;
        }
        let begin = first.max(0) as usize;
        let end = (first + block) as usize;
        let fade = self.fade.max(1) as f32;
        let index = self.ranges.partition_point(|&(_, to)| to <= begin);
        for &(from, to) in &self.ranges[index..] {
            if from >= end {
                break;
            }
            let stop = to.min(end).min(self.wet.len());
            // An empty range must not make the slice panic, on the audio thread.
            let span = from.max(begin).min(stop)..stop;
            for (t, &wet) in span.clone().zip(&self.wet[span]) {
                let gain = ((t - from).min(to - t) as f32 / fade).min(1.0);
                let slot = (t as i64 - first) as usize;
                for channel in channels.iter_mut() {
                    channel[slot] += gain * (wet - channel[slot]);
                }
            }
        }
    }
}

pub struct Shared {
    /// The current buffer; it is replaced when the host changes the sample rate.
    pub capture: Mutex<Arc<CaptureBuffer>>,
    /// The user asked for a take: it starts with the host's playback.
    pub armed: AtomicBool,
    pub capturing: AtomicBool,
    pub analyzing: AtomicBool,
    pub analysis: Mutex<Option<Arc<Analysis>>>,
    /// Host transport, to draw the playhead.
    pub playing: AtomicBool,
    pub play_pos: AtomicI64,
    /// Host tempo (zero while unknown), position in quarter notes at sample zero and bar length in
    /// quarter notes, as `f64` bits.
    tempo: AtomicU64,
    beat_anchor: AtomicU64,
    bar_beats: AtomicU64,
    pub edits: Mutex<Edits>,
    /// The audio thread only accesses it through `try_lock`.
    pub playback: Mutex<Playback>,
    /// Listening to the original take, to compare.
    pub listen_original: AtomicBool,
    /// Last groups of notes rendered, with the edits that produced them.
    shifted: Mutex<Vec<(shift::Group, Vec<NoteEdit>, Segment)>>,
}

impl Default for Shared {
    fn default() -> Self {
        Self::new()
    }
}

impl Shared {
    pub fn new() -> Self {
        Self {
            capture: Mutex::new(Arc::new(CaptureBuffer::new(48_000.0, 0.0))),
            armed: AtomicBool::new(false),
            capturing: AtomicBool::new(false),
            analyzing: AtomicBool::new(false),
            analysis: Mutex::new(None),
            playing: AtomicBool::new(false),
            play_pos: AtomicI64::new(0),
            tempo: AtomicU64::new(0f64.to_bits()),
            beat_anchor: AtomicU64::new(0f64.to_bits()),
            bar_beats: AtomicU64::new(4f64.to_bits()),
            edits: Mutex::new(Edits::default()),
            playback: Mutex::new(Playback::default()),
            listen_original: AtomicBool::new(false),
            shifted: Mutex::new(Vec::new()),
        }
    }

    /// Remembers the host's tempo grid. Wait-free: may be called from the audio thread.
    pub fn set_grid(&self, grid: Tempo) {
        self.beat_anchor.store(grid.anchor.to_bits(), Ordering::Relaxed);
        self.bar_beats.store(grid.bar.to_bits(), Ordering::Relaxed);
        self.tempo.store(grid.bpm.to_bits(), Ordering::Relaxed);
    }

    /// The host's tempo grid, if it gave one.
    pub fn grid(&self) -> Option<Tempo> {
        let bpm = f64::from_bits(self.tempo.load(Ordering::Relaxed));
        let bar = f64::from_bits(self.bar_beats.load(Ordering::Relaxed));
        let anchor = f64::from_bits(self.beat_anchor.load(Ordering::Relaxed));
        (bpm.is_finite() && bpm > 1.0 && bar.is_finite() && bar > 0.0 && anchor.is_finite()).then_some(Tempo {
            bpm,
            anchor,
            bar,
        })
    }

    /// Analyses the current take and publishes the result. Call it off the audio thread.
    pub fn analyze_capture(&self) {
        let capture = self.capture.lock().clone();
        // The analysis runs on the take as it will be saved (see `persist`).
        let mut samples = capture.snapshot();
        persist::quantize(&mut samples);
        let result = (samples.len() as f32 > 0.1 * capture.sample_rate).then(|| {
            Arc::new(crate::analysis::analyze(
                &samples,
                capture.sample_rate,
                capture.start_pos(),
            ))
        });
        self.reset_edits(result.as_ref().map_or(0, |analysis| analysis.notes.len()));
        *self.analysis.lock() = result;
        self.analyzing.store(false, Ordering::Release);
    }

    /// The take and its corrections, for the plugin state.
    pub fn save(&self) -> SavedTake {
        let Some(analysis) = self.analysis.lock().clone() else {
            return SavedTake::default();
        };
        // A single lock for the three lists: they must describe the same instant.
        let Snapshot {
            shifts,
            drift,
            vibrato,
            time,
            ..
        } = self.edits.lock().snapshot(&[]);
        SavedTake {
            sample_rate: analysis.sample_rate,
            start_pos: analysis.start_pos,
            pcm: persist::encode(&analysis.samples),
            notes: analysis.notes.iter().map(|note| (note.start, note.end)).collect(),
            shifts,
            drift,
            vibrato,
            time,
        }
    }

    /// Restores a saved take: analysis, corrections and playback. Call it off the audio thread.
    pub fn restore(&self, saved: &SavedTake) {
        let samples = persist::decode(&saved.pcm).unwrap_or_default();
        let valid = !samples.is_empty() && saved.sample_rate.is_finite() && saved.sample_rate >= 8_000.0;
        let result = valid.then(|| {
            let analysis = crate::analysis::analyze(&samples, saved.sample_rate, saved.start_pos);
            // The saved segmentation (which the user may have retouched) replaces the one the
            // analysis just rebuilt, if it is consistent with the take.
            let ordered = saved.notes.windows(2).all(|pair| pair[0].1 <= pair[1].0);
            let notes: Option<Vec<Note>> = (!saved.notes.is_empty() && ordered)
                .then(|| {
                    saved
                        .notes
                        .iter()
                        .map(|&(start, end)| analysis.note_over(start, end))
                        .collect()
                })
                .flatten();
            Arc::new(match notes {
                Some(notes) => analysis.with_notes(notes),
                None => analysis,
            })
        });
        let notes = result.as_ref().map_or(0, |analysis| analysis.notes.len());
        self.reset_edits(notes);
        *self.analysis.lock() = result;
        // The corrections only hold if the analysis found the same notes.
        if notes > 0 && saved.shifts.len() == notes {
            let mut edits = self.edits.lock();
            for (shift, &saved_shift) in edits.shifts.iter_mut().zip(&saved.shifts) {
                if saved_shift.is_finite() {
                    *shift = saved_shift.clamp(-MAX_SHIFT, MAX_SHIFT);
                }
            }
            // Missing from projects saved before these settings existed.
            let amounts = |saved: &[f32]| -> Option<Vec<f32>> {
                (saved.len() == notes && saved.iter().all(|amount| amount.is_finite()))
                    .then(|| saved.iter().map(|amount| amount.clamp(0.0, 1.0)).collect())
            };
            if let Some(drift) = amounts(&saved.drift) {
                edits.drift = drift;
            }
            if let Some(vibrato) = amounts(&saved.vibrato) {
                edits.vibrato = vibrato;
            }
            if saved.time.len() == notes && saved.time.iter().all(|offset| offset.is_finite()) {
                edits.time = saved
                    .time
                    .iter()
                    .map(|offset| offset.clamp(-MAX_TIME_SHIFT, MAX_TIME_SHIFT))
                    .collect();
            }
        }
        self.render();
        self.analyzing.store(false, Ordering::Release);
    }

    /// Drops the analysed take if it is not at this sample rate: its positions would no longer
    /// match the transport's.
    pub fn drop_take_unless_at(&self, sample_rate: f32) {
        let mut analysis = self.analysis.lock();
        if analysis.as_ref().is_some_and(|a| a.sample_rate != sample_rate) {
            *analysis = None;
            drop(analysis);
            self.reset_edits(0);
        }
    }

    /// Starts again from a take with no note moved.
    fn reset_edits(&self, notes: usize) {
        *self.edits.lock() = Edits::untouched(notes);
        self.shifted.lock().clear();
        // The old buffer is freed here, outside the lock the audio thread tries to take.
        let previous = std::mem::take(&mut *self.playback.lock());
        drop(previous);
    }

    /// Notes of the current take.
    fn notes(&self) -> Vec<Note> {
        self.analysis
            .lock()
            .as_ref()
            .map_or_else(Vec::new, |analysis| analysis.notes.clone())
    }

    /// Remembers the state of the notes before a change, so that it can be undone.
    pub fn push_undo(&self) {
        let notes = self.notes();
        let mut edits = self.edits.lock();
        let snapshot = edits.snapshot(&notes);
        if edits.undo.last() != Some(&snapshot) {
            edits.undo.push(snapshot);
        }
    }

    /// Forgets the last remembered state if nothing changed since.
    pub fn discard_unchanged_undo(&self) {
        let notes = self.notes();
        let mut edits = self.edits.lock();
        if edits.undo.last() == Some(&edits.snapshot(&notes)) {
            edits.undo.pop();
        }
    }

    pub fn undo(&self) {
        let Some(analysis) = self.analysis.lock().clone() else {
            return;
        };
        let Some(previous) = self.edits.lock().undo.pop() else {
            return;
        };
        self.set_notes(
            &analysis,
            previous.notes,
            previous.shifts,
            previous.drift,
            previous.vibrato,
            previous.time,
        );
    }

    /// Replaces the segmentation into notes and the edits that go with it, without touching the
    /// undo history.
    fn set_notes(
        &self,
        analysis: &Analysis,
        notes: Vec<Note>,
        shifts: Vec<f32>,
        drift: Vec<f32>,
        vibrato: Vec<f32>,
        time: Vec<f32>,
    ) {
        if notes != analysis.notes {
            *self.analysis.lock() = Some(Arc::new(analysis.with_notes(notes)));
            // The note indices changed: the groups already rendered no longer apply.
            self.shifted.lock().clear();
        }
        let mut edits = self.edits.lock();
        edits.shifts = shifts;
        edits.drift = drift;
        edits.vibrato = vibrato;
        edits.time = time;
    }

    /// True if the note can be split at this frame: a long enough, voiced piece is needed on each
    /// side.
    pub fn can_split(analysis: &Analysis, note: usize, frame: usize) -> bool {
        let Some(whole) = analysis.notes.get(note) else {
            return false;
        };
        let frames_per_second = analysis.sample_rate / analysis.hop.max(1) as f32;
        let least = ((MIN_PIECE_SECONDS * frames_per_second).round() as usize).max(1);
        frame >= whole.start + least
            && frame + least <= whole.end
            && analysis.note_over(whole.start, frame).is_some()
            && analysis.note_over(frame, whole.end).is_some()
    }

    /// Splits a note in two at the given frame. Each half keeps the transposition and the settings
    /// of the original note: the sound does not change until one of them is touched.
    pub fn split_note(&self, note: usize, frame: usize) -> bool {
        let Some(analysis) = self.analysis.lock().clone() else {
            return false;
        };
        if !Self::can_split(&analysis, note, frame) {
            return false;
        }
        let whole = &analysis.notes[note];
        let pieces = [
            analysis.note_over(whole.start, frame),
            analysis.note_over(frame, whole.end),
        ];
        let mut notes = analysis.notes.clone();
        notes.splice(note..note + 1, pieces.into_iter().flatten());
        let duplicate = |values: &[f32]| -> Vec<f32> {
            let mut values = values.to_vec();
            if let Some(&value) = values.get(note) {
                values.insert(note, value);
            }
            values
        };
        let (shifts, drift, vibrato, time) = {
            let edits = self.edits.lock();
            (
                duplicate(&edits.shifts),
                duplicate(&edits.drift),
                duplicate(&edits.vibrato),
                duplicate(&edits.time),
            )
        };
        self.set_notes(&analysis, notes, shifts, drift, vibrato, time);
        true
    }

    /// True if the note can be merged with the next one: they must be close.
    pub fn can_merge(analysis: &Analysis, note: usize) -> bool {
        let (Some(first), Some(second)) = (analysis.notes.get(note), analysis.notes.get(note + 1)) else {
            return false;
        };
        let frames_per_second = analysis.sample_rate / analysis.hop.max(1) as f32;
        second.start <= first.end + (MAX_MERGE_GAP_SECONDS * frames_per_second) as usize
    }

    /// Merges a note with the next one. The resulting note sits at the final pitch the longer of
    /// the two had, so that merging does not move it.
    pub fn merge_notes(&self, note: usize) -> bool {
        let Some(analysis) = self.analysis.lock().clone() else {
            return false;
        };
        if !Self::can_merge(&analysis, note) {
            return false;
        }
        let (first, second) = (&analysis.notes[note], &analysis.notes[note + 1]);
        let Some(merged) = analysis.note_over(first.start, second.end) else {
            return false;
        };
        let keep = if second.end - second.start > first.end - first.start {
            note + 1
        } else {
            note
        };
        let (shifts, drift, vibrato, time) = {
            let edits = self.edits.lock();
            let kept = edits.note(keep);
            let target = analysis.notes[keep].pitch + kept.shift;
            let shift = (target - merged.pitch).clamp(-MAX_SHIFT, MAX_SHIFT);
            let replace = |values: &[f32], value: f32| -> Vec<f32> {
                let mut values = values.to_vec();
                if note + 1 < values.len() {
                    values.splice(note..note + 2, [value]);
                }
                values
            };
            // The resulting note starts where the first one started.
            let starts = edits.note(note).time;
            (
                replace(&edits.shifts, shift),
                replace(&edits.drift, kept.drift),
                replace(&edits.vibrato, kept.vibrato),
                replace(&edits.time, starts),
            )
        };
        let mut notes = analysis.notes.clone();
        notes.splice(note..note + 2, [merged]);
        self.set_notes(&analysis, notes, shifts, drift, vibrato, time);
        true
    }

    /// Moves a note in time, in seconds (positive = later).
    pub fn set_time(&self, note: usize, seconds: f32) {
        if let Some(time) = self.edits.lock().time.get_mut(note) {
            *time = seconds.clamp(-MAX_TIME_SHIFT, MAX_TIME_SHIFT);
        }
    }

    pub fn set_shift(&self, note: usize, semitones: f32) {
        if let Some(shift) = self.edits.lock().shifts.get_mut(note) {
            *shift = semitones.clamp(-MAX_SHIFT, MAX_SHIFT);
        }
    }

    /// Sets the share of drift and vibrato kept for a note (between 0 and 1).
    pub fn set_shape(&self, note: usize, drift: f32, vibrato: f32) {
        let mut edits = self.edits.lock();
        if note < edits.drift.len() && note < edits.vibrato.len() {
            edits.drift[note] = drift.clamp(0.0, 1.0);
            edits.vibrato[note] = vibrato.clamp(0.0, 1.0);
        }
    }

    /// Snaps each note to the note of the scale nearest to its current position.
    pub fn snap_all(&self, analysis: &Analysis, scale: Scale, strength: f32) {
        let mut edits = self.edits.lock();
        for (shift, note) in edits.shifts.iter_mut().zip(&analysis.notes) {
            // `strength` of the way from where the note is now to the note of the scale.
            let heard = note.pitch + *shift;
            let target = heard + (scale.snap(heard) - heard) * strength;
            *shift = (target - note.pitch).clamp(-MAX_SHIFT, MAX_SHIFT);
        }
    }

    /// Puts the start of every note on the nearest line of the grid, `strength` of the way (1 for
    /// all the way). See [`quantize_offsets`].
    pub fn quantize_all(&self, analysis: &Analysis, grid: Tempo, step: f64, strength: f32) {
        let mut edits = self.edits.lock();
        let offsets = quantize_offsets(analysis, &edits.time, grid, step, strength);
        edits.time = offsets;
    }

    /// Recomputes what the audio thread plays from the current edits. Call it off the audio thread.
    pub fn render(&self) {
        let Some(analysis) = self.analysis.lock().clone() else {
            return;
        };
        let wanted: Vec<NoteEdit> = {
            let edits = self.edits.lock();
            (0..edits.shifts.len()).map(|index| edits.note(index)).collect()
        };
        if wanted.len() != analysis.notes.len() {
            return;
        }

        // Only the groups of notes whose edits changed are rendered again.
        let plan = shift::plan(&analysis, &wanted);
        let mut shifted = self.shifted.lock();
        let mut previous = std::mem::take(&mut *shifted);
        for group in plan.groups {
            let edits = wanted[group.notes.clone()].to_vec();
            let entry = match previous
                .iter()
                .position(|(done, with, _)| *done == group && *with == edits)
            {
                Some(index) => previous.swap_remove(index),
                None => {
                    let segment = shift::render_group(&analysis, &group, &wanted, &plan.map);
                    (group, edits, segment)
                }
            };
            shifted.push(entry);
        }
        let segments: Vec<&Segment> = shifted.iter().map(|(_, _, segment)| segment).collect();
        let (wet, ranges) = shift::mix(&analysis, &segments);
        let mut next = Playback {
            wet,
            ranges,
            fade: shift::fade_len(analysis.sample_rate),
            start_pos: analysis.start_pos,
        };

        // A new take may have arrived meanwhile: its rendering starts from scratch.
        let still_current = self
            .analysis
            .lock()
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &analysis));
        if still_current {
            std::mem::swap(&mut *self.playback.lock(), &mut next);
        }
    }

    /// Replaces the take with a synthetic melody.
    pub fn load_demo(&self) {
        let rate = 48_000.0;
        let melody = [
            (57.0, 0.55, 0.05),
            (60.15, 0.40, 0.0),
            (64.0, 0.70, 0.15),
            (62.3, 0.30, 0.0),
            (60.0, 0.35, 0.0),
            (59.7, 0.90, 0.25),
            (55.0, 0.45, 0.0),
            (57.0, 1.20, 0.3),
            (64.2, 0.50, 0.0),
            (65.0, 0.45, 0.05),
            (67.0, 0.80, 0.1),
            (64.0, 0.4, 0.0),
            (60.0, 1.4, 0.2),
        ];
        let samples = crate::analysis::synth_melody(rate, &melody, 0.25);
        let buffer = CaptureBuffer::new(rate, MAX_CAPTURE_SECONDS);
        for &sample in &samples {
            buffer.push(sample);
        }
        *self.capture.lock() = Arc::new(buffer);
        self.analyze_capture();
    }

    /// Discards the take and its analysis.
    pub fn clear(&self) {
        if !self.capturing.load(Ordering::Acquire) {
            self.capture.lock().restart(0);
            *self.analysis.lock() = None;
            self.reset_edits(0);
        }
    }
}

/// Share of its length a note may gain or lose when the notes of a phrase are put on the grid.
const QUANTIZE_STRETCH: f32 = 0.2;

/// Time offsets that put the start of every note on the nearest line of the grid, `strength` of
/// the way. `current` holds the offsets the notes have now; a note further than the largest shift
/// from any line keeps its own.
///
/// Notes sung in one breath share their boundaries, so moving one start changes the length of the
/// note before it. A short passing note sent to a line of its own would be crushed or drawn out,
/// which sounds robotic: inside a phrase, a start therefore follows the previous one closely enough
/// for the note between them to keep its length within [`QUANTIZE_STRETCH`].
pub fn quantize_offsets(analysis: &Analysis, current: &[f32], grid: Tempo, step: f64, strength: f32) -> Vec<f32> {
    // Smallest non-zero offset. The boundary between two tied notes follows the second one only if
    // that one is shifted: a tied note already in place gets this inaudible offset so that the note
    // before it does not drag it along.
    const PINNED: f32 = 0.0002;
    let mut offsets = current.to_vec();
    let mut previous: Option<(f32, f32, f32)> = None;
    for (time, note) in offsets.iter_mut().zip(&analysis.notes) {
        let start = analysis.frame_time(note.start);
        let end = analysis.frame_time(note.end);
        let before = previous.filter(|&(_, previous_end, _)| start - previous_end < shift::TIED_SECONDS);
        let mut offset = (grid.nearest(start as f64, step) as f32 - start) * strength;
        if offset.abs() <= MAX_TIME_SHIFT {
            if let Some((previous_start, _, previous_offset)) = before {
                let slack = QUANTIZE_STRETCH * (start - previous_start);
                offset = offset.clamp(previous_offset - slack, previous_offset + slack);
            }
            if offset.abs() < PINNED {
                offset = if before.is_some() { PINNED } else { 0.0 };
            }
            *time = offset;
        }
        previous = Some((start, end, *time));
    }
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_captured_take_is_analysed_and_can_be_cleared() {
        let shared = Shared::new();
        let rate = 44_100.0;
        let buffer = Arc::new(CaptureBuffer::new(rate, 2.0));
        *shared.capture.lock() = buffer.clone();

        // The audio thread writes in blocks, as in `process()`.
        let samples = crate::analysis::synth_melody(rate, &[(64.0, 0.5, 0.1), (67.0, 0.5, 0.1)], 0.0);
        buffer.restart(88_200);
        for block in samples.chunks(512) {
            for &sample in block {
                assert!(buffer.push(sample));
            }
        }
        assert_eq!(buffer.len(), samples.len());
        assert!(buffer.peak(0, samples.len()) > 0.1);

        shared.analyzing.store(true, Ordering::Release);
        shared.analyze_capture();
        assert!(!shared.analyzing.load(Ordering::Acquire));
        let analysis = shared.analysis.lock().clone().expect("the take is analysed");
        assert_eq!(analysis.start_pos, 88_200);
        assert_eq!(analysis.notes.len(), 2);
        assert!((analysis.notes[1].pitch - 67.0).abs() < 0.1);

        shared.clear();
        assert!(shared.analysis.lock().is_none());
        assert!(buffer.is_empty());
    }

    #[test]
    fn moved_notes_are_played_in_place_of_the_input() {
        let shared = Shared::new();
        let rate = 48_000.0;
        let samples = crate::analysis::synth_melody(rate, &[(57.0, 0.5, 0.1), (60.0, 0.5, 0.1)], 0.0);
        let buffer = Arc::new(CaptureBuffer::new(rate, 2.0));
        buffer.restart(1_000);
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        let analysis = shared.analysis.lock().clone().unwrap();
        assert_eq!(shared.edits.lock().shifts, vec![0.0, 0.0]);

        // Nothing moved: the audio thread has nothing to replace.
        shared.render();
        assert!(shared.playback.lock().ranges.is_empty());

        shared.push_undo();
        shared.set_shift(1, 2.0);
        shared.render();
        let edits = [
            NoteEdit::NONE,
            NoteEdit {
                shift: 2.0,
                ..NoteEdit::NONE
            },
        ];
        let groups = shift::plan(&analysis, &edits).groups;
        assert_eq!(groups.len(), 1);
        let (from, to) = (groups[0].from, groups[0].to);
        assert_eq!(shared.playback.lock().ranges, vec![(from, to)]);

        // Playback in blocks of 256, starting before the take; the input is the original take on
        // two channels.
        let mut output = vec![0.0f32; samples.len()];
        let playback = shared.playback.lock();
        let mut position = 1_000 - 300;
        while position < 1_000 + samples.len() as i64 {
            let dry = |i: i64| samples.get((position + i - 1_000) as usize).copied().unwrap_or(0.0);
            let mut left: Vec<f32> = (0..256)
                .map(|i| if position + i >= 1_000 { dry(i) } else { 0.0 })
                .collect();
            let mut right = left.clone();
            playback.process(position, &mut [&mut left[..], &mut right[..]]);
            assert_eq!(left, right);
            for (i, &value) in left.iter().enumerate() {
                let t = position + i as i64 - 1_000;
                if t >= 0 && (t as usize) < output.len() {
                    output[t as usize] = value;
                }
            }
            position += 256;
        }
        drop(playback);
        assert_eq!(output[..from], samples[..from]);
        assert_eq!(output[to..], samples[to..]);
        let heard = crate::analysis::analyze(&output, rate, 0);
        assert_eq!(heard.notes.len(), 2);
        assert!((heard.notes[0].pitch - 57.0).abs() < 0.1);
        assert!((heard.notes[1].pitch - 62.0).abs() < 0.1, "{}", heard.notes[1].pitch);

        // Undo brings the note back and empties the playback.
        shared.undo();
        shared.render();
        assert_eq!(shared.edits.lock().shifts, vec![0.0, 0.0]);
        assert!(shared.playback.lock().ranges.is_empty());
        assert!(!shared.edits.lock().can_undo());
    }

    #[test]
    fn snapping_puts_every_note_on_a_semitone() {
        let shared = Shared::new();
        let rate = 48_000.0;
        let samples = crate::analysis::synth_melody(rate, &[(57.3, 0.5, 0.1), (59.6, 0.5, 0.1)], 0.0);
        let buffer = Arc::new(CaptureBuffer::new(rate, 2.0));
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        let analysis = shared.analysis.lock().clone().unwrap();
        shared.snap_all(&analysis, Scale::default(), 1.0);
        let shifts = shared.edits.lock().shifts.clone();
        assert!(
            (shifts[0] + 0.3).abs() < 0.05 && (shifts[1] - 0.4).abs() < 0.05,
            "{shifts:?}"
        );

        // In C major, the slightly sharp A stays an A and the sharp B flat goes up to B.
        let c_major = Scale {
            root: 0,
            kind: crate::scale::ScaleKind::Major,
        };
        shared.set_shift(1, -0.9);
        shared.snap_all(&analysis, c_major, 1.0);
        let shifts = shared.edits.lock().shifts.clone();
        assert!((analysis.notes[1].pitch + shifts[1] - 59.0).abs() < 0.05, "{shifts:?}");

        shared.set_shift(0, 40.0);
        assert_eq!(shared.edits.lock().shifts[0], MAX_SHIFT);
    }

    #[test]
    fn reshaping_a_note_is_rendered_and_can_be_undone() {
        let shared = Shared::new();
        let rate = 48_000.0;
        let samples = crate::analysis::synth_melody(rate, &[(62.0, 1.2, 0.1)], 0.4);
        let buffer = Arc::new(CaptureBuffer::new(rate, 2.0));
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        assert!(!shared.edits.lock().any());

        shared.push_undo();
        shared.set_shape(0, 0.3, -2.0);
        assert_eq!(
            shared.edits.lock().note(0),
            NoteEdit {
                drift: 0.3,
                vibrato: 0.0,
                ..NoteEdit::NONE
            }
        );
        assert!(shared.edits.lock().any());
        shared.render();
        assert_eq!(shared.playback.lock().ranges.len(), 1);

        shared.undo();
        shared.render();
        assert!(shared.edits.lock().note(0).is_none());
        assert!(shared.playback.lock().ranges.is_empty());
    }

    /// A take of two tied notes (A, C) followed by a silence, then an E.
    fn three_notes() -> (Shared, Arc<Analysis>) {
        let shared = Shared::new();
        let rate = 48_000.0;
        let samples = crate::analysis::synth_melody(rate, &[(57.0, 0.5, 0.0), (60.0, 0.5, 0.4), (64.0, 0.5, 0.1)], 0.0);
        let buffer = Arc::new(CaptureBuffer::new(rate, 3.0));
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        let analysis = shared.analysis.lock().clone().unwrap();
        assert_eq!(analysis.notes.len(), 3);
        (shared, analysis)
    }

    #[test]
    fn every_note_can_be_put_on_the_grid() {
        let (shared, analysis) = three_notes();
        // At 100 bpm, a sixteenth note lasts 0.15 s.
        let grid = Tempo {
            bpm: 100.0,
            anchor: 0.0,
            bar: 4.0,
        };
        let heard_starts = |shared: &Shared| -> Vec<f32> {
            let edits = shared.edits.lock();
            let edits: Vec<NoteEdit> = (0..3).map(|index| edits.note(index)).collect();
            let map = shift::TimeMap::new(&analysis, &edits);
            let starts = analysis.notes.iter();
            starts
                .map(|note| map.forward_seconds(analysis.sample_rate, analysis.frame_time(note.start)))
                .collect()
        };
        let lines: Vec<f32> = analysis
            .notes
            .iter()
            .map(|note| grid.nearest(analysis.frame_time(note.start) as f64, 0.25) as f32)
            .collect();

        shared.quantize_all(&analysis, grid, 0.25, 1.0);
        for (index, (heard, line)) in heard_starts(&shared).iter().zip(&lines).enumerate() {
            // The first note starts at the very beginning of the take and has no room to move.
            if index > 0 {
                assert!((heard - line).abs() < 0.001, "note {index}: {heard} instead of {line}");
            }
        }

        // Halfway, each note travels half the distance.
        shared.quantize_all(&analysis, grid, 0.25, 0.5);
        for (index, (heard, line)) in heard_starts(&shared).iter().zip(&lines).enumerate().skip(1) {
            let start = analysis.frame_time(analysis.notes[index].start);
            assert!((heard - (start + line) / 2.0).abs() < 0.001, "note {index}: {heard}");
        }
    }

    #[test]
    fn correcting_all_can_stop_part_of_the_way() {
        let shared = Shared::new();
        let samples = crate::analysis::synth_melody(48_000.0, &[(57.3, 0.4, 0.2), (60.4, 0.4, 0.2)], 0.0);
        let buffer = Arc::new(CaptureBuffer::new(48_000.0, 2.0));
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        let analysis = shared.analysis.lock().clone().unwrap();
        assert_eq!(analysis.notes.len(), 2);
        shared.snap_all(&analysis, Scale::default(), 0.5);
        let halfway: Vec<f32> = (0..2).map(|index| shared.edits.lock().note(index).shift).collect();
        for (shift, note) in halfway.iter().zip(&analysis.notes) {
            let all_the_way = note.pitch.round() - note.pitch;
            assert!(
                (shift - all_the_way / 2.0).abs() < 0.01,
                "{shift} instead of half of {all_the_way}"
            );
        }
        // A second pass starts from where the notes are: three quarters of the way in all.
        shared.snap_all(&analysis, Scale::default(), 0.5);
        for (index, note) in analysis.notes.iter().enumerate() {
            let shift = shared.edits.lock().note(index).shift;
            let all_the_way = note.pitch.round() - note.pitch;
            assert!((shift - all_the_way * 0.75).abs() < 0.01, "{shift}");
        }
    }

    #[test]
    fn quantizing_a_phrase_does_not_crush_its_short_notes() {
        // A passing note of 80 ms between two long ones, all sung in one breath.
        let samples =
            crate::analysis::synth_melody(48_000.0, &[(57.0, 0.33, 0.0), (59.0, 0.08, 0.0), (60.0, 0.5, 0.3)], 0.0);
        let analysis = crate::analysis::analyze(&samples, 48_000.0, 0);
        assert_eq!(analysis.notes.len(), 3, "{:?}", analysis.notes);
        let grid = Tempo {
            bpm: 100.0,
            anchor: 0.0,
            bar: 4.0,
        };
        let offsets = quantize_offsets(&analysis, &[0.0; 3], grid, 0.25, 1.0);
        // Left to themselves, the last two starts would go to lines 150 ms apart.
        let starts: Vec<f32> = analysis
            .notes
            .iter()
            .map(|note| analysis.frame_time(note.start))
            .collect();
        let alone: Vec<f32> = starts
            .iter()
            .map(|&start| grid.nearest(start as f64, 0.25) as f32 - start)
            .collect();
        assert!((alone[2] - alone[1]).abs() > 0.03, "{alone:?}");
        for index in 1..3 {
            let length = starts[index] - starts[index - 1];
            let change = (offsets[index] - offsets[index - 1]).abs() / length;
            assert!(
                change <= QUANTIZE_STRETCH + 0.001,
                "note {}: length changed by {change}",
                index - 1
            );
        }
    }

    #[test]
    fn a_note_can_be_split_and_the_split_undone() {
        let (shared, analysis) = three_notes();
        let whole = analysis.notes[1].clone();
        let middle = (whole.start + whole.end) / 2;
        shared.set_shift(1, 0.5);
        shared.set_shape(1, 0.4, 0.6);
        shared.set_time(1, 0.02);

        // Too close to an edge, or outside the note: refused.
        assert!(!Shared::can_split(&analysis, 1, whole.start + 2));
        assert!(!Shared::can_split(&analysis, 1, whole.end));
        assert!(!Shared::can_split(&analysis, 9, middle));
        assert!(!shared.split_note(1, whole.start));
        assert_eq!(shared.analysis.lock().as_ref().unwrap().notes.len(), 3);

        shared.push_undo();
        assert!(shared.split_note(1, middle));
        let cut = shared.analysis.lock().clone().unwrap();
        assert!(cut.same_take(&analysis));
        assert_eq!(cut.notes.len(), 4);
        assert_eq!((cut.notes[1].start, cut.notes[1].end), (whole.start, middle));
        assert_eq!((cut.notes[2].start, cut.notes[2].end), (middle, whole.end));
        assert_eq!(cut.notes[3], analysis.notes[2]);
        // Both halves inherit the settings of the note.
        let edits: Vec<NoteEdit> = (0..4).map(|index| shared.edits.lock().note(index)).collect();
        let inherited = NoteEdit {
            shift: 0.5,
            drift: 0.4,
            vibrato: 0.6,
            time: 0.02,
        };
        assert_eq!(edits, vec![NoteEdit::NONE, inherited, inherited, NoteEdit::NONE]);
        shared.render();
        assert!(!shared.playback.lock().ranges.is_empty());

        // Each half then moves on its own.
        shared.set_shift(2, -1.0);
        shared.render();

        shared.undo();
        let back = shared.analysis.lock().clone().unwrap();
        assert_eq!(back.notes, analysis.notes);
        assert_eq!(shared.edits.lock().note(1), inherited);
        assert_eq!(shared.edits.lock().shifts.len(), 3);
        shared.render();
        assert!(!shared.edits.lock().can_undo());
    }

    #[test]
    fn close_notes_can_be_merged_but_not_distant_ones() {
        let (shared, analysis) = three_notes();
        assert!(Shared::can_merge(&analysis, 0));
        assert!(
            !Shared::can_merge(&analysis, 1),
            "a long silence separates these two notes"
        );
        assert!(!Shared::can_merge(&analysis, 2));
        assert!(!shared.merge_notes(1));

        // The longer of the two, raised by 0.3 semitone, gives its final pitch to the whole.
        let length = |index: usize| analysis.notes[index].end - analysis.notes[index].start;
        let longer = if length(1) > length(0) { 1 } else { 0 };
        shared.set_shift(longer, 0.3);
        shared.set_shape(longer, 0.5, 0.25);
        shared.push_undo();
        assert!(shared.merge_notes(0));
        let merged = shared.analysis.lock().clone().unwrap();
        assert_eq!(merged.notes.len(), 2);
        assert_eq!(
            (merged.notes[0].start, merged.notes[0].end),
            (analysis.notes[0].start, analysis.notes[1].end)
        );
        assert_eq!(merged.notes[1], analysis.notes[2]);
        let edit = shared.edits.lock().note(0);
        assert!((merged.notes[0].pitch + edit.shift - (analysis.notes[longer].pitch + 0.3)).abs() < 1.0e-3);
        assert_eq!((edit.drift, edit.vibrato), (0.5, 0.25));
        assert_eq!(shared.edits.lock().shifts.len(), 2);
        shared.render();
        assert_eq!(shared.playback.lock().ranges.len(), 1);

        shared.undo();
        assert_eq!(shared.analysis.lock().as_ref().unwrap().notes, analysis.notes);
        assert_eq!(
            shared.edits.lock().note(longer),
            NoteEdit {
                shift: 0.3,
                drift: 0.5,
                vibrato: 0.25,
                time: 0.0
            }
        );
        assert!(shared.edits.lock().note(1 - longer).is_none());
    }

    #[test]
    fn a_full_buffer_refuses_samples_and_a_tiny_take_gives_nothing() {
        let shared = Shared::new();
        let buffer = Arc::new(CaptureBuffer::new(1_000.0, 0.05));
        *shared.capture.lock() = buffer.clone();
        for _ in 0..50 {
            assert!(buffer.push(0.5));
        }
        assert!(!buffer.push(0.5));
        assert_eq!(buffer.len(), 50);
        shared.analyze_capture();
        assert!(shared.analysis.lock().is_none());
    }
}
