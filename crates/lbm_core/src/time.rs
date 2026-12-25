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
/// Linearly interpolates across the full `[s0, s1]` interval when `window > 0.0`
/// and `n0 != n1`. Hold segments (`n0 == n1`) and `window <= 0.0` yield `blend = 0.0`.
/// An empty timeline gives the base palette (index 0).
pub fn palette_pair(secs: f64, timeline: &[(i64, usize)], window: f64) -> PalettePair {
    if timeline.is_empty() {
        return PalettePair { a: 0, b: 0, blend: 0.0 };
    }
    let secs = secs.rem_euclid(DAY as f64);
    let i = timeline.iter().rposition(|(s, _)| (*s as f64) <= secs);
    let (s0, n0, j) = match i {
        None => (
            timeline[timeline.len() - 1].0 as f64 - DAY as f64,
            timeline[timeline.len() - 1].1,
            0,
        ),
        Some(i) => (timeline[i].0 as f64, timeline[i].1, (i + 1) % timeline.len()),
    };
    let (mut s1, n1) = (timeline[j].0 as f64, timeline[j].1);
    if s1 < s0 {
        s1 += DAY as f64;
    }
    let span = s1 - s0;
    let mut blend = 0.0;
    if window > 0.0 && n0 != n1 && span > 0.0 {
        blend = ((secs - s0) / span).clamp(0.0, 1.0);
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
    fn midpoint_of_long_interval_blends_half() {
        // 3600 -> 43200 midpoint is 23400
        let p = palette_pair(23400.0, TL, 600.0);
        assert_eq!((p.a, p.b), (1, 2));
        assert!((p.blend - 0.5).abs() < 1e-12);
    }
    #[test]
    fn near_end_of_interval_approaches_one() {
        let p = palette_pair(43200.0 - 0.001, TL, 600.0);
        assert_eq!((p.a, p.b), (1, 2));
        assert!(p.blend > 0.999 && p.blend <= 1.0);
    }
    #[test]
    fn hold_segment_never_blends() {
        let tl = &[(5400, 1), (18060, 1), (21600, 2)];
        let p = palette_pair(10000.0, tl, 600.0);
        assert_eq!((p.a, p.b, p.blend), (1, 1, 0.0));
    }
    #[test]
    fn zero_span_does_not_divide_by_zero() {
        let tl = &[(3600, 1), (3600, 2)];
        let p = palette_pair(3600.0, tl, 600.0);
        assert_eq!(p.blend, 0.0);
    }
    #[test]
    fn wraps_midnight_blend() {
        // 20:00 (72000) -> 00:05 (300 next day): span = 14700 s.
        // 00:00 is 14400 s past 20:00.
        let tl = &[(300, 1), (72000, 3)];
        let p = palette_pair(0.0, tl, 600.0);
        assert_eq!((p.a, p.b), (3, 1));
        assert!((p.blend - 14400.0 / 14700.0).abs() < 1e-12);

        // Continuous across 23:59:59 -> 00:00:00
        let p_before = palette_pair(86399.0, tl, 600.0);
        assert!((p.blend - p_before.blend - 1.0 / 14700.0).abs() < 1e-12);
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
    #[test]
    fn may_timeline_cases() {
        // Subset of may.js timeline covering holds & long intervals:
        // 01:30(5400):1(vw5r), 05:01(18060):1(vw5r), 06:00(21600):2(vw5b),
        // 11:00(39600):3(vw5k), 12:00(43200):3(vw5k), 13:10(47400):4(vw5k-l),
        // 16:00(57600):5(vw5l), 17:00(61200):6(vw5m), 18:00(64800):7(vw5n), 19:00(68400):8(vw5o)
        let tl = &[
            (5400, 1),
            (18060, 1),
            (21600, 2),
            (39600, 3),
            (43200, 3),
            (47400, 4),
            (57600, 5),
            (61200, 6),
            (64800, 7),
            (68400, 8),
        ];
        // 05:26 (19560s): blend ~ 0.424, sky (15,19,55) -> (119,151,203) = (59,75,118)
        let p = palette_pair(19560.0, tl, 600.0);
        assert_eq!((p.a, p.b), (1, 2));
        assert!((p.blend - 1500.0 / 3540.0).abs() < 1e-12);
        assert!((p.blend - 0.424).abs() < 1e-3);
        let sky_a = [15u8, 19, 55];
        let sky_b = [119u8, 151, 203];
        let mixed: [u8; 3] = std::array::from_fn(|c| {
            (sky_a[c] as f64 * (1.0 - p.blend) + sky_b[c] as f64 * p.blend).round_ties_even() as u8
        });
        assert_eq!(mixed, [59, 75, 118]);

        // Hold intervals: 01:30->05:01 and 11:00->12:00
        assert_eq!(palette_pair(10000.0, tl, 600.0).blend, 0.0);
        assert_eq!(palette_pair(41400.0, tl, 600.0).blend, 0.0);

        // Long intervals midpoints: 12:00->13:10, 16:00->17:00, 18:00->19:00
        let p_noon = palette_pair(45300.0, tl, 600.0);
        assert_eq!((p_noon.a, p_noon.b), (3, 4));
        assert!((p_noon.blend - 0.5).abs() < 1e-12);

        let p_eve1 = palette_pair(59400.0, tl, 600.0);
        assert_eq!((p_eve1.a, p_eve1.b), (5, 6));
        assert!((p_eve1.blend - 0.5).abs() < 1e-12);

        let p_eve2 = palette_pair(66600.0, tl, 600.0);
        assert_eq!((p_eve2.a, p_eve2.b), (7, 8));
        assert!((p_eve2.blend - 0.5).abs() < 1e-12);
    }
}
