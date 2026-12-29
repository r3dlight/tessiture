//! Saving the take and the corrections with the plugin state, hence with the host project.
//!
//! The take is stored as 32-bit floats, the format the host hands it over in: what is reloaded is
//! the take bit for bit. The analysis therefore finds exactly the same notes, and the corrections,
//! identified by the index of their note, land in the right place.

use crate::analysis::{Note, Reading};
use crate::capture::Shared;
use crate::worker::{Hand, Task};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use nih_plug::params::persist::PersistentField;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Version of the state written now. Version 0 only held the take and the bounds of its notes:
/// the pitch was detected again on reload, so the notes depended on the analysis of the day.
pub const VERSION: u32 = 1;

/// What is written to the plugin state. An empty take has an empty `pcm` field.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct SavedTake {
    /// Version of the format; missing (zero) from projects saved before it was numbered.
    #[serde(default)]
    pub version: u32,
    pub sample_rate: f32,
    /// Transport position (in samples) at the start of the take.
    pub start_pos: i64,
    /// The take as projects saved it before it was kept in full: mono, 16-bit little-endian, as
    /// base64. Only read, never written, and only if `channels` is empty.
    #[serde(default)]
    pub pcm: String,
    /// The channels of the take (one, or two for a stereo take), as 32-bit floats; see [`encode`].
    #[serde(default)]
    pub channels: Vec<String>,
    /// Segmentation into notes (first frame, frame after the last), which the user may have
    /// retouched. Empty in projects saved before splitting and merging existed: the analysis then
    /// redoes the segmentation.
    #[serde(default)]
    pub notes: Vec<(usize, usize)>,
    /// Transposition of each note, in semitones.
    pub shifts: Vec<f32>,
    /// Share of the drift and of the vibrato kept for each note; missing from projects saved before
    /// these settings existed.
    #[serde(default)]
    pub drift: Vec<f32>,
    #[serde(default)]
    pub vibrato: Vec<f32>,
    /// Time offset of each note, in seconds; missing from older projects.
    #[serde(default)]
    pub time: Vec<f32>,
    /// Timbre and breath settings of each note; missing from older projects.
    #[serde(default)]
    pub timbre: Vec<f32>,
    #[serde(default)]
    pub breath: Vec<f32>,
    /// What the analysis read in the take, from version 1 on: with it the notes and the
    /// corrections come back exactly, whatever the analysis has become since. Number of samples
    /// between two frames, pitch and level of each frame (see [`encode_bits`]), and the level
    /// below which a frame is silence.
    #[serde(default)]
    pub hop: usize,
    #[serde(default)]
    pub pitch: String,
    #[serde(default)]
    pub rms: String,
    #[serde(default)]
    pub gate: f32,
    /// Central pitch and mean level of each note of `notes`.
    #[serde(default)]
    pub note_pitches: Vec<f32>,
    #[serde(default)]
    pub note_levels: Vec<f32>,
}

impl SavedTake {
    /// The channels of the saved take. `None` if there is no take or if it is damaged.
    pub fn audio(&self) -> Option<Vec<Vec<f32>>> {
        if self.channels.is_empty() {
            return Some(vec![decode_16_bit(&self.pcm)?]);
        }
        let channels: Vec<Vec<f32>> = self
            .channels
            .iter()
            .take(2)
            .map(|channel| decode(channel))
            .collect::<Option<_>>()?;
        channels
            .iter()
            .all(|channel| channel.len() == channels[0].len())
            .then_some(channels)
    }

    /// What the analysis had read in the take when it was saved, if the state holds it and it
    /// fits a take of `n_samples` samples. `None` for an older state or a damaged one: the take
    /// is then analysed again.
    ///
    /// A state written by a later version of the plugin gives `None` too. What its fields mean is
    /// not known here, so its reading is not trusted; but turning the state down would lose the
    /// take for good at the next save of the project, so the take is kept: its audio is analysed
    /// again, and the bounds of the notes and their corrections are taken over where they still
    /// fit, as for a state saved before the format was numbered. Saving then writes the format of
    /// this version.
    pub fn reading(&self, n_samples: usize) -> Option<Reading> {
        if self.version == 0
            || self.version > VERSION
            || self.notes.len() != self.note_pitches.len()
            || self.notes.len() != self.note_levels.len()
        {
            return None;
        }
        let notes = self
            .notes
            .iter()
            .zip(self.note_pitches.iter().zip(&self.note_levels))
            .map(|(&(start, end), (&pitch, &level))| Note {
                start,
                end,
                pitch,
                level,
            })
            .collect();
        let reading = Reading {
            hop: self.hop,
            pitch: decode_bits(&self.pitch)?,
            rms: decode_bits(&self.rms)?,
            gate: self.gate,
            notes,
        };
        reading.fits(n_samples).then_some(reading)
    }
}

