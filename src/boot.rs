//! The shell's start: its state from the saved settings, its windows and first tasks (PhoneShell::new)

use super::*;

/// Return free arena pages after initial decoding and the transition to the
/// lock screen. Run off the UI thread after uploads settle, without a redraw.
pub(crate) fn trim_heap_after(delay: Duration) -> Task<Message> {
    Task::future(async move {
        tokio::time::sleep(delay).await;
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let _ = tokio::task::spawn_blocking(|| {
            // SAFETY: glibc's thread-safe allocator releases only free pages.
            unsafe { libc::malloc_trim(0) };
        }).await;
    }).discard()
}

impl PhoneShell {
    pub(crate) fn new() -> (Self, Task<Message>) {
        let config = desktop_apps::load_config();
        lock_fonts::apply_ui_font(&config.ui_font);
        // A shell that (re)starts — boot, crash, update — starts locked when a PIN is set: a restart
        // must never be a way past the lock screen. Dev tools get one unlocked start through a
        // fresh one-shot marker (`lockscreen::dev_unlock_marker`).
        let start_locked = !settings_app::settings_mode()
            && config.lockscreen_enabled
            && config.lock_pin_hash.is_some()
            && !lockscreen::dev_unlock_marker();
        let world_cities = config.world_cities.clone();
        let all_apps = desktop_apps::scan_desktop_apps();
        if !settings_app::settings_mode() {
            app_lifecycle::thaw_orphans();
            // Android's media index follows Linux's changes in ~/Pictures, ~/Downloads, …
            storage_sync::start();
            // the keyboard's dictionaries, loaded in the background (the current language first)
            let mut langs = vec![config.keyboard_language.clone()];
            langs.extend(config.keyboard_languages.iter().filter(|l| **l != config.keyboard_language).cloned());
            osk_predict::start(langs);
        }
        // First run on the shared theme file: carry over the shell's old dark/light choice
        if theme::theme_path().map(|p| !p.exists()).unwrap_or(false) {
            let _ = theme::set_mode(if config.dark_mode {
                enzui_core::theme_file::document::ModePreference::Dark
            } else {
                enzui_core::theme_file::document::ModePreference::Light
            });
        }
        let (mtheme, theme_task) = theme::MobileTheme::boot();

        let mut windows = HashMap::new();
        let open_tasks: Vec<Task<Message>> = if settings_app::settings_mode() {
            let (id, task) = settings_app::open_window();
            windows.insert(id, ShellWindowKind::SettingsApp);
            vec![task]
        } else {
            // Full-screen Home, Shade, Drawer behind TRANSPARENT StatusBar & NavBar!
            let (home_id, home_task) =
                open_shell_window(ShellWindowKind::Home, Size::new(crate::screen::w(), crate::screen::h()), false);
            let (status_id, status_task) = open_shell_window(
                ShellWindowKind::StatusBar,
                Size::new(crate::screen::w(), DEFAULT_STATUS_BAR_H),
                true,
            );
            let (nav_id, nav_task) =
                open_shell_window(ShellWindowKind::NavBar, Size::new(crate::screen::w(), NAV_BAR_H), true);
            let (shade_id, shade_task) =
                open_shell_window(ShellWindowKind::Shade, Size::new(crate::screen::w(), crate::screen::h()), true);
            let (drawer_id, drawer_task) =
                open_shell_window(ShellWindowKind::Drawer, Size::new(crate::screen::w(), crate::screen::h()), true);

            let (switcher_id, switcher_task) =
                open_shell_window(ShellWindowKind::Switcher, Size::new(crate::screen::w(), crate::screen::h()), true);
            let (labels_id, labels_task) = open_shell_window(
                ShellWindowKind::SwitcherLabels,
                Size::new(SWITCHER_LABEL_W, SWITCHER_LABEL_ROW_H * SWITCHER_LABEL_ROWS as f32),
                true,
            );

            // the Back swipe's bubbles (drawn by the compositor at the finger)
            let (back_l_id, back_l_task) = open_shell_window(ShellWindowKind::BackLeft, Size::new(BACK_BUBBLE, BACK_BUBBLE), true);
            let (back_r_id, back_r_task) = open_shell_window(ShellWindowKind::BackRight, Size::new(BACK_BUBBLE, BACK_BUBBLE), true);
            windows.insert(back_l_id, ShellWindowKind::BackLeft);
            windows.insert(back_r_id, ShellWindowKind::BackRight);

            windows.insert(switcher_id, ShellWindowKind::Switcher);
            windows.insert(labels_id, ShellWindowKind::SwitcherLabels);
            windows.insert(home_id, ShellWindowKind::Home);
            windows.insert(status_id, ShellWindowKind::StatusBar);
            windows.insert(nav_id, ShellWindowKind::NavBar);
            windows.insert(shade_id, ShellWindowKind::Shade);
            windows.insert(drawer_id, ShellWindowKind::Drawer);

            vec![home_task, status_task, nav_task, shade_task, drawer_task, switcher_task, labels_task, back_l_task, back_r_task]
        };

        let (time_str, date_str) = current_time_and_date(0, true);
        let (linux_notifications, update_announced, web_download_count) = active_notifications::Active::load();
        let past = Instant::now() - Duration::from_secs(10);

        (
            Self {
                windows,
                switcher_visible: false,
                lifecycle: app_lifecycle::AppLifecycle::new(),
                mtheme,
                page_pos: 0.0,
                page_target: 0,
                page_drag: None,
                page_anim_tick: Instant::now(),
                slide_gen: 0,
                static_glass: std::cell::Cell::new(0),
                page_vel: 0.0,
                page_last: None,
                home_sheet: None,
                open_folder: None,
                weather: HashMap::new(),
                weather_pending: HashSet::new(),
                place_search: Default::default(),
                sys: home::SysStats::default(),
                widget_drag_candidate: None,
                widget_resize: None,
                edge_hover: None,
                home_edit: false,
                edit_menu_open: false,
                shade_visible: false,
                shade_tab: ShadeTab::Controls,
                drawer_visible: false,
                drawer_search: String::new(),
                osk_window: None,
                osk_leaving: None,
                osk_shift: false,
                osk_symbols: false,
                osk_symbols2: false,
                osk_caps: false,
                osk_shift_at: None,
                osk_last_space: None,
                osk_ctx: Default::default(),
                default_apps: Vec::new(),
                default_app_picker: None,
                osk_compose: Default::default(),
                osk_strip: Vec::new(),
                osk_cands: Vec::new(),
                osk_cands_for: String::new(),
                osk_gen: 0,
                osk_tools: false,
                osk_emoji_tab: 1,
                osk_emoji_search: None,
                notif_reply: None,
                osk_clip: None,
                osk_clip_is_code: false,
                osk_clip_history: Vec::new(),
                osk_strip_down: None,
                osk_contacts_at: None,
                osk_auto_shift: false,
                osk_tap: None,
                osk_glide: None,
                osk_glided: None,
                osk_layout_sent: String::new(),
                osk_langs_sent: Vec::new(),
                osk_extra: None,
                osk_delete_held: None,
                osk_space: None,
                osk_pressed: None,
                osk_alt: None,
                osk_pressed_at: None,
                sched_dark: None,
                sched_night: None,
                sched_focus: None,
                settings_scroll: HashMap::new(),
                settings_return: Vec::new(),
                palette_override: std::cell::RefCell::new(None),
                hw: HardwareState::default(),
                bridge_connected: false,
                config,
                all_apps,
                time_str,
                date_str,
                last_launched: None,
                apps_stamp: desktop_apps::apps_stamp(),
                apps_dark: None,
                press_hold: None,
                press_origin: None,
                last_press_pos: None,
                press_slop_exceeded: false,
                long_press_fired: false,
                dragging_home_icon: None,
                drag_pos: None,
                home_undo: None,
                drag_session: None,
                home_slide: HashMap::new(),
                jiggle_phase: 0.0,
                drag_over_remove: false,
                grabbed_app: None,
                context_menu: None,
                menu_anchor: None,
                drawer_menu: None,
                pending_action: None,
                phone_expanded: None,
                contact_query: String::new(),
                recents_missed_only: false,
                sounds: HashMap::new(),
                sound_picker: None,
                system: Default::default(),
                vibrate_calls: None,
                system_sounds: None,
                local_brightness: None,
                last_brightness_send: past,
                pending_brightness_flush: None,
                local_volumes: HashMap::new(),
                last_volume_send: past,
                builtin_view: if settings_app::settings_mode() {
                    settings_app::start_view()
                } else {
                    BuiltinView::None
                },
                dial_number: String::new(),
                call_log: Vec::new(),
                contacts: Vec::new(),
                wifi_networks: Vec::new(),
                bt_devices: Vec::new(),
                bt_loaded: false,
                android_open: None,
                android_shown: None,
                desktop_session: false,
                android_started: None,
                android_list: Vec::new(),
                android_manage: android_view::AndroidManage::default(),
                clock: clock_app::ClockState { cities: world_cities, stopwatch: clock_app::Stopwatch::load(), ..Default::default() },
                alarm_ringing: None,
                next_alarm_ms: None,
                timer_end_ms: None,
                next_alarm_read: None,
                mobile: None,
                mobile_busy: None,
                sim_detail: -1,
                apn: Default::default(),
                sim_name_draft: String::new(),
                sim_number_draft: String::new(),
                call_sim: None,
                android_loading: false,
                drawer_at_top: true,
                shade_scroll: (0.0, 0.0),
                config_mtime: settings_app::config_mtime(),
                app_bars: None,
                wifi_details: None,
                status_toast: None,
                linux_notifications,
                web_download_notifs: HashMap::new(),
                web_download_count,
                web_download_progress: HashMap::new(),
                web_shortcut_asks: HashMap::new(),
                dismissed_android_notifs: HashSet::new(),
                expanded_notif_groups: HashSet::new(),
                notif_expand_anim: None,
                notif_toggled_at: None,
                seen_android_notifs: HashSet::new(),
                system_notices: Default::default(),
                android_notifs_primed: false,
                notif_history_cache: Default::default(),
                pending_night_temp: None,
                stack_flipped: false,
                stack_anim: None,
                screen_time: screen_time::ScreenTime::load(),
                launch_splash: None,
                splash_done: None,
                splash_failed: None,
                splash_card: false,
                badge_counts: Default::default(),
                badge_seen: Default::default(),
                splash_card_shown: false,
                android_mode_applied: false,
                battery_history: battery_view::BatteryHistory::load(),
                heads_up: None,
                notif_swipe: None,
                notif_press_at: None,
                notif_menu: None,
                notif_app_page: None,
                notif_fling: None,
                notif_collapse: None,
                lock_cards_seen: Default::default(),
                lock_cards_drawn_for: std::cell::Cell::new(usize::MAX),
                last_motion_pos: None,
                recent_swipe: None,
                locked: start_locked,
                lock_pad: false,
                lock_pad_anim: None,
                lock_hint_at: None,
                screen_off: false,
                now_playing: None,
                settings_app: None,
                settings_query: String::new(),
                lock_pin_input: String::new(),
                lock_emergency: None,
                lock_emergency_ok: false,
                lock_medical: false,
                backup_checked: None,
                update_checked: None,
                update_announced,
                android_unlock_pending: false,
                lock_error: None,
                failed_pin_attempts: 0,
                lockout_until: None,
                pin_setup_mode: false,
                pin_stage: pin_sync::PinStage::New { old: None },
                pin_wait: None,
                android_unlock_adopt: None,
                pin_setup_first: None,
                pin_setup_draft: String::new(),
                pin_setup_error: None,
                volume_hud_until: None,
                hud_window: None,
                preview_window: None,
                preview_image: None,
                preview_until: None,
                android_toast: None,
                toast_window: None,
                toast_until: None,
                power_menu: None,
                android_prompt: None,
                adb_ask: None,
                prompt_window: None,
                last_screenshot: None,
                rec_state: Default::default(),
                rec_sheet: false,
                rec_sound: Default::default(),
                last_recording: None,
                share: None,
                dictation: Default::default(),
                dictation_discard: false,
                dictation_ok: crate::dictation::available(),
                banner_window: None,
                banner: Default::default(),
                expanded_card: None,
                banner_drag: None,
                heads_up_action: None,
                heads_up_linux: None,
                heads_up_android: None,
                call_started_at: None,
                call_keypad_open: false,
                call_return_to: None,
                call_away: false,
                android_return_to: None,
                call_ended: None,
                alarm_return_to: None,
                alarm_panel: None,
                lock_return_to: None,
                lock_pending_open: None,
                fp: Default::default(),
                android_lock: Default::default(),
                lock_frame_pending: None,
                drawer_kb: DrawerKb::default(),
                consent_queue: Vec::new(),
                consent_return_to: None,
                chooser_return_to: None,
                perms: Vec::new(),
                call_dtmf_log: String::new(),
                screening: None,
                screened: call_screen::load(),
                ring_serial: 0,
                recorded_file: None,
                search_index: None,
                logs_busy: false,
                battery_care: None,
                focus_sched: None,
                activity: Vec::new(),
                welcome_step: 0,
                recorder: Default::default(),
                contact_tone: None,
                hotspot: Default::default(),
                passwords: Default::default(),
                apps_unlocked: Default::default(),
                reminders: Default::default(),
                focus_editing: None,
                ai_url_draft: None,
                ai_model_draft: None,
                ai_key_draft: String::new(),
                ai_test: None,
                ai_busy: false,
                ai_downloading: false,
                ai_phone_ready: None,
                ai_tool: None,
                ai_tool_busy: false,
                ai_answer: None,
                ai_summary: None,
                logs_result: None,
                link_status: None,
                link_addr: String::new(),
                link_note: None,
                link_offer_seen: None,
                quickshare: Default::default(),
                dav: Default::default(),
                calendar_today: Vec::new(),
                calendar_read: None,
                call_note: None,
            },
            Task::batch(open_tasks.into_iter().chain([theme_task.map(Message::Theme)]).chain(
                // the shell (not an app): the phone service runs from the start
                (!settings_app::settings_mode()).then(|| Task::perform(phone_api::wake_service(), |_| Message::Noop)),
            ).chain(
                (!settings_app::settings_mode()).then(|| trim_heap_after(Duration::from_secs(5))),
            ).chain(
                // where the fingerprint sensor is (the lock screen marks one under the screen)
                (!settings_app::settings_mode()).then(fingerprints_view::sensor_task),
            ).chain(
                // an app applies its start request (also loads its data: calls, texts, …)
                settings_app::app_kind().map(|k| {
                    let r = settings_app::start_request();
                    Task::done(Message::AppRequest(if r.is_empty() {
                        match k {
                            // relaunched after being hibernated: back where it was left
                            settings_app::AppKind::Settings => settings_app::remembered_page().unwrap_or_else(|| "hub".to_owned()),
                            settings_app::AppKind::Phone => "keypad".to_owned(),
                            settings_app::AppKind::Clock => "alarms".to_owned(),
                            settings_app::AppKind::Recorder | settings_app::AppKind::Reminders | settings_app::AppKind::Passwords => "list".to_owned(),
                        }
                    } else {
                        r
                    }))
                }),
            )),
        )
    }
}
