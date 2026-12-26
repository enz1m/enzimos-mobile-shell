//! Shared notification content. Redaction happens before a lock card reaches this view.
use super::*;
use iced::widget::column;
use iced::widget::text::{Ellipsis, Wrapping};

/// In the bottom row, beside the app's name
pub(crate) const ICON: f32 = 20.;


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
    /// A card that floats over other content: opaque, in the shell style's colour
    fn floating_fill(&self, p: &Palette) -> Color {
        let base = match self.home_frame() {
            Some(f) if f.light => mix(f.color, Color::WHITE, 0.55),
            Some(f) => mix(f.color, p.text, 0.13),
            None => mix(p.surface_elevated, p.text, 0.065),
        };
        Color { a: 1., ..base }
    }

    /// Corners concentric with the window a frame leaves for Home
    fn card_radius(&self) -> f32 {
        self.home_frame().map_or(22., |f| (f.radius - 5.).clamp(14., 30.))
    }

    pub(crate) fn notification_card<'a>(
        &'a self,
        data: Card,
        icon: Element<'a, Message>,
        banner: bool,
        fade: f32,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let fill = if banner || self.locked { self.floating_fill(&p) } else { self.cc_fill() };
        // In a clear-glass Control Center, the same face as its tiles
        let radius = self.card_radius();
        let glass = (!banner && !self.locked && self.cc_glass()).then(|| self.cc_glass_face(None, false, radius));
        let muted = if theme_palette::contrast_ratio(p.text_muted, fill) >= 4.5 {
            p.text_muted
        } else {
            p.text
        };
        let has_body = !data.body.trim().is_empty();
        let title = if data.title.trim().is_empty() && !has_body {
            data.app.clone()
        } else {
            data.title
        };
        let mut content = column![].spacing(3).width(Length::Fill);
        if !title.trim().is_empty() {
            content = content.push(copy(title, 16., p.text, if data.expanded { 0 } else { 1 }, true));
        }
        if has_body {
            content = content.push(copy(data.body, 14., p.text, if data.expanded { 0 } else { 2 }, false));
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
        // Who sent it, when, and the way to the rest
        let mut foot = row![
            icon,
            copy(data.app, 13., muted, 1, false),
            text(data.time).size(enzui_theme::text_scale::ui_px(12.)).color(muted),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        let toggle = if banner { Some(Message::ToggleBanner) } else { data.toggle.map(Message::ToggleCard) };
        if let Some(toggle) = toggle {
            foot = foot.push(
                button(
                    enz_icon(if data.expanded { "chevron-up" } else { "chevron-down" })
                        .size(17.)
                        .tint(muted)
                        .into_element(),
                )
                .padding(Padding { top: 6., bottom: 6., left: 8., right: 2. })
                .style(|_, _| button::Style::default())
                .on_press(toggle),
            );
        }
        content = content.push(container(foot).padding(Padding { top: 3., ..Padding::ZERO }));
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
        container(content)
            .padding(Padding { top: 12., right: 14., bottom: 7., left: 14. })
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(glass.map_or(
                    Background::Color(Color { a: fade * fill.a, ..fill }),
                    |(face, _)| face.scale_alpha(fade),
                )),
                border: glass.map_or(
                    Border { radius: radius.into(), width: 1., color: Color { a: 0.12, ..p.text } },
                    |(_, border)| border,
                ),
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
