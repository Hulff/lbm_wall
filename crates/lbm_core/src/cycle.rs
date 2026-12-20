//! Palette cycle stepping. Interpretation of the raw values lives here:
//! a cycle with rate R advances R/280 steps per second; flags & 2 = reverse.

use crate::bundle::Cycle;

pub const RATE_DIV: f64 = 280.0;

/// Rotation offset (0..size) for a cycle at animation time `t` seconds.
pub fn cycle_offset(rate: i64, flags: i64, size: usize, t: f64) -> usize {
    if size == 0 {
        return 0;
    }
    let off = ((t * rate as f64 / RATE_DIV).floor() as i64).rem_euclid(size as i64) as usize;
    if flags & 2 != 0 {
        (size - off) % size
    } else {
        off
    }
}

/// Rotate each cycle range discretely. Out-of-range or empty cycles are ignored.
pub fn apply_cycles(colors: &[[u8; 3]; 256], cycles: &[Cycle], t: f64) -> [[u8; 3]; 256] {
    let mut cur = *colors;
    for c in cycles {
        if c.rate <= 0 || c.high <= c.low || c.low < 0 || c.high as usize >= colors.len() {
            continue;
        }
        let (lo, hi) = (c.low as usize, c.high as usize);
        let size = hi - lo + 1;
        let off = cycle_offset(c.rate, c.flags, size, t);
        for i in 0..size {
            cur[lo + (i + off) % size] = colors[lo + i];
        }
    }
    cur
}

/// Rotate each cycle range with fractional blending (`blendShift`) between consecutive steps.
pub fn apply_cycles_smooth(colors: &[[u8; 3]; 256], cycles: &[Cycle], t: f64) -> [[u8; 3]; 256] {
    let mut cur = *colors;
    for c in cycles {
        if c.rate <= 0 || c.high <= c.low || c.low < 0 || c.high as usize >= colors.len() {
            continue;
        }
        let (lo, hi) = (c.low as usize, c.high as usize);
        let size = hi - lo + 1;
        let phase = t * c.rate as f64 / RATE_DIV;
        let floor_p = phase.floor();
        let frac = phase - floor_p;
        let step0 = (floor_p as i64).rem_euclid(size as i64) as usize;
        let step1 = (step0 + 1) % size;
        let (off0, off1) = if c.flags & 2 != 0 {
            ((size - step0) % size, (size - step1) % size)
        } else {
            (step0, step1)
        };
        for j in 0..size {
            let c0 = colors[lo + (j + size - off0) % size];
            let c1 = colors[lo + (j + size - off1) % size];
            for ch in 0..3 {
                cur[lo + j][ch] =
                    (c0[ch] as f64 * (1.0 - frac) + c1[ch] as f64 * frac).round_ties_even() as u8;
            }
        }
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cyc(rate: i64, flags: i64, low: i64, high: i64) -> Cycle {
        Cycle { rate, flags, low, high }
    }
    fn ramp() -> [[u8; 3]; 256] {
        let mut c = [[0u8; 3]; 256];
        for (i, slot) in c.iter_mut().enumerate() {
            *slot = [i as u8, 0, 0];
        }
        c
    }

    #[test]
    fn rate_zero_is_noop() {
        let c = ramp();
        assert_eq!(apply_cycles(&c, &[cyc(0, 0, 0, 7)], 100.0), c);
    }
    #[test]
    fn empty_range_is_noop() {
        let c = ramp();
        assert_eq!(apply_cycles(&c, &[cyc(280, 0, 3, 3), cyc(280, 0, 5, 2)], 10.0), c);
    }
    #[test]
    fn out_of_range_is_noop() {
        let c = ramp();
        assert_eq!(apply_cycles(&c, &[cyc(280, 0, 0, 260)], 10.0), c);
    }
    #[test]
    fn forward_one_step_per_second_at_rate_280() {
        let out = apply_cycles(&ramp(), &[cyc(280, 0, 0, 3)], 1.0);
        assert_eq!(out[1][0], 0);
        assert_eq!(out[0][0], 3);
        assert_eq!(out[4][0], 4); // outside range untouched
    }
    #[test]
    fn reverse_flag() {
        let out = apply_cycles(&ramp(), &[cyc(280, 2, 0, 3)], 1.0);
        assert_eq!(out[0][0], 1);
        assert_eq!(out[3][0], 0);
    }
    #[test]
    fn offset_wraps_at_size() {
        assert_eq!(cycle_offset(280, 0, 4, 4.0), 0);
        assert_eq!(cycle_offset(280, 0, 4, 5.0), 1);
    }
    #[test]
    fn step_boundary() {
        // rate 140: one step per 2 s
        assert_eq!(cycle_offset(140, 0, 10, 1.999), 0);
        assert_eq!(cycle_offset(140, 0, 10, 2.0), 1);
    }
    #[test]
    fn reverse_at_zero_offset_stays_zero() {
        assert_eq!(cycle_offset(280, 2, 4, 0.0), 0);
    }
    #[test]
    fn smooth_at_zero_frac_matches_discrete() {
        let c = ramp();
        for flags in [0, 2] {
            for t in [0.0, 1.0, 2.0, 3.0] {
                assert_eq!(
                    apply_cycles_smooth(&c, &[cyc(280, flags, 0, 3)], t),
                    apply_cycles(&c, &[cyc(280, flags, 0, 3)], t)
                );
            }
        }
    }
    #[test]
    fn smooth_at_half_frac_averages_neighbors() {
        let mut c = [[0u8; 3]; 256];
        c[0] = [0, 0, 0];
        c[1] = [100, 0, 0];
        c[2] = [200, 0, 0];
        c[3] = [40, 0, 0];
        // At t=0.5, rate=280 -> phase=0.5: slot 1 blends c[1] (off0=0) and c[0] (off1=1) = 50.
        let out = apply_cycles_smooth(&c, &[cyc(280, 0, 0, 3)], 0.5);
        assert_eq!(out[1][0], 50);
        assert_eq!(out[2][0], 150);
        assert_eq!(out[3][0], 120);
        assert_eq!(out[0][0], 20); // wrap-around between c[0]=0 and c[3]=40
    }
    #[test]
    fn smooth_reverse_and_wrap_around() {
        let mut c = [[0u8; 3]; 256];
        c[2] = [0, 0, 0];
        c[3] = [100, 0, 0];
        c[4] = [200, 0, 0];
        // Reverse at t=0.5: slot 2 blends c[2] (off0=0) and c[3] (off1=2 -> 2+3-2=3) = 50.
        // Slot 4 blends c[4] and c[2] (wrap-around) = 100.
        let out = apply_cycles_smooth(&c, &[cyc(280, 2, 2, 4)], 0.5);
        assert_eq!(out[2][0], 50);
        assert_eq!(out[3][0], 150);
        assert_eq!(out[4][0], 100);
        assert_eq!(out[0][0], 0);
        assert_eq!(out[5][0], 0);
    }
}
