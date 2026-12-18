//! One simulated day of theme exports.
//! cargo run --offline -p lbm_services --example simday_export -- bundles/may [outdir]
use lbm_core::{
    crossfade::{WeatherState, DEFAULT_FADE_SECS},
    Scene, Weather, DEFAULT_BLEND_WINDOW,
};
use lbm_services::export::{export, HOOK_TIMEOUT};
use lbm_services::extract::dominant_colors;
use lbm_services::hysteresis::{time_bucket, Bucket, ExportGate};
use lbm_services::config::ExportCfg;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| "bundles/may".into());
    let out = args.next().unwrap_or_else(|| "target/simday_export".into());
    let scene = Scene::load(&dir).unwrap_or_else(|e| {
        eprintln!("cannot load {dir}: {e}");
        std::process::exit(1);
    });
    let cfg = ExportCfg::default();
    let mut gate = ExportGate::new(cfg.threshold, cfg.min_interval_minutes as f64 * 60.0);
    let weather_at = |s: i64| if s >= 12 * 3600 { Weather::Rain } else { Weather::Clear };
    let mut state = WeatherState::new(weather_at(0), scene.grades, DEFAULT_FADE_SECS);
    let (mut count, mut last_at) = (0, f64::MIN);
    let mut min_gap = f64::MAX;

    for secs in (0..86400i64).step_by(60) {
        let w = weather_at(secs);
        state.set_target(w, secs as f64);
        let grade = state.grade_at(secs as f64);
        // Stable frame: no cycle offset (t = 0), so cycling never triggers an export.
        let pal: Vec<[u8; 3]> = scene
            .palette_at(secs as f64, 0.0, DEFAULT_BLEND_WINDOW)
            .iter()
            .map(|&c| grade.apply(c))
            .collect();
        let dom = dominant_colors(&pal, &scene.hist, 8);
        let labs: Vec<_> = dom.iter().map(|d| d.lab).collect();
        let bucket = Bucket { time: time_bucket(secs as f64), weather: w };
        if let Some(reason) = gate.check(&labs, bucket, secs as f64) {
            let rgb: Vec<u8> = scene.indices.iter().flat_map(|&i| pal[i as usize]).collect();
            export(std::path::Path::new(&out), scene.width, scene.height, &rgb, &dom, bucket, None, HOOK_TIMEOUT)
                .expect("export failed");
            count += 1;
            if last_at > f64::MIN {
                min_gap = min_gap.min(secs as f64 - last_at);
            }
            last_at = secs as f64;
            println!(
                "{:02}:{:02}  {:?}  {:?}/{:?}",
                secs / 3600,
                secs % 3600 / 60,
                reason,
                bucket.time,
                bucket.weather
            );
        }
    }
    println!("exports: {count}, min gap: {} min, files in {out}", if count > 1 { min_gap / 60.0 } else { 0.0 });
}
