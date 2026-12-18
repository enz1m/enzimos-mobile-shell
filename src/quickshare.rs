//! Quick Share with Android phones (their own nearby sharing): the shell keeps `enzimos-quickshare`
//! (services/enzimos-quickshare, a GPL-3.0 program of its own) running while it is on. Android phones
//! on the same network see this phone in their share sheet; each transfer waits for Accept here,
//! its PIN shown to compare. The share sheet offers the Android phones it sees. A failure there
//! costs Quick Share only.

use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::*;

const SERVICE: &str = "/usr/local/bin/enzimos-quickshare";
const CONTROL: &str = "/tmp/enzimos-quickshare/control.sock";

static CHILD: Mutex<Option<(std::process::Child, Instant, u32)>> = Mutex::new(None);

/// The shell's notification for a transfer offered (Accept / Decline) and its outcome
pub const QS_NOTIF: u32 = crate::screenshot::SHELL_NOTIF_BASE + 11;

/// Off: this file exists (Settings and the shell are separate processes)
fn off_flag() -> std::path::PathBuf {
    crate::paths::home().join(".local/state/enzimos-mobile/quickshare-off")
}

pub fn enabled() -> bool {
    !off_flag().exists()
}

/// Keep the service running while Quick Share is on (the shell's tick)
pub fn ensure() {
    if enabled() {
        crate::link::supervise(&CHILD, SERVICE, CONTROL, "/tmp/enzimos-quickshare.log");
    }
}

fn request(req: Value) -> Option<Value> {
    crate::link::request_at(CONTROL, req)
}

/// Turn Quick Share on or off (off ends the service: nothing is visible to other phones)
pub fn set_enabled(on: bool) {
    let flag = off_flag();
    if on {
        let _ = std::fs::remove_file(flag);
    } else {
        if let Some(d) = flag.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(flag, b"");
        let _ = request(json!({ "cmd": "quit" }));
    }
}

/// Android phones seen: (id, name)
pub fn peers(status: &Option<Value>) -> Vec<(String, String)> {
    status
        .as_ref()
        .and_then(|s| s["peers"].as_array())
        .map(|a| a.iter().filter_map(|p| Some((p["id"].as_str()?.to_owned(), p["name"].as_str().unwrap_or("Android phone").to_owned()))).collect())
        .unwrap_or_default()
}

/// Look for Android phones (while the share sheet is open), with the Bluetooth signal that wakes
/// their Quick Share (an Android phone shows itself on the network only after it)
pub fn discover(on: bool) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                let _ = request(json!({ "cmd": "discover", "on": on }));
                let _ = bridge::service(json!({ "op": "nearby.wake", "on": on }), Duration::from_secs(4));
            })
            .await
        },
        |_| Message::Noop,
    )
}

/// The service's status, for the shell (incoming offers) and the open share sheet (peers)
pub fn status_task() -> Task<Message> {
    if !enabled() || std::os::unix::net::UnixStream::connect(CONTROL).is_err() {
        return Task::none();
    }
    Task::perform(
        async { tokio::task::spawn_blocking(|| request(json!({ "cmd": "status" }))).await.ok().flatten() },
        |v| Message::QuickShare(QsMsg::Status(v)),
    )
}

/// Files to an Android phone seen
pub fn send(to: String, paths: Vec<String>) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || match request(json!({ "cmd": "send", "to": to, "paths": paths })) {
                Some(v) if v["ok"] == true => None,
                Some(v) => Some(v["error"].as_str().unwrap_or("Quick Share said no").to_owned()),
                None => Some("Quick Share isn't running".to_owned()),
            })
            .await
            .ok()
            .flatten()
        },
        |e| Message::QuickShare(QsMsg::Sent(e)),
    )
}

#[derive(Debug, Clone)]
pub enum QsMsg {
    /// a look at the service now
    Refresh,
    Status(Option<Value>),
    /// accept / decline the offer shown (its id)
    Answer(bool),
    /// a send that didn't start (why)
    Sent(Option<String>),
    /// Settings: on / off
    Enable(bool),
}

