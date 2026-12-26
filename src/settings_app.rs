//! Settings, Phone, Clock, Recorder, Reminders and Passwords as their own enzUI apps.
//!
//! The same binary runs as `enzimos-mobile --settings[=<req>]`, `--phone[=<req>]`, `--clock` …: one
//! normal app window (app id `enzui-<kind>`) showing that app, nothing
//! of the shell (no home / bars / panels, no notification server, no app lifecycle, no gesture
//! handling). It is a regular app to the compositor: it opens with the app animation, has its
//! own switcher card, goes edge to edge, Back navigates inside it.
//!
//! What stays in the shell: the call screen (incoming / ongoing calls must show over anything,
//! also the lock screen), notifications, the keyboard.
//!
//! Shared state: settings.json (each process reloads it when the other one wrote it), the
//! enzUI theme file, and the hardware bridge (each app has its own connection). The few things
//! only the shell can do (lock now, open the widget gallery) go to it as bridge "shell actions"
//! (broadcast back to the shell as gestures).
//!
//! Requests ("deep links"): the shell starts the app with one, or, if it is already running,
//! sends it over `/tmp/enzimos-mobile-<kind>.sock` and focuses its window.
//!   settings: a page name ("hub", "network", …)
//!   phone:    "keypad" | "recents" | "contacts" | "dial:<number>"

use std::sync::OnceLock;
use std::time::{Instant, SystemTime};

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKind {
    Settings,
    Phone,
    Clock,
    Recorder,
    Reminders,
    Passwords,
}

impl AppKind {
    const ALL: [AppKind; 6] = [AppKind::Settings, AppKind::Phone, AppKind::Clock, AppKind::Recorder, AppKind::Reminders, AppKind::Passwords];

    pub fn name(self) -> &'static str {
        match self {
            AppKind::Settings => "settings",
            AppKind::Phone => "phone",
            AppKind::Clock => "clock",
            AppKind::Recorder => "recorder",
            AppKind::Reminders => "reminders",
            AppKind::Passwords => "passwords",
        }
    }

    pub fn app_id(self) -> &'static str {
        match self {
            AppKind::Settings => "dev.enzim.Settings",
            AppKind::Phone => "dev.enzim.Phone",
            AppKind::Clock => "dev.enzim.Clock",
            AppKind::Recorder => "dev.enzim.Recorder",
            AppKind::Reminders => "dev.enzim.Reminders",
            AppKind::Passwords => "dev.enzim.Passwords",
        }
    }

    /// Window title (also how the shell matches the window to its Home icon)
    pub fn title(self) -> &'static str {
        match self {
            AppKind::Settings => "Settings",
            AppKind::Phone => "Phone",
            AppKind::Clock => "Clock",
            AppKind::Recorder => "Recorder",
            AppKind::Reminders => "Reminders",
            AppKind::Passwords => "Passwords",
        }
    }

    /// The shell's app id for its icon
    pub fn builtin_id(self) -> String {
        format!("builtin:{}", self.name())
    }

    fn socket(self) -> String {
        format!("/tmp/enzimos-mobile-{}.sock", self.name())
    }

    pub fn from_builtin_id(id: &str) -> Option<AppKind> {
        let n = id.strip_prefix("builtin:")?;
        Self::ALL.into_iter().find(|k| k.name() == n)
    }
}

/// (kind, start request) of this process when it runs as one of the apps
static MODE: OnceLock<(AppKind, String)> = OnceLock::new();

/// Parse `--<kind>[=request]` (call once at startup); true if this process is an app
pub fn init_from_args() -> bool {
    for a in std::env::args().skip(1) {
        for k in AppKind::ALL {
            let flag = format!("--{}", k.name());
            if a == flag || a.starts_with(&format!("{flag}=")) {
                let req = a.strip_prefix(&format!("{flag}=")).unwrap_or("").to_owned();
                let _ = MODE.set((k, req));
                return true;
            }
        }
    }
    false
}

/// This process is one of the apps (Settings / Phone / Clock …), not the shell
pub fn settings_mode() -> bool {
    MODE.get().is_some()
}

/// Which app this process is
pub fn app_kind() -> Option<AppKind> {
    MODE.get().map(|(k, _)| *k)
}

