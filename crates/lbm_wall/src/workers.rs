//! Background threads for weather polling and theme export.
//! Neither ever blocks the render loop.

use lbm_core::{Colors, Grade, Scene, Weather, WeatherSource, DEFAULT_BLEND_WINDOW};
use lbm_services::config::{expand, ExportCfg};
use lbm_services::export::{export, HOOK_TIMEOUT};
use lbm_services::extract::dominant_colors;
use lbm_services::hysteresis::{time_bucket, Bucket, ExportGate};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct WeatherWorker {
    latest: Arc<Mutex<Weather>>,
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl WeatherWorker {
    pub fn spawn(
        mut source: impl WeatherSource + Send + 'static,
        initial: Weather,
        poll_interval: Duration,
    ) -> Self {
        let latest = Arc::new(Mutex::new(initial));
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let latest_t = latest.clone();
        let stop_t = stop.clone();

        let thread = thread::spawn(move || {
            loop {
                let w = source.current();
                if let Ok(mut g) = latest_t.lock() {
                    *g = w;
                }
                let (lock, cv) = &*stop_t;
                let guard = lock.lock().unwrap();
                if *guard {
                    break;
                }
                let (guard, _) = cv.wait_timeout(guard, poll_interval).unwrap();
                if *guard {
                    break;
                }
            }
        });

        WeatherWorker { latest, stop, thread: Some(thread) }
    }

    pub fn latest(&self) -> Weather {
        *self.latest.lock().unwrap()
    }
}

impl Drop for WeatherWorker {
    fn drop(&mut self) {
        let (lock, cv) = &*self.stop;
        *lock.lock().unwrap() = true;
        cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct ExportRequest {
    pub width: usize,
    pub height: usize,
    pub indices: Arc<[u8]>,
    pub hist: Arc<[u32]>,
    /// Stable (unrotated) palette at t = 0 with weather grade applied.
    pub stable_palette: Colors,
    pub secs: f64,
    pub weather: Weather,
}

impl ExportRequest {
    pub fn from_scene(scene: &Scene, secs: f64, weather: Weather, grade: Grade) -> Self {
        let mut stable_palette = scene.palette_at(secs, 0.0, DEFAULT_BLEND_WINDOW);
        for c in &mut stable_palette {
            *c = grade.apply(*c);
        }
        ExportRequest {
            width: scene.width,
            height: scene.height,
            indices: Arc::from(scene.indices.as_slice()),
            hist: Arc::from(scene.hist.as_slice()),
            stable_palette,
            secs,
            weather,
        }
    }
}

pub struct ExportWorker {
    tx: Option<mpsc::Sender<ExportRequest>>,
    thread: Option<JoinHandle<()>>,
}

impl ExportWorker {
    pub fn spawn(cfg: ExportCfg) -> Self {
        let dir = expand(&cfg.dir);
        let threshold = cfg.threshold;
        let min_interval = cfg.min_interval_minutes as f64 * 60.0;
        let hook = cfg.on_change_hook;
        Self::spawn_to(dir, threshold, min_interval, hook)
    }

    pub fn spawn_to(
        dir: PathBuf,
        threshold: f64,
        min_interval_secs: f64,
        hook: Option<String>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<ExportRequest>();
        let thread = thread::spawn(move || {
            let mut gate = ExportGate::new(threshold, min_interval_secs);
            let started = std::time::Instant::now();
            while let Ok(req) = rx.recv() {
                let dom = dominant_colors(&req.stable_palette, &req.hist, 8);
                let labs: Vec<_> = dom.iter().map(|d| d.lab).collect();
                let bucket = Bucket { time: time_bucket(req.secs), weather: req.weather };
                if gate.check(&labs, bucket, started.elapsed().as_secs_f64()).is_some() {
                    let rgb: Vec<u8> = req
                        .indices
                        .iter()
                        .flat_map(|&i| req.stable_palette[i as usize])
                        .collect();
                    if let Err(e) = export(
                        &dir,
                        req.width,
                        req.height,
                        &rgb,
                        &dom,
                        bucket,
                        hook.as_deref(),
                        HOOK_TIMEOUT,
                    ) {
                        eprintln!("export error: {e}");
                    }
                }
            }
        });
        ExportWorker { tx: Some(tx), thread: Some(thread) }
    }

    pub fn submit(&self, req: ExportRequest) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(req);
        }
    }
}

impl Drop for ExportWorker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lbm_core::weather::FakeSource;

    #[test]
    fn weather_worker_updates_and_exits() {
        let w = WeatherWorker::spawn(FakeSource(Weather::Rain), Weather::Clear, Duration::from_secs(60));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while w.latest() != Weather::Rain && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(w.latest(), Weather::Rain);
        drop(w); // must not hang for 60 s
    }

    #[test]
    fn export_worker_respects_gate() {
        let dir = std::env::temp_dir().join(format!("lbm_ew_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let worker = ExportWorker::spawn_to(dir.clone(), 0.1, 600.0, None);
        let mut pal = [[20u8, 40, 80]; 256];
        pal[1] = [200, 100, 50];
        let mut hist = vec![0u32; 256];
        hist[0] = 2;
        hist[1] = 2;

        let req = |secs: f64, weather: Weather, p: Colors| ExportRequest {
            width: 2,
            height: 2,
            indices: Arc::from([0u8, 0, 1, 1].as_slice()),
            hist: Arc::from(hist.as_slice()),
            stable_palette: p,
            secs,
            weather,
        };

        // First call exports.
        worker.submit(req(0.0, Weather::Clear, pal));
        // Too soon & same bucket: ignored.
        worker.submit(req(60.0, Weather::Rain, pal));
        drop(worker);

        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("palette.json")).unwrap()).unwrap();
        assert_eq!(v["weather"], "clear");
        assert!(dir.join("current.png").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
