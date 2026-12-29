//! Interface: toolbar, piano roll of the analysed take, overview and help bar.

use crate::analysis::{Analysis, Note};
use crate::capture::{CaptureBuffer, Notice, Shared};
use crate::grid::Tempo;
use crate::i18n::{Lang, Strings};
use crate::scale::{Scale, ScaleKind};
use crate::shift::{self, NoteEdit, TimeMap, MAX_SHIFT, MAX_TIME_SHIFT, MAX_TONE};
use crate::{Task, TessitureParams, REVISIONS};
use nih_plug::prelude::Editor;
use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2,
};
use nih_plug_egui::resizable_window::ResizableWindow;
use nih_plug_egui::{create_egui_editor, EguiState};
use parking_lot::RwLock;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const TOOLBAR: f32 = 44.0;
const EDIT_BAR: f32 = 40.0;
const SHAPE_BAR: f32 = 38.0;
const GUTTER: f32 = 52.0;
const RULER: f32 = 22.0;
const OVERVIEW: f32 = 46.0;
const HINTS: f32 = 24.0;
/// Side of the corner that is dragged to resize the window.
const GRIP: f32 = 22.0;
/// The window is never made smaller than this.
const MIN_SIZE: Vec2 = vec2(940.0, 420.0);

const PANEL: Color32 = Color32::from_rgb(30, 32, 38);
const BACKGROUND: Color32 = Color32::from_rgb(22, 24, 29);
const ROW_WHITE: Color32 = Color32::from_rgb(39, 42, 50);
const ROW_BLACK: Color32 = Color32::from_rgb(32, 34, 41);
/// Semitones outside the chosen scale.
const ROW_OUTSIDE: Color32 = Color32::from_rgb(25, 27, 32);
const GRID: Color32 = Color32::from_rgb(50, 54, 64);
const GRID_STRONG: Color32 = Color32::from_rgb(74, 80, 94);
const GRID_BEAT: Color32 = Color32::from_rgb(60, 65, 77);
const GRID_FAINT: Color32 = Color32::from_rgb(42, 45, 54);
/// Minimum gap, in pixels, between two lines of the tempo grid.
const GRID_SPACING: f64 = 14.0;
const KEY_WHITE: Color32 = Color32::from_rgb(168, 173, 185);
const KEY_HOVER: Color32 = Color32::from_rgb(120, 205, 255);
const KEY_BLACK: Color32 = Color32::from_rgb(44, 47, 56);
const TEXT_DIM: Color32 = Color32::from_rgb(138, 146, 163);
const TEXT: Color32 = Color32::from_rgb(226, 230, 238);
const BUTTON: Color32 = Color32::from_rgb(52, 56, 67);
const BUTTON_HOVER: Color32 = Color32::from_rgb(66, 71, 85);
const GHOST: Color32 = Color32::from_rgb(112, 119, 136);
const CURVE: Color32 = Color32::from_rgb(255, 250, 236);
const PLAYHEAD: Color32 = Color32::from_rgb(120, 205, 255);
const RECORD: Color32 = Color32::from_rgb(226, 62, 62);
const ACCENT: Color32 = Color32::from_rgb(120, 205, 255);
/// Colour of a note according to its tuning: in tune, slightly off, out of tune.
const IN_TUNE: Color32 = Color32::from_rgb(84, 196, 152);
const NEARLY: Color32 = Color32::from_rgb(238, 178, 66);
const OUT_OF_TUNE: Color32 = Color32::from_rgb(236, 98, 86);

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

/// Distance in cents between a pitch and the nearest semitone.
fn cents_off(pitch: f32) -> f32 {
    (pitch - pitch.round()) * 100.0
}

fn tuning_color(pitch: f32) -> Color32 {
    let off = cents_off(pitch).abs();
    if off < 25.0 {
        mix(IN_TUNE, NEARLY, (off - 8.0) / 17.0)
    } else {
        mix(NEARLY, OUT_OF_TUNE, (off - 25.0) / 15.0)
    }
}

/// Part of the take visible on screen.
#[derive(Clone, Copy)]
struct View {
    /// Time (s) at the left edge and visible duration.
    t0: f32,
    t_span: f32,
    /// Pitch (MIDI note) at the bottom edge and number of visible semitones.
    p0: f32,
    p_span: f32,
}

impl View {
    const DEFAULT: Self = Self {
        t0: -0.2,
        t_span: 10.0,
        p0: 47.5,
        p_span: 25.0,
    };

    /// The whole take, framed on its notes where they are heard: a take transposed by an octave
    /// is shown an octave away.
    fn fit(analysis: &Analysis, shifts: &[f32]) -> Self {
        let duration = analysis.duration().max(0.5);
        let (lo, hi) = note_range(analysis, shifts).unwrap_or((54.0, 66.0));
        let p_span = (hi - lo + 7.0).max(15.0);
        Self {
            t0: -0.02 * duration,
            t_span: 1.04 * duration,
            p0: (lo + hi) / 2.0 - p_span / 2.0,
            p_span,
        }
    }

    fn x(&self, area: Rect, t: f32) -> f32 {
        area.left() + (t - self.t0) / self.t_span * area.width()
    }

    fn y(&self, area: Rect, pitch: f32) -> f32 {
        area.bottom() - (pitch - self.p0) / self.p_span * area.height()
    }

    fn time_at(&self, area: Rect, x: f32) -> f32 {
        self.t0 + (x - area.left()) / area.width() * self.t_span
    }

    fn pitch_at(&self, area: Rect, y: f32) -> f32 {
        self.p0 + (area.bottom() - y) / area.height() * self.p_span
    }

    fn zoom_time(&mut self, factor: f32, anchor: f32) {
        let ratio = (anchor - self.t0) / self.t_span;
        self.t_span /= factor;
        self.t0 = anchor - ratio * self.t_span;
    }

    fn zoom_pitch(&mut self, factor: f32, anchor: f32) {
        let ratio = (anchor - self.p0) / self.p_span;
        self.p_span = (self.p_span / factor).clamp(6.0, 60.0);
        self.p0 = anchor - ratio * self.p_span;
    }

    fn clamp(&mut self, duration: f32) {
        let duration = duration.max(1.0);
        self.t_span = self.t_span.clamp(0.1, duration * 1.25);
        self.p_span = self.p_span.clamp(6.0, 60.0);
        let margin = 0.1 * self.t_span;
        self.t0 = self.t0.clamp(-margin, (duration + margin - self.t_span).max(-margin));
        self.p0 = self.p0.clamp(11.5, 108.5 - self.p_span);
    }
}

/// Range of the notes where they are heard, each moved by its transposition, or failing that, of
/// the pitch curve.
fn note_range(analysis: &Analysis, shifts: &[f32]) -> Option<(f32, f32)> {
    let mut pitches = analysis
        .notes
        .iter()
        .enumerate()
        .map(|(index, note)| note.pitch + shifts.get(index).copied().unwrap_or(0.0));
    let first = pitches.next()?;
    Some(pitches.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)))).or_else(|| analysis.pitch_range())
}

/// Envelope of the take being recorded, computed on the fly to draw it during the capture.
#[derive(Default)]
struct LiveEnvelope {
    peaks: Vec<f32>,
    chunk: usize,
}

impl LiveEnvelope {
    fn update(&mut self, capture: &CaptureBuffer) {
        let chunk = ((capture.sample_rate * 0.02) as usize).max(1);
        let complete = capture.len() / chunk;
        if chunk != self.chunk || complete < self.peaks.len() {
            self.peaks.clear();
            self.chunk = chunk;
        }
        for index in self.peaks.len()..complete {
            self.peaks.push(capture.peak(index * chunk, (index + 1) * chunk));
        }
    }
}

struct State {
    shared: Arc<Shared>,
    view: View,
    /// The analysis the view was framed for, to reframe on every new take.
    framed: Option<Arc<Analysis>>,
    live: LiveEnvelope,
    /// Language setting saved with the plugin state, and the matching texts.
    language: Arc<RwLock<String>>,
    text: &'static Strings,
    /// Hands a task to the plugin's worker, which runs it off the audio and interface threads.
    run: Arc<dyn Fn(Task) + Send + Sync>,
    /// Scale the notes snap to, saved with the plugin state.
    scale: Arc<RwLock<Scale>>,
    /// Note being dragged with the mouse.
    drag: Option<NoteDrag>,
    /// Note the drift and vibrato settings act on; all of them if none.
    selected: Option<usize>,
    /// A drift or vibrato adjustment is in progress and waits to be rendered.
    shaping: bool,
    /// How far "Correct all" and "Quantize" go, in percent.
    snap_strength: f32,
    quantize_strength: f32,
    /// Note and frame targeted by the last right-click, for the menu.
    menu: Option<(usize, usize)>,
    /// Counter whose only role is to tell the host that the project changed.
    revision: Arc<TessitureParams>,
    /// Something changed since the last signal to the host.
    changed: std::sync::atomic::AtomicBool,
    /// A capture was seen running: the next analysis is a new take.
    captured: bool,
    /// Where the playhead is, in seconds of the take as it is heard, and whether it is moving.
    cursor: f32,
    moving: bool,
    /// The take is being played from the plugin itself, and the audio thread was seen doing so.
    listening: bool,
    listen_seen: bool,
    /// Place last asked for, and when: the audio thread takes a moment to get there, and what it
    /// reports until then is where it was.
    seek: Option<(f32, f64)>,
    /// What the help bar says instead of the position, when the pointer is over the ruler.
    hint: Option<&'static str>,
    /// The playhead is being dragged: the place last asked for during the gesture, and when.
    seeking: Option<(f32, f64)>,
    /// Since when a rendering has been pending, and whether the top bar says so: only once it
    /// has lasted long enough to be noticed.
    computing_since: Option<f64>,
    computing: bool,
    /// What is being said about the last capture, and since when; see [`NOTICE_SECONDS`].
    notice: Option<(Notice, f64)>,
    /// The time map last built, with the analysis and the edits it was built for.
    map: Option<(Arc<Analysis>, Vec<NoteEdit>, Arc<TimeMap>)>,
    /// What was on screen when the interface last asked to be drawn, and when; see [`repaint`].
    shown: Option<Shown>,
    drawn_at: f64,
    /// Something changed that must be drawn, whatever the rest says.
    redraw: std::sync::atomic::AtomicBool,
}

/// How long the top bar says what came of a capture that was cut by a jump of the transport or
/// too short to be a take, before it goes back to the state of the take.
const NOTICE_SECONDS: f64 = 8.0;

/// A rendering that takes less than this is not announced: the words would only flash by.
const COMPUTING_NOTICE_SECONDS: f64 = 0.15;

struct NoteDrag {
    note: usize,
    /// Transposition of the note and pitch under the pointer when the gesture started.
    origin: f32,
    grabbed_at: f32,
    /// Time offset of the note and pointer position when the gesture started.
    origin_time: f32,
    pressed: Pos2,
    /// Transposition last played, and when, so that a free drag does not restart the note on
    /// every frame.
    heard: f32,
    heard_at: f64,
    /// Direction of the gesture, set by its first movement: a note is either transposed or shifted
    /// in time, not both at once.
    axis: Option<DragAxis>,
}

#[derive(Clone, Copy, PartialEq)]
enum DragAxis {
    Pitch,
    Time,
}

impl State {
    fn new(
        shared: Arc<Shared>,
        language: Arc<RwLock<String>>,
        run: Arc<dyn Fn(Task) + Send + Sync>,
        scale: Arc<RwLock<Scale>>,
        params: Arc<TessitureParams>,
    ) -> Self {
        Self {
            shared,
            view: View::DEFAULT,
            framed: None,
            live: LiveEnvelope::default(),
            language,
            text: Lang::system().strings(),
            run,
            scale,
            drag: None,
            selected: None,
            shaping: false,
            snap_strength: 100.0,
            quantize_strength: 100.0,
            menu: None,
            revision: params,
            changed: std::sync::atomic::AtomicBool::new(false),
            captured: false,
            cursor: 0.0,
            moving: false,
            listening: false,
            listen_seen: false,
            seek: None,
            hint: None,
            seeking: None,
            computing_since: None,
            computing: false,
            notice: None,
            map: None,
            shown: None,
            drawn_at: f64::NEG_INFINITY,
            redraw: std::sync::atomic::AtomicBool::new(true),
        }
    }

    /// Current transpositions, one per note of the analysis.
    fn shifts(&self, analysis: &Analysis) -> Vec<f32> {
        let mut shifts = self.shared.edits.lock().shifts.clone();
        shifts.resize(analysis.notes.len(), 0.0);
        shifts
    }

    /// Full edit of each note (transposition, drift, vibrato, time offset).
    fn note_edits(&self, analysis: &Analysis) -> Vec<NoteEdit> {
        let edits = self.shared.edits.lock();
        (0..analysis.notes.len()).map(|index| edits.note(index)).collect()
    }

    /// Where each instant of the take ends up once the notes are shifted in time. The map is
    /// only built again when the notes or their edits changed: several parts of the interface
    /// ask for it on every frame.
    fn time_map(&mut self, analysis: &Arc<Analysis>) -> Arc<TimeMap> {
        let edits = self.note_edits(analysis);
        if let Some((take, with, map)) = &self.map {
            if Arc::ptr_eq(take, analysis) && *with == edits {
                return map.clone();
            }
        }
        let map = Arc::new(TimeMap::new(analysis, &edits));
        self.map = Some((analysis.clone(), edits, map.clone()));
        map
    }

    /// The host's tempo grid, expressed in take time.
    fn grid(&self, analysis: &Analysis) -> Option<Tempo> {
        let grid = self.shared.grid()?;
        let start = analysis.start_pos as f64 / analysis.sample_rate as f64;
        Some(Tempo {
            anchor: grid.beats_at(start),
            ..grid
        })
    }

    /// Plays a note alone, as it sounds now. Only while the transport is stopped: during playback
    /// the note is already heard in its place.
    fn audition(&self, note: usize) {
        // Nor while the take is played from the plugin: it would be cut short.
        if !self.shared.playing.load(Ordering::Relaxed) && !self.listening {
            self.shared.request_audition(note);
            (self.run)(Task::Audition);
        }
    }

    /// Asks for the playback to be recomputed after a change.
    fn render(&self) {
        self.changed.store(true, Ordering::Relaxed);
        self.redraw.store(true, Ordering::Relaxed);
        self.shared.request_render();
        (self.run)(Task::Render);
        self.resume();
    }

    /// Goes back to the state before the last change, a cleared take included.
    fn undo(&mut self) {
        if self.shared.undo() {
            self.render();
        }
    }

    /// Does again the change that was last undone.
    fn redo(&mut self) {
        if self.shared.redo() {
            self.render();
        }
    }

    /// If the take is being played from the plugin, makes it go on with what is heard now.
    fn resume(&self) {
        if self.listening {
            self.shared.request_resume();
            (self.run)(Task::Audition);
        }
    }

    /// Plays the take from the plugin itself, from `seconds` on, while the transport is stopped.
    fn listen_from(&mut self, analysis: &Analysis, seconds: f32, now: f64) {
        if self.shared.playing.load(Ordering::Relaxed) {
            return;
        }
        let seconds = seconds.clamp(0.0, analysis.duration());
        self.cursor = seconds;
        self.listening = true;
        self.seek = Some((seconds, now));
        self.shared.request_listen((seconds * analysis.sample_rate) as usize);
        (self.run)(Task::Audition);
    }

