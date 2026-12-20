//! Load a bundle directory written by `scene2bundle.py`.

use crate::grade::{Grade, GradeSet};
use serde::Deserialize;
use std::{collections::HashMap, fmt, fs, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Cycle {
    pub rate: i64,
    pub flags: i64,
    pub low: i64,
    pub high: i64,
}

#[derive(Debug, Clone)]
pub struct Palette {
    pub name: String,
    pub colors: [[u8; 3]; 256],
    pub cycles: Vec<Cycle>,
}

#[derive(Debug, Clone)]
pub struct Scene {
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub indices: Vec<u8>,
    /// Index 0 is "base".
    pub palettes: Vec<Palette>,
    /// (seconds since midnight, palette index), sorted.
    pub timeline: Vec<(i64, usize)>,
    pub grades: GradeSet,
    pub hist: Vec<u32>,
}

#[derive(Debug)]
pub enum BundleError {
    Io(String),
    Format(String),
}

impl fmt::Display for BundleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BundleError::Io(s) => write!(f, "io: {s}"),
            BundleError::Format(s) => write!(f, "format: {s}"),
        }
    }
}
impl std::error::Error for BundleError {}

#[derive(Deserialize)]
struct PalMeta {
    cycles: Vec<Cycle>,
}

#[derive(Deserialize)]
struct GradeMeta {
    saturation: f32,
    brightness: f32,
    tint: [f32; 3],
}

#[derive(Deserialize)]
struct Meta {
    name: String,
    width: usize,
    height: usize,
    palette_order: Vec<String>,
    palettes: HashMap<String, PalMeta>,
    timeline: Vec<(i64, String)>,
    weather_grade: HashMap<String, GradeMeta>,
}

fn read(p: &Path) -> Result<Vec<u8>, BundleError> {
    fs::read(p).map_err(|e| BundleError::Io(format!("{}: {e}", p.display())))
}

fn fmt_err<T, E: fmt::Display>(r: Result<T, E>, what: &str) -> Result<T, BundleError> {
    r.map_err(|e| BundleError::Format(format!("{what}: {e}")))
}

impl Scene {
    pub fn load(dir: impl AsRef<Path>) -> Result<Scene, BundleError> {
        let dir = dir.as_ref();
        let meta: Meta = fmt_err(serde_json::from_slice(&read(&dir.join("scene.json"))?), "scene.json")?;
        let indices = read(&dir.join("indices.bin"))?;
        if indices.len() != meta.width * meta.height {
            return Err(BundleError::Format("indices.bin size mismatch".into()));
        }
        let raw = read(&dir.join("palettes.bin"))?;
        let n = meta.palette_order.len();
        if n == 0 || raw.len() != n * 256 * 3 {
            return Err(BundleError::Format("palettes.bin size mismatch".into()));
        }
        let mut palettes = Vec::with_capacity(n);
        for (i, name) in meta.palette_order.iter().enumerate() {
            let pm = meta
                .palettes
                .get(name)
                .ok_or_else(|| BundleError::Format(format!("palette {name} missing")))?;
            let mut colors = [[0u8; 3]; 256];
            for (dst, src) in colors.iter_mut().zip(raw[i * 768..(i + 1) * 768].as_chunks::<3>().0) {
                *dst = *src;
            }
            palettes.push(Palette { name: name.clone(), colors, cycles: pm.cycles.clone() });
        }
        let mut timeline = Vec::new();
        for (s, name) in &meta.timeline {
            let idx = meta
                .palette_order
                .iter()
                .position(|n| n == name)
                .ok_or_else(|| BundleError::Format(format!("timeline palette {name} missing")))?;
            timeline.push((*s, idx));
        }
        timeline.sort();
        let g = |k: &str| -> Result<Grade, BundleError> {
            let m = meta
                .weather_grade
                .get(k)
                .ok_or_else(|| BundleError::Format(format!("weather_grade.{k} missing")))?;
            Ok(Grade { saturation: m.saturation, brightness: m.brightness, tint: m.tint })
        };
        let grades = GradeSet { clear: g("clear")?, cloudy: g("cloudy")?, rain: g("rain")? };
        let hist_vals: Vec<u32> = fmt_err(serde_json::from_slice(&read(&dir.join("hist.json"))?), "hist.json")?;
        if hist_vals.len() != 256 {
            return Err(BundleError::Format("hist.json must have 256 entries".into()));
        }
        Ok(Scene {
            name: meta.name,
            width: meta.width,
            height: meta.height,
            indices,
            palettes,
            timeline,
            grades,
            hist: hist_vals,
        })
    }
}
