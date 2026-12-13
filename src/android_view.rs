//! Android apps inside the shell (for the few apps Linux can't replace, e.g. banking).
//!
//! The compositor runs the Android app on a private virtual display and draws it into the
//! content rect of this frame; touches there go to the app. The frame keeps Android apps
//! visibly apart from native ones: an "Android" header with the app's icon and a close button,
//! and Android's own ◁ ○ □ buttons underneath.

use super::*;
use iced::widget::{button, column, container, row, text};

/// The receiver's exported list remains available when its launcher alias is disabled.
pub(crate) const ALERT_HISTORY: &str =
    "com.android.cellbroadcastreceiver.module/com.android.cellbroadcastreceiver.CellBroadcastListActivity";

/// Frame header (icon, name, "Android" chip, close)
const HEADER_H: f32 = 46.0;
/// Android navigation buttons under the app
const NAV_H: f32 = 44.0;
const SIDE: f32 = 8.0;
const RADIUS: f32 = 14.0;
/// Android KEYCODE_BACK
const KEYCODE_BACK: i32 = 4;

impl PhoneShell {
    /// Content rect of the frame (Home-surface dp): where the compositor draws the app
    pub(crate) fn android_rect(&self) -> (f32, f32, f32, f32) {
        let top = self.status_bar_h() + 4.0 + HEADER_H;
        let bottom = crate::screen::h() - NAV_BAR_H - NAV_H - 4.0;
        (SIDE, top, crate::screen::w() - 2.0 * SIDE, (bottom - top).max(100.0))
    }

    /// Tell the compositor whether the frame is on screen (after every update)
    pub(crate) fn sync_android(&mut self) {
        // (the phone's lock covers its screen; on a desktop session's monitor the desktop's lock does)
        let want = (self.builtin_view == BuiltinView::Android
            && (!self.locked || self.desktop_session)
            // (during a call only the calling app's screen, opened from the call screen)
            && (self.hw.call_state == "idle" || self.call_away))
            .then(|| self.android_open.as_ref().map(|(c, _)| c.clone()))
            .flatten();
        if want == self.android_shown {
            return;
        }
        match &want {
            Some(component) => {
                let (x, y, w, h) = self.android_rect();
                bridge::send_command(&BridgeCommand::AndroidOpen { component: component.clone(), x, y, w, h });
            }
            None => bridge::send_command(&BridgeCommand::AndroidHide),
        }
        self.android_shown = want;
    }

    pub(crate) fn open_android_app(&mut self, component: &str) -> Task<Message> {
        self.mark_badge_seen(&format!("{}{component}", desktop_apps::ANDROID_PREFIX));
        // opened from Home / a notification: closing it goes Home (Settings sets its own after)
        self.android_return_to = None;
        // its name: from the App Library list, else Android's own label, else the package
        let label = self
            .config
            .android_apps
            .iter()
            .find(|(c, _)| c == component)
            .map(|(_, l)| l.clone())
            .or_else(|| self.android_list.iter().find(|a| same_component(&a.component, component)).map(|a| a.label.clone()))
            .or_else(|| self.android_manage.apps.iter().find(|a| same_component(&a.component, component)).map(|a| a.label.clone()))
            // another screen of a listed app (Settings → its Bluetooth pairing screen): the app's name
            .or_else(|| self.android_list.iter().find(|a| same_package(&a.component, component)).map(|a| a.label.clone()))
            .or_else(|| (component == ALERT_HISTORY).then(|| "Emergency alerts".to_owned()))
            .unwrap_or_else(|| component.split('/').next().unwrap_or(component).to_owned());
        if self.android_open.as_ref().map(|(c, _)| c != component).unwrap_or(true) {
            self.android_started = Some(Instant::now());
        }
        let unnamed = label == component.split('/').next().unwrap_or(component);
        self.android_open = Some((component.to_owned(), label));
        let open = self.open_builtin_view(BuiltinView::Android);
        if unnamed && self.android_list.is_empty() {
            // opened from Settings / a notification before the shell knew the apps: fetch their names
            let fetch = Task::perform(
                async {
                    tokio::task::spawn_blocking(|| bridge::query_items::<bridge::AndroidAppEntry>(&BridgeCommand::GetAndroidApps))
                        .await
                        .unwrap_or_default()
                },
                |l| Message::Android(AndroidMsg::Loaded(l)),
            );
            return Task::batch([open, fetch]);
        }
        open
    }