/// A channel as base64. The bytes of the samples are grouped by rank (all the lowest bytes, then
/// the next ones, up to the highest): nothing is lost, and the host, which compresses the state,
/// makes it about a third smaller than with the samples one after the other.
pub fn encode(samples: &[f32]) -> String {
    encode_bits(samples)
}

/// Like [`encode`], for values that are read back bit for bit: a pitch curve says where the take
/// has no pitch with values that are not numbers.
pub fn encode_bits(samples: &[f32]) -> String {
    let bytes: Vec<u8> = (0..4)
        .flat_map(|rank| samples.iter().map(move |sample| sample.to_le_bytes()[rank]))
        .collect();
    STANDARD.encode(bytes)
}

/// Returns `None` if the string is not valid base64. A value that is not a number becomes a zero.
pub fn decode(channel: &str) -> Option<Vec<f32>> {
    let mut samples = decode_bits(channel)?;
    for sample in &mut samples {
        if !sample.is_finite() {
            *sample = 0.0;
        }
    }
    Some(samples)
}

/// Reads back what [`encode_bits`] wrote. Returns `None` if the string is not valid base64.
pub fn decode_bits(values: &str) -> Option<Vec<f32>> {
    let bytes = STANDARD.decode(values).ok()?;
    let count = bytes.len() / 4;
    Some(
        (0..count)
            .map(|index| {
                f32::from_le_bytes([
                    bytes[index],
                    bytes[count + index],
                    bytes[2 * count + index],
                    bytes[3 * count + index],
                ])
            })
            .collect(),
    )
}

/// Reads a take saved as 16-bit samples. Returns `None` if the string is not valid base64.
fn decode_16_bit(pcm: &str) -> Option<Vec<f32>> {
    let bytes = STANDARD.decode(pcm).ok()?;
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| i16::from_le_bytes(pair) as f32 / 32_767.0)
            .collect(),
    )
}

/// Persistent field of the plugin: it reads and writes the shared state directly.
pub struct TakeState(pub Arc<Shared>, pub Hand);

impl<'a> PersistentField<'a, SavedTake> for TakeState {
    fn set(&self, saved: SavedTake) {
        // Analysing a long take takes a few seconds: it must not block the host while it loads the
        // project.
        let number = self.0.begin_restore();
        self.1.must_run(Task::Restore(Box::new(saved), number));
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&SavedTake) -> R,
    {
        f(&self.0.save())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::synth_melody;
    use crate::capture::CaptureBuffer;
    use crate::worker::Worker;
    use std::sync::atomic::Ordering;

    /// A take as projects saved it before it was kept in full.
    fn encode_16_bit(samples: &[f32]) -> String {
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes())
            .collect();
        STANDARD.encode(bytes)
    }

    /// Nothing is rounded or clipped on the way: not what is far below 16 bits, not what is above
    /// full scale.
    #[test]
    fn a_take_round_trips_bit_for_bit() {
        let samples = vec![0.0, 0.123_456, -0.987_654, 1.0, -1.0, 1.7, -3.0, 1.0e-6, -2.5e-9];
        assert_eq!(decode(&encode(&samples)).unwrap(), samples);
        assert!(decode("not base64!").is_none());
        // What is not a number would spoil the analysis.
        assert_eq!(
            decode(&encode(&[0.5, f32::NAN, f32::INFINITY])).unwrap(),
            vec![0.5, 0.0, 0.0]
        );
    }

