//! Gamme sur laquelle les notes sont calées.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ScaleKind {
    /// Tous les demi-tons.
    #[default]
    Chromatic,
    Major,
    Minor,
    HarmonicMinor,
    MajorPentatonic,
    MinorPentatonic,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 6] = [
        ScaleKind::Chromatic,
        ScaleKind::Major,
        ScaleKind::Minor,
        ScaleKind::HarmonicMinor,
        ScaleKind::MajorPentatonic,
        ScaleKind::MinorPentatonic,
    ];

    /// Degrés de la gamme, en demi-tons au-dessus de la tonique.
    fn degrees(self) -> &'static [i32] {
        match self {
            ScaleKind::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            ScaleKind::Major => &[0, 2, 4, 5, 7, 9, 11],
            ScaleKind::Minor => &[0, 2, 3, 5, 7, 8, 10],
            ScaleKind::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            ScaleKind::MajorPentatonic => &[0, 2, 4, 7, 9],
            ScaleKind::MinorPentatonic => &[0, 3, 5, 7, 10],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Scale {
    /// Tonique : 0 = do, 1 = do dièse… 11 = si.
    pub root: u8,
    pub kind: ScaleKind,
}

impl Scale {
    pub fn is_chromatic(&self) -> bool {
        self.kind == ScaleKind::Chromatic
    }

    pub fn contains(&self, midi: i32) -> bool {
        let degree = (midi - self.root as i32).rem_euclid(12);
        self.kind.degrees().contains(&degree)
    }

    /// La note de la gamme la plus proche d'une hauteur (numéro MIDI fractionnaire). À égale
    /// distance, c'est la note du bas qui l'emporte.
    pub fn snap(&self, pitch: f32) -> f32 {
        let nearest = pitch.round() as i32;
        (0..=6)
            .flat_map(|distance| [nearest - distance, nearest + distance])
            .filter(|&midi| self.contains(midi))
            .min_by(|&a, &b| (a as f32 - pitch).abs().total_cmp(&(b as f32 - pitch).abs()))
            .unwrap_or(nearest) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chromatic_snaps_to_the_nearest_semitone() {
        let scale = Scale::default();
        assert!(scale.is_chromatic());
        assert_eq!(scale.snap(60.3), 60.0);
        assert_eq!(scale.snap(60.6), 61.0);
        assert_eq!(scale.snap(-0.4), 0.0);
        assert!((0..24).all(|midi| scale.contains(midi)));
    }

    #[test]
    fn a_scale_only_keeps_its_own_notes() {
        let c_major = Scale {
            root: 0,
            kind: ScaleKind::Major,
        };
        let inside: Vec<i32> = (60..72).filter(|&midi| c_major.contains(midi)).collect();
        assert_eq!(inside, vec![60, 62, 64, 65, 67, 69, 71]);
        // Un do dièse un peu bas tombe sur do, un peu haut sur ré.
        assert_eq!(c_major.snap(60.9), 60.0);
        assert_eq!(c_major.snap(61.2), 62.0);
        assert_eq!(c_major.snap(61.0), 60.0);
        assert_eq!(c_major.snap(64.4), 64.0);
        assert_eq!(c_major.snap(64.6), 65.0);

        let a_minor_pentatonic = Scale {
            root: 9,
            kind: ScaleKind::MinorPentatonic,
        };
        let inside: Vec<i32> = (57..69).filter(|&midi| a_minor_pentatonic.contains(midi)).collect();
        assert_eq!(inside, vec![57, 60, 62, 64, 67]);
        assert_eq!(a_minor_pentatonic.snap(58.2), 57.0);
        assert_eq!(a_minor_pentatonic.snap(58.8), 60.0);

        let d_harmonic_minor = Scale {
            root: 2,
            kind: ScaleKind::HarmonicMinor,
        };
        assert!(d_harmonic_minor.contains(61) && !d_harmonic_minor.contains(60));
    }

    #[test]
    fn snapping_always_lands_in_the_scale() {
        for kind in ScaleKind::ALL {
            for root in 0..12 {
                let scale = Scale { root, kind };
                for step in 0..240 {
                    let pitch = 48.0 + step as f32 * 0.1;
                    let snapped = scale.snap(pitch);
                    assert!(scale.contains(snapped as i32) && snapped.fract() == 0.0);
                    assert!((snapped - pitch).abs() <= 2.0, "{scale:?} {pitch} -> {snapped}");
                }
            }
        }
    }
}
