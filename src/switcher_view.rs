//! The app switcher and its label atlas

use super::*;
use iced::widget::column;

impl PhoneShell {
    /// Transparent full-screen overlay under the compositor-rendered switcher cards:
    /// tint scrim (compositor adds live backdrop blur), empty state & "Clear all".
    pub(crate) fn view_switcher(&self) -> Element<'_, Message> {
        let p = self.palette();
        let dark = self.is_dark();
        let scrim = if dark {
            Color::from_rgba(0.03, 0.03, 0.05, 0.38)
        } else {
            Color::from_rgba(0.96, 0.96, 0.98, 0.30)
        };
        let ink = if dark { Color::WHITE } else { p.text };
        let has_apps = !self.hw.windows.is_empty();

        let body: Element<'_, Message> = if has_apps {
            let clear_bg = if dark {
                Color::from_rgba(1.0, 1.0, 1.0, 0.16)
            } else {
                Color::from_rgba(0.0, 0.0, 0.0, 0.08)
            };
            let clear_btn = button(
                row![
                    enz_icon("x").size(14.0).tint(ink).into_element(),
                    text("Clear all").size(14.0).color(ink),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .on_press(Message::SwitcherClearAll)
            .padding([9, 18])
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Pressed => Color { a: clear_bg.a * 2.0, ..clear_bg },
                    _ => clear_bg,
                })),
                border: Border {
                    radius: 20.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
            column![
                Space::new().height(Length::Fill),
                container(clear_btn).width(Length::Fill).center_x(Length::Fill),
                Space::new().height(Length::Fixed(NAV_BAR_H + 22.0)),
            ]
            .into()
        } else {
            container(
                column![
                    enz_icon("layers").size(34.0).tint(Color { a: 0.7, ..ink }).into_element(),
                    text("No recent apps").size(17.0).color(ink),
                    text("Apps you open will appear here")
                        .size(13.0)
                        .color(Color { a: 0.65, ..ink }),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        };

        mouse_area(
            container(body)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(scrim)),
                    ..Default::default()
                }),
        )
        .on_release(Message::CloseSwitcher)
        .into()
    }

    /// Off-screen label atlas: one row (icon + app name) per running window in the
    /// compositor's MRU order. The compositor crops row `i` above card `i`.
    pub(crate) fn view_switcher_labels(&self) -> Element<'_, Message> {
        let ink = Color::WHITE;
        let mut rows = column![].width(Length::Fixed(SWITCHER_LABEL_W));
        for w in self.hw.windows.iter().take(SWITCHER_LABEL_ROWS) {
            // the open Android app's card, by the name its frame shows
            let android = w
                .app_id
                .strip_prefix(desktop_apps::ANDROID_PREFIX)
                .map(|c| desktop_apps::android_app(c, self.android_open.as_ref().map_or(c, |(_, label)| label)));
            let app = android.as_ref().or_else(|| self.find_app_for_window(&w.app_id, &w.title));
            let name = app
                .map(|a| a.name.clone())
                .unwrap_or_else(|| if w.title.is_empty() { w.app_id.clone() } else { w.title.clone() });
            let icon: Element<'_, Message> = match app {
                Some(a) => self.render_app_badge(a, 24.0, false),
                None => enz_icon("app-window").size(20.0).tint(ink).into_element(),
            };
            let asleep = w.asleep() || self.lifecycle.is_frozen(w.pid);
            let mut label_row = row![icon, text(name).size(14.0).color(ink)]
                .spacing(8)
                .align_y(Alignment::Center);
            if asleep {
                label_row = label_row.push(
                    enz_icon("moon").size(12.0).tint(Color::from_rgba(1.0, 1.0, 1.0, 0.7)).into_element(),
                );
            }
            rows = rows.push(
                container(label_row)
                .padding(Padding { top: 0.0, right: 4.0, bottom: 0.0, left: 4.0 })
                .height(Length::Fixed(SWITCHER_LABEL_ROW_H))
                .center_y(Length::Fixed(SWITCHER_LABEL_ROW_H))
                .width(Length::Fixed(SWITCHER_LABEL_W)),
            );
        }
        container(rows)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Opening / closing the app switcher
    pub(crate) fn update_switcher(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ToggleSwitcher => {
                    self.context_menu = None;
                    bridge::send_command(&BridgeCommand::SwitcherToggle);
                    Task::none()
                }
                Message::CloseSwitcher => {
                    bridge::send_command(&BridgeCommand::SwitcherClose);
                    Task::none()
                }
                Message::SwitcherClearAll => {
                    let wins = self.hw.windows.clone();
                    for w in &wins {
                        self.lifecycle.card_closed(w.id, &wins);
                        bridge::send_command(&BridgeCommand::WmClose { id: w.id });
                    }
                    bridge::send_command(&BridgeCommand::SwitcherClose);
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
