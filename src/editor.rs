//! Interface: toolbar, piano roll of the analysed take, overview and help bar.

use crate::analysis::{Analysis, Note};
use crate::capture::{CaptureBuffer, Shared};
use crate::grid::Tempo;
use crate::i18n::{Lang, Strings};
use crate::scale::{Scale, ScaleKind};
use crate::shift::{self, NoteEdit, TimeMap, MAX_SHIFT, MAX_TIME_SHIFT};
use crate::{Task, Tessiture, TessitureParams, REVISIONS};
use nih_plug::prelude::{AsyncExecutor, Editor};
use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke,
};
use nih_plug_egui::resizable_window::ResizableWindow;
use nih_plug_egui::{create_egui_editor, EguiState};
use parking_lot::RwLock;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const TOOLBAR: f32 = 44.0;
const EDIT_BAR: f32 = 40.0;
const GUTTER: f32 = 52.0;
const RULER: f32 = 22.0;
const OVERVIEW: f32 = 46.0;
const HINTS: f32 = 24.0;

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

    fn fit(analysis: &Analysis) -> Self {
        let duration = analysis.duration().max(0.5);
        let (lo, hi) = note_range(analysis).unwrap_or((54.0, 66.0));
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

/// Range of the detected notes or, failing that, of the pitch curve.
fn note_range(analysis: &Analysis) -> Option<(f32, f32)> {
    let mut pitches = analysis.notes.iter().map(|note| note.pitch);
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
    executor: AsyncExecutor<Tessiture>,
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
}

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

    /// Where each instant of the take ends up once the notes are shifted in time.
    fn time_map(&self, analysis: &Analysis) -> TimeMap {
        TimeMap::new(analysis, &self.note_edits(analysis))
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
        if !self.shared.playing.load(Ordering::Relaxed) {
            self.shared.request_audition(note);
            self.executor.execute_background(Task::Audition);
        }
    }

    /// Asks for the playback to be recomputed after a change.
    fn render(&self) {
        self.changed.store(true, Ordering::Relaxed);
        self.executor.execute_background(Task::Render);
    }
}

