//! The Settings pages drawn in place (the others have their own modules): hub, network, Bluetooth, display, sound, security

use super::*;
use iced::widget::column;

impl PhoneShell {
    /// The Settings hub: the search field and the page list with each page's summary
    pub(crate) fn view_hub_page(&self) -> Element<'_, Message> {
        let wifi_sub = self.hw.wifi_ssid.clone().unwrap_or_else(|| {
            if self.hw.wifi_enabled {
                "Wi-Fi On".into()
            } else {
                "Wi-Fi Off".into()
            }
        });
        let bt_sub = if self.hw.bluetooth_enabled {
            self.hw
                .bluetooth_device
                .clone()
                .unwrap_or_else(|| "Bluetooth On".into())
        } else {
            "Bluetooth Off".into()
        };
        let display_sub = format!(
            "{} · {}%",
            wallpapers::wallpaper_spec(self.config.wallpaper_id).name,
            (self.effective_brightness() * 100.0).round() as i32
        );
        let sound_sub = format!(
            "Media {}% · Ringer: {}",
            self.effective_volume("media"),
            self.hw.ringer_mode
        );
        let bat_sub = format!(
            "{}%{}",
            self.hw.battery_level,
            if self.hw.battery_charging {
                " · Charging"
            } else {
                ""
            }
        );
        let about_sub = format!(
            "{} · Android {} + Arch ARM",
            self.hw.device_model, self.hw.android_version
        );

        use settings_apps::*;
        let go = |pg: SettingsPage| Message::OpenBuiltin(BuiltinView::Settings(pg));
        let connectivity = self.hub_group(
            vec![
                self.hub_row("Network & Internet", wifi_sub, "wifi", HUB_BLUE, go(SettingsPage::Network)),
                self.hub_row("SIMs & mobile network", self.mobile_hub_subtitle(), "smartphone", HUB_GREEN, go(SettingsPage::Mobile)),
                self.hub_row("Connected Devices", bt_sub, "bluetooth", HUB_INDIGO, go(SettingsPage::Bluetooth)),
                self.hub_row(
                    "AI",
                    match self.config.ai_mode {
                        1 => "On this phone".to_owned(),
                        2 => "A provider".to_owned(),
                        _ => "Off".to_owned(),
                    },
                    "sparkles",
                    HUB_PURPLE,
                    go(SettingsPage::Ai),
                ),
                self.hub_row("Phone Link", "Your phone on your computer".to_owned(), "monitor-smartphone", HUB_BLUE, go(SettingsPage::PhoneLink)),
                self.hub_row("Contacts & calendars", "Sync with a CalDAV / CardDAV server".to_owned(), "calendar-sync", HUB_ORANGE, go(SettingsPage::Accounts)),
            ],
        );

        let appearance = self.hub_group(
            vec![
                self.hub_row(
                    "Appearance & Home Screen",
                    format!(
                        "{} · {} material · {:.0}dp icons",
                        if self.is_dark() { "Dark" } else { "Light" },
                        theme::PANEL_MATERIALS[self.config.panel_glass as usize % theme::PANEL_MATERIALS.len()].0,
                        self.config.icon_size
                    ),
                    "palette",
                    HUB_PURPLE,
                    go(SettingsPage::Appearance),
                ),
                self.hub_row("Display & Wallpaper", display_sub, "sun", HUB_TEAL, go(SettingsPage::Display)),
                self.hub_row("Sound & Vibration", sound_sub, "volume-2", HUB_PINK, go(SettingsPage::Sound)),
                self.hub_row(
                    "Notifications",
                    {
                        let mut parts: Vec<&str> = Vec::new();
                        parts.push(if self.config.notif_banners { "Banners" } else { "No banners" });
                        if self.config.notif_history {
                            parts.push("History on");
                        }
                        if !self.config.muted_notif_apps.is_empty() {
                            parts.push("Some apps blocked");
                        }
                        parts.join(" · ")
                    },
                    "bell",
                    HUB_RED,
                    go(SettingsPage::Notifications),
                ),
            ],
        );

