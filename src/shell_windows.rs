//! The shell's transient windows: the volume HUD, the screenshot preview, notification banners, the Control Center / App Library panels and the on-screen keyboard

use super::*;

impl PhoneShell {
    /// Volume key: show the HUD (its own window above apps) for a moment
    pub(crate) fn show_volume_hud(&mut self) -> Task<Message> {
        self.volume_hud_until = Some(Instant::now() + Duration::from_millis(2600));
        if settings_app::settings_mode() || self.hud_window.is_some() {
            return Task::none();
        }
        let (id, task) = open_shell_window(ShellWindowKind::Hud, Size::new(HUD_W, HUD_H), true);
        self.windows.insert(id, ShellWindowKind::Hud);
        self.hud_window = Some(id);
        task
    }

    /// The HUD opened out (Android's volume panel): its small window swapped for the wide one,
    /// which stays a little longer
    pub(crate) fn expand_volume_hud(&mut self) -> Task<Message> {
        if settings_app::settings_mode() {
            return Task::none();
        }
        if self.hud_window.is_some_and(|id| self.windows.get(&id) == Some(&ShellWindowKind::HudWide)) {
            return Task::none();
        }
        self.volume_hud_until = Some(Instant::now() + Duration::from_millis(5000));
        let close = match self.hud_window.take() {
            Some(old) => {
                self.windows.remove(&old);
                window::close(old)
            }
            None => Task::none(),
        };
        let (id, open) = open_shell_window(ShellWindowKind::HudWide, Size::new(HUD_WIDE_W, HUD_H), true);
        self.windows.insert(id, ShellWindowKind::HudWide);
        self.hud_window = Some(id);
        Task::batch([open, close])
    }

    /// A screenshot's picture in the corner for a moment (Android / iOS); a tap opens Photos
    pub(crate) fn show_screenshot_preview(&mut self) -> Task<Message> {
        let Some((w, h, rgba)) = screenshot::take_thumbnail() else { return Task::none() };
        self.preview_image = Some(iced::widget::image::Handle::from_rgba(w, h, rgba));
        self.preview_until = Some(Instant::now() + Duration::from_millis(4000));
        if settings_app::settings_mode() || self.preview_window.is_some() {
            return Task::none();
        }
        let (id, task) = open_shell_window(ShellWindowKind::Preview, Size::new(PREVIEW_W, PREVIEW_H), true);
        self.windows.insert(id, ShellWindowKind::Preview);
        self.preview_window = Some(id);
        task
    }

