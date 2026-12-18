//! Dominant colors from a 256-entry palette weighted by the index histogram.
//! Median cut in OKLab. Input is the stable (unrotated) palette, so color
//! cycling never changes the result.

use crate::oklab::{oklab_to_srgb, srgb_to_oklab, Lab};

#[derive(Debug, Clone, PartialEq)]
pub struct Dominant {
    pub rgb: [u8; 3],
    pub lab: Lab,
    /// Pixel count represented.
    pub weight: u64,
}

#[derive(Clone)]
struct Item {
    rgb: [u8; 3],
    lab: Lab,
    w: u64,
}

fn extent(items: &[Item]) -> ([f32; 3], usize) {
    let mut ext = [0.0f32; 3];
    for (ax, e) in ext.iter_mut().enumerate() {
        let lo = items.iter().map(|i| i.lab[ax]).fold(f32::MAX, f32::min);
        let hi = items.iter().map(|i| i.lab[ax]).fold(f32::MIN, f32::max);
        *e = hi - lo;
    }
    let best = (0..3).max_by(|&a, &b| ext[a].total_cmp(&ext[b])).unwrap();
    (ext, best)
}

fn total(items: &[Item]) -> u64 {
    items.iter().map(|i| i.w).sum()
}

/// Up to `k` dominant colors, heaviest first. Palette entries with zero weight are ignored.
pub fn dominant_colors(palette: &[[u8; 3]], hist: &[u32], k: usize) -> Vec<Dominant> {
    let items: Vec<Item> = palette
        .iter()
        .zip(hist)
        .filter(|(_, &w)| w > 0)
        .map(|(&rgb, &w)| Item { rgb, lab: srgb_to_oklab(rgb), w: w as u64 })
        .collect();
    if items.is_empty() || k == 0 {
        return vec![];
    }
    let mut boxes = vec![items];
    while boxes.len() < k {
        // Pick the box that is both wide and heavy.
        let pick = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() >= 2 && extent(b).0.iter().cloned().fold(0.0, f32::max) > 1e-6)
            .max_by(|(_, a), (_, b)| {
                let sa = extent(a).0.iter().cloned().fold(0.0, f32::max) * (total(a) as f32).sqrt();
                let sb = extent(b).0.iter().cloned().fold(0.0, f32::max) * (total(b) as f32).sqrt();
                sa.total_cmp(&sb)
            })
            .map(|(i, _)| i);
        let Some(i) = pick else { break };
        let mut b = boxes.swap_remove(i);
        let (_, ax) = extent(&b);
        b.sort_by(|x, y| x.lab[ax].total_cmp(&y.lab[ax]));
        let half = total(&b) / 2;
        let (mut acc, mut cut) = (0u64, 1);
        for (n, it) in b.iter().enumerate() {
            acc += it.w;
            if acc >= half {
                cut = (n + 1).clamp(1, b.len() - 1);
                break;
            }
        }
        let hi = b.split_off(cut);
        boxes.push(b);
        boxes.push(hi);
    }
    let mut out: Vec<Dominant> = boxes
        .iter()
        .map(|b| {
            let w = total(b);
            let mut lab = [0.0f32; 3];
            for it in b {
                for c in 0..3 {
                    lab[c] += it.lab[c] * it.w as f32 / w as f32;
                }
            }
            // A box of one distinct color keeps its exact RGB.
            let rgb = if b.len() == 1 { b[0].rgb } else { oklab_to_srgb(lab) };
            Dominant { rgb, lab, weight: w }
        })
        .collect();
    out.sort_by(|a, b| b.weight.cmp(&a.weight));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pal(colors: &[[u8; 3]]) -> Vec<[u8; 3]> {
        let mut p = vec![[0u8; 3]; 256];
        p[..colors.len()].copy_from_slice(colors);
        p
    }
    fn hist(w: &[u32]) -> Vec<u32> {
        let mut h = vec![0u32; 256];
        h[..w.len()].copy_from_slice(w);
        h
    }

    #[test]
    fn two_colors_come_back() {
        let d = dominant_colors(&pal(&[[255, 0, 0], [0, 0, 255]]), &hist(&[100, 100]), 6);
        assert_eq!(d.len(), 2);
        let mut got: Vec<_> = d.iter().map(|x| x.rgb).collect();
        got.sort();
        assert_eq!(got, vec![[0, 0, 255], [255, 0, 0]]);
    }
    #[test]
    fn weight_orders_result() {
        let d = dominant_colors(&pal(&[[255, 0, 0], [0, 0, 255]]), &hist(&[10, 900]), 4);
        assert_eq!(d[0].rgb, [0, 0, 255]);
        assert_eq!(d[0].weight, 900);
    }
    #[test]
    fn length_at_most_k() {
        let colors: Vec<[u8; 3]> = (0..64).map(|i| [i as u8 * 4, 255 - i as u8 * 4, (i * 7 % 256) as u8]).collect();
        let h = vec![10u32; 64];
        for k in [1, 3, 8] {
            assert!(dominant_colors(&pal(&colors), &hist(&h), k).len() <= k);
        }
        assert_eq!(dominant_colors(&pal(&colors), &hist(&h), 8).len(), 8);
    }
    #[test]
    fn zero_weight_ignored_and_empty_ok() {
        assert!(dominant_colors(&pal(&[[1, 2, 3]]), &vec![0; 256], 6).is_empty());
        assert!(dominant_colors(&pal(&[[1, 2, 3]]), &hist(&[5]), 0).is_empty());
    }
    #[test]
    fn total_weight_preserved() {
        let colors: Vec<[u8; 3]> = (0..40).map(|i| [i as u8 * 6, i as u8 * 3, 100]).collect();
        let h: Vec<u32> = (1..=40).collect();
        let d = dominant_colors(&pal(&colors), &hist(&h), 6);
        assert_eq!(d.iter().map(|x| x.weight).sum::<u64>(), (1..=40u64).sum::<u64>());
    }
    #[test]
    fn single_color() {
        let d = dominant_colors(&pal(&[[9, 8, 7]]), &hist(&[50]), 6);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].rgb, [9, 8, 7]);
    }
}
