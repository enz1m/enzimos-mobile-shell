//! The call screen (incoming / ongoing / ended)

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_call_screen(&self) -> Element<'_, Message> {
        let top_inset = self.status_bar_h();
        let is_ringing = self.hw.call_state == "ringing";
        let caller_title = if !self.hw.call_name.trim().is_empty() {
            self.hw.call_name.as_str()
        } else if !self.hw.call_number.trim().is_empty() {
            self.hw.call_number.as_str()
        } else {
            "Unknown Caller"
        };
        // "Mobile 0899 …" for a contact (the number's type), then the SIM when there are two:
        // no more made-up "Mobile" for every caller
        let mut caller_sub = String::new();
        if !self.hw.call_name.trim().is_empty() && !self.hw.call_number.trim().is_empty() {
            if !self.hw.call_label.is_empty() {
                caller_sub.push_str(&self.hw.call_label);
                caller_sub.push(' ');
            }
            caller_sub.push_str(&self.hw.call_number);
        }
        if !self.hw.call_app.is_empty() {
            // an Android app's call (WhatsApp, Signal…): which app
            if !caller_sub.is_empty() {
                caller_sub.push_str("  ·  ");
            }
            caller_sub.push_str(&format!("{} call", self.hw.call_app));
        }
        if !self.hw.call_sim.is_empty() {
            if !caller_sub.is_empty() {
                caller_sub.push_str("  ·  ");
            }
            caller_sub.push_str(&self.hw.call_sim);
        }

        let screening = self.screening_view_state();
        let recording = self.call_recording();
        let status_txt = if recording {
            format!("Recording · {}", fmt_call_secs(self.call_elapsed_secs()))
        } else if let Some((_, _, _, machine)) = &screening {
            if *machine { "Taking a message".to_owned() } else { "Screening".to_owned() }
        } else if is_ringing {
            "Incoming call".to_owned()
        } else if self.hw.call_state == "dialing" {
            "Calling…".to_owned()
        } else if self.hw.call_held {
            "On hold".to_owned()
        } else {
            fmt_call_secs(self.call_elapsed_secs())
        };
        let status_ink = if recording { CALL_RED_SOFT } else { Color { a: 0.78, ..Color::WHITE } };
        // The other call: held, or waiting (a call coming in during this one)
        let other_line: Option<String> = (!self.hw.call_other.is_empty()).then(|| {
            match self.hw.call_other_state.as_str() {
                // a call coming in during another: Telecom holds that one on Answer
                "active" if is_ringing => format!("Answering holds your call with {}", self.hw.call_other),
                "held" => format!("On hold: {}", self.hw.call_other),
                "ringing" => format!("Waiting: {}", self.hw.call_other),
                "dialing" => format!("Calling: {}", self.hw.call_other),
                _ => format!("Also on the line: {}", self.hw.call_other),
            }
        });
        let keypad = !is_ringing && self.call_keypad_open && screening.is_none();
        let semibold = crate::lock_fonts::font(iced::font::Weight::Semibold);

        // ── who: a large name over the number and the call's time (as today's phones show it);
        // with the keypad open only the name and time, so the keys have the room
        let mut header = column![].spacing(6).align_x(Alignment::Center).width(Length::Fill);
        if keypad {
            header = header
                .push(text(caller_title).size(24.0).color(Color::WHITE).align_x(iced::alignment::Horizontal::Center))
                .push(text(status_txt).size(15.0).color(status_ink));
        } else {
            header = header
                .push(call_avatar(&self.hw.call_name, semibold))
                .push(Space::new().height(Length::Fixed(10.0)))
                .push(text(caller_title).size(34.0).color(Color::WHITE).align_x(iced::alignment::Horizontal::Center));
            if !caller_sub.is_empty() {
                header = header.push(text(caller_sub).size(15.0).color(Color { a: 0.7, ..Color::WHITE }));
            }
            header = header.push(text(status_txt).size(15.0).color(status_ink));
        }
        if let Some(l) = other_line {
            header = header.push(
                container(text(l).size(13.5).color(Color::WHITE))
                    .padding([6, 14])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        if let Some(n) = &self.call_note {
            header = header.push(text(n.as_str()).size(13.0).color(Color { a: 0.7, ..Color::WHITE }));
        }

        // ── what fills the middle and the bottom
        let (middle, bottom): (Element<'_, Message>, Element<'_, Message>) = if let Some((status, lines, partial, _)) = screening.clone() {
            let controls = if recording {
                column![self.call_controls_grid(), Space::new().height(Length::Fixed(24.0)), self.call_end_row(false)]
                    .align_x(Alignment::Center)
                    .into()
            } else {
                self.view_screening_controls()
            };
            (self.view_screening_transcript(status, lines, partial), controls)
        } else if is_ringing {
            (Space::new().height(Length::Fill).into(), self.call_ringing_actions())
        } else if keypad {
            (self.call_keypad(semibold), self.call_end_row(true))
        } else {
            (
                Space::new().height(Length::Fill).into(),
                column![self.call_controls_grid(), Space::new().height(Length::Fixed(30.0)), self.call_end_row(false)]
                    .align_x(Alignment::Center)
                    .into(),
            )
        };

        let call_fg = container(
            column![
                Space::new().height(Length::Fixed(top_inset + if keypad { 18.0 } else { 40.0 })),
                header,
                middle,
                Space::new().height(Length::Fixed(if keypad { 18.0 } else { 12.0 })),
                bottom,
                Space::new().height(Length::Fixed(NAV_BAR_H + 30.0)),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding([0, 20])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            // the wallpaper, dimmed more towards the controls (white on it stays readable)
            background: Some(Background::Gradient(Gradient::Linear(
                Linear::new(Radians(std::f32::consts::PI))
                    .add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, 0.50))
                    .add_stop(0.5, Color::from_rgba(0.0, 0.0, 0.0, 0.62))
                    .add_stop(1.0, Color::from_rgba(0.0, 0.0, 0.0, 0.80)),
            ))),
            ..Default::default()
        });
        stack![wallpapers::wallpaper_view(self.config.wallpaper_id), call_fg].into()
    }

    /// The call's controls in a grid of three: Mute, Keypad (an app's call: Open app), Speaker,
    /// then Hold / Swap / Merge when the network offers them and Record
    fn call_controls_grid(&self) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> = vec![call_toggle(
            if self.hw.call_muted { "mic-off" } else { "mic" },
            "Mute",
            self.hw.call_muted,
            Message::CallToggleMute,
        )];
        // an app's call has no keypad (no tones to send): its own screen instead
        if self.hw.call_app.is_empty() {
            items.push(call_toggle("grid-3x3", "Keypad", self.call_keypad_open, Message::CallToggleKeypad));
        } else if !self.hw.call_app_component.is_empty() {
            items.push(call_toggle("external-link", "Open app", false, Message::CallOpenApp));
        }
        // (an app's notification-only call too: mute and speaker go through Android's audio)
        let speaker_lbl = if self.hw.call_bluetooth { "Speaker (BT)" } else { "Speaker" };
        items.push(call_toggle("volume-2", speaker_lbl, self.hw.call_speaker, Message::CallToggleSpeaker));
        if self.hw.call_other_state == "held" {
            items.push(call_toggle("repeat", "Swap", false, Message::CallOp("swap")));
            if self.hw.call_can_merge {
                items.push(call_toggle("git-merge", "Merge", false, Message::CallOp("merge")));
            }
        } else if self.hw.call_can_hold || self.hw.call_held {
            items.push(call_toggle("pause", if self.hw.call_held { "Resume" } else { "Hold" }, self.hw.call_held, Message::CallOp("hold")));
        }
        // recording (with a transcript), the phone's own calls where speech is recognised
        if self.hw.call_app.is_empty() && self.dictation_ok && self.hw.call_state == "active" {
            let on = self.call_recording();
            items.push(call_toggle("circle-dot", if on { "Stop" } else { "Record" }, on, Message::Screen(crate::call_screen::ScreenMsg::Record)));
        }
        let mut grid = column![].spacing(22).align_x(Alignment::Center);
        let mut it = items.into_iter().peekable();
        while it.peek().is_some() {
            let mut r = row![].spacing(0).align_y(Alignment::Start);
            for _ in 0..3 {
                if let Some(e) = it.next() {
                    r = r.push(e);
                }
            }
            grid = grid.push(r);
        }
        grid.into()
    }

    /// End call as a wide pill; with the keypad, Hide beside it
    fn call_end_row(&self, with_hide: bool) -> Element<'_, Message> {
        let end = button(
            container(enz_icon("phone-off").size(28.0).tint(Color::WHITE).into_element())
                .width(Length::Fixed(112.0))
                .height(Length::Fixed(68.0))
                .center_x(Length::Fixed(112.0))
                .center_y(Length::Fixed(68.0)),
        )
        .on_press(Message::CallHangup)
        .padding(0)
        .style(|_, st| button::Style {
            background: Some(Background::Color(if matches!(st, button::Status::Pressed) { CALL_RED_DOWN } else { CALL_RED })),
            border: Border { radius: 34.0.into(), ..Default::default() },
            ..Default::default()
        });
        if !with_hide {
            return end.into();
        }
        let hide = button(
            container(text("Hide").size(16.0).color(Color::WHITE))
                .width(Length::Fixed(CALL_CELL_W))
                .height(Length::Fixed(68.0))
                .center_x(Length::Fixed(CALL_CELL_W))
                .center_y(Length::Fixed(68.0)),
        )
        .on_press(Message::CallToggleKeypad)
        .padding(0)
        .style(|_, _| button::Style::default());
        row![Space::new().width(Length::Fixed(CALL_CELL_W)), end, hide].align_y(Alignment::Center).into()
    }

    /// The keypad during a call: full-size keys with their letters, the tones sent above them
    fn call_keypad(&self, semibold: iced::Font) -> Element<'_, Message> {
        let key = |d: &'static str| -> Element<'_, Message> {
            let letters = match d {
                "2" => "ABC",
                "3" => "DEF",
                "4" => "GHI",
                "5" => "JKL",
                "6" => "MNO",
                "7" => "PQRS",
                "8" => "TUV",
                "9" => "WXYZ",
                "0" => "+",
                _ => "",
            };
            let mut face = column![text(d).size(32.0).color(Color::WHITE)].align_x(Alignment::Center);
            if !letters.is_empty() {
                face = face.push(text(letters).size(10.0).font(semibold).color(Color { a: 0.72, ..Color::WHITE }));
            }
            button(
                container(face)
                    .width(Length::Fixed(CALL_KEY))
                    .height(Length::Fixed(CALL_KEY))
                    .center_x(Length::Fixed(CALL_KEY))
                    .center_y(Length::Fixed(CALL_KEY)),
            )
            .on_press(Message::CallDtmf(d))
            .padding(0)
            .style(|_, st| button::Style {
                background: Some(Background::Color(Color::from_rgba(
                    1.0,
                    1.0,
                    1.0,
                    if matches!(st, button::Status::Pressed) { 0.34 } else { 0.15 },
                ))),
                border: Border { radius: (CALL_KEY / 2.0).into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let typed = if self.call_dtmf_log.is_empty() { " ".to_owned() } else { self.call_dtmf_log.clone() };
        // (the last tones when they outgrow the line)
        let typed: String = {
            let n = typed.chars().count();
            typed.chars().skip(n.saturating_sub(16)).collect()
        };
        let keys = column![
            row![key("1"), key("2"), key("3")].spacing(26),
            row![key("4"), key("5"), key("6")].spacing(26),
            row![key("7"), key("8"), key("9")].spacing(26),
            row![key("*"), key("0"), key("#")].spacing(26),
        ]
        .spacing(16)
        .align_x(Alignment::Center);
        column![
            Space::new().height(Length::Fill),
            container(text(typed).size(30.0).color(Color::WHITE)).height(Length::Fixed(44.0)).center_y(Length::Fixed(44.0)),
            Space::new().height(Length::Fixed(14.0)),
            keys,
            Space::new().height(Length::Fill),
        ]
        .align_x(Alignment::Center)
        .height(Length::Fill)
        .into()
    }

    /// A ringing call: Decline and Answer, Screen between them where the phone can screen
    fn call_ringing_actions(&self) -> Element<'_, Message> {
        let round = |icon: &'static str, label: &'static str, size: f32, bg: Color, down: Color, msg: Message| -> Element<'_, Message> {
            column![
                button(
                    container(enz_icon(icon).size(size * 0.38).tint(Color::WHITE).into_element())
                        .width(Length::Fixed(size))
                        .height(Length::Fixed(size))
                        .center_x(Length::Fixed(size))
                        .center_y(Length::Fixed(size)),
                )
                .on_press(msg)
                .padding(0)
                .style(move |_, st| button::Style {
                    background: Some(Background::Color(if matches!(st, button::Status::Pressed) { down } else { bg })),
                    border: Border { radius: (size / 2.0).into(), ..Default::default() },
                    ..Default::default()
                }),
                text(label).size(13.0).color(Color { a: 0.85, ..Color::WHITE }),
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .width(Length::Fixed(CALL_CELL_W))
            .into()
        };
        let decline = round("phone-off", "Decline", 78.0, CALL_RED, CALL_RED_DOWN, Message::CallHangup);
        let answer = round("phone", "Answer", 78.0, CALL_GREEN, CALL_GREEN_DOWN, Message::CallAnswer);
        // screening: the phone's own calls, where the phone can recognise speech
        let middle: Element<'_, Message> = if self.hw.call_app.is_empty() && self.dictation_ok {
            round(
                "message-square-text",
                "Screen",
                62.0,
                Color::from_rgba(1.0, 1.0, 1.0, 0.18),
                Color::from_rgba(1.0, 1.0, 1.0, 0.32),
                Message::Screen(crate::call_screen::ScreenMsg::Start(false)),
            )
        } else {
            Space::new().width(Length::Fixed(CALL_CELL_W)).into()
        };
        row![decline, Space::new().width(Length::Fill), middle, Space::new().width(Length::Fill), answer]
            .align_y(Alignment::End)
            .width(Length::Fixed(CALL_CELL_W * 3.0 + 40.0))
            .into()
    }

    /// Screening: what the caller said (latest at the bottom), what they're saying now
    fn view_screening_transcript(&self, status: String, lines: Vec<String>, partial: String) -> Element<'_, Message> {
        let p = self.palette();
        let mut col = column![].spacing(8).width(Length::Fill);
        if lines.is_empty() && partial.is_empty() {
            col = col.push(text("The caller's words appear here as they speak").size(14.0).color(p.text_muted));
        }
        for l in lines.iter().rev().take(12).rev() {
            let (mine, t) = match l.strip_prefix("↳ ") {
                Some(t) => (true, t.to_owned()),
                None => (false, l.clone()),
            };
            col = col.push(
                container(text(t).size(15.0).color(if mine { p.text_muted } else { p.text }))
                    .padding([8, 12])
                    .width(Length::Fill)
                    .align_x(if mine { Alignment::End } else { Alignment::Start })
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, if mine { 0.06 } else { 0.12 }))),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        if !partial.trim().is_empty() {
            col = col.push(container(text(format!("{}…", partial.trim())).size(15.0).color(p.accent)).padding([8, 12]));
        }
        let body = iced::widget::scrollable(col).anchor_bottom().height(Length::Fill).width(Length::Fill);
        column![
            text(status).size(12.5).color(p.text_muted),
            container(body)
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.25))),
                    border: Border { radius: 18.0.into(), ..Default::default() },
                    ..Default::default()
                }),
        ]
        .spacing(6)
        .padding(Padding { top: 8.0, bottom: 12.0, left: 0.0, right: 0.0 })
        .height(Length::Fill)
        .into()
    }

    /// Screening: quick answers, Spam, Hang up, Pick up
    fn view_screening_controls(&self) -> Element<'_, Message> {
        let p = self.palette();
        let chip = |label: &'static str, msg: Message| -> Element<'_, Message> {
            button(container(text(label).size(13.0).color(p.text)).padding([7, 12]))
                .on_press(msg)
                .padding(0)
                .style(|_, _| button::Style {
                    background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.14))),
                    border: Border { radius: 16.0.into(), color: Color::from_rgba(1.0, 1.0, 1.0, 0.16), width: 1.0 },
                    ..Default::default()
                })
                .into()
        };
        let mut replies = row![].spacing(8);
        for (clip, label) in crate::call_screen::REPLIES {
            replies = replies.push(chip(label, Message::Screen(crate::call_screen::ScreenMsg::Reply(clip))));
        }
        let round = |icon: &'static str, label: &'static str, bg: Color, msg: Message| -> Element<'_, Message> {
            column![
                button(
                    container(enz_icon(icon).size(24.0).tint(Color::WHITE).into_element())
                        .width(Length::Fixed(62.0))
                        .height(Length::Fixed(62.0))
                        .center_x(Length::Fixed(62.0))
                        .center_y(Length::Fixed(62.0)),
                )
                .on_press(msg)
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 31.0.into(), ..Default::default() },
                    ..Default::default()
                }),
                text(label).size(12.0).color(p.text_muted),
            ]
            .spacing(6)
            .align_x(Alignment::Center)
            .into()
        };
        column![
            iced::widget::scrollable(replies).direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new().width(0).scroller_width(0)
            )),
            Space::new().height(Length::Fixed(16.0)),
            row![
                round("phone-off", "Hang up", Color::from_rgb8(0xE5, 0x39, 0x35), Message::CallHangup),
                round("ban", "Spam", Color::from_rgba(1.0, 1.0, 1.0, 0.18), Message::Screen(crate::call_screen::ScreenMsg::Spam)),
                round("phone", "Pick up", Color::from_rgb8(0x2E, 0xCC, 0x71), Message::Screen(crate::call_screen::ScreenMsg::PickUp)),
            ]
            .spacing(36)
            .align_y(Alignment::Center),
        ]
        .align_x(Alignment::Center)
        .into()
    }

    /// "Call ended" for a moment after a call: who and how long, over the wallpaper
    pub(crate) fn view_call_ended(&self) -> Element<'_, Message> {
        let Some((_, title, dur, _)) = &self.call_ended else { return Space::new().into() };
        let semibold = crate::lock_fonts::font(iced::font::Weight::Semibold);
        let status = if dur.is_empty() { "Call ended".to_owned() } else { format!("Call ended · {dur}") };
        let col = column![
            Space::new().height(Length::Fixed(self.status_bar_h() + 40.0)),
            call_avatar(title, semibold),
            Space::new().height(Length::Fixed(10.0)),
            text(title.as_str()).size(34.0).color(Color::WHITE).align_x(iced::alignment::Horizontal::Center),
            text(status).size(15.0).color(Color { a: 0.7, ..Color::WHITE }),
        ]
        .spacing(6)
        .align_x(Alignment::Center)
        .width(Length::Fill);
        let fg = container(col)
            .padding([0, 20])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.62))),
                ..Default::default()
            });
        stack![wallpapers::wallpaper_view(self.config.wallpaper_id), fg].into()
    }

    /// The call screen's actions
    pub(crate) fn update_call(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::CallAnswer => {
                    bridge::send_command(&BridgeCommand::CallAnswer);
                    bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                    if self.call_started_at.is_none() {
                        self.call_started_at = Some(Instant::now());
                    }
                    Task::none()
                }
                Message::CallOpenApp => {
                    let component = self.hw.call_app_component.clone();
                    let key = (self.hw.call_kind == "notification").then(|| self.hw.call_notif_key.clone());
                    self.open_call_app(&component, key)
                }
                Message::CallShow => {
                    self.call_away = false;
                    Task::none()
                }
                Message::CallHangup => {
                    bridge::send_command(&BridgeCommand::CallHangup);
                    bridge::send_command(&BridgeCommand::Haptic { ms: 30 });
                    // call_started_at stays until the call is idle: "Call ended" shows how long it was
                    self.call_keypad_open = false;
                    self.call_dtmf_log.clear();
                    self.sync_home_gestures();
                    Task::none()
                }
                Message::CallToggleMute => {
                    let next = !self.hw.call_muted;
                    self.hw.call_muted = next;
                    bridge::send_command(&BridgeCommand::CallSetMute { muted: next });
                    bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                    Task::none()
                }
                Message::CallToggleSpeaker => {
                    let next = !self.hw.call_speaker;
                    self.hw.call_speaker = next;
                    bridge::send_command(&BridgeCommand::CallSetSpeaker { speaker: next });
                    bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                    Task::none()
                }
                Message::CallOp(op) => {
                    bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                    let hold = !self.hw.call_held;
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let mut req = serde_json::json!({ "op": format!("calls.{op}") });
                                if op == "hold" {
                                    req["hold"] = serde_json::Value::Bool(hold);
                                }
                                match bridge::service(req, Duration::from_secs(5)) {
                                    Some(v) if v["ok"].as_bool() == Some(true) => None,
                                    Some(v) => Some(v["error"].as_str().unwrap_or("Couldn't do that").to_owned()),
                                    None => Some("The phone didn't answer".to_owned()),
                                }
                            })
                            .await
                            .unwrap_or(None)
                        },
                        Message::CallOpDone,
                    )
                }
                Message::CallEndedDone => {
                    // a newer "ended" (or a new call) owns the screen now
                    if self.call_ended.as_ref().is_some_and(|e| e.0.elapsed() >= CALL_ENDED_FOR) && self.hw.call_state == "idle" {
                        if let Some((_, _, _, Some(id))) = self.call_ended.take() {
                            if self.hw.windows.iter().any(|w| w.id == id && !w.ghost) && !self.locked {
                                self.lifecycle.thaw_window(id, &self.hw.windows);
                                bridge::send_command(&BridgeCommand::WmFocus { id });
                            }
                        }
                        self.call_ended = None;
                        self.sync_home_gestures();
                    }
                    Task::none()
                }
                Message::CallOpDone(err) => {
                    // the phone side's reasons are lower case ("no live call to hold")
                    self.call_note = err.map(|e| {
                        let mut c = e.chars();
                        c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
                    });
                    Task::none()
                }
                Message::CallToggleKeypad => {
                    self.call_keypad_open = !self.call_keypad_open;
                    Task::none()
                }
                Message::CallDtmf(d) => {
                    self.call_dtmf_log.push_str(d);
                    bridge::send_command(&BridgeCommand::CallDtmf { digit: d.to_owned() });
                    bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
                    Task::none()
                }
                Message::SimulateIncomingCall => {
                    bridge::send_command(&BridgeCommand::WmHome);
                    bridge::send_command(&BridgeCommand::SimulateIncomingCall {
                        number: "+353 87 555 0194".to_owned(),
                        name: "Maya Chen".to_owned(),
                    });
                    let t1 = self.close_shade_window();
                    let t2 = self.close_drawer();
                    Task::batch([t1, t2])
                }
            _ => Task::none(),
        }
    }

    /// The calling app's own screen in the Android frame, in front of the call screen (its
    /// notification's tap with `notif_key`: the app's call screen; else the app as it starts)
    pub(crate) fn open_call_app(&mut self, component: &str, notif_key: Option<String>) -> Task<Message> {
        if component.is_empty() {
            return Task::none();
        }
        // the app (its chats…) only once unlocked, as on any phone: the keypad over the call, the
        // app after
        if self.locked && !self.desktop_session {
            self.lock_pending_open = Some(Message::CallOpenApp);
            return self.update(Message::ShowLockPad);
        }
        self.call_away = true;
        let open = self.open_android_app(component);
        if let Some(key) = notif_key.filter(|k| !k.is_empty()) {
            bridge::send_command(&BridgeCommand::AndroidNotifOpen { key });
        }
        open
    }
}

