//! Browser downloads reach the user's Downloads (Android / iOS: what a browser downloads is in the
//! phone's Downloads, announced by a "Download complete" notification).
//!
//! The browser runs as the unprivileged `enzimweb` user (`enzim-browser-launch`), so it downloads
//! into `/home/enzimweb/Downloads`: it can reach neither root's home nor Android's shared storage
//! (its FUSE daemon refuses uids that aren't Android apps). This thread watches that folder with
//! inotify; a file the browser has finished writing (closed, then quiet for a moment) is copied
//! into `~/Downloads` — Android's Download folder, so `storage_sync` puts it in Android's media
//! index — and the shell announces it. The browser keeps its own copy, so its Downloads list still
//! opens it.
//!
//! The folder belongs to an untrusted user: only regular files it owns are copied (opened without
//! following links, checked on the open file), so a link or hard link to someone else's file is
//! never published.

use std::collections::HashMap;
use std::ffi::{CString, OsStr};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::Stream;
use iced::Subscription;

/// The browser's download folder (its `HOME` is `/home/enzimweb`).
const WATCHED: &str = "/home/enzimweb/Downloads";
const BROWSER_USER: &str = "enzimweb";
/// The user's Downloads (bind mount of Android's Download folder).
pub fn destination() -> std::path::PathBuf {
    crate::paths::in_home("Downloads")
}
/// A file is done once it has been closed and left alone this long.
const SETTLE: Duration = Duration::from_secs(2);
/// How often a download still being written is reported
const REPORT: Duration = Duration::from_secs(1);

/// What the watcher reports
#[derive(Debug, Clone)]
pub enum Event {
    /// A download is still being written (its name, bytes so far)
    Progress(String, u64),
    /// A download being reported was removed (cancelled) or stopped growing (its name)
    Stopped(String),
    /// Copied into ~/Downloads (the browser's file name; its path there, or why not)
    Done(String, Result<PathBuf, String>),
}

pub fn subscription() -> Subscription<Event> {
    Subscription::run(stream)
}

fn stream() -> impl Stream<Item = Event> {
    iced::stream::channel(8, |mut output: futures::channel::mpsc::Sender<Event>| async move {
        use futures::SinkExt;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let _ = std::thread::Builder::new().name("web-downloads".into()).spawn(move || run(tx));
        while let Some(done) = rx.recv().await {
            if output.send(done).await.is_err() {
                break;
            }
        }
        futures::future::pending::<()>().await;
    })
}

fn browser_uid() -> Option<u32> {
    let name = CString::new(BROWSER_USER).ok()?;
    let pw = unsafe { libc::getpwnam(name.as_ptr()) };
    (!pw.is_null()).then(|| unsafe { (*pw).pw_uid })
}

