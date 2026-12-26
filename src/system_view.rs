//! Settings → System (Date & time, Languages & input, Storage, Backup, Reset options, System
//! update, Developer options) and the Android-backed rows of Network & Internet and Display
//! (Private DNS, Data Saver, NFC, Hotspot, VPN, Cast; refresh rate, always-on display, wake
//! gestures, screen saver).
//!
//! Android's settings come from the compositor's allow-list (`GetAndroidSettings`,
//! `SetAndroidSetting`, `AndroidSystemAction`: android/src/main/rust/src/hardware_bridge/
//! system_settings.rs). What Android already does with a whole flow of its own (setting up a
//! hotspot, VPN profiles, Cast, picking a screen saver, factory reset, Android's updates and
//! backup) opens Android's own screen in the shell's frame.
//!
//! Every row is general Android: Android's screens are looked up on the phone by standard intent
//! (`screen/…`), device-dependent features are asked of Android (`feature/…`: always-on display,
//! lift-to-wake sensor, screen savers, time detectors), and a setting that doesn't come back hides
//! its row. Android's own system updates are off (installer) until they are tested with enzUI.

use super::*;
use iced::widget::{column, text_input};
use std::collections::HashMap;
use std::path::Path;

/// Folders of shared storage, as the apps' user sees them (binds of /data/media/0)
const SHARED: &[&str] = &["Pictures", "DCIM", "Videos", "Music", "Downloads", "Documents"];

/// One Android setting or state as the compositor reports it (`system_settings::Item`)
#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct Item {
    pub key: String,
    pub value: String,
}

/// What Settings → Storage measured
#[derive(Debug, Clone, Default)]
pub(crate) struct Storage {
    pub total: u64,
    pub free: u64,
    /// (label, icon, bytes)
    pub parts: Vec<(&'static str, &'static str, u64)>,
    /// pacman's downloaded packages (removable)
    pub pkg_cache: u64,
}

/// Linux packages (System update)
#[derive(Debug, Clone, Default)]
pub(crate) struct LinuxInfo {
    pub installed: usize,
    /// enzUI's release on this phone: the newest of its installed packages' builds
    /// ("2026-12-04 04:05"), None when enzUI didn't come from the package repository
    pub enzui_release: Option<String>,
    /// date of the last full upgrade ("2026-11-23")
    pub last_upgrade: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SysState {
    /// "global/auto_time" → "1", "nfc" → "on", "prop/…" → …
    pub android: HashMap<String, String>,
    pub loaded: bool,
    /// the compositor answered nothing: the Android-backed rows stay hidden
    pub failed: bool,
    pub storage: Option<Storage>,
    pub storage_busy: bool,
    pub linux: Option<LinuxInfo>,
    /// None: not checked; Some(Ok(list)): pending updates; Some(Err): why not
    pub updates: Option<Result<Vec<PendingUpdate>, String>>,
    pub updates_busy: bool,
    /// the system update (enzimos-update): running, done or failed
    pub update_run: Option<UpdateRun>,
    pub dns_host: String,
    pub tz_query: String,
    /// "Reset settings" asked once (a second tap within 5 s resets)
    pub reset_armed: Option<Instant>,
    /// "Reset learned words" asked once (a second tap within 5 s clears them)
    pub kb_reset_armed: Option<Instant>,
    pub status: Option<String>,
    /// Backup → Linux: the archives there are, one being made, a restore asked once (a second tap
    /// within 5 s restores)
    pub backups: Vec<crate::linux_backup::Archive>,
    pub backup_busy: bool,
    pub restore_armed: Option<(String, Instant)>,
}

/// A pending update: enzUI's system (the enzimos-mobile repository), an enzim app (moving to
/// Flatpak, Store) or the Linux system's
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingUpdate {
    pub system: bool,
    pub app: bool,
    pub name: String,
}

/// The system update's state (`enzimos-update status`)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct UpdateRun {
    /// idle | running | done | failed
    pub state: String,
    /// what it's doing ("(12/40) upgrading mesa")
    pub step: String,
    pub message: String,
    /// the Android app changed: installed by "Restart to finish"
    pub android_pending: bool,
    /// the shell changed: the new one runs after a restart of enzUI
    pub shell_restart: bool,
}

