//! lbm_core: pure logic for the lbm_wall live wallpaper.
//! No GPU, network or windowing. Time is always passed in, never read.

pub mod bundle;
pub mod crossfade;
pub mod cycle;
pub mod framing;
pub mod grade;
pub mod schedule;
pub mod sim;
pub mod time;
pub mod weather;

pub use bundle::{Cycle, Palette, Scene};
pub use crossfade::WeatherState;
pub use framing::{compute_framing, pan_offset_y, FillMode, FilterMode, FramingRect, PanMode, ScaleMode};
pub use grade::{Grade, GradeSet};
pub use time::{palette_pair, PalettePair, DAY};
pub use weather::{from_wmo, Weather, WeatherSource};

/// Non-zero sentinel enabling continuous linear `[s0, s1]` timeline blending
/// in `palette_pair` (kept for API compatibility; `<= 0.0` disables blending).
pub const DEFAULT_BLEND_WINDOW: f64 = 600.0;

/// 256-entry RGB palette (stack-allocated, zero heap allocations per frame).
pub type Colors = [[u8; 3]; 256];

impl Scene {
    /// Final 256-color palette at time-of-day `secs` and animation time `t`
    /// (blend between timeline palettes, then cycle stepping).
    /// Mirrors `Engine.palette` in lbm_engine.py.
    pub fn palette_at(&self, secs: f64, t: f64, window: f64) -> Colors {
        self.palette_at_mode(secs, t, window, false)
    }

    pub fn palette_at_mode(&self, secs: f64, t: f64, window: f64, smooth_cycle: bool) -> Colors {
        let pair = palette_pair(secs, &self.timeline, window);
        let pa = &self.palettes[pair.a];
        let (colors, cycles) = if pair.blend > 0.0 {
            let pb = &self.palettes[pair.b];
            let f = pair.blend;
            let mut mixed = [[0u8; 3]; 256];
            for (dst, (x, y)) in mixed.iter_mut().zip(pa.colors.iter().zip(&pb.colors)) {
                for c in 0..3 {
                    dst[c] = (x[c] as f64 * (1.0 - f) + y[c] as f64 * f).round_ties_even() as u8;
                }
            }
            (mixed, if f >= 0.5 { &pb.cycles } else { &pa.cycles })
        } else {
            (pa.colors, &pa.cycles)
        };
        if smooth_cycle {
            cycle::apply_cycles_smooth(&colors, cycles, t)
        } else {
            cycle::apply_cycles(&colors, cycles, t)
        }
    }
}
