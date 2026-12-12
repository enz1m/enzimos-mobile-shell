//! Notification preferences per app and per category, and the options sheet a notification
//! opens on a long press (Android's long-press controls and iOS's Options menu in one).
//!
//! What decides where a notification shows (Android's rules, with iOS's temporary mute):
//! - **Off** (Settings → Notifications → the app, or "Turn off" in the sheet): shown nowhere. For an
//!   Android app this also takes its notification permission in Android itself (Android's own
//!   switch does the same), so it doesn't ring or buzz either; Android's own system packages can't
//!   be turned off there and are only hidden.
//! - **A category off** (an Android channel): that channel's notifications are shown nowhere.
//! - **Lock screen**: only important ones by default: Android's silent (low) and minimised ones,
//!   and low-urgency Linux ones, stay off it unless "Silent notifications" is on (as on Android);
//!   an app can be kept off it altogether.
//! - **Muted for a while** (iOS "Mute for 1 hour / for today"): no banners and not on the lock
//!   screen; still listed in the notification center.
//! - **Banners**: per app.

use super::*;
use crate::desktop_apps::SeenNotifApp;
use iced::widget::{Space, button, column, container, mouse_area, row, text};

/// The notification the options sheet is open for
#[derive(Debug, Clone)]
pub struct NotifMenu {
    /// The app's key (`notif_app_key`)
    pub app_key: String,
    pub app_name: String,
    pub icon: &'static str,
    /// An Android notification's channel: (id, name)
    pub channel: Option<(String, String)>,
    /// Android: the package
    pub package: String,
    /// Opened over the notification center (its window), else over the lock / home screen
    pub in_shade: bool,
    /// A finger went down beside the sheet: its release closes it (the long press's own
    /// release must not)
    pub backdrop_down: bool,
}

#[derive(Debug, Clone)]
pub enum NotifMenuMsg {
    /// A press beside the sheet, and its release
    BackdropDown,
    Close,
    /// Mute the app: for this many seconds; 0 = until the end of today
    Mute(u64),
    Unmute,
    /// Keep the app off the lock screen / back on it
    LockScreen(bool),
    ChannelOff,
    AppOff,
    Settings,
}

/// The app keys an Android app may be filed under: its package, and its label (configs
/// written before the listener sent packages keep blocks by label)
fn android_keys(n: &shell_bridge::NotificationItem) -> (String, String) {
    let pkg = n.package();
    let by_pkg = if pkg.is_empty() { format!("android:{}", n.app) } else { format!("android:{pkg}") };
    (by_pkg, format!("android:{}", n.app))
}

/// Unix seconds now
fn now() -> u64 {
    notif_history::now_secs()
}

/// The end of today (local time, `utc_offset` seconds east), in unix seconds
fn end_of_today(utc_offset: i64) -> u64 {
    let local = now() as i64 + utc_offset;
    ((local.div_euclid(86_400) + 1) * 86_400 - utc_offset).max(0) as u64
}

fn toggle(list: &mut Vec<String>, key: &str, on: bool) {
    list.retain(|k| k != key);
    if on {
        list.push(key.to_owned());
    }
}

impl PhoneShell {
    /// An Android notification's app key (blocks, mutes, settings)
    pub(crate) fn notif_app_key_android(&self, n: &shell_bridge::NotificationItem) -> String {
        android_keys(n).0
    }

    /// The app (or this category of it) is turned off
    pub(crate) fn android_notif_blocked(&self, n: &shell_bridge::NotificationItem) -> bool {
        let (key, legacy) = android_keys(n);
        let c = &self.config;
        c.muted_notif_apps.iter().any(|a| *a == key || *a == legacy)
            || (!n.channel.is_empty() && c.notif_off_channels.iter().any(|k| *k == format!("{key}#{}", n.channel)))
    }

    /// Muted for a while (iOS): until when, if now
    pub(crate) fn notif_muted_until(&self, key: &str) -> Option<u64> {
        let t = now();
        self.config.notif_muted_until.iter().find(|(k, until)| k == key && *until > t).map(|(_, u)| *u)
    }

    fn notif_lock_ok(&self, key: &str, silent: bool) -> bool {
        !self.config.notif_lock_hidden_apps.iter().any(|k| k == key)
            && self.notif_muted_until(key).is_none()
            && (!silent || self.config.lock_show_silent)
    }

