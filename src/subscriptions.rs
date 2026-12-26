//! The shell's subscriptions: timers, frame ticks, bridge events, gestures

use super::*;

impl PhoneShell {
    pub(crate) fn subscription(&self) -> Subscription<Message> {
        if settings_app::settings_mode() {
            return self.settings_app_subscription();
        }
        let mut subs = vec![
            iced::event::listen_with(|ev, _, id| match ev {
                iced::Event::Window(iced::window::Event::Resized(size)) => Some(Message::WindowResized(id, size)),
                iced::Event::Touch(iced::touch::Event::FingerPressed { position, .. }) => {
                    Some(Message::PointerDown(position))
                }
                iced::Event::Touch(iced::touch::Event::FingerLifted { .. }) => Some(Message::TouchLifted),
                _ => None,
            }),
            bridge::subscription().map(Message::Bridge),
            notifications::subscription().map(Message::LinuxNotif),
            web_downloads::subscription().map(Message::WebDownloaded),
            crate::desktop_launch::subscription().map(Message::DesktopLaunch),
            crate::desktop_notify::clicks().map(Message::DesktopNotifClick),
        ];
        if let Some(deadline) = self.linux_notifications.iter().filter_map(|n| n.expires_ms).min() {
            subs.push(Subscription::run_with(deadline, |&deadline| {
                futures::stream::once(async move {
                    tokio::time::sleep(Duration::from_millis(deadline.saturating_sub(notifications::now_ms()))).await;
                    Message::LinuxNotif(notifications::LinuxNotifEvent::Expire)
                })
            }));
        }
        if self.lock_frame_pending.is_some() {
            subs.push(iced::window::frames().map(|_| Message::LockFrameTick));
        }
        if self.drawer_visible && self.drawer_kb.moving() {
            subs.push(iced::window::frames().map(Message::DrawerKbTick));
        }
        // Permission prompts (the phone services ask before an app's first use)
        subs.push(consent::requests().map(Message::ConsentAsk));
        // Desktop portals for the Linux apps (file chooser, settings, access, …)
        subs.push(portal::subscription().map(Message::Portal));
        // Links the browser hands on (it runs apart, on its own bus)
        subs.push(link_socket::subscription().map(Message::Portal));
        // apps keeping the screen on (a video): org.freedesktop.ScreenSaver on the shell's bus
        subs.push(screen_inhibit::subscription().map(Message::Portal));
        // Screen off: no periodic wakeups at all (clock/weather/stats/theme poll resume on wake)
        if self.screen_off {
            return Subscription::batch(subs);
        }
        subs.push(self.mtheme.subscription().map(Message::Theme));
        subs.push(iced::time::every(Duration::from_secs(5)).map(|_| Message::Tick));
        // voice typing: the level meter while listening
        if self.recorder.live.is_some() {
            subs.push(iced::time::every(Duration::from_millis(150)).map(|_| Message::Recorder(crate::recorder::RecMsg::Tick)));
        }
        if !self.activity.is_empty() || crate::activity::any() {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::ActivityTick));
        }
        if self.ai_downloading {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Ai(crate::ai_view::AiMsg::Progress)));
        }
        if self.builtin_view == BuiltinView::Settings(SettingsPage::PhoneLink) {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Link(crate::link::LinkMsg::Refresh)));
        }
        if self.builtin_view == BuiltinView::Settings(SettingsPage::Accounts) {
            subs.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::Dav(crate::dav_view::DavMsg::Refresh)));
        }
        if self.screening_active() {
            subs.push(iced::time::every(Duration::from_millis(200)).map(|_| Message::Screen(crate::call_screen::ScreenMsg::Tick)));
        }
        if matches!(self.dictation, crate::dictation::State::Listening(..)) {
            subs.push(iced::time::every(Duration::from_millis(100)).map(|_| Message::DictateTick));
        }
        // screen recording: the countdown and the status bar's timer
        if self.rec_state.busy() {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::ScreenRecordTick));
        }
        if self.lifecycle.has_pending() && self.config.suspend_after_secs > 0 {
            // A background app is about to be suspended: second-level timing
            subs.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::LifecycleTick));
        } else if self.lifecycle.frozen_count() > 0 {
            // Only frozen apps: hibernation (minutes) and memory pressure need no 2 s wakeups.
            // Every shell message rebuilds all window views (~1 % CPU at 2 s).
            subs.push(iced::time::every(Duration::from_secs(30)).map(|_| Message::LifecycleTick));
        }
        // the lock screen's glance page: where the finger went (a drag over the cards scrolls
        // them, it isn't the tap that unlocks)
        if self.locked && !self.lock_pad {
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) => Some(Message::PointerMotion(position)),
                _ => None,
            }));
        }
        if matches!(self.press_hold, Some((PressTarget::QsTile(_), _)))
            || (self.press_hold.is_some() && !self.long_press_fired)
            || self.page_drag.is_some()
            || self.widget_drag_candidate.is_some()
            || self.widget_resize.is_some()
        {
            if self.press_hold.is_some() && !self.long_press_fired {
                subs.push(iced::time::every(Duration::from_millis(70)).map(|_| Message::HoldCheck));
            }
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::PointerMotion(position))
                }
                iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) => {
                    Some(Message::PointerMotion(position))
                }
                iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => {
                    Some(Message::PointerCancelled)
                }
                iced::Event::Touch(iced::touch::Event::FingerLifted { .. })
                | iced::Event::Mouse(iced::mouse::Event::ButtonReleased(_)) => {
                    Some(Message::PageDragEnd)
                }
                _ => None,
            }));
        }
        let page_locked = matches!(self.page_drag, Some((_, _, true)));
        if (self.page_pos - self.page_target as f32).abs() > 0.001 && !page_locked {
            // paced by the display (frame callbacks), not a wall-clock timer: a 16 ms timer
            // drifted against the refresh and the snap-back ran at ~20 fps
            subs.push(iced::window::frames().map(|_| Message::PageTick));
        }
        // Bare Home Screen: every finger lift may need to snap the pages
        if self.builtin_view == BuiltinView::None
            && !self.locked
            && self.home_sheet.is_none()
            && self.open_folder.is_none()
            && self.page_drag.is_none()
            && self.widget_drag_candidate.is_none()
            && !(self.press_hold.is_some() && !self.long_press_fired)
        {
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Touch(iced::touch::Event::FingerLifted { .. })
                | iced::Event::Touch(iced::touch::Event::FingerLost { .. })
                | iced::Event::Mouse(iced::mouse::Event::ButtonReleased(_)) => Some(Message::PageDragEnd),
                _ => None,
            }));
        }
        let has_widget = |k: WidgetKind| {
            self.config
                .home_pages
                .iter()
                .flatten()
                .any(|it| {
                    matches!(it, HomeItem::Widget(w) if w.kind == k
                        || (w.kind == WidgetKind::Stack && w.opts.stack_current() == k))
                })
        };
        // the lock screen's live timer countdown: a redraw a second while one runs
        if self.locked
            && (self.clock.stopwatch.since.is_some()
                || self.timer_end_ms.is_some_and(|t| {
                    t > SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
                }))
        {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::LockTimerTick));
        }
        if self.locked || self.shade_visible {
            // Lock screen / Control Center media card
            let every = if self.now_playing.is_some() { 2 } else { 10 };
            subs.push(iced::time::every(Duration::from_secs(every)).map(|_| Message::MusicTick));
        }
        if self.builtin_view == BuiltinView::None && !self.locked {
            if has_widget(WidgetKind::Music) || matches!(self.home_sheet, Some(HomeSheet::Gallery(_))) {
                let every = if self.now_playing.is_some() { 2 } else { 10 };
                subs.push(iced::time::every(Duration::from_secs(every)).map(|_| Message::MusicTick));
            }
            if has_widget(WidgetKind::System) || matches!(self.home_sheet, Some(HomeSheet::Gallery(_))) {
                subs.push(iced::time::every(Duration::from_secs(3)).map(|_| Message::SysTick));
            }
        }
        let splash_age = self.launch_splash.as_ref().map(|s| s.2.elapsed());
        if self.splash_card && splash_age.is_some_and(|a| a < Duration::from_millis(SPLASH_CARD_MS + 260)) {
            // the card grows in the compositor: only wake to take over from it and fade the label in
            let ms = if splash_age.is_some_and(|a| a < Duration::from_millis(SPLASH_CARD_MS)) { 100 } else { 40 };
            subs.push(iced::time::every(Duration::from_millis(ms)).map(|_| Message::SplashTick));
        } else if (!self.splash_card && splash_age.is_some_and(|a| a < Duration::from_millis(360)))
            || self.splash_failed.map(|t| t.elapsed() >= Duration::from_millis(SPLASH_FAIL_MS - 320)).unwrap_or(false)
        {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::SplashTick));
        } else if self.launch_splash.is_some() && self.splash_done.is_some() {
            // the app is opening over it: only drop it later (redrawing Home every 16 ms here
            // cost the opening app frames)
            subs.push(iced::time::every(Duration::from_millis(100)).map(|_| Message::SplashTick));
        } else if self.launch_splash.is_some() {
            // Waiting for the app's first window: watch for a failed start
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::SplashTick));
        }
        if self.lock_pad_anim.is_some() {
            subs.push(iced::window::frames().map(|_| Message::LockPadTick));
        }
        if self.stack_anim.is_some() {
            // frame-paced (a 16 ms timer drifted against the display and rebuilt every view)
            subs.push(iced::window::frames().map(|_| Message::StackAnimTick));
        }
        if self.pending_night_temp.is_some() {
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::NightLightFlush));
        }
        if self.home_edit && self.dragging_home_icon.is_none() && self.home_sheet.is_none() {
            subs.push(iced::time::every(Duration::from_millis(60)).map(|_| Message::JiggleTick));
        }
        if !self.home_slide.is_empty()
            || self.folder_opening()
            || (!self.config.reduce_motion && self.drag_session.as_ref().is_some_and(|s| s.lifted.elapsed().as_millis() < 110))
        {
            subs.push(iced::window::frames().map(|_| Message::HomeSlideTick));
        }
        if self.dragging_home_icon.is_some() {
            subs.push(iced::time::every(Duration::from_millis(50)).map(|_| Message::JiggleTick));
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::HomeDragMove(position))
                }
                iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) => {
                    Some(Message::HomeDragMove(position))
                }
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))
                | iced::Event::Touch(iced::touch::Event::FingerLifted { .. }) => Some(Message::HomeDragEnd),
                iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => Some(Message::PointerCancelled),
                _ => None,
            }));
        }
        if self.banner_moving() {
            subs.push(iced::window::frames().map(|_| Message::BannerFrame));
        }
        if self.banner_drag.is_some() {
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) => Some(Message::BannerDrag(position)),
                iced::Event::Touch(iced::touch::Event::FingerLifted { .. }) => Some(Message::BannerUp),
                iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => Some(Message::BannerCancel),
                _ => None,
            }));
        }
        // a finger held still on a notification: its options sheet after a moment
        if self.notif_menu.is_none() && (self.notif_swipe.as_ref().is_some_and(|(_, _, _, axis)| axis.is_none())
            || matches!(self.banner_drag, Some((_, Some(_))))) {
            subs.push(iced::time::every(Duration::from_millis(60)).map(|_| Message::NotifHoldTick));
        }
        if self.notif_swipe.is_some() {
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::NotifSwipeMove(position))
                }
                iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) => {
                    Some(Message::NotifSwipeMove(position))
                }
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(_))
                | iced::Event::Touch(iced::touch::Event::FingerLifted { .. })
                | iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => {
                    Some(Message::NotifSwipeEnd)
                }
                _ => None,
            }));
        }
        if self.notif_fling.is_some() || self.notif_collapse.is_some() || (self.locked && self.lock_cards_arriving()) {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::NotifFlingTick));
        }
        // the lock screen's "Swipe up to unlock" nudge
        if self.lock_hint_at.is_some_and(|t| t.elapsed() < Duration::from_millis(650)) {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Noop));
        }
        if self.notif_expand_anim.is_some() {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::NotifExpandTick));
        }
        if self.recent_swipe.is_some() {
            subs.push(iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::RecentSwipeMove(position.x))
                }
                iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) => {
                    Some(Message::RecentSwipeMove(position.x))
                }
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(_))
                | iced::Event::Touch(iced::touch::Event::FingerLifted { .. })
                | iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => {
                    Some(Message::RecentSwipeEnd)
                }
                _ => None,
            }));
        }
        if self.heads_up.is_some()
            || self.volume_hud_until.is_some()
            || self.preview_until.is_some()
            || self.toast_until.is_some()
            || self.banner_window.is_some()
            || self.lockout_until.is_some()
            || self.hw.call_state == "active"
        {
            subs.push(iced::time::every(Duration::from_millis(400)).map(|_| Message::HeadsUpTick));
        }
        if self.local_brightness.is_some() || !self.local_volumes.is_empty() {
            subs.push(
                iced::time::every(Duration::from_millis(90)).map(|_| Message::SliderSettleTick),
            );
        }
        Subscription::batch(subs)
    }
}
