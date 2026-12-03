//! Settings → System → Backup → Linux: the Linux side's own data in one archive, kept in Android's
//! shared Documents (`Documents/enzUI backups/`), which outlives a reinstall of enzUI and which
//! Android's backup can take along. In it: the apps' user's home (mail accounts, notes, app
//! settings), the browser's (bookmarks, history, its settings) and the shell's settings and learned
//! data. Not in it: caches, and the shared folders (Pictures, Documents, Downloads …: Android's
//! storage already). Restoring puts those files back; the shell restarts to read its own.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the archives go (Android's Documents, as the apps' user sees it)
pub(crate) fn dir() -> PathBuf {
    Path::new(crate::paths::APPS_HOME).join("Documents/enzUI backups")
}

/// What goes in (relative to /), and what of it stays out
const PATHS: [&str; 4] = ["home/enzui", "home/enzweb", "root/.config", "root/.local/share/enzui"];
const EXCLUDE: [&str; 11] = [
    "home/enzui/Pictures",
    "home/enzui/DCIM",
    "home/enzui/Downloads",
    "home/enzui/Documents",
    "home/enzui/Music",
    "home/enzui/Videos",
    "home/enzweb/Downloads",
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
            if !name.starts_with("enzui-linux-") || !name.ends_with(".tar.zst") {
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

/// Back up now (blocking: a few seconds). The archive's name carries its time.
pub(crate) fn back_up(stamp: &str) -> Result<Archive, String> {
    let dir = dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = format!("enzui-linux-{stamp}.tar.zst");
    let path = dir.join(&name);
    let tmp = dir.join(format!(".{name}.part"));
    let mut cmd = Command::new("tar");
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
    if !name.starts_with("enzui-linux-") || !name.ends_with(".tar.zst") || name.contains('/') {
        return Err("not a backup".into());
    }
    let path = dir().join(name);
    let mut cmd = Command::new("tar");
    cmd.arg("-C").arg("/").arg("--zstd").arg("-xpf").arg(&path);
    // only what's backed up is taken out (GNU tar drops a leading `/` and refuses `..` itself)
    cmd.arg("--keep-directory-symlink");
    for p in PATHS {
        cmd.arg(p);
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

pub(crate) fn delete(name: &str) -> Result<(), String> {
    if !name.starts_with("enzui-linux-") || !name.ends_with(".tar.zst") || name.contains('/') {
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
    fn stamps() {
        assert_eq!(stamp(0), "1970-01-01-0000");
        assert_eq!(stamp(1_796_271_300), "2026-12-03-0415");
    }
}
