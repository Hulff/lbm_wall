//! Decide when a theme export is worth doing: only on a big change, never
//! faster than a minimum interval, so wallpaper-driven recoloring cannot flap.

use crate::oklab::{distance, Lab};
use lbm_core::weather::Weather;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeBucket {
    Night,
    Dawn,
    Day,
    Dusk,
}

/// Fixed hour edges: dawn 05-08, day 08-17, dusk 17-20, night otherwise.
pub fn time_bucket(secs: f64) -> TimeBucket {
    let h = secs.rem_euclid(86400.0) / 3600.0;
    match h {
        h if (5.0..8.0).contains(&h) => TimeBucket::Dawn,
        h if (8.0..17.0).contains(&h) => TimeBucket::Day,
        h if (17.0..20.0).contains(&h) => TimeBucket::Dusk,
        _ => TimeBucket::Night,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    pub time: TimeBucket,
    pub weather: Weather,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    First,
    Bucket,
    Color,
}

/// Symmetric mean nearest-neighbor distance between two color sets (order independent).
pub fn set_distance(a: &[Lab], b: &[Lab]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return if a.is_empty() && b.is_empty() { 0.0 } else { f32::MAX };
    }
    let one_way = |x: &[Lab], y: &[Lab]| {
        x.iter().map(|p| y.iter().map(|q| distance(p, q)).fold(f32::MAX, f32::min)).sum::<f32>() / x.len() as f32
    };
    one_way(a, b).max(one_way(b, a))
}

pub struct ExportGate {
    threshold: f32,
    min_interval: f64,
    last: Option<(Vec<Lab>, Bucket, f64)>,
}

impl ExportGate {
    pub fn new(threshold: f64, min_interval_secs: f64) -> Self {
        ExportGate { threshold: threshold as f32, min_interval: min_interval_secs, last: None }
    }

    /// Returns why to export now, or None. Records the export when it returns Some.
    pub fn check(&mut self, colors: &[Lab], bucket: Bucket, now: f64) -> Option<Reason> {
        let reason = match &self.last {
            None => Some(Reason::First),
            Some((_, _, at)) if {
                let elapsed = if now >= *at { now - *at } else { (now + 86400.0) - *at };
                elapsed < self.min_interval
            } => None,
            Some((_, b, _)) if *b != bucket => Some(Reason::Bucket),
            Some((old, _, _)) if set_distance(old, colors) > self.threshold => Some(Reason::Color),
            _ => None,
        };
        if reason.is_some() {
            self.last = Some((colors.to_vec(), bucket, now));
        }
        reason
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Bucket = Bucket { time: TimeBucket::Day, weather: Weather::Clear };
    fn set(l: f32) -> Vec<Lab> {
        vec![[l, 0.0, 0.0], [l * 0.5, 0.05, 0.0]]
    }

    #[test]
    fn first_call_exports() {
        let mut g = ExportGate::new(0.05, 600.0);
        assert_eq!(g.check(&set(0.5), B, 0.0), Some(Reason::First));
    }
    #[test]
    fn small_drift_never_exports() {
        let mut g = ExportGate::new(0.05, 600.0);
        g.check(&set(0.5), B, 0.0);
        for i in 1..200 {
            assert_eq!(g.check(&set(0.5 + 0.0001 * i as f32), B, 1000.0 * i as f64), None);
        }
    }
    #[test]
    fn big_change_exports() {
        let mut g = ExportGate::new(0.05, 600.0);
        g.check(&set(0.5), B, 0.0);
        assert_eq!(g.check(&set(0.7), B, 700.0), Some(Reason::Color));
    }
    #[test]
    fn bucket_change_exports() {
        let mut g = ExportGate::new(0.05, 600.0);
        g.check(&set(0.5), B, 0.0);
        let rain = Bucket { weather: Weather::Rain, ..B };
        assert_eq!(g.check(&set(0.5), rain, 700.0), Some(Reason::Bucket));
        let dusk = Bucket { time: TimeBucket::Dusk, ..rain };
        assert_eq!(g.check(&set(0.5), dusk, 1400.0), Some(Reason::Bucket));
    }
    #[test]
    fn min_interval_blocks_flapping() {
        let mut g = ExportGate::new(0.05, 600.0);
        g.check(&set(0.5), B, 0.0);
        assert_eq!(g.check(&set(0.9), B, 100.0), None);
        let rain = Bucket { weather: Weather::Rain, ..B };
        assert_eq!(g.check(&set(0.9), rain, 200.0), None);
        // after the interval the pending change goes through
        assert_eq!(g.check(&set(0.9), rain, 601.0), Some(Reason::Bucket));
    }
    #[test]
    fn set_distance_is_order_independent() {
        let a = vec![[0.1, 0.0, 0.0], [0.9, 0.0, 0.0]];
        let b = vec![[0.9, 0.0, 0.0], [0.1, 0.0, 0.0]];
        assert_eq!(set_distance(&a, &b), 0.0);
    }
    #[test]
    fn buckets() {
        assert_eq!(time_bucket(3.0 * 3600.0), TimeBucket::Night);
        assert_eq!(time_bucket(6.0 * 3600.0), TimeBucket::Dawn);
        assert_eq!(time_bucket(12.0 * 3600.0), TimeBucket::Day);
        assert_eq!(time_bucket(18.0 * 3600.0), TimeBucket::Dusk);
        assert_eq!(time_bucket(23.0 * 3600.0), TimeBucket::Night);
    }
    #[test]
    fn midnight_wrap_respects_min_interval() {
        let mut g = ExportGate::new(0.05, 900.0);
        g.check(&set(0.5), B, 86100.0); // 23:55
        assert_eq!(g.check(&set(0.9), B, 120.0), None); // 00:02 (420s < 900s)
        assert_eq!(g.check(&set(0.9), B, 700.0), Some(Reason::Color)); // 00:11:40 (1000s >= 900s)
    }
}