fn run(tx: tokio::sync::mpsc::UnboundedSender<Event>) {
    let Some(uid) = browser_uid() else {
        log::info!("web downloads: no {BROWSER_USER} user, not watching");
        return;
    };
    let dir = Path::new(WATCHED);
    loop {
        // the folder appears with the browser's first download; look every 30 s until then
        while !dir.is_dir() {
            std::thread::sleep(Duration::from_secs(30));
        }
        if watch(dir, uid, &tx).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// Watches until the folder goes away (Ok) or inotify fails (Err).
fn watch(
    dir: &Path,
    uid: u32,
    tx: &tokio::sync::mpsc::UnboundedSender<Event>,
) -> Result<(), ()> {
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        log::warn!("web downloads: inotify unavailable");
        return Err(());
    }
    struct Fd(i32);
    impl Drop for Fd {
        fn drop(&mut self) {
            unsafe { libc::close(self.0) };
        }
    }
    let fd = Fd(fd);
    let Ok(c) = CString::new(dir.as_os_str().as_bytes()) else { return Err(()) };
    let mask = libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_MODIFY
        | libc::IN_DELETE
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF
        | libc::IN_ONLYDIR;
    if unsafe { libc::inotify_add_watch(fd.0, c.as_ptr(), mask) } < 0 {
        return Ok(());
    }
    log::info!("web downloads: watching {}", dir.display());
    let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
    // files being written: (first write, last write, last report) for the progress notification
    let mut writing: HashMap<PathBuf, (Instant, Instant, Option<Instant>)> = HashMap::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let timeout = pending
            .values()
            .map(|at| SETTLE.saturating_sub(at.elapsed()))
            .chain((!writing.is_empty()).then_some(REPORT))
            .min()
            .map(|d| d.as_millis() as i32 + 1)
            .unwrap_or(-1);
        let mut pfd = libc::pollfd { fd: fd.0, events: libc::POLLIN, revents: 0 };
        let r = unsafe { libc::poll(&mut pfd, 1, timeout) };
        if r < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return Err(());
        }
        if r > 0 {
            let n = unsafe { libc::read(fd.0, buf.as_mut_ptr().cast(), buf.len()) };
            let head = std::mem::size_of::<libc::inotify_event>();
            let mut off = 0usize;
            while n > 0 && off + head <= n as usize {
                let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
                let name = &buf[off + head..off + head + ev.len as usize];
                off += head + ev.len as usize;
                if ev.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_IGNORED) != 0 {
                    return Ok(());
                }
                let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
                let name = OsStr::from_bytes(&name[..end]);
                if name.is_empty() || ev.mask & libc::IN_ISDIR != 0 || name.as_bytes().starts_with(b".") {
                    continue;
                }
                let path = dir.join(name);
                // gone (cancelled) or renamed away (WebKit's `x.wkdownload` becoming `x`, which
                // arrives as its own MOVED_TO): no longer being written
                if ev.mask & (libc::IN_DELETE | libc::IN_MOVED_FROM) != 0 {
                    if writing.remove(&path).is_some_and(|w| w.2.is_some()) && ev.mask & libc::IN_DELETE != 0 {
                        let _ = tx.send(Event::Stopped(shown_name(name)));
                    }
                    pending.remove(&path);
                    continue;
                }
                if ev.mask & libc::IN_MODIFY != 0 {
                    // written again: not finished after all (WebKit creates the file empty, closes
                    // it, then writes it; that first close is no download)
                    pending.remove(&path);
                    let now = Instant::now();
                    writing.entry(path).and_modify(|w| w.1 = now).or_insert((now, now, None));
                    continue;
                }
                writing.remove(&path);
                // only finished names are handed over
                if !unfinished(name) {
                    pending.insert(path, Instant::now());
                }
            }
        }
        // a download written for a while is reported every second (quick ones never are);
        // one quiet for long (paused, stalled) stops being reported
        writing.retain(|path, w| {
            let alive = w.1.elapsed() < Duration::from_secs(30);
            if !alive && w.2.is_some()
                && let Some(name) = path.file_name()
            {
                let _ = tx.send(Event::Stopped(shown_name(name)));
            }
            alive
        });
        for (path, w) in writing.iter_mut() {
            if w.0.elapsed() >= REPORT && w.2.is_none_or(|at| at.elapsed() >= REPORT) {
                w.2 = Some(Instant::now());
                if let (Ok(meta), Some(name)) = (std::fs::symlink_metadata(&*path), path.file_name()) {
                    let _ = tx.send(Event::Progress(shown_name(name), meta.len()));
                }
            }
        }
        let settled: Vec<PathBuf> =
            pending.iter().filter(|(_, at)| at.elapsed() >= SETTLE).map(|(p, _)| p.clone()).collect();
        for path in settled {
            pending.remove(&path);
            let source = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match hand_over(&path, uid) {
                Ok(Some(dest)) => {
                    log::info!("web downloads: {} → {}", path.display(), dest.display());
                    let _ = tx.send(Event::Done(source.clone(), Ok(dest)));
                }
                Ok(None) => {}
                Err(e) => {
                    log::warn!("web downloads: {}: {e}", path.display());
                    let _ = tx.send(Event::Done(source.clone(), Err(e)));
                }
            }
        }
    }
}

