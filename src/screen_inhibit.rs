//! Keeping the screen on while an app asks (a video playing, a presentation): the screen stays on
//! as long as any inhibitor holds, and goes back to its timeout when the last one lets go.
//!
//! Three ways in, each released when its app goes:
//! - `org.freedesktop.ScreenSaver` (Inhibit / UnInhibit) on the shell's session bus, where the apps
//!   are: a caller leaving the bus drops its inhibitors
//! - the Inhibit portal (portal.rs; xdg-desktop-portal closes the request when its app exits)
//! - the browser, on a bus of its own: its relay holds a connection to the link socket
//!   (link_socket.rs) for as long as it inhibits

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use futures::StreamExt;

use crate::bridge::{self, BridgeCommand};

/// Who holds the screen on: key → what it said (for the log)
static HOLDS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// What the phone was last told
static ON: Mutex<bool> = Mutex::new(false);
static NEXT_COOKIE: AtomicU32 = AtomicU32::new(1);

/// `key` keeps the screen on
pub fn hold(key: String, why: String) {
    if let Ok(mut h) = HOLDS.lock() {
        h.get_or_insert_with(HashMap::new).insert(key, why);
    }
    apply();
}

/// `key` lets go
pub fn release(key: &str) {
    if let Ok(mut h) = HOLDS.lock() {
        h.get_or_insert_with(HashMap::new).remove(key);
    }
    apply();
}

/// Every hold whose key starts with `prefix` lets go (a caller that left the bus)
fn release_prefix(prefix: &str) {
    if let Ok(mut h) = HOLDS.lock() {
        h.get_or_insert_with(HashMap::new).retain(|k, _| !k.starts_with(prefix));
    }
    apply();
}

fn apply() {
    let on = HOLDS.lock().map(|h| h.as_ref().is_some_and(|m| !m.is_empty())).unwrap_or(false);
    if let Ok(mut last) = ON.lock()
        && *last != on
    {
        *last = on;
        log::info!("screen kept on: {on}");
        bridge::send_command(&BridgeCommand::KeepScreenOn { on });
    }
}

/// `org.freedesktop.ScreenSaver`: what GTK, Qt, SDL, mpv and GStreamer apps call to keep the screen on
struct ScreenSaver;

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl ScreenSaver {
    fn inhibit(&self, application_name: &str, reason_for_inhibit: &str, #[zbus(header)] hdr: zbus::message::Header<'_>) -> u32 {
        let cookie = NEXT_COOKIE.fetch_add(1, Ordering::Relaxed);
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        hold(format!("ss:{sender}:{cookie}"), format!("{application_name}: {reason_for_inhibit}"));
        cookie
    }

    fn un_inhibit(&self, cookie: u32, #[zbus(header)] hdr: zbus::message::Header<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        release(&format!("ss:{sender}:{cookie}"));
    }
}

/// Serve `org.freedesktop.ScreenSaver` on the shell's session bus for the shell's lifetime (it
/// sends nothing to the UI: the bridge is told directly)
pub fn subscription() -> iced::Subscription<crate::portal::PortalNote> {
    iced::Subscription::run(|| iced::stream::channel(1, |_out: iced::futures::channel::mpsc::Sender<crate::portal::PortalNote>| async move {
        crate::notifications::ensure_session_dbus();
        let conn = loop {
            let built = async {
                zbus::connection::Builder::session()?
                    .name("org.freedesktop.ScreenSaver")?
                    .serve_at("/org/freedesktop/ScreenSaver", ScreenSaver)?
                    .serve_at("/ScreenSaver", ScreenSaver)?
                    .build()
                    .await
            }
            .await;
            match built {
                Ok(c) => break c,
                Err(e) => {
                    eprintln!("[screen] ScreenSaver not served yet: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            }
        };
        // a caller that leaves the bus (quit, crashed) lets go of what it held
        let Ok(dbus) = zbus::fdo::DBusProxy::new(&conn).await else { return std::future::pending::<()>().await };
        let Ok(mut changes) = dbus.receive_name_owner_changed().await else { return std::future::pending::<()>().await };
        while let Some(change) = changes.next().await {
            if let Ok(args) = change.args()
                && args.new_owner().is_none()
                && args.name().starts_with(':')
            {
                release_prefix(&format!("ss:{}:", args.name()));
            }
        }
        std::future::pending::<()>().await;
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_and_releases() {
        hold("a".into(), String::new());
        hold("ss:x:1".into(), String::new());
        release("a");
        assert!(HOLDS.lock().unwrap().as_ref().unwrap().contains_key("ss:x:1"));
        release_prefix("ss:x:");
        assert!(HOLDS.lock().unwrap().as_ref().unwrap().is_empty());
    }
}
