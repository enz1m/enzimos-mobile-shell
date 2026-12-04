//! Opening apps and built-in views, matching windows to apps, app lifecycle, badges, schedules

use super::*;

impl PhoneShell {
    pub(crate) fn open_builtin_view(&mut self, view: BuiltinView) -> Task<Message> {
        // Settings, Phone and Messages are their own apps: the shell launches them (there)
        if !settings_app::settings_mode() {
            use settings_app::AppKind;
            match view {
                BuiltinView::Settings(page) => return self.launch_settings_app(Some(page)),
                BuiltinView::Phone(tab) => {
                    let r = match tab {
                        PhoneTab::Keypad => "keypad",
                        PhoneTab::Recents => "recents",
                        PhoneTab::Contacts => "contacts",
                    };
                    return self.launch_builtin_app(AppKind::Phone, Some(r.to_owned()));
                }
                BuiltinView::Messages => {
                    if let Some(chats) = self.chats_app_id() {
                        return self.launch_by_id(&chats);
                    }
                    return self.launch_builtin_app(AppKind::Messages, Some("list".to_owned()));
                }
                BuiltinView::Clock => return self.launch_builtin_app(AppKind::Clock, None),
                BuiltinView::Recorder => return self.launch_builtin_app(AppKind::Recorder, None),
                BuiltinView::Reminders => return self.launch_builtin_app(AppKind::Reminders, None),
                BuiltinView::Passwords => return self.launch_builtin_app(AppKind::Passwords, None),
                _ => {}
            }
        }
        let prev_view = self.builtin_view;
        // a step back up to the page before (its scroll position is kept)
        let going_up = matches!((prev_view, view), (BuiltinView::Settings(from), BuiltinView::Settings(to)) if self.settings_back(from) == Some(to));
        // a sub-page opened from another page than its parent: Back returns there
        if let (BuiltinView::Settings(from), BuiltinView::Settings(to)) = (prev_view, view)
            && !going_up
            && from != to
            && settings_app::settings_parent(to).is_some_and(|parent| parent != SettingsPage::Hub)
        {
            self.settings_return.retain(|(sub, _)| *sub != to);
            self.settings_return.push((to, from));
        }
        self.builtin_view = view;
        // leaving Fingerprints mid-enrollment stops it
        if view != BuiltinView::Settings(SettingsPage::Fingerprints) && self.fp.enroll.take().is_some() {
            bridge::send_command(&BridgeCommand::FingerprintEnrollCancel);
        }
        if let (BuiltinView::Settings(p), true) = (view, settings_app::settings_mode()) {
            settings_app::remember_page(p);
        }
        self.context_menu = None;
        self.grabbed_app = None;
        self.abort_home_drag();
        self.status_toast = None;
        self.sync_home_gestures();
        let (t1, t2) = if settings_app::settings_mode() {
            (Task::none(), Task::none())
        } else {
            bridge::send_command(&BridgeCommand::WmHome);
            (self.close_shade_window(), self.close_drawer())
        };
        // Bridge data loads off the UI thread; the view fills in when it arrives
        let mut fetches: Vec<Task<Message>> = Vec::new();
        if let BuiltinView::Settings(pg) = view {
            fetches.extend(system_view::tasks_for(pg));
            if pg == SettingsPage::Storage {
                self.system.storage = None;
            }
            if pg == SettingsPage::Reset {
                self.system.status = None;
            }
        }
        match view {
            BuiltinView::Settings(SettingsPage::Network) => {
                fetches.push(fetch_items(BridgeCommand::GetWifiNetworks, Message::WifiLoaded));
                fetches.push(self.update_hotspot(crate::hotspot::HotMsg::Load));
            }
            BuiltinView::Settings(SettingsPage::Mobile | SettingsPage::SimDetail | SettingsPage::Hub) => {
                fetches.push(Self::load_mobile_info_task());
            }
            BuiltinView::Settings(SettingsPage::Battery) => {
                fetches.push(Task::perform(
                    async {
                        tokio::task::spawn_blocking(|| bridge::service(serde_json::json!({ "op": "battery.care" }), Duration::from_secs(12))).await.ok().flatten()
                    },
                    Message::BatteryCare,
                ));
            }
            BuiltinView::Settings(SettingsPage::Ai) => {
                fetches.push(Self::ai_ready_task());
            }
            BuiltinView::Settings(SettingsPage::Accounts) => {
                self.dav.note = None;
                fetches.push(crate::dav_view::status_task());
            }
            BuiltinView::Settings(SettingsPage::PhoneLink) => {
                self.link_note = None;
                fetches.push(crate::link::status_task());
            }
            BuiltinView::Settings(SettingsPage::Fingerprints) => {
                fetches.push(fingerprints_view::load_task());
            }
            BuiltinView::Settings(SettingsPage::Bluetooth) => {
                fetches.push(fetch_items(BridgeCommand::GetBluetoothDevices, Message::BtDevicesLoaded));
            }
            BuiltinView::Settings(SettingsPage::Apps) => {
                self.default_app_picker = None;
                fetches.push(default_apps::load_task());
            }
            BuiltinView::Settings(SettingsPage::Sound) => {
                self.sound_picker = None;
                fetches.push(sound_view::load_task());
                fetches.push(sound_view::load_system_task());
            }
            BuiltinView::Settings(SettingsPage::Android) => {
                self.android_loading = true;
                self.android_manage.loading = true;
                fetches.push(fetch_items(BridgeCommand::GetAndroidApps, |l| {
                    Message::Android(android_view::AndroidMsg::Loaded(l))
                }));
                fetches.push(android_view::load_manage_task());
            }
            BuiltinView::Phone(PhoneTab::Recents) | BuiltinView::Phone(PhoneTab::Contacts) => {
                if matches!(view, BuiltinView::Phone(PhoneTab::Recents)) {
                    // Recents seen: Telecom marks missed calls read, the missed-call notification goes
                    fetches.push(Task::perform(
                        async {
                            let _ = tokio::task::spawn_blocking(|| {
                                bridge::service(serde_json::json!({ "op": "calls.seen" }), Duration::from_secs(3))
                            })
                            .await;
                        },
                        |_| Message::Noop,
                    ));
                }
                fetches.push(Self::load_people_task());
                if self.mobile.is_none() {
                    fetches.push(Self::load_mobile_info_task());
                }
            }
            BuiltinView::Settings(SettingsPage::Security) => {
                fetches.push(Task::perform(phone_api::permissions(), Message::PermsLoaded));
                android_lock_view::status_task();
            }
            BuiltinView::Phone(PhoneTab::Keypad) => {
                // which SIMs can call (the keypad's SIM chip)
                fetches.push(Self::load_mobile_info_task());
            }
            BuiltinView::Messages => {
                fetches.push(Task::perform(phone_api::messages(), Message::SmsLoaded));
                if self.sims.is_empty() {
                    fetches.push(Task::perform(phone_api::sims(), Message::SimsLoaded));
                }
                if self.contacts.is_empty() {
                    fetches.push(Self::load_people_task());
                }
                self.sms_thread = None;
                self.sms_new = false;
            }
            BuiltinView::Clock => fetches.push(clock_app::load_task()),
            _ => {}
        }
        if !matches!(view, BuiltinView::Settings(SettingsPage::Hub)) {
            self.settings_query.clear();
        }
        let t_osk = if settings_app::settings_mode() { Task::none() } else { self.close_osk_window() };
        // Each Settings page starts at the top (pages share one scrollable widget slot); going
        // back up to a page returns to where it was left on it
        let back_up_to = match view {
            BuiltinView::Settings(to) if going_up => self.settings_scroll.get(&to).copied(),
            _ => None,
        };
        if let BuiltinView::Settings(to) = view {
            if back_up_to.is_none() {
                self.settings_scroll.remove(&to);
            }
        }
        let t3 = if let Some(y) = back_up_to {
            iced::widget::operation::scroll_to(
                iced::widget::Id::new("settings-scroll"),
                iced::widget::operation::AbsoluteOffset { x: None, y: Some(y) },
                iced::widget::operation::Animation::Instant,
            )
        } else if matches!(view, BuiltinView::Settings(_)) {
            iced::widget::operation::snap_to(
                iced::widget::Id::new("settings-scroll"),
                iced::widget::operation::RelativeOffset::START,
                iced::widget::operation::Animation::Instant,
            )
        } else {
            Task::none()
        };
        Task::batch([t1, t2, t3, t_osk, Task::batch(fetches)])
    }

