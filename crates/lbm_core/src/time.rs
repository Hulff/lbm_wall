//! Time of day -> palette pair plus blend factor.

pub const DAY: i64 = 86400;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PalettePair {
    pub a: usize,
    pub b: usize,
    /// 0.0 = all `a`, 1.0 = all `b`.
    pub blend: f64,
}

/// `timeline`: (seconds since midnight, palette index), sorted.
/// Blending happens during the last `window` seconds before the next entry.
/// An empty timeline gives the base palette (index 0).
pub fn palette_pair(secs: f64, timeline: &[(i64, usize)], window: f64) -> PalettePair {
    if timeline.is_empty() {
        return PalettePair { a: 0, b: 0, blend: 0.0 };
    }
    let secs = secs.rem_euclid(DAY as f64);
    let i = timeline.iter().rposition(|(s, _)| (*s as f64) <= secs);
    let (n0, j) = match i {
        None => (timeline[timeline.len() - 1].1, 0),
        Some(i) => (timeline[i].1, (i + 1) % timeline.len()),
    };
    let (mut s1, n1) = (timeline[j].0 as f64, timeline[j].1);
    if s1 <= secs {
        s1 += DAY as f64;
    }
    let mut blend = 0.0;
    if window > 0.0 && n0 != n1 && s1 - secs < window {
        blend = (1.0 - (s1 - secs) / window).clamp(0.0, 1.0);
    }
    PalettePair { a: n0, b: n1, blend }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TL: &[(i64, usize)] = &[(3600, 1), (43200, 2), (72000, 3)];

    #[test]
    fn before_first_entry_uses_last_of_previous_day() {
        let p = palette_pair(100.0, TL, 0.0);
        assert_eq!((p.a, p.b, p.blend), (3, 1, 0.0));
    }
    #[test]
    fn exactly_on_entry() {
        let p = palette_pair(43200.0, TL, 600.0);
        assert_eq!((p.a, p.b), (2, 3));
        assert_eq!(p.blend, 0.0);
    }
    #[test]
    fn no_blend_outside_window() {
        assert_eq!(palette_pair(20000.0, TL, 600.0).blend, 0.0);
    }
    #[test]
    fn half_blend_at_half_window() {
        let p = palette_pair(43200.0 - 300.0, TL, 600.0);
        assert_eq!((p.a, p.b), (1, 2));
        assert!((p.blend - 0.5).abs() < 1e-12);
    }
    #[test]
    fn blend_clamped() {
        let p = palette_pair(43200.0 - 0.001, TL, 600.0);
        assert!(p.blend > 0.99 && p.blend <= 1.0);
    }
    #[test]
    fn wraps_midnight_blend() {
        // 00:00 is 300 s before the 00:05 entry; previous palette is last of the day before.
        let p = palette_pair(0.0, &[(300, 1), (72000, 3)], 600.0);
        assert_eq!((p.a, p.b), (3, 1));
        assert!((p.blend - 0.5).abs() < 1e-12);
    }
    #[test]
    fn single_entry_never_blends() {
        let p = palette_pair(5.0, &[(0, 1)], 600.0);
        assert_eq!((p.a, p.b, p.blend), (1, 1, 0.0));
    }
    #[test]
    fn empty_timeline_is_base() {
        assert_eq!(palette_pair(5.0, &[], 600.0).a, 0);
    }
    #[test]
    fn secs_beyond_a_day_wrap() {
        assert_eq!(palette_pair(86400.0 + 100.0, TL, 0.0), palette_pair(100.0, TL, 0.0));
    }
}
