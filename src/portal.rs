//! The phone's desktop portal backend: what xdg-desktop-portal asks the system UI for, on the
//! shell's session bus (`org.freedesktop.impl.portal.desktop.enzimosmobile`, selected by
//! `enzimos-mobile-portals.conf` with `XDG_CURRENT_DESKTOP=enzimOS-mobile`).
//!
//! - FileChooser: one `enzimos-file-chooser` window per request, started as the apps' user
//!   (`enzimos-app-launch`), so it sees what apps see; the shell brings it to the front
//! - Settings: light / dark and the accent colour (GTK, Qt and other non-enzUI apps; enzUI apps
//!   read the shared theme file)
//! - Access: the shell's full-screen permission prompt, with the request's own text
//! - AppChooser: the app used before when it is offered, else the first one offered
//! - Email: a `mailto:` link for the default mail app
//! - Inhibit: an app keeps the screen on (screen_inhibit.rs) until its request is closed

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use iced::Subscription;
use iced::futures::SinkExt;
use tokio::sync::mpsc;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.enzimosmobile";
const PATH: &str = "/org/freedesktop/portal/desktop";
/// The chooser's window (its Wayland app id)
pub const CHOOSER_APP_ID: &str = "dev.enzim.FileChooser";
const CHOOSER: &str = "/usr/local/bin/enzimos-file-chooser";
const APP_LAUNCH: &str = "/usr/local/bin/enzimos-app-launch";

/// What the portal needs the shell's UI for
#[derive(Debug, Clone)]
pub enum PortalNote {
    /// A chooser window is starting: bring it to the front when it maps
    ChooserStarted,
    /// It answered: back to the app that asked
    ChooserDone,
    /// A link for its default app (Email: a mailto link)
    OpenUri(String),
    /// An app's Share (dev.enzim.Share1): files (checked) and / or text, for the share sheet
    Share(Vec<std::path::PathBuf>, String),
}

/// light / dark (`color-scheme`: 1 dark, 2 light) and the accent colour, as the shell shows them
static APPEARANCE: Mutex<(u32, (f64, f64, f64))> = Mutex::new((0, (0.21, 0.52, 0.89)));
static CONNECTION: OnceLock<zbus::Connection> = OnceLock::new();
/// Running choosers by request handle (Close ends them); 0: closed before its chooser started
static CHOOSERS: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// The shell's appearance changed (or is first known): apps following the Settings portal are told
pub fn set_appearance(dark: bool, accent: (f64, f64, f64)) {
    let scheme = if dark { 1 } else { 2 };
    let changed = APPEARANCE.lock().is_ok_and(|mut a| {
        let old = *a;
        *a = (scheme, accent);
        old != *a
    });
    let Some(conn) = CONNECTION.get().cloned() else { return };
    if !changed {
        return;
    }
    tokio::spawn(async move {
        let Ok(emitter) = SignalEmitter::new(&conn, PATH) else { return };
        let _ = Settings::setting_changed(&emitter, "org.freedesktop.appearance", "color-scheme", Value::from(scheme))
            .await;
        let _ = Settings::setting_changed(&emitter, "org.freedesktop.appearance", "accent-color", Value::from(accent))
            .await;
    });
}

/// The scheme an app starts with (`ENZ_COLOR_SCHEME`): its first frame is drawn before it has read
/// the Settings portal
pub fn color_scheme() -> &'static str {
    if APPEARANCE.lock().is_ok_and(|a| a.0 == 2) { "light" } else { "dark" }
}

/// GNOME's window buttons (`org.gnome.desktop.wm.preferences button-layout`), as the shell sets
/// them for the host's apps (desktop_apps.rs): Flatpak's GTK apps read them only here, and without
/// them libadwaita drew its own close button on the phone
static BUTTON_LAYOUT: Mutex<&'static str> = Mutex::new(crate::desktop_apps::BUTTONS_PHONE);
const WM_PREFERENCES: &str = "org.gnome.desktop.wm.preferences";