    /// Starts or stops playing the take from the plugin, as the Listen button does. Does nothing
    /// while the host plays or a take is being captured.
    fn toggle_listen(&mut self, analysis: &Analysis, now: f64) {
        if self.shared.playing.load(Ordering::Relaxed) || self.shared.capturing.load(Ordering::Acquire) {
            return;
        }
        if self.listening {
            self.stop_listening();
        } else {
            // From the end, there is nothing left to hear: start over.
            let from = if self.cursor > analysis.duration() - 0.05 {
                0.0
            } else {
                self.cursor
            };
            self.listen_from(analysis, from, now);
        }
    }

    /// Puts a note back as it was sung: one undo step, then a new rendering.
    fn restore_note(&mut self, index: usize) {
        let shared = self.shared.clone();
        shared.push_undo();
        shared.set_shift(index, 0.0);
        shared.set_shape(index, 1.0, 1.0);
        shared.set_tone(index, 1.0, 1.0);
        shared.set_time(index, 0.0);
        shared.discard_unchanged_undo();
        self.render();
    }

    /// Moves a note one step up or down: to the next note of the scale, or by a plain semitone
    /// when `free`, as far as a note can go. One undo step, and the note is heard where it lands.
    fn nudge(&mut self, analysis: &Analysis, index: usize, up: bool, free: bool) {
        let Some(note) = analysis.notes.get(index) else {
            return;
        };
        let heard = note.pitch + self.shared.edits.lock().note(index).shift;
        let scale = *self.scale.read();
        let target = if free {
            heard + if up { 1.0 } else { -1.0 }
        } else {
            // The first note of the scale past where the note is heard; a note that is all but
            // on one goes to the next.
            let mut midi = if up {
                (heard + 0.01).floor() as i32 + 1
            } else {
                (heard - 0.01).ceil() as i32 - 1
            };
            for _ in 0..12 {
                if scale.contains(midi) {
                    break;
                }
                midi += if up { 1 } else { -1 };
            }
            midi as f32
        };
        let shift = target - note.pitch;
        if shift.abs() > MAX_SHIFT + 1.0e-4 {
            return;
        }
        self.shared.push_undo();
        self.shared.set_shift(index, shift);
        self.shared.discard_unchanged_undo();
        self.render();
        self.audition(index);
    }

    /// Selects the note before or after the selected one (the first or the last one when none
    /// is), brings it into view and plays it.
    fn select_neighbour(&mut self, analysis: &Arc<Analysis>, forward: bool) {
        let count = analysis.notes.len();
        if count == 0 {
            return;
        }
        let index = match (self.selected.filter(|&index| index < count), forward) {
            (Some(index), true) => (index + 1).min(count - 1),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => count - 1,
        };
        self.selected = Some(index);
        let note = &analysis.notes[index];
        let map = self.time_map(analysis);
        let heard = |frame: usize| map.forward_seconds(analysis.sample_rate, analysis.frame_time(frame));
        let (start, end) = (heard(note.start), heard(note.end));
        if start < self.view.t0 || end > self.view.t0 + self.view.t_span {
            self.view.t0 = (start + end) / 2.0 - self.view.t_span / 2.0;
            self.view.clamp(analysis.duration());
        }
        let pitch = note.pitch + self.shared.edits.lock().note(index).shift;
        if pitch < self.view.p0 + 1.0 || pitch > self.view.p0 + self.view.p_span - 1.0 {
            self.view.p0 = pitch - self.view.p_span / 2.0;
            self.view.clamp(analysis.duration());
        }
        self.audition(index);
    }

    /// Lets go of the note being dragged, if any, when the gesture cannot go on: the take was
    /// replaced, a capture started, or the note is no longer there. The undo step taken when the
    /// gesture started is given back if nothing was moved, as it is when the button is released.
    fn let_go(&mut self) {
        if self.drag.take().is_some() {
            self.shared.discard_unchanged_undo();
        }
    }

    fn stop_listening(&mut self) {
        if self.listening {
            self.shared.stop_audition();
        }
        self.listening = false;
        self.listen_seen = false;
        self.seek = None;
    }

    /// Puts the playhead where the plugin plays the take, unless the user is holding it.
    fn place(&mut self, seconds: f32) {
        if self.seeking.is_none() {
            self.cursor = seconds;
        }
    }

    /// Puts the playhead where the take is being played: by the host, or else by the plugin.
    fn track_playhead(&mut self, analysis: &Analysis, now: f64) {
        let (rate, duration) = (analysis.sample_rate, analysis.duration());
        self.moving = false;
        if self.shared.playing.load(Ordering::Relaxed) {
            // The host plays: it leads, and the audio thread has already silenced the plugin.
            (self.listening, self.listen_seen, self.seek) = (false, false, None);
            let position = self.shared.play_pos.load(Ordering::Relaxed) - analysis.start_pos;
            let seconds = position as f32 / rate;
            self.moving = (0.0..=duration).contains(&seconds);
            self.cursor = seconds.clamp(0.0, duration);
            return;
        }
        let heard = usize::try_from(self.shared.listen_pos.load(Ordering::Relaxed))
            .ok()
            .map(|position| position as f32 / rate);
        if !self.listening {
            return;
        }
        match (self.seek, heard) {
            // Still on its way to the place asked for: what plays, if anything, is the old place.
            (Some((target, at)), Some(seconds)) => {
                let expected = target + (now - at) as f32;
                if (target - 0.05..=expected + 0.1).contains(&seconds) {
                    self.seek = None;
                    self.listen_seen = true;
                    self.place(seconds);
                }
                self.moving = true;
            }
            // Nothing plays any more, where something did: the place asked for was the end.
            (Some((_, at)), None) => {
                if self.listen_seen && now - at > 0.5 {
                    self.stop_listening();
                }
            }
            (None, Some(seconds)) => {
                self.listen_seen = true;
                self.place(seconds);
                self.moving = true;
            }
            // The take was played to its end, or a note was clicked meanwhile.
            (None, None) => {
                if self.listen_seen {
                    (self.listening, self.listen_seen) = (false, false);
                }
            }
        }
    }
}

pub fn create(
    egui_state: Arc<EguiState>,
    shared: Arc<Shared>,
    language: Arc<RwLock<String>>,
    hand: crate::worker::Hand,
    scale: Arc<RwLock<Scale>>,
    params: Arc<TessitureParams>,
) -> Option<Box<dyn Editor>> {
    let window_state = egui_state.clone();
    create_egui_editor(
        egui_state,
        State::new(
            shared,
            language,
            Arc::new(move |task| {
                hand.run(task);
            }),
            scale,
            params,
        ),
        |ctx, _| theme(ctx),
        move |ctx, setter, state| {
            window(ctx, window_state.as_ref(), state);
            // The host does not know that the take and the corrections are part of the plugin
            // state: a hidden parameter is bumped so that it considers the project modified.
            if state.changed.swap(false, Ordering::Relaxed) {
                let revision = &state.revision.revision;
                setter.begin_set_parameter(revision);
                setter.set_parameter(revision, (revision.value() + 1) % REVISIONS);
                setter.end_set_parameter(revision);
            }
            repaint(ctx, state);
        },
    )
}

/// How often the interface is drawn again while nothing moves, in seconds: a safety net for a
/// change that none of the signs below would catch.
const IDLE_REPAINT_SECONDS: f64 = 0.5;

/// What the interface showed of the state shared with the other threads when it was last drawn:
/// a change in any of it is a reason to draw again.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    take: usize,
    notes: usize,
    armed: bool,
    capturing: bool,
    analyzing: bool,
    computing: bool,
    notice: bool,
    playing: bool,
    cursor: u32,
    grid: Option<Tempo>,
}

/// Asks for the interface to be drawn again, but only when there is something new to see: the
/// take being recorded, the playhead, a correction being computed and a gesture in progress move
/// on every frame, and whatever another thread changed shows once. The rest of the time the
/// window is left alone (egui draws it again by itself when the pointer or the keyboard is used),
/// instead of being painted sixty times per second for as long as it is open.
fn repaint(context: &egui::Context, state: &mut State) {
    let shared = &state.shared;
    let now = context.input(|input| input.time);
    let (take, notes) = shared
        .analysis
        .lock()
        .as_ref()
        .map_or((0, 0), |take| (Arc::as_ptr(take) as usize, take.notes.len()));
    let shown = Shown {
        take,
        notes,
        armed: shared.armed.load(Ordering::Acquire),
        capturing: shared.capturing.load(Ordering::Acquire),
        analyzing: shared.analyzing.load(Ordering::Acquire),
        computing: state.computing_since.is_some(),
        notice: state.notice.is_some(),
        playing: shared.playing.load(Ordering::Relaxed),
        cursor: state.cursor.to_bits(),
        grid: shared.grid(),
    };
    let moving = shown.capturing
        || shown.analyzing
        || shown.computing
        || state.moving
        || state.listening
        || state.shaping
        || state.drag.is_some()
        || state.seeking.is_some();
    let changed = state.shown != Some(shown) || state.redraw.swap(false, Ordering::Relaxed);
    state.shown = Some(shown);
    if moving || changed || now - state.drawn_at >= IDLE_REPAINT_SECONDS {
        state.drawn_at = now;
        context.request_repaint();
    }
}

/// The colours and sizes of the interface.
fn theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = Color32::from_rgb(38, 41, 50);
    visuals.slider_trailing_fill = true;
    visuals.resize_corner_size = GRIP;
    visuals.selection.bg_fill = Color32::from_rgb(62, 128, 172);
    visuals.selection.stroke = stroke(1.0, TEXT);
    let radius = egui::CornerRadius::same(6);
    visuals.widgets.inactive.weak_bg_fill = BUTTON;
    visuals.widgets.inactive.bg_fill = BUTTON;
    visuals.widgets.hovered.weak_bg_fill = BUTTON_HOVER;
    visuals.widgets.hovered.bg_fill = BUTTON_HOVER;
    visuals.widgets.active.weak_bg_fill = BUTTON_HOVER;
    visuals.widgets.open.weak_bg_fill = BUTTON_HOVER;
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = radius;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke.color = TEXT;
    }
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| style.spacing.interact_size.y = 26.0);
}

/// The interface in a window that is resized by dragging its bottom right corner. The host is
/// asked for the new size: its own window borders cannot resize a plugin built on nih-plug.
fn window(context: &egui::Context, egui_state: &EguiState, state: &mut State) {
    ResizableWindow::new("tessiture")
        .min_size(MIN_SIZE)
        .show(context, egui_state, |ui| {
            frame(ui, state);
            // The corner draws its own grip in `frame`: the stock lines are silenced.
            let widgets = &mut ui.style_mut().visuals.widgets;
            for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
                widget.fg_stroke = Stroke::NONE;
            }
        });
}

/// The corner that is dragged to resize the window.
fn grip_rect(full: Rect) -> Rect {
    Rect::from_min_max(full.max - Vec2::splat(GRIP), full.max)
}

/// Draws the resizing grip: a triangle of dots in the corner, brighter under the pointer.
fn grip(ui: &egui::Ui, rect: Rect, hovered: bool) {
    let painter = ui.painter_at(rect);
    let color = if hovered { TEXT } else { TEXT_DIM };
    let step = 5.0;
    // The dots fill the triangle against the corner: three along the bottom, one at the top.
    for across in 0..3 {
        for up in 0..3 - across {
            let from_corner = vec2(6.0 + across as f32 * step, 6.0 + up as f32 * step);
            painter.circle_filled(rect.max - from_corner, 1.5, color);
        }
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
}

/// Draws the whole interface for one frame, and acts on what the user did since the last one.
fn frame(ui: &mut egui::Ui, state: &mut State) {
    let analysis = state.shared.analysis.lock().clone();
    state.text = Lang::from_setting(&state.language.read()).strings();
    let full = ui.max_rect();
    let (toolbar_rect, rest) = full.split_top_bottom_at_y(full.top() + TOOLBAR);
    let (edit_rect, rest) = rest.split_top_bottom_at_y(rest.top() + EDIT_BAR);
    let (shape_rect, rest) = rest.split_top_bottom_at_y(rest.top() + SHAPE_BAR);
    let (rest, hints_rect) = rest.split_top_bottom_at_y(rest.bottom() - HINTS);
    let (roll_rect, overview_rect) = rest.split_top_bottom_at_y(rest.bottom() - OVERVIEW);

    let now = ui.input(|input| input.time);
    match &analysis {
        Some(analysis) => state.track_playhead(analysis, now),
        None => {
            state.stop_listening();
            (state.cursor, state.moving) = (0.0, false);
        }
    }
    state.hint = None;
    shortcuts(ui, state, analysis.as_ref());
    toolbar(ui, toolbar_rect, state, analysis.as_deref());
    edit_bar(ui, edit_rect, state, analysis.as_deref());
    shape_bar(ui, shape_rect, state, analysis.as_deref());
    let cursor = piano_roll(ui, roll_rect, state, analysis.clone());
    overview(ui, overview_rect, state, analysis.as_ref());
    let corner = grip_rect(full);
    let resizing = ui.rect_contains_pointer(corner) && !no_hover();
    if resizing {
        state.hint = Some(state.text.resize_hint);
    }
    hints(ui, hints_rect, cursor, state.hint, state.text);
    grip(ui, corner, resizing);
}

/// True while a value is being typed in: the widget that has the keyboard is a text field, or a
/// number being edited as text. A button or a slider that merely has the focus, after Tab was
/// pressed for instance, does not take the keys of the shortcuts away. A key the shortcuts use is
/// consumed by them: Space does not also press the button that has the focus.
fn typing(context: &egui::Context) -> bool {
    context
        .memory(|memory| memory.focused())
        .is_some_and(|id| egui::TextEdit::load_state(context, id).is_some())
}

/// Keyboard shortcuts, while the plugin window has the keyboard and no field is being typed in:
/// Ctrl + Z undoes and Ctrl + Shift + Z (or Ctrl + Y) redoes; Space plays the take from the
/// plugin or stops it; Left and Right select the previous or the next note; Up and Down move the
/// selected note to the next note of the scale (by a plain semitone with Alt); Delete or
/// Backspace puts it back as it was sung.
fn shortcuts(ui: &egui::Ui, state: &mut State, analysis: Option<&Arc<Analysis>>) {
    use egui::{Key, Modifiers};
    let typing = typing(ui.ctx());
    // A gesture in progress keeps the notes to itself.
    let busy = state.drag.is_some() || state.shaping || state.shared.capturing.load(Ordering::Acquire);
    if typing || busy {
        return;
    }
    // Alt is read from the key events themselves as well: they carry the modifiers the windowing
    // system attached to them, whatever the window knows of the keyboard otherwise.
    let (now, alt) = ui.input(|input| {
        let on_key = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Key { pressed: true, modifiers, .. } if modifiers.alt));
        (input.time, input.modifiers.alt || on_key)
    });
    let pressed = |modifiers: Modifiers, key: Key| ui.input_mut(|input| input.consume_key(modifiers, key));
    // The longest shortcut first: extra modifiers do not keep a shorter one from matching.
    if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || pressed(Modifiers::COMMAND, Key::Y) {
        state.redo();
        return;
    }
    if pressed(Modifiers::COMMAND, Key::Z) {
        state.undo();
        return;
    }
    let Some(analysis) = analysis else {
        return;
    };
    if pressed(Modifiers::NONE, Key::Space) {
        state.toggle_listen(analysis, now);
    }
    for (key, forward) in [(Key::ArrowLeft, false), (Key::ArrowRight, true)] {
        if pressed(Modifiers::NONE, key) {
            state.select_neighbour(analysis, forward);
        }
    }
    let Some(selected) = state.selected.filter(|&index| index < analysis.notes.len()) else {
        return;
    };
    for (key, up) in [(Key::ArrowUp, true), (Key::ArrowDown, false)] {
        if pressed(Modifiers::NONE, key) {
            state.nudge(analysis, selected, up, alt);
        }
    }
    if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
        let edited = state.shared.edits.lock().note(selected) != NoteEdit::NONE;
        if edited {
            state.restore_note(selected);
        }
    }
}

