//! Settings → SIMs & mobile network, and each SIM's own page.
//!
//! Which SIM calls / texts / mobile data use, mobile data, and per SIM: on/off, name, number,
//! roaming, preferred network type, 4G calling and Wi-Fi calling (where the carrier offers
//! them), data used this month. State comes from the bridge (`GetMobileInfo`, Android's
//! telephony); changes go back as `SetSimSetting` (root helper on the Android side) and the page
//! reloads shortly after.

use super::*;
use iced::widget::{Space, button, column, container, row, text, text_input};

#[derive(Debug, Clone)]
pub enum MobileMsg {
    Apn(apn::Action),
    Loaded(Vec<bridge::MobileInfo>),
    Refresh,
    /// (SIM, setting, value) — see the bridge's set_sim_setting
    Set(i32, &'static str, String),
    OpenSim(i32),
    NameDraft(String),
    SaveName,
    NumberDraft(String),
    SaveNumber,
    /// Callers not in Contacts: 0 ring, 1 screen, 2 silence
    UnknownCallers(u8),
    /// The answering machine after this many seconds of ringing (0 off)
    AnsweringMachine(u32),
    /// Call recording announced in the call
    AnnounceRecording(bool),
}

impl PhoneShell {
    pub(crate) fn load_mobile_info_task() -> Task<Message> {
        fetch_items(BridgeCommand::GetMobileInfo, |l| Message::Mobile(MobileMsg::Loaded(l)))
    }

    pub(crate) fn update_mobile(&mut self, msg: MobileMsg) -> Task<Message> {
        match msg {
            MobileMsg::Apn(action) => self.update_apn(action),
            MobileMsg::Loaded(mut list) => {
                if let Some(info) = list.pop() {
                    self.mobile = Some(info);
                }
                // Phone keypad: start on the default calling SIM (or the first, when it asks)
                let ok = self.call_sim.map(|c| self.enabled_sims().iter().any(|s| s.sub_id == c)).unwrap_or(false);
                if !ok {
                    let def = self.mobile.as_ref().map(|m| m.default_voice).unwrap_or(-1);
                    let sims = self.enabled_sims();
                    self.call_sim = sims.iter().find(|s| s.sub_id == def).or(sims.first()).map(|s| s.sub_id);
                }
                self.mobile_busy = None;
                Task::none()
            }
            MobileMsg::Refresh => Self::load_mobile_info_task(),
            MobileMsg::UnknownCallers(v) => {
                self.config.unknown_callers = v;
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            MobileMsg::AnnounceRecording(on) => {
                self.config.announce_recording = on;
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            MobileMsg::AnsweringMachine(s) => {
                self.config.answering_machine_s = s;
                desktop_apps::save_config(&self.config);
                Task::none()
            }
            MobileMsg::Set(sub, key, value) => {
                // Show the change right away; the reload confirms it
                if let Some(info) = self.mobile.as_mut() {
                    match key {
                        "default_data" => info.default_data = sub,
                        "default_voice" => info.default_voice = sub,
                        "default_sms" => info.default_sms = sub,
                        _ => {}
                    }
                    if let Some(sim) = info.sims.iter_mut().find(|s| s.sub_id == sub) {
                        let on = value == "1";
                        match key {
                            "roaming" => sim.roaming_allowed = on,
                            "enabled" => sim.enabled = on,
                            "volte" => sim.volte = on,
                            "wfc" => sim.wfc = on,
                            "network" => sim.pref_network = value.split(':').nth(1).unwrap_or("").to_owned(),
                            "name" => sim.name = value.clone(),
                            _ => {}
                        }
                    }
                }
                self.mobile_busy = Some(key.to_owned());
                bridge::send_command(&BridgeCommand::SetSimSetting { sub_id: sub, key: key.to_owned(), value });
                // Telephony takes a moment (turning a SIM on / off: several seconds)
                let wait = if key == "enabled" { 4000 } else { 1200 };
                Task::perform(
                    async move { tokio::time::sleep(Duration::from_millis(wait)).await },
                    |_| Message::Mobile(MobileMsg::Refresh),
                )
            }
            MobileMsg::OpenSim(sub) => {
                self.sim_detail = sub;
                let sim = self.sim(sub);
                self.sim_name_draft = sim.map(|s| s.name.clone()).unwrap_or_default();
                self.sim_number_draft = self.sim_number(sub);
                self.open_builtin_view(BuiltinView::Settings(SettingsPage::SimDetail))
            }
            MobileMsg::NameDraft(s) => {
                self.sim_name_draft = s.chars().take(30).collect();
                Task::none()
            }
            MobileMsg::SaveName => {
                let name = self.sim_name_draft.trim().to_owned();
                if name.is_empty() {
                    return Task::none();
                }
                self.update_mobile(MobileMsg::Set(self.sim_detail, "name", name))
            }
            MobileMsg::NumberDraft(s) => {
                self.sim_number_draft =
                    s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '+' | ' ')).take(20).collect();
                Task::none()
            }
            MobileMsg::SaveNumber => {
                let key = self.sim_detail.to_string();
                let n = self.sim_number_draft.trim().to_owned();
                if n.is_empty() {
                    self.config.sim_numbers.remove(&key);
                } else {
                    self.config.sim_numbers.insert(key, n);
                }
                desktop_apps::save_config(&self.config);
                Task::none()
            }
        }
    }

