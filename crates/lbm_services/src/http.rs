//! Minimal HTTP seam. The default implementation shells out to `curl`
//! (no extra dependencies); tests use `FakeGet`.

use std::process::Command;

pub trait HttpGet {
    fn get(&self, url: &str) -> Result<String, String>;
}

/// `curl -fsS --max-time 10 URL`. Arguments are passed directly, never through a shell.
pub struct CurlGet;

impl HttpGet for CurlGet {
    fn get(&self, url: &str) -> Result<String, String> {
        let out = Command::new("curl")
            .args(["-fsS", "--max-time", "10", url])
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        if !out.status.success() {
            return Err(format!("curl: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        String::from_utf8(out.stdout).map_err(|e| e.to_string())
    }
}

/// Returns a fixed result. For tests.
pub struct FakeGet(pub Result<String, String>);

impl HttpGet for FakeGet {
    fn get(&self, _url: &str) -> Result<String, String> {
        self.0.clone()
    }
}
