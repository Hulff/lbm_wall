//! Control Unix socket: set-scene, pause, resume, status, quit.

use lbm_core::Weather;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const MAX_CMD_LEN: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    SetScene(PathBuf),
    SetTime(Option<f64>),
    SetWeather(Option<Weather>),
    Pause,
    Resume,
    Status,
    Quit,
}

pub struct ControlMsg {
    pub cmd: Cmd,
    pub reply: mpsc::Sender<String>,
}

pub fn default_socket_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join("lbm_wall.sock"))
        .unwrap_or_else(|| PathBuf::from("/tmp/lbm_wall.sock"))
}

pub fn parse_command(line: &str) -> Result<Cmd, String> {
    if line.len() > MAX_CMD_LEN {
        return Err("command too long".into());
    }
    let line = line.trim();
    if line.is_empty() {
        return Err("empty command".into());
    }
    if let Some(rest) = line.strip_prefix("set-scene ") {
        let p = rest.trim();
        if p.is_empty() {
            return Err("set-scene requires a path".into());
        }
        return Ok(Cmd::SetScene(PathBuf::from(p)));
    }
    if let Some(rest) = line.strip_prefix("set-time ") {
        let arg = rest.trim();
        if arg.eq_ignore_ascii_case("auto") || arg.eq_ignore_ascii_case("live") {
            return Ok(Cmd::SetTime(None));
        }
        if let Some((h, m)) = arg.split_once(':') {
            if let (Ok(hh), Ok(mm)) = (h.parse::<u32>(), m.parse::<u32>()) {
                if hh < 24 && mm < 60 {
                    return Ok(Cmd::SetTime(Some((hh * 3600 + mm * 60) as f64)));
                }
            }
            return Err("set-time requires auto|live|HH:MM".into());
        }
        if let Ok(secs) = arg.parse::<f64>() {
            if secs.is_finite() {
                return Ok(Cmd::SetTime(Some(secs.rem_euclid(86400.0))));
            }
        }
        return Err("set-time requires auto|live|HH:MM".into());
    }
    if let Some(rest) = line.strip_prefix("set-weather ") {
        return match rest.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Cmd::SetWeather(None)),
            "clear" => Ok(Cmd::SetWeather(Some(Weather::Clear))),
            "cloudy" => Ok(Cmd::SetWeather(Some(Weather::Cloudy))),
            "rain" => Ok(Cmd::SetWeather(Some(Weather::Rain))),
            _ => Err("set-weather requires auto|clear|cloudy|rain".into()),
        };
    }
    match line {
        "pause" => Ok(Cmd::Pause),
        "resume" => Ok(Cmd::Resume),
        "status" => Ok(Cmd::Status),
        "quit" => Ok(Cmd::Quit),
        _ => Err(format!("unknown command: {line}")),
    }
}

pub struct ControlServer {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<ControlMsg>,
    thread: Option<JoinHandle<()>>,
}

impl ControlServer {
    pub fn bind(path: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        if path.exists() {
            match UnixStream::connect(&path) {
                Ok(_) => return Err(format!("another instance is running on {}", path.display())),
                Err(_) => {
                    // Stale socket file.
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let listener =
            UnixListener::bind(&path).map_err(|e| format!("bind {}: {e}", path.display()))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("chmod {}: {e}", path.display()))?;

        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = stop.clone();

        let thread = thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if stop_t.load(Ordering::Relaxed) {
                            break;
                        }
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let reply = handle_stream(&stream, &tx, &wake);
                        let _ = writeln!(stream, "{reply}");
                    }
                    Err(_) => {
                        if stop_t.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        });

        Ok(ControlServer { path, stop, rx, thread: Some(thread) })
    }

    pub fn try_recv(&self) -> Option<ControlMsg> {
        self.rx.try_recv().ok()
    }
}

