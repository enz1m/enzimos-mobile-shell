//! Status bar, navigation bar and the volume HUD

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_status_bar(&self) -> Element<'_, Message> {
        let p = self.palette();
        let (fg, muted) = self.chrome_ink();

        // the camera's cutout (Android's DisplayCutout, in dp at the scale in use): a hole in the
        // left or right third keeps the time / the icons clear of it; a centred one sits between them
        let [c_left, _c_top, c_right, _c_bottom] = self.hw.cutout_rect;
        let (left_pad, right_pad) = cutout_pads(c_left as f32, c_right as f32, crate::screen::w());

        let bat_pct = self.hw.battery_level;
        let bat_chg = self.hw.battery_charging;
        let bat_color = if self.config.battery_saver {
            // iOS: yellow battery while Low Power Mode is on
            Color::from_rgb8(0xFF, 0xD6, 0x0A)
        } else if bat_pct <= 20 && !bat_chg {
            p.danger
        } else {
            fg
        };

        let mut right_icons = row![].spacing(6).align_y(Alignment::Center);
        if let Some(ind) = self.view_privacy_status() {
            right_icons = right_icons.push(ind);
        }

        if self.hw.call_state != "idle" {
            right_icons = right_icons.push(
                container(text("CALL").size(9.5).color(Color::WHITE))
                    .padding([1, 5])
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color::from_rgb8(0x30, 0xD1, 0x58))),
                        border: Border {
                            radius: 8.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
            );
        }
        // an alarm set to ring within a day (Android / iOS show the same)
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        if self.next_alarm_ms.is_some_and(|t| t > now_ms && t - now_ms < 86_400_000) {
            right_icons = right_icons.push(enz_icon("alarm-clock").size(12.0).tint(fg).into_element());
        }
        // a timer counting down (Clock)
        if self.timer_end_ms.is_some_and(|t| t > now_ms) {
            right_icons = right_icons.push(enz_icon("hourglass").size(12.0).tint(fg).into_element());
        }
        // a browser download in progress (Android's status-bar arrow)
        if !self.web_download_progress.is_empty() {
            right_icons = right_icons.push(enz_icon("download").size(12.0).tint(fg).into_element());
        }
        if self.hw.dnd_enabled {
            right_icons = right_icons.push(enz_icon("moon").size(12.0).tint(p.accent).into_element());
        }
        if self.hw.airplane_mode {
            right_icons = right_icons.push(
                enz_icon("plane")
                    .size(12.5)
                    .tint(Color::from_rgb8(0xFB, 0xBF, 0x24))
                    .into_element(),
            );
        }
        // Only while a device is connected (Bluetooth merely on says nothing worth the space)
        if self.hw.bluetooth_enabled && self.hw.bluetooth_connected {
            right_icons = right_icons.push(enz_icon("bluetooth").size(12.5).tint(fg).into_element());
        }
        if self.hw.wifi_connected {
            right_icons = right_icons.push(enz_icon("wifi").size(13.0).tint(fg).into_element());
        } else if self.hw.wifi_enabled {
            right_icons = right_icons.push(enz_icon("wifi-low").size(13.0).tint(muted).into_element());
        } else {
            right_icons = right_icons.push(enz_icon("wifi-off").size(12.5).tint(muted).into_element());
        }

        let mut bat_row = row![].spacing(3).align_y(Alignment::Center);
        if bat_chg {
            bat_row = bat_row.push(enz_icon("zap").size(10.5).tint(Color::from_rgb8(0x34, 0xD3, 0x99)).into_element());
        }
        if self.config.status_battery_percent {
            bat_row = bat_row.push(text(format!("{}%", bat_pct.clamp(0, 100))).size(11.5).color(bat_color));
        }
        bat_row = bat_row.push(status_battery(bat_pct, bat_color));

        right_icons = right_icons.push(bat_row);

        // Computed now (not the 5 s Tick's copy) so it turns over together with the Home clock
        let clock_txt = if self.locked && self.hw.call_state == "idle" {
            String::new()
        } else {
            current_time_and_date(self.utc_offset_sec(), self.hw.time_24h).0
        };
        let mut left_cluster = row![text(clock_txt).size(13.5).color(fg)]
            .spacing(6)
            .align_y(Alignment::Center);
        // screen recording (Android's red chip): the countdown, then the time recorded; a tap stops
        if let Some(chip) = self.rec_state.chip() {
            let counting = matches!(self.rec_state, crate::screen_record::State::Countdown(_));
            left_cluster = left_cluster.push(
                button(
                    row![
                        enz_icon(if counting { "timer" } else { "circle-dot" }).size(10.5).tint(Color::WHITE).into_element(),
                        text(chip).size(10.5).color(Color::WHITE),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .on_press(Message::ScreenRecordTile)
                .padding([1, 7])
                .style(|_, _| button::Style {
                    background: Some(Background::Color(Color::from_rgb8(0xE5, 0x39, 0x35))),
                    border: Border { radius: 9.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        let notif_cnt = if self.locked { self.lock_notification_count() } else { self.total_notification_count() };
        if notif_cnt > 0 {
            left_cluster = left_cluster.push(
                container(
                    row![
                        enz_icon("bell").size(10.0).tint(fg).into_element(),
                        text(format!("{notif_cnt}")).size(10.0).color(fg),
                    ]
                    .spacing(3)
                    .align_y(Alignment::Center),
                ),
            );
        }

        let mut bar_row = row![left_cluster]
            .align_y(Alignment::Center)
            .width(Length::Fill);

        bar_row = bar_row.push(Space::new().width(Length::Fill)).push(right_icons);

        // 100% transparent background! Wallpaper / app header flows seamlessly underneath.
        // No tap action: Control Center opens by pulling down (or a flick) from here — the
        // compositor's edge gesture — never by a touch that doesn't move
        container(bar_row)
            .padding(Padding {
                top: 2.0,
                right: right_pad,
                bottom: 0.0,
                left: left_pad,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .center_y(Length::Fill)
            .into()
    }

    pub(crate) fn view_nav_bar(&self) -> Element<'_, Message> {
        let p = self.palette();
        let (fg, muted) = self.chrome_ink_at(false);
        let accent = p.accent;
        let accent_soft = p.accent_soft;
        let pressed_col = p.overlay_pressed();
        let hover_col = p.overlay_hover();
        let app_count = self.hw.windows.len();
        let recents_open = self.switcher_visible;
        let osk_open = self.osk_window.is_some();

        // With buttons the bar is its own opaque strip (nothing runs under it); gesture-only: none
        let nav_bg = if osk_open || self.config.nav_buttons {
            Some(Background::Color(p.background))
        } else {
            None
        };

        let icon_btn = |icon_name: &'static str, active: bool, msg: Message| -> Element<'_, Message> {
            let tint = if active { accent } else { muted };
            button(
                container(enz_icon(icon_name).size(17.0).tint(tint).into_element())
                    .width(Length::Fixed(38.0))
                    .height(Length::Fixed(28.0))
                    .center_x(Length::Fixed(38.0))
                    .center_y(Length::Fixed(28.0)),
            )
            .on_press(msg)
            .padding(0)
            .style(move |_, status| button::Style {
                background: match status {
                    button::Status::Pressed => Some(Background::Color(pressed_col)),
                    _ if active => Some(Background::Color(accent_soft)),
                    _ => None,
                },
                border: Border {
                    radius: 14.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        };

        let pill_color = Color { a: 0.78, ..fg };
        let home_pill = button(
            container(
                container(Space::new())
                    .width(Length::Fixed(124.0))
                    .height(Length::Fixed(4.5))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pill_color)),
                        border: Border {
                            radius: 4.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
            )
            .width(Length::Fixed(148.0))
            .height(Length::Fixed(28.0))
            .center_x(Length::Fixed(148.0))
            .center_y(Length::Fixed(28.0)),
        )
        .on_press(Message::WmHome)
        .padding(0)
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Pressed => Some(Background::Color(hover_col)),
                _ => None,
            },
            border: Border {
                radius: 14.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

        let recents_btn: Element<'_, Message> = if app_count > 0 {
            let tint = if recents_open { accent } else { fg };
            button(
                container(
                    row![
                        enz_icon("layers").size(15.5).tint(tint).into_element(),
                        text(format!("{app_count}")).size(11.0).color(tint),
                    ]
                    .spacing(3)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fixed(42.0))
                .height(Length::Fixed(28.0))
                .center_x(Length::Fixed(42.0))
                .center_y(Length::Fixed(28.0)),
            )
            .on_press(Message::ToggleSwitcher)
            .padding(0)
            .style(move |_, status| button::Style {
                background: match status {
                    button::Status::Pressed => Some(Background::Color(pressed_col)),
                    _ if recents_open => Some(Background::Color(accent_soft)),
                    _ => None,
                },
                border: Border {
                    radius: 14.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        } else {
            icon_btn("layers", recents_open, Message::ToggleSwitcher)
        };

        let bar: Element<'_, Message> = if self.config.nav_buttons {
            row![
                icon_btn("chevron-left", false, Message::WmBack),
                Space::new().width(Length::Fill),
                home_pill,
                Space::new().width(Length::Fill),
                row![recents_btn, icon_btn("keyboard", osk_open, Message::ToggleOsk)]
                    .spacing(2)
                    .align_y(Alignment::Center),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        } else {
            // Gesture navigation: no bar at all (apps run to the bottom edge; swiping up from it
            // goes home / opens the switcher)
            drop(home_pill);
            Space::new().width(Length::Fill).into()
        };
        let bar_box = container(bar)
            .padding(Padding {
                top: 2.0,
                right: 12.0,
                bottom: 4.0,
                left: 12.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .center_y(Length::Fill);
        bar_box
        .style(move |_| container::Style {
            background: nav_bg,
            ..Default::default()
        })
        .into()
    }

    /// Volume HUD window (Android 16 volume panel): a ringer / mute button over a thick vertical
    /// pill bar with the stream's icon inside, at the right edge next to the volume keys
    /// The stream the HUD shows: the one the volume keys changed (the call's in a call)
    fn hud_stream(&self) -> &'static str {
        match self.hw.volume_stream.as_str() {
            "ring" => "ring",
            "call" => "call",
            _ => "media",
        }
    }

    /// The volume HUD (Android / iOS): the stream the keys change, its quick button (mute for
    /// media, the ringer mode for the ringer) and "…" for every stream's slider
    pub(crate) fn view_volume_hud(&self) -> Element<'_, Message> {
        let p = self.palette();
        let stream = self.hud_stream();
        let vol = self.effective_volume(stream);
        let rest = p.surface_hover;
        let pressed = p.surface_selected;
        let round = move |icon: &'static str, ink: Color, size: f32, msg: Option<Message>| -> Element<'static, Message> {
            let b = button(
                container(enz_icon(icon).size(size).tint(ink).into_element())
                    .width(Length::Fixed(36.0))
                    .height(Length::Fixed(36.0))
                    .center_x(Length::Fixed(36.0))
                    .center_y(Length::Fixed(36.0)),
            )
            .padding(0)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pressed } else { rest })),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            });
            match msg {
                Some(m) => b.on_press(m).into(),
                None => b.into(),
            }
        };
        let top = match stream {
            // the ringer: a tap goes ring → vibrate → silent (Android's volume panel)
            "ring" => {
                let (icon, next) = match self.hw.ringer_mode.as_str() {
                    "vibrate" => ("vibrate", "silent"),
                    "silent" => ("bell-off", "normal"),
                    _ => ("bell", "vibrate"),
                };
                let ink = if self.hw.ringer_mode == "silent" { p.danger } else { p.text };
                round(icon, ink, 15.0, Some(Message::SetRingerMode(next)))
            }
            "call" => round("phone", p.text, 15.0, None),
            _ => {
                let muted = vol == 0;
                round(if muted { "volume-x" } else { "volume-2" }, if muted { p.danger } else { p.text }, 15.0, Some(Message::ToggleMuteMedia))
            }
        };
        let bar_icon = match stream {
            "ring" => "bell",
            "call" => "phone",
            _ => "music",
        };
        let bar = self.pill_bar(bar_icon, vol as f32 / 100.0, move |v| Message::VolumeChanged(stream, v * 100.0), true, 36.0, 98.0, p.surface_hover);
        let more = round("sliders-horizontal", p.text_muted, 13.0, Some(Message::ExpandVolumeHud));
        self.hud_panel(column![top, bar, more].spacing(6).align_x(Alignment::Center).into(), Alignment::End)
    }

    /// The opened-out HUD: media, ringer, notifications and alarm (and the call, in one), side by side
    pub(crate) fn view_volume_hud_wide(&self) -> Element<'_, Message> {
        let p = self.palette();
        let mut streams: Vec<(&'static str, &'static str, &'static str)> = vec![
            ("media", "music", "Media"),
            ("ring", "bell", "Ring"),
            ("notification", "message-square", "Alerts"),
            ("alarm", "alarm-clock", "Alarm"),
        ];
        if self.hw.call_state != "idle" {
            streams[0] = ("call", "phone", "Call");
        }
        let active = self.hud_stream();
        let mut cols = row![].spacing(10).align_y(Alignment::End);
        for (stream, icon, label) in streams {
            let vol = self.effective_volume(stream);
            let bar = self.pill_bar(icon, vol as f32 / 100.0, move |v| Message::VolumeChanged(stream, v * 100.0), true, 36.0, 140.0, p.surface_hover);
            let ink = if stream == active { p.accent } else { p.text_muted };
            cols = cols.push(
                column![bar, text(label).size(10.5).color(ink).wrapping(iced::widget::text::Wrapping::None)]
                    .spacing(5)
                    .width(Length::Fixed(48.0))
                    .align_x(Alignment::Center),
            );
        }
        self.hud_panel(cols.into(), Alignment::End)
    }

    /// The HUD's floating card, at the window's right edge
    fn hud_panel<'a>(&self, content: Element<'a, Message>, align: Alignment) -> Element<'a, Message> {
        let p = self.palette();
        let bg = p.surface_elevated;
        let rim = Color { a: 0.10, ..p.border };
        let panel = container(content).padding(5).style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border { color: rim, width: 1.0, radius: 23.0.into() },
            // (soft and close: the window leaves room for it on every side, so nothing is cut)
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
                offset: Vector::new(0.0, 3.0),
                blur_radius: 12.0,
            },
            ..Default::default()
        });
        let h = match align {
            Alignment::Start => iced::alignment::Horizontal::Left,
            Alignment::Center => iced::alignment::Horizontal::Center,
            Alignment::End => iced::alignment::Horizontal::Right,
        };
        // a press on the panel stays there; one beside it (the window's clear margin) closes the
        // HUD, as a touch anywhere else on the screen does (the compositor's "hud_outside")
        let panel = iced::widget::mouse_area(panel).on_press(Message::Noop);
        iced::widget::mouse_area(
            container(panel)
                .padding(Padding { top: 8.0, right: 10.0, bottom: 0.0, left: 0.0 })
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(h),
        )
        .on_press(Message::DismissVolumeHud)
        .into()
    }
}

