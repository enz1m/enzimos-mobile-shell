//! Control Center (the shade): tiles, media card, round buttons

use super::*;
use crate::chrome_style::legible;
use iced::widget::column;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tile {
    Wifi, Bluetooth, Flashlight, AutoRotate, Airplane, Theme, NightLight, Dnd, MobileData, BatterySaver, TakeScreenshot, ScreenRecordTile, AutoBrightness, MuteMedia,
}

impl Tile {
    pub(crate) fn action(self, held: bool) -> Message {
        let (tap, page) = match self {
            Self::Wifi => (Message::ToggleWifi, SettingsPage::Network),
            Self::Bluetooth => (Message::ToggleBluetooth, SettingsPage::Bluetooth),
            Self::Flashlight => (Message::ToggleFlashlight, SettingsPage::ControlCenter),
            Self::AutoRotate => (Message::ToggleAutoRotate, SettingsPage::Display),
            Self::Airplane => (Message::ToggleAirplane, SettingsPage::Network),
            Self::Theme => (Message::ToggleTheme, SettingsPage::AppearanceTheme),
            Self::NightLight => (Message::ToggleNightLight, SettingsPage::Display),
            Self::Dnd => (Message::ToggleDnd, SettingsPage::Notifications),
            Self::MobileData => (Message::ToggleMobileData, SettingsPage::Mobile),
            Self::BatterySaver => (Message::ToggleBatterySaver, SettingsPage::Battery),
            Self::TakeScreenshot => (Message::TakeScreenshot, SettingsPage::ControlCenter),
            Self::ScreenRecordTile => (Message::ScreenRecordTile, SettingsPage::ControlCenter),
            Self::AutoBrightness => (Message::ToggleAutoBrightness, SettingsPage::Display),
            Self::MuteMedia => (Message::ToggleMuteMedia, SettingsPage::Sound),
        };
        if held { Message::OpenBuiltin(BuiltinView::Settings(page)) } else { tap }
    }

    fn target<'a>(self, face: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        mouse_area(face)
            .on_press(Message::PressStart(PressTarget::QsTile(self)))
            .on_release(Message::PressRelease(PressTarget::QsTile(self)))
            .into()
    }
}

impl PhoneShell {
    pub(crate) fn view_shade(&self) -> Element<'_, Message> {
        let p = self.palette();

