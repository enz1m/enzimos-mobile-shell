//! Settings building blocks, so every page is put together the same way (iOS / Pixel Settings):
//! a section title with air above it, content in a card, an optional note under the card.
//! Inside a card: rows separated by a soft inset line, labelled choice blocks (chips), and
//! compact pill sliders (the Control Center volume / brightness style, smaller).

use super::*;
use iced::widget::{Space, button, column, container, row, text};

/// Space above a section title (cards of different sections stay apart)
const SECTION_GAP: f32 = 14.0;

impl PhoneShell {
    /// Section title with room above it
    pub(crate) fn st_section<'a>(&self, title: impl Into<String>) -> Element<'a, Message> {
        // the Settings home's heading (`hub_section`): one heading style on every page
        let c = self.palette().text_muted;
        container(
            text(title.into())
                .size(enzui_theme::text_scale::ui_px(13.5))
                .font(iced::Font { weight: iced::font::Weight::Semibold, ..iced::Font::DEFAULT })
                .color(c),
        )
        .padding(Padding { top: SECTION_GAP, right: 4.0, bottom: 2.0, left: 16.0 })
        .into()
    }

    /// A settings card around free-form content (same look as the row groups)
    pub(crate) fn st_card<'a>(&self, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        enz_preferences_group(content).bordered(true).into_element()
    }

    /// Explanation under a card
    pub(crate) fn st_note<'a>(&self, s: impl Into<String>) -> Element<'a, Message> {
        let c = self.palette().text_muted;
        container(text(s.into()).size(enzui_theme::text_scale::ui_px(12.5)).color(c))
            .padding(Padding { top: 0.0, right: 6.0, bottom: 0.0, left: 6.0 })
            .into()
    }

    /// Soft separator between blocks inside a card
    pub(crate) fn st_divider<'a>(&self) -> Element<'a, Message> {
        let p = self.palette();
        let c = mix(p.border, p.surface_elevated, 0.55);
        container(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| container::Style { background: Some(Background::Color(c)), ..Default::default() }),
        )
        .padding(Padding { top: 2.0, right: 0.0, bottom: 2.0, left: 0.0 })
        .into()
    }

    /// The shell's text field look (Settings and the built-in apps): a rounded field on the
    /// surface, its rim in the accent while focused
    pub(crate) fn st_input_style(&self) -> impl Fn(&iced::Theme, iced::widget::text_input::Status) -> iced::widget::text_input::Style + 'static {
        let p = self.palette();
        move |_, st| iced::widget::text_input::Style {
            background: Background::Color(p.surface_alt),
            border: Border {
                color: if matches!(st, iced::widget::text_input::Status::Focused { .. }) { p.accent } else { p.border },
                width: 1.0,
                radius: 12.0.into(),
            },
            icon: p.text_muted,
            placeholder: p.text_subtle,
            value: p.text,
            selection: p.accent_soft,
        }
    }

    /// A labelled block inside a card: small title (optional value on the right), then content
    pub(crate) fn st_field<'a>(
        &self,
        label: impl Into<String>,
        value: Option<String>,
        content: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let mut head = row![text(label.into()).size(enzui_theme::text_scale::ui_px(14.0)).color(p.text)].align_y(Alignment::Center);
        if let Some(v) = value {
            head = head.push(Space::new().width(Length::Fill)).push(text(v).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text_muted));
        }
        container(column![head, content.into()].spacing(8))
            .padding(Padding { top: 6.0, right: 4.0, bottom: 6.0, left: 4.0 })
            .into()
    }

    /// Chips that wrap onto more lines on a narrow screen
    pub(crate) fn st_chips<'a>(&self, chips: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        let mut r = row![].spacing(8);
        for c in chips {
            r = r.push(c);
        }
        r.wrap().vertical_spacing(8).into()
    }

    /// Compact pill slider (Control Center style): mapped onto `range`
    pub(crate) fn st_slider_bar<'a>(
        &self,
        range: std::ops::RangeInclusive<f32>,
        value: f32,
        on_change: impl Fn(f32) -> Message + 'a,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let (lo, hi) = (*range.start(), *range.end());
        let span = (hi - lo).max(f32::EPSILON);
        let t = ((value - lo) / span).clamp(0.0, 1.0);
        let track = mix(p.surface_elevated, p.text, 0.12);
        pill_slider::pill_slider(t, move |v| on_change(lo + v * span))
            .height(Length::Fixed(26.0))
            .colors(track, p.accent)
            .scroll_aware()
            .into()
    }

    /// Labelled compact slider: name and value above the pill
    pub(crate) fn st_slider<'a>(
        &self,
        label: impl Into<String>,
        shown: impl Into<String>,
        range: std::ops::RangeInclusive<f32>,
        value: f32,
        on_change: impl Fn(f32) -> Message + 'a,
    ) -> Element<'a, Message> {
        self.st_field(label, Some(shown.into()), self.st_slider_bar(range, value, on_change))
    }
}

