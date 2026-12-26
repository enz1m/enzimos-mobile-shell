//! Shell styles (Settings → Appearance → Style): how Home, the dock, the App Library and the
//! Control Center are laid out and dressed.
//!
//! - `Classic`: full-bleed wallpaper, a glass dock sheet, glass panels sliding over Home.
//! - `Frame`: Home is a rounded window inside a dark frame: a narrow top band (status bar), slim
//!   sides and a tall bottom band holding the dock. The App Library grows out of the bottom band,
//!   the Control Center out of the top band (the compositor animates it: `shell_style.rs` there).
//!
//! Everything style-specific is asked of [`PhoneShell::home_frame`] and friends here, so a new
//! style adds a variant, its options in [`StyleConfig`] and its answers below; the views keep
//! one code path with a few `if let Some(frame)` branches.

use super::*;
use iced::Rectangle;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellStyle {
    #[default]
    Classic,
    Frame,
}

impl ShellStyle {
    pub const ALL: [ShellStyle; 2] = [ShellStyle::Classic, ShellStyle::Frame];

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Frame => "Frame",
        }
    }

    /// The name the compositor knows it by
    pub fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Frame => "frame",
        }
    }
}

/// The Frame style's options
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameOptions {
    /// The frame's colour (sRGB)
    pub color: [u8; 3],
    /// Side bands' width (logical px)
    pub side: f32,
    /// Home window's corner radius
    pub radius: f32,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self { color: FRAME_COLORS[0].1, side: 8.0, radius: 28.0 }
    }
}

/// Settings → Appearance → Style
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleConfig {
    pub style: ShellStyle,
    pub frame: FrameOptions,
}

/// Frame colours offered in Settings (the first is the default)
pub const FRAME_COLORS: &[(&str, [u8; 3])] = &[
    ("Charcoal", [0x0c, 0x0c, 0x0e]),
    ("Graphite", [0x24, 0x24, 0x28]),
    ("Midnight", [0x0b, 0x11, 0x20]),
    ("Forest", [0x0d, 0x17, 0x12]),
    ("Espresso", [0x1b, 0x13, 0x0f]),
    ("Plum", [0x1a, 0x0f, 0x1d]),
    ("Stone", [0xd9, 0xd6, 0xd0]),
    ("Paper", [0xf3, 0xf2, 0xef]),
];

pub const FRAME_SIDES: &[(&str, f32)] = &[("Slim", 5.0), ("Regular", 8.0), ("Wide", 14.0)];
pub const FRAME_RADII: &[(&str, f32)] = &[("Soft", 18.0), ("Round", 28.0), ("Rounder", 40.0)];

/// Home's rounded window inside the frame (logical px, Home window coordinates)
#[derive(Debug, Clone, Copy)]
pub struct HomeFrame {
    pub window: Rectangle,
    pub radius: f32,
    pub color: Color,
    /// The bottom band's height (dock + gesture strip)
    pub bottom: f32,
    /// A light frame (dark ink on it)
    pub light: bool,
}

/// The dock row inside the frame's bottom band: padding above / below the icons
pub const FRAME_DOCK_PAD_TOP: f32 = 12.0;
pub const FRAME_DOCK_PAD_BOTTOM: f32 = 8.0;

impl PhoneShell {
    pub(crate) fn shell_style(&self) -> ShellStyle {
        self.config.style.style
    }

    pub(crate) fn frame_color(&self) -> Color {
        let [r, g, b] = self.config.style.frame.color;
        Color::from_rgb8(r, g, b)
    }

    /// The dock's icon size (both styles)
    pub(crate) fn dock_icon(&self) -> f32 {
        self.config.icon_size.clamp(40.0, 64.0).min(58.0)
    }

