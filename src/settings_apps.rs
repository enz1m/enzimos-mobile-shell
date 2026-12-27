//! Settings → Apps (per-app display size, background activity, force stop) and the
//! "Background apps" section of Battery (suspend / hibernate timing).

use super::*;
use iced::widget::{Space, button, column, container, row, text};

/// (label, seconds) choices
const SUSPEND_CHOICES: [(&str, u64); 4] = [("Never", 0), ("10 s", 10), ("30 s", 30), ("2 min", 120)];
const HIBERNATE_CHOICES: [(&str, u64); 4] = [("Never", 0), ("5 min", 300), ("15 min", 900), ("1 hour", 3600)];
const SCALE_CHOICES: [(&str, f32); 6] = [
    ("Auto", 0.0),
    ("120%", 0.85),
    ("100%", 1.0),
    ("80%", 1.25),
    ("67%", 1.5),
    ("50%", 2.0),
];

/// Wayland app_id we expect for a desktop entry (GNOME/KDE apps use the desktop file id)
pub fn app_id_for(app: &DesktopApp) -> String {
    crate::settings_app::AppKind::from_builtin_id(&app.id)
        .map_or_else(|| app.id.trim_end_matches(".desktop").to_owned(), |kind| kind.app_id().to_owned())
}

impl PhoneShell {
    fn app_state_label(&self, app: &DesktopApp) -> (String, Color) {
        let p = self.palette();
        let wins: Vec<&bridge::WindowInfo> = self
            .hw
            .windows
            .iter()
            .filter(|w| self.find_app_for_window(&w.app_id, &w.title).map(|a| a.id == app.id).unwrap_or(false))
            .collect();
        if wins.is_empty() {
            return ("Not running".into(), p.text_subtle);
        }
        if wins.iter().any(|w| w.active) {
            return ("Open now".into(), Color::from_rgb8(0x30, 0xD1, 0x58));
        }
        if wins.iter().all(|w| w.ghost) {
            return ("Hibernated · last screen saved".into(), p.text_muted);
        }
        if wins.iter().any(|w| !w.ghost && self.lifecycle.is_frozen(w.pid)) {
            return ("Suspended in background".into(), p.warning);
        }
        ("Running in background".into(), p.accent)
    }

