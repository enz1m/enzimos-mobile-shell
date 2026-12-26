//! Shared notification content. Redaction happens before a lock card reaches this view.
use super::*;
use iced::widget::column;
use iced::widget::text::{Ellipsis, Wrapping};

pub(crate) const ICON: f32 = 42.;

pub(super) fn fill(p: &Palette) -> Color {
    Color {
        a: 1.,
        ..mix(p.surface_elevated, p.text, 0.065)
    }
}

pub(crate) struct Card {
    pub app: String,
    pub time: String,
    pub title: String,
    pub body: String,
    pub actions: Vec<(String, Message)>,
    pub progress: Option<u8>,
    pub expanded: bool,
    pub toggle: Option<String>,
}

fn copy<'a>(value: String, size: f32, ink: Color, lines: u8, bold: bool) -> iced::widget::Text<'a> {
    let size = enzui_theme::text_scale::ui_px(size);
    let line = size + 5.;
    let value = if lines == 0 {
        value
    } else {
        value.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let label = text(value)
        .size(size)
        .font(if bold {
            iced::Font {
                weight: iced::font::Weight::Semibold,
                ..iced::Font::DEFAULT
            }
        } else {
            iced::Font::DEFAULT
        })
        .color(ink)
        .width(Length::Fill)
        .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(line)))
        .wrapping(if lines == 1 {
            Wrapping::None
        } else {
            Wrapping::WordOrGlyph
        });
    if lines == 0 {
        label
    } else {
        label
            .height(Length::Shrink.max(line * f32::from(lines)))
            .ellipsis(Ellipsis::End)
    }
}

impl PhoneShell {
    pub(crate) fn notification_card<'a>(
        &'a self,
        data: Card,
        icon: Element<'a, Message>,
        banner: bool,
        fade: f32,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let fill = if banner || self.locked { fill(&p) } else { self.cc_fill() };
        let muted = if theme_palette::contrast_ratio(p.text_muted, fill) >= 4.5 {
            p.text_muted
        } else {
            p.text
        };
        let title = if data.title.trim().is_empty() {
            data.app.clone()
        } else {
            data.title
        };
        let show_app = !data.app.trim().eq_ignore_ascii_case(title.trim());
        let mut head = if banner {
            row![
                copy(if show_app { data.app.clone() } else { String::new() }, 12., muted, 1, false),
                text(data.time).size(12.).color(muted),
                button(enz_icon(if data.expanded { "chevron-up" } else { "chevron-down" })
                    .size(17.).tint(muted).into_element())
                    .padding([5, 8])
                    .style(|_, _| button::Style::default())
                    .on_press(Message::ToggleBanner),
            ].align_y(Alignment::Center).spacing(6)
        } else {
            row![
            copy(title.clone(), 16., p.text, if data.expanded { 0 } else { 2 }, true),
            text(data.time).size(12.).color(muted),
        ]
        .spacing(6)
        };
        if let Some(key) = data.toggle {
            let arrow = if data.expanded {
                "chevron-up"
            } else {
                "chevron-down"
            };
            head = head.push(
                button(enz_icon(arrow).size(15.).tint(muted).into_element())
                    .padding([3, 5])
                    .style(|_, _| button::Style::default())
                    .on_press(Message::ToggleCard(key)),
            );
        }
        let mut content = column![head].spacing(2).width(Length::Fill);
        if banner {
            content = content.push(copy(title, 16., p.text, if data.expanded { 0 } else { 4 }, true));
        } else if show_app {
            content = content.push(copy(data.app, 12., muted, 1, false));
        }
        if !data.body.trim().is_empty() {
            content = content.push(copy(
                data.body,
                14.,
                p.text,
                if data.expanded { 0 } else { 3 },
                false,
            ));
        }
        let secondary = mix(fill, p.text, 0.09);
        if let Some(value) = data.progress {
            content = content.push(
                row![
                    iced::widget::progress_bar(0.0..=100., value as f32)
                        .length(Length::Fill)
                        .girth(5),
                    text(format!("{value}%")).size(12.).color(muted),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        if data.expanded && !data.actions.is_empty() {
            let mut actions = row![].spacing(8).width(Length::Fill);
            for (label, message) in data.actions.into_iter().take(3) {
                actions = actions.push(
                    button(copy(label, 13., p.text, 1, true).align_x(Alignment::Center))
                        .on_press(message)
                        .padding([13, 4])
                        .width(Length::Fill)
                        .style(move |_, status| button::Style {
                            background: Some(Background::Color(
                                if matches!(status, button::Status::Pressed) {
                                    p.accent_soft
                                } else {
                                    secondary
                                },
                            )),
                            border: Border {
                                radius: 14.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                );
            }
            content = content.push(Space::new().height(8)).push(actions);
        }
        container(row![icon, content].spacing(12))
            .padding([12, 14])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: fade * fill.a, ..fill })),
                border: Border {
                    radius: 22.into(),
                    width: 1.,
                    color: Color { a: 0.12, ..p.text },
                },
                shadow: if banner {
                    Shadow {
                        color: Color::from_rgba(0., 0., 0., 0.16),
                        offset: Vector::new(0., 3.),
                        blur_radius: 8.,
                    }
                } else {
                    Shadow::default()
                },
                ..Default::default()
            })
            .into()
    }
}
