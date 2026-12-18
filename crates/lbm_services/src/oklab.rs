//! sRGB <-> OKLab (Björn Ottosson's matrices).

pub type Lab = [f32; 3];

fn to_lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_lin(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

pub fn srgb_to_oklab(rgb: [u8; 3]) -> Lab {
    let (r, g, b) = (to_lin(rgb[0]), to_lin(rgb[1]), to_lin(rgb[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

pub fn oklab_to_srgb(lab: Lab) -> [u8; 3] {
    let l = (lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2]).powi(3);
    let m = (lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2]).powi(3);
    let s = (lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2]).powi(3);
    [
        from_lin(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
        from_lin(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
        from_lin(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
    ]
}

pub fn distance(a: &Lab, b: &Lab) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_within_one() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let o = oklab_to_srgb(srgb_to_oklab([r as u8, g as u8, b as u8]));
                    for (x, y) in o.iter().zip([r, g, b]) {
                        assert!((*x as i32 - y).abs() <= 1, "{r},{g},{b} -> {o:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn white_and_black() {
        let w = srgb_to_oklab([255, 255, 255]);
        assert!((w[0] - 1.0).abs() < 1e-3 && w[1].abs() < 1e-3 && w[2].abs() < 1e-3);
        assert!(srgb_to_oklab([0, 0, 0])[0].abs() < 1e-6);
    }
    #[test]
    fn distance_basic() {
        let a = srgb_to_oklab([10, 20, 30]);
        assert_eq!(distance(&a, &a), 0.0);
        assert!(distance(&a, &srgb_to_oklab([200, 20, 30])) > 0.1);
    }
}