    pub(crate) fn enabled_sims(&self) -> Vec<&bridge::SimInfo> {
        self.mobile.as_ref().map(|m| m.sims.iter().filter(|s| s.enabled).collect()).unwrap_or_default()
    }

    /// Phone keypad, left of the call button: which SIM calls (two SIMs; tap to switch)
    pub(crate) fn call_sim_chip(&self) -> Element<'_, Message> {
        let sims = self.enabled_sims();
        let Some(sim) = sims.iter().find(|s| Some(s.sub_id) == self.call_sim).filter(|_| sims.len() > 1) else {
            return Space::new().width(Length::Fixed(72.0)).into();
        };
        let p = self.palette();
        let (bg, fg) = (p.surface_alt, p.text);
        button(
            column![
                enz_icon("smartphone").size(16.0).tint(fg).into_element(),
                text(self.sim_label(sim)).size(10.5).color(fg),
            ]
            .spacing(3)
            .align_x(Alignment::Center),
        )
        .on_press(Message::CycleCallSim)
        .width(Length::Fixed(72.0))
        .padding([10, 4])
        .style(move |_, _| button::Style {
            background: Some(Background::Color(bg)),
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// A SIM's short name for chips and choices: its name, or "SIM 2" when another SIM in use has
    /// the same name (two SIMs of one carrier) or it has none
    pub(crate) fn sim_label(&self, sim: &bridge::SimInfo) -> String {
        let twin = self.enabled_sims().iter().any(|o| o.sub_id != sim.sub_id && o.name.trim() == sim.name.trim());
        if twin || sim.name.trim().is_empty() { format!("SIM {}", sim.slot + 1) } else { short(&sim.name) }
    }

    pub(crate) fn sim(&self, sub: i32) -> Option<&bridge::SimInfo> {
        self.mobile.as_ref()?.sims.iter().find(|s| s.sub_id == sub)
    }

    /// The SIM's number: what the SIM reports, else what the user entered
    pub(crate) fn sim_number(&self, sub: i32) -> String {
        self.config
            .sim_numbers
            .get(&sub.to_string())
            .cloned()
            .filter(|n| !n.is_empty())
            .or_else(|| self.sim(sub).map(|s| s.number.clone()).filter(|n| !n.is_empty()))
            .unwrap_or_default()
    }

    /// Hub subtitle: the SIMs in use
    pub(crate) fn mobile_hub_subtitle(&self) -> String {
        match &self.mobile {
            Some(info) => {
                let mut names: Vec<&str> = info.sims.iter().filter(|s| s.enabled).map(|s| s.name.as_str()).collect();
                let n = names.len();
                names.dedup();
                match (n, names.len()) {
                    (0, _) => "No SIM".to_owned(),
                    // two SIMs of one carrier
                    (n, 1) if n > 1 => format!("{n} SIMs · {}", names[0]),
                    _ => names.join(" · "),
                }
            }
            None => "SIMs, calls, texts, mobile data".to_owned(),
        }
    }

    fn sim_status_line(sim: &bridge::SimInfo) -> String {
        if !sim.enabled {
            return "Off".to_owned();
        }
        let mut parts = vec![sim.carrier.clone()];
        if !sim.network.is_empty() {
            parts.push(sim.network.clone());
        }
        if sim.roaming_now {
            parts.push("Roaming".to_owned());
        }
        parts.retain(|p| !p.is_empty());
        if parts.is_empty() { "No service".to_owned() } else { parts.join(" · ") }
    }

    fn chip_row<'a>(&self, label: &'a str, chips: Vec<(String, bool, Message)>) -> Element<'a, Message> {
        let p = self.palette();
        let seg = self.st_segmented(chips.into_iter().map(|(l, on, m)| (None, l, on, m)).collect());
        column![text(label).size(14.0).color(p.text), seg].spacing(8).padding([4, 2]).into()
    }