/// TESSITURE_NO_HOVER=1 ignores hovering, for screenshots without a pointer.
fn no_hover() -> bool {
    static NO_HOVER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO_HOVER.get_or_init(|| std::env::var_os("TESSITURE_NO_HOVER").is_some())
}

/// The logo: a note of the piano roll, from the "in tune" green to the blue of the playhead,
/// crossed by its pitch curve. Same drawing as `docs/logo.svg`.
fn draw_logo(painter: &egui::Painter, rect: Rect) {
    let radius = rect.height() / 2.0;
    let steps = 48;
    let mut mesh = Mesh::default();
    for step in 0..=steps {
        let along = step as f32 / steps as f32;
        let x = rect.left() + along * rect.width();
        // Rounded ends: the half-height follows a half circle over one radius at each end.
        let inset = ((x - rect.left()).min(rect.right() - x) / radius).min(1.0);
        let half = radius * (1.0 - (1.0 - inset) * (1.0 - inset)).sqrt();
        let color = mix(IN_TUNE, ACCENT, along);
        mesh.colored_vertex(pos2(x, rect.center().y - half), color);
        mesh.colored_vertex(pos2(x, rect.center().y + half), color);
    }
    for i in 0..steps as u32 {
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        mesh.add_triangle(2 * i + 1, 2 * i + 3, 2 * i + 2);
    }
    painter.add(Shape::mesh(mesh));
    // Two periods of vibrato, away from the ends.
    let (from, to) = (rect.left() + radius * 0.75, rect.right() - radius * 0.75);
    let wave: Vec<Pos2> = (0..=40)
        .map(|step| {
            let along = step as f32 / 40.0;
            let y = rect.center().y - radius * 0.42 * (along * 2.0 * std::f32::consts::TAU).sin();
            pos2(from + along * (to - from), y)
        })
        .collect();
    painter.add(Shape::line(wave, stroke(1.5, CURVE)));
}

/// Plain rectangular button.
fn button(ui: &mut egui::Ui, label: &str, width: f32, enabled: bool) -> egui::Response {
    toggle(ui, label, width, enabled, false)
}

/// Button that stays lit while `on` is true.
fn toggle(ui: &mut egui::Ui, label: &str, width: f32, enabled: bool, on: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), sense);
    let hovered = enabled && response.hovered();
    let fill = match (on && enabled, hovered) {
        (true, false) => ACCENT,
        (true, true) => mix(ACCENT, Color32::WHITE, 0.15),
        (false, true) => BUTTON_HOVER,
        (false, false) => BUTTON,
    };
    let text = if on && enabled {
        Color32::from_rgb(14, 22, 30)
    } else if enabled {
        TEXT
    } else {
        mix(TEXT_DIM, BUTTON, 0.45)
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        text,
    );
    response
}

fn capture_button(ui: &mut egui::Ui, text: &Strings, armed: bool, capturing: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(112.0, 28.0), Sense::click());
    let fill = match (armed, response.hovered()) {
        (true, false) => RECORD,
        (true, true) => mix(RECORD, Color32::WHITE, 0.12),
        (false, true) => BUTTON_HOVER,
        (false, false) => BUTTON,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, fill);
    // The dot blinks during the capture.
    let pulse = if capturing {
        let time = ui.input(|input| input.time) as f32;
        0.55 + 0.45 * (time * 5.0).sin()
    } else {
        1.0
    };
    let dot = if armed {
        mix(RECORD, Color32::WHITE, pulse)
    } else {
        RECORD
    };
    painter.circle_filled(pos2(rect.left() + 17.0, rect.center().y), 5.5, dot);
    painter.text(
        pos2(rect.left() + 31.0, rect.center().y),
        Align2::LEFT_CENTER,
        if armed { text.stop } else { text.capture },
        FontId::proportional(13.0),
        TEXT,
    );
    response
}

/// The button that plays the take from the plugin itself, or stops it.
fn listen_button(ui: &mut egui::Ui, text: &Strings, listening: bool, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(text.listen_width, 26.0), sense);
    let fill = match (enabled && response.hovered(), listening) {
        (true, _) => BUTTON_HOVER,
        (false, true) => mix(BUTTON, ACCENT, 0.22),
        (false, false) => BUTTON,
    };
    let ink = if enabled { TEXT } else { mix(TEXT_DIM, BUTTON, 0.45) };
    let icon = if enabled { ACCENT } else { ink };
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, fill);
    let centre = pos2(rect.left() + 16.0, rect.center().y);
    if listening {
        painter.rect_filled(Rect::from_center_size(centre, vec2(9.0, 9.0)), 1.5, icon);
    } else {
        painter.add(Shape::convex_polygon(
            vec![
                centre + vec2(-3.5, -5.5),
                centre + vec2(5.5, 0.0),
                centre + vec2(-3.5, 5.5),
            ],
            icon,
            Stroke::NONE,
        ));
    }
    painter.text(
        pos2(rect.left() + 29.0, rect.center().y),
        Align2::LEFT_CENTER,
        if listening { text.listen_stop } else { text.listen },
        FontId::proportional(13.0),
        ink,
    );
    response
}

fn toolbar(ui: &mut egui::Ui, rect: Rect, state: &mut State, analysis: Option<&Analysis>) {
    let shared = state.shared.clone();
    let text = state.text;
    let armed = shared.armed.load(Ordering::Acquire);
    let capturing = shared.capturing.load(Ordering::Acquire);
    let analyzing = shared.analyzing.load(Ordering::Acquire);
    let duration = analysis.map_or(0.0, |a| a.duration());

    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 8.0))));
    bar.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (mark, _) = ui.allocate_exact_size(vec2(30.0, 14.0), Sense::hover());
        draw_logo(ui.painter(), mark);
        ui.label(RichText::new("Tessiture").strong().size(16.0).color(TEXT));
        ui.add_space(2.0);

        let tip = if armed { text.stop_tip } else { text.capture_tip };
        if capture_button(ui, text, armed, capturing).on_hover_text(tip).clicked() {
            shared.armed.store(!armed, Ordering::Release);
            shared.set_notice(Notice::None);
        }

        let has_take = analysis.is_some() || !shared.capture.lock().is_empty();
        if button(ui, text.clear, 70.0, has_take && !capturing && !armed)
            .on_hover_text(text.clear_tip)
            .clicked()
        {
            shared.clear();
            state.changed.store(true, Ordering::Relaxed);
        }

        // Undo and comparison with the original.
        ui.add_space(6.0);
        let (edited, can_undo, can_redo) = {
            let edits = shared.edits.lock();
            (edits.any(), edits.can_undo(), edits.can_redo())
        };
        if button(ui, text.undo, text.undo_width, can_undo && !capturing)
            .on_hover_text(text.undo_tip)
            .clicked()
        {
            state.undo();
        }
        if button(ui, text.redo, text.redo_width, can_redo && !capturing)
            .on_hover_text(text.redo_tip)
            .clicked()
        {
            state.redo();
        }
        let original = shared.listen_original.load(Ordering::Relaxed);
        if toggle(ui, text.original, 72.0, edited, original)
            .on_hover_text(text.original_tip)
            .clicked()
        {
            shared.listen_original.store(!original, Ordering::Relaxed);
            state.resume();
        }

        // Transposition of the whole take: a menu of moves, each one a single undo step.
        let has_notes = analysis.is_some_and(|analysis| !analysis.notes.is_empty());
        let transpose =
            button(ui, text.transpose, text.transpose_width, has_notes && !capturing).on_hover_text(text.transpose_tip);
        let menu = ui.make_persistent_id("transpose");
        if transpose.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(menu));
        }
        egui::popup_below_widget(ui, menu, &transpose, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(132.0);
            ui.spacing_mut().button_padding = vec2(10.0, 5.0);
            for (label, semitones) in text.transpose_steps {
                // A move that would take a note out of reach is not offered.
                let possible = shared.can_transpose(semitones);
                let item = ui.add_enabled(possible, egui::Button::new(RichText::new(label).size(13.0)));
                if item.clicked() {
                    shared.push_undo();
                    shared.transpose_all(semitones);
                    shared.discard_unchanged_undo();
                    // The view follows the notes.
                    state.view.p0 += semitones;
                    state.render();
                }
            }
        });

        // A correction that is still being computed: what is heard meanwhile is the take as it
        // was before it.
        let now = ui.input(|input| input.time);
        state.computing_since = shared.is_rendering().then(|| state.computing_since.unwrap_or(now));
        state.computing = state
            .computing_since
            .is_some_and(|since| now - since >= COMPUTING_NOTICE_SECONDS);

        // What came of the last capture, when it was not simply a take: said for a while from
        // the moment it is seen, then taken down.
        let noticed = shared.notice();
        state.notice = match (noticed, state.notice) {
            (Notice::None, _) => None,
            (_, Some((seen, since))) if seen == noticed => Some((seen, since)),
            _ => Some((noticed, now)),
        };
        if state.notice.is_some_and(|(_, since)| now - since >= NOTICE_SECONDS) {
            shared.set_notice(Notice::None);
            state.notice = None;
        }

        ui.add_space(8.0);
        // What is said in fewer words when the window is too narrow for the whole of it.
        let mut shorter: Vec<String> = Vec::new();
        let (status, color) = if capturing {
            let seconds = shared.capture.lock().seconds();
            shorter = vec![format!("{seconds:.1} s")];
            (format!("{}  {seconds:.1} s", text.capturing), RECORD)
        } else if armed {
            shorter = vec![text.armed_short.to_owned()];
            (text.armed.to_owned(), TEXT)
        } else if analyzing {
            (text.analyzing.to_owned(), TEXT)
        } else if state.computing {
            shorter = vec![text.computing_short.to_owned()];
            (text.computing.to_owned(), TEXT)
        } else if let Some((notice, _)) = state.notice {
            let (full, short) = match notice {
                Notice::JumpTooShort => (text.notice_jump_too_short, text.notice_jump_too_short_short),
                Notice::Jump => (text.notice_jump, text.notice_jump_short),
                _ => (text.notice_too_short, text.notice_too_short_short),
            };
            shorter = vec![short.to_owned()];
            (full.to_owned(), TEXT)
        } else if let Some(analysis) = analysis {
            let notes = (text.notes_detected)(analysis.notes.len());
            let short = (text.notes_short)(analysis.notes.len());
            // The duration is also shown next to the Listen button.
            shorter = vec![format!("{short}  ·  {duration:.1} s"), short];
            (format!("{notes}  ·  {duration:.1} s"), TEXT_DIM)
        } else {
            (text.no_take.to_owned(), TEXT_DIM)
        };
        // Zoom and language, on the right; the status takes the room left between the two.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let enabled = analysis.is_some();
            let center = state.view.t0 + state.view.t_span / 2.0;
            // The button shows the current language; a click switches to the next one.
            let lang = Lang::from_setting(&state.language.read());
            if button(ui, &lang.code().to_uppercase(), 34.0, true)
                .on_hover_text(text.language_tip)
                .clicked()
            {
                *state.language.write() = lang.next().code().to_owned();
                state.changed.store(true, Ordering::Relaxed);
            }
            if button(ui, text.fit, 84.0, enabled)
                .on_hover_text(text.fit_tip)
                .clicked()
            {
                if let Some(analysis) = analysis {
                    state.view = View::fit(analysis, &state.shifts(analysis));
                }
            }
            if button(ui, "+", 30.0, enabled).on_hover_text(text.zoom_in_tip).clicked() {
                state.view.zoom_time(1.5, center);
            }
            if button(ui, "–", 30.0, enabled)
                .on_hover_text(text.zoom_out_tip)
                .clicked()
            {
                state.view.zoom_time(1.0 / 1.5, center);
            }
            if enabled {
                state.view.clamp(duration);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // The longest wording that fits, rather than one cut in the middle of a word.
                let room = ui.available_width();
                let fits = |words: &String| {
                    let font = egui::FontId::proportional(13.0);
                    let width = ui.fonts(|fonts| fonts.layout_no_wrap(words.clone(), font, color).size().x);
                    width <= room
                };
                let mut wordings: Vec<String> = std::iter::once(status).chain(shorter).collect();
                let status = match wordings.iter().position(fits) {
                    Some(fitting) => wordings.swap_remove(fitting),
                    None => wordings.pop().unwrap_or_default(),
                };
                ui.add(egui::Label::new(RichText::new(status).size(13.0).color(color)).truncate());
            });
        });
    });
}

/// Small percentage field next to a global correction: how far the correction goes.
fn strength(ui: &mut egui::Ui, percent: &mut f32, enabled: bool, tip: &str) {
    ui.add_enabled(
        enabled,
        egui::DragValue::new(percent)
            .range(10.0..=100.0)
            .speed(0.5)
            .fixed_decimals(0)
            .suffix(" %"),
    )
    .on_hover_text(tip);
}

/// Second bar: the scale and the global corrections.
fn edit_bar(ui: &mut egui::Ui, rect: Rect, state: &mut State, analysis: Option<&Analysis>) {
    let shared = state.shared.clone();
    let text = state.text;
    let capturing = shared.capturing.load(Ordering::Acquire);
    let notes = analysis.map_or(0, |a| a.notes.len());
    let editable = notes > 0 && !capturing;
    ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(26, 28, 34));

    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 6.0))));
    bar.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // Scale. No caption: the two lists speak for themselves, and the bar is full.
        let mut scale = *state.scale.read();
        let chosen = scale;
        egui::ComboBox::from_id_salt("root")
            .width(52.0)
            .selected_text(RichText::new(NOTE_NAMES[scale.root as usize % 12]).color(TEXT))
            .show_ui(ui, |ui| {
                for (root, name) in NOTE_NAMES.iter().enumerate() {
                    ui.selectable_value(&mut scale.root, root as u8, *name);
                }
            })
            .response
            .on_hover_text(text.root_tip);
        egui::ComboBox::from_id_salt("scale")
            .width(text.scale_width)
            .selected_text(RichText::new((text.scale_name)(scale.kind)).color(TEXT))
            .show_ui(ui, |ui| {
                for kind in ScaleKind::ALL {
                    ui.selectable_value(&mut scale.kind, kind, (text.scale_name)(kind));
                }
            })
            .response
            .on_hover_text(text.scale_tip);
        if scale != chosen {
            *state.scale.write() = scale;
            state.changed.store(true, Ordering::Relaxed);
        }

        if button(ui, text.snap_all, text.snap_all_width, editable)
            .on_hover_text(text.snap_all_tip)
            .clicked()
        {
            if let Some(analysis) = analysis {
                shared.push_undo();
                shared.snap_all(analysis, scale, state.snap_strength / 100.0);
                shared.discard_unchanged_undo();
                state.render();
            }
        }
        strength(ui, &mut state.snap_strength, editable, text.strength_tip);

        // The counterpart for timing: put everything on the displayed grid.
        let grid = analysis.and_then(|analysis| state.grid(analysis));
        let tip = if grid.is_some() {
            text.quantize_all_tip
        } else {
            text.quantize_all_no_grid
        };
        let quantize = button(
            ui,
            text.quantize_all,
            text.quantize_all_width,
            editable && grid.is_some(),
        );
        if quantize.on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
            if let (Some(analysis), Some(grid)) = (analysis, grid) {
                let per_second = ((ui.ctx().screen_rect().width() - GUTTER) / state.view.t_span) as f64;
                let step = grid.step(per_second, GRID_SPACING);
                shared.push_undo();
                shared.quantize_all(analysis, grid, step, state.quantize_strength / 100.0);
                shared.discard_unchanged_undo();
                state.render();
            }
        }
        strength(
            ui,
            &mut state.quantize_strength,
            editable && grid.is_some(),
            text.strength_tip,
        );

        // Listening from the plugin itself, wherever the host's playhead is.
        ui.add_space(6.0);
        let (separator, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
        ui.painter().rect_filled(separator, 0.0, Color32::from_rgb(52, 56, 67));
        ui.add_space(6.0);
        let host_plays = shared.playing.load(Ordering::Relaxed);
        let can_listen = analysis.is_some() && !capturing && !host_plays;
        let tip = if state.listening {
            text.listen_stop_tip
        } else {
            text.listen_tip
        };
        let listen = listen_button(ui, text, state.listening, can_listen);
        locate(ui, text.listen, listen.rect);
        let listen =
            listen
                .on_hover_text(tip)
                .on_disabled_hover_text(if host_plays { text.listen_host_tip } else { tip });
        if let (true, Some(analysis)) = (listen.clicked(), analysis) {
            let now = ui.input(|input| input.time);
            state.toggle_listen(analysis, now);
        }
        if let Some(analysis) = analysis {
            let clock = |seconds: f32| {
                let tenths = (seconds.max(0.0) * 10.0).round() as u32;
                format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
            };
            let color = if state.moving { PLAYHEAD } else { TEXT_DIM };
            ui.label(
                RichText::new(format!("{} / {}", clock(state.cursor), clock(analysis.duration())))
                    .font(FontId::monospace(12.0))
                    .color(color),
            );
        }
    });
}

