//! lbm_wall: GPU-rendered Living Worlds live wallpaper for Wayland/Hyprland.

mod app;
mod control;
mod layer;
mod render;
mod window;
mod workers;

use app::App;
use control::{default_socket_path, send_command};
use lbm_core::{Scene, Weather};
use lbm_services::config::Config;
use lbm_services::service;
use std::path::PathBuf;
use std::time::Duration;
use workers::{ExportWorker, WeatherWorker};

const USAGE: &str = "\
lbm_wall [--window] [--stats] [--fps N] [--config PATH] [--socket PATH] [--time HH:MM] [--weather clear|cloudy|rain] [--nearest] [--contain] [BUNDLE_DIR]
lbm_wall ctl [--socket PATH] <status|pause|resume|quit|set-scene PATH>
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
        return Err("ctl requires a command (status, pause, resume, quit, set-scene PATH)".into());
    }
    let reply = send_command(&socket, &rest.join(" "))?;
    println!("{reply}");
    if reply.starts_with("error:") {
        std::process::exit(1);
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().map(|s| s.as_str()) == Some("ctl") {
        args.next();
        return run_ctl(args);
    }

    let mut use_window = false;
    let mut show_stats = false;
    let mut max_fps: Option<u32> = None;
    let mut config_path = Config::default_path();
    let mut socket_path = default_socket_path();
    let mut time_override = None;
    let mut weather_override = None;
    let mut smooth = true;
    let mut contain = false;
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
            "--nearest" => smooth = false,
            "--contain" => contain = true,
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

    let cfg = Config::load(&config_path)?;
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
        smooth,
        cfg.render.smooth_cycle,
        contain,
        max_fps,
        cfg.render.fps,
    );

    if use_window {
        window::run(app, socket_path, weather_worker, export_worker, show_stats)
    } else {
        layer::run(app, socket_path, weather_worker, export_worker)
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
}
