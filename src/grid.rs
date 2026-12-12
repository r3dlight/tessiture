//! Grille de tempo de l'hôte : où tombent les mesures, les temps et leurs divisions, pour les
//! afficher et y aimanter les notes qu'on décale dans le temps.
//!
//! Le tempo et la mesure sont supposés constants sur la durée de la prise.

/// Tempo et mesure de l'hôte, rapportés à la position du transport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tempo {
    /// Noires par minute.
    pub bpm: f64,
    /// Position en noires qu'aurait le transport à l'échantillon zéro.
    pub anchor: f64,
    /// Longueur d'une mesure, en noires.
    pub bar: f64,
}

impl Tempo {
    /// Position en noires à un instant du transport, en secondes.
    pub fn beats_at(&self, seconds: f64) -> f64 {
        self.anchor + seconds * self.bpm / 60.0
    }

    /// Instant du transport, en secondes, d'une position en noires.
    pub fn seconds_at(&self, beats: f64) -> f64 {
        (beats - self.anchor) * 60.0 / self.bpm
    }

    /// Pas de la grille, en noires, pour que deux lignes soient écartées d'au moins `least`
    /// pixels : la double croche si on a zoomé assez, sinon la croche, la noire, la mesure, puis
    /// des groupes de mesures.
    pub fn step(&self, pixels_per_second: f64, least: f64) -> f64 {
        let pixels_per_beat = pixels_per_second * 60.0 / self.bpm;
        for step in [0.25, 0.5, 1.0] {
            // Une division qui ne tombe pas juste dans la mesure n'est pas proposée.
            let fits = (self.bar / step).fract().abs() < 1.0e-9;
            if fits && step < self.bar && step * pixels_per_beat >= least {
                return step;
            }
        }
        let mut step = self.bar;
        while step * pixels_per_beat < least && step < self.bar * 1024.0 {
            step *= 2.0;
        }
        step
    }

    /// Ligne de la grille la plus proche d'un instant du transport, en secondes.
    pub fn nearest(&self, seconds: f64, step: f64) -> f64 {
        self.seconds_at((self.beats_at(seconds) / step).round() * step)
    }

    /// Numéro de mesure (à partir de 1) et temps dans la mesure (à partir de 1) d'une position.
    pub fn bar_and_beat(&self, beats: f64) -> (i64, f64) {
        let bar = (beats / self.bar + 1.0e-9).floor();
        (bar as i64 + 1, beats - bar * self.bar + 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Tempo = Tempo {
        bpm: 120.0,
        anchor: 0.0,
        bar: 4.0,
    };

    #[test]
    fn beats_and_seconds_convert_both_ways() {
        let tempo = Tempo {
            bpm: 90.0,
            anchor: 2.5,
            bar: 3.0,
        };
        assert_eq!(tempo.beats_at(0.0), 2.5);
        assert!((tempo.beats_at(2.0) - 5.5).abs() < 1.0e-12);
        for seconds in [0.0, 0.37, 12.5] {
            assert!((tempo.seconds_at(tempo.beats_at(seconds)) - seconds).abs() < 1.0e-9);
        }
    }

    #[test]
    fn the_step_follows_the_zoom() {
        // À 120 à la noire, une noire dure une demi-seconde.
        assert_eq!(GRID.step(400.0, 14.0), 0.25);
        assert_eq!(GRID.step(80.0, 14.0), 0.5);
        assert_eq!(GRID.step(40.0, 14.0), 1.0);
        assert_eq!(GRID.step(10.0, 14.0), 4.0);
        assert_eq!(GRID.step(2.0, 14.0), 16.0);
        // En 6/8, la mesure fait trois noires.
        let compound = Tempo { bar: 3.0, ..GRID };
        assert_eq!(compound.step(10.0, 14.0), 3.0);
    }

    #[test]
    fn the_nearest_line_is_found() {
        assert!((GRID.nearest(1.04, 0.25) - 1.0).abs() < 1.0e-12);
        assert!((GRID.nearest(1.07, 0.25) - 1.125).abs() < 1.0e-12);
        let late = Tempo { anchor: 0.5, ..GRID };
        // Le transport est en avance d'une croche : les temps tombent un quart de seconde plus tôt.
        assert!((late.nearest(0.3, 1.0) - 0.25).abs() < 1.0e-12);
    }

    #[test]
    fn bars_are_numbered_from_one() {
        assert_eq!(GRID.bar_and_beat(0.0), (1, 1.0));
        assert_eq!(GRID.bar_and_beat(5.0), (2, 2.0));
        assert_eq!(GRID.bar_and_beat(-1.0), (0, 4.0));
    }
}
