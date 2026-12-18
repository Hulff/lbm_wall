//! Weather states, WMO code mapping, and the source trait.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weather {
    Clear,
    Cloudy,
    Rain,
}

/// Anything that can report the current weather (Open-Meteo, a cache, Ukishima...).
pub trait WeatherSource {
    fn current(&mut self) -> Weather;
}

/// Always returns one value. For tests and as the offline fallback.
pub struct FakeSource(pub Weather);

impl WeatherSource for FakeSource {
    fn current(&mut self) -> Weather {
        self.0
    }
}

/// Map a WMO weather code to clear, cloudy or rain. Unknown codes give clear.
pub fn from_wmo(code: i32) -> Weather {
    match code {
        0..=2 => Weather::Clear,
        3 | 45 | 48 => Weather::Cloudy,
        51..=67 | 80..=82 | 95..=99 => Weather::Rain,
        71..=77 | 85 | 86 => Weather::Cloudy, // snow
        _ => Weather::Clear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_codes() {
        for c in 0..=2 {
            assert_eq!(from_wmo(c), Weather::Clear);
        }
    }
    #[test]
    fn cloudy_and_fog() {
        for c in [3, 45, 48] {
            assert_eq!(from_wmo(c), Weather::Cloudy);
        }
    }
    #[test]
    fn drizzle_rain_showers_thunder() {
        for c in [51, 55, 61, 65, 67, 80, 82, 95, 96, 99] {
            assert_eq!(from_wmo(c), Weather::Rain, "{c}");
        }
    }
    #[test]
    fn snow_is_cloudy() {
        for c in [71, 75, 77, 85, 86] {
            assert_eq!(from_wmo(c), Weather::Cloudy, "{c}");
        }
    }
    #[test]
    fn unknown_is_clear() {
        for c in [-1, 4, 10, 44, 100, 1234] {
            assert_eq!(from_wmo(c), Weather::Clear, "{c}");
        }
    }
    #[test]
    fn fake_source() {
        assert_eq!(FakeSource(Weather::Rain).current(), Weather::Rain);
    }
}
