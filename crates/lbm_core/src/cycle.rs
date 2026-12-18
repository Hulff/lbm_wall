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

/// Rotate each cycle range. Out-of-range or empty cycles are ignored.
pub fn apply_cycles(colors: &[[u8; 3]], cycles: &[Cycle], t: f64) -> Vec<[u8; 3]> {
    let mut cur = colors.to_vec();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cyc(rate: i64, flags: i64, low: i64, high: i64) -> Cycle {
        Cycle { rate, flags, low, high }
    }
    fn ramp(n: usize) -> Vec<[u8; 3]> {
        (0..n).map(|i| [i as u8, 0, 0]).collect()
    }

    #[test]
    fn rate_zero_is_noop() {
        let c = ramp(8);
        assert_eq!(apply_cycles(&c, &[cyc(0, 0, 0, 7)], 100.0), c);
    }
    #[test]
    fn empty_range_is_noop() {
        let c = ramp(8);
        assert_eq!(apply_cycles(&c, &[cyc(280, 0, 3, 3), cyc(280, 0, 5, 2)], 10.0), c);
    }
    #[test]
    fn out_of_range_is_noop() {
        let c = ramp(8);
        assert_eq!(apply_cycles(&c, &[cyc(280, 0, 0, 20)], 10.0), c);
    }
    #[test]
    fn forward_one_step_per_second_at_rate_280() {
        let out = apply_cycles(&ramp(8), &[cyc(280, 0, 0, 3)], 1.0);
        assert_eq!(out[1][0], 0);
        assert_eq!(out[0][0], 3);
        assert_eq!(out[4][0], 4); // outside range untouched
    }
    #[test]
    fn reverse_flag() {
        let out = apply_cycles(&ramp(8), &[cyc(280, 2, 0, 3)], 1.0);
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
}