    fn android_label(&self, pkg: &str) -> String {
        self.android_manage.apps.iter().find(|a| a.package == pkg).map(|a| a.label.clone()).unwrap_or_else(|| pkg.to_owned())
    }

    pub(crate) fn update_android(&mut self, msg: AndroidMsg) -> Task<Message> {
        match msg {
            AndroidMsg::Loaded(list) => {
                self.android_list = list;
                self.android_loading = false;
                // the open frame's name, if it only had the package so far
                if let Some((comp, label)) = self.android_open.as_mut()
                    && *label == comp.split('/').next().unwrap_or("")
                    && let Some(a) = self
                        .android_list
                        .iter()
                        .find(|a| same_component(&a.component, comp))
                        .or_else(|| self.android_list.iter().find(|a| same_package(&a.component, comp)))
                {
                    *label = a.label.clone();
                }
            }
            AndroidMsg::Toggle(component, label) => {
                let on = self.config.android_apps.iter().any(|(c, _)| *c == component);
                if on {
                    self.config.android_apps.retain(|(c, _)| *c != component);
                    let id = format!("{}{component}", desktop_apps::ANDROID_PREFIX);
                    self.config.home_ids.retain(|x| *x != id);
                    self.config.dock_ids.retain(|x| *x != id);
                    self.config.recent_apps.retain(|x| *x != id);
                    if self.android_open.as_ref().map(|(c, _)| *c == component).unwrap_or(false) {
                        bridge::send_command(&BridgeCommand::AndroidStop);
                        self.android_open = None;
                        self.android_shown = None;
                    }
                } else {
                    self.config.android_apps.push((component, label));
                }
                desktop_apps::save_config(&self.config);
                self.all_apps = desktop_apps::scan_desktop_apps();
            }
            AndroidMsg::Back => bridge::send_command(&BridgeCommand::AndroidKey { code: KEYCODE_BACK }),
            AndroidMsg::Home => {
                // The app keeps running; its icon brings it back as it was
                self.android_return_to = None;
                self.builtin_view = BuiltinView::None;
                self.sync_home_gestures();
            }
            AndroidMsg::Recents => bridge::send_command(&BridgeCommand::SwitcherToggle),
            AndroidMsg::Close => {
                bridge::send_command(&BridgeCommand::AndroidStop);
                self.android_open = None;
                self.android_shown = None;
                self.builtin_view = BuiltinView::None;
                self.sync_home_gestures();
                // opened from an app (Settings → Pair new device): back to it
                if let Some(id) = self.android_return_to.take()
                    && self.hw.windows.iter().any(|w| w.id == id && !w.ghost)
                    && !self.locked
                {
                    self.lifecycle.thaw_window(id, &self.hw.windows);
                    bridge::send_command(&BridgeCommand::WmFocus { id });
                }
            }
            AndroidMsg::ManageLoaded(apps, stores, apks) => {
                let m = &mut self.android_manage;
                m.apps = apps;
                m.stores = stores;
                m.apks = apks;
                m.loading = false;
            }
            AndroidMsg::Select(pkg) => {
                let m = &mut self.android_manage;
                m.selected = if m.selected.as_deref() == Some(pkg.as_str()) { None } else { Some(pkg) };
                m.confirm_uninstall = None;
            }
            AndroidMsg::OpenApp(component) => {
                if settings_app::settings_mode() {
                    // the frame lives in the shell
                    return self.shell_action(&format!("android_open:{component}"));
                }
                return self.open_android_app(&component);
            }
            AndroidMsg::SetEnabled(pkg, on) => {
                let label = self.android_label(&pkg);
                let m = &mut self.android_manage;
                m.busy = true;
                m.status = Some((true, format!("{} {label}…", if on { "Enabling" } else { "Disabling" })));
                return package_task(
                    if on { "apps.enable" } else { "apps.disable" },
                    pkg,
                    format!("{label} {}", if on { "enabled" } else { "disabled" }),
                );
            }
            AndroidMsg::Uninstall(pkg) => {
                let m = &mut self.android_manage;
                let confirmed = m
                    .confirm_uninstall
                    .as_ref()
                    .map(|(p, t)| *p == pkg && t.elapsed() < Duration::from_secs(5))
                    .unwrap_or(false);
                if !confirmed {
                    m.confirm_uninstall = Some((pkg, Instant::now()));
                    return Task::none();
                }
                m.confirm_uninstall = None;
                let label = self.android_label(&pkg);
                // it leaves the App Library too
                if let Some(a) = self.android_manage.apps.iter().find(|a| a.package == pkg) {
                    let comp = a.component.clone();
                    self.config.android_apps.retain(|(c, _)| *c != comp);
                    desktop_apps::save_config(&self.config);
                }
                let m = &mut self.android_manage;
                m.busy = true;
                m.status = Some((true, format!("Uninstalling {label}…")));
                return package_task("apps.uninstall", pkg, format!("{label} uninstalled"));
            }
            AndroidMsg::InstallApk(path) => {
                let m = &mut self.android_manage;
                m.busy = true;
                m.status = Some((true, format!("Installing {}…", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())));
                return install_task(path);
            }
            AndroidMsg::InstallStore(which) => {
                let m = &mut self.android_manage;
                m.busy = true;
                m.status = Some((true, format!("Downloading {}…", if which == "fdroid" { "F-Droid" } else { "Aurora Store" })));
                return install_store_task(which);
            }
            AndroidMsg::Done(what, r) => {
                let m = &mut self.android_manage;
                m.busy = false;
                m.status = Some(match r {
                    Ok(_) => (true, what),
                    Err(e) => (false, format!("Didn't work: {e}")),
                });
                self.all_apps = desktop_apps::scan_desktop_apps();
                return load_manage_task();
            }
            AndroidMsg::NotifTap(key, app) => {
                if self.android_list.is_empty() {
                    return Task::perform(
                        async {
                            tokio::task::spawn_blocking(|| bridge::query_items::<bridge::AndroidAppEntry>(&BridgeCommand::GetAndroidApps))
                                .await
                                .unwrap_or_default()
                        },
                        move |l| Message::Android(AndroidMsg::NotifTapWith(key.clone(), app.clone(), l)),
                    );
                }
                let list = self.android_list.clone();
                return self.update_android(AndroidMsg::NotifTapWith(key, app, list));
            }
            AndroidMsg::NotifTapWith(key, app, list) => {
                if self.android_list.is_empty() {
                    self.android_list = list;
                }
                let pkg = key.split('|').nth(1).unwrap_or("").to_owned();
                let component = self
                    .android_list
                    .iter()
                    .find(|a| a.component.split('/').next() == Some(pkg.as_str()))
                    .map(|a| a.component.clone());
                let Some(component) = component else {
                    // nothing to open in a frame (no launcher activity): as before
                    return self.update(Message::OpenNotificationApp(app));
                };
                self.heads_up = None;
                let t = self.close_shade_window();
                let open = self.open_android_app(&component);
                // the compositor sends the notification's own action to that app's display
                bridge::send_command(&BridgeCommand::AndroidNotifOpen { key });
                return Task::batch([t, open]);
            }
        }
        Task::none()
    }

