//! Headless simulated day: palette pair, blend and grade over time.

use crate::bundle::Scene;
use crate::crossfade::{WeatherState, DEFAULT_FADE_SECS};
use crate::grade::Grade;
use crate::time::{palette_pair, DAY};
use crate::weather::Weather;

#[derive(Debug, Clone)]
pub struct Row {
    pub secs: i64,
    pub a: String,
    pub b: String,
    pub blend: f64,
    pub weather: Weather,
    pub grade: Grade,
}

/// Step through one day. `weather_at(secs)` is the (scripted) weather source.
pub fn simulate_day(
    scene: &Scene,
    step_secs: i64,
    window: f64,
    weather_at: &mut dyn FnMut(i64) -> Weather,
) -> Vec<Row> {
    let mut state = WeatherState::new(weather_at(0), scene.grades, DEFAULT_FADE_SECS);
    let mut rows = Vec::new();
    let mut secs = 0;
    while secs < DAY {
        let w = weather_at(secs);
        state.set_target(w, secs as f64);
        let p = palette_pair(secs as f64, &scene.timeline, window);
        rows.push(Row {
            secs,
            a: scene.palettes[p.a].name.clone(),
            b: scene.palettes[p.b].name.clone(),
            blend: p.blend,
            weather: w,
            grade: state.grade_at(secs as f64),
        });
        secs += step_secs;
    }
    rows
}
