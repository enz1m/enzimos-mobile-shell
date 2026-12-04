//! The apps' (Phone, Messages, Contacts widget) way to the phone: the `org.enzim.Phone`
//! service (crate `enzim_phone`, provided by enzim-phoned), like any third-party app would.
//! Only the system UI (lock screen, in-call screen, Settings, Control Center) still talks
//! to the compositor bridge directly.
//!
//! Results come back in the shapes the views already use (`bridge::SmsEntry`, …).

use enzim_phone::{CallsProxy, ContactsProxy, DEFAULT_SIM, MessagesProxy, MultimediaMessagesProxy, SimsProxy};
use futures::StreamExt;
use iced::Subscription;
use iced::futures::SinkExt;
use tokio::sync::OnceCell;

use crate::bridge::{CallLogEntry, ContactEntry, SimEntry, SmsEntry};

static CONN: OnceCell<zbus::Connection> = OnceCell::const_new();

async fn conn() -> Option<zbus::Connection> {
    CONN.get_or_try_init(|| async {
        crate::notifications::ensure_session_dbus();
        zbus::Connection::session().await
    })
    .await
    .map_err(|e| log::warn!("phone service: no session bus: {e}"))
    .ok()
    .cloned()
}

fn sim(sub_id: Option<i32>) -> i32 {
    sub_id.unwrap_or(DEFAULT_SIM)
}

fn warn<T>(what: &str, r: zbus::Result<T>) -> Option<T> {
    r.map_err(|e| log::warn!("phone service: {what}: {e}")).ok()
}

pub async fn messages() -> Vec<SmsEntry> {
    let Some(c) = conn().await else { return Vec::new() };
    // Texts and picture messages (API 1.2); an older service: texts only
    if let Ok(p) = MultimediaMessagesProxy::new(&c).await
        && let Ok(all) = p.list_all().await
    {
        return all
            .into_iter()
            .map(|m| {
                let mut body = m.body;
                let pics = m.attachments.iter().filter(|a| a.mime.starts_with("image/")).count();
                let other = m.attachments.len() - pics;
                let mut tags = Vec::new();
                match pics {
                    0 => {}
                    1 => tags.push("📷 Photo".to_owned()),
                    n => tags.push(format!("📷 {n} photos")),
                }
                if other > 0 {
                    tags.push(format!("📎 {other} attachment{}", if other == 1 { "" } else { "s" }));
                }
                if m.status == "failed" {
                    tags.push("⚠ Not sent".to_owned());
                }
                if !tags.is_empty() {
                    body = if body.is_empty() { tags.join(" · ") } else { format!("{} · {body}", tags.join(" · ")) };
                }
                SmsEntry { address: m.address, body, date: m.timestamp_ms.to_string(), incoming: m.incoming }
            })
            .collect();
    }
    let Some(p) = warn("messages", MessagesProxy::new(&c).await) else { return Vec::new() };
    warn("messages", p.list().await)
        .unwrap_or_default()
        .into_iter()
        .map(|m| SmsEntry { address: m.address, body: m.body, date: m.timestamp_ms.to_string(), incoming: m.incoming })
        .collect()
}

pub async fn sims() -> Vec<SimEntry> {
    let Some(c) = conn().await else { return Vec::new() };
    let Some(p) = warn("sims", SimsProxy::new(&c).await) else { return Vec::new() };
    warn("sims", p.list().await)
        .unwrap_or_default()
        .into_iter()
        .map(|s| SimEntry { sub_id: s.id, name: s.name, slot: s.slot, default_sms: s.default_for_messages })
        .collect()
}

pub async fn contacts() -> Vec<ContactEntry> {
    let Some(c) = conn().await else { return Vec::new() };
    let Some(p) = warn("contacts", ContactsProxy::new(&c).await) else { return Vec::new() };
    warn("contacts", p.list().await)
        .unwrap_or_default()
        .into_iter()
        .map(|c| ContactEntry { name: c.name, number: c.number })
        .collect()
}

pub async fn call_history() -> Vec<CallLogEntry> {
    let Some(c) = conn().await else { return Vec::new() };
    let Some(p) = warn("history", CallsProxy::new(&c).await) else { return Vec::new() };
    warn("history", p.history_detailed().await)
        .unwrap_or_default()
        .into_iter()
        .map(|r| CallLogEntry {
            call_type: match r.kind.as_str() {
                "incoming" => "Incoming",
                "outgoing" => "Outgoing",
                "missed" => "Missed",
                "rejected" => "Declined",
                "blocked" => "Blocked",
                "voicemail" => "Voicemail",
                _ => "Call",
            }
            .to_owned(),
            // no number: withheld / unknown caller (the API has no presentation field)
            presentation: if r.number.trim().is_empty() { 2 } else { 1 },
            number: r.number,
            name: r.name,
            date: r.timestamp_ms.to_string(),
            duration: r.duration_s.to_string(),
            app: r.app,
            app_package: r.app_package,
        })
        .collect()
}

