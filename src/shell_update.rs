//! The shell's update loop: per-message dispatch to the feature modules, and the redraw hints

use super::*;

impl PhoneShell {
    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        self.reload_config_if_changed();
        let was_locked = self.locked;
        let task = self.update_inner(message);
        if !settings_app::settings_mode() {
            if was_locked != self.locked {
                bridge::send_command(&BridgeCommand::Keyguard { locked: self.locked });
            }
            self.sync_app_color_scheme();
            self.sync_android();
            self.linux_notifications.sync(&self.update_announced, self.web_download_count);
            self.sync_badges();
            // the launch screen went before the compositor's card was handed over (any reason)
            if self.splash_card && !self.splash_card_shown && self.launch_splash.is_none() {
                self.splash_card_shown = true;
                bridge::send_command(&BridgeCommand::LaunchCardShown);
            }
        }
        task
    }

    /// Third-party apps follow the shell's light/dark mode (desktop parity: enzimOS publishes
    /// `color-scheme` through its Settings portal; here xdg-desktop-portal-gtk serves it from
    /// gsettings). libadwaita apps switch live; GTK3 / plain GTK4 apps use `gtk-theme`; Qt apps
    /// read the portal at launch (`QT_QPA_PLATFORMTHEME=xdgdesktopportal`, see desktop_apps).
    pub(crate) fn sync_app_color_scheme(&mut self) {
        let dark = self.is_dark();
        if self.apps_dark == Some(dark) {
            return;
        }
        self.apps_dark = Some(dark);
        std::thread::Builder::new()
            .name("app-color-scheme".into())
            .spawn(move || {
                let set = |key: &str, val: &str| {
                    let _ = std::process::Command::new("gsettings")
                        .args(["set", "org.gnome.desktop.interface", key, val])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                };
                // prefer-light (not "default"): Qt treats "default" as "no preference"
                set("color-scheme", if dark { "prefer-dark" } else { "prefer-light" });
                set("gtk-theme", if dark { "Adwaita-dark" } else { "Adwaita" });
                log::info!("apps follow {} mode", if dark { "dark" } else { "light" });
            })
            .ok();
    }

    pub(crate) fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            // the Settings app (its own process) hands these to the shell: before the shell's
            // own arms for them, which made these unreachable
            Message::LockScreenNow if settings_app::settings_mode() => self.shell_action("lock"),
            Message::OpenWidgetGallery if settings_app::settings_mode() => self.shell_action("widget_gallery"),
            Message::WindowOpened(id, kind) => {
                if matches!(kind, ShellWindowKind::Hud | ShellWindowKind::HudWide | ShellWindowKind::Preview | ShellWindowKind::Banner | ShellWindowKind::Toast | ShellWindowKind::Prompt)
                    && !self.windows.contains_key(&id)
                {
                    return Task::none();
                }
                if kind == ShellWindowKind::Osk {
                    // The keyboard can be closed before its (async) "opened" message arrives;
                    // re-adopting it then left a stale `osk_window` and every later osk_show was
                    // ignored (no keyboard until a restart)
                    if !self.windows.contains_key(&id) {
                        return Task::none();
                    }
                    self.osk_window = Some(id);
                }
                self.windows.insert(id, kind);
                // its first configure may have come before this: ask for the size it has
                if kind == ShellWindowKind::Home {
                    return Task::batch([
                        iced::window::size(id).map(move |size| Message::WindowResized(id, size)),
                        iced::system::graphics().map(Message::GraphicsInfo),
                    ]);
                }
                Task::none()
            }
            Message::GraphicsInfo(g) => {
                crate::screen::set_running_gpu(&g);
                Task::none()
            }
            Message::Sys(m) => self.update_sys(m),
            Message::WindowResized(id, size) => {
                if self.windows.get(&id) == Some(&ShellWindowKind::Home) && screen::set(size) {
                    log::info!("screen: {} x {} dp", size.width, size.height);
                    self.sync_shade_dismiss();
                    self.sync_home_gestures();
                }
                Task::none()
            }
            m @ (Message::LinuxNotif(..) | Message::HeadsUpTick | Message::BannerDown(..) | Message::BannerDrag(..) | Message::BannerCancel | Message::BannerFrame | Message::BannerHeight(..) | Message::ToggleCard(..) | Message::ToggleBanner | Message::BannerUp | Message::DeleteWebShortcut(..) | Message::HeadsUpAction(..) | Message::DismissHeadsUp | Message::ToggleNotifGroup(..)) => self.update_heads_up(m),
            Message::Noop => Task::none(),
            m @ (Message::ConsentAsk(..) | Message::ConsentAnswer(..) | Message::PermsLoaded(..) | Message::PermSet(..) | Message::PermForget(..)) => self.update_permissions(m),
            Message::DefaultApps(m) => self.update_default_apps(m),
            Message::Medical(m) => self.update_medical(m),
            Message::OskLeft(id) => {
                if self.osk_leaving == Some(id) {
                    self.osk_leaving = None;
                    self.windows.remove(&id);
                    return window::close(id);
                }
                Task::none()
            }
            Message::DrawerKbTick(now) => {
                self.drawer_kb.step(now);
                self.window_only(ShellWindowKind::Drawer)
            }
            Message::LockFrameTick => {
                if let Some(n) = self.lock_frame_pending.as_mut() {
                    *n += 1;
                    // Tick 1 is the redraw that draws the lock screen; by tick 3 it's presented
                    if *n >= 3 {
                        self.lock_frame_pending = None;
                        bridge::send_command(&BridgeCommand::LockFrameReady);
                    }
                }
                Task::none()
            }
            Message::NotifExpandTick => {
                if let Some((app, opening, t0)) = &self.notif_expand_anim
                    && t0.elapsed() >= NOTIF_EXPAND
                {
                    if !*opening {
                        self.expanded_notif_groups.remove(app);
                    }
                    self.notif_expand_anim = None;
                }
                Task::none()
            }
            Message::NotifSetting(m) => self.update_notif_setting(m),
            Message::NotifMenu(m) => self.update_notif_menu(m),
            Message::NotifHoldTick => {
                // held still on a notification (not swiping, not scrolling): its options
                let delay = Duration::from_millis(480);
                if let Some((_, Some(start))) = self.banner_drag
                    && start.elapsed() >= delay
                {
                    self.banner_drag = None;
                    if let Some(key) = self.banner_key() {
                        let close = self.update(Message::DismissHeadsUp);
                        // Over an app the Home window is hidden. Host the sheet in the shade.
                        let shade = if self.drawer_visible || self.builtin_view != BuiltinView::None
                            || self.hw.windows.iter().any(|w| w.active && !w.ghost)
                        {
                            self.open_or_switch_shade(ShadeTab::Notifications)
                        } else {
                            Task::none()
                        };
                        return Task::batch([close, shade, self.open_notif_menu(&key)]);
                    }
                }
                let held = match (&self.notif_swipe, self.notif_press_at) {
                    (Some((key, _, _, None)), Some(t)) if t.elapsed() >= delay => Some(key.clone()),
                    _ => None,
                };
                match held {
                    Some(key) => self.open_notif_menu(&key),
                    None => Task::none(),
                }
            }
            m @ (Message::SetGlassTuning(..) | Message::SetPanelFx(..) | Message::SetGlassOption(..) | Message::SetGlassClockOpacity(..) | Message::ResetPanelFx | Message::ResetGlassTuning) => self.update_glass(m),
            m @ (Message::ClearNotifGroup(..) | Message::NotifAction(..) | Message::AndroidNotifAction(..) | Message::NotifReplyText(..) | Message::NotifReplySend | Message::NotifReplyCancel | Message::BannerReply(..) | Message::CopyCode(..) | Message::DismissNotification(..) | Message::ClearAllNotifications | Message::NotifSwipeStart(..) | Message::NotifSwipeMove(..) | Message::NotifSwipeEnd | Message::NotifFlingTick | Message::RecentSwipeStart(..) | Message::RecentSwipeMove(..) | Message::RecentSwipeEnd) => self.update_notifications(m),
            Message::LockScreenNow => {
                crate::desktop_lock::lock_desktop();
                self.activate_lockscreen(true)
            }
            m @ (Message::LockPadTick | Message::LockTap | Message::LockHint | Message::LockNotifTap(..) | Message::ShowLockPad | Message::HideLockPad | Message::UnlockScreen | Message::LockPinDigit(..) | Message::LockPinBackspace | Message::LockEmergency(..) | Message::LockEmergencyDigit(..) | Message::LockEmergencyDelete | Message::LockEmergencyChecked(..) | Message::LockEmergencyCall | Message::LockPinEnter | Message::AndroidUnlockAnswer(..) | Message::TriggerBiometricAuth | Message::OpenBiometricEnroll | Message::ToggleLockscreenEnabled | Message::ToggleFingerprintUnlock | Message::SetLockClockStyle(..) | Message::SetLockClockFont(..) | Message::SetLockClockColor(..) | Message::SetUiFont(..) | Message::SetMessagesApp(..) | Message::ToggleLockGlance | Message::ToggleHideLockscreenNotifs) => self.update_lock(m),
            Message::OpenNotificationApp(raw_app) => {
                self.heads_up = None;
                // (keep in step with `notif_app_openable`)
                let needle = raw_app.trim().to_lowercase();
                // Android's own call / SMS notifications open our Phone (Recents) / Messages,
                // like tapping "Missed call" on any phone
                if needle == "phone" || needle == "phone calls" || needle.contains("dialer") {
                    let t = self.close_shade_window();
                    return Task::batch([t, self.open_builtin_view(BuiltinView::Phone(PhoneTab::Recents))]);
                }
                if needle.contains("messag") || needle.contains("mms") || needle == "sms" {
                    // in Chats: the sender's conversation when the card names a contact or a number
                    let number = self.texter_of(&needle);
                    let t = self.close_shade_window();
                    return Task::batch([t, self.open_texts(number.as_deref())]);
                }
                // (a hibernated app's card can't take focus: it is launched again, below)
                if let Some(win) = self.hw.windows.iter().find(|w| {
                    !w.ghost
                        && (w.app_id.to_lowercase().contains(&needle) || w.title.to_lowercase().contains(&needle))
                }) {
                    let wid = win.id;
                    bridge::send_command(&BridgeCommand::WmFocus { id: wid });
                    return self.close_shade_window();
                }
                if let Some(app_id) = self.find_app_for_window(&raw_app, &raw_app).map(|a| a.id.clone()) {
                    return self.launch_by_id(&app_id);
                }
                Task::none()
            }
            Message::DismissVolumeHud => self.close_volume_hud(),
            Message::ExpandVolumeHud => self.expand_volume_hud(),
            Message::ToggleMuteMedia => {
                let cur = self.effective_volume("media");
                let target = if cur > 0 { 0.0 } else { 60.0 };
                self.update(Message::VolumeChanged("media", target))
            }
            m @ (Message::BeginPinSetup | Message::CancelPinSetup | Message::PinSetupDigit(..) | Message::PinSetupBackspace | Message::SavePinSetup | Message::RemovePin) => self.update_pin_setup(m),
            m @ (Message::CallAnswer | Message::CallOpenApp | Message::CallShow | Message::CallHangup | Message::CallToggleMute | Message::CallToggleSpeaker | Message::CallOp(..) | Message::CallEndedDone | Message::CallOpDone(..) | Message::CallToggleKeypad | Message::CallDtmf(..) | Message::SimulateIncomingCall) => self.update_call(m),
            m @ Message::Bridge(..) => self.update_bridge(m),
            Message::Theme(ev) => {
                let t = self.mtheme.update(ev).map(Message::Theme);
                self.tell_portal_appearance();
                t
            }
            Message::Portal(note) => self.update_portal(note),
            m @ (Message::PageTick
            | Message::PageDragEnd
            | Message::HomeScrolled(_)
            | Message::OpenWidgetGallery
            | Message::GallerySize(_)
            | Message::AddWidget(_)
            | Message::CloseHomeSheet
            | Message::EditWidget(_)
            | Message::RemoveWidget(_)
            | Message::ResizeWidget(..)
            | Message::WidgetResizeStart(..)
            | Message::WidgetOpt(..)
            | Message::WeatherLoaded(..)
            | Message::PlaceQuery(..)
            | Message::PlaceSearchOpen(..)
            | Message::PlaceResults(..)
            | Message::SysTick
            | Message::EditHomeScreen
            | Message::OpenCustomize
            | Message::EnterHomeEdit
            | Message::ExitHomeEdit
            | Message::ToggleEditMenu
            | Message::UndoRemoval(_)
            | Message::ExpireRemoval(_)
            | Message::RemoveHomeItem(_)
            | Message::SetIconSize(_)
            | Message::SetIconShape(_)
            | Message::SetHomeColumns(_)
            | Message::ToggleHomeLabels
            | Message::SetPanelGlass(_)
            | Message::SetAccent(_)
            | Message::SetCorners(_)
            | Message::SetTextScale(_)
            | Message::SetControlSize(_)
            | Message::SetFloatingNav(_)
            | Message::SetThemeMode(_)
            | Message::SetAppScale(..)) => self.handle_home(m),
            Message::Folder(m) => self.update_folder(m),
            Message::MusicTick => self.query_media(),
            Message::MusicLoaded(np) => {
                // media playing keeps its app running in the background
                if let Some(pid) = np.as_ref().filter(|n| n.playing).and_then(|n| n.pid) {
                    self.lifecycle.note_media(pid);
                }
                if self.now_playing != np {
                    self.now_playing = np;
                }
                Task::none()
            }
            Message::MediaControl(cmd) => {
                let Some(np) = self.now_playing.clone() else { return Task::none() };
                // a suspended player can't answer: resume its app first
                if let Some(pid) = np.pid {
                    self.lifecycle.wake_media(pid, &self.hw.windows);
                }
                // optimistic play/pause
                if matches!(cmd, music::MediaCmd::PlayPause)
                    && let Some(n) = self.now_playing.as_mut()
                {
                    n.playing = !n.playing;
                }
                Task::perform(music::command(np.bus_name, np.bus_address, cmd), |_| Message::MusicTick)
            }
            Message::SetSchemeStyle(style) => {
                let mut sc = self.current_scheme();
                sc.style = style;
                self.apply_scheme(sc)
            }
            Message::SetSchemeSeed(seed) => {
                let mut sc = self.current_scheme();
                sc.seed = seed;
                self.apply_scheme(sc)
            }
            Message::ToggleNavButtons => {
                self.config.nav_buttons = !self.config.nav_buttons;
                desktop_apps::save_config(&self.config);
                bridge::send_command(&BridgeCommand::SetNavReserved { reserved: self.config.nav_buttons });
                Task::none()
            }
            Message::SettingsSearch(q) => {
                self.settings_query = q;
                Task::none()
            }
            m @ (Message::SetSuspendAfter(_)
            | Message::SetHibernateAfter(_)
            | Message::OpenAppSettings(_)
            | Message::ToggleBackgroundAllowed(_)
            | Message::ToggleAppNotifications(_)
            | Message::ForceStopApp(_)) => self.handle_settings_apps(m),
            Message::LifecycleTick => {
                self.run_lifecycle();
                // a background app about to be suspended: is its media playing? (nothing else
                // asks while an app is in front)
                if self.lifecycle.has_pending() { self.query_media() } else { Task::none() }
            }
            m @ (Message::ToggleSwitcher | Message::CloseSwitcher | Message::SwitcherClearAll) => self.update_switcher(m),
            Message::Tick => {
                if !settings_app::settings_mode() {
                    self.observe_screen_time();
                    crate::link::ensure();
                    crate::dav_view::ensure();
                    crate::activity::start();
                    self.activity = crate::activity::jobs();
                }
                let alarm_check = if !settings_app::settings_mode()
                    && self.next_alarm_read.is_none_or(|t| t.elapsed() > Duration::from_secs(600))
                {
                    self.next_alarm_read = Some(Instant::now());
                    clock_app::next_alarm_task()
                } else {
                    Task::none()
                };
                self.rescan_apps_if_changed();
                if self.launch_splash.as_ref().map(|s| s.2.elapsed() > Duration::from_secs(10)).unwrap_or(false) {
                    self.launch_splash = None;
                }
                let (t, d) = current_time_and_date(self.utc_offset_sec(), self.hw.time_24h);
                let changed = t != self.time_str;
                self.time_str = t;
                self.date_str = d;
                let _ = changed;
                let schedules = if settings_app::settings_mode() {
                    Task::none()
                } else {
                    self.apply_schedules()
                };
                // a nearby device offering files (Phone Link's service: link.rs)
                let nearby = if settings_app::settings_mode() { Task::none() } else { crate::link::nearby_task() };
                // Quick Share with Android phones (quickshare.rs)
                let quick = if settings_app::settings_mode() { Task::none() } else { self.quickshare_tick() };
                let today = if settings_app::settings_mode() { Task::none() } else { self.calendar_today_task() };
                Task::batch([self.refresh_weather(false), alarm_check, schedules, self.auto_backup(), self.auto_update_check(), nearby, quick, today])
            }
            m @ (Message::SliderSettleTick | Message::HoldCheck | Message::PressStart(..) | Message::PointerDown(..) | Message::PointerMotion(..) | Message::PointerCancelled | Message::PressRelease(..) | Message::JiggleTick | Message::HomeDragMove(..) | Message::HomeDragEnd | Message::HomeSlideTick) => self.update_pointer(m),
            Message::ToggleShade(tab) => {
                if self.shade_visible {
                    if self.shade_tab == tab {
                        return self.close_shade_window();
                    }
                    self.shade_tab = tab;
                    self.sync_shade_dismiss();
                    return Task::none();
                }
                let osk_task = self.close_osk_window();
                let shade_task = self.open_or_switch_shade(tab);
                Task::batch([osk_task, shade_task])
            }
            Message::CloseShade => self.close_shade_window(),
            Message::TakeScreenshot => {
                let close = self.close_shade_window();
                Task::batch([
                    close,
                    Task::perform(
                        async { tokio::time::sleep(Duration::from_millis(550)).await },
                        |()| Message::ScreenshotNow,
                    ),
                ])
            }
            Message::LockTimerTick => Task::none(),
            Message::Screen(m) => self.update_screen(m),
            Message::Link(m) => self.update_link(m),
            Message::QuickShare(m) => self.update_quickshare(m),
            Message::Dav(m) => self.update_dav(m),
            Message::CalendarToday(list) => {
                self.calendar_today = list;
                Task::none()
            }
            Message::Ai(m) => self.update_ai(m),
            Message::Focus(m) => self.update_focus(m),
            Message::Welcome(m) => self.update_welcome(m),
            Message::Recorder(m) => self.update_recorder(m),
            Message::ContactTone(m) => self.update_contact_tone(m),
            Message::Hotspot(m) => self.update_hotspot(m),
            Message::Passwords(m) => self.update_passwords(m),
            Message::LockApp(id, on) => {
                self.config.locked_apps.retain(|a| *a != id);
                if on {
                    self.config.locked_apps.push(id);
                }
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            Message::AppUnlocked(id) => {
                self.apps_unlocked.insert(id.clone());
                self.launch_by_id(&id)
            }
            Message::Reminders(m) => self.update_reminders(m),
            Message::ActivityRequest(id, retry) => {
                crate::activity::request(&id, retry);
                self.activity = crate::activity::jobs();
                Task::none()
            }
            Message::ActivityTick => {
                let now = crate::activity::jobs();
                if now != self.activity {
                    self.activity = now;
                }
                Task::none()
            }
            Message::BlockSender(number) => Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || bridge::service(serde_json::json!({ "op": "calls.screen_block", "number": number }), Duration::from_secs(6)))
                        .await
                        .ok()
                        .flatten()
                        .is_some_and(|v| v["ok"] == true)
                },
                |ok| Message::Toast(if ok { "Blocked: no more calls or texts from them".into() } else { "Couldn't block them".into() }),
            ),
            Message::BatteryCare(v) => {
                self.battery_care = v.filter(|v| v["ok"] == true);
                Task::none()
            }
            Message::BatteryCareSet(enabled, mode, limit) => {
                // shown at once; the phone's answer replaces it
                if let Some(c) = self.battery_care.as_mut() {
                    c["enabled"] = serde_json::json!(enabled);
                    c["mode"] = serde_json::json!(mode);
                    c["limit"] = serde_json::json!(limit);
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            bridge::service(serde_json::json!({ "op": "battery.care_set", "enabled": enabled, "mode": mode, "limit": limit }), Duration::from_secs(12))
                        })
                        .await
                        .ok()
                        .flatten()
                    },
                    Message::BatteryCare,
                )
            }
            Message::CollectLogs => {
                if self.logs_busy {
                    return Task::none();
                }
                self.logs_busy = true;
                self.logs_result = None;
                let offset = self.utc_offset_sec();
                Task::perform(
                    async move { tokio::task::spawn_blocking(move || crate::bug_report::collect(offset)).await.unwrap_or_else(|e| Err(e.to_string())) },
                    Message::LogsCollected,
                )
            }
            Message::LogsCollected(r) => {
                self.logs_busy = false;
                self.logs_result = Some(r);
                Task::none()
            }
            Message::SearchIndex(ix) => {
                self.search_index = Some(ix);
                Task::none()
            }
            m @ (Message::DictateToggle | Message::DictateCancel | Message::DictateTick | Message::DictateDone(..) | Message::DictateType(..)) => self.update_dictation(m),
            Message::Share(m) => self.update_share(m),
            Message::ShareFiles(files) => self.update_share(crate::share_sheet::ShareMsg::Open(crate::share_sheet::Shared::files(files))),
            m @ (Message::ScreenRecordTile | Message::ScreenRecordSound(..) | Message::ScreenRecordStart | Message::ScreenRecordCancel | Message::ScreenRecordTick | Message::ScreenRecordStarted(..) | Message::ScreenRecordStop | Message::ScreenRecordStopped(..)) => self.update_screen_record(m),
            m @ (Message::ScreenshotNow | Message::ScreenshotPreviewTap | Message::ScreenshotPreviewShare | Message::ScreenshotPreviewDelete | Message::ScreenshotSaved(..) | Message::WebDownloaded(..)) => self.update_captures(m),
            m @ (Message::OpenDrawer | Message::OpenSearch | Message::CloseDrawer | Message::SettingsSearchSubmit | Message::DrawerSearchClear | Message::DrawerSearchChanged(..)) => self.update_drawer(m),
            m @ (Message::ToggleOsk | Message::CloseOsk | Message::OskKey(..) | Message::OskText(..) | Message::OskKeyDown(..) | Message::OskKeyHold(..) | Message::OskKeyTap(..) | Message::OskKeyUp | Message::OskAltChosen(..) | Message::OskTextTap(..) | Message::OskNextLanguage | Message::OskKeyDownAt(..) | Message::OskGlide(..) | Message::OskSuggestions(..) | Message::OskPick(..) | Message::OskToggleTools | Message::OskRefresh | Message::OskSpaceDown(..) | Message::OskSpaceDrag(..) | Message::OskSpaceUp | Message::OskDeleteDown | Message::OskDeleteRepeat(..) | Message::OskDeleteUp | Message::OskExtra(..) | Message::OskToggleShift | Message::OskToggleSymbols | Message::OskEmojiTab(..) | Message::OskToggleSymbols2 | Message::OskEmoji(..) | Message::OskEmojiTone(..) | Message::OskEmojiSearch(..) | Message::OskEmojiSearchKey(..) | Message::OskPasteClip | Message::OskClipPaste(..) | Message::OskClipClear | Message::OskStripDown(..) | Message::OskStripUp(..)) => self.update_osk(m),
            m @ (Message::ToggleWifi | Message::ToggleBluetooth | Message::ToggleFlashlight | Message::ToggleAutoRotate | Message::ToggleAirplane | Message::ToggleMobileData | Message::SetCcNotificationsBelow(..) | Message::ToggleCcTile(..) | Message::SetDrawerIconSize(..) | Message::SetDrawerColumns(..)) => self.update_quick_settings(m),
            Message::SplashTick => {
                // our launch screen has been on screen a moment: the compositor's card can go
                if self.splash_card
                    && !self.splash_card_shown
                    && self
                        .launch_splash
                        .as_ref()
                        .is_some_and(|s| s.2.elapsed() >= Duration::from_millis(SPLASH_CARD_MS + 100))
                {
                    self.splash_card_shown = true;
                    bridge::send_command(&BridgeCommand::LaunchCardShown);
                }
                if self.splash_done.map(|t| t.elapsed() > Duration::from_millis(700)).unwrap_or(false) {
                    self.launch_splash = None;
                    self.splash_done = None;
                }
                if self.splash_done.is_none() && self.splash_failed.is_none() {
                    if let Some((ref id, _, _)) = self.launch_splash {
                        if desktop_apps::take_launch_failure(id) {
                            self.splash_failed = Some(Instant::now());
                            bridge::send_command(&BridgeCommand::Haptic { ms: 30 });
                        }
                    }
                }
                if self.splash_failed.map(|t| t.elapsed() >= Duration::from_millis(SPLASH_FAIL_MS)).unwrap_or(false) {
                    self.launch_splash = None;
                    self.splash_failed = None;
                }
                Task::none()
            }
            Message::StackAnimTick => {
                if let Some((_, _, _, t0)) = self.stack_anim {
                    if t0.elapsed() >= Duration::from_millis(STACK_FLIP_MS) {
                        self.stack_anim = None;
                    }
                }
                // a Smart Stack lives on Home (and the widget gallery, a Home sheet)
                self.home_only()
            }
            m @ (Message::ToggleKeyboardHaptics | Message::ToggleScreenOffAnim | Message::ToggleScreenOnAnim | Message::SettingsScrolled(..) | Message::SetShellStyle(..) | Message::SetFrameColor(..) | Message::SetFrameSide(..) | Message::SetFrameRadius(..) | Message::ToggleReduceMotion | Message::ToggleBatterySaver | Message::ToggleBatteryPercent | Message::ResetCcTiles | Message::MoveCcTile(..) | Message::SetSchedule(..) | Message::SetScheduleTime(..) | Message::ToggleNightLight | Message::NightLightWarmth(..) | Message::NightLightFlush | Message::ToggleDnd | Message::ToggleAutoBrightness | Message::BrightnessChanged(..) | Message::VolumeChanged(..) | Message::SetRingerMode(..) | Message::SetScreenTimeout(..) | Message::ToggleTime24h | Message::TestHaptic | Message::ToggleTheme | Message::SelectWallpaper(..)) => self.update_settings(m),
            Message::DesktopNotifClick(open) => match open {
                crate::desktop_notify::Open::Android { key, app } => {
                    self.update(Message::Android(android_view::AndroidMsg::NotifTap(key, app)))
                }
                crate::desktop_notify::Open::Linux { app } => self.update(Message::OpenNotificationApp(app)),
            },
            // only apps the phone knows (never a built-in view or a command)
            // a desktop session came (it asks for the app list) / went: the GTK / Qt apps' window
            // buttons with it
            Message::DesktopLaunch(id) if id.is_empty() => {
                self.desktop_session = true;
                crate::desktop_launch::write_app_list(&self.all_apps);
                desktop_apps::set_app_window_buttons(desktop_apps::BUTTONS_DESKTOP);
                Task::none()
            }
            Message::DesktopLaunch(id) if id == crate::desktop_launch::SESSION_GONE => {
                self.desktop_session = false;
                desktop_apps::set_app_window_buttons(desktop_apps::BUTTONS_PHONE);
                Task::none()
            }
            Message::DesktopLaunch(id) => {
                // an Android app's desktop entry (the desktop shell's Search / Apps)
                let id = crate::desktop_launch::phone_app_of(&id).unwrap_or(id);
                if self.find_app(&id).is_some() {
                    log::info!("desktop asks for {id}");
                    desktop_apps::FOR_DESKTOP.store(true, std::sync::atomic::Ordering::Relaxed);
                    let task = self.launch_by_id(&id);
                    desktop_apps::FOR_DESKTOP.store(false, std::sync::atomic::Ordering::Relaxed);
                    task
                } else {
                    log::warn!("desktop asked for an unknown app");
                    Task::none()
                }
            }
            m @ (Message::LaunchAppById(..) | Message::TouchLifted | Message::DrawerSubmit | Message::PlaceGrabbedAt(..) | Message::PlaceGrabbedEnd | Message::CancelGrab | Message::ShowAppInfo(..) | Message::LaunchAppAction(..) | Message::OpenFromAndroid(..)) => self.update_launch(m),
            m @ (Message::PhoneExpand(..) | Message::ContactQuery(..) | Message::RecentsMissedOnly(..) | Message::CopyNumber(..) | Message::CallBackInApp(..) | Message::Toast(..)) => self.update_phone_view(m),
            m @ (Message::CloseDrawerMenu | Message::AddAppToHome(..) | Message::CloseContextMenu) => self.update_menus(m),
            Message::OpenBuiltin(view) => self.open_builtin_view(view),
            Message::CloseBuiltin if settings_app::settings_mode() => iced::exit(),
            Message::AppRequest(req) => self.handle_app_request(&req),
            Message::SettingsKeyBack => self.app_key_back(),
            Message::CloseBuiltin => {
                self.settings_query.clear();
                self.builtin_view = BuiltinView::None;
                self.status_toast = None;
                self.sync_home_gestures();
                Task::none()
            }
            m @ (Message::DialDigit(..) | Message::DialBackspace | Message::PeopleLoaded(..)) => self.update_dialer(m),
            Message::ToggleWifiDetails => {
                if self.wifi_details.take().is_some() {
                    return Task::none();
                }
                self.wifi_details = Some(Vec::new());
                fetch_items(BridgeCommand::GetWifiDetails, Message::WifiDetailsLoaded)
            }
            Message::WifiDetailsLoaded(list) => {
                if self.wifi_details.is_some() {
                    self.wifi_details = Some(list);
                }
                Task::none()
            }
            Message::ToggleWifiMacRandom => {
                let Some(ssid) = self.hw.wifi_ssid.clone().filter(|s| !s.is_empty()) else { return Task::none() };
                let Some(entry) = self.wifi_details.as_mut().and_then(|d| d.iter_mut().find(|e| e.label == "Privacy"))
                else {
                    return Task::none();
                };
                let random = entry.value == "Device MAC";
                // shown at once; Android reconnects (a new MAC needs a new connection), then the
                // details are read again
                entry.value = if random { "Randomized MAC" } else { "Device MAC" }.to_owned();
                bridge::send_command(&BridgeCommand::SetWifiMacRandom { ssid, random });
                Task::perform(
                    async {
                        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                    },
                    |_| Message::Noop,
                )
                .chain(fetch_items(BridgeCommand::GetWifiDetails, Message::WifiDetailsLoaded))
            }
            Message::Android(m) => self.update_android(m),
            Message::Sound(m) => self.update_sound(m),
            Message::ToggleAppLink => {
                self.config.app_link = !self.config.app_link;
                desktop_apps::save_config(&self.config);
                bridge::send_command(&BridgeCommand::SetAppLink { enabled: self.config.app_link, reset: false });
                Task::none()
            }
            Message::ToggleDesktopMode => {
                self.config.desktop_mode = !self.config.desktop_mode;
                desktop_apps::save_config(&self.config);
                bridge::send_command(&BridgeCommand::SetDesktopMode { enabled: self.config.desktop_mode });
                Task::none()
            }
            Message::AppLinkNewCode => {
                bridge::send_command(&BridgeCommand::SetAppLink { enabled: true, reset: true });
                Task::none()
            }
            Message::Clock(m) => self.update_clock(m),
            Message::Mobile(m) => self.update_mobile(m),
            Message::Fp(m) => self.update_fingerprints(m),
            Message::Prompt(m) => self.update_android_prompt(m),
            Message::AndroidLock(m) => self.update_android_lock(m),
            Message::CycleCallSim => {
                let sims: Vec<i32> = self.enabled_sims().iter().map(|s| s.sub_id).collect();
                if !sims.is_empty() {
                    let i = sims.iter().position(|s| Some(*s) == self.call_sim).map(|i| i + 1).unwrap_or(0);
                    self.call_sim = Some(sims[i % sims.len()]);
                }
                Task::none()
            }
            Message::DrawerScrolled(at_top) => {
                if at_top != self.drawer_at_top {
                    self.drawer_at_top = at_top;
                    bridge::send_command(&BridgeCommand::SetDrawerAtTop { at_top });
                }
                Task::none()
            }
            Message::ShadeScrollMetrics(content, view) => {
                if let Some(c) = content { self.shade_scroll.0 = c; }
                if let Some(v) = view { self.shade_scroll.1 = v; }
                self.sync_shade_dismiss();
                Task::none()
            }
            Message::BtDevicesLoaded(list) => {
                self.bt_devices = list;
                self.bt_loaded = true;
                Task::none()
            }
            Message::WifiLoaded(list) => {
                self.wifi_networks = list;
                Task::none()
            }
            m @ (Message::ContactTap(..) | Message::PlaceCall(..)) => self.update_sms(m),
            Message::RefreshWifi => fetch_items(BridgeCommand::GetWifiNetworks, Message::WifiLoaded),
            m @ (Message::WmHome | Message::WmBack | Message::WmFocus(..) | Message::WmClose(..) | Message::CloseAllWindows) => self.update_windows(m),
        }
    }

    /// A message that changed only Home's view (the page position): rebuild and redraw that
    /// window alone. Without a declaration every message rebuilds and redraws every shell window
    /// (status bar, nav bar, Control Center, App Library…), which per animation frame cost more
    /// than Home itself.
    pub(crate) fn home_only(&self) -> Task<Message> {
        self.window_only(ShellWindowKind::Home)
    }

    /// A message that changed only what `kind`'s window draws (see [`home_only`](Self::home_only))
    pub(crate) fn window_only(&self, kind: ShellWindowKind) -> Task<Message> {
        match self.windows.iter().find(|(_, k)| **k == kind) {
            Some((id, _)) => window::invalidate_only(*id),
            None => Task::none(),
        }
    }
}
