//! The host's tempo grid: where bars, beats and their subdivisions fall, to draw them and snap
//! time-shifted notes to them.
//!
//! The tempo and the time signature are assumed constant over the take.

/// Host tempo and time signature, relative to the transport position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tempo {
    /// Quarter notes per minute.
    pub bpm: f64,
    /// Position in quarter notes the transport would have at sample zero.
    pub anchor: f64,
    /// Length of a bar, in quarter notes.
    pub bar: f64,
}

impl Tempo {
    /// Position in quarter notes at a transport time, in seconds.
    pub fn beats_at(&self, seconds: f64) -> f64 {
        self.anchor + seconds * self.bpm / 60.0
    }

    /// Transport time, in seconds, of a position in quarter notes.
    pub fn seconds_at(&self, beats: f64) -> f64 {
        (beats - self.anchor) * 60.0 / self.bpm
    }

    /// Grid step, in quarter notes, such that two lines are at least `least` pixels apart: the
    /// sixteenth note when zoomed in enough, otherwise the eighth note, the quarter note, the bar,
    /// then groups of bars.
    pub fn step(&self, pixels_per_second: f64, least: f64) -> f64 {
        let pixels_per_beat = pixels_per_second * 60.0 / self.bpm;
        for step in [0.25, 0.5, 1.0] {
            // A subdivision that does not divide the bar evenly is not offered.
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

    /// Grid line nearest to a transport time, in seconds.
    pub fn nearest(&self, seconds: f64, step: f64) -> f64 {
        self.seconds_at((self.beats_at(seconds) / step).round() * step)
    }

    /// Bar number (from 1) and beat within the bar (from 1) of a position.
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
        // At 120 bpm, a quarter note lasts half a second.
        assert_eq!(GRID.step(400.0, 14.0), 0.25);
        assert_eq!(GRID.step(80.0, 14.0), 0.5);
        assert_eq!(GRID.step(40.0, 14.0), 1.0);
        assert_eq!(GRID.step(10.0, 14.0), 4.0);
        assert_eq!(GRID.step(2.0, 14.0), 16.0);
        // In 6/8, the bar is three quarter notes long.
        let compound = Tempo { bar: 3.0, ..GRID };
        assert_eq!(compound.step(10.0, 14.0), 3.0);
    }

    #[test]
    fn the_nearest_line_is_found() {
        assert!((GRID.nearest(1.04, 0.25) - 1.0).abs() < 1.0e-12);
        assert!((GRID.nearest(1.07, 0.25) - 1.125).abs() < 1.0e-12);
        let late = Tempo { anchor: 0.5, ..GRID };
        // The transport is an eighth note ahead: beats fall a quarter of a second earlier.
        assert!((late.nearest(0.3, 1.0) - 0.25).abs() < 1.0e-12);
    }

    #[test]
    fn bars_are_numbered_from_one() {
        assert_eq!(GRID.bar_and_beat(0.0), (1, 1.0));
        assert_eq!(GRID.bar_and_beat(5.0), (2, 2.0));
        assert_eq!(GRID.bar_and_beat(-1.0), (0, 4.0));
    }
}
