//! lbm_core: pure logic for the lbm_wall live wallpaper.
//! No GPU, network or windowing. Time is always passed in, never read.

pub mod bundle;
pub mod crossfade;
pub mod cycle;
pub mod grade;
pub mod schedule;
pub mod sim;
pub mod time;
pub mod weather;

pub use bundle::{Cycle, Palette, Scene};
pub use crossfade::WeatherState;
pub use grade::{Grade, GradeSet};
pub use time::{palette_pair, PalettePair, DAY};
pub use weather::{from_wmo, Weather, WeatherSource};

/// Default window (seconds) before a timeline entry in which palettes blend.
pub const DEFAULT_BLEND_WINDOW: f64 = 600.0;

/// 256-entry RGB palette.
pub type Colors = Vec<[u8; 3]>;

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
            let mixed: Colors = pa
                .colors
                .iter()
                .zip(&pb.colors)
                .map(|(x, y)| {
                    let mut o = [0u8; 3];
                    for c in 0..3 {
                        o[c] = (x[c] as f64 * (1.0 - f) + y[c] as f64 * f).round_ties_even() as u8;
                    }
                    o
                })
                .collect();
            (mixed, if f >= 0.5 { &pb.cycles } else { &pa.cycles })
        } else {
            (pa.colors.clone(), &pa.cycles)
        };
        if smooth_cycle {
            cycle::apply_cycles_smooth(&colors, cycles, t)
        } else {
            cycle::apply_cycles(&colors, cycles, t)
        }
    }
}
