//! Notification settings and the optional notification history (Android 11+ Notification
//! history / iOS Notification Center "earlier"). History is off by default; when on, every
//! notification that arrives is kept in `~/.local/state/enzui-mobile/notification_history.json`
//! (newest first), trimmed to the chosen count and age. The shell writes it, the Settings app
//! reads it (cached by mtime).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use iced::widget::{Space, column, container, row, text};
use serde::{Deserialize, Serialize};

/// Choices for "Keep up to" (entries)
pub const HISTORY_LIMITS: &[u32] = &[50, 100, 250, 500];
/// Choices for "Keep for" (days)
pub const HISTORY_DAYS: &[u32] = &[1, 7, 30];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Display name ("Messages", "Firefox")
    pub app: String,
    /// As the app / Android reported it (package, D-Bus app name)
    pub raw_app: String,
    pub icon: String,
    pub title: String,
    pub body: String,
    /// Unix seconds
    pub when: u64,
    #[serde(default)]
    pub android: bool,
}

#[derive(Debug, Clone)]
pub enum NotifSettingMsg {
    Banners(bool),
    Badges(bool),
    Group(bool),
    LockShow(bool),
    History(bool),
    HistoryLimit(u32),
    HistoryDays(u32),
    ClearHistory,
    /// Allow / block one app (mute key, see `PhoneShell::notif_mute_key`)
    ToggleApp(String),
    /// Silent notifications on the lock screen too
    LockSilent(bool),
    /// One app (key): on the lock screen, with banners
    AppLock(String, bool),
    AppBanners(String, bool),
    /// One category ("<app key>#<channel>"): on
    Channel(String, bool),
    /// One app: muted no longer
    Unmute(String),
    /// Settings → Notifications → one app
    OpenApp(String),
}

