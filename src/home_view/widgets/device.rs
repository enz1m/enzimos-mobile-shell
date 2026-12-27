//! Home Screen widgets: battery, system and quick-toggle widgets

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn ring<'a>(&self, value: f32, d: f32, width: f32, color: Color, track: Color, center: Element<'a, Message>) -> Element<'a, Message> {
        stack![
            canvas(Ring { value, track, fill: color, width })
                .width(Length::Fixed(d))
                .height(Length::Fixed(d)),
            container(center)
                .width(Length::Fixed(d))
                .height(Length::Fixed(d))
                .center_x(Length::Fixed(d))
                .center_y(Length::Fixed(d)),
        ]
        .into()
    }

    pub(crate) fn widget_battery<'a>(&'a self, w: &WidgetInstance, s: Size, ink: Ink) -> Element<'a, Message> {
        let lvl = self.hw.battery_level.clamp(0, 100);
        let charging = self.hw.battery_charging;
        let p = self.palette();
        let col = if lvl <= 20 && !charging {
            p.danger
        } else if charging {
            Color::from_rgb8(0x30, 0xD1, 0x58)
        } else {
            ink.accent
        };
        let d = match w.size {
            WidgetSize::Small => (s.height - 24.0).min(s.width),
            WidgetSize::Medium => s.height.min(110.0),
            WidgetSize::Large => 116.0,
        };
        let center: Element<'a, Message> = if w.size == WidgetSize::Large {
            enz_icon(if charging { "battery-charging" } else { "smartphone" }).size(d * 0.26).tint(ink.text).into_element()
        } else { column![
            enz_icon(if charging { "battery-charging" } else { "smartphone" })
                .size(d * 0.17)
                .tint(ink.muted)
                .into_element(),
            hero(format!("{lvl}%"), d * 0.24, ink.text),
        ]
        .spacing(3)
        .align_x(Alignment::Center)
        .into() };
        let ring = self.ring(lvl as f32 / 100.0, d, d * 0.085, col, ink.track, center);
        let est = if charging {
            "Charging".to_owned()
        } else {
            format!("About {}h left", (lvl as f32 * 0.16).round().max(1.0))
        };
        let wifi = if self.hw.wifi_connected {
            self.hw.wifi_ssid.clone().unwrap_or_else(|| "Wi-Fi".into())
        } else if self.hw.wifi_enabled {
            "Not connected".into()
        } else {
            "Off".into()
        };
        let bt = if self.hw.bluetooth_connected {
            self.hw.bluetooth_device.clone().unwrap_or_else(|| "Connected".into())
        } else if self.hw.bluetooth_enabled {
            "On".into()
        } else {
            "Off".into()
        };
        match w.size {
            WidgetSize::Small => column![
                container(ring).width(Length::Fill).center_x(Length::Fill),
                Space::new().height(Length::Fill),
                container(one_line(if charging { "Charging" } else { "Phone" }, 12.5, ink.muted))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            ]
            .into(),
            WidgetSize::Medium => {
                let status_line = |icon: &'static str, label: String, on: bool| -> Element<'a, Message> {
                    row![
                        enz_icon(icon).size(15.0).tint(if on { ink.accent } else { ink.muted }).into_element(),
                        one_line(label, 13.5, if on { ink.text } else { ink.muted }),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .into()
                };
                row![
                    ring,
                    Space::new().width(Length::Fixed(18.0)),
                    column![
                        eyebrow(Some("battery-medium"), "Battery", ink.accent),
                        Space::new().height(Length::Fixed(2.0)),
                        one_line(est, 13.0, ink.muted),
                        Space::new().height(Length::Fixed(10.0)),
                        status_line("wifi", wifi, self.hw.wifi_connected),
                        Space::new().height(Length::Fixed(6.0)),
                        status_line("bluetooth", bt, self.hw.bluetooth_enabled),
                    ],
                ]
                .align_y(Alignment::Center)
                .into()
            }
            WidgetSize::Large => {
                let tile = |icon: &'static str, name: &'static str, state: String, on: bool| -> Element<'a, Message> {
                    let bg = if on { Color { a: 0.18, ..ink.accent } } else { Color { a: ink.track.a * 0.6, ..ink.track } };
                    container(
                        column![
                            enz_icon(icon).size(18.0).tint(if on { ink.accent } else { ink.muted }).into_element(),
                            Space::new().height(Length::Fill),
                            text(name).size(13.5).font(crate::lock_fonts::font(Weight::Medium)).color(ink.text),
                            one_line(state, 12.0, ink.muted),
                        ],
                    )
                    .padding(12)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { radius: 18.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
                };
                let onoff = |b: bool| if b { "On".to_owned() } else { "Off".to_owned() };
                column![
                    row![
                        ring,
                        Space::new().width(Length::Fixed(18.0)),
                        column![
                            eyebrow(Some("battery-medium"), "Battery", ink.accent),
                            Space::new().height(Length::Fixed(6.0)),
                            hero(format!("{lvl}%"), 40.0, ink.text),
                            Space::new().height(Length::Fixed(4.0)),
                            one_line(est, 13.0, ink.muted),
                        ],
                    ]
                    .align_y(Alignment::Center),
                    Space::new().height(Length::Fixed(12.0)),
                    row![
                        tile("wifi", "Wi-Fi", wifi, self.hw.wifi_connected),
                        tile("bluetooth", "Bluetooth", bt, self.hw.bluetooth_enabled),
                    ]
                    .spacing(8)
                    .height(Length::FillPortion(1)),
                    Space::new().height(Length::Fixed(8.0)),
                    row![
                        tile("plane", "Airplane mode", onoff(self.hw.airplane_mode), self.hw.airplane_mode),
                        tile("moon", "Do Not Disturb", onoff(self.hw.dnd_enabled), self.hw.dnd_enabled),
                    ]
                    .spacing(8)
                    .height(Length::FillPortion(1)),
                ]
                .into()
            }
        }
    }

    pub(crate) fn widget_system<'a>(&'a self, w: &WidgetInstance, _s: Size, ink: Ink) -> Element<'a, Message> {
        let st = &self.sys;
        let suspended = self.lifecycle.frozen_count();
        let hibernated = self.hw.windows.iter().filter(|x| x.asleep()).count();
        let running = self.hw.windows.iter().filter(|x| !x.asleep()).count();
        let p = self.palette();
        let bar = |label: &'static str, v: f32, col: Color| -> Element<'a, Message> {
            let track = ink.track;
            column![
                row![
                    text(label).size(12.5).color(ink.muted),
                    Space::new().width(Length::Fill),
                    text(format!("{v:.0}%")).size(13.0).font(crate::lock_fonts::font(Weight::Medium)).color(ink.text),
                ],
                {
                    let fillp = (v.clamp(0.0, 100.0) * 10.0) as u16;
                    let restp = 1000u16.saturating_sub(fillp);
                    container(
                        row![
                            container(Space::new())
                                .width(Length::FillPortion(fillp.max(1)))
                                .height(Length::Fixed(6.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(col)),
                                    border: Border { radius: 3.0.into(), ..Default::default() },
                                    ..Default::default()
                                }),
                            Space::new().width(Length::FillPortion(restp.max(1))),
                        ],
                    )
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(track)),
                        border: Border { radius: 3.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                },
            ]
            .spacing(4)
            .into()
        };
        let kv = |k: &'static str, v: String| -> Element<'a, Message> {
            row![
                text(k).size(12.5).color(ink.muted).wrapping(Wrapping::None),
                Space::new().width(Length::Fill),
                text(v).size(12.5).color(ink.text).wrapping(Wrapping::None),
            ]
            .spacing(6)
            .into()
        };
        let up = st.uptime.as_secs();
        let uptime = format!("{}h {:02}m", up / 3600, (up / 60) % 60);
        let ring_pair = |rd: f32| -> Element<'a, Message> {
            let center = |v: f32, label: &'static str| -> Element<'a, Message> {
                column![hero(format!("{v:.0}%"), rd * 0.24, ink.text), text(label).size(10.5).color(ink.muted)]
                    .spacing(2)
                    .align_x(Alignment::Center)
                    .into()
            };
            row![
                self.ring(st.cpu_pct / 100.0, rd, 7.0, ink.accent, ink.track, center(st.cpu_pct, "CPU")),
                self.ring(st.mem_used_pct / 100.0, rd, 7.0, p.warning, ink.track, center(st.mem_used_pct, "RAM")),
            ]
            .spacing(8)
            .into()
        };
        match w.size {
            WidgetSize::Small => column![
                eyebrow(Some("cpu"), "System", ink.accent),
                Space::new().height(Length::Fill),
                bar("CPU", st.cpu_pct, ink.accent),
                bar("Memory", st.mem_used_pct, p.warning),
                one_line(format!("{} apps asleep", suspended + hibernated), 12.0, ink.muted),
            ]
            .spacing(6)
            .into(),
            WidgetSize::Medium => row![
                ring_pair(68.0),
                Space::new().width(Length::Fixed(16.0)),
                column![
                    eyebrow(Some("cpu"), "System", ink.accent),
                    Space::new().height(Length::Fixed(4.0)),
                    kv("Uptime", uptime),
                    kv("Free", format!("{:.1} GB", st.mem_avail_gb)),
                    kv("Open", format!("{running} apps")),
                    kv("Asleep", format!("{}", suspended + hibernated)),
                ]
                .spacing(3),
            ]
            .align_y(Alignment::Center)
            .into(),
            WidgetSize::Large => {
                let mut list = column![].spacing(7);
                for win in self.hw.windows.iter().take(6) {
                    let name = self
                        .find_app_for_window(&win.app_id, &win.title)
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| win.title.clone());
                    let (state, col) = if win.asleep() {
                        ("Hibernated", ink.muted)
                    } else if win.active {
                        ("Active", Color::from_rgb8(0x30, 0xD1, 0x58))
                    } else if self.lifecycle.is_frozen(win.pid) {
                        ("Suspended", p.warning)
                    } else {
                        ("Background", ink.accent)
                    };
                    list = list.push(
                        row![
                            container(Space::new()).width(Length::Fixed(7.0)).height(Length::Fixed(7.0)).style(move |_| {
                                container::Style {
                                    background: Some(Background::Color(col)),
                                    border: Border { radius: 4.0.into(), ..Default::default() },
                                    ..Default::default()
                                }
                            }),
                            one_line(name, 13.5, ink.text),
                            text(state).size(12.0).color(ink.muted).wrapping(Wrapping::None),
                        ]
                        .spacing(9)
                        .align_y(Alignment::Center),
                    );
                }
                if self.hw.windows.is_empty() {
                    list = list.push(text("No apps running").size(13.0).color(ink.muted));
                }
                column![
                    row![
                        ring_pair(84.0),
                        Space::new().width(Length::Fixed(16.0)),
                        column![
                            eyebrow(Some("cpu"), "System", ink.accent),
                            Space::new().height(Length::Fixed(4.0)),
                            kv("Uptime", uptime),
                            kv("Load", format!("{:.2}", st.load1)),
                            kv("Free", format!("{:.1} / {:.1} GB", st.mem_avail_gb, st.mem_total_gb)),
                        ]
                        .spacing(3),
                    ]
                    .align_y(Alignment::Center),
                    Space::new().height(Length::Fixed(12.0)),
                    rule(ink.track),
                    Space::new().height(Length::Fixed(10.0)),
                    row![
                        eyebrow(None, "Apps", ink.muted),
                        Space::new().width(Length::Fill),
                        text(format!("{running} open · {suspended} asleep · {hibernated} hibernated")).size(12.0).color(ink.muted),
                    ],
                    Space::new().height(Length::Fixed(8.0)),
                    list,
                ]
                .into()
            }
        }
    }

    pub(crate) fn widget_toggles<'a>(&'a self, w: &WidgetInstance, s: Size, ink: Ink) -> Element<'a, Message> {
        let p = self.palette();
        let wifi_state = if self.hw.wifi_connected {
            self.hw.wifi_ssid.clone().unwrap_or_else(|| "Connected".into())
        } else if self.hw.wifi_enabled {
            "On".into()
        } else {
            "Off".into()
        };
        let bt_state = if self.hw.bluetooth_connected {
            self.hw.bluetooth_device.clone().unwrap_or_else(|| "Connected".into())
        } else if self.hw.bluetooth_enabled {
            "On".into()
        } else {
            "Off".into()
        };
        let onoff = |on: bool| -> String { if on { "On".into() } else { "Off".into() } };
        let all: Vec<(&'static str, &'static str, bool, String, Message)> = vec![
            ("wifi", "Wi-Fi", self.hw.wifi_enabled, wifi_state, Message::ToggleWifi),
            ("bluetooth", "Bluetooth", self.hw.bluetooth_enabled, bt_state, Message::ToggleBluetooth),
            ("flashlight", "Torch", self.hw.flashlight_on, onoff(self.hw.flashlight_on), Message::ToggleFlashlight),
            ("moon", "Focus", self.hw.dnd_enabled, onoff(self.hw.dnd_enabled), Message::ToggleDnd),
            ("plane", "Airplane", self.hw.airplane_mode, onoff(self.hw.airplane_mode), Message::ToggleAirplane),
            ("rotate-cw", "Rotate", self.hw.auto_rotate, onoff(self.hw.auto_rotate), Message::ToggleAutoRotate),
            ("signal", "Data", self.hw.mobile_data_enabled, onoff(self.hw.mobile_data_enabled), Message::ToggleMobileData),
            ("sun-moon", "Dark", self.is_dark(), onoff(self.is_dark()), Message::ToggleTheme),
        ];
        let accent = if ink.coloured { ink.text } else { p.accent };
        let on_fg = if ink.coloured { p.accent } else { p.on_accent() };
        let tile_style = move |on: bool, track: Color, r: f32| {
            move |_: &iced::Theme, st: button::Status| {
                let bg = if on { accent } else { track };
                button::Style {
                    background: Some(Background::Color(match st {
                        button::Status::Pressed => Color { a: (bg.a + 0.2).min(1.0), ..bg },
                        _ => bg,
                    })),
                    border: Border { radius: r.into(), ..Default::default() },
                    ..Default::default()
                }
            }
        };
        if w.size == WidgetSize::Small {
            // four round buttons, no labels
            let cell = (s.width.min(s.height)) / 2.0;
            let d = (cell - 8.0).clamp(34.0, 58.0);
            let mut grid = column![].spacing(0);
            for r in 0..2 {
                let mut rr = row![];
                for c in 0..2 {
                    let (icon, _, on, _, msg) = all[r * 2 + c].clone();
                    let fg = if on { on_fg } else { ink.text };
                    rr = rr.push(
                        container(
                            button(
                                container(enz_icon(icon).size(d * 0.42).tint(fg).into_element())
                                    .width(Length::Fixed(d))
                                    .height(Length::Fixed(d))
                                    .center_x(Length::Fixed(d))
                                    .center_y(Length::Fixed(d)),
                            )
                            .on_press(msg)
                            .padding(0)
                            .style(tile_style(on, ink.track, d / 2.0)),
                        )
                        .width(Length::Fill)
                        .height(Length::Fixed(s.height / 2.0))
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(s.height / 2.0)),
                    );
                }
                grid = grid.push(rr);
            }
            return grid.into();
        }
        // Medium / Large: Android quick-settings tiles, two to a row (icon, name, state)
        let count = if w.size == WidgetSize::Large { 8 } else { 4 };
        let rows = count / 2;
        let gap = 8.0;
        let tw = (s.width - gap) / 2.0;
        let th = ((s.height - gap * (rows as f32 - 1.0)) / rows as f32).min(68.0);
        let mut grid = column![].spacing(gap);
        for r in 0..rows {
            let mut rr = row![].spacing(gap);
            for c in 0..2 {
                let (icon, label, on, state, msg) = all[r * 2 + c].clone();
                let fg = if on { on_fg } else { ink.text };
                let sub = if on { Color { a: 0.82, ..on_fg } } else { ink.muted };
                rr = rr.push(
                    button(container(
                        row![
                            enz_icon(icon).size(20.0).tint(fg).into_element(),
                            column![
                                text(label).size(14.0).font(crate::lock_fonts::font(Weight::Medium)).color(fg).wrapping(Wrapping::None),
                                one_line(state, 12.0, sub),
                            ]
                            .spacing(1),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    ).height(Length::Fill).center_y(Length::Fill))
                    .on_press(msg)
                    .padding(Padding { left: 16.0, right: 10.0, top: 0.0, bottom: 0.0 })
                    .width(Length::Fixed(tw))
                    .height(Length::Fixed(th))
                    .style(tile_style(on, Color { a: ink.track.a * 0.8, ..ink.track }, (th / 2.0).min(24.0))),
                );
            }
            grid = grid.push(rr);
        }
        container(grid).height(Length::Fill).center_y(Length::Fill).into()
    }
}