    pub(crate) fn view_apps_settings(&self) -> Element<'_, Message> {
        let p = self.palette();
        let toks = mobile_pref_row_tokens();
        let mut apps: Vec<&DesktopApp> = self.all_apps.iter().filter(|a| !a.builtin).collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        let mut list = column![].spacing(2);
        for (i, app) in apps.iter().enumerate() {
            if i > 0 {
                list = list.push(self.st_divider());
            }
            let (state, col) = self.app_state_label(app);
            let scale = self.config.app_scales.get(&app_id_for(app)).copied();
            let mut sub = state;
            if let Some(s) = scale {
                sub = format!("{sub} · {:.0}% size", 100.0 / s);
            }
            let _ = col;
            let pressed = p.overlay_pressed();
            list = list.push(
                button(
                    row![
                        self.render_app_badge(app, 30.0, false),
                        column![
                            text(app.name.clone()).size(enzui_theme::text_scale::ui_px(14.5)).color(p.text),
                            text(sub).size(enzui_theme::text_scale::ui_px(12.0)).color(p.text_muted),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                        enz_icon("chevron-right").size(14.0).tint(p.text_subtle).into_element(),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .on_press(Message::OpenAppSettings(app.id.clone()))
                .padding([8, 12])
                .width(Length::Fill)
                .style(move |_, st| button::Style {
                    background: match st {
                        button::Status::Pressed => Some(Background::Color(pressed)),
                        _ => None,
                    },
                    border: Border { radius: 10.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        let _ = toks;
        let page = column![].spacing(8);
        page.push(self.st_section("Default apps"))
            .push(self.default_apps_rows())
            .push(self.st_section(format!("{} apps", apps.len())))
            .push(enz_preferences_group(list).bordered(true).into_element())
            .into()
    }

    pub(crate) fn view_app_detail(&self) -> Element<'_, Message> {
        let p = self.palette();
        let toks = mobile_pref_row_tokens();
        let Some(app) = self.settings_app.as_deref().and_then(|id| self.find_app(id)) else {
            return text("App not found").into();
        };
        let app_id = app_id_for(app);
        let (state, state_col) = self.app_state_label(app);
        let user_scale = self.config.app_scales.get(&app_id).copied();
        let allowed = self.config.background_allowed.iter().any(|a| a == &app_id);
        let running = self
            .hw
            .windows
            .iter()
            .any(|w| !w.ghost && self.find_app_for_window(&w.app_id, &w.title).map(|a| a.id == app.id).unwrap_or(false));

        let header = row![
            self.render_app_badge(app, 56.0, false),
            column![
                text(app.name.clone()).size(enzui_theme::text_scale::ui_px(20.0)).color(p.text),
                text(state).size(enzui_theme::text_scale::ui_px(13.0)).color(state_col),
                text(if app.comment.is_empty() { app_id.clone() } else { app.comment.clone() })
                    .size(12.0)
                    .color(p.text_muted),
            ]
            .spacing(2),
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        // Smallest → largest, left → right (the Auto entry is the switch)
        let sizes: Vec<(&str, f32)> = SCALE_CHOICES[1..].iter().rev().copied().collect();
        let auto = user_scale.is_none_or(|u| u == 0.0);
        let mut size_col = column![
            enz_preferences_row("Automatic")
                .subtitle("Fits apps made for larger screens")
                .icon("sparkles")
                .tokens(toks)
                .switch(auto, {
                    let id = app_id.clone();
                    move |on| Message::SetAppScale(id.clone(), if on { 0.0 } else { 1.0 })
                })
                .into_element(),
        ]
        .spacing(2);
        if !auto {
            let u = user_scale.unwrap_or(1.0);
            let idx = sizes
                .iter()
                .enumerate()
                .min_by(|a, b| (a.1.1 - u).abs().partial_cmp(&(b.1.1 - u).abs()).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
                .unwrap_or(3);
            let id = app_id.clone();
            let sz = sizes.clone();
            size_col = size_col.push(self.st_divider()).push(self.st_steps(
                "Size",
                sizes.iter().map(|(l, _)| (*l).to_owned()).collect(),
                idx,
                move |i| Message::SetAppScale(id.clone(), sz[i].1),
            ));
        }
        let chips = size_col;

        let notif_ok = !self.config.muted_notif_apps.iter().any(|a| a == &app.id);
        let bg_group = enz_preferences_group(column![
            enz_preferences_row("Allow notifications")
                .subtitle("Banners, Control Center and lock screen. Off: this app's notifications are dropped.")
                .icon("bell")
                .tokens(toks)
                .switch(notif_ok, {
                    let id = app.id.clone();
                    move |_| Message::ToggleAppNotifications(id.clone())
                })
                .into_element(),
            self.st_divider(),
            enz_preferences_row("Allow background activity")
                .subtitle("Keep running when not on screen (music, downloads). Otherwise suspended to save battery.")
                .icon("activity")
                .tokens(toks)
                .switch(allowed, {
                    let id = app_id.clone();
                    move |_| Message::ToggleBackgroundAllowed(id.clone())
                })
                .into_element(),
        ])
        .bordered(true)
        .into_element();

        let mut actions = row![self.st_button(Some("play"), "Open", StTone::Accent, Message::LaunchAppById(app.id.clone()))].spacing(10);
        if running {
            actions = actions.push(self.st_button(Some("square"), "Force stop", StTone::Destructive, Message::ForceStopApp(app.id.clone())));
        }

        column![
            header,
            Space::new().height(Length::Fixed(6.0)),
            actions,
            self.st_section("Display size"),
            self.st_card(chips),
            self.st_note("A smaller size fits more content on screen."),
            self.st_section("Notifications & battery"),
            bg_group,
        ]
        .spacing(10)
        .into()
    }

    pub(crate) fn view_background_apps_section(&self) -> Element<'_, Message> {
        let s_idx = SUSPEND_CHOICES.iter().position(|c| c.1 == self.config.suspend_after_secs).unwrap_or(1);
        let h_idx = HIBERNATE_CHOICES.iter().position(|c| c.1 == self.config.hibernate_after_secs).unwrap_or(2);
        let s1 = self.st_steps(
            "Suspend after leaving the screen",
            SUSPEND_CHOICES.iter().map(|c| c.0.to_owned()).collect(),
            s_idx,
            |i| Message::SetSuspendAfter(SUSPEND_CHOICES[i].1),
        );
        let s2 = self.st_steps(
            "Hibernate suspended apps after",
            HIBERNATE_CHOICES.iter().map(|c| c.0.to_owned()).collect(),
            h_idx,
            |i| Message::SetHibernateAfter(HIBERNATE_CHOICES[i].1),
        );
        let running = self.hw.windows.iter().filter(|w| !w.asleep()).count();
        let hib = self.hw.windows.iter().filter(|w| w.asleep()).count();
        let toks = mobile_pref_row_tokens();
        column![
            self.st_section("Background apps"),
            self.st_card(
                column![
                    enz_preferences_row("Now")
                        .subtitle(format!(
                            "{running} running · {} suspended · {hib} hibernated",
                            self.lifecycle.frozen_count()
                        ))
                        .icon("layers")
                        .tokens(toks)
                        .action("", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Apps)))
                        .into_element(),
                    self.st_divider(),
                    s1,
                    self.st_divider(),
                    s2,
                ]
                .spacing(2),
            ),
            self.st_note(
                "Hibernated apps keep their last screen and reopen where you left them (iOS). They are also hibernated, oldest first, when memory runs low. Media players and apps allowed in Settings → Apps keep running."
            ),
        ]
        .spacing(8)
        .into()
    }

    pub(crate) fn handle_settings_apps(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SetSuspendAfter(s) => {
                self.config.suspend_after_secs = s;
                desktop_apps::save_config(&self.config);
                self.run_lifecycle();
            }
            Message::SetHibernateAfter(s) => {
                self.config.hibernate_after_secs = s;
                desktop_apps::save_config(&self.config);
            }
            Message::OpenAppSettings(id) => {
                self.settings_app = Some(id);
                return self.open_builtin_view(BuiltinView::Settings(SettingsPage::AppDetail));
            }
            Message::ToggleAppNotifications(id) => {
                if let Some(pos) = self.config.muted_notif_apps.iter().position(|a| *a == id) {
                    self.config.muted_notif_apps.remove(pos);
                } else {
                    self.config.muted_notif_apps.push(id.clone());
                    // Drop what is already shown from it
                    let ids: Vec<u32> = self
                        .linux_notifications
                        .iter()
                        .filter(|n| self.app_for_notification(&n.app_name).map(|a| a.id == id).unwrap_or(false))
                        .map(|n| n.id)
                        .collect();
                    self.linux_notifications.retain(|n| !ids.contains(&n.id));
                }
                desktop_apps::save_config(&self.config);
            }
            Message::ToggleBackgroundAllowed(app_id) => {
                if let Some(pos) = self.config.background_allowed.iter().position(|a| *a == app_id) {
                    self.config.background_allowed.remove(pos);
                } else {
                    self.config.background_allowed.push(app_id);
                }
                desktop_apps::save_config(&self.config);
                // Wake it up now if it was frozen and is now allowed
                let wins = self.hw.windows.clone();
                for w in &wins {
                    if self.config.background_allowed.iter().any(|a| w.app_id.contains(a.as_str())) {
                        self.lifecycle.thaw_window(w.id, &wins);
                    }
                }
                self.run_lifecycle();
            }
            Message::ForceStopApp(id) => {
                let wins = self.hw.windows.clone();
                let ids: Vec<u32> = wins
                    .iter()
                    .filter(|w| {
                        self.find_app_for_window(&w.app_id, &w.title).map(|a| a.id == id).unwrap_or(false)
                    })
                    .map(|w| w.id)
                    .collect();
                for wid in ids {
                    self.lifecycle.card_closed(wid, &wins);
                    bridge::send_command(&BridgeCommand::WmClose { id: wid });
                }
            }
            _ => {}
        }
        Task::none()
    }
}

/// Searchable Settings index: (title, subtitle, icon, page, keywords)
pub(crate) const SETTINGS_INDEX: &[(&str, &str, &str, SettingsPage, &str)] = &[
    ("Wi-Fi", "Network & Internet", "wifi", SettingsPage::Network, "wifi wireless internet network ssid hotspot mobile data airplane"),
    ("SIMs", "SIMs & mobile network", "smartphone", SettingsPage::Mobile, "sim card dual sim esim carrier operator name number mobile network"),
    ("Mobile data", "SIMs & mobile network", "radio", SettingsPage::Mobile, "mobile data cellular data usage roaming default data sim"),
    ("Calls & texts SIM", "SIMs & mobile network", "phone", SettingsPage::Mobile, "calls texts sms messages default sim ask every time"),
    ("Network type & calling", "SIMs & mobile network", "signal", SettingsPage::Mobile, "5g 4g 3g 2g lte network type volte 4g calling wifi calling wi-fi calling roaming"),
    ("Bluetooth", "Connected Devices", "bluetooth", SettingsPage::Bluetooth, "bluetooth devices pair headphones speaker"),
    ("AI", "AI", "sparkles", SettingsPage::Ai, "ai assistant writing tools proofread rewrite translate language model llm provider openai qwen ask"),
    ("Contacts & calendars", "Accounts", "calendar-sync", SettingsPage::Accounts, "accounts sync caldav carddav nextcloud fastmail icloud radicale contacts calendars server"),
    ("Phone Link", "Phone Link", "monitor-smartphone", SettingsPage::PhoneLink, "phone link computer pc desktop enzimos pair clipboard files notifications texts kde connect"),
    ("Dark mode & theme", "Appearance → Theme", "palette", SettingsPage::AppearanceTheme, "theme dark light mode automatic accent colour color corners rounded"),
    ("Glass & materials", "Appearance → Materials & glass", "sparkles", SettingsPage::AppearanceGlass, "glass material frosted clear blur transparency solid lens"),
    ("Home Screen layout", "Appearance → Home Screen", "layout-grid", SettingsPage::AppearanceHome, "home screen icon size grid columns labels widgets"),
    ("App Library layout", "Appearance → Home Screen", "layout-grid", SettingsPage::AppearanceHome, "app library drawer all apps icon size grid columns"),
    ("Wallpaper", "Display & Wallpaper", "image", SettingsPage::Wallpaper, "wallpaper background picture"),
    ("Brightness", "Display & Wallpaper", "sun", SettingsPage::Display, "brightness display screen timeout auto"),
    ("Volume & ringer", "Sound & Vibration", "bell", SettingsPage::Sound, "volume ringer vibration haptic sound media alarm silent"),
    ("Lock screen & PIN", "Security & Lockscreen", "lock", SettingsPage::Security, "lock screen pin passcode password security fingerprint android screen lock remove pin"),
    ("Lock Screen style", "Security → Lock Screen", "lock", SettingsPage::LockScreenStyle, "lock screen clock style font colour color glass glance weather customize"),
    ("Text & font", "Appearance → Text & font", "type", SettingsPage::AppearanceText, "font typeface text size larger bigger touch targets inter roboto rounded legible accessibility"),
    ("Shell style", "Appearance → Shell style", "smartphone", SettingsPage::AppearanceLayout, "shell style classic frame navigation buttons gestures"),
    ("Fingerprints", "Security → Fingerprints", "shield-check", SettingsPage::Fingerprints, "fingerprint biometric unlock add remove rename enroll finger"),
    ("Medical ID", "Security → Medical ID", "heart-pulse", SettingsPage::MedicalId, "medical id emergency contacts allergies blood type medications health ice sos"),
    ("Notifications on lock screen", "Security & Lockscreen", "bell", SettingsPage::Security, "notification privacy hide content"),
    ("Notifications", "Notifications", "bell", SettingsPage::Notifications, "notifications banners heads up stack group by app block mute apps lock screen wireless emergency alert history cell broadcast"),
    ("Notification history", "Notifications", "history", SettingsPage::NotificationHistory, "notification history log past dismissed earlier"),
    ("Battery", "Battery & Hardware", "zap", SettingsPage::Battery, "battery power charging gpu hardware"),
    ("Background apps", "Battery & Hardware", "moon", SettingsPage::Battery, "background suspend hibernate sleep memory apps"),
    ("Apps", "Apps", "layout-grid", SettingsPage::Apps, "apps applications display size scale zoom force stop"),
    ("About phone", "About Phone", "info", SettingsPage::About, "about version device model android build"),
    ("Reduce Motion", "Display & Wallpaper", "move", SettingsPage::Display, "reduce motion animation accessibility zoom slide fade"),
    ("Colour inversion", "Display & Wallpaper", "contrast", SettingsPage::Display, "colour color inversion invert negative accessibility"),
    ("Colour correction", "Display & Wallpaper", "palette", SettingsPage::Display, "colour color correction blind blindness daltonizer grayscale greyscale accessibility"),
    ("Extra dim", "Display & Wallpaper", "moon", SettingsPage::Display, "extra dim darker brightness accessibility"),
    ("Location", "Security & Lockscreen", "map-pin", SettingsPage::Security, "location gps privacy"),
    ("Screen Time", "Screen Time", "hourglass", SettingsPage::ScreenTime, "screen time usage digital wellbeing app use today hours"),
    ("Private DNS", "Network & Internet", "shield", SettingsPage::Network, "private dns over tls secure lookup provider"),
    ("Data Saver", "Network & Internet", "gauge", SettingsPage::Network, "data saver background mobile data limit"),
    ("NFC", "Network & Internet", "nfc", SettingsPage::Network, "nfc contactless pay tap tags"),
    ("Hotspot & tethering", "Network & Internet", "wifi", SettingsPage::Network, "hotspot tethering share internet usb bluetooth"),
    ("VPN", "Network & Internet", "shield", SettingsPage::Network, "vpn virtual private network wireguard openvpn"),
    ("Cast", "Network & Internet", "cast", SettingsPage::Network, "cast miracast screen mirror wireless display"),
    ("Scale", "Display & Wallpaper", "monitor", SettingsPage::Display, "scale display size zoom bigger smaller density dpi resolution"),
    ("Refresh rate", "Display & Wallpaper", "monitor", SettingsPage::Display, "refresh rate hz 60 90 120 144 smooth display"),
    ("Always-on display", "Display & Wallpaper", "clock", SettingsPage::Display, "always on display aod ambient tap lift to wake double tap screen saver dream"),
    ("Date & time", "System", "clock", SettingsPage::DateTime, "date time zone 24-hour 12-hour clock automatic"),
    ("Languages & input", "System", "keyboard", SettingsPage::Languages, "language keyboard layout qwerty qwertz azerty input region locale"),
    ("Storage", "System", "hard-drive", SettingsPage::Storage, "storage space disk free used full clean"),
    ("Backup", "System", "archive", SettingsPage::Backup, "backup seedvault restore"),
    ("System update", "System", "refresh-cw", SettingsPage::Updates, "update upgrade android lineageos linux pacman packages version"),
    ("Reset options", "System", "rotate-ccw", SettingsPage::Reset, "reset defaults factory erase wipe network"),
    ("Developer options", "System", "code", SettingsPage::Developer, "developer usb debugging adb show taps animation stay awake"),
    ("Control Center", "Control Center", "sliders-horizontal", SettingsPage::ControlCenter, "control center quick settings tiles toggles torch flashlight night focus dnd data customize notifications below layout tabs pages"),
];

impl PhoneShell {
    /// What Return in Settings search opens: the first result (page, else app info)
    pub(crate) fn settings_first_match(&self) -> Option<Message> {
        let q = self.settings_query.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return None;
        }
        let matches = |hay: &str| {
            let h = hay.to_lowercase();
            words.iter().all(|w| h.contains(w))
        };
        if let Some((_, _, _, page, _)) =
            SETTINGS_INDEX.iter().find(|(title, sub, _, _, kw)| matches(&format!("{title} {sub} {kw}")))
        {
            return Some(Message::OpenBuiltin(BuiltinView::Settings(*page)));
        }
        let mut apps: Vec<&DesktopApp> = self.all_apps.iter().filter(|a| !a.builtin && matches(&a.name)).collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        apps.first().map(|a| Message::OpenAppSettings(a.id.clone()))
    }

    /// Settings search: matching pages and apps, in the same rows as the Settings root
    pub(crate) fn view_settings_search_results(&self) -> Element<'_, Message> {
        let p = self.palette();
        let q = self.settings_query.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let matches = |hay: &str| {
            let h = hay.to_lowercase();
            words.iter().all(|w| h.contains(w))
        };
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        for (title, sub, icon, page, kw) in SETTINGS_INDEX {
            if matches(&format!("{title} {sub} {kw}")) {
                rows.push(self.hub_row(title, (*sub).to_owned(), icon, HUB_SLATE, Message::OpenBuiltin(BuiltinView::Settings(*page))));
            }
        }
        let mut apps: Vec<&DesktopApp> = self.all_apps.iter().filter(|a| !a.builtin && matches(&a.name)).collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        for app in apps.into_iter().take(8) {
            rows.push(self.hub_row(
                app.name.as_str(),
                "App info · display size · background".to_owned(),
                "app-window",
                HUB_SLATE,
                Message::OpenAppSettings(app.id.clone()),
            ));
        }
        if rows.is_empty() {
            return container(text(format!("No results for “{}”", self.settings_query.trim())).size(enzui_theme::text_scale::ui_px(14.0)).color(p.text_muted))
                .padding(Padding { top: 8.0, right: 0.0, bottom: 0.0, left: 16.0 })
                .into();
        }
        self.hub_group(rows)
    }
}

/// Category tints for the Settings root (iOS / Pixel colour-coded glyph tiles, enzUI hues)
pub(crate) const HUB_BLUE: u32 = 0x0a84ff;
pub(crate) const HUB_INDIGO: u32 = 0x5e5ce6;
pub(crate) const HUB_PURPLE: u32 = 0xbf5af2;
pub(crate) const HUB_PINK: u32 = 0xff375f;
pub(crate) const HUB_ORANGE: u32 = 0xff9f0a;
pub(crate) const HUB_GREEN: u32 = 0x30d158;
pub(crate) const HUB_TEAL: u32 = 0x40c8e0;
pub(crate) const HUB_SLATE: u32 = 0x8e8e93;
pub(crate) const HUB_RED: u32 = 0xff453a;

/// Category tint of a Settings page (same as its row on the Settings root)
pub(crate) fn hub_color(page: SettingsPage) -> u32 {
    match page {
        SettingsPage::Network => HUB_BLUE,
        SettingsPage::Mobile | SettingsPage::SimDetail | SettingsPage::Apns | SettingsPage::ApnEditor => HUB_GREEN,
        SettingsPage::Bluetooth => HUB_INDIGO,
        SettingsPage::PhoneLink => HUB_BLUE,
        SettingsPage::Accounts => HUB_ORANGE,
        SettingsPage::Ai => HUB_PURPLE,
        SettingsPage::Appearance | SettingsPage::AppearanceTheme | SettingsPage::AppearanceText => HUB_PURPLE,
        SettingsPage::AppearanceGlass => HUB_BLUE,
        SettingsPage::AppearanceHome => HUB_ORANGE,
        SettingsPage::LockScreenStyle | SettingsPage::Fingerprints | SettingsPage::MedicalId => HUB_RED,
        SettingsPage::Display | SettingsPage::Wallpaper => HUB_TEAL,
        SettingsPage::Sound => HUB_PINK,
        SettingsPage::Security => HUB_RED,
        SettingsPage::Battery => HUB_GREEN,
        SettingsPage::Apps => HUB_ORANGE,
        SettingsPage::ScreenTime => HUB_INDIGO,
        SettingsPage::Notifications | SettingsPage::NotificationHistory | SettingsPage::NotificationApp => HUB_RED,
        _ => HUB_SLATE,
    }
}

impl PhoneShell {
    /// A category glyph on its own (no tile), monochrome in the text ink, centred in a `d` wide
    /// slot (`rgb`, the category hue, is kept for callers that tint other things with it)
    pub(crate) fn hub_tile<'a>(&self, icon: &'a str, _rgb: u32, d: f32) -> Element<'a, Message> {
        let ink = Color { a: 0.88, ..self.palette().text };
        container(enz_icon(icon).size(d * 0.72).tint(ink).into_element())
            .width(Length::Fixed(d))
            .height(Length::Fixed(d))
            .center_x(Length::Fixed(d))
            .center_y(Length::Fixed(d))
            .into()
    }

