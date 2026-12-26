//! Home's sheets: customize, widget gallery, widget editor, app scale; the edit menu

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn sheet_frame<'a>(&'a self, title: &'a str, body: Element<'a, Message>, done: Message) -> Element<'a, Message> {
        let p = self.palette();
        let top_inset = self.status_bar_h();
        let header = row![
            text(title).size(20.0).color(p.text),
            Space::new().width(Length::Fill),
            enz_button("Done", done).kind(ButtonKind::Accent).into_element(),
        ]
        .align_y(Alignment::Center);
        let panel_bg = p.background;
        let panel = container(
            column![
                container(Space::new())
                    .width(Length::Fixed(38.0))
                    .height(Length::Fixed(5.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color { a: 0.25, ..p.text })),
                        border: Border { radius: 3.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                Space::new().height(Length::Fixed(10.0)),
                header,
                Space::new().height(Length::Fixed(12.0)),
                mobile_scroll(body).id(iced::widget::Id::new("home-sheet-scroll")).height(Length::Fill),
            ]
            .align_x(Alignment::Center),
        )
        .padding(Padding { top: 10.0, right: 16.0, bottom: NAV_BAR_H + 6.0, left: 16.0 })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.97, ..panel_bg })),
            border: Border { radius: iced::border::Radius::default().top(26.0), ..Default::default() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: Vector::new(0.0, -6.0),
                blur_radius: 30.0,
            },
            ..Default::default()
        });
        container(column![Space::new().height(Length::Fixed(top_inset + 22.0)), panel])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.42))),
                ..Default::default()
            })
            .into()
    }

    pub(crate) fn view_home_sheet<'a>(&'a self, sheet: &HomeSheet) -> Element<'a, Message> {
        match sheet {
            HomeSheet::Gallery(size) => self.view_widget_gallery(*size),
            HomeSheet::EditWidget(uid) => self.view_widget_editor(*uid),
            HomeSheet::Customize => self.view_customize_sheet(),
        }
    }

    /// Wallpaper thumbnails for the Customize sheet (selected one ringed)
    pub(crate) fn customize_wallpapers<'a>(&'a self) -> Element<'a, Message> {
        let p = self.palette();
        let mut r = row![].spacing(6);
        for idx in 0..wallpapers::WALLPAPERS.len() {
            let sel = self.config.wallpaper_id == idx;
            let ring = if sel { p.accent } else { Color::TRANSPARENT };
            r = r.push(
                button(
                    container(
                        container(wallpapers::wallpaper_thumb_view(idx))
                            .width(Length::Fixed(26.0))
                            .height(Length::Fixed(46.0))
                            .clip(true)
                            .style(|_| container::Style {
                                border: Border { radius: 8.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    )
                    .padding(2)
                    .style(move |_| container::Style {
                        border: Border { color: ring, width: 2.0, radius: 10.0.into() },
                        ..Default::default()
                    }),
                )
                .on_press(Message::SelectWallpaper(idx))
                .padding(0)
                .style(|_, _| button::Style { background: None, ..Default::default() }),
            );
        }
        // 15 wallpapers no longer fit the sheet's width: scroll sideways
        iced::widget::scrollable(r)
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new().width(0).scroller_width(0).margin(0),
            ))
            .width(Length::Fill)
            .into()
    }

    /// Live Home Screen customization: appearance, icon size, labels, material
    pub(crate) fn view_customize_sheet<'a>(&'a self) -> Element<'a, Message> {
        use enzui_core::theme_file::document::ModePreference as M;
        let p = self.palette();
        let pref = theme::current_mode_pref();
        let mode = row![
            enz_filter_chip("Light", pref == M::Light, Message::SetThemeMode(M::Light)).into_element(),
            enz_filter_chip("Dark", pref == M::Dark, Message::SetThemeMode(M::Dark)).into_element(),
            enz_filter_chip("Auto", pref == M::System, Message::SetThemeMode(M::System)).into_element(),
        ]
        .spacing(8);
        let icon = self.config.icon_size;
        let size_row = row![
            enz_icon("grid-3x3").size(14.0).tint(p.text_muted).into_element(),
            container(self.st_slider_bar(40.0..=76.0, icon, Message::SetIconSize)).width(Length::Fill),
            enz_icon("grid-2x2").size(20.0).tint(p.text_muted).into_element(),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let mut mats_a = row![].spacing(6);
        let mut mats_b = row![].spacing(6);
        for (i, (name, _)) in theme::PANEL_MATERIALS.iter().enumerate() {
            let chip = enz_filter_chip(*name, self.config.panel_glass as usize == i, Message::SetPanelGlass(i as u8)).into_element();
            if i < 4 { mats_a = mats_a.push(chip) } else { mats_b = mats_b.push(chip) }
        }
        let body = column![
            row![
                text("Customize").size(19.0).color(p.text),
                Space::new().width(Length::Fill),
                enz_circle_icon_btn("settings", Message::EditHomeScreen, &p),
                enz_button("Done", Message::CloseHomeSheet).kind(ButtonKind::Accent).into_element(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                mode,
                Space::new().width(Length::Fill),
                enz_filter_chip("Names", self.config.show_labels, Message::ToggleHomeLabels).into_element(),
            ]
            .align_y(Alignment::Center),
            size_row,
            self.icon_shape_row(),
            mats_a,
            mats_b,
            self.customize_wallpapers(),
        ]
        .spacing(10);
        // In-window "glass" has no real backdrop blur, so keep the panel near-opaque for legibility
        let bg = Color { a: 1.0, ..p.surface_elevated };
        let rim = Color { a: 0.14, ..p.text };
        let panel = container(body)
            .padding(Padding { top: 16.0, right: 18.0, bottom: 14.0, left: 18.0 })
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: rim, width: 1.0, radius: 28.0.into() },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.40),
                    offset: Vector::new(0.0, 8.0),
                    blur_radius: 30.0,
                },
                ..Default::default()
            });
        // Panel floats above the nav bar; the Home Screen above stays live for preview
        container(column![
            Space::new().height(Length::Fill),
            container(panel).padding(Padding { top: 0.0, right: 10.0, bottom: NAV_BAR_H + 8.0, left: 10.0 }),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    pub(crate) fn size_chips<'a>(&self, current: WidgetSize, on: impl Fn(WidgetSize) -> Message) -> Element<'a, Message> {
        let mut r = row![].spacing(8);
        for s in WidgetSize::ALL {
            r = r.push(enz_filter_chip(s.label(), s == current, on(s)).into_element());
        }
        r.into()
    }

    pub(crate) fn view_widget_gallery<'a>(&'a self, size: WidgetSize) -> Element<'a, Message> {
        let p = self.palette();
        let g = self.home_grid();
        let (cw, ch) = size.span(g.cols);
        let psize = Size::new(cw as f32 * g.cell_w - CELL_GAP, ch as f32 * g.cell_h - CELL_GAP);
        let mut list = column![
            self.size_chips(size, Message::GallerySize),
            Space::new().height(Length::Fixed(4.0)),
        ]
        .spacing(14)
        .width(Length::Fill)
        .align_x(Alignment::Center);
        for kind in WidgetKind::ALL {
            let preview = WidgetInstance { uid: 0, kind, size, opts: WidgetOptions::default() };
            let card = self.view_widget(&preview, psize);
            let item = column![
                row![
                    enz_icon(kind.icon()).size(16.0).tint(p.accent).into_element(),
                    column![
                        text(kind.title()).size(15.0).color(p.text),
                        text(kind.blurb()).size(12.0).color(p.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                    enz_button("Add", Message::AddWidget(kind)).kind(ButtonKind::Secondary).icon("plus").into_element(),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill),
                // Preview sits on a slice of the wallpaper so glass reads like on the Home Screen
                container(
                    stack![
                        container(wallpapers::wallpaper_view(self.config.wallpaper_id))
                            .width(Length::Fixed(psize.width + 24.0))
                            .height(Length::Fixed(psize.height + 24.0))
                            .clip(true),
                        container(card).padding(12),
                    ]
                )
                .style(|_| container::Style {
                    border: Border { radius: 20.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            ]
            .spacing(10)
            .align_x(Alignment::Center);
            list = list.push(item);
            list = list.push(enz_divider().into_element());
        }
        self.sheet_frame("Add Widget", list.into(), Message::CloseHomeSheet)
    }

    pub(crate) fn view_widget_editor<'a>(&'a self, uid: u32) -> Element<'a, Message> {
        let p = self.palette();
        let Some(w) = self.find_widget(uid) else {
            return self.sheet_frame("Edit Widget", text("Widget not found").into(), Message::CloseHomeSheet);
        };
        let g = self.home_grid();
        let (cw, ch) = w.size.span(g.cols);
        let psize = Size::new(cw as f32 * g.cell_w - CELL_GAP, ch as f32 * g.cell_h - CELL_GAP);
        let toks = mobile_pref_row_tokens();
        let o = w.opts.clone();
        // the location view (weather): search on top, results under it, above the keyboard
        if self.place_search.open {
            return self.sheet_frame("Location", self.place_search_view(uid, &o), Message::PlaceSearchOpen(false));
        }
        let sw = |title: &'static str, sub: &'static str, icon: &'static str, v: bool, f: fn(bool) -> WidgetOptMsg| -> Element<'a, Message> {
            enz_preferences_row(title)
                .subtitle(sub)
                .icon(icon)
                .tokens(toks)
                .switch(v, move |b| Message::WidgetOpt(uid, f(b)))
                .into_element()
        };
        let mut rows = column![].spacing(2);
        match w.kind {
            WidgetKind::Clock => {
                rows = rows
                    .push(sw("Analog face", "Show clock hands instead of digits", "clock", o.analog, WidgetOptMsg::Analog))
                    .push(enz_divider().into_element())
                    .push(sw("24-hour time", "Otherwise AM / PM", "timer", o.h24, WidgetOptMsg::H24));
            }
            WidgetKind::Calendar => {
                rows = rows.push(sw("Week starts Monday", "Otherwise Sunday", "calendar", o.week_monday, WidgetOptMsg::WeekMonday));
            }
            WidgetKind::Stack => {
                let members = o.stack_members();
                let mut first = true;
                for k in WidgetKind::ALL.into_iter().filter(|k| *k != WidgetKind::Stack) {
                    if !first {
                        rows = rows.push(enz_divider().into_element());
                    }
                    first = false;
                    rows = rows.push(
                        enz_preferences_row(k.title())
                            .icon(k.icon())
                            .tokens(toks)
                            .switch(members.contains(&k), move |_| Message::WidgetOpt(uid, WidgetOptMsg::StackToggle(k)))
                            .into_element(),
                    );
                }
            }
            WidgetKind::Contacts => {
                rows = rows.push(sw(
                    "Tap to message",
                    "Otherwise tapping a person calls them",
                    "message-circle",
                    o.contact_message,
                    WidgetOptMsg::ContactMessage,
                ));
            }
            WidgetKind::Weather => {
                rows = rows
                    .push(sw("Sky colours", "The card takes the colours of the sky", "cloud-sun", o.sky, WidgetOptMsg::Sky))
                    .push(enz_divider().into_element())
                    .push(sw("Fahrenheit", "Otherwise Celsius", "thermometer", o.fahrenheit, WidgetOptMsg::Fahrenheit));
            }
            _ => {}
        }
        rows = rows
            .push(enz_divider().into_element())
            .push(sw("Tinted", "Fill with your accent colour", "palette", o.tinted, WidgetOptMsg::Tinted));

        let mut body = column![
            container(
                stack![
                    container(wallpapers::wallpaper_view(self.config.wallpaper_id))
                        .width(Length::Fixed(psize.width + 24.0))
                        .height(Length::Fixed(psize.height + 24.0))
                        .clip(true),
                    container(self.view_widget(w, psize)).padding(12),
                ]
            ),
            self.size_chips(w.size, move |s| Message::ResizeWidget(uid, s)),
            enz_preferences_group(rows).bordered(true).into_element(),
        ]
        .spacing(14)
        .width(Length::Fill)
        .align_x(Alignment::Center);

        // City pickers (Weather city, Clock world city)
        let city_chips = |current: Option<usize>, allow_none: bool, mk: fn(Option<usize>) -> WidgetOptMsg| -> Element<'a, Message> {
            let mut wrap = column![].spacing(8);
            let mut r = row![].spacing(8);
            let mut n = 0;
            if allow_none {
                r = r.push(enz_filter_chip("Off", current.is_none(), Message::WidgetOpt(uid, mk(None))).into_element());
                n += 1;
            }
            for (i, (name, _, _)) in home::CITIES.iter().enumerate() {
                r = r.push(enz_filter_chip(*name, current == Some(i), Message::WidgetOpt(uid, mk(Some(i)))).into_element());
                n += 1;
                if n % 3 == 0 {
                    wrap = wrap.push(r);
                    r = row![].spacing(8);
                }
            }
            wrap.push(r).into()
        };
        match w.kind {
            WidgetKind::Weather => {
                body = body.push(enz_section_header("Location").into_element());
                body = body.push(self.place_picker(uid, &o));
            }
            // a stack showing the weather: its location too
            WidgetKind::Stack if o.stack_members().contains(&WidgetKind::Weather) => {
                body = body.push(enz_section_header("Weather location").into_element());
                body = body.push(self.place_picker(uid, &o));
            }
            WidgetKind::Clock => {
                body = body.push(enz_section_header("World clock").into_element());
                body = body.push(city_chips(o.world_city, true, WidgetOptMsg::WorldCity));
            }
            WidgetKind::Note => {
                body = body.push(enz_section_header("Note").into_element());
                body = body.push(
                    text_input("Write something…", &o.note)
                        .on_input(move |s| Message::WidgetOpt(uid, WidgetOptMsg::Note(s)))
                        .padding(12)
                        .size(15.0),
                );
            }
            _ => {}
        }
        body = body.push(Space::new().height(Length::Fixed(6.0)));
        body = body.push(
            enz_button("Remove Widget", Message::RemoveWidget(uid))
                .kind(ButtonKind::Destructive)
                .icon("trash-2")
                .into_element(),
        );
        let _ = p;
        self.sheet_frame(w.kind.title(), body.into(), Message::CloseHomeSheet)
    }

    /// Control Center card for the foreground app: pick how large its UI is drawn.
    /// Apps that cannot fit a phone width are detected automatically ("Auto").
    pub(crate) fn view_app_scale_card(&self) -> Option<Element<'_, Message>> {
        let w = self.hw.windows.iter().find(|w| w.active && !w.ghost)?;
        let p = self.palette();
        let fill = self.cc_fill();
        let app = self.find_app_for_window(&w.app_id, &w.title);
        let name = app.map(|a| a.name.clone()).unwrap_or_else(|| w.title.clone());
        let app_id = w.app_id.clone();
        let user = self.config.app_scales.get(&app_id).copied();
        let current = format!(
            "{}{:.0}%",
            if user.is_none() { "Auto · " } else { "" },
            100.0 / w.scale.max(0.1)
        );
        let mut chips = row![].spacing(4);
        for (label, sc) in APP_SCALES {
            let on = match user {
                None => sc == 0.0,
                Some(u) => (u - sc).abs() < 0.01,
            };
            let accent = p.accent;
            let idle = p.surface_hover;
            let ink = if on { chrome_style::legible(accent, Color::WHITE) } else { p.text };
            chips = chips.push(
                button(
                    container(text(label).size(11.5).color(ink))
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(28.0)),
                )
                .on_press(Message::SetAppScale(app_id.clone(), sc))
                .padding(0)
                .width(Length::Fill)
                .height(Length::Fixed(28.0))
                .style(move |_, st| button::Style {
                    background: Some(Background::Color(if on {
                        accent
                    } else if matches!(st, button::Status::Pressed) {
                        Color { a: 1.0, ..idle }
                    } else {
                        idle
                    })),
                    border: Border { radius: 14.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        let icon: Element<'_, Message> = match app {
            Some(a) => self.render_app_badge(a, 20.0, false),
            None => enz_icon("app-window").size(16.0).tint(p.accent).into_element(),
        };
        let card_border = Color { a: 0.08, ..p.border };
        Some(
            container(
                column![
                    row![
                        icon,
                        text(format!("{name} — display size")).size(13.5).color(p.text),
                        Space::new().width(Length::Fill),
                        text(current).size(12.0).color(p.text_muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    chips,
                ]
                .spacing(10),
            )
            .padding([12, 14])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border { color: card_border, width: 1.0, radius: 14.0.into() },
                ..Default::default()
            })
            .into(),
        )
    }

    /// Edit menu (Add Widget / Customize / Wallpaper), opening upward from the Edit pill
    pub(crate) fn view_edit_menu<'a>(&'a self) -> Element<'a, Message> {
        let p = self.palette();
        let ink = p.text;
        let pressed = p.overlay_pressed();
        let item = move |icon: &'static str, label: &'static str, msg: Message| -> Element<'a, Message> {
            button(
                row![enz_icon(icon).size(15.0).tint(ink).into_element(), text(label).size(14.0).color(ink)]
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .on_press(msg)
            .padding([10, 14])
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
        };
        let st = self.material_style(18.0);
        let bg = p.surface_elevated;
        let menu = container(
            column![
                item("plus", "Add Widget", Message::OpenWidgetGallery),
                item("palette", "Customize", Message::OpenCustomize),
                item("image", "Wallpaper", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Display))),
            ]
            .spacing(2),
        )
        .padding(6)
        .width(Length::Fixed(220.0))
        .style(move |_| container::Style { background: Some(Background::Color(bg)), ..st });
        column![
            Space::new().height(Length::Fill),
            container(menu).padding(Padding { left: 16.0, ..Default::default() }),
            Space::new().height(Length::Fixed(NAV_BAR_H + 8.0 + 76.0 + 12.0 + 40.0)),
        ]
        .into()
    }

    pub(crate) fn edit_pill<'a>(&'a self, label: &'static str, icon: Option<&'static str>, msg: Message, strong: bool) -> Element<'a, Message> {
        let p = self.palette();
        let st = self.material_style(18.0);
        let accent = p.accent;
        let ink = if strong { Color::WHITE } else { p.text };
        let mut r = row![].spacing(6).align_y(Alignment::Center);
        if let Some(i) = icon {
            r = r.push(enz_icon(i).size(13.0).tint(ink).into_element());
        }
        r = r.push(text(label).size(14.0).color(ink));
        let face: Element<'a, Message> = if strong {
            container(r).padding([7, 16]).style(move |_| {
                let mut st = st;
                st.background = Some(Background::Color(accent));
                st
            }).into()
        } else {
            self.glass(container(r).padding([7, 16]), [18.0; 4], Length::Shrink)
        };
        button(face)
        .on_press(msg)
        .padding(0)
        .style(|_, _| button::Style { background: None, ..Default::default() })
        .into()
    }
}

