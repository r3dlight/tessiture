//! Transposition des notes sans changer leur durée ni leur timbre (TD-PSOLA).
//!
//! Le signal est découpé en grains de deux périodes centrés sur des marques posées à chaque
//! période ; les grains sont ensuite recollés plus serrés (plus aigu) ou plus espacés (plus
//! grave). Comme chaque grain garde sa forme, les formants restent en place.
//!
//! Les notes qui se suivent de près sont traitées d'un seul tenant (un « groupe ») : la phase du
//! signal reste continue d'une note à l'autre, ce qui évite les claquements qu'un fondu entre
//! deux notes transposées séparément produirait. À la fin d'un groupe, le signal transposé est
//! ramené en phase avec l'original avant de lui rendre la main.

use crate::analysis::{Analysis, Note};
use std::ops::Range;

/// Durée du fondu entre le signal d'origine et un groupe de notes transposées.
const FADE_SECONDS: f32 = 0.010;
/// Deux notes séparées par moins que cette durée font partie du même groupe.
const GROUP_GAP_SECONDS: f32 = 0.100;
/// Durée, après la dernière note d'un groupe, sur laquelle le signal transposé revient à la
/// hauteur et à la phase de l'original.
const LANDING_SECONDS: f32 = 0.060;
/// Décalage maximal d'une note dans le temps, en secondes.
pub const MAX_TIME_SHIFT: f32 = 0.5;
/// Ce qui précède et suit immédiatement une note décalée (consonne d'attaque, fin du son) se
/// déplace avec elle, sur cette durée au plus.
const CARRY_SECONDS: f32 = 0.050;
/// Deux notes séparées par moins que cela sont liées : elles partagent leur frontière.
pub const TIED_SECONDS: f32 = 2.0 * CARRY_SECONDS;
/// Durée minimale de la zone qui s'étire ou se resserre pour absorber un décalage ; elle vaut
/// sinon deux fois le décalage, pour ne jamais comprimer de plus de moitié.
const STRETCH_SECONDS: f32 = 0.080;
/// Pente minimale de la correspondance temporelle : rien n'est comprimé de plus que cela.
const MIN_SLOPE: f64 = 0.4;
/// Transposition maximale, en demi-tons.
pub const MAX_SHIFT: f32 = 12.0;
/// La dérive d'une note est la moyenne glissante de sa courbe sur cette durée ; ce qui oscille
/// plus vite est son vibrato.
const DRIFT_WINDOW_SECONDS: f32 = 0.25;
/// Correction maximale de la forme d'une note, pour qu'une erreur de détection isolée ne
/// provoque pas un saut audible.
const MAX_RESHAPE: f32 = 3.0;

/// Ce que l'utilisateur a fait d'une note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEdit {
    /// Transposition, en demi-tons.
    pub shift: f32,
    /// Part de la dérive lente conservée : 1 = telle quelle, 0 = note parfaitement stable.
    pub drift: f32,
    /// Part du vibrato conservée : 1 = tel quel, 0 = aucun.
    pub vibrato: f32,
    /// Décalage dans le temps, en secondes : positif = plus tard.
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

    /// Vrai si la forme de la courbe est modifiée, et pas seulement sa hauteur.
    pub fn reshapes(&self) -> bool {
        self.drift != 1.0 || self.vibrato != 1.0
    }
}

/// Courbe de hauteur d'une note, trame par trame ; les trames sans hauteur prennent celle de la
/// note.
fn source_curve(analysis: &Analysis, note: &Note) -> Vec<f32> {
    analysis.pitch[note.start..note.end]
        .iter()
        .map(|&pitch| if pitch.is_nan() { note.pitch } else { pitch })
        .collect()
}

