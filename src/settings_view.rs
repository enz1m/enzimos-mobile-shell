//! The built-in Settings app's pages (Settings → …)

use super::*;
use iced::widget::column;

mod pages;

impl PhoneShell {
    pub(crate) fn view_settings(&self, page: SettingsPage) -> Element<'_, Message> {
        let p = self.palette();

        let large = theme::current_text_scale(self.mtheme.theme()) > 1.1;
        let page_title = match page {
            SettingsPage::Hub => "Settings",
            SettingsPage::Network => "Network & Internet",
            SettingsPage::Mobile if large => "Mobile network",
            SettingsPage::Mobile => "SIMs & mobile network",
            SettingsPage::PhoneLink => "Phone Link",
            SettingsPage::Accounts if large => "Sync accounts",
            SettingsPage::Accounts => "Contacts & calendars",
            SettingsPage::Ai => "AI",
            SettingsPage::Apns if large => "Access points",
            SettingsPage::Apns => "Access Point Names",
            SettingsPage::ApnEditor => "Access point",
            SettingsPage::SimDetail => self.sim(self.sim_detail).map(|s| s.name.as_str()).unwrap_or("SIM"),
            SettingsPage::Bluetooth if large => "Devices",
            SettingsPage::Bluetooth => "Connected Devices",
            SettingsPage::Display if large => "Display",
            SettingsPage::Display => "Display & Wallpaper",
            SettingsPage::Appearance => "Appearance",
            SettingsPage::Sound => self
                .sound_picker
                .and_then(|k| sound_view::SOUND_KINDS.iter().find(|x| x.0 == k))
                .map(|x| x.1)
                .unwrap_or("Sound & Vibration"),
            SettingsPage::Battery if large => "Battery",
            SettingsPage::Battery => "Battery & Hardware",
            SettingsPage::Security if large => "Security & lock",
            SettingsPage::Security => "Security & Lockscreen",
            SettingsPage::About => "About Phone",
            SettingsPage::Apps => self
                .default_app_picker
                .and_then(|k| default_apps::CATEGORIES.iter().find(|x| x.0 == k))
                .map(|x| x.1)
                .unwrap_or("Apps"),
            SettingsPage::AppDetail => "App info",
            SettingsPage::ControlCenter => "Control Center",
            SettingsPage::ScreenTime => "Screen Time",
            SettingsPage::Android => "Android apps",
            SettingsPage::Notifications => "Notifications",
            SettingsPage::NotificationHistory if large => "History",
            SettingsPage::NotificationHistory => "Notification history",
            SettingsPage::NotificationApp => "Notifications",
            SettingsPage::AppearanceTheme => "Theme",
            SettingsPage::AppearanceText => "Text & font",
            SettingsPage::AppearanceGlass => "Materials & glass",
            SettingsPage::AppearanceLayout => "Shell style",
            SettingsPage::AppearanceHome => "Home Screen",
            SettingsPage::Wallpaper => "Wallpaper",
            SettingsPage::LockScreenStyle => "Lock Screen",
            SettingsPage::Fingerprints => "Fingerprints",
            SettingsPage::MedicalId => "Medical ID",
            SettingsPage::System => "System",
            SettingsPage::DateTime => "Date & time",
            SettingsPage::Languages => "Languages & input",
            SettingsPage::Storage => "Storage",
            SettingsPage::Backup => "Backup",
            SettingsPage::Updates => "System update",
            SettingsPage::Reset => "Reset options",
            SettingsPage::Developer if large => "Developer",
            SettingsPage::Developer => "Developer options",
        };

        let back_msg = if page == SettingsPage::Hub {
            Message::CloseBuiltin
        } else if page == SettingsPage::Sound && self.sound_picker.is_some() {
            Message::Sound(sound_view::SoundMsg::Open(None))
        } else if page == SettingsPage::Apps && self.default_app_picker.is_some() {
            Message::DefaultApps(default_apps::DefaultAppsMsg::Open(None))
        } else {
            Message::OpenBuiltin(BuiltinView::Settings(self.settings_back(page).unwrap_or(SettingsPage::Hub)))
        };

