//! Phone: Recents (by day, in inset cards), Contacts (search, A–Z) and Keypad, in the enzUI style
//! (Pixel Phone / iOS Phone layout: large title, avatars, a floating tab capsule).

use super::*;
use iced::widget::{Space, button, column, container, row, text};

/// A call-log line after folding repeats: (entry, how many in a row)
struct RecentGroup<'a> {
    call: &'a bridge::CallLogEntry,
    count: usize,
    day: i64,
}

const WEEKDAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// (month 1–12, day) of a day number since 1970-01-01 (H. Hinnant's civil_from_days)
fn month_day(days: i64) -> (usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m as usize, d)
}

/// What to call a caller: the contact's name, else the number, else why there is none
pub(crate) fn caller_label(c: &bridge::CallLogEntry) -> String {
    if !c.name.trim().is_empty() {
        return c.name.clone();
    }
    if !c.number.trim().is_empty() && !c.number.starts_with('-') {
        return c.number.clone();
    }
    match c.presentation {
        3 => "Unknown".to_owned(),
        4 => "Payphone".to_owned(),
        _ => "Private number".to_owned(),
    }
}

/// The caller can be called back (a number we know)
fn callable(c: &bridge::CallLogEntry) -> bool {
    !c.number.trim().is_empty() && !c.number.starts_with('-') && c.presentation == 1
}

