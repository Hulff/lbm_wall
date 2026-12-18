//! Compare Rust palettes to values dumped from the Python engine.
//! Needs bundles/may (python3 scene2bundle.py lbm_js/may.js) and
//! tests/golden.json (python3 tests/gen_golden.py); skips when absent.

use lbm_core::Scene;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Case {
    secs: f64,
    t: f64,
    palette: Vec<i64>,
}
#[derive(Deserialize)]
struct Golden {
    window: f64,
    cases: Vec<Case>,
}

#[test]
fn matches_python_engine() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let golden = root.join("tests/golden.json");
    let bundle = root.join("../../bundles/may");
    if !golden.exists() || !bundle.exists() {
        eprintln!("skipped: golden.json or bundles/may missing");
        return;
    }
    let g: Golden = serde_json::from_slice(&std::fs::read(golden).unwrap()).unwrap();
    let scene = Scene::load(bundle).unwrap();
    assert!(!g.cases.is_empty());
    for c in &g.cases {
        let pal = scene.palette_at(c.secs, c.t, g.window);
        for (i, rgb) in pal.iter().enumerate() {
            for k in 0..3 {
                let want = c.palette[i * 3 + k];
                let got = rgb[k] as i64;
                assert!(
                    (want - got).abs() <= 1,
                    "secs={} t={} idx={} ch={} want={} got={}",
                    c.secs, c.t, i, k, want, got
                );
            }
        }
    }
}

#[test]
fn bundle_loads() {
    let bundle = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bundles/may");
    if !bundle.exists() {
        eprintln!("skipped: bundles/may missing");
        return;
    }
    let s = Scene::load(bundle).unwrap();
    assert_eq!((s.width, s.height), (640, 480));
    assert_eq!(s.hist.iter().map(|&v| v as usize).sum::<usize>(), 640 * 480);
    assert!(s.palettes.iter().all(|p| p.colors.len() == 256));
}

#[test]
fn missing_bundle_is_error_not_panic() {
    assert!(Scene::load("/nonexistent/bundle").is_err());
}
