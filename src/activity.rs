//! Progress from apps (iOS Live Activities, Android's Live Updates): the shell serves the enzUI
//! activity protocol (enzui-activity v1, the desktop's enzimos-activityd) on the apps' socket, so
//! an app's copies, downloads and exports show in Control Center and on the lock screen while the
//! app is away. Bad or silent publishers lose their jobs; nothing here can stall the shell (one
//! thread per connection, bounded sizes, a write deadline).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The apps' user and its runtime folder (enzimos-app-launch; docs/SECURITY.md)
const APPS_UID: u32 = 5900;
const SOCKET_DIR: &str = "/run/user/5900/enzui-activity";
const MAX_FRAME: usize = 32768;
const MAX_JOBS: usize = 64;
const LEASE: Duration = Duration::from_secs(90);
const LINGER: Duration = Duration::from_secs(4);
/// How long a failure the app can run again stays offered (as long as the app keeps it)
const RETRY_HOLD: Duration = Duration::from_secs(600);
/// Quick work stays quiet: a job shows once it has run this long and isn't about to end…
const REVEAL_AFTER: Duration = Duration::from_millis(2500);
const REVEAL_REMAINING: f64 = 1.5;
/// …and in any case after this long (the desktop shell's rules; the apps leave them to the shell)
const REVEAL_ANYWAY: Duration = Duration::from_millis(7500);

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
    /// the app can stop it / run it again after a failure
    pub cancellable: bool,
    pub retryable: bool,
    /// asked to stop, not ended yet
    pub stopping: bool,
    /// the publisher's connection and its name for the job (for `request`)
    pub id: (u64, String),
    /// shown at once (a timer, a recording), not only when it takes a while
    always: bool,
    revealed: bool,
    since: Instant,
    renewed: Instant,
}

impl Job {
    /// Whether to show it now
    fn reveal(&self) -> bool {
        if self.revealed || self.always || self.outcome.as_deref() == Some("failed") {
            return true;
        }
        let ran = self.since.elapsed();
        if self.outcome.is_some() || ran < REVEAL_AFTER {
            return false;
        }
        ran >= REVEAL_ANYWAY
            || match self.progress {
                Some((done, total)) if done >= total => false,
                Some((done, total)) if done > 0 => ran.as_secs_f64() * (total - done) as f64 / done as f64 >= REVEAL_REMAINING,
                _ => true,
            }
    }

    fn can_retry(&self) -> bool {
        self.retryable && self.outcome.as_deref() == Some("failed")
    }
}

static JOBS: Mutex<BTreeMap<(u64, String), Job>> = Mutex::new(BTreeMap::new());
/// The publishers' connections (requests go to them)
static CLIENTS: Mutex<BTreeMap<u64, Arc<Mutex<UnixStream>>>> = Mutex::new(BTreeMap::new());
static REVISION: AtomicU64 = AtomicU64::new(1);
static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

/// The jobs to show now (expired and long-finished ones dropped)
pub fn jobs() -> Vec<Job> {
    let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    map.retain(|_, j| match &j.outcome {
        Some(_) if j.can_retry() => j.renewed.elapsed() < RETRY_HOLD,
        Some(_) => j.renewed.elapsed() < LINGER,
        None => j.renewed.elapsed() < LEASE,
    });
    for j in map.values_mut() {
        j.revealed = j.reveal();
    }
    map.values().filter(|j| j.revealed).cloned().collect()
}

/// Whether any job runs, shown or not yet (the shell looks again in a second)
pub fn any() -> bool {
    !JOBS.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
}