/// Courbe de hauteur visée pour une note après édition, trame par trame. La courbe d'origine est
/// décomposée en hauteur centrale, dérive lente et vibrato ; chacun est dosé séparément.
pub fn target_curve(analysis: &Analysis, note: &Note, edit: NoteEdit) -> Vec<f32> {
    let source = source_curve(analysis, note);
    if !edit.reshapes() {
        return source.iter().map(|pitch| pitch + edit.shift).collect();
    }
    let frames_per_second = analysis.sample_rate / analysis.hop.max(1) as f32;
    let half = ((DRIFT_WINDOW_SECONDS * frames_per_second / 2.0).round() as usize).max(1);
    // Deux moyennes glissantes de suite : une seule laisserait passer une partie du vibrato
    // quand la fenêtre ne couvre pas un nombre entier de ses périodes.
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

/// Moyenne glissante sur `2 * half + 1` valeurs, raccourcie aux bords.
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

/// Un groupe de notes transposées, fondus et retour à l'original compris.
#[derive(Clone, Debug)]
pub struct Segment {
    /// Position du premier échantillon dans la prise.
    pub start: usize,
    pub samples: Vec<f32>,
}

pub fn fade_len(sample_rate: f32) -> usize {
    ((sample_rate * FADE_SECONDS) as usize).max(2)
}

fn landing_len(sample_rate: f32) -> usize {
    (sample_rate * LANDING_SECONDS) as usize
}

/// Étendue d'une note en échantillons.
pub fn note_span(analysis: &Analysis, note: &Note) -> (usize, usize) {
    let end = (note.end * analysis.hop).min(analysis.n_samples);
    ((note.start * analysis.hop).min(end), end)
}

/// Correspondance entre le temps de la prise (« entrée ») et le temps après décalage des notes
/// (« sortie »), en échantillons. Linéaire par morceaux, croissante, et égale à l'identité partout
/// où aucune note n'a été décalée.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeMap {
    /// Points (entrée, sortie) triés ; le premier est (0, 0), le dernier (fin, fin).
    points: Vec<(f64, f64)>,
}

