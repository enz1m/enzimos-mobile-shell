//! The Lock Screen window

use super::*;
use iced::widget::column;

/// How long the keypad takes to open / close
pub(crate) const LOCK_PAD_ANIM: Duration = Duration::from_millis(340);

/// `part` at the bottom of the space it is given
fn bottom<'a>(part: Element<'a, Message>) -> Element<'a, Message> {
    column![Space::new().height(Length::Fill), part].width(Length::Fill).height(Length::Fill).into()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl PhoneShell {
    /// Ask Android whether the emergency keypad's number is an emergency number (off the UI thread)
    fn lock_emergency_check(&mut self) -> Task<Message> {
        self.lock_emergency_ok = false;
        let Some(n) = self.lock_emergency.clone().filter(|n| !n.is_empty()) else { return Task::none() };
        Task::perform(
            async move {
                let q = n.clone();
                let ok = tokio::task::spawn_blocking(move || {
                    bridge::service(serde_json::json!({ "op": "calls.is_emergency", "number": q }), Duration::from_secs(3))
                })
                .await
                .ok()
                .flatten()
                .and_then(|v| v.get("emergency").and_then(|e| e.as_bool()))
                .unwrap_or(false);
                (n, ok)
            },
            |(n, ok)| Message::LockEmergencyChecked(n, ok),
        )
    }

    /// The lock screen's emergency keypad: an emergency number only, without unlocking
    fn view_lock_emergency(&self) -> Element<'_, Message> {
        const K: f32 = 58.0;
        let p = self.palette();
        let number = self.lock_emergency.clone().unwrap_or_default();
        let key_bg = Color { a: 0.72, ..p.surface };
        let key_pressed = p.accent_soft;
        let key_fg = p.text;
        let key = |d: &'static str| -> Element<'_, Message> {
            button(
                container(text(d).size(22.0).color(key_fg))
                    .width(Length::Fixed(K))
                    .height(Length::Fixed(K))
                    .center_x(Length::Fixed(K))
                    .center_y(Length::Fixed(K)),
            )
            .on_press(Message::LockEmergencyDigit(d))
            .padding(0)
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Pressed => key_pressed,
                    _ => key_bg,
                })),
                border: Border { color: Color::from_rgba(1.0, 1.0, 1.0, 0.10), width: 1.0, radius: (K / 2.0).into() },
                ..Default::default()
            })
            .into()
        };
        let red = Color::from_rgb8(0xE5, 0x39, 0x35);
        let ok = self.lock_emergency_ok;
        let call = button(
            container(enz_icon("phone").size(26.0).tint(Color::WHITE).into_element())
                .width(Length::Fixed(K))
                .height(Length::Fixed(K))
                .center_x(Length::Fixed(K))
                .center_y(Length::Fixed(K)),
        )
        .on_press_maybe(ok.then_some(Message::LockEmergencyCall))
        .padding(0)
        .style(move |_, _| button::Style {
            background: Some(Background::Color(if ok { red } else { Color { a: 0.35, ..red } })),
            border: Border { radius: (K / 2.0).into(), ..Default::default() },
            ..Default::default()
        });
        let del = button(
            container(enz_icon("delete").size(20.0).tint(p.text_muted).into_element())
                .width(Length::Fixed(K))
                .height(Length::Fixed(K))
                .center_x(Length::Fixed(K))
                .center_y(Length::Fixed(K)),
        )
        .on_press(Message::LockEmergencyDelete)
        .padding(0)
        .style(|_, _| button::Style::default());
        let hint = if number.is_empty() {
            "Emergency call"
        } else if ok {
            "Emergency number"
        } else {
            "Emergency numbers only"
        };
        // the Medical ID, when the owner shares it here
        let medical: Element<'_, Message> = if self.config.medical_id.on_lock && !self.config.medical_id.is_empty() {
            button(
                row![enz_icon("heart-pulse").size(14.0).tint(red).into_element(), text("Medical ID").size(13.5).color(Color::WHITE)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            )
            .on_press(Message::Medical(crate::medical_id::MedicalMsg::ShowOnLock(true)))
            .padding([5, 12])
            .style(|_, _| button::Style {
                background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
                border: Border { radius: 14.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        } else {
            Space::new().height(Length::Fixed(0.0)).into()
        };
        column![
            medical,
            text(if number.is_empty() { " ".to_owned() } else { number }).size(30.0).color(Color::WHITE),
            text(hint).size(12.0).color(if ok || self.lock_emergency.as_ref().is_some_and(|n| n.is_empty()) { red } else { p.text_muted }),
            Space::new().height(Length::Fixed(4.0)),
            row![key("1"), key("2"), key("3")].spacing(18),
            row![key("4"), key("5"), key("6")].spacing(18),
            row![key("7"), key("8"), key("9")].spacing(18),
            row![key("*"), key("0"), key("#")].spacing(18),
            row![
                // (back to the PIN pad; the screen's own Cancel closes both)
                button(container(text("Back").size(14.0).color(Color::WHITE)).width(Length::Fixed(K)).center_x(Length::Fixed(K)))
                    .on_press(Message::LockEmergency(false))
                    .padding([6, 0])
                    .style(|_, _| button::Style::default()),
                call,
                del
            ]
            .spacing(18)
            .align_y(Alignment::Center),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .into()
    }

    /// Start the keypad opening (`open`) or closing from wherever it is now
    pub(crate) fn animate_lock_pad(&mut self, open: bool) {
        self.lock_pad_anim = if self.config.reduce_motion {
            None
        } else {
            Some((self.lock_pad_progress(), if open { 1.0 } else { 0.0 }, Instant::now()))
        };
    }

    /// 0 = the glance page, 1 = the keypad; in between while it opens / closes (decelerating:
    /// it moves at once on the tap and settles gently)
    pub(crate) fn lock_pad_progress(&self) -> f32 {
        match self.lock_pad_anim {
            Some((from, to, t0)) => {
                let x = (t0.elapsed().as_secs_f32() / LOCK_PAD_ANIM.as_secs_f32()).min(1.0);
                let e = 1.0 - (1.0 - x).powi(3);
                lerp(from, to, e)
            }
            None if self.lock_pad => 1.0,
            None => 0.0,
        }
    }

    /// The clock's scale over the keypad, by style: each keeps its look, shrunk to fit above the
    /// keypad (one line ~62 px; Stacked stays two lines)
    fn lock_clock_pad_k(&self) -> f32 {
        let stacked = self.config.lock_clock_style == 2;
        if self.glass_on() && self.config.glass_clock {
            if stacked { 0.5 } else { 0.6 }
        } else {
            match self.config.lock_clock_style {
                1 => 0.62,
                2 => 0.44,
                _ => 0.6,
            }
        }
    }

    /// The Lock Screen: the glance page (date, big clock, notifications) and the keypad page are
    /// one view, `lock_pad_progress` between them: the clock shrinks and rises into place in its
    /// own style, the lock badge appears over the date, and the glance page's cards slip down and
    /// fade as the keypad rises in (and back on Cancel)
    pub(crate) fn view_lockscreen(&self) -> Element<'_, Message> {
        let t = self.lock_pad_progress();
        let top_inset = self.status_bar_h();
        let (date, glance_row, glance_body) = self.lock_glance_parts();
        let (charging, pad_body) = if t > 0.0 { self.lock_pad_parts() } else { (None, Space::new().into()) };
        let time = current_time_and_date(self.utc_offset_sec(), self.hw.time_24h).0;
        let soft = Color::from_rgba(1.0, 1.0, 1.0, 0.78);

        let badge = container(enz_icon("lock").size(16.0).tint(Color::WHITE).into_element())
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0))
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
                border: Border { radius: 17.0.into(), ..Default::default() },
                ..Default::default()
            });
        let mut header = column![
            crate::reveal::reveal(column![badge, Space::new().height(Length::Fixed(8.0))].align_x(Alignment::Center), t),
            text(date)
                .size(lerp(19.0, 15.0, t).round())
                .font(self.lock_date_font())
                .color(soft),
            self.lock_clock(&time, lerp(1.0, self.lock_clock_pad_k(), t)),
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill);
        if let Some(row) = glance_row {
            header = header.push(crate::reveal::reveal(column![Space::new().height(Length::Fixed(4.0)), row].align_x(Alignment::Center), 1.0 - t));
        }
        if let Some(c) = charging {
            header = header.push(crate::reveal::reveal(column![Space::new().height(Length::Fixed(6.0)), c].align_x(Alignment::Center), t));
        }
        // the glance page goes first and quickly; the keypad follows it in
        let out = (1.0 - t * 1.8).max(0.0);
        let into = ((t - 0.3) / 0.7).clamp(0.0, 1.0);
        let body = stack![
            // (the glance page fills the space itself, its cards at the bottom)
            Element::from(crate::fade::fade(glance_body, out, (56.0 * t).round())),
            bottom(crate::fade::fade(pad_body, into, (48.0 * (1.0 - into)).round()).into()),
        ]
        .width(Length::Fill)
        .height(Length::Fill);
        let content = column![
            Space::new().height(Length::Fixed(top_inset + lerp(18.0, 10.0, t).round())),
            header,
            body,
        ]
        .padding([0, 16])
        .width(Length::Fill)
        .height(Length::Fill);
        // a tap on the glance page opens the keypad
        let content: Element<'_, Message> =
            if self.lock_pad { content.into() } else { iced::widget::mouse_area(content).on_release(Message::LockTap).into() };
        stack![
            wallpapers::wallpaper_view(self.config.wallpaper_id),
            // subtle top/bottom scrims so white text reads on any wallpaper
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Gradient(Gradient::Linear(
                        Linear::new(Radians(std::f32::consts::PI))
                            .add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, 0.28))
                            .add_stop(0.45, Color::from_rgba(0.0, 0.0, 0.0, 0.0))
                            .add_stop(1.0, Color::from_rgba(0.0, 0.0, 0.0, 0.32)),
                    ))),
                    ..Default::default()
                }),
            // the keypad page dims the wallpaper
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.38 * t))),
                    ..Default::default()
                }),
            content,
            self.lock_sensor_mark(t),
        ]
        .into()
    }

    /// A sensor under the screen: its mark on it while a finger can unlock (Android's lock
    /// screen shows the same), fading as the keypad comes up. A touch on it goes to Android, which
    /// reads the sensor only while it knows a finger is there
    fn lock_sensor_mark(&self, pad: f32) -> Element<'_, Message> {
        let bio_ready = self.config.fingerprint_unlock && self.hw.biometric_available && !self.hw.android_user_locked;
        let Some(u) = self.udfps().filter(|_| bio_ready && pad < 0.5) else {
            return Space::new().into();
        };
        let a = 1.0 - pad * 2.0;
        self.udfps_mark(
            u,
            0.0,
            crate::fingerprints_view::UdfpsMark {
                r: u.r,
                value: 0.0,
                pulse: None,
                breathe: None,
                ring: None,
                disc: Color::from_rgba(0.0, 0.0, 0.0, 0.28 * a),
                print: (Color::from_rgba(1.0, 1.0, 1.0, 0.92 * a), Color::from_rgba(1.0, 1.0, 1.0, 0.92 * a)),
                lit: u.light && self.fp.touching,
            },
        )
    }

    /// The keypad page's own parts: the charging capsule under the clock (if charging) and the
    /// PIN dots, keypad and footer (the date and clock are the lock screen's, `view_lockscreen`)
    fn lock_pad_parts(&self) -> (Option<Element<'_, Message>>, Element<'_, Message>) {
        let p = self.palette();
        // after a reboot: Android's PIN (any length, Enter key), fingerprint not yet
        let android_locked = self.hw.android_user_locked;
        let has_pin = self.config.lock_pin_hash.is_some() || android_locked;
        let bio_ready = self.config.fingerprint_unlock && self.hw.biometric_available && !android_locked;
        let mut charging: Option<Element<'_, Message>> = None;
        if self.hw.battery_charging {
            let chg_lbl = if self.hw.battery_level >= 100 {
                "100% Charged".to_owned()
            } else {
                format!("{}% Charging", self.hw.battery_level)
            };
            // Same glass capsule as the lock screen's glance row
            charging = Some(
                container(
                    row![
                        enz_icon("battery-charging").size(14.0).tint(Color::from_rgb8(0x30, 0xD1, 0x58)).into_element(),
                        text(if self.hw.battery_level >= 100 { "Charged".to_owned() } else { chg_lbl }).size(13.0).color(Color::WHITE),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 12])
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
                    border: Border { color: Color::from_rgba(1.0, 1.0, 1.0, 0.18), width: 1.0, radius: 15.0.into() },
                    ..Default::default()
                })
                .into(),
            );
        }

        let unlock_section: Element<'_, Message> = if self.lock_medical {
            self.view_lock_medical()
        } else if self.lock_emergency.is_some() {
            self.view_lock_emergency()
        } else if has_pin {
            // one dot per digit of the PIN (4–16; after a restart Android's, its length unknown);
            // a long PIN's dots are smaller and closer, so 16 still fit across
            let n_dots = if android_locked { self.lock_pin_input.len().max(4) } else { crate::pin_sync::pin_len(&self.config) };
            let (dot, gap) = if n_dots > 8 { (9.0, 7.0) } else { (12.0, 14.0) };
            let mut dots = row![].spacing(gap).align_y(Alignment::Center);
            for i in 0..n_dots {
                let filled = i < self.lock_pin_input.len();
                let dot_bg = if filled {
                    p.accent
                } else {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.22)
                };
                dots = dots.push(
                    container(Space::new())
                        .width(Length::Fixed(dot))
                        .height(Length::Fixed(dot))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(dot_bg)),
                            border: Border {
                                radius: (dot / 2.0).into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                );
            }

            let key_bg = Color { a: 0.72, ..p.surface };
            let key_pressed = p.accent_soft;
            let key_fg = p.text;
            let glass_keys = self.glass_lock_buttons();
            let digit_key = |d: &'static str| -> Element<'_, Message> {
                if glass_keys {
                    return button(self.glass_circle(
                        container(text(d).size(24.0).color(Color::WHITE))
                            .width(Length::Fixed(64.0))
                            .height(Length::Fixed(64.0))
                            .center_x(Length::Fixed(64.0))
                            .center_y(Length::Fixed(64.0)),
                        64.0,
                    ))
                    .on_press(Message::LockPinDigit(d))
                    .padding(0)
                    .style(move |_, status| button::Style {
                        background: matches!(status, button::Status::Pressed)
                            .then(|| Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.32))),
                        border: Border { radius: 32.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into();
                }
                button(
                    container(text(d).size(22.0).color(key_fg))
                        .width(Length::Fixed(64.0))
                        .height(Length::Fixed(64.0))
                        .center_x(Length::Fixed(64.0))
                        .center_y(Length::Fixed(64.0)),
                )
                .on_press(Message::LockPinDigit(d))
                .padding(0)
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(match status {
                        button::Status::Pressed => key_pressed,
                        _ => key_bg,
                    })),
                    border: Border {
                        color: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
                        width: 1.0,
                        radius: 32.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            };

            let bio_key: Element<'_, Message> = if android_locked {
                let accent_soft = p.accent_soft;
                let accent = p.accent;
                button(
                    container(enz_icon("check").size(24.0).tint(accent).into_element())
                        .width(Length::Fixed(64.0))
                        .height(Length::Fixed(64.0))
                        .center_x(Length::Fixed(64.0))
                        .center_y(Length::Fixed(64.0)),
                )
                .on_press_maybe((self.lock_pin_input.len() >= 4 && !self.android_unlock_pending).then_some(Message::LockPinEnter))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(accent_soft)),
                    border: Border {
                        color: Color { a: 0.35, ..accent },
                        width: 1.0,
                        radius: 32.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            } else if bio_ready {
                let accent_soft = p.accent_soft;
                let accent = p.accent;
                button(
                    container(enz_icon("shield-check").size(24.0).tint(accent).into_element())
                        .width(Length::Fixed(64.0))
                        .height(Length::Fixed(64.0))
                        .center_x(Length::Fixed(64.0))
                        .center_y(Length::Fixed(64.0)),
                )
                .on_press(Message::TriggerBiometricAuth)
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(accent_soft)),
                    border: Border {
                        color: Color { a: 0.35, ..accent },
                        width: 1.0,
                        radius: 32.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            } else {
                Space::new().width(Length::Fixed(64.0)).height(Length::Fixed(64.0)).into()
            };

            let del_key = button(
                container(enz_icon("delete").size(20.0).tint(p.text_muted).into_element())
                    .width(Length::Fixed(64.0))
                    .height(Length::Fixed(64.0))
                    .center_x(Length::Fixed(64.0))
                    .center_y(Length::Fixed(64.0)),
            )
            .on_press(Message::LockPinBackspace)
            .padding(0)
            .style(move |_, status| button::Style {
                background: match status {
                    button::Status::Pressed => Some(Background::Color(key_pressed)),
                    _ => None,
                },
                border: Border {
                    radius: 32.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });

            let status_line: Element<'_, Message> = if let Some(until) = self.lockout_until {
                let rem = until.saturating_duration_since(Instant::now()).as_secs() + 1;
                text(format!("Too many attempts — wait {rem}s"))
                    .size(12.0)
                    .color(p.danger)
                    .into()
            } else if let Some(ref err) = self.lock_error {
                text(err).size(12.0).color(p.danger).into()
            } else if self.android_unlock_pending {
                text("Unlocking…").size(12.0).color(p.text_muted).into()
            } else if android_locked {
                text("Enter your PIN to unlock after restart").size(12.0).color(p.text_muted).into()
            } else if bio_ready {
                text("Touch fingerprint sensor or enter PIN")
                    .size(12.0)
                    .color(p.text_muted)
                    .into()
            } else {
                text("Enter PIN").size(12.0).color(p.text_muted).into()
            };

            column![
                dots,
                status_line,
                Space::new().height(Length::Fixed(4.0)),
                row![digit_key("1"), digit_key("2"), digit_key("3")].spacing(18),
                row![digit_key("4"), digit_key("5"), digit_key("6")].spacing(18),
                row![digit_key("7"), digit_key("8"), digit_key("9")].spacing(18),
                row![bio_key, digit_key("0"), del_key].spacing(18),
                // a call for help without the PIN (every phone has one)
                button(text("Emergency").size(14.0).color(Color::WHITE))
                    .on_press(Message::LockEmergency(true))
                    .padding([6, 14])
                    .style(|_, _| button::Style::default()),
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .into()
        } else {
            let mut actions = column![].spacing(12).align_x(Alignment::Center);
            if bio_ready {
                let accent = p.accent;
                let accent_soft = p.accent_soft;
                actions = actions.push(
                    button(
                        container(enz_icon("shield-check").size(28.0).tint(accent).into_element())
                            .width(Length::Fixed(60.0))
                            .height(Length::Fixed(60.0))
                            .center_x(Length::Fixed(60.0))
                            .center_y(Length::Fixed(60.0)),
                    )
                    .on_press(Message::TriggerBiometricAuth)
                    .padding(0)
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(accent_soft)),
                        border: Border {
                            color: Color { a: 0.35, ..accent },
                            width: 1.0,
                            radius: 30.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            }
            actions = actions.push(
                enz_button("Unlock", Message::UnlockScreen)
                    .kind(ButtonKind::Primary)
                    .icon("unlock")
                    .into_element(),
            );
            actions = actions.push(
                text("Swipe up or tap Unlock")
                    .size(11.5)
                    .color(p.text_muted),
            );
            actions.into()
        };

        // Bottom-left Flashlight quick toggle (usable without unlocking)
        let torch_on = self.hw.flashlight_on;
        let torch_bg = if torch_on {
            p.accent_soft
        } else {
            Color::from_rgba(1.0, 1.0, 1.0, 0.12)
        };
        let torch_ink = if torch_on { p.accent } else { p.text };
        let torch_face: Element<'_, Message> = {
            let face = container(enz_icon("flashlight").size(18.0).tint(torch_ink).into_element())
                .width(Length::Fixed(44.0))
                .height(Length::Fixed(44.0))
                .center_x(Length::Fixed(44.0))
                .center_y(Length::Fixed(44.0));
            if self.glass_lock_buttons() && !torch_on { self.glass_circle(face, 44.0) } else { face.into() }
        };
        let torch_glass = self.glass_lock_buttons() && !torch_on;
        let torch_btn = button(torch_face)
        .on_press(Message::ToggleFlashlight)
        .padding(0)
        .style(move |_, _| if torch_glass { button::Style::default() } else { button::Style {
            background: Some(Background::Color(torch_bg)),
            border: Border {
                color: if torch_on {
                    Color { a: 0.38, ..torch_ink }
                } else {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.14)
                },
                width: 1.0,
                radius: 22.0.into(),
            },
            ..Default::default()
        } });

        let cancel_ink = p.text;
        let quick_footer = row![
            torch_btn,
            Space::new().width(Length::Fill),
            button(text("Cancel").size(15.0).color(cancel_ink))
                .on_press(Message::HideLockPad)
                .padding([10, 14])
                .style(|_, _| button::Style { background: None, ..Default::default() }),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);
        // (no spacer above: the lock screen puts it outside, so a fade's layer is only this tall)
        let body = container(
            column![
                unlock_section,
                quick_footer,
                Space::new().height(Length::Fixed(NAV_BAR_H + 10.0)),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fill),
        )
        .padding([0, 4])
        .width(Length::Fill);
        (charging, body.into())
    }

    /// Lock Screen: taps, PIN pad, biometrics, its settings
    pub(crate) fn update_lock(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::LockPadTick => {
                    if self.lock_pad_anim.is_some_and(|(_, _, t0)| t0.elapsed() >= LOCK_PAD_ANIM) {
                        self.lock_pad_anim = None;
                    }
                    self.home_only()
                }
                Message::LockTap => {
                    // the finger was on the fingerprint mark (a read, not a tap: the keypad would
                    // cover the sensor). Its release reaches the lock screen too (not captured)
                    if self.fp.pressed_at.take().is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
                        return Task::none();
                    }
                    // the notification options sheet is open (or its long press just ended)
                    if self.notif_menu.is_some() {
                        return Task::none();
                    }
                    // The same tap already opened / closed a notification stack (releases aren't
                    // captured, so the lock screen's own tap sees it too)
                    if self.notif_toggled_at.is_some_and(|t| t.elapsed() < Duration::from_millis(150)) {
                        return Task::none();
                    }
                    // ... or it was a notification card's sideways swipe (still in progress, or
                    // its card sliding off)
                    if self.notif_fling.is_some()
                        || self.notif_swipe.as_ref().is_some_and(|(_, _, _, axis)| *axis == Some(true))
                    {
                        return Task::none();
                    }
                    // ... or the finger moved: it scrolled the cards
                    if let (Some(a), Some(b)) = (self.last_press_pos, self.last_motion_pos)
                        && a.distance(b) > 12.0
                    {
                        return Task::none();
                    }
                    self.update(Message::LockHint)
                }
                Message::LockHint => {
                    // with a PIN: the keypad (it unlocks nothing by itself); without one a touch
                    // never unlocks (a pocket, a stray finger): only the flick up from the bottom
                    // edge does, and the hint says so with a little bounce (iOS)
                    if self.config.lock_pin_hash.is_some() || self.hw.android_user_locked {
                        return self.update(Message::ShowLockPad);
                    }
                    self.lock_hint_at = Some(Instant::now());
                    bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                    Task::none()
                }
                Message::ShowLockPad => {
                    if self.locked {
                        if self.config.lock_pin_hash.is_none() && !self.hw.android_user_locked {
                            return self.update(Message::UnlockScreen);
                        }
                        if !self.lock_pad {
                            self.animate_lock_pad(true);
                        }
                        self.lock_pad = true;
                        // (after a reboot Android takes no fingerprint before its PIN)
                        if self.config.fingerprint_unlock && self.hw.biometric_available && !self.hw.android_user_locked {
                            bridge::send_command(&BridgeCommand::RequestBiometricAuth);
                        }
                    }
                    Task::none()
                }
                Message::LockNotifTap(key) => {
                    // remember it, then unlock: at once without a PIN, else the keypad (and the
                    // fingerprint); it opens when the phone is unlocked (Cancel forgets it)
                    // (nothing to open — a system notice with no app — is a plain tap: unlocking then
                    // goes back to the app it covered)
                    self.lock_pending_open = self.notif_open_message(&key).filter(|m| match m {
                        Message::OpenNotificationApp(app) => self.notif_app_openable(app),
                        _ => true,
                    });
                    self.update(Message::ShowLockPad)
                }
                Message::LockEmergency(open) => {
                    // Power → Emergency starts at the clock. ShowLockPad would unlock
                    // a swipe-only phone, so present the emergency pad directly.
                    if !self.locked {
                        return Task::none();
                    }
                    if open && !self.lock_pad {
                        self.animate_lock_pad(true);
                        self.lock_pad = true;
                    } else if !open && self.config.lock_pin_hash.is_none() && !self.hw.android_user_locked {
                        return self.update(Message::HideLockPad);
                    }
                    self.lock_medical = false;
                    self.lock_emergency = open.then(String::new);
                    self.lock_emergency_ok = false;
                    Task::none()
                }
                Message::LockEmergencyDigit(d) => {
                    let Some(n) = self.lock_emergency.as_mut() else { return Task::none() };
                    if n.len() < 16 {
                        n.push_str(d);
                    }
                    bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    self.lock_emergency_check()
                }
                Message::LockEmergencyDelete => {
                    if let Some(n) = self.lock_emergency.as_mut() {
                        n.pop();
                    }
                    self.lock_emergency_check()
                }
                Message::LockEmergencyChecked(n, ok) => {
                    // (a verdict for the number still shown)
                    if self.lock_emergency.as_deref() == Some(n.as_str()) {
                        self.lock_emergency_ok = ok;
                    }
                    Task::none()
                }
                Message::LockEmergencyCall => {
                    let Some(n) = self.lock_emergency.clone().filter(|_| self.lock_emergency_ok) else { return Task::none() };
                    self.lock_emergency = None;
                    self.lock_emergency_ok = false;
                    // Android checks it again and places it (an emergency number only)
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                bridge::service(serde_json::json!({ "op": "calls.emergency_dial", "number": n }), Duration::from_secs(5))
                            })
                            .await
                            .ok()
                            .flatten()
                        },
                        |r| match r {
                            Some(v) if v.get("ok").and_then(|o| o.as_bool()) == Some(true) => Message::Noop,
                            _ => Message::LockEmergency(true),
                        },
                    )
                }
                Message::HideLockPad => {
                    self.lock_emergency = None;
                    self.lock_medical = false;
                    self.lock_pending_open = None;
                    if self.lock_pad {
                        self.animate_lock_pad(false);
                    }
                    self.lock_pad = false;
                    self.lock_pin_input.clear();
                    self.lock_error = None;
                    Task::none()
                }
                Message::UnlockScreen => {
                    if self.hw.android_user_locked {
                        return self.update(Message::ShowLockPad);
                    }
                    if self.config.lock_pin_hash.is_none() {
                        self.locked = false;
                        self.lock_pin_input.clear();
                        self.lock_error = None;
                        self.failed_pin_attempts = 0;
                        self.lockout_until = None;
                        self.sync_home_gestures();
                        // the sensor stops listening (an Android app may want it)
                        bridge::send_command(&BridgeCommand::CancelBiometricAuth);
                        bridge::send_command(&BridgeCommand::Haptic { ms: 16 });
                        return self.resume_after_unlock();
                    }
                    Task::none()
                }
                Message::LockPinDigit(d) => {
                    if let Some(until) = self.lockout_until {
                        if Instant::now() < until {
                            return Task::none();
                        }
                        self.lockout_until = None;
                        self.failed_pin_attempts = 0;
                    }
                    if self.android_unlock_pending { return Task::none(); }
                    if self.hw.android_user_locked {
                        // after a reboot: Android's PIN (4–16 digits), sent on Enter; one that is
                        // our own PIN goes at once (the usual case: the same PIN)
                        if self.lock_pin_input.len() >= 16 {
                            return Task::none();
                        }
                        self.lock_pin_input.push_str(d);
                        self.lock_error = None;
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                        if self.config.lock_pin_hash.as_ref().is_some_and(|h| desktop_apps::hash_pin(&self.lock_pin_input) == *h) {
                            return self.update(Message::LockPinEnter);
                        }
                        return Task::none();
                    }
                    let want = crate::pin_sync::pin_len(&self.config);
                    if self.lock_pin_input.len() < want.max(4) {
                        self.lock_pin_input.push_str(d);
                        self.lock_error = None;
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                        if let Some(ref expected) = self.config.lock_pin_hash {
                            if desktop_apps::hash_pin(&self.lock_pin_input) == *expected {
                                // Android also needs a fresh proof to reopen unlocked-device keys.
                                if self.android_lock.kind.as_deref() == Some("pin") {
                                    return self.update(Message::LockPinEnter);
                                }
                                self.locked = false;
                                self.lock_pin_input.clear();
                                self.lock_error = None;
                                self.failed_pin_attempts = 0;
                                self.lockout_until = None;
                                self.sync_home_gestures();
                                // the sensor stops listening (an Android app may want it)
                                bridge::send_command(&BridgeCommand::CancelBiometricAuth);
                                bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                                return self.resume_after_unlock();
                            } else if self.lock_pin_input.len() >= want {
                                self.failed_pin_attempts = self.failed_pin_attempts.saturating_add(1);
                                self.lock_pin_input.clear();
                                if self.failed_pin_attempts >= 5 {
                                    self.lockout_until =
                                        Some(Instant::now() + Duration::from_secs(15));
                                    self.lock_error =
                                        Some("Too many attempts — wait 15s".to_owned());
                                } else {
                                    self.lock_error = Some(format!(
                                        "Incorrect PIN ({}/5)",
                                        self.failed_pin_attempts
                                    ));
                                }
                                bridge::send_command(&BridgeCommand::Haptic { ms: 45 });
                            }
                        }
                    }
                    Task::none()
                }
                Message::LockPinBackspace => {
                    if self.android_unlock_pending {
                        return Task::none();
                    }
                    self.lock_pin_input.pop();
                    self.lock_error = None;
                    Task::none()
                }
                Message::LockPinEnter => {
                    if (!self.hw.android_user_locked && self.android_lock.kind.as_deref() != Some("pin"))
                        || self.android_unlock_pending || self.lock_pin_input.len() < 4
                    {
                        return Task::none();
                    }
                    self.android_unlock_pending = true;
                    self.lock_error = None;
                    let pin = std::mem::take(&mut self.lock_pin_input);
                    // (the Lock Screen without a PIN of its own takes Android's: `pin_sync`)
                    self.android_unlock_adopt = self
                        .config
                        .lock_pin_hash
                        .is_none()
                        .then(|| (desktop_apps::hash_pin(&pin), pin.len() as u8));
                    bridge::send_command(&BridgeCommand::UnlockAndroid { pin });
                    Task::none()
                }
                Message::AndroidUnlockAnswer(answer) => {
                    let (kind, arg) = answer.split_once(' ').unwrap_or((answer.as_str(), ""));
                    // Settings → PIN checking Android's (to adopt it), not the Lock Screen
                    if self.pin_pad_answer(true, kind) {
                        return Task::none();
                    }
                    // only an answer to this Lock Screen's own PIN unlocks it (a check another
                    // process asked for — Settings adopting Android's PIN — reaches it too)
                    if !self.android_unlock_pending {
                        return Task::none();
                    }
                    self.android_unlock_pending = false;
                    self.lock_pin_input.clear();
                    let adopt = self.android_unlock_adopt.take();
                    match kind {
                        "ok" => {
                            if let Some((hash, len)) = adopt.filter(|_| self.config.lock_pin_hash.is_none()) {
                                self.keep_pin(hash, len);
                            }
                            // (the bridge's state follows with the unlock broadcast)
                            self.hw.android_user_locked = false;
                            bridge::send_command(&BridgeCommand::CancelBiometricAuth);
                            if !self.locked {
                                return Task::none();
                            }
                            self.locked = false;
                            self.lock_error = None;
                            self.failed_pin_attempts = 0;
                            self.lockout_until = None;
                            self.sync_home_gestures();
                            bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                            self.resume_after_unlock()
                        }
                        "wrongpin" => {
                            let ms = arg.trim().parse::<u64>().unwrap_or(0);
                            self.lock_error = Some(if ms > 0 {
                                format!("Incorrect PIN — try again in {} s", ms.div_ceil(1000))
                            } else {
                                "Incorrect PIN".to_owned()
                            });
                            bridge::send_command(&BridgeCommand::Haptic { ms: 45 });
                            Task::none()
                        }
                        _ => {
                            log::warn!("android unlock: {answer}");
                            self.lock_error = Some("Couldn't unlock — try again".to_owned());
                            Task::none()
                        }
                    }
                }
                Message::TriggerBiometricAuth => {
                    self.lock_error = None;
                    bridge::send_command(&BridgeCommand::RequestBiometricAuth);
                    Task::none()
                }
                Message::OpenBiometricEnroll => {
                    bridge::send_command(&BridgeCommand::OpenBiometricEnroll);
                    Task::none()
                }
                Message::ToggleLockscreenEnabled => {
                    self.config.lockscreen_enabled = !self.config.lockscreen_enabled;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::ToggleFingerprintUnlock => {
                    self.config.fingerprint_unlock = !self.config.fingerprint_unlock;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetLockClockStyle(i) => {
                    self.config.lock_clock_style = i.min(2);
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetMessagesApp(app) => {
                    self.config.messages_app = app;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetLockClockColor(i) => {
                    self.config.lock_clock_color = i.min(crate::lockscreen::LOCK_CLOCK_COLORS.len() as u8 - 1);
                    self.config.lock_clock_accent = self.config.lock_clock_color == 1;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetLockClockFont(key) => {
                    self.config.lock_clock_font = key.to_owned();
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetUiFont(key) => {
                    crate::lock_fonts::apply_ui_font(key);
                    self.config.ui_font = key.to_owned();
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::ToggleLockGlance => {
                    self.config.lock_glance = !self.config.lock_glance;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::ToggleHideLockscreenNotifs => {
                    self.config.hide_lockscreen_notifs = !self.config.hide_lockscreen_notifs;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
            _ => Task::none(),
        }
    }

    /// Setting up / removing the PIN
    pub(crate) fn update_pin_setup(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::BeginPinSetup => {
                    self.begin_pin_pad(false);
                    Task::none()
                }
                Message::CancelPinSetup => {
                    self.pin_setup_mode = false;
                    self.pin_wait = None;
                    self.pin_stage = crate::pin_sync::PinStage::New { old: None };
                    self.pin_setup_first = None;
                    self.pin_setup_draft.clear();
                    self.pin_setup_error = None;
                    Task::none()
                }
                Message::PinSetupDigit(d) => {
                    // (Android's PINs go up to 16 digits)
                    if self.pin_setup_draft.len() < 16 && self.pin_wait.is_none() {
                        self.pin_setup_draft.push_str(d);
                        self.pin_setup_error = None;
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    Task::none()
                }
                Message::PinSetupBackspace => {
                    self.pin_setup_draft.pop();
                    self.pin_setup_error = None;
                    Task::none()
                }
                Message::SavePinSetup => {
                    self.submit_pin_pad();
                    Task::none()
                }
                Message::RemovePin => {
                    // asks for it first, then it goes from Android too
                    self.begin_pin_pad(true);
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
