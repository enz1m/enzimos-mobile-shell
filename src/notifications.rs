use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use futures::Stream;
use iced::Subscription;
use tokio::sync::mpsc;
use zbus::zvariant::OwnedValue;

pub const DBUS_SOCKET_PATH: &str = "/tmp/enzimos-mobile-dbus.sock";
pub const DBUS_ADDRESS: &str = "unix:path=/tmp/enzimos-mobile-dbus.sock";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LinuxNotification {
    pub id: u32,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub timestamp_secs: u64,
    /// (action key, label) pairs; "default" = tapping the notification
    pub actions: Vec<(String, String)>,
    /// The sender's `desktop-entry` hint (its .desktop id without the suffix): finds its icon
    /// for the app badge
    pub desktop_entry: Option<String>,
    pub category: Option<String>,
    pub urgency: Option<u8>,
    #[serde(default)]
    pub progress: Option<u8>,
    pub transient: bool,
    pub expires_ms: Option<u64>,
    /// Unique connection names can repeat on a new bus, so check both before enabling actions.
    #[serde(default)]
    pub sender: Option<(String, String)>,
    #[serde(skip)]
    pub restored: bool,
}

impl LinuxNotification {
    pub fn actions_available(&self) -> bool {
        !self.restored || self.id == crate::system_view::UPDATE_NOTIF
    }

    pub fn is_quiet(&self) -> bool {
        self.urgency == Some(0)
    }

