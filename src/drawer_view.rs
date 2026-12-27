//! The App Library (drawer): grid, search, long-press menu

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_drawer(&self) -> Element<'_, Message> {
        let p = self.palette();
        let query = self.drawer_search.trim().to_lowercase();

        let filtered = self.drawer_matches(&query);

        let handle = button(
            container(
                container(Space::new())
                    .width(Length::Fixed(40.0))
                    .height(Length::Fixed(4.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(p.border_strong)),
                        border: Border {
                            radius: 3.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding([6, 0]),
        )
        .on_press(Message::CloseDrawer)
        .padding(0)
        .width(Length::Fill)
        .style(|_, _| button::Style {
            background: None,
            ..Default::default()
        });

        let search = self.view_drawer_search();

        let base_cols = self.config.drawer_columns.clamp(3, 5) as usize;
        // At Larger text, cap at 4 columns so single-word app names (Calculator, Passwords,
        // Recorder, Reminders) fit without mid-word breaks while keeping uniform row height.
        let cols = if enzui_theme::text_scale::ui_px(1.0) > 1.12 {
            base_cols.min(4)
        } else {
            base_cols
        };
        let mut grid = column![].spacing(16).width(Length::Fill);
        // Suggestions (iOS App Library / Pixel drawer): open + recently launched apps
        if query.is_empty() {
            let mut seen: Vec<&str> = Vec::new();
            let mut sugg: Vec<&DesktopApp> = Vec::new();
            for w in &self.hw.windows {
                if let Some(a) = self.find_app_for_window(&w.app_id, &w.title) {
                    if !seen.contains(&a.id.as_str()) {
                        seen.push(a.id.as_str());
                        sugg.push(a);
                    }
                }
            }
            for id in &self.config.recent_apps {
                if let Some(a) = self.find_app(id) {
                    if !seen.contains(&a.id.as_str()) {
                        seen.push(a.id.as_str());
                        sugg.push(a);
                    }
                }
            }
            if !sugg.is_empty() {
                let mut r = row![].spacing(6).width(Length::Fill);
                for c in 0..cols {
                    match sugg.get(c) {
                        Some(app) => r = r.push(self.drawer_tile(app)),
                        None => r = r.push(Space::new().width(Length::Fill)),
                    }
                }
                let hair = Color { a: 0.12, ..p.text };
                grid = grid
                    .push(
                        text("Suggestions")
                            .size(enzui_theme::text_scale::ui_px(12.5))
                            .color(p.text_muted),
                    )
                    .push(r)
                    .push(container(Space::new()).width(Length::Fill).height(Length::Fixed(1.0)).style(
                        move |_| container::Style {
                            background: Some(Background::Color(hair)),
                            ..Default::default()
                        },
                    ));
            }
        }
        for chunk in filtered.chunks(cols) {
            let mut r = row![].spacing(6).width(Length::Fill);
            for c in 0..cols {
                match chunk.get(c) {
                    Some(app) => r = r.push(self.drawer_tile(app)),
                    None => r = r.push(Space::new().width(Length::Fill)),
                }
            }
            grid = grid.push(r);
        }
        if let Some(extras) = self.view_search_extras(&self.drawer_search) {
            grid = grid.push(extras);
        } else if !query.is_empty() && filtered.is_empty() {
            grid = grid.push(
                container(
                    column![
                        enz_icon("search").size(30.0).tint(p.text_subtle).into_element(),
                        text("No Results").size(17.0).color(p.text),
                        text(format!("Nothing matches \"{}\"", self.drawer_search.trim()))
                            .size(13.0)
                            .color(p.text_muted),
                    ]
                    .spacing(6)
                    .align_x(Alignment::Center),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .padding(Padding { top: 60.0, ..Padding::ZERO }),
            );
        }

        // The search bar floats at the bottom (in thumb reach) above the gesture strip and rides
        // up with the keyboard. The list runs on under it (nothing reflows or gets cut while the
        // keyboard moves); its end clears the bar so every row can be scrolled above it
        let lift = self.drawer_kb.lift();
        // a style's frame: the dock band stays at the bottom (the panel grew out of it), the bar
        // floats above it until the keyboard lifts it higher
        let frame = self.home_frame();
        let bar_bottom = match frame {
            Some(f) => (f.bottom + 2.0).max(NAV_BAR_H + 6.0 + lift),
            None => NAV_BAR_H + 6.0 + lift,
        };
        grid = grid.push(Space::new().height(Length::Fixed(DRAWER_SEARCH_H + bar_bottom + 12.0)));
        // the bar floats: no veil or fade, the list runs on under it; with the keyboard up the
        // gap between bar and keyboard is the panel's own (the list didn't peek through it)
        let band = if lift > 1.0 {
            let c = Color { a: 1.0, ..self.panel_background() };
            Some(c)
        } else {
            None
        };
        let search: Element<'_, Message> = column![
            container(search).width(Length::Fill).padding(Padding { top: 14.0, right: 16.0, bottom: 0.0, left: 16.0 }),
            container(Space::new().width(Length::Fill).height(Length::Fixed(bar_bottom)))
                .width(Length::Fill)
                .style(move |_| container::Style { background: band.map(Background::Color), ..Default::default() }),
        ]
        .width(Length::Fill)
        .into();
        let drawer_content = container(
            stack![
                container(
                    column![
                        handle,
                        // a pull down at the top closes the App Library (the compositor takes it
                        // from there): the list must not stretch and spring back as it leaves
                        mobile_scroll(grid)
                            .id(iced::widget::Id::new("drawer-list"))
                            .overscroll_start(false)
                            .on_scroll(|vp| Message::DrawerScrolled(vp.viewport.absolute_offset().y <= 1.0))
                            .height(Length::Fill),
                    ]
                    .spacing(8)
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .padding([0, 14]),
                match frame {
                    Some(f) => {
                        let color = f.color;
                        column![
                            Space::new().height(Length::Fill),
                            container(self.view_frame_dock_band(&f, true)).style(move |_| container::Style {
                                background: Some(Background::Color(color)),
                                ..Default::default()
                            }),
                        ]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                    }
                    None => Element::from(Space::new().width(Length::Fixed(0.0)).height(Length::Fixed(0.0))),
                },
                column![Space::new().height(Length::Fill), search].width(Length::Fill).height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(Padding {
            top: self.status_bar_h() + 6.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        })
        .width(Length::Fill)
        .height(Length::Fill);

        // Genuinely translucent frosted glass tint + crisp specular glass rim so the
        // compositor's live GPU backdrop blur of the Homescreen / running app shines through!
        // (a style's frame: the frame's colour)
        let glass_tint = self.panel_background();

        drawer_content
            .style(move |_| container::Style {
                background: Some(Background::Color(glass_tint)),
                ..Default::default()
            })
            .into()
    }

    /// The App Library search bar: a tall pill (liquid glass in the panel material, the
    /// opaque card recipe when Solid) with the search glyph, the field and a clear button
    pub(crate) fn view_drawer_search(&self) -> Element<'_, Message> {
        use iced::widget::text_input;
        let p = self.palette();
        // A stable fill keeps the hint readable over both icons and empty space.
        let fill = Color { a: 1., ..mix(p.surface_elevated, p.text, 0.08) };
        let ink = chrome_style::legible(fill, p.text);
        let muted = chrome_style::legible(fill, p.text_muted);
        let accent = p.accent;
        let field = text_input("Search apps, settings, people", &self.drawer_search)
            .id(iced::widget::Id::new("drawer-search"))
            .on_input(Message::DrawerSearchChanged)
            .on_submit(Message::DrawerSubmit)
            .size(16.5)
            .padding([14, 0])
            .width(Length::Fill)
            .style(move |_, _| text_input::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                icon: muted,
                placeholder: muted,
                value: ink,
                selection: Color { a: 0.35, ..accent },
            });
        let mut inner = row![
            enz_icon("search").size(19.0).tint(muted).into_element(),
            field,
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .height(Length::Fixed(DRAWER_SEARCH_H));
        if !self.drawer_search.is_empty() {
            let wash = Color { a: 0.12, ..ink };
            inner = inner.push(
                button(
                    container(enz_icon("x").size(14.0).tint(ink).into_element())
                        .center_x(Length::Fixed(28.0))
                        .center_y(Length::Fixed(28.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(wash)),
                            border: Border { radius: 14.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                )
                // a full-height hit area around the small disc
                .padding([12, 6])
                .on_press(Message::DrawerSearchClear)
                .style(|_, _| button::Style { background: None, ..Default::default() }),
            );
        }
        let body = container(inner).padding(Padding { top: 0.0, right: 8.0, bottom: 0.0, left: 18.0 }).width(Length::Fill);
        let r = DRAWER_SEARCH_H / 2.0;
        body.style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border { radius: r.into(), width: 1., color: Color { a: 0.12, ..ink } },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            },
            ..Default::default()
        })
        .into()
    }

    /// Apps matching a (lower-case, trimmed) drawer query. Name matches first (prefix of a word
    /// before substring), then keyword / id / exec / comment matches (iOS & Pixel search also find
    /// "pavu" → Volume Control, "browser" → Firefox)
    pub(crate) fn drawer_matches(&self, query: &str) -> Vec<&DesktopApp> {
        // the built-in Messages is left out while Chats is the texting app (one icon, not two)
        let chats = self.chats_app_id().is_some();
        let listed = |a: &&DesktopApp| !(chats && a.id == "builtin:messages");
        if query.is_empty() {
            return self.all_apps.iter().filter(listed).collect();
        }
        let mut ranked: Vec<(u8, &DesktopApp)> = self
            .all_apps
            .iter()
            .filter(listed)
            .filter_map(|a| {
                let name = a.name.to_lowercase();
                let rank = if name.starts_with(query) {
                    0
                } else if name.split_whitespace().any(|w| w.starts_with(query)) {
                    1
                } else if name.contains(query) {
                    2
                } else if a.keywords.split_whitespace().any(|w| w.starts_with(query)) {
                    3
                } else if a.keywords.contains(query) || a.comment.to_lowercase().contains(query) {
                    4
                } else {
                    return None;
                };
                Some((rank, a))
            })
            .collect();
        ranked.sort_by_key(|r| r.0);
        ranked.into_iter().map(|r| r.1).collect()
    }

    pub(crate) fn drawer_tile<'a>(&'a self, app: &'a DesktopApp) -> Element<'a, Message> {
        let p = self.palette();
        let target = PressTarget::DrawerIcon(app.id.clone());
        let (label_size, line_h, label_h) = Self::drawer_label_metrics();
        mouse_area(
            container(
                column![
                    self.with_notif_badge(
                        self.render_app_badge(app, self.config.drawer_icon_size.clamp(40.0, 72.0), false),
                        &app.id,
                        self.config.drawer_icon_size.clamp(40.0, 72.0),
                    ),
                    text(app.name.as_str())
                        .size(label_size)
                        .color(p.text)
                        .width(Length::Fill)
                        .align_x(Alignment::Center)
                        .align_y(iced::alignment::Vertical::Top)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                        .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(line_h)))
                        .height(Length::Fixed(label_h))
                        .ellipsis(iced::widget::text::Ellipsis::End),
                ]
                .spacing(5)
                .align_x(Alignment::Center)
                .width(Length::Fill),
            )
            .padding([4, 0])
            .width(Length::Fill)
            .center_x(Length::Fill),
        )
        .on_press(Message::PressStart(target.clone()))
        .on_release(Message::PressRelease(target))
        .into()
    }

    /// Scaled font size, line height, and uniform two-line box height for App Library labels
    /// so every row has identical height at every text size and labels never clip.
    pub(crate) fn drawer_label_metrics_for(scale: f32) -> (f32, f32, f32) {
        let label_size = 11.0 * scale;
        let line_h = (14.5 * scale).ceil();
        (label_size, line_h, line_h * 2.0)
    }

    pub(crate) fn drawer_label_metrics() -> (f32, f32, f32) {
        Self::drawer_label_metrics_for(enzui_theme::text_scale::ui_px(1.0))
    }

    /// The App Library's long-press popup (moving the finger instead drags the app onto Home)
    pub(crate) fn view_drawer_menu<'a>(&'a self, id: &str, at: iced::Rectangle) -> Element<'a, Message> {
        let p = self.palette();
        let pressed_col = p.overlay_pressed();
        let item = |icon: &'static str, label: &'static str, msg: Message| -> Element<'a, Message> {
            button(
                row![enz_icon(icon).size(16.0).tint(p.text).into_element(), text(label).size(14.0).color(p.text)]
                    .spacing(12)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            )
            .on_press(msg)
            .padding([11, 14])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed_col)),
                border: Border { radius: 12.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let on_home = self.folder_of(id).is_some()
            || self.config.dock_ids.iter().any(|d| d == id)
            || self.config.home_pages.iter().flatten().any(|it| matches!(it, HomeItem::App { id: x } if x == id));
        let mut col = self.popup_header(id);
        for sc in self.popup_shortcuts(id) {
            col = col.push(sc);
        }
        let mut col = col.push(item("external-link", "Open", Message::LaunchAppById(id.to_owned())));
        if !on_home {
            col = col.push(item("house-plus", "Add to Home screen", Message::AddAppToHome(id.to_owned())));
        }
        let hint = text(if on_home { "Drag to move it on Home" } else { "Or drag it onto Home" })
            .size(11.5)
            .color(p.text_muted);
        let col = col.push(container(hint).padding([4, 14]));
        let card = container(col).padding(8).width(Length::Fill).style(move |_| popup_card_style(&p));
        let rows = if on_home { 3.0 } else { 4.0 } + self.find_app(id).map_or(0, |a| a.actions.len()) as f32;
        self.anchored_popup(card.into(), Some(at), rows * 44.0 + 40.0, Message::CloseDrawerMenu)
    }

    /// Opening the App Library and its search
    pub(crate) fn update_drawer(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::OpenDrawer => self.open_drawer(),
                Message::OpenSearch => {
                    // iOS Spotlight-like: App Library with the search field focused (OSK follows text-input)
                    let t = self.open_drawer();
                    let osk = self.open_osk_window();
                    Task::batch([t, iced::widget::operation::focus(iced::widget::Id::new("drawer-search")), osk])
                }
                Message::CloseDrawer => self.close_drawer(),
                // The clear button keeps the field focused and the keyboard up (iOS / Pixel)
                Message::SettingsSearchSubmit => match self.settings_first_match() {
                    Some(m) => {
                        let t_osk = self.close_osk_window();
                        let unfocus = iced::widget::operation::focus(iced::widget::Id::new("__none__"));
                        Task::batch([t_osk, unfocus, self.update(m)])
                    }
                    None => Task::none(),
                },
                Message::DrawerSearchClear => {
                    self.drawer_search.clear();
                    let osk = self.open_osk_window();
                    Task::batch([iced::widget::operation::focus(iced::widget::Id::new("drawer-search")), osk])
                }
                Message::DrawerSearchChanged(s) => {
                    let first = self.drawer_search.is_empty() && !s.is_empty();
                    self.drawer_search = s;
                    // People for universal search, fetched once off the UI thread
                    if first && self.contacts.is_empty() && self.bridge_connected {
                        return Self::load_people_task();
                    }
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod drawer_metrics_tests {
    use super::*;

    #[test]
    fn drawer_label_box_is_two_full_lines_and_grows_with_text_scale() {
        let (sz_small, lh_small, h_small) = PhoneShell::drawer_label_metrics_for(1.0);
        assert_eq!(h_small, lh_small * 2.0);
        assert!(lh_small > sz_small);

        let (sz_large, lh_large, h_large) = PhoneShell::drawer_label_metrics_for(1.25);
        assert_eq!(h_large, lh_large * 2.0);
        assert!(sz_large > sz_small);
        assert!(h_large > h_small);
    }
}
