//! Notification Center and heads-up banners

use super::*;
use iced::widget::column;

const NOTIF_RADIUS: f32 = 18.0;
pub(crate) mod card;
pub(crate) mod banner;
use card::Card;

impl PhoneShell {
    /// The app whose icon a notification shows: the sender as an app, the shell's built-ins too
    /// (Phone, Clock …: `app_for_notification` leaves them out for badges and taps)
    pub(crate) fn notif_icon_app(&self, raw_app: &str) -> Option<&DesktopApp> {
        self.app_for_notification(raw_app).or_else(|| {
            let n = raw_app.trim().to_lowercase();
            if n.is_empty() {
                return None;
            }
            // Android's phone / SMS notifications are ours to handle: our Phone / Messages icons
            let ours = if n == "system update" {
                Some("builtin:settings")
            } else if n == "phone" || n == "phone calls" || n.contains("dialer") {
                Some("builtin:phone")
            } else if n.contains("messag") || n.contains("mms") || n == "sms" {
                Some("builtin:messages")
            } else {
                None
            };
            // (Messages: Chats, the texting app)
            if let Some(id) = ours.and_then(|id| self.find_app(id)) {
                return Some(id);
            }
            self.all_apps
                .iter()
                .find(|a| a.builtin && (a.name.to_lowercase() == n || a.id.strip_prefix("builtin:") == Some(n.as_str())))
        })
    }

    /// The enzimOS mark, for notices from the system itself
    pub(crate) fn system_mark<'a>(&self, size: f32) -> Element<'a, Message> {
        use crate::about_view::{Brand, brand_handle};
        iced::widget::image(brand_handle(!self.is_dark(), Brand::Mark)).width(size).height(size).into()
    }

