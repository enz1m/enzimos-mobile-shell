//! Settings → Security → Android screen lock: Android's own PIN (the phone's Settings app is hidden
//! behind the shell, so this is the only way to see or remove it). Android asks for that PIN after
//! every restart before anything else runs, adb included: installing or updating enzUI needs it off.
//! A PIN can be set again here too (choose, confirm).
//! The compositor's root helper (`EnzUnlockRoot status | clear | set`) asks Android; the PIN goes to it on
//! stdin, and Android checks it (with its own throttling) before it removes the lock.

use super::*;
use iced::widget::{Space, button, column, container, row, text};

#[derive(Debug, Clone)]
pub enum AlMsg {
    /// The helper's answer (`android_lock:<line>`): status <kind> | ok | wrongpin <ms> | notpin | err …
    Answer(String),
    /// Remove the PIN (asks for the current one)
    Start,
    /// Set a PIN (choose one, then confirm it)
    StartSet,
    Digit(char),
    Back,
    Submit,
    Cancel,
}

#[derive(Debug, Clone, Default)]
pub struct AlState {
    /// none | pin | pattern | password; None until Android has said
    pub kind: Option<String>,
    /// The PIN being typed to remove the lock
    pub entry: Option<String>,
    /// Sent: waiting for Android
    pub pending: bool,
    pub error: Option<String>,
    /// Shown once after the lock went / came
    pub removed: bool,
    pub set_done: bool,
    /// Setting a new PIN (not removing one); its first entry while it's being confirmed
    pub setting: bool,
    pub first: Option<String>,
    /// The PIN just sent (hash, length): the Lock Screen's follows on "ok" (`pin_sync`)
    pub sent: Option<(String, u8)>,
}

pub(crate) fn status_task() {
    bridge::send_command(&BridgeCommand::AndroidLockStatus);
}

impl PhoneShell {
    pub(crate) fn update_android_lock(&mut self, msg: AlMsg) -> Task<Message> {
        let al = &mut self.android_lock;
        match msg {
            AlMsg::Answer(answer) => {
                let (kind, arg) = answer.split_once(' ').unwrap_or((answer.as_str(), ""));
                // Security → PIN waiting for Android (`pin_sync`)
                if self.pin_pad_answer(false, kind) {
                    return Task::none();
                }
                // this section's own set / remove: the Lock Screen's PIN follows
                if kind == "ok" {
                    if let Some((hash, len)) = self.android_lock.sent.take() {
                        if self.android_lock.setting {
                            self.keep_pin(hash, len);
                        } else {
                            self.forget_pin();
                        }
                    }
                }
                // a PIN Fingerprints set for enrolling: enrolling goes on (or stops) with the answer
                if self.fp.pin_for_enroll.is_some() && kind != "status" {
                    let ok = kind == "ok";
                    let al = &mut self.android_lock;
                    al.pending = false;
                    al.setting = false;
                    al.first = None;
                    al.entry = None;
                    if ok {
                        al.kind = Some("pin".to_owned());
                        al.set_done = true;
                    }
                    return self.android_pin_set(ok);
                }
                let al = &mut self.android_lock;
                match kind {
                    "status" => {
                        al.kind = Some(arg.trim().to_owned());
                        // Security → PIN chose its steps before Android said: it has a PIN, so
                        // it's that one to enter (`pin_sync`)
                        if arg.trim() == "pin" {
                            self.android_pin_known();
                        }
                    }
                    "ok" => {
                        al.pending = false;
                        al.entry = None;
                        al.error = None;
                        al.first = None;
                        if al.setting {
                            al.set_done = true;
                            al.removed = false;
                            al.kind = Some("pin".to_owned());
                        } else {
                            al.removed = true;
                            al.set_done = false;
                            al.kind = Some("none".to_owned());
                        }
                        al.setting = false;
                        bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                    }
                    "wrongpin" => {
                        let ms = arg.trim().parse::<u64>().unwrap_or(0);
                        al.pending = false;
                        al.entry = Some(String::new());
                        al.error = Some(if ms > 0 {
                            format!("Wrong PIN. Try again in {} s", ms.div_ceil(1000))
                        } else {
                            "Wrong PIN".to_owned()
                        });
                        bridge::send_command(&BridgeCommand::Haptic { ms: 45 });
                    }
                    "notpin" | "notnone" => {
                        al.pending = false;
                        al.entry = None;
                        al.setting = false;
                        al.first = None;
                        status_task();
                    }
                    _ => {
                        log::warn!("android lock: {answer}");
                        al.pending = false;
                        al.entry = Some(String::new());
                        al.first = None;
                        al.error = Some(if al.setting { "Android didn't take it. Try again." } else { "Android didn't remove it. Try again." }.to_owned());
                    }
                }
                Task::none()
            }
            AlMsg::Start | AlMsg::StartSet => {
                al.setting = matches!(msg, AlMsg::StartSet);
                al.first = None;
                al.entry = Some(String::new());
                al.error = None;
                al.removed = false;
                al.set_done = false;
                Task::none()
            }
            AlMsg::Digit(d) => {
                if let Some(pin) = al.entry.as_mut()
                    && pin.len() < 16
                    && !al.pending
                {
                    pin.push(d);
                    al.error = None;
                    bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
                }
                Task::none()
            }
            AlMsg::Back => {
                if let Some(pin) = al.entry.as_mut() {
                    pin.pop();
                }
                Task::none()
            }
            AlMsg::Submit => {
                let Some(pin) = al.entry.as_mut() else { return Task::none() };
                if pin.len() < 4 || al.pending {
                    return Task::none();
                }
                let pin = std::mem::take(pin);
                if al.setting {
                    match al.first.take() {
                        None => {
                            al.first = Some(pin);
                            al.error = None;
                            return Task::none();
                        }
                        Some(first) if first != pin => {
                            al.error = Some("The PINs didn't match. Choose one again.".to_owned());
                            bridge::send_command(&BridgeCommand::Haptic { ms: 45 });
                            return Task::none();
                        }
                        Some(_) => {
                            al.pending = true;
                            al.error = None;
                            al.sent = Some((desktop_apps::hash_pin(&pin), pin.len() as u8));
                            bridge::send_command(&BridgeCommand::SetAndroidPin { pin });
                            return Task::none();
                        }
                    }
                }
                al.pending = true;
                al.error = None;
                al.sent = Some((desktop_apps::hash_pin(&pin), pin.len() as u8));
                bridge::send_command(&BridgeCommand::ClearAndroidPin { pin });
                Task::none()
            }
            AlMsg::Cancel => {
                al.sent = None;
                al.entry = None;
                al.error = None;
                al.pending = false;
                al.setting = false;
                al.first = None;
                Task::none()
            }
        }
    }