    /// An Android notification goes on the lock screen (Android: silent and minimised ones don't)
    pub(crate) fn notif_on_lock_android(&self, n: &shell_bridge::NotificationItem) -> bool {
        self.notif_lock_ok(&self.notif_app_key_android(n), matches!(n.importance, 1 | 2))
    }

    /// A Linux notification goes on the lock screen (low-urgency ones are the silent ones)
    pub(crate) fn notif_on_lock_linux(&self, n: &notifications::LinuxNotification) -> bool {
        self.notif_lock_ok(&self.notif_mute_key(&n.app_name, false), n.is_quiet())
    }

    /// The app's notifications may show a banner (not muted, banners on for it)
    pub(crate) fn notif_banner_ok(&self, key: &str) -> bool {
        !self.config.notif_no_banner_apps.iter().any(|k| k == key) && self.notif_muted_until(key).is_none()
    }

    /// Note an app (and the category) that sent a notification, for Settings → Notifications;
    /// true when that is news (the config is then saved by the caller)
    pub(crate) fn remember_notif_app(&mut self, key: &str, name: &str, package: &str, channel: Option<(&str, &str)>) -> bool {
        let seen = &mut self.config.notif_seen_apps;
        let mut changed = false;
        let i = match seen.iter().position(|a| a.key == key) {
            Some(i) => i,
            None => {
                seen.push(SeenNotifApp { key: key.to_owned(), name: name.to_owned(), package: package.to_owned(), channels: Vec::new() });
                changed = true;
                seen.len() - 1
            }
        };
        let app = &mut seen[i];
        if app.name != name && !name.is_empty() {
            app.name = name.to_owned();
            changed = true;
        }
        if let Some((id, label)) = channel.filter(|(id, _)| !id.is_empty()) {
            let label = if label.is_empty() { id } else { label };
            match app.channels.iter_mut().find(|(c, _)| c == id) {
                Some(c) if c.1 != label => {
                    c.1 = label.to_owned();
                    changed = true;
                }
                Some(_) => {}
                None => {
                    app.channels.push((id.to_owned(), label.to_owned()));
                    changed = true;
                }
            }
        }
        changed
    }

    /// The Android notifications now showing: their apps and categories remembered
    pub(crate) fn remember_android_notif_apps(&mut self) {
        // (what Settings saved meanwhile first: this save would undo it)
        self.reload_config_if_changed();
        let list: Vec<(String, String, String, String, String)> = self
            .hw
            .notifications
            .iter()
            .map(|n| {
                let name = if n.app_label.is_empty() || notifications::is_own_android_package(&n.package()) { notifications::humanize_app(&n.app).0 } else { n.app_label.clone() };
                (self.notif_app_key_android(n), name, n.package(), n.channel.clone(), n.channel_name.clone())
            })
            .collect();
        let mut changed = false;
        // the enzimOS Android app was remembered under its package's name ("Compositorapp")
        for a in self.config.notif_seen_apps.iter_mut().filter(|a| notifications::is_own_android_package(&a.package) && a.name != "enzimOS") {
            a.name = "enzimOS".to_owned();
            changed = true;
        }
        for (key, name, pkg, ch, ch_name) in list {
            changed |= self.remember_notif_app(&key, &name, &pkg, Some((&ch, &ch_name)));
        }
        if changed {
            desktop_apps::save_config(&self.config);
        }
    }

    /// The options sheet for notification (or stack) `shell_key`
    pub(crate) fn open_notif_menu(&mut self, shell_key: &str) -> Task<Message> {
        // a stack: its newest notification
        let key = match shell_key.strip_prefix("grp:").and_then(|g| g.split_once('\u{1e}')) {
            Some((_, keys)) => keys.split('\u{1f}').next().unwrap_or("").to_owned(),
            None => shell_key.to_owned(),
        };
        let in_shade = !self.locked && self.shade_visible;
        let menu = if let Some(n) = key
            .strip_prefix("l:")
            .and_then(|id| id.parse::<u32>().ok())
            .and_then(|id| self.linux_notifications.iter().find(|n| n.id == id))
        {
            let (mut name, icon) = notifications::humanize_app_with_icon(&n.app_name, &n.app_icon);
            if let Some(a) = self.app_for_notification(&n.app_name) {
                name = a.name.clone();
            }
            NotifMenu { app_key: self.notif_mute_key(&n.app_name, false), app_name: name, icon, channel: None, package: String::new(), in_shade, backdrop_down: false }
        } else if let Some(n) = self.hw.notifications.iter().find(|n| n.shell_key() == key) {
            let (nice, icon) = notifications::humanize_app(&n.app);
            let name = if n.app_label.is_empty() { nice } else { n.app_label.clone() };
            // (a category named as the app is the app's only one: no separate "Turn off" for it)
            let channel = (!n.channel.is_empty())
                .then(|| (n.channel.clone(), if n.channel_name.is_empty() { n.channel.clone() } else { n.channel_name.clone() }))
                .filter(|(_, label)| *label != name);
            NotifMenu { app_key: self.notif_app_key_android(n), app_name: name, icon, channel, package: n.package(), in_shade, backdrop_down: false }
        } else {
            return Task::none();
        };
        // the finger is still down: its release isn't a tap on what lies under the sheet
        self.notif_swipe = None;
        self.notif_toggled_at = Some(Instant::now());
        bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
        self.notif_menu = Some(menu);
        Task::none()
    }

