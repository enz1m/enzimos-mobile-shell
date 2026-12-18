//! Settings → System → Backup → Linux: the Linux side's own data in one archive, kept in Android's
//! shared Documents (`Documents/enzimOS backups/`), which outlives a reinstall of enzimOS and which
//! Android's backup can take along. In it: the apps' user's home (mail accounts, notes, app
//! settings), the browser's (bookmarks, history, its settings) and the shell's settings and learned
//! data. Not in it: caches, and the shared folders (Pictures, Documents, Downloads …: Android's
//! storage already). Restoring puts those files back; the shell restarts to read its own.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the archives go (Android's Documents, as the apps' user sees it)
pub(crate) fn dir() -> PathBuf {
    let docs = Path::new(crate::paths::APPS_HOME).join("Documents");
    let dir = docs.join("enzimOS backups");
    // (the folder's name before enzimOS took its own: renamed the first time it is looked at)
    let old = docs.join("enzUI backups");
    if old.is_dir() && !dir.exists() {
        let _ = std::fs::rename(&old, &dir);
    }
    dir
}

/// A backup's file name: `enzimos-linux-<time>[-auto].tar.zst` (`enzui-linux-` before the rename)
fn is_archive_name(name: &str) -> bool {
    (name.starts_with("enzimos-linux-") || name.starts_with("enzui-linux-"))
        && name.ends_with(".tar.zst")
        && !name.contains('/')
}

/// What goes in (relative to /), and what of it stays out
const PATHS: [&str; 4] = ["home/enzimos", "home/enzimweb", "root/.config", "root/.local/share/enzimos-mobile"];
/// What a backup made before the enzimos names holds under its old names, and where it goes back to
const RENAMED: [(&str, &str); 6] = [
    ("home/enzui", "home/enzimos"),
    ("home/enzweb", "home/enzimweb"),
    ("root/.local/share/enzui", "root/.local/share/enzimos-mobile"),
    ("root/.config/enzui-mobile", "root/.config/enzimos-mobile"),
    ("root/.config/phone-shell", "root/.config/enzimos-mobile"),
    ("root/.config/enzim-phone", "root/.config/enzimos-phone"),
];
const EXCLUDE: [&str; 11] = [
    "home/enzimos/Pictures",
    "home/enzimos/DCIM",
    "home/enzimos/Downloads",
    "home/enzimos/Documents",
    "home/enzimos/Music",
    "home/enzimos/Videos",
    "home/enzimweb/Downloads",
    "*/.cache",
    "*/Cache",
    "*/cache2",
    "*/GPUCache",
];

/// An archive: file name, size in bytes, modification time (seconds since the epoch)
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Archive {
    pub name: String,
    pub bytes: u64,
    pub when: u64,
}

/// The archives there are, newest first
pub(crate) fn list() -> Vec<Archive> {
    let Ok(rd) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut out: Vec<Archive> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_archive_name(&name) {
                return None;
            }
            let meta = e.metadata().ok()?;
            let when = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some(Archive { name, bytes: meta.len(), when })
        })
        .collect();
    out.sort_by(|a, b| b.when.cmp(&a.when));
    out
}

/// Automatic backups: one a week, the last AUTO_KEEP kept (the ones made by hand stay)
pub(crate) const AUTO_EVERY_SECS: u64 = 7 * 24 * 3600;
pub(crate) const AUTO_KEEP: usize = 3;

/// An automatic backup is due: none yet, or the newest is older than a week
pub(crate) fn due(now: u64, archives: &[Archive]) -> bool {
    archives.iter().map(|a| a.when).max().is_none_or(|newest| now.saturating_sub(newest) >= AUTO_EVERY_SECS)
}

/// Free space where the archives go, in bytes (None: unknown)
fn free_bytes() -> Option<u64> {
    let d = dir();
    let probe = if d.exists() { d } else { Path::new(crate::paths::APPS_HOME).join("Documents") };
    let out = Command::new("df").arg("-k").arg("--output=avail").arg(&probe).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().nth(1)?.trim().parse::<u64>().ok().map(|k| k * 1024)
}

/// Room for one more archive: what the last one took, and 500 MB left over (the phone's own use
/// comes first)
pub(crate) fn room_for_one(archives: &[Archive]) -> bool {
    let last = archives.first().map_or(64 << 20, |a| a.bytes);
    free_bytes().is_none_or(|free| free > last + (500 << 20))
}