/// Ink that reads on `bg` (dark on light fills, white on dark ones)
pub(crate) fn ink_on(bg: Color) -> Color {
    let l = 0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b;
    if l > 0.55 { Color::from_rgb(0.08, 0.09, 0.11) } else { Color::WHITE }
}

impl PhoneShell {
    /// Segmented control (iOS / Material 3): one track, equal segments, the chosen one filled.
    /// With icons it is taller and shows the icon above the label.
    pub(crate) fn st_segmented<'a>(&self, items: Vec<(Option<&'static str>, String, bool, Message)>) -> Element<'a, Message> {
        let p = self.palette();
        let track = mix(p.surface_elevated, p.text, 0.08);
        let with_icons = items.iter().any(|i| i.0.is_some());
        let h = enzui_theme::text_scale::ui_px(if with_icons { 58.0 } else { 36.0 }).max(36.0);
        let mut r = row![].spacing(4);
        for (icon, label, sel, msg) in items {
            let fill = if sel { p.accent } else { Color::TRANSPARENT };
            let ink = if sel { ink_on(p.accent) } else { p.text };
            let label_el = text(label).size(enzui_theme::text_scale::ui_px(13.0)).color(ink).center();
            let inner: Element<'a, Message> = match icon {
                Some(ic) => column![enz_icon(ic).size(18.0).tint(ink).into_element(), label_el]
                    .spacing(4)
                    .align_x(Alignment::Center)
                    .into(),
                None => label_el.into(),
            };
            r = r.push(
                button(container(inner).center_x(Length::Fill).center_y(Length::Shrink.min(h)))
                    .on_press(msg)
                    .padding(0)
                    .width(Length::Fill)
                    .style(move |_, st| button::Style {
                        background: Some(Background::Color(match st {
                            button::Status::Pressed if !sel => Color { a: 0.10, ..p.text },
                            _ => fill,
                        })),
                        border: Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        container(r)
            .padding(3)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(track)),
                border: Border { radius: 13.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    /// Stepped slider: the pill snaps to fixed points, the chosen one is named at the top
    /// right, the points are labelled underneath (Android discrete slider / iOS text size)
    pub(crate) fn st_steps<'a>(
        &self,
        label: impl Into<String>,
        labels: Vec<String>,
        idx: usize,
        on_select: impl Fn(usize) -> Message + 'a,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let n = labels.len().max(2);
        let idx = idx.min(n - 1);
        let last = (n - 1) as f32;
        let bar = self.st_slider_bar(0.0..=1.0, idx as f32 / last, move |v| {
            let i = (v * last).round() as usize;
            if i == idx { Message::Noop } else { on_select(i) }
        });
        let mut ticks = row![].width(Length::Fill);
        for (i, l) in labels.iter().enumerate() {
            let col = if i == idx { p.text } else { p.text_subtle };
            let t = text(l.clone()).size(enzui_theme::text_scale::ui_px(11.0)).color(col);
            let cell = container(t).width(Length::Fill);
            ticks = ticks.push(if i == 0 {
                cell.align_x(iced::alignment::Horizontal::Left)
            } else if i == n - 1 {
                cell.align_x(iced::alignment::Horizontal::Right)
            } else {
                cell.align_x(iced::alignment::Horizontal::Center)
            });
        }
        self.st_field(label, Some(labels[idx].clone()), column![bar, ticks].spacing(6))
    }

    /// Picture tiles: a preview of each choice with its name, the chosen one outlined in the
    /// accent colour (iOS Appearance, Pixel Wallpaper & style)
    pub(crate) fn st_tiles<'a>(
        &self,
        items: Vec<(Element<'a, Message>, String, bool, Message)>,
        per_row: usize,
        preview_h: f32,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let soft = mix(p.border, p.surface_elevated, 0.5);
        let mut grid = column![].spacing(12);
        let mut r = row![].spacing(10);
        let mut in_row = 0;
        for (preview, label, sel, msg) in items {
            let ring = if sel { p.accent } else { soft };
            let width = if sel { 2.5 } else { 1.0 };
            let ink = if sel { p.accent } else { p.text_muted };
            let tile = column![
                // The ring sits outside the picture (a full-bleed picture would cover it)
                container(
                    container(preview)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .center_x(Length::Fill)
                        .center_y(Length::Fill)
                        .clip(true),
                )
                .padding(3)
                .width(Length::Fill)
                .height(Length::Fixed(preview_h))
                .style(move |_| container::Style {
                    border: Border { color: ring, width, radius: 15.0.into() },
                    ..Default::default()
                }),
                container(text(label).size(enzui_theme::text_scale::ui_px(12.5)).color(ink)).center_x(Length::Fill),
            ]
            .spacing(6);
            r = r.push(
                button(tile)
                    .on_press(msg)
                    .padding(0)
                    .width(Length::Fill)
                    .style(|_, _| button::Style { background: None, ..Default::default() }),
            );
            in_row += 1;
            if in_row == per_row {
                grid = grid.push(r);
                r = row![].spacing(10);
                in_row = 0;
            }
        }
        if in_row > 0 {
            for _ in in_row..per_row {
                r = r.push(Space::new().width(Length::Fill));
            }
            grid = grid.push(r);
        }
        container(grid).padding(Padding { top: 4.0, right: 4.0, bottom: 4.0, left: 4.0 }).into()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum StTone {
    Normal,
    Accent,
    Destructive,
}

impl PhoneShell {
    /// A whole-row tap target inside a card (iOS "Reset…" / Android preference with an action):
    /// icon, title, optional subtitle, chevron. ~52 px tall.
    pub(crate) fn st_action_row<'a>(
        &self,
        icon: &'static str,
        title: impl Into<String>,
        subtitle: Option<String>,
        tone: StTone,
        msg: Message,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let ink = match tone {
            StTone::Normal => p.text,
            StTone::Accent => p.accent,
            StTone::Destructive => p.danger,
        };
        let mut words = column![text(title.into()).size(enzui_theme::text_scale::ui_px(15.0)).color(ink)].spacing(2).width(Length::Fill);
        if let Some(sub) = subtitle {
            words = words.push(text(sub).size(enzui_theme::text_scale::ui_px(12.0)).color(p.text_muted));
        }
        let pressed = Color { a: 0.08, ..p.text };
        button(
            row![
                container(enz_icon(icon).size(18.0).tint(ink).into_element())
                    .width(Length::Fixed(24.0))
                    .center_x(Length::Fixed(24.0)),
                words,
                enz_icon("chevron-right").size(14.0).tint(p.text_subtle).into_element(),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .on_press(msg)
        .padding(Padding { top: 14.0, right: 12.0, bottom: 14.0, left: 12.0 })
        .width(Length::Fill)
        .style(move |_, st| button::Style {
            background: match st {
                button::Status::Pressed => Some(Background::Color(pressed)),
                _ => None,
            },
            border: Border { radius: 10.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// A finger-sized button (48 px): filled accent, a quiet surface one, or destructive
    pub(crate) fn st_button<'a>(&self, icon: Option<&'static str>, label: impl Into<String>, tone: StTone, msg: Message) -> Element<'a, Message> {
        let p = self.palette();
        let (bg, ink) = match tone {
            StTone::Accent => (p.accent, ink_on(p.accent)),
            StTone::Normal => (p.surface_elevated, p.text),
            StTone::Destructive => (mix(p.surface_elevated, p.danger, 0.18), p.danger),
        };
        let pressed = mix(bg, p.text, 0.12);
        let mut content = row![].spacing(8).align_y(Alignment::Center);
        if let Some(ic) = icon {
            content = content.push(enz_icon(ic).size(17.0).tint(ink).into_element());
        }
        content = content.push(text(label.into()).size(enzui_theme::text_scale::ui_px(15.0)).color(ink));
        button(container(content).center_x(Length::Fill).center_y(Length::Shrink.min(48.0)))
            .on_press(msg)
            .padding(0)
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pressed } else { bg })),
                border: Border { radius: 24.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }
}