    /// A stereo take comes back with both of its channels, and is saved again identically.
    #[test]
    fn a_stereo_take_is_saved_with_both_channels() {
        let rate = 44_100.0;
        let left = synth_melody(rate, &[(57.3, 0.5, 0.1), (60.0, 0.4, 0.1)], 0.2);
        let right: Vec<f32> = left.iter().map(|sample| sample * 0.3 + 1.0e-7).collect();
        let original = Shared::new();
        let buffer = Arc::new(CaptureBuffer::with_channels(rate, 4.0, 2));
        for (&l, &r) in left.iter().zip(&right) {
            assert!(buffer.push_stereo(l, r));
        }
        *original.capture.lock() = buffer;
        original.analyze_capture();
        original.set_shift(1, -1.0);
        original.render();
        let saved = serde_json_like(&original.save());
        assert_eq!(saved.channels.len(), 2);
        assert!(saved.pcm.is_empty());

        let reloaded = Shared::new();
        reloaded.restore(&saved);
        let restored = reloaded.analysis.lock().clone().expect("the take is restored");
        assert_eq!(restored.channels(), vec![left.as_slice(), right.as_slice()]);
        assert_eq!(restored.notes, original.analysis.lock().as_ref().unwrap().notes);
        let (a, b) = (original.playback.lock(), reloaded.playback.lock());
        assert_eq!(a.wet.len(), 2);
        assert_eq!(a.wet, b.wet);
        drop((a, b));
        assert_eq!(reloaded.save(), saved);

        // Channels that do not have the same length cannot be a take.
        let mut damaged = saved.clone();
        damaged.channels[1] = encode(&right[..right.len() / 2]);
        reloaded.restore(&damaged);
        assert!(reloaded.analysis.lock().is_none());
    }

    /// A project saved while the take was kept as 16-bit mono reloads with the same notes and the
    /// same corrections, and is then saved in the current format without changing a sample.
    #[test]
    fn a_take_saved_as_16_bit_still_loads() {
        let rate = 48_000.0;
        let melody = [(57.3, 0.5, 0.1), (60.0, 0.4, 0.1), (63.6, 0.6, 0.1)];
        let pcm = encode_16_bit(&synth_melody(rate, &melody, 0.2));
        let samples = decode_16_bit(&pcm).unwrap();
        let old = SavedTake {
            sample_rate: rate,
            start_pos: 777,
            pcm,
            shifts: vec![0.0, 1.5, 0.0],
            ..SavedTake::default()
        };
        let reloaded = Shared::new();
        reloaded.restore(&old);
        let restored = reloaded.analysis.lock().clone().expect("the take is restored");
        assert_eq!(*restored.samples, samples);
        assert!(restored.stereo.is_none());
        assert_eq!(restored.notes.len(), 3);
        assert_eq!(reloaded.edits.lock().shifts, vec![0.0, 1.5, 0.0]);

        let saved = reloaded.save();
        assert!(saved.pcm.is_empty());
        assert_eq!(saved.audio().unwrap(), vec![samples]);
    }

    /// A reloaded project gets back the take, the same notes, the corrections and the playback.
    #[test]
    fn a_saved_take_comes_back_with_its_corrections() {
        let rate = 44_100.0;
        let melody = [(57.3, 0.5, 0.1), (60.0, 0.4, 0.0), (63.6, 0.6, 0.1), (62.0, 0.5, 0.2)];
        let samples = synth_melody(rate, &melody, 0.2);
        let original = Shared::new();
        let buffer = Arc::new(CaptureBuffer::new(rate, 4.0));
        buffer.restart(12_345);
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *original.capture.lock() = buffer;
        original.analyze_capture();
        let analysis = original.analysis.lock().clone().unwrap();
        assert_eq!(analysis.notes.len(), 4);
        original.snap_all(&analysis, crate::scale::Scale::default(), 1.0);
        original.set_shift(1, 2.0);
        original.set_shape(2, 0.25, 0.5);
        original.set_tone(1, 1.75, 0.5);
        original.set_time(3, -0.04);
        original.render();

        // Round trip through the same JSON as the plugin state.
        let json = serde_json_like(&original.save());
        let reloaded = Shared::new();
        reloaded.restore(&json);

        let restored = reloaded.analysis.lock().clone().expect("the take is restored");
        assert_eq!(restored.start_pos, 12_345);
        assert_eq!(restored.sample_rate, rate);
        assert_eq!(restored.samples, analysis.samples);
        assert_eq!(restored.notes, analysis.notes);
        assert_eq!(reloaded.edits.lock().shifts, original.edits.lock().shifts);
        assert_eq!(reloaded.edits.lock().drift, vec![1.0, 1.0, 0.25, 1.0]);
        assert_eq!(reloaded.edits.lock().timbre, vec![1.0, 1.75, 1.0, 1.0]);
        assert_eq!(reloaded.edits.lock().breath, vec![1.0, 0.5, 1.0, 1.0]);
        assert_eq!(reloaded.edits.lock().vibrato, vec![1.0, 1.0, 0.5, 1.0]);
        assert_eq!(reloaded.edits.lock().time, vec![0.0, 0.0, 0.0, -0.04]);
        assert!(!reloaded.edits.lock().can_undo());
        assert!(!reloaded.analyzing.load(Ordering::Acquire));
        let (a, b) = (original.playback.lock(), reloaded.playback.lock());
        assert!(!a.ranges.is_empty());
        assert_eq!(a.ranges, b.ranges);
        assert_eq!(a.wet, b.wet);
        assert_eq!(a.start_pos, b.start_pos);
        drop((a, b));

        // What is reloaded is saved again identically.
        assert_eq!(reloaded.save(), original.save());
    }