#[derive(Debug, Clone)]
pub(crate) enum SysMsg {
    Reload,
    Loaded(Vec<Item>),
    /// an Android setting ("table/name", value)
    Set(&'static str, String),
    /// a system action (nfc, data_saver, auto_time, auto_time_zone, time_zone)
    Action(&'static str, String),
    /// one of Android's own screens (its component, as Android looked it up), in the shell's frame
    OpenAndroid(String),
    DnsHost(String),
    DnsSave,
    TzQuery(String),
    TzPick(String),
    StorageLoaded(Storage),
    ClearPackageCache,
    LinuxLoaded(LinuxInfo),
    CheckUpdates,
    UpdatesChecked(Result<Vec<PendingUpdate>, String>),
    /// The shell's background check (twice a day): what's pending
    AutoUpdatesChecked(Result<Vec<PendingUpdate>, String>),
    /// install the pending updates (enzimos-update start)
    StartUpdate,
    /// read the update's state (every second while it runs)
    PollUpdate,
    UpdateStatus(UpdateRun),
    /// install the Android app if it changed, and restart the phone
    FinishUpdate,
    /// restart the shell (the new one starts)
    RestartShell,
    ResetSettings,
    BackupsLoaded(Vec<crate::linux_backup::Archive>),
    BackupNow,
    BackupDone(Result<crate::linux_backup::Archive, String>),
    /// Restore this archive (asked twice)
    RestoreTap(String),
    RestoreDone(Result<(), String>),
    DeleteBackup(String),
    BackupAuto(bool),
    /// Forget the keyboard's learned words (asked twice)
    KeyboardReset,
    KeyboardLayout(u8),
    /// A keyboard language on / off
    KeyboardLanguage(&'static str),
    /// Suggestions, autocorrect or auto capitals on / off
    KeyboardOption(&'static str, bool),
    RefreshRate(Option<u32>),
    /// The phone's scale: 0 Auto, 2–4 (the compositor's display_scale.rs)
    DisplayScale(u8),
    AnimationScale(&'static str),
}

/// The Android settings and states, off the UI thread
pub(crate) fn load_task() -> Task<Message> {
    fetch_items(BridgeCommand::GetAndroidSettings, |l| Message::Sys(SysMsg::Loaded(l)))
}

pub(crate) fn storage_task() -> Task<Message> {
    Task::perform(
        async { tokio::task::spawn_blocking(measure_storage).await.unwrap_or_default() },
        |s| Message::Sys(SysMsg::StorageLoaded(s)),
    )
}

pub(crate) fn linux_task() -> Task<Message> {
    Task::perform(
        async { tokio::task::spawn_blocking(linux_info).await.unwrap_or_default() },
        |l| Message::Sys(SysMsg::LinuxLoaded(l)),
    )
}

/// What a page needs when it opens
pub(crate) fn tasks_for(page: SettingsPage) -> Vec<Task<Message>> {
    match page {
        SettingsPage::Network
        | SettingsPage::Display
        | SettingsPage::Security
        | SettingsPage::DateTime
        | SettingsPage::Developer
        | SettingsPage::Updates => {
            let mut t = vec![load_task()];
            if page == SettingsPage::Updates {
                t.push(linux_task());
                t.push(update_status_task());
                // (what's pending, checked as the page opens)
                t.push(Task::done(Message::Sys(SysMsg::CheckUpdates)));
            }
            t
        }
        SettingsPage::Storage => vec![storage_task()],
        SettingsPage::Backup => vec![load_task(), backups_task()],
        SettingsPage::MedicalId => vec![load_task()],
        _ => Vec::new(),
    }
}

fn backups_task() -> Task<Message> {
    Task::perform(
        async { tokio::task::spawn_blocking(crate::linux_backup::list).await.unwrap_or_default() },
        |v| Message::Sys(SysMsg::BackupsLoaded(v)),
    )
}

fn size(b: u64) -> String {
    human_size(b)
}

/// `du` of the paths that exist, without the given names, in bytes
fn du(paths: &[String], excludes: &[&str]) -> u64 {
    let existing: Vec<&String> = paths.iter().filter(|p| Path::new(p.as_str()).exists()).collect();
    if existing.is_empty() {
        return 0;
    }
    let mut cmd = std::process::Command::new("du");
    cmd.arg("-sxkc");
    for e in excludes {
        cmd.arg(format!("--exclude={e}"));
    }
    let out = cmd.args(existing).stderr(std::process::Stdio::null()).output();
    out.ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.lines().last().and_then(|l| l.split_whitespace().next()).and_then(|n| n.parse::<u64>().ok()))
        .map_or(0, |k| k * 1024)
}

/// The data partition (the chroot lives on it) and what is in it
fn measure_storage() -> Storage {
    let (total, free) = std::process::Command::new("df")
        .args(["-kP", "/"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            let f: Vec<u64> = s.lines().nth(1)?.split_whitespace().skip(1).take(3).filter_map(|x| x.parse().ok()).collect();
            (f.len() == 3).then(|| (f[0] * 1024, f[2] * 1024))
        })
        .unwrap_or((0, 0));
    let shared = |names: &[&str]| -> Vec<String> {
        names
            .iter()
            .map(|n| if Path::new(&format!("/home/enzimos/{n}")).exists() { format!("/home/enzimos/{n}") } else { format!("/root/{n}") })
            .collect()
    };
    let media = du(&shared(&["Pictures", "DCIM", "Videos"]), &[]);
    let music = du(&shared(&["Music"]), &[]);
    let downloads = du(&shared(&["Downloads"]), &[]);
    let documents = du(&shared(&["Documents"]), &[]);
    let pkg_cache = du(&["/var/cache/pacman/pkg".to_owned()], &[]);
    let system = du(&["/usr", "/opt", "/etc", "/var"].map(str::to_owned), &[]).saturating_sub(pkg_cache);
    let homes = du(&["/home", "/root"].map(str::to_owned), SHARED);
    let used = total.saturating_sub(free);
    let ours = media + music + downloads + documents + system + homes + pkg_cache;
    Storage {
        total,
        free,
        parts: vec![
            ("Photos & videos", "image", media),
            ("Music", "music", music),
            ("Downloads", "download", downloads),
            ("Documents", "file-text", documents),
            ("Linux system", "package", system),
            ("Linux apps' data", "folder", homes),
            ("Android & other", "smartphone", used.saturating_sub(ours)),
        ],
        pkg_cache,
    }
}

fn linux_info() -> LinuxInfo {
    let installed = std::fs::read_dir("/var/lib/pacman/local")
        .map(|d| d.filter_map(Result::ok).filter(|e| e.path().is_dir()).count())
        .unwrap_or(0);
    let last_upgrade = std::fs::read_to_string("/var/log/pacman.log").ok().and_then(|log| {
        log.lines()
            .rev()
            .find(|l| l.contains("starting full system upgrade"))
            .and_then(|l| l.strip_prefix('['))
            .map(|l| l.chars().take(10).collect())
    });
    LinuxInfo { installed, enzui_release: enzui_release(), last_upgrade }
}

/// The newest build among enzUI's installed packages (their versions end in the build's UTC
/// yyyymmddHHMM: tools/release/build_packages.sh), as "2026-12-04 04:05"
fn enzui_release() -> Option<String> {
    let mut newest: Option<String> = None;
    for e in std::fs::read_dir("/var/lib/pacman/local").ok()?.filter_map(Result::ok) {
        let dir = e.file_name().to_string_lossy().into_owned();
        // name-version-release
        let mut parts = dir.rsplitn(3, '-');
        let (_rel, ver, name) = (parts.next(), parts.next(), parts.next());
        let (Some(ver), Some(name)) = (ver, name) else { continue };
        if !(name.starts_with("enzimos-") || name.starts_with("enzim-")) {
            continue;
        }
        let stamp = ver.rsplit('.').next().unwrap_or("");
        if stamp.len() == 12 && stamp.bytes().all(|b| b.is_ascii_digit()) && newest.as_deref().is_none_or(|n| stamp > n) {
            newest = Some(stamp.to_owned());
        }
    }
    newest.map(|s| format!("{}-{}-{} {}:{}", &s[0..4], &s[4..6], &s[6..8], &s[8..10], &s[10..12]))
}

const UPDATER: &str = "/usr/local/bin/enzimos-update";

/// `enzimos-update <args>`: its output, or why it failed
fn updater(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(UPDATER)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().next().filter(|l| !l.is_empty()).unwrap_or("The update failed").to_owned())
    }
}

pub(crate) fn update_status_task() -> Task<Message> {
    Task::perform(
        async { tokio::task::spawn_blocking(update_status).await.unwrap_or_default() },
        |r| Message::Sys(SysMsg::UpdateStatus(r)),
    )
}

fn update_status() -> UpdateRun {
    if !std::path::Path::new(UPDATER).exists() {
        return UpdateRun::default();
    }
    let out = updater(&["status"]).unwrap_or_default();
    let get = |k: &str| out.lines().find_map(|l| l.strip_prefix(k).and_then(|v| v.strip_prefix('='))).unwrap_or("").to_owned();
    UpdateRun {
        state: get("state"),
        step: get("step"),
        message: get("message"),
        android_pending: get("android") == "pending",
        shell_restart: get("shell") == "restart",
    }
}

/// "System update available" (the shell's background check; it opens Settings › System update)
pub(crate) const UPDATE_NOTIF: u32 = crate::screenshot::SHELL_NOTIF_BASE + 4;

impl PhoneShell {
    /// Pending system updates, looked for twice a day (first ten minutes after the shell starts),
    /// from the shell's tick: announced once per set of updates
    pub(crate) fn auto_update_check(&mut self) -> Task<Message> {
        const EVERY: Duration = Duration::from_secs(12 * 3600);
        if crate::settings_app::settings_mode() {
            return Task::none();
        }
        // (when the next look is due: the first ten minutes after the shell starts)
        let Some(due) = self.update_checked else {
            self.update_checked = Some(Instant::now() + Duration::from_secs(600));
            return Task::none();
        };
        if Instant::now() < due || self.system.update_run.as_ref().is_some_and(|r| r.state == "running") {
            return Task::none();
        }
        self.update_checked = Some(Instant::now() + EVERY);
        Task::perform(
            async { tokio::task::spawn_blocking(check_updates).await.unwrap_or_else(|e| Err(e.to_string())) },
            |r| Message::Sys(SysMsg::AutoUpdatesChecked(r)),
        )
    }
}

/// Pending updates (enzimos-update check: a private copy of the package lists, nothing installed)
fn check_updates() -> Result<Vec<PendingUpdate>, String> {
    if std::path::Path::new(UPDATER).exists() {
        return Ok(updater(&["check"])?
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                let kind = f.next()?;
                Some(PendingUpdate { system: kind == "system", app: kind == "app", name: f.next()?.to_owned() })
            })
            .collect());
    }
    check_updates_pacman()
}

/// Without enzimos-update (enzUI deployed from a computer): Arch's pending updates, checkupdates' way
fn check_updates_pacman() -> Result<Vec<PendingUpdate>, String> {
    let tmp = Path::new("/tmp/enzimos-checkupdates");
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).map_err(|e| e.to_string())?;
    std::os::unix::fs::symlink("/var/lib/pacman/local", tmp.join("local")).map_err(|e| e.to_string())?;
    let sync = std::process::Command::new("pacman")
        .args(["-Sy", "--dbpath", "/tmp/enzimos-checkupdates", "--logfile", "/dev/null"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !sync.status.success() {
        let _ = std::fs::remove_dir_all(tmp);
        return Err("Couldn't reach the package servers".to_owned());
    }
    let out = std::process::Command::new("pacman")
        .args(["-Qu", "--dbpath", "/tmp/enzimos-checkupdates"])
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(tmp);
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().next().map(|n| PendingUpdate { system: false, app: false, name: n.to_owned() }))
        .collect())
}

/// Every time zone (IANA's list, as the chroot's tzdata has it)
fn zones() -> &'static [String] {
    static Z: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    Z.get_or_init(|| {
        let mut z: Vec<String> = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab")
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split('\t').nth(2).map(str::to_owned))
            .collect();
        z.push("UTC".to_owned());
        z.sort();
        z.dedup();
        z
    })
}

/// "Europe/Paris" → "Paris · Europe"
fn zone_label(z: &str) -> String {
    match z.rsplit_once('/') {
        Some((region, city)) => format!("{} · {}", city.replace('_', " "), region.replace('_', " ")),
        None => z.to_owned(),
    }
}

/// "23-20261010-NIGHTLY-<device>" → "23 · 2026-10-10 nightly" (the device name is in About)
fn lineage_label(v: &str) -> String {
    let parts: Vec<&str> = v.split('-').collect();
    match parts.as_slice() {
        [ver, date, kind, ..] if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) => {
            format!("{ver} · {}-{}-{} {}", &date[..4], &date[4..6], &date[6..], kind.to_lowercase())
        }
        _ => v.to_owned(),
    }
}

/// Settings kept by "Reset settings": the Home Screen, the apps, security and personal data
fn reset_config(old: &desktop_apps::ShellConfig) -> desktop_apps::ShellConfig {
    let mut c = desktop_apps::ShellConfig::default();
    c.home_ids = old.home_ids.clone();
    c.dock_ids = old.dock_ids.clone();
    c.home_pages = old.home_pages.clone();
    c.home_cells = old.home_cells.clone();
    c.home_folders = old.home_folders.clone();
    c.next_widget_uid = old.next_widget_uid;
    c.android_apps = old.android_apps.clone();
    c.sim_numbers = old.sim_numbers.clone();
    c.lock_pin_hash = old.lock_pin_hash.clone();
    c.lock_pin_len = old.lock_pin_len;
    c.lockscreen_enabled = old.lockscreen_enabled;
    c.fingerprint_unlock = old.fingerprint_unlock;
    c.world_cities = old.world_cities.clone();
    c.recent_apps = old.recent_apps.clone();
    c.background_allowed = old.background_allowed.clone();
    c.app_link = old.app_link;
    c.desktop_mode = old.desktop_mode;
    c
}

impl PhoneShell {
    fn sys_get(&self, key: &str) -> Option<&str> {
        self.system.android.get(key).map(String::as_str).filter(|v| !v.is_empty() && *v != "null")
    }

