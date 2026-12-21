//! State shared between the audio thread, the analysis task and the interface.

use crate::analysis::{Analysis, Note};
use crate::grid::Tempo;
use crate::persist::{self, SavedTake};
use crate::scale::Scale;
use crate::shift::{self, NoteEdit, Segment, MAX_TIME_SHIFT, MAX_TONE, MAX_TOTAL_SHIFT};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;

/// A capture shorter than this is not a take.
pub const MIN_TAKE_SECONDS: f32 = 0.1;

/// Sample rates a saved take may claim. A state that says otherwise is damaged, and analysing it
/// would reserve memory in proportion to the rate it claims: enough, with a rate that is far out,
/// to bring the host down. No interface runs faster than the upper bound.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;
pub const MAX_SAMPLE_RATE: f32 = 768_000.0;

/// Furthest from the start of the song a saved take may claim to start, in samples either way:
/// more than eleven years at the highest sample rate. Past it the state is damaged, and the
/// positions computed from it on the audio thread could overflow.
pub const MAX_START_POS: i64 = 1 << 48;

/// Maximum length of a take.
pub const MAX_CAPTURE_SECONDS: f32 = 300.0;

/// Preallocated buffer of one or two channels, which keeps the samples exactly as the host gave
/// them. The audio thread writes to it without locking or allocating; the other threads read it
/// back up to `len()`.
pub struct CaptureBuffer {
    /// One buffer per channel, all of the same length.
    data: Vec<Box<[AtomicU32]>>,
    len: AtomicUsize,
    start_pos: AtomicI64,
    pub sample_rate: f32,
}

impl CaptureBuffer {
    /// A mono buffer.
    pub fn new(sample_rate: f32, seconds: f32) -> Self {
        Self::with_channels(sample_rate, seconds, 1)
    }

    /// A buffer of one or two channels.
    pub fn with_channels(sample_rate: f32, seconds: f32, channels: usize) -> Self {
        let capacity = (sample_rate * seconds) as usize;
        Self {
            data: (0..channels.clamp(1, 2))
                .map(|_| (0..capacity).map(|_| AtomicU32::new(0)).collect())
                .collect(),
            len: AtomicUsize::new(0),
            start_pos: AtomicI64::new(0),
            sample_rate,
        }
    }

    pub fn channels(&self) -> usize {
        self.data.len()
    }

    /// Starts a new take, which replaces the previous one.
    pub fn restart(&self, start_pos: i64) {
        self.len.store(0, Ordering::Release);
        self.start_pos.store(start_pos, Ordering::Relaxed);
    }

    /// Appends a sample to every channel. Returns `false` when the buffer is full.
    #[inline]
    pub fn push(&self, sample: f32) -> bool {
        self.push_stereo(sample, sample)
    }

    /// Appends a sample to each channel; a mono buffer only keeps the left one. Returns `false`
    /// when the buffer is full.
    #[inline]
    pub fn push_stereo(&self, left: f32, right: f32) -> bool {
        let len = self.len.load(Ordering::Relaxed);
        if len >= self.capacity() {
            return false;
        }
        self.data[0][len].store(left.to_bits(), Ordering::Relaxed);
        if let Some(channel) = self.data.get(1) {
            channel[len].store(right.to_bits(), Ordering::Relaxed);
        }
        self.len.store(len + 1, Ordering::Release);
        true
    }

    pub fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    /// Number of samples the buffer can hold.
    pub fn capacity(&self) -> usize {
        self.data[0].len()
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

    /// Largest absolute value, over all channels, in a range of samples already written.
    pub fn peak(&self, from: usize, to: usize) -> f32 {
        let to = to.min(self.len());
        self.data
            .iter()
            .flat_map(|channel| &channel[from.min(to)..to])
            .map(|slot| f32::from_bits(slot.load(Ordering::Relaxed)).abs())
            .fold(0.0, f32::max)
    }

    /// What was captured so far, channel by channel. A value that is not a number, which a faulty
    /// plugin upstream may send, becomes a zero: it would spoil the analysis and the playback.
    pub fn snapshot(&self) -> Vec<Vec<f32>> {
        let len = self.len();
        self.data
            .iter()
            .map(|channel| {
                channel[..len]
                    .iter()
                    .map(|slot| f32::from_bits(slot.load(Ordering::Relaxed)))
                    .map(|sample| if sample.is_finite() { sample } else { 0.0 })
                    .collect()
            })
            .collect()
    }
}

/// What the audio thread does with the take from one block to the next: it starts with playback
/// once armed, and ends with it, when it is disarmed, when the buffer is full, or when the
/// transport jumps (a loop, a click in the timeline). A take that went on across a jump would
/// hold two passages end to end and be played back out of place.
#[derive(Default)]
pub struct Recorder {
    active: bool,
    /// Transport position the next block must start at for playback to have been linear.
    expected: i64,
    /// The take that ended last was cut by a jump of the transport.
    jumped: bool,
}

/// Shortest move of the transport, in seconds, that counts as a jump; see [`Recorder::slack`].
pub const JUMP_SECONDS: f32 = 0.020;

impl Recorder {
    /// True while a take is being captured.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// True if the take that ended last was cut by a jump of the transport rather than ended by
    /// the user, the host or a full buffer.
    pub fn jumped(&self) -> bool {
        self.jumped
    }

    /// Forgets the take in progress, if any.
    pub fn reset(&mut self) {
        self.active = false;
        self.jumped = false;
    }

    /// Handles one block. `position` is where the block starts in the song, or `None` while the
    /// host is stopped or does not say where it is: nothing is captured then, since a take with
    /// no position could not be played back in its place. Returns `true` when a take just ended
    /// and is ready to be analysed. Wait-free and without allocation: called on the audio thread.
    pub fn block(
        &mut self,
        capture: &CaptureBuffer,
        armed: bool,
        position: Option<i64>,
        left: &[f32],
        right: &[f32],
    ) -> bool {
        let Some(position) = position.filter(|_| armed) else {
            self.jumped = false;
            return std::mem::take(&mut self.active);
        };
        if !self.active {
            capture.restart(position);
            self.active = true;
            self.jumped = false;
        } else if position.saturating_sub(self.expected).saturating_abs() > Self::slack(left.len(), capture.sample_rate)
        {
            // The transport jumped: the take ends just before the jump.
            self.active = false;
            self.jumped = true;
            return true;
        }
        self.expected = position.saturating_add(left.len() as i64);
        for (&left, &right) in left.iter().zip(right) {
            if !capture.push_stereo(left, right) {
                self.active = false;
                return true;
            }
        }
        false
    }

    /// How far from the expected position a block may start without being a jump: two blocks, and
    /// [`JUMP_SECONDS`] at least.
    ///
    /// Playback that is linear must never be taken for a jump, since that ends the take. What a
    /// host can be off by without having jumped is small: a sample, when it derives the position
    /// from seconds or beats and rounds it; a whole block, when it gives the position of the end
    /// of the block, or the same position to the pieces it cut one of its own blocks into. Two
    /// blocks cover that with room to spare, and the floor covers hosts that work in blocks of a
    /// few samples. A loop or a click in the timeline, on the other hand, moves the transport by
    /// a passage of music, far more than either. A move that stays under the tolerance leaves the
    /// take out of place by that much at most.
    ///
    /// This has only been tried on positions made up for the tests, not in a host.
    fn slack(block: usize, sample_rate: f32) -> i64 {
        let floor = (JUMP_SECONDS * sample_rate) as i64;
        (2 * block as i64).max(floor)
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
    /// Timbre and breath settings of each note (1 = as tuned by ear); see [`NoteEdit`].
    pub timbre: Vec<f32>,
    pub breath: Vec<f32>,
    /// Previous states, for undo, and the states undone since the last change, for redo.
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The states that could be redone before the change in progress: they come back if it turns
    /// out to change nothing.
    set_aside: Vec<Snapshot>,
}

/// Most states kept for undo; the oldest ones are forgotten past it.
pub const MAX_UNDO: usize = 100;

/// State restored by undo: the take, its segmentation into notes and their edits.
#[derive(Clone)]
struct Snapshot {
    /// The take the notes belong to; `None` when there was none. Kept alive by the history, so
    /// that clearing a take can be undone.
    take: Option<Arc<Analysis>>,
    notes: Vec<Note>,
    shifts: Vec<f32>,
    drift: Vec<f32>,
    vibrato: Vec<f32>,
    time: Vec<f32>,
    timbre: Vec<f32>,
    breath: Vec<f32>,
}

impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        let same_take = match (&self.take, &other.take) {
            (Some(a), Some(b)) => a.same_take(b),
            (None, None) => true,
            _ => false,
        };
        same_take
            && self.notes == other.notes
            && self.shifts == other.shifts
            && self.drift == other.drift
            && self.vibrato == other.vibrato
            && self.time == other.time
            && self.timbre == other.timbre
            && self.breath == other.breath
    }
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
            timbre: vec![1.0; notes],
            breath: vec![1.0; notes],
            undo: Vec::new(),
            redo: Vec::new(),
            set_aside: Vec::new(),
        }
    }

    fn snapshot(&self, take: Option<&Arc<Analysis>>) -> Snapshot {
        Snapshot {
            take: take.cloned(),
            notes: take.map_or_else(Vec::new, |take| take.notes.clone()),
            shifts: self.shifts.clone(),
            drift: self.drift.clone(),
            vibrato: self.vibrato.clone(),
            time: self.time.clone(),
            timbre: self.timbre.clone(),
            breath: self.breath.clone(),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The edit of note `index`.
    pub fn note(&self, index: usize) -> NoteEdit {
        NoteEdit {
            shift: self.shifts.get(index).copied().unwrap_or(0.0),
            drift: self.drift.get(index).copied().unwrap_or(1.0),
            vibrato: self.vibrato.get(index).copied().unwrap_or(1.0),
            time: self.time.get(index).copied().unwrap_or(0.0),
            timbre: self.timbre.get(index).copied().unwrap_or(1.0),
            breath: self.breath.get(index).copied().unwrap_or(1.0),
        }
    }

    pub fn any(&self) -> bool {
        (0..self.shifts.len()).any(|index| !self.note(index).is_none())
    }
}

/// What the audio thread plays instead of the input, where notes were moved.
#[derive(Default)]
pub struct Playback {
    /// The take with its notes transposed, channel by channel (one for a mono take, two for a
    /// stereo one); empty if nothing moved. Shared, so that whoever needs a copy of it takes the
    /// lock for an instant only; the audio thread never holds a reference of its own.
    pub wet: Arc<Vec<Vec<f32>>>,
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
        let (Some(left), Some(right)) = (self.wet.first(), self.wet.last()) else {
            return;
        };
        let begin = first.max(0) as usize;
        let end = (first + block) as usize;
        let fade = self.fade.max(1) as f32;
        // A stereo take played on a mono track is mixed down, as the host would do.
        let mixdown = channels.len() == 1 && self.wet.len() > 1;
        let index = self.ranges.partition_point(|&(_, to)| to <= begin);
        for &(from, to) in &self.ranges[index..] {
            if from >= end {
                break;
            }
            let stop = to.min(end).min(left.len()).min(right.len());
            // An empty range must not make the loop panic, on the audio thread.
            for t in from.max(begin).min(stop)..stop {
                let gain = ((t - from).min(to - t) as f32 / fade).min(1.0);
                let slot = (t as i64 - first) as usize;
                for (number, channel) in channels.iter_mut().enumerate() {
                    // Each channel gets its own; a mono take goes to all of them.
                    let wet = if mixdown {
                        (left[t] + right[t]) * 0.5
                    } else if number == 0 {
                        left[t]
                    } else {
                        right[t]
                    };
                    channel[slot] += gain * (wet - channel[slot]);
                }
            }
        }
    }
}