    pub(crate) fn launch_by_id(&mut self, id: &str) -> Task<Message> {
        if let Some(gate) = self.app_lock_gate(id) {
            return gate;
        }
        self.mark_badge_seen(id);
        self.drawer_menu = None;
        match id {
            "builtin:settings" => return self.launch_settings_app(None),
            // as they were (or their start screen)
            "builtin:phone" => return self.launch_builtin_app(settings_app::AppKind::Phone, None),
            "builtin:messages" => {
                if let Some(chats) = self.chats_app_id() {
                    return self.launch_by_id(&chats);
                }
                return self.launch_builtin_app(settings_app::AppKind::Messages, None);
            }
            "builtin:clock" => return self.launch_builtin_app(settings_app::AppKind::Clock, None),
            "builtin:recorder" => return self.launch_builtin_app(settings_app::AppKind::Recorder, None),
            "builtin:reminders" => return self.launch_builtin_app(settings_app::AppKind::Reminders, None),
            "builtin:passwords" => return self.launch_builtin_app(settings_app::AppKind::Passwords, None),
            // Contacts: the Phone app's contacts
            "builtin:contacts" => return self.launch_builtin_app(settings_app::AppKind::Phone, Some("contacts".to_owned())),
            _ => {}
        }
        if let Some(component) = id.strip_prefix(desktop_apps::ANDROID_PREFIX) {
            let component = component.to_owned();
            self.config.recent_apps.retain(|x| x != id);
            self.config.recent_apps.insert(0, id.to_owned());
            self.config.recent_apps.truncate(8);
            desktop_apps::save_config(&self.config);
            return self.open_android_app(&component);
        }
        if let Some(mut app) = self.find_app(id).cloned() {
            // an app shortcut: its own command (a running app gets it too: Firefox opens the
            // private window in the instance that is up)
            let action = self.pending_action.take();
            if let Some(exec) = action.clone() {
                app.exec = exec;
            }
            self.config.recent_apps.retain(|x| x != &app.id);
            self.config.recent_apps.insert(0, app.id.clone());
            self.config.recent_apps.truncate(8);
            desktop_apps::save_config(&self.config);
            // a website shortcut belongs to the browser's window (thawed first: a suspended
            // browser cannot take the address its launcher hands over)
            let web = app.id.starts_with("enzim-web-");
            let window = self.find_window_for_app(&app).or_else(|| {
                web.then(|| self.find_app("org.enzim.Browser.desktop").cloned())
                    .flatten()
                    .and_then(|browser| self.find_window_for_app(&browser))
            });
            if let Some(win_id) = window {
                self.lifecycle.thaw_window(win_id, &self.hw.windows);
                // a website shortcut: the browser is up, but it must still be told which site
                // (its launcher hands the address to the running browser)
                if web || action.is_some() {
                    desktop_apps::launch_desktop_app(&app);
                }
                bridge::send_command(&BridgeCommand::WmFocus { id: win_id });
                self.last_launched = None;
            } else {
                // A hibernated snapshot of this app is superseded by the fresh launch
                let ghosts: Vec<u32> = self
                    .hw
                    .windows
                    .iter()
                    .filter(|w| w.ghost && self.find_app_for_window(&w.app_id, &w.title).map(|a| a.id == app.id).unwrap_or(false))
                    .map(|w| w.id)
                    .collect();
                for gid in ghosts {
                    bridge::send_command(&BridgeCommand::WmClose { id: gid });
                }
                desktop_apps::launch_desktop_app(&app);
                self.last_launched = Some(format!("Opening {}…", app.name));
                // Immediate feedback while the app starts (it can take seconds): a launch
                // screen grows out of the tapped icon; the compositor's zoom takes over later
                let sz = self.config.icon_size;
                let origin = self
                    .last_press_pos
                    .map(|p| iced::Rectangle { x: p.x - sz / 2.0, y: p.y - sz / 2.0, width: sz, height: sz })
                    .unwrap_or(iced::Rectangle { x: crate::screen::w() / 2.0 - sz / 2.0, y: crate::screen::h() / 2.0 - sz / 2.0, width: sz, height: sz });
                let _ = desktop_apps::take_launch_failure(&app.id);
                self.launch_splash = Some((app.id.clone(), origin, Instant::now()));
                self.splash_done = None;
                self.splash_failed = None;
                // The growth itself is the compositor's (smooth while the app loads; the shell's
                // own redraws ran at ~20 fps then)
                self.splash_card = !self.config.reduce_motion;
                self.splash_card_shown = false;
                if self.splash_card {
                    let bg = self.palette().background;
                    bridge::send_command(&BridgeCommand::LaunchCard {
                        x: origin.x,
                        y: origin.y,
                        w: origin.width,
                        h: origin.height,
                        r: bg.r,
                        g: bg.g,
                        b: bg.b,
                    });
                }
            }
            self.builtin_view = BuiltinView::None;
            self.sync_home_gestures();
        }
        let t1 = self.close_shade_window();
        let t2 = self.close_drawer();
        Task::batch([t1, t2])
    }