/// Notes where a control was drawn, under its label, for the tests that drive the interface.
fn locate(ui: &egui::Ui, label: &str, rect: Rect) {
    if cfg!(test) {
        ui.ctx()
            .data_mut(|data| data.insert_temp(egui::Id::new(("located", label)), rect));
    }
}

/// One setting of the selected note, or of every note: its caption and its slider, in percent.
fn amount_slider(ui: &mut egui::Ui, label: &str, value: &mut f32, most: f32, enabled: bool, tip: &str, off_tip: &str) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.label(RichText::new(label).size(12.5).color(TEXT_DIM));
        let slider = ui
            .add(egui::Slider::new(value, 0.0..=most).suffix(" %").fixed_decimals(0))
            .on_hover_text(tip)
            .on_disabled_hover_text(off_tip);
        locate(ui, label, slider.rect);
    });
}

/// Third bar: how the selected note sounds or, with no selection, every note. Its shape (drift,
/// vibrato) and, for a note taken far down, its timbre and its breath.
fn shape_bar(ui: &mut egui::Ui, rect: Rect, state: &mut State, analysis: Option<&Analysis>) {
    let shared = state.shared.clone();
    let text = state.text;
    let capturing = shared.capturing.load(Ordering::Acquire);
    let notes = analysis.map_or(0, |a| a.notes.len());
    let editable = notes > 0 && !capturing;
    ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(26, 28, 34));
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        stroke(1.0, Color32::from_rgb(36, 39, 47)),
    );

    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 6.0))));
    bar.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().slider_width = 76.0;
        let target = state.selected.filter(|&index| index < notes);
        let range = match target {
            Some(index) => index..index + 1,
            None => 0..notes,
        };
        // What the sliders show: the settings of the note, or their mean over all the notes.
        let (before, deep) = {
            let edits = shared.edits.lock();
            let mean = |amounts: &[f32]| {
                let chosen = amounts.get(range.clone()).unwrap_or(&[]);
                if chosen.is_empty() {
                    100.0
                } else {
                    (chosen.iter().sum::<f32>() / chosen.len() as f32 * 100.0).round()
                }
            };
            (
                [
                    mean(&edits.drift),
                    mean(&edits.vibrato),
                    mean(&edits.timbre),
                    mean(&edits.breath),
                ],
                range.clone().any(|index| edits.note(index).deep()),
            )
        };
        let mut after = before;

        let whose = match (target, analysis) {
            (Some(index), Some(analysis)) => {
                let pitch = analysis.notes[index].pitch + shared.edits.lock().note(index).shift;
                format!("{} {}", text.note, note_name(pitch.round() as i32))
            }
            _ => text.all_notes.to_owned(),
        };
        let (label, _) = ui.allocate_exact_size(vec2(text.whose_width, 22.0), Sense::hover());
        ui.painter().text(
            label.left_center(),
            Align2::LEFT_CENTER,
            whose,
            FontId::proportional(12.5),
            if editable { TEXT } else { TEXT_DIM },
        );

        let [drift, vibrato, timbre, breath] = &mut after;
        amount_slider(ui, text.drift, drift, 100.0, editable, text.drift_tip, text.drift_tip);
        amount_slider(
            ui,
            text.vibrato,
            vibrato,
            100.0,
            editable,
            text.vibrato_tip,
            text.vibrato_tip,
        );
        // The timbre and the breath are only heard on notes taken far down: elsewhere their
        // sliders rest, and say why.
        ui.add_space(4.0);
        let (separator, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
        ui.painter().rect_filled(separator, 0.0, Color32::from_rgb(52, 56, 67));
        ui.add_space(4.0);
        let most = MAX_TONE * 100.0;
        amount_slider(
            ui,
            text.timbre,
            timbre,
            most,
            editable && deep,
            text.timbre_tip,
            text.tone_off_tip,
        );
        amount_slider(
            ui,
            text.breath,
            breath,
            most,
            editable && deep,
            text.breath_tip,
            text.tone_off_tip,
        );

        if editable && after != before {
            // One slider gesture = a single undo step.
            if !state.shaping {
                shared.push_undo();
                state.shaping = true;
            }
            // Only the setting that moved is written: with no selection, the others keep the
            // value each note had.
            let amount = |which: usize, kept: f32| {
                if after[which] != before[which] {
                    after[which] / 100.0
                } else {
                    kept
                }
            };
            for index in range {
                let current = shared.edits.lock().note(index);
                shared.set_shape(index, amount(0, current.drift), amount(1, current.vibrato));
                shared.set_tone(index, amount(2, current.timbre), amount(3, current.breath));
            }
        }
        // Rendering waits for the end of the gesture (button released, entry confirmed).
        let idle = ui.input(|input| !input.pointer.any_down()) && ui.memory(|memory| memory.focused().is_none());
        if state.shaping && idle {
            state.shaping = false;
            shared.discard_unchanged_undo();
            state.render();
        }
    });
}