/// Ask the app to stop a job, or to run a failed one again; it reports what came of it itself
pub fn request(id: &(u64, String), retry: bool) {
    {
        let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
        match map.get_mut(id) {
            Some(j) if retry && j.can_retry() => j.retryable = false,
            Some(j) if !retry && j.cancellable && j.outcome.is_none() && !j.stopping => j.stopping = true,
            _ => return,
        }
    }
    let Some(client) = CLIENTS.lock().unwrap_or_else(PoisonError::into_inner).get(&id.0).cloned() else { return };
    let frame = json!({ "op": if retry { "retry" } else { "cancel" }, "job": id.1 });
    // (a write may wait up to its deadline: not on the shell's thread)
    let _ = std::thread::Builder::new().name("activity-request".into()).spawn(move || send(&client, &frame));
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

fn send(s: &Mutex<UnixStream>, v: &Value) -> bool {
    let mut line = v.to_string();
    line.push('\n');
    s.lock().unwrap_or_else(PoisonError::into_inner).write_all(line.as_bytes()).is_ok()
}

fn ack(s: &Mutex<UnixStream>, changed: bool) -> bool {
    let revision = if changed { REVISION.fetch_add(1, Ordering::Relaxed) + 1 } else { REVISION.load(Ordering::Relaxed) };
    send(s, &json!({ "op": "ack", "revision": revision, "changed": changed }))
}

fn error(s: &Mutex<UnixStream>, code: &str) -> bool {
    send(s, &json!({ "op": "error", "code": code }))
}

/// A work record from a publisher (the protocol's validation, kept to what matters here)
fn work(conn: u64, app_id: &str, w: &Value) -> Option<(String, Job)> {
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
        Job {
            app_id: app_id.to_owned(),
            label: label.to_owned(),
            detail: detail.to_owned(),
            paused,
            progress,
            outcome: None,
            cancellable: w["cancellable"] == true,
            retryable: w["retryable"] == true,
            stopping: false,
            id: (conn, key.to_owned()),
            always: w["visibility"] == "always",
            revealed: false,
            since: Instant::now(),
            renewed: Instant::now(),
        },
    ))
}