impl TimeMap {
    /// Construit la correspondance d'après le décalage de chaque note.
    ///
    /// Une note décalée emporte avec elle un court instant avant son début et après sa fin ; le
    /// décalage est absorbé plus loin, dans une zone qui s'étire ou se resserre. Deux notes qui
    /// se touchent partagent leur frontière : elle suit le décalage de la seconde si elle en a
    /// un, sinon celui de la première. Une note liée se déplace donc entière, en allongeant une
    /// voisine et en raccourcissant l'autre.
    pub fn new(analysis: &Analysis, edits: &[NoteEdit]) -> Self {
        let end = analysis.n_samples as f64;
        let mut points: Vec<(f64, f64)> = vec![(0.0, 0.0)];
        // Les points où la correspondance doit rester l'identité ne bougent pas quand on fait
        // respecter la pente minimale.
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
            // Deux notes séparées par moins de deux fois la durée emportée sont liées : elles
            // n'ont qu'un point entre elles, à mi-chemin.
            let tied = |index: usize| index + 1 < count && span(index + 1).0 - span(index).1 < 2.0 * carry;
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
                    // Une note qui ne bouge pas est ancrée exactement à son début.
                    let input = if moved == 0.0 { start } else { start - carry };
                    if moved != 0.0 {
                        push(input - stretch(moved), input - stretch(moved), true, &mut points);
                    }
                    push(input, input + moved, moved == 0.0, &mut points);
                }
                if tied(index) {
                    let (next_start, _) = span(index + 1);
                    let input = (stop + next_start) / 2.0;
                    // La frontière suit la note suivante si elle est décalée, sinon celle-ci : une
                    // note liée se déplace donc entière, aux dépens de ses voisines.
                    let next = offset(index + 1);
                    let follow = if next != 0.0 { next } else { moved };
                    push(input, input + follow, follow == 0.0, &mut points);
                } else {
                    let input = if moved == 0.0 { stop } else { stop + carry };
                    push(input, input + moved, moved == 0.0, &mut points);
                    if moved != 0.0 {
                        // La zone d'absorption ne doit pas empiéter sur celle de la note suivante.
                        let limit = if index + 1 < count {
                            let next = offset(index + 1);
                            let next_input = if next == 0.0 {
                                span(index + 1).0
                            } else {
                                span(index + 1).0 - carry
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

        // Pente minimale : on pousse vers la droite ce qui est trop serré, puis on ramène vers la
        // gauche ce qui dépasserait un point fixe.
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

    /// Où se retrouve, après décalage, un instant de la prise (en échantillons).
    pub fn forward(&self, input: f64) -> f64 {
        self.interpolate(input, |point| point.0, |point| point.1)
    }

    /// De quel instant de la prise vient ce qu'on entend à un instant donné (en échantillons).
    pub fn inverse(&self, output: f64) -> f64 {
        self.interpolate(output, |point| point.1, |point| point.0)
    }

    /// Comme [`forward`](Self::forward), en secondes.
    pub fn forward_seconds(&self, sample_rate: f32, seconds: f32) -> f32 {
        (self.forward(seconds as f64 * sample_rate as f64) / sample_rate as f64) as f32
    }

    /// Comme [`inverse`](Self::inverse), en secondes.
    pub fn inverse_seconds(&self, sample_rate: f32, seconds: f32) -> f32 {
        (self.inverse(seconds as f64 * sample_rate as f64) / sample_rate as f64) as f32
    }

    /// Intervalles d'au moins `least` échantillons où la correspondance est l'identité.
    fn identity_spans(&self, least: f64) -> Vec<(f64, f64)> {
        self.points
            .windows(2)
            .filter(|pair| pair[0].0 == pair[0].1 && pair[1].0 == pair[1].1 && pair[1].0 - pair[0].0 >= least)
            .map(|pair| (pair[0].0, pair[1].0))
            .collect()
    }
}

/// Un groupe de notes à transposer d'un seul tenant.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Indices des notes du groupe.
    pub notes: Range<usize>,
    /// Étendue en échantillons sur laquelle le groupe remplace le signal, fondus compris.
    pub from: usize,
    pub to: usize,
    /// Échantillon à partir duquel le signal corrigé rejoint l'original.
    landing: usize,
}

/// Ce qu'il y a à calculer pour un jeu d'éditions : la correspondance temporelle et les groupes
/// de notes concernés.
pub struct Plan {
    pub map: TimeMap,
    pub groups: Vec<Group>,
}

/// Regroupe les notes qui ne peuvent pas être traitées séparément (trop proches, ou liées par un
/// décalage dans le temps) et ne garde que les groupes où au moins une note est modifiée.
pub fn plan(analysis: &Analysis, edits: &[NoteEdit]) -> Plan {
    let map = TimeMap::new(analysis, edits);
    let fade = fade_len(analysis.sample_rate);
    let landing = landing_len(analysis.sample_rate);
    // Pour séparer deux groupes, il faut entre eux un intervalle intact assez long pour le retour
    // à l'original du premier et le fondu d'entrée du second.
    let gap = (GROUP_GAP_SECONDS * analysis.sample_rate) as usize;
    let least = gap.max(landing + 2 * fade) as f64;
    let spans = map.identity_spans(least);
    let count = analysis.notes.len().min(edits.len());
    let span = |index: usize| note_span(analysis, &analysis.notes[index]);
    // Intervalle intact situé entre la fin de la note `index` et le début de la suivante.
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
    // Fin de l'intervalle intact qui précède le groupe en cours.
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

/// Transpose une seule note, comme un groupe à elle seule.
pub fn shift_note(analysis: &Analysis, index: usize, edit: NoteEdit) -> Segment {
    let mut edits = vec![NoteEdit::NONE; analysis.notes.len()];
    edits[index] = edit;
    let plan = plan(analysis, &edits);
    let group = plan.groups.iter().find(|group| group.notes.contains(&index));
    match group {
        Some(group) => render_group(analysis, group, &edits, &plan.map),
        None => Segment {
            start: 0,
            samples: Vec::new(),
        },
    }
}

/// Applique leurs éditions aux notes d'un groupe, d'un seul tenant.
pub fn render_group(analysis: &Analysis, group: &Group, edits: &[NoteEdit], map: &TimeMap) -> Segment {
    let (from, to) = (group.from, group.to);
    let notes = &analysis.notes[group.notes.clone()];
    let first_frame = notes[0].start;
    let last_note_end = notes[notes.len() - 1].end;
    let frames = (to / analysis.hop.max(1) + 2).max(last_note_end) - first_frame;

    // Pour chaque trame du groupe : la hauteur d'origine, et de combien de demi-tons la changer.
    let mut source = vec![notes[0].pitch; frames];
    let mut change = vec![0.0f32; frames];
    let mut cursor = 0;
    let mut previous_change = 0.0f32;
    for (note, &edit) in notes.iter().zip(&edits[group.notes.clone()]) {
        let begin = note.start - first_frame;
        let note_source = source_curve(analysis, note);
        let note_target = target_curve(analysis, note, edit);
        // Entre deux notes, la hauteur suit ce qui a été détecté et le changement glisse de
        // l'un à l'autre.
        let entering = note_target[0] - note_source[0];
        for frame in cursor..begin {
            let detected = analysis.pitch[first_frame + frame];
            source[frame] = if detected.is_nan() {
                source[frame.saturating_sub(1)]
            } else {
                detected
            };
            let t = (frame - cursor + 1) as f32 / (begin - cursor + 1) as f32;
            change[frame] = previous_change + (entering - previous_change) * t;
        }
        for (offset, (&pitch, &target)) in note_source.iter().zip(&note_target).enumerate() {
            source[begin + offset] = pitch;
            change[begin + offset] = target - pitch;
        }
        cursor = begin + note_source.len();
        previous_change = change[cursor - 1];
    }
    // Après la dernière note, le changement s'efface le temps du retour à l'original.
    let landing_frames = (landing_len(analysis.sample_rate) / analysis.hop.max(1)).max(1);
    for frame in cursor..frames {
        let detected = analysis.pitch.get(first_frame + frame).copied().unwrap_or(f32::NAN);
        source[frame] = if detected.is_nan() { source[frame - 1] } else { detected };
        let t = (frame - cursor + 1) as f32 / landing_frames as f32;
        change[frame] = previous_change * (1.0 - t).max(0.0);
    }

    // Lecture d'une courbe à un échantillon donné, interpolée entre les trames (la trame `i` est
    // centrée sur l'échantillon `i * hop`).
    let read = |curve: &[f32], sample: usize| -> f32 {
        let position = (sample as f32 / analysis.hop as f32 - first_frame as f32).clamp(0.0, (curve.len() - 1) as f32);
        let index = (position as usize).min(curve.len() - 1);
        let next = (index + 1).min(curve.len() - 1);
        curve[index] + (curve[next] - curve[index]) * (position - index as f32)
    };
    let period_at = |sample: usize| analysis.sample_rate / midi_to_hz(read(&source, sample));
    let ratio_at = |sample: usize| {
        let semitones = read(&change, sample);
        2.0f32.powf(semitones.clamp(-MAX_SHIFT - MAX_RESHAPE, MAX_SHIFT + MAX_RESHAPE) / 12.0)
    };
    let landing = Landing {
        start: group.landing.min(to),
        len: landing_len(analysis.sample_rate).max(1),
    };
    let source_of = |output: f32| map.inverse(output as f64) as f32;
    Segment {
        start: from,
        samples: shift_segment(
            &analysis.samples,
            from,
            to,
            &ratio_at,
            &period_at,
            &source_of,
            Some(landing),
        ),
    }
}

fn midi_to_hz(midi: f32) -> f32 {
    440.0 * 2.0f32.powf((midi - 69.0) / 12.0)
}

/// Zone de retour à l'original : à partir de `start`, les grains sont peu à peu replacés là où
/// ils ont été pris, pour qu'au bout de `len` échantillons le résultat soit l'original.
#[derive(Clone, Copy)]
pub struct Landing {
    pub start: usize,
    pub len: usize,
}

/// Transpose `samples[from..to]`. Autour d'une position de la prise, `ratio_at` donne le rapport
/// de fréquences voulu et `period_at` la période d'origine, en échantillons. `source_of` dit de
/// quelle position de la prise vient ce qui doit s'entendre à une position donnée : l'identité
/// quand rien n'est décalé dans le temps.
pub fn shift_segment(
    samples: &[f32],
    from: usize,
    to: usize,
    ratio_at: &dyn Fn(usize) -> f32,
    period_at: &dyn Fn(usize) -> f32,
    source_of: &dyn Fn(f32) -> f32,
    landing: Option<Landing>,
) -> Vec<f32> {
    let length = to - from;
    let marks = pitch_marks(samples, from, to, period_at);
    if marks.len() < 2 {
        return samples[from..to].to_vec();
    }
    let at = |position: f32| -> f32 {
        // Lecture interpolée, nulle hors de la prise.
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
    let nearest_mark = |position: f32, mut index: usize| -> usize {
        while index + 1 < marks.len()
            && (marks[index + 1] as f32 - position).abs() <= (marks[index] as f32 - position).abs()
        {
            index += 1;
        }
        index
    };

    let mut sum = vec![0.0f32; length];
    let mut weights = vec![0.0f32; length];
    let mut position = marks[0] as f32;
    let mut nearest = 0;
    let limit = *marks.last().unwrap() as f32;
    while position <= limit {
        // Le grain posé ici est celui qui se trouvait, dans la prise, à l'instant correspondant :
        // étirer revient à répéter des grains, resserrer à en sauter.
        nearest = nearest_mark(source_of(position), nearest);
        let mark = marks[nearest];
        let period = period_at(mark).max(2.0);
        let first = (position - period).ceil().max(from as f32) as usize;
        let last = ((position + period).floor() as isize).min(to as isize - 1);
        let mut n = first;
        while (n as isize) <= last {
            let offset = n as f32 - position;
            let window = 0.5 * (1.0 + (std::f32::consts::PI * offset / period).cos());
            sum[n - from] += window * at(mark as f32 + offset);
            weights[n - from] += window;
            n += 1;
        }
        let previous = position;
        position += period / ratio_at(mark).max(0.1);
        if let Some(landing) = landing {
            if position >= landing.start as f32 {
                // On rapproche le grain suivant de l'endroit où il a été pris, de plus en plus
                // fermement : à la fin de la zone, il y est exactement.
                let pull = ((position - landing.start as f32) / landing.len as f32).clamp(0.0, 1.0);
                let home = marks[nearest_mark(position, nearest)] as f32;
                position += (home - position) * pull;
                position = position.max(previous + 1.0);
            }
        }
    }

    // Là où aucun grain n'arrive (avant la première marque), on retrouve l'original en douceur.
    (0..length)
        .map(|i| {
            let blend = (weights[i] / 0.5).min(1.0);
            let shifted = if weights[i] > 1.0e-6 { sum[i] / weights[i] } else { 0.0 };
            samples[from + i] + blend * (shifted - samples[from + i])
        })
        .collect()
}

/// Pose une marque par période, de deux périodes avant `from` à deux périodes après `to`. Chaque
/// marque est placée là où le signal ressemble le plus à ce qu'il était à la marque précédente,
/// pour que tous les grains soient pris à la même phase.
fn pitch_marks(samples: &[f32], from: usize, to: usize, period_at: &dyn Fn(usize) -> f32) -> Vec<usize> {
    let lead = (2.0 * period_at(from)) as usize;
    let begin = from.saturating_sub(lead);
    let end = (to + (2.0 * period_at(to)) as usize).min(samples.len());
    if end <= begin + 4 {
        return Vec::new();
    }

    // Première marque : le sommet de la première période.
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
        // On avance toujours, même dans un passage silencieux.
        mark = (best.max(mark as isize + 1)) as usize;
        if mark >= samples.len() {
            break;
        }
        marks.push(mark);
    }
    marks
}

/// Mélange les groupes transposés dans le signal d'origine. Renvoie le signal complet et les
/// plages (triées, disjointes) où il diffère de l'original ; rien si aucun groupe.
pub fn mix(analysis: &Analysis, segments: &[&Segment]) -> (Vec<f32>, Vec<(usize, usize)>) {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    if segments.is_empty() {
        return (Vec::new(), ranges);
    }
    let fade = fade_len(analysis.sample_rate) as f32;
    let mut wet = analysis.samples.to_vec();
    for segment in segments {
        let (from, to) = (segment.start, segment.start + segment.samples.len());
        for t in from..to.min(wet.len()) {
            let weight = ((t - from).min(to - t) as f32 / fade).min(1.0);
            wet[t] += weight * (segment.samples[t - from] - wet[t]);
        }
        match ranges.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => ranges.push((from, to)),
        }
    }
    (wet, ranges)
}

#[cfg(test)]
// Les groupes attendus sont des listes d'intervalles, parfois d'un seul.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::analysis::{analyze, synth_melody};

    const SR: f32 = 48_000.0;

    /// Indices des notes de chaque groupe.
    fn groups(analysis: &Analysis, edits: &[NoteEdit]) -> Vec<Range<usize>> {
        plan(analysis, edits)
            .groups
            .into_iter()
            .map(|group| group.notes)
            .collect()
    }

    /// Étendue du groupe numéro `index`.
    fn span_of(analysis: &Analysis, edits: &[NoteEdit], index: usize) -> (usize, usize) {
        let group = &plan(analysis, edits).groups[index];
        (group.from, group.to)
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Transpose la note unique d'un signal et réanalyse le résultat.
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
                "{midi} {semitones:+}: déplacée de {moved}"
            );
            // Sur un grand intervalle, l'enveloppe spectrale conservée change le niveau de ce
            // signal de synthèse à quatre harmoniques : on ne le contrôle que sur les petits.
            let gain = after / before;
            if semitones.abs() <= 5.0 {
                assert!((0.7..1.4).contains(&gain), "{midi} {semitones:+}: niveau × {gain}");
            }
        }
    }

