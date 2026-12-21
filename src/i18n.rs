//! Interface texts, in French and in English.
//!
//! To add a language: a variant in [`Lang`], its code in `ALL`, `code()` and `strings()`, then a
//! translated [`Strings`] constant. The compiler flags any missing text.

use crate::scale::ScaleKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Fr, Lang::En];

    /// Code saved with the plugin state and shown on the language button.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
        }
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::Fr => &FR,
            Lang::En => &EN,
        }
    }

    /// The next language, for the button that cycles through them.
    pub fn next(self) -> Lang {
        let index = Self::ALL.iter().position(|&lang| lang == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// Recognises a code or a locale (`fr`, `fr_FR.UTF-8`, `en-GB`…).
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let prefix = locale.get(..2)?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|lang| lang.code() == prefix)
    }

    /// System language from `LC_ALL`, `LC_MESSAGES` then `LANG`; English by default.
    pub fn system() -> Lang {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .and_then(|value| Self::from_locale(&value))
            .unwrap_or(Lang::En)
    }

    /// The saved setting is empty until the user chooses: the system is followed.
    pub fn from_setting(setting: &str) -> Lang {
        Self::from_locale(setting).unwrap_or_else(Self::system)
    }
}

pub struct Strings {
    pub capture: &'static str,
    pub stop: &'static str,
    pub capture_tip: &'static str,
    pub stop_tip: &'static str,
    pub clear: &'static str,
    pub clear_tip: &'static str,
    pub fit: &'static str,
    pub fit_tip: &'static str,
    pub zoom_in_tip: &'static str,
    pub zoom_out_tip: &'static str,
    pub language_tip: &'static str,
    pub snap_all: &'static str,
    /// Width of the button, which depends on the length of the text.
    pub snap_all_width: f32,
    pub snap_all_tip: &'static str,
    pub quantize_all: &'static str,
    pub quantize_all_width: f32,
    pub quantize_all_tip: &'static str,
    pub quantize_all_no_grid: &'static str,
    pub strength_tip: &'static str,
    pub undo: &'static str,
    pub undo_width: f32,
    pub undo_tip: &'static str,
    pub redo: &'static str,
    pub redo_width: f32,
    pub redo_tip: &'static str,
    pub original: &'static str,
    pub original_tip: &'static str,
    pub transpose: &'static str,
    pub transpose_width: f32,
    pub transpose_tip: &'static str,
    /// The moves the transposition menu offers, with their size in semitones.
    pub transpose_steps: [(&'static str, f32); 4],
    pub scale: &'static str,
    pub root_tip: &'static str,
    pub scale_tip: &'static str,
    pub scale_name: fn(ScaleKind) -> &'static str,
    /// Width of the scale list, which depends on the longest name.
    pub scale_width: f32,
    pub all_notes: &'static str,
    pub note: &'static str,
    pub drift: &'static str,
    pub drift_tip: &'static str,
    pub vibrato: &'static str,
    pub vibrato_tip: &'static str,
    /// Width kept for the name of the note the settings act on.
    pub whose_width: f32,
    pub timbre: &'static str,
    pub timbre_tip: &'static str,
    pub breath: &'static str,
    pub breath_tip: &'static str,
    /// Why the timbre and the breath rest: no note they act on goes far down.
    pub tone_off_tip: &'static str,
    /// Playing the take from the plugin itself.
    pub listen: &'static str,
    pub listen_stop: &'static str,
    pub listen_width: f32,
    pub listen_tip: &'static str,
    pub listen_stop_tip: &'static str,
    pub listen_host_tip: &'static str,
    pub ruler_hint: &'static str,
    pub resize_hint: &'static str,
    pub ruler_host_hint: &'static str,

    pub capturing: &'static str,
    pub capturing_detail: &'static str,
    pub armed: &'static str,
    pub armed_title: &'static str,
    pub armed_detail: &'static str,
    pub analyzing: &'static str,
    /// A correction is being computed: what is heard meanwhile is the take before it.
    pub computing: &'static str,
    pub no_take: &'static str,
    /// The states above in one word, for when the toolbar is short of room.
    pub armed_short: &'static str,
    pub computing_short: &'static str,
    /// What came of the last capture when it was cut by a jump of the transport or too short to
    /// be a take, in full and in a few words.
    pub notice_too_short: &'static str,
    pub notice_too_short_short: &'static str,
    pub notice_jump_too_short: &'static str,
    pub notice_jump_too_short_short: &'static str,
    pub notice_jump: &'static str,
    pub notice_jump_short: &'static str,
    pub no_take_detail: &'static str,
    /// Number of detected notes, with the right plural.
    pub notes_detected: fn(usize) -> String,
    /// The same in a few letters, for when the toolbar is short of room.
    pub notes_short: fn(usize) -> String,

    pub in_tune: &'static str,
    pub nearly: &'static str,
    pub out_of_tune: &'static str,
    pub slightly_sharp: &'static str,
    pub slightly_flat: &'static str,
    pub too_sharp: &'static str,
    pub too_flat: &'static str,
    pub cents: &'static str,
    pub gestures: &'static str,
    pub note_gestures: &'static str,
    pub menu_split: &'static str,
    pub menu_merge_previous: &'static str,
    pub menu_merge_next: &'static str,
    pub menu_snap: &'static str,
    pub menu_restore: &'static str,
    pub moved_by: &'static str,
    pub earlier_by: &'static str,
    pub later_by: &'static str,
    pub semitones: &'static str,
}

static FR: Strings = Strings {
    capture: "Capturer",
    stop: "Arrêter",
    capture_tip: "Armer la prise : elle démarre avec la lecture et remplace la précédente",
    stop_tip: "Arrêter la prise",
    clear: "Effacer",
    clear_tip: "Oublier la prise et son analyse.\nAnnuler la ramène, avec ses corrections, tant qu'aucune autre prise n'a été capturée.",
    fit: "Tout voir",
    fit_tip: "Recadrer sur toute la prise (double-clic dans la grille)",
    zoom_in_tip: "Zoomer dans le temps",
    zoom_out_tip: "Dézoomer dans le temps",
    language_tip: "Changer de langue",
    snap_all: "Tout corriger",
    snap_all_width: 108.0,
    snap_all_tip: "Caler chaque note sur la note de la gamme la plus proche.\nLe pourcentage à droite règle jusqu'où va la correction.",
    quantize_all: "Tout caler",
    quantize_all_width: 88.0,
    quantize_all_tip: "Poser le début de chaque note sur la ligne de grille la plus proche.\nLe pourcentage à droite règle jusqu'où va le calage.\nLa grille est celle affichée : zoomez pour une grille plus fine.",
    quantize_all_no_grid: "L'hôte n'a pas encore donné son tempo : lancez la lecture un instant.",
    strength_tip: "Force de la correction : à 100 % la note va jusqu'au bout, à 50 % elle fait la moitié du chemin.\nGlissez pour changer, ou double-cliquez pour saisir une valeur.",
    undo: "Annuler",
    undo_width: 64.0,
    undo_tip: "Annuler la dernière modification (Ctrl + Z)",
    redo: "Rétablir",
    redo_width: 66.0,
    redo_tip: "Refaire la modification qui vient d'être annulée (Ctrl + Maj + Z)",
    original: "Original",
    original_tip: "Écouter la prise d'origine, sans les corrections",
    transpose: "Transposer",
    transpose_width: 92.0,
    transpose_tip: "Monter ou descendre toute la prise, d'une octave ou d'un demi-ton.\nLes corrections de chaque note sont conservées.",
    transpose_steps: [
        ("+1 octave", 12.0),
        ("−1 octave", -12.0),
        ("+1 demi-ton", 1.0),
        ("−1 demi-ton", -1.0),
    ],
    scale: "Gamme",
    root_tip: "Tonique de la gamme",
    scale_tip: "Les notes se calent sur cette gamme ; ses notes sont éclaircies dans la grille",
    scale_name: |kind| match kind {
        ScaleKind::Chromatic => "Chromatique",
        ScaleKind::Major => "Majeure",
        ScaleKind::Minor => "Mineure",
        ScaleKind::HarmonicMinor => "Mineure harmonique",
        ScaleKind::MajorPentatonic => "Pentatonique majeure",
        ScaleKind::MinorPentatonic => "Pentatonique mineure",
    },
    scale_width: 158.0,
    all_notes: "Toutes les notes",
    note: "Note",
    drift: "Dérive",
    drift_tip: "Part de la dérive lente conservée : 100 % = d'origine, 0 % = note parfaitement stable.\nAgit sur la note sélectionnée, ou sur toutes s'il n'y en a pas.",
    vibrato: "Vibrato",
    vibrato_tip: "Part du vibrato conservée : 100 % = d'origine, 0 % = aucun.\nAgit sur la note sélectionnée, ou sur toutes s'il n'y en a pas.",
    whose_width: 112.0,
    timbre: "Timbre",
    timbre_tip: "Timbre d'une note descendue de plus de trois demi-tons : à quel point ses résonances descendent avec elle.\n0 % = timbre d'origine (voix plus fine), 100 % = réglage par défaut, 200 % = voix plus sombre et plus large.\nAgit sur la note sélectionnée, ou sur toutes s'il n'y en a pas.",
    breath: "Souffle",
    breath_tip: "Souffle d'une note descendue de plus de trois demi-tons.\n0 % = aucun (son plus net, plus synthétique), 100 % = réglage par défaut, 200 % = voix plus voilée.\nAgit sur la note sélectionnée, ou sur toutes s'il n'y en a pas.",
    tone_off_tip: "Le timbre et le souffle ne s'entendent que sur les notes descendues de plus de trois demi-tons.",
    listen: "Écouter",
    listen_stop: "Arrêter",
    listen_width: 92.0,
    listen_tip: "Jouer la prise depuis le curseur, sans lancer la lecture de l'hôte (Espace).\nLe curseur se place en cliquant ou en glissant dans la règle du haut ; un double-clic dans la règle lance l'écoute de cet endroit.",
    listen_stop_tip: "Arrêter l'écoute (Espace) ; le curseur reste où il est.\nGlisser le curseur dans la règle pendant l'écoute revient en arrière ou saute en avant.",
    listen_host_tip: "L'hôte est en lecture : le curseur suit sa tête de lecture.\nArrêtez la lecture de l'hôte pour écouter depuis le plugin.",
    resize_hint: "Glisser ce coin pour redimensionner la fenêtre",
    ruler_hint: "Règle : cliquer ou glisser place le curseur  ·  double-clic : écouter d'ici",
    ruler_host_hint: "L'hôte est en lecture : le curseur suit sa tête de lecture",

    capturing: "Capture en cours…",
    capturing_detail: "Arrêtez la lecture pour lancer l'analyse",
    armed: "Prêt : lancez la lecture",
    armed_title: "Prêt à capturer",
    armed_detail: "Lancez la lecture : la prise démarre et s'arrête avec elle.",
    analyzing: "Analyse…",
    computing: "Calcul de la correction…",
    no_take: "Aucune prise",
    armed_short: "Prêt",
    computing_short: "Calcul…",
    notice_too_short: "Capture trop courte : ignorée",
    notice_too_short_short: "Trop courte",
    notice_jump_too_short: "Saut du transport : capture trop courte, ignorée",
    notice_jump_too_short_short: "Saut : ignorée",
    notice_jump: "Prise arrêtée par un saut du transport",
    notice_jump_short: "Arrêtée par un saut",
    no_take_detail: "Cliquez sur Capturer, puis lancez la lecture sur le passage à analyser.",
    notes_detected: |n| {
        let plural = if n > 1 { "s" } else { "" };
        format!("{n} note{plural} détectée{plural}")
    },
    notes_short: |n| format!("{n} note{}", if n > 1 { "s" } else { "" }),

    in_tune: "juste",
    nearly: "approximatif",
    out_of_tune: "faux",
    slightly_sharp: "un peu haut",
    slightly_flat: "un peu bas",
    too_sharp: "trop haut",
    too_flat: "trop bas",
    cents: "cents",
    gestures: "Molette : défiler  ·  Maj + molette : temps  ·  Ctrl + molette : zoom  ·  Glisser : déplacer  ·  Double-clic : tout voir",
    note_gestures: "Glisser ↕ ou ↑ ↓ : transposer  ·  Glisser ↔ : avancer, retarder  ·  Alt : sans aimantation  ·  Double-clic : caler  ·  Suppr : d'origine  ·  Clic droit : menu",
    menu_split: "Couper ici",
    menu_merge_previous: "Fusionner avec la précédente",
    menu_merge_next: "Fusionner avec la suivante",
    menu_snap: "Caler sur la gamme",
    menu_restore: "Remettre comme à l'origine",
    moved_by: "déplacée de",
    earlier_by: "avancée de",
    later_by: "retardée de",
    semitones: "demi-ton",
};

static EN: Strings = Strings {
    capture: "Capture",
    stop: "Stop",
    capture_tip: "Arm a take: it starts with playback and replaces the previous one",
    stop_tip: "Stop the take",
    clear: "Clear",
    clear_tip: "Discard the take and its analysis.\nUndo brings it back, with its corrections, as long as no other take was captured.",
    fit: "Show all",
    fit_tip: "Fit the whole take (double-click in the grid)",
    zoom_in_tip: "Zoom in on time",
    zoom_out_tip: "Zoom out on time",
    language_tip: "Change language",
    snap_all: "Correct all",
    snap_all_width: 98.0,
    snap_all_tip: "Snap every note to the nearest note of the scale.\nThe percentage on the right sets how far the correction goes.",
    quantize_all: "Quantize",
    quantize_all_width: 84.0,
    quantize_all_tip: "Put the start of every note on the nearest grid line.\nThe percentage on the right sets how far the notes go.\nThe grid is the one displayed: zoom in for a finer grid.",
    quantize_all_no_grid: "The host has not given its tempo yet: start playback for a moment.",
    strength_tip: "Strength of the correction: at 100% the note goes all the way, at 50% it goes halfway.\nDrag to change, or double-click to type a value.",
    undo: "Undo",
    undo_width: 58.0,
    undo_tip: "Undo the last change (Ctrl + Z)",
    redo: "Redo",
    redo_width: 58.0,
    redo_tip: "Do again the change that was just undone (Ctrl + Shift + Z)",
    original: "Original",
    original_tip: "Listen to the original take, without the corrections",
    transpose: "Transpose",
    transpose_width: 88.0,
    transpose_tip: "Move the whole take up or down, by an octave or a semitone.\nThe corrections of each note are kept.",
    transpose_steps: [
        ("+1 octave", 12.0),
        ("−1 octave", -12.0),
        ("+1 semitone", 1.0),
        ("−1 semitone", -1.0),
    ],
    scale: "Scale",
    root_tip: "Root of the scale",
    scale_tip: "Notes snap to this scale; its notes are lighter in the grid",
    scale_name: |kind| match kind {
        ScaleKind::Chromatic => "Chromatic",
        ScaleKind::Major => "Major",
        ScaleKind::Minor => "Minor",
        ScaleKind::HarmonicMinor => "Harmonic minor",
        ScaleKind::MajorPentatonic => "Major pentatonic",
        ScaleKind::MinorPentatonic => "Minor pentatonic",
    },
    scale_width: 136.0,
    all_notes: "All notes",
    note: "Note",
    drift: "Drift",
    drift_tip: "Share of the slow drift that is kept: 100% = as recorded, 0% = perfectly steady note.\nApplies to the selected note, or to all of them when none is selected.",
    vibrato: "Vibrato",
    vibrato_tip: "Share of the vibrato that is kept: 100% = as recorded, 0% = none.\nApplies to the selected note, or to all of them when none is selected.",
    whose_width: 82.0,
    timbre: "Timbre",
    timbre_tip: "Timbre of a note moved more than three semitones down: how far its resonances go down with it.\n0% = original timbre (thinner voice), 100% = default setting, 200% = darker, larger voice.\nApplies to the selected note, or to all of them when none is selected.",
    breath: "Breath",
    breath_tip: "Breath of a note moved more than three semitones down.\n0% = none (cleaner, more synthetic sound), 100% = default setting, 200% = breathier voice.\nApplies to the selected note, or to all of them when none is selected.",
    tone_off_tip: "The timbre and the breath are only heard on notes moved more than three semitones down.",
    listen: "Listen",
    listen_stop: "Stop",
    listen_width: 84.0,
    listen_tip: "Play the take from the cursor, without starting the host's playback (Space).\nClick or drag in the ruler at the top to place the cursor; a double-click in the ruler plays from there.",
    listen_stop_tip: "Stop listening (Space); the cursor stays where it is.\nDrag the cursor in the ruler while listening to go back or jump ahead.",
    listen_host_tip: "The host is playing: the cursor follows its playhead.\nStop the host's playback to listen from the plugin.",
    resize_hint: "Drag this corner to resize the window",
    ruler_hint: "Ruler: click or drag to place the cursor  ·  double-click: listen from here",
    ruler_host_hint: "The host is playing: the cursor follows its playhead",

    capturing: "Capturing…",
    capturing_detail: "Stop playback to start the analysis",
    armed: "Ready: start playback",
    armed_title: "Ready to capture",
    armed_detail: "Start playback: the take starts and stops with it.",
    analyzing: "Analysing…",
    computing: "Computing the correction…",
    no_take: "No take",
    armed_short: "Ready",
    computing_short: "Computing…",
    notice_too_short: "Capture too short: ignored",
    notice_too_short_short: "Too short",
    notice_jump_too_short: "Transport jump: capture too short, ignored",
    notice_jump_too_short_short: "Jump: ignored",
    notice_jump: "Take ended at a transport jump",
    notice_jump_short: "Ended at a jump",
    no_take_detail: "Click Capture, then play the passage you want to analyse.",
    notes_detected: |n| {
        let plural = if n == 1 { "" } else { "s" };
        format!("{n} note{plural} detected")
    },
    notes_short: |n| format!("{n} note{}", if n == 1 { "" } else { "s" }),

    in_tune: "in tune",
    nearly: "slightly off",
    out_of_tune: "out of tune",
    slightly_sharp: "slightly sharp",
    slightly_flat: "slightly flat",
    too_sharp: "sharp",
    too_flat: "flat",
    cents: "cents",
    gestures: "Wheel: scroll  ·  Shift + wheel: time  ·  Ctrl + wheel: zoom  ·  Drag: pan  ·  Double-click: show all",
    note_gestures: "Drag ↕ or ↑ ↓: transpose  ·  Drag ↔: earlier, later  ·  Alt: no snapping  ·  Double-click: snap  ·  Del: restore  ·  Right-click: menu",
    menu_split: "Split here",
    menu_merge_previous: "Merge with the previous note",
    menu_merge_next: "Merge with the next note",
    menu_snap: "Snap to the scale",
    menu_restore: "Restore the original",
    moved_by: "moved by",
    earlier_by: "earlier by",
    later_by: "later by",
    semitones: "semitone",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_and_settings_are_recognised() {
        assert_eq!(Lang::from_locale("fr_FR.UTF-8"), Some(Lang::Fr));
        assert_eq!(Lang::from_locale("en-GB"), Some(Lang::En));
        assert_eq!(Lang::from_locale("FR"), Some(Lang::Fr));
        assert_eq!(Lang::from_locale("de_DE"), None);
        assert_eq!(Lang::from_locale("C"), None);
        assert_eq!(Lang::from_setting("en"), Lang::En);
        assert_eq!(Lang::from_setting("fr"), Lang::Fr);
    }

    #[test]
    fn every_language_cycles_and_round_trips() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_locale(lang.code()), Some(lang));
            assert_ne!(lang.next(), lang);
        }
        assert_eq!(Lang::Fr.next().next(), Lang::Fr);
    }

    #[test]
    fn plurals_agree() {
        assert_eq!((FR.notes_detected)(1), "1 note détectée");
        assert_eq!((FR.notes_detected)(13), "13 notes détectées");
        assert_eq!((EN.notes_detected)(1), "1 note detected");
        assert_eq!((EN.notes_detected)(0), "0 notes detected");
        assert_eq!((FR.notes_short)(1), "1 note");
        assert_eq!((EN.notes_short)(13), "13 notes");
    }
}