    pub(crate) fn find_window_for_app(&self, app: &DesktopApp) -> Option<u32> {
        let id_stem = app
            .id
            .trim_end_matches(".desktop")
            .to_lowercase();
        let name_l = app.name.to_lowercase();
        let exec_bin = app
            .program()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_lowercase();
        // Match exact/prefix/substring against Wayland app_id or title
        self.hw
            .windows
            .iter()
            .filter(|w| !w.ghost)
            .find(|w| {
                let aid = w.app_id.to_lowercase();
                let ttl = w.title.to_lowercase();
                (!aid.is_empty()
                    && (aid == id_stem
                        || (!exec_bin.is_empty() && (aid == exec_bin || aid.contains(&exec_bin) || exec_bin.contains(&aid)))
                        || aid.contains(&id_stem)
                        || id_stem.contains(&aid)
                        || aid.contains(&name_l)))
                    || (!ttl.is_empty() && (ttl == name_l || ttl.contains(&name_l)))
                    // the shell's own window → app match (aliases: Chats' window is
                    // "io.enz.Messages" / "Messages", its entry "Chats")
                    || self.find_app_for_window(&w.app_id, &w.title).is_some_and(|a| a.id == app.id)
            })
            .map(|w| w.id)
    }

    pub(crate) fn find_app_for_window(&self, app_id: &str, title: &str) -> Option<&DesktopApp> {
        let aid = app_id.to_lowercase();
        let ttl = title.to_lowercase();
        // enzim apps whose window id differs from their desktop entry (the fuzzy match below
        // would take Chats' "Messages" window for the built-in Messages)
        const ALIASES: &[(&str, &str)] = &[
            ("io.enz.messages", "io.github.enzui.Messages.desktop"),
            ("org.enzimos.photos", "io.github.enzui.Photos.desktop"),
        ];
        if let Some((_, desktop)) = ALIASES.iter().find(|(wid, _)| *wid == aid)
            && let Some(app) = self.find_app(desktop)
        {
            return Some(app);
        }
        // an exact desktop id first ("org.gnome.clocks" is GNOME Clocks, not the built-in Clock
        // whose name it happens to contain)
        if !aid.is_empty()
            && let Some(app) = self
                .all_apps
                .iter()
                .find(|a| !a.builtin && a.id.to_lowercase().trim_end_matches(".desktop") == aid)
        {
            return Some(app);
        }
        self.all_apps.iter().find(|a| {
            let id_l = a.id.to_lowercase();
            let name_l = a.name.to_lowercase();
            let exec_l = a.exec.to_lowercase();
            (!aid.is_empty() && (id_l.contains(&aid) || exec_l.contains(&aid) || aid.contains(&name_l)))
                || (!ttl.is_empty() && (ttl.contains(&name_l) || name_l.contains(&ttl)))
        })
    }