pub async fn send_message(address: String, body: String, sub_id: Option<i32>) {
    let Some(c) = conn().await else { return };
    if let Some(p) = warn("send", MessagesProxy::new(&c).await) {
        warn("send", p.send(&address, &body, sim(sub_id)).await);
    }
}

/// A picture message (the share sheet): `files` go along; Err says why it didn't go
pub async fn send_picture_message(address: String, body: String, files: Vec<String>, sub_id: Option<i32>) -> Result<(), String> {
    let c = conn().await.ok_or("no phone service")?;
    let p = MultimediaMessagesProxy::new(&c).await.map_err(|e| e.to_string())?;
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    p.send(vec![address.as_str()], &body, "", files, sim(sub_id)).await.map_err(|e| e.to_string())
}

/// A text (the share sheet's text): Err says why it didn't go
pub async fn send_text(address: String, body: String, sub_id: Option<i32>) -> Result<(), String> {
    let c = conn().await.ok_or("no phone service")?;
    let p = MessagesProxy::new(&c).await.map_err(|e| e.to_string())?;
    p.send(&address, &body, sim(sub_id)).await.map_err(|e| e.to_string())
}

/// The microphone as a pipe of s16le PCM (the phone service records only while it's open)
pub async fn open_microphone(rate: u32, channels: u32, mode: &str) -> Result<std::os::fd::OwnedFd, String> {
    let c = conn().await.ok_or("no phone service")?;
    let p = enzim_phone::MicrophoneProxy::new(&c).await.map_err(|e| e.to_string())?;
    let (fd, _, _, _) = p.open_stream_with_mode(rate, channels, mode).await.map_err(|e| e.to_string())?;
    Ok(fd.into())
}

/// The Android apps a share of type `mime` can go to (JSON array, see `AndroidApps.ShareTargets`)
pub async fn android_share_targets(mime: String, multiple: bool) -> String {
    let Some(c) = conn().await else { return "[]".into() };
    let Some(p) = warn("share targets", enzim_phone::AndroidAppsProxy::new(&c).await) else { return "[]".into() };
    warn("share targets", p.share_targets(&mime, multiple).await).unwrap_or_else(|| "[]".into())
}

pub async fn mark_read(address: String) {
    let Some(c) = conn().await else { return };
    if let Some(p) = warn("mark read", MessagesProxy::new(&c).await) {
        warn("mark read", p.mark_read(&address).await);
    }
}

pub async fn dial(number: String, sub_id: Option<i32>) {
    let Some(c) = conn().await else { return };
    if let Some(p) = warn("dial", CallsProxy::new(&c).await) {
        warn("dial", p.dial(&number, sim(sub_id)).await);
    }
}

/// `Messages.Changed`: a text arrived or was sent (the Messages app reloads)
pub fn messages_changed() -> Subscription<()> {
    Subscription::run(|| {
        iced::stream::channel(4, |mut out: iced::futures::channel::mpsc::Sender<()>| async move {
            loop {
                if let Some(c) = conn().await
                    && let Ok(p) = MessagesProxy::new(&c).await
                    && let Ok(mut s) = p.receive_changed().await
                {
                    while s.next().await.is_some() {
                        if out.send(()).await.is_err() {
                            return;
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        })
    })
}

/// Settings → App permissions: every remembered answer
pub async fn permissions() -> Vec<enzim_phone::PermissionEntry> {
    let Some(c) = conn().await else { return Vec::new() };
    let Some(p) = warn("permissions", enzim_phone::PermissionsProxy::new(&c).await) else { return Vec::new() };
    warn("permissions", p.list().await).unwrap_or_default()
}

pub async fn set_permission(app_id: String, category: String, allowed: bool) {
    let Some(c) = conn().await else { return };
    if let Some(p) = warn("permissions", enzim_phone::PermissionsProxy::new(&c).await) {
        warn("permissions", p.set(&app_id, &category, allowed).await);
    }
}

pub async fn forget_permission(app_id: String, category: String) {
    let Some(c) = conn().await else { return };
    if let Some(p) = warn("permissions", enzim_phone::PermissionsProxy::new(&c).await) {
        warn("permissions", p.forget(&app_id, &category).await);
    }
}

/// Start the phone service early (D-Bus activation): it watches PulseAudio, so the microphone
/// turns on when a Linux app records, and asks the user first
pub async fn wake_service() {
    if let Some(c) = conn().await
        && let Ok(p) = enzim_phone::PhoneProxy::new(&c).await
    {
        let _ = p.version().await;
    }
}
