//! Settings → Sound: the phone's ringtone, notification sound and alarm sound (Android's own
//! defaults, so calls, Android notifications and enzUI alarms all follow them), with a picker
//! that previews as you choose, and "Vibrate for calls". Ops: `sound.*` (EnzSounds.java).

use super::*;
use iced::widget::{Space, button, column, container, row, text};

/// The sound kinds, in the order shown: (kind, row title, icon)
pub(crate) const SOUND_KINDS: [(&str, &str, &str); 3] = [
    ("ringtone", "Phone ringtone", "phone-incoming"),
    ("notification", "Notification sound", "bell"),
    ("alarm", "Alarm sound", "alarm-clock"),
];

#[derive(Debug, Clone, Default, serde::Deserialize)]
pub(crate) struct SoundItem {
    pub title: String,
    pub uri: String,
}

/// One kind's choices and the current default ("" = None)
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub(crate) struct SoundList {
    #[serde(default)]
    pub items: Vec<SoundItem>,
    #[serde(default)]
    pub current: String,
    #[serde(default)]
    pub current_title: String,
}

#[derive(Debug, Clone)]
pub(crate) enum SoundMsg {
    /// The lists and the vibration switch arrived
    Loaded(Vec<(&'static str, SoundList)>, Option<bool>),
    /// Open / close a kind's picker
    Open(Option<&'static str>),
    /// Choose (and hear) a sound of the open picker ("" = None)
    Pick(String),
    Picked(&'static str, Option<SoundList>),
    VibrateCalls(bool),
    VibrateSet(Option<bool>),
    /// Android's system sounds (charging, lock, touch, dial pad): on / off each
    System(Option<serde_json::Value>),
    SystemSet(&'static str, bool),
}

/// Android's own system sounds, off unless turned on here (enzUI's design: only calls, notifications
/// and alarms make sound): (key, title, subtitle, icon)
const SYSTEM_SOUNDS: [(&str, &str, &str, &str); 4] = [
    ("charging", "Charging sound", "When a charger is connected", "battery-charging"),
    ("lock", "Screen lock sound", "When the screen locks and unlocks", "lock"),
    ("touch", "Touch sounds", "A click on taps in Android apps", "pointer"),
    ("dialpad", "Dial pad tones", "Tones while dialling in a call", "grid-3x3"),
];

/// Android's system sound switches (off the UI thread)
pub(crate) fn load_system_task() -> Task<Message> {
    Task::perform(
        async { tokio::task::spawn_blocking(|| svc(serde_json::json!({ "op": "sound.system_get" }))).await.ok().flatten() },
        |v| Message::Sound(SoundMsg::System(v)),
    )
}

fn svc(req: serde_json::Value) -> Option<serde_json::Value> {
    bridge::service(req, Duration::from_secs(8)).filter(|v| v.get("ok").and_then(|o| o.as_bool()) == Some(true))
}

/// Read the three lists and the vibration switch (off the UI thread)
pub(crate) fn load_task() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(|| {
                let lists = SOUND_KINDS
                    .iter()
                    .filter_map(|(k, _, _)| {
                        let v = svc(serde_json::json!({ "op": "sound.list", "kind": k }))?;
                        Some((*k, serde_json::from_value::<SoundList>(v).ok()?))
                    })
                    .collect::<Vec<_>>();
                let vib = svc(serde_json::json!({ "op": "sound.get" })).and_then(|v| v.get("vibrate_calls")?.as_bool());
                (lists, vib)
            })
            .await
            .unwrap_or_default()
        },
        |(lists, vib)| Message::Sound(SoundMsg::Loaded(lists, vib)),
    )
}

impl PhoneShell {
    pub(crate) fn update_sound(&mut self, m: SoundMsg) -> Task<Message> {
        match m {
            SoundMsg::Loaded(lists, vib) => {
                for (k, l) in lists {
                    self.sounds.insert(k, l);
                }
                if vib.is_some() {
                    self.vibrate_calls = vib;
                }
                Task::none()
            }
            SoundMsg::Open(kind) => {
                if kind.is_none() {
                    let _ = std::thread::spawn(|| svc(serde_json::json!({ "op": "sound.stop" })));
                }
                self.sound_picker = kind;
                Task::none()
            }
            SoundMsg::Pick(uri) => {
                let Some(kind) = self.sound_picker else { return Task::none() };
                // shown chosen at once; Android confirms with the new list
                if let Some(l) = self.sounds.get_mut(kind) {
                    l.current = uri.clone();
                    l.current_title = l.items.iter().find(|i| i.uri == uri).map(|i| i.title.clone()).unwrap_or_else(|| "None".into());
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let _ = svc(serde_json::json!({ "op": "sound.preview", "kind": kind, "uri": uri }));
                            svc(serde_json::json!({ "op": "sound.set", "kind": kind, "uri": uri }))
                                .and_then(|v| serde_json::from_value::<SoundList>(v).ok())
                        })
                        .await
                        .ok()
                        .flatten()
                    },
                    move |l| Message::Sound(SoundMsg::Picked(kind, l)),
                )
            }
            SoundMsg::Picked(kind, l) => {
                match l {
                    Some(l) => {
                        self.sounds.insert(kind, l);
                    }
                    None => {
                        // show what Android really has again
                        self.status_toast = Some("Couldn't change the sound".into());
                        return load_task();
                    }
                }
                Task::none()
            }
            SoundMsg::System(v) => {
                if v.is_some() {
                    self.system_sounds = v;
                }
                Task::none()
            }
            SoundMsg::SystemSet(key, on) => {
                if let Some(serde_json::Value::Object(m)) = self.system_sounds.as_mut() {
                    m.insert(key.to_owned(), serde_json::Value::Bool(on));
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || svc(serde_json::json!({ "op": "sound.system_set", "key": key, "on": on })))
                            .await
                            .ok()
                            .flatten()
                    },
                    |v| Message::Sound(SoundMsg::System(v)),
                )
            }
            SoundMsg::VibrateCalls(on) => {
                self.vibrate_calls = Some(on);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            svc(serde_json::json!({ "op": "sound.vibrate_calls", "on": on })).and_then(|v| v.get("vibrate_calls")?.as_bool())
                        })
                        .await
                        .ok()
                        .flatten()
                    },
                    |v| Message::Sound(SoundMsg::VibrateSet(v)),
                )
            }
            SoundMsg::VibrateSet(v) => {
                if v.is_some() {
                    self.vibrate_calls = v;
                }
                Task::none()
            }
        }
    }

    /// The Sounds group on the Sound page: one row per kind (its current sound), + vibrate for calls
    pub(crate) fn sound_rows<'a>(&'a self, toks: PreferencesRowTokens) -> Element<'a, Message> {
        let mut col = column![].spacing(2);
        for (i, (kind, title, icon)) in SOUND_KINDS.iter().enumerate() {
            if i > 0 {
                col = col.push(self.st_divider());
            }
            let sub = self
                .sounds
                .get(kind)
                .map(|l| if l.current.is_empty() { "None".to_owned() } else { l.current_title.clone() })
                .unwrap_or_else(|| "…".to_owned());
            col = col.push(
                enz_preferences_row(*title)
                    .subtitle(sub)
                    .icon(*icon)
                    .tokens(toks)
                    .action("", Message::Sound(SoundMsg::Open(Some(kind))))
                    .into_element(),
            );
        }
        col = col.push(self.st_divider()).push(
            enz_preferences_row("Vibrate for calls")
                .subtitle("Vibrate while the phone rings (Ring mode)")
                .icon("vibrate")
                .tokens(toks)
                .switch(self.vibrate_calls.unwrap_or(true), |on| Message::Sound(SoundMsg::VibrateCalls(on)))
                .into_element(),
        );
        enz_preferences_group(col).bordered(true).into_element()
    }

    /// The System sounds group: Android's own sounds, each switchable (off by default)
    pub(crate) fn system_sound_rows<'a>(&'a self, toks: PreferencesRowTokens) -> Element<'a, Message> {
        let mut col = column![].spacing(2);
        for (i, (key, title, sub, icon)) in SYSTEM_SOUNDS.iter().enumerate() {
            if i > 0 {
                col = col.push(self.st_divider());
            }
            let on = self.system_sounds.as_ref().and_then(|v| v.get(*key)?.as_bool()).unwrap_or(false);
            col = col.push(
                enz_preferences_row(*title)
                    .subtitle(*sub)
                    .icon(*icon)
                    .tokens(toks)
                    .switch(on, move |v| Message::Sound(SoundMsg::SystemSet(key, v)))
                    .into_element(),
            );
        }
        enz_preferences_group(col).bordered(true).into_element()
    }

    /// A kind's picker: None, then every sound; tap = choose and hear it (Android's sound picker)
    pub(crate) fn view_sound_picker<'a>(&'a self, kind: &'static str) -> Element<'a, Message> {
        let p = self.palette();
        let list = self.sounds.get(kind);
        let current = list.map(|l| l.current.as_str()).unwrap_or("");
        let pressed = p.overlay_pressed();
        let item = |label: String, uri: String| -> Element<'a, Message> {
            let on = uri == current;
            button(
                row![
                    text(label).size(15.0).color(p.text).width(Length::Fill),
                    if on {
                        enz_icon("check").size(18.0).tint(p.accent).into_element()
                    } else {
                        Space::new().width(Length::Fixed(18.0)).into()
                    },
                ]
                .align_y(Alignment::Center),
            )
            .on_press(Message::Sound(SoundMsg::Pick(uri)))
            .padding([13, 16])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                border: Border { radius: 14.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let mut col = column![item("None".into(), String::new())].spacing(0);
        for it in list.map(|l| l.items.as_slice()).unwrap_or(&[]) {
            col = col.push(self.st_divider()).push(item(it.title.clone(), it.uri.clone()));
        }
        let body: Element<'a, Message> = if list.is_none() {
            container(text("Loading sounds…").size(13.0).color(p.text_muted)).padding(16).into()
        } else {
            enz_preferences_group(col).bordered(true).into_element()
        };
        column![
            text("Tap a sound to hear it; it's used right away").size(12.5).color(p.text_muted),
            body,
        ]
        .spacing(10)
        .into()
    }
}