    /// The Android app frame (the app itself is drawn by the compositor into the content rect)
    pub(crate) fn view_android_frame(&self) -> Element<'_, Message> {
        let p = self.palette();
        let (component, label) = self.android_open.clone().unwrap_or_default();
        let app = desktop_apps::android_app(&component, &label);
        let (_, _, cw, ch) = self.android_rect();
        let green = Color::from_rgb8(0x34, 0xC7, 0x59);

        let chip = container(
            row![
                enz_icon("smartphone").size(12.0).tint(Color::WHITE).into_element(),
                text("Android").size(12.0).color(Color::WHITE),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([3, 9])
        .style(move |_| container::Style {
            background: Some(Background::Color(green)),
            border: Border { radius: 10.0.into(), ..Default::default() },
            ..Default::default()
        });

        // during a call: the way back to the call screen instead
        let chip: Element<'_, Message> = if self.hw.call_state != "idle" {
            button(
                container(
                    row![
                        enz_icon("phone").size(12.0).tint(Color::WHITE).into_element(),
                        text(if self.hw.call_state == "active" {
                            format!("Call {}", fmt_call_secs(self.call_elapsed_secs()))
                        } else {
                            "Call".to_owned()
                        })
                        .size(12.0)
                        .color(Color::WHITE),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([3, 9])
                .style(move |_| container::Style {
                    background: Some(Background::Color(green)),
                    border: Border { radius: 10.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            )
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(Message::CallShow)
            .into()
        } else {
            chip.into()
        };
        let header = row![
            self.render_app_badge(&app, 28.0, false),
            text(label.clone()).size(16.0).color(p.text).width(Length::Fill),
            chip,
            enz_bar_icon_btn("x", Message::Android(AndroidMsg::Close), &p),
        ]
        .spacing(10)
        .padding([0, 4])
        .align_y(Alignment::Center)
        .height(Length::Fixed(HEADER_H));

        // Shown until the app's first frame covers it
        let starting = self.android_started.map(|t| t.elapsed().as_secs() < 20).unwrap_or(false);
        let placeholder = container(
            column![
                self.render_app_badge(&app, 56.0, false),
                text(if starting { format!("Starting {label}…") } else { label.clone() })
                    .size(14.0)
                    .color(Color::from_rgb(0.75, 0.75, 0.78)),
            ]
            .spacing(14)
            .align_x(Alignment::Center),
        )
        .width(Length::Fixed(cw))
        .height(Length::Fixed(ch))
        .center_x(Length::Fixed(cw))
        .center_y(Length::Fixed(ch))
        .style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgb(0.06, 0.06, 0.07))),
            border: Border { radius: RADIUS.into(), ..Default::default() },
            ..Default::default()
        });

        let pressed = p.overlay_pressed();
        let tint = p.text;
        let nav_btn = move |icon: &'static str, msg: AndroidMsg| -> Element<'static, Message> {
            button(
                container(enz_icon(icon).size(20.0).tint(tint).into_element())
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .on_press(Message::Android(msg))
            .width(Length::Fill)
            .height(Length::Fixed(NAV_H))
            .style(move |_, st| button::Style {
                background: match st {
                    button::Status::Pressed => Some(Background::Color(pressed)),
                    _ => None,
                },
                border: Border { radius: 12.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let nav = row![
            nav_btn("chevron-left", AndroidMsg::Back),
            nav_btn("circle", AndroidMsg::Home),
            nav_btn("square", AndroidMsg::Recents),
        ]
        .spacing(24)
        .padding([0, 40])
        .height(Length::Fixed(NAV_H));

        container(column![header, placeholder, nav].spacing(0).width(Length::Fill))
            .padding(Padding { top: self.status_bar_h() + 4.0, right: SIDE, bottom: 0.0, left: SIDE })
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.background)),
                ..Default::default()
            })
            .into()
    }

    /// Settings → Android apps: get apps (store / an .apk), and manage the installed ones
    pub(crate) fn view_android_settings(&self) -> Element<'_, Message> {
        let p = self.palette();
        let st = &self.android_manage;
        let mut page = column![].spacing(8).width(Length::Fill);

        // Status of the last action (installing… / installed / failed)
        if let Some((ok, msg)) = &st.status {
            let c = if *ok { p.text_muted } else { p.danger };
            page = page.push(container(text(msg.clone()).size(13.5).color(c)).padding([4, 6]));
        }

        // ── Get apps ──
        page = page.push(self.hub_section("Get apps"));
        let mut stores: Vec<Element<'_, Message>> = Vec::new();
        let action = |label: &'static str, msg: AndroidMsg, busy: bool| -> Element<'_, Message> {
            enz_button(if busy { "Working…" } else { label }, Message::Android(msg))
                .kind(ButtonKind::Secondary)
                .size(ButtonSize::Sm)
                .into_element()
        };
        let busy = st.busy;
        match &st.stores {
            Some(s) if s.play_store => {
                stores.push(self.android_row(
                    "shopping-bag",
                    "Google Play Store",
                    if s.play_services { "Sign in with a Google account to get apps".into() } else { "Installed".into() },
                    Some(action(
                        "Open",
                        AndroidMsg::OpenApp(
                            st.apps.iter().find(|a| a.package == "com.android.vending").map(|a| a.component.clone()).unwrap_or_else(|| PLAY_STORE.into()),
                        ),
                        false,
                    )),
                ));
            }
            Some(s) => {
                stores.push(self.android_row(
                    "package",
                    "F-Droid",
                    "Free and open-source apps".into(),
                    (!s.fdroid).then(|| action("Install", AndroidMsg::InstallStore("fdroid"), busy)),
                ));
                stores.push(self.android_row(
                    "shopping-bag",
                    "Aurora Store",
                    "Apps from Google Play, no Google account needed".into(),
                    (!s.aurora).then(|| action("Install", AndroidMsg::InstallStore("aurora"), busy)),
                ));
            }
            None => stores.push(self.android_row("loader", "Checking…", String::new(), None)),
        }
        if let Some(s) = &st.stores {
            let micro = if s.play_services {
                "Not needed: Google Play services are installed"
            } else if s.signature_spoofing {
                "Can be installed from microg.org (F-Droid repository)"
            } else {
                "Needs signature spoofing, which this Android build doesn't support"
            };
            stores.push(self.android_row("cpu", "microG", micro.into(), None));
        }
        page = page.push(self.hub_group(stores));

        // ── Install from file ──
        page = page.push(self.hub_section("Install from file"));
        if st.apks.is_empty() {
            page = page.push(self.st_note("Put an .apk in the Downloads or Documents folder (the same folders in Linux and Android) and it shows up here."));
        } else {
            let mut rows: Vec<Element<'_, Message>> = Vec::new();
            for a in &st.apks {
                let sub = format!("{} · {}", a.folder, human_size(a.size));
                rows.push(self.android_row(
                    "package",
                    &a.name,
                    sub,
                    Some(action("Install", AndroidMsg::InstallApk(a.path.clone()), busy)),
                ));
            }
            page = page.push(self.hub_group(rows));
        }

        // ── Installed apps ──
        page = page.push(self.hub_section("Apps"));
        if st.apps.is_empty() {
            page = page.push(self.st_note(if st.loading { "Loading Android apps…" } else { "No Android apps found" }));
        } else {
            let mut rows: Vec<Element<'_, Message>> = Vec::new();
            for a in &st.apps {
                rows.push(self.android_app_row(a));
            }
            page = page.push(self.hub_group(rows));
        }
        page = page.push(self.st_note(
            "Android apps open in their own frame. \"App Library\" lists one among your apps; a disabled app can't run until you enable it again.",
        ));
        page.into()
    }

    /// A row with a glyph, a title / subtitle and an optional action on the right
    fn android_row<'a>(&self, icon: &'a str, title: &str, sub: String, act: Option<Element<'a, Message>>) -> Element<'a, Message> {
        let p = self.palette();
        let mut r = row![
            container(enz_icon(icon).size(19.0).tint(Color { a: 0.88, ..p.text }).into_element()).center_x(Length::Fixed(26.0)),
            column![text(title.to_owned()).size(15.5).color(p.text), text(sub).size(12.5).color(p.text_muted)]
                .spacing(1)
                .width(Length::Fill),
        ]
        .spacing(14)
        .align_y(Alignment::Center);
        if let Some(a) = act {
            r = r.push(a);
        }
        container(r).padding([10, 14]).width(Length::Fill).into()
    }

    /// An installed app: tap to show its actions
    fn android_app_row<'a>(&'a self, a: &'a AndroidPkg) -> Element<'a, Message> {
        let p = self.palette();
        let app = desktop_apps::android_app(&a.component, &a.label);
        let open = self.android_manage.selected.as_deref() == Some(a.package.as_str());
        let mut state = Vec::new();
        if !a.version.is_empty() {
            state.push(a.version.clone());
        }
        if !a.enabled {
            state.push("Disabled".to_owned());
        }
        if a.system {
            state.push("Built in".to_owned());
        }
        let pressed = p.overlay_pressed();
        let head = button(
            row![
                self.render_app_badge(&app, 30.0, false),
                column![
                    text(a.label.clone()).size(15.5).color(if a.enabled { p.text } else { p.text_muted }),
                    text(state.join(" · ")).size(12.5).color(p.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                enz_icon(if open { "chevron-up" } else { "chevron-down" }).size(14.0).tint(p.text_subtle).into_element(),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .on_press(Message::Android(AndroidMsg::Select(a.package.clone())))
        .padding([8, 14])
        .width(Length::Fill)
        .style(move |_, st| button::Style {
            background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
            border: Border { radius: 14.0.into(), ..Default::default() },
            ..Default::default()
        });
        if !open {
            return head.into();
        }
        let in_library = self.config.android_apps.iter().any(|(c, _)| *c == a.component);
        let btn = |label: String, msg: AndroidMsg, kind: ButtonKind| -> Element<'a, Message> {
            enz_button(label, Message::Android(msg)).kind(kind).size(ButtonSize::Sm).into_element()
        };
        let mut acts = row![].spacing(8).align_y(Alignment::Center);
        if a.enabled {
            acts = acts.push(btn("Open".into(), AndroidMsg::OpenApp(a.component.clone()), ButtonKind::Primary));
            acts = acts.push(btn(
                if in_library { "In App Library ✓".into() } else { "Add to App Library".into() },
                AndroidMsg::Toggle(a.component.clone(), a.label.clone()),
                ButtonKind::Secondary,
            ));
            acts = acts.push(btn("Disable".into(), AndroidMsg::SetEnabled(a.package.clone(), false), ButtonKind::Secondary));
        } else {
            acts = acts.push(btn("Enable".into(), AndroidMsg::SetEnabled(a.package.clone(), true), ButtonKind::Primary));
        }
        if !a.system {
            let confirming = self
                .android_manage
                .confirm_uninstall
                .as_ref()
                .map(|(pkg, t)| *pkg == a.package && t.elapsed() < Duration::from_secs(5))
                .unwrap_or(false);
            acts = acts.push(btn(
                if confirming { "Tap again to uninstall".into() } else { "Uninstall".into() },
                AndroidMsg::Uninstall(a.package.clone()),
                if confirming { ButtonKind::Destructive } else { ButtonKind::Secondary },
            ));
        }
        column![head, container(acts.wrap().vertical_spacing(8)).padding(Padding { top: 0.0, right: 14.0, bottom: 12.0, left: 56.0 })]
            .into()
    }
}

/// Play Store's launcher activity (opened in the Android frame)
const PLAY_STORE: &str = "com.android.vending/.AssetBrowserActivity";
const FDROID_APK: &str = "https://f-droid.org/F-Droid.apk";

/// "pkg/.Act" and "pkg/pkg.Act" name the same activity
fn full_component(c: &str) -> String {
    match c.split_once('/') {
        Some((pkg, act)) if act.starts_with('.') => format!("{pkg}/{pkg}{act}"),
        _ => c.to_owned(),
    }
}

pub(crate) fn same_component(a: &str, b: &str) -> bool {
    full_component(a) == full_component(b)
}

/// Two components of one app ("pkg/.Main", "pkg/.Settings$Inner")
fn same_package(a: &str, b: &str) -> bool {
    a.split('/').next() == b.split('/').next()
}

fn human_size(b: u64) -> String {
    if b >= 1 << 20 { format!("{:.1} MB", b as f64 / 1048576.0) } else { format!("{} KB", (b / 1024).max(1)) }
}

/// An installed Android app (EnzServices `apps.list`)
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AndroidPkg {
    pub package: String,
    pub component: String,
    pub label: String,
    pub enabled: bool,
    pub system: bool,
    #[serde(default)]
    pub version: String,
}

/// What can bring apps (EnzServices `apps.stores`)
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct StoreState {
    #[serde(default)]
    pub play_store: bool,
    #[serde(default)]
    pub play_services: bool,
    #[serde(default)]
    pub fdroid: bool,
    #[serde(default)]
    pub aurora: bool,
    #[serde(default)]
    pub signature_spoofing: bool,
}

/// An .apk in the shared folders
#[derive(Debug, Clone)]
pub struct ApkFile {
    pub path: std::path::PathBuf,
    pub name: String,
    pub folder: &'static str,
    pub size: u64,
}

/// Settings → Android apps state
#[derive(Debug, Default)]
pub struct AndroidManage {
    pub apps: Vec<AndroidPkg>,
    pub stores: Option<StoreState>,
    pub apks: Vec<ApkFile>,
    pub loading: bool,
    pub busy: bool,
    pub selected: Option<String>,
    pub confirm_uninstall: Option<(String, Instant)>,
    /// (ok, message) of the last action
    pub status: Option<(bool, String)>,
}

/// .apk files in ~/Downloads and ~/Documents (and one folder down), newest first
fn find_apks() -> Vec<ApkFile> {
    let mut out = Vec::new();
    for (dir, folder) in [(crate::paths::in_home("Downloads"), "Downloads"), (crate::paths::in_home("Documents"), "Documents")] {
        let mut stack = vec![(std::path::PathBuf::from(dir), 0)];
        while let Some((d, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let Ok(md) = e.metadata() else { continue };
                if md.is_dir() && depth < 1 {
                    stack.push((e.path(), depth + 1));
                } else if md.is_file() && name.to_lowercase().ends_with(".apk") {
                    out.push((md.modified().ok(), ApkFile { path: e.path(), name, folder, size: md.len() }));
                }
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, a)| a).collect()
}

fn reply_result(r: Option<serde_json::Value>) -> Result<String, String> {
    match r {
        Some(v) if v.get("ok").and_then(|o| o.as_bool()) == Some(true) => Ok(v.get("output").and_then(|o| o.as_str()).unwrap_or("").to_owned()),
        Some(v) => Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("failed").to_owned()),
        None => Err("the phone side didn't answer".to_owned()),
    }
}

/// Load the page: apps, store state, .apk files (off the UI thread)
pub(crate) fn load_manage_task() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(|| {
                let t = Duration::from_secs(15);
                let apps: Vec<AndroidPkg> = bridge::service(serde_json::json!({ "op": "apps.list" }), t)
                    .and_then(|v| serde_json::from_value(v.get("apps")?.clone()).ok())
                    .unwrap_or_default();
                let stores: Option<StoreState> =
                    bridge::service(serde_json::json!({ "op": "apps.stores" }), t).and_then(|v| serde_json::from_value(v).ok());
                (apps, stores, find_apks())
            })
            .await
            .unwrap_or_default()
        },
        |(mut apps, stores, apks)| {
            apps.sort_by_key(|a: &AndroidPkg| (!a.enabled, a.label.to_lowercase()));
            Message::Android(AndroidMsg::ManageLoaded(apps, stores, apks))
        },
    )
}

/// Install an .apk from the shared folders (`pm install -r`, as root on the Android side)
fn install_task(path: std::path::PathBuf) -> Task<Message> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                let Some(android) = crate::storage_sync::to_android(&path) else {
                    return Err("only files in Downloads / Documents can be installed".to_owned());
                };
                reply_result(bridge::service(serde_json::json!({ "op": "apps.install", "path": android }), Duration::from_secs(300)))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        move |r| Message::Android(AndroidMsg::Done(format!("Installed {name}"), r)),
    )
}

