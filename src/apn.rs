//! Settings → SIM → Access Point Names. Credentials only exist in the current draft.
use super::*;
use crate::mobile_view::MobileMsg;
use iced::widget::{column, text, text_input};
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct State {
    list: Value,
    pub draft: Value,
    pub confirm: Option<&'static str>,
    error: Option<String>,
    busy: bool,
    serial: u64,
}

#[derive(Clone)]
pub enum Action {
    Open,
    Edit(i64),
    Field(&'static str, Value),
    Send(&'static str, i64),
    Reply(u64, Value),
}

// Iced messages may be inspected in debug builds. Never format form values.
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("APN")
    }
}

fn msg(action: Action) -> Message {
    Message::Mobile(MobileMsg::Apn(action))
}

fn draft(list: &Value, id: i64) -> Option<Value> {
    if id == -1 && list["add"] == true {
        return Some(
            json!({"id":-1, "mcc":list["mcc"], "mnc":list["mnc"], "type":"default",
            "authtype":"-1", "protocol":"IPV4V6", "roaming_protocol":"IPV4V6", "enabled":true}),
        );
    }
    list["rows"]
        .as_array()?
        .iter()
        .find(|r| r["id"] == id && r["editable"] == true)
        .cloned()
}

impl State {
    pub(crate) fn changed(&self) -> bool {
        let id = self.draft["id"].as_i64().unwrap_or(-1);
        draft(&self.list, id).as_ref() != Some(&self.draft)
    }
}