/// The request the app was started with
pub fn start_request() -> String {
    MODE.get().map(|(_, r)| r.clone()).unwrap_or_default()
}

/// The view an app starts on (its request is applied right after)
pub fn start_view() -> BuiltinView {
    match app_kind() {
        Some(AppKind::Phone) => BuiltinView::Phone(PhoneTab::Keypad),
        Some(AppKind::Clock) => BuiltinView::Clock,
        Some(AppKind::Recorder) => BuiltinView::Recorder,
        Some(AppKind::Reminders) => BuiltinView::Reminders,
        Some(AppKind::Passwords) => BuiltinView::Passwords,
        _ => BuiltinView::Settings(page_from_name(&start_request()).unwrap_or(SettingsPage::Hub)),
    }
}

const PAGES: &[(SettingsPage, &str)] = &[
    (SettingsPage::Hub, "hub"),
    (SettingsPage::Network, "network"),
    (SettingsPage::Bluetooth, "bluetooth"),
    (SettingsPage::Display, "display"),
    (SettingsPage::Appearance, "appearance"),
    (SettingsPage::Sound, "sound"),
    (SettingsPage::Battery, "battery"),
    (SettingsPage::Security, "security"),
    (SettingsPage::About, "about"),
    (SettingsPage::Apps, "apps"),
    (SettingsPage::AppDetail, "app-detail"),
    (SettingsPage::ControlCenter, "control-center"),
    (SettingsPage::ScreenTime, "screen-time"),
    (SettingsPage::Android, "android"),
    (SettingsPage::Mobile, "mobile"),
    (SettingsPage::PhoneLink, "phone-link"),
    (SettingsPage::Accounts, "accounts"),
    (SettingsPage::Ai, "ai"),
    (SettingsPage::SimDetail, "sim"),
    (SettingsPage::Notifications, "notifications"),
    (SettingsPage::NotificationHistory, "notification-history"),
    (SettingsPage::NotificationApp, "notification-app"),
    (SettingsPage::AppearanceTheme, "theme"),
    (SettingsPage::AppearanceText, "text-font"),
    (SettingsPage::AppearanceGlass, "materials"),
    (SettingsPage::AppearanceLayout, "shell-style"),
    (SettingsPage::AppearanceHome, "home-screen"),
    (SettingsPage::Wallpaper, "wallpaper"),
    (SettingsPage::LockScreenStyle, "lock-screen"),
    (SettingsPage::Fingerprints, "fingerprints"),
    (SettingsPage::MedicalId, "medical-id"),
    (SettingsPage::System, "system"),
    (SettingsPage::DateTime, "date-time"),
    (SettingsPage::Languages, "languages"),
    (SettingsPage::Storage, "storage"),
    (SettingsPage::Backup, "backup"),
    (SettingsPage::Updates, "updates"),
    (SettingsPage::Reset, "reset"),
    (SettingsPage::Developer, "developer"),
];

/// The page a Settings page goes back to (None: the start page itself)
pub fn settings_parent(p: SettingsPage) -> Option<SettingsPage> {
    match p {
        SettingsPage::Hub => None,
        SettingsPage::AppDetail => Some(SettingsPage::Apps),
        SettingsPage::Apns => Some(SettingsPage::SimDetail),
        SettingsPage::ApnEditor => Some(SettingsPage::Apns),
        SettingsPage::SimDetail => Some(SettingsPage::Mobile),
        SettingsPage::NotificationHistory | SettingsPage::NotificationApp => Some(SettingsPage::Notifications),
        SettingsPage::AppearanceTheme
        | SettingsPage::AppearanceText
        | SettingsPage::AppearanceGlass
        | SettingsPage::AppearanceLayout
        | SettingsPage::AppearanceHome => Some(SettingsPage::Appearance),
        SettingsPage::Wallpaper => Some(SettingsPage::Display),
        SettingsPage::LockScreenStyle | SettingsPage::Fingerprints | SettingsPage::MedicalId => Some(SettingsPage::Security),
        SettingsPage::DateTime
        | SettingsPage::Languages
        | SettingsPage::Storage
        | SettingsPage::Backup
        | SettingsPage::Updates
        | SettingsPage::Reset
        | SettingsPage::Developer => Some(SettingsPage::System),
        _ => Some(SettingsPage::Hub),
    }
}

