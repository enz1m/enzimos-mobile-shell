//! Home's messages (handle_home) and its helpers: pages, weather, people, widget taps

use super::*;

impl PhoneShell {
    pub(super) fn offer_undo(&mut self, before: HomeLayout, label: &'static str) -> Task<Message> {
        let at = Instant::now();
        self.home_undo = Some(Removal { before, after: self.home_layout(), at, label });
        Task::perform(async { tokio::time::sleep(Duration::from_secs(5)).await }, move |_| Message::ExpireRemoval(at))
    }

    pub(crate) fn handle_home(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::UndoRemoval(at) | Message::ExpireRemoval(at) => {
                if self.home_undo.as_ref().is_some_and(|u| u.at == at)
                    && let Some(u) = self.home_undo.take()
                    && matches!(message, Message::UndoRemoval(_)) && u.available(self)
                {
                    self.restore_home_layout(u.before);
                }
                Task::none()
            }
            Message::PageTick => {
                if self.page_drag.is_some() { return Task::none(); }
                let dt = self.page_anim_tick.elapsed().as_secs_f32().clamp(0.001, 0.034);
                self.page_anim_tick = Instant::now();
                let target = self.page_target as f32;
                // Carry release velocity into a nearly critically damped spring;
                // sub-stepped so a late frame can't overshoot
                const K: f32 = 520.0;
                let c = 1.8 * K.sqrt();
                let steps = (dt / 0.004).ceil().max(1.0) as usize;
                let h = dt / steps as f32;
                for _ in 0..steps {
                    let a = -K * (self.page_pos - target) - c * self.page_vel;
                    self.page_vel += a * h;
                    self.page_pos += self.page_vel * h;
                }
                if (self.page_pos - target).abs() < 0.001 && self.page_vel.abs() < 0.02 {
                    self.page_pos = target;
                    self.page_vel = 0.0;
                }
                self.home_only()
            }
            Message::HomeScrolled(_) => Task::none(),
            Message::PageDragEnd => {
                // Resize handle released: snap to the nearest size
                if let Some((uid, rect, origin, cur)) = self.widget_resize.take() {
                    self.page_drag = None;
                    self.press_hold = None;
                    let size = self.resize_target(rect, origin, cur);
                    if self.find_widget(uid).map(|w| w.size != size).unwrap_or(false) {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                        return self.update(Message::ResizeWidget(uid, size));
                    }
                    return Task::none();
                }
                // A lifted finger ends any pending long-press → drag transition
                self.widget_drag_candidate = None;
                // Both the pressed control and the global lift listener may report this up.
                let Some((_, start, true)) = self.page_drag.take() else { return Task::none() };
                if self.page_last.take().is_none_or(|(t, _)| t.elapsed() > Duration::from_millis(80)) {
                    self.page_vel = 0.0;
                }
                self.press_hold = None;
                let dest = page_destination(start, self.page_pos, self.page_vel);
                self.go_to_page(dest)
            }
            Message::OpenWidgetGallery => {
                self.edit_menu_open = false;
                self.sys.refresh();
                let people = if self.contacts.is_empty() && self.bridge_connected {
                    Self::load_people_task()
                } else {
                    Task::none()
                };
                self.context_menu = None;
                self.builtin_view = BuiltinView::None;
                self.home_sheet = Some(HomeSheet::Gallery(WidgetSize::Small));
                self.sync_home_gestures();
                Task::batch([people, self.refresh_weather(false)])
            }
            Message::GallerySize(size) => {
                self.home_sheet = Some(HomeSheet::Gallery(size));
                Task::none()
            }
            Message::AddWidget(kind) => {
                let size = match self.home_sheet {
                    Some(HomeSheet::Gallery(s)) => s,
                    _ => WidgetSize::Small,
                };
                self.config.next_widget_uid += 1;
                let uid = self.config.next_widget_uid;
                let page = self.page_target.min(self.config.home_pages.len().saturating_sub(1));
                self.config.home_pages[page].insert(
                    0,
                    HomeItem::Widget(WidgetInstance { uid, kind, size, opts: WidgetOptions::default() }),
                );
                self.home_sheet = None;
                self.normalize_home();
                self.sync_home_gestures();
                bridge::send_command(&BridgeCommand::Haptic { ms: 14 });
                self.refresh_weather(false)
            }
            Message::OpenCustomize => {
                self.edit_menu_open = false;
                self.context_menu = None;
                self.home_sheet = Some(HomeSheet::Customize);
                self.sync_home_gestures();
                Task::none()
            }
            Message::CloseHomeSheet => {
                self.home_sheet = None;
                self.place_search = Default::default();
                desktop_apps::save_config(&self.config);
                self.sync_home_gestures();
                Task::none()
            }
            Message::EditWidget(uid) => {
                self.context_menu = None;
                self.home_sheet = Some(HomeSheet::EditWidget(uid));
                self.place_search = Default::default();
                self.sync_home_gestures();
                Task::none()
            }
            Message::RemoveWidget(uid) => {
                let before = self.home_layout();
                for pg in self.config.home_pages.iter_mut() {
                    pg.retain(|it| !matches!(it, HomeItem::Widget(w) if w.uid == uid));
                }
                self.context_menu = None;
                self.home_sheet = None;
                // the widget's cells stay empty (Android): nothing else moves
                self.normalize_home();
                self.sync_home_gestures();
                self.offer_undo(before, "Undo removal")
            }
            Message::WidgetResizeStart(uid, rect) => {
                self.widget_resize = Some((uid, rect, None, Point::ORIGIN));
                self.press_hold = None;
                self.page_drag = None;
                bridge::send_command(&BridgeCommand::Haptic { ms: 8 });
                Task::none()
            }
            Message::ResizeWidget(uid, size) => {
                self.resize_widget_in_place(uid, size);
                Task::none()
            }
            Message::WidgetOpt(uid, change) => {
                let mut refetch = false;
                if let Some(w) = self.find_widget_mut(uid) {
                    refetch = matches!(change, WidgetOptMsg::City(_) | WidgetOptMsg::Place(_));
                    change.apply(&mut w.opts);
                }
                desktop_apps::save_config(&self.config);
                if refetch {
                    // a place picked: back to the editor, keyboard away
                    let was_open = self.place_search.open;
                    self.place_search = Default::default();
                    let osk = if was_open { self.close_osk_window() } else { Task::none() };
                    return Task::batch([osk, self.refresh_weather(false)]);
                }
                Task::none()
            }
            Message::PlaceSearchOpen(open) => {
                self.place_search = home::PlaceSearch { open, ..Default::default() };
                // (the editor's scroll position doesn't carry over: the search field is on top)
                let top = iced::widget::operation::snap_to(
                    iced::widget::Id::new("home-sheet-scroll"),
                    iced::widget::operation::RelativeOffset::START,
                    iced::widget::operation::Animation::Instant,
                );
                if open {
                    let osk = self.open_osk_window();
                    Task::batch([top, iced::widget::operation::focus(iced::widget::Id::new("place-search")), osk])
                } else {
                    Task::batch([top, self.close_osk_window()])
                }
            }
            Message::PlaceQuery(q) => {
                let seq = self.place_search.seq + 1;
                self.place_search.seq = seq;
                self.place_search.query = q.chars().take(60).collect();
                self.place_search.error = None;
                let q = self.place_search.query.trim().to_owned();
                if q.chars().count() < 2 {
                    self.place_search.results.clear();
                    self.place_search.loading = false;
                    return Task::none();
                }
                self.place_search.loading = true;
                home::PLACE_SEARCH_SEQ.store(seq, std::sync::atomic::Ordering::Relaxed);
                Task::perform(
                    async move {
                        // typing on: this one is skipped
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        if home::PLACE_SEARCH_SEQ.load(std::sync::atomic::Ordering::Relaxed) != seq {
                            return Err(String::new());
                        }
                        tokio::task::spawn_blocking(move || home::search_places(&q))
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    move |r| Message::PlaceResults(seq, r),
                )
            }
            Message::PlaceResults(seq, res) => {
                if seq == self.place_search.seq {
                    self.place_search.loading = false;
                    match res {
                        Ok(list) => {
                            self.place_search.error = list.is_empty().then(|| "No place by that name".to_owned());
                            self.place_search.results = list;
                        }
                        Err(e) if e.is_empty() => {}
                        Err(_) => self.place_search.error = Some("Couldn't search (no connection?)".to_owned()),
                    }
                }
                Task::none()
            }
            Message::WeatherLoaded(city, res) => {
                self.weather_pending.remove(&city);
                match res {
                    Ok(d) => {
                        self.weather.insert(city, d);
                    }
                    Err(e) => log::warn!("weather fetch failed: {e}"),
                }
                Task::none()
            }
            Message::SysTick => {
                self.sys.refresh();
                Task::none()
            }
            Message::EnterHomeEdit => {
                self.context_menu = None;
                self.home_edit = true;
                self.edit_menu_open = false;
                self.sync_home_gestures();
                Task::none()
            }
            Message::ExitHomeEdit => {
                self.home_edit = false;
                self.edit_menu_open = false;
                self.widget_drag_candidate = None;
                self.normalize_home();
                self.sync_home_gestures();
                Task::none()
            }
            Message::ToggleEditMenu => {
                self.edit_menu_open = !self.edit_menu_open;
                Task::none()
            }
            Message::RemoveHomeItem(key) => {
                let before = self.home_layout();
                // from the app's menu: closes it; a dock icon leaves the dock
                self.context_menu = None;
                self.config.dock_ids.retain(|d| *d != key);
                for pg in self.config.home_pages.iter_mut() {
                    pg.retain(|it| it.key() != key);
                }
                for f in self.config.home_folders.values_mut() {
                    f.apps.retain(|a| *a != key);
                }
                self.tidy_folders();
                bridge::send_command(&BridgeCommand::Haptic { ms: 14 });
                self.normalize_home();
                self.offer_undo(before, "Undo removal")
            }
            Message::EditHomeScreen => {
                self.context_menu = None;
                self.open_builtin_view(BuiltinView::Settings(SettingsPage::Appearance))
            }
            Message::SetIconShape(v) => {
                self.config.icon_shape = v.min(4);
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            Message::SetIconSize(v) => {
                self.config.icon_size = v.clamp(40.0, 76.0).round();
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            Message::SetHomeColumns(c) => {
                self.config.home_columns = c.clamp(3, 6);
                self.normalize_home();
                Task::none()
            }
            Message::ToggleHomeLabels => {
                self.config.show_labels = !self.config.show_labels;
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            Message::SetPanelGlass(i) => {
                self.config.panel_glass = i.min(theme::PANEL_MATERIALS.len() as u8 - 1);
                // each material starts from its own optical numbers
                self.config.glass_tuning = None;
                self.config.panel_glass_fx = None;
                desktop_apps::save_config(&self.config);
                self.push_glass_to_compositor();
                Task::none()
            }
            Message::SetAccent(c) => {
                if let Err(e) = theme::set_accent(c) {
                    self.status_toast = Some(e);
                }
                Task::none()
            }
            Message::SetTextScale(v) => {
                if let Err(e) = theme::set_text_scale(v) {
                    self.status_toast = Some(e);
                }
                Task::none()
            }
            Message::SetControlSize(i) => {
                if let Err(e) = theme::set_control_size(i) {
                    self.status_toast = Some(e);
                }
                Task::none()
            }
            Message::SetFloatingNav(on) => {
                if let Err(e) = theme::set_floating_nav(on) {
                    self.status_toast = Some(e);
                }
                Task::none()
            }
            Message::SetCorners(i) => {
                if let Err(e) = theme::set_corners(i) {
                    self.status_toast = Some(e);
                }
                Task::none()
            }
            Message::SetThemeMode(m) => self.set_theme_mode(m),
            Message::SetAppScale(app_id, scale) => {
                if scale > 0.0 {
                    self.config.app_scales.insert(app_id.clone(), scale);
                } else {
                    self.config.app_scales.remove(&app_id);
                }
                desktop_apps::save_config(&self.config);
                bridge::send_command(&BridgeCommand::SetAppScale { app_id, scale });
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Tap on a widget opens its app (or the editor for notes)
    pub(crate) fn widget_tapped(&mut self, uid: u32) -> Task<Message> {
        let Some(w) = self.find_widget(uid).cloned() else { return Task::none() };
        let kind = if w.kind == WidgetKind::Stack { w.opts.stack_current() } else { w.kind };
        let target = match kind {
            // the built-in Clock (alarms, timers) — not GNOME Clocks
            WidgetKind::Clock => Some("builtin:clock"),
            WidgetKind::Weather => Some("org.gnome.Weather.desktop"),
            WidgetKind::Calendar => Some("org.gnome.Calendar.desktop"),
            WidgetKind::Battery => {
                return self.open_builtin_view(BuiltinView::Settings(SettingsPage::Battery));
            }
            WidgetKind::System => {
                return self.open_builtin_view(BuiltinView::Settings(SettingsPage::About));
            }
            WidgetKind::Note => {
                self.home_sheet = Some(HomeSheet::EditWidget(uid));
                self.place_search = Default::default();
                self.sync_home_gestures();
                return Task::none();
            }
            WidgetKind::Toggles | WidgetKind::Contacts | WidgetKind::Stack => None,
            WidgetKind::Music => ["dev.enzim.Music.desktop", "org.kde.elisa.desktop", "org.kde.vvave.desktop"]
                .into_iter()
                .find(|id| self.find_app(id).is_some()),
        };
        match target {
            Some(id) if self.find_app(id).is_some() => self.launch_by_id(id),
            _ => Task::none(),
        }
    }

    /// Fetch weather for every city used by a weather widget if missing / older than 20 min
    pub(crate) fn refresh_weather(&mut self, force: bool) -> Task<Message> {
        let mut places: Vec<home::Place> = self
            .config
            .home_pages
            .iter()
            .flatten()
            .filter_map(|it| match it {
                HomeItem::Widget(w)
                    if w.kind == WidgetKind::Weather
                        || (w.kind == WidgetKind::Stack && w.opts.stack_members().contains(&WidgetKind::Weather)) =>
                {
                    Some(home::widget_place(&w.opts))
                }
                _ => None,
            })
            .collect();
        if let Some(HomeSheet::Gallery(_)) = self.home_sheet {
            places.push(home::Place::from_city(0));
        }
        places.sort_by_key(|p| p.key());
        places.dedup_by_key(|p| p.key());
        let mut tasks = Vec::new();
        for place in places {
            let c = place.key();
            let stale = self
                .weather
                .get(&c)
                .and_then(|d| d.fetched)
                .map(|t| t.elapsed() > Duration::from_secs(20 * 60))
                .unwrap_or(true);
            if (stale || force) && !self.weather_pending.contains(&c) {
                self.weather_pending.insert(c.clone());
                let (lat, lon) = (place.lat, place.lon);
                tasks.push(Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || home::fetch_weather(lat, lon))
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    move |r| Message::WeatherLoaded(c.clone(), r),
                ));
            }
        }
        Task::batch(tasks)
    }

    /// Contacts + call log for the Favourites widget, off the UI thread (the bridge query can
    /// take seconds when the provider is empty or slow)
    pub(crate) fn load_people_task() -> Task<Message> {
        Task::perform(
            async { futures::join!(crate::phone_api::contacts(), crate::phone_api::call_history()) },
            |(c, l)| Message::PeopleLoaded(c, l),
        )
    }

    /// Folders with fewer than two apps left dissolve
    pub(super) fn tidy_folders(&mut self) {
        let c = &mut self.config;
        home::tidy_folders(&mut c.home_folders, &mut c.home_pages, &mut c.home_cells, &mut c.dock_ids);
        if self.open_folder.as_ref().is_some_and(|o| !self.config.home_folders.contains_key(&o.id)) {
            self.open_folder = None;
        }
    }

    pub(crate) fn normalize_home(&mut self) {
        let g = self.home_grid();
        home::normalize_pages(&mut self.config.home_pages, &mut self.config.home_cells, g.cols, g.rows);
        let max = self.config.home_pages.len().saturating_sub(1);
        if self.page_target > max {
            self.page_target = max;
        }
        desktop_apps::save_config(&self.config);
    }

    /// Animate the pages scrollable to `page`
    pub(crate) fn go_to_page(&mut self, page: usize) -> Task<Message> {
        let max = self.config.home_pages.len().saturating_sub(1);
        self.page_target = page.min(max);
        if self.config.reduce_motion {
            self.page_pos = self.page_target as f32;
            self.page_vel = 0.0;
        }
        self.page_anim_tick = Instant::now();
        // (the velocity stays: the spring starts from the finger's motion)
        self.sync_home_gestures();
        Task::none()
    }
}

fn page_destination(start: f32, position: f32, velocity: f32) -> usize {
    let base = start.round();
    let delta = position - base;
    let step = if velocity.abs() >= 0.65 {
        velocity.signum()
    } else if delta.abs() >= 0.25 {
        delta.signum()
    } else {
        0.0
    };
    (base + step) as usize
}

#[test]
fn page_distance_and_flick_are_independent() {
    assert_eq!(page_destination(1.0, 0.76, 0.0), 1);
    assert_eq!(page_destination(1.0, 0.75, 0.0), 0);
    assert_eq!(page_destination(0.0, 0.06, 0.65), 1);
    assert_eq!(page_destination(1.0, 0.94, -0.65), 0);
    assert_eq!(page_destination(0.0, -0.1, -3.0), 0);
}
