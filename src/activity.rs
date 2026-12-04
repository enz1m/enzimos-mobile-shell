//! Progress from apps (iOS Live Activities, Android's Live Updates): the shell serves the enzUI
//! activity protocol (enzui-activity v1, the desktop's enzimos-activityd) on the apps' socket, so
//! an app's copies, downloads and exports show in Control Center and on the lock screen while the
//! app is away. Bad or silent publishers lose their jobs; nothing here can stall the shell (one
//! thread per connection, bounded sizes, a write deadline).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The apps' user and its runtime folder (enzui-app-launch; docs/SECURITY.md)
const APPS_UID: u32 = 5900;
const SOCKET_DIR: &str = "/run/user/5900/enzui-activity";
const MAX_FRAME: usize = 32768;
const MAX_JOBS: usize = 64;
const LEASE: Duration = Duration::from_secs(90);
const LINGER: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub app_id: String,
    pub label: String,
    pub detail: String,
    pub paused: bool,
    /// (done, total) when the work's size is known
    pub progress: Option<(u64, u64)>,
    /// how it ended ("succeeded", "failed", "cancelled"), for a moment
    pub outcome: Option<String>,
    renewed: Instant,
}

static JOBS: Mutex<BTreeMap<(u64, String), Job>> = Mutex::new(BTreeMap::new());
static REVISION: AtomicU64 = AtomicU64::new(1);
static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

/// The jobs to show now (expired and long-finished ones dropped)
pub fn jobs() -> Vec<Job> {
    let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    map.retain(|_, j| match &j.outcome {
        Some(_) => j.renewed.elapsed() < LINGER,
        None => j.renewed.elapsed() < LEASE,
    });
    map.values().cloned().collect()
}

/// Serve the socket (a thread; once)
pub fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("activity".into()).spawn(serve);
    });
}

fn serve() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::path::Path::new(SOCKET_DIR);
    // (the apps' runtime folder appears with their first launch)
    for _ in 0..600 {
        if dir.parent().is_some_and(|p| p.exists()) {
            break;
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join("service.sock");
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        log::warn!("activity: can't listen on {}", path.display());
        return;
    };
    // the apps' user's, as the desktop's broker would be (owner only)
    for p in [dir, path.as_path()] {
        if let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) {
            // SAFETY: a valid C string
            unsafe { libc::chown(c.as_ptr(), APPS_UID, APPS_UID) };
        }
    }
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    for stream in listener.incoming().flatten() {
        let _ = std::thread::Builder::new().name("activity-client".into()).spawn(move || client(stream));
    }
}

fn send(s: &mut UnixStream, v: &Value) -> bool {
    let mut line = v.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).is_ok()
}

fn ack(s: &mut UnixStream, changed: bool) -> bool {
    let revision = if changed { REVISION.fetch_add(1, Ordering::Relaxed) + 1 } else { REVISION.load(Ordering::Relaxed) };
    send(s, &json!({ "op": "ack", "revision": revision, "changed": changed }))
}

fn error(s: &mut UnixStream, code: &str) -> bool {
    send(s, &json!({ "op": "error", "code": code }))
}

/// A work record from a publisher (the protocol's validation, kept to what matters here)
fn work(app_id: &str, w: &Value) -> Option<(String, Job)> {
    let key = w["job"].as_str()?;
    if key.is_empty() || key.len() > 64 || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return None;
    }
    let label = w["label"].as_str()?;
    let detail = w["detail"].as_str().unwrap_or("");
    if label.is_empty() || label.len() > 96 || detail.len() > 160 || label.chars().chain(detail.chars()).any(char::is_control) {
        return None;
    }
    let paused = match w["state"].as_str()? {
        "running" => false,
        "paused" => true,
        _ => return None,
    };
    let progress = match &w["progress"] {
        Value::Null => None,
        p => {
            let (done, total) = (p["done"].as_u64()?, p["total"].as_u64()?);
            if total == 0 || done > total {
                return None;
            }
            Some((done, total))
        }
    };
    Some((
        key.to_owned(),
        Job { app_id: app_id.to_owned(), label: label.to_owned(), detail: detail.to_owned(), paused, progress, outcome: None, renewed: Instant::now() },
    ))
}

