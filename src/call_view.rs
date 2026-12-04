//! The call screen (incoming / ongoing / ended)

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_call_screen(&self) -> Element<'_, Message> {
        let p = self.palette();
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
        let status_badge_txt = if self.call_recording() {
            format!("Recording · {}", fmt_call_secs(self.call_elapsed_secs()))
        } else if let Some((_, _, _, machine)) = &screening {
            if *machine { "Taking a message".to_owned() } else { "Screening".to_owned() }
        } else if is_ringing {
            "Incoming Call".to_owned()
        } else if self.hw.call_state == "dialing" {
            "Calling…".to_owned()
        } else if self.hw.call_held {
            "On hold".to_owned()
        } else {
            fmt_call_secs(self.call_elapsed_secs())
        };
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

        let accent_soft = p.accent_soft;
        let accent = p.accent;
        let avatar = container(enz_icon("user").size(38.0).tint(accent).into_element())
            .width(Length::Fixed(86.0))
            .height(Length::Fixed(86.0))
            .center_x(Length::Fixed(86.0))
            .center_y(Length::Fixed(86.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(accent_soft)),
                border: Border {
                    color: Color { a: 0.35, ..accent },
                    width: 1.5,
                    radius: 43.0.into(),
                },
                ..Default::default()
            });

        let header = column![
            enz_badge(&status_badge_txt)
                .tone(if is_ringing {
                    BadgeTone::Success
                } else {
                    BadgeTone::Accent
                })
                .size(BadgeSize::Md)
                .into_element(),
            Space::new().height(Length::Fixed(14.0)),
            avatar,
            Space::new().height(Length::Fixed(10.0)),
            text(caller_title).size(26.0).color(p.text),
            text(caller_sub).size(14.0).color(p.text_muted),
        ]
        .push(match other_line {
            Some(l) => Element::from(
                container(text(l).size(13.5).color(p.text))
                    .padding([6, 14])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.12))),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            ),
            None => Space::new().into(),
        })
        .push(match &self.call_note {
            Some(n) => Element::from(text(n.as_str()).size(13.0).color(p.text_muted)),
            None => Space::new().into(),
        })
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        let middle: Element<'_, Message> = if let Some((status, lines, partial, _)) = screening.clone() {
            self.view_screening_transcript(status, lines, partial)
        } else if !is_ringing && self.call_keypad_open {
            let key_bg = Color { a: 0.72, ..p.surface };
            let key_fg = p.text;
            let k = |d: &'static str| -> Element<'_, Message> {
                button(
                    container(text(d).size(20.0).color(key_fg))
                        .width(Length::Fixed(58.0))
                        .height(Length::Fixed(48.0))
                        .center_x(Length::Fixed(58.0))
                        .center_y(Length::Fixed(48.0)),
                )
                .on_press(Message::CallDtmf(d))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(key_bg)),
                    border: Border {
                        color: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
                        width: 1.0,
                        radius: 24.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            };
            column![
                text(&self.call_dtmf_log).size(16.0).color(p.accent),
                row![k("1"), k("2"), k("3")].spacing(14),
                row![k("4"), k("5"), k("6")].spacing(14),
                row![k("7"), k("8"), k("9")].spacing(14),
                row![k("*"), k("0"), k("#")].spacing(14),
            ]
            .spacing(8)
            .align_x(Alignment::Center)
            .into()
        } else {
            Space::new().height(Length::Fill).into()
        };

        let controls: Element<'_, Message> = if is_ringing {
            let decline_btn = column![
                button(
                    container(enz_icon("phone-off").size(26.0).tint(Color::WHITE).into_element())
                        .width(Length::Fixed(68.0))
                        .height(Length::Fixed(68.0))
                        .center_x(Length::Fixed(68.0))
                        .center_y(Length::Fixed(68.0)),
                )
                .on_press(Message::CallHangup)
                .padding(0)
                .style(|_, _| button::Style {
                    background: Some(Background::Color(Color::from_rgb8(0xE5, 0x39, 0x35))),
                    border: Border {
                        radius: 34.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                text("Decline").size(12.5).color(p.text_muted),
            ]
            .spacing(8)
            .align_x(Alignment::Center);

            let answer_btn = column![
                button(
                    container(enz_icon("phone").size(26.0).tint(Color::WHITE).into_element())
                        .width(Length::Fixed(68.0))
                        .height(Length::Fixed(68.0))
                        .center_x(Length::Fixed(68.0))
                        .center_y(Length::Fixed(68.0)),
                )
                .on_press(Message::CallAnswer)
                .padding(0)
                .style(|_, _| button::Style {
                    background: Some(Background::Color(Color::from_rgb8(0x2E, 0xCC, 0x71))),
                    border: Border {
                        radius: 34.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                text("Answer").size(12.5).color(p.text_muted),
            ]
            .spacing(8)
            .align_x(Alignment::Center);

            // screening: the phone's own calls, where the phone can recognise speech
            if self.hw.call_app.is_empty() && self.dictation_ok {
                let screen_btn = column![
                    button(
                        container(enz_icon("message-square-text").size(24.0).tint(p.text).into_element())
                            .width(Length::Fixed(58.0))
                            .height(Length::Fixed(58.0))
                            .center_x(Length::Fixed(58.0))
                            .center_y(Length::Fixed(58.0)),
                    )
                    .on_press(Message::Screen(crate::call_screen::ScreenMsg::Start(false)))
                    .padding(0)
                    .style(|_, _| button::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.16))),
                        border: Border { radius: 29.0.into(), color: Color::from_rgba(1.0, 1.0, 1.0, 0.18), width: 1.0 },
                        ..Default::default()
                    }),
                    text("Screen").size(12.5).color(p.text_muted),
                ]
                .spacing(8)
                .align_x(Alignment::Center);
                row![decline_btn, Space::new().width(Length::Fixed(30.0)), screen_btn, Space::new().width(Length::Fixed(30.0)), answer_btn]
                    .align_y(Alignment::Center)
                    .into()
            } else {
                row![decline_btn, Space::new().width(Length::Fixed(64.0)), answer_btn]
                    .align_y(Alignment::Center)
                    .into()
            }
        } else if screening.is_some() && !self.call_recording() {
            self.view_screening_controls()
        } else {
            let toggle_circle = |icon: &'static str, lbl: &'static str, active: bool, msg: Message| -> Element<'_, Message> {
                let bg = if active {
                    p.accent_soft
                } else {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.12)
                };
                let ink = if active { p.accent } else { p.text };
                column![
                    button(
                        container(enz_icon(icon).size(22.0).tint(ink).into_element())
                            .width(Length::Fixed(58.0))
                            .height(Length::Fixed(58.0))
                            .center_x(Length::Fixed(58.0))
                            .center_y(Length::Fixed(58.0)),
                    )
                    .on_press(msg)
                    .padding(0)
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(bg)),
                        border: Border {
                            color: if active {
                                Color { a: 0.38, ..ink }
                            } else {
                                Color::from_rgba(1.0, 1.0, 1.0, 0.14)
                            },
                            width: 1.0,
                            radius: 29.0.into(),
                        },
                        ..Default::default()
                    }),
                    text(lbl).size(11.5).color(p.text_muted),
                ]
                .spacing(6)
                .align_x(Alignment::Center)
                .into()
            };

            let hangup = button(
                container(enz_icon("phone-off").size(26.0).tint(Color::WHITE).into_element())
                    .width(Length::Fixed(68.0))
                    .height(Length::Fixed(68.0))
                    .center_x(Length::Fixed(68.0))
                    .center_y(Length::Fixed(68.0)),
            )
            .on_press(Message::CallHangup)
            .padding(0)
            .style(|_, _| button::Style {
                background: Some(Background::Color(Color::from_rgb8(0xE5, 0x39, 0x35))),
                border: Border {
                    radius: 34.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });

            // Hold / swap / merge, when the network offers them
            let mut extra = row![].spacing(28).align_y(Alignment::Center);
            let mut any_extra = false;
            if self.hw.call_other_state == "held" {
                extra = extra.push(toggle_circle("repeat", "Swap", false, Message::CallOp("swap")));
                any_extra = true;
                if self.hw.call_can_merge {
                    extra = extra.push(toggle_circle("git-merge", "Merge", false, Message::CallOp("merge")));
                }
            } else if self.hw.call_can_hold || self.hw.call_held {
                extra = extra.push(toggle_circle("pause", if self.hw.call_held { "Resume" } else { "Hold" }, self.hw.call_held, Message::CallOp("hold")));
                any_extra = true;
            }
            // recording (with a transcript), the phone's own calls where speech is recognised
            if self.hw.call_app.is_empty() && self.dictation_ok && self.hw.call_state == "active" {
                let on = self.call_recording();
                extra = extra.push(toggle_circle("circle-dot", if on { "Stop" } else { "Record" }, on, Message::Screen(crate::call_screen::ScreenMsg::Record)));
                any_extra = true;
            }
            let speaker_lbl = if self.hw.call_bluetooth { "Speaker (BT)" } else { "Speaker" };
            let can_open_app = !self.hw.call_app_component.is_empty();
            // (an app's notification-only call too: mute and speaker go through Android's audio)
            let main_row = {
                let mut r = row![toggle_circle(
                    if self.hw.call_muted { "mic-off" } else { "mic" },
                    "Mute",
                    self.hw.call_muted,
                    Message::CallToggleMute,
                )]
                .spacing(28)
                .align_y(Alignment::Center);
                // an app's call has no keypad (no tones to send): its own screen instead
                r = if self.hw.call_app.is_empty() {
                    r.push(toggle_circle("grid-3x3", "Keypad", self.call_keypad_open, Message::CallToggleKeypad))
                } else if can_open_app {
                    r.push(toggle_circle("external-link", "Open app", false, Message::CallOpenApp))
                } else {
                    r
                };
                r.push(toggle_circle("volume-2", speaker_lbl, self.hw.call_speaker, Message::CallToggleSpeaker))
            };
            column![main_row]
            .push(if any_extra {
                Element::from(column![Space::new().height(Length::Fixed(14.0)), extra])
            } else {
                Space::new().into()
            })
            .push(Space::new().height(Length::Fixed(18.0)))
            .push(hangup)
            .align_x(Alignment::Center)
            .into()
        };

        let call_fg = container(
            column![
                Space::new().height(Length::Fixed(top_inset + 26.0)),
                header,
                Space::new().height(Length::Fixed(14.0)),
                middle,
                controls,
                Space::new().height(Length::Fixed(NAV_BAR_H + 26.0)),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding([0, 22])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.56))),
            ..Default::default()
        });

        let layers = stack![
            wallpapers::wallpaper_view(self.config.wallpaper_id),
            call_fg,
        ];
        layers.into()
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
        let p = self.palette();
        let Some((_, title, dur, _)) = &self.call_ended else { return Space::new().into() };
        let mut col = column![
            Space::new().height(Length::Fixed(self.status_bar_h() + 26.0)),
            enz_badge("Call ended").tone(BadgeTone::Default).size(BadgeSize::Md).into_element(),
            Space::new().height(Length::Fixed(14.0)),
            container(enz_icon("phone-off").size(34.0).tint(p.text_muted).into_element())
                .width(Length::Fixed(86.0))
                .height(Length::Fixed(86.0))
                .center_x(Length::Fixed(86.0))
                .center_y(Length::Fixed(86.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.10))),
                    border: Border { radius: 43.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            Space::new().height(Length::Fixed(10.0)),
            text(title.as_str()).size(26.0).color(p.text),
        ]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fill);
        if !dur.is_empty() {
            col = col.push(text(dur.as_str()).size(14.0).color(p.text_muted));
        }
        let fg = container(col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.56))),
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