/// Draws the piano roll and returns the position (time, pitch) under the pointer.
fn piano_roll(ui: &mut egui::Ui, rect: Rect, state: &mut State, analysis: Option<Arc<Analysis>>) -> Option<(f32, f32)> {
    let response = ui.interact(rect, ui.id().with("roll"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, BACKGROUND);
    let area = Rect::from_min_max(rect.min + vec2(GUTTER, RULER), rect.max);
    if area.width() < 10.0 || area.height() < 10.0 {
        return None;
    }

    // New take: the view is reframed on it.
    let is_new = match (&analysis, &state.framed) {
        (Some(current), Some(framed)) => !current.same_take(framed),
        (Some(_), None) => true,
        (None, _) => false,
    };
    if is_new {
        let take = analysis.as_ref().unwrap();
        state.view = View::fit(take, &state.shifts(take));
        state.selected = None;
        state.let_go();
        state.stop_listening();
        state.cursor = 0.0;
        // TESSITURE_DEMO=listen plays the take from the plugin at once, a little way in.
        if std::env::var("TESSITURE_DEMO").as_deref() == Ok("listen") {
            let now = ui.input(|input| input.time);
            state.listen_from(take, 1.2, now);
        }
        // A take that was just captured changes the project; a reloaded one does not.
        if std::mem::take(&mut state.captured) {
            state.changed.store(true, Ordering::Relaxed);
        }
    }
    state.framed = analysis.clone();

    let capturing = state.shared.capturing.load(Ordering::Acquire);
    if capturing {
        state.captured = true;
        state.let_go();
        let capture = state.shared.capture.lock().clone();
        state.live.update(&capture);
        draw_live(&painter, rect, area, &state.live, capture.sample_rate, state.text);
        return None;
    }

    let duration = analysis.as_ref().map_or(0.0, |a| a.duration());
    let mut shifts = analysis.as_ref().map_or_else(Vec::new, |a| state.shifts(a));
    if let Some(analysis) = &analysis {
        let map = state.time_map(analysis);
        // A gesture that starts in the ruler moves the playhead, and nothing else.
        let seeking = seek(ui, &response, rect, area, state, analysis);
        let on_note = !seeking && edit_notes(ui, &response, area, state, analysis, &mut shifts, &map);
        if state.menu.is_some() {
            response.context_menu(|ui| note_menu(ui, state, analysis));
        }
        navigate(
            ui,
            &response,
            area,
            &mut state.view,
            analysis,
            &shifts,
            !on_note && !seeking,
        );
        // The view turns its page when the playhead leaves it, unless the user holds it.
        let held = ui.input(|input| input.pointer.any_down());
        let visible = state.view.t0..=state.view.t0 + state.view.t_span;
        if state.moving && !held && !visible.contains(&state.cursor) {
            state.view.t0 = state.cursor - 0.08 * state.view.t_span;
        }
        state.view.clamp(duration);
    } else {
        state.view = View::DEFAULT;
        state.let_go();
    }
    let view = state.view;
    let no_hover = no_hover();
    let pointer = response.hover_pos().filter(|p| area.contains(*p) && !no_hover);
    let cursor = pointer.map(|p| (view.time_at(area, p.x), view.pitch_at(area, p.y)));

    let scale = *state.scale.read();
    let grid = analysis.as_ref().and_then(|analysis| state.grid(analysis));
    draw_grid(
        &painter,
        rect,
        area,
        &view,
        scale,
        grid,
        cursor.map(|(_, pitch)| pitch.round() as i32),
    );

    let Some(analysis) = analysis else {
        let armed = state.shared.armed.load(Ordering::Acquire);
        let (title, detail) = if armed {
            (state.text.armed_title, state.text.armed_detail)
        } else {
            (state.text.no_take, state.text.no_take_detail)
        };
        painter.text(
            area.center() - vec2(0.0, 12.0),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(18.0),
            TEXT,
        );
        painter.text(
            area.center() + vec2(0.0, 14.0),
            Align2::CENTER_CENTER,
            detail,
            FontId::proportional(13.0),
            TEXT_DIM,
        );
        return None;
    };

    let roll = painter.with_clip_rect(area);
    let edits = state.note_edits(&analysis);
    // Built again only if the gesture handled above changed something.
    let map = state.time_map(&analysis);
    let rate = analysis.sample_rate;

    // Outside the take, the grid is darkened.
    let shade = Color32::from_black_alpha(90);
    let x_begin = view.x(area, 0.0);
    let x_finish = view.x(area, duration);
    if x_begin > area.left() {
        roll.rect_filled(Rect::from_min_max(area.min, pos2(x_begin, area.bottom())), 0.0, shade);
    }
    if x_finish < area.right() {
        roll.rect_filled(Rect::from_min_max(pos2(x_finish, area.top()), area.max), 0.0, shade);
    }

    // The active note is the one being dragged, otherwise the one under the pointer.
    let hovered = state
        .drag
        .as_ref()
        .map(|drag| drag.note)
        .or_else(|| cursor.and_then(|(t, pitch)| note_at(&analysis, &shifts, map.inverse_seconds(rate, t), pitch)))
        .filter(|&index| index < analysis.notes.len().min(shifts.len()));
    if hovered.is_some() {
        let icon = match state.drag.as_ref().map(|drag| drag.axis) {
            Some(Some(DragAxis::Time)) => egui::CursorIcon::ResizeHorizontal,
            Some(Some(DragAxis::Pitch)) => egui::CursorIcon::ResizeVertical,
            Some(None) => egui::CursorIcon::Grabbing,
            None => egui::CursorIcon::Grab,
        };
        ui.ctx().set_cursor_icon(icon);
    }

    for (index, note) in analysis.notes.iter().enumerate() {
        let highlight = (hovered == Some(index), state.selected == Some(index));
        draw_note(&roll, area, &view, &analysis, &map, note, shifts[index], highlight);
    }
    draw_pitch_curve(&roll, area, &view, &analysis, &map, &edits);

    // During a time shift, the grid line the start of the note sits on stands out.
    if let (Some(grid), Some(drag)) = (
        grid,
        state.drag.as_ref().filter(|drag| drag.axis == Some(DragAxis::Time)),
    ) {
        let start = analysis
            .notes
            .get(drag.note)
            .map_or(0.0, |note| analysis.frame_time(note.start));
        let heard = map.forward_seconds(rate, start);
        let per_second = area.width() / view.t_span;
        let line = grid.nearest(heard as f64, grid.step(per_second as f64, GRID_SPACING)) as f32;
        if heard != start && (line - heard).abs() * per_second < 1.0 {
            let x = view.x(area, line);
            roll.line_segment([pos2(x, area.top()), pos2(x, area.bottom())], stroke(1.5, ACCENT));
        }
    }

    // The playhead: bright while the take is played, by the host or by the plugin, and dimmed
    // where it waits otherwise.
    {
        let color = if state.moving {
            PLAYHEAD
        } else {
            mix(PLAYHEAD, BACKGROUND, 0.45)
        };
        let x = view.x(area, state.cursor);
        let ruler = painter.with_clip_rect(Rect::from_min_max(pos2(area.left(), rect.top()), rect.max));
        ruler.line_segment([pos2(x, rect.top() + 8.0), pos2(x, area.bottom())], stroke(1.5, color));
        ruler.add(Shape::convex_polygon(
            vec![
                pos2(x - 5.5, rect.top() + 4.0),
                pos2(x + 5.5, rect.top() + 4.0),
                pos2(x, rect.top() + 13.0),
            ],
            color,
            Stroke::NONE,
        ));
    }

    if let (Some(index), Some(p)) = (hovered, pointer) {
        let note = &analysis.notes[index];
        let shift = shifts[index];
        let pitch = note.pitch + shift;
        let cents = cents_off(pitch).round() as i32;
        let length = analysis.frame_time(note.end) - analysis.frame_time(note.start);
        let name = note_name(pitch.round() as i32);
        let verdict = match cents.abs() {
            0..=8 => state.text.in_tune,
            9..=25 if cents > 0 => state.text.slightly_sharp,
            9..=25 => state.text.slightly_flat,
            _ if cents > 0 => state.text.too_sharp,
            _ => state.text.too_flat,
        };
        let title = painter.layout_no_wrap(
            format!("{name}   {cents:+} {}", state.text.cents),
            FontId::proportional(14.0),
            TEXT,
        );
        let mut detail = format!("{verdict}  ·  {length:.2} s");
        if shift != 0.0 {
            detail += &format!("  ·  {} {shift:+.2} {}", state.text.moved_by, state.text.semitones);
        }
        // The offset shown is the one that is heard, sometimes smaller than the one asked for when
        // a neighbour is in the way.
        let start = analysis.frame_time(note.start);
        let delayed = ((map.forward_seconds(rate, start) - start) * 1000.0).round() as i32;
        if delayed != 0 {
            let way = if delayed > 0 {
                state.text.later_by
            } else {
                state.text.earlier_by
            };
            detail += &format!("  ·  {way} {} ms", delayed.abs());
        }
        let detail = painter.layout_no_wrap(detail, FontId::proportional(12.0), TEXT_DIM);
        let size = vec2(
            title.size().x.max(detail.size().x) + 30.0,
            title.size().y + detail.size().y + 16.0,
        );
        let mut corner = p + vec2(16.0, -size.y - 10.0);
        corner.x = corner.x.min(rect.right() - size.x - 6.0);
        corner.y = corner.y.max(area.top() + 4.0);
        let frame = Rect::from_min_size(corner, size);
        painter.rect_filled(frame, 6.0, Color32::from_rgb(12, 13, 17));
        painter.rect_stroke(frame, 6.0, stroke(1.0, GRID_STRONG), egui::StrokeKind::Inside);
        painter.rect_filled(
            Rect::from_min_size(corner + vec2(9.0, 9.0), vec2(4.0, size.y - 18.0)),
            2.0,
            tuning_color(pitch),
        );
        let title_height = title.size().y;
        painter.galley(corner + vec2(21.0, 7.0), title, TEXT);
        painter.galley(corner + vec2(21.0, 9.0 + title_height), detail, TEXT_DIM);
    }

    // Over a note, the help bar recalls the editing gestures rather than the position.
    if hovered.is_some() {
        return Some((f32::NAN, f32::NAN));
    }
    cursor
}

/// Zoom factor for one notch of the wheel, and the travel of a touchpad counted as one notch.
const ZOOM_PER_NOTCH: f32 = 1.25;
const WHEEL_NOTCH_POINTS: f32 = 40.0;

/// Shortest time between two replays of a note dragged without snapping, in seconds.
const FREE_AUDITION_SECONDS: f64 = 0.18;

/// Note under the position (time, pitch), taking the moves into account.
fn note_at(analysis: &Analysis, shifts: &[f32], t: f32, pitch: f32) -> Option<usize> {
    analysis.notes.iter().zip(shifts).position(|(note, &shift)| {
        t >= analysis.frame_time(note.start)
            && t < analysis.frame_time(note.end)
            && (pitch - note.pitch - shift).abs() < 0.6
    })
}

/// Mouse editing: dragging a note up or down transposes it (to the scale, freely with Alt),
/// dragging it sideways shifts it in time, a double-click snaps it to the scale and a right-click
/// opens its menu. Returns true when the current gesture is about a note, so that the view is not
/// panned at the same time.
fn edit_notes(
    ui: &egui::Ui,
    response: &egui::Response,
    area: Rect,
    state: &mut State,
    analysis: &Analysis,
    shifts: &mut [f32],
    map: &TimeMap,
) -> bool {
    let view = state.view;
    let scale = *state.scale.read();
    let grid = state.grid(analysis);
    // Notes are drawn where they are heard: go back to take time.
    let locate = |p: Pos2| {
        (
            map.inverse_seconds(analysis.sample_rate, view.time_at(area, p.x)),
            view.pitch_at(area, p.y),
        )
    };
    let (press, latest, alt, just_pressed, now) = ui.input(|input| {
        (
            input.pointer.press_origin(),
            input.pointer.latest_pos(),
            input.modifiers.alt,
            input.pointer.primary_pressed(),
            input.time,
        )
    });
    let pressed_note = press
        .filter(|p| area.contains(*p))
        .map(locate)
        .and_then(|(t, pitch)| note_at(analysis, shifts, t, pitch));

    // Pressing the button on a note plays it; in empty space, it silences the last one.
    if just_pressed && response.is_pointer_button_down_on() {
        match pressed_note {
            Some(note) => state.audition(note),
            // Not the take being played from the plugin: that one has its own button.
            None if !state.listening => state.shared.stop_audition(),
            None => {}
        }
    }

    if response.drag_started_by(egui::PointerButton::Primary) {
        if let (Some(note), Some(origin)) = (pressed_note, press) {
            state.shared.push_undo();
            state.selected = Some(note);
            state.drag = Some(NoteDrag {
                note,
                origin: shifts[note],
                grabbed_at: view.pitch_at(area, origin.y),
                origin_time: state.shared.edits.lock().note(note).time,
                pressed: origin,
                heard: shifts[note],
                heard_at: now,
                axis: None,
            });
        }
    }

    // The notes may have changed under a gesture in progress (a state restored by the host, an
    // undo from the keyboard): a note that is no longer there is let go.
    if state
        .drag
        .as_ref()
        .is_some_and(|drag| drag.note >= analysis.notes.len().min(shifts.len()))
    {
        state.let_go();
    }
    if let Some(drag) = &mut state.drag {
        let note = &analysis.notes[drag.note];
        if let Some(pointer) = latest {
            let travel = pointer - drag.pressed;
            if drag.axis.is_none() && travel.length() >= 3.0 {
                drag.axis = Some(if travel.x.abs() > travel.y.abs() {
                    DragAxis::Time
                } else {
                    DragAxis::Pitch
                });
            }
            match drag.axis {
                Some(DragAxis::Pitch) => {
                    let moved = drag.origin + view.pitch_at(area, pointer.y) - drag.grabbed_at;
                    // Without Alt, the note lands on an exact note of the scale.
                    let target = if alt {
                        note.pitch + moved
                    } else {
                        scale.snap(note.pitch + moved)
                    };
                    let shift = (target - note.pitch).clamp(-MAX_SHIFT, MAX_SHIFT);
                    shifts[drag.note] = shift;
                    state.shared.set_shift(drag.note, shift);
                }
                Some(DragAxis::Time) => {
                    let moved = view.time_at(area, pointer.x) - view.time_at(area, drag.pressed.x);
                    // To the millisecond; a tiny offset goes back to zero.
                    let mut seconds = ((drag.origin_time + moved) * 1000.0).round() / 1000.0;
                    if seconds.abs() < 0.003 {
                        seconds = 0.0;
                    }
                    // Without Alt, the start of the note lands on the nearest grid line, or goes
                    // back to where it was sung if that is closer.
                    if let (false, Some(grid)) = (alt, grid) {
                        let per_second = area.width() / view.t_span;
                        let start = analysis.frame_time(note.start);
                        let line =
                            grid.nearest((start + seconds) as f64, grid.step(per_second as f64, GRID_SPACING)) as f32;
                        let on_line = line - start;
                        seconds = if on_line.abs() <= MAX_TIME_SHIFT && (on_line - seconds).abs() < seconds.abs() {
                            on_line
                        } else {
                            0.0
                        };
                    }
                    state.shared.set_time(drag.note, seconds);
                }
                None => {}
            }
        }
        // The note is played again at each new pitch: at once when it lands on a note of the
        // scale, a few times per second when it moves freely.
        let (index, released) = (drag.note, !response.dragged());
        let pause = if alt && !released { FREE_AUDITION_SECONDS } else { 0.0 };
        let replay = shifts[index] != drag.heard && now - drag.heard_at >= pause;
        if replay {
            drag.heard = shifts[index];
            drag.heard_at = now;
        }
        if released {
            state.drag = None;
            state.shared.discard_unchanged_undo();
            state.render();
        }
        if replay {
            state.audition(index);
        }
        return true;
    }

    let clicked_note = response
        .interact_pointer_pos()
        .map(locate)
        .and_then(|(t, pitch)| note_at(analysis, shifts, t, pitch));
    // A click selects the targeted note; in empty space, it deselects.
    if response.clicked() {
        state.selected = clicked_note;
        state.menu = None;
    }
    // A right-click on a note opens its menu, at the targeted place (for splitting).
    if response.secondary_clicked() {
        let pointer = response.interact_pointer_pos();
        state.menu = clicked_note.zip(pointer).map(|(index, p)| {
            let frame = locate(p).0 * analysis.sample_rate / analysis.hop.max(1) as f32;
            (index, frame.round().max(0.0) as usize)
        });
        if clicked_note.is_some() {
            state.selected = clicked_note;
        }
    }
    if let Some(index) = clicked_note {
        if response.double_clicked() {
            let shift = scale.snap(analysis.notes[index].pitch + shifts[index]) - analysis.notes[index].pitch;
            state.shared.push_undo();
            shifts[index] = shift;
            state.shared.set_shift(index, shift);
            state.shared.discard_unchanged_undo();
            state.render();
            state.audition(index);
        }
        return true;
    }
    pressed_note.is_some() && response.is_pointer_button_down_on()
}

/// Menu of a note: split where clicked, merge with a neighbour, snap, restore.
fn note_menu(ui: &mut egui::Ui, state: &mut State, analysis: &Analysis) {
    let Some((index, frame)) = state.menu.filter(|&(index, _)| index < analysis.notes.len()) else {
        ui.close_menu();
        return;
    };
    let text = state.text;
    let shared = state.shared.clone();
    let note = &analysis.notes[index];
    let edit = shared.edits.lock().note(index);
    ui.spacing_mut().button_padding = vec2(10.0, 5.0);
    let item = |ui: &mut egui::Ui, label: &str, enabled: bool| {
        ui.add_enabled(enabled, egui::Button::new(RichText::new(label).size(13.0)))
            .clicked()
    };

    // Each action: one undo step, then a new rendering.
    let done = |state: &mut State, action: &dyn Fn() -> bool| {
        shared.push_undo();
        action();
        shared.discard_unchanged_undo();
        state.menu = None;
        state.render();
    };
    if item(
        ui,
        text.menu_split,
        crate::capture::Shared::can_split(analysis, index, frame),
    ) {
        done(state, &|| shared.split_note(index, frame));
        ui.close_menu();
    }
    if item(
        ui,
        text.menu_merge_previous,
        index > 0 && crate::capture::Shared::can_merge(analysis, index - 1),
    ) {
        done(state, &|| shared.merge_notes(index - 1));
        state.selected = Some(index - 1);
        ui.close_menu();
    }
    if item(
        ui,
        text.menu_merge_next,
        crate::capture::Shared::can_merge(analysis, index),
    ) {
        done(state, &|| shared.merge_notes(index));
        ui.close_menu();
    }
    ui.separator();
    let snapped = state.scale.read().snap(note.pitch + edit.shift) - note.pitch;
    if item(ui, text.menu_snap, (snapped - edit.shift).abs() > 1.0e-4) {
        done(state, &|| {
            shared.set_shift(index, snapped);
            true
        });
        ui.close_menu();
    }
    if item(ui, text.menu_restore, edit != NoteEdit::NONE) {
        state.menu = None;
        state.restore_note(index);
        ui.close_menu();
    }
}

/// Shortest time between two places asked for while the playhead is dragged, in seconds.
const SEEK_PAUSE_SECONDS: f64 = 0.07;

/// Moving the playhead: a click or a drag in the ruler puts it there, a double-click plays the take
/// from there. Returns true when the current gesture is about the playhead, so that it neither
/// pans the view nor touches a note.
fn seek(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: Rect,
    area: Rect,
    state: &mut State,
    analysis: &Analysis,
) -> bool {
    let ruler = Rect::from_min_max(pos2(area.left(), rect.top()), pos2(rect.right(), area.top()));
    let (press, latest, now) = ui.input(|input| (input.pointer.press_origin(), input.pointer.latest_pos(), input.time));
    let host_plays = state.shared.playing.load(Ordering::Relaxed);
    let pressed = response.is_pointer_button_down_on() && press.is_some_and(|origin| ruler.contains(origin));
    // The frame after the button is let go still belongs to the gesture: it is the one that tells
    // a click from a double-click.
    let released = state.seeking.is_some() && !pressed;
    let asked = state.seeking.unwrap_or((f32::NAN, f64::NEG_INFINITY));
    state.seeking = pressed.then_some(asked);
    let over = response.hover_pos().is_some_and(|pointer| ruler.contains(pointer));
    if over || pressed {
        state.hint = Some(if host_plays {
            state.text.ruler_host_hint
        } else {
            state.text.ruler_hint
        });
        if !host_plays {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
    if !pressed && !released {
        return false;
    }
    // While the host plays, its playhead is the one that counts, and a plugin cannot move it.
    if host_plays {
        return true;
    }
    let Some(pointer) = latest else {
        return true;
    };
    let seconds = state.view.time_at(area, pointer.x).clamp(0.0, analysis.duration());
    if response.double_clicked() {
        state.listen_from(analysis, seconds, now);
        return true;
    }
    state.cursor = seconds;
    if state.listening {
        // The sound follows the playhead, a few times per second and once more where it is let go.
        let (asked, at) = asked;
        let due = now - at >= SEEK_PAUSE_SECONDS || released;
        if asked != seconds && due {
            state.listen_from(analysis, seconds, now);
            if pressed {
                state.seeking = Some((seconds, now));
            }
        }
    }
    true
}

/// Wheel: vertical scroll, Shift + wheel: horizontal scroll, Ctrl + wheel: time zoom (with Shift:
/// pitch zoom), drag: pan the view, double-click: show all.
fn navigate(
    ui: &egui::Ui,
    response: &egui::Response,
    area: Rect,
    view: &mut View,
    analysis: &Analysis,
    shifts: &[f32],
    free: bool,
) {
    // `free` is false when the current click or drag is about a note.
    if free && response.double_clicked() {
        *view = View::fit(analysis, shifts);
    }
    if free && response.dragged() {
        let delta = response.drag_delta();
        view.t0 -= delta.x / area.width() * view.t_span;
        view.p0 += delta.y / area.height() * view.p_span;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    // The zoom is read from the wheel events themselves, each with the modifiers the windowing
    // system attached to it. The zoom egui derives from them drops Ctrl + Shift + wheel (Shift
    // turns the wheel sideways before the zoom is measured) and depends on key events, which a
    // plugin window without keyboard focus does not receive.
    let (scroll, notches, shift) = ui.input(|input| {
        let mut notches = 0.0;
        let mut shift = input.modifiers.shift;
        for event in &input.events {
            if let egui::Event::MouseWheel { unit, delta, modifiers } = event {
                if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                    let travel = if delta.y != 0.0 { delta.y } else { delta.x };
                    notches += match unit {
                        egui::MouseWheelUnit::Line => travel,
                        egui::MouseWheelUnit::Point => travel / WHEEL_NOTCH_POINTS,
                        egui::MouseWheelUnit::Page => travel * 4.0,
                    };
                    shift = modifiers.shift;
                }
            }
        }
        (input.smooth_scroll_delta, notches, shift)
    });
    view.t0 -= scroll.x / area.width() * view.t_span;
    view.p0 += scroll.y / area.height() * view.p_span;
    let zoom = ZOOM_PER_NOTCH.powf(notches.clamp(-8.0, 8.0));
    if zoom != 1.0 {
        // Zoom around the pointer.
        if shift {
            view.zoom_pitch(zoom, view.pitch_at(area, pointer.y));
        } else {
            view.zoom_time(zoom, view.time_at(area, pointer.x));
        }
    }
}

fn draw_grid(
    painter: &egui::Painter,
    rect: Rect,
    area: Rect,
    view: &View,
    scale: Scale,
    grid: Option<Tempo>,
    hovered_key: Option<i32>,
) {
    let row_height = area.height() / view.p_span;
    let rows = painter.with_clip_rect(Rect::from_min_max(pos2(rect.left(), area.top()), rect.max));
    let keyboard = Rect::from_min_max(pos2(rect.left(), area.top()), pos2(area.left(), rect.bottom()));
    rows.rect_filled(keyboard, 0.0, KEY_WHITE);

    let first = (view.p0 - 0.5).floor() as i32;
    let last = (view.p0 + view.p_span + 0.5).ceil() as i32;
    for midi in first..=last {
        let top = view.y(area, midi as f32 + 0.5);
        let bottom = view.y(area, midi as f32 - 0.5);
        let class = midi.rem_euclid(12);
        let is_black = matches!(class, 1 | 3 | 6 | 8 | 10);
        let row = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), bottom));
        // With a scale, its notes stand out lighter; otherwise the keyboard pattern shows.
        let mut fill = if scale.is_chromatic() {
            if is_black {
                ROW_BLACK
            } else {
                ROW_WHITE
            }
        } else if scale.contains(midi) {
            ROW_WHITE
        } else {
            ROW_OUTSIDE
        };
        if hovered_key == Some(midi) {
            fill = mix(fill, Color32::WHITE, 0.06);
        }
        rows.rect_filled(row, 0.0, fill);
        // B/C and E/F separations, as on a keyboard.
        if class == 0 || class == 5 {
            let color = if class == 0 { GRID_STRONG } else { GRID };
            rows.line_segment(
                [pos2(area.left(), bottom), pos2(area.right(), bottom)],
                stroke(1.0, color),
            );
            rows.line_segment(
                [pos2(rect.left(), bottom), pos2(area.left(), bottom)],
                stroke(1.0, Color32::from_rgb(104, 108, 120)),
            );
        }

        // Keyboard.
        if is_black {
            let key = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.left() + GUTTER * 0.62, bottom));
            rows.rect_filled(key, 0.0, KEY_BLACK);
        }
        if hovered_key == Some(midi) {
            let key = Rect::from_min_max(pos2(rect.left(), top), pos2(area.left(), bottom));
            rows.rect_filled(key, 0.0, KEY_HOVER);
        }
        let labelled = class == 0 || (hovered_key == Some(midi) && row_height >= 9.0);
        if labelled {
            rows.text(
                pos2(area.left() - 5.0, (top + bottom) / 2.0),
                Align2::RIGHT_CENTER,
                note_name(midi),
                FontId::proportional(10.5),
                if is_black && hovered_key != Some(midi) {
                    TEXT
                } else {
                    Color32::from_rgb(28, 30, 37)
                },
            );
        }
    }

    let header = Rect::from_min_max(rect.min, pos2(rect.right(), area.top()));
    painter.rect_filled(header, 0.0, PANEL);
    let ruler = painter.with_clip_rect(Rect::from_min_max(pos2(area.left(), rect.top()), rect.max));
    let frame = |painter: &egui::Painter| {
        painter.line_segment(
            [pos2(rect.left(), area.top()), pos2(rect.right(), area.top())],
            stroke(1.0, GRID_STRONG),
        );
        painter.line_segment(
            [pos2(area.left(), area.top()), pos2(area.left(), rect.bottom())],
            stroke(1.0, Color32::from_rgb(14, 15, 18)),
        );
    };

    // When the host gives its tempo, the ruler is in bars and the grid follows the beats: these are
    // the lines shifted notes snap to.
    if let Some(grid) = grid {
        let per_second = (area.width() / view.t_span) as f64;
        let step = grid.step(per_second, GRID_SPACING);
        let labels = grid.step(per_second, 46.0);
        let mut index = (grid.beats_at(view.t0 as f64) / step).ceil() as i64;
        loop {
            let beats = index as f64 * step;
            let t = grid.seconds_at(beats) as f32;
            if t > view.t0 + view.t_span {
                break;
            }
            let x = view.x(area, t);
            let (bar, beat) = grid.bar_and_beat(beats);
            let on_bar = (beat - 1.0).abs() < 1.0e-6;
            let on_beat = (beat - beat.round()).abs() < 1.0e-6;
            let color = if on_bar {
                GRID_STRONG
            } else if on_beat {
                GRID_BEAT
            } else {
                GRID_FAINT
            };
            let top = if on_bar { area.top() - 8.0 } else { area.top() - 4.0 };
            ruler.line_segment([pos2(x, top), pos2(x, area.bottom())], stroke(1.0, color));
            if (beats / labels - (beats / labels).round()).abs() < 1.0e-6 && on_beat {
                let label = if on_bar {
                    format!("{bar}")
                } else {
                    format!("{bar}.{}", beat.round() as i64)
                };
                let color = if on_bar { TEXT } else { TEXT_DIM };
                ruler.text(
                    pos2(x + 5.0, rect.top() + 5.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(11.0),
                    color,
                );
            }
            index += 1;
        }
        frame(painter);
        return;
    }

    // Otherwise, a ruler in seconds from the start of the take.
    let steps = [0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0];
    let per_pixel = view.t_span / area.width();
    let step = steps.into_iter().find(|s| s / per_pixel >= 70.0).unwrap_or(60.0);
    let mut tick = (view.t0 / step).ceil().max(0.0) as i32;
    while tick as f32 * step <= view.t0 + view.t_span {
        let t = tick as f32 * step;
        let x = view.x(area, t);
        ruler.line_segment([pos2(x, area.top() - 6.0), pos2(x, area.bottom())], stroke(1.0, GRID));
        let label = if step < 0.1 {
            format!("{t:.2} s")
        } else if step < 1.0 {
            format!("{t:.1} s")
        } else {
            format!("{t:.0} s")
        };
        ruler.text(
            pos2(x + 5.0, rect.top() + 5.0),
            Align2::LEFT_TOP,
            label,
            FontId::proportional(11.0),
            TEXT_DIM,
        );
        tick += 1;
    }
    frame(painter);
}

