#![allow(semicolon_in_expressions_from_non_local_macros)] // nih-plug's VST3 macro

//! Tessiture: monophonic pitch editor. The plugin captures audio while the host plays, analyses the
//! pitch and shows the detected notes; the notes the user moves are played back transposed, in sync
//! with the transport. The rest of the audio passes through.

pub mod analysis;
pub mod capture;
mod editor;
pub mod grid;
pub mod i18n;
pub mod persist;
pub mod scale;
pub mod shift;
pub mod tract;
pub mod worker;

use capture::{AuditionPlayer, CaptureBuffer, Recorder, Shared, MAX_CAPTURE_SECONDS};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::atomic::Ordering;
use std::sync::Arc;
pub use worker::Task;
use worker::Worker;

pub struct Tessiture {
    params: Arc<TessitureParams>,
    shared: Arc<Shared>,
    /// Copy of the current buffer for the audio thread, which never takes a lock.
    capture: Arc<CaptureBuffer>,
    /// Follows the transport to start and end the take.
    recorder: Recorder,
    /// Plays the note the user clicks or drags, while the transport is stopped.
    audition: AuditionPlayer,
    /// The transport is taken as stopped whatever the host says: only set by a demo mode, where
    /// the standalone build has no transport to stop.
    stopped: bool,
    /// Does the long work. Last, so that it ends after everything that could hand it a task.
    worker: Worker,
}

#[derive(Params)]
pub struct TessitureParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,
    /// Interface language (`fr`, `en`); empty until the user chooses, in which case the system
    /// language is followed.
    #[persist = "language"]
    language: Arc<parking_lot::RwLock<String>>,
    /// Scale the notes snap to.
    #[persist = "scale"]
    scale: Arc<parking_lot::RwLock<scale::Scale>>,
    /// The take and its corrections, saved with the host project.
    #[persist = "take"]
    take: persist::TakeState,
    /// Counter with no effect on the sound. The interface bumps it on every change so that the host
    /// knows the project changed and offers to save it.
    #[id = "revision"]
    pub(crate) revision: IntParam,
}

/// The change counter wraps to zero after this value.
pub(crate) const REVISIONS: i32 = 1_000_000;

impl Default for Tessiture {
    fn default() -> Self {
        let shared = Arc::new(Shared::new());
        let worker = Worker::new(shared.clone());
        // To work on the interface without a host: TESSITURE_DEMO=1 preloads a melody,
        // TESSITURE_DEMO=arm arms the take at startup, TESSITURE_DEMO=edit moves some notes,
        // TESSITURE_DEMO=low takes the melody an octave down and holds the transport stopped, as it
        // is when the take is listened to from the plugin; TESSITURE_DEMO=listen also starts
        // playing it from the plugin.
        match std::env::var("TESSITURE_DEMO").as_deref() {
            Ok("arm") => shared.armed.store(true, Ordering::Release),
            Ok("empty") | Err(_) => {}
            Ok("edit") => {
                shared.load_demo();
                shared.set_grid(grid::Tempo {
                    bpm: 96.0,
                    anchor: 0.0,
                    bar: 4.0,
                });
                let analysis = shared.analysis.lock().clone();
                if let Some(analysis) = analysis {
                    shared.snap_all(&analysis, scale::Scale::default(), 1.0);
                    shared.set_shape(12, 0.0, 0.0);
                    shared.set_shift(2, 3.0);
                    shared.set_shift(7, -2.0);
                    shared.set_time(4, 0.09);
                    shared.set_time(9, -0.07);
                    shared.render();
                }
            }
            // The take moved an octave down: the timbre and the breath settings are live.
            Ok("low" | "listen") => {
                shared.load_demo();
                shared.transpose_all(-12.0);
                shared.render();
            }
            Ok(_) => shared.load_demo(),
        }
        // The demo with moved notes also shows a scale (A minor).
        let demo_scale = match std::env::var("TESSITURE_DEMO").as_deref() {
            Ok("edit") => scale::Scale {
                root: 9,
                kind: scale::ScaleKind::Minor,
            },
            _ => scale::Scale::default(),
        };
        // TESSITURE_SIZE=1400x900 opens the window at another size, to check the layout there.
        let (width, height) = std::env::var("TESSITURE_SIZE")
            .ok()
            .and_then(|size| {
                let (width, height) = size.split_once('x')?;
                Some((width.parse().ok()?, height.parse().ok()?))
            })
            .unwrap_or((940, 600));
        let capture = shared.capture.lock().clone();
        Self {
            params: Arc::new(TessitureParams {
                editor_state: EguiState::from_size(width, height),
                language: Arc::default(),
                scale: Arc::new(parking_lot::RwLock::new(demo_scale)),
                take: persist::TakeState(shared.clone(), worker.hand()),
                revision: IntParam::new(
                    "Revision",
                    0,
                    IntRange::Linear {
                        min: 0,
                        max: REVISIONS - 1,
                    },
                )
                .hide()
                .non_automatable(),
            }),
            shared,
            capture,
            recorder: Recorder::default(),
            audition: AuditionPlayer::default(),
            stopped: matches!(std::env::var("TESSITURE_DEMO").as_deref(), Ok("low" | "listen")),
            worker,
        }
    }
}