    /// Settings → SIMs & mobile network
    pub(crate) fn view_mobile_settings(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let Some(info) = &self.mobile else {
            return enz_text("Loading…").size(TextSize::Caption).tone(TextTone::Muted).into_element();
        };

        // SIM cards
        let mut sims = column![].spacing(2).width(Length::Fill);
        for (i, sim) in info.sims.iter().enumerate() {
            if i > 0 {
                sims = sims.push(self.hub_divider());
            }
            let slot = format!("SIM {}", sim.slot + 1);
            let sub = format!("{slot} · {}", Self::sim_status_line(sim));
            let color = if sim.enabled { settings_apps::HUB_GREEN } else { settings_apps::HUB_SLATE };
            sims = sims.push(self.hub_row(&sim.name, sub, "smartphone", color, Message::Mobile(MobileMsg::OpenSim(sim.sub_id))));
        }
        let sims: Element<'_, Message> = if info.sims.is_empty() {
            enz_text("No SIM card").size(TextSize::Caption).tone(TextTone::Muted).into_element()
        } else {
            enz_preferences_group(sims).bordered(true).into_element()
        };

        // Which SIM does what (with two SIMs on)
        let on: Vec<&bridge::SimInfo> = info.sims.iter().filter(|s| s.enabled).collect();
        let prefs: Element<'_, Message> = if on.len() > 1 {
            let pick = |key: &'static str, current: i32, ask: bool| -> Vec<(String, bool, Message)> {
                let mut v = Vec::new();
                if ask {
                    v.push(("Ask".to_owned(), current < 0, Message::Mobile(MobileMsg::Set(-1, key, String::new()))));
                }
                for s in &on {
                    v.push((self.sim_label(s), current == s.sub_id, Message::Mobile(MobileMsg::Set(s.sub_id, key, String::new()))));
                }
                v
            };
            enz_preferences_group(
                column![
                    self.chip_row("Calls", pick("default_voice", info.default_voice, true)),
                    self.chip_row("Texts", pick("default_sms", info.default_sms, false)),
                    self.chip_row("Mobile data", pick("default_data", info.default_data, false)),
                ]
                .spacing(14)
                .padding([12, 14]),
            )
            .bordered(true)
            .into_element()
        } else {
            Space::new().height(Length::Fixed(0.0)).into()
        };

        // Mobile data
        let data_sim = info.sims.iter().find(|s| s.sub_id == info.default_data);
        let used = data_sim.and_then(|s| s.data_used).map(human_bytes);
        let data = enz_preferences_group(
            column![
                enz_preferences_row("Mobile data")
                    .subtitle(match (data_sim, self.hw.mobile_data_enabled) {
                        (Some(s), true) => format!("On · {}", self.sim_label(s)),
                        (_, true) => "On".to_owned(),
                        _ => "Off".to_owned(),
                    })
                    .icon("radio")
                    .tokens(row_toks)
                    .switch(self.hw.mobile_data_enabled, |_| Message::ToggleMobileData)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Used this month")
                    .subtitle(used.unwrap_or_else(|| "—".to_owned()))
                    .icon("chart-column")
                    .tokens(row_toks)
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        // Texts
        let sms = enz_preferences_group(
            column![
                enz_preferences_row("Messages app")
                    .subtitle(if info.sms_app {
                        "enzUI Messages receives and sends texts"
                    } else {
                        "Another app handles texts"
                    })
                    .icon("message-circle")
                    .tokens(row_toks)
                    .into_element(),
            ],
        )
        .bordered(true)
        .into_element();

        // Calls: screening and the answering machine (call_screen.rs), where speech is recognised
        let calls: Element<'_, Message> = if self.dictation_ok {
            let u = self.config.unknown_callers;
            let a = self.config.answering_machine_s;
            enz_preferences_group(
                column![
                    self.chip_row(
                        "Callers not in Contacts",
                        vec![
                            ("Ring".to_owned(), u == 0, Message::Mobile(MobileMsg::UnknownCallers(0))),
                            ("Screen".to_owned(), u == 1, Message::Mobile(MobileMsg::UnknownCallers(1))),
                            ("Silence".to_owned(), u == 2, Message::Mobile(MobileMsg::UnknownCallers(2))),
                        ],
                    ),
                    self.chip_row(
                        "Take a message when you don't answer",
                        vec![
                            ("Off".to_owned(), a == 0, Message::Mobile(MobileMsg::AnsweringMachine(0))),
                            ("After 15 s".to_owned(), a == 15, Message::Mobile(MobileMsg::AnsweringMachine(15))),
                            ("After 25 s".to_owned(), a == 25, Message::Mobile(MobileMsg::AnsweringMachine(25))),
                        ],
                    ),
                    enz_preferences_row("Announce call recording")
                        .subtitle("The phone says \"this call is being recorded\" when you tap Record")
                        .tokens(row_toks)
                        .switch(self.config.announce_recording, |v| Message::Mobile(MobileMsg::AnnounceRecording(v)))
                        .into_element(),
                    text(
                        "Screen answers for you with the microphone off and shows what the caller says; \
                         Pick up turns it into a call. A message is kept as text under the call in \
                         Recents. Recognised on the phone; no audio is kept. Off: the carrier's voicemail \
                         (which may answer first).",
                    )
                    .size(12.0)
                    .color(p.text_subtle),
                ]
                .spacing(14)
                .padding([12, 14]),
            )
            .bordered(true)
            .into_element()
        } else {
            Space::new().height(Length::Fixed(0.0)).into()
        };

        let mut col = column![self.st_section("SIMs"), sims].spacing(8);
        if self.dictation_ok {
            col = col.push(self.st_section("Calls")).push(calls);
        }
        if on.len() > 1 {
            col = col.push(self.st_section("Preferred SIM")).push(prefs);
        }
        col.push(self.st_section("Mobile data"))
            .push(data)
            .push(self.st_section("Texts"))
            .push(sms)
            .push(
                text("Tap a SIM for its name, number, roaming, network type and calling options.")
                    .size(12.0)
                    .color(p.text_subtle),
            )
            .into()
    }

    /// Settings → SIMs & mobile network → one SIM
    pub(crate) fn view_sim_detail(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let Some(sim) = self.sim(self.sim_detail) else {
            return enz_text("This SIM is no longer available")
                .size(TextSize::Caption)
                .tone(TextTone::Muted)
                .into_element();
        };
        let sub = sim.sub_id;
        let flag = |b: bool| if b { "1".to_owned() } else { "0".to_owned() };

        let input_style = move |_: &iced::Theme, status: text_input::Status| text_input::Style {
            background: Background::Color(p.surface_alt),
            border: Border {
                color: match status {
                    text_input::Status::Focused { .. } => p.accent,
                    _ => p.border,
                },
                width: 1.0,
                radius: 12.0.into(),
            },
            icon: p.text_muted,
            placeholder: p.text_subtle,
            value: p.text,
            selection: p.accent_soft,
        };
        let edit = |label: &'static str, value: &str, placeholder: &'static str, on: fn(String) -> MobileMsg, save: MobileMsg, dirty: bool| -> Element<'_, Message> {
            let mut b = button(
                container(text("Save").size(15.0).color(if dirty { crate::settings_ui::ink_on(p.accent) } else { p.text_subtle }))
                    .center_y(Length::Fixed(46.0)),
            )
                .padding([0, 18])
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(if dirty { p.accent } else { p.surface_alt })),
                    border: Border { radius: 14.0.into(), ..Default::default() },
                    ..Default::default()
                });
            let submit = Message::Mobile(save.clone());
            if dirty {
                b = b.on_press(Message::Mobile(save));
            }
            column![
                text(label).size(14.0).color(p.text),
                row![
                    text_input(placeholder, value)
                        .on_input(move |s| Message::Mobile(on(s)))
                        .on_submit(submit)
                        .padding([13, 14])
                        .size(16.0)
                        .width(Length::Fill)
                        .style(input_style),
                    b,
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(6)
            .into()
        };

        // On / off
        let power = enz_preferences_group(
            column![
                enz_preferences_row("Use this SIM")
                    .subtitle(if sim.enabled {
                        format!("SIM {} · {}", sim.slot + 1, Self::sim_status_line(sim))
                    } else {
                        "Off: no calls, texts or data on this SIM".to_owned()
                    })
                    .icon("smartphone")
                    .tokens(row_toks)
                    .switch(sim.enabled, move |v| Message::Mobile(MobileMsg::Set(sub, "enabled", flag(v))))
                    .into_element(),
            ],
        )
        .bordered(true)
        .into_element();

        let number_now = self.sim_number(sub);
        let identity = enz_preferences_group(
            column![
                edit("Name", &self.sim_name_draft, "SIM name", MobileMsg::NameDraft, MobileMsg::SaveName,
                    self.sim_name_draft.trim() != sim.name && !self.sim_name_draft.trim().is_empty()),
                edit("My number", &self.sim_number_draft, "Not on the SIM: add it", MobileMsg::NumberDraft, MobileMsg::SaveNumber,
                    self.sim_number_draft.trim() != number_now),
            ]
            .spacing(14)
            .padding([12, 14]),
        )
        .bordered(true)
        .into_element();

        let mut col = column![power].spacing(8);
        col = col.push(self.st_section("Name & number")).push(identity);
        if !sim.enabled {
            return col.into();
        }

        // Mobile data on this SIM
        let data = enz_preferences_group(
            column![
                enz_preferences_row("Roaming")
                    .subtitle(if sim.roaming_now {
                        "Roaming now · mobile data abroad"
                    } else {
                        "Use mobile data abroad (charges may apply)"
                    })
                    .icon("globe")
                    .tokens(row_toks)
                    .switch(sim.roaming_allowed, move |v| Message::Mobile(MobileMsg::Set(sub, "roaming", flag(v))))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Used this month")
                    .subtitle(sim.data_used.map(human_bytes).unwrap_or_else(|| "—".to_owned()))
                    .icon("chart-column")
                    .tokens(row_toks)
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        // Preferred network type
        let slot = sim.slot;
        let mut kinds: Vec<(&str, &str)> = Vec::new();
        if sim.has_5g {
            kinds.push(("5g", "5G"));
        }
        kinds.extend([("4g", "4G"), ("3g", "3G"), ("2g", "2G")]);
        let chips: Vec<(String, bool, Message)> = kinds
            .into_iter()
            .map(|(k, l)| {
                (l.to_owned(), sim.pref_network == k, Message::Mobile(MobileMsg::Set(sub, "network", format!("{slot}:{k}"))))
            })
            .collect();
        let network = enz_preferences_group(
            column![
                self.chip_row("Preferred network type", chips),
                text(format!(
                    "Now: {}{}",
                    if sim.network.is_empty() { "no data connection" } else { sim.network.as_str() },
                    match sim.signal {
                        Some(l) if l >= 0 => format!(" · signal {l}/4"),
                        _ => String::new(),
                    }
                ))
                .size(12.0)
                .color(p.text_subtle),
            ]
            .spacing(8)
            .padding([12, 14]),
        )
        .bordered(true)
        .into_element();

        // Calling over 4G / Wi-Fi
        let calling: Element<'_, Message> = if sim.volte_available || sim.wfc_available {
            let mut c = column![].spacing(2);
            if sim.volte_available {
                c = c.push(
                    enz_preferences_row("4G calling")
                        .subtitle("Calls over 4G (VoLTE): clearer, data keeps working")
                        .icon("phone")
                        .tokens(row_toks)
                        .switch(sim.volte, move |v| Message::Mobile(MobileMsg::Set(sub, "volte", flag(v))))
                        .into_element(),
                );
            }
            if sim.wfc_available {
                if sim.volte_available {
                    c = c.push(self.st_divider());
                }
                c = c.push(
                    enz_preferences_row("Wi-Fi calling")
                        .subtitle("Calls and texts over Wi-Fi where the signal is weak")
                        .icon("wifi")
                        .tokens(row_toks)
                        .switch(sim.wfc, move |v| Message::Mobile(MobileMsg::Set(sub, "wfc", flag(v))))
                        .into_element(),
                );
            }
            enz_preferences_group(c).bordered(true).into_element()
        } else {
            // The carrier decides: show the state, no switch
            enz_preferences_group(
                column![
                    enz_preferences_row("4G calling")
                        .subtitle(if sim.volte { "On · set by the carrier" } else { "Off · not offered by the carrier" })
                        .icon("phone")
                        .tokens(row_toks)
                        .into_element(),
                    self.st_divider(),
                    enz_preferences_row("Wi-Fi calling")
                        .subtitle(if sim.wfc { "On · set by the carrier" } else { "Not offered by the carrier" })
                        .icon("wifi")
                        .tokens(row_toks)
                        .into_element(),
                ]
                .spacing(2),
            )
            .bordered(true)
            .into_element()
        };

        col.push(self.st_section("Mobile data"))
            .push(data)
            .push(self.st_card(self.st_action_row(
                "globe",
                "Access Point Names",
                Some("Mobile data and MMS".into()),
                StTone::Normal,
                Message::Mobile(MobileMsg::Apn(apn::Action::Open)),
            )))
            .push(self.st_section("Network"))
            .push(network)
            .push(self.st_section("Calling"))
            .push(calling)
            // forwarding, call waiting, caller ID, fixed numbers, voicemail number: Android's screen
            .push(self.st_card(self.st_action_row(
                "phone-forwarded",
                "Forwarding, call waiting and more",
                Some("Android's call settings".to_owned()),
                StTone::Normal,
                Message::Android(android_view::AndroidMsg::OpenApp("com.android.phone/.CallFeaturesSetting".to_owned())),
            )))
            .into()
    }
}

/// Chip label for a SIM name
fn short(name: &str) -> String {
    let n: String = name.chars().take(12).collect();
    if n.is_empty() { "SIM".to_owned() } else { n }
}

pub(crate) fn human_bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} kB", b / 1e3)
    } else {
        format!("{b:.0} B")
    }
}
