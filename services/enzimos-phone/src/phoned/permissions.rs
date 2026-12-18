//! Who may do what. An app (identified by its executable) is asked once per category —
//! camera, location, messages, contacts, calls, notifications, settings — through the system
//! UI's prompt (`dev.enzim.Shell1.Consent`); the answer is kept in
//! `~/.config/enzimos-phone/permissions.json`. The system UI and the built-in apps (enzimos-mobile)
//! are trusted. "Not now" (dialog dismissed, phone locked) isn't remembered.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use enzimos_phone::PermissionEntry;
use tokio::sync::Mutex;
use zbus::fdo;
use zbus::message::Header;

/// The system UI / built-in apps
const TRUSTED: &[&str] = &["/usr/local/bin/enzimos-mobile"];

/// enzimOS's own apps, granted their categories without asking (a choice made in Settings →
/// App permissions still wins): Chats is the system texting app, Calendar the calendar app
/// (Installed as Flatpaks from enzimOS Mobile's own remote they are `flatpak:<app id>`, below)
const SYSTEM_GRANTS: &[(&str, &[&str])] = &[
    ("/usr/local/bin/enzim-messages", &["messages", "contacts"]),
    ("/usr/local/bin/enzim-calendar", &["calendar"]),
    ("flatpak:dev.enzim.Messages", &["messages", "contacts"]),
    ("flatpak:dev.enzim.Calendar", &["calendar"]),
];

/// The remote enzimOS Mobile's own Flatpak apps come from
const OWN_REMOTE: &str = "enzim-mobile";

/// A Flatpak app behind `pid` (its sandbox's /.flatpak-info, which the app can't change; a bus
/// client is seen through Flatpak's bus proxy, which carries the same file): `flatpak:<app id>` for
/// one installed from enzimOS Mobile's remote, `flatpak:<app id> (<origin>)` for any other, so an
/// app from elsewhere can't take a built-in app's grants by its id.
fn flatpak_app(pid: u32) -> Option<(String, String)> {
    let info = std::fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")).ok()?;
    let mut section = "";
    let (mut id, mut path) = (None, None);
    for line in info.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
        } else if let Some((k, v)) = line.split_once('=') {
            match (section, k.trim()) {
                ("[Application]", "name") => id = Some(v.trim().to_owned()),
                ("[Instance]", "app-path") => path = Some(v.trim().to_owned()),
                _ => {}
            }
        }
    }
    let id = id.filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)))?;
    let origin = path.as_deref().and_then(deploy_origin).unwrap_or_default();
    let display = id.rsplit('.').next().unwrap_or(&id).to_owned();
    if origin == OWN_REMOTE {
        Some((format!("flatpak:{id}"), display))
    } else {
        Some((format!("flatpak:{id} ({origin})"), display))
    }
}

/// The remote a deployed Flatpak app came from: the `deploy` file beside its `files` directory
/// starts with it (a GVariant whose first member is the origin, NUL-terminated)
fn deploy_origin(app_path: &str) -> Option<String> {
    let dir = std::path::Path::new(app_path).parent()?;
    let data = std::fs::read(dir.join("deploy")).ok()?;
    let end = data.iter().position(|b| *b == 0)?;
    let origin = std::str::from_utf8(&data[..end]).ok()?;
    origin.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)).then(|| origin.to_owned())
}

fn system_grant(app: &str, category: &str) -> bool {
    SYSTEM_GRANTS.iter().any(|(a, cats)| *a == app && cats.contains(&category))
}

pub const CATEGORIES: &[&str] = &["settings", "camera", "microphone", "location", "messages", "contacts", "calls", "notifications", "calendar"];

static CONN: OnceLock<zbus::Connection> = OnceLock::new();
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
/// One prompt at a time (the same app asking twice gets one dialog)
static ASKING: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Default)]
struct State {
    /// sender → (executable, name)
    who: HashMap<String, (String, String)>,
    entries: Vec<PermissionEntry>,
    loaded: bool,
}

pub fn init(conn: zbus::Connection) {
    let _ = CONN.set(conn);
}

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn store_path() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/root".into())).join(".config/enzimos-phone/permissions.json")
}

fn load(st: &mut State) {
    if st.loaded {
        return;
    }
    st.loaded = true;
    if let Ok(t) = std::fs::read_to_string(store_path()) {
        st.entries = serde_json::from_str(&t).unwrap_or_default();
    }
}