fn handle_stream(
    stream: &UnixStream,
    tx: &mpsc::Sender<ControlMsg>,
    wake: &(dyn Fn() + Send + Sync),
) -> String {
    let mut reader = BufReader::new(stream.take((MAX_CMD_LEN + 2) as u64));
    let mut line = String::new();
    if let Err(e) = reader.read_line(&mut line) {
        return format!("error: {e}");
    }
    if line.len() > MAX_CMD_LEN && !line.ends_with('\n') {
        return "error: command too long".into();
    }
    let cmd = match parse_command(&line) {
        Ok(c) => c,
        Err(e) => return format!("error: {e}"),
    };
    let (rtx, rrx) = mpsc::channel();
    if tx.send(ControlMsg { cmd, reply: rtx }).is_err() {
        return "error: shutting down".into();
    }
    wake();
    rrx.recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|_| "error: timeout".into())
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = UnixStream::connect(&self.path);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn send_command(path: &Path, line: &str) -> Result<String, String> {
    let mut stream =
        UnixStream::connect(path).map_err(|e| format!("connect {}: {e}", path.display()))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    writeln!(stream, "{line}").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).map_err(|e| e.to_string())?;
    Ok(reply.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_sock(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lbm_ctl_{}_{name}.sock", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn parse_all_commands_and_errors() {
        assert_eq!(parse_command("pause\n"), Ok(Cmd::Pause));
        assert_eq!(parse_command("resume"), Ok(Cmd::Resume));
        assert_eq!(parse_command("status"), Ok(Cmd::Status));
        assert_eq!(parse_command("quit"), Ok(Cmd::Quit));
        assert_eq!(
            parse_command("set-scene bundles/may\n"),
            Ok(Cmd::SetScene(PathBuf::from("bundles/may")))
        );
        assert_eq!(parse_command("set-time auto"), Ok(Cmd::SetTime(None)));
        assert_eq!(parse_command("set-time live"), Ok(Cmd::SetTime(None)));
        assert_eq!(parse_command("set-time 15:30"), Ok(Cmd::SetTime(Some(15.0 * 3600.0 + 30.0 * 60.0))));
        assert!(parse_command("set-time 25:00").is_err());
        assert_eq!(parse_command("set-weather auto"), Ok(Cmd::SetWeather(None)));
        assert_eq!(parse_command("set-weather clear"), Ok(Cmd::SetWeather(Some(Weather::Clear))));
        assert_eq!(parse_command("set-weather cloudy"), Ok(Cmd::SetWeather(Some(Weather::Cloudy))));
        assert_eq!(parse_command("set-weather rain"), Ok(Cmd::SetWeather(Some(Weather::Rain))));
        assert!(parse_command("set-weather storm").is_err());
        assert!(parse_command("").is_err());
        assert!(parse_command("   ").is_err());
        assert!(parse_command("set-scene   ").is_err());
        assert!(parse_command("rm -rf /").is_err());
        assert!(parse_command(&"a".repeat(MAX_CMD_LEN + 1)).is_err());
    }

    #[test]
    fn socket_round_trip() {
        let p = tmp_sock("rt");
        let srv = ControlServer::bind(p.clone(), || {}).unwrap();
        let p2 = p.clone();
        let client = thread::spawn(move || send_command(&p2, "pause").unwrap());
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let msg = loop {
            if let Some(m) = srv.try_recv() {
                break m;
            }
            assert!(std::time::Instant::now() < deadline, "did not receive command");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(msg.cmd, Cmd::Pause);
        msg.reply.send("ok".into()).unwrap();
        assert_eq!(client.join().unwrap(), "ok");
        drop(srv);
        assert!(!p.exists());
    }

    #[test]
    fn stale_socket_cleaned() {
        let p = tmp_sock("stale");
        // Bind then leak a listener file path by dropping a bound UnixListener (leaves file? No, std removes? Wait: create regular file).
        std::fs::write(&p, b"stale").unwrap();
        let srv = ControlServer::bind(p.clone(), || {}).unwrap();
        drop(srv);
    }

    #[test]
    fn second_instance_refused() {
        let p = tmp_sock("dup");
        let _srv = ControlServer::bind(p.clone(), || {}).unwrap();
        let err = ControlServer::bind(p.clone(), || {}).err().unwrap();
        assert!(err.contains("another instance"), "{err}");
    }

    #[test]
    fn oversize_line_rejected() {
        let p = tmp_sock("big");
        let _srv = ControlServer::bind(p.clone(), || {}).unwrap();
        let reply = send_command(&p, &"x".repeat(MAX_CMD_LEN + 10)).unwrap();
        assert!(reply.starts_with("error:"), "{reply}");
    }
}