        let sec_sub = match (self.config.lock_pin_hash.is_some(), self.config.fingerprint_unlock && self.hw.biometric_available) {
            (true, true) => "PIN & Fingerprint".to_owned(),
            (true, false) => "PIN enabled".to_owned(),
            (false, true) => "Fingerprint & Swipe".to_owned(),
            (false, false) => {
                if self.config.lockscreen_enabled {
                    "Swipe to unlock".to_owned()
                } else {
                    "Lockscreen off".to_owned()
                }
            }
        };
        let device = self.hub_group(
            vec![
                self.hub_row("Security & Lockscreen", sec_sub, "shield", HUB_RED, go(SettingsPage::Security)),
                self.hub_row("Battery & Hardware", bat_sub, "zap", HUB_GREEN, go(SettingsPage::Battery)),
                self.hub_row(
                    "Screen Time",
                    {
                        let today = home::local_now(self.utc_offset_sec()).days;
                        let t: u64 = self.screen_time.day_totals(today).iter().map(|x| x.1).sum();
                        format!("{} today", screen_time::fmt_dur(t))
                    },
                    "hourglass",
                    HUB_INDIGO,
                    go(SettingsPage::ScreenTime),
                ),
            ],
        );
        let system = self.hub_group(
            vec![
                self.hub_row(
                    "Apps",
                    format!(
                        "{} running · {} asleep",
                        self.hw.windows.iter().filter(|w| !w.asleep()).count(),
                        self.lifecycle.frozen_count()
                    ),
                    "layout-grid",
                    HUB_ORANGE,
                    go(SettingsPage::Apps),
                ),
                self.hub_row(
                    "Android apps",
                    match self.config.android_apps.len() {
                        0 => "Banking & other Android-only apps".to_owned(),
                        1 => "1 app available".to_owned(),
                        n => format!("{n} apps available"),
                    },
                    "smartphone",
                    HUB_GREEN,
                    go(SettingsPage::Android),
                ),
                self.hub_row(
                    "Control Center",
                    format!("{} quick controls", self.config.cc_tiles.len()),
                    "sliders-horizontal",
                    HUB_SLATE,
                    go(SettingsPage::ControlCenter),
                ),
                self.hub_row(
                    "System",
                    "Date, language, storage, updates".to_owned(),
                    "settings",
                    HUB_SLATE,
                    go(SettingsPage::System),
                ),
                self.hub_row("About Phone", about_sub, "info", HUB_SLATE, go(SettingsPage::About)),
            ],
        );

