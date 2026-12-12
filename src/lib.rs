#![allow(semicolon_in_expressions_from_non_local_macros)] // macro VST3 de nih-plug

//! Tessiture : éditeur de hauteur monophonique. Le plugin capture l'audio pendant la lecture de
//! l'hôte, analyse la hauteur et affiche les notes détectées ; les notes que l'utilisateur déplace
//! sont rejouées transposées, en synchro avec le transport. Le reste de l'audio passe tel quel.

pub mod analysis;
pub mod capture;
mod editor;
pub mod grid;
pub mod i18n;
pub mod persist;
pub mod scale;
pub mod shift;

use capture::{CaptureBuffer, Shared, MAX_CAPTURE_SECONDS};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct Tessiture {
    params: Arc<TessitureParams>,
    shared: Arc<Shared>,
    /// Copie du tampon courant pour le thread audio, qui ne prend jamais de verrou.
    capture: Arc<CaptureBuffer>,
    capturing: bool,
}

#[derive(Params)]
pub struct TessitureParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,
    /// Langue de l'interface (`fr`, `en`) ; vide tant que l'utilisateur n'a pas choisi, auquel
    /// cas on suit la langue du système.
    #[persist = "language"]
    language: Arc<parking_lot::RwLock<String>>,
    /// Gamme sur laquelle les notes sont calées.
    #[persist = "scale"]
    scale: Arc<parking_lot::RwLock<scale::Scale>>,
    /// La prise et ses corrections, sauvegardées avec le projet de l'hôte.
    #[persist = "take"]
    take: persist::TakeState,
    /// Compteur sans effet sur le son. L'interface le fait avancer à chaque modification pour
    /// que l'hôte sache que le projet a changé et propose de le sauvegarder.
    #[id = "revision"]
    pub(crate) revision: IntParam,
}

/// Le compteur de modifications revient à zéro après cette valeur.
pub(crate) const REVISIONS: i32 = 1_000_000;

pub enum Task {
    Analyze,
    /// Recalcule la lecture après un déplacement de note.
    Render,
}

impl Default for Tessiture {
    fn default() -> Self {
        let shared = Arc::new(Shared::new());
        // Pour mettre au point l'interface sans hôte : TESSITURE_DEMO=1 précharge une mélodie,
        // TESSITURE_DEMO=arm arme la prise au démarrage, TESSITURE_DEMO=edit déplace des notes.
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
                    shared.snap_all(&analysis, scale::Scale::default());
                    shared.set_shape(12, 0.0, 0.0);
                    shared.set_shift(2, 3.0);
                    shared.set_shift(7, -2.0);
                    shared.set_time(4, 0.09);
                    shared.set_time(9, -0.07);
                    shared.render();
                }
            }
            Ok(_) => shared.load_demo(),
        }
        // La démo avec notes déplacées montre aussi une gamme (la mineur).
        let demo_scale = match std::env::var("TESSITURE_DEMO").as_deref() {
            Ok("edit") => scale::Scale {
                root: 9,
                kind: scale::ScaleKind::Minor,
            },
            _ => scale::Scale::default(),
        };
        let capture = shared.capture.lock().clone();
        Self {
            params: Arc::new(TessitureParams {
                editor_state: EguiState::from_size(940, 600),
                language: Arc::default(),
                scale: Arc::new(parking_lot::RwLock::new(demo_scale)),
                take: persist::TakeState(shared.clone()),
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
            capturing: false,
        }
    }
}

