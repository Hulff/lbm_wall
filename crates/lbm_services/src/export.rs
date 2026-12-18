//! Write current.png, palette.json and run the optional hook.

use crate::extract::Dominant;
use crate::fsutil::atomic_write;
use crate::hysteresis::{Bucket, TimeBucket};
use lbm_core::weather::Weather;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const HOOK_TIMEOUT: Duration = Duration::from_secs(10);

pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub fn png_bytes(w: usize, h: usize, rgb: &[u8]) -> io::Result<Vec<u8>> {
    if rgb.len() != w * h * 3 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "rgb length mismatch"));
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(io::Error::other)?;
        wr.write_image_data(rgb).map_err(io::Error::other)?;
    }
    Ok(out)
}

pub fn palette_json(colors: &[Dominant], bucket: Bucket) -> String {
    let bg = colors.first().map(|c| hex(c.rgb));
    // Lightest color by OKLab L is the foreground.
    let fg = colors.iter().max_by(|a, b| a.lab[0].total_cmp(&b.lab[0])).map(|c| hex(c.rgb));
    let t = match bucket.time {
        TimeBucket::Night => "night",
        TimeBucket::Dawn => "dawn",
        TimeBucket::Day => "day",
        TimeBucket::Dusk => "dusk",
    };
    let w = match bucket.weather {
        Weather::Clear => "clear",
        Weather::Cloudy => "cloudy",
        Weather::Rain => "rain",
    };
    serde_json::json!({
        "colors": colors.iter().map(|c| hex(c.rgb)).collect::<Vec<_>>(),
        "bg": bg,
        "fg": fg,
        "weather": w,
        "time_bucket": t,
    })
    .to_string()
}

#[derive(Debug, PartialEq, Eq)]
pub enum HookOutcome {
    NoHook,
    Ok,
    Failed(i32),
    TimedOut,
    SpawnError,
}

/// Run `sh -c hook` with LBM_PNG and LBM_PALETTE set. Never blocks past `timeout`.
pub fn run_hook(hook: &str, png: &Path, palette: &Path, timeout: Duration) -> HookOutcome {
    let child = Command::new("sh")
        .arg("-c")
        .arg(hook)
        .env("LBM_PNG", png)
        .env("LBM_PALETTE", palette)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return HookOutcome::SpawnError };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                return if s.success() { HookOutcome::Ok } else { HookOutcome::Failed(s.code().unwrap_or(-1)) };
            }
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return HookOutcome::TimedOut;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return HookOutcome::SpawnError,
        }
    }
}

pub struct Exported {
    pub png: PathBuf,
    pub palette: PathBuf,
    pub hook: HookOutcome,
}

/// Write both files atomically, then run the hook (if any).
pub fn export(
    dir: &Path,
    w: usize,
    h: usize,
    rgb: &[u8],
    colors: &[Dominant],
    bucket: Bucket,
    hook: Option<&str>,
    hook_timeout: Duration,
) -> io::Result<Exported> {
    let png = dir.join("current.png");
    let palette = dir.join("palette.json");
    atomic_write(&png, &png_bytes(w, h, rgb)?)?;
    atomic_write(&palette, palette_json(colors, bucket).as_bytes())?;
    let hook = match hook {
        Some(cmd) if !cmd.trim().is_empty() => run_hook(cmd, &png, &palette, hook_timeout),
        _ => HookOutcome::NoHook,
    };
    Ok(Exported { png, palette, hook })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lbm_exp_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
    fn dom() -> Vec<Dominant> {
        use crate::oklab::srgb_to_oklab;
        [[200u8, 30, 30], [10, 10, 40]]
            .iter()
            .map(|&rgb| Dominant { rgb, lab: srgb_to_oklab(rgb), weight: 10 })
            .collect()
    }
    const B: Bucket = Bucket { time: TimeBucket::Dusk, weather: Weather::Rain };

    #[test]
    fn files_written_and_png_decodes() {
        let d = tmp("files");
        let rgb = vec![128u8; 640 * 480 * 3];
        let e = export(&d, 640, 480, &rgb, &dom(), B, None, HOOK_TIMEOUT).unwrap();
        assert_eq!(e.hook, HookOutcome::NoHook);
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&e.png).unwrap()));
        let r = dec.read_info().unwrap();
        assert_eq!((r.info().width, r.info().height), (640, 480));
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&e.palette).unwrap()).unwrap();
        assert_eq!(v["weather"], "rain");
        assert_eq!(v["time_bucket"], "dusk");
        assert_eq!(v["bg"], "#c81e1e");
        assert_eq!(v["fg"], "#c81e1e"); // lightest
        assert_eq!(v["colors"].as_array().unwrap().len(), 2);
        assert!(!d.join("current.png.tmp").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn bad_rgb_length_errors() {
        assert!(png_bytes(2, 2, &[0; 5]).is_err());
    }
    #[test]
    fn hook_gets_env() {
        let d = tmp("hook");
        let rgb = vec![0u8; 4 * 4 * 3];
        let out = d.join("seen.txt");
        let cmd = format!("echo \"$LBM_PNG|$LBM_PALETTE\" > {}", out.display());
        let e = export(&d, 4, 4, &rgb, &dom(), B, Some(&cmd), HOOK_TIMEOUT).unwrap();
        assert_eq!(e.hook, HookOutcome::Ok);
        let seen = std::fs::read_to_string(out).unwrap();
        assert!(seen.contains("current.png|") && seen.trim().ends_with("palette.json"));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn hook_failure_and_timeout_do_not_crash() {
        let d = tmp("hookfail");
        let rgb = vec![0u8; 4 * 4 * 3];
        let e = export(&d, 4, 4, &rgb, &dom(), B, Some("exit 3"), HOOK_TIMEOUT).unwrap();
        assert_eq!(e.hook, HookOutcome::Failed(3));
        let t = Instant::now();
        let e = export(&d, 4, 4, &rgb, &dom(), B, Some("sleep 30"), Duration::from_millis(200)).unwrap();
        assert_eq!(e.hook, HookOutcome::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(5));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn empty_hook_is_none() {
        let d = tmp("hookempty");
        let e = export(&d, 1, 1, &[0, 0, 0], &dom(), B, Some("  "), HOOK_TIMEOUT).unwrap();
        assert_eq!(e.hook, HookOutcome::NoHook);
        std::fs::remove_dir_all(d).unwrap();
    }
}