    #[test]
    fn vibrato_survives_a_shift() {
        let (moved, ..) = shifted_pitch(62.0, 0.3, -2.0);
        assert!((moved + 2.0).abs() < 0.12, "déplacée de {moved}");
    }

    #[test]
    fn only_the_group_of_the_shifted_note_changes() {
        // Trois notes séparées par de vrais silences : trois groupes.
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
        // Sans décalage dans le temps, la note garde son étendue plus fondus et retour.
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
        // Les deux premières notes se touchent, la troisième est loin.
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

    /// Étendue (max − min) de la courbe de hauteur au cœur de la première note.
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
        assert!(
            pitch_spread(&flat) < 0.15,
            "après suppression : {}",
            pitch_spread(&flat)
        );
        assert!((flat.notes[0].pitch - before.notes[0].pitch).abs() < 0.06);

        let (_, half) = reshaped(
            &samples,
            NoteEdit {
                vibrato: 0.5,
                ..NoteEdit::NONE
            },
        );
        let spread = pitch_spread(&half);
        assert!((spread - wide / 2.0).abs() < 0.12, "à moitié : {spread} pour {wide}");
    }

    #[test]
    fn drift_can_be_removed_without_touching_the_vibrato() {
        // Une note qui monte lentement de 0,6 demi-ton, avec un léger vibrato par-dessus.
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
        // Il reste le vibrato (0,2 demi-ton crête à crête), plus la dérive.
        let spread = pitch_spread(&after);
        assert!((0.1..0.32).contains(&spread), "après correction : {spread}");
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

    /// Deux notes liées à niveau constant, sans silence entre elles.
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

    /// Plus petit niveau (RMS sur 4 ms) entre deux instants, rapporté au niveau médian : un
    /// claquement dû à deux signaux en opposition de phase y creuse un trou.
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

    /// Plus grand saut entre deux échantillons voisins, rapporté à celui de l'original.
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
                "{first:+} {second:+}: creux à {dip} (original {before})"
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

    /// Une note corrigée qui s'arrête au milieu d'un son tenu : le retour à l'original doit se
    /// faire en phase, sans creux ni saut.
    #[test]
    fn a_group_hands_back_to_the_original_in_phase() {
        let samples = synth_melody(SR, &[(57.0, 1.0, 0.1)], 0.0);
        let mut analysis = analyze(&samples, SR, 0);
        assert_eq!(analysis.notes.len(), 1);
        analysis.notes[0].end = 100; // la note s'arrête à 0,5 s, le son continue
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
            assert!(dip > before - 0.12, "{shift:+}: creux à {dip} (original {before})");
            let rough = roughness(&wet, &samples);
            assert!(rough < 1.6, "{shift:+}: saut × {rough}");
            // Juste avant de rendre la main, le signal corrigé a rejoint l'original.
            let fade = fade_len(SR);
            let last = &wet[to - 2 * fade..to - fade];
            let dry = &samples[to - 2 * fade..to - fade];
            let error = rms(&last.iter().zip(dry).map(|(a, b)| a - b).collect::<Vec<f32>>()) / rms(dry);
            assert!(error < 0.2, "{shift:+}: écart de {error} à l'original");
        }
    }