/// The automatic archives beyond the newest AUTO_KEEP go
pub(crate) fn prune_auto() {
    let mut auto: Vec<Archive> = list().into_iter().filter(|a| a.name.ends_with("-auto.tar.zst")).collect();
    auto.sort_by(|a, b| b.when.cmp(&a.when));
    for a in auto.into_iter().skip(AUTO_KEEP) {
        let _ = delete(&a.name);
    }
}

/// Back up now (blocking: a few seconds). The archive's name carries its time (and `-auto` for
/// an automatic one).
pub(crate) fn back_up(stamp: &str, auto: bool) -> Result<Archive, String> {
    let dir = dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = format!("enzimos-linux-{stamp}{}.tar.zst", if auto { "-auto" } else { "" });
    let path = dir.join(&name);
    let tmp = dir.join(format!(".{name}.part"));
    // (at low priority: an automatic one runs while the phone is in use)
    let mut cmd = Command::new("nice");
    cmd.arg("-n").arg("19").arg("tar");
    cmd.arg("-C").arg("/").arg("--zstd").arg("-cf").arg(&tmp);
    cmd.arg("--warning=no-file-changed").arg("--ignore-failed-read");
    for e in EXCLUDE {
        cmd.arg(format!("--exclude={e}"));
    }
    for p in PATHS {
        if Path::new("/").join(p).exists() {
            cmd.arg(p);
        }
    }
    let out = cmd.output().map_err(|e| format!("tar: {e}"))?;
    // (1: some file changed while it was read: the archive is still good)
    if !out.status.success() && out.status.code() != Some(1) {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("tar failed").to_owned());
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    Ok(Archive { name, bytes, when })
}

/// Put an archive's files back (blocking). Only names this module writes are accepted, and only
/// paths under what it backs up are extracted.
pub(crate) fn restore(name: &str) -> Result<(), String> {
    if !is_archive_name(name) {
        return Err("not a backup".into());
    }
    let path = dir().join(name);
    // the archive sits in Android's shared storage, where any app with storage access can write:
    // only what a backup of ours holds is put back (as root)
    let listing = Command::new("tar").arg("--zstd").arg("-tvf").arg(&path).output().map_err(|e| format!("tar: {e}"))?;
    if !listing.status.success() {
        return Err("not a readable backup".into());
    }
    check_listing(&String::from_utf8_lossy(&listing.stdout))?;
    let mut cmd = Command::new("tar");
    cmd.arg("-C").arg("/").arg("--zstd").arg("-xpf").arg(&path);
    // only what's backed up is taken out (GNU tar drops a leading `/` and refuses `..` itself)
    cmd.arg("--keep-directory-symlink");
    // (an archive from before the enzimos names: its folders back under the new ones)
    for (old, new) in RENAMED {
        cmd.arg(format!("--transform=s,^{old}\\(/\\|$\\),{new}\\1,"));
    }
    for p in PATHS {
        cmd.arg(p);
    }
    for (old, _) in RENAMED.iter().take(3) {
        cmd.arg(old);
    }
    let out = cmd.output().map_err(|e| format!("tar: {e}"))?;
    // (2 with "Not found in archive": a part this backup doesn't have, e.g. no browser yet)
    let err = String::from_utf8_lossy(&out.stderr);
    let only_missing = err.lines().all(|l| l.contains("Not found in archive") || l.contains("Exiting with failure status"));
    if !out.status.success() && !only_missing {
        return Err(err.lines().last().unwrap_or("tar failed").to_owned());
    }
    Ok(())
}

