//! Medical ID: what helpers need to know in an emergency (name, conditions, allergies, medications,
//! blood type) and who to call. Edited in Settings → Security → Medical ID; shown from the lock
//! screen's emergency keypad without unlocking, where its contacts can be called (iOS does the
//! same). Nothing leaves the phone.

use serde::{Deserialize, Serialize};

use crate::*;
use iced::widget::{column, text_input};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MedicalId {
    pub name: String,
    pub conditions: String,
    pub allergies: String,
    pub medications: String,
    pub blood_type: String,
    pub notes: String,
    /// Emergency contacts: (name, number)
    pub contacts: Vec<(String, String)>,
    /// Shown from the lock screen's emergency keypad
    pub on_lock: bool,
}

impl MedicalId {
    /// Anything to show
    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty()
            && self.conditions.trim().is_empty()
            && self.allergies.trim().is_empty()
            && self.medications.trim().is_empty()
            && self.blood_type.trim().is_empty()
            && self.notes.trim().is_empty()
            && self.contacts.iter().all(|(_, n)| n.trim().is_empty())
    }

    /// The text fields: (key, label, placeholder)
    pub const FIELDS: [(&'static str, &'static str, &'static str); 6] = [
        ("name", "Name", "Your name"),
        ("conditions", "Medical conditions", "e.g. asthma, diabetes"),
        ("allergies", "Allergies & reactions", "e.g. penicillin"),
        ("medications", "Medications", "What you take"),
        ("blood_type", "Blood type", "e.g. A+"),
        ("notes", "Notes", "Anything else helpers should know"),
    ];

    pub fn field(&self, key: &str) -> &str {
        match key {
            "name" => &self.name,
            "conditions" => &self.conditions,
            "allergies" => &self.allergies,
            "medications" => &self.medications,
            "blood_type" => &self.blood_type,
            _ => &self.notes,
        }
    }

    fn field_mut(&mut self, key: &str) -> &mut String {
        match key {
            "name" => &mut self.name,
            "conditions" => &mut self.conditions,
            "allergies" => &mut self.allergies,
            "medications" => &mut self.medications,
            "blood_type" => &mut self.blood_type,
            _ => &mut self.notes,
        }
    }
}

/// How many emergency contacts the page offers
const CONTACTS: usize = 2;

#[derive(Debug, Clone)]
pub enum MedicalMsg {
    /// A text field changed (key as in FIELDS)
    Field(&'static str, String),
    /// Contact `i`'s name / number changed
    ContactName(usize, String),
    ContactNumber(usize, String),
    OnLock(bool),
    /// The lock screen's Medical ID card open / closed
    ShowOnLock(bool),
    /// Call an emergency contact from the lock screen
    CallContact(usize),
}

impl PhoneShell {
    pub(crate) fn update_medical(&mut self, m: MedicalMsg) -> Task<Message> {
        let mid = &mut self.config.medical_id;
        match m {
            MedicalMsg::Field(k, v) => *mid.field_mut(k) = v,
            MedicalMsg::ContactName(i, v) | MedicalMsg::ContactNumber(i, v) if i >= CONTACTS => {
                let _ = v;
                return Task::none();
            }
            MedicalMsg::ContactName(i, v) => {
                mid.contacts.resize(CONTACTS.max(mid.contacts.len()), Default::default());
                mid.contacts[i].0 = v;
            }
            MedicalMsg::ContactNumber(i, v) => {
                mid.contacts.resize(CONTACTS.max(mid.contacts.len()), Default::default());
                mid.contacts[i].1 = v.chars().filter(|c| c.is_ascii_digit() || "+*# ".contains(*c)).collect();
            }
            MedicalMsg::OnLock(on) => mid.on_lock = on,
            MedicalMsg::ShowOnLock(show) => {
                self.lock_medical = show && self.config.medical_id.on_lock && !self.config.medical_id.is_empty();
                return Task::none();
            }
            MedicalMsg::CallContact(i) => {
                let Some(number) = self
                    .config
                    .medical_id
                    .contacts
                    .get(i)
                    .map(|c| c.1.trim().to_owned())
                    .filter(|n| !n.is_empty() && self.config.medical_id.on_lock)
                else {
                    return Task::none();
                };
                self.lock_medical = false;
                self.lock_emergency = None;
                return Task::perform(crate::phone_api::dial(number, None), |_| Message::Noop);
            }
        }
        desktop_apps::save_config(&self.config);
        Task::none()
    }