    /// Notes split and merged by hand come back as they were.
    #[test]
    fn a_retouched_segmentation_is_saved() {
        let original = Shared::new();
        original.load_demo();
        let detected = original.analysis.lock().clone().unwrap();
        let note = &detected.notes[2];
        assert!(original.split_note(2, (note.start + note.end) / 2));
        assert!(original.merge_notes(4));
        original.set_shift(3, 1.0);
        let retouched = original.analysis.lock().clone().unwrap();
        assert_ne!(retouched.notes, detected.notes);
        assert_eq!(retouched.notes.len(), detected.notes.len());

        let saved = serde_json_like(&original.save());
        assert_eq!(saved.notes.len(), retouched.notes.len());
        let reloaded = Shared::new();
        reloaded.restore(&saved);
        assert_eq!(reloaded.analysis.lock().as_ref().unwrap().notes, retouched.notes);
        assert_eq!(reloaded.edits.lock().shifts, original.edits.lock().shifts);

        // An inconsistent segmentation is ignored in favour of the analysis's own.
        let mut broken = saved.clone();
        broken.notes = vec![(50, 40), (10, 20)];
        let fallback = Shared::new();
        fallback.restore(&broken);
        assert_eq!(fallback.analysis.lock().as_ref().unwrap().notes, detected.notes);
    }

    /// Round trip through the JSON serialisation nih-plug uses for persistent fields.
    fn serde_json_like(saved: &SavedTake) -> SavedTake {
        use nih_plug::params::persist::{deserialize_field, serialize_field};
        deserialize_field(&serialize_field(saved).unwrap()).unwrap()
    }

    #[test]
    fn an_empty_or_damaged_state_leaves_no_take() {
        let shared = Shared::new();
        assert_eq!(shared.save(), SavedTake::default());

        shared.load_demo();
        assert!(shared.analysis.lock().is_some());
        shared.restore(&SavedTake::default());
        assert!(shared.analysis.lock().is_none());

        shared.load_demo();
        let damaged = SavedTake {
            sample_rate: 48_000.0,
            channels: vec!["###".into()],
            ..SavedTake::default()
        };
        shared.restore(&damaged);
        assert!(shared.analysis.lock().is_none());
        assert!(!shared.analyzing.load(Ordering::Acquire));
    }