/// A note is drawn at its exact central pitch, with a thickness that follows the level and a colour
/// that shows its tuning.
#[allow(clippy::too_many_arguments)]
fn draw_note(
    painter: &egui::Painter,
    area: Rect,
    view: &View,
    analysis: &Analysis,
    map: &TimeMap,
    note: &Note,
    shift: f32,
    (hovered, selected): (bool, bool),
) {
    // The note is drawn where it is heard.
    let x_at = |frame: usize| {
        view.x(
            area,
            map.forward_seconds(analysis.sample_rate, analysis.frame_time(frame)),
        )
    };
    let home_start = view.x(area, analysis.frame_time(note.start));
    let home_end = view.x(area, analysis.frame_time(note.end));
    let x_start = x_at(note.start);
    let x_end = x_at(note.end);
    let delayed = (x_start - home_start).abs() > 0.5 || (x_end - home_end).abs() > 0.5;
    if x_end < area.left() || x_start > area.right() {
        return;
    }
    let row_height = area.height() / view.p_span;
    let pitch = note.pitch + shift;
    let center = view.y(area, pitch);
    let peak = analysis.peak_rms.max(1.0e-9);
    let width = (x_end - x_start).max(1.0);

    // A moved note leaves its outline where it was.
    if shift != 0.0 || delayed {
        let home = view.y(area, note.pitch);
        let ghost = Rect::from_min_max(
            pos2(home_start, home - row_height * 0.3),
            pos2(home_end, home + row_height * 0.3),
        );
        painter.rect_stroke(ghost, row_height * 0.3, stroke(1.0, GHOST), egui::StrokeKind::Inside);
        let x = (x_start + x_end) / 2.0;
        let gap = row_height * 0.3 * (center - home).signum();
        if !delayed && (center - home).abs() > row_height * 0.9 {
            painter.line_segment([pos2(x, home + gap), pos2(x, center - gap)], stroke(1.0, GHOST));
        }
    }

    // At most one point every two pixels; the ends are rounded.
    let frames = note.end - note.start;
    let step = ((frames as f32 * 2.0 / width).ceil() as usize).max(1);
    let round = (row_height * 0.35).min(width / 2.0).max(0.5);
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    let mut tallest = 0.0f32;
    let mut frame = note.start;
    loop {
        let level = (analysis.rms[frame.min(note.end - 1)] / peak).sqrt();
        let x = x_at(frame.min(note.end));
        let edge = ((x - x_start).min(x_end - x) / round).clamp(0.0, 1.0);
        let taper = (1.0 - (1.0 - edge) * (1.0 - edge)).sqrt().max(0.25);
        let half = row_height * (0.17 + 0.36 * level) * taper;
        tallest = tallest.max(half);
        top.push(pos2(x, center - half));
        bottom.push(pos2(x, center + half));
        if frame >= note.end {
            break;
        }
        // Tighter points inside the rounded ends.
        let fine = (x - x_start).min(x_end - x) < round + 2.0;
        frame += if fine { 1 } else { step };
    }

    let base = tuning_color(pitch);
    let fill = if hovered { mix(base, Color32::WHITE, 0.28) } else { base };
    let shadow = mix(fill, Color32::BLACK, 0.22);
    let mut mesh = Mesh::default();
    for (a, b) in top.iter().zip(&bottom) {
        mesh.colored_vertex(*a, fill);
        mesh.colored_vertex(*b, shadow);
    }
    for i in 0..top.len() as u32 - 1 {
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        mesh.add_triangle(2 * i + 1, 2 * i + 3, 2 * i + 2);
    }
    painter.add(Shape::mesh(mesh));

    let mut outline: Vec<Pos2> = top;
    outline.extend(bottom.into_iter().rev());
    let edge = if hovered || selected {
        Color32::WHITE
    } else {
        mix(base, Color32::BLACK, 0.55)
    };
    painter.add(Shape::closed_line(
        outline,
        stroke(if selected { 2.0 } else { 1.0 }, edge),
    ));

    // Note name above, when there is room.
    if width >= 30.0 && row_height >= 11.0 {
        painter.text(
            pos2(x_start + 2.0, center - tallest - 3.0),
            Align2::LEFT_BOTTOM,
            note_name(pitch.round() as i32),
            FontId::proportional(10.5),
            if hovered { TEXT } else { mix(base, TEXT, 0.35) },
        );
    }
}

fn draw_pitch_curve(
    painter: &egui::Painter,
    area: Rect,
    view: &View,
    analysis: &Analysis,
    map: &TimeMap,
    edits: &[NoteEdit],
) {
    let frames_per_pixel = view.t_span / area.width() * analysis.sample_rate / analysis.hop as f32;
    // Twice as tight, to stay smooth where time is stretched.
    let step = ((frames_per_pixel / 2.0).floor() as usize).max(1);
    let seen_from = map.inverse_seconds(analysis.sample_rate, view.t0.max(0.0));
    let first = ((seen_from * analysis.sample_rate) as usize / analysis.hop).saturating_sub(step);
    let last_time = map.inverse_seconds(analysis.sample_rate, (view.t0 + view.t_span).max(0.0));
    let last = (((last_time * analysis.sample_rate) as usize / analysis.hop) + step).min(analysis.pitch.len());

    // Only frames that belong to a note are drawn: the rest is detection noise.
    let line = stroke(1.4, CURVE);
    for (note, &edit) in analysis.notes.iter().zip(edits) {
        if note.end < first || note.start > last {
            continue;
        }
        // The curve shows what will be heard: transposed, and reshaped if the drift or the vibrato
        // were reduced.
        let curve = shift::target_curve(analysis, note, edit);
        let mut points: Vec<Pos2> = Vec::new();
        let mut frame = note.start.max(first);
        while frame < note.end.min(last) {
            if !analysis.pitch[frame].is_nan() {
                let pitch = curve[frame - note.start];
                let t = map.forward_seconds(analysis.sample_rate, analysis.frame_time(frame));
                points.push(pos2(view.x(area, t), view.y(area, pitch)));
            }
            frame += step;
        }
        if points.len() > 1 {
            painter.add(Shape::line(points, line));
        }
    }
}

/// During the capture: the envelope of the incoming signal.
fn draw_live(painter: &egui::Painter, rect: Rect, area: Rect, live: &LiveEnvelope, sample_rate: f32, text: &Strings) {
    painter.rect_filled(Rect::from_min_max(rect.min, pos2(rect.right(), area.top())), 0.0, PANEL);
    let full = Rect::from_min_max(pos2(rect.left(), area.top()), rect.max);
    let seconds_per_peak = live.chunk as f32 / sample_rate;
    let elapsed = live.peaks.len() as f32 * seconds_per_peak;
    let span = (elapsed * 1.15).max(8.0);
    let middle = full.center().y;
    let scale = full.height() * 0.42;
    painter.line_segment(
        [pos2(full.left(), middle), pos2(full.right(), middle)],
        stroke(1.0, GRID),
    );
    let columns = full.width() as usize;
    for column in 0..columns {
        let from = (column as f32 / columns as f32 * span / seconds_per_peak) as usize;
        let to = (((column + 1) as f32 / columns as f32 * span / seconds_per_peak) as usize).max(from + 1);
        if from >= live.peaks.len() {
            break;
        }
        let peak = live.peaks[from..to.min(live.peaks.len())]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        let half = (peak.min(1.0).sqrt() * scale).max(0.5);
        let x = full.left() + column as f32 + 0.5;
        painter.line_segment([pos2(x, middle - half), pos2(x, middle + half)], stroke(1.0, RECORD));
    }
    painter.text(
        pos2(full.center().x, full.top() + 26.0),
        Align2::CENTER_CENTER,
        format!("{}  {elapsed:.1} s", text.capturing),
        FontId::proportional(16.0),
        TEXT,
    );
    painter.text(
        pos2(full.center().x, full.top() + 48.0),
        Align2::CENTER_CENTER,
        text.capturing_detail,
        FontId::proportional(12.5),
        TEXT_DIM,
    );
}

/// Overview of the take: level, notes and frame of the visible area. Clicking or dragging moves the
/// view.
fn overview(ui: &mut egui::Ui, rect: Rect, state: &mut State, analysis: Option<&Arc<Analysis>>) {
    let response = ui.interact(rect, ui.id().with("overview"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::from_rgb(17, 18, 22));
    painter.line_segment([rect.left_top(), rect.right_top()], stroke(1.0, GRID_STRONG));
    let Some(analysis) = analysis else {
        return;
    };
    if state.shared.capturing.load(Ordering::Acquire) {
        return;
    }
    let inner = Rect::from_min_max(rect.min + vec2(GUTTER, 5.0), rect.max - vec2(0.0, 5.0));
    let duration = analysis.duration().max(1.0e-3);
    let x_of = |t: f32| inner.left() + t / duration * inner.width();

    // Level.
    let peak = analysis.peak_rms.max(1.0e-9);
    let columns = inner.width() as usize;
    let frames = analysis.rms.len();
    for column in 0..columns {
        let from = column * frames / columns.max(1);
        let to = ((column + 1) * frames / columns.max(1)).max(from + 1).min(frames);
        if from >= to {
            continue;
        }
        let level = analysis.rms[from..to].iter().copied().fold(0.0f32, f32::max) / peak;
        let half = level.sqrt() * inner.height() / 2.0;
        let x = inner.left() + column as f32 + 0.5;
        painter.line_segment(
            [pos2(x, inner.center().y - half), pos2(x, inner.center().y + half)],
            stroke(1.0, Color32::from_rgb(56, 60, 72)),
        );
    }

    // Notes, placed by their relative pitch.
    let shifts = state.shifts(analysis);
    let map = state.time_map(analysis);
    let moved = analysis
        .notes
        .iter()
        .zip(&shifts)
        .map(|(note, shift)| note.pitch + shift);
    let lo = moved.clone().fold(f32::INFINITY, f32::min);
    let hi = moved.clone().fold(f32::NEG_INFINITY, f32::max);
    if lo <= hi {
        let spread = (hi - lo).max(1.0);
        for (note, pitch) in analysis.notes.iter().zip(moved) {
            let y = inner.bottom() - 2.0 - (pitch - lo) / spread * (inner.height() - 4.0);
            let heard = |frame: usize| map.forward_seconds(analysis.sample_rate, analysis.frame_time(frame));
            let from = x_of(heard(note.start));
            let to = x_of(heard(note.end)).max(from + 1.5);
            painter.line_segment([pos2(from, y), pos2(to, y)], stroke(2.5, tuning_color(pitch)));
        }
    }

    // Frame of the visible area.
    let left = x_of(state.view.t0.max(0.0));
    let right = x_of((state.view.t0 + state.view.t_span).min(duration)).max(left + 4.0);
    let window = Rect::from_min_max(pos2(left, rect.top() + 2.0), pos2(right, rect.bottom() - 2.0));
    let dim = Color32::from_black_alpha(110);
    if window.left() > inner.left() {
        painter.rect_filled(
            Rect::from_min_max(pos2(inner.left(), rect.top() + 1.0), pos2(window.left(), rect.bottom())),
            0.0,
            dim,
        );
    }
    if window.right() < inner.right() {
        painter.rect_filled(
            Rect::from_min_max(pos2(window.right(), rect.top() + 1.0), rect.max),
            0.0,
            dim,
        );
    }
    painter.rect_stroke(
        window,
        3.0,
        stroke(1.0, Color32::from_rgb(150, 157, 172)),
        egui::StrokeKind::Inside,
    );

    // The playhead.
    let x = x_of(state.cursor.clamp(0.0, duration));
    let color = if state.moving {
        PLAYHEAD
    } else {
        mix(PLAYHEAD, BACKGROUND, 0.45)
    };
    painter.line_segment(
        [pos2(x, rect.top() + 2.0), pos2(x, rect.bottom() - 2.0)],
        stroke(1.5, color),
    );

    if response.dragged() || response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let t = (pointer.x - inner.left()) / inner.width() * duration;
            state.view.t0 = t - state.view.t_span / 2.0;
            state.view.clamp(analysis.duration());
        }
    }
}