    pub(crate) fn update_notif_menu(&mut self, m: NotifMenuMsg) -> Task<Message> {
        match (&m, self.notif_menu.as_mut()) {
            (NotifMenuMsg::BackdropDown, Some(menu)) => {
                menu.backdrop_down = true;
                return Task::none();
            }
            (NotifMenuMsg::Close, Some(menu)) if !menu.backdrop_down => return Task::none(),
            _ => {}
        }
        let Some(menu) = self.notif_menu.take() else { return Task::none() };
        // (the lock screen sees the same release: it isn't its tap)
        self.notif_toggled_at = Some(Instant::now());
        self.reload_config_if_changed();
        let key = menu.app_key.clone();
        let offset = self.utc_offset_sec();
        let c = &mut self.config;
        match m {
            NotifMenuMsg::Close | NotifMenuMsg::BackdropDown => return Task::none(),
            NotifMenuMsg::Mute(secs) => {
                let until = if secs == 0 { end_of_today(offset) } else { now() + secs };
                c.notif_muted_until.retain(|(k, u)| *k != key && *u > now());
                c.notif_muted_until.push((key, until));
                if self.heads_up.is_some() {
                    self.heads_up = None;
                }
            }
            NotifMenuMsg::Unmute => c.notif_muted_until.retain(|(k, _)| *k != key),
            NotifMenuMsg::LockScreen(show) => toggle(&mut c.notif_lock_hidden_apps, &key, !show),
            NotifMenuMsg::ChannelOff => {
                if let Some((id, _)) = &menu.channel {
                    toggle(&mut c.notif_off_channels, &format!("{key}#{id}"), true);
                }
                self.drop_blocked_android_notifs();
            }
            NotifMenuMsg::AppOff => {
                self.set_notif_app_allowed(&key, &menu.package, false);
                return Task::none();
            }
            NotifMenuMsg::Settings => {
                let open = Message::NotifSetting(notif_history::NotifSettingMsg::OpenApp(key));
                // from the lock screen: once unlocked (the keypad first, as a tapped notification)
                if self.locked {
                    self.lock_pending_open = Some(open);
                    return self.update(Message::ShowLockPad);
                }
                return self.update(open);
            }
        }
        desktop_apps::save_config(&self.config);
        Task::none()
    }

    /// Allow / turn off all of an app's notifications (Android apps: in Android too)
    pub(crate) fn set_notif_app_allowed(&mut self, key: &str, package: &str, allowed: bool) {
        toggle(&mut self.config.muted_notif_apps, key, !allowed);
        if !package.is_empty() {
            bridge::send_command(&BridgeCommand::AndroidSystemAction {
                action: if allowed { "notif_allow" } else { "notif_block" }.to_owned(),
                value: package.to_owned(),
            });
        }
        self.drop_blocked_android_notifs();
        if !allowed {
            let blocked: Vec<_> = self.linux_notifications.iter()
                .filter(|n| self.notif_mute_key(&n.app_name, false) == key).map(|n| n.id).collect();
            self.linux_notifications.retain(|n| !blocked.contains(&n.id));
        }
        desktop_apps::save_config(&self.config);
    }

    /// Android notifications of apps / categories just turned off leave the lists at once
    pub(crate) fn drop_blocked_android_notifs(&mut self) {
        let list = std::mem::take(&mut self.hw.notifications);
        self.hw.notifications = list.into_iter().filter(|n| !self.android_notif_blocked(n)).collect();
    }