impl PhoneShell {
    /// Local day number and "HH:MM" of a call-log time (ms since the epoch)
    fn call_day_time(&self, ms: &str) -> Option<(i64, String)> {
        let ms: i64 = ms.parse().ok()?;
        let local = ms / 1000 + self.utc_offset_sec();
        let secs = local.rem_euclid(86_400);
        Some((local.div_euclid(86_400), format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)))
    }

    fn today(&self) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        (now + self.utc_offset_sec()).div_euclid(86_400)
    }

    fn day_label(&self, day: i64) -> String {
        let today = self.today();
        match today - day {
            0 => "Today".to_owned(),
            1 => "Yesterday".to_owned(),
            2..=6 => WEEKDAYS[day.rem_euclid(7) as usize].to_owned(),
            _ => {
                let (m, d) = month_day(day);
                format!("{d} {}", MONTHS[m - 1])
            }
        }
    }

    /// A round avatar: the name's initial on the accent gradient; a person glyph for no name
    fn phone_avatar<'a>(&self, label: &str, known: bool, d: f32) -> Element<'a, Message> {
        let p = self.palette();
        let initial = label.chars().find(|c| c.is_alphabetic()).map(|c| c.to_uppercase().to_string());
        let (a, b) = (p.accent, p.accent_pressed);
        let inner: Element<'a, Message> = match initial.filter(|_| known) {
            Some(i) => text(i).size(d * 0.42).color(Color::WHITE).into(),
            None => enz_icon("user").size(d * 0.46).tint(p.text_muted).into_element(),
        };
        let plain = p.surface_selected;
        let lettered = known && initial_is_some(label);
        container(inner)
            .width(Length::Fixed(d))
            .height(Length::Fixed(d))
            .center_x(Length::Fixed(d))
            .center_y(Length::Fixed(d))
            .style(move |_| container::Style {
                background: Some(if lettered {
                    Background::Gradient(Gradient::Linear(Linear::new(Radians(2.4)).add_stop(0.0, a).add_stop(1.0, b)))
                } else {
                    Background::Color(plain)
                }),
                border: Border { radius: (d / 2.0).into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    /// An inset rounded card holding rows with hairlines between them (iOS 26 / Pixel lists)
    fn phone_card<'a>(&self, rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        let p = self.palette();
        let hair = Color { a: 0.08, ..p.text };
        let mut col = column![].width(Length::Fill);
        let n = rows.len();
        for (i, r) in rows.into_iter().enumerate() {
            col = col.push(r);
            if i + 1 < n {
                col = col.push(
                    container(
                        container(Space::new()).width(Length::Fill).height(Length::Fixed(1.0)).style(move |_| container::Style {
                            background: Some(Background::Color(hair)),
                            ..Default::default()
                        }),
                    )
                    .padding(Padding { left: 64.0, right: 14.0, ..Default::default() }),
                );
            }
        }
        let bg = p.surface;
        container(col)
            .padding([4, 0])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { radius: 22.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    fn section_label<'a>(&self, s: String) -> Element<'a, Message> {
        let p = self.palette();
        container(text(s).size(13.0).font(crate::lock_fonts::font(iced::font::Weight::Semibold)).color(p.text_muted))
            .padding(Padding { top: 14.0, bottom: 6.0, left: 6.0, right: 6.0 })
            .into()
    }

    /// A round call button (accent tint), or a placeholder of its size when there is no number
    fn call_circle<'a>(&self, number: &str, can: bool) -> Element<'a, Message> {
        let p = self.palette();
        if !can {
            return Space::new().width(Length::Fixed(38.0)).into();
        }
        let (soft, ink) = (p.accent_soft, p.accent);
        button(
            container(enz_icon("phone").size(16.0).tint(ink).into_element())
                .width(Length::Fixed(38.0))
                .height(Length::Fixed(38.0))
                .center_x(Length::Fixed(38.0))
                .center_y(Length::Fixed(38.0)),
        )
        .on_press(Message::PlaceCall(number.to_owned()))
        .padding(0)
        .style(move |_, st| button::Style {
            background: Some(Background::Color(if matches!(st, button::Status::Pressed) { Color { a: soft.a * 1.6, ..soft } } else { soft })),
            border: Border { radius: 19.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// The actions under an opened row: Call back and Copy number
    fn row_actions<'a>(&self, number: &str, detail: String) -> Element<'a, Message> {
        let p = self.palette();
        column![
            text(detail).size(12.5).color(p.text_muted),
            row![
                enz_button("Call", Message::PlaceCall(number.to_owned())).kind(ButtonKind::Accent).icon("phone").into_element(),
                enz_button("Copy number", Message::CopyNumber(number.to_owned())).kind(ButtonKind::Secondary).icon("copy").into_element(),
            ]
            .spacing(8),
        ]
        .spacing(8)
        .padding(Padding { left: 64.0, right: 14.0, bottom: 12.0, top: 0.0 })
        .into()
    }

    fn row_button<'a>(&self, content: Element<'a, Message>, key: String) -> Element<'a, Message> {
        let pressed = self.palette().overlay_pressed();
        let open = self.phone_expanded.as_deref() == Some(key.as_str());
        button(content)
            .on_press(Message::PhoneExpand(if open { None } else { Some(key) }))
            .padding([10, 14])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    fn view_phone_recents(&self) -> Element<'_, Message> {
        let p = self.palette();
        // fold repeats (same caller, same kind, same day, in a row): "Name (3)"
        let mut groups: Vec<RecentGroup> = Vec::new();
        for c in &self.call_log {
            if self.recents_missed_only && c.call_type != "Missed" {
                continue;
            }
            let day = self.call_day_time(&c.date).map(|d| d.0).unwrap_or(0);
            if let Some(g) = groups.last_mut()
                && g.day == day
                && g.call.call_type == c.call_type
                && caller_label(g.call) == caller_label(c)
                && g.call.number == c.number
            {
                g.count += 1;
                continue;
            }
            groups.push(RecentGroup { call: c, count: 1, day });
        }
        if groups.is_empty() {
            let (icon, title, sub) = if self.recents_missed_only {
                ("phone-missed", "No missed calls", "Calls you didn't answer show up here")
            } else {
                ("phone", "No recent calls", "Calls you make and receive show up here")
            };
            return container(
                column![
                    enz_icon(icon).size(40.0).tint(p.text_subtle).into_element(),
                    text(title).size(17.0).color(p.text),
                    text(sub).size(13.0).color(p.text_muted),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into();
        }
        let mut list = column![].width(Length::Fill);
        let mut i = 0;
        while i < groups.len() {
            let day = groups[i].day;
            let mut rows: Vec<Element<'_, Message>> = Vec::new();
            while i < groups.len() && groups[i].day == day {
                let g = &groups[i];
                let c = g.call;
                let missed = c.call_type == "Missed";
                // (the service fills an unsaved caller's name with the number)
                let known = !c.name.trim().is_empty() && c.name.trim() != c.number.trim();
                let label = caller_label(c);
                let app = (!c.app_package.is_empty()).then_some(c.app.as_str());
                let (glyph, kind) = match c.call_type.as_str() {
                    "Missed" => ("phone-missed", "Missed"),
                    "Outgoing" => ("phone-outgoing", "Outgoing"),
                    "Incoming" => ("phone-incoming", "Incoming"),
                    "Declined" | "Rejected" => ("phone-off", "Declined"),
                    "Blocked" => ("ban", "Blocked"),
                    "Voicemail" => ("voicemail", "Voicemail"),
                    _ => ("phone", "Call"),
                };
                let secs: u64 = c.duration.parse().unwrap_or(0);
                let time = self.call_day_time(&c.date).map(|d| d.1).unwrap_or_default();
                // an app's call reads as the app's: "WhatsApp · Missed"
                let kind = match app {
                    Some(a) => format!("{a} · {kind}"),
                    None => kind.to_owned(),
                };
                let mut sub = kind.clone();
                if app.is_none() && known && callable(c) {
                    sub = format!("{kind} · {}", c.number);
                } else if secs > 0 {
                    sub = format!("{kind} · {}:{:02}", secs / 60, secs % 60);
                }
                // screened, or a message the phone took: its transcript is under the call
                let screened = (app.is_none()).then(|| crate::call_screen::find(self.screened_calls(), &c.number, &c.date)).flatten();
                if let Some(s) = screened {
                    let tag = if s.spam {
                        "Spam"
                    } else if s.message {
                        "Message"
                    } else if !s.recording.is_empty() {
                        "Recorded"
                    } else {
                        "Screened"
                    };
                    sub = match s.lines.first() {
                        Some(first) => format!("{tag} · {first}"),
                        None => format!("{tag} · {sub}"),
                    };
                }
                let name_col = if missed && screened.is_none_or(|s| s.lines.is_empty()) { p.danger } else { p.text };
                let title: Element<'_, Message> = if g.count > 1 {
                    row![
                        text(label.clone()).size(15.5).color(name_col).wrapping(iced::widget::text::Wrapping::None),
                        text(format!("({})", g.count)).size(15.5).color(p.text_muted),
                    ]
                    .spacing(5)
                    .into()
                } else {
                    text(label.clone()).size(15.5).color(name_col).wrapping(iced::widget::text::Wrapping::None).into()
                };
                let line = row![
                    self.phone_avatar(&label, known, 40.0),
                    column![
                        title,
                        row![
                            enz_icon(glyph).size(12.0).tint(if missed { p.danger } else { p.text_muted }).into_element(),
                            text(sub).size(12.5).color(p.text_muted).wrapping(iced::widget::text::Wrapping::None),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    text(time.clone()).size(12.5).color(p.text_subtle),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill);
                let key = format!("r:{}:{}", c.date, c.number);
                let open = self.phone_expanded.as_deref() == Some(key.as_str());
                let mut cell = column![self.row_button(line.into(), key)];
                if open && let Some(s) = screened {
                    let mut t = column![].spacing(4);
                    if s.lines.is_empty() {
                        t = t.push(text("Nothing was said").size(13.0).color(p.text_muted));
                    }
                    for l in &s.lines {
                        let mine = l.starts_with("↳ ") || l.starts_with("You: ");
                        t = t.push(text(l.trim_start_matches("↳ ").to_owned()).size(13.5).color(if mine { p.text_muted } else { p.text }));
                    }
                    if !s.recording.is_empty() && std::path::Path::new(&s.recording).exists() {
                        let file = crate::paths::for_apps(std::path::Path::new(&s.recording)).to_string_lossy().into_owned();
                        t = t.push(
                            enz_button("Play recording", Message::OpenFromAndroid(file, None))
                                .kind(ButtonKind::Secondary)
                                .icon("play")
                                .into_element(),
                        );
                    }
                    cell = cell.push(container(t).padding(Padding { left: 64.0, right: 14.0, bottom: 8.0, top: 0.0 }));
                }
                if open {
                    if let Some(a) = app {
                        let mut detail = time.clone();
                        if callable(c) {
                            detail = format!("{} · {time}", c.number);
                        }
                        if secs > 0 {
                            detail.push_str(&format!(" · {}:{:02}", secs / 60, secs % 60));
                        }
                        let mut buttons = row![
                            enz_button(
                                format!("Call in {a}"),
                                Message::CallBackInApp(c.app_package.clone(), c.number.clone(), c.name.clone()),
                            )
                            .kind(ButtonKind::Accent)
                            .icon("phone")
                            .into_element(),
                        ]
                        .spacing(8);
                        if callable(c) {
                            // ("Copy": beside "Call in <app>" the full label doesn't fit)
                            buttons = buttons.push(
                                enz_button("Copy", Message::CopyNumber(c.number.clone()))
                                    .kind(ButtonKind::Secondary)
                                    .icon("copy")
                                    .into_element(),
                            );
                        }
                        cell = cell.push(
                            column![text(detail).size(12.5).color(p.text_muted), buttons]
                                .spacing(8)
                                .padding(Padding { left: 64.0, right: 14.0, bottom: 12.0, top: 0.0 }),
                        );
                    } else if callable(c) {
                        let mut detail = format!("{} · {time}", c.number);
                        if secs > 0 {
                            detail.push_str(&format!(" · {}:{:02}", secs / 60, secs % 60));
                        }
                        cell = cell.push(self.row_actions(&c.number, detail));
                    } else {
                        cell = cell.push(
                            container(text("The caller withheld their number").size(12.5).color(p.text_muted))
                                .padding(Padding { left: 64.0, right: 14.0, bottom: 12.0, top: 0.0 }),
                        );
                    }
                }
                rows.push(cell.into());
                i += 1;
            }
            list = list.push(self.section_label(self.day_label(day))).push(self.phone_card(rows));
        }
        mobile_scroll(list.push(Space::new().height(Length::Fixed(90.0)))).height(Length::Fill).into()
    }

    fn view_phone_contacts(&self) -> Element<'_, Message> {
        let p = self.palette();
        let q = self.contact_query.trim().to_lowercase();
        let digits: String = q.chars().filter(|c| c.is_ascii_digit()).collect();
        let matches: Vec<&bridge::ContactEntry> = self
            .contacts
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || (!digits.is_empty() && c.number.chars().filter(|c| c.is_ascii_digit()).collect::<String>().contains(&digits))
            })
            .collect();
        let search = enzui_widgets::search_field::enz_search_field(&self.contact_query, Message::ContactQuery)
            .placeholder("Search contacts")
            .on_clear(Message::ContactQuery(String::new()))
            .into_element();
        let body: Element<'_, Message> = if matches.is_empty() {
            container(
                column![
                    enz_icon("users").size(40.0).tint(p.text_subtle).into_element(),
                    text(if self.contacts.is_empty() { "No contacts" } else { "No matches" }).size(17.0).color(p.text),
                    text(if self.contacts.is_empty() { "Contacts saved on this phone show up here" } else { "Try another name or number" })
                        .size(13.0)
                        .color(p.text_muted),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            let letter = |c: &bridge::ContactEntry| {
                c.name.chars().find(|ch| ch.is_alphanumeric()).map(|ch| {
                    if ch.is_alphabetic() { ch.to_uppercase().to_string() } else { "#".to_owned() }
                }).unwrap_or_else(|| "#".to_owned())
            };
            let mut list = column![].width(Length::Fill);
            let mut i = 0;
            while i < matches.len() {
                let l = letter(matches[i]);
                let mut rows: Vec<Element<'_, Message>> = Vec::new();
                while i < matches.len() && letter(matches[i]) == l {
                    let c = matches[i];
                    let line = row![
                        self.phone_avatar(&c.name, true, 40.0),
                        column![
                            text(c.name.clone()).size(15.5).color(p.text).wrapping(iced::widget::text::Wrapping::None),
                            text(c.number.clone()).size(12.5).color(p.text_muted),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        self.call_circle(&c.number, !c.number.trim().is_empty()),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center)
                    .width(Length::Fill);
                    let key = format!("c:{}:{}", c.name, c.number);
                    let open = self.phone_expanded.as_deref() == Some(key.as_str());
                    let mut cell = column![self.row_button(line.into(), key)];
                    if open {
                        cell = cell.push(self.row_actions(&c.number, c.number.clone()));
                        // their own ringtone
                        cell = cell.push(
                            container(
                                enz_button("Ringtone", Message::ContactTone(crate::contact_tone::ToneMsg::Open(c.number.clone(), c.name.clone())))
                                    .kind(ButtonKind::Secondary)
                                    .icon("music")
                                    .into_element(),
                            )
                            .padding(Padding { left: 64.0, right: 14.0, bottom: 12.0, top: 0.0 }),
                        );
                    }
                    rows.push(cell.into());
                    i += 1;
                }
                list = list.push(self.section_label(l)).push(self.phone_card(rows));
            }
            mobile_scroll(list.push(Space::new().height(Length::Fixed(90.0)))).height(Length::Fill).into()
        };
        if let Some(picker) = self.view_contact_tone() {
            return picker;
        }
        column![search, body].spacing(8).height(Length::Fill).into()
    }

    fn view_phone_keypad(&self) -> Element<'_, Message> {
        let p = self.palette();
        let key_bg = p.surface;
        let key_down = p.accent_soft;
        let dial_key = |d: &'static str| -> Element<'_, Message> {
            let letters = match d {
                "2" => "ABC",
                "3" => "DEF",
                "4" => "GHI",
                "5" => "JKL",
                "6" => "MNO",
                "7" => "PQRS",
                "8" => "TUV",
                "9" => "WXYZ",
                "0" => "+",
                _ => "",
            };
            let mut face = column![text(d).size(30.0).color(p.text)].align_x(Alignment::Center);
            if !letters.is_empty() {
                face = face.push(text(letters).size(10.0).font(crate::lock_fonts::font(iced::font::Weight::Semibold)).color(p.text_muted));
            }
            button(
                container(face)
                    .width(Length::Fixed(76.0))
                    .height(Length::Fixed(76.0))
                    .center_x(Length::Fixed(76.0))
                    .center_y(Length::Fixed(76.0)),
            )
            .on_press(Message::DialDigit(d))
            .padding(0)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Pressed) { key_down } else { key_bg })),
                border: Border { radius: 38.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let empty = self.dial_number.is_empty();
        let shown = if empty { " ".to_owned() } else { self.dial_number.clone() };
        let size = if shown.len() > 13 { 26.0 } else { 34.0 };
        // who it is, as you type (a saved contact's name)
        let who = (!empty).then(|| self.contact_name(&self.dial_number)).flatten().unwrap_or_default();
        let green = Color::from_rgb8(0x1E, 0xB9, 0x6B);
        let call = button(
            container(enz_icon("phone").size(28.0).tint(Color::WHITE).into_element())
                .width(Length::Fixed(76.0))
                .height(Length::Fixed(76.0))
                .center_x(Length::Fixed(76.0))
                .center_y(Length::Fixed(76.0)),
        )
        .on_press_maybe((!empty).then(|| Message::PlaceCall(self.dial_number.clone())))
        .padding(0)
        .style(move |_, st| button::Style {
            background: Some(Background::Color(match st {
                button::Status::Pressed => Color { r: green.r * 0.85, g: green.g * 0.85, b: green.b * 0.85, a: 1.0 },
                button::Status::Disabled => Color { a: 0.55, ..green },
                _ => green,
            })),
            border: Border { radius: 38.0.into(), ..Default::default() },
            shadow: Shadow { color: Color { a: 0.35, ..green }, offset: Vector::new(0.0, 4.0), blur_radius: 14.0 },
            ..Default::default()
        });
        let back: Element<'_, Message> = if empty {
            Space::new().width(Length::Fixed(76.0)).into()
        } else {
            button(
                container(enz_icon("delete").size(24.0).tint(p.text_muted).into_element())
                    .width(Length::Fixed(76.0))
                    .height(Length::Fixed(76.0))
                    .center_x(Length::Fixed(76.0))
                    .center_y(Length::Fixed(76.0)),
            )
            .on_press(Message::DialBackspace)
            .padding(0)
            .style(|_, _| button::Style { background: None, ..Default::default() })
            .into()
        };
        column![
            Space::new().height(Length::Fill),
            container(text(shown).size(size).color(p.text).wrapping(iced::widget::text::Wrapping::None))
                .width(Length::Fill)
                .center_x(Length::Fill),
            container(text(who).size(14.0).color(p.accent)).width(Length::Fill).center_x(Length::Fill),
            Space::new().height(Length::Fixed(22.0)),
            column![
                row![dial_key("1"), dial_key("2"), dial_key("3")].spacing(22),
                row![dial_key("4"), dial_key("5"), dial_key("6")].spacing(22),
                row![dial_key("7"), dial_key("8"), dial_key("9")].spacing(22),
                row![dial_key("*"), dial_key("0"), dial_key("#")].spacing(22),
            ]
            .spacing(14)
            .align_x(Alignment::Center)
            .width(Length::Fill),
            Space::new().height(Length::Fixed(18.0)),
            row![self.call_sim_chip(), call, back].spacing(22).align_y(Alignment::Center),
            Space::new().height(Length::Fixed(96.0)),
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// All / Missed as one segmented control (compact, in the title row)
    fn recents_segments<'a>(&self) -> Element<'a, Message> {
        let p = self.palette();
        let seg = |label: &'static str, on: bool, msg: Message| -> Element<'a, Message> {
            let (bg, fg) = if on { (p.accent, p.background) } else { (Color::TRANSPARENT, p.text_muted) };
            button(text(label).size(13.0).font(crate::lock_fonts::font(iced::font::Weight::Semibold)).color(fg))
                .on_press(msg)
                .padding([7, 14])
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 15.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let track = p.surface;
        container(
            row![
                seg("All", !self.recents_missed_only, Message::RecentsMissedOnly(false)),
                seg("Missed", self.recents_missed_only, Message::RecentsMissedOnly(true)),
            ]
            .spacing(2),
        )
        .padding(3)
        .style(move |_| container::Style {
            background: Some(Background::Color(track)),
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    pub(crate) fn view_phone(&self, tab: PhoneTab) -> Element<'_, Message> {
        let p = self.palette();
        let title = match tab {
            PhoneTab::Recents => "Recents",
            PhoneTab::Contacts => "Contacts",
            PhoneTab::Keypad => "Keypad",
        };
        // Large title (the Phone app has no back button: the Home gesture leaves it)
        let mut header = row![].spacing(12).align_y(Alignment::Center);
        if !settings_app::settings_mode() {
            header = header.push(enz_bar_icon_btn("chevron-left", Message::CloseBuiltin, &p));
        }
        header = header.push(enz_text(title).size(TextSize::Title1).into_element()).push(Space::new().width(Length::Fill));
        if tab == PhoneTab::Recents {
            header = header.push(self.recents_segments());
        }
        let body: Element<'_, Message> = match tab {
            PhoneTab::Recents => self.view_phone_recents(),
            PhoneTab::Contacts => self.view_phone_contacts(),
            PhoneTab::Keypad => self.view_phone_keypad(),
        };

        // Floating tab capsule (iOS 26 / Pixel bottom navigation), over the list's end
        // Missed calls not seen yet (Android's missed-call notification is still up: opening
        // Recents clears it) badge the Recents tab while the app is on another one
        let recents_badge: &[usize] = if tab != PhoneTab::Recents && self.missed_calls_unseen() { &[0] } else { &[] };
        let tabs = container(self.floating_tabs_badged(
            vec![
                ("clock", "Recents", tab == PhoneTab::Recents, Message::OpenBuiltin(BuiltinView::Phone(PhoneTab::Recents))),
                ("users", "Contacts", tab == PhoneTab::Contacts, Message::OpenBuiltin(BuiltinView::Phone(PhoneTab::Contacts))),
                ("grid-3x3", "Keypad", tab == PhoneTab::Keypad, Message::OpenBuiltin(BuiltinView::Phone(PhoneTab::Keypad))),
            ],
            300.0,
            recents_badge,
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .align_y(iced::alignment::Vertical::Bottom);

        let mut col = column![header, container(body).height(Length::Fill)].spacing(10).width(Length::Fill).height(Length::Fill);
        if let Some(ref toast) = self.status_toast {
            col = col.push(container(text(toast).size(12.0).color(p.text_muted)).width(Length::Fill).center_x(Length::Fill));
        }
        let page = container(col).padding(self.builtin_page_padding()).width(Length::Fill).height(Length::Fill);
        let pad = self.builtin_page_padding();
        container(iced::widget::stack![page, container(tabs).padding(Padding { bottom: pad.bottom, ..Default::default() })])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(p.background)), ..Default::default() })
            .into()
    }
}

impl PhoneShell {
    /// An unanswered call Android still notifies about (its missed-call / voicemail notification)
    pub(crate) fn missed_calls_unseen(&self) -> bool {
        self.hw.notifications.iter().any(|n| {
            n.clearable
                && !self.dismissed_android_notifs.contains(&n.shell_key())
                && self.badge_app_android(n).as_deref() == Some("builtin:phone")
        })
    }

    /// The built-in apps' bottom navigation: a floating capsule of (icon, label, active, message)
    pub(crate) fn floating_tabs<'a>(&self, items: Vec<(&'static str, &'static str, bool, Message)>, width: f32) -> Element<'a, Message> {
        self.floating_tabs_badged(items, width, &[])
    }

    /// `floating_tabs` with a red dot on the tabs whose index is listed (something unseen there)
    pub(crate) fn floating_tabs_badged<'a>(
        &self,
        items: Vec<(&'static str, &'static str, bool, Message)>,
        width: f32,
        badged: &[usize],
    ) -> Element<'a, Message> {
        let p = self.palette();
        let current = items.iter().position(|it| it.2);
        let mut r = row![].spacing(4);
        for (i, (icon, lbl, active, msg)) in items.into_iter().enumerate() {
            let fg = if active { p.accent } else { p.text_muted };
            let glyph: Element<'a, Message> = if badged.contains(&i) {
                let dot_col = p.danger;
                let ring = p.surface_elevated;
                let dot = container(Space::new().width(9).height(9)).style(move |_| container::Style {
                    background: Some(Background::Color(dot_col)),
                    border: Border { color: ring, width: 1.5, radius: 5.0.into() },
                    ..Default::default()
                });
                iced::widget::stack![
                    container(enz_icon(icon).size(20.0).tint(fg).into_element()).padding([0, 6]),
                    container(dot).width(32).align_x(iced::alignment::Horizontal::Right),
                ]
                .into()
            } else {
                enz_icon(icon).size(20.0).tint(fg).into_element()
            };
            r = r.push(
                button(
                    column![glyph, text(lbl).size(11.0).color(fg).wrapping(iced::widget::text::Wrapping::None)]
                        .spacing(2)
                        .align_x(Alignment::Center)
                        .width(Length::Fill),
                )
                .on_press(msg)
                .padding([7, 6])
                .width(Length::Fill)
                // (the active tab's lozenge is drawn under the buttons, sliding)
                .style(move |_, _| button::Style::default()),
            );
        }
        let lozenge = p.accent_soft;
        let r = enzui_widgets::nav_slide::enz_nav_slide("shell-tabs", r, current, |b| b, 22.0, move |_: &iced::Theme| lozenge);
        let bar_bg = p.surface_elevated;
        let bar_rim = Color { a: 0.10, ..p.text };
        container(r)
            .padding(5)
            .width(Length::Fixed(width))
            .style(move |_| container::Style {
                background: Some(Background::Color(bar_bg)),
                border: Border { color: bar_rim, width: 1.0, radius: 28.0.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.28), offset: Vector::new(0.0, 6.0), blur_radius: 22.0 },
                ..Default::default()
            })
            .into()
    }
}

fn initial_is_some(label: &str) -> bool {
    label.chars().any(|c| c.is_alphabetic())
}