fn hints(ui: &mut egui::Ui, rect: Rect, cursor: Option<(f32, f32)>, over: Option<&str>, text: &Strings) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, PANEL);
    let font = FontId::proportional(11.5);
    let middle = rect.center().y;

    // Colour legend.
    let mut x = rect.left() + 12.0;
    for (color, label) in [
        (IN_TUNE, text.in_tune),
        (NEARLY, text.nearly),
        (OUT_OF_TUNE, text.out_of_tune),
    ] {
        painter.rect_filled(
            Rect::from_center_size(pos2(x + 5.0, middle), vec2(10.0, 10.0)),
            3.0,
            color,
        );
        let used = painter.text(
            pos2(x + 15.0, middle),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            TEXT_DIM,
        );
        x = used.right() + 14.0;
    }

    // Pointer position, otherwise a reminder of the gestures. The right corner is kept for
    // resizing.
    let right = pos2(rect.right() - 26.0, middle);
    let line = match cursor {
        _ if over.is_some() => over.unwrap_or_default().to_owned(),
        Some((t, _)) if t.is_nan() => text.note_gestures.to_owned(),
        Some((t, pitch)) => format!("{}   ·   {:.2} s", note_name(pitch.round() as i32), t.max(0.0)),
        None => text.gestures.to_owned(),
    };
    let color = if cursor.is_some() || over.is_some() {
        TEXT
    } else {
        TEXT_DIM
    };
    if x + 20.0 < right.x {
        painter
            .with_clip_rect(Rect::from_min_max(pos2(x + 10.0, rect.top()), rect.max))
            .text(right, Align2::RIGHT_CENTER, line, font, color);
    }
}