        let glass = self.cc_glass();
        let seg_btn = |label: String, selected: bool, tab: ShadeTab| -> Element<'_, Message> {
            // glass: the selected tab is a bright glass lozenge (iOS 26 segmented control)
            let sel_bg = if glass { Color::from_rgba(1.0, 1.0, 1.0, if self.is_dark() { 0.26 } else { 0.70 }) } else { p.accent_soft };
            let sel_ink = if glass { p.text } else { legible(sel_bg, p.text) };
            let idle_ink = p.text_muted;
            button(
                container(
                    text(label)
                        .size(12.0)
                        .color(if selected { sel_ink } else { idle_ink }),
                )
                .width(Length::Fill)
                .center_x(Length::Fill),
            )
            .on_press(Message::ToggleShade(tab))
            .padding([7, 8])
            .width(Length::Fill)
            .style(move |_, _| button::Style {
                background: if selected {
                    Some(Background::Color(sel_bg))
                } else {
                    None
                },
                border: Border {
                    radius: 14.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        };

        let notif_total = self.total_notification_count();
        let notifs_lbl = if notif_total == 0 {
            "Notifs".to_owned()
        } else {
            format!("Notifs ({notif_total})")
        };

        let seg_bar = container(
            row![
                seg_btn(
                    "Control".to_owned(),
                    self.shade_tab == ShadeTab::Controls,
                    ShadeTab::Controls,
                ),
                seg_btn(
                    notifs_lbl,
                    self.shade_tab == ShadeTab::Notifications,
                    ShadeTab::Notifications,
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
        )
        .padding(4)
        .width(Length::Fixed(276.0));
        let seg_face = glass.then(|| self.cc_glass_face(None, false, 18.0));
        let seg_bar = seg_bar.style(move |_| match seg_face.clone() {
            Some((bg, border)) => container::Style { background: Some(bg), border, ..Default::default() },
            None => container::Style {
                background: Some(Background::Color(p.surface)),
                border: Border { color: p.border, width: 1.0, radius: 18.0.into() },
                ..Default::default()
            },
        });

        let combined = self.config.cc_notifications_below;
        let page: Element<'_, Message> = if combined {
            let (header, list) = self.view_notifications_parts();
            column![self.view_control_center(), Space::new().height(4), header, list]
                .spacing(12).width(Length::Fill).into()
        } else {
            match self.shade_tab {
                ShadeTab::Controls => self.view_control_center(),
                ShadeTab::Notifications => {
                    let (header, list) = self.view_notifications_parts();
                    column![header, list].spacing(10).width(Length::Fill).into()
                }
            }
        };
        // A resize-only sensor also reports growth when both ends are offscreen.
        let page = iced::widget::sensor(page)
            .on_resize(|s| Message::ShadeScrollMetrics(Some(s.height), None));
        let body = iced::widget::sensor(mobile_scroll(page).id(iced::widget::Id::new("shade-list")).height(Length::Shrink))
            .on_resize(|s| Message::ShadeScrollMetrics(None, Some(s.height)));
        // Reserve the handle row outside the scroll viewport. Short pages leave a
        // real button on the empty backdrop, so a cancelled drag never taps through.
        let backdrop = button(Space::new().width(Length::Fill).height(Length::Fill))
            .padding(0).width(Length::Fill).height(Length::Fill)
            .style(|_, _| button::Style::default()).on_press(Message::CloseShade);
        let body = column![body, backdrop].height(Length::Fill);

        let dismiss_scrim = container(
            container(Space::new())
                .width(Length::Fixed(48.0))
                .height(Length::Fixed(5.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.text_muted)),
                    border: Border {
                        radius: 3.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .padding(Padding {
            top: 17.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill);

        let mut shade_col = column![];
        if !combined {
            shade_col = shade_col.push(container(seg_bar).width(Length::Fill).center_x(Length::Fill));
        }
        shade_col = shade_col.push(body).push(dismiss_scrim.height(Length::Fixed(34.0)));
        // an Android notification's reply being written: the field at the bottom, above the
        // keyboard (the cards would be under it)
        if let Some((key, _, _, draft)) = &self.notif_reply {
            let to = self.hw.notifications.iter().find(|n| n.shell_key() == *key).map(|n| n.title.clone()).unwrap_or_default();
            let bar = column![
                text(format!("Reply to {to}")).size(12.0).color(p.text_muted),
                row![
                    iced::widget::text_input("Reply", draft)
                        .id(iced::widget::Id::new("notif-reply"))
                        .on_input(Message::NotifReplyText)
                        .on_submit(Message::NotifReplySend)
                        .padding([8, 10])
                        .size(14.0)
                        .width(Length::Fill),
                    enz_button("Send", Message::NotifReplySend).kind(ButtonKind::Primary).size(ButtonSize::Sm).into_element(),
                    enz_button("Cancel", Message::NotifReplyCancel).kind(ButtonKind::Quiet).size(ButtonSize::Sm).into_element(),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(4);
            shade_col = shade_col.push(container(bar).padding(10).width(Length::Fill).style(move |_| container::Style {
                background: Some(Background::Color(p.surface)),
                border: Border { color: p.border, width: 1.0, radius: 14.0.into() },
                ..Default::default()
            }));
        }
        let bottom = if self.notif_reply.is_some() && self.osk_window.is_some() { OSK_H + NAV_BAR_H + 8.0 } else { NAV_BAR_H + 8.0 };
        let shade_content = container(shade_col.spacing(14).width(Length::Fill).height(Length::Fill))
        .padding(Padding {
            top: self.status_bar_h() + 10.0,
            right: 16.0,
            bottom,
            left: 16.0,
        })
        .width(Length::Fill)
        .height(Length::Fill);

        // Genuinely translucent frosted glass tint + crisp specular glass rim so the
        // compositor's live GPU backdrop blur of the Homescreen / running app shines through!
        let glass_tint = self.panel_background();

        shade_content
            .style(move |_| container::Style {
                background: Some(Background::Color(glass_tint)),
                ..Default::default()
            })
            .into()
    }

    pub(crate) fn view_control_center(&self) -> Element<'_, Message> {
        let p = self.palette();

        let wifi_sub = if self.hw.wifi_connected {
            self.hw
                .wifi_ssid
                .clone()
                .unwrap_or_else(|| "Connected".to_owned())
        } else if self.hw.wifi_enabled {
            "Searching".to_owned()
        } else {
            "Off".to_owned()
        };

        let bt_sub = if self.hw.bluetooth_connected {
            self.hw
                .bluetooth_device
                .clone()
                .unwrap_or_else(|| "Connected".to_owned())
        } else if self.hw.bluetooth_enabled {
            "On".to_owned()
        } else {
            "Off".to_owned()
        };

        let hero_row = row![
            self.view_hero_qs_tile(
                if self.hw.wifi_enabled { "wifi" } else { "wifi-off" },
                "Wi-Fi",
                wifi_sub,
                self.hw.wifi_enabled,
                p.accent,
                Tile::Wifi,
            ),
            self.view_hero_qs_tile(
                "bluetooth",
                "Bluetooth",
                bt_sub,
                self.hw.bluetooth_enabled,
                Color::from_rgb8(0x5E, 0x5C, 0xE6),
                Tile::Bluetooth,
            ),
        ]
        .spacing(10)
        .width(Length::Fill);

        // Quick tiles from the user's Control Center layout, 4 per row
        let mut quick_rows = column![].spacing(10).width(Length::Fill);
        let tiles: Vec<Element<'_, Message>> = self
            .config
            .cc_tiles
            .iter()
            .filter_map(|id| self.cc_tile(id))
            .collect();
        let mut it = tiles.into_iter().peekable();
        while it.peek().is_some() {
            let mut r = row![].spacing(10).width(Length::Fill);
            for _ in 0..4 {
                match it.next() {
                    Some(t) => r = r.push(t),
                    None => r = r.push(Space::new().width(Length::Fill)),
                }
            }
            quick_rows = quick_rows.push(r);
        }
        let quick_row = quick_rows;

        let cur_b = self.effective_brightness();
        let media_vol = self.effective_volume("media");
        let card_border = Color { a: 0.08, ..p.border };
        let track = self.cc_fill();
        // Thick pill sliders (Pixel QS brightness bar), a round button beside each
        let brightness_card = column![
            row![
                self.pill_bar(
                    "sun",
                    ((cur_b - 0.05) / 0.95).clamp(0.0, 1.0),
                    |v| Message::BrightnessChanged(0.05 + v * 0.95),
                    false,
                    56.0,
                    0.0,
                    track,
                ),
                self.cc_round_btn("sun-moon", self.hw.auto_brightness, Message::ToggleAutoBrightness, 56.0),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                self.pill_bar(
                    "music",
                    media_vol as f32 / 100.0,
                    |v| Message::VolumeChanged("media", v * 100.0),
                    false,
                    56.0,
                    0.0,
                    track,
                ),
                self.cc_round_btn(
                    if media_vol == 0 { "volume-x" } else { "volume-2" },
                    media_vol == 0,
                    Message::ToggleMuteMedia,
                    56.0,
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .width(Length::Fill);

        let bat_label = if self.hw.battery_charging {
            format!("{}% Charging", self.hw.battery_level)
        } else {
            format!("{}% Battery", self.hw.battery_level)
        };
        let footer_pill = row![
            container(
                enz_badge(&bat_label)
                    .tone(if self.bridge_connected { BadgeTone::Success } else { BadgeTone::Warning })
                    .size(BadgeSize::Md)
                    .into_element(),
            )
            .padding([0, 6]),
            Space::new().width(Length::Fill),
            self.cc_round_btn(
                "pencil",
                false,
                Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::ControlCenter)),
                48.0,
            ),
            self.cc_round_btn(
                "settings",
                false,
                Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Hub)),
                48.0,
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let mut col = column![].spacing(12).width(Length::Fill);
        if let Some(privacy) = self.view_privacy_cc() {
            col = col.push(privacy);
        }
        col = col.push(hero_row).push(quick_row);
        if self.rec_sheet {
            col = col.push(self.view_screen_record_card(card_border));
        }
        if let Some(media) = self.view_cc_media(card_border) {
            col = col.push(media);
        }
        col = col.push(brightness_card);
        if let Some(card) = self.view_app_scale_card() {
            col = col.push(card);
        }
        col.push(footer_pill).into()
    }

    /// Large Control Center tile (Wi-Fi, Bluetooth): a full pill with the icon in a circle,
    /// title and state (Pixel's wide QS tiles, HyperOS / iOS connectivity modules)
    pub(crate) fn view_hero_qs_tile<'a>(
        &self,
        icon_name: &'static str,
        title: &'static str,
        subtitle: String,
        active: bool,
        accent: Color,
        tile: Tile,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let active_fill = p.accent_soft;
        let inactive_fill = self.cc_fill();
        let pressed_fill = p.surface_hover;
        let face = if active && !self.cc_glass() { active_fill } else { inactive_fill };
        let title_col = legible(face, p.text);
        let sub_col = legible(face, p.text_muted);
        let icon_circle_bg = if active { accent } else { p.surface_hover };
        let icon_tint = legible(icon_circle_bg, if active { Color::WHITE } else { p.text });

        let large = theme::current_text_scale(self.mtheme.theme()) > 1.1;
        let circle = if large { 36.0 } else { 46.0 };
        let tile_content = row![
            container(enz_icon(icon_name).size(20.0).tint(icon_tint).into_element())
                .width(Length::Fixed(circle))
                .height(Length::Fixed(circle))
                .center_x(Length::Fixed(circle))
                .center_y(Length::Fixed(circle))
                .style(move |_| container::Style {
                    background: Some(Background::Color(icon_circle_bg)),
                    border: Border { radius: 23.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            column![
                text(title).size(enzui_theme::text_scale::ui_px(14.5)).color(title_col).width(Length::Fill).wrapping(iced::widget::text::Wrapping::None).ellipsis(iced::widget::text::Ellipsis::End),
                text(subtitle).size(enzui_theme::text_scale::ui_px(12.0)).color(sub_col).width(Length::Fill).wrapping(iced::widget::text::Wrapping::None).ellipsis(iced::widget::text::Ellipsis::End),
            ]
            .spacing(1).width(Length::Fill),
        ]
        .spacing(if large { 6 } else { 10 })
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let glass = self.cc_glass().then(|| {
            (self.cc_glass_face(None, false, 31.0), self.cc_glass_face(None, true, 31.0))
        });
        let btn = button(container(tile_content).height(Length::Fixed(46.0)).center_y(Length::Fixed(46.0)))
            .padding(Padding { top: 8.0, right: if large { 8.0 } else { 14.0 }, bottom: 8.0, left: 8.0 })
            .width(Length::Fill)
            .style(move |_, status| {
                if let Some(((bg, border), (pbg, pborder))) = glass.clone() {
                    let pressed = matches!(status, button::Status::Pressed);
                    return button::Style {
                        background: Some(if pressed { pbg } else { bg }),
                        border: if pressed { pborder } else { border },
                        ..Default::default()
                    };
                }
                let bg = match status {
                    button::Status::Pressed => pressed_fill,
                    _ if active => active_fill,
                    _ => inactive_fill,
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 31.0.into(), ..Default::default() },
                    ..Default::default()
                }
            });

        tile.target(btn)
    }

    /// Small Control Center toggle: a pill with the icon, filled with the accent when on
    /// (Pixel QS / iOS CC buttons), its name underneath (HyperOS)
    /// The Screen record tile's options (Android's "Start recording?" sheet): what sound goes
    /// with the picture, then Start (a 3 s countdown) or Cancel
    pub(crate) fn view_screen_record_card(&self, card_border: Color) -> Element<'_, Message> {
        let p = self.palette();
        let fill = self.cc_fill();
        let mut sounds = column![].spacing(4).width(Length::Fill);
        for sound in screen_record::Sound::ALL {
            let on = self.rec_sound == sound;
            sounds = sounds.push(
                button(
                    row![
                        enz_icon(sound.icon()).size(17.0).tint(if on { p.accent } else { p.text_muted }).into_element(),
                        text(sound.label()).size(14.0).color(p.text).width(Length::Fill),
                        enz_icon(if on { "circle-check" } else { "circle" })
                            .size(18.0)
                            .tint(if on { p.accent } else { p.text_subtle })
                            .into_element(),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .on_press(Message::ScreenRecordSound(sound))
                .padding([10, 12])
                .width(Length::Fill)
                .style(move |_, status| button::Style {
                    background: matches!(status, button::Status::Pressed | button::Status::Hovered)
                        .then_some(Background::Color(p.surface_hover)),
                    border: Border { radius: 12.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        let actions = row![
            Space::new().width(Length::Fill),
            enz_button("Cancel", Message::ScreenRecordCancel).kind(ButtonKind::Secondary).into_element(),
            enz_button("Start recording", Message::ScreenRecordStart).kind(ButtonKind::Accent).into_element(),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        container(
            column![
                row![
                    enz_icon("circle-dot").size(20.0).tint(Color::from_rgb8(0xEF, 0x44, 0x44)).into_element(),
                    text("Record the screen").size(16.0).color(p.text),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text("Everything on the screen is recorded, notifications too. It saves to Videos › Screen recordings.")
                    .size(12.5)
                    .color(p.text_muted),
                sounds,
                actions,
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border { color: card_border, width: 1.0, radius: 22.0.into() },
            ..Default::default()
        })
        .into()
    }

    pub(crate) fn view_compact_qs_tile<'a>(
        &self,
        icon_name: &'static str,
        label: &'static str,
        active: bool,
        tile: Tile,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let on_fill = p.accent;
        let off_fill = self.cc_fill();
        let pressed_fill = if active { p.accent_pressed } else { p.surface_hover };
        let hairline = Color { a: if active { 0.0 } else { 0.08 }, ..p.border };
        let glass = self.cc_glass().then(|| {
            let on = active.then_some(p.accent);
            (self.cc_glass_face(on, false, 29.0), self.cc_glass_face(on, true, 29.0))
        });
        let pill = button(
            container(enz_icon(icon_name).size(22.0).tint(if active { legible(on_fill, Color::WHITE) } else { p.text }).into_element())
                .width(Length::Fill)
                .height(Length::Fixed(58.0))
                .center_x(Length::Fill)
                .center_y(Length::Fixed(58.0)),
        )
        .padding(0)
        .width(Length::Fill)
        .style(move |_, status| if let Some(((bg, border), (pbg, pborder))) = glass.clone() {
            let pressed = matches!(status, button::Status::Pressed);
            button::Style {
                background: Some(if pressed { pbg } else { bg }),
                border: if pressed { pborder } else { border },
                ..Default::default()
            }
        } else { button::Style {
            background: Some(Background::Color(match status {
                button::Status::Pressed => pressed_fill,
                _ if active => on_fill,
                _ => off_fill,
            })),
            border: Border { color: hairline, width: 1.0, radius: 29.0.into() },
            ..Default::default()
        } });
        tile.target(column![
            pill,
            text(label)
                .size(enzui_theme::text_scale::ui_px(11.0))
                .color(if active { p.text } else { p.text_muted })
                .center().width(Length::Fill),
        ]
        .spacing(5)
        .align_x(Alignment::Center)
        .width(Length::Fill))
    }

    /// Control Center "Now Playing" module (iOS CC / Pixel QS media card) for any MPRIS player
    pub(crate) fn view_cc_media(&self, card_border: Color) -> Option<Element<'_, Message>> {
        let np = self.now_playing.as_ref().filter(|n| !n.title.is_empty())?;
        let p = self.palette();
        let accent = p.accent;
        let on_accent = legible(accent, Color::WHITE);
        let text_c = p.text;
        let pressed_c = p.overlay_pressed();
        let ctl = move |icon: &'static str, filled: bool, cmd: music::MediaCmd| -> Element<'_, Message> {
            let d = if filled { 48.0 } else { 42.0 };
            button(
                container(enz_icon(icon).size(d * 0.44).tint(if filled { on_accent } else { text_c }).into_element())
                    .width(Length::Fixed(d))
                    .height(Length::Fixed(d))
                    .center_x(Length::Fixed(d))
                    .center_y(Length::Fixed(d)),
            )
            .on_press(Message::MediaControl(cmd))
            .padding(0)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if filled {
                    accent
                } else if matches!(st, button::Status::Pressed) {
                    pressed_c
                } else {
                    Color::TRANSPARENT
                })),
                border: Border { radius: (d / 2.0).into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let a = p.accent;
        let b = p.accent_pressed;
        let art = container(enz_icon(if np.bus_address.is_some() { "globe" } else { "music" }).size(22.0).tint(on_accent).into_element())
            .width(Length::Fixed(48.0))
            .height(Length::Fixed(48.0))
            .center_x(Length::Fixed(48.0))
            .center_y(Length::Fixed(48.0))
            .style(move |_| container::Style {
                background: Some(Background::Gradient(Gradient::Linear(
                    Linear::new(Radians(2.4)).add_stop(0.0, a).add_stop(1.0, b),
                ))),
                border: Border { radius: 12.0.into(), ..Default::default() },
                ..Default::default()
            });
        let fill = self.cc_fill();
        Some(
            container(
                column![
                    row![
                        art,
                        column![
                            media_line(np.title.clone(), 15.0, p.text, true),
                            media_line(media_subtitle(np), 12.5, p.text_muted, false),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                    row![
                        ctl("skip-back", false, music::MediaCmd::Previous),
                        ctl(if np.playing { "pause" } else { "play" }, true, music::MediaCmd::PlayPause),
                        ctl("skip-forward", false, music::MediaCmd::Next),
                    ]
                    .spacing(28)
                    .align_y(Alignment::Center),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .padding([14, 16])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border { color: card_border, width: 1.0, radius: 28.0.into() },
                ..Default::default()
            })
            .into(),
        )
    }

    /// Round Control Center button (auto brightness, mute, edit, settings)
    pub(crate) fn cc_round_btn<'a>(&self, icon: &'static str, active: bool, msg: Message, d: f32) -> Element<'a, Message> {
        let p = self.palette();
        let fill = if active { p.accent } else { self.cc_fill() };
        let pressed = if active { p.accent_pressed } else { p.surface_hover };
        let hairline = Color { a: if active { 0.0 } else { 0.08 }, ..p.border };
        let ink = legible(fill, if active { Color::WHITE } else { p.text });
        let glass = self.cc_glass().then(|| {
            let on = active.then_some(p.accent);
            (self.cc_glass_face(on, false, d / 2.0), self.cc_glass_face(on, true, d / 2.0))
        });
        let tile = match msg {
            Message::ToggleAutoBrightness => Some(Tile::AutoBrightness),
            Message::ToggleMuteMedia => Some(Tile::MuteMedia),
            _ => None,
        };
        let face = button(
            container(enz_icon(icon).size(d * 0.40).tint(ink).into_element())
                .width(Length::Fixed(d))
                .height(Length::Fixed(d))
                .center_x(Length::Fixed(d))
                .center_y(Length::Fixed(d)),
        )
        .padding(0)
        .style(move |_, st| if let Some(((bg, border), (pbg, pborder))) = glass.clone() {
            let pressed = matches!(st, button::Status::Pressed);
            button::Style {
                background: Some(if pressed { pbg } else { bg }),
                border: if pressed { pborder } else { border },
                ..Default::default()
            }
        } else { button::Style {
            background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pressed } else { fill })),
            border: Border { color: hairline, width: 1.0, radius: (d / 2.0).into() },
            ..Default::default()
        } });
        match tile {
            Some(tile) => tile.target(face),
            None => face.on_press(msg).into(),
        }
    }

    /// Thick pill slider (value 0..1) with `icon` inside at its start: Pixel QS brightness,
    /// Android volume panel, iOS Control Center. `thick` is the cross size, `len` the length
    /// (`len` <= 0: fill the width, horizontal only).
    pub(crate) fn pill_bar<'a>(
        &self,
        icon: &'static str,
        value: f32,
        on_change: impl Fn(f32) -> Message + 'a,
        vertical: bool,
        thick: f32,
        len: f32,
        track: Color,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let (w, h) = if vertical {
            (Length::Fixed(thick), Length::Fixed(len))
        } else {
            (if len > 0.0 { Length::Fixed(len) } else { Length::Fill }, Length::Fixed(thick))
        };
        // Glass style: a clear track with a white fill and a dark glyph (iOS 26 Control Center)
        let glass = self.cc_glass();
        let (track, fill, glyph_ink) = if glass {
            (
                Color::from_rgba(1.0, 1.0, 1.0, if self.is_dark() { 0.14 } else { 0.40 }),
                Color::from_rgba(1.0, 1.0, 1.0, 0.94),
                Color::from_rgb(0.12, 0.12, 0.14),
            )
        } else {
            (track, p.accent, legible(p.accent, Color::WHITE))
        };
        let mut slider = pill_slider::pill_slider(value, on_change).width(w).height(h).colors(track, fill);
        if vertical {
            slider = slider.vertical();
        }
        // at (or near) 0 the track is empty: the icon then sits on the track, not the fill
        let shown_len = if len > 0.0 { len } else { crate::screen::w() - 48.0 };
        let glyph_ink = if pill_slider::covers(value, shown_len, thick) {
            glyph_ink
        } else if glass {
            if self.is_dark() { Color::WHITE } else { glyph_ink }
        } else {
            p.text_muted
        };
        let glyph = container(enz_icon(icon).size(thick * 0.38).tint(glyph_ink).into_element())
            .width(Length::Fixed(thick))
            .height(Length::Fixed(thick))
            .center_x(Length::Fixed(thick))
            .center_y(Length::Fixed(thick));
        let icon_layer = if vertical {
            container(glyph).width(w).height(h).align_y(iced::alignment::Vertical::Bottom)
        } else {
            container(glyph).width(w).height(h).align_x(iced::alignment::Horizontal::Left)
        };
        stack![slider, icon_layer].width(w).height(h).into()
    }

    /// Control Center toggles and its layout
    pub(crate) fn update_quick_settings(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ToggleWifi => {
                    let next = !self.hw.wifi_enabled;
                    self.hw.wifi_enabled = next;
                    bridge::send_command(&BridgeCommand::SetWifi { enabled: next });
                    Task::none()
                }
                Message::ToggleBluetooth => {
                    let next = !self.hw.bluetooth_enabled;
                    self.hw.bluetooth_enabled = next;
                    bridge::send_command(&BridgeCommand::SetBluetooth { enabled: next });
                    Task::none()
                }
                Message::ToggleFlashlight => {
                    let next = !self.hw.flashlight_on;
                    self.hw.flashlight_on = next;
                    bridge::send_command(&BridgeCommand::SetFlashlight { enabled: next });
                    Task::none()
                }
                Message::ToggleAutoRotate => {
                    let next = !self.hw.auto_rotate;
                    self.hw.auto_rotate = next;
                    bridge::send_command(&BridgeCommand::SetAutoRotate { enabled: next });
                    Task::none()
                }
                Message::ToggleAirplane => {
                    let next = !self.hw.airplane_mode;
                    self.hw.airplane_mode = next;
                    bridge::send_command(&BridgeCommand::SetAirplaneMode { enabled: next });
                    Task::none()
                }
                Message::ToggleMobileData => {
                    let next = !self.hw.mobile_data_enabled;
                    self.hw.mobile_data_enabled = next;
                    bridge::send_command(&BridgeCommand::SetMobileData { enabled: next });
                    Task::none()
                }
                Message::SetCcNotificationsBelow(on) => {
                    self.config.cc_notifications_below = on;
                    desktop_apps::save_config(&self.config);
                    self.sync_shade_dismiss();
                    Task::none()
                }
                Message::ToggleCcTile(id) => {
                    if let Some(pos) = self.config.cc_tiles.iter().position(|t| *t == id) {
                        self.config.cc_tiles.remove(pos);
                    } else {
                        self.config.cc_tiles.push(id);
                    }
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetDrawerIconSize(v) => {
                    self.config.drawer_icon_size = v.round().clamp(40.0, 72.0);
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetDrawerColumns(n) => {
                    self.config.drawer_columns = n.clamp(3, 5);
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}

/// One line of a media card ("…" at the end, never wrapped: a video's long title stays one line)
pub(crate) fn media_line<'a>(value: String, size: f32, ink: Color, bold: bool) -> iced::widget::Text<'a> {
    text(value.split_whitespace().collect::<Vec<_>>().join(" "))
        .size(size)
        .font(if bold { iced::Font { weight: iced::font::Weight::Semibold, ..iced::Font::DEFAULT } } else { iced::Font::DEFAULT })
        .color(ink)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::None)
        .ellipsis(iced::widget::text::Ellipsis::End)
}

/// A media card's second line: the artist and where it plays ("Artist · Browser"), or just where
pub(crate) fn media_subtitle(np: &music::NowPlaying) -> String {
    let source = notifications::humanize_app(&np.player).0;
    match np.artist.trim() {
        "" => source,
        artist => format!("{artist} · {source}"),
    }
}