    /// Suspend apps that have been in the background long enough (unless allowed to run)
    pub(crate) fn run_lifecycle(&mut self) {
        if settings_app::settings_mode() {
            return;
        }
        // Locked: no app window may cover the lock screen. Locking sends the compositor Home
        // once; an app that opens or raises a window afterwards (a launch, a dialog, a file
        // opened from elsewhere) would otherwise be drawn over the lock screen and usable
        // without the PIN. (Calls and the alarm screen are the shell's own views.)
        if self.locked
            && self.hw.call_state == "idle"
            && self.hw.windows.iter().any(|w| w.active && !w.ghost)
        {
            log::info!("locked: an app window became active; back to the lock screen");
            bridge::send_command(&BridgeCommand::WmHome);
        }
        let after = match self.config.suspend_after_secs {
            0 => None,
            // Battery Saver: background apps sleep after 3 s
            s if self.config.battery_saver => Some(Duration::from_secs(s.min(3))),
            s => Some(Duration::from_secs(s)),
        };
        let frozen_before: HashSet<i32> = self
            .hw
            .windows
            .iter()
            .filter(|w| self.lifecycle.is_frozen(w.pid))
            .map(|w| w.pid)
            .collect();
        self.lifecycle.update(
            &self.hw.windows,
            !self.locked,
            after,
            &self.config.background_allowed,
        );
        // Just suspended: keep its last screen on disk (switcher card after a restart, like iOS)
        for w in self.hw.windows.iter().filter(|w| !w.ghost && w.pid > 1) {
            if self.lifecycle.is_frozen(w.pid) && !frozen_before.contains(&w.pid) {
                if let Some(app) = self.find_app_for_window(&w.app_id, &w.title) {
                    bridge::send_command(&BridgeCommand::PersistSnapshot { id: w.id, key: app.id.clone() });
                }
            }
        }
        let hib_after = match self.config.hibernate_after_secs {
            0 => None,
            s => Some(Duration::from_secs(s)),
        };
        for id in self.lifecycle.hibernation_candidates(&self.hw.windows, hib_after) {
            let key = self
                .hw
                .windows
                .iter()
                .find(|w| w.id == id)
                .and_then(|w| self.find_app_for_window(&w.app_id, &w.title))
                .map(|a| a.id.clone());
            if let Some(key) = key {
                bridge::send_command(&BridgeCommand::HibernateApp { id, key });
            }
        }
    }