/// The shell's enzUI theme (`~/.config/enzui/theme.toml`), as enzUI apps in a Flatpak sandbox read
/// it: only through this portal (enzui_core::theme_file::PORTAL_NAMESPACE). Without it the enzim
/// apps sandboxed on the phone drew in the default theme, not the user's.
static THEME_DOCUMENT: Mutex<String> = Mutex::new(String::new());
const THEME_NAMESPACE: &str = "dev.enzim.theme";

/// The theme file was (re)loaded: apps following the portal are told when its text changed
pub fn set_theme_document(text: String) {
    if text.len() > 64 * 1024 {
        return;
    }
    let changed = THEME_DOCUMENT.lock().is_ok_and(|mut t| {
        if *t == text {
            return false;
        }
        *t = text.clone();
        true
    });
    let Some(conn) = CONNECTION.get().cloned() else { return };
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    if !changed {
        return;
    }
    rt.spawn(async move {
        let Ok(emitter) = SignalEmitter::new(&conn, PATH) else { return };
        let _ = Settings::setting_changed(&emitter, THEME_NAMESPACE, "document", Value::from(text.as_str())).await;
    });
}

/// The apps' window buttons changed (phone / desktop mode): apps following the portal are told
pub fn set_button_layout(layout: &'static str) {
    let changed = BUTTON_LAYOUT.lock().is_ok_and(|mut l| std::mem::replace(&mut *l, layout) != layout);
    let Some(conn) = CONNECTION.get().cloned() else { return };
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    if !changed {
        return;
    }
    rt.spawn(async move {
        let Ok(emitter) = SignalEmitter::new(&conn, PATH) else { return };
        let _ = Settings::setting_changed(&emitter, WM_PREFERENCES, "button-layout", Value::from(layout)).await;
    });
}

fn owned(v: Value<'_>) -> OwnedValue {
    v.try_to_owned().unwrap_or_else(|_| OwnedValue::from(0u32))
}

fn text(options: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    options.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}

fn flag(options: &HashMap<String, OwnedValue>, key: &str) -> bool {
    options.get(key).and_then(|v| bool::try_from(v.try_clone().ok()?).ok()).unwrap_or(false)
}

