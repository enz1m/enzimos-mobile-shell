//! Settings → Network & Internet → Hotspot: share the mobile connection over Wi-Fi, its name and
//! password (EnzHotspot: Android's tethering). USB and Bluetooth tethering stay in Android's screen.

use super::*;
use iced::widget::{column, text_input};

#[derive(Debug, Clone)]
pub enum HotMsg {
    Load,
    Loaded(Option<serde_json::Value>),
    Set(bool),
    ShowPass(bool),
    Edit(bool),
    Name(String),
    Pass(String),
    Save,
    Done(Result<Option<serde_json::Value>, String>),
}

#[derive(Debug, Default)]
pub struct Hot {
    pub state: Option<serde_json::Value>,
    pub show_pass: bool,
    pub edit: Option<(String, String)>,
    pub note: Option<String>,
    pub busy: bool,
}

fn call(req: serde_json::Value, wait: u64) -> Result<Option<serde_json::Value>, String> {
    match bridge::service(req, Duration::from_secs(wait)) {
        Some(v) if v["ok"] == true => Ok(Some(v)),
        Some(v) => Err(v["error"].as_str().unwrap_or("Android said no").to_owned()),
        None => Err("The phone didn't answer".to_owned()),
    }
}

impl PhoneShell {
    pub(crate) fn update_hotspot(&mut self, m: HotMsg) -> Task<Message> {
        match m {
            HotMsg::Load => {
                return Task::perform(
                    async { tokio::task::spawn_blocking(|| call(serde_json::json!({ "op": "hotspot.state" }), 6).ok().flatten()).await.ok().flatten() },
                    |v| Message::Hotspot(HotMsg::Loaded(v)),
                );
            }
            HotMsg::Loaded(v) => self.hotspot.state = v,
            HotMsg::Set(on) => {
                self.hotspot.busy = true;
                self.hotspot.note = None;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            call(serde_json::json!({ "op": "hotspot.set", "on": on }), 15)?;
                            std::thread::sleep(Duration::from_millis(800));
                            call(serde_json::json!({ "op": "hotspot.state" }), 6)
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Hotspot(HotMsg::Done(r)),
                );
            }
            HotMsg::ShowPass(v) => self.hotspot.show_pass = v,
            HotMsg::Edit(on) => {
                self.hotspot.edit = on.then(|| {
                    let s = self.hotspot.state.as_ref();
                    (
                        s.and_then(|s| s["ssid"].as_str()).unwrap_or("").to_owned(),
                        s.and_then(|s| s["passphrase"].as_str()).unwrap_or("").to_owned(),
                    )
                });
            }
            HotMsg::Name(n) => {
                if let Some(e) = self.hotspot.edit.as_mut() {
                    e.0 = n;
                }
            }
            HotMsg::Pass(p) => {
                if let Some(e) = self.hotspot.edit.as_mut() {
                    e.1 = p;
                }
            }
            HotMsg::Save => {
                let Some((ssid, pass)) = self.hotspot.edit.clone() else { return Task::none() };
                self.hotspot.busy = true;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || call(serde_json::json!({ "op": "hotspot.config", "ssid": ssid, "passphrase": pass }), 8))
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Hotspot(HotMsg::Done(r)),
                );
            }
            HotMsg::Done(r) => {
                self.hotspot.busy = false;
                match r {
                    Ok(v) => {
                        if v.is_some() {
                            self.hotspot.state = v;
                        }
                        self.hotspot.edit = None;
                    }
                    Err(e) => self.hotspot.note = Some(e),
                }
            }
        }
        Task::none()
    }

    /// The hotspot's card (None until its state is read, or where Android won't say)
    pub(crate) fn view_hotspot(&self) -> Option<Element<'_, Message>> {
        let st = self.hotspot.state.as_ref()?;
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let on = st["on"] == true;
        let ssid = st["ssid"].as_str().unwrap_or("").to_owned();
        let pass = st["passphrase"].as_str().unwrap_or("").to_owned();
        let mut col = column![
            enz_preferences_row("Wi-Fi hotspot")
                .subtitle(if on { format!("On · {ssid}") } else { "Share the mobile connection over Wi-Fi".to_owned() })
                .icon("wifi")
                .tokens(row_toks)
                .switch(on, |v| Message::Hotspot(HotMsg::Set(v)))
                .into_element(),
        ]
        .spacing(2);
        match &self.hotspot.edit {
            Some((n, pw)) => {
                col = col.push(
                    column![
                        text_input("Name", n).on_input(|s| Message::Hotspot(HotMsg::Name(s))).padding([12, 14]).size(14.0).style(self.st_input_style()),
                        text_input("Password (8–63 characters)", pw).on_input(|s| Message::Hotspot(HotMsg::Pass(s))).padding([12, 14]).size(14.0).style(self.st_input_style()),
                        row![
                            enz_button("Save", Message::Hotspot(HotMsg::Save)).kind(ButtonKind::Accent).into_element(),
                            enz_button("Cancel", Message::Hotspot(HotMsg::Edit(false))).kind(ButtonKind::Secondary).into_element(),
                        ]
                        .spacing(8),
                    ]
                    .spacing(8)
                    .padding([10, 14]),
                );
            }
            None => {
                let shown = if st["open"] == true {
                    "No password".to_owned()
                } else if self.hotspot.show_pass {
                    pass
                } else {
                    "••••••••".to_owned()
                };
                col = col.push(self.st_divider());
                col = col.push(
                    row![
                        column![text(ssid).size(15.0).color(p.text), text(shown).size(13.0).color(p.text_muted)].spacing(2).width(Length::Fill),
                        enz_button(if self.hotspot.show_pass { "Hide" } else { "Show" }, Message::Hotspot(HotMsg::ShowPass(!self.hotspot.show_pass))).kind(ButtonKind::Quiet).into_element(),
                        enz_button("Change", Message::Hotspot(HotMsg::Edit(true))).kind(ButtonKind::Secondary).into_element(),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .padding([10, 14]),
                );
            }
        }
        if let Some(n) = &self.hotspot.note {
            col = col.push(container(text(n.clone()).size(12.5).color(p.danger)).padding([4, 14]));
        }
        Some(enz_preferences_group(col).bordered(true).into_element())
    }
}
