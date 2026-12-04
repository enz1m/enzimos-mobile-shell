//! Messages (SMS via the Android bridge): conversation list → thread with bubbles →
//! compose bar at the bottom, like iOS Messages / Google Messages, in enzUI style.

use super::*;
use iced::widget::{Space, button, column, container, row, text, text_input};

impl PhoneShell {
    pub(crate) fn contact_name(&self, number: &str) -> Option<String> {
        let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
        let n = digits(number);
        if n.len() < 5 {
            return None;
        }
        self.contacts
            .iter()
            .find(|c| {
                let d = digits(&c.number);
                !d.is_empty() && (d.ends_with(&n[n.len().saturating_sub(8)..]) || n.ends_with(&d))
            })
            .map(|c| c.name.clone())
    }

    fn avatar<'a>(&self, label: &str, d: f32) -> Element<'a, Message> {
        let p = self.palette();
        let initial = label
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "#".into());
        let a = p.accent;
        let b = p.accent_pressed;
        container(text(initial).size(d * 0.42).color(Color::WHITE))
            .width(Length::Fixed(d))
            .height(Length::Fixed(d))
            .center_x(Length::Fixed(d))
            .center_y(Length::Fixed(d))
            .style(move |_| container::Style {
                background: Some(Background::Gradient(Gradient::Linear(
                    Linear::new(Radians(2.4)).add_stop(0.0, a).add_stop(1.0, b),
                ))),
                border: Border { radius: (d / 2.0).into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    fn msg_header<'a>(&'a self, title: String, back: Message, trailing: Option<Element<'a, Message>>) -> Element<'a, Message> {
        let p = self.palette();
        // The Messages app's list has no back / close button (Home gesture leaves the app)
        let top_level = matches!(back, Message::CloseBuiltin) && settings_app::settings_mode();
        let mut r = row![].spacing(12).align_y(Alignment::Center);
        if !top_level {
            r = r.push(enz_bar_icon_btn("chevron-left", back, &p));
        }
        let mut r = r
            .push(enz_text(title).size(TextSize::Title2).into_element())
            .push(Space::new().width(Length::Fill));
        if let Some(t) = trailing {
            r = r.push(t);
        }
        r.into()
    }

    fn compose_bar<'a>(&'a self) -> Element<'a, Message> {
        let p = self.palette();
        let can_send = !self.sms_body.trim().is_empty() && !self.sms_to.trim().is_empty();
        let input_style = move |_: &iced::Theme, status: text_input::Status| text_input::Style {
            background: Background::Color(p.surface_alt),
            border: Border {
                color: match status {
                    text_input::Status::Focused { .. } => p.accent,
                    _ => p.border,
                },
                width: 1.0,
                radius: 20.0.into(),
            },
            icon: p.text_muted,
            placeholder: p.text_subtle,
            value: p.text,
            selection: p.accent_soft,
        };
        let accent = p.accent;
        let idle = p.surface_alt;
        let mut send = button(
            container(enz_icon("arrow-up").size(18.0).tint(Color::WHITE).into_element())
                .width(Length::Fixed(38.0))
                .height(Length::Fixed(38.0))
                .center_x(Length::Fixed(38.0))
                .center_y(Length::Fixed(38.0)),
        )
        .padding(0)
        .style(move |_, _| button::Style {
            background: Some(Background::Color(if can_send { accent } else { idle })),
            border: Border { radius: 19.0.into(), ..Default::default() },
            ..Default::default()
        });
        if can_send {
            send = send.on_press(Message::SendSmsNow);
        }
        // Two SIMs: which one sends (tap to switch)
        let sim_chip: Option<Element<'a, Message>> = (self.sims.len() > 1).then(|| {
            let name = self
                .sims
                .iter()
                .find(|s| Some(s.sub_id) == self.sms_sim)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "SIM".into());
            let short: String = name.chars().take(10).collect();
            let (bg, fg, rim) = (p.surface_alt, p.text, p.border);
            button(
                row![
                    enz_icon("smartphone").size(13.0).tint(fg).into_element(),
                    text(short).size(12.0).color(fg),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .on_press(Message::CycleSmsSim)
            .padding([9, 10])
            .style(move |_, _| button::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: rim, width: 1.0, radius: 19.0.into() },
                ..Default::default()
            })
            .into()
        });
        let mut bar = row![].spacing(8).align_y(Alignment::Center);
        if let Some(chip) = sim_chip {
            bar = bar.push(chip);
        }
        // send later: the times beside Send
        let later = button(container(enz_icon("clock").size(16.0).tint(p.text_muted).into_element()).width(Length::Fixed(34.0)).height(Length::Fixed(38.0)).center_x(Length::Fixed(34.0)).center_y(Length::Fixed(38.0)))
            .on_press_maybe(can_send.then_some(Message::SmsLater(crate::sms_later::LaterMsg::Picker(!self.sms_later_picker))))
            .padding(0)
            .style(|_, _| button::Style::default());
        let bar = bar.push(
            text_input("Text message", &self.sms_body)
                .on_input(Message::SmsBodyChanged)
                .on_submit(Message::SendSmsNow)
                .padding([10, 16])
                .size(15.0)
                .width(Length::Fill)
                .style(input_style),
        )
        .push(later)
        .push(send);
        match self.view_later_picker() {
            Some(pk) => column![pk, bar].spacing(8).into(),
            None => bar.into(),
        }
    }

    pub(crate) fn view_messages_v2(&self) -> Element<'_, Message> {
        let p = self.palette();
        let body: Element<'_, Message> = if let Some(ref addr) = self.sms_thread {
            // ── Thread ──
            let name = self.contact_name(addr).unwrap_or_else(|| addr.clone());
            let mut msgs: Vec<&bridge::SmsEntry> = self.sms_list.iter().filter(|m| same_number(&m.address, addr)).collect();
            msgs.reverse(); // oldest first (provider returns newest first)
            let mut bubbles = column![].spacing(6).width(Length::Fill);
            for m in msgs {
                let (bg, fg) = if m.incoming {
                    (p.surface_alt, p.text)
                } else {
                    (p.accent, Color::WHITE)
                };
                // No max-width in this iced: estimate and wrap long messages at 260dp
                let est = m.body.chars().count() as f32 * 7.6 + 26.0;
                let bubble = container(text(m.body.clone()).size(15.0).color(fg))
                    .padding([9, 13])
                    .width(if est > 260.0 { Length::Fixed(260.0) } else { Length::Shrink })
                    .style(move |_| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { radius: 18.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                bubbles = bubbles.push(if m.incoming {
                    row![bubble, Space::new().width(Length::Fill)]
                } else {
                    row![Space::new().width(Length::Fill), bubble]
                });
            }
            // someone unknown whose texts look like a scam: say so, offer to block
            let known = self.contact_name(addr).is_some();
            let replied = self.sms_list.iter().any(|m| !m.incoming && same_number(&m.address, addr));
            let scam = !known && !replied && self.sms_list.iter().any(|m| m.incoming && same_number(&m.address, addr) && likely_scam(&m.body));
            if let Some(later) = self.view_later_bubbles(addr) {
                bubbles = bubbles.push(later);
            }
            if let Some(ref toast) = self.status_toast {
                bubbles = bubbles.push(
                    container(text(toast.clone()).size(11.5).color(p.text_subtle))
                        .width(Length::Fill)
                        .align_x(Alignment::End),
                );
            }
            let warn: Element<'_, Message> = if scam {
                let danger = p.danger;
                container(
                    column![
                        text("This may be a scam").size(14.5).color(danger),
                        text("Texts like this ask you to tap a link, pay a fee or share a code. Don't, unless you're sure who sent it.")
                            .size(12.5)
                            .color(p.text_muted),
                        enz_button("Block this sender", Message::BlockSender(addr.clone())).kind(ButtonKind::Secondary).icon("ban").into_element(),
                    ]
                    .spacing(6),
                )
                .padding(12)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.12, ..danger })),
                    border: Border { radius: 14.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
            } else {
                Space::new().height(Length::Fixed(0.0)).into()
            };
            column![
                self.msg_header(name, Message::CloseSmsThread, Some(self.avatar(addr, 34.0))),
                warn,
                mobile_scroll(bubbles).height(Length::Fill),
                self.compose_bar(),
            ]
            .spacing(12)
            .into()
        } else if self.sms_new {
            // ── New message ──
            let input_style = move |_: &iced::Theme, _s: text_input::Status| text_input::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border { radius: 0.0.into(), ..Default::default() },
                icon: p.text_muted,
                placeholder: p.text_subtle,
                value: p.text,
                selection: p.accent_soft,
            };
            let mut suggestions = column![].spacing(2);
            let q = self.sms_to.trim().to_lowercase();
            for c in self.contacts.iter().filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.number.contains(&q)).take(8) {
                suggestions = suggestions.push(
                    button(
                        row![
                            self.avatar(&c.name, 34.0),
                            column![text(c.name.clone()).size(14.5).color(p.text), text(c.number.clone()).size(12.0).color(p.text_muted)]
                                .spacing(1),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .on_press(Message::SmsToChanged(c.number.clone()))
                    .padding([6, 4])
                    .width(Length::Fill)
                    .style(|_, _| button::Style { background: None, ..Default::default() }),
                );
            }
            let hair = Color { a: 0.12, ..p.text };
            column![
                self.msg_header("New Message".into(), Message::CloseSmsThread, None),
                row![
                    text("To:").size(15.0).color(p.text_muted),
                    text_input("Name or number", &self.sms_to)
                        .on_input(Message::SmsToChanged)
                        .padding([8, 6])
                        .size(15.0)
                        .style(input_style),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                container(Space::new()).width(Length::Fill).height(Length::Fixed(1.0)).style(move |_| container::Style {
                    background: Some(Background::Color(hair)),
                    ..Default::default()
                }),
                mobile_scroll(suggestions).height(Length::Fill),
                self.compose_bar(),
            ]
            .spacing(10)
            .into()
        } else {
            // ── Conversation list ──
            let mut seen: Vec<&str> = Vec::new();
            let mut list = column![].spacing(2).width(Length::Fill);
            let mut hidden = 0;
            for m in &self.sms_list {
                if seen.iter().any(|a| same_number(a, &m.address)) {
                    continue;
                }
                seen.push(m.address.as_str());
                // known: a contact, or someone you've written to
                let contact = self.contact_name(&m.address);
                let known = contact.is_some() || self.sms_list.iter().any(|o| !o.incoming && same_number(&o.address, &m.address));
                if (self.sms_filter == 1 && !known) || (self.sms_filter == 2 && known) {
                    hidden += 1;
                    continue;
                }
                let scam = !known && self.sms_list.iter().any(|o| o.incoming && same_number(&o.address, &m.address) && likely_scam(&o.body));
                let name = contact.unwrap_or_else(|| m.address.clone());
                let pressed = p.overlay_pressed();
                list = list.push(
                    button(
                        row![
                            self.avatar(&name, 46.0),
                            column![
                                row![
                                    text(name).size(15.5).color(p.text),
                                    Space::new().width(Length::Fill),
                                    text(sms_when(&m.date)).size(11.5).color(p.text_subtle),
                                ]
                                .align_y(Alignment::Center),
                                if scam {
                                    Element::from(text("Possible scam").size(12.0).color(p.danger))
                                } else {
                                    Element::from(text(m.body.chars().take(80).collect::<String>()).size(13.0).color(p.text_muted))
                                },
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .on_press(Message::OpenSmsThread(m.address.clone()))
                    .padding([10, 6])
                    .width(Length::Fill)
                    .style(move |_, st| button::Style {
                        background: match st {
                            button::Status::Pressed => Some(Background::Color(pressed)),
                            _ => None,
                        },
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                );
            }
            let content: Element<'_, Message> = if seen.is_empty() || seen.len() == hidden {
                container(
                    column![
                        enz_icon("message-circle").size(40.0).tint(p.text_subtle).into_element(),
                        text("No conversations").size(17.0).color(p.text),
                        text("Messages you send and receive appear here").size(13.0).color(p.text_muted),
                        Space::new().height(Length::Fixed(8.0)),
                        enz_button("New Message", Message::NewSms).kind(ButtonKind::Accent).icon("pencil").into_element(),
                    ]
                    .spacing(6)
                    .align_x(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
            } else {
                mobile_scroll(list).height(Length::Fill).into()
            };
            let filter = self.st_segmented(vec![
                (None, "All".to_owned(), self.sms_filter == 0, Message::SmsFilter(0)),
                (None, "Known".to_owned(), self.sms_filter == 1, Message::SmsFilter(1)),
                (None, "Unknown".to_owned(), self.sms_filter == 2, Message::SmsFilter(2)),
            ]);
            column![
                self.msg_header(
                    "Messages".into(),
                    Message::CloseBuiltin,
                    Some(enz_bar_icon_btn("pencil", Message::NewSms, &p)),
                ),
                filter,
                content,
            ]
            .spacing(12)
            .into()
        };
        container(body)
            .padding(self.builtin_page_padding())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.background)),
                ..Default::default()
            })
            .into()
    }
}

/// A text that looks like a scam: from someone who isn't a contact, with a link (or a number to
/// call back) and the wording scams use (a parcel fee, a locked account, a prize, "verify").
/// One-time codes from a bank or a service aren't flagged: they carry no link.
pub(crate) fn likely_scam(body: &str) -> bool {
    let b = body.to_lowercase();
    let link = b.contains("http") || b.contains("www.") || [".ly/", ".co/", ".info", ".top/", ".xyz", ".click", ".link/", "bit.ly", "tinyurl"].iter().any(|t| b.contains(t));
    const WORDS: [&str; 26] = [
        "parcel", "package", "delivery", "redeliver", "customs fee", "shipping fee", "suspended", "locked", "unusual activity",
        "verify your", "confirm your", "update your", "account has been", "won", "winner", "prize", "claim", "gift card",
        "refund", "tax", "crypto", "bitcoin", "urgent", "final notice", "pay now", "click",
    ];
    let words = WORDS.iter().filter(|w| b.contains(*w)).count();
    (link && words >= 1) || words >= 3
}

/// The same phone number in different spellings: "0899529202", "+353899529202", "089 952 9202"
/// (Android stores whatever the network / sender used). Compares the last 9 digits.
pub(crate) fn same_number(a: &str, b: &str) -> bool {
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let (da, db) = (digits(a), digits(b));
    if da.len() < 7 || db.len() < 7 {
        return a.trim() == b.trim();
    }
    let tail = |d: &String| d[d.len().saturating_sub(9)..].to_owned();
    tail(&da) == tail(&db)
}

#[cfg(test)]
mod number_tests {
    use super::{likely_scam, same_number};
    #[test]
    fn scams_not_codes() {
        assert!(likely_scam("Your parcel is on hold, pay the customs fee at https://example.top/x"));
        assert!(!likely_scam("Your verification code is 482913. Don't share it."));
        assert!(!likely_scam("See you at 7?"));
    }

    #[test]
    fn spellings() {
        assert!(same_number("0851234567", "+353851234567"));
        assert!(same_number("085 123 4567", "+353 85 123 4567"));
        assert!(!same_number("0851234567", "+353857654321"));
        assert!(same_number("Sky", "Sky"));
        assert!(!same_number("Sky", "Vodafone"));
    }
}

/// A text's time for the list: "now", "5m", "3h", … (the provider gives epoch milliseconds;
/// a just-sent text is "now")
fn sms_when(date: &str) -> String {
    date.parse::<u64>()
        .map(|ms| notifications::format_relative_time(ms / 1000))
        .unwrap_or_else(|_| date.to_owned())
}