    pub fn expired(&self, now: u64) -> bool {
        self.expires_ms.is_some_and(|deadline| deadline <= now)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

static NEXT: AtomicU32 = AtomicU32::new(1);
static BROWSER_NEXT: AtomicU32 = AtomicU32::new(BROWSER_NOTIF_BASE);

pub fn next_ids() -> (u32, u32) {
    (NEXT.load(Ordering::Relaxed), BROWSER_NEXT.load(Ordering::Relaxed))
}

pub fn resume_ids(next: u32, browser: u32, cards: &[LinuxNotification]) {
    NEXT.fetch_max(next, Ordering::Relaxed);
    BROWSER_NEXT.fetch_max(browser, Ordering::Relaxed);
    for n in cards {
        if n.id < BROWSER_NOTIF_BASE {
            NEXT.fetch_max(n.id + 1, Ordering::Relaxed);
        } else if n.id < crate::screenshot::SHELL_NOTIF_BASE {
            BROWSER_NEXT.fetch_max(n.id + 1, Ordering::Relaxed);
        }
    }
}

/// Requests from the UI to the D-Bus server task
#[derive(Debug, Clone)]
pub enum NotifReply {
    /// org.freedesktop.Notifications.ActionInvoked
    Action(u32, String),
    /// NotificationClosed with reason (2 = dismissed by the user)
    Closed(u32, u32),
}

static REPLY_TX: std::sync::OnceLock<mpsc::UnboundedSender<NotifReply>> = std::sync::OnceLock::new();

/// Tell the sending app an action was chosen / its notification was dismissed
/// The sandboxed browser's notifications (website notifications, its downloads) come from its own
/// bus (`enzim-browser-launch` admits root to it); their ids start here, so a reply finds its bus
pub const BROWSER_NOTIF_BASE: u32 = 0x4000_0000;
static BROWSER_REPLY_TX: std::sync::Mutex<Option<mpsc::UnboundedSender<NotifReply>>> = std::sync::Mutex::new(None);

pub fn reply(r: NotifReply) {
    let id = match &r {
        NotifReply::Action(id, _) | NotifReply::Closed(id, _) => *id,
    };
    if (BROWSER_NOTIF_BASE..crate::screenshot::SHELL_NOTIF_BASE).contains(&id) {
        if let Some(tx) = BROWSER_REPLY_TX.lock().ok().and_then(|g| g.clone()) {
            let _ = tx.send(r);
        }
        return;
    }
    if let Some(tx) = REPLY_TX.get() {
        let _ = tx.send(r);
    }
}

/// The browser's "Add to Home screen": it only asks; the shell shows the request and nothing
/// lands on Home until the person accepts (every process of the browser's user can reach this bus)
struct WebShortcuts {
    tx: mpsc::UnboundedSender<LinuxNotifEvent>,
}

#[zbus::interface(name = "dev.enzim.Shell1.Web")]
impl WebShortcuts {
    fn add_to_home(&self, title: String, url: String, icon: String) -> bool {
        let Some(host) = web_host(&url) else { return false };
        // a name for a launcher entry: one line, printable, short
        let title: String = title.chars().filter(|c| !c.is_control()).take(48).collect();
        let title = if title.trim().is_empty() { host } else { title.trim().to_owned() };
        let icon = (!icon.is_empty() && icon.len() < 512).then_some(icon);
        self.tx.send(LinuxNotifEvent::WebShortcut { title, url, icon }).is_ok()
    }
}

/// The host of a plain web address (http / https, nothing unprintable, not too long), else None
pub(crate) fn web_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    if url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

async fn connected(conn: &zbus::Connection, tx: &mpsc::UnboundedSender<LinuxNotifEvent>) {
    if let Ok(proxy) = zbus::fdo::DBusProxy::new(conn).await
        && let Ok(names) = proxy.list_names().await
    {
        let names = names.into_iter().map(|name| name.to_string()).collect();
        let _ = tx.send(LinuxNotifEvent::Connected(conn.server_guid().to_string(), names));
    }
}

/// Serve org.freedesktop.Notifications on the browser's bus while it runs (a restarted browser has
/// a new bus: looked for again every 10 s)
async fn serve_browser_bus(tx: mpsc::UnboundedSender<LinuxNotifEvent>) {
    let path = "/org/freedesktop/Notifications";
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        let Some(address) = crate::music::browser_bus() else { continue };
        let server = NotificationServer { first: BROWSER_NOTIF_BASE, next_id: &BROWSER_NEXT, tx: tx.clone() };
        let shortcuts = WebShortcuts { tx: tx.clone() };
        let built = async {
            zbus::connection::Builder::address(address.as_str())?
                .name("org.freedesktop.Notifications")?
                .name("dev.enzim.Shell1")?
                .serve_at(path, server)?
                .serve_at("/dev/enzim/Shell1", shortcuts)?
                .build()
                .await
        };
        let conn = match built.await {
            Ok(conn) => conn,
            Err(e) => {
                log::warn!("browser notifications: {e}");
                continue;
            }
        };
        connected(&conn, &tx).await;
        log::info!("org.freedesktop.Notifications served on the browser's bus");
        let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<NotifReply>();
        if let Ok(mut g) = BROWSER_REPLY_TX.lock() {
            *g = Some(reply_tx);
        }
        let Ok(iface) = conn.object_server().interface::<_, NotificationServer>(path).await else { continue };
        loop {
            tokio::select! {
                r = reply_rx.recv() => {
                    let Some(r) = r else { break };
                    let em = iface.signal_emitter();
                    let _ = match &r {
                        NotifReply::Action(id, key) => NotificationServer::action_invoked(em, *id, key).await,
                        NotifReply::Closed(id, reason) => NotificationServer::notification_closed(em, *id, *reason).await,
                    };
                }
                _ = tokio::time::sleep(std::time::Duration::from_secs(10)) => {
                    if crate::music::browser_bus().as_deref() != Some(address.as_str()) {
                        break;
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum LinuxNotifEvent {
    /// The browser asks to put a website on the Home screen (title, address, icon file): the shell
    /// asks the person first
    WebShortcut { title: String, url: String, icon: Option<String> },
    Posted(LinuxNotification),
    Expire,
    Connected(String, Vec<String>),
    Closed(u32),
}

/// Ensure a local session D-Bus daemon is running and export DBUS_SESSION_BUS_ADDRESS
/// so every Linux app launched by enzimos-mobile (and `notify-send`) can send notifications.
pub fn ensure_session_dbus() {
    ensure_session_dbus_inner();
    sync_activation_env();
}

/// Apps D-Bus starts for us (GNOME Weather, Calculator… as `--gapplication-service`) get the
/// bus daemon's environment, not enzimos-mobile's: hand it the same app environment, most
/// importantly MESA_VK_WSI_DEBUG=sw (unsynchronised Turnip dma-bufs tear on this kernel)
fn sync_activation_env() {
    let mut vars: Vec<String> = [
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        // (xdg-desktop-portal picks the shell's portals by it)
        "XDG_CURRENT_DESKTOP",
        "VK_ICD_FILENAMES",
        "MESA_VK_WSI_DEBUG",
        // (Venus, the Android driver: its client talks to the server through vtest)
        "VN_DEBUG",
    ]
    .iter()
    .filter_map(|k| std::env::var(k).ok().map(|v| format!("{k}={v}")))
    .collect();
    vars.extend(
        [
            "QT_QPA_PLATFORM=wayland",
            "QT_QPA_PLATFORMTHEME=xdgdesktopportal",
            "QT_IM_MODULE=wayland",
            "GSK_RENDERER=vulkan",
            "MOZ_ENABLE_WAYLAND=1",
        ]
        .map(str::to_owned),
    );
    let _ = std::thread::Builder::new().name("dbus-activation-env".into()).spawn(move || {
        let _ = std::process::Command::new("dbus-update-activation-environment")
            .args(&vars)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

fn ensure_session_dbus_inner() {
    // SAFETY: called once at startup before spawning worker threads / apps.
    unsafe {
        if std::env::var("DBUS_SESSION_BUS_ADDRESS").is_err() {
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", DBUS_ADDRESS);
        }
        // which desktop portals answer the apps (portal.rs: enzimos-mobile-portals.conf)
        if std::env::var("XDG_CURRENT_DESKTOP").is_err() {
            std::env::set_var("XDG_CURRENT_DESKTOP", "enzimOS-mobile");
        }
    }
    let addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_else(|_| DBUS_ADDRESS.to_owned());
    if addr != DBUS_ADDRESS {
        return;
    }

    // If an old stale socket file exists, test if anything is listening on it.
    if Path::new(DBUS_SOCKET_PATH).exists() {
        if std::os::unix::net::UnixStream::connect(DBUS_SOCKET_PATH).is_ok() {
            return;
        }
        let _ = std::fs::remove_file(DBUS_SOCKET_PATH);
    }

    let _ = std::process::Command::new("dbus-daemon")
        .args([
            "--session",
            &format!("--address={DBUS_ADDRESS}"),
            "--fork",
            "--nopidfile",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

struct NotificationServer {
    first: u32,
    next_id: &'static AtomicU32,
    tx: mpsc::UnboundedSender<LinuxNotifEvent>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotificationServer {
    fn get_capabilities(&self) -> Vec<String> {
        vec![
            "body".to_owned(),
            "actions".to_owned(),
            "persistence".to_owned(),
            "icon-static".to_owned(),
        ]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "enzimOS Mobile Shell".to_owned(),
            "enzimOS".to_owned(),
            "1.0".to_owned(),
            "1.2".to_owned(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> u32 {
        let next = self.next_id.load(Ordering::Relaxed);
        let id = if (self.first..next).contains(&replaces_id) {
            replaces_id
        } else {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        };
        let urgency = hints.get("urgency").and_then(|v| u8::try_from(v.try_clone().ok()?).ok());
        let category = hints.get("category").and_then(|v| String::try_from(v.try_clone().ok()?).ok());
        let transient = hints.get("transient").is_some_and(|v| {
            bool::try_from(v).unwrap_or_else(|_| i32::try_from(v).is_ok_and(|value| value != 0))
        });
        let desktop_entry = hints
            .get("desktop-entry")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .map(|s| s.trim().trim_end_matches(".desktop").to_owned())
            .filter(|s| !s.is_empty());
        let now = now_ms();
        let notif = LinuxNotification {
            progress: hints.get("value").and_then(|v| i32::try_from(v.try_clone().ok()?).ok())
                .filter(|v| (0..=100).contains(v)).map(|v| v as u8),
            id,
            app_name: if app_name.trim().is_empty() {
                "Linux App".to_owned()
            } else {
                app_name
            },
            app_icon,
            summary,
            body,
            timestamp_secs: now / 1000,
            category,
            urgency,
            transient,
            sender: header.sender().map(|name| (conn.server_guid().to_string(), name.to_string())),
            restored: false,
            expires_ms: (expire_timeout > 0).then(|| now + expire_timeout as u64),
            actions: actions
                .chunks(2)
                .filter_map(|c| match c {
                    [k, l] => Some((k.clone(), l.clone())),
                    _ => None,
                })
                .collect(),
            desktop_entry,
        };
        let _ = self.tx.send(LinuxNotifEvent::Posted(notif));
        id
    }

    fn close_notification(&self, id: u32) {
        if (self.first..self.next_id.load(Ordering::Relaxed)).contains(&id) {
            let _ = self.tx.send(LinuxNotifEvent::Closed(id));
        }
    }

    #[zbus(signal)]
    async fn action_invoked(emitter: &zbus::object_server::SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn notification_closed(emitter: &zbus::object_server::SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;
}

pub fn subscription() -> Subscription<LinuxNotifEvent> {
    Subscription::run(dbus_notification_stream)
}

fn dbus_notification_stream() -> impl Stream<Item = LinuxNotifEvent> {
    iced::stream::channel(32, |mut output: futures::channel::mpsc::Sender<LinuxNotifEvent>| async move {
        ensure_session_dbus();
        let (tx, mut rx) = mpsc::unbounded_channel();

        let _conn = loop {
            match zbus::connection::Builder::session() {
                Ok(builder) => {
                    let server = NotificationServer {
                        first: 1,
                        next_id: &NEXT,
                        tx: tx.clone(),
                    };
                    match builder
                        .name("org.freedesktop.Notifications")
                        .and_then(|b| b.serve_at("/org/freedesktop/Notifications", server))
                    {
                        Ok(b) => match b.build().await {
                            Ok(conn) => break conn,
                            Err(e) => {
                                log::warn!("D-Bus notifications build failed: {e}");
                            }
                        },
                        Err(e) => {
                            log::warn!("D-Bus notifications name/serve failed: {e}");
                        }
                    }
                }
                Err(e) => {
                    log::warn!("D-Bus session builder failed: {e}");
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        };

        connected(&_conn, &tx).await;
        log::info!("org.freedesktop.Notifications D-Bus daemon active");
        let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<NotifReply>();
        let _ = REPLY_TX.set(reply_tx);
        let iface = _conn
            .object_server()
            .interface::<_, NotificationServer>("/org/freedesktop/Notifications")
            .await
            .ok();
        use futures::SinkExt;
        let browser = Box::pin(serve_browser_bus(tx.clone()));
        let main = Box::pin(async move { loop {
            tokio::select! {
                ev = rx.recv() => {
                    let Some(ev) = ev else { break };
                    if output.send(ev).await.is_err() {
                        break;
                    }
                }
                r = reply_rx.recv() => {
                    let (Some(r), Some(iface)) = (r, iface.as_ref()) else { continue };
                    let em = iface.signal_emitter();
                    let res = match &r {
                        NotifReply::Action(id, key) => NotificationServer::action_invoked(em, *id, key).await,
                        NotifReply::Closed(id, reason) => NotificationServer::notification_closed(em, *id, *reason).await,
                    };
                    if let Err(e) = res {
                        log::warn!("notification signal failed: {e}");
                    }
                }
            }
        } });
        futures::future::select(main, browser).await;
    })
}

/// Resolve a clean display name and enzUI icon, preferring explicit Freedesktop `app_icon` hints.
pub fn humanize_app_with_icon(raw_app: &str, raw_icon: &str) -> (String, &'static str) {
    let (name, fallback_icon) = humanize_app(raw_app);
    let icon_hint = raw_icon.trim().to_lowercase();
    let icon = if icon_hint.is_empty() {
        fallback_icon
    } else if icon_hint.contains("mail") || icon_hint.contains("envelope") {
        "mail"
    } else if icon_hint.contains("terminal") || icon_hint.contains("console") {
        "terminal"
    } else if icon_hint.contains("firefox") || icon_hint.contains("browser") || icon_hint.contains("web") {
        "globe"
    } else if icon_hint.contains("calendar") {
        "calendar"
    } else if icon_hint.contains("clock") || icon_hint.contains("alarm") {
        "clock"
    } else if icon_hint.contains("weather") || icon_hint.contains("sun") {
        "cloud-sun"
    } else if icon_hint.contains("music") || icon_hint.contains("audio") {
        "music"
    } else if icon_hint.contains("message") || icon_hint.contains("chat") {
        "message-circle"
    } else if icon_hint.contains("phone") || icon_hint.contains("call") {
        "phone"
    } else if icon_hint.contains("download") {
        "download"
    } else if icon_hint.contains("battery") || icon_hint.contains("power") {
        "zap"
    } else if icon_hint.contains("security") || icon_hint.contains("shield") {
        "shield-check"
    } else {
        fallback_icon
    };
    (name, icon)
}

/// Map raw Android package suffixes (e.g. `gm`, `aliexpresshd`, `android`) to
/// clean human-readable app titles and matching enzUI icons.
/// The enzimOS Android app's packages: its own and the one it had before
pub const OWN_ANDROID_PACKAGES: [&str; 2] = ["dev.enzim.mobile", "com.example.compositorapp"];

/// A package is the enzimOS Android app's own
pub fn is_own_android_package(pkg: &str) -> bool {
    OWN_ANDROID_PACKAGES.contains(&pkg)
}

/// The name on notices from the system itself, shown with the enzimOS mark
pub const SYSTEM: &str = "System";

/// Android's own packages that post system notices. By package: "Shell" is also a petrol company's app.
fn is_system_package(pkg: &str) -> bool {
    is_own_android_package(pkg) || matches!(pkg, "android" | "com.android.shell" | "com.android.systemui")
}

/// An Android notification's name and glyph
pub fn android_app(pkg: &str, app: &str) -> (String, &'static str) {
    if is_system_package(pkg) { (SYSTEM.to_owned(), "smartphone") } else { humanize_app(app) }
}

/// Its name in Settings, where each system package keeps its own row
pub fn android_settings_name(pkg: &str, app: &str, label: &str) -> String {
    if is_own_android_package(pkg) {
        "enzimOS".to_owned()
    } else if pkg == "com.android.shell" {
        SYSTEM.to_owned()
    } else if label.is_empty() {
        humanize_app(app).0
    } else {
        label.to_owned()
    }
}

pub fn humanize_app(raw: &str) -> (String, &'static str) {
    let full = raw.trim().to_lowercase();
    if is_system_package(&full) {
        return (SYSTEM.to_owned(), "smartphone");
    }
    // Full package names ("com.android.dialer") → last segment ("dialer")
    let lower = if full.contains('.') && !full.contains(' ') {
        full.rsplit('.').next().unwrap_or(&full).to_owned()
    } else {
        full.clone()
    };
    let raw = if full.contains('.') && !full.contains(' ') { lower.as_str() } else { raw };
    match lower.as_str() {
        "setupwizard" | "provision" => ("Setup".to_owned(), "settings"),
        "dynsystem" => ("System Updates".to_owned(), "download"),
        // the enzimOS Android app itself (its own notices: Phone services, calendar reminders …)
        "compositorapp" | "compositor app" | "enzimos" | "system update" => (SYSTEM.to_owned(), "smartphone"),
        "documentsui" => ("Files".to_owned(), "folder"),
        "bluetooth" => ("Bluetooth".to_owned(), "bluetooth"),
        "camera" | "camera2" | "aperture" => ("Camera".to_owned(), "camera"),
        "gm" | "gmail" => ("Gmail".to_owned(), "mail"),
        "mail" | "k9" | "thunderbird" | "email" => ("Mail".to_owned(), "mail"),
        "aliexpresshd" | "aliexpress" => ("AliExpress".to_owned(), "shopping-bag"),
        "systemui" | "android system" | "system ui" => (SYSTEM.to_owned(), "smartphone"),
        "settings" => ("Settings".to_owned(), "sliders-horizontal"),
        "messaging" | "mms" | "messages" => ("Messages".to_owned(), "message-circle"),
        "dialer" | "telecom" | "phone" => ("Phone".to_owned(), "phone"),
        "whatsapp" => ("WhatsApp".to_owned(), "message-circle"),
        "telegram" | "messenger" => ("Telegram".to_owned(), "send"),
        "chrome" | "firefox" | "browser" => ("Browser".to_owned(), "globe"),
        "terminal" | "enzui-terminal" => ("Terminal".to_owned(), "terminal"),
        "calendar" => ("Calendar".to_owned(), "calendar"),
        "clock" | "deskclock" | "clocks" => ("Clock".to_owned(), "clock"),
        "weather" => ("Weather".to_owned(), "cloud-sun"),
        "vending" | "play" => ("Play Store".to_owned(), "package"),
        "youtube" => ("YouTube".to_owned(), "play"),
        "music" | "spotify" => ("Music".to_owned(), "music"),
        _ => {
            // Title-case unknown slugs cleanly
            let mut chars = raw.trim().chars();
            let nice = match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Notification".to_owned(),
            };
            (nice, "bell")
        }
    }
}

pub fn format_relative_time(ts_secs: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(ts_secs);
    let diff = now.saturating_sub(ts_secs);
    if diff < 60 {
        "now".to_owned()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86400 {
        format!("{}h", diff / 3600)
    } else {
        format!("{}d", diff / 86400)
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn system_notices_go_by_package() {
        for pkg in ["android", "com.android.shell", "com.android.systemui", "dev.enzim.mobile"] {
            assert_eq!(android_app(pkg, "Shell").0, SYSTEM);
        }
        assert_eq!(android_app("com.shell.sitibv.retail", "Shell").0, "Shell");
        assert_eq!(humanize_app("System update").0, SYSTEM);
        assert_eq!(android_settings_name("android", "Android System", "Android System"), "Android System");
    }
}

#[cfg(test)]
mod web_host_tests {
    #[test]
    fn only_plain_web_addresses() {
        use super::web_host;
        assert_eq!(web_host("https://en.wikipedia.org/wiki/Prague").as_deref(), Some("en.wikipedia.org"));
        assert_eq!(web_host("http://a.example?x=1").as_deref(), Some("a.example"));
        assert_eq!(web_host("file:///etc/passwd"), None);
        assert_eq!(web_host("https://a.example/x y"), None);
        assert_eq!(web_host("https://a.example/\nExec=evil"), None);
        assert_eq!(web_host("https:///path"), None);
    }
}

/// Demo mode (screen recordings): the compositor serves made-up calls, texts and notifications
/// while `/androidcache/demo-mode` exists; the shell then keeps its own (Linux) ones off screen
pub fn demo_mode() -> bool {
    std::path::Path::new("/androidcache/demo-mode").exists()
}

/// In demo mode, the Linux notifications that may show: our messaging app's, which runs on the
/// demo's made-up texts only (a scratch data dir)
pub fn demo_app_allowed(app_name: &str) -> bool {
    let n = app_name.to_lowercase();
    n.contains("messag") || n.contains("chats")
}

/// A one-time code in a notification ("Your verification code is 482913"): 4–8 digits (a space or
/// dash inside allowed: "482 913") in a text that says it's a code. None for anything else (dates,
/// amounts, phone numbers).
pub fn one_time_code(text: &str) -> Option<String> {
    const WORDS: [&str; 16] = [
        "code", "otp", "pin", "passcode", "verification", "verify", "kód", "kod", "codice", "código",
        "bestätigung", "token", "one-time", "2fa", "login", "sign-in",
    ];
    let lower = text.to_lowercase();
    if !WORDS.iter().any(|w| lower.contains(w)) {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && (i == 0 || !(chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '+' | '.' | ',' | '/' | ':' | '€' | '$' | '£'))) {
            let mut digits = String::new();
            let mut j = i;
            while j < chars.len() {
                let c = chars[j];
                if c.is_ascii_digit() {
                    digits.push(c);
                } else if (c == ' ' || c == '-') && j + 1 < chars.len() && chars[j + 1].is_ascii_digit() && digits.len() == 3 {
                    // "482 913", "482-913"
                } else {
                    break;
                }
                j += 1;
            }
            let after = chars.get(j).copied();
            let clean_end = !after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ',' | '/' | ':' | '%'))
                || matches!(after, Some('.') | Some(',')) && chars.get(j + 1).is_none_or(|c| c.is_whitespace());
            if (4..=8).contains(&digits.len()) && clean_end {
                return Some(digits);
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod code_tests {
    use super::one_time_code;

    #[test]
    fn codes() {
        assert_eq!(one_time_code("Your verification code is 482913").as_deref(), Some("482913"));
        assert_eq!(one_time_code("G-482913 is your Google verification code.").as_deref(), Some("482913"));
        assert_eq!(one_time_code("Use code 482 913 to sign in").as_deref(), Some("482913"));
        assert_eq!(one_time_code("Your PIN: 4821.").as_deref(), Some("4821"));
        assert_eq!(one_time_code("Meet at 1930 tonight"), None);
        assert_eq!(one_time_code("Code for €1500.00 payment"), None);
        assert_eq!(one_time_code("Call me on 0871234567 about the code"), None);
        assert_eq!(one_time_code("Dein Bestätigungscode lautet 552190").as_deref(), Some("552190"));
    }
}