    /// The Security page's "Android screen lock" section
    pub(crate) fn view_android_lock(&self) -> Element<'_, Message> {
        let p = self.palette();
        let al = &self.android_lock;
        let body: Element<'_, Message> = if let Some(pin) = &al.entry {
            let ink = p.text;
            // (a long PIN's dots close up, so 16 fit)
            let mut dots = row![].spacing(if pin.len() > 8 { 6 } else { 14 }).align_y(Alignment::Center);
            for i in 0..pin.len().max(4) {
                let on = i < pin.len();
                let (fill, edge) = if on { (p.text, p.text) } else { (Color::TRANSPARENT, p.text_muted) };
                dots = dots.push(container(Space::new().width(Length::Fixed(12.0)).height(Length::Fixed(12.0))).style(
                    move |_| container::Style {
                        background: Some(Background::Color(fill)),
                        border: Border { color: edge, width: 1.5, radius: 6.0.into() },
                        ..Default::default()
                    },
                ));
            }
            let key_bg = mix(p.surface_elevated, p.text, 0.10);
            let key_pressed = mix(p.surface_elevated, p.text, 0.24);
            let key = move |label: Element<'static, Message>, msg: Message| -> Element<'static, Message> {
                container(
                    button(container(label).center_x(Length::Fixed(60.0)).center_y(Length::Fixed(60.0)))
                        .on_press(msg)
                        .padding(0)
                        .style(move |_, st| button::Style {
                            background: Some(Background::Color(if matches!(st, button::Status::Pressed) { key_pressed } else { key_bg })),
                            border: Border { radius: 30.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .into()
            };
            let d = move |c: char| key(text(c.to_string()).size(26.0).color(ink).into(), Message::AndroidLock(AlMsg::Digit(c)));
            let back = container(
                button(container(enz_icon("delete").size(22.0).tint(ink).into_element()).center_x(Length::Fixed(60.0)).center_y(Length::Fixed(60.0)))
                    .on_press(Message::AndroidLock(AlMsg::Back))
                    .padding(0)
                    .style(|_, _| button::Style { background: None, ..Default::default() }),
            )
            .width(Length::Fill)
            .center_x(Length::Fill);
            let status: Element<'_, Message> = if al.pending {
                text("Asking Android…").size(13.5).color(p.text_muted).into()
            } else if let Some(err) = &al.error {
                text(err.clone()).size(13.5).color(p.danger).into()
            } else {
                dots.into()
            };
            let can_submit = pin.len() >= 4 && !al.pending;
            let (heading, note, action, tone) = match (al.setting, al.first.is_some()) {
                (false, _) => (
                    "Enter Android's current PIN",
                    "The one Android asks for after a restart. It may differ from the enzUI Lock Screen PIN above.",
                    "Remove",
                    StTone::Destructive,
                ),
                (true, false) => (
                    "Choose Android's PIN",
                    "4 to 16 digits. Android will ask for it after every restart, before enzUI starts.",
                    "Next",
                    StTone::Accent,
                ),
                (true, true) => ("Enter it again", "To be sure it's the one you meant.", "Set PIN", StTone::Accent),
            };
            column![
                container(enz_text(heading).size(TextSize::Body).into_element()).center_x(Length::Fill),
                container(
                    text(note)
                        .size(13.0)
                        .color(p.text_muted)
                        .align_x(iced::alignment::Horizontal::Center)
                        .width(Length::Fill)
                )
                .padding([0, 8]),
                container(status).width(Length::Fill).center_x(Length::Fill).height(Length::Fixed(28.0)).center_y(Length::Fixed(28.0)),
                row![d('1'), d('2'), d('3')].spacing(10),
                row![d('4'), d('5'), d('6')].spacing(10),
                row![d('7'), d('8'), d('9')].spacing(10),
                row![Space::new().width(Length::Fill), d('0'), back].spacing(10),
                Space::new().height(Length::Fixed(4.0)),
                row![
                    container(self.st_button(None, "Cancel", StTone::Normal, Message::AndroidLock(AlMsg::Cancel))).width(Length::Fill),
                    container(self.st_button(
                        None,
                        action,
                        tone,
                        if can_submit { Message::AndroidLock(AlMsg::Submit) } else { Message::Noop }
                    ))
                    .width(Length::Fill),
                ]
                .spacing(10),
            ]
            .spacing(10)
            .padding([8, 4])
            .into()
        } else {
            // (a plain row where there is nothing to do; an action row only for the PIN)
            let info = |icon: &'static str, title: &'static str, sub: &'static str| -> Element<'_, Message> {
                enz_preferences_row(title)
                    .subtitle(sub)
                    .icon(icon)
                    .tokens(mobile_pref_row_tokens())
                    .into_element()
            };
            match al.kind.as_deref() {
                None => info("key-round", "Android's screen lock", "Checking…"),
                Some("none") => column![
                    info(
                        "check",
                        if al.removed { "Android's PIN removed" } else { "No Android screen lock" },
                        "Nothing to type after a restart. enzUI's own Lock Screen still works.",
                    ),
                    self.st_divider(),
                    self.st_action_row(
                        "key-round",
                        "Set Android's PIN",
                        Some("Android asks for it after every restart. Keep it off while installing or updating enzUI.".to_owned()),
                        StTone::Normal,
                        Message::AndroidLock(AlMsg::StartSet),
                    ),
                ]
                .spacing(2)
                .into(),
                Some("pin") if al.set_done => column![
                    info("check", "Android's PIN set", "Android will ask for it after a restart."),
                    self.st_divider(),
                    self.st_action_row(
                        "trash-2",
                        "Remove Android's PIN",
                        Some("Turn it off to install or update enzUI.".to_owned()),
                        StTone::Destructive,
                        Message::AndroidLock(AlMsg::Start),
                    ),
                ]
                .spacing(2)
                .into(),
                Some("pin") => self.st_action_row(
                    "trash-2",
                    "Remove Android's PIN",
                    Some("Android asks for it after every restart, before enzUI starts. Turn it off to install or update enzUI.".to_owned()),
                    StTone::Destructive,
                    Message::AndroidLock(AlMsg::Start),
                ),
                Some("pattern") => info("key-round", "Android uses a pattern", "Only a PIN can be removed here"),
                Some(_) => info("key-round", "Android uses a password", "Only a PIN can be removed here"),
            }
        };
        enz_preferences_group(column![body]).bordered(true).into_element()
    }
}
