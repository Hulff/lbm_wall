//! Smooth weather transitions. A new target mid-fade starts from the
//! currently mixed grade, so nothing pops.

use crate::grade::{Grade, GradeSet};
use crate::weather::Weather;

pub const DEFAULT_FADE_SECS: f64 = 180.0;

#[derive(Debug, Clone)]
pub struct WeatherState {
    grades: GradeSet,
    target: Weather,
    from: Grade,
    from_rain: f32,
    start: f64,
    duration: f64,
    default_duration: f64,
}

impl WeatherState {
    pub fn new(initial: Weather, grades: GradeSet, duration: f64) -> Self {
        let from_rain = if initial == Weather::Rain { 1.0 } else { 0.0 };
        WeatherState {
            from: grades.get(initial),
            from_rain,
            grades,
            target: initial,
            start: 0.0,
            duration,
            default_duration: duration,
        }
    }

    pub fn target(&self) -> Weather {
        self.target
    }

    /// Start fading to `w` at time `now` (seconds, any monotonic clock). No-op if already the target.
    pub fn set_target(&mut self, w: Weather, now: f64) {
        if w == self.target {
            return;
        }
        self.set_target_with_duration(w, now, self.default_duration);
    }

    /// Start fading to `w` with a custom duration (seconds).
    pub fn set_target_with_duration(&mut self, w: Weather, now: f64, duration: f64) {
        if w == self.target && !self.is_fading(now) {
            return;
        }
        self.from = self.grade_at(now);
        self.from_rain = self.rain_factor(now);
        self.target = w;
        self.start = now;
        self.duration = duration;
    }

    fn factor(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            1.0
        } else {
            ((now - self.start) / self.duration).clamp(0.0, 1.0) as f32
        }
    }

    pub fn grade_at(&self, now: f64) -> Grade {
        Grade::lerp(&self.from, &self.grades.get(self.target), self.factor(now))
    }

    /// Smooth 0..1 rain intensity matching the weather crossfade.
    pub fn rain_factor(&self, now: f64) -> f32 {
        let to_rain = if self.target == Weather::Rain { 1.0 } else { 0.0 };
        self.from_rain + (to_rain - self.from_rain) * self.factor(now)
    }

    pub fn is_fading(&self, now: f64) -> bool {
        now - self.start < self.duration && self.from != self.grades.get(self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> GradeSet {
        GradeSet {
            clear: Grade::IDENTITY,
            cloudy: Grade { saturation: 0.7, brightness: 0.8, tint: [0.9, 1.0, 1.1] },
            rain: Grade { saturation: 0.5, brightness: 0.6, tint: [0.8, 0.9, 1.2] },
        }
    }

    #[test]
    fn starts_at_initial() {
        let s = WeatherState::new(Weather::Clear, set(), 100.0);
        assert_eq!(s.grade_at(5.0), set().clear);
    }
    #[test]
    fn halfway_is_midpoint() {
        let mut s = WeatherState::new(Weather::Clear, set(), 100.0);
        s.set_target(Weather::Rain, 1000.0);
        let g = s.grade_at(1050.0);
        assert!((g.saturation - 0.75).abs() < 1e-6);
    }
    #[test]
    fn finished_equals_target() {
        let mut s = WeatherState::new(Weather::Clear, set(), 100.0);
        s.set_target(Weather::Rain, 0.0);
        assert_eq!(s.grade_at(100.0), set().rain);
        assert_eq!(s.grade_at(9999.0), set().rain);
        assert!(!s.is_fading(100.0));
    }
    #[test]
    fn retarget_is_continuous() {
        let mut s = WeatherState::new(Weather::Clear, set(), 100.0);
        s.set_target(Weather::Rain, 0.0);
        let before = s.grade_at(40.0);
        s.set_target(Weather::Cloudy, 40.0);
        let after = s.grade_at(40.0);
        assert!((before.saturation - after.saturation).abs() < 1e-6);
        assert!((before.brightness - after.brightness).abs() < 1e-6);
        // and it ends at cloudy
        assert_eq!(s.grade_at(140.0), set().cloudy);
    }
    #[test]
    fn same_target_is_noop() {
        let mut s = WeatherState::new(Weather::Clear, set(), 100.0);
        s.set_target(Weather::Clear, 50.0);
        assert!(!s.is_fading(51.0));
    }
    #[test]
    fn custom_duration_fades_fast() {
        let mut s = WeatherState::new(Weather::Clear, set(), 180.0);
        s.set_target_with_duration(Weather::Rain, 10.0, 0.8);
        assert!(s.is_fading(10.4));
        assert_eq!(s.grade_at(10.8), set().rain);
        assert!((s.rain_factor(10.8) - 1.0).abs() < 1e-6);
    }
}
