//! Shared application state for both window and layer-shell backends.

use crate::control::Cmd;
use lbm_core::{
    compute_framing, pan_offset_y,
    crossfade::DEFAULT_FADE_SECS,
    schedule::next_change,
    time::palette_pair,
    Colors, FillMode, FilterMode, FramingRect, Grade, PanMode, ScaleMode, Scene, Weather,
    WeatherState, DAY, DEFAULT_BLEND_WINDOW,
};
use lbm_services::config::{BatteryPolicy, PowerCfg};
use lbm_services::power::is_on_battery;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Stats {
    pub started: Instant,
    pub frames_drawn: u64,
    pub frames_skipped: u64,
    pub wakeups: u64,
    recent: VecDeque<(Instant, Duration)>,
}

impl Stats {
    pub fn new(now: Instant) -> Self {
        Stats {
            started: now,
            frames_drawn: 0,
            frames_skipped: 0,
            wakeups: 0,
            recent: VecDeque::with_capacity(128),
        }
    }

    pub fn record_draw(&mut self, now: Instant, frame_dur: Duration) {
        self.frames_drawn += 1;
        self.recent.push_back((now, frame_dur));
        let cutoff = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
        while self.recent.front().is_some_and(|(t, _)| *t < cutoff) {
            self.recent.pop_front();
        }
    }

    pub fn fps_and_ms(&self) -> (f64, f64) {
        if self.recent.is_empty() {
            return (0.0, 0.0);
        }
        let fps = if self.recent.len() >= 2 {
            let span = self
                .recent
                .back()
                .unwrap()
                .0
                .duration_since(self.recent.front().unwrap().0)
                .as_secs_f64();
            if span > 0.001 {
                (self.recent.len() - 1) as f64 / span
            } else {
                self.recent.len() as f64
            }
        } else {
            1.0
        };
        let avg_ms = self.recent.iter().map(|(_, d)| d.as_secs_f64() * 1000.0).sum::<f64>()
            / self.recent.len() as f64;
        (fps, avg_ms)
    }

    pub fn summary(&self, now: Instant) -> String {
        let elapsed = now.duration_since(self.started).as_secs_f64().max(0.001);
        let wps = self.wakeups as f64 / elapsed;
        format!(
            "stats: drawn={} skipped={} wakeups_per_sec={wps:.2} elapsed={elapsed:.2}s",
            self.frames_drawn, self.frames_skipped
        )
    }
}