    /// A notification from no known app: its symbolic glyph on a quiet tile of the card's own ink
    /// (app icons' shape and size, so a list of them lines up), not an accent-coloured one
    pub(crate) fn notif_glyph_tile<'a>(glyph: &'static str, size: f32, ink: Color) -> Element<'a, Message> {
        container(enz_icon(glyph).size((size * if size < 30. { 0.65 } else { 0.47 }).round()).tint(Color { a: 0.92, ..ink }).into_element())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: 0.14, ..ink })),
                border: Border { radius: (size * 0.28).round().into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    /// The notifications header and list, unscrolled.
    pub(crate) fn view_notifications_parts(&self) -> (Element<'_, Message>, Element<'_, Message>) {
        let empty_fill = self.cc_fill();
        let p = self.palette();

        // Unified notification list: Linux org.freedesktop.Notifications first, then visible Android
        struct DisplayNotif {
            key: String,
            raw_app: String,
            app: String,
            icon: &'static str,
            title: String,
            body: String,
            time_label: String,
            is_linux: bool,
            /// D-Bus id + actions of a Linux notification
            linux_id: u32,
            quiet: bool,
            actions: Vec<(String, String)>,
            /// Top card of a collapsed stack: ✕ / swipe clears the whole stack (iOS / Pixel)
            group_keys: Vec<String>,
            /// An Android notification's package (its key is "user|package|id|tag|uid")
            android_pkg: Option<String>,
            /// An Android notification's buttons: (index, title, takes a reply)
            android_actions: Vec<(i32, String, bool)>,
        }

        let mut items: Vec<DisplayNotif> = Vec::new();
        for n in self.linux_notifications.iter() {
            let (mut nice_app, icon) = notifications::humanize_app_with_icon(&n.app_name, &n.app_icon);
            // Known installed app: use its real name (e.g. "Firefox", not "Browser")
            if let Some(app) = self.app_for_notification(&n.app_name) {
                nice_app = app.name.clone();
            }
            items.push(DisplayNotif {
                key: format!("l:{}", n.id),
                raw_app: n.app_name.clone(),
                app: nice_app,
                icon,
                title: n.summary.clone(),
                body: n.body.clone(),
                time_label: notifications::format_relative_time(n.timestamp_secs),
                is_linux: true,
                linux_id: n.id,
                quiet: n.is_quiet(),
                actions: if n.actions_available() { n.actions.clone() } else { Vec::new() },
                group_keys: Vec::new(),
                android_pkg: None,
                android_actions: Vec::new(),
            });
        }
        for n in &self.hw.notifications {
            let key = n.shell_key();
            if self.dismissed_android_notifs.contains(&key) {
                continue;
            }
            let (nice_app, icon) = notifications::android_app(&n.package(), &n.app);
            items.push(DisplayNotif {
                key,
                raw_app: n.app.clone(),
                app: nice_app,
                icon,
                title: n.title.clone(),
                body: n.text.clone(),
                time_label: if n.when > 0 {
                    notifications::format_relative_time(n.when)
                } else {
                    String::new()
                },
                is_linux: false,
                linux_id: 0,
                quiet: false,
                actions: Vec::new(),
                group_keys: Vec::new(),
                android_pkg: n.key.split('|').nth(1).map(str::to_owned),
                android_actions: n.actions.iter().map(|a| (a.index, a.title.clone(), a.reply)).collect(),
            });
        }

        let mut header = row![
            text("Notifications").size(enzui_theme::text_scale::ui_px(14.)).color(p.text),
            Space::new().width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if !items.is_empty() {
            header = header.push(
                button(text("Clear All").size(enzui_theme::text_scale::ui_px(13.)).color(p.text))
                    .on_press(Message::ClearAllNotifications).padding([13, 10])
                    .style(|_, _| button::Style::default()),
            );
        }

        let mut list = column![].spacing(8).width(Length::Fill);
        // the apps' work in progress first (activity.rs), then a summary of the rest (AI)
        if let Some(a) = self.view_activities() {
            list = list.push(a);
        }
        if let Some(s) = self.view_notif_summary() {
            list = list.push(s);
        }
        if items.is_empty() {
            list = list.push(
                container(
                    column![
                        enz_icon("bell").size(26.0).tint(p.text_subtle).into_element(),
                        enz_text("No notifications").size(TextSize::Body).into_element(),
                        enz_text("Linux (D-Bus) and Android notifications appear here")
                            .size(TextSize::Caption)
                            .tone(TextTone::Muted)
                            .into_element(),
                    ]
                    .spacing(6)
                    .align_x(Alignment::Center),
                )
                .padding(32)
                .width(Length::Fill)
                .center_x(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(empty_fill)),
                    border: Border { radius: NOTIF_RADIUS.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        } else {
            let render = |item: DisplayNotif| -> Element<'_, Message> {
                let lead_app = self.notif_icon_app(&item.raw_app).filter(|_| item.is_linux);
                // A collapsed stack's top card stands for the whole stack
                let item_key = if item.group_keys.is_empty() {
                    item.key.clone()
                } else {
                    format!("grp:{}\u{1e}{}", item.app, item.group_keys.join("\u{1f}"))
                };
                let swipe_dx = self.notif_dx(&item_key);
                let item_code = notifications::one_time_code(&format!("{} {}", item.title, item.body));

                let swipe_key = item_key.clone();
                let mut actions = item.actions.into_iter()
                    .filter(|(k, _)| k != "default")
                    .map(|(key, label)| (label, Message::NotifAction(item.linux_id, key)))
                    .collect::<Vec<_>>();
                if let Some(code) = item_code {
                    actions.insert(0, (format!("Copy {code}"), Message::CopyCode(code)));
                }
                if self.notif_reply.as_ref().is_some_and(|r| r.0 == item_key) {
                    actions.push(("Replying…".into(), Message::Noop));
                } else {
                    actions.extend(item.android_actions.into_iter().map(|(index, title, _)|
                        (title, Message::AndroidNotifAction(item_key.clone(), index))));
                }
                let size = card::ICON;
                // The sending app's real icon when we know the app (iOS), else a glyph
                // an Android notification: its app's own icon, as the compositor exported it
                // (key "user|package|id|tag|uid"; launcher apps only)
                let android_icon = item
                    .android_pkg
                    .as_deref()
                    .map(|pkg| std::path::PathBuf::from(format!("/androidcache/android-icons/{pkg}.png")))
                    .filter(|path| path.is_file());
                // an Android one with no exported icon: the app it maps to (Phone / Messages, or one
                // of the same name), not a bare glyph
                let mapped = (!item.is_linux).then(|| self.notif_icon_app(&item.raw_app)).flatten();
                let lead: Element<'_, Message> = if item.app == notifications::SYSTEM {
                    self.system_mark(size)
                } else { match (lead_app, android_icon, mapped) {
                    (Some(app), _, _) => self.render_app_badge(app, size, false),
                    (None, Some(path), _) => iced::widget::image(iced::widget::image::Handle::from_path(path))
                        .width(Length::Fixed(size))
                        .height(Length::Fixed(size))
                        .into(),
                    (None, None, Some(app)) => self.render_app_badge(app, size, false),
                    (None, None, None) => Self::notif_glyph_tile(item.icon, size, p.text),
                }};
                let fade = (1.0 - swipe_dx.abs() / crate::screen::w()).clamp(0.0, 1.0);
                let grouped = self.expanded_notif_groups.contains(&item.app) || (item.quiet && self.expanded_notif_groups.contains(SILENT_GROUP));
                let expanded = grouped || self.expanded_card.as_ref() == Some(&item.key);
                let toggle = (!grouped && item.group_keys.is_empty()).then(|| item.key.clone());
                let card = self.notification_card(Card {
                    expanded, toggle, progress: self.notification_progress(&item.key),
                    app: item.app, time: item.time_label, title: item.title, body: item.body, actions,
                }, lead, false, fade);
                let shifted = if swipe_dx == 0.0 {
                    card
                } else {
                    iced::widget::float(card).translate(move |_, _| Vector::new(swipe_dx, 0.0)).into()
                };

                mouse_area(shifted)
                    .on_press(Message::NotifSwipeStart(swipe_key))
                    .on_release(Message::NotifSwipeEnd)
                    .into()
            };
            // Group by app, newest group order kept (iOS stacks / Android grouped notifications)
            let mut groups: Vec<(String, Vec<DisplayNotif>)> = Vec::new();
            // Silent (low-urgency) ones from every app go into one bundle at the bottom when there
            // are a few (Android 17: lower-priority notifications bundled out of the way)
            let quiet = |i: &DisplayNotif| i.quiet;
            let bundle_silent = items.iter().filter(|i| quiet(i)).count() >= 2;
            let mut silent: Vec<DisplayNotif> = Vec::new();
            for item in items {
                if bundle_silent && quiet(&item) {
                    silent.push(item);
                    continue;
                }
                match groups.iter_mut().find(|(g, _)| *g == item.app).filter(|_| self.config.notif_group) {
                    Some((_, v)) => v.push(item),
                    None => groups.push((item.app.clone(), vec![item])),
                }
            }
            if !silent.is_empty() {
                groups.push((SILENT_GROUP.to_owned(), silent));
            }
            for (app, mut group) in groups {
                if group.len() == 1 {
                    list = list.push(render(group.remove(0)));
                    continue;
                }
                let n = group.len();
                let keys: Vec<String> = group.iter().map(|i| i.key.clone()).collect();
                // Under a closed stack: the peeking edges of the cards behind (the cards' own fill,
                // narrower, touching the card above, no outline) + "N more from App"
                let fill = self.cc_fill();
                let edge = move |inset: f32, h: f32| -> Element<'_, Message> {
                    container(
                        container(Space::new()).width(Length::Fill).height(Length::Fixed(h)).style(move |_| container::Style {
                            background: Some(Background::Color(Color { a: fill.a * 0.8, ..fill })),
                            border: Border { radius: iced::border::Radius::default().bottom(14.0), ..Default::default() },
                            ..Default::default()
                        }),
                    )
                    .padding(Padding { left: inset, right: inset, top: 0.0, bottom: 0.0 })
                    .into()
                };
                let tail = |app: &str| -> Element<'_, Message> {
                    let mut edges = column![edge(14.0, 7.0)].spacing(0).width(Length::Fill);
                    if n > 2 {
                        edges = edges.push(edge(28.0, 6.0));
                    }
                    let label = if app == SILENT_GROUP {
                        format!("{} more silent notification{}", n - 1, if n > 2 { "s" } else { "" })
                    } else {
                        format!("{} more from {}", n - 1, app)
                    };
                    let more = button(text(label).size(enzui_theme::text_scale::ui_px(12.0)).color(p.text_muted))
                        .on_press(Message::ToggleNotifGroup(app.to_owned()))
                        .padding([4, 10])
                        .style(|_, _| button::Style { background: None, ..Default::default() });
                    column![edges, Space::new().height(Length::Fixed(2.0)), container(more).width(Length::Fill).center_x(Length::Fill)]
                        .into()
                };
                if self.expanded_notif_groups.contains(&app) {
                    let t = self.notif_group_progress(&app);
                    let header: Element<'_, Message> = row![
                        text(app.clone()).size(enzui_theme::text_scale::ui_px(15.0)).color(p.text),
                        Space::new().width(Length::Fill),
                        button(text("Show less").size(enzui_theme::text_scale::ui_px(13.)).color(p.text))
                            .on_press(Message::ToggleNotifGroup(app.clone())).padding([12, 8])
                            .style(|_, _| button::Style::default()),
                        enz_circle_icon_btn("x", Message::ClearNotifGroup(keys), &p),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .padding([0, 4])
                    .into();
                    let mut items = group.into_iter();
                    let first = render(items.next().expect("group has items"));
                    let mut rest = column![].spacing(8).width(Length::Fill);
                    for item in items {
                        rest = rest.push(render(item));
                    }
                    if t >= 1.0 {
                        list = list.push(header).push(first).push(rest);
                    } else {
                        // Header and the other cards grow out of the top card while the stack
                        // edges under it fold away (and back), so nothing below jumps
                        list = list.push(
                            column![
                                reveal::reveal(column![header, Space::new().height(Length::Fixed(8.0))], t),
                                first,
                                reveal::reveal(column![Space::new().height(Length::Fixed(8.0)), rest], t),
                                reveal::reveal(tail(&app), 1.0 - t),
                            ]
                            .spacing(0),
                        );
                    }
                } else {
                    let mut first = group.remove(0);
                    first.group_keys = keys.clone();
                    list = list.push(column![render(first), tail(&app)].spacing(0));
                }
            }
        }

        (header.into(), list.into())
    }

    pub(crate) fn notification_progress(&self, key: &str) -> Option<u8> {
        if let Some(id) = key.strip_prefix("l:").and_then(|s| s.parse::<u32>().ok()) {
            return self.linux_notifications.iter().find(|n| n.id == id)?.progress;
        }
        self.hw.notifications.iter().find(|n| n.shell_key() == key)?.progress
    }

    pub(crate) fn banner_key(&self) -> Option<String> {
        self.heads_up.as_ref()?;
        if let Some(id) = self.heads_up_linux {
            return Some(format!("l:{id}"));
        }
        let key = self.heads_up_android.as_ref()?;
        self.hw.notifications.iter().find(|n| n.key == *key).map(|n| n.shell_key())
    }

    /// The heads-up card; `top_inset` is the space above it (Home draws it under its status bar,
    /// the banner window sits there already)
    pub(crate) fn view_heads_up_overlay(&self, top_inset: f32) -> Option<Element<'_, Message>> {
        let (raw_app, app_name, title, body, icon, _) = self.heads_up.as_ref()?;
        let mut actions = Vec::new();
        if let Some(code) = notifications::one_time_code(&format!("{title} {body}")) {
            actions.push(("Copy code".to_owned(), Message::CopyCode(code)));
        } else if let Some((id, key, label)) = &self.heads_up_action {
            actions.push((label.clone(), Message::HeadsUpAction(*id, key.clone())));
            if let Some(n) = self.linux_notifications.iter().find(|n| n.id == *id) {
                actions.extend(n.actions.iter().filter(|(k, _)| k != "default" && k != key)
                    .take(1).map(|(k, l)| (l.clone(), Message::HeadsUpAction(*id, k.clone()))));
            }
        } else if let Some(k) = &self.heads_up_android
            && let Some(n) = self.hw.notifications.iter().find(|n| n.key == *k) {
            for a in &n.actions {
                actions.push((a.title.clone(), if a.reply { Message::BannerReply(k.clone()) }
                    else { Message::AndroidNotifAction(n.shell_key(), a.index) }));
            }
        }
        let app = self.app_for_notification(raw_app).map(|a| a.name.clone()).unwrap_or_else(|| app_name.clone());
        Some(self.banner_content(raw_app, *icon, top_inset, Card {
            expanded: self.banner.expanded, toggle: None,
            progress: self.banner_key().and_then(|k| self.notification_progress(&k)),
            app, time: "now".into(), title: title.clone(), body: body.clone(), actions,
        }))
    }

    fn banner_content(&self, raw_app: &str, icon: &'static str, top_inset: f32, data: Card) -> Element<'_, Message> {
        let android = self.heads_up_android.as_deref().and_then(|k| k.split('|').nth(1))
            .map(|pkg| std::path::PathBuf::from(format!("/androidcache/android-icons/{pkg}.png")))
            .filter(|path| path.is_file());
        let lead = if data.app == notifications::SYSTEM {
            self.system_mark(card::ICON)
        } else if let Some(path) = android {
            iced::widget::image(iced::widget::image::Handle::from_path(path)).width(card::ICON).height(card::ICON).into()
        } else { match self.notif_icon_app(raw_app) {
            Some(app) => self.render_app_badge(app, card::ICON, false),
            None => Self::notif_glyph_tile(icon, card::ICON, self.palette().text),
        }};
        let card = self.notification_card(data, lead, true, 1.);
        let target = iced::widget::mouse_area(card).on_press_at(|pos| Message::BannerDown(pos + Vector::new(12., 8.)));
        let measured = iced::widget::sensor(target).on_resize(|s| Message::BannerHeight(s.height));
        let dy = self.banner.offset.y.min(0.);
        let content = iced::widget::float(mobile_scroll(measured).height(Length::Shrink))
            .translate(move |_, _| Vector::new(0., dy));
        container(content).padding(Padding {
            top: top_inset + 8., right: 12., bottom: 1., left: 12.,
        }).width(Length::Fill).into()
    }

    /// Linux notifications, heads-up banners and their actions
    pub(crate) fn update_heads_up(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::LinuxNotif(ev) => {
                    match ev {
                        notifications::LinuxNotifEvent::WebShortcut { title, url, icon } => {
                            // asked, as Android's launcher asks before pinning a shortcut
                            let id = screenshot::SHELL_NOTIF_BASE + 0x1_0000 + (self.web_download_count % 0xFF00);
                            self.web_download_count = self.web_download_count.wrapping_add(1);
                            let host = notifications::web_host(&url).unwrap_or_default();
                            self.web_shortcut_asks.insert(id, (title.clone(), url, icon));
                            let n = notifications::LinuxNotification {
                                id,
                                app_name: "Browser".into(),
                                app_icon: "web-browser".into(),
                                summary: format!("Add \"{title}\" to the Home screen?"),
                                body: host,
                                timestamp_secs: std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0),
                                actions: vec![("add".into(), "Add to Home screen".into())],
                                transient: true,
                                ..Default::default()
                            };
                            return self.update(Message::LinuxNotif(notifications::LinuxNotifEvent::Posted(n)));
                        }
                        notifications::LinuxNotifEvent::Posted(n) => {
                            // Blocked in App info / Settings → Notifications; none in demo mode
                            // (screen recordings: the compositor shows made-up ones, demo.rs there)
                            if self.notif_muted(&n.app_name, false)
                                || (notifications::demo_mode() && !notifications::demo_app_allowed(&n.app_name))
                            {
                                return Task::none();
                            }
                            // a one-time code just in: the keyboard offers it (memory only)
                            if let Some(code) = notifications::one_time_code(&format!("{} {}", n.summary, n.body)) {
                                self.osk_clip = Some((code, Instant::now()));
                                self.osk_clip_is_code = true;
                            }
                            let (nice_app, icon) =
                                notifications::humanize_app_with_icon(&n.app_name, &n.app_icon);
                            let hist_name = self.app_for_notification(&n.app_name).map(|a| a.name.clone()).unwrap_or_else(|| nice_app.clone());
                            self.record_notif_history(hist_name.clone(), &n.app_name, icon, &n.summary, &n.body, n.timestamp_secs, false);
                            // Focus / Do Not Disturb: delivered quietly (no banner), like iOS / Pixel
                            let app_key = self.notif_mute_key(&n.app_name, false);
                            if self.remember_notif_app(&app_key, &hist_name, "", None) {
                                desktop_apps::save_config(&self.config);
                            }
                            // the notification sound, as Android plays one for its apps (Android's
                            // notification stream: silent / vibrate mode and Do Not Disturb hold);
                            // the shell's own notices (screenshots, shortcuts) are silent
                            if !self.hw.dnd_enabled
                                && !n.is_quiet()
                                && n.id < screenshot::SHELL_NOTIF_BASE
                                && self.notif_banner_ok(&app_key)
                            {
                                std::thread::spawn(|| {
                                    let _ = bridge::service(serde_json::json!({ "op": "sound.notify" }), Duration::from_secs(4));
                                });
                            }
                            if !self.hw.dnd_enabled && self.config.notif_banners && !n.is_quiet() && self.notif_banner_ok(&app_key) {
                            crate::desktop_notify::forward(
                                &nice_app,
                                &n.summary,
                                &n.body,
                                Some(crate::desktop_notify::Open::Linux { app: n.app_name.clone() }),
                            );
                            if self.banner_drag.is_some() || self.banner.expanded {
                                self.linux_notifications.post(n);
                                return Task::none();
                            }
                            if self.heads_up_linux != Some(n.id) || self.heads_up.is_none() { self.begin_banner(); }
                            self.heads_up = Some((
                                n.app_name.clone(),
                                nice_app,
                                n.summary.clone(),
                                n.body.clone(),
                                icon,
                                Instant::now(),
                            ));
                            self.heads_up_android = None;
                            self.banner_drag = None;
                            self.heads_up_linux = Some(n.id);
                            // its first own action, as a button on the banner (Android)
                            self.heads_up_action = n
                                .actions
                                .iter()
                                .find(|(k, _)| k != "default")
                                .map(|(k, l)| (n.id, k.clone(), l.clone()));
                            }
                            self.linux_notifications.post(n);
                        }
                        notifications::LinuxNotifEvent::Connected(bus, names) => {
                            self.linux_notifications.reconnect(&bus, &names);
                        }
                        notifications::LinuxNotifEvent::Expire => self.linux_notifications.expire(),
                        notifications::LinuxNotifEvent::Closed(id) => {
                            self.linux_notifications.retain(|x| x.id != id);
                        }
                    }
                    if self.heads_up_linux.is_some_and(|id| !self.linux_notifications.iter().any(|n| n.id == id)) {
                        self.heads_up = None;
                        self.heads_up_linux = None;
                        self.heads_up_action = None;
                    }
                    // the banner shows over apps in its own window
                    self.sync_banner_window()
                }
                Message::HeadsUpTick => {
                    let now = Instant::now();
                    if let Some((_, _, _, _, _, shown_at)) = &self.heads_up
                        && self.banner_drag.is_none() && !self.banner.expanded && !self.banner_moving()
                        && shown_at.elapsed() >= Duration::from_secs(6)
                    {
                        self.heads_up = None;
                    }
                    let mut close_hud = self.sync_banner_window();
                    if let Some(until) = self.volume_hud_until
                        && now >= until
                    {
                        close_hud = self.close_volume_hud();
                    }
                    if let Some(until) = self.preview_until
                        && now >= until
                    {
                        close_hud = Task::batch([close_hud, self.close_screenshot_preview()]);
                    }
                    if let Some(until) = self.toast_until
                        && now >= until
                    {
                        close_hud = Task::batch([close_hud, self.hide_android_toast(None)]);
                    }
                    if let Some(until) = self.lockout_until
                        && now >= until
                    {
                        self.lockout_until = None;
                        self.failed_pin_attempts = 0;
                        self.lock_error = None;
                    }
                    close_hud
                }
                Message::ToggleBanner => {
                    self.banner.expanded = !self.banner.expanded;
                    self.banner_drag = None;
                    Task::none()
                }
                Message::ToggleCard(key) => {
                    self.expanded_card = (self.expanded_card.as_ref() != Some(&key)).then_some(key);
                    Task::none()
                }
                m @ (Message::BannerDown(_) | Message::BannerDrag(_) | Message::BannerUp | Message::BannerCancel
                    | Message::BannerHeight(_) | Message::BannerFrame) => self.banner_input(m),
                Message::DeleteWebShortcut(id) => {
                    let removed = self.update(Message::RemoveHomeItem(id.clone()));
                    self.home_undo = None; // the shortcut itself was deleted
                    web_shortcuts::remove(&id);
                    self.config.recent_apps.retain(|a| *a != id);
                    self.config.home_cells.remove(&id);
                    desktop_apps::save_config(&self.config);
                    self.all_apps = desktop_apps::scan_desktop_apps();
                    removed
                }
                Message::HeadsUpAction(id, key) => {
                    self.heads_up = None;
                    self.heads_up_action = None;
                    let banner = self.sync_banner_window();
                    Task::batch([banner, self.update(Message::NotifAction(id, key))])
                }
                Message::DismissHeadsUp => {
                    self.heads_up = None;
                    self.heads_up_action = None;
                    self.sync_banner_window()
                }
                Message::ToggleNotifGroup(app) => {
                    // Grows open from the top card / folds back into it (iOS / Pixel)
                    let opening = !self.expanded_notif_groups.contains(&app);
                    self.notif_toggled_at = Some(Instant::now());
                    if opening {
                        self.expanded_notif_groups.insert(app.clone());
                    }
                    // Reversing mid-way continues from where it is
                    let start = match &self.notif_expand_anim {
                        Some((a, was_opening, t0)) if *a == app && *was_opening != opening => {
                            let left = NOTIF_EXPAND.saturating_sub(t0.elapsed());
                            Instant::now() - left
                        }
                        _ => Instant::now(),
                    };
                    if self.config.reduce_motion {
                        if !opening {
                            self.expanded_notif_groups.remove(&app);
                        }
                        self.notif_expand_anim = None;
                    } else {
                        self.notif_expand_anim = Some((app, opening, start));
                    }
                    if self.locked { lockscreen::lock_cards_to_top() } else { Task::none() }
                }
            _ => Task::none(),
        }
    }

    /// Notification Center: groups, actions, swipes, recents
    /// What opening notification `key` (a card's shell key: "l:<id>" Linux, "a:…" Android) does:
    /// a Linux one's default action, else its app; an Android app's own screen in the Android
    /// frame, the call / text ones in our Phone / Messages. None: nothing to open.
    /// Whether `OpenNotificationApp(raw_app)` has something to open: Phone / Messages, a window
    /// of that app, or an app to launch by that name
    pub(crate) fn notif_app_openable(&self, raw_app: &str) -> bool {
        let needle = raw_app.trim().to_lowercase();
        needle == "phone"
            || needle == "phone calls"
            || needle.contains("dialer")
            || needle.contains("messag")
            || needle.contains("mms")
            || needle == "sms"
            || self.hw.windows.iter().any(|w| {
                !w.ghost && (w.app_id.to_lowercase().contains(&needle) || w.title.to_lowercase().contains(&needle))
            })
            || self.find_app_for_window(raw_app, raw_app).is_some()
    }

    pub(crate) fn notif_open_message(&self, key: &str) -> Option<Message> {
        if let Some(n) = key
            .strip_prefix("l:")
            .and_then(|id| id.parse::<u32>().ok())
            .and_then(|id| self.linux_notifications.iter().find(|n| n.id == id))
        {
            if !n.actions_available() {
                return self.badge_app_linux(n).map(Message::LaunchAppById);
            }
            return Some(if n.actions.iter().any(|(k, _)| k == "default") {
                Message::NotifAction(n.id, "default".to_owned())
            } else {
                Message::OpenNotificationApp(n.app_name.clone())
            });
        }
        let rest = key.strip_prefix("a:")?;
        let app = rest.split('|').next().unwrap_or("").to_owned();
        // a real Android app (not the call / text ones our own apps handle): open it in the
        // Android frame, at the notification's own screen
        let needle = app.trim().to_lowercase();
        let ours = needle == "phone" || needle == "phone calls" || needle.contains("dialer") || needle.contains("messag") || needle.contains("mms") || needle == "sms";
        if !ours
            && let Some(n) = self.hw.notifications.iter().find(|n| n.shell_key() == key)
            && n.has_intent
            && !n.package().is_empty()
        {
            return Some(Message::Android(android_view::AndroidMsg::NotifTap(n.key.clone(), app)));
        }
        (!app.is_empty()).then(|| Message::OpenNotificationApp(app))
    }

    pub(crate) fn update_notifications(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ClearNotifGroup(keys) => {
                    let tasks: Vec<Task<Message>> =
                        keys.into_iter().map(|k| self.update(Message::DismissNotification(k))).collect();
                    Task::batch(tasks)
                }
                // the shell's own notifications: no D-Bus sender to answer (screenshots open Photos)
                Message::NotifAction(id, key) if id >= screenshot::SHELL_NOTIF_BASE => {
                    self.linux_notifications.retain(|n| n.id != id);
                    if id == screen_record::RECORDING_NOTIF {
                        return self.update(Message::ScreenRecordStop);
                    }
                    if id == crate::quickshare::QS_NOTIF {
                        return match key.as_str() {
                            "accept" => self.update(Message::QuickShare(crate::quickshare::QsMsg::Answer(true))),
                            "decline" => self.update(Message::QuickShare(crate::quickshare::QsMsg::Answer(false))),
                            _ => Task::none(),
                        };
                    }
                    if id == crate::link::NEARBY_NOTIF {
                        return match key.as_str() {
                            "accept" => self.update(Message::Link(crate::link::LinkMsg::Answer(true))),
                            "decline" => self.update(Message::Link(crate::link::LinkMsg::Answer(false))),
                            _ => Task::none(),
                        };
                    }
                    if id == crate::system_view::UPDATE_NOTIF {
                        self.update_announced.clear();
                        return self.launch_settings_app(Some(SettingsPage::Updates));
                    }
                    // a screenshot or recording: open it, share it, delete it
                    let file = match id {
                        screenshot::SCREENSHOT_NOTIF => self.last_screenshot.clone(),
                        screen_record::SAVED_NOTIF => self.last_recording.clone(),
                        _ => None,
                    };
                    if id == screenshot::SCREENSHOT_NOTIF || id == screen_record::SAVED_NOTIF {
                        let close = self.close_screenshot_preview();
                        return match (key.as_str(), file) {
                            ("share", Some(path)) => Task::batch([close, self.update(Message::ShareFiles(vec![path]))]),
                            ("delete", Some(path)) => {
                                if let Err(e) = std::fs::remove_file(&path) {
                                    log::warn!("delete {}: {e}", path.display());
                                }
                                close
                            }
                            (_, Some(path)) if id == screen_record::SAVED_NOTIF => {
                                web_downloads::open(path);
                                close
                            }
                            _ => Task::batch([close, self.open_screenshot()]),
                        };
                    }
                    if let Some((title, url, icon)) = self.web_shortcut_asks.remove(&id) {
                        if key != "add" {
                            return Task::none();
                        }
                        return match web_shortcuts::create(&title, &url, icon.as_deref()) {
                            Ok(app) => {
                                self.all_apps = desktop_apps::scan_desktop_apps();
                                self.grabbed_app = Some(app);
                                self.place_grabbed(0, (0, 0))
                            }
                            Err(e) => {
                                log::warn!("web shortcut: {e}");
                                Task::none()
                            }
                        };
                    }
                    if let Some(path) = self.web_download_notifs.remove(&id) {
                        // an app downloaded is offered for installing (Android): Settings › Android apps
                        // lists Downloads' .apk files with Install
                        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("apk")) {
                            return self.launch_settings_app(Some(SettingsPage::Android));
                        }
                        web_downloads::open(path);
                    }
                    Task::none()
                }
                Message::AndroidNotifAction(shell_key, index) => {
                    let Some(n) = self.hw.notifications.iter().find(|n| n.shell_key() == shell_key) else { return Task::none() };
                    let reply = n.actions.iter().any(|a| a.index == index && a.reply);
                    if reply {
                        // a reply button: the field opens under the card
                        self.notif_reply = Some((shell_key, n.key.clone(), index, String::new()));
                        // (focused: the keyboard comes up with it)
                        return iced::widget::operation::focus(iced::widget::Id::new("notif-reply"));
                    }
                    let key = n.key.clone();
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                bridge::service(serde_json::json!({ "op": "notif.action", "key": key, "index": index }), Duration::from_secs(4))
                            })
                            .await
                        },
                        |_| Message::Noop,
                    )
                }
                Message::CopyCode(code) => {
                    self.status_toast = Some("Code copied".to_owned());
                    if self.heads_up.is_some() {
                        self.heads_up = None;
                        self.heads_up_action = None;
                        self.heads_up_android = None;
                    }
                    let banner = self.sync_banner_window();
                    // (through the compositor: the shell's banner and panels hold no keyboard focus,
                    // which a Wayland copy needs)
                    bridge::send_command(&BridgeCommand::SetClipboard { text: code });
                    banner
                }
                Message::BannerReply(akey) => {
                    let Some(n) = self.hw.notifications.iter().find(|n| n.key == akey) else { return Task::none() };
                    let Some(index) = n.actions.iter().find(|a| a.reply).map(|a| a.index) else { return Task::none() };
                    self.notif_reply = Some((n.shell_key(), akey, index, String::new()));
                    self.heads_up = None;
                    self.heads_up_action = None;
                    self.heads_up_android = None;
                    let banner = self.sync_banner_window();
                    let shade = self.open_or_switch_shade(crate::ShadeTab::Notifications);
                    // (focused once the shade's window is there; the keyboard comes with the first
                    // touch in it, as the compositor gives the shade text input only then)
                    let focus = Task::perform(async { tokio::time::sleep(Duration::from_millis(350)).await }, |()| Message::Noop)
                        .then(|_| iced::widget::operation::focus(iced::widget::Id::new("notif-reply")));
                    Task::batch([banner, shade, focus])
                }
                Message::NotifReplyText(t) => {
                    if let Some(r) = self.notif_reply.as_mut() {
                        r.3 = t;
                    }
                    Task::none()
                }
                Message::NotifReplyCancel => {
                    self.notif_reply = None;
                    Task::none()
                }
                Message::NotifReplySend => {
                    let Some((_, key, index, text)) = self.notif_reply.take().filter(|r| !r.3.trim().is_empty()) else { return Task::none() };
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                bridge::service(serde_json::json!({ "op": "notif.action", "key": key, "index": index, "text": text }), Duration::from_secs(4))
                            })
                            .await
                        },
                        |_| Message::Noop,
                    )
                }
                Message::NotifAction(id, key) => {
                    // Tell the app, then the notification is done (spec: closed after an action)
                    notifications::reply(notifications::NotifReply::Action(id, key));
                    notifications::reply(notifications::NotifReply::Closed(id, 2));
                    self.linux_notifications.retain(|n| n.id != id);
                    Task::none()
                }
                Message::DismissNotification(key) => {
                    if let Some(group) = key.strip_prefix("grp:") {
                        let group = group.split_once('\u{1e}').map(|(_, k)| k).unwrap_or(group);
                        let keys: Vec<String> = group.split('\u{1f}').map(str::to_owned).collect();
                        return self.update(Message::ClearNotifGroup(keys));
                    }
                    if let Some(id_str) = key.strip_prefix("l:") {
                        if let Ok(id) = id_str.parse::<u32>() {
                            self.linux_notifications.retain(|n| n.id != id);
                            notifications::reply(notifications::NotifReply::Closed(id, 2));
                        }
                    } else {
                        // Dismiss it in Android too (Pixel / iOS: gone everywhere, also after a
                        // restart); ongoing ones can't be, they're only hidden here
                        if let Some(n) = self
                            .hw
                            .notifications
                            .iter()
                            .find(|n| n.shell_key() == key)
                        {
                            if n.clearable && !n.key.is_empty() {
                                bridge::send_command(&BridgeCommand::DismissAndroidNotification { key: n.key.clone() });
                            }
                        }
                        self.dismissed_android_notifs.insert(key);
                    }
                    Task::none()
                }
                Message::ClearAllNotifications => {
                    self.linux_notifications.retain(|_| false);
                    if self.hw.notifications.iter().any(|n| n.clearable) {
                        bridge::send_command(&BridgeCommand::ClearAndroidNotifications);
                    }
                    for n in &self.hw.notifications {
                        let key = n.shell_key();
                        self.dismissed_android_notifs.insert(key);
                    }
                    self.heads_up = None;
                    self.notif_swipe = None;
                    Task::none()
                }
                Message::NotifSwipeStart(key) => {
                    // A card still sliding out (or its gap closing) finishes now
                    let closed = self.finish_notif_collapse();
                    let done = Task::batch([closed, self.finish_notif_fling()]);
                    self.notif_swipe = Some((key, None, 0.0, None));
                    self.notif_press_at = Some(Instant::now());
                    done
                }
                Message::NotifSwipeMove(pos) => {
                    if let Some((_, origin, dx, axis)) = &mut self.notif_swipe {
                        let Some(o) = *origin else {
                            *origin = Some(pos);
                            return Task::none();
                        };
                        let (mx, my) = (pos.x - o.x, pos.y - o.y);
                        if axis.is_none() {
                            if mx.abs() >= 10.0 && mx.abs() > my.abs() {
                                *axis = Some(true);
                            } else if my.abs() >= 10.0 {
                                // A scroll, not a swipe
                                *axis = Some(false);
                            }
                        }
                        if *axis == Some(true) {
                            *dx = mx;
                        }
                    }
                    Task::none()
                }
                Message::NotifSwipeEnd => {
                    if let Some((key, _, dx, axis)) = self.notif_swipe.take() {
                        match axis {
                            // Far enough: slide off that side, then dismiss; else slide back
                            Some(true) => {
                                // (the lock screen's own tap sees this release too: it skips it)
                                self.notif_toggled_at = Some(Instant::now());
                                let to = if dx.abs() >= 90.0 { dx.signum() * (crate::screen::w() + 40.0) } else { 0.0 };
                                self.notif_fling = Some((key, dx, to, Instant::now()));
                            }
                            Some(false) => {}
                            None => {
                                // A collapsed stack: the first tap opens it (iOS / Pixel)
                                if let Some((app, _)) = key.strip_prefix("grp:").and_then(|g| g.split_once('\u{1e}')) {
                                    return self.update(Message::ToggleNotifGroup(app.to_owned()));
                                }
                                if !self.locked && self.hw.notifications.iter().any(|n| !n.has_intent && n.shell_key() == key) {
                                    return self.update(Message::ToggleCard(key));
                                }
                                // the lock screen: it opens once the phone is unlocked (keypad first)
                                if self.locked {
                                    return self.update(Message::LockNotifTap(key));
                                }
                                if let Some(msg) = self.notif_open_message(&key) {
                                    return self.update(msg);
                                }
                            }
                        }
                    }
                    Task::none()
                }
                Message::NotifFlingTick => {
                    if self.notif_fling.as_ref().is_some_and(|(_, _, _, t0)| t0.elapsed() >= NOTIF_FLING) {
                        return self.finish_notif_fling();
                    }
                    if self.notif_collapse.as_ref().is_some_and(|(_, t0, _)| t0.elapsed() >= NOTIF_COLLAPSE) {
                        return self.finish_notif_collapse();
                    }
                    Task::none()
                }
                Message::RecentSwipeStart(win_id) => {
                    self.recent_swipe = Some((win_id, None, 0.0));
                    Task::none()
                }
                Message::RecentSwipeMove(x) => {
                    if let Some((win_id, origin, dx)) = &mut self.recent_swipe {
                        if let Some(ox) = *origin {
                            *dx = x - ox;
                            if dx.abs() > 130.0 {
                                let id = *win_id;
                                self.recent_swipe = None;
                                return self.update(Message::WmClose(id));
                            }
                        } else {
                            *origin = Some(x);
                        }
                    }
                    Task::none()
                }
                Message::RecentSwipeEnd => {
                    if let Some((win_id, _, dx)) = self.recent_swipe.take()
                        && dx.abs() >= 72.0
                    {
                        return self.update(Message::WmClose(win_id));
                    }
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