/// Longest sound played when a note is clicked or dragged, in seconds.
const MAX_AUDITION_SECONDS: f32 = 2.0;
/// Fade at both ends of that sound, and from one sound to the next, in seconds.
const AUDITION_FADE_SECONDS: f32 = 0.008;

/// A note played alone while the transport is stopped, so that the user hears what they click or
/// drag.
#[derive(Default)]
pub struct Audition {
    /// The sound, channel by channel, already faded at both ends; empty for silence.
    pub channels: Vec<Vec<f32>>,
    /// The sound this one replaced, which the audio thread fades out from where it was.
    pub previous: Vec<Vec<f32>>,
    /// Changes with every new sound: the audio thread starts it from the first sample.
    pub serial: u64,
    /// Length of the fade from the previous sound, in samples.
    pub fade: usize,
    /// Set when the sound is the take itself, played from a point on: the position of its first
    /// sample in the take, as it is heard.
    pub origin: Option<usize>,
}

/// What the user asks to hear while the transport is stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Listen {
    /// A note alone.
    Note(usize),
    /// The take from this sample on, as it is heard.
    From(usize),
    /// The take from where it is being played, after a change to what is heard.
    Resume,
}

/// Where the audio thread is in the [`Audition`]. It owns no buffer, so nothing is freed on the
/// audio thread.
#[derive(Default)]
pub struct AuditionPlayer {
    serial: u64,
    cursor: usize,
    /// Position in the previous sound, and what is left of its fade-out.
    tail: usize,
    tail_left: usize,
    /// Goes down to zero when the transport starts, so that the sound stops without a click.
    gain: f32,
}

impl AuditionPlayer {
    /// Adds the sound to a block. `playing` is the state of the transport: the sound is only heard
    /// while it is stopped. Returns where the block ends in the take, when the sound is the take
    /// played from a point on and is still running.
    pub fn process(&mut self, audition: &Audition, playing: bool, channels: &mut [&mut [f32]]) -> Option<usize> {
        if audition.serial != self.serial {
            self.serial = audition.serial;
            self.tail = self.cursor;
            self.tail_left = audition.fade;
            self.cursor = 0;
            self.gain = if playing { 0.0 } else { 1.0 };
        }
        let length = audition.channels.first().map_or(0, Vec::len);
        let previous = audition.previous.first().map_or(0, Vec::len);
        if playing && self.gain <= 0.0 {
            // Cut off by the transport: nothing more to play from this sound.
            self.cursor = length;
            self.tail_left = 0;
        }
        if self.cursor >= length && (self.tail_left == 0 || self.tail >= previous) {
            return None;
        }
        let fade = audition.fade.max(1) as f32;
        let step = 1.0 / fade;
        let block = channels.first().map_or(0, |channel| channel.len());
        let outputs = channels.len();
        let pick = |sound: &[Vec<f32>], at: usize, number: usize| -> f32 {
            let (Some(left), Some(right)) = (sound.first(), sound.last()) else {
                return 0.0;
            };
            let (left, right) = (
                left.get(at).copied().unwrap_or(0.0),
                right.get(at).copied().unwrap_or(0.0),
            );
            // A stereo note on a mono track is mixed down; a mono note goes to every channel.
            if outputs == 1 {
                (left + right) * 0.5
            } else if number == 0 {
                left
            } else {
                right
            }
        };
        for slot in 0..block {
            self.gain = if playing {
                (self.gain - step).max(0.0)
            } else {
                (self.gain + step).min(1.0)
            };
            let tail_gain = if self.tail_left > 0 && self.tail < previous {
                self.tail_left as f32 / fade
            } else {
                0.0
            };
            for (number, channel) in channels.iter_mut().enumerate() {
                let mut sample = 0.0;
                if self.cursor < length {
                    sample += pick(&audition.channels, self.cursor, number);
                }
                if tail_gain > 0.0 {
                    sample += tail_gain * pick(&audition.previous, self.tail, number);
                }
                channel[slot] += self.gain * sample;
            }
            if self.cursor < length {
                self.cursor += 1;
            }
            if self.tail_left > 0 {
                self.tail_left -= 1;
                self.tail += 1;
            }
        }
        audition
            .origin
            .filter(|_| self.cursor < length && !playing)
            .map(|origin| origin + self.cursor)
    }
}

/// What the interface has to say about the last capture, when it did not simply give a take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Notice {
    None = 0,
    /// Shorter than [`MIN_TAKE_SECONDS`]: ignored, the take that was there stays.
    TooShort = 1,
    /// Cut by a jump of the transport before it was long enough to be a take: ignored as well.
    JumpTooShort = 2,
    /// Ended by a jump of the transport, and analysed as far as it went.
    Jump = 3,
}

impl Notice {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::TooShort,
            2 => Self::JumpTooShort,
            3 => Self::Jump,
            _ => Self::None,
        }
    }
}

/// The groups of notes rendered last, kept so that only what changed is computed again.
#[derive(Default)]
struct Rendered {
    /// The analysis the groups were rendered for: their note indices mean nothing for another.
    take: Option<Arc<Analysis>>,
    groups: Vec<(shift::Group, Vec<NoteEdit>, Segment)>,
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
    /// Last groups of notes rendered, with the edits that produced them. Only locked for an
    /// instant, never while a group is being computed.
    shifted: Mutex<Rendered>,
    /// Held for the whole of a rendering, so that two of them do not run at once and publish in
    /// the wrong order. Only threads that render take it: the interface never waits on it.
    rendering: Mutex<()>,
    /// Number of the last rendering asked for by the interface, and of the last one whose result
    /// is out: while they differ, a rendering is pending.
    render_wanted: AtomicU64,
    render_done: AtomicU64,
    /// The note the user wants to hear, until the background task has prepared it.
    audition_wanted: Mutex<Option<Listen>>,
    /// Where the take is being played from the plugin itself, in samples of the take as it is
    /// heard; negative when it is not. Written by the audio thread.
    pub listen_pos: AtomicI64,
    /// The audio thread only accesses it through `try_lock`.
    pub audition: Mutex<Audition>,
    /// Set by the audio thread when the capture that just ended was cut by a jump of the
    /// transport; read by the analysis of that capture.
    pub jumped: AtomicBool,
    /// What there is to say about the last capture, as a [`Notice`]; see
    /// [`notice`](Self::notice).
    notice: AtomicU8,
    /// Sample rate the host runs at, as `f32` bits; zero until the host has said.
    host_rate: AtomicU32,
    /// Number of the last restore asked for, and the lock that makes restores run one at a time:
    /// only the last state the host handed over is worth restoring.
    restores: AtomicU64,
    restoring: Mutex<()>,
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
            shifted: Mutex::new(Rendered::default()),
            rendering: Mutex::new(()),
            render_wanted: AtomicU64::new(0),
            render_done: AtomicU64::new(0),
            audition_wanted: Mutex::new(None),
            listen_pos: AtomicI64::new(-1),
            audition: Mutex::new(Audition::default()),
            jumped: AtomicBool::new(false),
            notice: AtomicU8::new(Notice::None as u8),
            host_rate: AtomicU32::new(0f32.to_bits()),
            restores: AtomicU64::new(0),
            restoring: Mutex::new(()),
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

    /// What there is to say about the last capture.
    pub fn notice(&self) -> Notice {
        Notice::from_u8(self.notice.load(Ordering::Relaxed))
    }

    /// Replaces what there is to say about the last capture. Wait-free: the audio thread takes
    /// the notice down when a new capture starts.
    pub fn set_notice(&self, notice: Notice) {
        self.notice.store(notice as u8, Ordering::Relaxed);
    }

