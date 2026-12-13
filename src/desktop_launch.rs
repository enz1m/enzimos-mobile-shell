//! Desktop mode: apps started from the desktop (its Apps panel, the launcher) run as the phone's own
//! apps (as root, with the user's data and the phone's session bus, one instance shared with the
//! phone) and window forwarding shows them on the desktop, where they stay until the monitor goes.
//! Started inside the desktop session they would run as its user `alarm`, with another home.
//!
//! The desktop session asks through a FIFO in its runtime dir (one desktop-entry id a line); only
//! apps in the phone shell's own app list are started (see `Message::DesktopLaunch`): Linux apps
//! and Android apps (one at a time, on its virtual display; the compositor forwards it).

use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::time::Duration;

use futures::SinkExt;
use iced::Subscription;
use iced::futures::Stream;

/// Sent (as a request) when the desktop session's FIFO goes: the session ended
pub const SESSION_GONE: &str = "\u{1}gone";

/// Made by desktop/displaylink/desktop-session.sh, writable by the desktop's user
pub const FIFO: &str = "/androidcache/hypr-run/phone-launch";
/// The phone's apps for the desktop's menu (`phone-apps`): name, desktop-entry id, icon, a line each
const APP_LIST: &str = "/androidcache/hypr-run/phone-apps.tsv";

/// Write the apps the phone starts for the desktop (those `Message::DesktopLaunch` accepts)
pub(crate) fn write_app_list(apps: &[crate::desktop_apps::DesktopApp]) {
    use std::fmt::Write as _;
    let mut out = String::new();
    // (Android apps too: the compositor shows the one running as a desktop window)
    for a in apps.iter().filter(|a| !a.id.starts_with("builtin:")) {
        let icon = match &a.icon {
            crate::desktop_apps::AppIconSource::Svg(p) | crate::desktop_apps::AppIconSource::Png(p) => p.to_string_lossy().into_owned(),
            crate::desktop_apps::AppIconSource::Fallback { .. } => a.icon_name.clone(),
        };
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        let _ = writeln!(out, "{}\t{}\t{}", clean(&a.name), clean(&a.id), clean(&icon));
    }
    let tmp = format!("{APP_LIST}.tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, APP_LIST);
    }
    write_android_entries(apps);
}

/// The desktop session's extra data dir (desktop-session.sh puts it first in XDG_DATA_DIRS)
const DESKTOP_APPS_DIR: &str = "/androidcache/hypr-run/share/applications";
const ANDROID_ENTRY_PREFIX: &str = "phone-android-";
/// The phone app a desktop entry here stands for
const PHONE_APP_KEY: &str = "X-Enzim-Phone-App=";