/// A cell of the call's control grid (the circle and its label), and its circle
const CALL_CELL_W: f32 = 104.0;
const CALL_BTN: f32 = 74.0;
/// A key of the in-call keypad
const CALL_KEY: f32 = 76.0;
const CALL_RED: Color = Color::from_rgb(0.898, 0.224, 0.208);
const CALL_RED_DOWN: Color = Color::from_rgb(0.75, 0.17, 0.16);
const CALL_RED_SOFT: Color = Color::from_rgb(1.0, 0.45, 0.43);
const CALL_GREEN: Color = Color::from_rgb(0.118, 0.725, 0.420);
const CALL_GREEN_DOWN: Color = Color::from_rgb(0.09, 0.58, 0.33);

/// A call control: a round translucent button over the wallpaper, solid white with a dark icon
/// while on (muted, speaker on, keypad shown), its label under it
fn call_toggle<'a>(icon: &'static str, label: &'static str, active: bool, msg: Message) -> Element<'a, Message> {
    let ink = if active { Color::from_rgb(0.11, 0.11, 0.12) } else { Color::WHITE };
    column![
        button(
            container(enz_icon(icon).size(28.0).tint(ink).into_element())
                .width(Length::Fixed(CALL_BTN))
                .height(Length::Fixed(CALL_BTN))
                .center_x(Length::Fixed(CALL_BTN))
                .center_y(Length::Fixed(CALL_BTN)),
        )
        .on_press(msg)
        .padding(0)
        .style(move |_, st| {
            let pressed = matches!(st, button::Status::Pressed);
            let bg = match (active, pressed) {
                (true, false) => Color::WHITE,
                (true, true) => Color::from_rgb(0.82, 0.82, 0.84),
                (false, false) => Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                (false, true) => Color::from_rgba(1.0, 1.0, 1.0, 0.32),
            };
            button::Style {
                background: Some(Background::Color(bg)),
                border: Border { radius: (CALL_BTN / 2.0).into(), ..Default::default() },
                ..Default::default()
            }
        }),
        text(label).size(13.0).color(Color { a: 0.85, ..Color::WHITE }),
    ]
    .spacing(8)
    .align_x(Alignment::Center)
    .width(Length::Fixed(CALL_CELL_W))
    .into()
}

/// The caller's picture: their initials (a contact), else a person
fn call_avatar<'a>(name: &str, font: iced::Font) -> Element<'a, Message> {
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .filter(|c| c.is_alphabetic())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    let face: Element<'a, Message> = if initials.is_empty() {
        enz_icon("user").size(46.0).tint(Color::WHITE).into_element()
    } else {
        text(initials).size(40.0).font(font).color(Color::WHITE).into()
    };
    container(face)
        .width(Length::Fixed(112.0))
        .height(Length::Fixed(112.0))
        .center_x(Length::Fixed(112.0))
        .center_y(Length::Fixed(112.0))
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.18))),
            border: Border { radius: 56.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}
