//! iOS/Android-style app lifecycle for Linux apps running under the phone compositor.
//!
//! * **Suspend**: an app whose windows have all been in the background for `suspend_after`
//!   gets its process group frozen with `SIGSTOP` (0% CPU, memory kept). Its last frame
//!   stays in the compositor, so the switcher card keeps showing the app's last screen.
//! * **Resume**: `SIGCONT` the moment it is focused again (or about to be, via the
//!   compositor's `app_will_focus:<id>` hint) — resume is instantaneous.
//! * **Keep-alive**: audio players & user-whitelisted apps are never suspended, nor is an app
//!   whose media is playing (a YouTube video in the browser: its MPRIS player, which a page's
//!   stray sounds don't publish), until a while after it stops.
//! * **Close**: flicking a card away sends `xdg_toplevel.close`; if the process is
//!   still alive shortly after, it gets `SIGTERM` (like iOS killing a swiped-away app).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::bridge::WindowInfo;

/// How long an app stays running after its media stopped (resumed from the Control Center or
/// the lock screen without waiting for a suspended app)
const MEDIA_GRACE: Duration = Duration::from_secs(5 * 60);

/// Substrings of app ids / titles that must keep running in the background (media playback,
/// calls, navigation…). Users can extend this via settings (`background_allowed`).
const DEFAULT_KEEP_ALIVE: &[&str] = &[
    "elisa", "vvave", "music", "audio", "spotify", "rhythmbox", "lollypop", "amberol",
    "podcast", "shortwave", "radio", "mpv", "vlc", "recorder",
    // enzim Chats and Mail: new messages and their notifications arrive while in the background
    "dev.enzim.messages", "enzui.messages", "enzui.mail",
];

#[derive(Default)]
pub struct AppLifecycle {
    /// pid -> when all of its windows went to the background
    bg_since: HashMap<i32, Instant>,
    /// pid -> signal target (process group id, or pid when not a group leader)
    frozen: HashMap<i32, i32>,
    own_pgid: i32,
    /// pid -> when it was suspended
    frozen_at: HashMap<i32, Instant>,
    /// window id -> pid awaiting `snapshot_ready` before termination
    hibernating: HashMap<u32, i32>,
    /// media player's process -> when it was last seen playing
    media: HashMap<i32, Instant>,
}

impl AppLifecycle {
    pub fn new() -> Self {
        Self {
            own_pgid: proc_pgrp(std::process::id() as i32).unwrap_or(0),
            ..Default::default()
        }
    }

    pub fn frozen_count(&self) -> usize {
        self.frozen.len()
    }

    pub fn is_frozen(&self, pid: i32) -> bool {
        self.frozen.contains_key(&pid)
    }

    /// `pid`'s media player is playing now
    pub fn note_media(&mut self, pid: i32) {
        self.media.insert(pid, Instant::now());
    }

    /// Whether the app with window process `pid` played media within the grace period: the
    /// player's own process, or one in the app's process group (a helper or content process)
    fn media_playing(&self, pid: i32) -> bool {
        self.media
            .iter()
            .any(|(m, at)| at.elapsed() < MEDIA_GRACE && (*m == pid || proc_pgrp(*m) == Some(pid)))
    }

    /// The suspended app whose media player is `media_pid`, resumed (a play pressed in the
    /// Control Center or on the lock screen)
    pub fn wake_media(&mut self, media_pid: i32, windows: &[WindowInfo]) {
        let group = proc_pgrp(media_pid);
        let pids: HashSet<i32> = windows
            .iter()
            .filter(|w| w.pid > 1 && (w.pid == media_pid || group == Some(w.pid)))
            .map(|w| w.pid)
            .collect();
        for pid in pids {
            self.thaw_pid(pid);
        }
        self.note_media(media_pid);
    }

    /// True if there is a background app still waiting to be suspended
    pub fn has_pending(&self) -> bool {
        self.bg_since.keys().any(|p| !self.frozen.contains_key(p))
    }