/// The status bar's side padding for a camera cutout spanning `left`..`right` (dp) on a screen `w`
/// dp wide: (left, right)
fn cutout_pads(left: f32, right: f32, w: f32) -> (f32, f32) {
    let (mut l, mut r) = (16.0, 14.0);
    if right > left && right > 0.0 {
        let centre = (left + right) / 2.0;
        if centre < w / 3.0 {
            l = (right + 8.0).max(l).min(w / 3.0);
        } else if centre > w * 2.0 / 3.0 {
            r = (w - left + 8.0).max(r).min(w / 3.0);
        }
    }
    (l, r)
}

#[cfg(test)]
mod cutout_tests {
    use super::cutout_pads;

    #[test]
    fn pads_clear_the_camera() {
        // a hole at the top left, at 3× and 2×
        assert_eq!(cutout_pads(17.0, 50.0, 360.0), (58.0, 14.0));
        assert_eq!(cutout_pads(25.0, 75.0, 540.0), (83.0, 14.0));
        // centred, none, right
        assert_eq!(cutout_pads(165.0, 195.0, 360.0), (16.0, 14.0));
        assert_eq!(cutout_pads(0.0, 0.0, 360.0), (16.0, 14.0));
        assert_eq!(cutout_pads(310.0, 340.0, 360.0), (16.0, 58.0));
    }
}