fn save(st: &State) {
    let p = store_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(&st.entries) {
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, t).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

/// The executable of `pid` as a path in our root. The kernel may name it from outside the
/// chroot ("/data/local/tmp/chrootarch/usr/bin/…"): keep the longest tail that is the same file.
fn local_path(pid: u32) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let link = format!("/proc/{pid}/exe");
    let shown = std::fs::read_link(&link).ok()?.display().to_string();
    let shown = shown.trim_end_matches(" (deleted)").to_owned();
    let Ok(real) = std::fs::metadata(&link) else { return Some(shown) };
    let same = |p: &str| std::fs::metadata(p).is_ok_and(|m| m.dev() == real.dev() && m.ino() == real.ino());
    // the longest tail that works: "/usr/bin/x", not "/bin/x" (a symlink to the same place)
    let best = shown.match_indices('/').map(|(i, _)| &shown[i..]).find(|t| same(t)).map(str::to_owned);
    Some(best.unwrap_or(shown))
}

/// The app behind a D-Bus sender: (executable, a name for it)
async fn identify(sender: &str) -> Option<(String, String)> {
    if let Some(w) = state().lock().await.who.get(sender) {
        return Some(w.clone());
    }
    let conn = CONN.get()?;
    let dbus = fdo::DBusProxy::new(conn).await.ok()?;
    let name = zbus::names::BusName::try_from(sender.to_owned()).ok()?;
    let pid = dbus.get_connection_unix_process_id(name).await.ok()?;
    let w = identify_pid(pid)?;
    let mut st = state().lock().await;
    // callers aren't followed off the bus (that woke us for every client): keep it small
    if st.who.len() > 256 {
        st.who.clear();
    }
    st.who.insert(sender.to_owned(), w.clone());
    Some(w)
}

/// The app behind a process: (executable, a name for it)
pub fn identify_pid(pid: u32) -> Option<(String, String)> {
    if let Some(app) = flatpak_app(pid) {
        return Some(app);
    }
    let exe = local_path(pid)?;
    // interpreters (python3, gjs, node…): the script is the app
    let mut app = exe.clone();
    let base = exe.rsplit('/').next().unwrap_or("").to_owned();
    if base.starts_with("python") || base == "gjs" || base == "node" || base == "perl" || base == "ruby" || base.ends_with("sh") {
        if let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) {
            let args: Vec<String> = cmd.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
            if let Some(script) = args.iter().skip(1).find(|a| !a.starts_with('-')) {
                app = format!("{exe} {script}");
            }
        }
    }
    let display = app.rsplit(['/', ' ']).next().unwrap_or(&app).trim_end_matches(".py").to_owned();
    // the system UI is trusted only as root: the apps run as an ordinary user
    // (enzimos-app-launch), which could start the shell's executable itself
    if TRUSTED.contains(&app.as_str()) && real_uid(pid) != Some(0) {
        app.push_str(" (not root)");
    }
    Some((app, display))
}

/// The real user id of `pid` (`Uid:` in /proc/<pid>/status)
fn real_uid(pid: u32) -> Option<u32> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status.lines().find_map(|l| l.strip_prefix("Uid:")).and_then(|v| v.split_whitespace().next()).and_then(|u| u.parse().ok())
}

/// A sender left the bus
pub async fn forget_sender(sender: &str) {
    state().lock().await.who.remove(sender);
}

fn decision(st: &State, app: &str, category: &str) -> Option<bool> {
    st.entries.iter().find(|e| e.app_id == app && e.category == category).map(|e| e.allowed)
}

fn denied(name: &str, category: &str) -> fdo::Error {
    fdo::Error::AccessDenied(format!(
        "{name} isn't allowed to use {category} (Settings → Security & Lockscreen → App permissions)"
    ))
}

/// Let the call through, ask the user, or refuse
pub async fn gate(h: &Header<'_>, category: &str) -> fdo::Result<()> {
    let sender = h.sender().map(|s| s.to_string()).ok_or_else(|| fdo::Error::AccessDenied("unknown caller".into()))?;
    let (app, name) = identify(&sender).await.ok_or_else(|| fdo::Error::AccessDenied("unknown caller".into()))?;
    gate_app(&app, &name, category).await
}

/// Let `app` through, ask the user, or refuse
pub async fn gate_app(app: &str, name: &str, category: &str) -> fdo::Result<()> {
    let (app, name) = (app.to_owned(), name.to_owned());
    if TRUSTED.contains(&app.as_str()) {
        return Ok(());
    }
    {
        let mut st = state().lock().await;
        load(&mut st);
        if let Some(d) = decision(&st, &app, category) {
            return if d { Ok(()) } else { Err(denied(&name, category)) };
        }
    }
    if system_grant(&app, category) {
        return Ok(());
    }
    let _one = ASKING.get_or_init(|| Mutex::new(())).lock().await;
    // answered while we waited for the dialog?
    if let Some(d) = decision(&*state().lock().await, &app, category) {
        return if d { Ok(()) } else { Err(denied(&name, category)) };
    }
    let verdict = ask_user(&app, &name, category).await;
    if verdict == "allow" || verdict == "deny" {
        let mut st = state().lock().await;
        st.entries.retain(|e| !(e.app_id == app && e.category == category));
        st.entries.push(PermissionEntry {
            app_id: app.clone(),
            app_name: name.clone(),
            category: category.to_owned(),
            allowed: verdict == "allow",
        });
        save(&st);
    }
    if verdict == "allow" { Ok(()) } else { Err(denied(&name, category)) }
}