/// A `tar -tv` listing of a backup: plain files, directories and symbolic links only, no setuid
/// or setgid bit, every path under what's backed up and none climbing out (`..`)
fn check_listing(listing: &str) -> Result<(), String> {
    for line in listing.lines().filter(|l| !l.trim().is_empty()) {
        let mode = line.split_whitespace().next().unwrap_or("");
        let kind = mode.chars().next().unwrap_or('?');
        if !matches!(kind, '-' | 'd' | 'l' | 'h') {
            return Err(format!("refused: a special file ({mode})"));
        }
        let bits: Vec<char> = mode.chars().collect();
        if bits.len() < 10 || matches!(bits[3], 's' | 'S') || matches!(bits[6], 's' | 'S') {
            return Err("refused: a setuid / setgid file".into());
        }
        // the name: after the date and time (6th field on), before a symbolic link's " -> "; a
        // hard link's target (" link to ") must be in the backup too
        let rest = line.split_whitespace().skip(5).collect::<Vec<_>>().join(" ");
        let mut names: Vec<&str> = Vec::new();
        if kind == 'h' {
            let (n, target) = rest.split_once(" link to ").ok_or("refused: a hard link without its target")?;
            names.push(n);
            names.push(target);
        } else {
            names.push(rest.split(" -> ").next().unwrap_or(""));
        }
        for name in names {
            let name = name.trim_start_matches("./");
            if name.split('/').any(|c| c == "..") || name.starts_with('/') {
                return Err("refused: a path outside the backup".into());
            }
            let inside = PATHS.iter().chain(RENAMED.iter().take(3).map(|(old, _)| old)).any(|p| {
                name.trim_end_matches('/') == *p || name.starts_with(&format!("{p}/"))
            });
            if !inside {
                return Err(format!("refused: {name} isn't part of a backup"));
            }
        }
    }
    Ok(())
}

pub(crate) fn delete(name: &str) -> Result<(), String> {
    if !is_archive_name(name) {
        return Err("not a backup".into());
    }
    std::fs::remove_file(dir().join(name)).map_err(|e| e.to_string())
}

/// "2026-12-03-0415" for a local time (seconds since the epoch, the UTC offset added)
pub(crate) fn stamp(local_secs: i64) -> String {
    let days = local_secs.div_euclid(86_400);
    let secs = local_secs.rem_euclid(86_400);
    // civil from days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}-{:02}{:02}", secs / 3600, secs % 3600 / 60)
}

#[cfg(test)]
mod tests {
    use super::stamp;

    #[test]
    fn listing() {
        let ok = "drwx------ enzui/enzui 0 2026-12-03 03:55 home/enzui/\n-rw-r--r-- root/root 12 2026-12-03 03:55 root/.config/enzui/x.json\nlrwxrwxrwx enzui/enzui 0 2026-12-03 03:55 home/enzui/.local/a -> b c\nhrw-r--r-- enzimweb/enzimweb 0 2026-12-03 03:55 home/enzimweb/a link to home/enzimweb/b\n";
        assert!(super::check_listing(ok).is_ok());
        for bad in [
            "-rwsr-xr-x root/root 10 2026-12-03 03:55 home/enzui/su\n",
            "brw-rw-rw- root/root 8,0 2026-12-03 03:55 home/enzui/sda\n",
            "hrw-r--r-- root/root 0 2026-12-03 03:55 home/enzui/x link to etc/shadow\n",
            "-rw-r--r-- root/root 1 2026-12-03 03:55 etc/passwd\n",
            "-rw-r--r-- root/root 1 2026-12-03 03:55 home/enzui/../../etc/passwd\n",
        ] {
            assert!(super::check_listing(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn weekly() {
        let a = |when| super::Archive { name: String::new(), bytes: 0, when };
        assert!(super::due(1_000_000, &[]));
        assert!(!super::due(1_000_000, &[a(1_000_000 - 3600)]));
        assert!(super::due(1_000_000, &[a(1_000_000 - super::AUTO_EVERY_SECS)]));
    }

    #[test]
    fn stamps() {
        assert_eq!(stamp(0), "1970-01-01-0000");
        assert_eq!(stamp(1_796_271_300), "2026-12-03-0415");
    }
}

impl crate::PhoneShell {
    /// The weekly automatic backup, looked at hourly while charging (from the shell's tick)
    pub(crate) fn auto_backup(&mut self) -> iced::Task<crate::Message> {
        if crate::settings_app::settings_mode()
            || !self.config.backup_auto
            || !self.hw.battery_charging
            || self.backup_checked.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(3600))
        {
            return iced::Task::none();
        }
        self.backup_checked = Some(std::time::Instant::now());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let local = now as i64 + self.utc_offset_sec();
        iced::Task::perform(
            async move {
                let _ = tokio::task::spawn_blocking(move || {
                    let archives = list();
                    if due(now, &archives) && !room_for_one(&archives) {
                        log::warn!("automatic backup skipped: storage nearly full");
                    } else if due(now, &archives) {
                        match back_up(&stamp(local), true) {
                            Ok(a) => log::info!("automatic backup: {} ({} bytes)", a.name, a.bytes),
                            Err(e) => log::warn!("automatic backup failed: {e}"),
                        }
                        prune_auto();
                    }
                })
                .await;
            },
            |()| crate::Message::Noop,
        )
    }
}