/// The offer shown, and the outcomes already told about
#[derive(Default)]
pub struct QsState {
    pub offer: Option<String>,
    pub told: std::collections::HashSet<String>,
    /// discovery is on for the open share sheet
    pub discovering: bool,
}

impl PhoneShell {
    pub(crate) fn update_quickshare(&mut self, m: QsMsg) -> Task<Message> {
        match m {
            QsMsg::Refresh => status_task(),
            QsMsg::Status(v) => {
                if let Some(s) = self.share.as_mut() {
                    s.android_nearby = peers(&v);
                }
                let transfers = v.as_ref().and_then(|v| v["transfers"].as_array().cloned()).unwrap_or_default();
                let mut tasks = Vec::new();
                for t in transfers.iter().filter(|t| t["direction"] == "in") {
                    let id = t["id"].as_str().unwrap_or("").to_owned();
                    let state = t["state"].as_str().unwrap_or("").to_owned();
                    // (each offer and outcome once)
                    let key = format!("{id}|{state}");
                    if !self.quickshare.told.insert(key) {
                        continue;
                    }
                    let from = t["from"].as_str().filter(|f| !f.is_empty()).unwrap_or("An Android phone").to_owned();
                    let names: Vec<String> = t["files"].as_array().map(|a| a.iter().filter_map(|f| f.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    let what = match (names.len(), t["text"].as_str()) {
                        (0, Some(text)) => text.to_owned(),
                        (1, _) => names[0].clone(),
                        (n, _) => format!("{n} files"),
                    };
                    match state.as_str() {
                        "asking" => {
                            self.quickshare.offer = Some(id);
                            let pin = t["pin"].as_str().map(|p| format!(" · PIN {p}")).unwrap_or_default();
                            tasks.push(self.post_shell_notification(
                                QS_NOTIF,
                                "Quick Share",
                                "download",
                                format!("{from} wants to send you {}", if names.len() == 1 { "a file" } else { "files" }),
                                format!("{what}{pin}"),
                                &[("accept", "Accept"), ("decline", "Decline")],
                            ));
                        }
                        "done" => tasks.push(self.post_shell_notification(QS_NOTIF, "Quick Share", "download", format!("From {from}"), format!("{what} · saved in Downloads"), &[])),
                        "failed" | "cancelled" if self.quickshare.offer.as_deref() == Some(id.as_str()) || self.linux_notifications.iter().any(|n| n.id == QS_NOTIF) => {
                            tasks.push(self.post_shell_notification(QS_NOTIF, "Quick Share", "download", format!("From {from}"), "The transfer didn't finish".into(), &[]))
                        }
                        _ => {}
                    }
                }
                // (the told list stays small)
                if self.quickshare.told.len() > 200 {
                    self.quickshare.told.clear();
                }
                Task::batch(tasks)
            }
            QsMsg::Answer(accept) => {
                self.linux_notifications.retain(|n| n.id != QS_NOTIF);
                let Some(id) = self.quickshare.offer.take() else { return Task::none() };
                Task::perform(
                    async move { tokio::task::spawn_blocking(move || request(json!({ "cmd": "answer", "id": id, "accept": accept }))).await.ok().flatten() },
                    |_| Message::Noop,
                )
            }
            QsMsg::Sent(e) => {
                if let Some(e) = e {
                    self.status_toast = Some(e);
                }
                Task::none()
            }
            QsMsg::Enable(on) => {
                set_enabled(on);
                Task::none()
            }
        }
    }

    /// The shell's tick: incoming offers, and discovery only while the share sheet is open
    pub(crate) fn quickshare_tick(&mut self) -> Task<Message> {
        ensure();
        let open = self.share.is_some() && enabled();
        let toggle = if open != self.quickshare.discovering {
            self.quickshare.discovering = open;
            discover(open)
        } else {
            Task::none()
        };
        Task::batch([toggle, status_task()])
    }
}
