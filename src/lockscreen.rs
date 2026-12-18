//! Lock Screen "glance" state (iOS 26 / Pixel 16 style): date over a huge clock, glass
//! notification cards at the bottom, torch + unlock circles in the corners. Swiping up (or
//! tapping) reveals the PIN pad (`view_lockscreen` in main.rs).

use super::*;

/// The "Swipe up to unlock" nudge (seconds)
const LOCK_HINT_BOUNCE: f32 = 0.6;
use iced::font::Weight;
use iced::widget::{Space, button, column, container, row, stack, text};

impl PhoneShell {
    /// A lock screen notification card (or closed stack) that follows a sideways finger and is
    /// dismissed past the threshold (the shade's swipe: `NotifSwipeStart` / `NotifSwipeEnd`); a tap
    /// is told apart on release (`NotifSwipeEnd` → `LockNotifTap` / opening the stack)
    fn lock_swipeable<'a>(&self, card: Element<'a, Message>, key: String) -> Element<'a, Message> {
        let dx = self.notif_dx(&key);
        // swiped: it follows the finger, shrinking a little as it leaves (it reads as thrown away)
        let card: Element<'a, Message> = if dx == 0.0 {
            card
        } else {
            let gone = (dx.abs() / crate::screen::w()).clamp(0.0, 1.0);
            iced::widget::float(card)
                .scale(1.0 - 0.08 * gone)
                .translate(move |_, _| Vector::new(dx, 0.0))
                .into()
        };
        // arriving (a new notification, or every card as the lock screen comes up): it drops in
        // from above while the space for it opens (the cards below glide down). The drop is drawn
        // inside the opening space (a `float` would draw over the card below it)
        let arrive = self.lock_card_arrival(&key);
        let card: Element<'a, Message> = if arrive < 1.0 {
            let e = 1.0 - (1.0 - arrive).powi(3);
            reveal::reveal(crate::fade::fade(card, 1.0, (-26.0 * (1.0 - e)).round()), e).into()
        } else {
            card
        };
        // dismissed: after sliding off, its space closes up (the cards below glide up)
        let card: Element<'a, Message> = match &self.notif_collapse {
            Some((k, t0, _)) if *k == key => {
                let t = (t0.elapsed().as_secs_f32() / NOTIF_COLLAPSE.as_secs_f32()).clamp(0.0, 1.0);
                let e = t * t * (3.0 - 2.0 * t);
                reveal::reveal(card, 1.0 - e).into()
            }
            _ => card,
        };
        iced::widget::mouse_area(card)
            .on_press(Message::NotifSwipeStart(key))
            .on_release(Message::NotifSwipeEnd)
            .into()
    }

    /// How far card `key` is into its arrival (0 → 1; 1 = settled). The first time a card is
    /// drawn it starts arriving; cards appearing together arrive 70 ms apart
    fn lock_card_arrival(&self, key: &str) -> f32 {
        let mut seen = self.lock_cards_seen.borrow_mut();
        let now = Instant::now();
        let start = match seen.get(key) {
            Some(t) => *t,
            None => {
                let batch = seen.values().filter(|t| now.saturating_duration_since(**t) < Duration::from_millis(400)).count();
                let t = now + Duration::from_millis(70 * batch as u64);
                seen.insert(key.to_owned(), t);
                t
            }
        };
        (now.saturating_duration_since(start).as_secs_f32() / LOCK_CARD_ARRIVE.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// The lock screen's glass backdrop key ([`glass`](Self::glass)'s static backdrop): the
    /// wallpaper and the theme; 0 (blurred live) while the keypad page dims it
    fn lock_backdrop_key(&self) -> u64 {
        if self.lock_pad || self.lock_pad_anim.is_some() {
            return 0;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        "lock".hash(&mut h);
        self.config.wallpaper_id.hash(&mut h);
        format!("{:?}", self.config.style).hash(&mut h);
        self.is_dark().hash(&mut h);
        h.finish() | 1
    }

    /// A lock screen card is arriving, or will as it is drawn (frames needed)
    pub(crate) fn lock_cards_arriving(&self) -> bool {
        if self.lock_cards_drawn_for.get() != self.total_notification_count() {
            return true;
        }
        let now = Instant::now();
        self.lock_cards_seen.borrow().values().any(|t| *t + LOCK_CARD_ARRIVE + Duration::from_millis(50) > now)
    }
}

/// The lock screen's card list (it scrolls when an open stack doesn't fit)
pub(crate) const LOCK_CARDS_SCROLL: &str = "lock-cards";

/// Back to the top of the lock screen's cards: as it locks and as a stack opens or closes (a
/// leftover scroll position would show an opening stack scrolled half away)
pub(crate) fn lock_cards_to_top<M: 'static>() -> Task<M> {
    iced::widget::operation::snap_to(
        iced::widget::Id::new(LOCK_CARDS_SCROLL),
        iced::widget::operation::RelativeOffset::START,
        iced::widget::operation::Animation::Instant,
    )
}

pub const LOCK_CLOCK_STYLES: [&str; 3] = ["Light", "Bold", "Stacked"];

/// Lock Screen clock colours (`lock_clock_color`); the accent's is the theme's (None)
pub const LOCK_CLOCK_COLORS: [(&str, Option<Color>); 8] = [
    ("White", Some(Color::WHITE)),
    ("Accent", None),
    ("Gold", Some(Color::from_rgb8(0xF6, 0xD3, 0x8B))),
    ("Peach", Some(Color::from_rgb8(0xFF, 0xB4, 0x9A))),
    ("Rose", Some(Color::from_rgb8(0xFF, 0xA6, 0xC9))),
    ("Lilac", Some(Color::from_rgb8(0xC9, 0xB6, 0xFF))),
    ("Sky", Some(Color::from_rgb8(0x9C, 0xD2, 0xFF))),
    ("Mint", Some(Color::from_rgb8(0xA3, 0xEE, 0xC9))),
];

impl PhoneShell {
    fn glass_clock_on(&self) -> bool {
        self.glass_on() && self.config.glass_clock
    }

    /// The face the clock is drawn in: its font key ("system" = the UI font; glass numerals need a
    /// bundled face, and take the rounded one for "system")
    pub(crate) fn lock_clock_face(&self) -> &str {
        let key = self.config.lock_clock_font.as_str();
        if self.glass_clock_on() && crate::lock_fonts::face(key).is_none() { crate::lock_fonts::ROUNDED } else { key }
    }

    /// The clock's face at `weight` (also the lock screen's date line)
    pub(crate) fn lock_clock_font(&self, weight: Weight) -> iced::Font {
        crate::lock_fonts::family_font(self.lock_clock_face(), weight)
    }

    /// The date line over the clock: the clock's face (the UI font's regular for "Default")
    pub(crate) fn lock_date_font(&self) -> iced::Font {
        let face = self.lock_clock_face();
        self.lock_clock_font(if crate::lock_fonts::face(face).is_some() { Weight::Medium } else { Weight::Normal })
    }

    fn lock_clock_color(&self, i: u8) -> Color {
        LOCK_CLOCK_COLORS.get(usize::from(i)).and_then(|(_, c)| *c).unwrap_or(self.palette().accent)
    }

    /// The Lock Screen clock in the chosen style, face and colour; `k` scales it (1.0 = lock
    /// screen, < 1 = preview / over the keypad)
    pub(crate) fn lock_clock<'a>(&self, time: &str, k: f32) -> Element<'a, Message> {
        let key = self.lock_clock_face();
        let scale = crate::lock_fonts::face(key).map_or(1.0, |f| f.clock_scale);
        let ink = self.lock_clock_color(self.config.lock_clock_color);
        let style = self.config.lock_clock_style;
        // Liquid glass numerals (iOS 26 / enzimOS login): each digit its own lens over the
        // wallpaper, plus a fill in the clock's colour at the chosen opacity (clear .. solid)
        if self.glass_clock_on() {
            let stacked = style == 2;
            let shown = if stacked {
                let (h, m) = time.split_once(':').unwrap_or((time, ""));
                format!("{h:0>2}\n{m}")
            } else {
                time.to_owned()
            };
            let weight = if style == 1 { 700 } else { 600 };
            if let Some(n) = crate::lock_fonts::numerals(&shown, key, weight) {
                let px = if stacked { 160.0 } else { 106.0 } * scale * k;
                let (w, h) = (n.width * px, n.height * px);
                let glass = enzui_widgets::adaptive_glass::enz_adaptive_glass(
                    n.silhouette,
                    enzui_widgets::adaptive_glass::AdaptiveGlass::Clear,
                )
                .width(Length::Fixed(w))
                .fallback_color(ink);
                let tint = (ink != Color::WHITE).then_some(ink);
                let fill = iced::widget::svg(n.svg)
                    .width(Length::Fixed(w))
                    .height(Length::Fixed(h))
                    .opacity(self.config.glass_clock_opacity.clamp(0.0, 1.0))
                    .style(move |_, _| iced::widget::svg::Style { color: tint });
                return stack![glass, fill].width(Length::Fixed(w)).height(Length::Fixed(h)).into();
            }
        }
        let size = |px: f32| (px * scale * k).round();
        match style {
            1 => text(time.to_owned()).size(size(100.0)).font(self.lock_clock_font(Weight::Bold)).color(ink).into(),
            2 => {
                // Pixel: hours over minutes, big and tight
                let (h, m) = time.split_once(':').unwrap_or((time, ""));
                let font = self.lock_clock_font(Weight::Semibold);
                let line = |s: &str| {
                    text(s.to_owned())
                        .size(size(128.0))
                        .font(font)
                        .line_height(iced::widget::text::LineHeight::Relative(0.92))
                        .color(ink)
                };
                column![line(&format!("{h:0>2}")), line(m)].spacing(0).align_x(Alignment::Center).into()
            }
            _ => text(time.to_owned()).size(size(104.0)).font(self.lock_clock_font(Weight::Light)).color(ink).into(),
        }
    }

    /// The Lock Screen style page's preview (pinned over the page): the clock as set, on the
    /// wallpaper, in a small phone
    pub(crate) fn lock_style_preview(&self) -> Element<'_, Message> {
        let now = home::local_now(self.utc_offset_sec());
        let time = home::fmt_time(now.hour, now.minute, self.hw.time_24h);
        let date = format!("{}, {} {}", home::WEEKDAYS_LONG[now.weekday], home::MONTHS_LONG[now.month as usize - 1], now.day);
        let soft = Color::from_rgba(1.0, 1.0, 1.0, 0.78);
        let mut inner = column![
            text(date).size(9.0).font(self.lock_date_font()).color(soft),
            self.lock_clock(&time, 0.36)
        ]
        .spacing(0)
        .align_x(Alignment::Center);
        if self.config.lock_glance {
            let cap = container(Space::new().width(Length::Fixed(64.0)).height(Length::Fixed(10.0))).style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.18))),
                border: Border { radius: 5.0.into(), ..Default::default() },
                ..Default::default()
            });
            inner = inner.push(Space::new().height(Length::Fixed(4.0))).push(cap);
        }
        let screen = stack![
            wallpapers::wallpaper_thumb_view(self.config.wallpaper_id),
            container(Space::new()).width(Length::Fill).height(Length::Fill).style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.18))),
                ..Default::default()
            }),
            container(inner.padding([14, 0])).width(Length::Fill).center_x(Length::Fill),
        ];
        container(
            container(screen)
                .width(Length::Fixed(120.0))
                .height(Length::Fixed(200.0))
                .clip(true)
                .style(|_| container::Style {
                    border: Border { color: Color::from_rgba(1.0, 1.0, 1.0, 0.22), width: 1.0, radius: 20.0.into() },
                    ..Default::default()
                }),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .into()
    }

    /// Settings → Lock Screen (from Security or Appearance; its preview pinned above): the
    /// clock's layout, font and colour, its glass, what else shows, and Lock now to see it
    pub(crate) fn view_lock_style_settings(&self) -> Element<'_, Message> {
        let p = self.palette();
        let toks = mobile_pref_row_tokens();
        let ink = p.text;
        fn card<'a>(content: Element<'a, Message>, bg: Color) -> Element<'a, Message> {
            container(content)
                .width(Length::Fill)
                .padding([14, 12])
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 18.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        }
        let bg = p.surface_elevated;

        // Layout: each style shown in the chosen face
        let style_weight = match self.config.lock_clock_style {
            1 => Weight::Bold,
            2 => Weight::Semibold,
            _ => Weight::Light,
        };
        let mut styles: Vec<(Element<'_, Message>, String, bool, Message)> = Vec::new();
        for (i, name) in LOCK_CLOCK_STYLES.iter().enumerate() {
            let preview: Element<'_, Message> = match i {
                0 => text("9:41").size(26.0).font(self.lock_clock_font(Weight::Light)).color(ink).into(),
                1 => text("9:41").size(26.0).font(self.lock_clock_font(Weight::Bold)).color(ink).into(),
                _ => text("09\n41").size(17.0).line_height(1.0).font(self.lock_clock_font(Weight::Semibold)).color(ink).into(),
            };
            styles.push((preview, (*name).to_owned(), self.config.lock_clock_style == i as u8, Message::SetLockClockStyle(i as u8)));
        }

        // Font: "12" in each face, at the chosen style's weight
        let glass = self.glass_clock_on();
        let mut fonts: Vec<(Element<'_, Message>, String, bool, Message)> = Vec::new();
        for key in crate::lock_fonts::CLOCK_FONTS {
            // with glass numerals "Default" is the rounded face (what the clock shows)
            let face = if glass && key == crate::lock_fonts::SYSTEM { crate::lock_fonts::ROUNDED } else { key };
            let scale = crate::lock_fonts::face(face).map_or(1.0, |f| f.clock_scale);
            let preview = text("12")
                .size((30.0 * scale).round())
                .font(crate::lock_fonts::family_font(face, style_weight))
                .line_height(1.0)
                .color(ink);
            fonts.push((
                preview.into(),
                crate::lock_fonts::label(key).to_owned(),
                self.config.lock_clock_font == key,
                Message::SetLockClockFont(key),
            ));
        }
        let font_note = if glass {
            "Default is the rounded face while the clock is liquid glass."
        } else {
            "Default follows your UI font (Appearance → Text & font)."
        };

        // Colour: swatches (the accent one is your theme's)
        let mut swatches = row![].spacing(0).align_y(Alignment::Center);
        for (i, _) in LOCK_CLOCK_COLORS.iter().enumerate() {
            let fill = self.lock_clock_color(i as u8);
            let sel = self.config.lock_clock_color == i as u8;
            let ring = if sel { p.accent } else { Color::TRANSPARENT };
            let dot = container(Space::new().width(Length::Fixed(26.0)).height(Length::Fixed(26.0))).style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border { color: Color::from_rgba(0.5, 0.5, 0.5, 0.35), width: 1.0, radius: 13.0.into() },
                ..Default::default()
            });
            let ringed = container(dot).padding(3).style(move |_| container::Style {
                border: Border { color: ring, width: 2.0, radius: 18.0.into() },
                ..Default::default()
            });
            swatches = swatches.push(
                button(container(ringed).center_x(Length::Fill))
                    .on_press(Message::SetLockClockColor(i as u8))
                    .padding([4, 0])
                    .width(Length::Fill)
                    .style(|_, _| button::Style { background: None, ..Default::default() }),
            );
        }
        let colour_name = LOCK_CLOCK_COLORS.get(usize::from(self.config.lock_clock_color)).map_or("White", |c| c.0);
        let face_name = crate::lock_fonts::label(&self.config.lock_clock_font);
        let clock_card = self.st_card(
            column![
                self.st_field("Font", Some(face_name.to_owned()), self.st_tiles(fonts, 4, 54.0)),
                self.st_divider(),
                self.st_field("Colour", Some(colour_name.to_owned()), swatches),
            ]
            .spacing(2),
        );

        // Glass: the clock and buttons (the material and the master switch are Appearance's)
        let c = &self.config;
        let glass_card: Element<'_, Message> = if c.liquid_glass && c.panel_glass != 0 {
            let mut col = column![
                enz_preferences_row("Glass clock")
                    .subtitle("The time as glass numerals over the wallpaper")
                    .icon("clock")
                    .tokens(toks)
                    .switch(c.glass_clock, |v| Message::SetGlassOption(GlassOpt::Clock, v))
                    .into_element(),
            ]
            .spacing(2);
            if c.glass_clock {
                col = col.push(self.st_slider(
                    "Clock opacity",
                    format!("{:.0}%", c.glass_clock_opacity * 100.0),
                    0.0..=1.0,
                    c.glass_clock_opacity,
                    Message::SetGlassClockOpacity,
                ));
            }
            col = col.push(self.st_divider()).push(
                enz_preferences_row("Glass buttons")
                    .subtitle("Torch, unlock and PIN keys")
                    .icon("circle-dot")
                    .tokens(toks)
                    .switch(c.glass_lock_buttons, |v| Message::SetGlassOption(GlassOpt::LockButtons, v))
                    .into_element(),
            );
            enz_preferences_group(col).bordered(true).into_element()
        } else {
            self.st_card(self.st_action_row(
                "sparkles",
                "Liquid glass is off",
                Some("Turn it on in Materials & glass for a glass clock and buttons".to_owned()),
                StTone::Normal,
                Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::AppearanceGlass)),
            ))
        };

        let options = enz_preferences_group(
            column![
                enz_preferences_row("Weather & battery")
                    .subtitle("Glance capsules under the clock")
                    .icon("cloud-sun")
                    .tokens(toks)
                    .switch(c.lock_glance, |_| Message::ToggleLockGlance)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Hide notification content")
                    .subtitle("Mask message text while locked")
                    .icon("eye-off")
                    .tokens(toks)
                    .switch(c.hide_lockscreen_notifs, |_| Message::ToggleHideLockscreenNotifs)
                    .into_element(),
                self.st_divider(),
                self.st_action_row("lock", "Lock now", Some("See it on the Lock Screen".to_owned()), StTone::Accent, Message::LockScreenNow),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();
        column![
            card(self.st_tiles(styles, 3, 58.0), bg),
            self.st_section("Clock"),
            clock_card,
            self.st_note(font_note),
            self.st_section("Glass"),
            glass_card,
            self.st_section("On the Lock Screen"),
            options,
        ]
        .spacing(8)
        .into()
    }

    /// The glance page's own parts: its date line, the glance row under the clock (weather,
    /// battery, alarm …; None when switched off) and the media card, notifications and unlock row
    /// (the clock is the lock screen's, `view_lockscreen`)
    pub(crate) fn lock_glance_parts(&self) -> (String, Option<Element<'_, Message>>, Element<'_, Message>) {
        let p = self.palette();
        let now = home::local_now(self.utc_offset_sec());
        let hide_content = self.config.hide_lockscreen_notifs;
        let white = Color::WHITE;
        let soft = Color::from_rgba(1.0, 1.0, 1.0, 0.78);

        let date = format!(
            "{}, {} {}",
            home::WEEKDAYS_LONG[now.weekday],
            home::MONTHS_LONG[now.month as usize - 1],
            now.day
        );
        // Glance row under the clock (iOS lock screen widgets): weather + battery capsules
        let capsule = |icon: &'static str, tint: Color, label: String| -> Element<'_, Message> {
            container(
                row![enz_icon(icon).size(15.0).tint(tint).into_element(), text(label).size(13.5).color(white)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            )
            .padding([6, 12])
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
                border: Border { color: Color::from_rgba(1.0, 1.0, 1.0, 0.18), width: 1.0, radius: 16.0.into() },
                ..Default::default()
            })
            .into()
        };
        let mut glance = row![].spacing(8).align_y(Alignment::Center);
        let (city, fahrenheit) = self
            .config
            .home_pages
            .iter()
            .flatten()
            .find_map(|it| match it {
                HomeItem::Widget(w)
                    if w.kind == WidgetKind::Weather
                        || (w.kind == WidgetKind::Stack && w.opts.stack_members().contains(&WidgetKind::Weather)) =>
                {
                    Some((home::widget_place(&w.opts).key(), w.opts.fahrenheit))
                }
                _ => None,
            })
            .unwrap_or_else(|| (home::Place::from_city(0).key(), false));
        if let Some(d) = self.weather.get(&city).filter(|d| d.fetched.is_some()) {
            let t = |c: f32| home::fmt_temp(c, fahrenheit);
            glance = glance.push(capsule(
                home::weather_icon(d.code, d.is_day),
                white,
                format!("{}  H:{} L:{}", t(d.temp_c), t(d.hi_c), t(d.lo_c)),
            ));
        }
        let bat_lbl = if self.hw.battery_charging && self.hw.battery_level >= 100 {
            "Charged".to_owned()
        } else if self.hw.battery_charging {
            format!("{}% · Charging", self.hw.battery_level)
        } else {
            format!("{}%", self.hw.battery_level)
        };
        let bat_tint = if self.hw.battery_charging {
            Color::from_rgb8(0x30, 0xD1, 0x58)
        } else if self.hw.battery_level <= 20 {
            Color::from_rgb8(0xFF, 0x45, 0x3A)
        } else {
            white
        };
        glance = glance.push(capsule(
            if self.hw.battery_charging { "battery-charging" } else { "battery-medium" },
            bat_tint,
            bat_lbl,
        ));
        // the next alarm, when it rings within 12 h (Pixel's lock screen shows the same)
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if let Some(t) = self.next_alarm_ms.filter(|t| *t > now_ms && *t - now_ms < 12 * 3_600_000) {
            let at = home::local_now(self.utc_offset_sec() + (t - now_ms) / 1000);
            glance = glance.push(capsule("alarm-clock", white, home::fmt_time(at.hour, at.minute, self.hw.time_24h)));
        }
        // a Clock timer counting down, live (Android's ongoing timer / iOS's Live Activity)
        if let Some(t) = self.timer_end_ms.filter(|t| *t > now_ms) {
            glance = glance.push(capsule("hourglass", white, countdown(t - now_ms)));
        }
        // and a running stopwatch, counting up (whole seconds, as it shows rounded down)
        if self.clock.stopwatch.since.is_some() {
            let up = self.clock.stopwatch.elapsed().as_millis() as i64 / 1000 * 1000;
            glance = glance.push(capsule("timer", white, countdown(up)));
        }
        let glance: Option<Element<'_, Message>> = self.config.lock_glance.then(|| glance.into());

        self.lock_cards_drawn_for.set(self.total_notification_count());
        // Under the cards there is only the wallpaper and the scrims (until the keypad dims it):
        // the renderer blurs that once and reuses it while the cards arrive, scroll or open,
        // instead of a fresh blur per card per frame
        self.static_glass.set(self.lock_backdrop_key());
        // Glass notification stack (newest first, up to 3)
        let mut items: Vec<(String, &'static str, String, String, String, String)> = Vec::new();
        let mut android_icons: std::collections::HashMap<String, std::path::PathBuf> = Default::default();
        // (only what belongs on the lock screen: not silent ones, muted apps, or apps kept off
        // it; notif_prefs.rs)
        for n in self.linux_notifications.iter().filter(|n| self.notif_on_lock_linux(n)) {
            let (mut app, icon) = notifications::humanize_app_with_icon(&n.app_name, &n.app_icon);
            if let Some(a) = self.app_for_notification(&n.app_name) {
                app = a.name.clone();
            }
            items.push((app.to_string(), icon, n.summary.clone(), n.body.clone(), notifications::format_relative_time(n.timestamp_secs), format!("l:{}", n.id)));
        }
        for n in self.hw.notifications.iter().filter(|n| self.notif_on_lock_android(n)) {
            let key = n.shell_key();
            if self.dismissed_android_notifs.contains(&key) {
                continue;
            }
            let (app, icon) = notifications::humanize_app(&n.app);
            // the Android app's own icon (exported by the compositor), by package
            if let Some(path) = n
                .key
                .split('|')
                .nth(1)
                .map(|pkg| std::path::PathBuf::from(format!("/androidcache/android-icons/{pkg}.png")))
                .filter(|path| path.is_file())
            {
                android_icons.insert(app.to_string(), path);
            }
            let when = if n.when > 0 { notifications::format_relative_time(n.when) } else { String::new() };
            items.push((app.to_string(), icon, n.title.clone(), n.text.clone(), when, key));
        }
        // (what the lock screen has to show: "+N more" counts these, not the ones kept off it)
        let lock_total = items.len();
        // Group by app (iOS lock screen stacks): newest of each app on top, count + slivers;
        // tapping a stack opens it in place
        let mut groups: Vec<(String, Vec<(&'static str, String, String, String, String)>)> = Vec::new();
        for (app, icon, title, body, when, key) in items {
            match groups.iter_mut().find(|g| g.0 == app).filter(|_| self.config.notif_group) {
                Some(g) => g.1.push((icon, title, body, when, key)),
                None => groups.push((app, vec![(icon, title, body, when, key)])),
            }
        }
        if !self.config.lock_show_notifs {
            groups.clear();
        }
        // `ghost`: the same glass card with its content invisible — a card behind a closed stack
        // (same height as the front one, whatever its text)
        let card = |app: &str, icon: &'static str, title: String, body: String, when: String, count: usize, ghost: bool, tap: Option<String>| -> Element<'_, Message> {
            let (white, soft) = if ghost { (Color::TRANSPARENT, Color::TRANSPARENT) } else { (white, soft) };
            let app_name = app.to_owned();
            let header = if count > 1 { format!("{app} · {count}") } else { app.to_owned() };
            let mut texts = column![
                row![
                    text(header).size(12.0).color(soft),
                    Space::new().width(Length::Fill),
                    text(when).size(11.5).color(soft),
                ],
                text(if hide_content { "Notification".to_owned() } else { title }).size(14.5).color(white),
            ]
            .spacing(1)
            .width(Length::Fill);
            if !hide_content && !body.trim().is_empty() {
                texts = texts.push(text(body).size(13.0).color(soft));
            }
            // (padded content: no mask, which would cost a render pass per card per frame)
            let glass = self.glass_unclipped(container(
                row![
                    // its app's own icon (the shell's built-ins too), else its glyph on a quiet tile
                    // (the mapping first: a name alone can match e.g. some other "Messages" desktop entry)
                    match self.notif_icon_app(&app_name).or_else(|| self.all_apps.iter().find(|a| a.name == app_name)) {
                        _ if ghost => Space::new().width(Length::Fixed(34.0)).height(Length::Fixed(34.0)).into(),
                        Some(a) => self.render_app_badge(a, 34.0, false),
                        None if android_icons.contains_key(&app_name) => iced::widget::image(
                            iced::widget::image::Handle::from_path(android_icons[&app_name].clone()),
                        )
                        .width(Length::Fixed(34.0))
                        .height(Length::Fixed(34.0))
                        .into(),
                        None => Self::notif_glyph_tile(icon, 34.0, Color::WHITE),
                    },
                    texts,
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding([11, 14])
            .width(Length::Fill), [22.0; 4], Length::Fill);
            // a tap opens it once the phone is unlocked (keypad first); a sideways swipe dismisses
            // it, as in the notification shade (taps are told from swipes on release)
            match tap {
                Some(key) => self.lock_swipeable(glass, key),
                None => glass,
            }
        };
        // An open stack takes the space of the others (it would push the unlock row off screen)
        if let Some(i) = groups.iter().position(|(a, l)| l.len() > 1 && self.expanded_notif_groups.contains(a)) {
            let g = groups.remove(i);
            groups = vec![g];
        }
        let mut cards = column![].spacing(8).width(Length::Fill);
        let shown_groups = groups.len().min(3);
        let mut shown = 0usize;
        for (app, list) in groups.into_iter().take(3) {
            let n = list.len();
            let open = n > 1 && self.expanded_notif_groups.contains(&app);
            shown += if open { n.min(4) } else { n };
            if open {
                // Open stack: a "Show less" header, then its cards (newest first, up to 4)
                let t = self.notif_group_progress(&app);
                let pill = button(text("Show less").size(12.5).color(white))
                    .on_press(Message::ToggleNotifGroup(app.clone()))
                    .padding([5, 12])
                    .style(|_, st| button::Style {
                        background: Some(Background::Color(Color::from_rgba(
                            1.0,
                            1.0,
                            1.0,
                            if matches!(st, button::Status::Pressed) { 0.3 } else { 0.18 },
                        ))),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                let header: Element<'_, Message> = column![
                    row![text(app.clone()).size(15.0).color(white), Space::new().width(Length::Fill), pill]
                        .align_y(Alignment::Center)
                        .padding([0, 4]),
                    Space::new().height(Length::Fixed(8.0)),
                ]
                .into();
                let mut it = list.into_iter().take(4);
                let (icon, title, body, when, key) = it.next().expect("group has items");
                let first = card(&app, icon, title, body, when, 1, false, Some(key));
                let mut rest = column![].spacing(8).width(Length::Fill);
                for (icon, title, body, when, key) in it {
                    rest = rest.push(card(&app, icon, title, body, when, 1, false, Some(key)));
                }
                let rest: Element<'_, Message> =
                    column![Space::new().height(Length::Fixed(8.0)), rest].into();
                cards = cards.push(if t >= 1.0 {
                    column![header, first, rest]
                } else {
                    column![reveal::reveal(header, t), first, reveal::reveal(rest, t)]
                });
                continue;
            }
            let mut it = list.into_iter();
            let (icon, title, body, when, key) = it.next().expect("group has items");
            if n > 1 {
                // (a closed stack opens on a tap, it doesn't open its app)
                let top = card(&app, icon, title.clone(), body.clone(), when.clone(), n, false, None);
                // the cards behind: real glass cards (empty), narrower and lower, under the front one
                let behind = (0..(n - 1).min(2))
                    .map(|_| card(&app, icon, title.clone(), body.clone(), when.clone(), n, true, None))
                    .collect();
                let stackcol = stacked_cards(top, behind);
                // A tap opens the stack (not the unlock pad); a sideways swipe clears the whole
                // stack (the shade's stack key: "grp:<app>\u{1e}<keys>")
                let keys: Vec<String> = std::iter::once(key).chain(it.map(|(_, _, _, _, k)| k)).collect();
                let group_key = format!("grp:{}\u{1e}{}", app, keys.join("\u{1f}"));
                cards = cards.push(self.lock_swipeable(stackcol.into(), group_key));
            } else {
                cards = cards.push(card(&app, icon, title, body, when, n, false, Some(key)));
            }
        }
        let total = if self.config.lock_show_notifs { lock_total } else { 0 };
        if total > shown && shown_groups > 0 {
            cards = cards.push(
                container(text(format!("+{} more", total - shown)).size(12.5).color(soft))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            );
        }

        // Corner circles: torch (left), unlock / fingerprint (right)
        let glass_buttons = self.glass_lock_buttons();
        let circle = |icon: &'static str, on: bool, msg: Message| -> Element<'_, Message> {
            let bg = if on { Color::WHITE } else { Color::from_rgba(1.0, 1.0, 1.0, 0.16) };
            let ink = if on { Color::BLACK } else { Color::WHITE };
            let rim = Color::from_rgba(1.0, 1.0, 1.0, 0.25);
            if glass_buttons && !on {
                // clear glass circle; a press tints what the lens shows
                return button(self.glass_circle(
                    container(enz_icon(icon).size(20.0).tint(ink).into_element())
                        .width(Length::Fixed(52.0))
                        .height(Length::Fixed(52.0))
                        .center_x(Length::Fixed(52.0))
                        .center_y(Length::Fixed(52.0)),
                    52.0,
                ))
                .on_press(msg)
                .padding(0)
                .style(move |_, st| button::Style {
                    background: matches!(st, button::Status::Pressed)
                        .then(|| Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.30))),
                    border: Border { radius: 26.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into();
            }
            button(
                container(enz_icon(icon).size(20.0).tint(ink).into_element())
                    .width(Length::Fixed(52.0))
                    .height(Length::Fixed(52.0))
                    .center_x(Length::Fixed(52.0))
                    .center_y(Length::Fixed(52.0)),
            )
            .on_press(msg)
            .padding(0)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(match st {
                    button::Status::Pressed => Color { a: (bg.a + 0.2).min(1.0), ..bg },
                    _ => bg,
                })),
                border: Border { color: rim, width: 1.0, radius: 26.0.into() },
                ..Default::default()
            })
            .into()
        };
        let bio_ready = self.config.fingerprint_unlock && self.hw.biometric_available;
        let bottom = row![
            circle("flashlight", self.hw.flashlight_on, Message::ToggleFlashlight),
            Space::new().width(Length::Fill),
            {
                let hint = column![
                    enz_icon("chevron-up").size(16.0).tint(soft).into_element(),
                    text("Swipe up to unlock").size(13.0).color(soft),
                ]
                .spacing(2)
                .align_x(Alignment::Center);
                // nudged by a tap (no PIN: a tap doesn't unlock): two quick hops up
                let t = self.lock_hint_at.map_or(1.0, |t0| (t0.elapsed().as_secs_f32() / LOCK_HINT_BOUNCE).min(1.0));
                let dy = if t < 1.0 { -12.0 * (std::f32::consts::PI * 2.0 * t).sin().abs() * (1.0 - t) } else { 0.0 };
                Element::from(crate::fade::fade(hint, 1.0, dy.round()))
            },
            Space::new().width(Length::Fill),
            circle(
                if bio_ready { "shield-check" } else { "lock" },
                false,
                // (no PIN: it nudges the hint too, it doesn't unlock)
                Message::LockHint,
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);

        // Now Playing (iOS lock screen media card) when a player is active
        let media: Element<'_, Message> = match &self.now_playing {
            Some(np) if !np.title.is_empty() => {
                let accent = p.accent;
                let ctl = |icon: &'static str, filled: bool, cmd: music::MediaCmd| -> Element<'_, Message> {
                    let d = if filled { 46.0 } else { 40.0 };
                    button(
                        container(enz_icon(icon).size(d * 0.45).tint(Color::WHITE).into_element())
                            .width(Length::Fixed(d))
                            .height(Length::Fixed(d))
                            .center_x(Length::Fixed(d))
                            .center_y(Length::Fixed(d)),
                    )
                    .on_press(Message::MediaControl(cmd))
                    .padding(0)
                    .style(move |_, st| button::Style {
                        background: Some(Background::Color(if filled {
                            accent
                        } else if matches!(st, button::Status::Pressed) {
                            Color::from_rgba(1.0, 1.0, 1.0, 0.2)
                        } else {
                            Color::TRANSPARENT
                        })),
                        border: Border { radius: (d / 2.0).into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
                };
                self.glass(container(
                    row![
                        column![
                            crate::control_center_view::media_line(np.title.clone(), 15.0, white, true),
                            crate::control_center_view::media_line(
                                crate::control_center_view::media_subtitle(np),
                                13.0,
                                soft,
                                false,
                            ),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        ctl("skip-back", false, music::MediaCmd::Previous),
                        ctl(if np.playing { "pause" } else { "play" }, true, music::MediaCmd::PlayPause),
                        ctl("skip-forward", false, music::MediaCmd::Next),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([12, 14])
                .width(Length::Fill), [22.0; 4], Length::Fill)
            }
            _ => Space::new().height(Length::Fixed(0.0)).into(),
        };

        self.static_glass.set(0);
        // The media card and notifications take the space left above the unlock row, at its
        // bottom; what doesn't fit (an open stack of long notices) scrolls there instead of
        // pushing the unlock row off the screen
        let cards = mobile_scroll(column![media, Space::new().height(Length::Fixed(8.0)), cards].width(Length::Fill))
            .id(iced::widget::Id::new(LOCK_CARDS_SCROLL))
            .height(Length::Shrink);
        // a sensor under the screen keeps the cards above its mark (it sits between them and the
        // unlock row, as on Android)
        let row_top = crate::screen::h() - (NAV_BAR_H + 6.0) - 52.0;
        let gap = self
            .udfps()
            .filter(|_| bio_ready)
            .map_or(16.0, |u| (row_top - (u.cy - u.r - 18.0)).clamp(16.0, crate::screen::h() * 0.4));
        let body = column![
            container(cards).width(Length::Fill).height(Length::Fill).align_bottom(Length::Fill),
            Space::new().height(Length::Fixed(gap)),
            bottom,
            Space::new().height(Length::Fixed(NAV_BAR_H + 6.0)),
        ]
        .width(Length::Fill)
        .height(Length::Fill);
        (date, glance, body.into())
    }
}

/// A closed notification stack (iOS): the cards behind are real cards of the same glass, narrower and
/// lower, drawn first so only their rounded bottoms peek out under the front card. `behind`: the
/// cards behind, nearest first.
pub(crate) fn stacked_cards<'a>(front: Element<'a, Message>, behind: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let depth = behind.len();
    let mut layers: Vec<Element<'a, Message>> = Vec::new();
    // deepest first: it sets the stack's size (its card + the drop)
    for (k, back) in behind.into_iter().enumerate().rev() {
        let level = (k + 1) as f32;
        layers.push(
            container(back)
                .padding(Padding {
                    top: 8.0 * level,
                    bottom: 8.0 * (depth as f32 - level),
                    left: 10.0 * level,
                    right: 10.0 * level,
                })
                .width(Length::Fill)
                .into(),
        );
    }
    layers.push(container(front).padding(Padding { bottom: 8.0 * depth as f32, ..Padding::ZERO }).width(Length::Fill).into());
    iced::widget::Stack::with_children(layers).width(Length::Fill).into()
}

/// Dev only: one unlocked start. `tools/dev/wake.sh` creates `/tmp/enzimos-dev-unlock` (as root, in the
/// chroot) right before it restarts the shell; the shell removes it at once and honours it only if it
/// is under a minute old, so a crash or a later restart still starts locked.
pub(crate) fn dev_unlock_marker() -> bool {
    let path = std::path::Path::new("/tmp/enzimos-dev-unlock");
    let fresh = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(60));
    let _ = std::fs::remove_file(path);
    if fresh {
        log::warn!("dev unlock marker: starting unlocked (one time)");
    }
    fresh
}

/// Time left on a timer, rounded up like a timer shows it: `4:05`, `1:02:03`
pub(crate) fn countdown(left_ms: i64) -> String {
    let s = (left_ms.max(0) + 999) / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod countdown_tests {
    #[test]
    fn rounds_up_and_drops_empty_hours() {
        use super::countdown;
        assert_eq!(countdown(245_000), "4:05");
        assert_eq!(countdown(244_001), "4:05");
        assert_eq!(countdown(3_723_000), "1:02:03");
        assert_eq!(countdown(0), "0:00");
    }
}