    /// An Android app's toast (the shell stands in for Android's status bar): a pill above the
    /// bottom until Android says its time is up (long ones a few seconds more)
    pub(crate) fn show_android_toast(&mut self, id: u64, text: String, long: bool) -> Task<Message> {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return Task::none();
        }
        self.android_toast = Some((id, text));
        self.toast_until = Some(Instant::now() + Duration::from_millis(if long { 7000 } else { 4500 }));
        if settings_app::settings_mode() || self.toast_window.is_some() {
            return Task::none();
        }
        let (wid, task) = open_shell_window(ShellWindowKind::Toast, Size::new(TOAST_W, TOAST_H), true);
        self.windows.insert(wid, ShellWindowKind::Toast);
        self.toast_window = Some(wid);
        task
    }

    /// The toast goes: Android's hide for it (`id`), or its time ran out (None)
    pub(crate) fn hide_android_toast(&mut self, id: Option<u64>) -> Task<Message> {
        if id.is_some() && self.android_toast.as_ref().map(|t| t.0) != id {
            return Task::none();
        }
        self.android_toast = None;
        self.toast_until = None;
        if let Some(wid) = self.toast_window.take() {
            self.windows.remove(&wid);
            return window::close(wid);
        }
        Task::none()
    }

    pub(crate) fn view_android_toast(&self) -> Element<'_, Message> {
        let Some((_, t)) = self.android_toast.as_ref() else {
            return Space::new().into();
        };
        let pill = container(
            text(t.clone())
                .size(14.0)
                .color(Color::WHITE)
                .align_x(iced::alignment::Horizontal::Center)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .padding(Padding { top: 10.0, bottom: 10.0, left: 18.0, right: 18.0 })
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba(0.12, 0.12, 0.14, 0.92))),
            border: Border { radius: 20.0.into(), ..Default::default() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.35), offset: Vector::new(0.0, 2.0), blur_radius: 8.0 },
            ..Default::default()
        });
        container(pill).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into()
    }

    pub(crate) fn close_screenshot_preview(&mut self) -> Task<Message> {
        self.preview_until = None;
        self.preview_image = None;
        if let Some(id) = self.preview_window.take() {
            self.windows.remove(&id);
            return window::close(id);
        }
        Task::none()
    }

    /// The heads-up banner's window over apps: open while a banner shows (not over the lock screen
    /// or an open shade, which list notifications themselves), closed once it goes
    pub(crate) fn sync_banner_window(&mut self) -> Task<Message> {
        let wanted = self.heads_up.is_some() && !self.locked && !self.shade_visible && !settings_app::settings_mode();
        if !wanted {
            self.banner_drag = None;
        }
        match (wanted, self.banner_window) {
            (true, None) => {
                let (id, task) = open_shell_window(ShellWindowKind::Banner, Size::new(crate::screen::w(), BANNER_H), true);
                self.windows.insert(id, ShellWindowKind::Banner);
                self.banner_window = Some(id);
                task
            }
            (false, Some(id)) => {
                self.banner_window = None;
                self.windows.remove(&id);
                window::close(id)
            }
            _ => Task::none(),
        }
    }

    pub(crate) fn view_screenshot_preview(&self) -> Element<'_, Message> {
        let Some(handle) = self.preview_image.clone() else {
            return Space::new().into();
        };
        let picture = container(
            iced::widget::image(handle)
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(iced::ContentFit::Cover)
                .border_radius(10.0),
        )
        .padding(3)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(Color::WHITE)),
            border: Border { radius: 13.0.into(), ..Default::default() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.45), offset: Vector::new(0.0, 2.0), blur_radius: 8.0 },
            ..Default::default()
        });
        // Share and Delete over its foot (Android's preview), the picture opens Photos
        let round = |icon: &'static str, msg: Message| {
            button(container(enz_icon(icon).size(15.0).tint(Color::WHITE).into_element()).center_x(Length::Fixed(32.0)).center_y(Length::Fixed(32.0)))
                .on_press(msg)
                .padding(0)
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .style(|_, st| button::Style {
                    background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, if matches!(st, button::Status::Pressed) { 0.85 } else { 0.62 }))),
                    border: Border { radius: 16.0.into(), ..Default::default() },
                    ..Default::default()
                })
        };
        let actions = container(
            row![round("share-2", Message::ScreenshotPreviewShare), round("trash-2", Message::ScreenshotPreviewDelete)].spacing(8),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .align_y(iced::alignment::Vertical::Bottom)
        .padding(iced::Padding { bottom: 10.0, ..Default::default() });
        iced::widget::stack![iced::widget::mouse_area(picture).on_press(Message::ScreenshotPreviewTap), actions].into()
    }

    pub(crate) fn close_volume_hud(&mut self) -> Task<Message> {
        self.volume_hud_until = None;
        if let Some(id) = self.hud_window.take() {
            self.windows.remove(&id);
            return window::close(id);
        }
        Task::none()
    }

    /// The Control Center page is scrolled to its end, or fits without scrolling
    pub(crate) fn shade_at_end(&self) -> bool {
        let (content, view, offset) = self.shade_scroll;
        // (the page's content has a 1 px probe under it: `mobile_scroll`)
        view <= 0.0 || content + 1.0 <= view + 2.0 || offset + view >= content + 1.0 - 2.0
    }

    /// Where a drag up starts closing the shade: anywhere low on the plain Control Center; only
    /// the bottom strip while the content scrolls (notifications), so it can scroll. With the
    /// notifications under the controls that strip is just the handle row under the list (the
    /// list ends `NAV_BAR_H` + 8 + 18 + 14 dp above the bottom, `view_shade`), so a swipe up on
    /// the lowest card scrolls instead of closing the panel; once the page is at its end, a swipe
    /// up anywhere closes it
    pub(crate) fn sync_shade_dismiss(&self) {
        if settings_app::settings_mode() {
            return;
        }
        let y = if self.config.cc_notifications_below {
            if self.shade_at_end() {
                // nothing more to scroll: a swipe up anywhere closes it
                0.0
            } else {
                crate::screen::h() - (NAV_BAR_H + 8.0 + 18.0 + 14.0)
            }
        } else if self.shade_tab == ShadeTab::Notifications {
            crate::screen::h() - 120.0
        } else {
            440.0
        };
        bridge::send_command(&BridgeCommand::SetShadeDismissFrom { y, tabs: !self.config.cc_notifications_below });
    }

    pub(crate) fn open_or_switch_shade(&mut self, tab: ShadeTab) -> Task<Message> {
        self.shade_tab = tab;
        self.sync_shade_dismiss();
        self.shade_visible = true;
        self.drawer_visible = false;
        bridge::send_command(&BridgeCommand::ShadeOpen);
        Task::none()
    }

    pub(crate) fn close_shade_window(&mut self) -> Task<Message> {
        // a notification's options sheet open in it goes with it
        if self.notif_menu.as_ref().is_some_and(|m| m.in_shade) {
            self.notif_menu = None;
        }
        // (and a reply being written)
        self.notif_reply = None;
        if self.shade_visible {
            self.shade_visible = false;
            bridge::send_command(&BridgeCommand::ShadeClose);
        }
        Task::none()
    }

    pub(crate) fn open_drawer(&mut self) -> Task<Message> {
        self.rescan_apps_if_changed();
        self.drawer_visible = true;
        self.shade_visible = false;
        self.context_menu = None;
        self.abort_home_drag();
        bridge::send_command(&BridgeCommand::DrawerOpen);
        // what search looks inside, fresh (at most a minute old)
        if self.search_index.as_ref().and_then(|i| i.built).is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            return Task::perform(
                async {
                    let texts = crate::phone_api::messages().await;
                    let ix = tokio::task::spawn_blocking(move || crate::search::build(texts)).await.unwrap_or_default();
                    std::sync::Arc::new(ix)
                },
                Message::SearchIndex,
            );
        }
        Task::none()
    }

    pub(crate) fn close_drawer(&mut self) -> Task<Message> {
        self.drawer_menu = None;
        self.share = None;
        if self.drawer_visible {
            self.drawer_visible = false;
            self.drawer_search.clear();
            self.drawer_kb = DrawerKb::default();
            bridge::send_command(&BridgeCommand::DrawerClose);
        }
        Task::none()
    }

    pub(crate) fn open_osk_window(&mut self) -> Task<Message> {
        // The keyboard belongs to the main shell alone (it types into whatever is focused, these
        // apps included). An app process (Settings, Phone, Clock: this binary in settings mode)
        // opening its own got a second keyboard that stayed over Home once the app went away
        if settings_app::settings_mode() {
            return Task::none();
        }
        if self.osk_window.is_some() {
            return Task::none();
        }
        self.osk_prepare();
        if self.drawer_visible {
            self.drawer_kb.set(1.0);
        }
        // voice typing's word-by-word recogniser loads its model now (some seconds), not at the
        // first tap on the microphone
        if self.dictation_ok && self.config.keyboard_voice {
            std::thread::spawn(crate::dictation::ensure_streaming);
        }
        // asked for again while sliding away: it slides back up
        if let Some(id) = self.osk_leaving.take() {
            self.osk_window = Some(id);
            bridge::send_command(&BridgeCommand::OskSlide { up: true });
            return Task::none();
        }
        let (id, open_task) =
            open_shell_window(ShellWindowKind::Osk, Size::new(crate::screen::w(), OSK_H), false);
        self.windows.insert(id, ShellWindowKind::Osk);
        self.osk_window = Some(id);
        // contacts' names are words (not "corrected", and suggested): read now and then
        let names = if self.osk_contacts_at.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(600)) {
            self.osk_contacts_at = Some(std::time::Instant::now());
            Task::perform(
                async {
                    let words: Vec<String> = crate::phone_api::contacts()
                        .await
                        .into_iter()
                        .flat_map(|c| c.name.split(|ch: char| !ch.is_alphabetic()).map(str::to_owned).collect::<Vec<_>>())
                        .filter(|w| w.chars().count() >= 2)
                        .collect();
                    osk_predict::set_names(words);
                },
                |()| Message::Noop,
            )
        } else {
            Task::none()
        };
        Task::batch([open_task, names])
    }

    pub(crate) fn close_osk_window(&mut self) -> Task<Message> {
        // (what the keyboard learned, to disk)
        osk_predict::save();
        // voice typing stops with the keyboard: what it heard isn't typed anywhere
        if let crate::dictation::State::Listening(stop, ..) = &self.dictation {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            self.dictation_discard = true;
        }
        let leaving = match self.osk_leaving.take() {
            Some(id) => {
                self.windows.remove(&id);
                window::close(id)
            }
            None => Task::none(),
        };
        if let Some(id) = self.osk_window.take() {
            self.windows.remove(&id);
            self.drawer_kb.set(0.0);
            return Task::batch([leaving, window::close(id)]);
        }
        leaving
    }

    /// The keyboard put away with nothing else changing (hide key, Back, the field let go): it
    /// slides down (the app under it takes the room back at once), then closes; in the App Library
    /// the search bar rides down on it
    pub(crate) fn dismiss_osk_window(&mut self) -> Task<Message> {
        let Some(id) = self.osk_window else { return Task::none() };
        if self.osk_leaving.is_some() {
            return self.close_osk_window();
        }
        // (what the keyboard learned, to disk)
        osk_predict::save();
        self.osk_window = None;
        self.osk_leaving = Some(id);
        bridge::send_command(&BridgeCommand::OskSlide { up: false });
        let close = Task::perform(async { tokio::time::sleep(Duration::from_millis(300)).await }, move |_| Message::OskLeft(id));
        if !self.drawer_visible {
            return close;
        }
        // the bar moves with the keyboard: its frames reach the screen a little later, so it
        // starts together with it (no head start going down)
        self.drawer_kb.set(0.0);
        // the search field lets go too (iOS / Android): a tap on it then brings the keyboard
        // back (the compositor shows it for a field newly focused, not one tapped again)
        let unfocus = iced::widget::operation::focus(iced::widget::Id::new("__none__"));
        Task::batch([unfocus, close])
    }
}

impl PhoneShell {
    /// The Back swipe's bubble (its own small window; the compositor slides it out of the edge
    /// under the finger, grows it as the swipe nears Back and fades it after): a disc with an
    /// arrow pointing out of the edge it came from
    pub(crate) fn view_back_bubble(&self, left: bool) -> Element<'_, Message> {
        let p = self.palette();
        let (bg, ink) = (p.surface_elevated, p.text);
        let rim = Color { a: 0.14, ..p.text };
        let d = BACK_BUBBLE - 12.0;
        container(
            container(enz_icon(if left { "chevron-left" } else { "chevron-right" }).size(22.0).tint(ink).into_element())
                .width(Length::Fixed(d))
                .height(Length::Fixed(d))
                .center_x(Length::Fixed(d))
                .center_y(Length::Fixed(d))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { color: rim, width: 1.0, radius: (d / 2.0).into() },
                    shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.28), offset: Vector::new(0.0, 2.0), blur_radius: 5.0 },
                    ..Default::default()
                }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    }
}