    /// The options sheet over window `in_shade` (the notification center) or the lock / home screen
    pub(crate) fn view_notif_menu_over<'a>(&'a self, under: Element<'a, Message>, shade_window: bool) -> Element<'a, Message> {
        match &self.notif_menu {
            Some(m) if m.in_shade == shade_window => iced::widget::stack![under, self.view_notif_menu(m)].into(),
            _ => under,
        }
    }

    fn view_notif_menu<'a>(&'a self, m: &'a NotifMenu) -> Element<'a, Message> {
        let p = self.palette();
        let msg = |x: NotifMenuMsg| Message::NotifMenu(x);
        let row_btn = |icon: &'static str, label: String, x: NotifMenuMsg, danger: bool| -> Element<'a, Message> {
            let ink = if danger { p.danger } else { p.text };
            let pressed = p.overlay_pressed();
            button(
                row![enz_icon(icon).size(18.0).tint(ink).into_element(), text(label).size(15.0).color(ink)]
                    .spacing(14)
                    .align_y(Alignment::Center),
            )
            .on_press(msg(x))
            .padding([13, 18])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                border: Border { radius: 14.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let mut sub = String::new();
        if let Some((_, name)) = &m.channel {
            sub = name.clone();
        }
        let muted = self.notif_muted_until(&m.app_key);
        if let Some(u) = muted {
            let local = (u as i64 + self.utc_offset_sec()).max(0) as u64;
            let t = home::fmt_time(((local / 3600) % 24) as u32, ((local / 60) % 60) as u32, self.hw.time_24h);
            sub = if sub.is_empty() { format!("Muted until {t}") } else { format!("{sub} · muted until {t}") };
        }
        let mut header = column![text(m.app_name.clone()).size(16.0).color(p.text)];
        if !sub.is_empty() {
            header = header.push(text(sub).size(12.5).color(p.text_muted));
        }
        let mut rows = column![
            container(row![enz_icon(m.icon).size(22.0).tint(p.accent).into_element(), header.spacing(2)].spacing(12).align_y(Alignment::Center))
                .padding([12, 18]),
        ]
        .spacing(2);
        if muted.is_some() {
            rows = rows.push(row_btn("bell", "Unmute".to_owned(), NotifMenuMsg::Unmute, false));
        } else {
            rows = rows
                .push(row_btn("clock", "Mute for 1 hour".to_owned(), NotifMenuMsg::Mute(3600), false))
                .push(row_btn("bell-off", "Mute for today".to_owned(), NotifMenuMsg::Mute(0), false));
        }
        let on_lock = !self.config.notif_lock_hidden_apps.iter().any(|k| *k == m.app_key);
        rows = rows.push(if on_lock {
            row_btn("eye-off", "Don't show on lock screen".to_owned(), NotifMenuMsg::LockScreen(false), false)
        } else {
            row_btn("lock", "Show on lock screen".to_owned(), NotifMenuMsg::LockScreen(true), false)
        });
        if let Some((_, name)) = &m.channel {
            rows = rows.push(row_btn("bell-off", format!("Turn off “{name}”"), NotifMenuMsg::ChannelOff, true));
        }
        rows = rows
            .push(row_btn("bell-off", format!("Turn off all from {}", m.app_name), NotifMenuMsg::AppOff, true))
            .push(row_btn("settings", "Notification settings".to_owned(), NotifMenuMsg::Settings, false));
        let surface = p.surface_elevated;
        let sheet = container(rows)
            .padding([8, 6])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(surface)),
                border: Border { radius: 26.0.into(), ..Default::default() },
                ..Default::default()
            });
        // (the sheet itself swallows its presses; around it, a tap closes)
        let sheet = mouse_area(sheet).on_press(Message::Noop);
        let shade = Color { a: 0.45, ..Color::BLACK };
        mouse_area(
            container(column![Space::new().height(Length::Fill), sheet].padding(Padding { top: 0.0, right: 10.0, bottom: NAV_BAR_H + 6.0, left: 10.0 }))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style { background: Some(Background::Color(shade)), ..Default::default() }),
        )
        // (closed on release, with the lock screen's own tap: that one then skips it)
        .on_press(msg(NotifMenuMsg::BackdropDown))
        .on_release(msg(NotifMenuMsg::Close))
        .into()
    }
}


#[cfg(test)]
mod tests {
    #[test]
    fn today_ends_at_local_midnight() {
        let off = 3600; // UTC+1
        let end = super::end_of_today(off);
        assert_eq!((end as i64 + off) % 86_400, 0);
        assert!(end > super::now() && end <= super::now() + 86_400);
    }
}
