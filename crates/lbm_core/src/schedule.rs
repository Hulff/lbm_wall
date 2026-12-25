//! When can the picture next change? The renderer sleeps until then.

use crate::bundle::{Cycle, Scene};
use crate::cycle::RATE_DIV;
use crate::time::palette_pair;

/// Longest sleep, a safety net for clock jumps (suspend, NTP).
pub const MAX_WAIT: f64 = 60.0;
/// While something animates smoothly (time blend, weather fade) update this often.
pub const SMOOTH_TICK: f64 = 1.0;
/// Never ask for a wake sooner than this.
pub const MIN_WAIT: f64 = 0.001;

/// Seconds until any active cycle advances by one step. `None` if nothing cycles.
pub fn next_cycle_step(cycles: &[Cycle], t: f64) -> Option<f64> {
    cycles
        .iter()
        .filter(|c| c.rate > 0 && c.high > c.low && c.low >= 0)
        .map(|c| {
            let x = t * c.rate as f64 / RATE_DIV;
            ((x.floor() + 1.0) - x) * RATE_DIV / c.rate as f64
        })
        .reduce(f64::min)
}

/// Seconds until the rendered palette or grade can differ from now.
/// `secs`: time of day. `t`: animation seconds. `window`: blend window.
pub fn next_change(scene: &Scene, secs: f64, t: f64, window: f64, weather_fading: bool) -> f64 {
    let mut wait = MAX_WAIT;
    if weather_fading {
        wait = wait.min(SMOOTH_TICK);
    }
    let pair = palette_pair(secs, &scene.timeline, window);
    if pair.blend > 0.0 || (window > 0.0 && pair.a != pair.b) {
        wait = wait.min(SMOOTH_TICK);
    } else if !scene.timeline.is_empty() {
        // Time until the next timeline entry (end of hold segment or disabled blend).
        let day = crate::time::DAY as f64;
        let s = secs.rem_euclid(day);
        let next = scene
            .timeline
            .iter()
            .map(|(e, _)| *e as f64)
            .map(|e| if e > s { e - s } else { e + day - s })
            .fold(f64::MAX, f64::min);
        wait = wait.min(next);
    }
    let pal = &scene.palettes[if pair.blend >= 0.5 { pair.b } else { pair.a }];
    if let Some(c) = next_cycle_step(&pal.cycles, t) {
        wait = wait.min(c);
    }
    wait.max(MIN_WAIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::Palette;
    use crate::grade::{Grade, GradeSet};

    fn cyc(rate: i64) -> Cycle {
        Cycle { rate, flags: 0, low: 0, high: 3 }
    }
    fn scene(cycles: Vec<Cycle>, timeline: Vec<(i64, usize)>) -> Scene {
        let pal = |n: &str, c: Vec<Cycle>| Palette { name: n.into(), colors: [[0; 3]; 256], cycles: c };
        let g = Grade::IDENTITY;
        Scene {
            name: "t".into(),
            width: 1,
            height: 1,
            indices: vec![0],
            palettes: vec![pal("base", cycles.clone()), pal("a", cycles.clone()), pal("b", cycles)],
            timeline,
            grades: GradeSet { clear: g, cloudy: g, rain: g },
            hist: vec![0; 256],
        }
    }

    #[test]
    fn no_cycles_none() {
        assert_eq!(next_cycle_step(&[], 0.0), None);
        assert_eq!(next_cycle_step(&[cyc(0)], 0.0), None);
        assert_eq!(next_cycle_step(&[Cycle { rate: 280, flags: 0, low: 3, high: 3 }], 0.0), None);
    }
    #[test]
    fn rate_280_is_one_second() {
        assert!((next_cycle_step(&[cyc(280)], 0.0).unwrap() - 1.0).abs() < 1e-9);
        assert!((next_cycle_step(&[cyc(280)], 0.25).unwrap() - 0.75).abs() < 1e-9);
    }
    #[test]
    fn rate_140_at_t1() {
        assert!((next_cycle_step(&[cyc(140)], 1.0).unwrap() - 1.0).abs() < 1e-9);
    }
    #[test]
    fn fastest_cycle_wins() {
        let w = next_cycle_step(&[cyc(140), cyc(560)], 0.0).unwrap();
        assert!((w - 0.5).abs() < 1e-9);
    }
    #[test]
    fn exactly_on_step_waits_full_step() {
        assert!((next_cycle_step(&[cyc(280)], 3.0).unwrap() - 1.0).abs() < 1e-9);
    }
    #[test]
    fn idle_night_long_wait_capped() {
        let s = scene(vec![], vec![(0, 1), (18060, 1), (21600, 2)]);
        let w = next_change(&s, 1000.0, 0.0, 600.0, false);
        assert_eq!(w, MAX_WAIT);
    }
    #[test]
    fn wakes_at_hold_end() {
        let s = scene(vec![], vec![(0, 1), (3000, 1), (3600, 2)]);
        // 30 s before hold ends at 3000 -> wakes at 3000
        let w = next_change(&s, 2970.0, 0.0, 600.0, false);
        assert!((w - 30.0).abs() < 1e-9);
    }
    #[test]
    fn blending_ticks_every_second() {
        let s = scene(vec![], vec![(0, 1), (3600, 2)]);
        assert_eq!(next_change(&s, 0.0, 0.0, 600.0, false), SMOOTH_TICK);
        assert_eq!(next_change(&s, 1800.0, 0.0, 600.0, false), SMOOTH_TICK);
        assert_eq!(next_change(&s, 3300.0, 0.0, 600.0, false), SMOOTH_TICK);
    }
    #[test]
    fn weather_fade_ticks() {
        let s = scene(vec![], vec![(0, 1)]);
        assert_eq!(next_change(&s, 100.0, 0.0, 600.0, true), SMOOTH_TICK);
    }
    #[test]
    fn cycles_drive_wake() {
        let s = scene(vec![cyc(280)], vec![(0, 1)]);
        assert!((next_change(&s, 100.0, 0.5, 0.0, false) - 0.5).abs() < 1e-9);
    }
    #[test]
    fn wraps_across_midnight() {
        let s = scene(vec![], vec![(300, 1), (43200, 2)]);
        // 23:59:50, next entry is 00:05 -> 310 s away, capped at MAX_WAIT
        let w = next_change(&s, 86390.0, 0.0, 0.0, false);
        assert_eq!(w, MAX_WAIT);
        // 00:04:50 -> 10 s
        let w = next_change(&s, 290.0, 0.0, 0.0, false);
        assert!((w - 10.0).abs() < 1e-9);
    }
    #[test]
    fn always_positive_and_bounded() {
        let s = scene(vec![cyc(280)], vec![(0, 1), (3600, 2)]);
        for i in 0..2000 {
            let w = next_change(&s, i as f64 * 7.3, i as f64 * 0.37, 600.0, i % 3 == 0);
            assert!((MIN_WAIT..=MAX_WAIT).contains(&w), "{w}");
        }
    }
}