    fn sys_on(&self, key: &str) -> bool {
        self.sys_get(key) == Some("1")
    }

    pub(crate) fn update_sys(&mut self, m: SysMsg) -> Task<Message> {
        match m {
            SysMsg::BackupsLoaded(v) => {
                self.system.backups = v;
            }
            SysMsg::BackupNow => {
                if self.system.backup_busy {
                    return Task::none();
                }
                self.system.backup_busy = true;
                let local = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
                    + self.utc_offset_sec();
                let stamp = crate::linux_backup::stamp(local);
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || crate::linux_backup::back_up(&stamp, false)).await.unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Sys(SysMsg::BackupDone(r)),
                );
            }
            SysMsg::BackupDone(r) => {
                self.system.backup_busy = false;
                self.system.status = Some(match r {
                    Ok(a) => format!("Backed up ({})", size(a.bytes)),
                    Err(e) => format!("Backup failed: {e}"),
                });
                return backups_task();
            }
            SysMsg::RestoreTap(name) => {
                let again = self.system.restore_armed.as_ref().is_some_and(|(n, t)| *n == name && t.elapsed() < Duration::from_secs(5));
                if !again {
                    self.system.restore_armed = Some((name, Instant::now()));
                    return Task::none();
                }
                self.system.restore_armed = None;
                self.system.backup_busy = true;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            // the apps let go of their files first (they'd write theirs back)
                            for user in ["enzimos", "enzimweb"] {
                                let _ = std::process::Command::new("pkill").args(["-u", user]).status();
                            }
                            std::thread::sleep(Duration::from_millis(600));
                            crate::linux_backup::restore(&name)
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Sys(SysMsg::RestoreDone(r)),
                );
            }
            SysMsg::RestoreDone(r) => {
                self.system.backup_busy = false;
                match r {
                    Ok(()) => {
                        // the shell starts again to read its restored settings, and this app goes
                        // (neither may write its old settings over them)
                        bridge::send_command(&BridgeCommand::ShellAction { action: "restart".to_owned() });
                        std::process::exit(0);
                    }
                    Err(e) => self.system.status = Some(format!("Restore failed: {e}")),
                }
            }
            SysMsg::KeyboardReset => {
                if self.system.kb_reset_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                    self.system.kb_reset_armed = None;
                    self.config.keyboard_reset_at =
                        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(1);
                    desktop_apps::save_config(&self.config);
                    // (the shell holding the keyboard clears it on seeing the stamp; this process
                    // may be that shell)
                    crate::osk_predict::clear_learned();
                    self.system.status = Some("Learned words cleared".to_owned());
                } else {
                    self.system.kb_reset_armed = Some(Instant::now());
                }
            }
            SysMsg::BackupAuto(on) => {
                self.config.backup_auto = on;
                desktop_apps::save_config(&self.config);
            }
            SysMsg::DeleteBackup(name) => {
                if let Err(e) = crate::linux_backup::delete(&name) {
                    self.system.status = Some(format!("Couldn't delete it: {e}"));
                }
                return backups_task();
            }
            SysMsg::Reload => return load_task(),
            SysMsg::Loaded(items) => {
                // (nothing back: Android or the bridge didn't answer; the rows stay hidden, the
                // last answer, if any, stays shown)
                self.system.failed = items.is_empty() && !self.system.loaded;
                if !items.is_empty() {
                    self.system.android = items.into_iter().map(|i| (i.key, i.value)).collect();
                    self.system.loaded = true;
                    if self.system.dns_host.is_empty() {
                        self.system.dns_host = self.sys_get("global/private_dns_specifier").unwrap_or("").to_owned();
                    }
                }
            }
            SysMsg::Set(key, value) => {
                self.system.android.insert(key.to_owned(), value.clone());
                bridge::send_command(&BridgeCommand::SetAndroidSetting { key: key.to_owned(), value });
            }
            SysMsg::Action(action, value) => {
                let shown = match (action, value.as_str()) {
                    ("nfc", v) => Some(("nfc", v.to_owned())),
                    ("location", v) => Some(("location", v.to_owned())),
                    ("data_saver", "on") => Some(("data_saver", "enabled".to_owned())),
                    ("data_saver", _) => Some(("data_saver", "disabled".to_owned())),
                    ("auto_time", v) => Some(("global/auto_time", if v == "true" { "1" } else { "0" }.to_owned())),
                    ("auto_time_zone", v) => Some(("global/auto_time_zone", if v == "true" { "1" } else { "0" }.to_owned())),
                    _ => None,
                };
                if let Some((k, v)) = shown {
                    self.system.android.insert(k.to_owned(), v);
                }
                if action == "time_zone" {
                    self.system.tz_query.clear();
                }
                bridge::send_command(&BridgeCommand::AndroidSystemAction { action: action.to_owned(), value });
                // Android's answer (NFC takes a moment to turn on)
                return Task::perform(async { tokio::time::sleep(Duration::from_millis(1500)).await }, |_| {
                    Message::Sys(SysMsg::Reload)
                });
            }
            SysMsg::OpenAndroid(component) => {
                return self.update(Message::Android(android_view::AndroidMsg::OpenApp(component)));
            }
            SysMsg::DnsHost(h) => self.system.dns_host = h.trim().to_lowercase(),
            SysMsg::DnsSave => {
                let host = self.system.dns_host.clone();
                if !host.is_empty() {
                    let _ = self.update_sys(SysMsg::Set("global/private_dns_specifier", host));
                    return self.update_sys(SysMsg::Set("global/private_dns_mode", "hostname".to_owned()));
                }
            }
            SysMsg::TzQuery(q) => self.system.tz_query = q,
            SysMsg::TzPick(z) => return self.update_sys(SysMsg::Action("time_zone", z)),
            SysMsg::StorageLoaded(s) => {
                self.system.storage = Some(s);
                self.system.storage_busy = false;
            }
            SysMsg::ClearPackageCache => {
                if let Ok(dir) = std::fs::read_dir("/var/cache/pacman/pkg") {
                    for e in dir.filter_map(Result::ok) {
                        if e.path().is_file() {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
                self.system.storage_busy = true;
                return storage_task();
            }
            SysMsg::LinuxLoaded(l) => self.system.linux = Some(l),
            SysMsg::CheckUpdates => {
                if self.system.updates_busy {
                    return Task::none();
                }
                self.system.updates_busy = true;
                return Task::perform(
                    async {
                        tokio::task::spawn_blocking(check_updates).await.unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Sys(SysMsg::UpdatesChecked(r)),
                );
            }
            SysMsg::UpdatesChecked(r) => {
                self.system.updates_busy = false;
                self.system.updates = Some(r);
            }
            SysMsg::AutoUpdatesChecked(r) => {
                let list = match r {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("[updates] check failed: {e}");
                        return Task::none();
                    }
                };
                // the system's own (enzUI and Linux): apps update in Store, and the enzim apps
                // come with the system's
                let system: Vec<&PendingUpdate> = list.iter().filter(|u| !u.app).collect();
                if system.is_empty() {
                    self.update_announced.clear();
                    self.linux_notifications.retain(|n| n.id != UPDATE_NOTIF);
                    return Task::none();
                }
                let mut names: Vec<&str> = system.iter().map(|u| u.name.as_str()).collect();
                names.sort_unstable();
                let signature = names.join(" ");
                if signature == self.update_announced {
                    return Task::none();
                }
                self.update_announced = signature;
                let ours = system.iter().filter(|u| u.system).count();
                let linux = system.len() - ours;
                let what = match (ours, linux) {
                    (0, l) => format!("{l} Linux package update{}", if l == 1 { "" } else { "s" }),
                    (e, 0) => format!("{e} enzimOS update{}", if e == 1 { "" } else { "s" }),
                    (e, l) => format!("{e} enzimOS and {l} Linux update{}", if e + l == 1 { "" } else { "s" }),
                };
                let posted = self.post_shell_notification(
                    UPDATE_NOTIF,
                    "System update",
                    "refresh-cw",
                    "System update available".into(),
                    format!("{what} · Settings › System update"),
                    &[("default", "Open")],
                );
                return posted;
            }
            SysMsg::StartUpdate => {
                self.system.update_run = Some(UpdateRun { state: "running".into(), step: "Starting".into(), ..Default::default() });
                return Task::perform(
                    async { tokio::task::spawn_blocking(|| updater(&["start"])).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |r| match r {
                        Ok(_) => Message::Sys(SysMsg::PollUpdate),
                        Err(e) => Message::Sys(SysMsg::UpdateStatus(UpdateRun { state: "failed".into(), message: e, ..Default::default() })),
                    },
                );
            }
            SysMsg::PollUpdate => return update_status_task(),
            SysMsg::UpdateStatus(run) => {
                let finished = self.system.update_run.as_ref().is_some_and(|r| r.state == "running") && run.state != "running";
                self.system.update_run = Some(run);
                // done: what's pending now, and the release / last upgrade shown
                if finished {
                    self.system.updates = None;
                    return Task::batch([linux_task(), self.update_sys(SysMsg::CheckUpdates)]);
                }
            }
            SysMsg::FinishUpdate => {
                if let Some(r) = self.system.update_run.as_mut() {
                    r.state = "running".into();
                    r.step = if r.android_pending { "Installing the Android app, then restarting".into() } else { "Restarting".into() };
                }
                return Task::perform(
                    async { tokio::task::spawn_blocking(|| updater(&["finish"])).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |r| match r {
                        Ok(_) => Message::Noop,
                        Err(e) => Message::Sys(SysMsg::UpdateStatus(UpdateRun { state: "failed".into(), message: e, ..Default::default() })),
                    },
                );
            }
            SysMsg::RestartShell => {
                let _ = updater(&["restart-shell"]);
            }
            SysMsg::ResetSettings => {
                if self.system.reset_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                    self.system.reset_armed = None;
                    self.config = reset_config(&self.config);
                    desktop_apps::save_config(&self.config);
                    bridge::send_command(&BridgeCommand::SetBatterySaver { enabled: false });
                    bridge::send_command(&BridgeCommand::SetReduceMotion { enabled: false });
                    self.system.status = Some("Settings reset".to_owned());
                } else {
                    self.system.reset_armed = Some(Instant::now());
                }
            }
            SysMsg::KeyboardLayout(l) => {
                self.config.keyboard_layout = l.min(2);
                desktop_apps::save_config(&self.config);
            }
            SysMsg::KeyboardLanguage(code) => {
                // on or off (one always stays); the first one turned on becomes the current one
                let langs = &mut self.config.keyboard_languages;
                if let Some(i) = langs.iter().position(|l| *l == code) {
                    if langs.len() > 1 {
                        langs.remove(i);
                    }
                } else {
                    langs.push(code.to_owned());
                }
                if !langs.contains(&self.config.keyboard_language) {
                    self.config.keyboard_language = langs[0].clone();
                }
                desktop_apps::save_config(&self.config);
            }
            SysMsg::KeyboardOption(which, on) => {
                match which {
                    "suggestions" => self.config.keyboard_suggestions = on,
                    "autocorrect" => self.config.keyboard_autocorrect = on,
                    "voice" => self.config.keyboard_voice = on,
                    _ => self.config.keyboard_auto_caps = on,
                }
                desktop_apps::save_config(&self.config);
            }
            SysMsg::DisplayScale(k) => {
                bridge::send_command(&BridgeCommand::SetDisplayScale { scale: k as i32 });
            }
            SysMsg::RefreshRate(hz) => {
                // a top rate (Android steps down when nothing moves); none: Android's default
                let peak = hz.map(|h| format!("{h}.0")).unwrap_or_default();
                let _ = self.update_sys(SysMsg::Set("system/min_refresh_rate", String::new()));
                return self.update_sys(SysMsg::Set("system/peak_refresh_rate", peak));
            }
            SysMsg::AnimationScale(s) => {
                for k in ["global/window_animation_scale", "global/transition_animation_scale", "global/animator_duration_scale"] {
                    let _ = self.update_sys(SysMsg::Set(k, s.to_owned()));
                }
            }
        }
        Task::none()
    }

    fn sys_switch<'a>(&self, title: &'a str, sub: &'a str, icon: &'a str, on: bool, msg: Message) -> Element<'a, Message> {
        enz_preferences_row(title)
            .subtitle(sub)
            .icon(icon)
            .tokens(mobile_pref_row_tokens())
            .switch(on, move |_| msg.clone())
            .into_element()
    }

    /// A switch for an Android 0 / 1 setting, only where Android has the setting
    fn sys_flag<'a>(&self, key: &'static str, title: &'a str, sub: &'a str, icon: &'a str) -> Option<Element<'a, Message>> {
        self.sys_get(key)?;
        let on = self.sys_on(key);
        Some(self.sys_switch(title, sub, icon, on, Message::Sys(SysMsg::Set(key, if on { "0" } else { "1" }.to_owned()))))
    }

    /// One of Android's screens (looked up on the phone: `screen/<name>`); None on a ROM without it
    fn sys_android_row<'a>(&self, icon: &'static str, title: &'a str, sub: impl Into<String>, screen: &str) -> Option<Element<'a, Message>> {
        let component = self.sys_get(&format!("screen/{screen}"))?.to_owned();
        Some(self.st_action_row(icon, title, Some(sub.into()), StTone::Normal, Message::Sys(SysMsg::OpenAndroid(component))))
    }

    fn sys_feature(&self, name: &str) -> bool {
        self.sys_get(&format!("feature/{name}")) == Some("true")
    }

    /// The rows that exist, in one card with dividers between them; None when none does
    fn sys_card<'a>(&self, rows: Vec<Option<Element<'a, Message>>>) -> Option<Element<'a, Message>> {
        let mut col = column![].spacing(2);
        let mut any = false;
        for r in rows.into_iter().flatten() {
            if any {
                col = col.push(self.st_divider());
            }
            col = col.push(r);
            any = true;
        }
        any.then(|| self.st_card(col))
    }

    /// While Android's settings aren't there: a note (reading, or they couldn't be read)
    fn sys_unready<'a>(&self) -> Option<Element<'a, Message>> {
        if self.system.loaded {
            None
        } else if self.system.failed {
            Some(self.st_note("Android's settings couldn't be read, so they aren't shown."))
        } else {
            Some(self.st_note("Reading Android's settings…"))
        }
    }

    // ── Network & Internet: the rows Android backs ──────────────────────────────────────────

    pub(crate) fn view_network_more(&self) -> Element<'_, Message> {
        if let Some(n) = self.sys_unready() {
            return n;
        }
        let p = self.palette();
        // (Android's default when nobody chose: Automatic)
        let mode = self.sys_get("global/private_dns_mode").unwrap_or("opportunistic");
        let seg = self.st_segmented(vec![
            (None, "Off".to_owned(), mode == "off", Message::Sys(SysMsg::Set("global/private_dns_mode", "off".to_owned()))),
            (
                None,
                "Automatic".to_owned(),
                mode == "opportunistic",
                Message::Sys(SysMsg::Set("global/private_dns_mode", "opportunistic".to_owned())),
            ),
            (None, "Provider".to_owned(), mode == "hostname", Message::Sys(SysMsg::DnsSave)),
        ]);
        let saved = self.sys_get("global/private_dns_specifier").unwrap_or("");
        let dirty = !self.system.dns_host.is_empty() && (self.system.dns_host != saved || mode != "hostname");
        let mut save = button(
            container(text("Use").size(15.0).color(if dirty { crate::settings_ui::ink_on(p.accent) } else { p.text_subtle }))
                .center_y(Length::Fixed(46.0)),
        )
        .padding([0, 18])
        .style(move |_, _| button::Style {
            background: Some(Background::Color(if dirty { p.accent } else { p.surface_alt })),
            border: Border { radius: 14.0.into(), ..Default::default() },
            ..Default::default()
        });
        if dirty {
            save = save.on_press(Message::Sys(SysMsg::DnsSave));
        }
        let host = row![
            text_input("dns.example.net", &self.system.dns_host)
                .on_input(|s| Message::Sys(SysMsg::DnsHost(s)))
                .on_submit(Message::Sys(SysMsg::DnsSave))
                .padding([13, 14])
                .size(16.0)
                .width(Length::Fill)
                .style(move |_, st| text_input::Style {
                    background: Background::Color(p.surface_alt),
                    border: Border {
                        color: if matches!(st, text_input::Status::Focused { .. }) { p.accent } else { p.border },
                        width: 1.0,
                        radius: 12.0.into(),
                    },
                    icon: p.text_muted,
                    placeholder: p.text_subtle,
                    value: p.text,
                    selection: p.accent_soft,
                }),
            save,
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut col = column![
            self.st_section("Private DNS"),
            self.st_card(column![seg, host].spacing(10).padding(4)),
            self.st_note(match mode {
                "off" => "Lookups go to the network's DNS, unencrypted.".to_owned(),
                "hostname" => format!("Lookups go to {saved}, encrypted (DNS over TLS)."),
                _ => "Lookups are encrypted when the network's DNS supports it.".to_owned(),
            }),
        ]
        .spacing(6);
        let saver = self.sys_get("data_saver").map(|s| s == "enabled");
        let nfc = self.sys_get("nfc").map(|n| n == "on" || n == "turning_on");
        if let Some(card) = self.sys_card(vec![
            saver.map(|on| {
                self.sys_switch(
                    "Data Saver",
                    "Apps use mobile data only while you use them",
                    "gauge",
                    on,
                    Message::Sys(SysMsg::Action("data_saver", if on { "off" } else { "on" }.to_owned())),
                )
            }),
            nfc.map(|on| {
                self.sys_switch(
                    "NFC",
                    "Contactless payments and tags (Android apps)",
                    "nfc",
                    on,
                    Message::Sys(SysMsg::Action("nfc", if on { "off" } else { "on" }.to_owned())),
                )
            }),
        ]) {
            col = col.push(self.st_section("Data & NFC")).push(card);
        }
        if let Some(card) = self.view_hotspot() {
            col = col.push(self.st_section("Hotspot")).push(card);
        }
        if let Some(card) = self.sys_card(vec![
            self.sys_android_row("wifi", "Hotspot & tethering", "Share the connection over Wi-Fi, USB or Bluetooth", "tether"),
            self.sys_android_row("shield", "VPN", "Android's VPN apps and profiles", "vpn"),
            self.sys_android_row("cast", "Cast", "Show the screen on a wireless display", "cast"),
        ]) {
            col = col.push(self.st_section("Sharing & VPN")).push(card).push(self.st_note("These open Android's own settings."));
        }
        col.into()
    }

    // ── Display: the rows Android backs ────────────────────────────────────────────────────

    pub(crate) fn view_display_more(&self) -> Element<'_, Message> {
        if let Some(n) = self.sys_unready() {
            return n;
        }
        let mut col = column![].spacing(6);
        // the scale: Auto (Android's density) or a whole number that leaves the screen a phone's
        // width (300–600 dp); shown where there is more than one such
        if let Some(sc) = crate::screen::scale_state() {
            // (the panel's pixels: this window may not be the full screen)
            let panel_w = sc.panel_w as f32;
            let fits: Vec<u8> = (2..=4u8).filter(|k| (300.0..=600.0).contains(&(panel_w / *k as f32))).collect();
            if fits.len() > 1 {
                let mut seg: Vec<(Option<&'static str>, String, bool, Message)> =
                    vec![(None, format!("Auto · {}×", sc.auto), sc.choice == 0, Message::Sys(SysMsg::DisplayScale(0)))];
                for k in fits {
                    seg.push((None, format!("{k}×"), sc.choice == k, Message::Sys(SysMsg::DisplayScale(k))));
                }
                col = col
                    .push(self.st_section("Scale"))
                    .push(self.st_card(self.st_segmented(seg)))
                    .push(self.st_note(format!(
                        "How large everything is: {} dp across now. Auto follows Android's screen density; a higher number makes everything larger, a lower one fits more.",
                        (panel_w / sc.scale as f32).round()
                    )));
            }
        }
        let rates: Vec<u32> = self
            .sys_get("refresh_rates")
            .unwrap_or("")
            .split(',')
            .filter_map(|r| r.parse().ok())
            .collect();
        // a choice only where the panel has more than one rate
        if rates.len() > 1 {
            let peak = self.sys_get("system/peak_refresh_rate").and_then(|v| v.parse::<f32>().ok()).map(|v| v.round() as u32);
            let mut seg: Vec<(Option<&'static str>, String, bool, Message)> = vec![(
                None,
                "Default".to_owned(),
                peak.is_none_or(|p| !rates.contains(&p)),
                Message::Sys(SysMsg::RefreshRate(None)),
            )];
            for r in rates {
                seg.push((None, format!("{r} Hz"), peak == Some(r), Message::Sys(SysMsg::RefreshRate(Some(r)))));
            }
            col = col
                .push(self.st_section("Refresh rate"))
                .push(self.st_card(self.st_segmented(seg)))
                .push(self.st_note("The top rate: Android goes lower while nothing moves. Higher is smoother and uses more battery."));
        }
        // (each only where Android has it: always-on needs the device's support, lift to wake its
        // sensor; double-tap to wake is a LineageOS setting other ROMs may not have)
        if let Some(card) = self.sys_card(vec![
            if self.sys_feature("aod") {
                let on = self.sys_on("secure/doze_always_on");
                Some(self.sys_switch(
                    "Always-on display",
                    "Android's clock and notifications while the screen is off",
                    "clock",
                    on,
                    Message::Sys(SysMsg::Set("secure/doze_always_on", if on { "0" } else { "1" }.to_owned())),
                ))
            } else {
                None
            },
            self.sys_flag("secure/double_tap_to_wake", "Double-tap to wake", "Two taps on the screen turn it on", "pointer"),
            if self.sys_feature("lift_to_wake") {
                let on = self.sys_on("secure/wake_gesture_enabled");
                Some(self.sys_switch(
                    "Lift to wake",
                    "Picking the phone up turns the screen on",
                    "hand",
                    on,
                    Message::Sys(SysMsg::Set("secure/wake_gesture_enabled", if on { "0" } else { "1" }.to_owned())),
                ))
            } else {
                None
            },
        ]) {
            col = col.push(self.st_section("Screen off & waking")).push(card);
        }
        if self.sys_feature("dreams") {
            let saver_on = self.sys_on("secure/screensaver_enabled");
            let when = match (self.sys_on("secure/screensaver_activate_on_sleep"), self.sys_on("secure/screensaver_activate_on_dock")) {
                (true, true) => "While charging or docked, instead of turning the screen off",
                (true, false) => "While charging, instead of turning the screen off",
                (false, true) => "While docked, instead of turning the screen off",
                (false, false) => "Pick when it starts in Android's screen savers",
            };
            if let Some(card) = self.sys_card(vec![
                Some(self.sys_switch(
                    "Screen saver",
                    when,
                    "monitor",
                    saver_on,
                    Message::Sys(SysMsg::Set("secure/screensaver_enabled", if saver_on { "0" } else { "1" }.to_owned())),
                )),
                self.sys_android_row("sliders-horizontal", "Choose screen saver", "Android's screen savers", "dreams"),
            ]) {
                col = col.push(self.st_section("Screen saver")).push(card);
            }
        }
        // Android's colour transforms: SurfaceFlinger applies them to the whole screen, the shell
        // and every app (settings Android hasn't written yet are off)
        let inverted = self.sys_on("secure/accessibility_display_inversion_enabled");
        let corrected = self.sys_on("secure/accessibility_display_daltonizer_enabled");
        // (Android's default kind: green-weak)
        let kind = self.sys_get("secure/accessibility_display_daltonizer").filter(|k| ["0", "11", "12", "13"].contains(k)).unwrap_or("12");
        let toggle = |key: &'static str, on: bool| Message::Sys(SysMsg::Set(key, if on { "0" } else { "1" }.to_owned()));
        let mut rows = vec![
            Some(self.sys_switch(
                "Colour inversion",
                "Light turns dark and dark turns light",
                "contrast",
                inverted,
                toggle("secure/accessibility_display_inversion_enabled", inverted),
            )),
            Some(self.sys_switch(
                "Colour correction",
                "For colour blindness, or everything in grey",
                "palette",
                corrected,
                toggle("secure/accessibility_display_daltonizer_enabled", corrected),
            )),
        ];
        if corrected {
            let pick = |label: &str, k: &'static str| {
                (None, label.to_owned(), kind == k, Message::Sys(SysMsg::Set("secure/accessibility_display_daltonizer", k.to_owned())))
            };
            rows.push(Some(
                container(self.st_segmented(vec![pick("Green", "12"), pick("Red", "11"), pick("Blue", "13"), pick("Grey", "0")]))
                    .padding([4, 12])
                    .into(),
            ));
        }
        if self.sys_feature("extra_dim") {
            let on = self.sys_on("secure/reduce_bright_colors_activated");
            rows.push(Some(self.sys_switch(
                "Extra dim",
                "Darker than the lowest brightness",
                "moon",
                on,
                toggle("secure/reduce_bright_colors_activated", on),
            )));
        }
        if let Some(card) = self.sys_card(rows) {
            col = col.push(self.st_section("Colour")).push(card);
            if corrected {
                col = col.push(self.st_note("The colour you see weakly: green, red or blue. Grey shows everything in greyscale."));
            }
        }
        col.into()
    }

    /// Security → Location: Android's location switch, where Android has the command (11+)
    pub(crate) fn view_location(&self) -> Option<Element<'_, Message>> {
        let on = match self.sys_get("location")? {
            "true" => true,
            "false" => false,
            _ => return None,
        };
        Some(
            column![
                self.st_section("Location"),
                self.st_card(self.sys_switch(
                    "Use location",
                    "For Android apps, and the enzUI apps you allow it",
                    "map-pin",
                    on,
                    Message::Sys(SysMsg::Action("location", if on { "false" } else { "true" }.to_owned())),
                )),
            ]
            .spacing(8)
            .into(),
        )
    }

    // ── Settings → System ──────────────────────────────────────────────────────────────────

    pub(crate) fn view_system_page(&self) -> Element<'_, Message> {
        let go = |pg: SettingsPage| Message::OpenBuiltin(BuiltinView::Settings(pg));
        let tz = if self.hw.timezone.is_empty() { "Time zone".to_owned() } else { zone_label(&self.hw.timezone) };
        let rows = column![
            self.st_action_row("clock", "Date & time", Some(tz), StTone::Normal, go(SettingsPage::DateTime)),
            self.st_divider(),
            self.st_action_row(
                "keyboard",
                "Languages & input",
                Some(format!(
                    "Keyboard: {}",
                    self.config
                        .keyboard_languages
                        .iter()
                        .map(|c| crate::osk_layouts::lang(c).native)
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                StTone::Normal,
                go(SettingsPage::Languages),
            ),
            self.st_divider(),
            self.st_action_row("hard-drive", "Storage", Some("What uses the space".to_owned()), StTone::Normal, go(SettingsPage::Storage)),
            self.st_divider(),
            self.st_action_row("archive", "Backup", None, StTone::Normal, go(SettingsPage::Backup)),
            self.st_divider(),
            self.st_action_row("refresh-cw", "System update", None, StTone::Normal, go(SettingsPage::Updates)),
            self.st_divider(),
            self.st_action_row("rotate-ccw", "Reset options", None, StTone::Normal, go(SettingsPage::Reset)),
            self.st_divider(),
            self.st_action_row("code", "Developer options", None, StTone::Normal, go(SettingsPage::Developer)),
        ]
        .spacing(2);
        column![self.st_card(rows)].spacing(6).into()
    }

    pub(crate) fn view_datetime_page(&self) -> Element<'_, Message> {
        let now = current_time_and_date(self.utc_offset_sec(), self.hw.time_24h);
        let h24 = self.sys_switch(
            "24-hour time",
            if self.hw.time_24h { "13:00" } else { "1:00 PM" },
            "clock",
            self.hw.time_24h,
            Message::ToggleTime24h,
        );
        let mut col = column![self.st_section(format!("Now: {} · {}", now.0, now.1))].spacing(6);
        let Some(_) = self.sys_unready().is_none().then_some(()) else {
            // without Android's settings: the clock format still works (it has its own command)
            return col.push(self.st_card(h24)).push(self.sys_unready().unwrap_or_else(|| Space::new().into())).into();
        };
        let auto_time = self.sys_get("global/auto_time").map(|v| v == "1");
        let auto_tz = self.sys_get("global/auto_time_zone").map(|v| v == "1");
        let time = self.sys_card(vec![
            auto_time.map(|on| {
                self.sys_switch(
                    "Set time automatically",
                    "From the network",
                    "refresh-cw",
                    on,
                    Message::Sys(SysMsg::Action("auto_time", (!on).to_string())),
                )
            }),
            Some(h24),
            if auto_time == Some(false) {
                self.sys_android_row("calendar", "Set date & time", "Android's date and time pickers", "date")
            } else {
                None
            },
        ]);
        if let Some(t) = time {
            col = col.push(t);
        }
        let zone_name = if self.hw.timezone.is_empty() { "—".to_owned() } else { zone_label(&self.hw.timezone) };
        let mut zone = column![].spacing(2);
        if let Some(on) = auto_tz {
            zone = zone
                .push(self.sys_switch(
                    "Set time zone automatically",
                    "From the mobile network",
                    "globe",
                    on,
                    Message::Sys(SysMsg::Action("auto_time_zone", (!on).to_string())),
                ))
                .push(self.st_divider());
        }
        zone = zone.push(self.fact_row("Time zone", zone_name));
        // choosing one by hand: through Android's time zone detector (Android 12 on); without it,
        // Android's own date & time screen
        let manual = auto_tz == Some(false);
        let mut picker: Option<Element<'_, Message>> = None;
        if manual && self.sys_feature("time_detector") {
            let p = self.palette();
            zone = zone.push(
                text_input("Search a city or region", &self.system.tz_query)
                    .on_input(|s| Message::Sys(SysMsg::TzQuery(s)))
                    .padding([12, 14])
                    .size(15.0)
                    .style(move |_, _| text_input::Style {
                        background: Background::Color(p.surface_alt),
                        border: Border { color: p.border, width: 1.0, radius: 12.0.into() },
                        icon: p.text_muted,
                        placeholder: p.text_subtle,
                        value: p.text,
                        selection: p.accent_soft,
                    }),
            );
            let q = self.system.tz_query.trim().to_lowercase().replace(' ', "_");
            if q.len() >= 2 {
                let mut list = column![].spacing(2);
                for z in zones().iter().filter(|z| z.to_lowercase().contains(&q)).take(30) {
                    list = list.push(self.st_action_row(
                        "map-pin",
                        zone_label(z),
                        Some(z.clone()),
                        if *z == self.hw.timezone { StTone::Accent } else { StTone::Normal },
                        Message::Sys(SysMsg::TzPick(z.clone())),
                    ));
                }
                picker = Some(self.st_card(list));
            }
        } else if manual && let Some(r) = self.sys_android_row("map-pin", "Choose time zone", "Android's date & time", "date") {
            zone = zone.push(self.st_divider()).push(r);
        }
        col = col.push(self.st_section("Time zone")).push(self.st_card(zone));
        if let Some(pk) = picker {
            col = col.push(pk);
        }
        col.into()
    }

    pub(crate) fn view_languages_page(&self) -> Element<'_, Message> {
        let l = self.config.keyboard_layout.min(2);
        let layouts = self.st_segmented(
            ["QWERTY", "QWERTZ", "AZERTY"]
                .iter()
                .enumerate()
                .map(|(i, n)| (None, (*n).to_owned(), l as usize == i, Message::Sys(SysMsg::KeyboardLayout(i as u8))))
                .collect(),
        );
        // the languages: tap one on or off (the globe key goes through those on)
        let mut langs = column![].spacing(2);
        for (i, l) in crate::osk_layouts::LANGS.iter().enumerate() {
            if i > 0 {
                langs = langs.push(self.st_divider());
            }
            let on = self.config.keyboard_languages.iter().any(|c| c == l.code);
            let row = enz_preferences_row(l.native);
            // (English is English in both)
            let row = if l.native == l.english { row } else { row.subtitle(l.english) };
            langs = langs.push(
                row.tokens(mobile_pref_row_tokens())
                    .switch(on, move |_| Message::Sys(SysMsg::KeyboardLanguage(l.code)))
                    .into_element(),
            );
        }
        let kb = column![
            self.st_field("English layout", None, layouts),
            self.st_divider(),
            self.sys_switch(
                "Suggestions",
                "Words above the keys as you type, and the next word",
                "sparkles",
                self.config.keyboard_suggestions,
                Message::Sys(SysMsg::KeyboardOption("suggestions", !self.config.keyboard_suggestions)),
            ),
            self.st_divider(),
            self.sys_switch(
                "Autocorrect",
                "Fix a mistyped word on space; Backspace right after undoes it",
                "spell-check",
                self.config.keyboard_autocorrect,
                Message::Sys(SysMsg::KeyboardOption("autocorrect", !self.config.keyboard_autocorrect)),
            ),
            self.st_divider(),
            self.sys_switch(
                "Auto capitals",
                "A capital letter at the start of a sentence",
                "case-upper",
                self.config.keyboard_auto_caps,
                Message::Sys(SysMsg::KeyboardOption("caps", !self.config.keyboard_auto_caps)),
            ),
            self.st_divider(),
            self.sys_switch(
                "Voice typing",
                if self.dictation_ok {
                    "The microphone above the keys: what you say is typed, word by word in English. Recognised on the phone; nothing is sent anywhere"
                } else {
                    "Needs the on-device AI package (enzimos-mobile-ai)"
                },
                "mic",
                self.dictation_ok && self.config.keyboard_voice,
                Message::Sys(SysMsg::KeyboardOption("voice", !self.config.keyboard_voice)),
            ),
            self.st_divider(),
            self.sys_switch(
                "Key vibration",
                "A light tick on each key",
                "vibrate",
                self.config.keyboard_haptics,
                Message::ToggleKeyboardHaptics,
            ),
            self.st_divider(),
            self.st_action_row(
                "trash-2",
                if self.system.kb_reset_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                    "Tap again to forget them"
                } else {
                    "Reset learned words"
                },
                Some(self.system.status.clone().filter(|s| s.starts_with("Learned")).unwrap_or_else(|| {
                    "The words, names and phrases the keyboard picked up from your typing".to_owned()
                })),
                StTone::Destructive,
                Message::Sys(SysMsg::KeyboardReset),
            ),
        ]
        .spacing(4);
        let mut col = column![
            self.st_section("Keyboard languages"),
            self.st_card(langs),
            self.st_note("With several on, the globe key goes from one to the next. Suggestions use each one's dictionary."),
            self.st_section("On-screen keyboard"),
            self.st_card(kb),
            self.st_note("Hold a letter for its accents. Words you type are learned on this phone only (never in password fields)."),
        ]
        .spacing(6);
        let locale = if self.hw.locale.is_empty() { "Android's".to_owned() } else { self.hw.locale.clone() };
        let sub = format!("{locale} · Android apps, dates and numbers");
        if let Some(card) = self.sys_card(vec![self.sys_android_row("globe", "Languages & region", sub, "locale")]) {
            col = col.push(self.st_section("Language & region")).push(card);
        }
        col.push(self.st_note("enzimOS and the enzim apps are in English for now.")).into()
    }

    pub(crate) fn view_storage_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let Some(s) = &self.system.storage else {
            return self.st_note("Measuring… (this takes a few seconds)");
        };
        if s.total == 0 {
            return self.st_note("The storage couldn't be measured.");
        }
        let used = s.total.saturating_sub(s.free);
        let colors = [0x0a84ff, 0xff9f0a, 0x30d158, 0xbf5af2, 0x64d2ff, 0xff375f, 0x8e8e93];
        let total = s.total.max(1) as f32;
        let mut bar = row![].height(Length::Fixed(14.0)).width(Length::Fill);
        for (i, (_, _, b)) in s.parts.iter().enumerate() {
            let w = (*b as f32 / total * 1000.0).round() as u16;
            if w == 0 {
                continue;
            }
            let c = Color::from_rgb8((colors[i] >> 16) as u8, (colors[i] >> 8) as u8, colors[i] as u8);
            bar = bar.push(
                container(Space::new())
                    .width(Length::FillPortion(w))
                    .height(Length::Fill)
                    .style(move |_| container::Style { background: Some(Background::Color(c)), ..Default::default() }),
            );
        }
        let free_w = ((s.free as f32 / total) * 1000.0).round() as u16;
        let free_c = p.surface_alt;
        bar = bar.push(
            container(Space::new())
                .width(Length::FillPortion(free_w.max(1)))
                .height(Length::Fill)
                .style(move |_| container::Style { background: Some(Background::Color(free_c)), ..Default::default() }),
        );
        let bar = container(bar).clip(true).style(|_| container::Style {
            border: Border { radius: 7.0.into(), ..Default::default() },
            ..Default::default()
        });
        let mut list = column![].spacing(2);
        for (i, (label, icon, b)) in s.parts.iter().enumerate() {
            let c = Color::from_rgb8((colors[i] >> 16) as u8, (colors[i] >> 8) as u8, colors[i] as u8);
            if i > 0 {
                list = list.push(self.st_divider());
            }
            list = list.push(
                row![
                    enz_icon(icon).size(17.0).tint(c).into_element(),
                    text(*label).size(15.0).color(p.text).width(Length::Fill),
                    text(size(*b)).size(14.0).color(p.text_muted),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .padding([10, 8]),
            );
        }
        let mut col = column![
            self.st_section(format!("{} used of {}", size(used), size(s.total))),
            self.st_card(column![bar, text(format!("{} free", size(s.free))).size(13.0).color(p.text_muted)].spacing(8).padding(4)),
            self.st_card(list),
        ]
        .spacing(6);
        if s.pkg_cache > 0 {
            col = col.push(self.st_section("Free up space")).push(self.st_card(self.st_action_row(
                "trash-2",
                "Downloaded Linux packages",
                Some(format!("{} · kept after installing, not needed", size(s.pkg_cache))),
                StTone::Normal,
                Message::Sys(SysMsg::ClearPackageCache),
            )));
        }
        col.push(self.st_note("Android & other: Android, its apps and their data. Shared folders are counted once."))
            .into()
    }

    pub(crate) fn view_backup_page(&self) -> Element<'_, Message> {
        let mut col = column![self.st_section("Android")].spacing(6);
        match self.sys_card(vec![self.sys_android_row(
            "archive",
            "Back up Android",
            "Android's backup: apps' data, contacts, call log, texts and, if chosen, shared files",
            "backup",
        )]) {
            Some(card) => {
                col = col
                    .push(card)
                    .push(self.st_note("Shared files (Pictures, Documents, Downloads…) are Android's storage: its backup can include them."));
            }
            None => col = col.push(self.sys_unready().unwrap_or_else(|| self.st_note("This Android has no backup screen."))),
        }
        // Linux: the apps' and the shell's own data, as an archive in Android's Documents
        let busy = self.system.backup_busy;
        let mut linux = column![self.st_action_row(
            "archive",
            if busy { "Working…" } else { "Back up now" },
            Some("Mail accounts, notes, the browser's bookmarks and history, settings".to_owned()),
            StTone::Accent,
            if busy { Message::Noop } else { Message::Sys(SysMsg::BackupNow) },
        )]
        .spacing(2);
        let offset = self.utc_offset_sec();
        for a in &self.system.backups {
            let armed = self.system.restore_armed.as_ref().is_some_and(|(n, t)| *n == a.name && t.elapsed() < Duration::from_secs(5));
            let when = crate::linux_backup::stamp(a.when as i64 + offset);
            let label = format!("{} {}:{}", &when[..10], &when[11..13], &when[13..15]);
            linux = linux.push(self.st_divider()).push(
                enz_preferences_row(label)
                    .subtitle(if armed { "Tap Restore again: the apps close and enzimOS restarts".to_owned() } else { size(a.bytes) })
                    .icon("history")
                    .tokens(mobile_pref_row_tokens())
                    .action(if armed { "Restore?" } else { "Restore" }, Message::Sys(SysMsg::RestoreTap(a.name.clone())))
                    .into_element(),
            );
        }
        linux = linux.push(self.st_divider()).push(
            enz_preferences_row("Back up weekly")
                .subtitle("While charging; keeps the last 3")
                .icon("calendar-clock")
                .tokens(mobile_pref_row_tokens())
                .switch(self.config.backup_auto, |on| Message::Sys(SysMsg::BackupAuto(on)))
                .into_element(),
        );
        col = col.push(self.st_section("Linux")).push(self.st_card(linux));
        if let Some(s) = &self.system.status {
            col = col.push(self.st_note(s.clone()));
        }
        col.push(self.st_note(
            "Kept in Documents › enzimOS backups (Android's storage: it outlives reinstalling enzimOS, and Android's backup can include it). \
             Shared folders are Android's already; caches stay out. Saved passwords open only on the phone that saved them.",
        ))
        .into()
    }

    pub(crate) fn view_updates_page(&self) -> Element<'_, Message> {
        let prop = |k: &str| self.sys_get(&format!("prop/{k}")).map(str::to_owned);
        let mut col = column![].spacing(6);
        let android: Vec<Option<Element<'_, Message>>> = vec![
            prop("ro.build.version.release").map(|v| self.fact_row("Android", v)),
            prop("ro.lineage.display.version").map(|v| self.fact_row("LineageOS", lineage_label(&v))),
            prop("ro.build.version.security_patch").map(|v| self.fact_row("Security update", v)),
        ];
        if let Some(card) = self.sys_card(android) {
            col = col
                .push(self.st_section("Android"))
                .push(card)
                // (an Android update replaces the boot image, and with it the root enzUI runs on)
                .push(self.st_note("Android's own system updates are off for now: they haven't been tested with enzimOS."));
        }
        // enzimOS Mobile: one update for enzUI and its Linux system (enzimos-update)
        let has_updater = std::path::Path::new(UPDATER).exists();
        let linux_info = self.system.linux.as_ref();
        let mut sys = column![].spacing(4);
        let release = linux_info.and_then(|l| l.enzui_release.clone());
        sys = sys.push(self.fact_row(
            "enzimOS",
            match &release {
                Some(r) => format!("Alpha · {r} UTC"),
                None => "Installed from a computer".to_owned(),
            },
        ));
        if let Some(l) = linux_info {
            if l.installed > 0 {
                sys = sys.push(self.fact_row("Linux packages", l.installed.to_string()));
            }
            if let Some(d) = &l.last_upgrade {
                sys = sys.push(self.fact_row("Last full update", d.clone()));
            }
        }
        sys = sys.push(self.st_divider());
        // (the Android app waiting to be installed is offered whatever the last run was)
        let android_pending = self.system.update_run.as_ref().is_some_and(|r| r.android_pending && r.state != "running");
        let run = self.system.update_run.as_ref().filter(|r| !r.state.is_empty() && r.state != "idle");
        let pending: &[PendingUpdate] = match &self.system.updates {
            Some(Ok(v)) => v,
            _ => &[],
        };
        let mut notes: Vec<String> = Vec::new();
        match run.map(|r| r.state.as_str()) {
            Some("running") => {
                let r = run.unwrap();
                sys = sys.push(self.st_action_row(
                    "refresh-cw",
                    "Updating…",
                    Some(if r.step.is_empty() { "Working".to_owned() } else { r.step.clone() }),
                    StTone::Normal,
                    Message::Noop,
                ));
                notes.push("Keep the phone charging and on Wi-Fi. Leaving Settings doesn't stop the update.".to_owned());
            }
            Some("failed") => {
                let r = run.unwrap();
                sys = sys.push(self.st_action_row(
                    "triangle-alert",
                    "The update didn't finish",
                    Some(if r.message.is_empty() { "Try again".to_owned() } else { r.message.clone() }),
                    StTone::Destructive,
                    Message::Sys(SysMsg::StartUpdate),
                ));
                notes.push("Tap to try again. Nothing is half-installed: each package is replaced whole.".to_owned());
            }
            _ if android_pending => {
                sys = sys.push(self.st_action_row(
                    "rotate-cw",
                    "Restart to finish",
                    Some("Installs the new enzimOS app on Android's side, then restarts the phone".to_owned()),
                    StTone::Accent,
                    Message::Sys(SysMsg::FinishUpdate),
                ));
            }
            Some("done") if run.unwrap().shell_restart => {
                sys = sys.push(self.st_action_row(
                    "rotate-cw",
                    "Restart enzimOS",
                    Some("Starts the new version (open apps close)".to_owned()),
                    StTone::Accent,
                    Message::Sys(SysMsg::RestartShell),
                ));
            }
            _ => {}
        }
        let busy = run.is_some_and(|r| r.state == "running");
        if !busy {
            if !pending.is_empty() {
                // the system's updates; the enzim apps' come along (one pacman upgrade) until they
                // are Flatpaks, which update in Store
                let apps = pending.iter().filter(|u| u.app).count();
                let ours = pending.iter().filter(|u| u.system).count();
                let linux = pending.len() - ours - apps;
                let what = match (ours, linux) {
                    (0, 0) => format!("{apps} app update{}", if apps == 1 { "" } else { "s" }),
                    (0, l) => format!("{l} Linux update{}", if l == 1 { "" } else { "s" }),
                    (e, 0) => format!("{e} enzimOS update{}", if e == 1 { "" } else { "s" }),
                    (e, l) => format!("{e} enzimOS, {l} Linux"),
                };
                sys = sys.push(self.st_action_row(
                    "download",
                    if has_updater { "Update now" } else { "Updates available" },
                    Some(what),
                    StTone::Accent,
                    if has_updater { Message::Sys(SysMsg::StartUpdate) } else { Message::Noop },
                ));
                let mut names: Vec<&str> = pending.iter().filter(|u| u.system).map(|u| u.name.as_str()).collect();
                names.extend(pending.iter().filter(|u| !u.system && !u.app).map(|u| u.name.as_str()));
                let more = names.len().saturating_sub(12);
                let mut list = names.into_iter().take(12).collect::<Vec<_>>().join(", ");
                if more > 0 {
                    list.push_str(&format!(" and {more} more"));
                }
                if !list.is_empty() {
                    notes.push(format!("{list}."));
                }
                if apps > 0 && ours + linux > 0 {
                    notes.push(format!(
                        "Includes {apps} enzim app update{}: they come with the system until the apps move to Store.",
                        if apps == 1 { "" } else { "s" }
                    ));
                }
            }
            let status = match (&self.system.updates, self.system.updates_busy) {
                (_, true) => "Checking…".to_owned(),
                (None, _) => "Not checked yet".to_owned(),
                (Some(Ok(v)), _) if v.is_empty() => "Up to date".to_owned(),
                (Some(Ok(_)), _) => "Updates available".to_owned(),
                (Some(Err(e)), _) => e.clone(),
            };
            sys = sys.push(self.st_action_row(
                "search",
                "Check for updates",
                Some(status),
                StTone::Normal,
                Message::Sys(SysMsg::CheckUpdates),
            ));
        }
        col = col.push(self.st_section("enzimOS Mobile")).push(self.st_card(sys));
        for n in notes {
            col = col.push(self.st_note(n));
        }
        col.push(self.st_note(if has_updater {
            "The system: enzimOS and its Linux system (Arch Linux ARM), from enzimOS Mobile's alpha channel. Apps update in Store."
        } else {
            "This phone's enzimOS was installed from a computer: run installer/install.sh system to move it to the update channel."
        }))
        .into()
    }

    pub(crate) fn view_reset_page(&self) -> Element<'_, Message> {
        let armed = self.system.reset_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        let mut col = column![
            self.st_section("enzimOS"),
            self.st_card(self.st_action_row(
                "rotate-ccw",
                if armed { "Tap again to reset" } else { "Reset settings" },
                Some("Look, sounds, Control Center, notifications and the rest back to their defaults. Home Screen, apps, PIN and files stay.".to_owned()),
                StTone::Destructive,
                Message::Sys(SysMsg::ResetSettings),
            )),
        ]
        .spacing(6);
        if let Some(s) = &self.system.status {
            col = col.push(self.st_note(s.clone()));
        }
        let factory = self.sys_get("screen/factory_reset").map(|c| {
            self.st_action_row(
                "triangle-alert",
                "Erase all data (factory reset)",
                Some("Android asks first. Everything goes, the Linux system and enzimOS included.".to_owned()),
                StTone::Destructive,
                Message::Sys(SysMsg::OpenAndroid(c.to_owned())),
            )
        });
        if let Some(card) = self.sys_card(vec![
            self.sys_android_row("signal", "Reset mobile network settings", "APNs and mobile network choices", "reset_mobile"),
            factory,
        ]) {
            col = col.push(self.st_section("Android")).push(card);
        }
        col.into()
    }

    pub(crate) fn view_developer_page(&self) -> Element<'_, Message> {
        if let Some(n) = self.sys_unready() {
            return n;
        }
        // (all AOSP settings; a missing one has Android's default: off, 1×)
        let flip = |k: &'static str| Message::Sys(SysMsg::Set(k, if self.sys_on(k) { "0" } else { "1" }.to_owned()));
        let enabled = self.sys_on("global/development_settings_enabled");
        let mut col = column![self.st_card(self.sys_switch(
            "Developer options",
            "Android's debugging settings",
            "code",
            enabled,
            flip("global/development_settings_enabled"),
        ))]
        .spacing(6);
        if !enabled {
            return col.into();
        }
        let (tcp, wireless) = adb_status(&self.system.android);
        if let Some(card) = self.sys_card(vec![
            self.sys_flag(
                "global/adb_enabled",
                "USB debugging",
                "adb from a computer (turning it off also ends network debugging)",
                "usb",
            ),
            Some(self.fact_row("ADB over TCP", tcp)),
            Some(self.fact_row("Paired Wi-Fi ADB", wireless)),
        ]) {
            col = col.push(self.st_section("Debugging")).push(card);
        }
        let stay = self.sys_get("global/stay_on_while_plugged_in").is_some_and(|v| v != "0");
        let screen = column![
            self.sys_switch(
                "Stay awake while charging",
                "The screen never turns off while plugged in",
                "battery-charging",
                stay,
                Message::Sys(SysMsg::Set("global/stay_on_while_plugged_in", if stay { "0" } else { "7" }.to_owned())),
            ),
            self.st_divider(),
            self.sys_switch("Show taps", "A dot where the screen is touched", "pointer", self.sys_on("system/show_touches"), flip("system/show_touches")),
            self.st_divider(),
            self.sys_switch(
                "Pointer location",
                "Touch coordinates across the top",
                "crosshair",
                self.sys_on("system/pointer_location"),
                flip("system/pointer_location"),
            ),
        ]
        .spacing(2);
        let scales = ["0", "0.5", "1.0", "1.5", "2.0", "5.0"];
        let cur = self.sys_get("global/window_animation_scale").unwrap_or("1.0");
        let idx = scales.iter().position(|s| s.parse::<f32>().ok() == cur.parse::<f32>().ok()).unwrap_or(2);
        let anim = self.st_steps(
            "Android apps' animations",
            ["Off", "0.5×", "1×", "1.5×", "2×", "5×"].map(str::to_owned).to_vec(),
            idx,
            move |i| Message::Sys(SysMsg::AnimationScale(scales[i])),
        );
        col = col
            .push(self.st_section("Screen & input"))
            .push(self.st_card(screen))
            .push(self.st_section("Animations"))
            .push(self.st_card(anim))
            .push(self.st_note("enzimOS's own animations: Display → Reduce Motion."));
        if let Some(card) = self.sys_card(vec![self.sys_android_row("sliders-horizontal", "All developer options", "Android's page", "dev")]) {
            col = col.push(card);
        }
        col.push(self.st_note("Logs: /data/local/tmp/enzimos-mobile.log (the shell), adb logcat (Android).")).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineage_versions_are_short() {
        assert_eq!(lineage_label("23-20261010-NIGHTLY-device"), "23 · 2026-10-10 nightly");
        assert_eq!(lineage_label("—"), "—");
    }

    #[test]
    fn zone_labels_read_like_places() {
        assert_eq!(zone_label("Europe/Paris"), "Paris · Europe");
        assert_eq!(zone_label("America/Argentina/Buenos_Aires"), "Buenos Aires · America/Argentina");
        assert_eq!(zone_label("UTC"), "UTC");
    }

    #[test]
    fn reset_keeps_home_apps_and_security() {
        let mut old = desktop_apps::ShellConfig::default();
        old.lock_pin_hash = Some("x".to_owned());
        old.lock_pin_len = 6;
        old.dock_ids = vec!["a".to_owned()];
        old.battery_saver = true;
        old.keyboard_haptics = false;
        let c = reset_config(&old);
        assert_eq!(c.lock_pin_hash.as_deref(), Some("x"));
        assert_eq!(c.lock_pin_len, 6);
        assert_eq!(c.dock_ids, ["a"]);
        assert!(!c.battery_saver && c.keyboard_haptics);
    }
}