    /// Analyses the current take and publishes the result. Call it off the audio thread.
    pub fn analyze_capture(&self) {
        let capture = self.capture.lock().clone();
        let channels = capture.snapshot();
        let jumped = self.jumped.swap(false, Ordering::AcqRel);
        // Too short to hold a note: a capture started and stopped by mistake, or cut by a jump of
        // the transport as soon as it started. The take that was there, if any, stays as it is,
        // and the interface says why nothing came of the capture.
        if channels[0].len() as f32 <= MIN_TAKE_SECONDS * capture.sample_rate {
            self.set_notice(if jumped { Notice::JumpTooShort } else { Notice::TooShort });
            self.analyzing.store(false, Ordering::Release);
            return;
        }
        self.set_notice(if jumped { Notice::Jump } else { Notice::None });
        let result = Arc::new(crate::analysis::analyze_channels(
            channels,
            capture.sample_rate,
            capture.start_pos(),
        ));
        self.reset_edits(result.notes.len());
        self.set_take(Some(result));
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
            timbre,
            breath,
            ..
        } = self.edits.lock().snapshot(None);
        SavedTake {
            version: persist::VERSION,
            hop: analysis.hop,
            pitch: persist::encode_bits(&analysis.pitch),
            rms: persist::encode_bits(&analysis.rms),
            gate: analysis.gate,
            note_pitches: analysis.notes.iter().map(|note| note.pitch).collect(),
            note_levels: analysis.notes.iter().map(|note| note.level).collect(),
            sample_rate: analysis.sample_rate,
            start_pos: analysis.start_pos,
            pcm: String::new(),
            channels: analysis.channels().into_iter().map(persist::encode).collect(),
            notes: analysis.notes.iter().map(|note| (note.start, note.end)).collect(),
            shifts,
            drift,
            vibrato,
            time,
            timbre,
            breath,
        }
    }

    /// Announces a restore: the interface shows that a take is on its way. Returns the number to
    /// hand to [`restore_if_latest`](Self::restore_if_latest).
    pub fn begin_restore(&self) -> u64 {
        self.analyzing.store(true, Ordering::Release);
        self.restores.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Restores a saved take unless a later state was handed over meanwhile. Restores run one at a
    /// time, in the order they get here; whichever order that is, the last one asked for is the
    /// one that stays. Call it off the audio thread.
    pub fn restore_if_latest(&self, saved: &SavedTake, number: u64) {
        let _one_at_a_time = self.restoring.lock();
        if self.restores.load(Ordering::SeqCst) != number {
            return;
        }
        self.restore_take(saved);
        if self.restores.load(Ordering::SeqCst) == number {
            self.analyzing.store(false, Ordering::Release);
        }
    }

    /// Restores a saved take: analysis, corrections and playback. Call it off the audio thread.
    pub fn restore(&self, saved: &SavedTake) {
        self.restore_take(saved);
        self.analyzing.store(false, Ordering::Release);
    }

    fn restore_take(&self, saved: &SavedTake) {
        let channels = saved.audio().unwrap_or_default();
        let valid = channels.first().is_some_and(|channel| !channel.is_empty())
            // A rate that is not a number fails the comparison as well.
            && (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&saved.sample_rate)
            && saved.start_pos.unsigned_abs() <= MAX_START_POS as u64
            // A take recorded at another rate than the host's is not worth analysing.
            && self.host_rate().is_none_or(|rate| rate == saved.sample_rate);
        let result = valid.then(|| {
            // A state that holds what the analysis had read gives the take back as it was: the
            // notes, and with them the corrections, do not depend on how the pitch is detected
            // today.
            if let Some(reading) = saved.reading(channels[0].len()) {
                return Arc::new(crate::analysis::from_reading(
                    channels,
                    saved.sample_rate,
                    saved.start_pos,
                    reading,
                ));
            }
            let analysis = crate::analysis::analyze_channels(channels, saved.sample_rate, saved.start_pos);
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
        self.set_take(result);
        // The corrections only hold if the analysis found the same notes.
        if notes > 0 && saved.shifts.len() == notes {
            let mut edits = self.edits.lock();
            for (shift, &saved_shift) in edits.shifts.iter_mut().zip(&saved.shifts) {
                if saved_shift.is_finite() {
                    *shift = saved_shift.clamp(-MAX_TOTAL_SHIFT, MAX_TOTAL_SHIFT);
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
            let tones = |saved: &[f32]| -> Option<Vec<f32>> {
                (saved.len() == notes && saved.iter().all(|amount| amount.is_finite()))
                    .then(|| saved.iter().map(|amount| amount.clamp(0.0, MAX_TONE)).collect())
            };
            if let Some(timbre) = tones(&saved.timbre) {
                edits.timbre = timbre;
            }
            if let Some(breath) = tones(&saved.breath) {
                edits.breath = breath;
            }
        }
        self.render();
        // The host may have chosen its rate while the take was being analysed, after its own
        // check found no take to drop: the take is checked again now that it is published.
        if let Some(rate) = self.host_rate() {
            self.drop_take_unless_at(rate);
        }
    }

    /// The sample rate the host runs at, once it has said.
    fn host_rate(&self) -> Option<f32> {
        let rate = f32::from_bits(self.host_rate.load(Ordering::SeqCst));
        (rate > 0.0).then_some(rate)
    }

    /// Remembers the sample rate the host runs at, and drops a take recorded at another one. A
    /// take that is still being restored is checked against it when it arrives.
    pub fn set_host_rate(&self, sample_rate: f32) {
        self.host_rate.store(sample_rate.to_bits(), Ordering::SeqCst);
        self.drop_take_unless_at(sample_rate);
    }

    /// Drops the analysed take if it is not at this sample rate: its positions would no longer
    /// match the transport's.
    pub fn drop_take_unless_at(&self, sample_rate: f32) {
        let other = self
            .analysis
            .lock()
            .as_ref()
            .is_some_and(|take| take.sample_rate != sample_rate);
        if other {
            self.set_take(None);
            self.reset_edits(0);
        }
    }

    /// Replaces the take, and empties what is played back in the same breath: both are changed
    /// under the lock of the analysis, which a rendering holds as well while it checks that its
    /// take is still the current one and publishes (see [`render_current`](Self::render_current)).
    /// A rendering of the take that leaves can therefore not land after this. The lock the audio
    /// thread tries to take is only held for a swap, and the old buffer is freed outside both.
    fn set_take(&self, take: Option<Arc<Analysis>>) {
        let mut emptied = Playback::default();
        {
            let mut analysis = self.analysis.lock();
            *analysis = take;
            std::mem::swap(&mut *self.playback.lock(), &mut emptied);
        }
        drop(emptied);
    }

    /// Starts again from a take with no note moved.
    fn reset_edits(&self, notes: usize) {
        *self.edits.lock() = Edits::untouched(notes);
        self.forget_rendered();
        // The old buffer is freed here, outside the lock the audio thread tries to take.
        let previous = std::mem::take(&mut *self.playback.lock());
        drop(previous);
        self.stop_audition();
    }

    /// The take, its notes and their edits as they are now.
    fn current(&self) -> Snapshot {
        let take = self.analysis.lock().clone();
        self.edits.lock().snapshot(take.as_ref())
    }

    /// Remembers the state of the notes before a change, so that it can be undone. What could be
    /// redone is set aside: it is lost if the change is real, and comes back with
    /// [`discard_unchanged_undo`](Self::discard_unchanged_undo) if it is not.
    pub fn push_undo(&self) {
        let snapshot = self.current();
        let mut edits = self.edits.lock();
        if edits.undo.last() != Some(&snapshot) {
            edits.undo.push(snapshot);
            if edits.undo.len() > MAX_UNDO {
                edits.undo.remove(0);
            }
            edits.set_aside = std::mem::take(&mut edits.redo);
        } else {
            edits.set_aside.clear();
        }
    }

    /// Forgets the last remembered state if nothing changed since.
    pub fn discard_unchanged_undo(&self) {
        let snapshot = self.current();
        let mut edits = self.edits.lock();
        let set_aside = std::mem::take(&mut edits.set_aside);
        if edits.undo.last() == Some(&snapshot) {
            edits.undo.pop();
            if !set_aside.is_empty() {
                edits.redo = set_aside;
            }
        }
    }

    /// Goes back to the state before the last change. Returns `false`, and leaves the history as
    /// it is, if there is none or if it cannot be put back (see [`can_apply`](Self::can_apply)).
    pub fn undo(&self) -> bool {
        let current = self.current();
        let previous = {
            let mut edits = self.edits.lock();
            if !edits.undo.last().is_some_and(|previous| self.can_apply(previous)) {
                return false;
            }
            let Some(previous) = edits.undo.pop() else {
                return false;
            };
            edits.redo.push(current);
            edits.set_aside.clear();
            previous
        };
        self.apply(previous)
    }

    /// Does again the change that was last undone. Returns `false`, and leaves the history as it
    /// is, if there is none or if it cannot be put back.
    pub fn redo(&self) -> bool {
        let current = self.current();
        let next = {
            let mut edits = self.edits.lock();
            if !edits.redo.last().is_some_and(|next| self.can_apply(next)) {
                return false;
            }
            let Some(next) = edits.redo.pop() else {
                return false;
            };
            edits.undo.push(current);
            edits.set_aside.clear();
            next
        };
        self.apply(next)
    }

    /// True if the state can be put back: a take recorded at another sample rate than the host
    /// runs at now cannot, since its positions would not match the transport's. The state stays
    /// in the history, and can be put back once the host is at the rate of the take again.
    fn can_apply(&self, state: &Snapshot) -> bool {
        match (&state.take, self.host_rate()) {
            (Some(take), Some(rate)) => take.sample_rate == rate,
            _ => true,
        }
    }

    /// Puts back a take, its segmentation into notes and the edits that go with them, without
    /// touching the undo history. Returns `false`, and changes nothing, for a take recorded at
    /// another sample rate than the host runs at now.
    fn apply(&self, state: Snapshot) -> bool {
        if !self.can_apply(&state) {
            return false;
        }
        let Snapshot {
            take,
            notes,
            shifts,
            drift,
            vibrato,
            time,
            timbre,
            breath,
        } = state;
        let current = self.analysis.lock().clone();
        let same_take = match (&take, &current) {
            (Some(take), Some(current)) => current.same_take(take),
            (None, None) => true,
            _ => false,
        };
        let same_notes = same_take && current.as_ref().is_none_or(|current| current.notes == notes);
        if !same_notes {
            let next = take.map(|take| {
                if take.notes == notes {
                    take
                } else {
                    Arc::new(take.with_notes(notes))
                }
            });
            if same_take {
                // The same take cut into other notes: what is played back stays until the next
                // rendering replaces it.
                *self.analysis.lock() = next;
            } else {
                // What was rendered belongs to another take.
                self.set_take(next);
                self.stop_audition();
            }
            // The note indices changed: the groups already rendered no longer apply.
            self.forget_rendered();
        }
        let mut edits = self.edits.lock();
        edits.shifts = shifts;
        edits.drift = drift;
        edits.vibrato = vibrato;
        edits.time = time;
        edits.timbre = timbre;
        edits.breath = breath;
        true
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
        let state = {
            let edits = self.edits.lock();
            Snapshot {
                take: Some(analysis.clone()),
                notes,
                shifts: duplicate(&edits.shifts),
                drift: duplicate(&edits.drift),
                vibrato: duplicate(&edits.vibrato),
                time: duplicate(&edits.time),
                timbre: duplicate(&edits.timbre),
                breath: duplicate(&edits.breath),
            }
        };
        self.apply(state);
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
        let mut notes = analysis.notes.clone();
        notes.splice(note..note + 2, [merged.clone()]);
        let state = {
            let edits = self.edits.lock();
            let kept = edits.note(keep);
            let target = analysis.notes[keep].pitch + kept.shift;
            let shift = (target - merged.pitch).clamp(-MAX_TOTAL_SHIFT, MAX_TOTAL_SHIFT);
            let replace = |values: &[f32], value: f32| -> Vec<f32> {
                let mut values = values.to_vec();
                if note + 1 < values.len() {
                    values.splice(note..note + 2, [value]);
                }
                values
            };
            // The resulting note starts where the first one started.
            let starts = edits.note(note).time;
            Snapshot {
                take: Some(analysis.clone()),
                notes,
                shifts: replace(&edits.shifts, shift),
                drift: replace(&edits.drift, kept.drift),
                vibrato: replace(&edits.vibrato, kept.vibrato),
                time: replace(&edits.time, starts),
                timbre: replace(&edits.timbre, kept.timbre),
                breath: replace(&edits.breath, kept.breath),
            }
        };
        self.apply(state);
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
            *shift = semitones.clamp(-MAX_TOTAL_SHIFT, MAX_TOTAL_SHIFT);
        }
    }

    /// Whether the whole take can be moved by this many semitones: every note must stay within
    /// reach, since they all move together or not at all.
    pub fn can_transpose(&self, semitones: f32) -> bool {
        let edits = self.edits.lock();
        !edits.shifts.is_empty()
            && edits
                .shifts
                .iter()
                .all(|shift| (shift + semitones).abs() <= MAX_TOTAL_SHIFT + 1.0e-4)
    }

    /// Moves every note of the take by the same number of semitones, on top of the corrections
    /// each one already has. Returns `false`, and changes nothing, if a note would go out of
    /// reach.
    pub fn transpose_all(&self, semitones: f32) -> bool {
        if !semitones.is_finite() || !self.can_transpose(semitones) {
            return false;
        }
        for shift in &mut self.edits.lock().shifts {
            *shift += semitones;
        }
        true
    }

    /// Sets the share of drift and vibrato kept for a note (between 0 and 1).
    pub fn set_shape(&self, note: usize, drift: f32, vibrato: f32) {
        let mut edits = self.edits.lock();
        if note < edits.drift.len() && note < edits.vibrato.len() {
            edits.drift[note] = drift.clamp(0.0, 1.0);
            edits.vibrato[note] = vibrato.clamp(0.0, 1.0);
        }
    }

    /// Sets how a note taken far down sounds: how far its resonances follow its pitch, and how
    /// loud its breath is laid (1 = as tuned by ear, between 0 and [`MAX_TONE`]).
    pub fn set_tone(&self, note: usize, timbre: f32, breath: f32) {
        let mut edits = self.edits.lock();
        if note < edits.timbre.len() && note < edits.breath.len() {
            edits.timbre[note] = timbre.clamp(0.0, MAX_TONE);
            edits.breath[note] = breath.clamp(0.0, MAX_TONE);
        }
    }

    /// Snaps each note to the note of the scale nearest to its current position.
    pub fn snap_all(&self, analysis: &Analysis, scale: Scale, strength: f32) {
        let mut edits = self.edits.lock();
        for (shift, note) in edits.shifts.iter_mut().zip(&analysis.notes) {
            // `strength` of the way from where the note is now to the note of the scale.
            let heard = note.pitch + *shift;
            let target = heard + (scale.snap(heard) - heard) * strength;
            *shift = (target - note.pitch).clamp(-MAX_TOTAL_SHIFT, MAX_TOTAL_SHIFT);
        }
    }

    /// Puts the start of every note on the nearest line of the grid, `strength` of the way (1 for
    /// all the way). See [`quantize_offsets`].
    pub fn quantize_all(&self, analysis: &Analysis, grid: Tempo, step: f64, strength: f32) {
        let mut edits = self.edits.lock();
        let offsets = quantize_offsets(analysis, &edits.time, grid, step, strength);
        edits.time = offsets;
    }

    /// Frees the groups rendered so far. The lock is only held for the swap: a rendering in
    /// progress does not make the caller wait.
    fn forget_rendered(&self) {
        let previous = std::mem::take(&mut *self.shifted.lock());
        drop(previous);
    }

    /// Notes that the interface asked for a rendering: until its result is out,
    /// [`is_rendering`](Self::is_rendering) is true.
    pub fn request_render(&self) {
        self.render_wanted.fetch_add(1, Ordering::SeqCst);
    }

    /// True while a rendering asked for by the interface has not published its result.
    pub fn is_rendering(&self) -> bool {
        self.render_done.load(Ordering::SeqCst) < self.render_wanted.load(Ordering::SeqCst)
    }

    /// Recomputes what the audio thread plays from the current edits. Call it off the audio thread
    /// and off the interface thread: it may take a while, and renderings run one at a time.
    pub fn render(&self) {
        let _one_at_a_time = self.rendering.lock();
        // What is rendered below is at least as recent as this request.
        let request = self.render_wanted.load(Ordering::SeqCst);
        self.render_current();
        self.render_done.fetch_max(request, Ordering::SeqCst);
    }

    fn render_current(&self) {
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

        // Only the groups of notes whose edits changed are rendered again. The groups rendered
        // last are taken out of the shared state: nothing is locked while the new ones are
        // computed.
        let plan = shift::plan(&analysis, &wanted);
        let mut previous = {
            let mut rendered = self.shifted.lock();
            let same = rendered.take.as_ref().is_some_and(|take| Arc::ptr_eq(take, &analysis));
            if same {
                std::mem::take(&mut rendered.groups)
            } else {
                Vec::new()
            }
        };
        let mut groups = Vec::with_capacity(plan.groups.len());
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
            groups.push(entry);
        }
        let segments: Vec<&Segment> = groups.iter().map(|(_, _, segment)| segment).collect();
        let (wet, ranges) = shift::mix(&analysis, &segments);
        let mut next = Playback {
            wet: Arc::new(wet),
            ranges,
            fade: shift::fade_len(analysis.sample_rate),
            start_pos: analysis.start_pos,
        };

        // A new take may have arrived meanwhile: its rendering starts from scratch. The check and
        // the publication are one step under the lock of the analysis, as the replacement of the
        // take and the emptying of the playback are in [`set_take`](Self::set_take): a take that
        // left cannot get its rendering published after its playback was emptied. Nothing is
        // computed or freed under these locks, and the audio thread only tries the second one.
        let published = {
            let current = self.analysis.lock();
            let still_current = current.as_ref().is_some_and(|current| Arc::ptr_eq(current, &analysis));
            if still_current {
                std::mem::swap(&mut *self.playback.lock(), &mut next);
            }
            still_current
        };
        if published {
            let mut kept = Rendered {
                take: Some(analysis),
                groups,
            };
            std::mem::swap(&mut *self.shifted.lock(), &mut kept);
        }
    }

    /// Asks for note `note` to be played alone, as it is heard with the current edits. The sound is
    /// prepared by [`audition`](Self::audition), off the audio thread.
    pub fn request_audition(&self, note: usize) {
        *self.audition_wanted.lock() = Some(Listen::Note(note));
    }

    /// Asks for the take to be played from sample `from` on, as it is heard with the current
    /// edits (or as it was recorded, if the original is being listened to), while the transport
    /// is stopped. Prepared by [`audition`](Self::audition) too.
    pub fn request_listen(&self, from: usize) {
        *self.audition_wanted.lock() = Some(Listen::From(from));
    }

    /// Asks for the take being played to go on from where it is with what is heard now: after an
    /// edit, or when the original is switched on or off. Does nothing if it is not being played.
    pub fn request_resume(&self) {
        let mut wanted = self.audition_wanted.lock();
        // A place asked for meanwhile wins: it is where the user wants to be.
        if !matches!(*wanted, Some(Listen::From(_))) {
            *wanted = Some(Listen::Resume);
        }
    }

    /// Stops whatever is being played from the plugin itself.
    pub fn stop_audition(&self) {
        *self.audition_wanted.lock() = None;
        self.publish_audition(Vec::new(), 1, None);
    }

    /// Prepares the last note asked for with [`request_audition`](Self::request_audition) and hands
    /// it to the audio thread. Requests that piled up meanwhile are dropped: only the last one is
    /// worth hearing. Call it off the audio thread.
    pub fn audition(&self) {
        let Some(wanted) = self.audition_wanted.lock().take() else {
            return;
        };
        // The sound is cut out of what the transport would play, so it sounds exactly the same.
        self.render();
        let Some(analysis) = self.analysis.lock().clone() else {
            return;
        };
        let (from, to, origin) = match wanted {
            Listen::Note(index) => {
                let Some(note) = analysis.notes.get(index) else {
                    return;
                };
                let edits: Vec<NoteEdit> = {
                    let edits = self.edits.lock();
                    (0..analysis.notes.len()).map(|index| edits.note(index)).collect()
                };
                let map = shift::TimeMap::new(&analysis, &edits);
                let (start, end) = shift::note_span(&analysis, note);
                let from = map.forward(start as f64).round().max(0.0) as usize;
                let to = map.forward(end as f64).round().max(0.0) as usize;
                let longest = (MAX_AUDITION_SECONDS * analysis.sample_rate) as usize;
                (from, to.min(from + longest), None)
            }
            Listen::From(from) => (from, analysis.n_samples, Some(from.min(analysis.n_samples))),
            Listen::Resume => {
                // Read as late as possible: the rendering above may have taken a while, and the
                // take went on playing meanwhile.
                let Ok(from) = usize::try_from(self.listen_pos.load(Ordering::Relaxed)) else {
                    return;
                };
                (from, analysis.n_samples, Some(from.min(analysis.n_samples)))
            }
        };
        let fade = ((AUDITION_FADE_SECONDS * analysis.sample_rate) as usize).max(1);
        let cut = |channel: &[f32]| -> Vec<f32> {
            let to = to.min(channel.len());
            let mut sound = channel[from.min(to)..to].to_vec();
            let length = sound.len();
            for (at, sample) in sound.iter_mut().enumerate() {
                *sample *= (at.min(length - 1 - at) as f32 / fade as f32).min(1.0);
            }
            sound
        };
        // The take played from a point on follows the "Original" switch, as the transport does.
        let original = origin.is_some() && self.listen_original.load(Ordering::Relaxed);
        // The lock the audio thread tries to take is only held to get hold of the rendering, not
        // while the sound is copied out of it.
        let wet = {
            let playback = self.playback.lock();
            (!playback.wet.is_empty() && !original).then(|| playback.wet.clone())
        };
        let channels: Vec<Vec<f32>> = match &wet {
            Some(wet) => wet.iter().map(|channel| cut(channel)).collect(),
            None => analysis.channels().into_iter().map(cut).collect(),
        };
        self.publish_audition(channels, fade, origin);
    }

    fn publish_audition(&self, channels: Vec<Vec<f32>>, fade: usize, origin: Option<usize>) {
        let dropped = {
            let mut audition = self.audition.lock();
            let replaced = std::mem::replace(&mut audition.channels, channels);
            audition.fade = fade.max(audition.fade);
            audition.origin = origin;
            audition.serial = audition.serial.wrapping_add(1);
            std::mem::replace(&mut audition.previous, replaced)
        };
        // Freed here, outside the lock the audio thread tries to take.
        drop(dropped);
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

    /// Discards the take and its analysis. The take stays in the undo history: undoing brings it
    /// back with its corrections.
    pub fn clear(&self) {
        if self.capturing.load(Ordering::Acquire) {
            return;
        }
        let state = self.current();
        if state.take.is_some() {
            self.push_undo();
        }
        self.capture.lock().restart(0);
        self.apply(Snapshot {
            take: None,
            notes: Vec::new(),
            shifts: Vec::new(),
            drift: Vec::new(),
            vibrato: Vec::new(),
            time: Vec::new(),
            timbre: Vec::new(),
            breath: Vec::new(),
        });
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
    let mut previous: Option<(usize, f32)> = None;
    for (index, (time, note)) in offsets.iter_mut().zip(&analysis.notes).enumerate() {
        let start = analysis.frame_time(note.start);
        let before = previous.filter(|_| index > 0 && shift::tied(analysis, index - 1));
        let mut offset = (grid.nearest(start as f64, step) as f32 - start) * strength;
        if offset.abs() <= MAX_TIME_SHIFT {
            if let Some((previous_start, previous_offset)) = before {
                // The consonants keep their length: only the rest of the interval can give.
                let supple = (previous_start..note.start)
                    .filter(|&frame| !analysis.is_noise(frame))
                    .count();
                let slack = QUANTIZE_STRETCH * analysis.frame_time(supple);
                offset = offset.clamp(previous_offset - slack, previous_offset + slack);
            }
            if offset.abs() < PINNED {
                offset = if before.is_some() { PINNED } else { 0.0 };
            }
            *time = offset;
        }
        previous = Some((note.start, *time));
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
        assert_eq!(shared.edits.lock().shifts[0], MAX_TOTAL_SHIFT);
    }

    /// Clearing a take can be undone: the take comes back with its notes, its corrections and its
    /// playback. Redo clears it again.
    #[test]
    fn a_cleared_take_comes_back_with_undo() {
        let shared = Shared::new();
        shared.load_demo();
        let take = shared.analysis.lock().clone().unwrap();
        assert!(shared.split_note(2, (take.notes[2].start + take.notes[2].end) / 2));
        shared.set_shift(1, 2.0);
        shared.set_time(4, 0.05);
        shared.render();
        let notes = shared.analysis.lock().as_ref().unwrap().notes.clone();
        let shifts = shared.edits.lock().shifts.clone();
        let ranges = shared.playback.lock().ranges.clone();
        assert!(!ranges.is_empty());

        shared.clear();
        assert!(shared.analysis.lock().is_none());
        assert!(shared.playback.lock().ranges.is_empty());
        assert!(shared.edits.lock().shifts.is_empty());
        assert_eq!(shared.save(), SavedTake::default());
        assert!(shared.edits.lock().can_undo() && !shared.edits.lock().can_redo());

        assert!(shared.undo());
        shared.render();
        let restored = shared.analysis.lock().clone().expect("undo brings the take back");
        assert!(restored.same_take(&take));
        assert_eq!(restored.notes, notes);
        assert_eq!(shared.edits.lock().shifts, shifts);
        assert_eq!(shared.edits.lock().time[4], 0.05);
        assert_eq!(shared.playback.lock().ranges, ranges);

        assert!(shared.redo());
        shared.render();
        assert!(shared.analysis.lock().is_none());
        assert!(shared.playback.lock().ranges.is_empty());
        assert!(shared.undo());
        assert!(shared.analysis.lock().is_some());

        // Clearing when there is nothing to clear leaves nothing to undo.
        let empty = Shared::new();
        empty.clear();
        assert!(!empty.edits.lock().can_undo());
        // A take recorded at another rate than the host runs at now does not come back.
        shared.clear();
        shared.set_host_rate(take.sample_rate * 2.0);
        assert!(!shared.undo());
        assert!(shared.analysis.lock().is_none());
    }

    /// Undone changes can be done again, until a new change is made; a gesture that changes
    /// nothing leaves both histories alone.
    #[test]
    fn undone_changes_can_be_redone() {
        let shared = Shared::new();
        shared.load_demo();
        for (note, shift) in [(0, 1.0), (1, 2.0), (2, 3.0)] {
            shared.push_undo();
            shared.set_shift(note, shift);
            shared.discard_unchanged_undo();
        }
        assert!(shared.undo() && shared.undo());
        assert_eq!(shared.edits.lock().shifts[..3], [1.0, 0.0, 0.0]);
        assert!(shared.redo());
        assert_eq!(shared.edits.lock().shifts[..3], [1.0, 2.0, 0.0]);

        // A gesture that ends where it started: nothing to undo, and redo is still there.
        shared.push_undo();
        shared.set_shift(5, 1.0);
        shared.set_shift(5, 0.0);
        shared.discard_unchanged_undo();
        assert!(shared.edits.lock().can_redo());
        assert!(shared.redo());
        assert_eq!(shared.edits.lock().shifts[..3], [1.0, 2.0, 3.0]);
        assert!(!shared.redo());

        // A new change after an undo: what was undone cannot be done again.
        assert!(shared.undo());
        shared.push_undo();
        shared.set_shift(4, -1.0);
        shared.discard_unchanged_undo();
        assert!(!shared.edits.lock().can_redo() && !shared.redo());
        assert_eq!(shared.edits.lock().shifts[..5], [1.0, 2.0, 0.0, 0.0, -1.0]);

        // Splitting is undone and redone like the rest.
        let before = shared.analysis.lock().as_ref().unwrap().notes.clone();
        shared.push_undo();
        assert!(shared.split_note(2, (before[2].start + before[2].end) / 2));
        let split = shared.analysis.lock().as_ref().unwrap().notes.clone();
        assert!(shared.undo());
        assert_eq!(shared.analysis.lock().as_ref().unwrap().notes, before);
        assert!(shared.redo());
        assert_eq!(shared.analysis.lock().as_ref().unwrap().notes, split);
    }

    /// The history is bounded: the oldest states are forgotten.
    #[test]
    fn the_undo_history_is_bounded() {
        let shared = Shared::new();
        shared.load_demo();
        for step in 1..=MAX_UNDO + 20 {
            shared.push_undo();
            shared.set_shift(0, step as f32 * 0.01);
        }
        let mut undone = 0;
        while shared.undo() {
            undone += 1;
        }
        assert_eq!(undone, MAX_UNDO);
        assert!((shared.edits.lock().shifts[0] - 0.2).abs() < 1.0e-6);
    }

    /// A capture too short to hold a note, started by mistake, leaves the take that was there
    /// and its corrections alone.
    #[test]
    fn a_capture_too_short_to_be_a_take_leaves_the_take_alone() {
        let shared = Shared::new();
        shared.load_demo();
        shared.push_undo();
        shared.set_shift(1, 2.0);
        shared.render();
        let take = shared.analysis.lock().clone().unwrap();
        let ranges = shared.playback.lock().ranges.clone();

        let buffer = Arc::new(CaptureBuffer::new(48_000.0, 2.0));
        buffer.restart(5_000);
        (0..2_000).for_each(|i| assert!(buffer.push((i as f32 * 0.05).sin())));
        *shared.capture.lock() = buffer;
        shared.analyzing.store(true, Ordering::Release);
        shared.analyze_capture();
        assert!(!shared.analyzing.load(Ordering::Acquire));
        let kept = shared.analysis.lock().clone().expect("the take is still there");
        assert!(Arc::ptr_eq(&kept, &take));
        assert_eq!(shared.edits.lock().shifts[1], 2.0);
        assert!(shared.edits.lock().can_undo());
        assert_eq!(shared.playback.lock().ranges, ranges);
    }

    /// While a rendering is in progress, nothing the interface does waits for it: undoing,
    /// splitting, clearing and saving all return at once. The interface is told that a rendering
    /// is pending until its result is out.
    #[test]
    fn the_interface_never_waits_for_a_rendering() {
        let shared = Arc::new(Shared::new());
        shared.load_demo();
        let take = shared.analysis.lock().clone().unwrap();
        shared.push_undo();
        shared.set_shift(1, 2.0);
        assert!(!shared.is_rendering());
        shared.request_render();
        assert!(shared.is_rendering());
        shared.render();
        assert!(!shared.is_rendering());

        // A rendering that does not end: the lock renderings hold from start to finish is taken.
        let busy = shared.rendering.lock();
        shared.request_render();
        let (done, finished) = std::sync::mpsc::channel();
        let interface = {
            let shared = shared.clone();
            std::thread::spawn(move || {
                shared.push_undo();
                assert!(shared.split_note(2, (take.notes[2].start + take.notes[2].end) / 2));
                assert!(shared.undo());
                assert!(shared.redo());
                let _ = shared.save();
                shared.request_audition(0);
                shared.stop_audition();
                shared.clear();
                assert!(shared.undo());
                shared.set_host_rate(take.sample_rate);
                done.send(()).unwrap();
            })
        };
        finished
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("the interface waited for the rendering");
        interface.join().unwrap();
        assert!(shared.is_rendering());
        drop(busy);
        shared.render();
        assert!(!shared.is_rendering());
        // What is played is what a rendering from scratch gives.
        let scratch = Shared::new();
        *scratch.analysis.lock() = shared.analysis.lock().clone();
        *scratch.edits.lock() = Edits {
            undo: Vec::new(),
            redo: Vec::new(),
            set_aside: Vec::new(),
            ..std::mem::take(&mut *shared.edits.lock())
        };
        scratch.render();
        assert!(!scratch.playback.lock().ranges.is_empty());
        assert_eq!(scratch.playback.lock().ranges, shared.playback.lock().ranges);
        assert_eq!(scratch.playback.lock().wet, shared.playback.lock().wet);
    }

    /// The audio thread, block by block: `blocks` gives where each one starts, or `None` while
    /// the host is stopped. Returns how many takes ended.
    fn record(recorder: &mut Recorder, capture: &CaptureBuffer, armed: bool, blocks: &[Option<i64>]) -> usize {
        let block = [0.25f32; 256];
        blocks
            .iter()
            .filter(|&&position| recorder.block(capture, armed, position, &block, &block))
            .count()
    }

    /// A take starts with playback once armed, follows it block after block and ends with it.
    #[test]
    fn a_take_follows_linear_playback() {
        let capture = CaptureBuffer::new(48_000.0, 1.0);
        let mut recorder = Recorder::default();
        // Not armed, or stopped: nothing is captured.
        assert_eq!(record(&mut recorder, &capture, false, &[Some(0), Some(256)]), 0);
        assert_eq!(record(&mut recorder, &capture, true, &[None, None]), 0);
        assert!(!recorder.is_active() && capture.is_empty());

        // Positions a sample off, as a host that rounds them gives, are still linear playback.
        let blocks = [Some(9_000), Some(9_256), Some(9_513), Some(9_768)];
        assert_eq!(record(&mut recorder, &capture, true, &blocks), 0);
        assert!(recorder.is_active());
        assert_eq!((capture.start_pos(), capture.len()), (9_000, 4 * 256));
        // So are positions a whole block off: a host that gives the same position to two pieces
        // of one of its blocks, or that catches up afterwards.
        let blocks = [Some(9_768), Some(10_280), Some(10_536 + 256), Some(11_048 - 256)];
        assert_eq!(record(&mut recorder, &capture, true, &blocks), 0);
        assert!(recorder.is_active() && !recorder.jumped());
        assert_eq!(capture.len(), 8 * 256);
        capture.restart(9_000);
        (0..4 * 256).for_each(|_| assert!(capture.push(0.25)));
        // The host stops: the take ends, once.
        assert_eq!(record(&mut recorder, &capture, true, &[None, None]), 1);
        assert!(!recorder.is_active());
        assert_eq!(capture.len(), 4 * 256);

        // Disarmed during playback: the take ends too.
        assert_eq!(record(&mut recorder, &capture, true, &[Some(0), Some(256)]), 0);
        assert_eq!(record(&mut recorder, &capture, false, &[Some(512)]), 1);
        assert_eq!(capture.len(), 2 * 256);
    }

    /// A loop or a jump of the transport ends the take where it happens: what comes after would
    /// not be where the take says it is.
    #[test]
    fn a_transport_jump_ends_the_take() {
        for jump in [0, 40_000, 9_000 + 2 * 256 + 2_000] {
            let capture = CaptureBuffer::new(48_000.0, 1.0);
            let mut recorder = Recorder::default();
            let blocks = [Some(9_000), Some(9_256), Some(jump), Some(jump + 256)];
            // The take ends at the jump; the caller disarms, so nothing starts again after it.
            assert_eq!(record(&mut recorder, &capture, true, &blocks[..3]), 1, "{jump}");
            assert!(!recorder.is_active());
            assert_eq!(record(&mut recorder, &capture, false, &blocks[3..]), 0);
            assert_eq!((capture.start_pos(), capture.len()), (9_000, 2 * 256), "{jump}");
        }
    }

    /// The tolerance is in time as well as in blocks: with blocks of a few samples, a host that
    /// is a few milliseconds off has not jumped, and one that moves by a passage has.
    #[test]
    fn small_blocks_do_not_make_jitter_a_jump() {
        let capture = CaptureBuffer::new(48_000.0, 1.0);
        let mut recorder = Recorder::default();
        let block = [0.25f32; 16];
        let mut at = |position: i64| recorder.block(&capture, true, Some(position), &block, &block);
        assert!(!at(1_000));
        // 16 samples were expected to have gone by; 900 more is under 20 ms at 48 kHz.
        assert!(!at(1_016 + 900));
        assert!(!at(1_932 - 900));
        // A quarter of a second back is a loop.
        assert!(at(1_048 - 12_000));
        assert!(recorder.jumped() && !recorder.is_active());
    }

    /// A capture cut by a jump before it is long enough to be a take leaves the take that was
    /// there untouched, as any capture that short does, and the interface is told why; a longer
    /// one is analysed and the interface told that it ended at a jump. A new capture that goes
    /// well takes the notice down.
    #[test]
    fn a_capture_cut_short_by_a_jump_says_so_and_keeps_the_take() {
        let shared = Shared::new();
        shared.load_demo();
        let kept = shared.analysis.lock().clone().unwrap();
        shared.set_shift(1, 2.0);
        assert_eq!(shared.notice(), Notice::None);

        let rate = 48_000.0;
        let capture = Arc::new(CaptureBuffer::new(rate, 2.0));
        *shared.capture.lock() = capture.clone();
        let mut recorder = Recorder::default();
        let block = [0.25f32; 256];
        // What `process()` does when a take ends.
        let mut play = |positions: &[Option<i64>]| {
            for &position in positions {
                if recorder.block(&capture, true, position, &block, &block) {
                    shared.jumped.store(recorder.jumped(), Ordering::Release);
                    shared.analyze_capture();
                }
            }
        };
        // Two blocks, then the loop comes round.
        play(&[Some(96_000), Some(96_256), Some(0)]);
        assert_eq!(shared.notice(), Notice::JumpTooShort);
        assert!(Arc::ptr_eq(&kept, shared.analysis.lock().as_ref().unwrap()));
        assert_eq!(shared.edits.lock().shifts[1], 2.0);

        // Stopped by hand just as soon: too short as well, without a jump.
        play(&[Some(0), Some(256), None]);
        assert_eq!(shared.notice(), Notice::TooShort);
        assert!(Arc::ptr_eq(&kept, shared.analysis.lock().as_ref().unwrap()));

        // Long enough when the jump comes: the take is what was captured before it.
        let linear: Vec<Option<i64>> = (0..40).map(|block| Some(block * 256)).collect();
        play(&linear);
        play(&[Some(500_000)]);
        assert_eq!(shared.notice(), Notice::Jump);
        let taken = shared.analysis.lock().clone().unwrap();
        assert!(!taken.same_take(&kept));
        assert_eq!(taken.n_samples, 40 * 256);

        // A capture that ends with playback has nothing to say.
        play(&linear);
        play(&[None]);
        assert_eq!(shared.notice(), Notice::None);
    }

    /// A full buffer ends the take as well.
    #[test]
    fn a_full_buffer_ends_the_take() {
        let capture = CaptureBuffer::new(1_000.0, 0.6);
        let mut recorder = Recorder::default();
        assert_eq!(
            record(&mut recorder, &capture, true, &[Some(0), Some(256), Some(512)]),
            1
        );
        assert!(!recorder.is_active());
        assert_eq!(capture.len(), capture.capacity());
    }

    /// The timbre and the breath of a note are settings of their own: kept within their range,
    /// undone like the rest, and not counted as a change to the take by themselves.
    #[test]
    fn the_timbre_and_the_breath_of_a_note_can_be_set() {
        let shared = Shared::new();
        shared.load_demo();
        shared.push_undo();
        shared.set_tone(1, 0.5, 9.0);
        shared.set_tone(usize::MAX, 0.0, 0.0);
        let edit = shared.edits.lock().note(1);
        assert_eq!((edit.timbre, edit.breath), (0.5, MAX_TONE));
        assert!(edit.is_none() && !edit.default_tone());
        assert!(!shared.edits.lock().any());
        // Nothing is heard of them on a note that stays where it was sung.
        shared.render();
        assert!(shared.playback.lock().ranges.is_empty());
        shared.undo();
        assert_eq!(shared.edits.lock().note(1), NoteEdit::NONE);
    }

    /// The whole take goes up or down an octave: every note keeps the correction it had, the
    /// intervals stay, and the rendering is heard an octave away.
    #[test]
    fn the_whole_take_can_be_transposed() {
        for octave in [12.0f32, -12.0] {
            let shared = Shared::new();
            let rate = 48_000.0;
            let samples =
                crate::analysis::synth_melody(rate, &[(57.3, 0.5, 0.1), (60.0, 0.5, 0.1), (64.0, 0.5, 0.1)], 0.0);
            let buffer = Arc::new(CaptureBuffer::new(rate, 3.0));
            samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
            *shared.capture.lock() = buffer;
            shared.analyze_capture();
            let analysis = shared.analysis.lock().clone().unwrap();
            assert_eq!(analysis.notes.len(), 3);
            // The first note is flat by a third of a semitone and was corrected.
            let correction = 57.0 - analysis.notes[0].pitch;
            shared.set_shift(0, correction);

            shared.push_undo();
            assert!(shared.can_transpose(octave));
            assert!(shared.transpose_all(octave));
            let shifts = shared.edits.lock().shifts.clone();
            assert!((shifts[0] - (correction + octave)).abs() < 1.0e-5);
            assert_eq!(shifts[1..], [octave, octave]);
            // A second octave is out of reach: nothing moves, not even the notes that could.
            assert!(!shared.can_transpose(octave));
            assert!(!shared.transpose_all(octave));
            assert_eq!(shared.edits.lock().shifts, shifts);
            // Back the other way is always possible.
            assert!(shared.can_transpose(-octave));

            shared.render();
            let playback = shared.playback.lock();
            let mut output = samples.clone();
            playback.process(0, &mut [&mut output[..]]);
            drop(playback);
            let heard = crate::analysis::analyze(&output, rate, 0);
            assert_eq!(heard.notes.len(), 3, "{octave}");
            for (note, expected) in heard.notes.iter().zip([57.0, 60.0, 64.0]) {
                assert!(
                    (note.pitch - (expected + octave)).abs() < 0.15,
                    "{} instead of {}",
                    note.pitch,
                    expected + octave
                );
            }

            shared.undo();
            assert_eq!(shared.edits.lock().shifts, vec![correction, 0.0, 0.0]);
        }
        // Without a take there is nothing to transpose.
        assert!(!Shared::new().can_transpose(1.0));
        assert!(!Shared::new().transpose_all(f32::NAN));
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

    /// One second of what the audio thread adds to a silent track for the current audition.
    fn hear(shared: &Shared, player: &mut AuditionPlayer, playing: bool) -> Vec<f32> {
        let mut output = vec![0.0f32; 48_000];
        let audition = shared.audition.lock();
        for block in output.chunks_mut(512) {
            player.process(&audition, playing, &mut [block]);
        }
        output
    }

    /// The take is played from any point by the plugin itself while the transport is stopped: as
    /// it is heard with the corrections, or as it was recorded when the original is asked for.
    #[test]
    fn the_take_is_heard_from_any_point_while_the_transport_is_stopped() {
        let (shared, analysis) = three_notes();
        let mut player = AuditionPlayer::default();
        shared.set_shift(2, 2.0);
        // What the audio thread does: one second of blocks, and where the take is after them.
        let run = |player: &mut AuditionPlayer, playing: bool| -> (Vec<f32>, Option<usize>) {
            let mut output = vec![0.0f32; 48_000];
            let audition = shared.audition.lock();
            let mut position = None;
            for block in output.chunks_mut(512) {
                position = player.process(&audition, playing, &mut [block]);
                shared
                    .listen_pos
                    .store(position.map_or(-1, |at| at as i64), Ordering::Relaxed);
            }
            (output, position)
        };
        let close = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0e-6);

        // Nothing is being played: there is nothing to resume.
        shared.request_resume();
        shared.audition();
        assert_eq!(run(&mut player, false).1, None);

        let from = 20_000;
        shared.request_listen(from);
        shared.audition();
        let (sound, position) = run(&mut player, false);
        assert_eq!(position, Some(from + 48_000));
        let wet = shared.playback.lock().wet[0].clone();
        assert!(wet != *analysis.samples);
        assert!(close(&sound[1_000..], &wet[from + 1_000..]));

        // The original is switched on: the take goes on from where it was, uncorrected.
        shared.listen_original.store(true, Ordering::Relaxed);
        shared.request_resume();
        shared.audition();
        let resumed = from + 48_000;
        let (sound, position) = run(&mut player, false);
        assert_eq!(position, None, "the take is over");
        let left = analysis.n_samples - resumed;
        assert!(close(
            &sound[1_000..left - 1_000],
            &analysis.samples[resumed + 1_000..analysis.n_samples - 1_000]
        ));
        assert!(sound[left..].iter().all(|&sample| sample == 0.0));

        // The transport starts: the plugin falls silent and says so.
        shared.request_listen(0);
        shared.audition();
        assert!(run(&mut player, false).1.is_some());
        shared.request_listen(0);
        shared.audition();
        let (sound, position) = run(&mut player, true);
        assert_eq!(position, None);
        assert!(sound[1_000..].iter().all(|&sample| sample == 0.0));

        // A place asked for is not replaced by a request to go on.
        shared.request_listen(5_000);
        shared.request_resume();
        assert_eq!(*shared.audition_wanted.lock(), Some(Listen::From(5_000)));
    }

    #[test]
    fn a_clicked_note_is_heard_alone_as_it_sounds() {
        let (shared, analysis) = three_notes();
        let mut player = AuditionPlayer::default();
        let silent = |sound: &[f32]| sound.iter().all(|&sample| sample == 0.0);

        // Nothing was asked for.
        shared.audition();
        assert!(silent(&hear(&shared, &mut player, false)));

        // An untouched note is the take itself, faded at both ends, then silence.
        let (start, end) = shift::note_span(&analysis, &analysis.notes[1]);
        let length = end - start;
        shared.request_audition(1);
        shared.audition();
        let heard = hear(&shared, &mut player, false);
        assert_eq!(
            heard[1_000..length - 1_000],
            analysis.samples[start + 1_000..end - 1_000]
        );
        assert!(heard[0].abs() < 1e-6 && silent(&heard[length..]));

        // Once moved, it is heard at its new pitch.
        shared.set_shift(1, 2.0);
        shared.request_audition(1);
        shared.audition();
        let heard = hear(&shared, &mut player, false);
        let notes = crate::analysis::analyze(&heard[..length], analysis.sample_rate, 0).notes;
        assert_eq!(notes.len(), 1);
        let moved = notes[0].pitch - analysis.notes[1].pitch;
        assert!((moved - 2.0).abs() < 0.1, "heard {moved} semitones higher");

        // While the transport plays, the note is already heard in its place.
        shared.request_audition(1);
        shared.audition();
        assert!(silent(&hear(&shared, &mut player, true)));

        // A new take silences it.
        shared.request_audition(1);
        shared.audition();
        shared.clear();
        assert!(silent(&hear(&shared, &mut player, false)));
    }

    #[test]
    fn replacing_or_stopping_a_heard_note_does_not_click() {
        let (shared, _) = three_notes();
        let mut player = AuditionPlayer::default();
        let steepest = |sound: &[f32]| {
            sound
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0, f32::max)
        };
        let play = |shared: &Shared, player: &mut AuditionPlayer, playing: bool| {
            let mut output = vec![0.0f32; 4_096];
            let audition = shared.audition.lock();
            player.process(&audition, playing, &mut [&mut output]);
            output
        };

        shared.request_audition(1);
        shared.audition();
        let mut heard = play(&shared, &mut player, false);
        let usual = steepest(&heard[1_000..]);

        // The same note asked again in the middle of the first, then another, then silence, then
        // the transport starting: each time the sound in progress fades away.
        shared.request_audition(1);
        shared.audition();
        heard.extend(play(&shared, &mut player, false));
        shared.request_audition(2);
        shared.audition();
        heard.extend(play(&shared, &mut player, false));
        shared.stop_audition();
        heard.extend(play(&shared, &mut player, false));
        assert!(heard[3 * 4_096 + 1_000..].iter().all(|&sample| sample == 0.0));
        shared.request_audition(0);
        shared.audition();
        heard.extend(play(&shared, &mut player, false));
        heard.extend(play(&shared, &mut player, true));
        assert!(heard[5 * 4_096 + 1_000..].iter().all(|&sample| sample == 0.0));
        let worst = steepest(&heard);
        assert!(
            worst < usual * 2.5,
            "jump of {worst} against {usual} in the note itself"
        );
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
        shared.set_tone(1, 1.5, 0.25);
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
            timbre: 1.5,
            breath: 0.25,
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
                time: 0.0,
                ..NoteEdit::NONE
            }
        );
        assert!(shared.edits.lock().note(1 - longer).is_none());
    }

    /// A stereo take with a voice on the right, quieter on the left and a few samples late there,
    /// as two spaced microphones would give it.
    fn stereo_take(delay: usize) -> (Shared, Vec<f32>, Vec<f32>) {
        let rate = 48_000.0;
        let right = crate::analysis::synth_melody(rate, &[(57.0, 0.5, 0.1), (60.0, 0.5, 0.1)], 0.0);
        let left: Vec<f32> = (0..right.len())
            .map(|index| if index < delay { 0.0 } else { 0.4 * right[index - delay] })
            .collect();
        let shared = Shared::new();
        let buffer = Arc::new(CaptureBuffer::with_channels(rate, 2.0, 2));
        buffer.restart(1_000);
        for (&l, &r) in left.iter().zip(&right) {
            assert!(buffer.push_stereo(l, r));
        }
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        (shared, left, right)
    }

    /// Lag, in samples, at which `late` looks most like `early`.
    fn lag_between(early: &[f32], late: &[f32]) -> usize {
        (0..40)
            .max_by(|&a, &b| {
                let score = |lag: usize| -> f32 { early.iter().zip(&late[lag..]).map(|(x, y)| x * y).sum() };
                score(a).total_cmp(&score(b))
            })
            .unwrap()
    }

    /// A corrected note of a stereo take stays where it was between the speakers: each channel is
    /// transposed on its own, with its level and its delay.
    #[test]
    fn a_corrected_note_keeps_its_place_in_the_stereo_image() {
        let delay = 12;
        let (shared, left, right) = stereo_take(delay);
        let analysis = shared.analysis.lock().clone().unwrap();
        assert_eq!(analysis.channels(), vec![left.as_slice(), right.as_slice()]);
        assert_eq!(analysis.notes.len(), 2);
        shared.set_shift(1, 2.0);
        shared.render();
        let playback = shared.playback.lock();
        assert_eq!(playback.wet.len(), 2);
        let (from, to) = shift::note_span(&analysis, &analysis.notes[1]);
        let (wet_left, wet_right) = (&playback.wet[0][from..to], &playback.wet[1][from..to]);

        // Both channels moved up by two semitones.
        for (wet, dry) in [(&playback.wet[0], &left), (&playback.wet[1], &right)] {
            let before = crate::analysis::analyze(dry, analysis.sample_rate, 0);
            let after = crate::analysis::analyze(wet, analysis.sample_rate, 0);
            assert_eq!(after.notes.len(), 2);
            let moved = after.notes[1].pitch - before.notes[1].pitch;
            assert!((moved - 2.0).abs() < 0.1, "moved by {moved}");
            assert!((after.notes[0].pitch - before.notes[0].pitch).abs() < 0.05);
        }
        // The level of each channel and the delay between them are those of the take.
        let level = |samples: &[f32]| (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt();
        let balance = level(wet_left) / level(wet_right);
        assert!((balance - 0.4).abs() < 0.02, "left over right: {balance}");
        assert_eq!(lag_between(&right[from..to - 40], &left[from..to]), delay);
        // The grains of both channels are cut with the same windows, which can pull the delay
        // measured on the result by a sample.
        let heard = lag_between(&wet_right[..to - from - 40], wet_left);
        assert!(heard.abs_diff(delay) <= 1, "delay of {heard} samples");

        // Played on a stereo track, each channel gets its own signal; on a mono track, their mix.
        let position = analysis.start_pos + from as i64 + 4_800;
        let at = from + 4_800;
        let (mut out_left, mut out_right, mut out_mono) = (vec![0.0f32; 64], vec![0.0f32; 64], vec![0.0f32; 64]);
        playback.process(position, &mut [&mut out_left, &mut out_right]);
        playback.process(position, &mut [&mut out_mono]);
        assert_eq!(out_left, playback.wet[0][at..at + 64]);
        assert_eq!(out_right, playback.wet[1][at..at + 64]);
        for (index, &mono) in out_mono.iter().enumerate() {
            assert_eq!(mono, (playback.wet[0][at + index] + playback.wet[1][at + index]) * 0.5);
        }
    }

    /// A channel that carries nothing stays silent in a corrected note, instead of receiving half
    /// of the other one.
    #[test]
    fn a_silent_channel_stays_silent() {
        let rate = 48_000.0;
        let voice = crate::analysis::synth_melody(rate, &[(57.0, 0.5, 0.1), (60.0, 0.5, 0.1)], 0.0);
        let shared = Shared::new();
        let buffer = Arc::new(CaptureBuffer::with_channels(rate, 2.0, 2));
        voice
            .iter()
            .for_each(|&sample| assert!(buffer.push_stereo(0.0, sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        shared.set_shift(0, -3.0);
        shared.set_time(1, 0.05);
        shared.render();
        let playback = shared.playback.lock();
        assert!(!playback.ranges.is_empty());
        assert!(playback.wet[0].iter().all(|&sample| sample == 0.0));
        assert!(playback.wet[1] != voice);
    }

    /// The same signal on both channels of a stereo track is a mono take: it is stored and rendered
    /// once, and played on both channels.
    #[test]
    fn two_identical_channels_make_a_mono_take() {
        let rate = 48_000.0;
        let voice = crate::analysis::synth_melody(rate, &[(57.0, 0.5, 0.1), (60.0, 0.5, 0.1)], 0.0);
        let shared = Shared::new();
        let buffer = Arc::new(CaptureBuffer::with_channels(rate, 2.0, 2));
        voice.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        let analysis = shared.analysis.lock().clone().unwrap();
        assert!(analysis.stereo.is_none());
        assert_eq!(*analysis.samples, voice);
        assert_eq!(shared.save().channels.len(), 1);
        shared.set_shift(1, 1.0);
        shared.render();
        let playback = shared.playback.lock();
        assert_eq!(playback.wet.len(), 1);
        let from = playback.ranges[0].0 + 4_800;
        let (mut left, mut right) = (vec![0.0f32; 32], vec![0.0f32; 32]);
        playback.process(from as i64, &mut [&mut left, &mut right]);
        assert_eq!(left, playback.wet[0][from..from + 32]);
        assert_eq!(right, left);
    }

    /// The take is kept as the host gave it: nothing is rounded to 16 bits, nothing is clipped at
    /// full scale.
    #[test]
    fn the_take_is_kept_at_full_resolution() {
        let rate = 48_000.0;
        // A voice 12 dB above full scale, with a tail 130 dB below it.
        let mut voice: Vec<f32> = crate::analysis::synth_melody(rate, &[(57.0, 0.5, 0.1)], 0.0)
            .iter()
            .map(|sample| sample * 16.0)
            .collect();
        voice.extend((0..4_800).map(|index| 1.0e-6 * (index as f32 * 0.05).sin()));
        assert!(voice.iter().any(|sample| sample.abs() > 2.0));
        let shared = Shared::new();
        let buffer = Arc::new(CaptureBuffer::new(rate, 2.0));
        voice.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        let analysis = shared.analysis.lock().clone().unwrap();
        assert_eq!(*analysis.samples, voice);
        assert_eq!(analysis.notes.len(), 1);

        // A corrected note is as loud as it was, and what lies outside it is untouched.
        shared.set_shift(0, 1.0);
        shared.render();
        let playback = shared.playback.lock();
        let (from, to) = shift::note_span(&analysis, &analysis.notes[0]);
        let peak = |samples: &[f32]| samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        let (dry, wet) = (peak(&voice[from..to]), peak(&playback.wet[0][from..to]));
        assert!(dry > 2.0 && (wet / dry - 1.0).abs() < 0.15, "peak {dry} became {wet}");
        let tail = voice.len() - 2_400;
        assert_eq!(playback.wet[0][tail..], voice[tail..]);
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

    /// An undo or a redo that is refused, because the host no longer runs at the rate of the take
    /// it would bring back, leaves the history as it was: the take comes back once the host is at
    /// its rate again.
    #[test]
    fn a_refused_undo_leaves_the_history_as_it_was() {
        let shared = Shared::new();
        shared.load_demo();
        shared.set_host_rate(48_000.0);
        shared.push_undo();
        shared.set_shift(1, 2.0);
        shared.clear();
        assert!(shared.analysis.lock().is_none());

        shared.set_host_rate(44_100.0);
        assert!(!shared.undo());
        assert!(shared.edits.lock().can_undo() && !shared.edits.lock().can_redo());
        assert!(shared.analysis.lock().is_none());

        shared.set_host_rate(48_000.0);
        assert!(shared.undo());
        assert!(shared.analysis.lock().is_some());
        assert_eq!(shared.edits.lock().shifts[1], 2.0);
        assert!(shared.undo());
        assert_eq!(shared.edits.lock().shifts[1], 0.0);

        // Redoing goes through the same check; here both steps can be done again.
        assert!(shared.redo() && shared.redo());
        assert!(shared.analysis.lock().is_none());
        assert!(shared.undo() && shared.undo());
        shared.set_host_rate(44_100.0);
        // The take on screen was recorded at another rate: the host dropped it with its history.
        assert!(shared.analysis.lock().is_none());
        assert!(!shared.redo() && !shared.undo());
    }

    /// What is played back always belongs to the take on screen: a rendering that ends just as
    /// the take is cleared must not publish its result after the playback was emptied, where it
    /// would go on being heard with no take to show for it. The window is a few instructions
    /// wide, so this hardly ever caught the fault it is about; it does show that clearing,
    /// undoing and rendering at once neither block one another nor leave anything behind.
    #[test]
    fn a_rendering_never_outlives_its_take() {
        let shared = Arc::new(Shared::new());
        shared.load_demo();
        shared.set_shift(1, 2.0);
        shared.render();
        assert!(!shared.playback.lock().ranges.is_empty());
        let stop = Arc::new(AtomicBool::new(false));
        let renderer = {
            let (shared, stop) = (shared.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    shared.render();
                }
            })
        };
        let mut stale = 0;
        for round in 0..150 {
            // Once the take has been rendered, the renderings that follow reuse its groups and
            // publish one after the other: the take is cleared in the middle of them.
            while shared.playback.lock().ranges.is_empty() {
                std::thread::yield_now();
            }
            for _ in 0..(round % 97) * 40 {
                std::hint::spin_loop();
            }
            shared.clear();
            // Long enough for a rendering that was about to publish to have done so.
            std::thread::sleep(std::time::Duration::from_micros(200));
            if !shared.playback.lock().ranges.is_empty() {
                stale += 1;
            }
            assert!(shared.undo());
        }
        stop.store(true, Ordering::Relaxed);
        renderer.join().unwrap();
        assert_eq!(stale, 0, "a rendering was published for a take that was gone");
    }
}