/// Desktop entries for the phone's Android apps, so the desktop shell's Search and Apps list
/// them (its Linux apps have their own); launching one comes back through the FIFO as its file
/// name (`launch-desktop-app phone-android-N.desktop`, see [`phone_app_of`])
fn write_android_entries(apps: &[crate::desktop_apps::DesktopApp]) {
    let dir = std::path::Path::new(DESKTOP_APPS_DIR);
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let clean = |s: &str| s.replace(['\n', '\r'], " ");
    let mut written = std::collections::HashSet::new();
    for (n, a) in apps.iter().filter(|a| a.id.starts_with(crate::desktop_apps::ANDROID_PREFIX)).enumerate() {
        let name = format!("{ANDROID_ENTRY_PREFIX}{n}.desktop");
        let icon = match &a.icon {
            crate::desktop_apps::AppIconSource::Png(p) | crate::desktop_apps::AppIconSource::Svg(p) => {
                p.to_string_lossy().into_owned()
            }
            crate::desktop_apps::AppIconSource::Fallback { .. } => "android".to_owned(),
        };
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment=Android app\nIcon={}\n\
             Exec=/opt/enzimos-shell/scripts/launch-desktop-app {name}\nCategories=X-Android;\n{PHONE_APP_KEY}{}\n",
            clean(&a.name),
            clean(&icon),
            clean(&a.id),
        );
        let path = dir.join(&name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            let tmp = dir.join(format!(".{name}.tmp"));
            if std::fs::write(&tmp, &text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        written.insert(name);
    }
    // apps uninstalled since
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(ANDROID_ENTRY_PREFIX) && !written.contains(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// The phone app a desktop entry the phone wrote stands for (`phone-android-N.desktop`), if any
pub(crate) fn phone_app_of(desktop_id: &str) -> Option<String> {
    if !desktop_id.starts_with(ANDROID_ENTRY_PREFIX) || desktop_id.contains('/') || !desktop_id.ends_with(".desktop") {
        return None;
    }
    let text = std::fs::read_to_string(std::path::Path::new(DESKTOP_APPS_DIR).join(desktop_id)).ok()?;
    text.lines().find_map(|l| l.strip_prefix(PHONE_APP_KEY)).map(str::to_owned)
}

pub fn subscription() -> Subscription<String> {
    Subscription::run(requests)
}

fn requests() -> impl Stream<Item = String> {
    iced::stream::channel(8, |mut output: futures::channel::mpsc::Sender<String>| async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let _ = std::thread::Builder::new().name("desktop-launch".into()).spawn(move || read_fifo(tx));
        while let Some(id) = rx.recv().await {
            let _ = output.send(id).await;
        }
    })
}

/// The desktop's display socket (desktop-session.sh links Hyprland's here)
const DESKTOP_DISPLAY: &str = "/androidcache/hypr-run/wayland-1";

/// A desktop session runs: its display answers (a FIFO left by a session that ended without its
/// cleanup — the dock pulled — is not one)
pub(crate) fn session_alive() -> bool {
    std::os::unix::net::UnixStream::connect(DESKTOP_DISPLAY).is_ok()
}

/// Both desktop services sleep until the session creates its runtime directory
/// and FIFO. Watch before rechecking the path so a concurrent start cannot be lost.
pub(crate) fn wait_for_session() {
    use std::os::fd::{FromRawFd, OwnedFd};
    let retry = || std::thread::sleep(Duration::from_secs(2));
    if std::path::Path::new(FIFO).exists() {
        // The socket may still be starting, or this FIFO may be stale.
        return retry();
    }
    // SAFETY: no pointer arguments. The returned descriptor belongs to this thread.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return retry();
    }
    // SAFETY: fd was just created and is valid and uniquely owned.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mask = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
    for (parent, child) in [
        (c"/androidcache", "/androidcache/hypr-run"),
        (c"/androidcache/hypr-run", FIFO),
    ] {
        // SAFETY: parent is a nul-terminated static string.
        if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), parent.as_ptr(), mask) } < 0 {
            return retry();
        }
        if !std::path::Path::new(child).exists() {
            let mut event = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: event is one writable pollfd. A failed watch falls back to a delayed retry.
            if unsafe { libc::poll(&mut event, 1, -1) } < 0 {
                retry();
            }
            return;
        }
    }
}

/// Read requests while the FIFO exists and its session runs; a new desktop session makes a new
/// one (its runtime dir is recreated), so the open one is dropped when the path stops naming it
fn read_fifo(tx: tokio::sync::mpsc::UnboundedSender<String>) {
    // the FIFO a session already reported gone (stale): not announced again until a new one
    let mut stale: Option<u64> = None;
    loop {
        let fifo = std::fs::metadata(FIFO).ok().filter(|m| m.file_type().is_fifo());
        let Some(meta) = fifo.filter(|m| stale != Some(m.ino()) && session_alive()) else {
            wait_for_session();
            continue;
        };
        // read-write (Linux allows it on a FIFO): opening doesn't wait for a writer, and with
        // ourselves as one, poll sleeps until a request comes instead of reporting hang-ups
        let Ok(mut file) = std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(FIFO) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        // a desktop session listens: the phone's app list for its menu (an empty request)
        if tx.send(String::new()).is_err() {
            return;
        }
        let mut pending = String::new();
        loop {
            let mut pfd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd
            let r = unsafe { libc::poll(&mut pfd, 1, 2000) };
            let replaced = std::fs::metadata(FIFO).map_or(true, |m| m.ino() != meta.ino());
            if r > 0 && pfd.revents & libc::POLLIN != 0 {
                let mut buf = [0u8; 512];
                match file.read(&mut buf) {
                    Ok(n) if n > 0 => {
                        pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                        while let Some(i) = pending.find('\n') {
                            let id = pending[..i].trim().to_owned();
                            pending.drain(..=i);
                            if !id.is_empty() && id.len() < 256 && tx.send(id).is_err() {
                                return;
                            }
                        }
                    }
                    _ => {}
                }
            }
            // its desktop ended without removing the FIFO (or the FIFO went): gone
            let dead = !replaced && r == 0 && !session_alive();
            if replaced || dead {
                if dead || std::fs::metadata(FIFO).is_err() {
                    let _ = tx.send(SESSION_GONE.to_owned());
                }
                if dead {
                    stale = Some(meta.ino());
                }
                break;
            }
        }
    }
}