/// Android has independent classic TCP and paired wireless ADB transports.
fn adb_status(values: &HashMap<String, String>) -> (String, String) {
    let get = |key: &str| values.get(key).map(String::as_str).filter(|v| !v.is_empty());
    let listeners = values.get("adb_listeners");
    let status = |raw: Option<&str>| {
        let port = raw?.parse::<u16>().ok().filter(|p| *p > 0)?;
        Some(match listeners {
            Some(ports) if ports.split_whitespace().any(|p| p.parse() == Ok(port)) => format!("On · {port}"),
            Some(_) => "Off".to_owned(),
            None => format!("Port {port} configured"),
        })
    };
    let tcp = get("prop/service.adb.tcp.port").or_else(|| get("prop/persist.adb.tcp.port"));
    let paired = status(get("adb_tls_port")).unwrap_or_else(|| match get("global/adb_wifi_enabled") {
        Some("1") => "Enabled".into(),
        Some("0") => "Off".into(),
        _ => "Unknown".into(),
    });
    (status(tcp).unwrap_or_else(|| "Off".into()), paired)
}

#[test]
fn debugging_transports_are_independent() {
    let mut values = HashMap::from([
        ("prop/persist.adb.tcp.port".into(), "5555".into()),
        ("prop/service.adb.tcp.port".into(), String::new()),
        ("adb_listeners".into(), "37955 5555".into()),
        ("adb_tls_port".into(), "37955".into()),
    ]);
    assert_eq!(adb_status(&values), ("On · 5555".into(), "On · 37955".into()));
    values.insert("prop/service.adb.tcp.port".into(), "-1".into());
    assert_eq!(adb_status(&values).0, "Off");
    values.insert("adb_listeners".into(), String::new());
    assert_eq!(adb_status(&values).1, "Off");
}
