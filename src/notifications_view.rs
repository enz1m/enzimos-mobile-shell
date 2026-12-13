//! Notification Center and heads-up banners

use super::*;
use iced::widget::column;

const NOTIF_RADIUS: f32 = 18.0;
const BANNER_RADIUS: f32 = 22.0;

impl PhoneShell {
    /// The notifications header ("Notifications", Clear All) and list, unscrolled
    /// The app whose icon a notification shows: the sender as an app, the shell's built-ins too
    /// (Phone, Clock …: `app_for_notification` leaves them out for badges and taps)
    pub(crate) fn notif_icon_app(&self, raw_app: &str) -> Option<&DesktopApp> {
        self.app_for_notification(raw_app).or_else(|| {
            let n = raw_app.trim().to_lowercase();
            if n.is_empty() {
                return None;
            }
            // Android's phone / SMS notifications are ours to handle: our Phone / Messages icons
            let ours = if n == "phone" || n == "phone calls" || n.contains("dialer") {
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

    /// A notification from no known app: its symbolic glyph on a quiet tile of the card's own ink
    /// (app icons' shape and size, so a list of them lines up), not an accent-coloured one
    pub(crate) fn notif_glyph_tile<'a>(glyph: &'static str, size: f32, ink: Color) -> Element<'a, Message> {
        container(enz_icon(glyph).size((size * 0.47).round()).tint(Color { a: 0.92, ..ink }).into_element())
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

    pub(crate) fn view_notifications_parts(&self) -> (Element<'_, Message>, Element<'_, Message>) {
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
            let (nice_app, icon) = notifications::humanize_app(&n.app);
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
                    "Android".to_owned()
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
            enz_section_header("Notifications").into_element(),
            Space::new().width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if !items.is_empty() {
            header = header.push(
                enz_button("Clear All", Message::ClearAllNotifications)
                    .kind(ButtonKind::Quiet)
                    .size(ButtonSize::Sm)
                    .into_element(),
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
                    background: Some(Background::Color(self.cc_fill())),
                    border: Border { color: self.notif_edge(1.0), width: 1.0, radius: NOTIF_RADIUS.into() },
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

                let mut body_col = column![
                    row![
                        text(item.app).size(12.0).color(if item.is_linux { p.accent } else { p.text_muted }),
                        text("·").size(11.0).color(p.text_subtle),
                        text(item.time_label).size(11.0).color(p.text_subtle),
                        Space::new().width(Length::Fill),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    text(item.title).size(13.5).color(p.text),
                ]
                .spacing(2)
                .width(Length::Fill);

                if !item.body.trim().is_empty() {
                    body_col = body_col.push(text(item.body).size(12.0).color(p.text_muted));
                }

                let swipe_key = item_key.clone();
                // Action buttons (D-Bus actions other than "default")
                let buttons: Vec<(String, String)> =
                    item.actions.iter().filter(|(k, _)| k != "default").cloned().collect();
                if !buttons.is_empty() {
                    let mut br = row![].spacing(8);
                    for (k, label) in buttons.into_iter().take(3) {
                        br = br.push(
                            enz_button(label, Message::NotifAction(item.linux_id, k))
                                .kind(ButtonKind::Secondary)
                                .size(ButtonSize::Sm)
                                .into_element(),
                        );
                    }
                    body_col = body_col.push(Space::new().height(Length::Fixed(4.0))).push(br);
                }
                // a one-time code in it: a button copies it (the keyboard then offers it to paste)
                if let Some(code) = item_code {
                    body_col = body_col.push(Space::new().height(Length::Fixed(4.0))).push(
                        enz_button(format!("Copy {code}"), Message::CopyCode(code))
                            .kind(ButtonKind::Secondary)
                            .size(ButtonSize::Sm)
                            .icon("copy")
                            .into_element(),
                    );
                }
                // an Android one's buttons (Reply opens a field under the card)
                if !item.android_actions.is_empty() {
                    let replying = self.notif_reply.as_ref().filter(|r| r.0 == item_key);
                    if replying.is_some() {
                        // (the field is pinned above the keyboard: view_shade)
                        body_col = body_col
                            .push(Space::new().height(Length::Fixed(4.0)))
                            .push(text("Replying…").size(12.0).color(p.accent));
                    } else {
                        let mut br = row![].spacing(8);
                        for (index, title, _) in item.android_actions.iter().take(3) {
                            br = br.push(
                                enz_button(title.clone(), Message::AndroidNotifAction(item_key.clone(), *index))
                                    .kind(ButtonKind::Secondary)
                                    .size(ButtonSize::Sm)
                                    .into_element(),
                            );
                        }
                        body_col = body_col.push(Space::new().height(Length::Fixed(4.0))).push(br);
                    }
                }
                // Taps are told from swipes on release (NotifSwipeEnd): no button here, it
                // would take the touch and the card couldn't be swiped
                let body_el: Element<'_, Message> = body_col.into();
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
                let lead: Element<'_, Message> = match (lead_app, android_icon, mapped) {
                    (Some(app), _, _) => self.render_app_badge(app, 32.0, false),
                    (None, Some(path), _) => iced::widget::image(iced::widget::image::Handle::from_path(path))
                        .width(Length::Fixed(32.0))
                        .height(Length::Fixed(32.0))
                        .into(),
                    (None, None, Some(app)) => self.render_app_badge(app, 32.0, false),
                    (None, None, None) => Self::notif_glyph_tile(item.icon, 32.0, p.text),
                };
                let card = container(
                    row![
                        lead,
                        body_el,
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .padding([12, 14])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(self.cc_fill())),
                    border: Border { color: self.notif_edge(1.0), width: 1.0, radius: NOTIF_RADIUS.into() },
                    ..Default::default()
                });

                // Slides sideways as a whole (no re-wrap), fading as it goes
                let fade = (1.0 - swipe_dx.abs() / crate::screen::w()).clamp(0.0, 1.0);
                let shifted = if swipe_dx == 0.0 {
                    Element::from(card)
                } else {
                    let card = card.style(move |_| container::Style {
                        background: Some(Background::Color(Color { a: self.cc_fill().a * fade, ..self.cc_fill() })),
                        border: Border { color: self.notif_edge(fade), width: 1.0, radius: NOTIF_RADIUS.into() },
                        ..Default::default()
                    });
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
                    let more = button(text(label).size(12.0).color(p.text_muted))
                        .on_press(Message::ToggleNotifGroup(app.to_owned()))
                        .padding([4, 10])
                        .style(|_, _| button::Style { background: None, ..Default::default() });
                    column![edges, Space::new().height(Length::Fixed(2.0)), container(more).width(Length::Fill).center_x(Length::Fill)]
                        .into()
                };
                if self.expanded_notif_groups.contains(&app) {
                    let t = self.notif_group_progress(&app);
                    let header: Element<'_, Message> = row![
                        text(app.clone()).size(15.0).color(p.text),
                        Space::new().width(Length::Fill),
                        enz_button("Show less", Message::ToggleNotifGroup(app.clone()))
                            .kind(ButtonKind::Quiet)
                            .size(ButtonSize::Sm)
                            .into_element(),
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

    /// A notification card's edge: a faint neutral line that keeps the card apart from what is
    /// behind it, the same for every app (no accent outline)
    pub(crate) fn notif_edge(&self, fade: f32) -> Color {
        let a = if self.is_dark() { 0.07 } else { 0.06 } * fade;
        if self.is_dark() { Color { a, ..Color::WHITE } } else { Color { a, ..Color::BLACK } }
    }

    /// The banner's ✕: a light round button that reads on the banner's own surface
    fn banner_close_btn(&self) -> Element<'_, Message> {
        let p = self.palette();
        let dark = self.is_dark();
        let fill = move |a: f32| if dark { Color { a, ..Color::WHITE } } else { Color { a, ..Color::BLACK } };
        button(
            container(enz_icon("x").size(15.0).tint(p.text_muted).into_element())
                .center_x(Length::Fixed(32.0))
                .center_y(Length::Fixed(32.0)),
        )
        .on_press(Message::DismissHeadsUp)
        .padding(0)
        .style(move |_, status| button::Style {
            background: Some(Background::Color(fill(if matches!(status, button::Status::Pressed) { 0.16 } else { 0.08 }))),
            border: Border { radius: 16.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// Floating heads-up notification banner (Home Screen overlay)
    /// The heads-up card; `top_inset` is the space above it (Home draws it under its status bar,
    /// the banner window sits there already)
    pub(crate) fn view_heads_up_overlay(&self, top_inset: f32) -> Option<Element<'_, Message>> {
        let p = self.palette();
        let Some((ref raw_app, ref app_name, ref title, ref body, icon, _)) = self.heads_up else {
            return None;
        };
        {
            let banner_bg = p.surface_elevated;
            let accent_col = p.accent;
            let mut text_col = column![
                row![
                    text(self.app_for_notification(raw_app).map(|a| a.name.clone()).unwrap_or_else(|| app_name.clone()))
                        .size(11.5)
                        .color(accent_col),
                    Space::new().width(Length::Fill),
                    text("now").size(10.5).color(p.text_subtle),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
                text(title).size(13.5).color(p.text),
            ]
            .spacing(2)
            .width(Length::Fill);
            if !body.trim().is_empty() {
                text_col = text_col.push(text(body).size(12.0).color(p.text_muted));
            }
            let banner_code = notifications::one_time_code(&format!("{title} {body}"));
            let banner_reply = self
                .heads_up_android
                .as_ref()
                .map(|(k, _)| k.clone())
                .filter(|k| self.hw.notifications.iter().any(|n| n.key == *k && n.actions.iter().any(|a| a.reply)));
            let known = self.notif_icon_app(raw_app);
            let lead: Element<'_, Message> = match known {
                Some(app) => self.render_app_badge(app, 34.0, false),
                None => Self::notif_glyph_tile(icon, 34.0, p.text),
            };
            let card = container(
                row![
                    lead,
                    text_col,
                    match (&self.heads_up_action, banner_reply) {
                        // a one-time code: copied with a tap
                        _ if banner_code.is_some() => {
                            enz_button("Copy code", Message::CopyCode(banner_code.clone().unwrap_or_default()))
                                .kind(ButtonKind::Accent)
                                .size(ButtonSize::Sm)
                                .into_element()
                        }
                        // the notification's action instead of the ✕ (the banner is flicked away)
                        (Some((id, key, label)), _) => enz_button(label.clone(), Message::HeadsUpAction(*id, key.clone()))
                            .kind(ButtonKind::Accent)
                            .size(ButtonSize::Sm)
                            .into_element(),
                        // an Android message's Reply: answered from the shade, above the keyboard
                        (None, Some(akey)) => enz_button("Reply", Message::BannerReply(akey))
                            .kind(ButtonKind::Accent)
                            .size(ButtonSize::Sm)
                            .into_element(),
                        (None, None) => self.banner_close_btn(),
                    },
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding([12, 14])
            .width(Length::Fill)
            .style({
                // Glass banner (selected material) floating with a soft shadow, like iOS
                // its own window over an app has nothing to blur behind it: a solid card there
                let mut st = if self.config.panel_glass == 0 || top_inset == 0.0 {
                    container::Style {
                        background: Some(Background::Color(banner_bg)),
                        border: Border { color: self.notif_edge(1.0), width: 1.0, radius: BANNER_RADIUS.into() },
                        ..Default::default()
                    }
                } else {
                    let mut g = self.material_style(BANNER_RADIUS);
                    // banners float over anything: keep them a little denser than Home glass
                    g.background = Some(Background::Color(Color { a: 0.86, ..banner_bg }));
                    g
                };
                // tight enough to fit the banner window's margin under the card
                st.shadow = Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, if self.is_dark() { 0.45 } else { 0.18 }),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 14.0,
                };
                move |_| st
            });
            // a tap opens the app; flicked up, the banner goes (Android / iOS)
            let heads_up_overlay = container(
                iced::widget::mouse_area(card)
                    .on_press_at(|p| Message::BannerDown(p.y))
                    .on_drag(|p| Message::BannerDrag(p.y))
                    .on_release(Message::BannerUp(raw_app.clone())),
            )
            .padding(Padding {
                top: top_inset + 8.0,
                right: 12.0,
                bottom: 0.0,
                left: 12.0,
            })
            .width(Length::Fill);
            Some(heads_up_overlay.into())
        }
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
                            self.heads_up = Some((
                                n.app_name.clone(),
                                nice_app,
                                n.summary.clone(),
                                n.body.clone(),
                                icon,
                                Instant::now(),
                            ));
                            self.heads_up_android = None;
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
                        && shown_at.elapsed() >= Duration::from_millis(4500)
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
                Message::BannerDown(y) => {
                    self.banner_drag = Some((y, y));
                    Task::none()
                }
                Message::BannerDrag(y) => {
                    if let Some((from, _)) = self.banner_drag {
                        // flicked far enough up: gone at once (the lift may land outside the banner)
                        if y - from < -24.0 {
                            self.banner_drag = None;
                            return self.update(Message::DismissHeadsUp);
                        }
                        self.banner_drag = Some((from, y));
                    }
                    Task::none()
                }
                Message::BannerUp(app) => match self.banner_drag.take() {
                    Some((from, to)) if to - from < -24.0 => self.update(Message::DismissHeadsUp),
                    Some((from, to)) if (to - from).abs() > 12.0 => Task::none(),
                    _ => match self.heads_up_android.take() {
                        Some((key, android_app)) => {
                            self.heads_up = None;
                            let banner = self.sync_banner_window();
                            Task::batch([
                                banner,
                                self.update(Message::Android(android_view::AndroidMsg::NotifTap(key, android_app))),
                            ])
                        }
                        None => self.update(Message::OpenNotificationApp(app)),
                    },
                },
                Message::DeleteWebShortcut(id) => {
                    let removed = self.update(Message::RemoveHomeItem(id.clone()));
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
                            // A tap on an Android card (Linux cards have their own button) opens its
                            // app where we have one: Phone → Recents, SMS → Messages
                            None => {
                                // A collapsed stack: the first tap opens it (iOS / Pixel)
                                if let Some((app, _)) = key.strip_prefix("grp:").and_then(|g| g.split_once('\u{1e}')) {
                                    return self.update(Message::ToggleNotifGroup(app.to_owned()));
                                }
                                // an Android notification with nothing to open (a system notice):
                                // its options instead of a tap that does nothing
                                if self.hw.notifications.iter().any(|n| n.shell_key() == key && !n.has_intent) {
                                    return self.open_notif_menu(&key);
                                }
                                // the lock screen: it opens once the phone is unlocked (keypad first)
                                if self.locked {
                                    return self.update(Message::LockNotifTap(key));
                                }
                                let first = key.strip_prefix("grp:").map(|g| g.split('\u{1f}').next().unwrap_or("")).unwrap_or(&key);
                                if let Some(msg) = self.notif_open_message(first) {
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