/// A NUL-terminated byte path (`ay`)
fn bytes_path(options: &HashMap<String, OwnedValue>, key: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let v = options.get(key)?.try_clone().ok()?;
    let bytes: Vec<u8> = Vec::try_from(v).ok()?;
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
    (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

type PortalFilter = (String, Vec<(u32, String)>);

fn filters(options: &HashMap<String, OwnedValue>) -> Vec<PortalFilter> {
    options
        .get("filters")
        .and_then(|v| Vec::<PortalFilter>::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default()
}

fn current_filter(options: &HashMap<String, OwnedValue>) -> Option<PortalFilter> {
    options.get("current_filter").and_then(|v| PortalFilter::try_from(v.try_clone().ok()?).ok())
}

/// The chooser's answer: (portal response, chosen URIs, filter index)
async fn run_chooser(handle: &str, request: serde_json::Value, notes: &mpsc::UnboundedSender<PortalNote>) -> (u32, Vec<String>, Option<usize>) {
    let _ = notes.send(PortalNote::ChooserStarted);
    let handle = handle.to_owned();
    let answer = tokio::task::spawn_blocking(move || {
        let closed = CHOOSERS.lock().is_ok_and(|mut c| c.get_or_insert_with(HashMap::new).remove(&handle) == Some(0));
        if closed {
            return None;
        }
        let mut child = std::process::Command::new(APP_LAUNCH)
            .arg(CHOOSER)
            .env("ENZ_FORM_FACTOR", "phone")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        if let Ok(mut c) = CHOOSERS.lock() {
            c.get_or_insert_with(HashMap::new).insert(handle.clone(), child.id());
        }
        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "{request}");
        }
        let out = child.wait_with_output().ok();
        if let Ok(mut c) = CHOOSERS.lock() {
            c.get_or_insert_with(HashMap::new).remove(&handle);
        }
        serde_json::from_slice::<serde_json::Value>(&out?.stdout).ok()
    })
    .await
    .ok()
    .flatten();
    let _ = notes.send(PortalNote::ChooserDone);
    let Some(answer) = answer else { return (2, Vec::new(), None) };
    let uris: Vec<String> = answer["uris"]
        .as_array()
        .map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    if uris.is_empty() {
        return (1, Vec::new(), None);
    }
    (0, uris, answer["filter"].as_u64().map(|i| i as usize))
}

fn chooser_results(uris: Vec<String>, filter: Option<usize>, offered: &[PortalFilter], choices: Option<OwnedValue>) -> HashMap<String, OwnedValue> {
    let mut r = HashMap::new();
    r.insert("uris".to_owned(), owned(Value::from(uris)));
    if let Some(f) = filter.and_then(|i| offered.get(i)) {
        r.insert("current_filter".to_owned(), owned(Value::from(f.clone())));
    }
    // (the app's choices come back as it offered them)
    if let Some(c) = choices {
        r.insert("choices".to_owned(), c);
    }
    r
}

/// The request object a caller may Close (ends its chooser)
struct Request {
    handle: String,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    /// Ends the chooser; the request answers (cancelled) and takes this object away itself (removing
    /// it here would wait on this very call and never finish)
    fn close(&self) {
        let pid = CHOOSERS.lock().ok().and_then(|mut c| {
            let map = c.get_or_insert_with(HashMap::new);
            let pid = map.remove(&self.handle);
            if pid.is_none() {
                // (not started yet: it won't be)
                map.insert(self.handle.clone(), 0);
            }
            pid
        });
        if let Some(pid) = pid.filter(|p| *p > 0) {
            // SAFETY: plain kill(2) of the chooser this request started
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
    }
}

/// An inhibition's request object: Close (or the app exiting: the portal closes it then) ends it
struct InhibitRequest {
    key: String,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl InhibitRequest {
    async fn close(&self, #[zbus(object_server)] server: &zbus::ObjectServer, #[zbus(header)] hdr: zbus::message::Header<'_>) {
        crate::screen_inhibit::release(&self.key);
        if let Some(path) = hdr.path() {
            let path = path.to_owned();
            let server = server.clone();
            // (removed after this call answers: removing it here would wait on this very call)
            tokio::spawn(async move {
                let _ = server.remove::<InhibitRequest, _>(path.as_ref()).await;
            });
        }
    }
}

/// Keeping the screen on (flag 8, idle); logout / switch / suspend inhibitions mean nothing on a phone
struct Inhibit;

#[zbus::interface(name = "org.freedesktop.impl.portal.Inhibit")]
impl Inhibit {
    async fn inhibit(
        &self,
        #[zbus(object_server)] server: &zbus::ObjectServer,
        handle: OwnedObjectPath,
        app_id: &str,
        _window: &str,
        flags: u32,
        options: HashMap<String, OwnedValue>,
    ) -> u32 {
        if flags & 8 != 0 {
            let key = format!("portal:{}", handle.as_str());
            let reason = text(&options, "reason").unwrap_or_default();
            crate::screen_inhibit::hold(key.clone(), format!("{app_id}: {reason}"));
            let _ = server.at(handle.as_ref(), InhibitRequest { key }).await;
        }
        0
    }
}

struct FileChooser {
    notes: mpsc::UnboundedSender<PortalNote>,
}

impl FileChooser {
    async fn choose(
        &self,
        server: &zbus::ObjectServer,
        handle: OwnedObjectPath,
        op: &str,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let offered = filters(&options);
        let current = current_filter(&options).and_then(|c| offered.iter().position(|f| *f == c));
        let (mut folder, mut name) = (bytes_path(&options, "current_folder"), text(&options, "current_name"));
        if let Some(file) = bytes_path(&options, "current_file") {
            folder = file.parent().map(PathBuf::from).or(folder);
            name = file.file_name().map(|n| n.to_string_lossy().into_owned()).or(name);
        }
        let request = serde_json::json!({
            "op": op,
            "title": title,
            "filters": offered.iter().map(|(n, p)| serde_json::json!({ "name": n, "patterns": p })).collect::<Vec<_>>(),
            "current_filter": current,
            "current_folder": folder,
            "current_name": name,
        });
        let h = handle.as_str().to_owned();
        let _ = server.at(handle.as_ref(), Request { handle: h.clone() }).await;
        let (response, uris, filter) = run_chooser(&h, request, &self.notes).await;
        let _ = server.remove::<Request, _>(handle.as_ref()).await;
        let choices = options.get("choices").and_then(|c| c.try_clone().ok());
        (response, if response == 0 { chooser_results(uris, filter, &offered, choices) } else { HashMap::new() })
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl FileChooser {
    async fn open_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let op = if flag(&options, "directory") {
            "open_directory"
        } else if flag(&options, "multiple") {
            "open_multiple"
        } else {
            "open"
        };
        self.choose(server, handle, op, title, options).await
    }

    async fn save_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.choose(server, handle, "save", title, options).await
    }

    /// Several files saved into one folder: the folder is chosen, the files keep their names
    async fn save_files(
        &self,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        use std::os::unix::ffi::OsStrExt;
        let names: Vec<Vec<u8>> = options
            .get("files")
            .and_then(|v| Vec::<Vec<u8>>::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        let (response, mut results) = self.choose(server, handle, "open_directory", title, options).await;
        if response != 0 {
            return (response, results);
        }
        let folder = results
            .get("uris")
            .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
            .and_then(|u| u.into_iter().next())
            .unwrap_or_default();
        let uris: Vec<String> = names
            .iter()
            .map(|n| {
                let n = n.strip_suffix(&[0]).unwrap_or(n);
                let name = std::ffi::OsStr::from_bytes(n).to_string_lossy();
                let name: String = name.chars().map(|c| if c == '/' { '_' } else { c }).collect();
                format!("{}/{}", folder.trim_end_matches('/'), uri_escape(&name))
            })
            .collect();
        results.insert("uris".to_owned(), owned(Value::from(uris)));
        (0, results)
    }
}

/// A file name as a URI path segment
fn uri_escape(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

struct Settings;

impl Settings {
    fn appearance() -> HashMap<String, OwnedValue> {
        let (scheme, accent) = APPEARANCE.lock().map(|a| *a).unwrap_or((0, (0.21, 0.52, 0.89)));
        let mut m = HashMap::new();
        m.insert("color-scheme".to_owned(), owned(Value::from(scheme)));
        m.insert("accent-color".to_owned(), owned(Value::from(accent)));
        m.insert("contrast".to_owned(), owned(Value::from(0u32)));
        m
    }

    /// GNOME's own keys, which GTK reads through the portal: without an icon theme it asks for
    /// "gnome", which no runtime has, and falls back to hicolor (no symbolic icons). Adwaita is in
    /// every GNOME runtime and in the Linux system.
    fn gnome_interface() -> HashMap<String, OwnedValue> {
        let (scheme, _) = APPEARANCE.lock().map(|a| *a).unwrap_or((0, (0.21, 0.52, 0.89)));
        let mut m = HashMap::new();
        m.insert("icon-theme".to_owned(), owned(Value::from("Adwaita")));
        m.insert("cursor-theme".to_owned(), owned(Value::from("Adwaita")));
        let gnome_scheme = match scheme {
            1 => "prefer-dark",
            2 => "prefer-light",
            _ => "default",
        };
        m.insert("color-scheme".to_owned(), owned(Value::from(gnome_scheme)));
        m
    }

    fn theme() -> Option<HashMap<String, OwnedValue>> {
        let text = THEME_DOCUMENT.lock().ok()?.clone();
        (!text.is_empty()).then(|| HashMap::from([("document".to_owned(), owned(Value::from(text.as_str())))]))
    }

    fn wm_preferences() -> HashMap<String, OwnedValue> {
        let layout = BUTTON_LAYOUT.lock().map_or(crate::desktop_apps::BUTTONS_PHONE, |l| *l);
        HashMap::from([("button-layout".to_owned(), owned(Value::from(layout)))])
    }

    fn wanted(namespaces: &[String], ns: &str) -> bool {
        namespaces.is_empty()
            || namespaces.iter().any(|n| n == ns || n.strip_suffix('*').is_some_and(|p| ns.starts_with(p)))
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Settings")]
impl Settings {
    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }

    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, HashMap<String, OwnedValue>> {
        let mut out = HashMap::new();
        if Self::wanted(&namespaces, "org.freedesktop.appearance") {
            out.insert("org.freedesktop.appearance".to_owned(), Self::appearance());
        }
        if Self::wanted(&namespaces, "org.gnome.desktop.interface") {
            out.insert("org.gnome.desktop.interface".to_owned(), Self::gnome_interface());
        }
        if Self::wanted(&namespaces, WM_PREFERENCES) {
            out.insert(WM_PREFERENCES.to_owned(), Self::wm_preferences());
        }
        if Self::wanted(&namespaces, THEME_NAMESPACE)
            && let Some(theme) = Self::theme()
        {
            out.insert(THEME_NAMESPACE.to_owned(), theme);
        }
        out
    }

    fn read(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedValue> {
        if namespace == "org.freedesktop.appearance"
            && let Some(v) = Self::appearance().remove(key)
        {
            return Ok(v);
        }
        if namespace == "org.gnome.desktop.interface"
            && let Some(v) = Self::gnome_interface().remove(key)
        {
            return Ok(v);
        }
        if namespace == WM_PREFERENCES
            && let Some(v) = Self::wm_preferences().remove(key)
        {
            return Ok(v);
        }
        if namespace == THEME_NAMESPACE
            && let Some(v) = Self::theme().and_then(|mut t| t.remove(key))
        {
            return Ok(v);
        }
        Err(zbus::fdo::Error::Failed("org.freedesktop.portal.Error.NotFound".into()))
    }

    #[zbus(signal)]
    async fn setting_changed(emitter: &SignalEmitter<'_>, namespace: &str, key: &str, value: Value<'_>) -> zbus::Result<()>;
}

struct Access;

#[zbus::interface(name = "org.freedesktop.impl.portal.Access")]
impl Access {
    #[allow(clippy::too_many_arguments)]
    async fn access_dialog(
        &self,
        _handle: OwnedObjectPath,
        app_id: String,
        _parent_window: String,
        title: String,
        subtitle: String,
        body: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let grant = text(&options, "grant_label").unwrap_or_else(|| "Allow".to_owned());
        let deny = text(&options, "deny_label").unwrap_or_else(|| "Don't allow".to_owned());
        let detail = [subtitle, body].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
        let verdict = crate::consent::ask_portal(&app_id, &title, &detail, &grant, &deny).await;
        (if verdict == "allow" { 0 } else { 1 }, HashMap::new())
    }
}

struct AppChooser;

#[zbus::interface(name = "org.freedesktop.impl.portal.AppChooser")]
impl AppChooser {
    async fn choose_application(
        &self,
        _handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        choices: Vec<String>,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let last = text(&options, "last_choice").filter(|l| choices.contains(l));
        let Some(choice) = last.or_else(|| choices.first().cloned()) else { return (1, HashMap::new()) };
        let mut r = HashMap::new();
        r.insert("choice".to_owned(), owned(Value::from(choice)));
        (0, r)
    }

    fn update_choices(&self, _handle: OwnedObjectPath, _choices: Vec<String>) {}
}

/// Share for the Linux apps: what an app shares opens the shell's share sheet (people, Linux and
/// Android apps). `dev.enzim.Share1` at /dev/enzim/Share1 on the session bus:
///   ShareFiles(as files, s text)   files: regular files in the user's folders or the shared
///                                  folder (nothing else of the system), at most 50
pub const SHARE_NAME: &str = "dev.enzim.Share1";
pub const SHARE_PATH: &str = "/dev/enzim/Share1";

struct Share {
    notes: mpsc::UnboundedSender<PortalNote>,
}

/// A file an app may share: a regular file under the people's folders or the shared folder,
/// after symlinks are resolved
pub fn shareable(p: &str) -> Option<std::path::PathBuf> {
    let c = std::fs::canonicalize(p).ok()?;
    let ok_place = ["/home/", "/root/", "/androidcache/", "/media/sdcard/"].iter().any(|d| c.starts_with(d));
    (ok_place && c.is_file()).then_some(c)
}

#[zbus::interface(name = "dev.enzim.Share1")]
impl Share {
    fn share_files(&self, files: Vec<String>, text: String) -> zbus::fdo::Result<()> {
        if files.len() > 50 || text.len() > 64 * 1024 {
            return Err(zbus::fdo::Error::InvalidArgs("too much to share".into()));
        }
        let files: Vec<std::path::PathBuf> = files.iter().filter_map(|f| shareable(f)).collect();
        if files.is_empty() && text.trim().is_empty() {
            return Err(zbus::fdo::Error::InvalidArgs("nothing that can be shared".into()));
        }
        let _ = self.notes.send(PortalNote::Share(files, text));
        Ok(())
    }
}

struct Email {
    notes: mpsc::UnboundedSender<PortalNote>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Email")]
impl Email {
    fn compose_email(
        &self,
        _handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let list = |key: &str| -> Vec<String> {
            options.get(key).and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default()
        };
        let mut to = list("addresses");
        if let Some(a) = text(&options, "address") {
            to.insert(0, a);
        }
        let mut query = Vec::new();
        for (key, field) in [("cc", "cc"), ("bcc", "bcc")] {
            let v = list(key);
            if !v.is_empty() {
                query.push(format!("{field}={}", uri_escape(&v.join(","))));
            }
        }
        for key in ["subject", "body"] {
            if let Some(v) = text(&options, key) {
                query.push(format!("{key}={}", uri_escape(&v)));
            }
        }
        let mut uri = format!("mailto:{}", to.iter().map(|a| uri_escape(a)).collect::<Vec<_>>().join(","));
        if !query.is_empty() {
            uri.push('?');
            uri.push_str(&query.join("&"));
        }
        let _ = self.notes.send(PortalNote::OpenUri(uri));
        (0, HashMap::new())
    }
}

/// The portal backend, for the shell's lifetime; what it needs the UI for comes out
pub fn subscription() -> Subscription<PortalNote> {
    Subscription::run(|| {
        iced::stream::channel(8, |mut out: iced::futures::channel::mpsc::Sender<PortalNote>| async move {
            crate::notifications::ensure_session_dbus();
            let (tx, mut rx) = mpsc::unbounded_channel();
            let conn = loop {
                let built = async {
                    zbus::connection::Builder::session()?
                        .name(BUS_NAME)?
                        .serve_at(PATH, FileChooser { notes: tx.clone() })?
                        .serve_at(PATH, Settings)?
                        .serve_at(PATH, Access)?
                        .serve_at(PATH, AppChooser)?
                        .serve_at(PATH, Email { notes: tx.clone() })?
                        .serve_at(PATH, Inhibit)?
                        .name(SHARE_NAME)?
                        .serve_at(SHARE_PATH, Share { notes: tx.clone() })?
                        .build()
                        .await
                }
                .await;
                match built {
                    Ok(c) => break c,
                    Err(e) => {
                        eprintln!("[portal] not serving yet: {e}");
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    }
                }
            };
            let _ = CONNECTION.set(conn);
            while let Some(note) = rx.recv().await {
                if out.send(note).await.is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await;
        })
    })
}

#[cfg(test)]
mod tests {
    use super::uri_escape;

    #[test]
    fn names_in_uris() {
        assert_eq!(uri_escape("a b.txt"), "a%20b.txt");
        assert_eq!(uri_escape("ü"), "%C3%BC");
        assert_eq!(uri_escape("x/y"), "x%2Fy");
    }
}