/// WebKit writes a download as `name.wkdownload`, renamed to `name` when complete
const WEBKIT_PART: &str = ".wkdownload";

/// Hidden files and the browser's / WebKit's in-progress names
fn unfinished(name: &OsStr) -> bool {
    let n = name.to_string_lossy();
    n.starts_with('.')
        || n.ends_with(WEBKIT_PART)
        || n.ends_with(".part")
        || n.ends_with(".download")
        || n.ends_with(".tmp")
        || n.ends_with('~')
}

/// A download's name as people know it (without WebKit's in-progress suffix)
fn shown_name(name: &OsStr) -> String {
    let n = name.to_string_lossy();
    n.strip_suffix(WEBKIT_PART).unwrap_or(&n).to_owned()
}

/// Copy a finished download into the user's Downloads; `None` when it is gone or not the
/// browser's own regular file.
fn hand_over(path: &Path, uid: u32) -> Result<Option<PathBuf>, String> {
    let mut src = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(_) => return Ok(None),
    };
    let meta = src.metadata().map_err(|e| e.to_string())?;
    // nothing in it yet is the browser's placeholder, not a download
    if !meta.is_file() || meta.uid() != uid || meta.nlink() != 1 || meta.len() == 0 {
        return Ok(None);
    }
    let name = path.file_name().ok_or("no name")?;
    let dest_dir = destination();
    let dest_dir = dest_dir.as_path();
    let dest = free_name(dest_dir, name);
    let part = dest_dir.join(format!(".{}.part", dest.file_name().unwrap_or(name).to_string_lossy()));
    let copied = (|| {
        let mut out = std::fs::File::create(&part)?;
        let mut chunk = vec![0u8; 256 * 1024];
        loop {
            let n = src.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut out, &chunk[..n])?;
        }
        out.sync_all()?;
        std::fs::rename(&part, &dest)
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(format!("{} not copied to Downloads: {e}", name.to_string_lossy()));
    }
    Ok(Some(dest))
}