    /// Recount the icon badges (after every update: cheap, a few dozen notifications at most)
    pub(crate) fn sync_badges(&mut self) {
        let mut counts: std::collections::HashMap<String, u32> = Default::default();
        if self.config.notif_badges {
            let seen = |id: &str| self.badge_seen.get(id).copied();
            let mut add = |id: String, when: u64| {
                // newer than the app's last open (an unknown time counts until it is opened)
                let fresh = match seen(&id) {
                    Some(t) => when > t,
                    None => true,
                };
                if fresh {
                    *counts.entry(id).or_default() += 1;
                }
            };
            for n in &self.linux_notifications {
                if notifications::is_quiet(n.id) {
                    continue; // low urgency (a player's track change): listed, not counted
                }
                if let Some(id) = self.badge_app_linux(n) {
                    add(id, n.timestamp_secs);
                }
            }
            for n in &self.hw.notifications {
                // ongoing ones (music, a running timer, a call) are not news
                if !n.clearable || self.dismissed_android_notifs.contains(&n.shell_key()) {
                    continue;
                }
                if let Some(id) = self.badge_app_android(n) {
                    add(id, n.when);
                }
            }
            // Messages' icon opens Chats when it is installed: one badge for both
            if let Some(chats) = self.chats_app_id() {
                let m = counts.remove("builtin:messages").unwrap_or(0) + counts.get(&chats).copied().unwrap_or(0);
                if m > 0 {
                    counts.insert(chats, m);
                    counts.insert("builtin:messages".to_owned(), m);
                }
            }
        }
        if counts != self.badge_counts {
            self.badge_counts = counts;
        }
    }