    /// Re-evaluate every window. `suspend_after = None` disables suspension.
    pub fn update(
        &mut self,
        windows: &[WindowInfo],
        foreground_ok: bool,
        suspend_after: Option<Duration>,
        allowed: &[String],
    ) {
        let now = Instant::now();
        let mut active_pids = HashSet::new();
        let mut all_pids = HashSet::new();
        for w in windows.iter().filter(|w| w.pid > 1 && !w.ghost) {
            all_pids.insert(w.pid);
            if (w.active && foreground_ok) || w.on_desktop {
                active_pids.insert(w.pid);
            }
        }
        // Forget gone processes — but never leave one stopped: an app whose window vanished
        // (compositor restart, crash) must be able to run and exit.
        self.bg_since.retain(|pid, _| all_pids.contains(pid));
        self.frozen.retain(|pid, target| {
            if all_pids.contains(pid) {
                true
            } else {
                send_signal("-CONT", *target);
                false
            }
        });
        self.frozen_at.retain(|pid, _| all_pids.contains(pid));
        self.media.retain(|_, at| at.elapsed() < MEDIA_GRACE);

        for pid in &all_pids {
            if active_pids.contains(pid) {
                self.bg_since.remove(pid);
                self.thaw_pid(*pid);
                continue;
            }
            let since = *self.bg_since.entry(*pid).or_insert(now);
            let Some(after) = suspend_after else { continue };
            if self.frozen.contains_key(pid) || since.elapsed() < after {
                continue;
            }
            let keep = windows
                .iter()
                .filter(|w| w.pid == *pid)
                .any(|w| keep_alive(w, allowed));
            if keep || self.media_playing(*pid) {
                continue;
            }
            self.freeze_pid(*pid);
        }
    }

    fn signal_target(&self, pid: i32) -> i32 {
        match proc_pgrp(pid) {
            // Signal the whole group (helpers, content processes) only when the app LEADS its
            // own group (we launch apps with `process_group(0)`). A D-Bus-activated app lives
            // in dbus-daemon's group: signalling that group once froze the session bus,
            // portals, gvfs and at-spi and hung the shell.
            Some(pg) if pg == pid && pg > 1 && pg != self.own_pgid => -pg,
            _ => pid,
        }
    }

    pub fn freeze_pid(&mut self, pid: i32) {
        if pid <= 1 || self.frozen.contains_key(&pid) {
            return;
        }
        let target = self.signal_target(pid);
        if send_signal("-STOP", target) {
            log::info!("Lifecycle: suspended pid {pid} (target {target})");
            self.frozen.insert(pid, target);
            self.frozen_at.insert(pid, Instant::now());
        }
    }

    pub fn thaw_pid(&mut self, pid: i32) {
        self.frozen_at.remove(&pid);
        if let Some(target) = self.frozen.remove(&pid) {
            send_signal("-CONT", target);
            log::info!("Lifecycle: resumed pid {pid}");
        }
    }

    /// Resume a window's process right away (e.g. compositor `app_will_focus:<id>` hint)
    pub fn thaw_window(&mut self, id: u32, windows: &[WindowInfo]) {
        if let Some(w) = windows.iter().find(|w| w.id == id) {
            self.bg_since.remove(&w.pid);
            self.thaw_pid(w.pid);
        }
    }

    /// Something else (screen wake) SIGCONT-ed everything: forget our frozen set so the
    /// next `update` re-suspends background apps.
    pub fn forget_frozen(&mut self) {
        self.frozen.clear();
        self.frozen_at.clear();
    }

    /// Pick suspended apps to hibernate: suspended longer than `after`, or — under memory
    /// pressure — the longest-suspended one. Returns window ids to snapshot (single-window apps).
    pub fn hibernation_candidates(
        &mut self,
        windows: &[WindowInfo],
        after: Option<Duration>,
    ) -> Vec<u32> {
        let pressure = mem_available_ratio().map(|r| r < 0.12).unwrap_or(false);
        let mut pids: Vec<(i32, Instant)> = self
            .frozen_at
            .iter()
            .map(|(p, t)| (*p, *t))
            .filter(|(p, _)| !self.hibernating.values().any(|h| h == p))
            .collect();
        pids.sort_by_key(|(_, t)| *t);
        // Never hibernate (= SIGTERM) a window showing unsaved changes: apps like KWrite/Kate
        // don't keep drafts, so the text would be lost; it just stays suspended
        let dirty = |pid: i32| windows.iter().any(|w| w.pid == pid && !w.ghost && has_unsaved_changes(&w.title));
        let pids: Vec<(i32, Instant)> = pids.into_iter().filter(|(p, _)| !dirty(*p)).collect();
        let mut chosen: Vec<i32> = pids
            .iter()
            .filter(|(_, t)| after.map(|a| t.elapsed() >= a).unwrap_or(false))
            .map(|(p, _)| *p)
            .collect();
        if pressure && chosen.is_empty() {
            if let Some((p, _)) = pids.first() {
                log::warn!("Lifecycle: memory pressure, hibernating oldest suspended pid {p}");
                chosen.push(*p);
            }
        }
        let mut out = Vec::new();
        for pid in chosen {
            let wins: Vec<&WindowInfo> = windows.iter().filter(|w| w.pid == pid && !w.ghost).collect();
            if wins.len() == 1 {
                self.hibernating.insert(wins[0].id, pid);
                out.push(wins[0].id);
            }
        }
        out
    }