impl PhoneShell {
    /// Where Back goes from Settings page `p`: the page a shared sub-page was opened from, else
    /// its parent
    pub(crate) fn settings_back(&self, p: SettingsPage) -> Option<SettingsPage> {
        self.settings_return.iter().rev().find(|(sub, _)| *sub == p).map(|(_, from)| *from).or_else(|| settings_parent(p))
    }
}

fn last_page_path() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache/enzim-settings-page"))
}

/// Settings: the page on screen, so a relaunch (after the app was hibernated in the background)
/// reopens where it was left. Detail pages need what they show: their list instead
pub fn remember_page(p: SettingsPage) {
    let p = match p {
        SettingsPage::Apns | SettingsPage::ApnEditor => SettingsPage::Mobile,
        SettingsPage::AppDetail | SettingsPage::SimDetail | SettingsPage::NotificationApp => settings_parent(p).unwrap_or(SettingsPage::Hub),
        p => p,
    };
    if let Some(path) = last_page_path() {
        if std::fs::read_to_string(&path).ok().as_deref() != Some(page_name(p)) {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
            let _ = std::fs::write(&path, page_name(p));
        }
    }
}

/// The page Settings was last on, if that was within the hour (later it starts on its start page)
pub fn remembered_page() -> Option<String> {
    let path = last_page_path()?;
    let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().ok()?;
    if age > std::time::Duration::from_secs(3600) {
        return None;
    }
    let name = std::fs::read_to_string(&path).ok()?.trim().to_owned();
    page_from_name(&name).map(|_| name)
}

pub fn page_name(p: SettingsPage) -> &'static str {
    PAGES.iter().find(|(q, _)| *q == p).map(|(_, n)| *n).unwrap_or("hub")
}

pub fn page_from_name(n: &str) -> Option<SettingsPage> {
    PAGES.iter().find(|(_, m)| *m == n.trim()).map(|(p, _)| *p)
}

/// The app's window: a normal toplevel (the compositor treats it as an app)
pub fn open_window() -> (window::Id, Task<Message>) {
    let kind = app_kind().unwrap_or(AppKind::Settings);
    let (id, task) = window::open(window::Settings {
        size: Size::new(crate::screen::w(), crate::screen::h() - DEFAULT_STATUS_BAR_H),
        decorations: false,
        platform_specific: window::settings::PlatformSpecific {
            application_id: kind.app_id().to_owned(),
            ..Default::default()
        },
        ..Default::default()
    });
    (id, task.map(|opened| Message::WindowOpened(opened, ShellWindowKind::SettingsApp)))
}

/// App: requests sent by the shell while it runs ("<request>\n" per connection)
pub fn page_requests() -> Subscription<Message> {
    Subscription::run(|| {
        iced::stream::channel(8, |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
            use iced::futures::SinkExt;
            use tokio::io::AsyncBufReadExt;
            let Some(kind) = app_kind() else { return };
            let path = kind.socket();
            let _ = std::fs::remove_file(&path);
            let Ok(listener) = tokio::net::UnixListener::bind(&path) else {
                return;
            };
            loop {
                let Ok((stream, _)) = listener.accept().await else { continue };
                let mut lines = tokio::io::BufReader::new(stream).lines();
                if let Ok(Some(line)) = lines.next_line().await {
                    let _ = output.send(Message::AppRequest(line.trim().to_owned())).await;
                }
            }
        })
    })
}

/// The executable to start a built-in app from. After an update replaced the binary under a
/// running shell, `current_exe` reads "<path> (deleted)", which can't be started: the installed
/// file at the same path is the one to run.
fn own_exe() -> std::path::PathBuf {
    const INSTALLED: &str = "/usr/local/bin/enzimos-mobile";
    match std::env::current_exe() {
        Ok(p) => {
            let s = p.to_string_lossy();
            match s.strip_suffix(" (deleted)") {
                Some(orig) => orig.into(),
                None if p.exists() => p,
                None => INSTALLED.into(),
            }
        }
        Err(_) => INSTALLED.into(),
    }
}

