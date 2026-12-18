//! cargo run -p lbm_core --example simday -- bundles/may
use lbm_core::{sim::simulate_day, Scene, Weather, DEFAULT_BLEND_WINDOW};

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "bundles/may".into());
    let scene = Scene::load(&dir).unwrap_or_else(|e| {
        eprintln!("cannot load {dir}: {e}");
        std::process::exit(1);
    });
    // Scripted weather: clear until 12:00, then rain.
    let mut script = |s: i64| if s >= 12 * 3600 { Weather::Rain } else { Weather::Clear };
    let rows = simulate_day(&scene, 900, DEFAULT_BLEND_WINDOW, &mut script);
    println!("{:>5}  {:<10} {:<10} {:>5}  {:<6} {:>5} {:>5}", "time", "a", "b", "blend", "wx", "sat", "bri");
    for r in rows {
        println!(
            "{:02}:{:02}  {:<10} {:<10} {:>5.2}  {:<6} {:>5.2} {:>5.2}",
            r.secs / 3600,
            r.secs % 3600 / 60,
            r.a,
            r.b,
            r.blend,
            format!("{:?}", r.weather),
            r.grade.saturation,
            r.grade.brightness
        );
    }
}
