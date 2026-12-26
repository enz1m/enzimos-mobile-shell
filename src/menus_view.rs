//! Context menus and popups anchored to an icon

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_context_menu(&self, menu: &ContextMenu) -> Element<'_, Message> {
        let p = self.palette();
        let pressed_col = p.overlay_pressed();

        let menu_item =
            |icon: &'static str, label: &'static str, color: Color, msg: Message| -> Element<'_, Message> {
                button(
                    row![
                        enz_icon(icon).size(16.0).tint(color).into_element(),
                        text(label).size(14.0).color(color),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .on_press(msg)
                .padding([11, 14])
                .width(Length::Fill)
                .style(move |_, status| button::Style {
                    background: match status {
                        button::Status::Pressed => Some(Background::Color(pressed_col)),
                        _ => None,
                    },
                    border: Border {
                        radius: 10.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .into()
            };

        let content: Element<'_, Message> = match menu {
            ContextMenu::HomeEmpty => column![
                text("Home Screen").size(15.0).color(p.text),
                menu_item("plus", "Add Widget", p.text, Message::OpenWidgetGallery),
                menu_item("palette", "Customize", p.text, Message::OpenCustomize),
                menu_item(
                    "image",
                    "Change Wallpaper",
                    p.text,
                    Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Display)),
                ),
                menu_item(
                    "sliders-horizontal",
                    "Phone Settings",
                    p.text,
                    Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Hub)),
                ),
                menu_item("grid-3x3", "All Apps Drawer", p.text, Message::OpenDrawer),
            ]
            .spacing(4)
            .width(Length::Fill)
            .into(),
            ContextMenu::Widget(uid) => {
                let w = self.find_widget(*uid);
                let title = w.map(|w| w.kind.title()).unwrap_or("Widget");
                let cur = w.map(|w| w.size);
                let uid = *uid;
                let mut sizes = row![].spacing(6);
                for sz in WidgetSize::ALL {
                    let on = cur == Some(sz);
                    let (cw, ch) = sz.span(4);
                    let (bw, bh) = (cw as f32 * 7.0, ch as f32 * 7.0);
                    let ink = if on { p.accent } else { p.text_muted };
                    sizes = sizes.push(
                        button(
                            container(
                                container(Space::new())
                                    .width(Length::Fixed(bw))
                                    .height(Length::Fixed(bh))
                                    .style(move |_| container::Style {
                                        border: Border { color: ink, width: 2.0, radius: 4.0.into() },
                                        ..Default::default()
                                    }),
                            )
                            .width(Length::Fixed(48.0))
                            .height(Length::Fixed(40.0))
                            .center_x(Length::Fixed(48.0))
                            .center_y(Length::Fixed(40.0)),
                        )
                        .on_press(Message::ResizeWidget(uid, sz))
                        .padding(0)
                        .style(move |_, st| button::Style {
                            background: Some(Background::Color(if on {
                                p.accent_soft
                            } else if matches!(st, button::Status::Pressed) {
                                pressed_col
                            } else {
                                Color::TRANSPARENT
                            })),
                            border: Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    );
                }
                column![
                    text(title).size(15.0).color(p.text),
                    container(sizes).width(Length::Fill).center_x(Length::Fill),
                    enz_divider().into_element(),
                    menu_item("pencil", "Edit Widget", p.text, Message::EditWidget(uid)),
                    menu_item("layout-grid", "Edit Home Screen", p.text, Message::EditHomeScreen),
                    menu_item("plus", "Add Widget", p.text, Message::OpenWidgetGallery),
                    menu_item("trash-2", "Remove Widget", p.danger, Message::RemoveWidget(uid)),
                ]
                .spacing(4)
                .width(Length::Fill)
                .into()
            }
            ContextMenu::AppInfo(id) if home::is_folder(id) => {
                let name = self.config.home_folders.get(id).map(|f| f.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("Folder");
                let in_dock = self.config.dock_ids.iter().any(|d| d == id);
                column![
                    container(text(name).size(15.0).color(p.text)).padding([6, 8]),
                    container(enz_divider().into_element()).padding([2, 6]),
                    menu_item("folder-open", "Open", p.text, Message::Folder(FolderMsg::Open(id.clone()))),
                    menu_item("pencil", "Rename", p.text, Message::Folder(FolderMsg::Rename(id.clone()))),
                    menu_item(
                        "circle-x",
                        if in_dock { "Remove from Dock" } else { "Remove from Home" },
                        p.danger,
                        Message::RemoveHomeItem(id.clone()),
                    ),
                    menu_item("layout-grid", "Edit Home Screen", p.text, Message::EnterHomeEdit),
                ]
                .spacing(2)
                .width(Length::Fill)
                .into()
            }
            ContextMenu::AppInfo(id) => {
                // Android's long-press menu: open, take it off Home / the dock, edit Home
                let in_dock = self.config.dock_ids.iter().any(|d| d == id);
                let mut col = self.popup_header(id);
                for sc in self.popup_shortcuts(id) {
                    col = col.push(sc);
                }
                let col = col
                    .push(menu_item("external-link", "Open", p.text, Message::LaunchAppById(id.clone())))
                    .push(menu_item(
                        "circle-x",
                        if in_dock { "Remove from Dock" } else { "Remove from Home" },
                        p.danger,
                        Message::RemoveHomeItem(id.clone()),
                    ))
                    .push(menu_item("layout-grid", "Edit Home Screen", p.text, Message::EnterHomeEdit));
                // a website shortcut can go altogether (it is no installed app to uninstall)
                if id.starts_with("enzim-web-") {
                    col.push(menu_item("trash-2", "Delete shortcut", p.danger, Message::DeleteWebShortcut(id.clone())))
                        .into()
                } else {
                    col.into()
                }
            }
        };

        let card_box = container(content)
            .padding(8)
            .width(Length::Fill)
            .style(move |_| popup_card_style(&p));

        let rows = match menu {
            ContextMenu::HomeEmpty => 6,
            ContextMenu::Widget(_) => 7,
            ContextMenu::AppInfo(id) => {
                4 + usize::from(id.starts_with("enzim-web-")) + self.find_app(id).map_or(0, |a| a.actions.len())
            }
        };
        self.anchored_popup(card_box.into(), self.menu_anchor, rows as f32 * 44.0 + 40.0, Message::CloseContextMenu)
    }

    /// A long-press menu next to what was pressed (Android / Pixel): above it when there is room,
    /// else below, centred on it and kept on screen; a light scrim takes the tap that closes it.
    /// No anchor: centred. `est_h` decides above / below (the popup's own height lays it out).
    pub(crate) fn anchored_popup<'a>(
        &self,
        card: Element<'a, Message>,
        anchor: Option<iced::Rectangle>,
        est_h: f32,
        close: Message,
    ) -> Element<'a, Message> {
        const W: f32 = 248.0;
        const GAP: f32 = 8.0;
        let top_min = self.status_bar_h() + 8.0;
        let scrim = |inner: Element<'a, Message>| -> Element<'a, Message> {
            button(inner)
                .on_press(close.clone())
                .padding(0)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_, _| button::Style {
                    background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.18))),
                    ..Default::default()
                })
                .into()
        };
        let Some(a) = anchor else {
            return scrim(
                container(card)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into(),
            );
        };
        let x = (a.x + a.width / 2.0 - W / 2.0).clamp(12.0, crate::screen::w() - W - 12.0);
        // (a card button: taps on the card's gaps don't fall through to the scrim)
        let card = button(container(card).width(Length::Fixed(W)))
            .on_press(Message::Noop)
            .padding(0)
            .style(|_, _| button::Style { background: None, ..Default::default() });
        let placed: Element<'a, Message> = if a.y - GAP - est_h >= top_min {
            // above: the card's bottom edge sits just over the icon
            container(card)
                .padding(Padding { left: x, ..Default::default() })
                .width(Length::Fill)
                .height(Length::Fixed(a.y - GAP))
                .align_y(iced::alignment::Vertical::Bottom)
                .into()
        } else {
            container(card)
                .padding(Padding { left: x, top: (a.y + a.height + GAP).min(crate::screen::h() - est_h - 12.0).max(top_min), ..Default::default() })
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };
        scrim(placed)
    }

    /// Closing menus, adding an app to Home
    pub(crate) fn update_menus(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::CloseDrawerMenu => {
                    self.drawer_menu = None;
                    Task::none()
                }
                Message::AddAppToHome(id) => {
                    self.drawer_menu = None;
                    self.grabbed_app = Some(id);
                    let page = self.page_target;
                    let t = self.place_grabbed(page, (0, 0));
                    bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                    // shown where it went (Android closes the App Library too)
                    let t2 = self.close_drawer();
                    Task::batch([t, t2])
                }
                Message::CloseContextMenu => {
                    self.context_menu = None;
                    self.sync_home_gestures();
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