        let search = self.hub_search();
        if !self.settings_query.trim().is_empty() {
            column![search, self.view_settings_search_results()].spacing(10).into()
        } else {
            column![
                search,
                self.hub_device_card(),
                self.hub_section("Connectivity"),
                connectivity,
                self.hub_section("Look & sound"),
                appearance,
                self.hub_section("Device"),
                device,
                self.hub_section("Apps & system"),
                system,
            ]
            .spacing(8)
            .into()
        }
    }

    /// Network & Internet
    pub(crate) fn view_network_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let radios = enz_preferences_group(
            column![
                enz_preferences_row("Wi-Fi")
                    .subtitle(
                        self.hw
                            .wifi_ssid
                            .clone()
                            .unwrap_or_else(|| "Not connected".into()),
                    )
                    .icon("wifi")
                    .tokens(row_toks)
                    .switch(self.hw.wifi_enabled, |_| Message::ToggleWifi)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Mobile Data")
                    .subtitle(if self.hw.mobile_data_enabled {
                        "Enabled"
                    } else {
                        "Disabled"
                    })
                    .icon("radio")
                    .tokens(row_toks)
                    .switch(self.hw.mobile_data_enabled, |_| Message::ToggleMobileData)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Airplane Mode")
                    .subtitle(if self.hw.airplane_mode {
                        "Radios off"
                    } else {
                        "Off"
                    })
                    .icon("plane")
                    .tokens(row_toks)
                    .switch(self.hw.airplane_mode, |_| Message::ToggleAirplane)
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        let mut nets = column![].spacing(4).width(Length::Fill);
        if self.wifi_networks.is_empty() {
            nets = nets.push(
                enz_text("Tap Scan to list nearby Wi-Fi networks")
                    .size(TextSize::Caption)
                    .tone(TextTone::Muted)
                    .into_element(),
            );
        } else {
            // Connected network first (iOS / Pixel), then by signal
            let mut ordered: Vec<&WifiNetworkEntry> = self.wifi_networks.iter().collect();
            ordered.sort_by_key(|n| {
                !(self.hw.wifi_connected && self.hw.wifi_ssid.as_deref() == Some(n.ssid.as_str()))
            });
            for (idx, n) in ordered.into_iter().enumerate() {
                if idx > 0 {
                    nets = nets.push(self.st_divider());
                }
                // Signal bars (Lucide wifi-zero/low/high/full) + lock, current network first-class
                let bars = match n.rssi {
                    r if r >= -60 => "wifi",
                    r if r >= -70 => "wifi-high",
                    r if r >= -80 => "wifi-low",
                    _ => "wifi-low",
                };
                let weak = n.rssi < -80;
                let current = self.hw.wifi_connected && self.hw.wifi_ssid.as_deref() == Some(n.ssid.as_str());
                let mut r = row![
                    enz_icon(bars)
                        .size(18.0)
                        .tint(if current { p.accent } else if weak { p.text_subtle } else { p.text_muted })
                        .into_element(),
                    column![
                        text(n.ssid.clone()).size(enzui_theme::text_scale::ui_px(14.5)).color(p.text),
                        text(if current {
                            "Connected".to_owned()
                        } else if n.secured {
                            "Secured".to_owned()
                        } else {
                            "Open".to_owned()
                        })
                        .size(12.0)
                        .color(if current { p.accent } else { p.text_muted }),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center);
                if n.secured {
                    r = r.push(enz_icon("lock").size(14.0).tint(p.text_subtle).into_element());
                }
                if current {
                    // Tap the connected network for its details (iOS ⓘ / Pixel network details)
                    r = r.push(
                        enz_icon(if self.wifi_details.is_some() { "chevron-up" } else { "info" })
                            .size(16.0)
                            .tint(p.accent)
                            .into_element(),
                    );
                    let pressed = p.overlay_pressed();
                    nets = nets.push(
                        button(container(r).padding([8, 12]))
                            .on_press(Message::ToggleWifiDetails)
                            .padding(0)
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
                    if let Some(ref details) = self.wifi_details {
                        let mut d = column![].spacing(6).padding(Padding { top: 2.0, right: 14.0, bottom: 10.0, left: 44.0 });
                        if details.is_empty() {
                            d = d.push(text("Loading…").size(enzui_theme::text_scale::ui_px(12.5)).color(p.text_muted));
                        }
                        for e in details {
                            if e.label == "Privacy" {
                                continue;
                            }
                            d = d.push(row![
                                text(e.label.clone()).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text_muted).width(Length::Fill),
                                text(e.value.clone()).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text),
                            ]);
                        }
                        // MAC address privacy (Android's Wi-Fi network → Privacy): a random MAC for
                        // this network (Android's default) or the device's own (a router's address
                        // reservation or MAC filter needs the real one)
                        if let Some(privacy) = details.iter().find(|e| e.label == "Privacy") {
                            let random = privacy.value != "Device MAC";
                            d = d.push(
                                enz_preferences_row("Randomized MAC address")
                                    .subtitle(if random {
                                        "This network sees a random address, not the phone's"
                                    } else {
                                        "This network sees the phone's own address"
                                    })
                                    .icon("shield")
                                    .tokens(mobile_pref_row_tokens())
                                    .switch(random, |_| Message::ToggleWifiMacRandom)
                                    .into_element(),
                            );
                            d = d.push(
                                text("Changing it reconnects to this network.").size(enzui_theme::text_scale::ui_px(11.5)).color(p.text_subtle),
                            );
                        }
                        nets = nets.push(d);
                    }
                } else {
                    nets = nets.push(container(r).padding([8, 12]));
                }
            }
        }
        let nets_group = enz_preferences_group(nets).bordered(true).into_element();

        column![
            self.st_section("Wireless"),
            radios,
            self.st_section("Nearby networks"),
            nets_group,
            self.st_card(self.st_action_row("refresh-cw", "Scan again", None, StTone::Accent, Message::RefreshWifi)),
            self.view_network_more(),
        ]
        .spacing(8)
        .into()
    }

    /// Connected devices (Bluetooth)
    pub(crate) fn view_bluetooth_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let bt_group = enz_preferences_group(
            enz_preferences_row("Bluetooth")
                .subtitle(self.hw.bluetooth_device.clone().unwrap_or_else(|| {
                    if self.hw.bluetooth_enabled {
                        "Visible & ready".into()
                    } else {
                        "Off".into()
                    }
                }))
                .icon("bluetooth")
                .tokens(row_toks)
                .switch(self.hw.bluetooth_enabled, |_| Message::ToggleBluetooth)
                .into_element(),
        )
        .bordered(true)
        .into_element();
        // My Devices (iOS) / Saved devices (Pixel): paired devices with connection state
        let mut devs = column![].spacing(2).width(Length::Fill);
        for (i, d) in self.bt_devices.iter().enumerate() {
            if i > 0 {
                devs = devs.push(self.st_divider());
            }
            let icon = match d.kind.as_str() {
                "audio" => "headphones",
                "phone" => "smartphone",
                "computer" => "laptop",
                "watch" => "watch",
                "input" => "keyboard",
                _ => "bluetooth",
            };
            devs = devs.push(
                container(
                    row![
                        enz_icon(icon).size(18.0).tint(if d.connected { p.accent } else { p.text_muted }).into_element(),
                        text(d.name.clone()).size(enzui_theme::text_scale::ui_px(14.5)).color(p.text).width(Length::Fill),
                        text(if d.connected { "Connected" } else { "Not connected" })
                            .size(12.5)
                            .color(if d.connected { p.accent } else { p.text_muted }),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([10, 12]),
            );
        }
        let mut col = column![self.st_section("Bluetooth"), bt_group].spacing(8);
        if self.hw.bluetooth_enabled {
            col = col.push(self.st_section("My Devices"));
            col = col.push(if self.bt_devices.is_empty() {
                // an empty state like the other lists' (it was a bare caption), and no
                // "none" before the list has come
                let (title, hint) = if self.bt_loaded {
                    ("No paired devices", "Headphones, a watch or a car: Pair new device")
                } else {
                    ("Looking for paired devices…", "")
                };
                let mut c = column![
                    enz_icon("bluetooth").size(26.0).tint(p.text_subtle).into_element(),
                    enz_text(title).size(TextSize::Body).into_element(),
                ]
                .spacing(6)
                .align_x(Alignment::Center);
                if !hint.is_empty() {
                    c = c.push(enz_text(hint).size(TextSize::Caption).tone(TextTone::Muted).into_element());
                }
                container(c).padding([28, 16]).width(Length::Fill).center_x(Length::Fill).into()
            } else {
                enz_preferences_group(devs).bordered(true).into_element()
            });
            // Pairing is Android's own screen (scan, PIN / passkey prompts), opened in the
            // Android frame: enzUI had no way to pair a device at all
            col = col.push(self.st_card(self.st_action_row(
                "plus",
                "Pair new device",
                None,
                StTone::Accent,
                Message::Android(android_view::AndroidMsg::OpenApp(
                    "com.android.settings/.Settings$BlueToothPairingActivity".to_owned(),
                )),
            )));
        }
        col.push(self.app_link_group()).push(self.desktop_mode_group()).into()
    }

    /// Display & Wallpaper
    pub(crate) fn view_display_page(&self) -> Element<'_, Message> {
        let row_toks = mobile_pref_row_tokens();
        let cur_b = self.effective_brightness();
        let brightness_group = enz_preferences_group(
            column![
                self.st_slider(
                    "Brightness",
                    format!("{}%", (cur_b * 100.0).round() as i32),
                    0.05..=1.0,
                    cur_b,
                    Message::BrightnessChanged,
                ),
                self.st_divider(),
                enz_preferences_row("Auto-Brightness")
                    .subtitle("Adapt to ambient light")
                    .icon("sun")
                    .tokens(row_toks)
                    .switch(self.hw.auto_brightness, |_| Message::ToggleAutoBrightness)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Dark Theme")
                    .subtitle(if self.is_dark() {
                        "Dark enzUI palette"
                    } else {
                        "Light enzUI palette"
                    })
                    .icon(if self.is_dark() { "moon" } else { "sun" })
                    .tokens(row_toks)
                    .switch(self.is_dark(), |_| Message::ToggleTheme)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Reduce Motion")
                    .subtitle("Fades instead of zooming and sliding")
                    .icon("move")
                    .tokens(row_toks)
                    .switch(self.config.reduce_motion, |_| Message::ToggleReduceMotion)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Night Light")
                    .subtitle(if self.hw.night_light {
                        "Warmer colours, easier on the eyes at night"
                    } else {
                        "Off"
                    })
                    .icon("sunset")
                    .tokens(row_toks)
                    .switch(self.hw.night_light, |_| Message::ToggleNightLight)
                    .into_element(),
                {
                    let (lo, hi) = self.night_range();
                    let warm = ((hi - self.hw.night_light_temp.clamp(lo, hi)) as f32 / (hi - lo).max(1) as f32).clamp(0.0, 1.0);
                    let col: Element<'_, Message> = if self.hw.night_light {
                        self.st_slider(
                            "Warmth",
                            format!("{} K", self.hw.night_light_temp.clamp(lo, hi)),
                            0.0..=1.0,
                            warm,
                            Message::NightLightWarmth,
                        )
                    } else {
                        Space::new().height(Length::Fixed(0.0)).into()
                    };
                    col
                },
                self.schedule_rows(SchedKind::Night),
            ]
            .spacing(6),
        )
        .bordered(true)
        .into_element();

        let timeouts: [(i32, &str); 6] = [(15, "15 s"), (30, "30 s"), (60, "1 min"), (120, "2 min"), (300, "5 min"), (600, "10 min")];
        let t_idx = timeouts
            .iter()
            .enumerate()
            .min_by_key(|(_, (sec, _))| (*sec as i64 - self.hw.screen_timeout_sec as i64).abs())
            .map(|(i, _)| i)
            .unwrap_or(3);
        let t_steps = self.st_steps(
            "Turn the screen off after",
            timeouts.iter().map(|(_, l)| (*l).to_owned()).collect(),
            t_idx,
            move |i| Message::SetScreenTimeout(timeouts[i].0),
        );

        column![
            self.st_section("Display"),
            brightness_group,
            self.st_section("Screen timeout"),
            self.st_card(t_steps),
            self.st_note("Counted from the last touch."),
            self.view_display_more(),
            self.st_section("Wallpaper"),
            self.st_card(self.st_action_row(
                "image",
                "Wallpaper",
                Some(wallpapers::wallpaper_spec(self.config.wallpaper_id).name.to_owned()),
                StTone::Normal,
                Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Wallpaper)),
            )),
        ]
        .spacing(8)
        .into()
    }

    /// Display → Wallpaper (also from Appearance): the wallpapers, and the theme mode that
    /// follows a pick (a light picture turns the theme light)
    pub(crate) fn view_wallpaper_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let mut wp_grid = column![].spacing(10).width(Length::Fill);
        for chunk_start in (0..wallpapers::WALLPAPERS.len()).step_by(2) {
            let mut r = row![].spacing(10).width(Length::Fill);
            for j in 0..2 {
                let idx = chunk_start + j;
                if let Some(spec) = wallpapers::WALLPAPERS.get(idx) {
                    let selected = self.config.wallpaper_id == idx;
                    let preview = container(stack![
                        wallpapers::wallpaper_thumb_view(idx),
                        column![
                            Space::new().height(Length::Fill),
                            container(
                                row![
                                    text(spec.name).size(enzui_theme::text_scale::ui_px(11.5)).color(Color::WHITE),
                                    Space::new().width(Length::Fill),
                                ]
                                .align_y(Alignment::Center),
                            )
                            .padding([5, 8])
                            .width(Length::Fill)
                            .style(|_| container::Style {
                                background: Some(Background::Color(Color::from_rgba(
                                    0.0, 0.0, 0.0, 0.42,
                                ))),
                                ..Default::default()
                            }),
                        ]
                        .height(Length::Fixed(150.0))
                        .width(Length::Fill),
                    ])
                    .width(Length::Fill)
                    .height(Length::Fixed(150.0))
                    .clip(true)
                    .style(move |_| container::Style {
                        border: Border {
                            color: if selected {
                                p.accent
                            } else {
                                Color::from_rgba(1.0, 1.0, 1.0, 0.10)
                            },
                            width: if selected { 2.5 } else { 1.0 },
                            radius: 12.0.into(),
                        },
                        ..Default::default()
                    });

                    r = r.push(
                        button(preview)
                            .on_press(Message::SelectWallpaper(idx))
                            .padding(0)
                            .width(Length::Fill)
                            .style(|_, _| button::Style {
                                background: None,
                                ..Default::default()
                            }),
                    );
                }
                else {
                    // odd count: keep the last tile half width
                    r = r.push(Space::new().width(Length::Fill));
                }
            }
            wp_grid = wp_grid.push(r);
        }

        column![
            wp_grid,
            self.st_note("A light wallpaper switches to the light theme, a dark one to dark; the colour follows it when Theme → Colour is \"From wallpaper\"."),
        ]
        .spacing(8)
        .into()
    }

    /// Sound (when no sound picker is open)
    pub(crate) fn view_sound_page(&self) -> Element<'_, Message> {
        let row_toks = mobile_pref_row_tokens();
        let vol_row = |label: &'static str, stream: &'static str| -> Element<'_, Message> {
            let val = self.effective_volume(stream);
            self.st_slider(label, format!("{val}%"), 0.0..=100.0, val as f32, move |v| {
                Message::VolumeChanged(stream, v)
            })
        };

        let volumes_group = enz_preferences_group(
            column![
                vol_row("Media Volume", "media"),
                self.st_divider(),
                vol_row("Ring Volume", "ring"),
                self.st_divider(),
                vol_row("Notification Volume", "notification"),
                self.st_divider(),
                vol_row("Alarm Volume", "alarm"),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        let ringer_modes = [("normal", "Ring", "bell"), ("vibrate", "Vibrate", "vibrate"), ("silent", "Silent", "bell-off")];
        let r_row = self.st_segmented(
            ringer_modes
                .iter()
                .map(|(code, lbl, icon)| (Some(*icon), (*lbl).to_owned(), self.hw.ringer_mode == *code, Message::SetRingerMode(code)))
                .collect(),
        );

        let ringer_group = enz_preferences_group(
            column![
                container(r_row).padding(Padding { top: 4.0, right: 2.0, bottom: 6.0, left: 2.0 }),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        column![
            self.st_section("Volume"),
            volumes_group,
            self.st_section("Sounds"),
            self.sound_rows(row_toks),
            self.st_section("Focus"),
            self.view_focus(),
            self.st_section("Ringer"),
            ringer_group,
            self.st_section("System sounds"),
            self.system_sound_rows(row_toks),
            self.st_section("Haptics"),
            enz_preferences_group(
                column![
                    enz_preferences_row("Keyboard haptics")
                        .subtitle("A light tick on each key of the on-screen keyboard")
                        .icon("keyboard")
                        .tokens(row_toks)
                        .switch(self.config.keyboard_haptics, |_| Message::ToggleKeyboardHaptics)
                        .into_element(),
                    self.st_divider(),
                    enz_preferences_row("Test vibration")
                        .subtitle("A short buzz to check the motor")
                        .icon("smartphone")
                        .tokens(row_toks)
                        .action("Test", Message::TestHaptic)
                        .into_element(),
                ],
            )
            .bordered(true)
            .into_element(),
        ]
        .spacing(8)
        .into()
    }

    /// Security & Lockscreen
    pub(crate) fn view_security_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let has_pin = self.config.lock_pin_hash.is_some();
        let bio_sub = if self.hw.biometric_available {
            "Hardware fingerprint sensor ready"
        } else {
            "No Android fingerprints enrolled yet"
        };

        let lock_group = enz_preferences_group(
            column![
                enz_preferences_row("Lock screen")
                    .subtitle("Show lockscreen automatically when screen turns off")
                    .icon("lock")
                    .tokens(row_toks)
                    .switch(self.config.lockscreen_enabled, |_| {
                        Message::ToggleLockscreenEnabled
                    })
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Fingerprint Unlock")
                    .subtitle(bio_sub)
                    .icon("shield-check")
                    .tokens(row_toks)
                    .switch(self.config.fingerprint_unlock, |_| {
                        Message::ToggleFingerprintUnlock
                    })
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Hide Notification Content")
                    .subtitle("Mask message text while screen is locked")
                    .icon("eye-off")
                    .tokens(row_toks)
                    .switch(self.config.hide_lockscreen_notifs, |_| {
                        Message::ToggleHideLockscreenNotifs
                    })
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Screen On Animation")
                    .subtitle("Wake opens from the middle of the screen")
                    .icon("sun")
                    .tokens(row_toks)
                    .switch(self.config.screen_on_anim, |_| Message::ToggleScreenOnAnim)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Screen Off Animation")
                    .subtitle("Experimental: black closes in from the edges")
                    .icon("moon")
                    .tokens(row_toks)
                    .switch(self.config.screen_off_anim, |_| Message::ToggleScreenOffAnim)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Fingerprints")
                    .subtitle("Add, rename or remove fingerprints")
                    .icon("scan-face")
                    .tokens(row_toks)
                    .action("", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Fingerprints)))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Medical ID")
                    .subtitle(if self.config.medical_id.on_lock && !self.config.medical_id.is_empty() {
                        "Shown from Emergency on the lock screen"
                    } else {
                        "Health details and emergency contacts"
                    })
                    .icon("heart-pulse")
                    .tokens(row_toks)
                    .action("", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::MedicalId)))
                    .into_element(),
                self.st_divider(),
                // a row of this group like the others
                enz_preferences_row("Lock Screen style")
                    .subtitle(format!(
                        "{} · {} · {}",
                        crate::lockscreen::LOCK_CLOCK_STYLES.get(usize::from(self.config.lock_clock_style)).copied().unwrap_or("Light"),
                        crate::lock_fonts::label(&self.config.lock_clock_font),
                        crate::lockscreen::LOCK_CLOCK_COLORS.get(usize::from(self.config.lock_clock_color)).map_or("White", |x| x.0),
                    ))
                    .icon("palette")
                    .tokens(row_toks)
                    .action("", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::LockScreenStyle)))
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        let pin_section: Element<'_, Message> = if self.pin_setup_mode {
            // (a long PIN's dots close up, so 16 fit)
            let mut dots = row![].spacing(if self.pin_setup_draft.len() > 8 { 6 } else { 12 }).align_y(Alignment::Center);
            for i in 0..self.pin_setup_draft.len().max(4) {
                let filled = i < self.pin_setup_draft.len();
                let dot_bg = if filled { p.accent } else { p.surface_alt };
                dots = dots.push(
                    container(Space::new())
                        .width(Length::Fixed(12.0))
                        .height(Length::Fixed(12.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(dot_bg)),
                            border: Border {
                                radius: 6.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                );
            }
            // Phone-style round keys (the lock screen PIN pad, smaller)
            let key_bg = mix(p.surface_elevated, p.text, 0.10);
            let key_pressed = mix(p.surface_elevated, p.text, 0.24);
            let key = |label: Element<'static, Message>, msg: Message| -> Element<'_, Message> {
                container(
                    button(container(label).center_x(Length::Fixed(64.0)).center_y(Length::Fixed(64.0)))
                        .on_press(msg)
                        .padding(0)
                        .style(move |_, st| button::Style {
                            background: Some(Background::Color(if matches!(st, button::Status::Pressed) { key_pressed } else { key_bg })),
                            border: Border { radius: 32.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .into()
            };
            let ink = p.text;
            let d_btn = |d: &'static str| key(text(d).size(enzui_theme::text_scale::ui_px(26.0)).color(ink).into(), Message::PinSetupDigit(d));
            use crate::pin_sync::PinStage;
            let prompt_title = match &self.pin_stage {
                _ if self.pin_wait.is_some() => "Checking…",
                PinStage::New { old: None } => "Choose a PIN (4–16 digits)",
                PinStage::New { .. } => "Choose the new PIN (4–16 digits)",
                PinStage::Confirm { .. } => "Enter it again",
                PinStage::Current { change: true } => "Enter your current PIN",
                PinStage::Current { change: false } => "Enter your PIN to remove it",
                PinStage::Adopt => "Enter your PIN",
            };
            let action_lbl = match &self.pin_stage {
                PinStage::New { .. } => "Next",
                PinStage::Confirm { .. } => "Save PIN",
                PinStage::Current { change: false } => "Remove PIN",
                _ => "Continue",
            };
            let mut setup_col = column![
                container(enz_text(prompt_title).size(TextSize::Body).into_element()).center_x(Length::Fill),
                container(dots).width(Length::Fill).center_x(Length::Fill),
            ]
            .spacing(12)
            .padding([8, 4]);
            if let Some(ref err) = self.pin_setup_error {
                setup_col = setup_col.push(
                    container(text(err).size(enzui_theme::text_scale::ui_px(12.0)).color(p.danger))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                );
            }
            let plain = |label: &'static str, msg: Message| -> Element<'_, Message> {
                container(
                    button(container(text(label).size(enzui_theme::text_scale::ui_px(15.0)).color(ink)).center_x(Length::Fixed(64.0)).center_y(Length::Fixed(64.0)))
                        .on_press(msg)
                        .padding(0)
                        .style(|_, _| button::Style { background: None, ..Default::default() }),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .into()
            };
            setup_col = setup_col
                .push(Space::new().height(Length::Fixed(6.0)))
                .push(row![d_btn("1"), d_btn("2"), d_btn("3")].spacing(12))
                .push(row![d_btn("4"), d_btn("5"), d_btn("6")].spacing(12))
                .push(row![d_btn("7"), d_btn("8"), d_btn("9")].spacing(12))
                .push(
                    row![
                        plain("Cancel", Message::CancelPinSetup),
                        d_btn("0"),
                        key(enz_icon("delete").size(22.0).tint(ink).into_element(), Message::PinSetupBackspace),
                    ]
                    .spacing(12),
                )
                .push(Space::new().height(Length::Fixed(6.0)))
                .push(self.st_button(None, action_lbl, StTone::Accent, Message::SavePinSetup));
            enz_preferences_group(setup_col)
                .bordered(true)
                .into_element()
        } else {
            let mut rows = column![self.st_action_row(
                "key-round",
                if has_pin { "Change PIN" } else { "Set a PIN" },
                Some(if has_pin {
                    "The PIN that unlocks the phone".to_owned()
                } else {
                    "Unlocks the phone, also after a restart".to_owned()
                }),
                StTone::Normal,
                Message::BeginPinSetup,
            )]
            .spacing(2);
            if has_pin {
                rows = rows.push(self.st_divider()).push(self.st_action_row(
                    "trash-2",
                    "Remove PIN",
                    Some("No PIN to unlock the phone; fingerprints go with it".to_owned()),
                    StTone::Destructive,
                    Message::RemovePin,
                ));
            }
            enz_preferences_group(rows).bordered(true).into_element()
        };

        column![
            self.st_section("Lock Screen & Biometrics"),
            lock_group,
            self.st_section("PIN Protection"),
            pin_section,
            self.st_section("Locked apps"),
            self.view_locked_apps(),
            self.view_location().unwrap_or_else(|| Space::new().height(Length::Fixed(0.0)).into()),
            self.view_app_permissions(),
            self.st_section("Try it"),
            self.st_card(
                column![
                    self.st_action_row("lock", "Lock now", Some("Show the Lock Screen".to_owned()), StTone::Normal, Message::LockScreenNow),
                    self.st_divider(),
                    self.st_action_row(
                        "phone",
                        "Test incoming call",
                        Some("Shows the call screen with a pretend caller".to_owned()),
                        StTone::Normal,
                        Message::SimulateIncomingCall,
                    ),
                ]
                .spacing(2),
            ),
        ]
        .spacing(8)
        .into()
    }
}