pub fn create(
    egui_state: Arc<EguiState>,
    shared: Arc<Shared>,
    language: Arc<RwLock<String>>,
    executor: AsyncExecutor<Tessiture>,
    scale: Arc<RwLock<Scale>>,
    params: Arc<TessitureParams>,
) -> Option<Box<dyn Editor>> {
    let window_state = egui_state.clone();
    create_egui_editor(
        egui_state,
        State {
            shared,
            view: View::DEFAULT,
            framed: None,
            live: LiveEnvelope::default(),
            language,
            text: Lang::system().strings(),
            executor,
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
        },
        |ctx, _| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = PANEL;
            visuals.window_fill = Color32::from_rgb(38, 41, 50);
            visuals.slider_trailing_fill = true;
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
        },
        move |ctx, setter, state| {
            ResizableWindow::new("tessiture")
                .min_size(vec2(940.0, 420.0))
                .show(ctx, window_state.as_ref(), |ui| {
                    let analysis = state.shared.analysis.lock().clone();
                    state.text = Lang::from_setting(&state.language.read()).strings();
                    let full = ui.max_rect();
                    let (toolbar_rect, rest) = full.split_top_bottom_at_y(full.top() + TOOLBAR);
                    let (edit_rect, rest) = rest.split_top_bottom_at_y(rest.top() + EDIT_BAR);
                    let (rest, hints_rect) = rest.split_top_bottom_at_y(rest.bottom() - HINTS);
                    let (roll_rect, overview_rect) = rest.split_top_bottom_at_y(rest.bottom() - OVERVIEW);

                    toolbar(ui, toolbar_rect, state, analysis.as_deref());
                    edit_bar(ui, edit_rect, state, analysis.as_deref());
                    let cursor = piano_roll(ui, roll_rect, state, analysis.clone());
                    overview(ui, overview_rect, state, analysis.as_deref());
                    hints(ui, hints_rect, cursor, state.text);
                });
            // The host does not know that the take and the corrections are part of the plugin
            // state: a hidden parameter is bumped so that it considers the project modified.
            if state.changed.swap(false, Ordering::Relaxed) {
                let revision = &state.revision.revision;
                setter.begin_set_parameter(revision);
                setter.set_parameter(revision, (revision.value() + 1) % REVISIONS);
                setter.end_set_parameter(revision);
            }
            // The take being recorded and the playhead move without any user action.
            ctx.request_repaint();
        },
    )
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
        }

        let has_take = analysis.is_some() || !shared.capture.lock().is_empty();
        if button(ui, text.clear, 76.0, has_take && !capturing && !armed)
            .on_hover_text(text.clear_tip)
            .clicked()
        {
            shared.clear();
            state.changed.store(true, Ordering::Relaxed);
        }

        // Undo and comparison with the original.
        ui.add_space(6.0);
        let (edited, can_undo) = {
            let edits = shared.edits.lock();
            (edits.any(), edits.can_undo())
        };
        if button(ui, text.undo, 76.0, can_undo && !capturing)
            .on_hover_text(text.undo_tip)
            .clicked()
        {
            shared.undo();
            state.render();
        }
        let original = shared.listen_original.load(Ordering::Relaxed);
        if toggle(ui, text.original, 76.0, edited, original)
            .on_hover_text(text.original_tip)
            .clicked()
        {
            shared.listen_original.store(!original, Ordering::Relaxed);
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

        ui.add_space(8.0);
        let (status, color) = if capturing {
            let seconds = shared.capture.lock().seconds();
            (format!("{}  {seconds:.1} s", text.capturing), RECORD)
        } else if armed {
            (text.armed.to_owned(), TEXT)
        } else if analyzing {
            (text.analyzing.to_owned(), TEXT)
        } else if let Some(analysis) = analysis {
            let notes = (text.notes_detected)(analysis.notes.len());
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
                    state.view = View::fit(analysis);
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

/// Second bar: the scale, the global corrections, and the shape (drift, vibrato) of the selected
/// note or, with no selection, of every note.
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
        let caption = |ui: &mut egui::Ui, label: &str| {
            ui.label(RichText::new(label).size(12.5).color(TEXT_DIM));
        };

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

        // Shape of the notes.
        ui.add_space(2.0);
        let target = state.selected.filter(|&index| index < notes);
        let (mut drift, mut vibrato) = {
            let edits = shared.edits.lock();
            match target {
                Some(index) => (edits.note(index).drift, edits.note(index).vibrato),
                None if notes > 0 => {
                    let mean = |amounts: &[f32]| amounts.iter().sum::<f32>() / amounts.len().max(1) as f32;
                    (mean(&edits.drift), mean(&edits.vibrato))
                }
                None => (1.0, 1.0),
            }
        };
        (drift, vibrato) = ((drift * 100.0).round(), (vibrato * 100.0).round());
        let shown = (drift, vibrato);
        let whose = match (target, analysis) {
            (Some(index), Some(analysis)) => {
                let pitch = analysis.notes[index].pitch + shared.edits.lock().note(index).shift;
                format!("{} {}", text.note, note_name(pitch.round() as i32))
            }
            _ => text.all_notes.to_owned(),
        };
        ui.label(
            RichText::new(whose)
                .size(12.5)
                .color(if editable { TEXT } else { TEXT_DIM }),
        );
        ui.add_enabled_ui(editable, |ui| {
            ui.spacing_mut().slider_width = 40.0;
            caption(ui, text.drift);
            ui.add(
                egui::Slider::new(&mut drift, 0.0..=100.0)
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .on_hover_text(text.drift_tip);
            caption(ui, text.vibrato);
            ui.add(
                egui::Slider::new(&mut vibrato, 0.0..=100.0)
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .on_hover_text(text.vibrato_tip);
        });

        if editable && (drift, vibrato) != shown {
            // One slider gesture = a single undo step.
            if !state.shaping {
                shared.push_undo();
                state.shaping = true;
            }
            let range = match target {
                Some(index) => index..index + 1,
                None => 0..notes,
            };
            for index in range {
                let current = shared.edits.lock().note(index);
                let amount = |before: f32, after: f32, kept: f32| if before != after { after / 100.0 } else { kept };
                shared.set_shape(
                    index,
                    amount(shown.0, drift, current.drift),
                    amount(shown.1, vibrato, current.vibrato),
                );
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
        state.view = View::fit(analysis.as_ref().unwrap());
        state.selected = None;
        // A take that was just captured changes the project; a reloaded one does not.
        if std::mem::take(&mut state.captured) {
            state.changed.store(true, Ordering::Relaxed);
        }
    }
    state.framed = analysis.clone();

    let capturing = state.shared.capturing.load(Ordering::Acquire);
    if capturing {
        state.captured = true;
        let capture = state.shared.capture.lock().clone();
        state.live.update(&capture);
        draw_live(&painter, rect, area, &state.live, capture.sample_rate, state.text);
        return None;
    }

    let duration = analysis.as_ref().map_or(0.0, |a| a.duration());
    let mut shifts = analysis.as_ref().map_or_else(Vec::new, |a| state.shifts(a));
    if let Some(analysis) = &analysis {
        let map = state.time_map(analysis);
        let on_note = edit_notes(ui, &response, area, state, analysis, &mut shifts, &map);
        if state.menu.is_some() {
            response.context_menu(|ui| note_menu(ui, state, analysis));
        }
        navigate(ui, &response, area, &mut state.view, analysis, !on_note);
        state.view.clamp(duration);
    } else {
        state.view = View::DEFAULT;
        state.drag = None;
    }
    let view = state.view;
    // TESSITURE_NO_HOVER=1 ignores hovering, for screenshots without a pointer.
    static NO_HOVER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let no_hover = *NO_HOVER.get_or_init(|| std::env::var_os("TESSITURE_NO_HOVER").is_some());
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
    let map = TimeMap::new(&analysis, &edits);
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
        .or_else(|| cursor.and_then(|(t, pitch)| note_at(&analysis, &shifts, map.inverse_seconds(rate, t), pitch)));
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
        let start = analysis.frame_time(analysis.notes[drag.note].start);
        let heard = map.forward_seconds(rate, start);
        let per_second = area.width() / view.t_span;
        let line = grid.nearest(heard as f64, grid.step(per_second as f64, GRID_SPACING)) as f32;
        if heard != start && (line - heard).abs() * per_second < 1.0 {
            let x = view.x(area, line);
            roll.line_segment([pos2(x, area.top()), pos2(x, area.bottom())], stroke(1.5, ACCENT));
        }
    }

    // Host playhead.
    if state.shared.playing.load(Ordering::Relaxed) {
        let position = state.shared.play_pos.load(Ordering::Relaxed) - analysis.start_pos;
        let t = position as f32 / analysis.sample_rate;
        if (0.0..=duration).contains(&t) {
            let x = view.x(area, t);
            let ruler = painter.with_clip_rect(Rect::from_min_max(pos2(area.left(), rect.top()), rect.max));
            ruler.line_segment(
                [pos2(x, rect.top() + 8.0), pos2(x, area.bottom())],
                stroke(1.5, PLAYHEAD),
            );
            ruler.add(Shape::convex_polygon(
                vec![
                    pos2(x - 5.0, rect.top() + 6.0),
                    pos2(x + 5.0, rect.top() + 6.0),
                    pos2(x, rect.top() + 14.0),
                ],
                PLAYHEAD,
                Stroke::NONE,
            ));
        }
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
            None => state.shared.stop_audition(),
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
    if item(ui, text.menu_restore, !edit.is_none()) {
        done(state, &|| {
            shared.set_shift(index, 0.0);
            shared.set_shape(index, 1.0, 1.0);
            shared.set_time(index, 0.0);
            true
        });
        ui.close_menu();
    }
}

/// Wheel: vertical scroll, Shift + wheel: horizontal scroll, Ctrl + wheel: time zoom (with Shift:
/// pitch zoom), drag: pan the view, double-click: show all.
fn navigate(ui: &egui::Ui, response: &egui::Response, area: Rect, view: &mut View, analysis: &Analysis, free: bool) {
    // `free` is false when the current click or drag is about a note.
    if free && response.double_clicked() {
        *view = View::fit(analysis);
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
fn overview(ui: &mut egui::Ui, rect: Rect, state: &mut State, analysis: Option<&Analysis>) {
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

    if response.dragged() || response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let t = (pointer.x - inner.left()) / inner.width() * duration;
            state.view.t0 = t - state.view.t_span / 2.0;
            state.view.clamp(analysis.duration());
        }
    }
}

fn hints(ui: &mut egui::Ui, rect: Rect, cursor: Option<(f32, f32)>, text: &Strings) {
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
        Some((t, _)) if t.is_nan() => text.note_gestures.to_owned(),
        Some((t, pitch)) => format!("{}   ·   {:.2} s", note_name(pitch.round() as i32), t.max(0.0)),
        None => text.gestures.to_owned(),
    };
    let color = if cursor.is_some() { TEXT } else { TEXT_DIM };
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