/// Download a store's .apk from f-droid.org into ~/Downloads, then install it
fn install_store_task(which: &'static str) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || -> Result<String, String> {
                let curl = |args: &[&str]| -> Result<std::process::Output, String> {
                    std::process::Command::new("curl").args(["-fsSL", "--max-time", "300"]).args(args).output().map_err(|e| e.to_string())
                };
                let (url, file) = match which {
                    "fdroid" => (FDROID_APK.to_owned(), crate::paths::in_home("Downloads/F-Droid.apk").to_string_lossy().into_owned()),
                    _ => {
                        // the version F-Droid suggests now
                        let o = curl(&["https://f-droid.org/api/v1/packages/com.aurora.store"])?;
                        let v: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|_| "F-Droid didn't answer".to_owned())?;
                        let code = v.get("suggestedVersionCode").and_then(|c| c.as_u64()).ok_or("no Aurora Store version found")?;
                        (format!("https://f-droid.org/repo/com.aurora.store_{code}.apk"), crate::paths::in_home("Downloads/AuroraStore.apk").to_string_lossy().into_owned())
                    }
                };
                let o = curl(&["-o", &file, &url])?;
                if !o.status.success() {
                    let _ = std::fs::remove_file(&file);
                    return Err("download failed (no internet?)".to_owned());
                }
                let android = crate::storage_sync::to_android(std::path::Path::new(&file)).ok_or("Downloads isn't linked")?;
                reply_result(bridge::service(serde_json::json!({ "op": "apps.install", "path": android }), Duration::from_secs(300)))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        move |r| Message::Android(AndroidMsg::Done(format!("Installed {}", if which == "fdroid" { "F-Droid" } else { "Aurora Store" }), r)),
    )
}

fn package_task(op: &'static str, package: String, done: String) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                reply_result(bridge::service(serde_json::json!({ "op": op, "package": package }), Duration::from_secs(90)))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        move |r| Message::Android(AndroidMsg::Done(done.clone(), r)),
    )
}

#[derive(Debug, Clone)]
pub enum AndroidMsg {
    Loaded(Vec<bridge::AndroidAppEntry>),
    /// (component, label): show / hide the app in the shell
    Toggle(String, String),
    Back,
    Home,
    Recents,
    Close,
    /// Settings → Android apps: (apps, store state, .apk files)
    ManageLoaded(Vec<AndroidPkg>, Option<StoreState>, Vec<ApkFile>),
    /// Show / hide an app's actions
    Select(String),
    /// Open an app (component) in the Android frame
    OpenApp(String),
    SetEnabled(String, bool),
    Uninstall(String),
    InstallApk(std::path::PathBuf),
    InstallStore(&'static str),
    /// (what succeeded, result) of an install / change; reloads the page
    Done(String, Result<String, String>),
    /// A tap on an Android notification: (Android key, app name)
    NotifTap(String, String),
    /// … with the launchable apps fetched
    NotifTapWith(String, String, Vec<bridge::AndroidAppEntry>),
}
