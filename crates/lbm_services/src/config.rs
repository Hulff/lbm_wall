//! Config from `~/.config/lbm_wall/config.toml`. A missing file gives defaults.

use lbm_core::framing::{FillMode, FilterMode, PanMode, ScaleMode};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    /// "auto" (Ukishima cache, then Open-Meteo), "ukishima", "openmeteo" or "off".
    pub source: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub poll_minutes: u64,
    pub max_cache_age_minutes: u64,
}

impl Default for WeatherCfg {
    fn default() -> Self {
        WeatherCfg { source: "auto".into(), lat: None, lon: None, poll_minutes: 20, max_cache_age_minutes: 60 }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct ExportCfg {
    pub dir: String,
    pub min_interval_minutes: u64,
    /// Mean OKLab distance between dominant-color sets that counts as a big change.
    pub threshold: f64,
    /// Shell command run after an export. Comes only from this file.
    pub on_change_hook: Option<String>,
}

impl Default for ExportCfg {
    fn default() -> Self {
        ExportCfg { dir: "~/.cache/lbm_wall".into(), min_interval_minutes: 15, threshold: 0.055, on_change_hook: None }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct RenderCfg {
    pub smooth_cycle: bool,
    pub fps: u32,
    pub scale_mode: ScaleMode,
    pub offset_x: f32,
    pub offset_y: f32,
    pub filter: FilterMode,
    pub fill: FillMode,
    pub pan: PanMode,
    pub pan_period_secs: f64,
    pub rain_overlay: bool,
}

impl Default for RenderCfg {
    fn default() -> Self {
        RenderCfg {
            smooth_cycle: true,
            fps: 30,
            scale_mode: ScaleMode::Cover,
            offset_x: 0.5,
            offset_y: 0.5,
            filter: FilterMode::Nearest,
            fill: FillMode::Blur,
            pan: PanMode::Off,
            pan_period_secs: 600.0,
            rain_overlay: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BatteryPolicy {
    #[default]
    Throttle,
    Pause,
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct PowerCfg {
    pub on_battery: BatteryPolicy,
    pub battery_fps: u32,
    pub check_interval_secs: u64,
}

impl Default for PowerCfg {
    fn default() -> Self {
        PowerCfg {
            on_battery: BatteryPolicy::Throttle,
            battery_fps: 10,
            check_interval_secs: 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub scene: Option<String>,
    pub weather: WeatherCfg,
    pub export: ExportCfg,
    pub render: RenderCfg,
    pub power: PowerCfg,
}

impl Config {
    pub fn parse(s: &str) -> Result<Config, String> {
        let mut c: Config = toml::from_str(s).map_err(|e| e.to_string())?;
        if !["auto", "ukishima", "openmeteo", "off"].contains(&c.weather.source.as_str()) {
            return Err(format!("weather.source: unknown value {:?}", c.weather.source));
        }
        c.weather.poll_minutes = c.weather.poll_minutes.clamp(15, 30);
        c.render.fps = c.render.fps.max(1);
        c.render.offset_x = if c.render.offset_x.is_finite() { c.render.offset_x.clamp(0.0, 1.0) } else { 0.5 };
        c.render.offset_y = if c.render.offset_y.is_finite() { c.render.offset_y.clamp(0.0, 1.0) } else { 0.5 };
        c.render.pan_period_secs =
            if c.render.pan_period_secs.is_finite() { c.render.pan_period_secs.max(10.0) } else { 600.0 };
        c.power.battery_fps = c.power.battery_fps.clamp(1, 30);
        c.power.check_interval_secs = c.power.check_interval_secs.max(5);
        if !(c.export.threshold.is_finite() && c.export.threshold >= 0.0) {
            c.export.threshold = ExportCfg::default().threshold;
        }
        Ok(c)
    }

    /// Missing file gives defaults; unreadable or invalid file is an error.
    pub fn load(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => Config::parse(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn default_path() -> PathBuf {
        config_home().join("lbm_wall/config.toml")
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))
}

pub fn cache_home() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"))
}

/// Expand a leading `~/`.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = Config::parse("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.weather.source, "auto");
        assert_eq!(c.export.min_interval_minutes, 15);
        assert!(c.render.smooth_cycle);
        assert_eq!(c.render.fps, 30);
    }
    #[test]
    fn render_config() {
        let c = Config::parse(
            "[render]\nsmooth_cycle = false\nfps = 0\nscale_mode = \"fit\"\noffset_x = -2.0\noffset_y = 5.0\nfilter = \"sharp-bilinear\"\nfill = \"black\"\n",
        )
        .unwrap();
        assert!(!c.render.smooth_cycle);
        assert_eq!(c.render.fps, 1);
        assert_eq!(c.render.scale_mode, ScaleMode::Fit);
        assert_eq!(c.render.offset_x, 0.0);
        assert_eq!(c.render.offset_y, 1.0);
        assert_eq!(c.render.filter, FilterMode::SharpBilinear);
        assert_eq!(c.render.fill, FillMode::Black);
    }
    #[test]
    fn power_config() {
        let c = Config::parse("[power]\non_battery = \"pause\"\nbattery_fps = 99\ncheck_interval_secs = 1\n").unwrap();
        assert_eq!(c.power.on_battery, BatteryPolicy::Pause);
        assert_eq!(c.power.battery_fps, 30);
        assert_eq!(c.power.check_interval_secs, 5);
    }
    #[test]
    fn poll_minutes_clamped() {
        assert_eq!(Config::parse("[weather]\npoll_minutes = 1").unwrap().weather.poll_minutes, 15);
        assert_eq!(Config::parse("[weather]\npoll_minutes = 999").unwrap().weather.poll_minutes, 30);
        assert_eq!(Config::parse("[weather]\npoll_minutes = 20").unwrap().weather.poll_minutes, 20);
    }
    #[test]
    fn full_file() {
        let c = Config::parse(
            "scene = \"bundles/may\"\n[weather]\nsource = \"openmeteo\"\nlat = -23.5\nlon = -46.6\n[export]\non_change_hook = \"wallust run $LBM_PNG\"\n",
        )
        .unwrap();
        assert_eq!(c.scene.as_deref(), Some("bundles/may"));
        assert_eq!(c.weather.lat, Some(-23.5));
        assert_eq!(c.export.on_change_hook.as_deref(), Some("wallust run $LBM_PNG"));
    }
    #[test]
    fn bad_source_is_error() {
        assert!(Config::parse("[weather]\nsource = \"nope\"").is_err());
    }
    #[test]
    fn bad_toml_is_error() {
        assert!(Config::parse("[weather\n").is_err());
    }
    #[test]
    fn negative_threshold_reset() {
        let c = Config::parse("[export]\nthreshold = -1.0").unwrap();
        assert_eq!(c.export.threshold, ExportCfg::default().threshold);
    }
    #[test]
    fn missing_file_is_defaults() {
        assert_eq!(Config::load(Path::new("/nonexistent/x.toml")).unwrap(), Config::default());
    }
    #[test]
    fn expand_tilde() {
        assert!(expand("~/x").ends_with("x"));
        assert_eq!(expand("/a/b"), PathBuf::from("/a/b"));
    }
}