    /// Dark theme and Night Light schedules: each acts when what it wants changes, so a switch
    /// flipped by hand holds until the next sunset / sunrise / set time (as Android's do).
    pub(crate) fn apply_schedules(&mut self) -> Task<Message> {
        let now = home::local_now(self.utc_offset_sec());
        let minute = (now.hour * 60 + now.minute) as i32;
        let within = |from: i32, to: i32| {
            if from <= to {
                minute >= from && minute < to
            } else {
                minute >= from || minute < to
            }
        };
        let want = |mode: u8, from: u16, to: u16, sun: Option<(i32, i32)>| match mode {
            1 => sun.map(|(rise, set)| within(set, rise)),
            2 => Some(within(i32::from(from), i32::from(to))),
            _ => None,
        };
        let sun = if self.config.dark_schedule == 1 || self.config.night_schedule == 1 {
            self.sun_today()
        } else {
            None
        };
        let mut task = Task::none();
        let dark = want(self.config.dark_schedule, self.config.dark_from, self.config.dark_to, sun);
        if let Some(dark) = dark
            && self.sched_dark != Some(dark)
        {
            self.sched_dark = Some(dark);
            if self.is_dark() != dark {
                use enzui_core::theme_file::document::ModePreference as M;
                task = self.set_theme_mode(if dark { M::Dark } else { M::Light });
            }
        }
        // Focus modes on their schedules (focus.rs)
        self.focus_tick(minute);
        let night = want(self.config.night_schedule, self.config.night_from, self.config.night_to, sun);
        if let Some(night) = night
            && self.sched_night != Some(night)
        {
            self.sched_night = Some(night);
            if self.hw.night_light != night {
                self.hw.night_light = night;
                bridge::send_command(&BridgeCommand::SetNightLight { enabled: night, temperature: None });
            }
        }
        task
    }