    /// Compositor stored the window's last frame: terminate the process now.
    pub fn snapshot_ready(&mut self, id: u32) {
        let Some(pid) = self.hibernating.remove(&id) else { return };
        let target = self.signal_target(pid);
        self.frozen.remove(&pid);
        self.frozen_at.remove(&pid);
        self.bg_since.remove(&pid);
        log::info!("Lifecycle: hibernating pid {pid} (window {id})");
        send_signal("-CONT", target);
        send_signal("-TERM", target);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            if Path::new(&format!("/proc/{pid}")).exists() {
                send_signal("-KILL", target);
            }
        });
    }

    /// User flicked a card away: make sure the app can process `close`, then SIGTERM it
    /// shortly after if it is still alive and has no other windows.
    pub fn card_closed(&mut self, id: u32, windows: &[WindowInfo]) {
        let Some(w) = windows.iter().find(|w| w.id == id) else { return };
        let pid = w.pid;
        self.thaw_pid(pid);
        self.bg_since.remove(&pid);
        let other_windows = windows.iter().filter(|o| o.pid == pid && o.id != id).count();
        if pid <= 1 || other_windows > 0 {
            return;
        }
        let target = self.signal_target(pid);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1800));
            if Path::new(&format!("/proc/{pid}")).exists() {
                log::info!("Lifecycle: app pid {pid} ignored close, sending SIGTERM");
                send_signal("-TERM", target);
            }
        });
    }
}

fn keep_alive(w: &WindowInfo, allowed: &[String]) -> bool {
    let aid = w.app_id.to_lowercase();
    let title = w.title.to_lowercase();
    DEFAULT_KEEP_ALIVE
        .iter()
        .any(|k| aid.contains(k))
        || allowed.iter().any(|a| {
            let a = a.to_lowercase();
            !a.is_empty() && (aid.contains(&a) || title.contains(&a))
        })
}

/// At shell start: resume every stopped process that lives in our chroot (left frozen by a
/// previous shell instance or a compositor restart). Processes outside the chroot are ignored.
pub fn thaw_orphans() -> usize {
    use std::os::unix::fs::MetadataExt;
    // Compare root directories by (dev, inode): readlink shows host paths for other chroots
    let Ok(my_root) = std::fs::metadata("/").map(|m| (m.dev(), m.ino())) else { return 0 };
    let me = std::process::id() as i32;
    let mut n = 0;
    let Ok(dir) = std::fs::read_dir("/proc") else { return 0 };
    for e in dir.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else { continue };
        if pid <= 1 || pid == me {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
        if rest.split_whitespace().next() != Some("T") {
            continue;
        }
        let root = std::fs::metadata(format!("/proc/{pid}/root/")).map(|m| (m.dev(), m.ino()));
        if root.ok() != Some(my_root) {
            continue;
        }
        if send_signal("-CONT", pid) {
            n += 1;
        }
    }
    if n > 0 {
        log::info!("Lifecycle: resumed {n} orphaned stopped process(es)");
    }
    n
}

/// MemAvailable / MemTotal from /proc/meminfo
/// Window title conventions for unsaved changes: "Untitled (x) * — KWrite" (KDE), "*notes.txt -
/// gedit" (GTK3 / most editors), "file [modified]", "● file" / "• file"
pub fn has_unsaved_changes(title: &str) -> bool {
    let t = title.trim();
    let l = t.to_lowercase();
    t.starts_with('*')
        || t.contains(" * ")
        || t.ends_with(" *")
        || t.starts_with('●')
        || t.starts_with('•')
        || l.contains("[modified]")
        || l.contains("(modified)")
}

#[cfg(test)]
mod tests {
    use super::has_unsaved_changes as d;
    #[test]
    fn unsaved_titles() {
        assert!(d("Untitled (x) * — KWrite"));
        assert!(d("*notes.txt - gedit"));
        assert!(d("report.odt [Modified] - LibreOffice"));
        assert!(d("● main.rs - Code"));
        assert!(!d("Untitled — KWrite"));
        assert!(!d("Clocks"));
    }
}

fn mem_available_ratio() -> Option<f64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let field = |name: &str| -> Option<f64> {
        info.lines()
            .find(|l| l.starts_with(name))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    };
    Some(field("MemAvailable:")? / field("MemTotal:")?)
}

/// Process group of `pid` from `/proc/<pid>/stat` (field 5)
fn proc_pgrp(pid: i32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm may contain spaces/parens: parse after the last ')'
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(2)?.parse().ok()
}

fn send_signal(sig: &str, target: i32) -> bool {
    Command::new("kill")
        .args([sig, "--", &target.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
