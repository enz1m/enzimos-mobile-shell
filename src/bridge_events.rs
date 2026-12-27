//! Events from the compositor's hardware bridge (windows, gestures, phone state)

use super::*;

impl PhoneShell {
    /// Events from the compositor's hardware bridge
    pub(crate) fn update_bridge(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::Bridge(ev) => match ev {
                    BridgeEvent::Connected if settings_app::settings_mode() => {
                        self.bridge_connected = true;
                        Task::none()
                    }
                    BridgeEvent::Connected => {
                        bridge::send_command(&BridgeCommand::Keyguard { locked: self.locked });
                        bridge::send_command(&BridgeCommand::AndroidPromptAnswer { answer: "sim".into() });
                        self.bridge_connected = true;
                        // started locked: the rest of locking (open app behind the lock screen, panels
                        // closed) needs the compositor
                        let lock_task = if self.locked {
                            self.locked = false;
                            self.activate_lockscreen(false)
                        } else {
                            Task::none()
                        };
                        // A shell (re)started under an open App Library: the compositor still shows it
                        // while we think it's closed (Back and the handle did nothing): close it
                        if !self.drawer_visible {
                            bridge::send_command(&BridgeCommand::DrawerClose);
                        }
                        bridge::send_command(&BridgeCommand::SetReduceMotion { enabled: self.config.reduce_motion });
                        // App Link's server runs while the setting is on (also after a phone restart)
                        if self.config.app_link && !settings_app::settings_mode() {
                            bridge::send_command(&BridgeCommand::SetAppLink { enabled: true, reset: false });
                        }
                        if !settings_app::settings_mode() {
                            bridge::send_command(&BridgeCommand::SetDesktopMode { enabled: self.config.desktop_mode });
                        }
                        self.send_shell_style();
                        self.push_screen_anim();
                        // Gesture navigation: apps reach the bottom edge (only the home pill floats on top)
                        bridge::send_command(&BridgeCommand::SetNavReserved { reserved: self.config.nav_buttons });
                        self.sync_home_gestures();
                        self.push_glass_to_compositor();
                        for (app_id, scale) in &self.config.app_scales {
                            bridge::send_command(&BridgeCommand::SetAppScale {
                                app_id: app_id.clone(),
                                scale: *scale,
                            });
                        }
                        let has_contacts_widget = self
                            .config
                            .home_pages
                            .iter()
                            .flatten()
                            .any(|it| matches!(it, HomeItem::Widget(w) if w.kind == WidgetKind::Contacts));
                        let people = if has_contacts_widget { Self::load_people_task() } else { Task::none() };
                        // (Android apps in the library may have moved their launcher entry)
                        let android = if self.config.android_apps.is_empty() {
                            Task::none()
                        } else {
                            fetch_items(BridgeCommand::GetAndroidApps, |l| Message::Android(android_view::AndroidMsg::Loaded(l)))
                        };
                        Task::batch([lock_task, people, android, self.refresh_weather(false)])
                    }
                    BridgeEvent::Disconnected => {
                        self.bridge_connected = false;
                        Task::none()
                    }
                    BridgeEvent::State(mut hw) => {
                        // Protect active slider drags from lagging Android state echoes!
                        if let Some((val, _)) = self.local_brightness {
                            hw.brightness = val;
                        }
                        if let Some(&(val, _)) = self.local_volumes.get("media") {
                            hw.media_volume = val;
                        }
                        if let Some(&(val, _)) = self.local_volumes.get("ring") {
                            hw.ring_volume = val;
                        }
                        if let Some(&(val, _)) = self.local_volumes.get("alarm") {
                            hw.alarm_volume = val;
                        }
                        if let Some(&(val, _)) = self.local_volumes.get("notification") {
                            hw.notification_volume = val;
                        }
                        let prev_call = self.hw.call_state.clone();
                        // who / how long, for the "Call ended" moment (self.hw is replaced below)
                        let prev_title = if !self.hw.call_name.trim().is_empty() {
                            self.hw.call_name.clone()
                        } else if !self.hw.call_number.trim().is_empty() {
                            self.hw.call_number.clone()
                        } else {
                            "Unknown caller".to_owned()
                        };
                        let prev_secs = self.call_elapsed_secs();
                        let mut ended_task: Option<Task<Message>> = None;
                        let windows_changed = self.hw.windows != hw.windows;
                        // An app opened from outside the shell (Terminal, xdg-open, another app) comes to
                        // the front: App Library / Control Center / keyboard make way (iOS / Android)
                        let foreign_open = !self.hw.windows.is_empty()
                            && hw.windows.iter().any(|w| {
                                w.active && !w.ghost && !self.hw.windows.iter().any(|o| o.id == w.id)
                            });
                        // A file chooser the portal started (portal.rs) comes to the front: it is
                        // the answer to what the person just did in the app
                        if let Some(id) = hw
                            .windows
                            .iter()
                            .find(|w| w.app_id == portal::CHOOSER_APP_ID && !w.ghost && !self.hw.windows.iter().any(|o| o.id == w.id))
                            .map(|w| w.id)
                        {
                            bridge::send_command(&BridgeCommand::WmFocus { id });
                        }
                        // the app in front (however it got there: Recents, another app) is being
                        // looked at: what arrives meanwhile doesn't badge it either
                        if let Some(w) = hw.windows.iter().find(|w| w.active && !w.ghost) {
                            if let Some(id) = self.find_app_for_window(&w.app_id, &w.title).map(|a| a.id.clone()) {
                                self.mark_badge_seen(&id);
                            }
                        }
                        let dark_changed = self.hw.android_dark != hw.android_dark;
                        if hw.battery_level > 0 {
                            self.battery_history.record(hw.battery_level, hw.battery_charging);
                        }
                        // Blocked apps (Settings → Notifications) don't show anywhere
                        // (and categories turned off: an Android channel)
                        hw.notifications.retain(|n| !self.android_notif_blocked(n));
                        // New Android notifications go into the history (once each; the shell keeps it)
                        if !settings_app::settings_mode() {
                            // the first list after a start is what was already there: no banners for it
                            let primed = self.android_notifs_primed;
                            self.android_notifs_primed = true;
                            let now_s = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                            for n in &hw.notifications {
                                // A radio reconnect can repost the same status with a new timestamp.
                                // Keep the live card, but only interrupt for changes to that status.
                                if matches!(n.package().as_str(), "android" | "com.android.phone" | "com.android.systemui" | "com.android.shell")
                                    && !n.key.is_empty()
                                {
                                    let content = (n.title.clone(), n.text.clone());
                                    if self.system_notices.get(&n.key) == Some(&content) {
                                        continue;
                                    }
                                    if self.system_notices.len() >= 128 { self.system_notices.clear(); }
                                    self.system_notices.insert(n.key.clone(), content);
                                }
                                let key = format!("{}|{}|{}|{}", n.app, n.title, n.text, n.when);
                                if self.seen_android_notifs.insert(key) {
                                    let (app, icon) = notifications::android_app(&n.package(), &n.app);
                                    self.record_notif_history(app.clone(), &n.app, icon, &n.title, &n.text, n.when, true);
                                    // a one-time code just in: the keyboard offers it (memory only,
                                    // not the clipboard), as iOS's "From Messages" does
                                    if primed
                                        && n.when + 120 >= now_s
                                        && let Some(code) = notifications::one_time_code(&format!("{} {}", n.title, n.text))
                                    {
                                        self.osk_clip = Some((code, Instant::now()));
                                        self.osk_clip_is_code = true;
                                    }
                                    // a new Android notification shows its banner over apps too (heads-up):
                                    // dismissable ones posted just now, not ongoing status ones
                                    if primed
                                        && n.clearable
                                        && n.when + 60 >= now_s
                                        && self.focus_allows(&self.notif_app_key_android(n))
                                        && self.config.notif_banners
                                        && !n.title.trim().is_empty()
                                        // Android's silent / minimised ones never pop up; nor a muted
                                        // app's, or one whose banners are off
                                        && !matches!(n.importance, 1 | 2)
                                        && self.notif_banner_ok(&self.notif_app_key_android(n))
                                    {
                                        // (a click on the desktop's banner opens it as a tap on this one does)
                                        let open = n.key.split('|').nth(1).is_some_and(|p| !p.is_empty() && p != "android").then(|| {
                                            crate::desktop_notify::Open::Android { key: n.key.clone(), app: n.app.clone() }
                                        });
                                        crate::desktop_notify::forward(&app, &n.title, &n.text, open);
                                        if self.banner_drag.is_some() || self.banner.expanded { continue; }
                                        if self.heads_up.is_none() || self.heads_up_android.as_ref() != Some(&n.key) {
                                            self.begin_banner();
                                        }
                                        self.heads_up_linux = None;
                                        self.heads_up = Some((n.app.clone(), app, n.title.clone(), n.text.clone(), icon, Instant::now()));
                                        self.heads_up_action = None;
                                        self.banner_drag = None;
                                        self.heads_up_android = Some(n.key.clone());
                                    }
                                }
                            }
                        }
                        if let Some(key) = &self.heads_up_android
                            && !hw.notifications.iter().any(|n| n.key == *key) {
                            self.heads_up = None;
                            self.heads_up_android = None;
                        }
                        let notifs_changed = self.hw.notifications != hw.notifications;
                        self.hw = hw;
                        // Settings → Notifications lists the apps (and their categories) seen
                        if notifs_changed && !settings_app::settings_mode() {
                            self.remember_android_notif_apps();
                        }
                        // the apps' Secret Service, once Android's storage (its password) is open
                        if self.bridge_connected && !self.hw.android_user_locked && !settings_app::settings_mode() {
                            keyring::ensure();
                        }
                        if windows_changed {
                            self.run_lifecycle();
                        }
                        self.observe_screen_time();
                        if (dark_changed || !self.android_mode_applied)
                            && theme::current_mode_pref() == enzui_core::theme_file::document::ModePreference::System
                        {
                            self.android_mode_applied = true;
                            let m = self.android_mode();
                            self.mtheme.set_mode_override(Some(m));
                        }
                        if let Some((ref id, _, t0)) = self.launch_splash {
                            // Wait for the first frame, not just the window: a slow app (System Monitor
                            // ~2.5 s) otherwise showed Home between the launch screen and its zoom-in
                            let up = self
                                .find_app(id)
                                .cloned()
                                .and_then(|a| self.find_window_for_app(&a))
                                .and_then(|wid| self.hw.windows.iter().find(|w| w.id == wid))
                                .map(|w| w.drawn)
                                .unwrap_or(false);
                            if t0.elapsed() > Duration::from_secs(10) {
                                self.launch_splash = None;
                            } else if up && self.splash_done.is_none() {
                                self.splash_done = Some(Instant::now());
                            }
                        }
                        // a new call ringing, or the call over: the call screen is in front again
                        if prev_call != self.hw.call_state && matches!(self.hw.call_state.as_str(), "ringing" | "idle") {
                            self.call_away = false;
                        }
                        // a call the app in the Android frame places itself (a WhatsApp call
                        // started there): the app's own calling screen stays in front
                        let app_in_frame = !self.hw.call_app_package.is_empty()
                            && self.builtin_view == BuiltinView::Android
                            && self.android_open.as_ref().is_some_and(|(c, _)| {
                                c.split('/').next() == Some(self.hw.call_app_package.as_str())
                            });
                        if prev_call == "idle" && matches!(self.hw.call_state.as_str(), "dialing" | "active") && app_in_frame {
                            self.call_away = true;
                        }
                        if prev_call != self.hw.call_state && !settings_app::settings_mode() {
                            // The call screen is the shell's (Home surface): bring it in front of
                            // whatever app is open (the Phone app placing the call, a game, …), and
                            // go back to that app when the call ends
                            if prev_call == "idle" {
                                self.abort_home_drag();
                                // a call right after another: the app from before the first one
                                let pending = self.call_ended.take().and_then(|e| e.3);
                                self.call_return_to = pending
                                    .or_else(|| self.hw.windows.iter().find(|w| w.active && !w.ghost).map(|w| w.id));
                                if self.call_return_to.is_some() && !self.call_away {
                                    bridge::send_command(&BridgeCommand::WmHome);
                                }
                            } else if self.hw.call_state == "idle" {
                                // "Call ended" for a moment (as on any phone), then back to the app
                                let dur = if prev_call == "active" || prev_secs > 0 {
                                    fmt_call_secs(prev_secs)
                                } else {
                                    String::new()
                                };
                                self.call_ended = Some((Instant::now(), prev_title, dur, self.call_return_to.take()));
                                ended_task = Some(Task::perform(
                                    async { tokio::time::sleep(CALL_ENDED_FOR).await },
                                    |_| Message::CallEndedDone,
                                ));
                            }
                        }
                        let screen_task = if prev_call != self.hw.call_state {
                            self.screening_call_changed(&prev_call)
                        } else {
                            Task::none()
                        };
                        if prev_call != self.hw.call_state {
                            self.call_note = None;
                            if self.hw.call_state == "active" && self.call_started_at.is_none() {
                                self.call_started_at = Some(Instant::now());
                            } else if self.hw.call_state == "idle" {
                                self.call_started_at = None;
                                self.call_keypad_open = false;
                                self.call_dtmf_log.clear();
                            }
                            self.sync_home_gestures();
                        }
                        let banner = self.sync_banner_window();
                        let mut ended = Task::batch([ended_task.unwrap_or_else(Task::none), screen_task, banner]);
                        // after a reboot: the lock screen stands in for Android's until its PIN
                        // unlocks the user (even with the lock screen off or no PIN of ours)
                        if self.hw.android_user_locked && !self.locked && self.bridge_connected
                            && !settings_app::settings_mode()
                        {
                            ended = Task::batch([ended, self.activate_lockscreen(false)]);
                        }
                        if foreign_open && (self.drawer_visible || self.shade_visible || self.osk_window.is_some()) {
                            let t1 = self.close_drawer();
                            let t2 = self.close_shade_window();
                            let t3 = self.close_osk_window();
                            return Task::batch([t1, t2, t3, ended]);
                        }
                        ended
                    }
                    BridgeEvent::TextContext(ctx) => self.osk_context_changed(ctx),
                    BridgeEvent::AndroidToast { id, text, long } => self.show_android_toast(id, text, long),
                    BridgeEvent::AndroidToastHide(id) => self.hide_android_toast(Some(id)),
                    BridgeEvent::AndroidPrompt(v) => self.android_prompt_event(v),
                    BridgeEvent::Clipboard(t) => {
                        self.osk_clip_history.retain(|c| *c != t);
                        self.osk_clip_history.insert(0, t.clone());
                        self.osk_clip_history.truncate(20);
                        self.osk_clip = Some((t, Instant::now()));
                        self.osk_clip_is_code = false;
                        Task::none()
                    }
                    BridgeEvent::Gesture(gesture) => match gesture.as_str() {
                        // The app processes (settings mode) have no keyboard, shade, App Library or
                        // Home: the gestures driving those are the main shell's alone
                        g if settings_app::settings_mode()
                            && (matches!(g, "osk_show" | "osk_hide" | "home_committed" | "swipe_up_home")
                                || g.starts_with("shade_")
                                || g.starts_with("drawer_")) =>
                        {
                            Task::none()
                        }
                        // Settings → Fingerprints: an enrollment step (fingerprint.rs in the compositor)
                        g if g.starts_with("fp_enroll:") => {
                            self.update(Message::Fp(fingerprints_view::FpMsg::EnrollEvent(g["fp_enroll:".len()..].to_owned())))
                        }
                        // the Android app was closed on the desktop (desktop mode): as the frame's Close
                        "android_closed" => {
                            self.android_open = None;
                            self.android_shown = None;
                            if self.builtin_view == BuiltinView::Android {
                                self.builtin_view = BuiltinView::None;
                                self.sync_home_gestures();
                            }
                            Task::none()
                        }
                        "touch_cancelled" => {
                            self.abort_home_drag();
                            if self.banner_drag.is_some() { return self.update(Message::BannerCancel); }
                            // The compositor took the touch (wl_touch.cancel, which iced doesn't
                            // report): a half-swiped notification slides back
                            if let Some((key, _, dx, Some(true))) = self.notif_swipe.take() {
                                self.notif_fling = Some((key, dx, 0.0, Instant::now()));
                            }
                            self.notif_swipe = None;
                            self.press_hold = None;
                            self.press_origin = None;
                            self.press_slop_exceeded = false;
                            self.long_press_fired = false;
                            // The compositor ends moved touches on Home with wl_touch.cancel (which iced
                            // doesn't surface): snap the pages scrollable here too.
                            self.update(Message::PageDragEnd)
                        }
                        "shade_tab_controls" => {
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.shade_tab = ShadeTab::Controls;
                            self.sync_shade_dismiss();
                            self.close_osk_window()
                        }
                        "shade_tab_notifs" => {
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.shade_tab = ShadeTab::Notifications;
                            self.sync_shade_dismiss();
                            self.close_osk_window()
                        }
                        "shade_tab_next" => {
                            self.shade_tab = ShadeTab::Notifications;
                            self.sync_shade_dismiss();
                            Task::none()
                        }
                        "shade_tab_prev" => {
                            self.shade_tab = ShadeTab::Controls;
                            self.sync_shade_dismiss();
                            Task::none()
                        }
                        "shade_hidden" => iced::widget::operation::snap_to(
                            iced::widget::Id::new("shade-list"),
                            iced::widget::operation::RelativeOffset::START,
                            iced::widget::operation::Animation::Instant,
                        ),
                        // out of sight: it opens at its top the next time
                        "drawer_hidden" => Task::batch([
                            iced::widget::operation::snap_to(
                                iced::widget::Id::new("drawer-list"),
                                iced::widget::operation::RelativeOffset::START,
                                iced::widget::operation::Animation::Instant,
                            ),
                            Task::done(Message::DrawerScrolled(true)),
                        ]),
                        "shade_opened" => {
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.shade_visible = true;
                            // Fresh Now Playing for the Control Center media module
                            Task::done(Message::MusicTick)
                        }
                        "shade_closed" => {
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.shade_visible = false;
                            self.notif_reply = None;
                            self.close_osk_window()
                        }
                        "drawer_opened" => {
                            self.launch_splash = None;
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.drawer_visible = true;
                            self.context_menu = None;
                            Task::none()
                        }
                        "drawer_closed" => {
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.drawer_visible = false;
                            self.drawer_search.clear();
                            self.close_osk_window()
                        }
                        "home_committed" => {
                            self.last_launched = None;
                            self.launch_splash = None;
                            // The keyboard belongs to the app that just left
                            self.close_osk_window()
                        }
                        "osk_focus" => {
                            self.reset_osk_press();
                            Task::none()
                        }
                        "osk_show" => self.open_osk_window(),
                        "osk_hide" => self.dismiss_osk_window(),
                        "screen_locked" => {
                            self.abort_home_drag();
                            self.screen_off = true;
                            music::set_screen_off(true);
                            self.observe_screen_time();
                            desktop_apps::freeze_linux_apps();
                            self.lock_frame_pending = Some(0);
                            crate::desktop_lock::lock_desktop();
                            Task::batch([
                                self.activate_lockscreen(false),
                                boot::trim_heap_after(Duration::from_secs(1)),
                            ])
                        }
                        "screen_woke" => {
                            self.screen_off = false;
                            music::set_screen_off(false);
                            // the lock screen's cards arrive as the screen comes on (not while it was dark)
                            self.lock_cards_seen.borrow_mut().clear();
                            self.lock_cards_drawn_for.set(usize::MAX);
                            let (t, d) = current_time_and_date(self.utc_offset_sec(), self.hw.time_24h);
                            self.time_str = t;
                            self.date_str = d;
                            desktop_apps::thaw_linux_apps();
                            self.lifecycle.forget_frozen();
                            if self.locked
                                && self.config.fingerprint_unlock
                                && self.hw.biometric_available
                            {
                                bridge::send_command(&BridgeCommand::RequestBiometricAuth);
                            }
                            Task::none()
                        }
                        "volume_hud" => self.show_volume_hud(),
                        "hud_outside" => self.close_volume_hud(),
                        g if g.starts_with("android_lock:") => {
                            self.update(Message::AndroidLock(android_lock_view::AlMsg::Answer(g["android_lock:".len()..].to_owned())))
                        }
                        g if g.starts_with("android_unlock:") => {
                            self.update(Message::AndroidUnlockAnswer(g["android_unlock:".len()..].to_owned()))
                        }
                        "biometric_ok" if self.hw.android_user_locked => Task::none(),
                        "biometric_ok" => {
                            if self.locked {
                                self.locked = false;
                                self.lock_pin_input.clear();
                                self.lock_error = None;
                                self.failed_pin_attempts = 0;
                                self.lockout_until = None;
                                self.sync_home_gestures();
                                bridge::send_command(&BridgeCommand::Haptic { ms: 18 });
                                return self.resume_after_unlock();
                            }
                            Task::none()
                        }
                        "biometric_fail" => {
                            if self.locked {
                                self.lock_error =
                                    Some("Touch fingerprint again or enter PIN".to_owned());
                            }
                            Task::none()
                        }
                        "swipe_up_home" => {
                            if self.locked {
                                return self.update(Message::ShowLockPad);
                            }
                            // One swipe goes all the way Home, keyboard included (iOS / Android): it
                            // used to only close the keyboard, leaving e.g. the search open underneath
                            let t_osk = self.close_osk_window();
                            if self.shade_visible {
                                return Task::batch([t_osk, self.close_shade_window()]);
                            }
                            if self.drawer_visible {
                                return Task::batch([t_osk, self.close_drawer()]);
                            }
                            if self.builtin_view != BuiltinView::None {
                                self.builtin_view = BuiltinView::None;
                                self.settings_query.clear();
                                self.sync_home_gestures();
                                return t_osk;
                            }
                            self.last_launched = None;
                            bridge::send_command(&BridgeCommand::WmHome);
                            t_osk
                        }
                        // Alarms (EnzAlarms): the shell shows the ringing screen; Clock refreshes its list
                        "alarms_changed" if !settings_app::settings_mode() => {
                            self.next_alarm_read = Some(Instant::now());
                            clock_app::next_alarm_task()
                        }
                        // the Clock app follows changes made elsewhere (the ringing screen's Snooze, …)
                        "alarms_changed" if settings_app::app_kind() == Some(settings_app::AppKind::Clock) => {
                            clock_app::load_task()
                        }
                        g if g.starts_with("alarm_ring:") || g.starts_with("alarm_stop:") => {
                            let ring = g.starts_with("alarm_ring:");
                            let Ok(id) = g[11..].parse::<i64>() else { return Task::none() };
                            if settings_app::settings_mode() {
                                if settings_app::app_kind() == Some(settings_app::AppKind::Clock) {
                                    return clock_app::load_task();
                                }
                                Task::none()
                            } else if ring {
                                self.update_clock(clock_app::ClockMsg::Ring(id))
                            } else {
                                self.update_clock(clock_app::ClockMsg::RingStopped(id))
                            }
                        }
                        // The apps ignore the shell's gestures
                        _ if settings_app::settings_mode() => Task::none(),
                        // An Android app shared something with enzUI (its share menu): the share sheet
                        g if g.starts_with("share_in:") => {
                            let manifest = std::path::PathBuf::from(&g["share_in:".len()..]);
                            if !manifest.starts_with("/androidcache/opened/") || g.contains("/../") {
                                return Task::none();
                            }
                            self.update(Message::Share(crate::share_sheet::ShareMsg::FromAndroid(manifest)))
                        }
                        // Another Android app asked to text someone
                        g if g.starts_with("open_messages:") => {
                            let num = g["open_messages:".len()..].to_owned();
                            self.open_texts(Some(&num))
                        }
                        // Another Android app asked to dial a number: the keypad with it filled in,
                        // never a call by itself
                        g if g.starts_with("open_phone:") => {
                            let num = g["open_phone:".len()..].to_owned();
                            let req = if num.is_empty() { "keypad".to_owned() } else { format!("dial:{num}") };
                            self.launch_builtin_app(settings_app::AppKind::Phone, Some(req))
                        }
                        // Another Android app opened a link or a file, or asked for an alarm or a
                        // timer (EnzOpen in the app)
                        g if g.starts_with("open_uri:") || g.starts_with("open_file:") => {
                            let is_file = g.starts_with("open_file:");
                            let target = g.split_once(':').map(|(_, t)| t.to_owned()).unwrap_or_default();
                            if !crate::web_downloads::android_target_allowed(&target, is_file) {
                                eprintln!("[open] refused what Android asked to open: {target:?}");
                                return Task::none();
                            }
                            Task::perform(
                                async move {
                                    let t = target.clone();
                                    let app = tokio::task::spawn_blocking(move || {
                                        crate::web_downloads::android_target_app(&t, is_file)
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    (target, app)
                                },
                                |(target, app)| Message::OpenFromAndroid(target, app),
                            )
                        }
                        // A Linux app opened a link an Android app takes (phone service
                        // AndroidApps.Open): that app's frame, the link handed to it on its display
                        g if g.starts_with("open_android_link:") => {
                            let rest = &g["open_android_link:".len()..];
                            let Some((component, uri)) = rest.split_once(' ') else { return Task::none() };
                            let package = component.split('/').next().unwrap_or_default().to_owned();
                            let open = self.open_android_app(component);
                            bridge::send_command(&BridgeCommand::AndroidOpenUri { package, uri: uri.to_owned() });
                            open
                        }
                        // An app's call answered here (EnzAppCalls): its own call screen in the frame.
                        // On the lock screen the call screen stays (it has mute and speaker), unless
                        // the call is answered only in the app's screen: then unlocking first
                        g if g.starts_with("open_app_call:") => {
                            let parts: Vec<&str> = g["open_app_call:".len()..].split(' ').collect();
                            let [component, key, why] = parts[..] else { return Task::none() };
                            if self.locked && why != "answer" {
                                return Task::none();
                            }
                            let (component, key) = (component.to_owned(), key.to_owned());
                            self.open_call_app(&component, Some(key))
                        }
                        g if g.starts_with("open_clock:") => {
                            let tab = g["open_clock:".len()..].to_owned();
                            self.launch_builtin_app(settings_app::AppKind::Clock, Some(tab))
                        }
                        g if g.starts_with("shell_action:") => {
                            let a = g["shell_action:".len()..].to_owned();
                            self.handle_shell_action(&a)
                        }
                        "swipe_back" => self.update(Message::WmBack),
                        "shell_back" => self.back_in_shell().unwrap_or_else(Task::none),
                        "screenshot_ready" => {
                            let offset = self.utc_offset_sec();
                            Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || screenshot::save(offset))
                                        .await
                                        .unwrap_or_else(|e| Err(e.to_string()))
                                },
                                Message::ScreenshotSaved,
                            )
                        }
                        g if g.starts_with("app_bars:") => {
                            let v = &g["app_bars:".len()..];
                            let mut c = v.chars();
                            self.app_bars = match (c.next(), c.next()) {
                                (Some(t), Some(b)) if v != "none" => Some((t == 'l', b == 'l')),
                                _ => None,
                            };
                            Task::none()
                        }
                        "switcher_opened" => {
                            self.switcher_visible = true;
                            self.press_hold = None;
                            self.press_origin = None;
                            self.long_press_fired = false;
                            self.context_menu = None;
                            let t1 = self.close_shade_window();
                            let t2 = self.close_drawer();
                            let t3 = self.close_osk_window();
                            Task::batch([t1, t2, t3])
                        }
                        "switcher_closed" => {
                            self.switcher_visible = false;
                            Task::none()
                        }
                        g if g.starts_with("app_will_focus:") => {
                            if let Ok(id) = g["app_will_focus:".len()..].parse::<u32>() {
                                self.lifecycle.thaw_window(id, &self.hw.windows);
                            }
                            Task::none()
                        }
                        g if g.starts_with("snapshot_ready:") => {
                            if let Ok(id) = g["snapshot_ready:".len()..].parse::<u32>() {
                                self.lifecycle.snapshot_ready(id);
                            }
                            Task::none()
                        }
                        g if g.starts_with("relaunch:") => {
                            let key = g["relaunch:".len()..].to_owned();
                            // an Android app's card: it still runs, only its frame comes back
                            if let Some(component) = key.strip_prefix(desktop_apps::ANDROID_PREFIX) {
                                return self.open_android_app(component);
                            }
                            if let Some(app) = self.find_app(&key).cloned() {
                                desktop_apps::launch_desktop_app(&app);
                            }
                            Task::none()
                        }
                        g if g.starts_with("switcher_card_info:") => {
                            let id = g["switcher_card_info:".len()..].parse::<u32>().unwrap_or(0);
                            let app = self
                                .hw
                                .windows
                                .iter()
                                .find(|w| w.id == id)
                                .and_then(|w| self.find_app_for_window(&w.app_id, &w.title))
                                .map(|a| a.id.clone());
                            bridge::send_command(&BridgeCommand::Haptic { ms: 18 });
                            match app {
                                Some(app_id) => self.update(Message::OpenAppSettings(app_id)),
                                None => Task::none(),
                            }
                        }
                        g if g.starts_with("switcher_card_closed:") => {
                            if let Ok(id) = g["switcher_card_closed:".len()..].parse::<u32>() {
                                self.lifecycle.card_closed(id, &self.hw.windows);
                            }
                            Task::none()
                        }
                        _ => Task::none(),
                    },
                },
            _ => Task::none(),
        }
    }
}