impl Plugin for Tessiture {
    const NAME: &'static str = "Tessiture";
    const VENDOR: &'static str = "r3dlight";
    const URL: &'static str = "";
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
    type BackgroundTask = Task;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let shared = self.shared.clone();
        Box::new(move |task| match task {
            Task::Analyze => shared.analyze_capture(),
            Task::Render => shared.render(),
        })
    }

    fn editor(&mut self, async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(
            self.params.editor_state.clone(),
            self.shared.clone(),
            self.params.language.clone(),
            async_executor,
            self.params.scale.clone(),
            self.params.clone(),
        )
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        // Le tampon de capture et la prise analysée (qui a pu être rechargée avec le projet) sont
        // gardés tant que la fréquence d'échantillonnage ne change pas.
        let mut current = self.shared.capture.lock();
        if current.sample_rate != buffer_config.sample_rate || current.capacity() == 0 {
            *current = Arc::new(CaptureBuffer::new(buffer_config.sample_rate, MAX_CAPTURE_SECONDS));
        }
        self.capture = current.clone();
        drop(current);
        self.shared.drop_take_unless_at(buffer_config.sample_rate);
        self.capturing = false;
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
        let playing = transport.playing;
        let position = transport.pos_samples().unwrap_or(0);
        self.shared.playing.store(playing, Ordering::Relaxed);
        self.shared.play_pos.store(position, Ordering::Relaxed);
        // Grille de tempo, pour l'afficher et y aimanter les notes décalées dans le temps.
        if let (Some(bpm), Some(beats)) = (transport.tempo, transport.pos_beats()) {
            let seconds = position as f64 / transport.sample_rate as f64;
            let bar = match (transport.time_sig_numerator, transport.time_sig_denominator) {
                (Some(numerator), Some(denominator)) if numerator > 0 && denominator > 0 => {
                    numerator as f64 * 4.0 / denominator as f64
                }
                _ => 4.0,
            };
            self.shared.set_grid(grid::Tempo {
                bpm,
                anchor: beats - seconds * bpm / 60.0,
                bar,
            });
        }

        let armed = self.shared.armed.load(Ordering::Acquire);
        if armed && playing && !self.capturing {
            self.capture.restart(position);
            self.capturing = true;
            self.shared.capturing.store(true, Ordering::Release);
        }

        let mut full = false;
        if self.capturing && armed && playing {
            let channels = buffer.as_slice_immutable();
            let gain = 1.0 / channels.len().max(1) as f32;
            for index in 0..buffer.samples() {
                let mono: f32 = channels.iter().map(|channel| channel[index]).sum();
                if !self.capture.push(mono * gain) {
                    full = true;
                    break;
                }
            }
        }

        // La prise s'arrête avec la lecture, quand on la désarme, ou quand le tampon est plein.
        if self.capturing && (!armed || !playing || full) {
            self.capturing = false;
            self.shared.armed.store(false, Ordering::Release);
            self.shared.analyzing.store(true, Ordering::Release);
            self.shared.capturing.store(false, Ordering::Release);
            context.execute_background(Task::Analyze);
        }

        // Lecture des notes déplacées. Si l'interface est justement en train de remplacer le
        // rendu, ce bloc garde l'entrée telle quelle plutôt que d'attendre le verrou.
        if playing && !self.capturing && !self.shared.listen_original.load(Ordering::Relaxed) {
            if let Some(playback) = self.shared.playback.try_lock() {
                playback.process(position, buffer.as_slice());
            }
        }

        ProcessStatus::Normal
    }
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

nih_export_clap!(Tessiture);
nih_export_vst3!(Tessiture);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// L'état complet du plugin, tel que l'hôte l'enregistre, redonne la prise et les corrections
    /// à une nouvelle instance.
    #[test]
    fn plugin_state_carries_the_take_to_a_new_instance() {
        let first = Tessiture::default();
        first.shared.load_demo();
        let analysis = first.shared.analysis.lock().clone().unwrap();
        first.shared.snap_all(&analysis, scale::Scale::default());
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
            assert!(Instant::now() < deadline, "la prise n'a pas été restaurée");
            std::thread::sleep(Duration::from_millis(10));
        }
        let restored = second.shared.analysis.lock().clone().unwrap();
        assert_eq!(restored.notes, analysis.notes);
        assert_eq!(second.shared.edits.lock().shifts, first.shared.edits.lock().shifts);
        assert!(!second.shared.playback.lock().ranges.is_empty());
        assert_eq!(*second.params.language.read(), "en");
        assert_eq!(*second.params.scale.read(), d_minor);

        // L'hôte active ensuite le plugin : à la même fréquence la prise reste, à une autre elle
        // est abandonnée.
        second.shared.drop_take_unless_at(restored.sample_rate);
        assert!(second.shared.analysis.lock().is_some());
        second.shared.drop_take_unless_at(restored.sample_rate * 2.0);
        assert!(second.shared.analysis.lock().is_none());
        assert!(second.shared.playback.lock().ranges.is_empty());
    }
}
