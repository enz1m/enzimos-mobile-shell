//! Clock's screens: the tabs, alarm list and editor, world clock, timer, stopwatch, and the ringing screen

use super::*;
use crate::number_wheel::number_wheel;
use iced::widget::{button, column, container, row, text, text_input};

impl PhoneShell {
    pub(crate) fn view_clock(&self) -> Element<'_, Message> {
        let p = self.palette();
        let c = &self.clock;
        if let Some(e) = &c.edit {
            return self.view_alarm_editor(e);
        }
        let title = match c.tab {
            ClockTab::Alarms => "Alarms",
            ClockTab::World => "World clock",
            ClockTab::Timer => "Timer",
            ClockTab::Stopwatch => "Stopwatch",
        };
        let action = match c.tab {
            // the same bare header icon button as the other apps' "+"
            ClockTab::Alarms => Some(enz_bar_icon_btn("plus", Message::Clock(ClockMsg::New), &p)),
            ClockTab::World => Some(enz_bar_icon_btn(if c.adding_city { "x" } else { "plus" }, Message::Clock(ClockMsg::AddCity(None)), &p)),
            _ => None,
        };
        let head = phone_ui::enz_root_header(title, action.into_iter().collect());
        let body: Element<'_, Message> = match c.tab {
            ClockTab::Alarms => self.view_alarm_list(),
            ClockTab::World => self.view_world(),
            ClockTab::Timer => self.view_timer(),
            ClockTab::Stopwatch => self.view_stopwatch(),
        };
        let mut col = column![head];
        if let Some(e) = &c.error {
            col = col.push(container(text(format!("Couldn't reach the alarm service: {e}")).size(13.0).color(p.danger)).padding([0, 20]));
        }
        let body = enzui_widgets::scroll_edge::enz_scroll_edge(container(body).padding(Padding::ZERO.top(4.0)).height(Length::Fill), 0.0, c.error.is_none());
        col = col.push(body).push(self.clock_tabs());
        container(col)
            .padding(Padding { top: if settings_app::settings_mode() { 0.0 } else { self.status_bar_h() }, ..Padding::ZERO })
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(p.background)), ..Default::default() })
            .into()
    }

    /// Bottom navigation (phone apps keep their sections in thumb reach): Phone's floating capsule
    fn clock_tabs(&self) -> Element<'_, Message> {
        let cur = self.clock.tab;
        let tab = |icon: &'static str, label: &'static str, t: ClockTab| (icon, label, cur == t, Message::Clock(ClockMsg::Tab(t)));
        container(self.floating_tabs(
            vec![
                tab("alarm-clock", "Alarms", ClockTab::Alarms),
                tab("globe", "World", ClockTab::World),
                tab("hourglass", "Timer", ClockTab::Timer),
                tab("timer", "Stopwatch", ClockTab::Stopwatch),
            ],
            340.0,
        ))
        .padding(Padding { top: 6.0, right: 0.0, bottom: NAV_BAR_H + 4.0, left: 0.0 })
        .width(Length::Fill)
        .center_x(Length::Fill)
        .into()
    }

    fn view_alarm_list(&self) -> Element<'_, Message> {
        let p = self.palette();
        let c = &self.clock;
        let alarms: Vec<&AlarmEntry> = c.alarms.iter().filter(|a| !a.is_timer()).collect();
        if alarms.is_empty() {
            return container(
                column![
                    enz_icon("alarm-clock").size(44.0).tint(p.text_subtle).into_element(),
                    text(if c.loaded { "No alarms" } else { "Loading…" }).size(18.0).color(p.text),
                    text("Tap + to set one. Alarms ring even when the phone is asleep or on silent.")
                        .size(13.5)
                        .color(p.text_muted)
                        .align_x(iced::alignment::Horizontal::Center),
                ]
                .spacing(10)
                .align_x(Alignment::Center)
                .width(Length::Fixed(280.0)),
            )
            .center_x(Length::Fill)
            .padding(Padding { top: 90.0, ..Padding::ZERO })
            .into();
        }
        let h24 = self.hw.time_24h;
        let mut list = column![].spacing(10).width(Length::Fill);
        // alarms ring on the alarm stream: at zero they'd ring silently (Android's Clock warns too)
        if self.hw.alarm_volume <= 0 && alarms.iter().any(|a| a.enabled) {
            let warn = p.danger;
            list = list.push(
                container(
                    row![
                        enz_icon("volume-x").size(18.0).tint(warn).into_element(),
                        text("Alarm volume is off: alarms will be silent. Turn it up in Settings → Sound.")
                            .size(13.5)
                            .color(p.text)
                            .width(Length::Fill),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([10, 14])
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.14, ..warn })),
                    border: Border { radius: 16.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        if let Some(next) = alarms.iter().filter(|a| a.enabled && a.next_ms > 0).map(|a| a.next_ms).min() {
            list = list.push(container(text(format!("Next alarm {}", self.until(next))).size(14.0).color(p.text_muted)).padding([0, 6]));
        }
        for a in alarms {
            let ink = if a.enabled { p.text } else { p.text_muted };
            let time = home::fmt_time(a.hour, a.minute, h24);
            let ampm = if h24 { "" } else if a.hour < 12 { "AM" } else { "PM" };
            let mut sub = if a.enabled && a.snooze_ms > now_ms() {
                format!("Snoozed until {}", scheduled_time(a.snooze_ms, self.utc_offset_sec(), h24))
            } else {
                days_text(a.days)
            };
            if !a.label.is_empty() {
                sub = format!("{} · {sub}", a.label);
            }
            let surface = p.surface_elevated;
            let pressed = p.surface_hover;
            let card = button(
                row![
                    column![
                        row![
                            text(time).size(40.0).color(ink).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }),
                            text(ampm).size(15.0).color(p.text_muted),
                        ]
                        .spacing(4)
                        .align_y(Alignment::End),
                        text(sub).size(13.5).color(p.text_muted),
                    ]
                    .spacing(0)
                    .width(Length::Fill),
                    enzui_widgets::toggle::enz_toggle(a.enabled, "", {
                        let id = a.id;
                        move |on| Message::Clock(ClockMsg::Enable(id, on))
                    })
                    .into_element(),
                ]
                .align_y(Alignment::Center),
            )
            .on_press(Message::Clock(ClockMsg::Edit(a.clone())))
            .padding([12, 18])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pressed } else { surface })),
                border: Border { radius: 22.0.into(), ..Default::default() },
                ..Default::default()
            });
            list = list.push(card);
        }
        mobile_scroll(container(list).padding(Padding { top: 0.0, right: 16.0, bottom: 16.0, left: 16.0 })).height(Length::Fill).into()
    }

    fn view_alarm_editor<'a>(&'a self, e: &'a AlarmEntry) -> Element<'a, Message> {
        let discard = self.clock.discard;
        let p = self.palette();
        let h24 = self.hw.time_24h;
        let step = |icon: &'static str, msg: ClockMsg| -> Element<'a, Message> {
            let ink = p.text;
            let pressed = p.surface_selected;
            button(container(enz_icon(icon).size(26.0).tint(ink).into_element()).center_x(Length::Fixed(84.0)).center_y(Length::Fixed(48.0)))
                .on_press(Message::Clock(msg))
                .padding(0)
                .style(move |_, st| button::Style {
                    background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                    border: Border { radius: 24.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let shown = |hour: u32| match hour % 24 {
            h if h24 => h,
            h if h % 12 == 0 => 12,
            h => h % 12,
        };
        let picker = self.clock.picker;
        let still = self.config.reduce_motion;
        let digits = |v: [u32; 3], which: Picker| -> Element<'a, Message> {
            let on = picker == Some(which);
            let ink = if on { p.accent } else { p.text };
            let wash = Color { a: if on { 0.14 } else { 0.0 }, ..p.accent };
            let label = |v: u32| {
                container(text(format!("{v:02}")).size(72.0).color(ink).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }))
                    .center_x(Length::Fixed(110.0))
                    .into()
            };
            container(
                number_wheel(v.map(label), move |steps| Message::Clock(ClockMsg::Turn(which, steps)))
                    .on_tap(Message::Clock(ClockMsg::Pick(Some(which))))
                    .still(still),
            )
            .style(move |_| container::Style {
                background: Some(Background::Color(wash)),
                border: Border { radius: 20.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let mut clock = row![
            column![step("chevron-up", ClockMsg::Hour(1)), digits([shown(e.hour + 23), shown(e.hour), shown(e.hour + 1)], Picker::Hour), step("chevron-down", ClockMsg::Hour(-1))].align_x(Alignment::Center),
            text(":").size(64.0).color(p.text_muted),
            column![step("chevron-up", ClockMsg::Minute(1)), digits([(e.minute + 59) % 60, e.minute, (e.minute + 1) % 60], Picker::Minute), step("chevron-down", ClockMsg::Minute(-1))].align_x(Alignment::Center),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if !h24 {
            clock = clock.push(
                enz_button(if e.hour < 12 { "AM" } else { "PM" }, Message::Clock(ClockMsg::Hour(12)))
                    .kind(ButtonKind::Secondary)
                    .into_element(),
            );
        }
        let chip = |label: String, on: bool, msg: ClockMsg| -> Element<'a, Message> {
            let (bg, ink) = if on { (p.accent, on_accent(&p)) } else { (p.surface_elevated, p.text) };
            button(container(text(label).size(14.0).color(ink)).center_x(Length::Fill).center_y(Length::Fixed(40.0)))
                .on_press(Message::Clock(msg))
                .padding(0)
                .width(Length::Fill)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 20.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let mut minutes = row![].spacing(8);
        for m in [0u32, 15, 30, 45] {
            minutes = minutes.push(chip(format!(":{m:02}"), e.minute == m, ClockMsg::SetMinute(m)));
        }
        let mut days = row![].spacing(6);
        for (i, l) in DAY_LETTERS.iter().enumerate() {
            days = days.push(chip((*l).to_owned(), e.days & (1 << i) != 0, ClockMsg::Day(i as u8)));
        }
        let presets = row![
            chip("Weekdays".into(), e.days == 0x1f, ClockMsg::Days(0x1f)),
            chip("Weekends".into(), e.days == 0x60, ClockMsg::Days(0x60)),
            chip("Every day".into(), e.days == 0x7f, ClockMsg::Days(0x7f)),
        ]
        .spacing(8);
        let label = text_input("Label", &e.label)
            .on_input(|s| Message::Clock(ClockMsg::Label(s)))
            .size(16.0)
            .padding([14, 18])
            .style(move |_, _| text_input::Style {
                background: Background::Color(p.surface_elevated),
                border: Border { radius: 22.0.into(), ..Default::default() },
                icon: p.text_muted,
                placeholder: p.text_muted,
                value: p.text,
                selection: Color { a: 0.35, ..p.accent },
            });
        let head = row![
            enz_bar_icon_btn("x", Message::SettingsKeyBack, &p),
            text(if e.id == 0 { "New alarm" } else { "Edit alarm" }).size(20.0).color(p.text).width(Length::Fill),
            {
                let (a, ink) = (p.accent, on_accent(&p));
                button(container(text("Save").size(16.0).color(ink)).padding([8, 20]))
                    .on_press(Message::Clock(ClockMsg::Save))
                    .padding(0)
                    .style(move |_, st| button::Style {
                        background: Some(Background::Color(if matches!(st, button::Status::Pressed) { Color { a: 0.8, ..a } } else { a })),
                        border: Border { radius: 20.0.into(), ..Default::default() },
                        ..Default::default()
                    })
            },
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        // the quick grid under the clock: 24 hours (12 + AM/PM in 12-hour time), or minutes by 5
        let grid: Option<Element<'a, Message>> = picker.map(|which| {
            let cell = |label: String, on: bool, msg: ClockMsg| -> Element<'a, Message> {
                let (bg, ink) = if on { (p.accent, on_accent(&p)) } else { (p.surface_elevated, p.text) };
                button(container(text(label).size(17.0).color(ink)).center_x(Length::Fill).center_y(Length::Fixed(46.0)))
                    .on_press(Message::Clock(msg))
                    .padding(0)
                    .width(Length::Fill)
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            let values: Vec<(String, bool, ClockMsg)> = match which {
                Picker::Hour if h24 => (0..24).map(|h| (format!("{h:02}"), e.hour == h, ClockMsg::SetHour(h))).collect(),
                Picker::Hour => {
                    let pm = e.hour >= 12;
                    (1..=12u32)
                        .map(|h| {
                            let h24v = (h % 12) + if pm { 12 } else { 0 };
                            (h.to_string(), e.hour == h24v, ClockMsg::SetHour(h24v))
                        })
                        .collect()
                }
                Picker::Minute => (0..12).map(|i| (format!(":{:02}", i * 5), e.minute == i * 5, ClockMsg::SetMinute(i * 5))).collect(),
            };
            let mut g = column![].spacing(8);
            for chunk in values.chunks(if which == Picker::Hour && h24 { 6 } else { 4 }) {
                let mut r = row![].spacing(8);
                for (label, on, msg) in chunk.iter().cloned() {
                    r = r.push(cell(label, on, msg));
                }
                g = g.push(r);
            }
            container(g)
                .padding(12)
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.5, ..p.surface_elevated })),
                    border: Border { radius: 22.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        });
        let mut col = column![head, container(clock).center_x(Length::Fill).padding([10, 0]), label].spacing(12).width(Length::Fill);
        if let Some(g) = grid {
            col = col.push(g);
        }
        if picker != Some(Picker::Minute) {
            col = col.push(text("Minutes").size(13.0).color(p.text_muted)).push(minutes);
        }
        let mut col = col.extend([
            text(format!("Repeat · {}", days_text(e.days))).size(13.0).color(p.text_muted).into(),
            days.into(),
            presets.into(),
        ]);
        if e.id != 0 {
            // a full-width, finger-sized button (a text link was a small target)
            let danger = p.danger;
            col = col.push(Space::new().height(Length::Fixed(6.0))).push(
                button(
                    container(
                        row![enz_icon("trash-2").size(18.0).tint(danger).into_element(), text("Delete alarm").size(16.0).color(danger)]
                            .spacing(8)
                            .align_y(Alignment::Center),
                    )
                    .center_x(Length::Fill)
                    .center_y(Length::Fixed(50.0)),
                )
                .on_press(Message::Clock(ClockMsg::Delete(e.id)))
                .padding(0)
                .width(Length::Fill)
                .style(move |_, st| button::Style {
                    background: Some(Background::Color(Color { a: if matches!(st, button::Status::Pressed) { 0.22 } else { 0.12 }, ..danger })),
                    border: Border { radius: 25.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        let page: Element<'_, Message> = container(mobile_scroll(container(col).padding(Padding { top: 0.0, right: 18.0, bottom: NAV_BAR_H + 20.0, left: 18.0 })))
            .padding(Padding { top: if settings_app::settings_mode() { 10.0 } else { self.status_bar_h() + 10.0 }, ..Padding::ZERO })
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(p.background)), ..Default::default() })
            .into();
        crate::discard_card::discard_card(page, discard, "Discard alarm changes?", "If you leave without saving, your changes will be lost.", Message::Clock(ClockMsg::CloseEdit))
    }

    fn view_world(&self) -> Element<'_, Message> {
        let p = self.palette();
        let c = &self.clock;
        let h24 = self.hw.time_24h;
        let local_off = self.utc_offset_sec();
        let mut list = column![].spacing(10).width(Length::Fill);
        let now = home::local_now(local_off);
        list = list.push(
            container(
                column![
                    text(home::fmt_time(now.hour, now.minute, h24)).size(64.0).color(p.text).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }),
                    text(format!("{} {} {}, here", home::WEEKDAYS_LONG[now.weekday], &home::MONTHS_LONG[now.month as usize - 1][..3], now.day)).size(14.0).color(p.text_muted),
                ]
                .spacing(0)
                .align_x(Alignment::Center),
            )
            .center_x(Length::Fill)
            .padding(Padding { top: 6.0, right: 0.0, bottom: 14.0, left: 0.0 }),
        );
        if c.adding_city {
            let mut pick = column![].spacing(2);
            for (i, (name, _, _)) in WORLD.iter().enumerate() {
                if c.cities.contains(&i) {
                    continue;
                }
                let t = home::local_now(city_offset(i));
                pick = pick.push(self.hub_row(name, home::fmt_time(t.hour, t.minute, h24), "globe", 0, Message::Clock(ClockMsg::AddCity(Some(i)))));
            }
            list = list.push(self.hub_group(vec![pick.into()]));
        } else if c.cities.is_empty() {
            list = list.push(container(text("Tap + to add a city").size(14.0).color(p.text_muted)).center_x(Length::Fill));
        }
        // indexes come from settings.json: ignore any that aren't cities (an edited / older file)
        for &i in c.cities.iter().filter(|i| **i < WORLD.len()) {
            let off = city_offset(i);
            let t = home::local_now(off);
            let diff_min = (off - local_off) / 60;
            let diff = match diff_min {
                0 => "Same time".to_owned(),
                d if d % 60 == 0 => format!("{:+} h", d / 60),
                d => format!("{:+}:{:02} h", d / 60, (d % 60).abs()),
            };
            let day = match t.days - now.days {
                1 => " · Tomorrow",
                -1 => " · Yesterday",
                _ => "",
            };
            let surface = p.surface_elevated;
            list = list.push(
                container(
                    row![
                        column![text(WORLD[i].0).size(18.0).color(p.text), text(format!("{diff}{day}")).size(13.0).color(p.text_muted)].width(Length::Fill),
                        text(home::fmt_time(t.hour, t.minute, h24)).size(34.0).color(p.text).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }),
                        button(enz_icon("x").size(14.0).tint(p.text_muted).into_element())
                            .on_press(Message::Clock(ClockMsg::RemoveCity(i)))
                            .padding(10)
                            .style(|_, _| button::Style { background: None, ..Default::default() }),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([12, 18])
                .style(move |_| container::Style {
                    background: Some(Background::Color(surface)),
                    border: Border { radius: 22.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        mobile_scroll(container(list).padding(Padding { top: 0.0, right: 16.0, bottom: 16.0, left: 16.0 })).height(Length::Fill).into()
    }

    fn view_timer(&self) -> Element<'_, Message> {
        let p = self.palette();
        let c = &self.clock;
        let mut col = column![].spacing(14).width(Length::Fill).align_x(Alignment::Center);
        // running timers
        let now = now_ms();
        for t in c.alarms.iter().filter(|a| a.is_timer() && a.enabled) {
            let left = Duration::from_millis((t.at - now).max(0) as u64);
            let total = t.length_s.max(1) as f32;
            let frac = (left.as_secs_f32() / total).clamp(0.0, 1.0);
            let surface = p.surface_elevated;
            let accent = p.accent;
            let track = Color { a: 0.18, ..p.text };
            col = col.push(
                container(
                    column![
                        row![
                            text(fmt_hms(left + Duration::from_millis(999), false)).size(48.0).color(p.text).width(Length::Fill)
                                .font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }),
                            enz_button("Cancel", Message::Clock(ClockMsg::TimerCancel(t.id))).kind(ButtonKind::Secondary).into_element(),
                        ]
                        .align_y(Alignment::Center),
                        // progress
                        container(container(Space::new()).width(Length::FillPortion(((frac * 1000.0) as u16).max(1))).height(Length::Fixed(6.0)).style(move |_| container::Style {
                            background: Some(Background::Color(accent)),
                            border: Border { radius: 3.0.into(), ..Default::default() },
                            ..Default::default()
                        }))
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(track)),
                            border: Border { radius: 3.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                        text(format!("{} timer · rings even if the phone sleeps", fmt_hms(Duration::from_secs(t.length_s as u64), false))).size(13.0).color(p.text_muted),
                    ]
                    .spacing(10),
                )
                .padding([16, 20])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(surface)),
                    border: Border { radius: 24.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        // set a new one
        let (m, s) = c.timer_set;
        let step = |icon: &'static str, msg: ClockMsg| -> Element<'_, Message> {
            let pressed = p.surface_selected;
            button(container(enz_icon(icon).size(26.0).tint(p.text).into_element()).center_x(Length::Fixed(84.0)).center_y(Length::Fixed(44.0)))
                .on_press(Message::Clock(msg))
                .padding(0)
                .style(move |_, st| button::Style {
                    background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                    border: Border { radius: 22.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let still = self.config.reduce_motion;
        // (nothing before 0 minutes)
        let big = |v: [Option<u32>; 3], which: Picker| -> Element<'_, Message> {
            let label = |v: Option<u32>| {
                container(text(v.map_or_else(String::new, |v| format!("{v:02}"))).size(64.0).color(p.text).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }))
                    .center_x(Length::Fixed(110.0))
                    .into()
            };
            number_wheel(v.map(label), move |steps| Message::Clock(ClockMsg::TimerTurn(which, steps)))
                .room(v[0].is_some(), v[2].is_some())
                .still(still)
                .into()
        };
        col = col.push(
            row![
                column![step("chevron-up", ClockMsg::TimerAdjust(1, 0)), big([m.checked_sub(1), Some(m), (m < 599).then_some(m + 1)], Picker::Hour), text("min").size(13.0).color(p.text_muted), step("chevron-down", ClockMsg::TimerAdjust(-1, 0))].align_x(Alignment::Center),
                text(":").size(56.0).color(p.text_muted),
                column![step("chevron-up", ClockMsg::TimerAdjust(0, 5)), big([Some((s + 55) % 60), Some(s), Some((s + 5) % 60)], Picker::Minute), text("sec").size(13.0).color(p.text_muted), step("chevron-down", ClockMsg::TimerAdjust(0, -5))].align_x(Alignment::Center),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
        let surface = p.surface_elevated;
        let preset = |label: &'static str, secs: u32| -> Element<'_, Message> {
            let on = c.timer_set == (secs / 60, secs % 60);
            let (bg, ink) = if on { (p.accent, on_accent(&p)) } else { (surface, p.text) };
            button(container(text(label).size(15.0).color(ink)).center_x(Length::Fill).center_y(Length::Fixed(44.0)))
                .on_press(Message::Clock(ClockMsg::TimerPreset(secs)))
                .padding(0)
                .width(Length::Fill)
                .style(move |_, _| button::Style { background: Some(Background::Color(bg)), border: Border { radius: 22.0.into(), ..Default::default() }, ..Default::default() })
                .into()
        };
        col = col.push(row![preset("1 min", 60), preset("3 min", 180), preset("5 min", 300)].spacing(8));
        col = col.push(row![preset("10 min", 600), preset("15 min", 900), preset("30 min", 1800)].spacing(8));
        let can = m > 0 || s > 0;
        col = col.push(Space::new().height(Length::Fixed(4.0))).push(
            button(container(text("Start").size(18.0).color(on_accent(&p))).center_x(Length::Fixed(200.0)).center_y(Length::Fixed(56.0)))
                .on_press_maybe(can.then_some(Message::Clock(ClockMsg::TimerStart)))
                .padding(0)
                .style({
                    let a = p.accent;
                    move |_, st| button::Style {
                        background: Some(Background::Color(if matches!(st, button::Status::Disabled) { Color { a: 0.35, ..a } } else { a })),
                        border: Border { radius: 28.0.into(), ..Default::default() },
                        ..Default::default()
                    }
                }),
        );
        mobile_scroll(container(col).padding(Padding { top: 0.0, right: 16.0, bottom: 20.0, left: 16.0 })).height(Length::Fill).into()
    }

    fn view_stopwatch(&self) -> Element<'_, Message> {
        let p = self.palette();
        let sw = &self.clock.stopwatch;
        let running = sw.since.is_some();
        let e = sw.elapsed();
        let round = |label: &'static str, msg: Option<ClockMsg>, primary: bool| -> Element<'_, Message> {
            let (bg, ink) = if primary { if running { (p.danger, Color::WHITE) } else { (p.accent, on_accent(&p)) } } else { (p.surface_elevated, p.text) };
            button(container(text(label).size(17.0).color(ink)).center_x(Length::Fixed(88.0)).center_y(Length::Fixed(88.0)))
                .on_press_maybe(msg.map(Message::Clock))
                .padding(0)
                .style(move |_, st| button::Style {
                    background: Some(Background::Color(if matches!(st, button::Status::Disabled) { Color { a: 0.4, ..bg } } else { bg })),
                    border: Border { radius: 44.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let side = if running {
            round("Lap", Some(ClockMsg::SwLap), false)
        } else {
            round("Reset", (e > Duration::ZERO).then_some(ClockMsg::SwReset), false)
        };
        let mut laps = column![].spacing(0).width(Length::Fill);
        let n = sw.laps.len();
        for (k, at) in sw.laps.iter().enumerate().rev() {
            let prev = if k == 0 { Duration::ZERO } else { sw.laps[k - 1] };
            laps = laps.push(
                container(
                    row![
                        text(format!("Lap {}", k + 1)).size(15.0).color(p.text_muted).width(Length::Fill),
                        text(fmt_hms(*at - prev, true)).size(15.0).color(p.text),
                        text(fmt_hms(*at, true)).size(13.0).color(p.text_muted).width(Length::Fixed(100.0)).align_x(iced::alignment::Horizontal::Right),
                    ]
                    .spacing(10),
                )
                .padding([10, 20]),
            );
            if k + 1 < n {
                // newest first
            }
        }
        // each digit in its own fixed cell: the numbers don't wobble as they change
        let mut display = row![].align_y(Alignment::Center);
        for ch in fmt_hms(e, true).chars() {
            let w = if ch.is_ascii_digit() { 38.0 } else { 18.0 };
            display = display.push(
                container(text(ch.to_string()).size(64.0).color(p.text).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }))
                    .center_x(Length::Fixed(w)),
            );
        }
        column![
            container(display).center_x(Length::Fill).padding(Padding { top: 40.0, right: 0.0, bottom: 30.0, left: 0.0 }),
            container(
                row![side, Space::new().width(Length::Fill), round(if running { "Stop" } else { "Start" }, Some(ClockMsg::SwStartStop), true)]
                    .align_y(Alignment::Center),
            )
            .padding([0, 36]),
            mobile_scroll(laps).height(Length::Fill),
        ]
        .spacing(10)
        .into()
    }

    /// The ringing screen (shell, over the lock screen)
    pub(crate) fn view_alarm_ringing<'a>(&'a self, a: &'a AlarmEntry) -> Element<'a, Message> {
        let now = home::local_now(self.utc_offset_sec());
        let h24 = self.hw.time_24h;
        let white = Color::WHITE;
        let soft = Color::from_rgba(1.0, 1.0, 1.0, 0.72);
        let label = if a.is_timer() { "Time's up".to_owned() } else if a.label.is_empty() { "Alarm".to_owned() } else { a.label.clone() };
        let snooze: Element<'a, Message> = if a.is_timer() {
            Space::new().height(Length::Fixed(56.0)).into()
        } else {
            button(container(text("Snooze 10 min").size(17.0).color(white)).center_x(Length::Fixed(220.0)).center_y(Length::Fixed(56.0)))
                .on_press(Message::Clock(ClockMsg::Snooze))
                .padding(0)
                .style(|_, st| button::Style {
                    background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, if matches!(st, button::Status::Pressed) { 0.28 } else { 0.16 }))),
                    border: Border { radius: 28.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let stop = button(container(text("Stop").size(22.0).color(Color::from_rgb(0.10, 0.10, 0.12))).center_x(Length::Fixed(132.0)).center_y(Length::Fixed(132.0)))
            .on_press(Message::Clock(ClockMsg::Stop))
            .padding(0)
            .style(|_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Pressed) { Color::from_rgb(0.85, 0.85, 0.88) } else { Color::WHITE })),
                border: Border { radius: 66.0.into(), ..Default::default() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.35), offset: Vector::new(0.0, 8.0), blur_radius: 24.0 },
                ..Default::default()
            });
        container(
            column![
                Space::new().height(Length::FillPortion(2)),
                enz_icon(if a.is_timer() { "hourglass" } else { "alarm-clock" }).size(30.0).tint(soft).into_element(),
                text(label).size(22.0).color(soft),
                text(home::fmt_time(now.hour, now.minute, h24)).size(96.0).color(white).font(iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT }),
                text(format!("{} {} {}", home::WEEKDAYS_LONG[now.weekday], &home::MONTHS_LONG[now.month as usize - 1][..3], now.day)).size(16.0).color(soft),
                Space::new().height(Length::FillPortion(3)),
                stop,
                Space::new().height(Length::Fixed(28.0)),
                snooze,
                Space::new().height(Length::Fixed(NAV_BAR_H + 40.0)),
            ]
            .spacing(8)
            .align_x(Alignment::Center)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Gradient(Gradient::Linear(
                Linear::new(Radians(std::f32::consts::PI))
                    .add_stop(0.0, Color::from_rgb(0.10, 0.13, 0.28))
                    .add_stop(1.0, Color::from_rgb(0.30, 0.16, 0.36)),
            ))),
            ..Default::default()
        })
        .into()
    }
}