    /// Settings → Security → Medical ID
    pub(crate) fn view_medical_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let mid = &self.config.medical_id;
        let input = move |placeholder: &str, value: &str| {
            text_input(placeholder, value).padding([11, 12]).size(15.0).width(Length::Fill).style(move |_, st| text_input::Style {
                background: Background::Color(p.surface_alt),
                border: Border {
                    color: if matches!(st, text_input::Status::Focused { .. }) { p.accent } else { p.border },
                    width: 1.0,
                    radius: 10.0.into(),
                },
                icon: p.text_muted,
                placeholder: p.text_subtle,
                value: p.text,
                selection: p.accent_soft,
            })
        };
        let mut fields = column![].spacing(10).padding(4);
        for (key, label, ph) in MedicalId::FIELDS {
            fields = fields.push(
                column![
                    text(label).size(12.5).color(p.text_muted),
                    input(ph, mid.field(key)).on_input(move |s| Message::Medical(MedicalMsg::Field(key, s))),
                ]
                .spacing(4),
            );
        }
        let mut contacts = column![].spacing(10).padding(4);
        for i in 0..CONTACTS {
            let (name, number) = mid.contacts.get(i).cloned().unwrap_or_default();
            contacts = contacts.push(
                row![
                    input("Name", &name).on_input(move |s| Message::Medical(MedicalMsg::ContactName(i, s))),
                    input("Number", &number).on_input(move |s| Message::Medical(MedicalMsg::ContactNumber(i, s))),
                ]
                .spacing(8),
            );
        }
        // Android's Emergency SOS (unset: Android's default, on)
        let android = |k: &str| self.system.android.get(k).map(String::as_str).unwrap_or("");
        let sos = android("secure/emergency_gesture_enabled") != "0";
        let sos_sound = android("secure/emergency_gesture_sound_enabled") == "1";
        let mut sos_rows = column![
            enz_preferences_row("Emergency SOS")
                .subtitle("Press the power button 5 times quickly: a countdown you can cancel, then an emergency call")
                .icon("siren")
                .tokens(mobile_pref_row_tokens())
                .switch(sos, |on| Message::Sys(crate::system_view::SysMsg::Set("secure/emergency_gesture_enabled", if on { "1" } else { "0" }.to_owned())))
                .into_element(),
        ]
        .spacing(2);
        if sos {
            sos_rows = sos_rows.push(self.st_divider()).push(
                enz_preferences_row("Countdown alarm")
                    .subtitle("A loud sound during the countdown")
                    .icon("volume-2")
                    .tokens(mobile_pref_row_tokens())
                    .switch(sos_sound, |on| {
                        Message::Sys(crate::system_view::SysMsg::Set("secure/emergency_gesture_sound_enabled", if on { "1" } else { "0" }.to_owned()))
                    })
                    .into_element(),
            );
        }
        column![
            enz_preferences_group(
                enz_preferences_row("Show when locked")
                    .subtitle("From Emergency on the lock screen, without the PIN")
                    .icon("heart-pulse")
                    .tokens(mobile_pref_row_tokens())
                    .switch(mid.on_lock, |on| Message::Medical(MedicalMsg::OnLock(on)))
                    .into_element(),
            )
            .bordered(true)
            .into_element(),
            enz_preferences_group(sos_rows).bordered(true).into_element(),
            self.st_section("Medical ID"),
            self.st_card(fields),
            self.st_section("Emergency contacts"),
            self.st_card(contacts),
            self.st_note("Anyone holding the phone can read this and call these contacts when it's shown on the lock screen. It stays on the phone."),
        ]
        .spacing(8)
        .into()
    }

    /// The lock screen's Medical ID card (from the emergency keypad)
    pub(crate) fn view_lock_medical(&self) -> Element<'_, Message> {
        let p = self.palette();
        let mid = &self.config.medical_id;
        let red = Color::from_rgb8(0xE5, 0x39, 0x35);
        let mut col = column![
            row![
                enz_icon("heart-pulse").size(18.0).tint(red).into_element(),
                text("Medical ID").size(18.0).color(Color::WHITE),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        ]
        .spacing(10)
        .width(Length::Fill);
        for (key, label, _) in MedicalId::FIELDS {
            let v = mid.field(key).trim();
            if !v.is_empty() {
                col = col.push(column![text(label).size(11.5).color(p.text_muted), text(v.to_owned()).size(15.0).color(Color::WHITE)].spacing(2));
            }
        }
        for (i, (name, number)) in mid.contacts.iter().enumerate() {
            if number.trim().is_empty() {
                continue;
            }
            col = col.push(
                button(
                    row![
                        column![
                            text(if name.trim().is_empty() { "Emergency contact".to_owned() } else { name.clone() }).size(15.0).color(Color::WHITE),
                            text(number.clone()).size(12.5).color(p.text_muted),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        enz_icon("phone").size(18.0).tint(Color::WHITE).into_element(),
                    ]
                    .align_y(Alignment::Center),
                )
                .on_press(Message::Medical(MedicalMsg::CallContact(i)))
                .padding([10, 14])
                .width(Length::Fill)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(Color { a: 0.85, ..red })),
                    border: Border { radius: 12.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        col = col.push(
            button(container(text("Back").size(14.0).color(Color::WHITE)).center_x(Length::Fill))
                .on_press(Message::Medical(MedicalMsg::ShowOnLock(false)))
                .padding([8, 14])
                .width(Length::Fill)
                .style(|_, _| button::Style::default()),
        );
        container(iced::widget::scrollable(col).height(Length::Shrink))
            .padding(16)
            .width(Length::Fixed(320.0))
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.55))),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }
}
