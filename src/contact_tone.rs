//! A contact's own ringtone (Phone → Contacts → a person → Ringtone): Android's ringer plays it when
//! they call (`contacts.ringtone`); the choices are the phone's ringtones (`sound.list`).

use super::*;
use iced::widget::column;

#[derive(Debug, Clone)]
pub enum ToneMsg {
    Open(String, String),
    Loaded(String, Vec<(String, String)>),
    Pick(String),
    Done(Option<String>),
    Close,
}

#[derive(Debug, Default)]
pub struct Picker {
    pub number: String,
    pub name: String,
    pub current: String,
    /// (title, uri); "" first: the phone's ringtone
    pub items: Vec<(String, String)>,
    pub note: Option<String>,
}

fn svc(req: serde_json::Value) -> Option<serde_json::Value> {
    bridge::service(req, Duration::from_secs(8)).filter(|v| v["ok"] == true)
}

impl PhoneShell {
    pub(crate) fn update_contact_tone(&mut self, m: ToneMsg) -> Task<Message> {
        match m {
            ToneMsg::Open(number, name) => {
                self.contact_tone = Some(Picker { number: number.clone(), name, ..Default::default() });
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let current = svc(serde_json::json!({ "op": "contacts.ringtone_get", "number": number }))
                                .and_then(|v| v["uri"].as_str().map(str::to_owned))
                                .unwrap_or_default();
                            let items = svc(serde_json::json!({ "op": "sound.list", "kind": "ringtone" }))
                                .and_then(|v| v["items"].as_array().cloned())
                                .map(|a| a.iter().filter_map(|i| Some((i["title"].as_str()?.to_owned(), i["uri"].as_str()?.to_owned()))).collect())
                                .unwrap_or_default();
                            (current, items)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    |(c, i)| Message::ContactTone(ToneMsg::Loaded(c, i)),
                )
            }
            ToneMsg::Loaded(current, items) => {
                if let Some(p) = self.contact_tone.as_mut() {
                    p.current = current;
                    p.items = std::iter::once(("The phone's ringtone".to_owned(), String::new())).chain(items.into_iter().filter(|i| !i.1.is_empty())).collect();
                }
                Task::none()
            }
            ToneMsg::Pick(uri) => {
                let Some(p) = self.contact_tone.as_mut() else { return Task::none() };
                p.current = uri.clone();
                let number = p.number.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if !uri.is_empty() {
                                let _ = svc(serde_json::json!({ "op": "sound.preview", "kind": "ringtone", "uri": uri }));
                            }
                            match bridge::service(serde_json::json!({ "op": "contacts.ringtone", "number": number, "uri": uri }), Duration::from_secs(8)) {
                                Some(v) if v["ok"] == true => None,
                                Some(v) => Some(v["error"].as_str().unwrap_or("Not saved").to_owned()),
                                None => Some("The phone didn't answer".to_owned()),
                            }
                        })
                        .await
                        .unwrap_or(None)
                    },
                    |e| Message::ContactTone(ToneMsg::Done(e)),
                )
            }
            ToneMsg::Done(e) => {
                if let Some(p) = self.contact_tone.as_mut() {
                    p.note = e;
                }
                Task::none()
            }
            ToneMsg::Close => {
                let _ = std::thread::spawn(|| svc(serde_json::json!({ "op": "sound.stop" })));
                self.contact_tone = None;
                Task::none()
            }
        }
    }

    pub(crate) fn view_contact_tone(&self) -> Option<Element<'_, Message>> {
        let pk = self.contact_tone.as_ref()?;
        let p = self.palette();
        let mut list = column![].spacing(2);
        if pk.items.is_empty() {
            list = list.push(text("Loading…").size(14.0).color(p.text_muted));
        }
        for (title, uri) in &pk.items {
            let on = *uri == pk.current;
            list = list.push(
                button(
                    row![
                        text(title.clone()).size(15.5).color(p.text).width(Length::Fill),
                        if on { enz_icon("check").size(16.0).tint(p.accent).into_element() } else { Space::new().into() },
                    ]
                    .align_y(Alignment::Center),
                )
                .on_press(Message::ContactTone(ToneMsg::Pick(uri.clone())))
                .padding([12, 14])
                .width(Length::Fill)
                .style(|_, _| button::Style::default()),
            );
        }
        let mut col = column![
            row![
                text(format!("Ringtone for {}", pk.name)).size(20.0).color(p.text).width(Length::Fill),
                enz_button("Done", Message::ContactTone(ToneMsg::Close)).kind(ButtonKind::Accent).into_element(),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(12);
        if let Some(n) = &pk.note {
            col = col.push(text(n.clone()).size(13.0).color(p.danger));
        }
        Some(col.push(mobile_scroll(list).height(Length::Fill)).height(Length::Fill).into())
    }
}
