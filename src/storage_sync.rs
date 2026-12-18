//! Android's media index follows what Linux does in the shared folders.
//!
//! `~/Pictures`, `~/DCIM`, `~/Downloads`, `~/Documents`, `~/Music` and `~/Videos` are bind mounts of
//! Android's shared storage (magisk_module/link-storage.sh): root's of the FUSE view, the apps'
//! user's (`/home/enzimos`) of the folder behind it, /data/media/0. Files Linux writes there are real
//! Android files, but MediaProvider doesn't index Linux's writes (root's through FUSE, nor the
//! ones to the folder behind it): a photo saved or a file downloaded in Linux would be missing from
//! the Gallery and Android's file pickers (and deleted ones would linger).
//! This thread watches those folders with inotify — no wakeups while nothing changes — and asks the
//! Android side to scan what changed (`media.scan`, MediaScannerConnection), batched.

use std::collections::{BTreeSet, HashMap};
use std::ffi::{CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::bridge::{self, BridgeCommand};

/// (Linux folder, Android shared-storage folder)
const LINK_NAMES: [(&str, &str); 6] = [
    ("Pictures", "Pictures"),
    ("DCIM", "DCIM"),
    ("Downloads", "Download"),
    ("Documents", "Documents"),
    ("Music", "Music"),
    ("Videos", "Movies"),
];

/// (Linux folder under `home`, Android shared-storage folder)
fn links_in(home: &Path) -> Vec<(String, &'static str)> {
    LINK_NAMES
        .iter()
        .map(|(linux, android)| (home.join(linux).to_string_lossy().into_owned(), *android))
        .collect()
}

/// The linked folders to watch. The apps' user's (`/home/enzimos`, binds of the folder behind
/// Android's FUSE view, link-storage.sh) when they are linked: every write lands there, root's
/// through FUSE included. Else root's (FUSE binds).
fn links() -> Vec<(String, &'static str)> {
    let apps = links_in(Path::new(crate::paths::APPS_HOME));
    if apps.iter().any(|(d, _)| is_mount_point(d)) {
        return apps;
    }
    links_in(&crate::paths::home())
}

/// `dir` is a mount point (a bind of an Android folder), from this process's mount table
fn is_mount_point(dir: &str) -> bool {
    std::fs::read_to_string("/proc/self/mountinfo").is_ok_and(|t| {
        t.lines().any(|l| l.split(' ').nth(4).is_some_and(|m| m == dir))
    })
}
const ANDROID_ROOT: &str = "/storage/emulated/0";
/// Changes are collected this long after the last one, then scanned together
const SETTLE: Duration = Duration::from_millis(1500);
/// Paths per scan request
const BATCH: usize = 200;

pub fn start() {
    let _ = std::thread::Builder::new().name("storage-sync".into()).spawn(run);
}

/// A bind of an Android folder: a mount point (root's FUSE binds also sit on another device)
fn is_linked(dir: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    if is_mount_point(dir) {
        return true;
    }
    let (Ok(d), Ok(p)) = (std::fs::metadata(dir), std::fs::metadata(crate::paths::home())) else { return false };
    d.dev() != p.dev()
}

/// Hidden entries (file managers' trash, thumbnail caches) and unfinished downloads aren't media
fn skip_name(name: &OsStr) -> bool {
    let n = name.to_string_lossy();
    n.starts_with('.') || n.ends_with(".part") || n.ends_with(".crdownload") || n.ends_with(".tmp") || n.ends_with('~')
}

/// A path in a linked Linux folder as Android names it (`/root/Downloads/x` or
/// `/home/enzimos/Downloads/x` → `/storage/emulated/0/Download/x`)
pub(crate) fn to_android(path: &Path) -> Option<String> {
    let s = path.to_str()?;
    let homes = [crate::paths::home(), PathBuf::from(crate::paths::APPS_HOME)];
    homes.iter().flat_map(|h| links_in(h)).find_map(|(linux, android)| {
        let rest = s.strip_prefix(linux.as_str())?;
        (rest.is_empty() || rest.starts_with('/')).then(|| format!("{ANDROID_ROOT}/{android}{rest}"))
    })
}

struct Watcher {
    fd: i32,
    dirs: HashMap<i32, PathBuf>,
}

impl Watcher {
    /// Watch `dir` and the folders under it (not hidden ones)
    fn add_tree(&mut self, dir: &Path) {
        let Ok(c) = CString::new(dir.as_os_str().as_bytes()) else { return };
        let mask = libc::IN_CLOSE_WRITE
            | libc::IN_MOVED_TO
            | libc::IN_MOVED_FROM
            | libc::IN_DELETE
            | libc::IN_CREATE
            | libc::IN_ONLYDIR;
        let wd = unsafe { libc::inotify_add_watch(self.fd, c.as_ptr(), mask) };
        if wd < 0 {
            log::warn!("storage sync: can't watch {}", dir.display());
            return;
        }
        self.dirs.insert(wd, dir.to_path_buf());
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) && !skip_name(&e.file_name()) {
                    self.add_tree(&e.path());
                }
            }
        }
    }
}

