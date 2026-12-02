//! Desktop mode: notifications that would show a banner on the phone also go to the desktop
//! session's notification server (mako, on the desktop session's bus), whose banners show on the
//! monitor. The phone's own screen shows only the desktop-mode card meanwhile, so without this a
//! message arrived unseen. The bus exists only while a desktop session runs
//! (desktop/displaylink/desktop-session.sh); nothing is sent otherwise.
//!
//! A click on a banner opens what a tap on the phone's banner opens (the app, at the notification
//! for Android ones): each banner carries a "default" action, and the server's `ActionInvoked`
//! comes back through [`clicks`].

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::sync::{Mutex, OnceLock};

use futures::{SinkExt, StreamExt};
use iced::Subscription;
use iced::futures::Stream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The desktop session's bus, as the chroot sees it
const BUS: &str = "/androidcache/hypr-run/bus";

/// What a click on a desktop banner opens (as the phone's banner would)
#[derive(Debug, Clone)]
pub enum Open {
    /// An Android notification: its key and app (`AndroidMsg::NotifTap`)
    Android { key: String, app: String },
    /// A Linux app's notification: its app name (`Message::OpenNotificationApp`)
    Linux { app: String },
}

struct Note {
    app: String,
    summary: String,
    body: String,
    open: Option<Open>,
}

static TX: OnceLock<UnboundedSender<Note>> = OnceLock::new();
/// Where clicks go: the shell's subscription, once it runs
static CLICKS: Mutex<Option<UnboundedSender<Open>>> = Mutex::new(None);

/// Show `summary` / `body` from `app` on the desktop, if a desktop session runs; a click on it
/// opens `open`
pub(crate) fn forward(app: &str, summary: &str, body: &str, open: Option<Open>) {
    if !std::path::Path::new(BUS).exists() {
        return;
    }
    let tx = TX.get_or_init(|| {
        let (tx, rx) = unbounded_channel::<Note>();
        let _ = std::thread::Builder::new().name("desktop-notify".into()).spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            rt.block_on(run(rx));
        });
        tx
    });
    let _ = tx.send(Note { app: app.to_owned(), summary: summary.to_owned(), body: body.to_owned(), open });
}

/// Clicks on the desktop's banners, for the shell to open
pub fn clicks() -> Subscription<Open> {
    Subscription::run(click_stream)
}

fn click_stream() -> impl Stream<Item = Open> {
    iced::stream::channel(8, |mut output: futures::channel::mpsc::Sender<Open>| async move {
        let (tx, mut rx) = unbounded_channel::<Open>();
        if let Ok(mut clicks) = CLICKS.lock() {
            *clicks = Some(tx);
        }
        while let Some(open) = rx.recv().await {
            let _ = output.send(open).await;
        }
    })
}

/// The desktop session's bus: one connection while the same session runs (a new session makes a
/// new bus socket), with the server's ActionInvoked / NotificationClosed signals
struct Desktop {
    conn: zbus::Connection,
    socket: u64,
    signals: zbus::MessageStream,
}

async fn connect() -> zbus::Result<Desktop> {
    let socket = std::fs::metadata(BUS).map(|m| m.ino()).unwrap_or(0);
    let conn = zbus::connection::Builder::address(format!("unix:path={BUS}").as_str())?.build().await?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.Notifications")?
        .path("/org/freedesktop/Notifications")?
        .build();
    let signals = zbus::MessageStream::for_match_rule(rule, &conn, Some(16)).await?;
    Ok(Desktop { conn, socket, signals })
}

async fn run(mut rx: UnboundedReceiver<Note>) {
    let mut desktop: Option<Desktop> = None;
    // the banners still up that open something, by the server's id
    let mut opens: HashMap<u32, Open> = HashMap::new();
    loop {
        let signal = async {
            match desktop.as_mut() {
                Some(d) => d.signals.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            note = rx.recv() => {
                let Some(note) = note else { return };
                let socket = std::fs::metadata(BUS).map(|m| m.ino()).unwrap_or(0);
                if desktop.as_ref().is_none_or(|d| d.socket != socket) {
                    opens.clear();
                    desktop = match connect().await {
                        Ok(d) => Some(d),
                        Err(e) => {
                            log::warn!("desktop notification: {e}");
                            None
                        }
                    };
                }
                let Some(d) = desktop.as_ref() else { continue };
                match post(&d.conn, &note).await {
                    Ok(id) => {
                        if let Some(open) = note.open {
                            // (a long session: forget the oldest rather than grow)
                            if opens.len() >= 64 {
                                opens.clear();
                            }
                            opens.insert(id, open);
                        }
                    }
                    Err(e) => {
                        log::warn!("desktop notification: {e}");
                        desktop = None;
                    }
                }
            }
            msg = signal => {
                let Some(Ok(msg)) = msg else {
                    // the session went: connect again with the next notification
                    desktop = None;
                    continue;
                };
                let header = msg.header();
                match header.member().map(|m| m.as_str()) {
                    Some("ActionInvoked") => {
                        if let Ok((id, _action)) = msg.body().deserialize::<(u32, String)>() {
                            let open = opens.remove(&id);
                            let tx = CLICKS.lock().ok().and_then(|c| c.clone());
                            if let (Some(open), Some(tx)) = (open, tx) {
                                let _ = tx.send(open);
                            }
                        }
                    }
                    Some("NotificationClosed") => {
                        if let Ok((id, _reason)) = msg.body().deserialize::<(u32, u32)>() {
                            opens.remove(&id);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Post one banner; the server's id for it
async fn post(conn: &zbus::Connection, note: &Note) -> zbus::Result<u32> {
    let hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    // "default" is what a click on the banner invokes
    let actions: Vec<&str> = if note.open.is_some() { vec!["default", "Open"] } else { Vec::new() };
    let reply = conn
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(note.app.as_str(), 0u32, "", note.summary.as_str(), note.body.as_str(), actions, hints, -1i32),
        )
        .await?;
    reply.body().deserialize::<u32>()
}