fn client(mut s: UnixStream) {
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_read_timeout(Some(LEASE + Duration::from_secs(30)));
    let conn = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
    let Ok(read) = s.try_clone() else { return };
    let mut lines = BufReader::new(read.take(1 << 26));
    let mut app_id = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        match lines.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(n) if n > MAX_FRAME + 1 => break,
            Ok(_) => {}
        }
        let Ok(v) = serde_json::from_str::<Value>(line.trim_end()) else {
            let _ = error(&mut s, "invalid_command");
            break;
        };
        let ok = match v["op"].as_str().unwrap_or("") {
            "publish" if app_id.is_empty() => {
                let id = v["app_id"].as_str().unwrap_or("");
                if v["version"] != 1 || id.is_empty() || id.len() > 128 || !id.contains('.') {
                    let _ = error(&mut s, "invalid_hello");
                    break;
                }
                app_id = id.to_owned();
                send(&mut s, &json!({ "op": "ready", "version": 1, "lease_ms": 90000, "heartbeat_ms": 30000, "rate_per_second": 4, "burst": 8 }))
            }
            // (watching from the shell itself needs no socket: nothing to subscribe to here)
            _ if app_id.is_empty() => {
                let _ = error(&mut s, "invalid_hello");
                break;
            }
            "upsert" | "batch" => {
                let works: Vec<&Value> = match v["op"].as_str() {
                    Some("batch") => v["works"].as_array().map(|a| a.iter().take(16).collect()).unwrap_or_default(),
                    _ => vec![&v["work"]],
                };
                let parsed: Option<Vec<(String, Job)>> = works.iter().map(|w| work(&app_id, w)).collect();
                match parsed {
                    None => error(&mut s, "invalid_work"),
                    Some(list) => {
                        let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
                        if map.len() + list.len() > MAX_JOBS && list.iter().any(|(k, _)| !map.contains_key(&(conn, k.clone()))) {
                            drop(map);
                            error(&mut s, "job_limit")
                        } else {
                            let mut changed = false;
                            for (k, j) in list {
                                let old = map.get(&(conn, k.clone()));
                                if old.is_some_and(|o| o.outcome.is_some()) {
                                    continue;
                                }
                                changed |= old.is_none_or(|o| o.label != j.label || o.detail != j.detail || o.paused != j.paused || o.progress != j.progress);
                                map.insert((conn, k), j);
                            }
                            drop(map);
                            ack(&mut s, changed)
                        }
                    }
                }
            }
            "heartbeat" => {
                let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
                for ((c, _), j) in map.iter_mut() {
                    if *c == conn && j.outcome.is_none() {
                        j.renewed = Instant::now();
                    }
                }
                drop(map);
                ack(&mut s, false)
            }
            "finish" => {
                let key = v["job"].as_str().unwrap_or("").to_owned();
                let outcome = v["outcome"].as_str().unwrap_or("succeeded").to_owned();
                let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
                let found = match map.get_mut(&(conn, key)) {
                    Some(j) => {
                        j.outcome = Some(outcome);
                        j.renewed = Instant::now();
                        true
                    }
                    None => false,
                };
                drop(map);
                if found { ack(&mut s, true) } else { error(&mut s, "unknown_job") }
            }
            "remove" => {
                let key = v["job"].as_str().unwrap_or("").to_owned();
                let removed = JOBS.lock().unwrap_or_else(PoisonError::into_inner).remove(&(conn, key)).is_some();
                ack(&mut s, removed)
            }
            _ => {
                let _ = error(&mut s, "invalid_command");
                break;
            }
        };
        if !ok {
            break;
        }
    }
    // a publisher gone: its jobs go with it
    JOBS.lock().unwrap_or_else(PoisonError::into_inner).retain(|(c, _), _| *c != conn);
}

impl crate::PhoneShell {
    /// The apps' work in progress, one card each (Control Center, lock screen)
    pub(crate) fn view_activities(&self) -> Option<crate::Element<'_, crate::Message>> {
        use crate::*;
        if self.activity.is_empty() {
            return None;
        }
        let p = self.palette();
        let mut col = iced::widget::column![].spacing(8).width(Length::Fill);
        for j in &self.activity {
            let app = self
                .all_apps
                .iter()
                .find(|a| a.id.trim_end_matches(".desktop") == j.app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| j.app_id.rsplit('.').next().unwrap_or("").to_owned());
            let state = match (&j.outcome, j.paused, j.progress) {
                (Some(o), _, _) if o == "succeeded" => "Done".to_owned(),
                (Some(o), _, _) if o == "failed" => "Failed".to_owned(),
                (Some(_), _, _) => "Cancelled".to_owned(),
                (None, true, _) => "Paused".to_owned(),
                (None, false, Some((d, t))) => format!("{}%", d * 100 / t.max(1)),
                (None, false, None) => "In progress".to_owned(),
            };
            let frac = j.progress.map(|(d, t)| d as f32 / t.max(1) as f32).unwrap_or(0.0);
            let accent = p.accent;
            let track = Color { a: 0.14, ..p.text };
            let done = ((frac * 1000.0) as u16).clamp(1, 999);
            let bar: Element<'_, Message> = if j.progress.is_some() && j.outcome.is_none() {
                container(iced::widget::row![
                    container(Space::new()).width(Length::FillPortion(done)).height(Length::Fixed(4.0)).style(move |_| container::Style {
                        background: Some(Background::Color(accent)),
                        border: Border { radius: 2.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                    Space::new().width(Length::FillPortion(1000 - done)),
                ])
                .width(Length::Fill)
                .style(move |_| container::Style { background: Some(Background::Color(track)), border: Border { radius: 2.0.into(), ..Default::default() }, ..Default::default() })
                .into()
            } else {
                Space::new().height(Length::Fixed(0.0)).into()
            };
            let mut top = iced::widget::row![text(format!("{app} · {}", j.label)).size(14.0).color(p.text).width(Length::Fill), text(state).size(12.5).color(p.text_muted)].spacing(8);
            top = top.align_y(Alignment::Center);
            let mut card = iced::widget::column![top].spacing(6);
            if !j.detail.is_empty() {
                card = card.push(text(j.detail.clone()).size(12.5).color(p.text_muted));
            }
            card = card.push(bar);
            let bg = p.surface_elevated;
            col = col.push(container(card).padding([12, 14]).width(Length::Fill).style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            }));
        }
        Some(col.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_work() {
        let ok = json!({ "job": "copy-1", "label": "Copying files", "state": "running", "progress": { "done": 1, "total": 4, "unit": "items" } });
        assert_eq!(work("io.github.enzui.Files", &ok).map(|j| j.1.progress), Some(Some((1, 4))));
        assert!(work("a.b", &json!({ "job": "x", "label": "L", "state": "done" })).is_none());
        assert!(work("a.b", &json!({ "job": "bad key!", "label": "L", "state": "running" })).is_none());
        assert!(work("a.b", &json!({ "job": "x", "label": "L", "state": "running", "progress": { "done": 5, "total": 4 } })).is_none());
    }
}