    /// Settings root row: glyph · title / subtitle · chevron (a 60 px touch row)
    pub(crate) fn hub_row<'a>(
        &self,
        title: &'a str,
        subtitle: String,
        icon: &'a str,
        rgb: u32,
        msg: Message,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let pressed = p.overlay_pressed();
        button(
            row![
                self.hub_tile(icon, rgb, 26.0),
                column![
                    text(title).size(enzui_theme::text_scale::ui_px(15.5)).color(p.text),
                    text(subtitle).size(enzui_theme::text_scale::ui_px(12.5)).color(p.text_muted).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(1)
                .width(Length::Fill),
                enz_icon("chevron-right").size(14.0).tint(p.text_subtle).into_element(),
            ]
            .spacing(14)
            .align_y(Alignment::Center),
        )
        .on_press(msg)
        .padding([8, 14])
        .width(Length::Fill)
        .style(move |_, st| button::Style {
            background: match st {
                button::Status::Pressed => Some(Background::Color(pressed)),
                _ => None,
            },
            border: Border { radius: 14.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// Hairline inset to the text start (iOS grouped lists)
    pub(crate) fn hub_divider<'a>(&self) -> Element<'a, Message> {
        let p = self.palette();
        let c = mix(p.border, p.surface_elevated, 0.55);
        container(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(c)),
                    ..Default::default()
                }),
        )
        .padding(Padding { left: 54.0, right: 14.0, top: 0.0, bottom: 0.0 })
        .into()
    }

    /// Section title on the Settings root: quiet, small, aligned with the card's text
    pub(crate) fn hub_section<'a>(&self, title: &'a str) -> Element<'a, Message> {
        let c = self.palette().text_muted;
        container(
            text(title)
                .size(enzui_theme::text_scale::ui_px(13.5))
                .font(iced::Font { weight: iced::font::Weight::Semibold, ..iced::Font::DEFAULT })
                .color(c),
        )
        .padding(Padding { top: 14.0, right: 4.0, bottom: 0.0, left: 16.0 })
        .into()
    }

    /// One group of rows on the Settings root (a card, no border line: the surface sets it off)
    pub(crate) fn hub_group<'a>(&self, rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        let p = self.palette();
        let surface = p.surface_elevated;
        let r = (self.mtheme.theme().radius.xxl + 2.0).clamp(14.0, 28.0);
        let mut col = column![].spacing(0).width(Length::Fill);
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                col = col.push(self.hub_divider());
            }
            col = col.push(row);
        }
        container(col)
            .padding(3)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(surface)),
                border: Border { radius: r.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    /// The search pill at the top of Settings (48 px, like the App Library's)
    pub(crate) fn hub_search<'a>(&'a self) -> Element<'a, Message> {
        use iced::widget::text_input;
        let p = self.palette();
        let (ink, muted, accent) = (p.text, p.text_muted, p.accent);
        let field = text_input("Search settings", &self.settings_query)
            .on_input(Message::SettingsSearch)
            .on_submit(Message::SettingsSearchSubmit)
            .size(16.0)
            .padding([13, 0])
            .width(Length::Fill)
            .style(move |_, _| text_input::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                icon: muted,
                placeholder: muted,
                value: ink,
                selection: Color { a: 0.35, ..accent },
            });
        let mut inner = row![enz_icon("search").size(18.0).tint(muted).into_element(), field]
            .spacing(12)
            .align_y(Alignment::Center)
            .height(Length::Fixed(48.0));
        if !self.settings_query.is_empty() {
            let wash = Color { a: 0.10, ..ink };
            inner = inner.push(
                button(
                    container(enz_icon("x").size(13.0).tint(ink).into_element())
                        .center_x(Length::Fixed(26.0))
                        .center_y(Length::Fixed(26.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(wash)),
                            border: Border { radius: 13.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                )
                .padding([11, 6])
                .on_press(Message::SettingsSearch(String::new()))
                .style(|_, _| button::Style { background: None, ..Default::default() }),
            );
        }
        let surface = p.surface_elevated;
        container(inner)
            .padding(Padding { top: 0.0, right: 8.0, bottom: 0.0, left: 18.0 })
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(surface)),
                border: Border { radius: 24.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    /// Device card at the top of Settings: the phone, and three live facts under it
    pub(crate) fn hub_device_card<'a>(&self) -> Element<'a, Message> {
        let p = self.palette();
        let model = if self.hw.device_model.is_empty() { "Phone".to_owned() } else { self.hw.device_model.clone() };
        let pressed = p.overlay_pressed();
        let surface = p.surface_elevated;
        let r = (self.mtheme.theme().radius.xxl + 2.0).clamp(14.0, 28.0);
        let fact = |icon: &'static str, s: String| -> Element<'a, Message> {
            row![
                enz_icon(icon).size(14.0).tint(p.text_muted).into_element(),
                text(s).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text_muted).width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        };
        let battery = format!("{}%{}", self.hw.battery_level, if self.hw.battery_charging { " ⚡" } else { "" });
        let net = if self.hw.wifi_connected {
            self.hw.wifi_ssid.clone().unwrap_or_else(|| "Wi-Fi".into())
        } else if self.hw.wifi_enabled {
            "Not connected".into()
        } else {
            "Wi-Fi off".into()
        };
        let today = {
            let d = home::local_now(self.utc_offset_sec()).days;
            let t: u64 = self.screen_time.day_totals(d).iter().map(|x| x.1).sum();
            format!("{} today", screen_time::fmt_dur(t))
        };
        let hair = mix(p.border, surface, 0.55);
        button(
            column![
                row![
                    self.enzimos_mark(40.0),
                    column![
                        text("enzimOS")
                            .size(20.0)
                            .font(iced::Font { weight: iced::font::Weight::Semibold, ..iced::Font::DEFAULT })
                            .color(p.text),
                        text(format!("{model} · Android {}", self.hw.android_version)).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text_muted),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    enz_icon("chevron-right").size(15.0).tint(p.text_subtle).into_element(),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
                container(Space::new()).width(Length::Fill).height(Length::Fixed(1.0)).style(move |_| container::Style {
                    background: Some(Background::Color(hair)),
                    ..Default::default()
                }),
                row![fact("battery", battery), fact("wifi", net)].spacing(8),
                fact("hourglass", today),
            ]
            .spacing(12),
        )
        .on_press(Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::About)))
        .padding([14, 16])
        .width(Length::Fill)
        .style(move |_, st| button::Style {
            background: Some(Background::Color(match st {
                button::Status::Pressed => pressed,
                _ => surface,
            })),
            border: Border { radius: r.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }
}