/// The bus name the prompts come from is the real system UI's (the root enzimos-mobile): an app
/// on the same bus could take the name while the shell restarts and answer "allow" itself
async fn system_ui_answers(conn: &zbus::Connection) -> bool {
    let Ok(dbus) = fdo::DBusProxy::new(conn).await else { return false };
    let Ok(name) = zbus::names::BusName::try_from("dev.enzim.Shell1") else { return false };
    let Ok(owner) = dbus.get_name_owner(name).await else { return false };
    let Ok(pid) = dbus.get_connection_unix_process_id(owner.into()).await else { return false };
    identify_pid(pid).is_some_and(|(app, _)| TRUSTED.contains(&app.as_str()))
}

/// The system UI's prompt for an administrator command (`admin.rs`): "allow" / "deny" /
/// "later", never remembered
pub async fn ask_admin(app: &str, name: &str, command: &str) -> String {
    let Some(conn) = CONN.get() else { return "later".into() };
    if !system_ui_answers(conn).await {
        eprintln!("phoned: dev.enzim.Shell1 isn't the system UI: administrator command refused");
        return "later".into();
    }
    let _one = ASKING.get_or_init(|| Mutex::new(())).lock().await;
    let reply = conn
        .call_method(Some("dev.enzim.Shell1"), "/dev/enzim/Shell1", Some("dev.enzim.Shell1.Consent"), "AskAdmin", &(app, name, command))
        .await;
    reply.ok().and_then(|m| m.body().deserialize::<String>().ok()).unwrap_or_else(|| "later".into())
}

/// The system UI's prompt ("allow" / "deny" / "later"; "later" when there is no one to ask)
async fn ask_user(app: &str, name: &str, category: &str) -> String {
    let Some(conn) = CONN.get() else { return "later".into() };
    if !system_ui_answers(conn).await {
        eprintln!("phoned: dev.enzim.Shell1 isn't the system UI: {name} not asked about {category}");
        return "later".into();
    }
    let reply = conn
        .call_method(Some("dev.enzim.Shell1"), "/dev/enzim/Shell1", Some("dev.enzim.Shell1.Consent"), "Ask", &(app, name, category))
        .await;
    reply.ok().and_then(|m| m.body().deserialize::<String>().ok()).unwrap_or_else(|| "later".into())
}

async fn trusted_caller(h: &Header<'_>) -> fdo::Result<()> {
    let sender = h.sender().map(|s| s.to_string()).unwrap_or_default();
    match identify(&sender).await {
        Some((app, _)) if TRUSTED.contains(&app.as_str()) => Ok(()),
        _ => Err(fdo::Error::AccessDenied("only the system UI may change permissions".into())),
    }
}

/// dev.enzim.Phone1.Permissions (system UI only)
pub struct PermissionsIface;

#[zbus::interface(name = "dev.enzim.Phone1.Permissions")]
impl PermissionsIface {
    async fn list(&self, #[zbus(header)] h: Header<'_>) -> fdo::Result<Vec<PermissionEntry>> {
        trusted_caller(&h).await?;
        let mut st = state().lock().await;
        load(&mut st);
        Ok(st.entries.clone())
    }

    async fn set(&self, app_id: &str, category: &str, allowed: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        trusted_caller(&h).await?;
        if !CATEGORIES.contains(&category) {
            return Err(fdo::Error::InvalidArgs(format!("unknown category {category}")));
        }
        let mut st = state().lock().await;
        load(&mut st);
        let name = st.entries.iter().find(|e| e.app_id == app_id).map(|e| e.app_name.clone()).unwrap_or_else(|| app_id.rsplit('/').next().unwrap_or(app_id).to_owned());
        st.entries.retain(|e| !(e.app_id == app_id && e.category == category));
        st.entries.push(PermissionEntry { app_id: app_id.to_owned(), app_name: name, category: category.to_owned(), allowed });
        save(&st);
        Ok(())
    }

    async fn forget(&self, app_id: &str, category: &str, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        trusted_caller(&h).await?;
        let mut st = state().lock().await;
        load(&mut st);
        st.entries.retain(|e| !(e.app_id == app_id && e.category == category));
        save(&st);
        Ok(())
    }
}
