//! A notification card (banner and Control Center list): the headline first, the message under
//! it (bounded: one line of title, two of text, each cut with an ellipsis), the app's icon, name
//! and time as a quiet footer, then its actions.

use super::*;
use iced::widget::column;
use iced::widget::text::{Ellipsis, Wrapping};

/// The app icon's size in the footer
pub(super) const ICON: f32 = 18.;

/// The card's fill (the stack's peeking edges under a closed group take it too)
pub(super) fn fill(p: &Palette) -> Color {
    Color { a: 0.96, ..p.background }
}

pub(super) struct Card {
    pub app: String,
    pub time: String,
    pub title: String,
    pub body: String,
    pub actions: Vec<(String, Message)>,
}

// Shape to the available width, including fallback fonts and long unbroken URLs.
// Hard breaks would otherwise start new paragraphs with separate line budgets.
fn copy<'a>(value: String, size: f32, ink: Color, lines: u8, bold: bool) -> iced::widget::Text<'a> {
    let line = (size + 3.).ceil();
    text(value.split_whitespace().collect::<Vec<_>>().join(" "))
        .size(size)
        .font(crate::lock_fonts::font(if bold { iced::font::Weight::Semibold } else { iced::font::Weight::Normal }))
        .color(ink)
        .width(Length::Fill)
        .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(line)))
        .height(Length::Shrink.max(line * f32::from(lines)))
        .wrapping(if lines == 1 { Wrapping::None } else { Wrapping::WordOrGlyph })
        .ellipsis(Ellipsis::End)
}

impl PhoneShell {
    pub(super) fn notification_card<'a>(
        &'a self,
        data: Card,
        icon: Element<'a, Message>,
        banner: bool,
        fade: f32,
    ) -> Element<'a, Message> {
        let p = self.palette();
        // a banner with actions keeps to one line of text, so it stays short over the app
        let short = banner && !data.actions.is_empty();
        let accent = mix(p.text, p.accent, 0.61);
        let mut footer = row![icon].spacing(6).align_y(Alignment::Center);
        footer = footer
            .push(copy(data.app, 11.5, p.text_muted, 1, true))
            .push(text(data.time).size(11.).color(p.text_muted));
        if banner {
            footer = footer.push(self.banner_close_btn());
        }
        let mut content = column![].spacing(if short { 0 } else { 2 }).width(Length::Fill);
        if !data.title.trim().is_empty() {
            content = content.push(copy(data.title, if short { 13. } else { 16. }, p.text, 1, true));
        }
        if !data.body.trim().is_empty() {
            content = content.push(copy(data.body, 12.5, mix(p.text, p.text_muted, 0.72), if short { 1 } else { 2 }, false));
        }
        content = content.push(footer);
        if !data.actions.is_empty() {
            let mut actions = row![].spacing(6).width(Length::Fill);
            let fill = mix(p.surface_elevated, p.text, 0.08);
            for (label, message) in data.actions.into_iter().take(3) {
                actions = actions.push(
                    button(copy(label, 12., accent, 1, true).align_x(Alignment::Center))
                        .on_press(message)
                        .padding([if banner { 6 } else { 10 }, 4])
                        .width(Length::Fill)
                        .style(move |_, status| button::Style {
                            background: Some(Background::Color(if matches!(status, button::Status::Pressed) { p.accent_soft } else { fill })),
                            border: Border { radius: 8.into(), ..Default::default() },
                            ..Default::default()
                        }),
                );
            }
            content = content.push(Space::new().height(if banner { 2. } else { 4. })).push(actions);
        }
        let fill = fill(&p);
        let shadow = if banner {
            Shadow { color: Color::from_rgba(0., 0., 0., 0.14), offset: Vector::new(0., 2.), blur_radius: 6. }
        } else {
            Shadow::default()
        };
        let pad = if short { 5 } else if banner { 8 } else { 13 };
        container(content)
            .padding([pad, 14])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: fill.a * fade, ..fill })),
                border: Border { radius: 18.into(), ..Default::default() },
                shadow,
                ..Default::default()
            })
            .into()
    }
}