    /// Launching apps and placing / moving icons
    pub(crate) fn update_launch(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::LaunchAppById(id) => self.launch_by_id(&id),
                // Return in the search field opens the top hit (iOS / Pixel)
                // any lifted finger ends a held Delete (its own release can land off the key)
                Message::TouchLifted => {
                    self.osk_delete_held = None;
                    self.osk_pressed = None;
                    // a cursor slide lifted off the bar ends (a tap's space comes from the bar's release)
                    if self.osk_space.is_some_and(|h| h.cursor) {
                        self.osk_space = None;
                    }
                    Task::none()
                }
                Message::DrawerSubmit => {
                    let q = self.drawer_search.trim().to_lowercase();
                    if q.is_empty() {
                        return Task::none();
                    }
                    match self.drawer_matches(&q).first().map(|a| a.id.clone()) {
                        Some(id) => {
                            let t_osk = self.close_osk_window();
                            // Unfocus the field (focus a non-existent id), else it re-enables text input
                            // and the keyboard flashes up over the launching app
                            let unfocus = iced::widget::operation::focus(iced::widget::Id::new("__none__"));
                            Task::batch([t_osk, unfocus, self.launch_by_id(&id)])
                        }
                        None => Task::none(),
                    }
                }
                Message::PlaceGrabbedAt(slot) => {
                    // tapped an icon: the nearest free cell to it
                    let g = self.home_grid();
                    let page = self.page_target.min(self.config.home_pages.len().saturating_sub(1));
                    let near = self
                        .config
                        .home_pages
                        .get(page)
                        .and_then(|items| items.get(slot))
                        .and_then(|it| self.config.home_cells.get(&it.key()).copied())
                        .unwrap_or((0, 0));
                    let _ = g;
                    self.place_grabbed(page, near)
                }
                Message::PlaceGrabbedEnd => {
                    // tapped the wallpaper: that cell (or the nearest free one)
                    let g = self.home_grid();
                    let page = self.page_target.min(self.config.home_pages.len().saturating_sub(1));
                    let at = self.last_press_pos.map_or((0, 0), |p| {
                        (
                            (((p.x - g.left) / g.cell_w).floor().max(0.0) as usize).min(g.cols - 1),
                            (((p.y - g.top) / g.cell_h).floor().max(0.0) as usize).min(g.rows - 1),
                        )
                    });
                    self.place_grabbed(page, at)
                }
                Message::CancelGrab => {
                    self.grabbed_app = None;
                    self.sync_home_gestures();
                    Task::none()
                }
                Message::ShowAppInfo(id) => {
                    self.abort_home_drag();
                    self.menu_anchor = self.icon_anchor(&id);
                    self.context_menu = Some(ContextMenu::AppInfo(id));
                    self.sync_home_gestures();
                    Task::none()
                }
                Message::OpenFromAndroid(target, app_id) => {
                    let exec = app_id
                        .as_deref()
                        .and_then(|id| self.find_app(id))
                        .and_then(|app| crate::web_downloads::exec_with_target(&app.exec, &target));
                    match (app_id, exec) {
                        // like a launch from Home: to the front, a suspended instance thawed first
                        (Some(id), Some(exec)) => {
                            self.pending_action = Some(exec);
                            self.last_press_pos = None;
                            let t = self.launch_by_id(&id);
                            self.pending_action = None;
                            t
                        }
                        _ => {
                            crate::web_downloads::xdg_open_in_background(target);
                            Task::none()
                        }
                    }
                }
                Message::LaunchAppAction(id, i) => {
                    let exec = self.find_app(&id).and_then(|a| a.actions.get(i)).map(|a| a.1.clone());
                    let Some(exec) = exec else { return Task::none() };
                    self.context_menu = None;
                    self.pending_action = Some(exec);
                    // (from the popup: the icon is the launch origin)
                    if let Some(a) = self.menu_anchor.or(self.drawer_menu.as_ref().map(|d| d.1)) {
                        self.last_press_pos = Some(Point::new(a.x + a.width / 2.0, a.y + a.width / 2.0));
                    }
                    let t = self.launch_by_id(&id);
                    self.pending_action = None;
                    self.sync_home_gestures();
                    t
                }
            _ => Task::none(),
        }
    }

    /// Window commands from the compositor (Home, Back, focus, close)
    pub(crate) fn update_windows(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::WmHome => {
                    self.last_launched = None;
                    self.context_menu = None;
                    self.grabbed_app = None;
                    self.abort_home_drag();
                    self.builtin_view = BuiltinView::None;
                    self.sync_home_gestures();
                    let t1 = self.close_shade_window();
                    let t2 = self.close_drawer();
                    let t3 = self.close_osk_window();
                    bridge::send_command(&BridgeCommand::WmHome);
                    Task::batch([t1, t2, t3])
                }
                Message::WmBack => {
                    // Back always gets out of a launch screen (an app that never shows a window)
                    if self.launch_splash.is_some() {
                        self.launch_splash = None;
                        self.splash_done = None;
                        return Task::none();
                    }
                    if self.osk_window.is_some() {
                        return self.dismiss_osk_window();
                    }
                    if self.dragging_home_icon.is_some() {
                        self.abort_home_drag();
                        self.sync_home_gestures();
                        return Task::none();
                    }
                    if self.context_menu.is_some() {
                        self.context_menu = None;
                        self.sync_home_gestures();
                        return Task::none();
                    }
                    if self.grabbed_app.is_some() {
                        self.grabbed_app = None;
                        self.sync_home_gestures();
                        return Task::none();
                    }
                    if self.shade_visible {
                        return self.close_shade_window();
                    }
                    if self.drawer_visible {
                        return self.close_drawer();
                    }
                    match self.builtin_view {
                        BuiltinView::Settings(page) if page != SettingsPage::Hub => {
                            self.builtin_view = BuiltinView::Settings(self.settings_back(page).unwrap_or(SettingsPage::Hub));
                            return Task::none();
                        }
                        BuiltinView::None => {}
                        // Back belongs to the Android app (its root activity finishing leaves it)
                        BuiltinView::Android => {
                            return self.update_android(android_view::AndroidMsg::Back);
                        }
                        _ => {
                            self.builtin_view = BuiltinView::None;
                            self.sync_home_gestures();
                            return Task::none();
                        }
                    }
                    bridge::send_command(&BridgeCommand::WmBack);
                    Task::none()
                }
                Message::WmFocus(id) => {
                    self.builtin_view = BuiltinView::None;
                    self.sync_home_gestures();
                    bridge::send_command(&BridgeCommand::WmFocus { id });
                    self.close_shade_window()
                }
                Message::WmClose(id) => {
                    bridge::send_command(&BridgeCommand::WmClose { id });
                    Task::none()
                }
                Message::CloseAllWindows => {
                    for w in &self.hw.windows {
                        bridge::send_command(&BridgeCommand::WmClose { id: w.id });
                    }
                    self.close_shade_window()
                }
            _ => Task::none(),
        }
    }
}
