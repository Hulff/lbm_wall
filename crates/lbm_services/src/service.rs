//! Weather service: tries sources in order, polls on an interval, keeps the
//! last good result in lbm_wall's own cache, falls back to Clear.

use crate::cache::{self, CachedWeather};
use crate::config::{cache_home, Config};
use crate::http::CurlGet;
use crate::openmeteo::OpenMeteo;
use crate::ukishima::UkishimaCache;
use lbm_core::weather::{from_wmo, Weather, WeatherSource};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// A source of WMO weather codes. `now` is unix seconds. `None` = unavailable.
pub trait CodeSource {
    fn fetch(&mut self, now: u64) -> Option<i32>;
}

pub struct WeatherService {
    sources: Vec<Box<dyn CodeSource + Send>>,
    cache_path: Option<PathBuf>,
    poll_secs: u64,
    last_poll: Option<u64>,
    last: Weather,
    clock: fn() -> u64,
}

pub fn system_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl WeatherService {
    pub fn new(sources: Vec<Box<dyn CodeSource + Send>>, cache_path: Option<PathBuf>, poll_secs: u64) -> Self {
        let last = cache_path
            .as_deref()
            .and_then(cache::load)
            .map(|c| from_wmo(c.code))
            .unwrap_or(Weather::Clear);
        WeatherService { sources, cache_path, poll_secs, last_poll: None, last, clock: system_now }
    }

    pub fn with_clock(mut self, clock: fn() -> u64) -> Self {
        self.clock = clock;
        self
    }

    /// Poll if the interval has passed, then return the current weather.
    /// A failed poll keeps the previous value (cache, else Clear).
    pub fn update(&mut self, now: u64) -> Weather {
        let due = self.last_poll.map_or(true, |t| now.saturating_sub(t) >= self.poll_secs);
        if due {
            self.last_poll = Some(now);
            for s in self.sources.iter_mut() {
                if let Some(code) = s.fetch(now) {
                    self.last = from_wmo(code);
                    if let Some(p) = &self.cache_path {
                        let _ = cache::store(p, &CachedWeather { code, fetched_at: now });
                    }
                    break;
                }
            }
        }
        self.last
    }
}

impl WeatherSource for WeatherService {
    fn current(&mut self) -> Weather {
        let now = (self.clock)();
        self.update(now)
    }
}

/// Build the service described by the config.
pub fn build(cfg: &Config) -> WeatherService {
    let w = &cfg.weather;
    let ukishima = UkishimaCache::new(w.max_cache_age_minutes);
    let coords = match (w.lat, w.lon) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => ukishima.location(),
    };
    let mut sources: Vec<Box<dyn CodeSource + Send>> = Vec::new();
    let om = |sources: &mut Vec<Box<dyn CodeSource + Send>>| {
        if let Some((lat, lon)) = coords {
            sources.push(Box::new(OpenMeteo { http: CurlGet, lat, lon }));
        }
    };
    match w.source.as_str() {
        "ukishima" => sources.push(Box::new(ukishima)),
        "openmeteo" => om(&mut sources),
        "auto" => {
            sources.push(Box::new(ukishima));
            om(&mut sources);
        }
        _ => {} // "off"
    }
    WeatherService::new(sources, Some(cache_home().join("lbm_wall/weather.json")), w.poll_minutes * 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    struct Scripted(Arc<Mutex<Option<i32>>>, Arc<AtomicU32>);
    impl CodeSource for Scripted {
        fn fetch(&mut self, _now: u64) -> Option<i32> {
            self.1.fetch_add(1, Ordering::Relaxed);
            *self.0.lock().unwrap()
        }
    }

    fn scripted(v: Option<i32>) -> (Box<dyn CodeSource + Send>, Arc<Mutex<Option<i32>>>, Arc<AtomicU32>) {
        let (c, n) = (Arc::new(Mutex::new(v)), Arc::new(AtomicU32::new(0)));
        (Box::new(Scripted(c.clone(), n.clone())), c, n)
    }

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lbm_svc_{}_{name}.json", std::process::id()))
    }

    #[test]
    fn no_sources_is_clear() {
        let mut s = WeatherService::new(vec![], None, 1200);
        assert_eq!(s.update(0), Weather::Clear);
    }
    #[test]
    fn first_source_wins_and_second_is_fallback() {
        let (a, ac, _) = scripted(Some(63));
        let (b, _, bn) = scripted(Some(0));
        let mut s = WeatherService::new(vec![a, b], None, 100);
        assert_eq!(s.update(0), Weather::Rain);
        assert_eq!(bn.load(Ordering::Relaxed), 0);
        *ac.lock().unwrap() = None;
        assert_eq!(s.update(100), Weather::Clear); // fell through to b = code 0
    }
    #[test]
    fn respects_poll_interval() {
        let (a, _, n) = scripted(Some(3));
        let mut s = WeatherService::new(vec![a], None, 1200);
        s.update(0);
        s.update(600);
        assert_eq!(n.load(Ordering::Relaxed), 1);
        s.update(1200);
        assert_eq!(n.load(Ordering::Relaxed), 2);
    }
    #[test]
    fn failed_poll_keeps_last() {
        let (a, ac, _) = scripted(Some(63));
        let mut s = WeatherService::new(vec![a], None, 100);
        assert_eq!(s.update(0), Weather::Rain);
        *ac.lock().unwrap() = None;
        assert_eq!(s.update(500), Weather::Rain);
    }
    #[test]
    fn cache_survives_restart() {
        let p = tmp("restart");
        let _ = std::fs::remove_file(&p);
        let (a, _, _) = scripted(Some(63));
        WeatherService::new(vec![a], Some(p.clone()), 100).update(5);
        let mut s2 = WeatherService::new(vec![], Some(p.clone()), 100); // offline boot
        assert_eq!(s2.update(0), Weather::Rain);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn offline_without_cache_is_clear() {
        let (a, _, _) = scripted(None);
        let mut s = WeatherService::new(vec![a], Some(tmp("nocache")), 100);
        assert_eq!(s.update(0), Weather::Clear);
    }
    #[test]
    fn off_builds_no_sources() {
        let mut cfg = Config::default();
        cfg.weather.source = "off".into();
        let mut s = build(&cfg);
        assert_eq!(s.sources.len(), 0);
        let _ = s.update(0);
    }
}
