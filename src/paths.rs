//! The shell's home folder and the folders under it, from `$HOME` (`/root`: the shell runs as root),
//! and the home of the ordinary user the enzim apps run as (`enzimos`, `enzimos-app-launch`;
//! docs/SECURITY.md).

use std::path::PathBuf;

/// `$HOME`, or `/root` when it isn't set
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/root"))
}

/// Active notifications and optional notification history share the shell state directory.
pub fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/state"))
        .join("enzimos-mobile")
}

/// A path under the home folder (`in_home("Downloads")`)
pub fn in_home(rel: &str) -> PathBuf {
    home().join(rel)
}

/// The home of the ordinary user the enzim apps run as (`enzimos-app-launch`)
pub const APPS_HOME: &str = "/home/enzimos";

/// Android's shared folders, linked into both homes (magisk_module/link-storage.sh)
const LINKED: [&str; 6] = ["Pictures", "DCIM", "Downloads", "Documents", "Music", "Videos"];

/// `path` as an app finds it: a file in one of root's linked shared folders under the apps'
/// user's home (`/root/Downloads/x` → `/home/enzimos/Downloads/x`, the same file), when linked
/// there; anything else unchanged
pub fn for_apps(path: &std::path::Path) -> PathBuf {
    let Ok(rest) = path.strip_prefix(home()) else { return path.to_path_buf() };
    let linked = rest.components().next().is_some_and(|c| LINKED.iter().any(|l| c.as_os_str() == *l));
    let theirs = PathBuf::from(APPS_HOME).join(rest);
    if linked && theirs.exists() { theirs } else { path.to_path_buf() }
}