impl PhoneShell {
    pub(crate) fn update_apn(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Open => {
                self.apn = State {
                    serial: self.apn.serial + 1,
                    ..Default::default()
                };
                return Task::batch([
                    self.open_builtin_view(BuiltinView::Settings(SettingsPage::Apns)),
                    self.update_apn(Action::Send("list", -1)),
                ]);
            }
            Action::Reply(serial, response) => {
                if serial != self.apn.serial {
                    return Task::none();
                }
                self.apn.busy = false;
                if response["rows"].is_array() {
                    self.apn.list = response;
                    self.apn.error = None;
                    if self.builtin_view == BuiltinView::Settings(SettingsPage::ApnEditor) {
                        return self.open_builtin_view(BuiltinView::Settings(SettingsPage::Apns));
                    }
                } else {
                    self.apn.error = Some(
                        response["error"]
                            .as_str()
                            .unwrap_or("APNs unavailable. Try again.")
                            .into(),
                    );
                }
            }
            _ if self.apn.busy => (),
            Action::Edit(id) => {
                if let Some(fields) = draft(&self.apn.list, id) {
                    self.apn.draft = fields;
                    self.apn.error = None;
                    self.apn.confirm = None;
                    return self.open_builtin_view(BuiltinView::Settings(SettingsPage::ApnEditor));
                }
            }
            Action::Field(key, value) => {
                self.apn.draft[key] = value;
                self.apn.confirm = None;
                self.apn.error = None;
            }
            Action::Send(action, id) => {
                if matches!(action, "reset" | "delete") && self.apn.confirm != Some(action) {
                    self.apn.confirm = Some(action);
                    return Task::none();
                }
                self.apn.confirm = None;
                self.apn.error = None;
                self.apn.busy = true;
                self.apn.serial += 1;
                let serial = self.apn.serial;
                let mut request = json!({"op":"apn","action":action,"sub":self.sim_detail,"id":id});
                if action == "save" {
                    request["fields"] = self.apn.draft.clone();
                }
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            bridge::service(request, Duration::from_secs(30))
                        })
                        .await
                        .ok()
                        .flatten()
                        .unwrap_or_default()
                    },
                    move |reply| msg(Action::Reply(serial, reply)),
                );
            }
        }
        Task::none()
    }

    pub(crate) fn view_apns(&self) -> Element<'_, Message> {
        let list = &self.apn.list;
        let mut col = column![].spacing(10);
        if self.apn.busy {
            return self.st_note("Loading access points…");
        }
        if let Some(error) = &self.apn.error {
            col = col
                .push(text(error.clone()).color(self.palette().danger))
                .push(self.st_button(None, "Reload", StTone::Normal, msg(Action::Open)));
        }
        let Some(rows) = list["rows"].as_array() else {
            return col.into();
        };
        if list["add"] == true {
            col = col.push(self.st_button(
                Some("plus"),
                "Add APN",
                StTone::Accent,
                msg(Action::Edit(-1)),
            ));
        }
        if rows.is_empty() {
            col = col.push(self.st_note("No access points found for this SIM."));
        }
        for r in rows {
            let Some(id) = r["id"].as_i64() else { continue };
            let name = r["name"].as_str().unwrap_or_default();
            let status = if !r["enabled"].as_bool().unwrap_or(false) {
                "Off"
            } else if list["preferred"] == id {
                "Preferred"
            } else {
                r["type"].as_str().unwrap_or_default()
            };
            let apn = r["apn"].as_str().unwrap_or_default();
            let subtitle = if status.is_empty() {
                apn.to_owned()
            } else {
                format!("{apn} · {status}")
            };
            let preferred = list["preferred"] == id;
            let selectable = r["selectable"] == true;
            let icon = if preferred {
                "check"
            } else if selectable {
                "circle"
            } else {
                "globe"
            };
            let profile = enz_preferences_row(name.to_owned())
                .subtitle(subtitle)
                .icon(icon)
                .tokens(mobile_pref_row_tokens())
                .into_element();
            // Keep the edit target outside the selection button.
            let profile = if selectable && !preferred {
                let pressed = self.palette().surface_selected;
                button(profile)
                    .padding(0)
                    .width(Length::Fill)
                    .on_press(msg(Action::Send("select", id)))
                    .style(move |_, status| button::Style {
                        background: matches!(status, button::Status::Pressed)
                            .then_some(Background::Color(pressed)),
                        ..Default::default()
                    })
                    .into()
            } else {
                profile
            };
            let mut line = row![profile].align_y(Alignment::Center);
            if r["editable"] == true {
                line = line.push(enz_bar_icon_btn(
                    "edit",
                    msg(Action::Edit(id)),
                    &self.palette(),
                ));
            }
            col = col.push(self.st_card(line));
        }
        col.push(self.st_card(self.st_action_row(
            "rotate-ccw",
            if self.apn.confirm == Some("reset") {
                "Tap again to reset"
            } else {
                "Reset to default"
            },
            Some("Remove custom APNs and restore carrier settings".into()),
            StTone::Destructive,
            msg(Action::Send("reset", -1)),
        )))
        .into()
    }

    pub(crate) fn view_apn_editor(&self) -> Element<'_, Message> {
        if self.apn.confirm == Some("discard") {
            return column![
                text("Discard access point changes?"),
                enz_button("Keep editing", Message::SettingsKeyBack).into_element(),
                enz_button("Discard", Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Apns)))
                    .kind(ButtonKind::Destructive).into_element(),
            ].spacing(12).into();
        }
        let d = &self.apn.draft;
        let id = d["id"].as_i64().unwrap_or(-1);
        let mut col = column![].spacing(10);
        let field = |key: &'static str, label: &'static str| {
            let hint = if matches!(key, "user" | "password")
                && d["credentials"] == true
                && d["clear"] != true
            {
                "Leave blank to keep"
            } else {
                ""
            };
            self.st_field(
                label,
                None,
                text_input(hint, d[key].as_str().unwrap_or_default())
                    .purpose(if matches!(key, "mcc" | "mnc" | "port" | "mmsport") {
                        iced::advanced::input_method::Purpose::Digits
                    } else {
                        iced::advanced::input_method::Purpose::Normal
                    })
                    .secure(key == "password")
                    .padding([12, 14])
                    .size(16)
                    .style(self.st_input_style())
                    .on_input(move |v| msg(Action::Field(key, Value::String(v)))),
            )
        };
        let toggle = |key: &'static str, label: &'static str| {
            enz_preferences_row(label)
                .tokens(mobile_pref_row_tokens())
                .switch(d[key] == true, move |v| {
                    msg(Action::Field(key, Value::Bool(v)))
                })
                .into_element()
        };
        col = col
            .push(
                self.st_card(
                    column![
                        field("name", "Name"),
                        field("apn", "APN"),
                        toggle("enabled", "Enabled")
                    ]
                    .padding(10),
                ),
            )
            .push(self.st_section("Network"))
            .push(
                self.st_card(
                    column![
                        field("mcc", "MCC"),
                        field("mnc", "MNC"),
                        field("type", "APN types (comma separated)"),
                        field("proxy", "Proxy"),
                        field("port", "Port")
                    ]
                    .padding(10),
                ),
            );
        let mut auth =
            column![field("user", "Username"), field("password", "Password")].padding(10);
        if d["credentials"] == true {
            auth = auth.push(toggle("clear", "Clear stored credentials"));
        }
        let choices = |key: &'static str, label: &'static str, items: &[(&str, &str)]| {
            self.st_field(
                label,
                None,
                items.chunks(3).fold(column![].spacing(6), |col, group| {
                    col.push(
                        self.st_segmented(
                            group
                                .iter()
                                .map(|&(v, name)| {
                                    (
                                        None,
                                        name.to_owned(),
                                        d[key] == v,
                                        msg(Action::Field(key, json!(v))),
                                    )
                                })
                                .collect(),
                        ),
                    )
                }),
            )
        };
        let protocols = [("IP", "IPv4"), ("IPV6", "IPv6"), ("IPV4V6", "IPv4/IPv6")];
        col = col
            .push(self.st_section("Authentication"))
            .push(self.st_card(auth.push(choices(
                "authtype",
                "Authentication type",
                &[
                    ("-1", "Auto"),
                    ("0", "None"),
                    ("1", "PAP"),
                    ("2", "CHAP"),
                    ("3", "PAP or CHAP"),
                ],
            ))))
            .push(self.st_section("MMS"))
            .push(
                self.st_card(
                    column![
                        field("mmsc", "MMSC"),
                        field("mmsproxy", "MMS proxy"),
                        field("mmsport", "MMS port")
                    ]
                    .padding(10),
                ),
            )
            .push(
                self.st_card(
                    column![
                        choices("protocol", "Protocol", &protocols),
                        choices("roaming_protocol", "Roaming protocol", &protocols)
                    ]
                    .padding(10),
                ),
            );
        if let Some(error) = &self.apn.error {
            col = col.push(text(error.clone()).color(self.palette().danger));
        }
        col = col.push(self.st_button(
            None,
            if self.apn.busy { "Saving…" } else { "Save" },
            StTone::Accent,
            msg(Action::Send("save", id)),
        ));
        if id >= 0 {
            col = col.push(self.st_button(
                None,
                if self.apn.confirm == Some("delete") {
                    "Tap again to delete"
                } else {
                    "Delete APN"
                },
                StTone::Destructive,
                msg(Action::Send("delete", id)),
            ));
        }
        col.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_changed_access_points_need_confirmation() {
        let list = json!({"add":true,"rows":[{"id":2,"editable":true,"name":"old"}]});
        for id in [-1, 2] {
            let mut state = State {
                list: list.clone(),
                draft: draft(&list, id).unwrap(),
                ..Default::default()
            };
            assert!(!state.changed());
            state.draft["name"] = json!("new");
            assert!(state.changed());
        }
    }

    #[test]
    fn apn_drafts_respect_sim_and_carrier_policy() {
        let list = json!({"add":true,"mcc":"001","mnc":"01","rows":[{"id":2,"editable":false}]});
        let new = draft(&list, -1).unwrap();
        assert_eq!(new["mnc"], "01");
        assert!(draft(&list, 2).is_none());
        assert!(draft(&json!({"add":false}), -1).is_none());
        assert_eq!(
            format!("{:?}", Action::Field("password", json!("secret"))),
            "APN"
        );
    }
}
