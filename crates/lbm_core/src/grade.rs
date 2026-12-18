//! Weather grade: saturation, brightness and tint applied on top of the time palette.

use crate::weather::Weather;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grade {
    pub saturation: f32,
    pub brightness: f32,
    pub tint: [f32; 3],
}

impl Grade {
    pub const IDENTITY: Grade = Grade { saturation: 1.0, brightness: 1.0, tint: [1.0; 3] };

    pub fn lerp(a: &Grade, b: &Grade, f: f32) -> Grade {
        let l = |x: f32, y: f32| x + (y - x) * f;
        Grade {
            saturation: l(a.saturation, b.saturation),
            brightness: l(a.brightness, b.brightness),
            tint: [l(a.tint[0], b.tint[0]), l(a.tint[1], b.tint[1]), l(a.tint[2], b.tint[2])],
        }
    }

    /// Same math the shader will run, for CPU use (theme extraction).
    pub fn apply(&self, rgb: [u8; 3]) -> [u8; 3] {
        let c = rgb.map(|v| v as f32);
        let luma = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let mut o = [0u8; 3];
        for i in 0..3 {
            let v = (luma + (c[i] - luma) * self.saturation) * self.tint[i] * self.brightness;
            o[i] = v.round().clamp(0.0, 255.0) as u8;
        }
        o
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradeSet {
    pub clear: Grade,
    pub cloudy: Grade,
    pub rain: Grade,
}

impl GradeSet {
    pub fn get(&self, w: Weather) -> Grade {
        match w {
            Weather::Clear => self.clear,
            Weather::Cloudy => self.cloudy,
            Weather::Rain => self.rain,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const G: Grade = Grade { saturation: 0.5, brightness: 0.8, tint: [0.9, 1.0, 1.1] };

    #[test]
    fn lerp_endpoints() {
        assert_eq!(Grade::lerp(&Grade::IDENTITY, &G, 0.0), Grade::IDENTITY);
        assert_eq!(Grade::lerp(&Grade::IDENTITY, &G, 1.0), G);
    }
    #[test]
    fn lerp_midpoint() {
        let m = Grade::lerp(&Grade::IDENTITY, &G, 0.5);
        assert!((m.saturation - 0.75).abs() < 1e-6);
        assert!((m.brightness - 0.9).abs() < 1e-6);
    }
    #[test]
    fn identity_apply() {
        for c in [[0, 0, 0], [255, 255, 255], [12, 200, 99]] {
            assert_eq!(Grade::IDENTITY.apply(c), c);
        }
    }
    #[test]
    fn zero_saturation_is_gray() {
        let g = Grade { saturation: 0.0, ..Grade::IDENTITY };
        let o = g.apply([200, 30, 90]);
        assert_eq!(o[0], o[1]);
        assert_eq!(o[1], o[2]);
    }
    #[test]
    fn brightness_scales() {
        let g = Grade { brightness: 0.5, ..Grade::IDENTITY };
        assert_eq!(g.apply([200, 100, 50]), [100, 50, 25]);
    }
    #[test]
    fn clamps() {
        let g = Grade { brightness: 3.0, ..Grade::IDENTITY };
        assert_eq!(g.apply([200, 200, 200]), [255, 255, 255]);
    }
}