    /// Trois notes séparées par des silences, pour décaler celle du milieu.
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
            // Les voisines ne bougent pas.
            for other in [0, 2] {
                let (start, end) = note_span(&analysis, &analysis.notes[other]);
                assert_eq!(map.forward(start as f64), start as f64, "{seconds}");
                assert_eq!(map.forward(end as f64), end as f64, "{seconds}");
            }
            // Croissante, et réversible.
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
        // Avancer la seconde note raccourcit la première, dont le début ne bouge pas.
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

        // Retarder la première recule aussi sa fin, ce qui raccourcit la seconde, dont la fin ne
        // bouge pas. (Son début, collé au début de la prise, n'a pas la place de reculer.)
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

    /// Applique les éditions et réanalyse ce qu'on entendrait.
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
            // Un petit décalage laisse les voisines hors du calcul ; un grand les y entraîne,
            // faute de silence intact assez long entre elles.
            let alone = seconds.abs() < 0.12;
            assert_eq!(groups(&analysis, &edits), if alone { vec![1..2] } else { vec![0..3] });
            let (out, after) = heard(&samples, &analysis, &edits);
            assert_eq!(after.notes.len(), 3, "{seconds}: {:?}", after.notes);
            let (was, is) = (&analysis.notes[1], &after.notes[1]);
            let onset = after.frame_time(is.start) - analysis.frame_time(was.start);
            let release = after.frame_time(is.end) - analysis.frame_time(was.end);
            assert!((onset - seconds).abs() < 0.012, "{seconds}: début déplacé de {onset}");
            assert!(
                (release - seconds).abs() < 0.012,
                "{seconds}: fin déplacée de {release}"
            );
            assert!(
                (is.pitch - was.pitch - shift).abs() < 0.08,
                "{seconds}: hauteur {}",
                is.pitch
            );
            // Les voisines ne bougent pas ; hors du calcul, elles sont intactes à l'échantillon près.
            for other in [0, 2] {
                let (start, end) = note_span(&analysis, &analysis.notes[other]);
                if alone {
                    assert_eq!(out[start..end], samples[start..end], "{seconds}");
                }
                let (was, is) = (&analysis.notes[other], &after.notes[other]);
                assert!((is.pitch - was.pitch).abs() < 0.05, "{seconds}: voisine à {}", is.pitch);
                assert!(
                    is.start.abs_diff(was.start) <= 1 && is.end.abs_diff(was.end) <= 1,
                    "{seconds}: {is:?} {was:?}"
                );
                let level = rms(&out[start..end]) / rms(&samples[start..end]);
                assert!((0.9..1.1).contains(&level), "{seconds}: voisine niveau × {level}");
            }
            // Le corps de la note garde son niveau, sans trou.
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
                "{seconds}: niveau × {}",
                now / before
            );
            let dip = worst_dip(&out, moved_from, moved_to);
            let reference = worst_dip(&samples, from, to);
            assert!(
                dip > reference - 0.12,
                "{seconds}: creux à {dip} (original {reference})"
            );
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
            assert!(
                (change - seconds).abs() < 0.015,
                "{seconds}: changement déplacé de {change}"
            );
            assert!((after.notes[0].pitch - 57.0).abs() < 0.1 && (after.notes[1].pitch - 59.0).abs() < 0.1);
            let dip = worst_dip(&out, 0.2, 0.8);
            assert!(dip > before - 0.15, "{seconds}: creux à {dip} (original {before})");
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
            assert!((onset - seconds).abs() < 0.015, "{seconds}: début déplacé de {onset}");
            assert!(
                (release - seconds).abs() < 0.015,
                "{seconds}: fin déplacée de {release}"
            );
            for (was, is) in analysis.notes.iter().zip(&after.notes) {
                assert!(
                    (is.pitch - was.pitch).abs() < 0.08,
                    "{seconds}: {} devenu {}",
                    was.pitch,
                    is.pitch
                );
            }
            // Les extrémités de la phrase ne bougent pas.
            assert!(after.notes[0].start.abs_diff(analysis.notes[0].start) <= 1, "{seconds}");
            assert!(after.notes[2].end.abs_diff(analysis.notes[2].end) <= 1, "{seconds}");
        }
    }
}
