//! Home Screen widgets: music, note and contacts widgets

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn widget_music<'a>(&'a self, w: &WidgetInstance, s: Size, ink: Ink) -> Element<'a, Message> {
        let p = self.palette();
        let np = self.now_playing.clone();
        let (title, artist, player, playing, has) = match &np {
            Some(n) => (
                if n.title.is_empty() { "Unknown track".to_owned() } else { n.title.clone() },
                if n.artist.is_empty() { n.album.clone() } else { n.artist.clone() },
                n.player.clone(),
                n.playing,
                true,
            ),
            None => ("Not Playing".to_owned(), "Open a music app".to_owned(), String::new(), false, false),
        };
        // the play button stands out: accent on glass, white on a coloured card
        let (play_bg, play_fg) = if ink.coloured { (ink.text, p.accent) } else { (p.accent, p.on_accent()) };
        let ctl = |icon: &'static str, d: f32, filled: bool, cmd: music::MediaCmd| -> Element<'a, Message> {
            let bg = if filled { play_bg } else { Color::TRANSPARENT };
            let fg = if filled { play_fg } else { ink.text };
            let press = if filled { play_bg } else { ink.track };
            let mut b = button(
                container(enz_icon(icon).size(d * 0.45).tint(fg).into_element())
                    .width(Length::Fixed(d))
                    .height(Length::Fixed(d))
                    .center_x(Length::Fixed(d))
                    .center_y(Length::Fixed(d)),
            )
            .padding(0)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(match st {
                    button::Status::Pressed => Color { a: (press.a + 0.25).min(1.0), ..press },
                    _ => bg,
                })),
                border: Border { radius: (d / 2.0).into(), ..Default::default() },
                ..Default::default()
            });
            if has {
                b = b.on_press(Message::MediaControl(cmd));
            }
            b.into()
        };
        let art = |d: f32| -> Element<'a, Message> {
            let a = p.accent;
            let b = p.accent_pressed;
            container(enz_icon("music").size(d * 0.42).tint(Color::WHITE).into_element())
                .width(Length::Fixed(d))
                .height(Length::Fixed(d))
                .center_x(Length::Fixed(d))
                .center_y(Length::Fixed(d))
                .style(move |_| container::Style {
                    background: Some(Background::Gradient(Gradient::Linear(
                        Linear::new(Radians(2.4)).add_stop(0.0, a).add_stop(1.0, b),
                    ))),
                    border: Border { radius: (d * 0.24).into(), ..Default::default() },
                    shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.22), offset: Vector::new(0.0, 2.0), blur_radius: 8.0 },
                    ..Default::default()
                })
                .into()
        };
        let play_icon = if playing { "pause" } else { "play" };
        let src = if player.is_empty() { "Now Playing".to_owned() } else { player.clone() };
        match w.size {
            WidgetSize::Small => column![
                row![art(44.0), Space::new().width(Length::Fill), enz_icon("audio-lines").size(15.0).tint(ink.muted).into_element()],
                Space::new().height(Length::Fill),
                one_line(title, 14.0, ink.text),
                one_line(artist, 12.5, ink.muted),
                Space::new().height(Length::Fixed(6.0)),
                row![
                    ctl("skip-back", 28.0, false, music::MediaCmd::Previous),
                    Space::new().width(Length::Fill),
                    ctl(play_icon, 36.0, true, music::MediaCmd::PlayPause),
                    Space::new().width(Length::Fill),
                    ctl("skip-forward", 28.0, false, music::MediaCmd::Next),
                ]
                .align_y(Alignment::Center),
            ]
            .into(),
            _ => {
                let big = w.size == WidgetSize::Large;
                let d = if big { (s.width * 0.62).min(s.height - 140.0) } else { s.height };
                let (c1, c2, gap) = if big { (46.0, 56.0, 22.0) } else { (36.0, 44.0, 10.0) };
                let controls = row![
                    ctl("skip-back", c1, false, music::MediaCmd::Previous),
                    ctl(play_icon, c2, true, music::MediaCmd::PlayPause),
                    ctl("skip-forward", c1, false, music::MediaCmd::Next),
                ]
                .spacing(gap)
                .align_y(Alignment::Center);
                let info = |t_size: f32| {
                    column![
                        eyebrow(Some("audio-lines"), src.clone(), ink.accent),
                        Space::new().height(Length::Fixed(4.0)),
                        one_line(title.clone(), t_size, ink.text),
                        one_line(artist.clone(), t_size - 2.5, ink.muted),
                    ]
                };
                if big {
                    column![
                        container(art(d)).width(Length::Fill).center_x(Length::Fill),
                        Space::new().height(Length::Fill),
                        info(17.0),
                        Space::new().height(Length::Fill),
                        container(controls).width(Length::Fill).center_x(Length::Fill),
                    ]
                    .into()
                } else {
                    row![
                        art(d),
                        Space::new().width(Length::Fixed(16.0)),
                        column![info(15.5), Space::new().height(Length::Fill), controls].height(Length::Fill),
                    ]
                    .into()
                }
            }
        }
    }

    pub(crate) fn widget_note<'a>(&'a self, w: &WidgetInstance, _s: Size, ink: Ink) -> Element<'a, Message> {
        let size = match w.size {
            WidgetSize::Small => 14.0,
            WidgetSize::Medium => 15.5,
            WidgetSize::Large => 17.0,
        };
        // Notes' yellow on glass; plain white on a tinted card
        let tone = if ink.coloured { ink.accent } else { NOTE_YELLOW };
        column![
            eyebrow(Some("sticky-note"), "Note", tone),
            text(w.opts.note.clone()).size(size).line_height(1.35).color(ink.text),
        ]
        .spacing(8)
        .into()
    }

    /// People ranked by how often they appear in the call log, then alphabetically
    pub(crate) fn favourite_contacts(&self, n: usize) -> Vec<bridge::ContactEntry> {
        let digits = |s: &str| -> String {
            let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
            d[d.len().saturating_sub(8)..].to_owned()
        };
        let mut seen = std::collections::HashSet::new();
        let mut ranked: Vec<(usize, &bridge::ContactEntry)> = self
            .contacts
            .iter()
            .filter(|c| !c.number.trim().is_empty() && seen.insert(digits(&c.number)))
            .map(|c| {
                let k = digits(&c.number);
                (self.call_log.iter().filter(|e| !k.is_empty() && digits(&e.number) == k).count(), c)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
        let mut out: Vec<bridge::ContactEntry> = ranked.into_iter().take(n).map(|(_, c)| c.clone()).collect();
        // Not enough saved contacts: frequent numbers from the call log fill the rest
        if out.len() < n {
            let mut freq: Vec<(usize, &bridge::CallLogEntry)> = Vec::new();
            for e in &self.call_log {
                let k = digits(&e.number);
                if k.is_empty() || !seen.insert(k.clone()) {
                    continue;
                }
                let count = self.call_log.iter().filter(|x| digits(&x.number) == k).count();
                freq.push((count, e));
            }
            freq.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, e) in freq.into_iter().take(n - out.len()) {
                out.push(bridge::ContactEntry { name: e.name.clone(), number: e.number.clone() });
            }
        }
        out
    }

    pub(crate) fn widget_contacts<'a>(&'a self, w: &WidgetInstance, s: Size, ink: Ink) -> Element<'a, Message> {
        let (count, cols) = match w.size {
            WidgetSize::Small => (4, 2),
            WidgetSize::Medium => (4, 4),
            WidgetSize::Large => (8, 4),
        };
        let people = self.favourite_contacts(count);
        if people.is_empty() {
            return container(
                column![
                    enz_icon("users").size(26.0).tint(ink.muted).into_element(),
                    text("No contacts yet").size(13.0).color(ink.text),
                    text("People you call appear here").size(11.5).color(ink.muted),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .width(Length::Fixed(s.width))
            .height(Length::Fixed(s.height))
            .center_x(Length::Fixed(s.width))
            .center_y(Length::Fixed(s.height))
            .into();
        }
        // Large carries a heading; the people fill (and centre in) what is left
        let head_h = if w.size == WidgetSize::Large { 26.0 } else { 0.0 };
        let area_h = s.height - head_h;
        // only as many rows as there are people: two favourites get big faces, not a half-empty grid
        let rows = people.len().div_ceil(cols).max(1);
        let cell_w = s.width / cols as f32;
        let cell_h = area_h / rows as f32;
        let d = (cell_w * 0.8).min(cell_h - 22.0).clamp(30.0, 64.0);
        let message = w.opts.contact_message;
        let mut grid = column![];
        for r in 0..rows {
            let mut rr = row![];
            let in_row = people.len().saturating_sub(r * cols).min(cols);
            for c in 0..in_row {
                let person = &people[r * cols + c];
                // Stable per-person hue (iOS contact monograms)
                let h = person.name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
                let (top, bottom) = monogram_colors(h);
                let is_number = !person.name.chars().any(|c| c.is_alphabetic());
                let initials: String = person
                    .name
                    .split_whitespace()
                    .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
                    .take(2)
                    .flat_map(|c| c.to_uppercase())
                    .collect();
                let first = if is_number {
                    // Unsaved caller: "…94 72" style tail of the number
                    let d: String = person.name.chars().filter(|c| c.is_ascii_digit()).collect();
                    format!("…{}", &d[d.len().saturating_sub(4)..])
                } else {
                    person.name.split_whitespace().next().unwrap_or("").to_owned()
                };
                let mono: Element<'a, Message> = if is_number || initials.is_empty() {
                    enz_icon("user").size(d * 0.44).tint(Color::WHITE).into_element()
                } else {
                    hero(initials, d * 0.38, Color::WHITE).into()
                };
                let avatar = container(mono)
                    .width(Length::Fixed(d))
                    .height(Length::Fixed(d))
                    .center_x(Length::Fixed(d))
                    .center_y(Length::Fixed(d))
                    .style(move |_| container::Style {
                        background: Some(Background::Gradient(Gradient::Linear(
                            Linear::new(Radians(std::f32::consts::PI)).add_stop(0.0, top).add_stop(1.0, bottom),
                        ))),
                        border: Border { radius: (d / 2.0).into(), ..Default::default() },
                        ..Default::default()
                    });
                let btn = button(
                    column![
                        avatar,
                        container(one_line(first, 12.0, ink.text)).width(Length::Fixed(cell_w - 6.0)).center_x(Length::Fixed(cell_w - 6.0)),
                    ]
                    .spacing(5)
                    .align_x(Alignment::Center),
                )
                .on_press(Message::ContactTap(person.number.clone(), message))
                .padding(0)
                .style(|_, _| button::Style { background: None, ..Default::default() });
                rr = rr.push(
                    container(btn)
                        .width(Length::Fixed(cell_w))
                        .height(Length::Fixed(cell_h))
                        .center_x(Length::Fixed(cell_w))
                        .center_y(Length::Fixed(cell_h)),
                );
            }
            // a short last row sits in the middle
            grid = grid.push(container(rr).width(Length::Fill).center_x(Length::Fill));
        }
        let people_area = container(grid).width(Length::Fill).height(Length::Fill).center_y(Length::Fill);
        if w.size == WidgetSize::Large {
            column![eyebrow(Some("star"), "Favourites", ink.accent), people_area].into()
        } else {
            people_area.into()
        }
    }
}
