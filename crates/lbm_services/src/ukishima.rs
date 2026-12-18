//! Read-only view of Ukishima's weather cache (~/.cache/ukishima/weather/).
//! Ukishima refreshes it only after the first hover, so old or missing data
//! means "unavailable". Any format surprise also means unavailable, never a crash.

use crate::config::cache_home;
use crate::service::CodeSource;
use std::path::PathBuf;

pub struct UkishimaCache {
    pub dir: PathBuf,
    pub max_age_secs: u64,
}

impl UkishimaCache {
    pub fn new(max_age_minutes: u64) -> Self {
        UkishimaCache { dir: cache_home().join("ukishima/weather"), max_age_secs: max_age_minutes * 60 }
    }

    fn read(&self, name: &str) -> Option<serde_json::Value> {
        serde_json::from_slice(&std::fs::read(self.dir.join(name)).ok()?).ok()
    }

    /// Cached coordinates, if Ukishima resolved a location.
    pub fn location(&self) -> Option<(f64, f64)> {
        let v = self.read("weather-loc.json")?;
        let (lat, lon) = (v.get("lat")?.as_f64()?, v.get("lon")?.as_f64()?);
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
    }
}

impl CodeSource for UkishimaCache {
    fn fetch(&mut self, now: u64) -> Option<i32> {
        let v = self.read("weather-cache.json")?;
        let code = v.get("codeNow")?.as_f64()?;
        let ts_ms = v.get("ts")?.as_f64()?;
        if !(code.is_finite() && (0.0..=1000.0).contains(&code) && ts_ms.is_finite() && ts_ms >= 0.0) {
            return None;
        }
        let age = (now as f64) - ts_ms / 1000.0;
        (age <= self.max_age_secs as f64).then_some(code.round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(name: &str, files: &[(&str, &str)]) -> UkishimaCache {
        let dir = std::env::temp_dir().join(format!("lbm_uki_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (n, c) in files {
            fs::write(dir.join(n), c).unwrap();
        }
        UkishimaCache { dir, max_age_secs: 3600 }
    }

    const NOW: u64 = 2_000_000;

    #[test]
    fn fresh_cache() {
        let ts = (NOW - 60) * 1000;
        let mut c = fixture("fresh", &[("weather-cache.json", &format!(r#"{{"tempNow":20,"codeNow":63,"humidity":50,"isDay":true,"ts":{ts}}}"#))]);
        assert_eq!(c.fetch(NOW), Some(63));
    }
    #[test]
    fn stale_cache_unavailable() {
        let ts = (NOW - 7200) * 1000;
        let mut c = fixture("stale", &[("weather-cache.json", &format!(r#"{{"codeNow":0,"ts":{ts}}}"#))]);
        assert_eq!(c.fetch(NOW), None);
    }
    #[test]
    fn missing_corrupt_and_wrong_types() {
        assert_eq!(fixture("missing", &[]).fetch(NOW), None);
        assert_eq!(fixture("corrupt", &[("weather-cache.json", "{oops")]).fetch(NOW), None);
        assert_eq!(fixture("types", &[("weather-cache.json", r#"{"codeNow":"rain","ts":1}"#)]).fetch(NOW), None);
        assert_eq!(fixture("nots", &[("weather-cache.json", r#"{"codeNow":3}"#)]).fetch(NOW), None);
    }
    #[test]
    fn location_read_and_validated() {
        let c = fixture("loc", &[("weather-loc.json", r#"{"city":"X","lat":-23.5,"lon":-46.6}"#)]);
        assert_eq!(c.location(), Some((-23.5, -46.6)));
        let bad = fixture("locbad", &[("weather-loc.json", r#"{"lat":123,"lon":0}"#)]);
        assert_eq!(bad.location(), None);
        assert_eq!(fixture("locnone", &[]).location(), None);
    }
}
