//! Messages: send a text later (an exact Android alarm sends it: EnzSmsLater). The clock beside
//! Send offers times; scheduled texts show at the end of the conversation with Cancel.

use super::*;
use iced::widget::column;

#[derive(Debug, Clone)]
pub enum LaterMsg {
    Picker(bool),
    Schedule(i64),
    Load,
    Loaded(Vec<serde_json::Value>),
    Cancel(i64),
    Done(Option<String>),
}

fn svc(req: serde_json::Value) -> Result<serde_json::Value, String> {
    match bridge::service(req, Duration::from_secs(6)) {
        Some(v) if v["ok"] == true => Ok(v),
        Some(v) => Err(v["error"].as_str().unwrap_or("not scheduled").to_owned()),
        None => Err("The phone didn't answer".to_owned()),
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl PhoneShell {
    pub(crate) fn update_sms_later(&mut self, m: LaterMsg) -> Task<Message> {
        match m {
            LaterMsg::Picker(v) => self.sms_later_picker = v,
            LaterMsg::Schedule(at) => {
                let (number, body) = (self.sms_to.trim().to_owned(), self.sms_body.trim().to_owned());
                if number.is_empty() || body.is_empty() {
                    return Task::none();
                }
                self.sms_later_picker = false;
                self.sms_body.clear();
                let id = (now_secs() & 0x0fff_ffff) as i64;
                let sub = self.sms_sim.unwrap_or(-1);
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            svc(serde_json::json!({ "op": "smslater.set", "id": id, "at": at * 1000, "number": number, "body": body, "sub": sub })).err()
                        })
                        .await
                        .unwrap_or(None)
                    },
                    |e| Message::SmsLater(LaterMsg::Done(e)),
                );
            }
            LaterMsg::Load => {
                return Task::perform(
                    async {
                        tokio::task::spawn_blocking(|| svc(serde_json::json!({ "op": "smslater.list" })).ok().and_then(|v| v["items"].as_array().cloned()).unwrap_or_default())
                            .await
                            .unwrap_or_default()
                    },
                    |v| Message::SmsLater(LaterMsg::Loaded(v)),
                );
            }
            LaterMsg::Loaded(v) => self.sms_later = v,
            LaterMsg::Cancel(id) => {
                return Task::perform(
                    async move { tokio::task::spawn_blocking(move || svc(serde_json::json!({ "op": "smslater.cancel", "id": id })).err()).await.unwrap_or(None) },
                    |e| Message::SmsLater(LaterMsg::Done(e)),
                );
            }
            LaterMsg::Done(e) => {
                if let Some(e) = e {
                    self.status_toast = Some(e);
                }
                return self.update_sms_later(LaterMsg::Load);
            }
        }
        Task::none()
    }

    fn later_label(&self, at: i64) -> String {
        let off = self.utc_offset_sec();
        let mins = (at + off).rem_euclid(86400) / 60;
        let time = home::fmt_time((mins / 60) as u32, (mins % 60) as u32, self.hw.time_24h);
        match (at + off).div_euclid(86400) - (now_secs() + off).div_euclid(86400) {
            0 => format!("today {time}"),
            1 => format!("tomorrow {time}"),
            n => format!("in {n} days, {time}"),
        }
    }

    /// The times offered (in an hour, this evening, tomorrow morning)
    pub(crate) fn view_later_picker(&self) -> Option<Element<'_, Message>> {
        if !self.sms_later_picker {
            return None;
        }
        let now = now_secs();
        let t = home::local_now(self.utc_offset_sec());
        let midnight = now - i64::from(t.hour) * 3600 - i64::from(t.minute) * 60 - i64::from(t.second);
        let mut opts = vec![("In an hour".to_owned(), now + 3600)];
        if t.hour < 20 {
            opts.push(("Tonight 20:00".to_owned(), midnight + 20 * 3600));
        }
        opts.push(("Tomorrow 9:00".to_owned(), midnight + 24 * 3600 + 9 * 3600));
        let mut r = row![text("Send").size(13.0).color(self.palette().text_muted)].spacing(8).align_y(Alignment::Center);
        for (label, at) in opts {
            r = r.push(enz_button(label, Message::SmsLater(LaterMsg::Schedule(at))).kind(ButtonKind::Secondary).into_element());
        }
        Some(iced::widget::scrollable(r).direction(iced::widget::scrollable::Direction::Horizontal(iced::widget::scrollable::Scrollbar::new().width(0).scroller_width(0))).into())
    }

    /// This conversation's scheduled texts (dashed bubbles with Cancel)
    pub(crate) fn view_later_bubbles(&self, addr: &str) -> Option<Element<'_, Message>> {
        let p = self.palette();
        let mine: Vec<&serde_json::Value> = self.sms_later.iter().filter(|v| crate::messages_view::same_number(v["number"].as_str().unwrap_or(""), addr)).collect();
        if mine.is_empty() {
            return None;
        }
        let mut col = column![].spacing(6);
        for v in mine {
            let at = v["at"].as_i64().unwrap_or(0) / 1000;
            let id = v["id"].as_i64().unwrap_or(-1);
            let accent = p.accent;
            col = col.push(
                row![
                    Space::new().width(Length::Fill),
                    container(
                        column![
                            text(v["body"].as_str().unwrap_or("").to_owned()).size(15.0).color(p.text),
                            row![
                                text(format!("Sends {}", self.later_label(at))).size(11.5).color(p.text_muted),
                                enz_button("Cancel", Message::SmsLater(LaterMsg::Cancel(id))).kind(ButtonKind::Quiet).into_element(),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                        ]
                        .spacing(2),
                    )
                    .padding([9, 13])
                    .width(Length::Shrink)
                    .style(move |_| container::Style { border: Border { radius: 18.0.into(), width: 1.5, color: Color { a: 0.6, ..accent } }, ..Default::default() }),
                ],
            );
        }
        Some(col.into())
    }
}