pub struct App {
    pub scene: Scene,
    pub scene_path: PathBuf,
    pub paused: bool,
    pub visible: bool,
    pub frames: u64,
    pub started: Instant,
    pub anim_t: f64,
    pub last_tick: Instant,
    pub weather_state: WeatherState,
    pub blend_window: f64,
    pub time_override: Option<f64>,
    pub weather_override: Option<Weather>,
    last_auto_weather: Weather,
    pub scale_mode: ScaleMode,
    pub offset_x: f32,
    pub offset_y: f32,
    pub filter: FilterMode,
    pub fill: FillMode,
    pub pan: PanMode,
    pub pan_period_secs: f64,
    pub rain_overlay: bool,
    pub smooth_cycle: bool,
    pub max_fps: Option<u32>,
    pub smooth_fps: u32,
    pub power: PowerCfg,
    pub on_battery: bool,
    last_power_check: Instant,
    pub time_warp: f64,
    pub cycle_speed: f64,
    last_frame: Option<(Colors, Grade, ScaleMode, u32, u32, FilterMode, FillMode)>,
    tz_offset_secs: i64,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scene: Scene,
        scene_path: PathBuf,
        initial_weather: Weather,
        time_override: Option<f64>,
        weather_override: Option<Weather>,
        scale_mode: ScaleMode,
        offset_x: f32,
        offset_y: f32,
        filter: FilterMode,
        fill: FillMode,
        pan: PanMode,
        pan_period_secs: f64,
        rain_overlay: bool,
        smooth_cycle: bool,
        max_fps: Option<u32>,
        smooth_fps: u32,
        power: PowerCfg,
    ) -> Self {
        let now = Instant::now();
        let w = weather_override.unwrap_or(initial_weather);
        let weather_state = WeatherState::new(w, scene.grades, DEFAULT_FADE_SECS);
        let time_warp = if time_override.is_some() { 0.0 } else { 1.0 };
        let on_battery = power.on_battery != BatteryPolicy::Ignore && is_on_battery();
        App {
            scene,
            scene_path,
            paused: false,
            visible: true,
            frames: 0,
            started: now,
            anim_t: 0.0,
            last_tick: now,
            weather_state,
            blend_window: DEFAULT_BLEND_WINDOW,
            time_override,
            weather_override,
            last_auto_weather: initial_weather,
            scale_mode,
            offset_x: offset_x.clamp(0.0, 1.0),
            offset_y: offset_y.clamp(0.0, 1.0),
            filter,
            fill,
            pan,
            pan_period_secs: pan_period_secs.max(10.0),
            rain_overlay,
            smooth_cycle,
            max_fps,
            smooth_fps: smooth_fps.max(1),
            power,
            on_battery,
            last_power_check: now,
            time_warp,
            cycle_speed: 1.0,
            last_frame: None,
            tz_offset_secs: local_tz_offset_secs(),
        }
    }

    /// Seconds since local midnight (or the overridden time).
    pub fn secs_of_day(&self) -> f64 {
        if let Some(t) = self.time_override {
            return t.rem_euclid(DAY as f64);
        }
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        (unix + self.tz_offset_secs as f64).rem_euclid(DAY as f64)
    }

    /// Advance animation clock (only when unpaused) and update weather target.
    pub fn tick(&mut self, now: Instant, latest_weather: Option<Weather>) {
        if self.power.on_battery != BatteryPolicy::Ignore
            && now.duration_since(self.last_power_check)
                >= Duration::from_secs(self.power.check_interval_secs)
        {
            self.last_power_check = now;
            self.on_battery = is_on_battery();
        }
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        if !self.is_effectively_paused() {
            self.anim_t += dt * self.cycle_speed;
            if let Some(ref mut t) = self.time_override {
                if self.time_warp != 0.0 {
                    *t = (*t + dt * self.time_warp).rem_euclid(DAY as f64);
                }
            }
        }
        if let Some(w) = latest_weather {
            self.last_auto_weather = w;
        }
        let target = self.weather_override.or(latest_weather);
        if let Some(w) = target {
            self.weather_state.set_target(w, self.anim_t);
        }
    }

    pub fn is_effectively_paused(&self) -> bool {
        self.paused || (self.on_battery && self.power.on_battery == BatteryPolicy::Pause)
    }

    pub fn step_time(&mut self, delta_secs: f64) {
        let base = self.time_override.unwrap_or_else(|| self.secs_of_day());
        self.time_override = Some((base + delta_secs).rem_euclid(DAY as f64));
        if self.time_warp == 1.0 {
            self.time_warp = 0.0;
        }
    }

    pub fn warp_up(&mut self) {
        if self.time_override.is_none() {
            self.time_override = Some(self.secs_of_day());
        }
        self.time_warp = if self.time_warp <= 1.0 { 60.0 } else { (self.time_warp * 2.0).min(14400.0) };
    }

    pub fn warp_down(&mut self) {
        if self.time_override.is_none() {
            self.time_override = Some(self.secs_of_day());
        }
        self.time_warp = if self.time_warp > 1.0 { self.time_warp / 2.0 } else { 0.0 };
    }

    pub fn speed_up(&mut self) {
        self.cycle_speed = (self.cycle_speed * 2.0).min(8.0);
    }

    pub fn speed_down(&mut self) {
        self.cycle_speed = (self.cycle_speed / 2.0).max(0.125);
    }

    pub fn current_palette_and_grade(&self) -> (Colors, Grade) {
        let pal = self.scene.palette_at_mode(
            self.secs_of_day(),
            self.anim_t,
            self.blend_window,
            self.smooth_cycle,
        );
        let grade = self.weather_state.grade_at(self.anim_t);
        (pal, grade)
    }

    pub fn rain_strength(&self) -> f32 {
        if self.rain_overlay || self.weather_override == Some(Weather::Rain) {
            self.weather_state.rain_factor(self.anim_t)
        } else {
            0.0
        }
    }

    /// Target FPS when animating: explicit `--fps` always wins, else `smooth_fps` in smooth mode or slow pan/rain,
    /// capped to `battery_fps` when on battery with `BatteryPolicy::Throttle`.
    pub fn anim_fps_cap(&self) -> Option<u32> {
        if let Some(fps) = self.max_fps {
            return Some(fps);
        }
        let rain = self.rain_strength() > 0.001;
        let base = (self.smooth_cycle
            || rain
            || (self.pan == PanMode::Slow && self.scale_mode == ScaleMode::Cover))
            .then_some(self.smooth_fps);
        if self.on_battery && self.power.on_battery == BatteryPolicy::Throttle {
            Some(base.map_or(self.power.battery_fps, |f| f.min(self.power.battery_fps)))
        } else {
            base
        }
    }

    /// Time until the next palette or grade change. `None` while paused.
    pub fn next_wait(&self) -> Option<Duration> {
        if self.is_effectively_paused() {
            return None;
        }
        let fading = self.weather_state.is_fading(self.anim_t);
        let secs = next_change(&self.scene, self.secs_of_day(), self.anim_t, self.blend_window, fading);
        Some(Duration::from_secs_f64((secs / self.cycle_speed.max(0.125)).max(0.001)))
    }

    /// True when palette, grade, or slow pan is actively changing.
    pub fn is_animating(&self) -> bool {
        if self.is_effectively_paused() {
            return false;
        }
        if self.time_warp > 1.0
            || self.rain_strength() > 0.001
            || (self.pan == PanMode::Slow && self.scale_mode == ScaleMode::Cover)
            || self.weather_state.is_fading(self.anim_t)
        {
            return true;
        }
        let pair = palette_pair(self.secs_of_day(), &self.scene.timeline, self.blend_window);
        if pair.blend > 0.0 {
            return true;
        }
        let pal = &self.scene.palettes[pair.a];
        pal.cycles.iter().any(|c| c.rate > 0 && c.high > c.low && c.low >= 0)
    }

    pub fn effective_offset_y(&self, out_w: u32, out_h: u32) -> f32 {
        if self.pan == PanMode::Slow && self.scale_mode == ScaleMode::Cover {
            let base = compute_framing(
                self.scene.width as u32,
                self.scene.height as u32,
                out_w,
                out_h,
                self.scale_mode,
                self.offset_x,
                self.offset_y,
            );
            if base.has_vertical_overflow(out_h) {
                return pan_offset_y(self.offset_y, self.anim_t, self.pan_period_secs, self.pan);
            }
        }
        self.offset_y
    }

    pub fn framing(&self, out_w: u32, out_h: u32) -> FramingRect {
        let oy = self.effective_offset_y(out_w, out_h);
        compute_framing(
            self.scene.width as u32,
            self.scene.height as u32,
            out_w,
            out_h,
            self.scale_mode,
            self.offset_x,
            oy,
        )
    }

    pub fn step_offset_y(&mut self, delta: f32) {
        self.offset_y = (self.offset_y + delta).clamp(0.0, 1.0);
        self.invalidate_frame();
    }

    pub fn step_offset_x(&mut self, delta: f32) {
        self.offset_x = (self.offset_x + delta).clamp(0.0, 1.0);
        self.invalidate_frame();
    }

    /// Returns true if this frame differs from the last presented one (and records it).
    pub fn frame_if_changed(&mut self, pal: &Colors, grade: &Grade, eff_oy: f32) -> bool {
        if self.rain_strength() > 0.001 {
            self.last_frame = None;
            return true;
        }
        let ox = (self.offset_x * 10000.0).round() as u32;
        let oy = (eff_oy * 10000.0).round() as u32;
        if let Some((ref lp, ref lg, sm, lox, loy, lf, lfill)) = self.last_frame {
            if *lp == *pal
                && *lg == *grade
                && sm == self.scale_mode
                && lox == ox
                && loy == oy
                && lf == self.filter
                && lfill == self.fill
            {
                return false;
            }
        }
        self.last_frame = Some((*pal, *grade, self.scale_mode, ox, oy, self.filter, self.fill));
        true
    }

    pub fn invalidate_frame(&mut self) {
        self.last_frame = None;
    }

    pub fn set_scene(&mut self, path: PathBuf) -> Result<(), String> {
        let scene = Scene::load(&path).map_err(|e| format!("{e}"))?;
        let target = self.weather_state.target();
        self.weather_state = WeatherState::new(target, scene.grades, DEFAULT_FADE_SECS);
        self.scene = scene;
        self.scene_path = path;
        self.last_frame = None;
        Ok(())
    }

    pub fn weather_name(&self) -> &'static str {
        match self.weather_state.target() {
            Weather::Clear => "clear",
            Weather::Cloudy => "cloudy",
            Weather::Rain => "rain",
        }
    }

    pub fn status_json(&self) -> String {
        let weather_mode = match self.weather_override {
            None => "auto",
            Some(Weather::Clear) => "clear",
            Some(Weather::Cloudy) => "cloudy",
            Some(Weather::Rain) => "rain",
        };
        serde_json::json!({
            "scene": self.scene_path.to_string_lossy(),
            "paused": self.paused,
            "weather": self.weather_name(),
            "weather_mode": weather_mode,
            "time_mode": if self.time_override.is_some() { "manual" } else { "live" },
            "time_secs": self.secs_of_day().round() as u32,
            "frames": self.frames,
            "visible": self.visible,
            "uptime": self.started.elapsed().as_secs(),
        })
        .to_string()
    }

    /// Handle a control command. Returns `(reply_line, should_quit, scene_changed, need_redraw)`.
    pub fn handle_command(&mut self, cmd: Cmd) -> (String, bool, bool, bool) {
        match cmd {
            Cmd::SetScene(p) => match self.set_scene(p) {
                Ok(()) => ("ok".into(), false, true, true),
                Err(e) => (format!("error: {e}"), false, false, false),
            },
            Cmd::SetTime(t) => {
                self.time_override = t;
                self.time_warp = if t.is_some() { 0.0 } else { 1.0 };
                self.last_tick = Instant::now();
                ("ok".into(), false, false, true)
            }
            Cmd::SetWeather(w) => {
                self.weather_override = w;
                let target = w.unwrap_or(self.last_auto_weather);
                self.weather_state.set_target_with_duration(target, self.anim_t, 0.8);
                ("ok".into(), false, false, true)
            }
            Cmd::Pause => {
                self.paused = true;
                ("ok".into(), false, false, false)
            }
            Cmd::Resume => {
                self.paused = false;
                self.last_tick = Instant::now();
                ("ok".into(), false, false, true)
            }
            Cmd::Status => (self.status_json(), false, false, false),
            Cmd::Quit => ("ok".into(), true, false, false),
        }
    }
}