fn client(s: UnixStream) {
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_read_timeout(Some(LEASE + Duration::from_secs(30)));
    let conn = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
    let Ok(read) = s.try_clone() else { return };
    let s = Arc::new(Mutex::new(s));
    CLIENTS.lock().unwrap_or_else(PoisonError::into_inner).insert(conn, s.clone());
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
            let _ = error(&s, "invalid_command");
            break;
        };
        let ok = match v["op"].as_str().unwrap_or("") {
            "publish" if app_id.is_empty() => {
                let id = v["app_id"].as_str().unwrap_or("");
                if v["version"] != 1 || id.is_empty() || id.len() > 128 || !id.contains('.') {
                    let _ = error(&s, "invalid_hello");
                    break;
                }
                app_id = id.to_owned();
                send(&s, &json!({ "op": "ready", "version": 1, "lease_ms": 90000, "heartbeat_ms": 30000, "rate_per_second": 4, "burst": 8 }))
            }
            // (watching from the shell itself needs no socket: nothing to subscribe to here)
            _ if app_id.is_empty() => {
                let _ = error(&s, "invalid_hello");
                break;
            }
            "upsert" | "batch" => {
                let works: Vec<&Value> = match v["op"].as_str() {
                    Some("batch") => v["works"].as_array().map(|a| a.iter().take(16).collect()).unwrap_or_default(),
                    _ => vec![&v["work"]],
                };
                let parsed: Option<Vec<(String, Job)>> = works.iter().map(|w| work(conn, &app_id, w)).collect();
                match parsed {
                    None => error(&s, "invalid_work"),
                    Some(list) => {
                        let mut map = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
                        if map.len() + list.len() > MAX_JOBS && list.iter().any(|(k, _)| !map.contains_key(&(conn, k.clone()))) {
                            drop(map);
                            error(&s, "job_limit")
                        } else {
                            let mut changed = false;
                            for (k, mut j) in list {
                                let old = map.get(&(conn, k.clone()));
                                if let Some(o) = old {
                                    (j.since, j.revealed, j.stopping) = (o.since, o.revealed, o.stopping);
                                }
                                if old.is_some_and(|o| o.outcome.is_some()) {
                                    continue;
                                }
                                changed |= old.is_none_or(|o| o.label != j.label || o.detail != j.detail || o.paused != j.paused || o.progress != j.progress || o.cancellable != j.cancellable);
                                map.insert((conn, k), j);
                            }
                            drop(map);
                            ack(&s, changed)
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
                ack(&s, false)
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
                if found { ack(&s, true) } else { error(&s, "unknown_job") }
            }
            "remove" => {
                let key = v["job"].as_str().unwrap_or("").to_owned();
                let removed = JOBS.lock().unwrap_or_else(PoisonError::into_inner).remove(&(conn, key)).is_some();
                ack(&s, removed)
            }
            _ => {
                let _ = error(&s, "invalid_command");
                break;
            }
        };
        if !ok {
            break;
        }
    }
    // a publisher gone: its jobs go with it
    CLIENTS.lock().unwrap_or_else(PoisonError::into_inner).remove(&conn);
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
                (None, _, _) if j.stopping => "Stopping".to_owned(),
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
            let ask = if j.can_retry() {
                Some(("Try again", true))
            } else {
                (j.cancellable && j.outcome.is_none() && !j.stopping).then_some(("Cancel", false))
            };
            if let Some((label, retry)) = ask {
                card = card.push(enz_button(label, Message::ActivityRequest(j.id.clone(), retry)).kind(ButtonKind::Quiet).size(ButtonSize::Sm).into_element());
            }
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
        assert_eq!(work(1, "dev.enzim.Files", &ok).map(|j| j.1.progress), Some(Some((1, 4))));
        assert!(work(1, "a.b", &json!({ "job": "x", "label": "L", "state": "done" })).is_none());
        assert!(work(1, "a.b", &json!({ "job": "bad key!", "label": "L", "state": "running" })).is_none());
        assert!(work(1, "a.b", &json!({ "job": "x", "label": "L", "state": "running", "progress": { "done": 5, "total": 4 } })).is_none());
    }

    #[test]
    fn quick_work_stays_quiet() {
        let w = json!({ "job": "x", "label": "L", "state": "running" });
        let ago = |ms| Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
        let mut j = work(1, "a.b", &w).unwrap().1;
        assert!(!j.reveal());
        j.since = ago(3000);
        assert!(j.reveal());
        // nearly done: not worth showing, unless it hangs there
        j.progress = Some((95, 100));
        assert!(!j.reveal());
        j.progress = Some((100, 100));
        assert!(!j.reveal());
        j.since = ago(8000);
        assert!(j.reveal());
        // ended before it was ever shown: only a failure shows
        j.outcome = Some("succeeded".into());
        assert!(!j.reveal());
        j.outcome = Some("failed".into());
        assert!(j.reveal());
        let timer = json!({ "job": "x", "label": "L", "state": "running", "visibility": "always" });
        assert!(work(1, "a.b", &timer).unwrap().1.reveal());
    }

    #[test]
    fn requests_reach_the_app() {
        let (app, shell) = UnixStream::pair().unwrap();
        app.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        std::thread::spawn(move || client(shell));
        let mut lines = BufReader::new(app.try_clone().unwrap());
        let mut say = |v: Value| {
            (&app).write_all(format!("{v}\n").as_bytes()).unwrap();
            let mut l = String::new();
            lines.read_line(&mut l).unwrap();
            serde_json::from_str::<Value>(&l).unwrap()
        };
        assert_eq!(say(json!({ "op": "publish", "version": 1, "app_id": "a.requests" }))["op"], "ready");
        let job = json!({ "job": "x", "label": "L", "state": "running", "visibility": "always", "cancellable": true, "retryable": true });
        assert_eq!(say(json!({ "op": "batch", "works": [job] }))["op"], "ack");
        let shown = || jobs().into_iter().find(|j| j.app_id == "a.requests").unwrap();
        request(&shown().id, false);
        assert!(shown().stopping);
        // the pushed frame comes first, then the heartbeat's ack
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(say(json!({ "op": "heartbeat" })), json!({ "op": "cancel", "job": "x" }));
        assert_eq!(say(json!({ "op": "finish", "job": "x", "outcome": "failed" }))["op"], "ack");
    }
}