        // The Settings app has no close button (apps are left with the Home gesture, like
        // every app here); inner pages keep their back arrow
        let mut top_bar = row![].spacing(12).align_y(Alignment::Center);
        if !(page == SettingsPage::Hub && settings_app::settings_mode()) {
            top_bar = top_bar.push(enz_bar_icon_btn(
                if page == SettingsPage::Hub { "x" } else { "chevron-left" },
                back_msg,
                &p,
            ));
        }
        let title: Element<'_, Message> = if page == SettingsPage::Hub {
            // the root: a large title (iOS / Pixel), the pages keep the compact one
            container(
                text(page_title)
                    .size(32.0)
                    .font(iced::Font { weight: iced::font::Weight::Bold, ..iced::Font::DEFAULT })
                    .color(p.text),
            )
            .padding(Padding { top: 6.0, right: 0.0, bottom: 2.0, left: 4.0 })
            .into()
        } else {
            enz_text(page_title).size(TextSize::Title2).full_width().wrap(true).lines(2).into_element()
        };
        let top_bar = top_bar.push(title).width(Length::Fill);

        let body: Element<'_, Message> = match page {
            SettingsPage::Hub => self.view_hub_page(),
            SettingsPage::Network => self.view_network_page(),
            SettingsPage::Bluetooth => self.view_bluetooth_page(),
            SettingsPage::Appearance => self.view_appearance_body(),
            SettingsPage::Apps if self.default_app_picker.is_some() => self.view_default_app_picker(self.default_app_picker.unwrap_or("browser")),
            SettingsPage::Apps => self.view_apps_settings(),
            SettingsPage::AppDetail => self.view_app_detail(),
            SettingsPage::Display => self.view_display_page(),
            SettingsPage::Sound if self.sound_picker.is_some() => self.view_sound_picker(self.sound_picker.unwrap_or("ringtone")),
            SettingsPage::Sound => self.view_sound_page(),
            SettingsPage::Battery => self.view_battery_page(),
            SettingsPage::ControlCenter => self.view_cc_settings(),
            SettingsPage::ScreenTime => self.view_screen_time(),
            SettingsPage::Notifications => self.view_notif_settings(),
            SettingsPage::NotificationHistory => self.view_notif_history(),
            SettingsPage::NotificationApp => self.view_notif_app_settings(),
            SettingsPage::Android => self.view_android_settings(),
            SettingsPage::Mobile => self.view_mobile_settings(),
            SettingsPage::PhoneLink => self.view_link_page(),
            SettingsPage::Accounts => self.view_dav_page(),
            SettingsPage::Ai => self.view_ai_page(),
            SettingsPage::Apns => self.view_apns(),
            SettingsPage::ApnEditor => self.view_apn_editor(),
            SettingsPage::SimDetail => self.view_sim_detail(),
            SettingsPage::Security => self.view_security_page(),
            SettingsPage::About => self.view_about(),
            SettingsPage::AppearanceTheme => self.view_appearance_theme(),
            SettingsPage::AppearanceText => self.view_appearance_text(),
            SettingsPage::AppearanceGlass => self.view_appearance_glass(),
            SettingsPage::AppearanceLayout => self.view_appearance_layout(),
            SettingsPage::AppearanceHome => self.view_appearance_home(),
            SettingsPage::Wallpaper => self.view_wallpaper_page(),
            SettingsPage::LockScreenStyle => self.view_lock_style_settings(),
            SettingsPage::Fingerprints => self.view_fingerprints_page(),
            SettingsPage::MedicalId => self.view_medical_page(),
            SettingsPage::System => self.view_system_page(),
            SettingsPage::DateTime => self.view_datetime_page(),
            SettingsPage::Languages => self.view_languages_page(),
            SettingsPage::Storage => self.view_storage_page(),
            SettingsPage::Backup => self.view_backup_page(),
            SettingsPage::Updates => self.view_updates_page(),
            SettingsPage::Reset => self.view_reset_page(),
            SettingsPage::Developer => self.view_developer_page(),
        };
        // A live preview pinned under the title while the page scrolls under it (what the page's
        // settings change, kept in view while trying them): (preview, its height)
        let pinned: Option<(Element<'_, Message>, f32)> = match page {
            SettingsPage::AppearanceGlass => Some((self.appearance_glass_preview(), 160.0)),
            SettingsPage::AppearanceHome => Some((self.appearance_home_preview(), 84.0)),
            SettingsPage::LockScreenStyle => Some((self.lock_style_preview(), 200.0)),
            _ => None,
        };

        // A sticky header: the page scrolls on under the title, which sits on a light blur of it
        // and a veil fading out below (content stays visible, the title stays apart from it).
        // The side margins sit inside the scroll area, so a drag anywhere (also beside the
        // cards) scrolls the page
        let top_pad = if settings_app::settings_mode() { 10.0 } else { 0.0 };
        let head_h = top_pad + if page == SettingsPage::Hub { 62.0 } else if large { 72.0 } else { 52.0 };
        let pin_h = pinned.as_ref().map_or(0.0, |(_, h)| h + 10.0);
        let page_scroll = mobile_scroll(
            container(column![body, Space::new().height(Length::Fixed(32.0))])
                // starts where the header's fade ends: nothing is dimmed until it scrolls up
                .padding(Padding { top: head_h + pin_h + SETTINGS_HEAD_FADE, right: 16.0, bottom: 0.0, left: 16.0 }),
        )
        .id(iced::widget::Id::new("settings-scroll"))
        .on_scroll(|vp| Message::SettingsScrolled(vp.viewport.absolute_offset().y))
        .height(Length::Fill);
        let bar = container(top_bar)
            .padding(Padding { top: top_pad, right: 16.0, bottom: 0.0, left: 16.0 })
            .height(Length::Fixed(head_h))
            .center_y(Length::Fixed(head_h));
        let header = match pinned {
            Some((preview, h)) => self.settings_sticky_header(
                column![
                    bar,
                    container(preview)
                        .padding(Padding { top: 0.0, right: 16.0, bottom: 10.0, left: 16.0 })
                        .width(Length::Fill)
                        .height(Length::Fixed(h + 10.0))
                        .center_x(Length::Fill),
                ],
                head_h + pin_h,
            ),
            None => self.settings_sticky_header(bar, head_h),
        };
        let mut layers = stack![page_scroll, header].width(Length::Fill).height(Length::Fill);
        // enrolling on a sensor under the screen: its mark on the sensor (the page starts under
        // the status bar, as an app window or as the shell's page)
        if page == SettingsPage::Fingerprints
            && let Some(mark) = self.fp_enroll_mark(self.status_bar_h())
        {
            layers = layers.push(mark);
        }
        container(layers)
        .padding(if settings_app::settings_mode() {
            // its own app window: below the status bar already, runs to the bottom edge
            Padding::ZERO
        } else {
            Padding { top: self.status_bar_h(), right: 0.0, bottom: NAV_BAR_H + 8.0, left: 0.0 }
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.background)),
            ..Default::default()
        })
        .into()
    }

    pub(crate) fn schedule_rows<'a>(&self, kind: SchedKind) -> Element<'a, Message> {
        let c = &self.config;
        let (mode, from, to) = match kind {
            SchedKind::Dark => (c.dark_schedule, c.dark_from, c.dark_to),
            SchedKind::Night => (c.night_schedule, c.night_from, c.night_to),
            SchedKind::Focus => (c.focus_schedule, c.focus_from, c.focus_to),
        };
        let night = kind;
        let fmt = |m: i32| {
            let m = m.rem_euclid(24 * 60);
            home::fmt_time((m / 60) as u32, (m % 60) as u32, self.hw.time_24h)
        };
        let shown = match mode {
            1 => self
                .sun_today()
                .map(|(rise, set)| format!("{} – {}", fmt(set), fmt(rise)))
                .unwrap_or_else(|| "Sunset to sunrise".into()),
            2 => format!("{} – {}", fmt(i32::from(from)), fmt(i32::from(to))),
            _ => "Off".into(),
        };
        let mut col = column![self.st_field(
            "Schedule",
            Some(shown),
            self.st_segmented(if kind == SchedKind::Focus {
                // bedtime: set hours only
                vec![
                    (None, "Off".into(), mode == 0, Message::SetSchedule(night, 0)),
                    (None, "Custom".into(), mode == 2, Message::SetSchedule(night, 2)),
                ]
            } else {
                vec![
                    (None, "Off".into(), mode == 0, Message::SetSchedule(night, 0)),
                    // (one line: the times it gives are beside "Schedule")
                    (None, "Sunset".into(), mode == 1, Message::SetSchedule(night, 1)),
                    (None, "Custom".into(), mode == 2, Message::SetSchedule(night, 2)),
                ]
            }),
        )]
        .spacing(2);
        if mode == 2 {
            // quarter-hour steps across the day
            let step = |v: f32| ((v / 15.0).round() * 15.0) as u16;
            col = col
                .push(self.st_slider(
                    "Turns on",
                    fmt(i32::from(from)),
                    0.0..=1425.0,
                    f32::from(from),
                    move |v| Message::SetScheduleTime(night, true, step(v)),
                ))
                .push(self.st_slider(
                    "Turns off",
                    fmt(i32::from(to)),
                    0.0..=1425.0,
                    f32::from(to),
                    move |v| Message::SetScheduleTime(night, false, step(v)),
                ));
        }
        col.into()
    }

    /// Settings toggles and values (display, sound, schedules, theme)
    pub(crate) fn update_settings(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ToggleKeyboardHaptics => {
                    self.config.keyboard_haptics = !self.config.keyboard_haptics;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::ToggleScreenOffAnim => {
                    self.config.screen_off_anim = !self.config.screen_off_anim;
                    desktop_apps::save_config(&self.config);
                    self.push_screen_anim();
                    Task::none()
                }
                Message::ToggleScreenOnAnim => {
                    self.config.screen_on_anim = !self.config.screen_on_anim;
                    desktop_apps::save_config(&self.config);
                    self.push_screen_anim();
                    Task::none()
                }
                Message::SettingsScrolled(y) => {
                    if let BuiltinView::Settings(p) = self.builtin_view {
                        self.settings_scroll.insert(p, y);
                    }
                    Task::none()
                }
                Message::SetShellStyle(style) => self.set_shell_style(style),
                Message::SetFrameColor(c) => self.set_frame_options(|f| f.color = c),
                Message::SetFrameSide(v) => self.set_frame_options(|f| f.side = v),
                Message::SetFrameRadius(v) => self.set_frame_options(|f| f.radius = v),
                Message::ToggleReduceMotion => {
                    self.config.reduce_motion = !self.config.reduce_motion;
                    desktop_apps::save_config(&self.config);
                    bridge::send_command(&BridgeCommand::SetReduceMotion { enabled: self.config.reduce_motion });
                    Task::none()
                }
                Message::ToggleBatterySaver => {
                    self.config.battery_saver = !self.config.battery_saver;
                    desktop_apps::save_config(&self.config);
                    bridge::send_command(&BridgeCommand::SetBatterySaver { enabled: self.config.battery_saver });
                    self.push_glass_to_compositor();
                    self.run_lifecycle();
                    Task::none()
                }
                Message::ToggleBatteryPercent => {
                    self.config.status_battery_percent = !self.config.status_battery_percent;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::ResetCcTiles => {
                    self.config.cc_tiles = desktop_apps::default_cc_tiles();
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::MoveCcTile(id, dir) => {
                    if let Some(pos) = self.config.cc_tiles.iter().position(|t| *t == id) {
                        let np = (pos as i32 + dir).clamp(0, self.config.cc_tiles.len() as i32 - 1) as usize;
                        let t = self.config.cc_tiles.remove(pos);
                        self.config.cc_tiles.insert(np, t);
                        desktop_apps::save_config(&self.config);
                    }
                    Task::none()
                }
                Message::SetSchedule(kind, mode) => {
                    match kind {
                        SchedKind::Dark => self.config.dark_schedule = mode,
                        SchedKind::Night => self.config.night_schedule = mode,
                        SchedKind::Focus => self.config.focus_schedule = mode,
                    }
                    self.forget_schedule(kind);
                    desktop_apps::save_config(&self.config);
                    self.apply_schedules()
                }
                Message::SetScheduleTime(kind, start, minutes) => {
                    let m = minutes.min(24 * 60 - 1);
                    let c = &mut self.config;
                    let slot = match (kind, start) {
                        (SchedKind::Dark, true) => &mut c.dark_from,
                        (SchedKind::Dark, false) => &mut c.dark_to,
                        (SchedKind::Night, true) => &mut c.night_from,
                        (SchedKind::Night, false) => &mut c.night_to,
                        (SchedKind::Focus, true) => &mut c.focus_from,
                        (SchedKind::Focus, false) => &mut c.focus_to,
                    };
                    *slot = m;
                    self.forget_schedule(kind);
                    desktop_apps::save_config(&self.config);
                    self.apply_schedules()
                }
                Message::ToggleNightLight => {
                    let next = !self.hw.night_light;
                    self.hw.night_light = next;
                    bridge::send_command(&BridgeCommand::SetNightLight { enabled: next, temperature: None });
                    Task::none()
                }
                Message::NightLightWarmth(w) => {
                    // 0 = coolest … 1 = warmest the panel supports (framework config range)
                    let (lo, hi) = self.night_range();
                    let k = (hi as f32 - w.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32;
                    self.hw.night_light_temp = k;
                    self.pending_night_temp = Some(k);
                    Task::none()
                }
                Message::NightLightFlush => {
                    if let Some(k) = self.pending_night_temp.take() {
                        bridge::send_command(&BridgeCommand::SetNightLight {
                            enabled: self.hw.night_light,
                            temperature: Some(k),
                        });
                    }
                    Task::none()
                }
                Message::ToggleDnd => {
                    // the mode used last (Do Not Disturb at first), or off
                    let next = (!self.hw.dnd_enabled).then(|| self.config.focus_active.unwrap_or(0));
                    self.apply_focus(next);
                    Task::none()
                }
                Message::ToggleAutoBrightness => {
                    let next = !self.hw.auto_brightness;
                    self.hw.auto_brightness = next;
                    self.local_brightness = None;
                    bridge::send_command(&BridgeCommand::SetAutoBrightness { enabled: next });
                    Task::none()
                }
                Message::BrightnessChanged(level) => {
                    let now = Instant::now();
                    self.local_brightness = Some((level, now));
                    self.hw.brightness = level;
                    // auto brightness stays on: Android takes the drag as an adjustment of its curve
                    // (as its own slider does), and reports auto on again with every change
                    if now.duration_since(self.last_brightness_send) >= Duration::from_millis(65) {
                        self.last_brightness_send = now;
                        self.pending_brightness_flush = None;
                        bridge::send_command(&BridgeCommand::SetBrightness { level });
                    } else {
                        self.pending_brightness_flush = Some(level);
                    }
                    Task::none()
                }
                Message::VolumeChanged(stream, level) => {
                    let now = Instant::now();
                    // Dragging the HUD's bar keeps it up
                    if self.volume_hud_until.is_some() {
                        self.volume_hud_until = Some(now + Duration::from_millis(2600));
                    }
                    let lvl = level.round() as i32;
                    self.local_volumes.insert(stream, (lvl, now));
                    match stream {
                        "ring" => self.hw.ring_volume = lvl,
                        "alarm" => self.hw.alarm_volume = lvl,
                        "notification" => self.hw.notification_volume = lvl,
                        "call" => self.hw.call_volume = lvl,
                        _ => self.hw.media_volume = lvl,
                    }
                    if now.duration_since(self.last_volume_send) >= Duration::from_millis(75) {
                        self.last_volume_send = now;
                        bridge::send_command(&BridgeCommand::SetVolume {
                            stream: stream.to_owned(),
                            level: lvl,
                        });
                    }
                    Task::none()
                }
                Message::SetRingerMode(mode) => {
                    self.hw.ringer_mode = mode.to_owned();
                    bridge::send_command(&BridgeCommand::SetRingerMode {
                        mode: mode.to_owned(),
                    });
                    Task::none()
                }
                Message::ToggleTime24h => {
                    // (shown at once; Android's answer follows in the bridge's state)
                    self.hw.time_24h = !self.hw.time_24h;
                    bridge::send_command(&BridgeCommand::SetTime24h { enabled: self.hw.time_24h });
                    Task::none()
                }
                Message::SetScreenTimeout(sec) => {
                    self.hw.screen_timeout_sec = sec;
                    bridge::send_command(&BridgeCommand::SetScreenTimeout { seconds: sec });
                    Task::none()
                }
                Message::TestHaptic => {
                    bridge::send_command(&BridgeCommand::Haptic { ms: 25 });
                    Task::none()
                }
                Message::ToggleTheme => {
                    let dark = !self.is_dark();
                    self.set_theme_mode(if dark {
                        enzui_core::theme_file::document::ModePreference::Dark
                    } else {
                        enzui_core::theme_file::document::ModePreference::Light
                    })
                }
                Message::SelectWallpaper(idx) => {
                    self.config.wallpaper_id = idx;
                    let spec = wallpapers::wallpaper_spec(idx);
                    desktop_apps::save_config(&self.config);
                    self.set_theme_mode(if spec.is_light {
                        enzui_core::theme_file::document::ModePreference::Light
                    } else {
                        enzui_core::theme_file::document::ModePreference::Dark
                    })
                }
            _ => Task::none(),
        }
    }
}