/// Files under a folder that just moved in (each needs its own scan entry)
fn files_under(dir: &Path, out: &mut BTreeSet<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if skip_name(&e.file_name()) {
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => files_under(&e.path(), out),
            Ok(_) => {
                out.insert(e.path());
            }
            Err(_) => {}
        }
    }
}

fn scan(paths: &mut BTreeSet<PathBuf>) {
    let list: Vec<String> = std::mem::take(paths)
        .iter()
        .filter_map(|p| to_android(p))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for chunk in list.chunks(BATCH) {
        // its own short connection: the reply is read, not left to pile up on the command stream
        let _: Vec<serde_json::Value> = bridge::query_items(&BridgeCommand::Service {
            request: serde_json::json!({ "op": "media.scan", "paths": chunk }),
        });
    }
    if !list.is_empty() {
        log::info!("storage sync: {} path(s) sent to the media index", list.len());
    }
}

fn run() {
    // The folders are linked once the phone's storage unlocks (after boot): look every 30 s until
    // then; afterwards this thread only wakes when a file changes
    while !links().iter().any(|(d, _)| is_linked(d)) {
        std::thread::sleep(Duration::from_secs(30));
    }
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        log::warn!("storage sync: inotify unavailable");
        return;
    }
    let mut w = Watcher { fd, dirs: HashMap::new() };
    for (dir, _) in links() {
        if is_linked(&dir) {
            w.add_tree(Path::new(&dir));
        }
    }
    log::info!("storage sync: watching {} folders", w.dirs.len());

    let mut pending: BTreeSet<PathBuf> = BTreeSet::new();
    let mut last_change = Instant::now();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        // block until a change; with changes pending, only until they've settled
        let timeout = if pending.is_empty() {
            -1
        } else {
            SETTLE.saturating_sub(last_change.elapsed()).as_millis() as i32
        };
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let r = unsafe { libc::poll(&mut pfd, 1, timeout) };
        if r == 0 {
            scan(&mut pending);
            continue;
        }
        if r < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            continue;
        }
        let mut off = 0usize;
        let head = std::mem::size_of::<libc::inotify_event>();
        while off + head <= n as usize {
            let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
            let name_bytes = &buf[off + head..off + head + ev.len as usize];
            off += head + ev.len as usize;
            let name_end = name_bytes.iter().position(|b| *b == 0).unwrap_or(name_bytes.len());
            let name = OsStr::from_bytes(&name_bytes[..name_end]);
            if ev.mask & libc::IN_IGNORED != 0 {
                w.dirs.remove(&ev.wd);
                continue;
            }
            let Some(dir) = w.dirs.get(&ev.wd).cloned() else { continue };
            if name.is_empty() || skip_name(name) {
                continue;
            }
            let path = dir.join(name);
            let is_dir = ev.mask & libc::IN_ISDIR != 0;
            if is_dir {
                if ev.mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                    // a new folder: watch it; one moved in brings its files along
                    w.add_tree(&path);
                    files_under(&path, &mut pending);
                } else if ev.mask & (libc::IN_DELETE | libc::IN_MOVED_FROM) != 0 {
                    // gone with its contents: a scan of the parent drops their entries
                    pending.insert(dir.clone());
                }
            } else if ev.mask & (libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_DELETE) != 0 {
                pending.insert(path);
            }
            last_change = Instant::now();
        }
        if pending.len() >= BATCH * 5 {
            scan(&mut pending);
        }
    }
    unsafe { libc::close(fd) };
}
