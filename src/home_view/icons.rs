//! Home's icons: shapes, notification badges, edit-mode badges, drop outlines and app tiles

use super::*;
use iced::widget::column;

impl PhoneShell {
    /// The corner radii of icon shape `shape` at `size` (circle, squircle, square, arch)
    pub(crate) fn icon_shape_radius(shape: u8, size: f32) -> iced::border::Radius {
        match shape {
            1 => (size / 2.0).into(),
            2 => (size * 0.32).into(),
            3 => (size * 0.12).into(),
            4 => iced::border::Radius::default().top(size / 2.0).bottom(size * 0.12),
            _ => 0.0.into(),
        }
    }

    /// A Home Screen / dock icon in the chosen shape (Android 16 QPR2 icon shapes): the app's
    /// art on a plate of that shape; the apps' own icons when no shape is set
    pub(crate) fn home_icon<'a>(&self, app: &DesktopApp, size: f32) -> Element<'a, Message> {
        let shape = self.config.icon_shape;
        if shape == 0 {
            return self.render_app_badge(app, size, false);
        }
        let p = self.palette();
        let plate = if p.is_dark() { Color::from_rgb(0.19, 0.20, 0.23) } else { Color::from_rgb(0.97, 0.97, 0.98) };
        let radius = Self::icon_shape_radius(shape, size);
        // a full-bleed Android icon (already shaped) fills more of the plate than line art
        let k = if app.id.starts_with(desktop_apps::ANDROID_PREFIX) { 0.80 } else { 0.68 };
        container(self.render_app_badge(app, (size * k).round(), false))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .style(move |_| container::Style {
                background: Some(Background::Color(plate)),
                border: Border { radius, ..Default::default() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.18), offset: Vector::new(0.0, 1.0), blur_radius: 4.0 },
                ..Default::default()
            })
            .into()
    }

    /// The Customize sheet's icon shape swatches
    pub(crate) fn icon_shape_row<'a>(&self) -> Element<'a, Message> {
        let p = self.palette();
        let cur = self.config.icon_shape;
        let mut r = row![].spacing(10).align_y(Alignment::Center);
        for shape in 0u8..=4 {
            let on = shape == cur;
            let swatch: Element<'a, Message> = if shape == 0 {
                container(text("Off").size(11.0).color(p.text_muted))
                    .width(Length::Fixed(26.0))
                    .height(Length::Fixed(26.0))
                    .center_x(Length::Fixed(26.0))
                    .center_y(Length::Fixed(26.0))
                    .into()
            } else {
                let radius = Self::icon_shape_radius(shape, 26.0);
                let fill = p.accent;
                container(Space::new())
                    .width(Length::Fixed(26.0))
                    .height(Length::Fixed(26.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(fill)),
                        border: Border { radius, ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            let ring = if on { p.accent } else { Color::TRANSPARENT };
            let soft = p.accent_soft;
            r = r.push(
                button(container(swatch).width(Length::Fixed(38.0)).height(Length::Fixed(38.0)).center_x(Length::Fixed(38.0)).center_y(Length::Fixed(38.0)))
                    .on_press(Message::SetIconShape(shape))
                    .padding(0)
                    .style(move |_, _| button::Style {
                        background: on.then_some(Background::Color(soft)),
                        border: Border { color: ring, width: if on { 2.0 } else { 0.0 }, radius: 12.0.into() },
                        ..Default::default()
                    }),
            );
        }
        row![
            text("Icon shape").size(13.0).color(p.text_muted).width(Length::Fixed(78.0)),
            r,
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    }

    /// An app icon (`size` square) with its notification count on the top-right corner (iOS);
    /// the icon unchanged when there is nothing new
    pub(crate) fn with_notif_badge<'a>(&self, icon: Element<'a, Message>, app_id: &str, size: f32) -> Element<'a, Message> {
        self.with_count_badge(icon, self.badge_counts.get(app_id).map_or(0, |n| *n as usize), size)
    }

    pub(crate) fn with_count_badge<'a>(&self, icon: Element<'a, Message>, n: usize, size: f32) -> Element<'a, Message> {
        if n == 0 {
            return icon;
        }
        let label = if n > 99 { "99+".to_owned() } else { n.to_string() };
        let d = (size * 0.36).clamp(17.0, 22.0);
        let w = d + (label.chars().count().saturating_sub(1)) as f32 * d * 0.42;
        // the system red (the palette's danger tone is pale in dark mode)
        let red = Color::from_rgb(0.96, 0.24, 0.20);
        let pill = container(
            text(label)
                .size(d * 0.62)
                .font(crate::lock_fonts::font(Weight::Semibold))
                .color(Color::WHITE)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fixed(w))
        .height(Length::Fixed(d))
        .center_x(Length::Fixed(w))
        .center_y(Length::Fixed(d))
        .style(move |_| container::Style {
            background: Some(Background::Color(red)),
            border: Border { radius: (d / 2.0).into(), ..Default::default() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            ..Default::default()
        });
        // on the corner, overhanging it a little like iOS (icon art keeps a small inset)
        stack![icon, pin(pill).x(size - w + d * 0.2 - size * 0.05).y(-d * 0.2 + size * 0.03)]
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into()
    }

    pub(crate) fn minus_badge<'a>(&self, key: String) -> Element<'a, Message> {
        button(
            container(enz_icon("minus").size(13.0).tint(Color::BLACK).into_element())
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .center_x(Length::Fixed(22.0))
                .center_y(Length::Fixed(22.0)),
        )
        .on_press(Message::RemoveHomeItem(key))
        .padding(0)
        .style(|_, st| button::Style {
            background: Some(Background::Color(match st {
                button::Status::Pressed => Color::from_rgb(0.78, 0.78, 0.80),
                _ => Color::from_rgba(0.93, 0.93, 0.95, 0.95),
            })),
            border: Border { radius: 11.0.into(), ..Default::default() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 4.0,
            },
            ..Default::default()
        })
        .into()
    }

    /// Android's drop outline: where the dragged item will land
    pub(crate) fn drop_outline<'a>(&self, size: Size, radius: f32) -> Element<'a, Message> {
        self.drop_outline_on(size, radius, Color::WHITE)
    }

    pub(crate) fn drop_outline_on<'a>(&self, size: Size, radius: f32, ink: Color) -> Element<'a, Message> {
        container(Space::new())
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: 0.18, ..ink })),
                border: Border { color: Color { a: 0.75, ..ink }, width: 2.0, radius: radius.into() },
                ..Default::default()
            })
            .into()
    }

    /// One app tile (icon + optional label) sized to a grid cell
    pub(crate) fn home_app_tile<'a>(&'a self, app: &'a DesktopApp, key: &str, idx: usize, cell: Size) -> Element<'a, Message> {
        let icon = self.home_tile_icon(cell);
        self.home_tile(self.with_notif_badge(self.home_icon(app, icon), &app.id, icon), &app.name, key, idx, cell)
    }

    fn home_tile_icon(&self, cell: Size) -> f32 {
        self.config.icon_size.clamp(40.0, 76.0).min(cell.width - 6.0)
    }

    /// A folder's tile, or the folder the dragged app would make with the app here
    pub(crate) fn home_folder_tile<'a>(&'a self, id: &str, page: usize, idx: usize, cell: Size) -> Option<Element<'a, Message>> {
        let icon = self.home_tile_icon(cell);
        if let Some(dragged) = self.folder_previewed(Some(page), idx) {
            let size = (icon * 1.18).min(cell.width);
            let top = ((cell.height - icon - if self.config.show_labels { 19.0 } else { 0.0 }) / 2.0 - (size - icon) / 2.0).max(0.0);
            return Some(
                container(self.folder_preview(id, dragged, size))
                    .width(Length::Fixed(cell.width))
                    .height(Length::Fixed(cell.height))
                    .center_x(Length::Fixed(cell.width))
                    .padding(Padding { top, ..Default::default() })
                    .into(),
            );
        }
        let name = self.config.home_folders.get(id).map_or("", |f| f.name.as_str());
        Some(self.home_tile(self.folder_icon(id, icon)?, name, id, idx, cell))
    }

    fn home_tile<'a>(&'a self, art: Element<'a, Message>, name: &str, key: &str, idx: usize, cell: Size) -> Element<'a, Message> {
        let is_dragged = self.dragging_home_icon.as_deref() == Some(key);
        let icon = self.config.icon_size.clamp(40.0, 76.0).min(cell.width - 6.0);
        if is_dragged && self.drag_pos.is_some() {
            // where it will land (Android's drop outline)
            let top = ((cell.height - icon - if self.config.show_labels { 19.0 } else { 0.0 }) / 2.0).max(0.0);
            return container(self.drop_outline(Size::new(icon + 8.0, icon + 8.0), icon * 0.3))
                .width(Length::Fixed(cell.width))
                .height(Length::Fixed(cell.height))
                .center_x(Length::Fixed(cell.width))
                .padding(Padding { top: (top - 4.0).max(0.0), ..Default::default() })
                .into();
        }
        let mut body = column![art]
            .spacing(5)
            .align_x(Alignment::Center);
        if self.config.show_labels {
            let max_chars = ((cell.width / 7.0) as usize).max(6);
            let name: String = if name.chars().count() > max_chars {
                format!("{}…", name.chars().take(max_chars - 1).collect::<String>())
            } else {
                name.to_owned()
            };
            body = body.push(wallpaper_label(name, 11.5));
        }
        let tile = container(body)
            .width(Length::Fixed(cell.width))
            .height(Length::Fixed(cell.height))
            .center_x(Length::Fixed(cell.width))
            .padding(Padding { top: ((cell.height - icon - if self.config.show_labels { 19.0 } else { 0.0 }) / 2.0).max(0.0), ..Default::default() });
        if self.grabbed_app.is_some() {
            return button(tile)
                .on_press(Message::PlaceGrabbedAt(idx))
                .padding(0)
                .style(|_, _| button::Style { background: None, ..Default::default() })
                .into();
        }
        // edit mode jiggles; a drag keeps the grid still so the cells are easy to aim at
        let jig: Element<'a, Message> = if self.home_edit && self.dragging_home_icon.is_none() {
            let phase = self.jiggle_phase + idx as f32 * 1.15;
            let (jx, jy) = (phase.sin() * 1.2, (phase * 2.0).cos() * 0.8);
            let pad = Padding {
                left: (2.0 + jx).max(0.0),
                right: (2.0 - jx).max(0.0),
                top: (2.0 + jy).max(0.0),
                bottom: (2.0 - jy).max(0.0),
            };
            let moved = container(tile).padding(pad);
            if self.home_edit && self.dragging_home_icon.is_none() {
                let badge_x = ((cell.width - icon) / 2.0 - 6.0).max(0.0);
                stack![moved, pin(self.minus_badge(key.to_owned())).x(badge_x).y(0.0)].into()
            } else {
                moved.into()
            }
        } else {
            tile.into()
        };
        let target = PressTarget::HomeIcon(key.to_owned());
        mouse_area(jig)
            .on_press(Message::PressStart(target.clone()))
            .on_release(Message::PressRelease(target))
            .into()
    }
}
