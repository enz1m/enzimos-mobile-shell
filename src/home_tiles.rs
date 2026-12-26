//! Home Screen icon tiles and their badges

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_home_icon_tile(&self, app: &DesktopApp, slot_idx: usize) -> Element<'_, Message> {
        let p = self.palette();
        let is_dragging_any = self.dragging_home_icon.is_some();
        let is_dragged = self.dragging_home_icon.as_deref() == Some(app.id.as_str());
        let short_name: String = if app.name.chars().count() > 11 {
            format!("{}…", app.name.chars().take(10).collect::<String>())
        } else {
            app.name.clone()
        };

        // While this icon is being dragged under the finger, leave a clean open gap in the grid
        // so surrounding icons visibly shift aside to make space for the drop!
        if is_dragged && self.drag_pos.is_some() {
            return container(Space::new().width(Length::Fixed(54.0)).height(Length::Fixed(73.0)))
                .padding(4)
                .width(Length::Fill)
                .center_x(Length::Fill)
                .into();
        }

        // iOS-style gentle jiggle while any homescreen icon is held/dragged (no selection border!)
        let (pad_left, pad_right, pad_top, pad_bottom) = if is_dragging_any {
            let phase = self.jiggle_phase + (slot_idx as f32) * 1.15;
            let jx = phase.sin() * 2.4;
            let jy = (phase * 2.0).cos() * 1.2;
            (
                (4.0 + jx).max(0.0),
                (4.0 - jx).max(0.0),
                (4.0 + jy).max(0.0),
                (4.0 - jy).max(0.0),
            )
        } else {
            (4.0, 4.0, 4.0, 4.0)
        };

        let icon_size = if is_dragged { 58.0 } else { 54.0 };
        let tile_body = column![
            self.render_app_badge(app, icon_size, false),
            text(short_name).size(11.0).color(p.text),
        ]
        .spacing(5)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        if self.grabbed_app.is_some() {
            return button(tile_body)
                .on_press(Message::PlaceGrabbedAt(slot_idx))
                .padding(4)
                .width(Length::Fill)
                .style(|_, _| button::Style {
                    background: None,
                    ..Default::default()
                })
                .into();
        }

        let target = PressTarget::HomeIcon(app.id.clone());
        mouse_area(
            container(tile_body)
                .padding(Padding {
                    top: pad_top,
                    right: pad_right,
                    bottom: pad_bottom,
                    left: pad_left,
                })
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .on_press(Message::PressStart(target.clone()))
        .on_release(Message::PressRelease(target))
        .into()
    }

    pub(crate) fn render_app_badge<'a>(&self, app: &DesktopApp, size: f32, _elevated: bool) -> Element<'a, Message> {
        // The themed artwork includes a safe margin. Generated tiles and Android
        // launcher bitmaps paint to the edge, so inset just their artwork.
        let cell = size;
        let size = if size >= 40. && (matches!(app.icon, AppIconSource::Fallback { .. }) || app.id.starts_with("android:")) {
            (size * 0.75).round()
        } else { size };
        container(self.badge_art(app, size)).center_x(cell).center_y(cell).into()
    }

    fn badge_art<'a>(&self, app: &DesktopApp, size: f32) -> Element<'a, Message> {
        let radius = (size * 0.28).round();

        match &app.icon {
            AppIconSource::Svg(path) => container(
                svg(svg::Handle::from_path(path))
                    .width(Length::Fixed(size))
                    .height(Length::Fixed(size)),
            )
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .into(),
            AppIconSource::Png(path) => container(
                image(image::Handle::from_path(path))
                    .width(Length::Fixed(size))
                    .height(Length::Fixed(size)),
            )
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .into(),
            AppIconSource::Fallback {
                lucide,
                grad_top,
                grad_bottom,
            } => {
                let top = *grad_top;
                let bottom = *grad_bottom;
                container(
                    enz_icon(*lucide)
                        .size(size * 0.48)
                        .tint(Color::WHITE)
                        .into_element(),
                )
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .center_x(Length::Fixed(size))
                .center_y(Length::Fixed(size))
                .style(move |_| container::Style {
                    background: Some(Background::Gradient(Gradient::Linear(
                        Linear::new(Radians(3.14))
                            .add_stop(0.0, top)
                            .add_stop(1.0, bottom),
                    ))),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: radius.into(),
                    },
                    ..Default::default()
                })
                .into()
            }
        }
    }
}
