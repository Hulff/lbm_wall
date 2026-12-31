//! lbm_wall: GPU-rendered Living Worlds live wallpaper for Wayland/Hyprland.

mod app;
mod control;
mod layer;
mod render;
mod window;
mod workers;

use app::App;
use control::{default_socket_path, send_command};
use lbm_core::{FillMode, FilterMode, PanMode, ScaleMode, Scene, Weather, DEFAULT_BLEND_WINDOW};
use lbm_services::config::Config;
use lbm_services::export::png_bytes;
use lbm_services::fsutil::atomic_write;
use lbm_services::service;
use std::path::PathBuf;
use std::time::Duration;
use workers::{ExportWorker, WeatherWorker};

const USAGE: &str = "\
lbm_wall [--window] [--stats] [--fps N] [--output NAME] [--scale-mode cover|fit|integer] [--offset-x F] [--offset-y F] [--filter nearest|sharp-bilinear|smooth] [--fill blur|black] [--pan off|slow] [--pan-period SECS] [--discrete] [--rain-overlay] [--on-change-hook CMD] [--config PATH] [--socket PATH] [--time HH:MM] [--weather clear|cloudy|rain] [--nearest] [--contain] [BUNDLE_DIR]
lbm_wall ctl [--socket PATH] <status|pause|resume|quit|set-scene PATH>
lbm_wall thumb BUNDLE_DIR OUT.png [--time HH:MM]
";

fn parse_time(s: &str) -> Result<f64, String> {
    let (h, m) = s.split_once(':').ok_or("expected HH:MM")?;
    let hh: u32 = h.parse().map_err(|_| "invalid hour")?;
    let mm: u32 = m.parse().map_err(|_| "invalid minute")?;
    if hh >= 24 || mm >= 60 {
        return Err("time out of range".into());
    }
    Ok((hh * 3600 + mm * 60) as f64)
}

fn parse_weather(s: &str) -> Result<Weather, String> {
    match s {
        "clear" => Ok(Weather::Clear),
        "cloudy" => Ok(Weather::Cloudy),
        "rain" => Ok(Weather::Rain),
        _ => Err(format!("unknown weather: {s}")),
    }
}

fn parse_scale_mode(s: &str) -> Result<ScaleMode, String> {
    match s {
        "cover" => Ok(ScaleMode::Cover),
        "fit" => Ok(ScaleMode::Fit),
        "integer" => Ok(ScaleMode::Integer),
        _ => Err(format!("unknown scale-mode: {s}")),
    }
}

fn parse_filter(s: &str) -> Result<FilterMode, String> {
    match s {
        "nearest" => Ok(FilterMode::Nearest),
        "sharp-bilinear" => Ok(FilterMode::SharpBilinear),
        "smooth" => Ok(FilterMode::Smooth),
        _ => Err(format!("unknown filter: {s}")),
    }
}

fn parse_fill(s: &str) -> Result<FillMode, String> {
    match s {
        "blur" => Ok(FillMode::Blur),
        "black" => Ok(FillMode::Black),
        _ => Err(format!("unknown fill: {s}")),
    }
}

fn parse_pan(s: &str) -> Result<PanMode, String> {
    match s {
        "off" => Ok(PanMode::Off),
        "slow" => Ok(PanMode::Slow),
        _ => Err(format!("unknown pan: {s}")),
    }
}

fn parse_offset(s: &str) -> Result<f32, String> {
    let v: f32 = s.parse().map_err(|_| format!("invalid offset: {s}"))?;
    if !v.is_finite() {
        return Err("offset must be finite".into());
    }
    Ok(v.clamp(0.0, 1.0))
}

fn run_ctl(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut socket = default_socket_path();
    let mut rest = Vec::new();
    while let Some(a) = args.next() {
        if a == "--socket" {
            socket = PathBuf::from(args.next().ok_or("--socket requires a path")?);
        } else {
            rest.push(a);
        }
    }
    if rest.is_empty() {
        return Err(
            "ctl requires a command (status, pause, resume, quit, set-scene PATH, set-time auto|HH:MM, set-weather auto|clear|cloudy|rain)"
                .into(),
        );
    }
    let reply = send_command(&socket, &rest.join(" "))?;
    println!("{reply}");
    if reply.starts_with("error:") {
        std::process::exit(1);
    }
    Ok(())
}