/// Read local UTC offset once at startup using `date +%z` (zero extra deps).
fn local_tz_offset_secs() -> i64 {
    let out = std::process::Command::new("date").arg("+%z").output().ok();
    let Some(out) = out else { return 0 };
    let s = String::from_utf8_lossy(&out.stdout);
    parse_tz_offset(s.trim()).unwrap_or(0)
}

fn parse_tz_offset(s: &str) -> Option<i64> {
    if s.len() != 5 {
        return None;
    }
    let sign = match s.as_bytes()[0] {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => return None,
    };
    let hh: i64 = s[1..3].parse().ok()?;
    let mm: i64 = s[3..5].parse().ok()?;
    Some(sign * (hh * 3600 + mm * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tz_offset() {
        assert_eq!(parse_tz_offset("-0300"), Some(-10800));
        assert_eq!(parse_tz_offset("+0530"), Some(19800));
        assert_eq!(parse_tz_offset("bad"), None);
    }

    fn dummy_scene(cycles: Vec<lbm_core::Cycle>) -> Scene {
        use lbm_core::{bundle::Palette, GradeSet};
        let pal = Palette { name: "base".into(), colors: [[1, 2, 3]; 256], cycles };
        let g = Grade::IDENTITY;
        Scene {
            name: "t".into(),
            width: 1,
            height: 1,
            indices: vec![0],
            palettes: vec![pal],
            timeline: vec![],
            grades: GradeSet { clear: g, cloudy: g, rain: g },
            hist: vec![1; 256],
        }
    }

    #[test]
    fn is_animating_respects_pause_and_cycles() {
        let app = App::new(
            dummy_scene(vec![]),
            PathBuf::from("."),
            Weather::Clear,
            Some(0.0),
            None,
            ScaleMode::Cover,
            0.5,
            0.5,
            FilterMode::Nearest,
            FillMode::Blur,
            PanMode::Off,
            600.0,
            false,
            true,
            None,
            30,
            PowerCfg::default(),
        );
        assert!(!app.is_animating());

        let mut app_cyc = App::new(
            dummy_scene(vec![lbm_core::Cycle { rate: 280, flags: 0, low: 0, high: 3 }]),
            PathBuf::from("."),
            Weather::Clear,
            Some(0.0),
            None,
            ScaleMode::Cover,
            0.5,
            0.5,
            FilterMode::Nearest,
            FillMode::Blur,
            PanMode::Off,
            600.0,
            false,
            true,
            None,
            30,
            PowerCfg::default(),
        );
        assert!(app_cyc.is_animating());
        app_cyc.paused = true;
        assert!(!app_cyc.is_animating());
        app_cyc.paused = false;
        app_cyc.on_battery = true;
        assert_eq!(app_cyc.anim_fps_cap(), Some(10));
        app_cyc.max_fps = Some(60);
        assert_eq!(app_cyc.anim_fps_cap(), Some(60));
        app_cyc.max_fps = None;
        app_cyc.power.on_battery = BatteryPolicy::Pause;
        assert!(!app_cyc.is_animating());
    }

    #[test]
    fn duplicate_frame_skipped() {
        let mut app = App::new(
            dummy_scene(vec![]),
            PathBuf::from("."),
            Weather::Clear,
            Some(0.0),
            None,
            ScaleMode::Cover,
            0.5,
            0.5,
            FilterMode::Nearest,
            FillMode::Blur,
            PanMode::Off,
            600.0,
            false,
            true,
            None,
            30,
            PowerCfg::default(),
        );
        let pal = [[10u8, 20, 30]; 256];
        assert!(app.frame_if_changed(&pal, &Grade::IDENTITY, 0.5));
        assert!(!app.frame_if_changed(&pal, &Grade::IDENTITY, 0.5));
        app.filter = FilterMode::Smooth;
        assert!(app.frame_if_changed(&pal, &Grade::IDENTITY, 0.5));
    }
}
