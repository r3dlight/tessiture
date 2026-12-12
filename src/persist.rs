//! Saving the take and the corrections with the plugin state, hence with the host project.
//!
//! The take is stored as 16-bit PCM. For a reloaded project to find exactly the same notes, the
//! analysis always works on the take as it comes out of that format (see [`quantize`]): the
//! corrections, identified by the index of their note, then land in the right place.

use crate::capture::Shared;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use nih_plug::params::persist::PersistentField;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// What is written to the plugin state. An empty take has an empty `pcm` field.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct SavedTake {
    pub sample_rate: f32,
    /// Transport position (in samples) at the start of the take.
    pub start_pos: i64,
    /// Mono samples, 16-bit little-endian, as base64.
    pub pcm: String,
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
}

fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16
}

fn from_i16(value: i16) -> f32 {
    value as f32 / 32_767.0
}

/// Brings samples to the values they will have after a round trip through saving.
pub fn quantize(samples: &mut [f32]) {
    for sample in samples {
        *sample = from_i16(to_i16(*sample));
    }
}

pub fn encode(samples: &[f32]) -> String {
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|&sample| to_i16(sample).to_le_bytes())
        .collect();
    STANDARD.encode(bytes)
}

/// Returns `None` if the string is not valid base64.
pub fn decode(pcm: &str) -> Option<Vec<f32>> {
    let bytes = STANDARD.decode(pcm).ok()?;
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| from_i16(i16::from_le_bytes(pair)))
            .collect(),
    )
}

/// Persistent field of the plugin: it reads and writes the shared state directly.
pub struct TakeState(pub Arc<Shared>);

impl<'a> PersistentField<'a, SavedTake> for TakeState {
    fn set(&self, saved: SavedTake) {
        // Analysing a long take takes a few seconds: it must not block the host while it loads the
        // project.
        let shared = self.0.clone();
        shared.analyzing.store(true, Ordering::Release);
        std::thread::spawn(move || shared.restore(&saved));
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

    #[test]
    fn pcm_round_trips_and_quantizing_is_stable() {
        let mut samples = vec![0.0, 0.123_456, -0.987_654, 1.0, -1.0, 1.7, -3.0, 1.0e-6];
        quantize(&mut samples);
        assert_eq!(samples[5], 1.0);
        assert_eq!(samples[6], -1.0);
        assert_eq!(decode(&encode(&samples)).unwrap(), samples);
        let mut again = samples.clone();
        quantize(&mut again);
        assert_eq!(again, samples);
        assert!(decode("not base64!").is_none());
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
            pcm: "###".into(),
            ..SavedTake::default()
        };
        shared.restore(&damaged);
        assert!(shared.analysis.lock().is_none());
        assert!(!shared.analyzing.load(Ordering::Acquire));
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
        let notes = saved.shifts.len();
        let old_json = format!(
            r#"{{"sample_rate":{},"start_pos":{},"pcm":"{}","shifts":{:?}}}"#,
            saved.sample_rate,
            saved.start_pos,
            saved.pcm,
            vec![0.5f32; notes]
        );
        let old: SavedTake = deserialize_field(&old_json).unwrap();
        assert!(old.drift.is_empty() && old.vibrato.is_empty() && old.notes.is_empty());
        let reloaded = Shared::new();
        reloaded.restore(&old);
        assert_eq!(reloaded.edits.lock().shifts, vec![0.5; notes]);
        assert_eq!(reloaded.edits.lock().drift, vec![1.0; notes]);
        assert_eq!(reloaded.edits.lock().vibrato, vec![1.0; notes]);
        assert_eq!(reloaded.edits.lock().time, vec![0.0; notes]);
    }
}