fn render_thumb(bundle: &std::path::Path, out: &std::path::Path, secs: f64) -> Result<(), String> {
    let scene = Scene::load(bundle).map_err(|e| format!("cannot load {}: {e}", bundle.display()))?;
    let pal = scene.palette_at(secs, 0.0, DEFAULT_BLEND_WINDOW);
    let rgb: Vec<u8> = scene.indices.iter().flat_map(|&i| pal[i as usize]).collect();
    let bytes = png_bytes(scene.width, scene.height, &rgb).map_err(|e| format!("png: {e}"))?;
    atomic_write(out, &bytes).map_err(|e| format!("write {}: {e}", out.display()))
}

fn run_thumb(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut bundle: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut secs = 43200.0; // noon default
    while let Some(a) = args.next() {
        if a == "--time" {
            secs = parse_time(&args.next().ok_or("--time requires HH:MM")?)?;
        } else if bundle.is_none() {
            bundle = Some(PathBuf::from(a));
        } else if out.is_none() {
            out = Some(PathBuf::from(a));
        } else {
            return Err(format!("unexpected argument: {a}"));
        }
    }
    let bundle = bundle.ok_or("thumb requires BUNDLE_DIR and OUT.png")?;
    let out = out.ok_or("thumb requires OUT.png")?;
    render_thumb(&bundle, &out, secs)
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    match args.peek().map(|s| s.as_str()) {
        Some("ctl") => {
            args.next();
            return run_ctl(args);
        }
        Some("thumb") => {
            args.next();
            return run_thumb(args);
        }
        _ => {}
    }

    let mut use_window = false;
    let mut show_stats = false;
    let mut max_fps: Option<u32> = None;
    let mut output_filter: Option<String> = None;
    let mut config_path = Config::default_path();
    let mut socket_path = default_socket_path();
    let mut time_override = None;
    let mut weather_override = None;
    let mut smooth_opt: Option<bool> = None;
    let mut contain_opt: Option<bool> = None;
    let mut scale_mode_opt: Option<ScaleMode> = None;
    let mut offset_x_opt: Option<f32> = None;
    let mut offset_y_opt: Option<f32> = None;
    let mut filter_opt: Option<FilterMode> = None;
    let mut fill_opt: Option<FillMode> = None;
    let mut pan_opt: Option<PanMode> = None;
    let mut pan_period_opt: Option<f64> = None;
    let mut rain_overlay_opt: Option<bool> = None;
    let mut smooth_cycle_opt: Option<bool> = None;
    let mut hook_opt: Option<String> = None;
    let mut scene_arg: Option<PathBuf> = None;

    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--window" => use_window = true,
            "--stats" => show_stats = true,
            "--fps" => {
                let v: u32 = args
                    .next()
                    .ok_or("--fps requires a number")?
                    .parse()
                    .map_err(|_| "invalid --fps number")?;
                max_fps = Some(v.max(1));
            }
            "--output" => {
                output_filter = Some(args.next().ok_or("--output requires a monitor name")?);
            }
            "--scale-mode" => {
                scale_mode_opt = Some(parse_scale_mode(&args.next().ok_or("--scale-mode requires a value")?)?);
            }
            "--offset-x" => {
                offset_x_opt = Some(parse_offset(&args.next().ok_or("--offset-x requires a float")?)?);
            }
            "--offset-y" => {
                offset_y_opt = Some(parse_offset(&args.next().ok_or("--offset-y requires a float")?)?);
            }
            "--filter" => {
                filter_opt = Some(parse_filter(&args.next().ok_or("--filter requires a value")?)?);
            }
            "--fill" => {
                fill_opt = Some(parse_fill(&args.next().ok_or("--fill requires a value")?)?);
            }
            "--pan" => {
                pan_opt = Some(parse_pan(&args.next().ok_or("--pan requires off|slow")?)?);
            }
            "--pan-period" => {
                let v: f64 = args
                    .next()
                    .ok_or("--pan-period requires seconds")?
                    .parse()
                    .map_err(|_| "invalid --pan-period")?;
                pan_period_opt = Some(v.max(10.0));
            }
            "--rain-overlay" => rain_overlay_opt = Some(true),
            "--discrete" => smooth_cycle_opt = Some(false),
            "--on-change-hook" => {
                hook_opt = Some(args.next().ok_or("--on-change-hook requires CMD")?);
            }
            "--nearest" => {
                smooth_opt = Some(false);
                filter_opt = Some(FilterMode::Nearest);
            }
            "--contain" => {
                contain_opt = Some(true);
                scale_mode_opt = Some(ScaleMode::Fit);
            }
            "--config" => {
                config_path = PathBuf::from(args.next().ok_or("--config requires a path")?);
            }
            "--socket" => {
                socket_path = PathBuf::from(args.next().ok_or("--socket requires a path")?);
            }
            "--time" => {
                time_override = Some(parse_time(&args.next().ok_or("--time requires HH:MM")?)?);
            }
            "--weather" => {
                weather_override = Some(parse_weather(
                    &args.next().ok_or("--weather requires clear|cloudy|rain")?,
                )?);
            }
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}\n{USAGE}")),
            s => {
                if scene_arg.is_some() {
                    return Err(format!("unexpected argument: {s}\n{USAGE}"));
                }
                scene_arg = Some(PathBuf::from(s));
            }
        }
    }

    let mut cfg = Config::load(&config_path)?;
    if let Some(h) = hook_opt {
        cfg.export.on_change_hook = Some(h);
    }
    let scale_mode = scale_mode_opt
        .or_else(|| contain_opt.map(|c| if c { ScaleMode::Fit } else { ScaleMode::Cover }))
        .unwrap_or(cfg.render.scale_mode);
    let offset_x = offset_x_opt.unwrap_or(cfg.render.offset_x);
    let offset_y = offset_y_opt.unwrap_or(cfg.render.offset_y);
    let filter = filter_opt
        .or_else(|| smooth_opt.map(|s| if s { FilterMode::Smooth } else { FilterMode::Nearest }))
        .unwrap_or(cfg.render.filter);
    let fill = fill_opt.unwrap_or(cfg.render.fill);
    let pan = pan_opt.unwrap_or(cfg.render.pan);
    let pan_period_secs = pan_period_opt.unwrap_or(cfg.render.pan_period_secs);
    let rain_overlay = rain_overlay_opt.unwrap_or(cfg.render.rain_overlay);
    let smooth_cycle = smooth_cycle_opt.unwrap_or(cfg.render.smooth_cycle);
    let scene_path = scene_arg
        .or_else(|| cfg.scene.as_deref().map(lbm_services::config::expand))
        .ok_or("no scene bundle given (pass BUNDLE_DIR or set scene in config.toml)")?;
    let scene = Scene::load(&scene_path).map_err(|e| format!("cannot load {}: {e}", scene_path.display()))?;

    let weather_worker = if weather_override.is_none() && cfg.weather.source != "off" {
        let src = service::build(&cfg);
        let poll = Duration::from_secs(cfg.weather.poll_minutes * 60);
        Some(WeatherWorker::spawn(src, Weather::Clear, poll))
    } else {
        None
    };

    let export_worker = if !use_window {
        Some(ExportWorker::spawn(cfg.export.clone()))
    } else {
        None
    };

    let initial_weather = weather_worker.as_ref().map(|w| w.latest()).unwrap_or(Weather::Clear);
    let app = App::new(
        scene,
        scene_path,
        initial_weather,
        time_override,
        weather_override,
        scale_mode,
        offset_x,
        offset_y,
        filter,
        fill,
        pan,
        pan_period_secs,
        rain_overlay,
        smooth_cycle,
        max_fps,
        cfg.render.fps,
        cfg.power,
    );

    if use_window {
        window::run(app, socket_path, weather_worker, export_worker, show_stats)
    } else {
        layer::run(app, socket_path, weather_worker, export_worker, output_filter)
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("lbm_wall: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_time_and_weather() {
        assert_eq!(parse_time("00:00"), Ok(0.0));
        assert_eq!(parse_time("12:30"), Ok(45000.0));
        assert!(parse_time("24:00").is_err());
        assert!(parse_time("12").is_err());
        assert_eq!(parse_weather("rain"), Ok(Weather::Rain));
        assert!(parse_weather("hail").is_err());
    }

    #[test]
    fn renders_thumb_png() {
        let bundle = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bundles/may");
        if !bundle.exists() {
            return;
        }
        let out = std::env::temp_dir().join(format!("lbm_thumb_test_{}.png", std::process::id()));
        let _ = std::fs::remove_file(&out);
        render_thumb(&bundle, &out, 43200.0).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        std::fs::remove_file(out).unwrap();
    }
}
