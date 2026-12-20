//! Linux sysfs power-supply reader. Missing sysfs or desktop without batteries = AC power.

use std::fs;
use std::path::Path;

/// Returns `true` if any battery under `dir` (e.g. `/sys/class/power_supply`) is `Discharging`.
pub fn is_on_battery_in(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let kind = fs::read_to_string(p.join("type")).unwrap_or_default();
        if !kind.trim().eq_ignore_ascii_case("Battery") {
            continue;
        }
        let status = fs::read_to_string(p.join("status")).unwrap_or_default();
        if status.trim().eq_ignore_ascii_case("Discharging") {
            return true;
        }
    }
    false
}

pub fn is_on_battery() -> bool {
    is_on_battery_in(Path::new("/sys/class/power_supply"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lbm_pwr_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn discharging_battery_detected() {
        let d = tmp("discharging");
        fs::create_dir_all(d.join("AC")).unwrap();
        fs::write(d.join("AC/type"), "Mains\n").unwrap();
        fs::create_dir_all(d.join("BAT0")).unwrap();
        fs::write(d.join("BAT0/type"), "Battery\n").unwrap();
        fs::write(d.join("BAT0/status"), "Discharging\n").unwrap();
        assert!(is_on_battery_in(&d));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn charging_or_full_is_ac() {
        let d = tmp("charging");
        fs::create_dir_all(d.join("BAT0")).unwrap();
        fs::write(d.join("BAT0/type"), "Battery\n").unwrap();
        fs::write(d.join("BAT0/status"), "Charging\n").unwrap();
        assert!(!is_on_battery_in(&d));
        fs::write(d.join("BAT0/status"), "Full\n").unwrap();
        assert!(!is_on_battery_in(&d));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn missing_or_desktop_is_ac() {
        assert!(!is_on_battery_in(Path::new("/nonexistent/power_supply")));
        let d = tmp("desktop");
        assert!(!is_on_battery_in(&d));
        fs::remove_dir_all(d).unwrap();
    }
}