    /// The Frame style's geometry; `None` in a style without a frame
    pub(crate) fn home_frame(&self) -> Option<HomeFrame> {
        if self.shell_style() != ShellStyle::Frame {
            return None;
        }
        let o = self.config.style.frame;
        let top = self.status_bar_h();
        let bottom = FRAME_DOCK_PAD_TOP + self.dock_icon() + 4.0 + FRAME_DOCK_PAD_BOTTOM + self.nav_inset().max(NAV_BAR_H * 0.5);
        let side = o.side.clamp(0.0, 40.0);
        let color = self.frame_color();
        Some(HomeFrame {
            window: Rectangle { x: side, y: top, width: crate::screen::w() - 2.0 * side, height: crate::screen::h() - top - bottom },
            radius: o.radius.clamp(0.0, 60.0),
            color,
            bottom,
            light: theme_palette::contrast_ratio(color, Color::BLACK) > theme_palette::contrast_ratio(color, Color::WHITE),
        })
    }

    /// Tell the compositor the style (it presents the App Library / Control Center by it)
    pub(crate) fn send_shell_style(&self) {
        let (top, side, bottom, radius) = match self.home_frame() {
            Some(f) => (f.window.y, f.window.x, f.bottom, f.radius),
            None => (self.status_bar_h(), 0.0, 0.0, 0.0),
        };
        bridge::send_command(&BridgeCommand::SetShellStyle {
            style: self.shell_style().id().to_owned(),
            top,
            side,
            bottom,
            radius,
        });
    }

    /// The palette for the App Library / Control Center: a Frame style's panels are the frame's
    /// colour, so their ink follows the frame (a dark frame keeps a dark palette in Light mode)
    pub(crate) fn panel_palette_override(&self) -> Option<Palette> {
        let f = self.home_frame()?;
        let theme = self.mtheme.palette();
        if f.light == !self.is_dark() {
            return None;
        }
        let mut p = if f.light { Palette::light() } else { Palette::dark() };
        p.accent = theme.accent;
        // A pastel from the opposite mode can carry the same brightness as panel text.
        p.accent_soft = mix(p.surface, theme.accent, 0.22);
        Some(p)
    }

    /// A full-screen panel's background: the frame in a Frame style, else the glass tint
    pub(crate) fn panel_background(&self) -> Color {
        match self.home_frame() {
            Some(f) => f.color,
            None => self.panel_tint(),
        }
    }

    pub(crate) fn set_shell_style(&mut self, style: ShellStyle) -> Task<Message> {
        self.config.style.style = style;
        self.style_changed()
    }

    pub(crate) fn set_frame_options(&mut self, f: impl FnOnce(&mut FrameOptions)) -> Task<Message> {
        f(&mut self.config.style.frame);
        self.style_changed()
    }

    fn style_changed(&mut self) -> Task<Message> {
        desktop_apps::save_config(&self.config);
        self.send_shell_style();
        Task::none()
    }
}

// ───────────────────────── Settings → Appearance → Shell style ─────────────────────────