impl Plugin for Tessiture {
    const NAME: &'static str = "Tessiture";
    const VENDOR: &'static str = "r3dlight";
    const URL: &'static str = "https://github.com/r3dlight/tessiture";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    type SysExMessage = ();
    /// The end of a take, seen from the audio thread: the only task that goes through the host.
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        // Passed on to the plugin's own thread, so that the long tasks run one at a time.
        let hand = self.worker.hand();
        Box::new(move |()| {
            hand.run(Task::Analyze);
        })
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        // The host's executor holds this instance: kept by the interface, it would keep the
        // instance alive after the host destroyed it. See the `worker` module.
        editor::create(
            self.params.editor_state.clone(),
            self.shared.clone(),
            self.params.language.clone(),
            self.worker.hand(),
            self.params.scale.clone(),
            self.params.clone(),
        )
    }

    fn initialize(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        // The capture buffer and the analysed take (which may have been reloaded with the project)
        // are kept as long as the sample rate does not change.
        // A stereo track is captured channel by channel, so that a corrected note keeps its place
        // in the stereo image.
        let channels = audio_io_layout
            .main_input_channels
            .map_or(1, |count| count.get() as usize);
        let mut current = self.shared.capture.lock();
        if current.sample_rate != buffer_config.sample_rate
            || current.capacity() == 0
            || current.channels() != channels.clamp(1, 2)
        {
            *current = Arc::new(CaptureBuffer::with_channels(
                buffer_config.sample_rate,
                MAX_CAPTURE_SECONDS,
                channels,
            ));
        }
        self.capture = current.clone();
        drop(current);
        self.shared.set_host_rate(buffer_config.sample_rate);
        self.recorder.reset();
        self.shared.capturing.store(false, Ordering::Release);
        true
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let transport = context.transport();
        let rolling = transport.playing && !self.stopped;
        // The position is read whether the host plays or not: the tempo grid is drawn and snapped
        // to while the transport is stopped too.
        let located = transport.pos_samples();
        // Where this block starts in the song. A host that plays without saying where it is gets
        // its input back untouched: a take can neither be captured nor played back in its place
        // without a position.
        let position = located.filter(|_| rolling);
        self.shared.playing.store(rolling, Ordering::Relaxed);
        if let Some(position) = position {
            self.shared.play_pos.store(position, Ordering::Relaxed);
        }
        if let Some(grid) = tempo_grid(
            transport.tempo,
            transport.pos_beats(),
            located,
            transport.sample_rate,
            (transport.time_sig_numerator, transport.time_sig_denominator),
        ) {
            self.shared.set_grid(grid);
        }

        // The take starts with playback once armed. It stops with playback, when it is disarmed,
        // when the buffer is full, or when the transport jumps.
        let armed = self.shared.armed.load(Ordering::Acquire);
        let was_capturing = self.recorder.is_active();
        let ended = {
            let channels = buffer.as_slice_immutable();
            match (channels.first(), channels.last()) {
                (Some(left), Some(right)) => self.recorder.block(&self.capture, armed, position, left, right),
                _ => false,
            }
        };
        if self.recorder.is_active() && !was_capturing {
            self.shared.capturing.store(true, Ordering::Release);
            // What was said about the capture before this one no longer holds.
            self.shared.set_notice(capture::Notice::None);
        }
        if ended {
            self.shared.jumped.store(self.recorder.jumped(), Ordering::Release);
            self.shared.armed.store(false, Ordering::Release);
            self.shared.analyzing.store(true, Ordering::Release);
            self.shared.capturing.store(false, Ordering::Release);
            context.execute_background(());
        }

        // Playback of the moved notes. If the interface happens to be replacing the rendering, this
        // block keeps the input as it is rather than wait for the lock.
        if let Some(position) = position.filter(|_| !self.recorder.is_active() && !ended) {
            if !self.shared.listen_original.load(Ordering::Relaxed) {
                if let Some(playback) = self.shared.playback.try_lock() {
                    playback.process(position, buffer.as_slice());
                }
            }
        }

        // The note clicked or dragged in the interface, on top of whatever passes through.
        if let Some(audition) = self.shared.audition.try_lock() {
            let heard = self
                .audition
                .process(&audition, rolling || self.recorder.is_active(), buffer.as_slice());
            // Where the take is being played from the plugin itself, for the interface.
            self.shared
                .listen_pos
                .store(heard.map_or(-1, |position| position as i64), Ordering::Relaxed);
        }

        // With a take loaded, the host must keep calling even when the input is silent and the
        // transport stopped: a clicked note has to be heard at once.
        let has_take = self
            .shared
            .analysis
            .try_lock()
            .is_none_or(|analysis| analysis.is_some());
        if has_take {
            ProcessStatus::KeepAlive
        } else {
            ProcessStatus::Normal
        }
    }
}

