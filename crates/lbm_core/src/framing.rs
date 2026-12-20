//! Pure framing math: cover / fit / integer scaling, crop and offset placement.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScaleMode {
    #[default]
    Cover,
    Fit,
    Integer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilterMode {
    #[default]
    Nearest,
    SharpBilinear,
    Smooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FillMode {
    #[default]
    Blur,
    Black,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PanMode {
    #[default]
    Off,
    Slow,
}

/// Smooth sine oscillation of `offset_y` between 0.0 and 1.0 when `PanMode::Slow` is active.
pub fn pan_offset_y(base_offset_y: f32, t: f64, period_secs: f64, mode: PanMode) -> f32 {
    match mode {
        PanMode::Off => base_offset_y.clamp(0.0, 1.0),
        PanMode::Slow => {
            let phase = std::f64::consts::TAU * t / period_secs.max(1.0);
            (0.5 + 0.5 * phase.sin()) as f32
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FramingRect {
    pub scale: f32,
    pub dst_x: f32,
    pub dst_y: f32,
    pub dst_w: f32,
    pub dst_h: f32,
    pub crop_left: f32,
    pub crop_right: f32,
    pub crop_top: f32,
    pub crop_bottom: f32,
}

impl FramingRect {
    pub fn has_bars(&self, out_w: u32, out_h: u32) -> bool {
        self.dst_x > 0.5
            || self.dst_y > 0.5
            || (self.dst_x + self.dst_w) < (out_w as f32 - 0.5)
            || (self.dst_y + self.dst_h) < (out_h as f32 - 0.5)
    }

    pub fn has_vertical_overflow(&self, out_h: u32) -> bool {
        self.dst_h > out_h as f32 + 0.5
    }
}

/// Compute destination rectangle and scene crop (in scene pixels) for a given output size.
pub fn compute_framing(
    scene_w: u32,
    scene_h: u32,
    out_w: u32,
    out_h: u32,
    mode: ScaleMode,
    offset_x: f32,
    offset_y: f32,
) -> FramingRect {
    let sw = scene_w.max(1) as f32;
    let sh = scene_h.max(1) as f32;
    let ow = out_w.max(1) as f32;
    let oh = out_h.max(1) as f32;
    let ox = offset_x.clamp(0.0, 1.0);
    let oy = offset_y.clamp(0.0, 1.0);

    let sx = ow / sw;
    let sy = oh / sh;

    let (scale, dst_x, dst_y, dst_w, dst_h) = match mode {
        ScaleMode::Cover => {
            let raw = sx.max(sy);
            let k = raw.round();
            // Prefer exact integer scale when cover hits an integer factor (e.g. 1920x1200 -> 3x).
            let scale = if k >= 1.0 && (raw - k).abs() < 1e-4 && k * sw >= ow - 0.5 && k * sh >= oh - 0.5 {
                k
            } else {
                raw
            };
            let dw = sw * scale;
            let dh = sh * scale;
            let overflow_x = (dw - ow).max(0.0);
            let overflow_y = (dh - oh).max(0.0);
            (scale, -overflow_x * ox, -overflow_y * oy, dw, dh)
        }
        ScaleMode::Fit => {
            let scale = sx.min(sy);
            let dw = sw * scale;
            let dh = sh * scale;
            (scale, (ow - dw) * 0.5, (oh - dh) * 0.5, dw, dh)
        }
        ScaleMode::Integer => {
            let scale = sx.min(sy).floor().max(1.0);
            let dw = sw * scale;
            let dh = sh * scale;
            (scale, (ow - dw) * 0.5, (oh - dh) * 0.5, dw, dh)
        }
    };

    let crop_left = (-dst_x).max(0.0) / scale;
    let crop_top = (-dst_y).max(0.0) / scale;
    let crop_right = (dst_x + dst_w - ow).max(0.0) / scale;
    let crop_bottom = (dst_y + dst_h - oh).max(0.0) / scale;

    FramingRect {
        scale,
        dst_x,
        dst_y,
        dst_w,
        dst_h,
        crop_left,
        crop_right,
        crop_top,
        crop_bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[test]
    fn cover_1920x1200_offsets() {
        let r_mid = compute_framing(640, 480, 1920, 1200, ScaleMode::Cover, 0.5, 0.5);
        approx(r_mid.scale, 3.0);
        approx(r_mid.crop_left, 0.0);
        approx(r_mid.crop_right, 0.0);
        approx(r_mid.crop_top, 40.0);
        approx(r_mid.crop_bottom, 40.0);
        assert!(r_mid.has_vertical_overflow(1200));
        assert!(!r_mid.has_bars(1920, 1200));

        let r_top = compute_framing(640, 480, 1920, 1200, ScaleMode::Cover, 0.5, 0.0);
        approx(r_top.crop_top, 0.0);
        approx(r_top.crop_bottom, 80.0);

        let r_bot = compute_framing(640, 480, 1920, 1200, ScaleMode::Cover, 0.5, 1.0);
        approx(r_bot.crop_top, 80.0);
        approx(r_bot.crop_bottom, 0.0);
    }

    #[test]
    fn fit_and_integer_1920x1200() {
        let fit = compute_framing(640, 480, 1920, 1200, ScaleMode::Fit, 0.5, 0.5);
        approx(fit.scale, 2.5);
        approx(fit.dst_w, 1600.0);
        approx(fit.dst_h, 1200.0);
        approx(fit.dst_x, 160.0);
        approx(fit.dst_y, 0.0);
        assert!(fit.has_bars(1920, 1200));

        let int = compute_framing(640, 480, 1920, 1200, ScaleMode::Integer, 0.5, 0.5);
        approx(int.scale, 2.0);
        approx(int.dst_w, 1280.0);
        approx(int.dst_h, 960.0);
        approx(int.dst_x, 320.0);
        approx(int.dst_y, 120.0);
        assert!(int.has_bars(1920, 1200));
    }

    #[test]
    fn common_16_9_resolutions() {
        // 1920x1080
        let c1080 = compute_framing(640, 480, 1920, 1080, ScaleMode::Cover, 0.5, 0.5);
        approx(c1080.scale, 3.0);
        approx(c1080.crop_top + c1080.crop_bottom, 120.0);
        let f1080 = compute_framing(640, 480, 1920, 1080, ScaleMode::Fit, 0.5, 0.5);
        approx(f1080.scale, 2.25);
        let i1080 = compute_framing(640, 480, 1920, 1080, ScaleMode::Integer, 0.5, 0.5);
        approx(i1080.scale, 2.0);

        // 2560x1440
        let c1440 = compute_framing(640, 480, 2560, 1440, ScaleMode::Cover, 0.5, 0.5);
        approx(c1440.scale, 4.0);
        approx(c1440.crop_top + c1440.crop_bottom, 120.0);
        let f1440 = compute_framing(640, 480, 2560, 1440, ScaleMode::Fit, 0.5, 0.5);
        approx(f1440.scale, 3.0);
        let i1440 = compute_framing(640, 480, 2560, 1440, ScaleMode::Integer, 0.5, 0.5);
        approx(i1440.scale, 3.0);

        // 3840x2160
        let c2160 = compute_framing(640, 480, 3840, 2160, ScaleMode::Cover, 0.5, 0.5);
        approx(c2160.scale, 6.0);
        approx(c2160.crop_top + c2160.crop_bottom, 120.0);
        let f2160 = compute_framing(640, 480, 3840, 2160, ScaleMode::Fit, 0.5, 0.5);
        approx(f2160.scale, 4.5);
        let i2160 = compute_framing(640, 480, 3840, 2160, ScaleMode::Integer, 0.5, 0.5);
        approx(i2160.scale, 4.0);
    }

    #[test]
    fn pan_off_returns_base() {
        approx(pan_offset_y(0.25, 123.0, 600.0, PanMode::Off), 0.25);
    }

    #[test]
    fn pan_slow_bounds_and_period() {
        let p = 600.0;
        approx(pan_offset_y(0.2, 0.0, p, PanMode::Slow), 0.5);
        approx(pan_offset_y(0.2, p * 0.25, p, PanMode::Slow), 1.0);
        approx(pan_offset_y(0.2, p * 0.75, p, PanMode::Slow), 0.0);
        approx(pan_offset_y(0.2, p, p, PanMode::Slow), 0.5);
    }
}