impl PhoneShell {
    /// A little phone in a style (the Settings tile)
    fn style_preview<'a>(&self, style: ShellStyle) -> Element<'a, Message> {
        use iced::widget::{column, container, row, stack, Space};
        let wall = theme::wallpaper_seed(self.config.wallpaper_id);
        let icon = |c: Color| {
            container(Space::new()).width(Length::Fixed(7.0)).height(Length::Fixed(7.0)).style(move |_| container::Style {
                background: Some(Background::Color(c)),
                border: Border { radius: 2.0.into(), ..Default::default() },
                ..Default::default()
            })
        };
        let dock_icons = || row![icon(Color::WHITE), icon(Color::WHITE), icon(Color::WHITE)].spacing(4);
        let (w, h) = (52.0, 92.0);
        let body: Element<'a, Message> = match style {
            ShellStyle::Classic => stack![
                container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
                    background: Some(Background::Color(wall)),
                    ..Default::default()
                }),
                column![
                    Space::new().height(Length::Fill),
                    container(dock_icons())
                        .padding([5, 6])
                        .width(Length::Fill)
                        .center_x(Length::Fill)
                        .style(|_| container::Style {
                            background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.28))),
                            border: Border { radius: iced::border::Radius::default().top(6.0), ..Default::default() },
                            ..Default::default()
                        }),
                ],
            ]
            .into(),
            ShellStyle::Frame => {

                column![
                    Space::new().height(Length::Fixed(6.0)),
                    container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
                        background: Some(Background::Color(wall)),
                        border: Border { radius: 7.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                    container(dock_icons()).padding([6, 0]).width(Length::Fill).center_x(Length::Fill),
                    Space::new().height(Length::Fixed(4.0)),
                ]
                .padding([0, 3])
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
        };
        let bg = if style == ShellStyle::Frame { self.frame_color() } else { Color::BLACK };
        container(body)
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .clip(true)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: Color::from_rgba(0.5, 0.5, 0.5, 0.35), width: 1.0, radius: 10.0.into() },
                ..Default::default()
            })
            .into()
    }

    /// The Shell style section (top of Appearance): the styles, and the chosen style's options
    pub(crate) fn view_style_settings(&self) -> Element<'_, Message> {
        use iced::widget::{button, column, container, row};
        let p = self.palette();
        let now = self.shell_style();
        let tiles = self.st_tiles(
            ShellStyle::ALL
                .iter()
                .map(|&s| (self.style_preview(s), s.label().to_owned(), s == now, Message::SetShellStyle(s)))
                .collect(),
            2,
            100.0,
        );
        let mut card = column![tiles].spacing(2);
        if now == ShellStyle::Frame {
            let o = self.config.style.frame;
            let swatch = |rgb: [u8; 3], selected: bool| -> Element<'_, Message> {
                let c = Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
                let ring = if selected { p.accent } else { Color::TRANSPARENT };
                button(
                    container(
                        container(iced::widget::Space::new()).width(Length::Fixed(30.0)).height(Length::Fixed(30.0)).style(move |_| {
                            container::Style {
                                background: Some(Background::Color(c)),
                                border: Border { color: Color::from_rgba(0.5, 0.5, 0.5, 0.45), width: 1.0, radius: 15.0.into() },
                                ..Default::default()
                            }
                        }),
                    )
                    .width(Length::Fixed(40.0))
                    .height(Length::Fixed(40.0))
                    .center_x(Length::Fixed(40.0))
                    .center_y(Length::Fixed(40.0))
                    .style(move |_| container::Style {
                        border: Border { color: ring, width: 2.0, radius: 20.0.into() },
                        ..Default::default()
                    }),
                )
                .on_press(Message::SetFrameColor(rgb))
                .padding(0)
                .style(|_, _| button::Style { background: None, ..Default::default() })
                .into()
            };
            // two rows of four (eight in one row ran off a phone's card)
            let mut sw = column![].spacing(6);
            let mut line = row![].spacing(6);
            let mut name = "Custom";
            for (i, (n, rgb)) in FRAME_COLORS.iter().enumerate() {
                let sel = *rgb == o.color;
                if sel {
                    name = n;
                }
                line = line.push(swatch(*rgb, sel));
                if i % 4 == 3 {
                    sw = sw.push(line);
                    line = row![].spacing(6);
                }
            }
            sw = sw.push(line);
            let nearest = |list: &[(&str, f32)], v: f32| {
                list.iter()
                    .enumerate()
                    .min_by(|a, b| (a.1 .1 - v).abs().total_cmp(&(b.1 .1 - v).abs()))
                    .map_or(0, |(i, _)| i)
            };
            card = card
                .push(self.st_divider())
                .push(self.st_field("Frame colour", Some(name.to_owned()), sw))
                .push(self.st_divider())
                .push(self.st_steps(
                    "Sides",
                    FRAME_SIDES.iter().map(|(n, _)| (*n).to_owned()).collect(),
                    nearest(FRAME_SIDES, o.side),
                    |i| Message::SetFrameSide(FRAME_SIDES[i].1),
                ))
                .push(self.st_divider())
                .push(self.st_steps(
                    "Corners",
                    FRAME_RADII.iter().map(|(n, _)| (*n).to_owned()).collect(),
                    nearest(FRAME_RADII, o.radius),
                    |i| Message::SetFrameRadius(FRAME_RADII[i].1),
                ));
        }
        column![
            self.st_card(card),
            self.st_note(match now {
                ShellStyle::Classic => "Wallpaper edge to edge, a glass dock, glass panels sliding over Home.",
                ShellStyle::Frame => {
                    "Home sits in a rounded window inside a frame. Swipe up and the dock's band grows into the App Library; swipe down and the top band grows into Control Center."
                }
            }),
        ]
        .spacing(8)
        .into()
    }
}