/// Shell side: hand a running app a request
fn send_request(kind: AppKind, req: &str) -> bool {
    use std::io::Write;
    match std::os::unix::net::UnixStream::connect(kind.socket()) {
        Ok(mut s) => writeln!(s, "{req}").is_ok(),
        Err(_) => false,
    }
}

/// settings.json's modification time (all processes write it)
pub fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(desktop_apps::config_path()).and_then(|m| m.modified()).ok()
}

/// A Back-capable request string for Settings pages
pub fn settings_request(page: SettingsPage) -> String {
    page_name(page).to_owned()
}

impl PhoneShell {
    /// Shell: open Settings (the app) at `page` (None: as it was / its start page)
    pub(crate) fn launch_settings_app(&mut self, page: Option<SettingsPage>) -> Task<Message> {
        self.launch_builtin_app(AppKind::Settings, page.map(settings_request))
    }

    /// Shell: open one of the apps with a request (None: as it was)
    pub(crate) fn launch_builtin_app(&mut self, kind: AppKind, req: Option<String>) -> Task<Message> {
        let builtin = kind.builtin_id();
        self.context_menu = None;
        self.config.recent_apps.retain(|x| *x != builtin);
        self.config.recent_apps.insert(0, builtin.clone());
        self.config.recent_apps.truncate(8);
        desktop_apps::save_config(&self.config);
        let running = self
            .hw
            .windows
            .iter()
            .find(|w| !w.ghost && (w.app_id == kind.app_id() || w.title == kind.title()))
            .map(|w| w.id);
        if let Some(id) = running {
            self.lifecycle.thaw_window(id, &self.hw.windows);
            if let Some(r) = req {
                send_request(kind, &r);
            }
            bridge::send_command(&BridgeCommand::WmFocus { id });
        } else {
            let exe = own_exe();
            let arg = match &req {
                Some(r) => format!("--{}={r}", kind.name()),
                None => format!("--{}", kind.name()),
            };
            match std::process::Command::new(exe)
                .arg(arg)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                Ok(mut child) => {
                    // reap it when it exits (no zombies)
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    if settings_mode() {
                        // started from another app (e.g. Phone → Messages): no shell splash
                        return Task::none();
                    }
                    // the launch screen grows out of the tapped icon, like any app
                    let sz = self.config.icon_size;
                    let origin = self
                        .last_press_pos
                        .map(|p| iced::Rectangle { x: p.x - sz / 2.0, y: p.y - sz / 2.0, width: sz, height: sz })
                        .unwrap_or(iced::Rectangle { x: crate::screen::w() / 2.0 - sz / 2.0, y: crate::screen::h() / 2.0 - sz / 2.0, width: sz, height: sz });
                    self.launch_splash = Some((builtin, origin, Instant::now()));
                    self.splash_done = None;
                    self.splash_failed = None;
                }
                Err(e) => log::warn!("{} app: {e}", kind.name()),
            }
        }
        if settings_mode() {
            return Task::none();
        }
        self.builtin_view = BuiltinView::None;
        self.sync_home_gestures();
        let t1 = self.close_shade_window();
        let t2 = self.close_drawer();
        Task::batch([t1, t2])
    }

    /// App: apply a request from the shell (or the start request)
    pub(crate) fn handle_app_request(&mut self, req: &str) -> Task<Message> {
        let req = req.trim();
        match app_kind() {
            // a notification's "Notification settings": that app's page
            Some(AppKind::Settings) if req.starts_with("notif-app:") => {
                self.notif_app_page = Some(req["notif-app:".len()..].to_owned());
                let t = self.open_builtin_view(BuiltinView::Settings(SettingsPage::NotificationApp));
                // (opened from outside: Back goes to Notifications, not to the page Settings was on)
                self.settings_return.retain(|(sub, _)| *sub != SettingsPage::NotificationApp);
                t
            }
            Some(AppKind::Settings) => match page_from_name(req) {
                Some(p) => self.open_builtin_view(BuiltinView::Settings(p)),
                None => Task::none(),
            },
            Some(AppKind::Phone) => {
                if let Some(num) = req.strip_prefix("dial:") {
                    let t = self.open_builtin_view(BuiltinView::Phone(PhoneTab::Keypad));
                    self.dial_number = num.to_owned();
                    return t;
                }
                let tab = match req {
                    "recents" => PhoneTab::Recents,
                    "contacts" => PhoneTab::Contacts,
                    "keypad" => PhoneTab::Keypad,
                    _ => return Task::none(),
                };
                self.open_builtin_view(BuiltinView::Phone(tab))
            }
            Some(AppKind::Recorder) => {
                let t = self.open_builtin_view(BuiltinView::Recorder);
                Task::batch([t, self.update(Message::Recorder(crate::recorder::RecMsg::Load))])
            }
            Some(AppKind::Passwords) => {
                let t = self.open_builtin_view(BuiltinView::Passwords);
                Task::batch([t, self.update(Message::Passwords(crate::passwords::PwMsg::Load))])
            }
            Some(AppKind::Reminders) => {
                self.reminders.list = crate::reminders::load();
                self.open_builtin_view(BuiltinView::Reminders)
            }
            Some(AppKind::Clock) => {
                let t = self.open_builtin_view(BuiltinView::Clock);
                if let Some(tab) = crate::clock_app::ClockTab::from_request(req) {
                    self.clock.tab = tab;
                    self.clock.edit = None;
                }
                t
            }
            None => Task::none(),
        }
    }

    /// App: Back (Alt+Left from the compositor) goes up inside the app; at the top it does
    /// nothing, so the compositor sees no redraw and leaves the app
    pub(crate) fn app_key_back(&mut self) -> Task<Message> {
        match self.builtin_view {
            BuiltinView::Passwords => {
                use crate::passwords::PwMsg;
                let st = &mut self.passwords;
                if let Some(d) = &st.draft {
                    if d.site.is_empty() && d.user.is_empty() && d.secret.is_empty() {
                        return self.update(Message::Passwords(PwMsg::New(false)));
                    }
                    st.discard = !st.discard;
                } else if st.confirm_delete.take().is_none() {
                    if st.open.take().is_some() {
                        st.reveal = false;
                    } else {
                        st.query.clear();
                    }
                }
                Task::none()
            }
            BuiltinView::Reminders if !self.reminders.draft.is_empty() || self.reminders.when.is_some() => {
                self.reminders.discard = !self.reminders.discard;
                Task::none()
            }
            BuiltinView::Phone(PhoneTab::Contacts) if self.contact_tone.is_some() => {
                self.update(Message::ContactTone(crate::contact_tone::ToneMsg::Close))
            }
            BuiltinView::Phone(PhoneTab::Contacts) if !self.contact_query.is_empty() => {
                self.update(Message::ContactQuery(String::new()))
            }
            BuiltinView::Settings(SettingsPage::Sound) if self.sound_picker.is_some() => {
                self.update(Message::Sound(sound_view::SoundMsg::Open(None)))
            }
            BuiltinView::Settings(SettingsPage::Apps) if self.default_app_picker.is_some() => {
                self.update(Message::DefaultApps(default_apps::DefaultAppsMsg::Open(None)))
            }
            BuiltinView::Settings(SettingsPage::Hub) => {
                self.settings_query.clear();
                Task::none()
            }
            BuiltinView::Settings(SettingsPage::Accounts) if self.dav.asking_remove.is_some() => {
                self.dav.asking_remove = None;
                Task::none()
            }
            BuiltinView::Settings(SettingsPage::Apns | SettingsPage::ApnEditor)
                if self.apn.confirm.is_some() => {
                self.apn.confirm = None;
                Task::none()
            }
            BuiltinView::Settings(SettingsPage::ApnEditor) if self.apn.changed() => {
                self.apn.confirm = Some("discard");
                Task::none()
            }
            BuiltinView::Settings(p) => {
                let up = self.settings_back(p).unwrap_or(SettingsPage::Hub);
                self.open_builtin_view(BuiltinView::Settings(up))
            }
            BuiltinView::Clock if self.clock.picker.is_some() => {
                self.clock.picker = None;
                Task::none()
            }
            BuiltinView::Clock if self.clock.edit.is_some() => {
                if self.clock.edit == self.clock.original {
                    return self.update(Message::Clock(crate::clock_app::ClockMsg::CloseEdit));
                }
                self.clock.discard = !self.clock.discard;
                Task::none()
            }
            BuiltinView::Clock if self.clock.adding_city => {
                self.clock.adding_city = false;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Both processes: pick up settings.json written by another one
    pub(crate) fn reload_config_if_changed(&mut self) {
        let m = config_mtime();
        if m == self.config_mtime {
            return;
        }
        self.config_mtime = m;
        let fresh = desktop_apps::load_config();
        if serde_json::to_string(&fresh).ok() == serde_json::to_string(&self.config).ok() {
            return;
        }
        // a schedule set in Settings applies at once (not at its next turn)
        let sched = |c: &desktop_apps::ShellConfig| {
            (
                (c.dark_schedule, c.dark_from, c.dark_to),
                (c.night_schedule, c.night_from, c.night_to),
                (c.focus_schedule, c.focus_from, c.focus_to),
            )
        };
        if sched(&fresh) != sched(&self.config) {
            self.sched_dark = None;
            self.sched_night = None;
            self.sched_focus = None;
        }
        if !settings_mode() && fresh.keyboard_reset_at != self.config.keyboard_reset_at {
            // Settings asked the keyboard to forget what it learned
            crate::osk_predict::clear_learned();
        }
        if fresh.ui_font != self.config.ui_font {
            crate::lock_fonts::apply_ui_font(&fresh.ui_font);
        }
        self.config = fresh;
        if !settings_mode() {
            // an app or category turned off in Settings: its notifications go at once
            self.drop_blocked_android_notifs();
            // a style changed in Settings: the compositor presents the panels by it
            self.send_shell_style();
            // what the Settings app changed that the shell acts on
            self.all_apps = desktop_apps::scan_desktop_apps();
            let wins = self.hw.windows.clone();
            for w in &wins {
                if self.config.background_allowed.iter().any(|a| w.app_id.contains(a.as_str())) {
                    self.lifecycle.thaw_window(w.id, &wins);
                }
            }
            self.run_lifecycle();
            self.sync_home_gestures();
            // keep the compositor in step with settings changed elsewhere
            bridge::send_command(&BridgeCommand::SetNavReserved { reserved: self.config.nav_buttons });
            self.sync_shade_dismiss();
            self.push_glass_to_compositor();
        }
    }

    /// App: things only the shell can do
    pub(crate) fn shell_action(&mut self, action: &str) -> Task<Message> {
        bridge::send_command(&BridgeCommand::ShellAction { action: action.to_owned() });
        Task::none()
    }

    /// Shell: an action sent by an app
    pub(crate) fn handle_shell_action(&mut self, action: &str) -> Task<Message> {
        // the Settings app gets these too (they're relayed to every client): only the shell acts
        if settings_mode() {
            return Task::none();
        }
        if let Some(component) = action.strip_prefix("android_open:") {
            // from Settings → Android apps: the frame lives in the shell (Settings goes away);
            // closing the frame comes back to it
            let opener = self.hw.windows.iter().find(|w| w.active && !w.ghost).map(|w| w.id);
            bridge::send_command(&BridgeCommand::WmHome);
            let open = self.open_android_app(component);
            self.android_return_to = opener;
            return open;
        }
        // "settings:<page>" (a page name as in PAGES, `_` for `-`: the bridge allows no `-`):
        // Settings opened at that page, as a deep link would
        if let Some(page) = action.strip_prefix("settings:") {
            return match page_from_name(&page.replace('_', "-")) {
                Some(p) => self.open_builtin_view(BuiltinView::Settings(p)),
                None => Task::none(),
            };
        }
        match action {
            // (Settings restored a backup: start again to read the restored settings, without
            // writing the old ones over them)
            "restart" => std::process::exit(0),
            "lock" => self.update(Message::LockScreenNow),
            "widget_gallery" => {
                bridge::send_command(&BridgeCommand::WmHome);
                self.update(Message::OpenWidgetGallery)
            }
            _ => Task::none(),
        }
    }
}