/// `name`, or `name (1).ext`, `name (2).ext`, … — never over a file already there
fn free_name(dir: &Path, name: &OsStr) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (1..1000)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|c| !c.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_names_number_like_browsers() {
        let dir = std::env::temp_dir().join(format!("webdl-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, OsStr::new("a.pdf")), dir.join("a.pdf"));
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        assert_eq!(free_name(&dir, OsStr::new("a.pdf")), dir.join("a (1).pdf"));
        std::fs::write(dir.join("a (1).pdf"), b"x").unwrap();
        assert_eq!(free_name(&dir, OsStr::new("a.pdf")), dir.join("a (2).pdf"));
        std::fs::write(dir.join("noext"), b"x").unwrap();
        assert_eq!(free_name(&dir, OsStr::new("noext")), dir.join("noext (1)"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn android_targets() {
        assert_eq!(exec_with_target("enzim-browser %U", "https://a.b/?q=1").as_deref(), Some("enzim-browser 'https://a.b/?q=1'"));
        assert_eq!(exec_with_target("reader", "/home/enzimos/Documents/x y.pdf").as_deref(), Some("reader '/home/enzimos/Documents/x y.pdf'"));
        assert_eq!(exec_with_target("photos %f --x", "/a/it's.jpg").as_deref(), Some("photos \"/a/it's.jpg\" --x"));
        assert_eq!(exec_with_target("photos %f", "/a/'\".jpg"), None);
        assert!(android_target_allowed("https://example.org", false));
        assert!(android_target_allowed("mailto:a@b.c", false));
        assert!(!android_target_allowed("file:///etc/passwd", false));
        assert!(!android_target_allowed("javascript:alert(1)", false));
        assert!(android_target_allowed("/androidcache/opened/1/a.jpg", true));
        assert!(android_target_allowed("/home/enzimos/Pictures/a.jpg", true));
        assert!(!android_target_allowed("/home/enzimos/.ssh/id", true));
        assert!(!android_target_allowed("/androidcache/opened/../wayland-0", true));
        assert!(!android_target_allowed("/home/enzimos/Pictures/a\nb", true));
    }

    #[test]
    fn in_progress_names_wait() {
        assert!(unfinished(OsStr::new(".x")));
        assert!(unfinished(OsStr::new("x.part")));
        assert!(unfinished(OsStr::new("100Mb.dat.wkdownload")));
        assert_eq!(shown_name(OsStr::new("100Mb.dat.wkdownload")), "100Mb.dat");
        assert!(!unfinished(OsStr::new("report.pdf")));
    }
}

/// Open a handed-over download with its default app (the notification's tap), or the Downloads
/// folder when nothing opens its kind of file.
pub fn open(path: PathBuf) {
    let _ = std::thread::Builder::new().name("web-download-open".into()).spawn(move || {
        // (the app runs as the apps' user, who can't open root's home)
        let run = |target: &Path| xdg_open(crate::paths::for_apps(target).as_os_str());
        if !path.exists() || !run(&path) {
            run(&destination());
        }
    });
}

/// A file or URL in its default Linux app (blocks until xdg-open has handed it over)
pub fn xdg_open(target: &OsStr) -> bool {
    use std::os::unix::process::CommandExt;
    std::process::Command::new("xdg-open")
        .arg(target)
        .env("ENZ_FORM_FACTOR", "phone")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .status()
        .is_ok_and(|s| s.success())
}

/// What an Android app may ask to open (EnzOpen in the app: gesture `open_uri:` / `open_file:`):
/// web and mail links, and files in the app's hand-over folder or the shared folders linked into
/// the apps' home
pub fn android_target_allowed(target: &str, is_file: bool) -> bool {
    if target.chars().any(char::is_control) {
        return false;
    }
    if is_file {
        let p = Path::new(target);
        let in_handover = p.starts_with("/androidcache/opened");
        let in_linked = ["Pictures", "DCIM", "Downloads", "Documents", "Music", "Videos"]
            .iter()
            .any(|d| p.starts_with(Path::new(crate::paths::APPS_HOME).join(d)));
        p.is_absolute()
            && (in_handover || in_linked)
            && !p.components().any(|c| matches!(c, std::path::Component::ParentDir))
    } else {
        let lower = target.to_ascii_lowercase();
        ["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s))
    }
}

/// The desktop id of the default Linux app for an Android hand-over (a link's scheme, a file's type)
pub fn android_target_app(target: &str, is_file: bool) -> Option<String> {
    let query = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("xdg-mime")
            .args(args)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty() && !s.contains(char::is_whitespace)).then_some(s)
    };
    let mime = if is_file {
        query(&["query", "filetype", target])?
    } else {
        format!("x-scheme-handler/{}", target.split(':').next()?.to_ascii_lowercase())
    };
    query(&["query", "default", &mime])
}

/// A desktop entry's Exec with `target` in place of its file / URL field code (appended when it
/// has none). None when `target` can't be quoted for it.
pub fn exec_with_target(exec: &str, target: &str) -> Option<String> {
    let quoted = if !target.contains('\'') {
        format!("'{target}'")
    } else if !target.contains('"') {
        format!("\"{target}\"")
    } else {
        return None;
    };
    let mut done = false;
    let mut out: Vec<String> = Vec::new();
    for tok in exec.split_whitespace() {
        if !done && matches!(tok, "%u" | "%U" | "%f" | "%F") {
            out.push(quoted.clone());
            done = true;
        } else {
            out.push(tok.to_owned());
        }
    }
    if !done {
        out.push(quoted);
    }
    Some(out.join(" "))
}

/// xdg-open, in its own thread
pub fn xdg_open_in_background(target: String) {
    let _ = std::thread::Builder::new().name("android-open".into()).spawn(move || {
        if !xdg_open(OsStr::new(&target)) {
            eprintln!("[open] nothing opened {target:?}");
        }
    });
}
