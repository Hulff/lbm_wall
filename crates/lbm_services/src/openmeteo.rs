//! Open-Meteo current weather (keyless).

use crate::http::HttpGet;
use crate::service::CodeSource;

pub fn url(lat: f64, lon: f64) -> String {
    format!("https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=weather_code")
}

/// Body of the forecast response -> WMO code.
pub fn parse(body: &str) -> Result<i32, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let c = v
        .get("current")
        .and_then(|c| c.get("weather_code"))
        .and_then(|c| c.as_f64())
        .ok_or("no current.weather_code")?;
    if !c.is_finite() || c < 0.0 || c > 1000.0 {
        return Err("weather_code out of range".into());
    }
    Ok(c.round() as i32)
}

pub struct OpenMeteo<H: HttpGet> {
    pub http: H,
    pub lat: f64,
    pub lon: f64,
}

impl<H: HttpGet> CodeSource for OpenMeteo<H> {
    fn fetch(&mut self, _now: u64) -> Option<i32> {
        parse(&self.http.get(&url(self.lat, self.lon)).ok()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::FakeGet;

    const BODY: &str = r#"{"latitude":-23.5,"longitude":-46.6,"current_units":{"weather_code":"wmo code"},"current":{"time":"2026-12-18T17:00","interval":900,"weather_code":61}}"#;

    #[test]
    fn parses_code() {
        assert_eq!(parse(BODY), Ok(61));
    }
    #[test]
    fn bad_json_is_error() {
        assert!(parse("<html>").is_err());
        assert!(parse("{}").is_err());
        assert!(parse(r#"{"current":{"weather_code":"x"}}"#).is_err());
        assert!(parse(r#"{"current":{"weather_code":-5}}"#).is_err());
    }
    #[test]
    fn url_has_coords() {
        let u = url(-23.5, -46.6);
        assert!(u.contains("latitude=-23.5") && u.contains("longitude=-46.6") && u.contains("weather_code"));
    }
    #[test]
    fn source_returns_code_or_none() {
        let mut ok = OpenMeteo { http: FakeGet(Ok(BODY.into())), lat: 0.0, lon: 0.0 };
        assert_eq!(ok.fetch(0), Some(61));
        let mut bad = OpenMeteo { http: FakeGet(Err("down".into())), lat: 0.0, lon: 0.0 };
        assert_eq!(bad.fetch(0), None);
    }
}