/// Note name with Bitwig's convention: middle C (MIDI 60) is C3.
fn note_name(midi: i32) -> String {
    format!(
        "{}{}",
        NOTE_NAMES[midi.rem_euclid(12) as usize],
        midi.div_euclid(12) - 2
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::AuditionPlayer;
    use crate::Tessiture;
    use parking_lot::Mutex;

    /// The interface without a window or a host: frames are drawn into nothing, the pointer is
    /// moved by hand, and the audio thread runs when asked.
    struct Rig {
        context: egui::Context,
        state: State,
        tasks: Arc<Mutex<Vec<Task>>>,
        /// How many times the playback was recomputed.
        renders: usize,
        player: AuditionPlayer,
        time: f64,
        /// The pointer shape asked for by the last frame.
        cursor: egui::CursorIcon,
        /// The interface is drawn in its resizable window, as in a host, when this is set.
        window: Option<Arc<EguiState>>,
        /// The last frame asked to be drawn again at once.
        redrawn: bool,
    }

    impl Rig {
        /// The demo melody, with `prepare` applied before the interface first sees it.
        fn new(prepare: impl FnOnce(&Shared)) -> Self {
            let plugin = Tessiture::default();
            let shared = plugin.shared.clone();
            shared.load_demo();
            prepare(&shared);
            shared.render();
            let tasks = Arc::new(Mutex::new(Vec::new()));
            let queue = tasks.clone();
            let state = State::new(
                shared,
                Arc::new(RwLock::new("en".to_owned())),
                Arc::new(move |task| queue.lock().push(task)),
                Arc::new(RwLock::new(Scale::default())),
                plugin.params.clone(),
            );
            let mut rig = Self {
                context: egui::Context::default(),
                state,
                tasks,
                renders: 0,
                player: AuditionPlayer::default(),
                time: 0.0,
                cursor: egui::CursorIcon::Default,
                window: None,
                redrawn: false,
            };
            // The first frames lay the interface out: a pointer only finds what was drawn before.
            rig.frame(Vec::new());
            rig.frame(Vec::new());
            rig
        }

        fn analysis(&self) -> Arc<Analysis> {
            self.state.shared.analysis.lock().clone().unwrap()
        }

        /// One frame, a sixtieth of a second after the last, then the tasks it handed to the
        /// host.
        fn frame(&mut self, events: Vec<egui::Event>) {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(940.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            self.time += 1.0 / 60.0;
            let state = &mut self.state;
            let egui_state = self.window.clone();
            let output = self.context.run(input, |context| {
                match &egui_state {
                    Some(egui_state) => window(context, egui_state, state),
                    None => {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(context, |ui| frame(ui, state));
                    }
                }
                repaint(context, state);
            });
            self.redrawn = output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.repaint_delay.is_zero());
            self.cursor = output.platform_output.cursor_icon;
            for task in std::mem::take(&mut *self.tasks.lock()) {
                match task {
                    Task::Analyze | Task::Restore(..) => {}
                    Task::Render => {
                        self.renders += 1;
                        self.state.shared.render();
                    }
                    Task::Audition => self.state.shared.audition(),
                }
            }
        }

        fn button(&mut self, at: Pos2, pressed: bool) {
            self.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        /// A key pressed and let go, with the modifiers held.
        fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
            for pressed in [true, false] {
                self.frame(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }]);
            }
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.button(at, true);
            self.button(at, false);
        }

        /// Presses at `from` and moves to `to` in small steps; the button is still down after.
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.button(from, true);
            for step in 1..=12 {
                let at = from + (to - from) * (step as f32 / 12.0);
                self.frame(vec![egui::Event::PointerMoved(at)]);
            }
        }

        /// What the audio thread does during `seconds`, with the transport as the host left it.
        /// The clock of the interface moves on by as much.
        fn audio(&mut self, seconds: f32) {
            self.time += seconds as f64;
            let shared = &self.state.shared;
            let playing = shared.playing.load(Ordering::Relaxed);
            let mut output = vec![0.0f32; (seconds * 48_000.0) as usize];
            let audition = shared.audition.lock();
            for block in output.chunks_mut(256) {
                let position = self.player.process(&audition, playing, &mut [block]);
                shared
                    .listen_pos
                    .store(position.map_or(-1, |at| at as i64), Ordering::Relaxed);
            }
        }

        /// The point of the ruler above instant `seconds` of the take.
        fn ruler(&self, seconds: f32) -> Pos2 {
            let top = TOOLBAR + EDIT_BAR + SHAPE_BAR;
            let area = Rect::from_min_max(pos2(GUTTER, top + RULER), pos2(940.0, 600.0 - HINTS - OVERVIEW));
            pos2(self.state.view.x(area, seconds), top + RULER / 2.0)
        }

        /// The middle of note `index`, where it is drawn.
        fn note(&self, index: usize) -> Pos2 {
            let analysis = self.analysis();
            let note = &analysis.notes[index];
            let top = TOOLBAR + EDIT_BAR + SHAPE_BAR;
            let area = Rect::from_min_max(pos2(GUTTER, top + RULER), pos2(940.0, 600.0 - HINTS - OVERVIEW));
            let edit = self.state.shared.edits.lock().note(index);
            let map = TimeMap::new(&analysis, &self.state.note_edits(&analysis));
            let middle = analysis.frame_time((note.start + note.end) / 2);
            pos2(
                self.state
                    .view
                    .x(area, map.forward_seconds(analysis.sample_rate, middle)),
                self.state.view.y(area, note.pitch + edit.shift),
            )
        }

        /// Where the control drawn under `label` is.
        fn located(&self, label: &str) -> Rect {
            self.context
                .data(|data| data.get_temp(egui::Id::new(("located", label))))
                .unwrap_or_else(|| panic!("{label} was not drawn"))
        }

        /// The place in the take the plugin is asked to play from, in seconds.
        fn playing_from(&self) -> Option<f32> {
            let audition = self.state.shared.audition.lock();
            audition
                .origin
                .filter(|_| audition.channels.first().is_some_and(|channel| !channel.is_empty()))
                .map(|origin| origin as f32 / 48_000.0)
        }
    }

    /// A click in the ruler puts the playhead there and a drag carries it along, without panning
    /// the view, selecting a note or making a sound.
    #[test]
    fn the_playhead_is_placed_and_dragged_in_the_ruler() {
        let mut rig = Rig::new(|_| {});
        let view = (rig.state.view.t0, rig.state.view.p0);
        assert_eq!(rig.state.cursor, 0.0);

        rig.click(rig.ruler(3.0));
        assert!((rig.state.cursor - 3.0).abs() < 0.02, "{}", rig.state.cursor);

        rig.drag(rig.ruler(1.0), rig.ruler(5.5));
        assert!((rig.state.cursor - 5.5).abs() < 0.02, "{}", rig.state.cursor);
        // Carried past the end of the take, it stops there.
        let end = rig.analysis().duration();
        rig.frame(vec![egui::Event::PointerMoved(rig.ruler(end + 3.0))]);
        assert_eq!(rig.state.cursor, end);
        rig.button(rig.ruler(end + 3.0), false);
        rig.frame(Vec::new());

        assert_eq!((rig.state.view.t0, rig.state.view.p0), view);
        assert!(!rig.state.listening && !rig.state.moving && rig.state.selected.is_none());
        assert_eq!(rig.playing_from(), None);
        assert_eq!(rig.renders, 0);

        // Below the ruler, the same gesture pans the view and leaves the playhead alone.
        let below = |seconds: f32| rig.ruler(seconds) + vec2(0.0, 300.0);
        let (from, to) = (below(2.05), below(1.0));
        rig.drag(from, to);
        rig.button(to, false);
        assert_eq!(rig.state.cursor, end);
        assert!(rig.state.view.t0 > view.0);
    }

    /// A double-click in the ruler plays the take from there; dragging the playhead while it
    /// plays goes back or jumps ahead; at the end of the take it stops by itself.
    #[test]
    fn the_take_is_played_from_the_playhead_and_follows_it() {
        let mut rig = Rig::new(|_| {});
        let at = rig.ruler(2.0);
        rig.click(at);
        rig.click(at);
        assert!(rig.state.listening);
        let from = rig.playing_from().expect("the take is played");
        assert!((from - 2.0).abs() < 0.02, "{from}");

        rig.audio(0.5);
        rig.frame(Vec::new());
        assert!(rig.state.moving);
        assert!((rig.state.cursor - (from + 0.5)).abs() < 0.01, "{}", rig.state.cursor);

        // Back to the first second, by dragging the playhead: the sound follows.
        let (grabbed, dropped) = (rig.ruler(rig.state.cursor), rig.ruler(1.0));
        rig.drag(grabbed, dropped);
        assert!((rig.state.cursor - 1.0).abs() < 0.02, "held at {}", rig.state.cursor);
        rig.button(dropped, false);
        rig.frame(Vec::new());
        let from = rig.playing_from().expect("the take is still played");
        assert!((from - 1.0).abs() < 0.02, "{from}");
        rig.audio(0.25);
        rig.frame(Vec::new());
        assert!(rig.state.listening && rig.state.moving);
        assert!((rig.state.cursor - (from + 0.25)).abs() < 0.01, "{}", rig.state.cursor);

        // An edit made meanwhile is heard without losing the place.
        rig.state.shared.set_shift(0, 2.0);
        rig.state.render();
        rig.frame(Vec::new());
        assert_eq!(rig.renders, 1);
        let resumed = rig.playing_from().expect("the take goes on");
        assert!((resumed - (from + 0.25)).abs() < 0.01, "{resumed}");

        // To the end of the take: the plugin falls silent and the button is ready again.
        rig.audio(rig.analysis().duration());
        rig.frame(Vec::new());
        rig.frame(Vec::new());
        assert!(!rig.state.listening && !rig.state.moving);
    }

    /// The button plays from the playhead and stops there; from the end, it starts over.
    #[test]
    fn the_listen_button_plays_and_stops() {
        let mut rig = Rig::new(|_| {});
        rig.click(rig.ruler(4.0));
        let button = rig.located(rig.state.text.listen).center();
        rig.click(button);
        assert!(rig.state.listening);
        let from = rig.playing_from().expect("the take is played");
        assert!((from - 4.0).abs() < 0.02, "{from}");
        rig.audio(0.3);
        rig.frame(Vec::new());

        rig.click(button);
        assert!(!rig.state.listening);
        assert_eq!(rig.playing_from(), None);
        rig.audio(0.1);
        rig.frame(Vec::new());
        assert!(!rig.state.moving);
        assert!((rig.state.cursor - (from + 0.3)).abs() < 0.01, "{}", rig.state.cursor);

        let end = rig.analysis().duration();
        rig.click(rig.ruler(end + 0.1));
        assert_eq!(rig.state.cursor, end);
        rig.click(button);
        assert_eq!(rig.playing_from(), Some(0.0));
    }

    /// While the host plays, its playhead is the one shown: the plugin neither moves it nor plays
    /// over it.
    #[test]
    fn the_host_leads_while_it_plays() {
        let mut rig = Rig::new(|_| {});
        let analysis = rig.analysis();
        let shared = rig.state.shared.clone();
        rig.click(rig.ruler(2.0));
        rig.click(rig.ruler(2.0));
        assert!(rig.state.listening);

        shared.playing.store(true, Ordering::Relaxed);
        shared
            .play_pos
            .store(analysis.start_pos + 4 * 48_000, Ordering::Relaxed);
        rig.audio(0.1);
        rig.frame(Vec::new());
        assert!(!rig.state.listening && rig.state.moving);
        assert_eq!(rig.state.cursor, 4.0);

        rig.click(rig.ruler(1.0));
        rig.click(rig.ruler(1.0));
        rig.click(rig.located(rig.state.text.listen).center());
        assert!(!rig.state.listening);
        assert_eq!(rig.state.cursor, 4.0);

        // The host stops: the playhead stays where it stopped, and the plugin can play again.
        shared.playing.store(false, Ordering::Relaxed);
        rig.frame(Vec::new());
        rig.frame(Vec::new());
        assert!(!rig.state.moving);
        assert_eq!(rig.state.cursor, 4.0);
        rig.click(rig.located(rig.state.text.listen).center());
        assert_eq!(rig.playing_from(), Some(4.0));
    }

    /// The timbre and breath sliders act on the notes taken far down, each on its own setting, in
    /// one undo step and one rendering per gesture. With no such note, they rest.
    #[test]
    fn the_timbre_and_breath_sliders_set_the_notes_taken_far_down() {
        let mut rig = Rig::new(|shared| {
            assert!(shared.transpose_all(-12.0));
        });
        let shared = rig.state.shared.clone();
        let notes = rig.analysis().notes.len();
        let rail = |rig: &Rig, label: &str, share: f32| {
            let slider = rig.located(label);
            pos2(slider.left() + 2.0 + share * 72.0, slider.center().y)
        };

        let (from, to) = (rail(&rig, "Timbre", 0.5), rail(&rig, "Timbre", 1.0));
        rig.drag(from, to);
        rig.button(to, false);
        rig.frame(Vec::new());
        {
            let edits = shared.edits.lock();
            assert!(edits.timbre.iter().all(|&timbre| timbre > 1.9), "{:?}", edits.timbre);
            assert_eq!(edits.breath, vec![1.0; notes]);
            assert!(edits.can_undo());
        }
        assert_eq!(rig.renders, 1);

        // The breath of one note only, once it is selected.
        rig.state.selected = Some(3);
        rig.frame(Vec::new());
        let (from, to) = (rail(&rig, "Breath", 0.5), rail(&rig, "Breath", 0.0));
        rig.drag(from, to);
        rig.button(to, false);
        rig.frame(Vec::new());
        {
            let edits = shared.edits.lock();
            assert!(edits.breath[3] < 0.1, "{:?}", edits.breath);
            assert!((0..notes)
                .filter(|&note| note != 3)
                .all(|note| edits.breath[note] == 1.0));
            assert!(edits.timbre.iter().all(|&timbre| timbre > 1.9));
        }
        assert_eq!(rig.renders, 2);
        shared.undo();
        shared.undo();
        assert_eq!(shared.edits.lock().timbre, vec![1.0; notes]);
        assert_eq!(shared.edits.lock().breath, vec![1.0; notes]);

        // A take left where it was sung: nothing to set.
        let mut rig = Rig::new(|_| {});
        let (from, to) = (rail(&rig, "Timbre", 0.5), rail(&rig, "Timbre", 1.0));
        rig.drag(from, to);
        rig.button(to, false);
        rig.frame(Vec::new());
        assert_eq!(rig.state.shared.edits.lock().timbre, vec![1.0; notes]);
        assert_eq!(rig.renders, 0);
    }

    /// Dragging a note up transposes it, in one undo step. If the notes change under the gesture
    /// (a state restored by the host, for one), the note that is no longer there is let go
    /// instead of being looked up.
    #[test]
    fn a_dragged_note_that_disappears_is_let_go() {
        let mut rig = Rig::new(|_| {});
        let last = rig.analysis().notes.len() - 1;
        let from = rig.note(last);
        rig.drag(from, from - vec2(0.0, 60.0));
        assert_eq!(rig.state.drag.as_ref().map(|drag| drag.note), Some(last));
        assert!(rig.state.shared.edits.lock().shifts[last] > 0.5);

        // The take loses its last notes while the button is still down.
        let analysis = rig.analysis();
        let fewer = analysis.with_notes(analysis.notes[..3].to_vec());
        *rig.state.shared.analysis.lock() = Some(Arc::new(fewer));
        rig.frame(vec![egui::Event::PointerMoved(from - vec2(0.0, 80.0))]);
        assert!(rig.state.drag.is_none());
        rig.button(from - vec2(0.0, 80.0), false);
        rig.frame(Vec::new());
    }

    /// A gesture that is let go with the note back where it started leaves no step to undo
    /// behind.
    #[test]
    fn a_gesture_let_go_with_nothing_moved_leaves_no_undo_step() {
        let mut rig = Rig::new(|_| {});
        let shared = rig.state.shared.clone();
        let from = rig.note(1);
        // A first gesture puts the note on the scale, where the pointer finds it again.
        rig.drag(from, from - vec2(0.0, 60.0));
        rig.frame(vec![egui::Event::PointerMoved(from)]);
        rig.button(from, false);
        rig.frame(Vec::new());
        let snapped = shared.edits.lock().shifts[1];
        assert!(snapped != 0.0 && rig.state.drag.is_none());
        // Up, and back down to where the note was, the button still held.
        rig.drag(from, from - vec2(0.0, 60.0));
        assert!(shared.edits.lock().shifts[1] > 0.5);
        rig.frame(vec![egui::Event::PointerMoved(from)]);
        assert!(rig.state.drag.is_some());
        assert_eq!(shared.edits.lock().shifts[1], snapped);
        // A capture starts while the button is still down.
        shared.capturing.store(true, Ordering::Release);
        rig.frame(Vec::new());
        assert!(rig.state.drag.is_none());
        shared.capturing.store(false, Ordering::Release);
        // The only step left to undo is the first gesture.
        assert!(shared.undo());
        assert_eq!(shared.edits.lock().shifts[1], 0.0, "an empty undo step was left");
        assert!(!shared.edits.lock().can_undo());
    }

    /// The keyboard: the arrows select a note and move it along the scale, Delete puts it back,
    /// Ctrl + Z and Ctrl + Shift + Z undo and redo, Space plays the take and stops it.
    #[test]
    fn the_keyboard_selects_moves_restores_undoes_and_listens() {
        use egui::{Key, Modifiers};
        let none = Modifiers::NONE;
        let mut rig = Rig::new(|_| {});
        *rig.state.scale.write() = Scale {
            root: 0,
            kind: ScaleKind::Major,
        };
        let analysis = rig.analysis();
        let shared = rig.state.shared.clone();
        let heard = |index: usize| analysis.notes[index].pitch + shared.edits.lock().shifts[index];

        // Right selects the first note, then the next ones; Left goes back, and stops at the ends.
        rig.key(Key::ArrowRight, none);
        assert_eq!(rig.state.selected, Some(0));
        rig.key(Key::ArrowRight, none);
        rig.key(Key::ArrowRight, none);
        assert_eq!(rig.state.selected, Some(2));
        rig.key(Key::ArrowLeft, none);
        assert_eq!(rig.state.selected, Some(1));
        assert_eq!(rig.renders, 0);

        // Note 1 was sung a little above C: Up takes it to D, Up again to E, Down back to D. Each
        // press is one rendering and one undo step.
        assert!((heard(1) - 60.15).abs() < 0.1);
        rig.key(Key::ArrowUp, none);
        assert_eq!(heard(1), 62.0);
        rig.key(Key::ArrowUp, none);
        assert_eq!(heard(1), 64.0);
        rig.key(Key::ArrowDown, none);
        assert_eq!(heard(1), 62.0);
        assert_eq!(rig.renders, 3);
        // With Alt, a plain semitone, off the scale.
        rig.key(Key::ArrowUp, Modifiers::ALT);
        assert_eq!(heard(1), 63.0);

        // Ctrl + Z goes back one press at a time, Ctrl + Shift + Z and Ctrl + Y forward again.
        rig.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(heard(1), 62.0);
        rig.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(heard(1), 64.0);
        rig.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(heard(1), 62.0);
        rig.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(heard(1), 63.0);

        // Delete puts the selected note back as it was sung, and that is undone like the rest.
        rig.key(Key::Delete, none);
        assert_eq!(shared.edits.lock().note(1), NoteEdit::NONE);
        rig.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(heard(1), 63.0);
        rig.key(Key::Backspace, none);
        assert_eq!(shared.edits.lock().note(1), NoteEdit::NONE);
        // A note cannot be taken further than an octave.
        for _ in 0..12 {
            rig.key(Key::ArrowDown, none);
        }
        // The C an octave below is a little more than an octave away: the note stops on the D.
        assert!(shared.edits.lock().shifts[1] >= -MAX_SHIFT - 1.0e-4);
        assert_eq!(heard(1), 50.0);

        // Space plays the take from the cursor, and stops it.
        rig.key(Key::Space, none);
        assert!(rig.state.listening);
        assert_eq!(rig.playing_from(), Some(0.0));
        rig.audio(0.2);
        rig.key(Key::Space, none);
        assert!(!rig.state.listening);
        // While the host plays, Space is left alone.
        shared.playing.store(true, Ordering::Relaxed);
        rig.key(Key::Space, none);
        assert!(!rig.state.listening);
        shared.playing.store(false, Ordering::Relaxed);

        // With no note selected, the arrows that move a note and Delete do nothing.
        let mut rig = Rig::new(|_| {});
        rig.key(Key::ArrowUp, none);
        rig.key(Key::Delete, none);
        assert_eq!(rig.renders, 0);
        assert!(!rig.state.shared.edits.lock().any() && !rig.state.shared.edits.lock().can_undo());
        // Left from nowhere selects the last note, and the view follows it.
        rig.state.view.zoom_time(6.0, 0.5);
        rig.key(Key::ArrowLeft, none);
        let last = rig.analysis().notes.len() - 1;
        assert_eq!(rig.state.selected, Some(last));
        let start = rig.analysis().frame_time(rig.analysis().notes[last].start);
        assert!((rig.state.view.t0..rig.state.view.t0 + rig.state.view.t_span).contains(&start));
    }

    /// The window is not painted on every frame for as long as it is open: only while something
    /// moves (the playhead, a capture, a correction being computed, a gesture), once when another
    /// thread changed what is shown, and now and then otherwise.
    #[test]
    fn the_interface_is_only_drawn_when_something_changes() {
        let mut rig = Rig::new(|_| {});
        let drawn = |rig: &mut Rig, frames: usize| {
            (0..frames)
                .filter(|_| {
                    rig.frame(Vec::new());
                    rig.redrawn
                })
                .count()
        };
        drawn(&mut rig, 10);
        // Two seconds with nothing going on: a few safety redraws (egui draws two frames for each),
        // not a hundred and twenty.
        let idle = drawn(&mut rig, 120);
        assert!((2..=10).contains(&idle), "{idle} redraws while idle");

        // The take played from the plugin: the playhead moves on every frame.
        rig.key(egui::Key::Space, egui::Modifiers::NONE);
        assert!(rig.state.listening);
        rig.audio(0.1);
        assert_eq!(drawn(&mut rig, 20), 20);
        rig.key(egui::Key::Space, egui::Modifiers::NONE);
        drawn(&mut rig, 10);
        assert!(drawn(&mut rig, 60) <= 6);

        // The host starts playing: seen at once, and followed while its playhead is in the take.
        let shared = rig.state.shared.clone();
        let start = rig.analysis().start_pos;
        shared.playing.store(true, Ordering::Relaxed);
        let mut followed = 0;
        for frame in 0..20 {
            shared.play_pos.store(start + 48_000 + frame * 800, Ordering::Relaxed);
            rig.frame(Vec::new());
            followed += rig.redrawn as usize;
        }
        assert_eq!(followed, 20);
        shared.playing.store(false, Ordering::Relaxed);
        rig.frame(Vec::new());
        assert!(rig.redrawn, "the host stopping is not shown");
        drawn(&mut rig, 10);

        // A correction computed elsewhere, a capture, a take restored by the host: each is shown.
        shared.request_render();
        assert_eq!(drawn(&mut rig, 5), 5);
        shared.render();
        drawn(&mut rig, 10);
        assert!(drawn(&mut rig, 60) <= 6);
        shared.armed.store(true, Ordering::Release);
        rig.frame(Vec::new());
        assert!(rig.redrawn);
        shared.capturing.store(true, Ordering::Release);
        assert_eq!(drawn(&mut rig, 10), 10);
        shared.capturing.store(false, Ordering::Release);
        shared.armed.store(false, Ordering::Release);
        drawn(&mut rig, 10);
        shared.load_demo();
        rig.frame(Vec::new());
        assert!(rig.redrawn, "a new take is not shown");
    }

    /// A correction that takes a while to compute is announced in the top bar, and only then.
    #[test]
    fn a_pending_rendering_is_announced() {
        let mut rig = Rig::new(|_| {});
        rig.state.shared.set_shift(0, 2.0);
        rig.state.render();
        rig.frame(Vec::new());
        // The host ran it at once: nothing to announce.
        assert!(!rig.state.computing && rig.renders == 1);

        // A rendering the host has not finished yet.
        rig.state.shared.request_render();
        rig.frame(Vec::new());
        assert!(!rig.state.computing, "announced before it could be noticed");
        for _ in 0..12 {
            rig.frame(Vec::new());
        }
        assert!(rig.state.computing);
        rig.state.shared.render();
        rig.frame(Vec::new());
        assert!(!rig.state.computing);
    }

    #[test]
    fn the_window_is_resized_by_its_corner() {
        // The size the interface last asked the host for, read from the state's debug form: the
        // request itself is private to nih-plug.
        fn asked(state: &EguiState) -> String {
            let text = format!("{state:?}");
            let from = text.find("requested_size").expect("no request in the state");
            text[from..].to_owned()
        }

        let mut rig = Rig::new(|_| {});
        let egui_state = EguiState::from_size(940, 600);
        rig.window = Some(egui_state.clone());
        theme(&rig.context);
        rig.frame(Vec::new());
        rig.frame(Vec::new());
        assert!(asked(&egui_state).contains("None"), "{}", asked(&egui_state));

        // The corner shows that it resizes, and says so.
        let corner = pos2(940.0 - GRIP / 2.0, 600.0 - GRIP / 2.0);
        rig.frame(vec![egui::Event::PointerMoved(corner)]);
        rig.frame(Vec::new());
        assert_eq!(rig.cursor, egui::CursorIcon::ResizeNwSe);
        assert_eq!(rig.state.hint, Some(rig.state.text.resize_hint));

        // Dragged outwards, it asks for a window that much larger.
        rig.drag(corner, corner + vec2(200.0, 120.0));
        assert!(asked(&egui_state).contains("(1140, 720)"), "{}", asked(&egui_state));

        // Dragged far inwards, it stops at the smallest size the interface fits in.
        rig.frame(vec![egui::Event::PointerMoved(pos2(300.0, 200.0))]);
        assert!(asked(&egui_state).contains("(940, 420)"), "{}", asked(&egui_state));
        rig.button(pos2(300.0, 200.0), false);

        // Elsewhere the pointer keeps its usual shape.
        rig.frame(vec![egui::Event::PointerMoved(pos2(500.0, 590.0))]);
        rig.frame(Vec::new());
        assert_ne!(rig.cursor, egui::CursorIcon::ResizeNwSe);
        assert_ne!(rig.state.hint, Some(rig.state.text.resize_hint));
    }

    /// What came of a capture that was cut by a jump of the transport is said in the top bar as
    /// soon as it is known, for a while, and then taken down.
    #[test]
    fn a_capture_cut_by_a_jump_is_announced_for_a_while() {
        let mut rig = Rig::new(|_| {});
        let shared = rig.state.shared.clone();
        for _ in 0..40 {
            rig.frame(Vec::new());
        }
        assert!(rig.state.notice.is_none());
        shared.set_notice(Notice::JumpTooShort);
        rig.frame(Vec::new());
        assert!(rig.redrawn, "the notice is not shown");
        assert_eq!(rig.state.notice.map(|(notice, _)| notice), Some(Notice::JumpTooShort));
        // Still there a few seconds later, gone after that.
        for _ in 0..(60.0 * (NOTICE_SECONDS - 1.0)) as usize {
            rig.frame(Vec::new());
        }
        assert_eq!(shared.notice(), Notice::JumpTooShort);
        for _ in 0..90 {
            rig.frame(Vec::new());
        }
        assert!(rig.state.notice.is_none());
        assert_eq!(shared.notice(), Notice::None);
    }

    /// A widget that merely has the focus, as after Tab, does not cut the shortcuts off; a value
    /// being typed in does, since its keys are its own.
    #[test]
    fn the_shortcuts_only_stop_while_a_value_is_typed_in() {
        use egui::{Key, Modifiers};
        let mut rig = Rig::new(|_| {});
        let shared = rig.state.shared.clone();
        let (mut plain, mut text) = (0, 0);
        for _ in 0..60 {
            rig.key(Key::Tab, Modifiers::NONE);
            rig.frame(Vec::new());
            if rig.context.memory(|memory| memory.focused()).is_none() {
                continue;
            }
            shared.push_undo();
            shared.set_shift(0, 2.0);
            rig.key(Key::Z, Modifiers::COMMAND);
            let undone = shared.edits.lock().shifts[0] == 0.0;
            if typing(&rig.context) {
                text += 1;
                assert!(!undone, "Ctrl + Z was taken from a value being typed in");
                assert!(shared.undo());
            } else {
                plain += 1;
                assert!(undone, "a widget with the focus cut the shortcuts off");
            }
        }
        assert!(
            plain > 0 && text > 0,
            "{plain} plain widgets and {text} text fields had the focus"
        );
    }
}
