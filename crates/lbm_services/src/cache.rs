//! lbm_wall's own last-known weather, so an offline boot still works.

use crate::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CachedWeather {
    /// WMO weather code.
    pub code: i32,
    /// Unix seconds.
    pub fetched_at: u64,
}

/// Stale entries are still returned: old weather beats none at boot.
pub fn load(path: &Path) -> Option<CachedWeather> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn store(path: &Path, c: &CachedWeather) -> std::io::Result<()> {
    atomic_write(path, &serde_json::to_vec(c).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lbm_cache_{}_{name}", std::process::id()))
    }

    #[test]
    fn round_trip() {
        let p = tmp("rt.json");
        let c = CachedWeather { code: 61, fetched_at: 1000 };
        store(&p, &c).unwrap();
        assert_eq!(load(&p), Some(c));
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn stale_still_loads() {
        let p = tmp("stale.json");
        store(&p, &CachedWeather { code: 3, fetched_at: 1 }).unwrap();
        assert_eq!(load(&p).unwrap().code, 3);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn missing_and_corrupt_are_none() {
        assert_eq!(load(Path::new("/nonexistent/w.json")), None);
        let p = tmp("bad.json");
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(load(&p), None);
        std::fs::remove_file(p).unwrap();
    }
}