fn store_path() -> PathBuf {
    crate::paths::state_dir().join("notification_history.json")
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn load() -> Vec<HistoryEntry> {
    std::fs::read_to_string(store_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn prune(v: &mut Vec<HistoryEntry>, limit: u32, days: u32) {
    let cutoff = now_secs().saturating_sub(days as u64 * 86_400);
    v.retain(|e| e.when >= cutoff);
    v.truncate(limit as usize);
}

fn save(v: &[HistoryEntry]) {
    let path = store_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(v) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// Add one notification (newest first) and trim to the limits
pub fn record(e: HistoryEntry, limit: u32, days: u32) {
    let mut v = load();
    // The same notification re-posted (an update) replaces its older copy
    v.retain(|o| !(o.raw_app == e.raw_app && o.title == e.title && o.body == e.body));
    v.insert(0, e);
    prune(&mut v, limit, days);
    save(&v);
}

/// Re-apply the limits after they changed
pub fn trim(limit: u32, days: u32) {
    let mut v = load();
    let n = v.len();
    prune(&mut v, limit, days);
    if v.len() != n {
        save(&v);
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(store_path());
}

/// Settings-side cache: (file mtime, entries)
#[derive(Default)]
pub struct HistoryCache(std::cell::RefCell<(Option<SystemTime>, Vec<HistoryEntry>)>);

impl HistoryCache {
    pub fn entries(&self) -> Vec<HistoryEntry> {
        let mtime = std::fs::metadata(store_path()).and_then(|m| m.modified()).ok();
        let mut c = self.0.borrow_mut();
        if c.0 != mtime || mtime.is_none() {
            c.1 = if mtime.is_some() { load() } else { Vec::new() };
            c.0 = mtime;
        }
        c.1.clone()
    }
}

impl PhoneShell {
    /// Key an app's notifications are blocked under in `muted_notif_apps`: the desktop id of
    /// a known Linux app, else `android:<package>` / `linux:<name>`
    pub(crate) fn notif_mute_key(&self, raw_app: &str, android: bool) -> String {
        if android {
            return format!("android:{raw_app}");
        }
        match self.app_for_notification(raw_app) {
            Some(app) => app.id.clone(),
            None => format!("linux:{raw_app}"),
        }
    }

    pub(crate) fn notif_muted(&self, raw_app: &str, android: bool) -> bool {
        let key = self.notif_mute_key(raw_app, android);
        self.config.muted_notif_apps.iter().any(|a| *a == key)
    }

    /// Keep a copy in the history (when it's on)
    pub(crate) fn record_notif_history(&self, app: String, raw_app: &str, icon: &str, title: &str, body: &str, when: u64, android: bool) {
        if !self.config.notif_history {
            return;
        }
        record(
            HistoryEntry {
                app,
                raw_app: raw_app.to_owned(),
                icon: icon.to_owned(),
                title: title.to_owned(),
                body: body.to_owned(),
                when: if when > 0 { when } else { now_secs() },
                android,
            },
            self.config.notif_history_limit,
            self.config.notif_history_days,
        );
    }

    pub(crate) fn update_notif_setting(&mut self, m: NotifSettingMsg) -> Task<Message> {
        match m {
            NotifSettingMsg::Banners(on) => {
                self.config.notif_banners = on;
                if !on {
                    self.heads_up = None;
                }
            }
            NotifSettingMsg::Badges(on) => self.config.notif_badges = on,
            NotifSettingMsg::Group(on) => self.config.notif_group = on,
            NotifSettingMsg::LockShow(on) => self.config.lock_show_notifs = on,
            NotifSettingMsg::History(on) => {
                self.config.notif_history = on;
                if !on {
                    clear();
                }
            }
            NotifSettingMsg::HistoryLimit(n) => {
                self.config.notif_history_limit = n;
                trim(n, self.config.notif_history_days);
            }
            NotifSettingMsg::HistoryDays(d) => {
                self.config.notif_history_days = d;
                trim(self.config.notif_history_limit, d);
            }
            NotifSettingMsg::ClearHistory => {
                clear();
                return Task::none();
            }
            NotifSettingMsg::ToggleApp(key) => {
                let allowed = self.config.muted_notif_apps.iter().any(|a| *a == key);
                let package = self.config.notif_seen_apps.iter().find(|a| a.key == key).map(|a| a.package.clone()).unwrap_or_default();
                self.set_notif_app_allowed(&key, &package, allowed);
                return Task::none();
            }
            NotifSettingMsg::LockSilent(on) => self.config.lock_show_silent = on,
            NotifSettingMsg::AppLock(key, on) => {
                self.config.notif_lock_hidden_apps.retain(|k| *k != key);
                if !on {
                    self.config.notif_lock_hidden_apps.push(key);
                }
            }
            NotifSettingMsg::AppBanners(key, on) => {
                self.config.notif_no_banner_apps.retain(|k| *k != key);
                if !on {
                    self.config.notif_no_banner_apps.push(key);
                }
            }
            NotifSettingMsg::Channel(key, on) => {
                self.config.notif_off_channels.retain(|k| *k != key);
                if !on {
                    self.config.notif_off_channels.push(key);
                }
            }
            NotifSettingMsg::Unmute(key) => self.config.notif_muted_until.retain(|(k, _)| *k != key),
            NotifSettingMsg::OpenApp(key) => {
                // the shell: Settings (its own app) opens at that app's page
                if !crate::settings_app::settings_mode() {
                    return self.launch_builtin_app(crate::settings_app::AppKind::Settings, Some(format!("notif-app:{key}")));
                }
                self.notif_app_page = Some(key);
                return self.open_builtin_view(BuiltinView::Settings(SettingsPage::NotificationApp));
            }
        }
        desktop_apps::save_config(&self.config);
        Task::none()
    }

    /// Settings → Notifications
    pub(crate) fn view_notif_settings(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        let set = |m: NotifSettingMsg| Message::NotifSetting(m);
        let c = &self.config;

        let general = enz_preferences_group(
            column![
                enz_preferences_row("Banners")
                    .subtitle("Show new notifications briefly at the top of the screen")
                    .icon("bell-ring")
                    .tokens(toks)
                    .switch(c.notif_banners, move |on| set(NotifSettingMsg::Banners(on)))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("App icon badges")
                    .subtitle("Count an app's new notifications on its icon")
                    .icon("circle-dot")
                    .tokens(toks)
                    .switch(c.notif_badges, move |on| set(NotifSettingMsg::Badges(on)))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Stack by app")
                    .subtitle("Group notifications from the same app; tap a stack to open it")
                    .icon("layers")
                    .tokens(toks)
                    .switch(c.notif_group, move |on| set(NotifSettingMsg::Group(on)))
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        let lock = enz_preferences_group(
            column![
                enz_preferences_row("Show on lock screen")
                    .icon("lock")
                    .tokens(toks)
                    .switch(c.lock_show_notifs, move |on| set(NotifSettingMsg::LockShow(on)))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Silent notifications")
                    .subtitle("Also show the quiet ones (Android's silent and minimised notifications)")
                    .icon("bell-off")
                    .tokens(toks)
                    .switch(c.lock_show_silent, move |on| set(NotifSettingMsg::LockSilent(on)))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Hide content")
                    .subtitle("Show only the app name while the phone is locked")
                    .icon("eye-off")
                    .tokens(toks)
                    .switch(c.hide_lockscreen_notifs, |_| Message::ToggleHideLockscreenNotifs)
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        let mut hist_rows = column![
            enz_preferences_row("Notification history")
                .subtitle(if c.notif_history {
                    "Keeps notifications after you dismiss them. Turning it off deletes the history."
                } else {
                    "Keep recent notifications, including dismissed ones"
                })
                .icon("history")
                .tokens(toks)
                .switch(c.notif_history, move |on| set(NotifSettingMsg::History(on)))
                .into_element(),
        ]
        .spacing(2);
        if c.notif_history {
            let n = self.notif_history_cache.entries().len();
            hist_rows = hist_rows.push(self.st_divider()).push(
                enz_preferences_row("View history")
                    .subtitle(match n {
                        0 => "Empty".to_owned(),
                        1 => "1 notification".to_owned(),
                        n => format!("{n} notifications"),
                    })
                    .icon("list")
                    .tokens(toks)
                    .action("", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::NotificationHistory)))
                    .into_element(),
            );
        }
        // Android stores cell broadcasts separately, even with shell history off.
        // The module can disable its launcher alias while keeping the list exported.
        hist_rows = hist_rows.push(self.st_divider()).push(
            enz_preferences_row("Emergency alert history")
                .subtitle("View wireless emergency alerts saved by Android")
                .icon("triangle-alert")
                .tokens(toks)
                .action(
                    "",
                    Message::Android(android_view::AndroidMsg::OpenApp(
                        "com.android.cellbroadcastreceiver.module/com.android.cellbroadcastreceiver.CellBroadcastListActivity".to_owned(),
                    )),
                )
                .into_element(),
        );
        let history = enz_preferences_group(hist_rows).bordered(true).into_element();

        let mut col = column![
            self.st_section("General"),
            general,
            self.st_section("Lock screen"),
            lock,
            self.st_section("History"),
            history,
        ]
        .spacing(8)
        .width(Length::Fill);

        if c.notif_history {
            let l_idx = HISTORY_LIMITS.iter().position(|&n| n == c.notif_history_limit).unwrap_or(2);
            let d_idx = HISTORY_DAYS.iter().position(|&d| d == c.notif_history_days).unwrap_or(1);
            let limits = self.st_steps(
                "Keep up to",
                HISTORY_LIMITS.iter().map(|n| format!("{n}")).collect(),
                l_idx,
                move |i| set(NotifSettingMsg::HistoryLimit(HISTORY_LIMITS[i])),
            );
            let days = self.st_steps(
                "Keep for",
                HISTORY_DAYS.iter().map(|&d| if d == 1 { "1 day".to_owned() } else { format!("{d} days") }).collect(),
                d_idx,
                move |i| set(NotifSettingMsg::HistoryDays(HISTORY_DAYS[i])),
            );
            col = col.push(self.st_card(column![limits, self.st_divider(), days].spacing(2)));
        }

        // Apps that have sent notifications (shown now, in the history, or already blocked)
        let mut apps: Vec<(String, String, &'static str)> = Vec::new(); // (mute key, name, icon)
        // (an Android app filed under both its label and its package is listed once)
        let mut add = |key: String, name: String, icon: &'static str| {
            let same_android = |k: &String, n: &String| k.starts_with("android:") && key.starts_with("android:") && *n == name;
            if !apps.iter().any(|(k, n, _)| *k == key || same_android(k, n)) {
                apps.push((key, name, icon));
            }
        };
        // the apps seen (by package) first: the other sources name Android apps by label
        for a in &c.notif_seen_apps {
            // (the enzimOS Android app's entry from before apps were kept by package: its current
            // entry stands for it)
            if a.package.is_empty() && a.key == "android:compositorapp" {
                continue;
            }
            let (nice, icon) = notifications::humanize_app(if a.package.is_empty() { &a.name } else { &a.package });
            // (the enzimOS Android app: its own name, not its package's)
            let name = if notifications::is_own_android_package(&a.package) { nice } else { a.name.clone() };
            add(a.key.clone(), name, icon);
        }
        for n in self.linux_notifications.iter() {
            let (mut name, icon) = notifications::humanize_app_with_icon(&n.app_name, &n.app_icon);
            if let Some(a) = self.app_for_notification(&n.app_name) {
                name = a.name.clone();
            }
            add(self.notif_mute_key(&n.app_name, false), name, icon);
        }
        for n in &self.hw.notifications {
            let (nice, icon) = notifications::humanize_app(&n.app);
            let name = if n.app_label.is_empty() || notifications::is_own_android_package(&n.package()) { nice } else { n.app_label.clone() };
            add(self.notif_app_key_android(n), name, icon);
        }
        for e in self.notif_history_cache.entries() {
            let (_, icon) = notifications::humanize_app(&e.raw_app);
            // (an Android entry's raw name is the app's label, as the seen apps name it)
            add(self.notif_mute_key(&e.raw_app, e.android), if e.android { e.raw_app.clone() } else { e.app.clone() }, icon);
        }
        for key in &c.muted_notif_apps {
            let name = if let Some(pkg) = key.strip_prefix("android:") {
                notifications::humanize_app(pkg).0
            } else if let Some(n) = key.strip_prefix("linux:") {
                n.to_owned()
            } else {
                self.all_apps.iter().find(|a| a.id == *key).map(|a| a.name.clone()).unwrap_or_else(|| key.clone())
            };
            add(key.clone(), name, "bell-off");
        }
        apps.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        if !apps.is_empty() {
            let mut list = column![].spacing(2);
            for (i, (key, name, icon)) in apps.into_iter().enumerate() {
                if i > 0 {
                    list = list.push(self.st_divider());
                }
                list = list.push(
                    enz_preferences_row(name)
                        .subtitle(self.notif_app_summary(&key))
                        .icon(icon)
                        .tokens(toks)
                        .action("", set(NotifSettingMsg::OpenApp(key.clone())))
                        .into_element(),
                );
            }
            col = col
                .push(self.st_section("Apps"))
                .push(enz_preferences_group(list).bordered(true).into_element());
        }
        col.into()
    }

    /// Settings → Notifications → History: newest first, by day
    pub(crate) fn view_notif_history(&self) -> Element<'_, Message> {
        let p = self.palette();
        let entries = self.notif_history_cache.entries();
        if entries.is_empty() {
            return container(
                column![
                    enz_icon("history").size(28.0).tint(p.text_subtle).into_element(),
                    enz_text("No notifications yet").size(TextSize::Body).into_element(),
                    enz_text(if self.config.notif_history {
                        "Notifications you get will be listed here"
                    } else {
                        "Turn on Notification history to keep them"
                    })
                    .size(TextSize::Caption)
                    .tone(TextTone::Muted)
                    .into_element(),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .padding(40)
            .width(Length::Fill)
            .center_x(Length::Fill)
            .into();
        }
        let off = self.utc_offset_sec();
        let today = home::local_now(off).days;
        let h24 = self.hw.time_24h;
        let mut col = column![
            self.st_card(self.st_action_row(
                "trash-2",
                "Clear history",
                Some(format!(
                    "Keeps the last {} · up to {}",
                    match self.config.notif_history_days {
                        1 => "day".to_owned(),
                        d => format!("{d} days"),
                    },
                    self.config.notif_history_limit
                )),
                StTone::Destructive,
                Message::NotifSetting(NotifSettingMsg::ClearHistory),
            )),
        ]
        .spacing(8)
        .width(Length::Fill);

        let mut day_rows: Option<(i64, iced::widget::Column<'_, Message>)> = None;
        fn flush<'a>(
            col: iced::widget::Column<'a, Message>,
            header: Element<'a, Message>,
            rows: iced::widget::Column<'a, Message>,
        ) -> iced::widget::Column<'a, Message> {
            col.push(header).push(enz_preferences_group(rows).bordered(true).into_element())
        }
        let day_label = |day: i64| -> String {
            match today - day {
                0 => "Today".to_owned(),
                1 => "Yesterday".to_owned(),
                _ => {
                    let (_, m, d) = home::civil_from_days(day);
                    format!("{} {}, {d}", home::WEEKDAYS_LONG[home::weekday_index(day)], home::MONTHS_LONG[m as usize - 1])
                }
            }
        };
        for e in entries {
            let local = e.when as i64 + off;
            let day = local.div_euclid(86_400);
            let sod = local.rem_euclid(86_400);
            let time = home::fmt_time((sod / 3600) as u32, ((sod / 60) % 60) as u32, h24);
            if let Some((d, rows)) = day_rows.take() {
                if d == day {
                    day_rows = Some((d, rows.push(self.st_divider())));
                } else {
                    col = flush(col, self.st_section(day_label(d)), rows);
                }
            }
            let (_, glyph) = notifications::humanize_app(&e.raw_app);
            let icon: Element<'_, Message> = match self.app_for_notification(&e.raw_app).filter(|_| !e.android) {
                Some(app) => self.render_app_badge(app, 30.0, false),
                None => container(enz_icon(glyph).size(14.0).tint(p.text_muted).into_element())
                    .width(Length::Fixed(30.0))
                    .height(Length::Fixed(30.0))
                    .center_x(Length::Fixed(30.0))
                    .center_y(Length::Fixed(30.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(p.surface_alt)),
                        border: Border { radius: 15.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into(),
            };
            let mut texts = column![
                row![
                    text(e.app.clone()).size(12.0).color(p.text_muted),
                    Space::new().width(Length::Fill),
                    text(time).size(11.5).color(p.text_subtle),
                ],
                text(e.title.clone()).size(14.0).color(p.text),
            ]
            .spacing(1)
            .width(Length::Fill);
            if !e.body.trim().is_empty() {
                let body: String = if e.body.chars().count() > 140 {
                    format!("{}…", e.body.chars().take(140).collect::<String>().trim_end())
                } else {
                    e.body.clone()
                };
                texts = texts.push(text(body).size(12.5).color(p.text_muted));
            }
            let item = row![icon, texts].spacing(12).align_y(Alignment::Center).padding([8, 12]);
            day_rows = Some(match day_rows.take() {
                Some((d, rows)) => (d, rows.push(item)),
                None => (day, column![item].spacing(2)),
            });
        }
        if let Some((d, rows)) = day_rows {
            col = flush(col, self.st_section(day_label(d)), rows);
        }
        col.into()
    }
}

impl PhoneShell {
    /// "On", "Off", "Muted until 14:00", "2 categories off": an app's line in the list
    pub(crate) fn notif_app_summary(&self, key: &str) -> String {
        let c = &self.config;
        if c.muted_notif_apps.iter().any(|a| a == key) {
            return "Off".to_owned();
        }
        let mut parts: Vec<String> = Vec::new();
        if let Some(u) = self.notif_muted_until(key) {
            let local = (u as i64 + self.utc_offset_sec()).max(0) as u64;
            parts.push(format!("Muted until {}", home::fmt_time(((local / 3600) % 24) as u32, ((local / 60) % 60) as u32, self.hw.time_24h)));
        }
        let off = c.notif_off_channels.iter().filter(|k| k.strip_prefix(key).is_some_and(|r| r.starts_with('#'))).count();
        match off {
            0 => {}
            1 => parts.push("1 category off".to_owned()),
            n => parts.push(format!("{n} categories off")),
        }
        if c.notif_lock_hidden_apps.iter().any(|a| a == key) {
            parts.push("Not on lock screen".to_owned());
        }
        if parts.is_empty() { "On".to_owned() } else { parts.join(" · ") }
    }

    /// Settings → Notifications → one app: allowed, lock screen, banners, mute, its categories
    pub(crate) fn view_notif_app_settings(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        let set = |m: NotifSettingMsg| Message::NotifSetting(m);
        let c = &self.config;
        let Some(key) = self.notif_app_page.clone() else {
            return self.view_notif_settings();
        };
        let seen = c.notif_seen_apps.iter().find(|a| a.key == key);
        let name = seen.map(|a| a.name.clone()).unwrap_or_else(|| key.split_once(':').map(|(_, n)| n.to_owned()).unwrap_or_else(|| key.clone()));
        let allowed = !c.muted_notif_apps.iter().any(|a| *a == key);
        let k = key.clone();
        let mut top = column![
            enz_preferences_row("Allow notifications")
                .subtitle(match seen.map(|a| a.package.as_str()) {
                    // (Android's own packages can't be turned off in Android: hidden here only)
                    Some("android" | "com.android.systemui" | "com.android.phone") => "Off: none are shown (Android itself keeps its own system notices on)",
                    Some(p) if !p.is_empty() => "Off: none are shown, and Android doesn't let the app post them (no sound or vibration)",
                    _ => "Off: none are shown",
                })
                .icon("bell")
                .tokens(toks)
                .switch(allowed, move |_| set(NotifSettingMsg::ToggleApp(k.clone())))
                .into_element(),
        ]
        .spacing(2);
        let mut col = column![self.st_section(name.clone())].spacing(8).width(Length::Fill);
        if allowed {
            let (k1, k2) = (key.clone(), key.clone());
            top = top
                .push(self.st_divider())
                .push(
                    enz_preferences_row("Show on lock screen")
                        .icon("lock")
                        .tokens(toks)
                        .switch(!c.notif_lock_hidden_apps.iter().any(|a| *a == key), move |on| set(NotifSettingMsg::AppLock(k1.clone(), on)))
                        .into_element(),
                )
                .push(self.st_divider())
                .push(
                    enz_preferences_row("Banners")
                        .subtitle("Pop up at the top of the screen as they arrive")
                        .icon("bell-ring")
                        .tokens(toks)
                        .switch(!c.notif_no_banner_apps.iter().any(|a| *a == key), move |on| set(NotifSettingMsg::AppBanners(k2.clone(), on)))
                        .into_element(),
                );
            if let Some(u) = self.notif_muted_until(&key) {
                let local = (u as i64 + self.utc_offset_sec()).max(0) as u64;
                let t = home::fmt_time(((local / 3600) % 24) as u32, ((local / 60) % 60) as u32, self.hw.time_24h);
                top = top.push(self.st_divider()).push(
                    enz_preferences_row(format!("Muted until {t}"))
                        .subtitle("No banners, not on the lock screen; still in the notification center")
                        .icon("clock")
                        .tokens(toks)
                        .action("Unmute", set(NotifSettingMsg::Unmute(key.clone())))
                        .into_element(),
                );
            }
        }
        col = col.push(enz_preferences_group(top).bordered(true).into_element());
        if allowed && let Some(app) = seen.filter(|a| !a.channels.is_empty()) {
            let mut list = column![].spacing(2);
            for (i, (id, label)) in app.channels.iter().enumerate() {
                if i > 0 {
                    list = list.push(self.st_divider());
                }
                let ck = format!("{key}#{id}");
                let on = !c.notif_off_channels.iter().any(|x| *x == ck);
                list = list.push(
                    enz_preferences_row(label.clone())
                        .tokens(toks)
                        .switch(on, move |on| set(NotifSettingMsg::Channel(ck.clone(), on)))
                        .into_element(),
                );
            }
            col = col
                .push(self.st_section("Categories"))
                .push(enz_preferences_group(list).bordered(true).into_element())
                .push(self.st_note("The kinds of notification the app has sent so far (Android's notification channels)."));
        }
        col.into()
    }
}