/// The host's tempo grid, from what its transport says: the tempo, the position in quarter notes
/// and the same position in samples. It does not depend on the host playing: a stopped transport
/// has a tempo and a position as well, and the grid is needed to place notes before playback is
/// ever started. `None` if the host gives no tempo or no position.
fn tempo_grid(
    tempo: Option<f64>,
    beats: Option<f64>,
    samples: Option<i64>,
    sample_rate: f32,
    signature: (Option<i32>, Option<i32>),
) -> Option<grid::Tempo> {
    let (bpm, beats, samples) = (tempo?, beats?, samples?);
    let seconds = samples as f64 / sample_rate as f64;
    let bar = match signature {
        (Some(numerator), Some(denominator)) if numerator > 0 && denominator > 0 => {
            numerator as f64 * 4.0 / denominator as f64
        }
        _ => 4.0,
    };
    Some(grid::Tempo {
        bpm,
        anchor: beats - seconds * bpm / 60.0,
        bar,
    })
}

impl ClapPlugin for Tessiture {
    const CLAP_ID: &'static str = "org.r3dlight.tessiture";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Monophonic pitch editor: captures, analyses and displays the notes of a take");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::PitchCorrection,
        ClapFeature::Analyzer,
        ClapFeature::Stereo,
        ClapFeature::Mono,
    ];
}

impl Vst3Plugin for Tessiture {
    const VST3_CLASS_ID: [u8; 16] = *b"TessiturePitchEd";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::PitchShift];
}

// Left out when the crate is used as a library by a program that holds several plugins: each
// would otherwise define the same entry points.
#[cfg(feature = "export")]
nih_export_clap!(Tessiture);
#[cfg(feature = "export")]
nih_export_vst3!(Tessiture);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The full plugin state, as the host saves it, gives the take and the corrections back to a
    /// new instance.
    #[test]
    fn plugin_state_carries_the_take_to_a_new_instance() {
        let first = Tessiture::default();
        first.shared.load_demo();
        let analysis = first.shared.analysis.lock().clone().unwrap();
        first.shared.snap_all(&analysis, scale::Scale::default(), 1.0);
        first.shared.set_shift(3, -1.0);
        *first.params.language.write() = "en".to_owned();
        let d_minor = scale::Scale {
            root: 2,
            kind: scale::ScaleKind::Minor,
        };
        *first.params.scale.write() = d_minor;
        let state = first.params.serialize_fields();
        assert!(state.contains_key("take") && state.contains_key("language"));

        let second = Tessiture::default();
        second.params.deserialize_fields(&state);
        let deadline = Instant::now() + Duration::from_secs(20);
        while second.shared.analysis.lock().is_none() || second.shared.analyzing.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "the take was not restored");
            std::thread::sleep(Duration::from_millis(10));
        }
        let restored = second.shared.analysis.lock().clone().unwrap();
        assert_eq!(restored.notes, analysis.notes);
        assert_eq!(second.shared.edits.lock().shifts, first.shared.edits.lock().shifts);
        assert!(!second.shared.playback.lock().ranges.is_empty());
        assert_eq!(*second.params.language.read(), "en");
        assert_eq!(*second.params.scale.read(), d_minor);

        // The host then activates the plugin: at the same rate the take stays, at another one it is
        // dropped.
        second.shared.drop_take_unless_at(restored.sample_rate);
        assert!(second.shared.analysis.lock().is_some());
        second.shared.drop_take_unless_at(restored.sample_rate * 2.0);
        assert!(second.shared.analysis.lock().is_none());
        assert!(second.shared.playback.lock().ranges.is_empty());
    }

    /// The grid does not wait for playback: a stopped transport gives it as well, and a host that
    /// gives no tempo or no position gives none.
    #[test]
    fn the_tempo_grid_is_known_while_the_transport_is_stopped() {
        // Stopped at bar 3 of a song at 120 bpm in 3/4: 6 quarter notes, 3 seconds in.
        let grid = tempo_grid(Some(120.0), Some(6.0), Some(144_000), 48_000.0, (Some(3), Some(4)));
        assert_eq!(
            grid,
            Some(grid::Tempo {
                bpm: 120.0,
                anchor: 0.0,
                bar: 3.0
            })
        );
        assert_eq!(tempo_grid(None, Some(6.0), Some(144_000), 48_000.0, (None, None)), None);
        assert_eq!(tempo_grid(Some(120.0), Some(6.0), None, 48_000.0, (None, None)), None);
        // Without a time signature, four beats to the bar.
        let plain = tempo_grid(Some(90.0), Some(0.0), Some(0), 44_100.0, (None, Some(0)));
        assert_eq!(plain.map(|grid| grid.bar), Some(4.0));
    }
}
