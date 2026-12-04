//! Home Screen widgets: clock, weather and calendar widgets

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn widget_clock<'a>(&'a self, w: &WidgetInstance, s: Size, ink: Ink) -> Element<'a, Message> {
        let now = self.local();
        let o = &w.opts;
        let analog = |d: f32| -> Element<'a, Message> {
            canvas(AnalogClock {
                hour: now.hour,
                minute: now.minute,
                // No seconds hand: whole minutes only, so the Home Screen redraws once a minute
                // (each full-screen commit costs the compositor a buffer copy + re-imports)
                second: 0,
                face: Color { a: 0.10, ..ink.text },
                ink: ink.text,
                muted: ink.muted,
                accent: ink.accent,
                show_seconds: false,
            })
            .width(Length::Fixed(d))
            .height(Length::Fixed(d))
            .into()
        };
        let time = home::fmt_time(now.hour, now.minute, o.h24);
        let ampm = if o.h24 { "" } else if now.hour < 12 { "AM" } else { "PM" };
        let weekday = home::WEEKDAYS_LONG[now.weekday];
        let month = home::MONTHS_LONG[now.month as usize - 1];
        let world = o.world_city.and_then(|ci| {
            let (name, _, _) = home::CITIES.get(ci)?;
            let off = *home::CITY_UTC_OFFSET.get(ci)?;
            let t = home::local_now((off * 3600.0) as i64);
            Some((*name, home::fmt_time(t.hour, t.minute, o.h24)))
        });
        // The time in the rounded clock face, as big as `width` allows (never clipped)
        let big_time = |max: f32, width: f32| -> Element<'a, Message> {
            let room = width - if ampm.is_empty() { 0.0 } else { 24.0 };
            let size = (room / hero_ems(&time)).min(max);
            row![hero(time.clone(), size, ink.text), text(ampm).size(12.5).color(ink.muted)]
                .spacing(3)
                .align_y(Alignment::End)
                .into()
        };
        let world_line = |w: Option<(&'static str, String)>| -> Option<Element<'a, Message>> {
            let (name, t) = w?;
            Some(
                row![
                    enz_icon("globe").size(13.0).tint(ink.muted).into_element(),
                    one_line(format!("{name}  {t}"), 13.0, ink.muted),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into(),
            )
        };
        match w.size {
            WidgetSize::Small => {
                if o.analog {
                    container(analog(s.width.min(s.height)))
                        .center_x(Length::Fill)
                        .center_y(Length::Fill)
                        .into()
                } else {
                    column![
                        eyebrow(None, weekday, ink.accent),
                        Space::new().height(Length::Fill),
                        big_time(46.0, s.width),
                        Space::new().height(Length::Fixed(6.0)),
                        one_line(format!("{} {}", &month[..3], now.day), 13.5, ink.muted),
                    ]
                    .into()
                }
            }
            WidgetSize::Medium => {
                let date = one_line(format!("{month} {}, {}", now.day, now.year), 13.5, ink.muted);
                if o.analog {
                    let d = s.height;
                    let mut info = column![
                        eyebrow(None, weekday, ink.accent),
                        Space::new().height(Length::Fixed(6.0)),
                        big_time(48.0, s.width - d - 18.0),
                        Space::new().height(Length::Fixed(6.0)),
                        date,
                    ];
                    if let Some(l) = world_line(world) {
                        info = info.push(Space::new().height(Length::Fixed(4.0))).push(l);
                    }
                    row![analog(d), Space::new().width(Length::Fixed(18.0)), info.width(Length::Fill)]
                        .align_y(Alignment::Center)
                        .into()
                } else {
                    // Digital: time on the left, a small live analog face balances the right side
                    let d = (s.height * 0.9).min(s.width * 0.36);
                    let mut info = column![
                        eyebrow(None, weekday, ink.accent),
                        Space::new().height(Length::Fixed(6.0)),
                        big_time(58.0, s.width - d - 12.0),
                        Space::new().height(Length::Fixed(6.0)),
                        date,
                    ];
                    if let Some(l) = world_line(world) {
                        info = info.push(Space::new().height(Length::Fixed(4.0))).push(l);
                    }
                    row![
                        container(info.width(Length::Fill)).width(Length::Fill).center_y(Length::Fill),
                        container(analog(d)).height(Length::Fill).center_y(Length::Fill),
                    ]
                    .align_y(Alignment::Center)
                    .into()
                }
            }
            WidgetSize::Large => {
                let mut right = column![
                    text(format!("{month} {}", now.day)).size(15.0).color(ink.text),
                    text(now.year.to_string()).size(13.5).color(ink.muted),
                ]
                .spacing(2)
                .align_x(Alignment::End);
                if let Some(l) = world_line(world) {
                    right = right.push(Space::new().height(Length::Fixed(4.0))).push(l);
                }
                column![
                    container(analog((s.height * 0.6).min(s.width)))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                    Space::new().height(Length::Fill),
                    row![
                        column![
                            eyebrow(None, weekday, ink.accent),
                            Space::new().height(Length::Fixed(6.0)),
                            big_time(64.0, s.width * 0.6),
                        ],
                        Space::new().width(Length::Fill),
                        right,
                    ]
                    .align_y(Alignment::End),
                ]
                .into()
            }
        }
    }

    pub(crate) fn widget_weather<'a>(&'a self, w: &WidgetInstance, _s: Size, ink: Ink) -> Element<'a, Message> {
        let o = &w.opts;
        let place = home::widget_place(o);
        let city = place.name.clone();
        let key = place.key();
        let place = row![
            text(city).size(14.0).font(crate::lock_fonts::font(Weight::Semibold)).color(ink.text).wrapping(Wrapping::None),
            enz_icon("navigation").size(10.0).tint(ink.text).into_element(),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let Some(data) = self.weather.get(&key).filter(|d| d.fetched.is_some()) else {
            return column![
                place,
                Space::new().height(Length::Fill),
                enz_icon("cloud").size(28.0).tint(ink.muted).into_element(),
                text(if self.weather_pending.contains(&key) { "Updating…" } else { "Weather unavailable" })
                    .size(12.5)
                    .color(ink.muted),
            ]
            .spacing(4)
            .into();
        };
        let t = |c: f32| home::fmt_temp(c, o.fahrenheit);
        let big = match w.size {
            WidgetSize::Small => 46.0,
            WidgetSize::Medium => 42.0,
            WidgetSize::Large => 52.0,
        };
        let header = column![place, Space::new().height(Length::Fixed(4.0)), hero(t(data.temp_c), big, ink.text)];
        let cond_icon = || enz_icon(home::weather_icon(data.code, data.is_day)).size(22.0).tint(ink.text).into_element();
        let hilo = || one_line(format!("H:{}  L:{}", t(data.hi_c), t(data.lo_c)), 13.0, ink.muted);
        let hourly = || -> Element<'a, Message> {
            let mut r = row![].width(Length::Fill);
            for (label, temp, code) in data.hourly.iter().take(6) {
                r = r.push(
                    column![
                        text(label.clone()).size(12.0).color(ink.muted),
                        enz_icon(home::weather_icon(*code, home::hour_is_day(label))).size(18.0).tint(ink.text).into_element(),
                        text(t(*temp)).size(14.0).font(crate::lock_fonts::font(Weight::Medium)).color(ink.text),
                    ]
                    .spacing(if w.size == WidgetSize::Medium { 3 } else { 6 })
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
                );
            }
            r.into()
        };
        let side = || {
            column![
                cond_icon(),
                Space::new().height(Length::Fixed(4.0)),
                text(home::weather_text(data.code)).size(13.5).color(ink.text),
                text(format!("H:{}  L:{}", t(data.hi_c), t(data.lo_c))).size(13.0).color(ink.muted),
            ]
            .align_x(Alignment::End)
        };
        match w.size {
            WidgetSize::Small => column![
                header,
                Space::new().height(Length::Fill),
                cond_icon(),
                Space::new().height(Length::Fixed(4.0)),
                one_line(home::weather_text(data.code), 13.0, ink.text),
                hilo(),
            ]
            .into(),
            WidgetSize::Medium => column![
                row![header, Space::new().width(Length::Fill), side()],
                Space::new().height(Length::Fill),
                hourly(),
            ]
            .into(),
            WidgetSize::Large => {
                // ten-day style rows: low, a bar spanning the day's range on the week's scale, high
                let days: Vec<_> = data.daily.iter().take(5).collect();
                let wk_lo = days.iter().map(|d| d.2).fold(f32::MAX, f32::min);
                let wk_hi = days.iter().map(|d| d.1).fold(f32::MIN, f32::max);
                let span = (wk_hi - wk_lo).max(1.0);
                let mut list = column![].spacing(2);
                for (i, (label, hi, lo, code)) in days.iter().enumerate() {
                    let a = (((lo - wk_lo) / span) * 100.0).round().clamp(0.0, 96.0) as u16;
                    let b = ((((hi - lo) / span) * 100.0).round() as u16).clamp(6, 100 - a);
                    let c = 100u16.saturating_sub(a + b);
                    let (c0, c1) = (home::temp_color(*lo), home::temp_color(*hi));
                    let mut bar = row![];
                    if a > 0 {
                        bar = bar.push(Space::new().width(Length::FillPortion(a)));
                    }
                    bar = bar.push(
                        container(Space::new())
                            .width(Length::FillPortion(b))
                            .height(Length::Fixed(5.0))
                            .style(move |_| container::Style {
                                background: Some(Background::Gradient(Gradient::Linear(
                                    Linear::new(Radians(std::f32::consts::FRAC_PI_2)).add_stop(0.0, c0).add_stop(1.0, c1),
                                ))),
                                border: Border { radius: 3.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    );
                    if c > 0 {
                        bar = bar.push(Space::new().width(Length::FillPortion(c)));
                    }
                    let track = ink.track;
                    let bar = container(bar).width(Length::Fill).style(move |_| container::Style {
                        background: Some(Background::Color(track)),
                        border: Border { radius: 3.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                    let name = if i == 0 { "Today".to_owned() } else { label.clone() };
                    list = list.push(
                        row![
                            text(name).size(14.0).color(ink.text).width(Length::Fixed(56.0)),
                            container(enz_icon(home::weather_icon(*code, true)).size(17.0).tint(ink.text).into_element())
                                .width(Length::Fixed(30.0)),
                            text(t(*lo)).size(14.0).color(ink.muted).width(Length::Fixed(36.0)).align_x(Alignment::End),
                            Space::new().width(Length::Fixed(10.0)),
                            bar,
                            Space::new().width(Length::Fixed(10.0)),
                            text(t(*hi)).size(14.0).color(ink.text).width(Length::Fixed(36.0)),
                        ]
                        .height(Length::Fixed(26.0))
                        .align_y(Alignment::Center),
                    );
                }
                column![
                    row![header, Space::new().width(Length::Fill), side()],
                    Space::new().height(Length::Fixed(14.0)),
                    hourly(),
                    Space::new().height(Length::Fill),
                    rule(ink.track),
                    Space::new().height(Length::Fill),
                    list,
                ]
                .into()
            }
        }
    }

    pub(crate) fn month_grid<'a>(&self, now: home::LocalNow, monday: bool, cell: f32, font: f32, ink: Ink) -> Element<'a, Message> {
        let first = home::days_from_civil(now.year, now.month, 1);
        let mut lead = home::weekday_index(first); // 0 = Mon
        if !monday {
            lead = (lead + 1) % 7;
        }
        let dim = home::days_in_month(now.year, now.month);
        let mut head = row![];
        let names = if monday {
            ["M", "T", "W", "T", "F", "S", "S"]
        } else {
            ["S", "M", "T", "W", "T", "F", "S"]
        };
        for n in names {
            head = head.push(
                container(text(n).size(font - 1.0).font(crate::lock_fonts::font(Weight::Semibold)).color(ink.muted))
                    .width(Length::Fixed(cell))
                    .height(Length::Fixed(cell))
                    .center_x(Length::Fixed(cell))
                    .center_y(Length::Fixed(cell)),
            );
        }
        let mut grid = column![head];
        let mut day = 1i64 - lead as i64;
        let accent = ink.accent;
        // on a white (tinted / sky) card the today dot is white, so its number takes the accent
        let on_today = if ink.coloured { self.palette().accent } else { self.palette().on_accent() };
        for _ in 0..6 {
            if day > dim as i64 {
                break;
            }
            let mut r = row![];
            for _ in 0..7 {
                let cell_el: Element<'a, Message> = if day >= 1 && day <= dim as i64 {
                    let today = day as u32 == now.day;
                    let past = (day as u32) < now.day;
                    let label = text(day.to_string())
                        .size(font)
                        .font(crate::lock_fonts::font(Weight::Medium))
                        .color(if today { on_today } else if past { ink.muted } else { ink.text });
                    container(label)
                        .width(Length::Fixed(cell))
                        .height(Length::Fixed(cell))
                        .center_x(Length::Fixed(cell))
                        .center_y(Length::Fixed(cell))
                        .style(move |_| container::Style {
                            background: if today { Some(Background::Color(accent)) } else { None },
                            border: Border { radius: (cell / 2.0).into(), ..Default::default() },
                            ..Default::default()
                        })
                        .into()
                } else {
                    Space::new().width(Length::Fixed(cell)).height(Length::Fixed(cell)).into()
                };
                r = r.push(cell_el);
                day += 1;
            }
            grid = grid.push(r);
        }
        grid.into()
    }

    /// Weeks (rows) the month grid needs, plus its heading row
    pub(crate) fn month_rows(now: home::LocalNow, monday: bool) -> usize {
        let mut lead = home::weekday_index(home::days_from_civil(now.year, now.month, 1));
        if !monday {
            lead = (lead + 1) % 7;
        }
        (lead as usize + home::days_in_month(now.year, now.month) as usize).div_ceil(7) + 1
    }

    pub(crate) fn widget_calendar<'a>(&'a self, w: &WidgetInstance, s: Size, ink: Ink) -> Element<'a, Message> {
        let now = self.local();
        let o = &w.opts;
        let weekday = home::WEEKDAYS_LONG[now.weekday];
        let month = home::MONTHS_LONG[now.month as usize - 1];
        let rows = Self::month_rows(now, o.week_monday) as f32;
        let events_line = self.calendar_today_line();
        let day_block = |events: String| {
            column![
                eyebrow(None, weekday, ink.accent),
                Space::new().height(Length::Fixed(4.0)),
                hero(now.day.to_string(), 54.0, ink.text),
                Space::new().height(Length::Fixed(2.0)),
                one_line(month, 13.5, ink.muted),
                Space::new().height(Length::Fill),
                one_line(events, 12.5, ink.muted),
            ]
        };
        match w.size {
            WidgetSize::Small => day_block(events_line).into(),
            WidgetSize::Medium => {
                let cell = (s.height / rows).floor().min(24.0);
                row![
                    container(day_block(events_line)).width(Length::Fixed((s.width - 7.0 * cell - 10.0).min(130.0))),
                    Space::new().width(Length::Fill),
                    container(self.month_grid(now, o.week_monday, cell, (cell * 0.6).clamp(10.0, 12.5), ink))
                        .height(Length::Fill)
                        .center_y(Length::Fill),
                ]
                .into()
            }
            WidgetSize::Large => {
                let cell = (s.width / 7.0).min((s.height - 58.0) / rows).floor();
                column![
                    row![
                        hero(month, 22.0, ink.accent),
                        Space::new().width(Length::Fill),
                        hero(now.year.to_string(), 22.0, ink.muted),
                    ]
                    .align_y(Alignment::Center),
                    Space::new().height(Length::Fill),
                    container(self.month_grid(now, o.week_monday, cell, (cell * 0.38).clamp(12.0, 15.0), ink))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                    Space::new().height(Length::Fill),
                    one_line(format!("{weekday} · {events_line}"), 13.0, ink.muted),
                ]
                .into()
            }
        }
    }
}