impl PhoneShell {
    /// A weather widget's location in its editor: where it is now (tap to change)
    fn place_picker(&self, _uid: u32, o: &WidgetOptions) -> Element<'static, Message> {
        let p = self.palette();
        let now = home::widget_place(o);
        let pressed = p.overlay_pressed();
        button(
            row![
                enz_icon("map-pin").size(18.0).tint(p.accent).into_element(),
                column![
                    text(now.name.clone()).size(15.5).color(p.text),
                    text(if now.region.is_empty() { "Weather shown for here".to_owned() } else { now.region.clone() })
                        .size(12.5)
                        .color(p.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                text("Change").size(14.0).color(p.accent),
                enz_icon("chevron-right").size(14.0).tint(p.text_subtle).into_element(),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .on_press(Message::PlaceSearchOpen(true))
        .padding([12, 14])
        .width(Length::Fill)
        .style(move |_, st| button::Style {
            background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pressed } else { p.surface_elevated })),
            border: Border { radius: 14.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// The location view: a search for any town (Open-Meteo), results right under it; before
    /// typing, a few quick picks
    fn place_search_view(&self, uid: u32, o: &WidgetOptions) -> Element<'static, Message> {
        use iced::widget::text_input;
        let p = self.palette();
        let pressed = p.overlay_pressed();
        let search = text_input("Search for a city or town", &self.place_search.query)
            .id(iced::widget::Id::new("place-search"))
            .on_input(Message::PlaceQuery)
            .padding([12, 14])
            .size(16.0)
            .width(Length::Fill)
            .style(move |_: &iced::Theme, status: text_input::Status| text_input::Style {
                background: Background::Color(p.surface_alt),
                border: Border {
                    color: match status {
                        text_input::Status::Focused { .. } => p.accent,
                        _ => p.border,
                    },
                    width: 1.0,
                    radius: 14.0.into(),
                },
                icon: p.text_muted,
                placeholder: p.text_subtle,
                value: p.text,
                selection: p.accent_soft,
            });
        let place_row = move |name: String, region: String, selected: bool, msg: Message| -> Element<'static, Message> {
            let tint = if selected { p.accent } else { p.text_muted };
            button(
                row![
                    enz_icon("map-pin").size(16.0).tint(tint).into_element(),
                    column![
                        text(name).size(15.5).color(if selected { p.accent } else { p.text }),
                        text(region).size(12.5).color(p.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .on_press(msg)
            .padding([10, 14])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                border: Border { radius: 12.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let s = &self.place_search;
        let mut list = column![].spacing(0).width(Length::Fill);
        let searching = s.query.trim().chars().count() >= 2;
        if searching {
            if s.loading && s.results.is_empty() {
                list = list.push(container(text("Searching…").size(14.0).color(p.text_muted)).padding([12, 14]));
            }
            if let Some(e) = &s.error {
                list = list.push(container(text(e.clone()).size(14.0).color(p.text_muted)).padding([12, 14]));
            }
            for place in &s.results {
                list = list.push(place_row(
                    place.name.clone(),
                    place.region.clone(),
                    false,
                    Message::WidgetOpt(uid, WidgetOptMsg::Place(place.clone())),
                ));
            }
        } else {
            for (i, (name, _, _)) in home::CITIES.iter().enumerate() {
                list = list.push(place_row(
                    (*name).to_owned(),
                    String::new(),
                    o.place.is_none() && o.city == i,
                    Message::WidgetOpt(uid, WidgetOptMsg::City(i)),
                ));
            }
        }
        let card = container(list).width(Length::Fill).padding(4).style(move |_| container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            border: Border { radius: 14.0.into(), ..Default::default() },
            ..Default::default()
        });
        column![
            search,
            text(if searching { "Results" } else { "Type a town's name, or pick one" }).size(12.5).color(p.text_muted),
            card,
            // room above the keyboard
            Space::new().height(Length::Fixed(300.0)),
        ]
        .spacing(10)
        .width(Length::Fill)
        .into()
    }
}