    /// From version 1 on, the state holds what the analysis read in the take: the notes and the
    /// corrections come back as they were saved, even where today's analysis would read the take
    /// otherwise.
    #[test]
    fn a_saved_take_comes_back_whatever_the_analysis_has_become() {
        let original = Shared::new();
        original.load_demo();
        let detected = original.analysis.lock().clone().unwrap();
        original.set_shift(2, 1.5);
        original.set_time(5, 0.03);
        let mut saved = serde_json_like(&original.save());
        assert_eq!(saved.version, VERSION);

        // A reading no analysis of this take would give: every pitch a third of a semitone up,
        // one frame less in the first note, and the second note gone.
        let pitch: Vec<f32> = detected.pitch.iter().map(|pitch| pitch + 0.33).collect();
        saved.pitch = encode_bits(&pitch);
        saved.note_pitches.iter_mut().for_each(|pitch| *pitch += 0.33);
        saved.notes[0].1 -= 1;
        for list in [&mut saved.shifts, &mut saved.drift, &mut saved.vibrato, &mut saved.time] {
            list.remove(1);
        }
        for list in [
            &mut saved.timbre,
            &mut saved.breath,
            &mut saved.note_pitches,
            &mut saved.note_levels,
        ] {
            list.remove(1);
        }
        saved.notes.remove(1);
        let saved = serde_json_like(&saved);

        let reloaded = Shared::new();
        reloaded.restore(&saved);
        let restored = reloaded.analysis.lock().clone().expect("the take is restored");
        assert_eq!(restored.notes.len(), detected.notes.len() - 1);
        assert_eq!(restored.notes[0].end, detected.notes[0].end - 1);
        assert_eq!(restored.notes[1].pitch, detected.notes[2].pitch + 0.33);
        assert_eq!(restored.gate, detected.gate);
        assert_eq!(restored.rms, detected.rms);
        assert_eq!(restored.peak_rms, detected.peak_rms);
        // The frames without a pitch are still without one.
        assert_eq!(restored.pitch.len(), pitch.len());
        assert!(restored
            .pitch
            .iter()
            .zip(&pitch)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert!(restored.pitch.iter().any(|pitch| pitch.is_nan()));
        // The corrections are those of the notes that were saved.
        assert_eq!(reloaded.edits.lock().shifts[1], 1.5);
        assert_eq!(reloaded.edits.lock().time[4], 0.03);
        assert!(!reloaded.playback.lock().ranges.is_empty());
        assert_eq!(reloaded.save(), saved);

        // A reading that does not fit the take is set aside, and the take analysed again.
        let mut damaged = original.save();
        damaged.rms = encode_bits(&detected.rms[1..]);
        let fallback = Shared::new();
        fallback.restore(&damaged);
        let analysed = fallback.analysis.lock().clone().unwrap();
        assert_eq!(analysed.notes, detected.notes);
        assert_eq!(analysed.pitch.len(), detected.pitch.len());
        assert_eq!(fallback.edits.lock().shifts[2], 1.5);
    }

    /// A state written by a later version of the plugin is not read as if it were today's: its
    /// reading is set aside and the take analysed again, with the saved bounds of the notes and
    /// their corrections. Nothing panics and the take is not lost.
    #[test]
    fn a_state_from_a_later_version_is_analysed_again() {
        let original = Shared::new();
        original.load_demo();
        let detected = original.analysis.lock().clone().unwrap();
        original.set_shift(2, 1.5);
        let mut later = original.save();
        later.version = VERSION + 1;
        // Whatever the later version meant by its curve, it is not taken for today's.
        let pitch: Vec<f32> = detected.pitch.iter().map(|pitch| pitch + 0.5).collect();
        later.pitch = encode_bits(&pitch);
        assert!(later.reading(detected.n_samples).is_none());

        let reloaded = Shared::new();
        reloaded.restore(&serde_json_like(&later));
        let restored = reloaded.analysis.lock().clone().expect("the take is kept");
        assert!(restored
            .pitch
            .iter()
            .zip(&detected.pitch)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert_eq!(restored.notes, detected.notes);
        assert_eq!(reloaded.edits.lock().shifts[2], 1.5);
        assert_eq!(reloaded.save().version, VERSION);
    }

    /// A state whose sizes are out of any sensible range is damaged: it leaves no take, and
    /// nothing is reserved or computed from what it claims.
    #[test]
    fn a_state_with_sizes_out_of_range_leaves_no_take() {
        let sound = saved_at(48_000.0);
        let restores = |saved: &SavedTake| {
            let shared = Shared::new();
            shared.restore(saved);
            let restored = shared.analysis.lock().is_some();
            restored
        };
        assert!(restores(&sound));
        for rate in [1.0e12, f32::INFINITY, f32::NAN, 768_001.0, 7_999.0, 0.0, -48_000.0] {
            let saved = SavedTake {
                sample_rate: rate,
                ..sound.clone()
            };
            assert!(!restores(&saved), "{rate}");
            // The same without what the analysis had read: the take would be analysed again.
            assert!(!restores(&SavedTake { version: 0, ..saved }), "{rate}");
        }
        for start_pos in [i64::MIN, i64::MAX, (1 << 48) + 1] {
            let saved = SavedTake {
                start_pos,
                ..sound.clone()
            };
            assert!(!restores(&saved), "{start_pos}");
        }
        // A take that starts before the song does, as during a count-in, is fine.
        assert!(restores(&SavedTake {
            start_pos: -96_000,
            ..sound.clone()
        }));
        // A distance between frames that fits nothing sets the reading aside, not the take.
        for hop in [0, 1, usize::MAX] {
            assert!(restores(&SavedTake { hop, ..sound.clone() }), "{hop}");
        }
    }

    /// A demo take saved at the given rate.
    fn saved_at(rate: f32) -> SavedTake {
        let samples = synth_melody(rate, &[(57.0, 0.4, 0.1), (60.0, 0.4, 0.1)], 0.0);
        let shared = Shared::new();
        let buffer = Arc::new(CaptureBuffer::new(rate, 2.0));
        samples.iter().for_each(|&sample| assert!(buffer.push(sample)));
        *shared.capture.lock() = buffer;
        shared.analyze_capture();
        shared.save()
    }

    fn wait_for_restore(shared: &Shared) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while shared.analyzing.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline, "the restore did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The host hands the state over and the take is restored on the plugin's worker thread: whether the
    /// host announces its sample rate before or after the take arrives, a take recorded at
    /// another rate is dropped, and one recorded at that rate stays.
    #[test]
    fn a_take_restored_at_another_rate_than_the_host_is_dropped() {
        let saved = saved_at(44_100.0);
        // The host is already running when the state arrives.
        let shared = Arc::new(Shared::new());
        shared.set_host_rate(48_000.0);
        let worker = Worker::new(shared.clone());
        TakeState(shared.clone(), worker.hand()).set(saved.clone());
        wait_for_restore(&shared);
        assert!(shared.analysis.lock().is_none(), "a take at 44.1 kHz stays at 48 kHz");
        assert!(shared.playback.lock().ranges.is_empty());

        // The host starts while the take is on its way, or once it is there.
        let shared = Arc::new(Shared::new());
        let worker = Worker::new(shared.clone());
        TakeState(shared.clone(), worker.hand()).set(saved.clone());
        shared.set_host_rate(48_000.0);
        wait_for_restore(&shared);
        assert!(shared.analysis.lock().is_none());

        // At the rate of the take, it stays.
        let shared = Arc::new(Shared::new());
        shared.set_host_rate(44_100.0);
        let worker = Worker::new(shared.clone());
        TakeState(shared.clone(), worker.hand()).set(saved.clone());
        shared.set_host_rate(44_100.0);
        wait_for_restore(&shared);
        assert_eq!(
            shared.analysis.lock().as_ref().map(|take| take.sample_rate),
            Some(44_100.0)
        );
    }

    /// Two states handed over one after the other: the last one stays, whichever thread ends first.
    #[test]
    fn the_last_state_handed_over_is_the_one_restored() {
        let (first, second) = (saved_at(44_100.0), saved_at(48_000.0));
        for _ in 0..8 {
            let shared = Arc::new(Shared::new());
            let worker = Worker::new(shared.clone());
            let field = TakeState(shared.clone(), worker.hand());
            field.set(first.clone());
            field.set(second.clone());
            wait_for_restore(&shared);
            assert_eq!(
                shared.analysis.lock().as_ref().map(|take| take.sample_rate),
                Some(48_000.0)
            );
        }
    }

    #[test]
    fn corrections_that_no_longer_match_the_notes_are_dropped() {
        let shared = Shared::new();
        shared.load_demo();
        let mut saved = shared.save();
        saved.shifts = vec![1.0, 2.0];
        let reloaded = Shared::new();
        reloaded.restore(&saved);
        let notes = reloaded.analysis.lock().as_ref().unwrap().notes.len();
        assert_eq!(reloaded.edits.lock().shifts, vec![0.0; notes]);
        assert!(reloaded.playback.lock().ranges.is_empty());
    }

    /// A project saved before the drift and vibrato settings still reloads.
    #[test]
    fn a_state_saved_by_an_older_version_still_loads() {
        use nih_plug::params::persist::deserialize_field;
        let shared = Shared::new();
        shared.load_demo();
        let saved = shared.save();
        let pcm = encode_16_bit(&saved.audio().unwrap()[0]);
        // The notes of the take as it was stored then.
        let notes = crate::analysis::analyze(&decode_16_bit(&pcm).unwrap(), saved.sample_rate, 0)
            .notes
            .len();
        let old_json = format!(
            r#"{{"sample_rate":{},"start_pos":{},"pcm":"{}","shifts":{:?}}}"#,
            saved.sample_rate,
            saved.start_pos,
            pcm,
            vec![0.5f32; notes]
        );
        let old: SavedTake = deserialize_field(&old_json).unwrap();
        assert!(old.drift.is_empty() && old.vibrato.is_empty() && old.notes.is_empty());
        let reloaded = Shared::new();
        reloaded.restore(&old);
        assert_eq!(reloaded.edits.lock().shifts, vec![0.5; notes]);
        assert_eq!(reloaded.edits.lock().drift, vec![1.0; notes]);
        assert_eq!(reloaded.edits.lock().timbre, vec![1.0; notes]);
        assert_eq!(reloaded.edits.lock().breath, vec![1.0; notes]);
        assert_eq!(reloaded.edits.lock().vibrato, vec![1.0; notes]);
        assert_eq!(reloaded.edits.lock().time, vec![0.0; notes]);
    }
}
