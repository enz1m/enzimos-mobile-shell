//! Settings → Security → Fingerprints: the phone's fingerprints listed, renamed, removed and
//! added here instead of in Android's Settings. Android keeps them (its secure hardware); the
//! compositor's root helper (`EnzFingerprintRoot`) does the asking. Adding one needs Android's own
//! lock PIN, which Android checks before it lets a print be added (its Settings asks the same).

use super::*;
use crate::bridge::{FingerprintEntry, FingerprintSensor};
use iced::widget::{Space, button, canvas, column, container, row, stack, text, text_input};

#[derive(Debug, Clone)]
pub enum FpMsg {
    Loaded(Vec<FingerprintEntry>),
    RenameStart(i32),
    RenameEdit(String),
    RenameSave,
    RenameCancel,
    RemoveAsk(i32),
    RemoveCancel,
    RemoveConfirm,
    /// A rename / remove answered (then the list reloads)
    Answered(Result<(), String>),
    AddStart,
    /// A display frame while the picture moves
    Frame,
    PinDigit(char),
    PinBack,
    PinSubmit,
    /// An enrollment step from the compositor (`fp_enroll:<event>`)
    EnrollEvent(String),
    EnrollCancel,
    EnrollClose,
    /// What Android says about the sensor (none or one)
    Sensor(Vec<FingerprintSensor>),
    /// A finger on (true) or off an under-display sensor's mark
    Touch(bool),
}

#[derive(Debug, Clone)]
pub enum Enroll {
    /// Android's PIN being typed. `create`: Android has none yet, so this one becomes it (typed
    /// twice: `first` holds the first entry while it's being confirmed)
    Pin { pin: String, error: Option<String>, create: bool, first: Option<String> },
    /// The new PIN went to Android; enrolling starts once it's set
    SettingPin,
    /// Touching the sensor: steps left (and the most seen, for the progress), the latest hint
    Scanning { total: i32, remaining: i32, hint: Option<&'static str> },
    Done,
    /// What went wrong, and the technical detail (shown small) if any
    Failed(String, Option<String>),
}

/// The enrollment picture's motion: the ring easing to the new progress, a pulse per accepted
/// touch, the first-touch hint breathing
#[derive(Debug, Clone, Default)]
pub struct FpAnim {
    /// Progress shown (0..1) and where it is easing to, since when
    pub shown: f32,
    pub tween: Option<(f32, f32, Instant)>,
    /// The last accepted touch (a ring pulses out from the print)
    pub pulse: Option<Instant>,
    /// The waiting screen opened (its finger hint breathes)
    pub since: Option<Instant>,
}

const TWEEN: Duration = Duration::from_millis(420);
const PULSE: Duration = Duration::from_millis(650);

#[derive(Debug, Clone, Default)]
pub struct FpState {
    pub anim: FpAnim,
    /// None while loading
    pub list: Option<Vec<FingerprintEntry>>,
    pub rename: Option<(i32, String)>,
    pub confirm_remove: Option<i32>,
    pub enroll: Option<Enroll>,
    pub error: Option<String>,
    /// A PIN just chosen here, being set as Android's: enrolling goes on with it once Android
    /// has it (`android_pin_set`)
    pub pin_for_enroll: Option<String>,
    /// The sensor (asked once; None until Android answered)
    pub sensor: Option<FingerprintSensor>,
    /// A finger is on the under-display sensor's mark
    pub touching: bool,
}

/// An under-display sensor in dp: its centre and radius, and whether the shell has to light it
/// (an optical one its HAL doesn't light)
#[derive(Debug, Clone, Copy)]
pub(crate) struct Udfps {
    pub cx: f32,
    pub cy: f32,
    pub r: f32,
    pub light: bool,
}

pub(crate) fn load_task() -> Task<Message> {
    Task::batch([fetch_items(BridgeCommand::GetFingerprints, |l| Message::Fp(FpMsg::Loaded(l))), sensor_task()])
}

/// Ask where the sensor is (the lock screen marks one under the screen)
pub(crate) fn sensor_task() -> Task<Message> {
    fetch_items(BridgeCommand::GetFingerprintSensor, |s| Message::Fp(FpMsg::Sensor(s)))
}

fn ack_task(cmd: BridgeCommand) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || bridge::command_ack(&cmd, Duration::from_secs(15)))
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
        },
        |r| Message::Fp(FpMsg::Answered(r)),
    )
}

/// What the sensor said about a touch (Android's acquired codes), as a hint
fn acquired_hint(code: i32) -> Option<&'static str> {
    match code {
        1 => Some("Move your finger a little"),
        2 => Some("Press the whole fingertip on the sensor"),
        3 => Some("Clean the sensor and try again"),
        4 => Some("Lift a little sooner"),
        5 => Some("Hold it a little longer"),
        _ => None,
    }
}

impl PhoneShell {
    /// The sensor under the screen, in dp (the compositor's scale: dp × scale = the panel's
    /// pixels, which Android gives the place in); None for any other kind of sensor
    pub(crate) fn udfps(&self) -> Option<Udfps> {
        let s = self.fp.sensor?;
        if !matches!(s.kind, 2 | 3) || s.r <= 0.0 {
            return None;
        }
        let k = crate::screen::scale_state().map_or(3.0, |st| st.scale.max(1) as f32);
        Some(Udfps { cx: s.x / k, cy: s.y / k, r: s.r / k, light: s.kind == 3 && !s.hal_light })
    }

    /// Where the sensor is, for the first touch's words
    fn sensor_place(&self) -> &'static str {
        match self.fp.sensor.map(|s| s.kind) {
            Some(2 | 3) => "It's under the screen, where the fingerprint shows below. Rest your finger on it until the phone buzzes.",
            Some(1) => "It's on the back of the phone. Rest your finger on it; there's no need to press.",
            Some(5) => "It's in the home key under the screen. Rest your finger on it; there's no need to press.",
            _ => "It's the power key on the side. Rest your finger on it; there's no need to press.",
        }
    }

    pub(crate) fn update_fingerprints(&mut self, msg: FpMsg) -> Task<Message> {
        let fp = &mut self.fp;
        match msg {
            FpMsg::Loaded(list) => {
                fp.list = Some(list);
                Task::none()
            }
            FpMsg::RenameStart(id) => {
                let name = fp.list.iter().flatten().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default();
                fp.rename = Some((id, name));
                fp.confirm_remove = None;
                Task::none()
            }
            FpMsg::RenameEdit(s) => {
                if let Some((_, name)) = fp.rename.as_mut() {
                    *name = s.chars().take(40).collect();
                }
                Task::none()
            }
            FpMsg::RenameCancel => {
                fp.rename = None;
                Task::none()
            }
            FpMsg::RenameSave => match fp.rename.take() {
                Some((id, name)) if !name.trim().is_empty() => {
                    let name = name.trim().to_owned();
                    if let Some(f) = fp.list.iter_mut().flatten().find(|f| f.id == id) {
                        f.name = name.clone();
                    }
                    ack_task(BridgeCommand::FingerprintRename { id, name })
                }
                _ => Task::none(),
            },
            FpMsg::RemoveAsk(id) => {
                fp.confirm_remove = Some(id);
                fp.rename = None;
                Task::none()
            }
            FpMsg::RemoveCancel => {
                fp.confirm_remove = None;
                Task::none()
            }
            FpMsg::RemoveConfirm => match fp.confirm_remove.take() {
                Some(id) => {
                    if let Some(l) = fp.list.as_mut() {
                        l.retain(|f| f.id != id);
                    }
                    ack_task(BridgeCommand::FingerprintRemove { id })
                }
                None => Task::none(),
            },
            FpMsg::Answered(r) => {
                fp.error = r.err().map(|e| format!("Android didn't take that ({e})"));
                load_task()
            }
            FpMsg::Frame => {
                let now = Instant::now();
                if let Some((_, to, t0)) = fp.anim.tween
                    && now.duration_since(t0) >= TWEEN
                {
                    fp.anim.shown = to;
                    fp.anim.tween = None;
                }
                if fp.anim.pulse.is_some_and(|t| now.duration_since(t) >= PULSE) {
                    fp.anim.pulse = None;
                }
                Task::none()
            }
            FpMsg::AddStart => {
                // Android keeps fingerprints behind its own PIN: with none yet, one is chosen here
                let create = self.android_lock.kind.as_deref() == Some("none");
                let fp = &mut self.fp;
                fp.enroll = Some(Enroll::Pin { pin: String::new(), error: None, create, first: None });
                fp.rename = None;
                fp.confirm_remove = None;
                Task::none()
            }
            FpMsg::PinDigit(d) => {
                if let Some(Enroll::Pin { pin, error, .. }) = fp.enroll.as_mut()
                    && pin.len() < 16
                {
                    pin.push(d);
                    *error = None;
                }
                Task::none()
            }
            FpMsg::PinBack => {
                if let Some(Enroll::Pin { pin, .. }) = fp.enroll.as_mut() {
                    pin.pop();
                }
                Task::none()
            }
            FpMsg::PinSubmit => {
                let Some(Enroll::Pin { pin, error, create, first }) = fp.enroll.as_mut() else { return Task::none() };
                if pin.len() < 4 {
                    return Task::none();
                }
                let pin = std::mem::take(pin);
                if *create {
                    // choose, confirm, then Android gets it (and enrolling follows)
                    match first.take() {
                        None => {
                            *first = Some(pin);
                            *error = None;
                        }
                        Some(f) if f != pin => {
                            *error = Some("The PINs didn't match. Choose one again.".to_owned());
                            bridge::send_command(&BridgeCommand::Haptic { ms: 45 });
                        }
                        Some(_) => {
                            fp.enroll = Some(Enroll::SettingPin);
                            fp.pin_for_enroll = Some(pin.clone());
                            self.android_lock.setting = true;
                            self.android_lock.pending = true;
                            bridge::send_command(&BridgeCommand::SetAndroidPin { pin });
                        }
                    }
                    return Task::none();
                }
                fp.enroll = Some(Enroll::Scanning { total: 0, remaining: 0, hint: None });
                fp.anim = FpAnim { since: Some(Instant::now()), ..Default::default() };
                bridge::send_command(&BridgeCommand::FingerprintEnroll { pin });
                Task::none()
            }
            FpMsg::EnrollEvent(ev) => {
                let (kind, arg) = ev.split_once(' ').unwrap_or((ev.as_str(), ""));
                let n = arg.trim().parse::<i32>().unwrap_or(0);
                match (kind, fp.enroll.as_mut()) {
                    ("wrongpin", Some(_)) => {
                        let error = if n > 0 {
                            format!("Wrong PIN. Try again in {} s", (n + 999) / 1000)
                        } else {
                            "Wrong PIN".to_owned()
                        };
                        fp.enroll = Some(Enroll::Pin { pin: String::new(), error: Some(error), create: false, first: None });
                    }
                    ("progress", Some(Enroll::Scanning { total, remaining, hint })) => {
                        *total = (*total).max(n + 1);
                        *remaining = n;
                        *hint = None;
                        let to = (*total - n) as f32 / *total as f32;
                        let now = Instant::now();
                        fp.anim.tween = Some((fp.anim.current(), to, now));
                        fp.anim.pulse = Some(now);
                        // a light tick per accepted touch (Touch ID / Pixel)
                        bridge::send_command(&BridgeCommand::Haptic { ms: 14 });
                    }
                    ("acquired", Some(Enroll::Scanning { hint, .. })) => {
                        if let Some(h) = acquired_hint(n) {
                            *hint = Some(h);
                        }
                    }
                    ("done", Some(_)) => {
                        fp.enroll = Some(Enroll::Done);
                        let now = Instant::now();
                        fp.anim.tween = Some((fp.anim.current(), 1.0, now));
                        fp.anim.pulse = Some(now);
                        bridge::send_command(&BridgeCommand::Haptic { ms: 30 });
                        return load_task();
                    }
                    // 5 / 10: canceled (by us)
                    ("error", Some(Enroll::Scanning { .. })) if n != 5 && n != 10 => {
                        fp.enroll = Some(match n {
                            3 => Enroll::Failed("Took too long. Try again.".to_owned(), None),
                            8 | 1 => Enroll::Failed("The sensor didn't take it. Try again.".to_owned(), None),
                            _ => Enroll::Failed("Android stopped adding the fingerprint.".to_owned(), Some(format!("error {n}"))),
                        });
                    }
                    ("err", Some(_)) => {
                        fp.enroll = Some(Enroll::Failed("Couldn't add the fingerprint.".to_owned(), Some(arg.to_owned())));
                    }
                    // the helper ended without finishing (killed, crashed)
                    ("end", Some(Enroll::Scanning { .. })) => {
                        fp.enroll = Some(Enroll::Failed("Adding the fingerprint stopped. Try again.".to_owned(), None));
                    }
                    _ => {}
                }
                Task::none()
            }
            FpMsg::EnrollCancel => {
                if matches!(fp.enroll, Some(Enroll::Scanning { .. })) {
                    bridge::send_command(&BridgeCommand::FingerprintEnrollCancel);
                }
                fp.enroll = None;
                load_task()
            }
            FpMsg::EnrollClose => {
                fp.enroll = None;
                load_task()
            }
            FpMsg::Sensor(found) => {
                // (no answer: keep what was known)
                if let Some(s) = found.into_iter().next() {
                    fp.sensor = Some(s);
                }
                Task::none()
            }
            FpMsg::Touch(down) => {
                // a lift is sent once, and only after a touch
                if down == fp.touching {
                    return Task::none();
                }
                fp.touching = down;
                if let Some(s) = fp.sensor.filter(|s| matches!(s.kind, 2 | 3)) {
                    bridge::send_command(&BridgeCommand::FingerprintTouch { down, x: s.x, y: s.y, size: s.r });
                }
                Task::none()
            }
        }
    }

    /// Settings → Security → Fingerprints
    pub(crate) fn view_fingerprints_page(&self) -> Element<'_, Message> {
        if let Some(e) = &self.fp.enroll {
            return self.view_fp_enroll(e);
        }
        let p = self.palette();
        let toks = mobile_pref_row_tokens();
        let fp = &self.fp;
        let unlock = enz_preferences_group(
            enz_preferences_row("Fingerprint unlock")
                .subtitle("Unlock the Lock Screen with a touch on the sensor")
                .icon("shield-check")
                .tokens(toks)
                .switch(self.config.fingerprint_unlock, |_| Message::ToggleFingerprintUnlock)
                .into_element(),
        )
        .bordered(true)
        .into_element();

        let mut rows = column![].spacing(2);
        match &fp.list {
            None => rows = rows.push(container(text("Loading…").size(14.0).color(p.text_muted)).padding([14, 14])),
            Some(list) if list.is_empty() => {
                rows = rows.push(container(text("No fingerprints yet").size(14.0).color(p.text_muted)).padding([14, 14]))
            }
            Some(list) => {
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
                let pressed = p.overlay_pressed();
                let icon_btn = move |icon: &'static str, tint: Color, msg: Message| fp_icon_btn(icon, tint, pressed, msg);
                for (i, f) in list.iter().enumerate() {
                    if i > 0 {
                        rows = rows.push(self.st_divider());
                    }
                    let id = f.id;
                    let name = if f.name.trim().is_empty() { format!("Fingerprint {}", i + 1) } else { f.name.clone() };
                    let line: Element<'_, Message> = match (&fp.rename, fp.confirm_remove) {
                        (Some((rid, value)), _) if *rid == id => row![
                            text_input("Name", value)
                                .on_input(|s| Message::Fp(FpMsg::RenameEdit(s)))
                                .on_submit(Message::Fp(FpMsg::RenameSave))
                                .padding([10, 12])
                                .size(15.0)
                                .width(Length::Fill)
                                .style(input_style),
                            icon_btn("x", p.text_muted, Message::Fp(FpMsg::RenameCancel)),
                            icon_btn("check", p.accent, Message::Fp(FpMsg::RenameSave)),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center)
                        .into(),
                        (_, Some(rid)) if rid == id => row![
                            text(format!("Remove {name}?")).size(15.0).color(p.text).width(Length::Fill),
                            self.st_button(None, "Cancel", StTone::Normal, Message::Fp(FpMsg::RemoveCancel)),
                            self.st_button(None, "Remove", StTone::Destructive, Message::Fp(FpMsg::RemoveConfirm)),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .into(),
                        // the row is the target (as Android's list): a tap opens its name for editing,
                        // with Remove under it; no pencil / trash buttons on every row
                        _ => iced::widget::button(
                            row![
                                enz_icon("fingerprint-pattern").size(20.0).tint(p.text).into_element(),
                                text(name).size(15.5).color(p.text).width(Length::Fill),
                                enz_icon("chevron-right").size(16.0).tint(p.text_muted).into_element(),
                            ]
                            .spacing(12)
                            .align_y(Alignment::Center)
                            .height(Length::Fixed(44.0)),
                        )
                        .on_press(Message::Fp(FpMsg::RenameStart(id)))
                        .padding([0, 2])
                        .style(move |_, status| iced::widget::button::Style {
                            background: matches!(status, iced::widget::button::Status::Pressed)
                                .then_some(iced::Background::Color(pressed)),
                            border: iced::Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        })
                        .into(),
                    };
                    rows = rows.push(container(line).padding([6, 10]));
                    // editing a name: the way to remove it sits under the field
                    if matches!(&fp.rename, Some((rid, _)) if *rid == id) {
                        rows = rows.push(self.st_action_row(
                            "trash-2",
                            "Remove this fingerprint",
                            None,
                            StTone::Destructive,
                            Message::Fp(FpMsg::RemoveAsk(id)),
                        ));
                    }
                }
            }
        }
        let full = fp.list.as_ref().is_some_and(|l| l.len() >= 5);
        if !full {
            rows = rows.push(self.st_divider()).push(self.st_action_row(
                "plus",
                "Add a fingerprint",
                Some("Your PIN first, then a few touches on the sensor".to_owned()),
                StTone::Accent,
                Message::Fp(FpMsg::AddStart),
            ));
        }
        let mut page = column![
            unlock,
            self.st_section("Your fingerprints"),
            enz_preferences_group(rows).bordered(true).into_element(),
        ]
        .spacing(8)
        .width(Length::Fill);
        if let Some(e) = &fp.error {
            page = page.push(container(text(e.clone()).size(12.5).color(p.danger)).padding([0, 6]));
        }
        page.push(self.st_note(
            "The fingerprints stay in Android's secure hardware; the shell only learns whether a touch matched. \
             Up to five.",
        ))
        .into()
    }

    fn view_fp_enroll(&self, e: &Enroll) -> Element<'static, Message> {
        let p = self.palette();
        let ink = p.text;
        // a page of its own (Pixel / Touch ID): title and words on top, the picture in the
        // middle, the buttons at the bottom
        let page = |title: String, sub: String, picture: Element<'static, Message>, below: Element<'static, Message>, buttons: Element<'static, Message>| -> Element<'static, Message> {
            column![
                Space::new().height(Length::Fixed(6.0)),
                text(title).size(25.0).font(iced::Font { weight: iced::font::Weight::Semibold, ..iced::Font::DEFAULT }).color(ink).align_x(iced::alignment::Horizontal::Center).width(Length::Fill),
                container(text(sub).size(14.5).color(p.text_muted).align_x(iced::alignment::Horizontal::Center).width(Length::Fill)).padding([0, 12]),
                Space::new().height(Length::Fixed(18.0)),
                container(picture).width(Length::Fill).center_x(Length::Fill),
                container(below).width(Length::Fill).center_x(Length::Fill).height(Length::Fixed(44.0)).center_y(Length::Fixed(44.0)),
                Space::new().height(Length::Fixed(18.0)),
                buttons,
            ]
            .spacing(8)
            .width(Length::Fill)
            .into()
        };
        let a = &self.fp.anim;
        match e {
            Enroll::SettingPin => page(
                "Setting your PIN".to_owned(),
                "A moment: then the sensor.".to_owned(),
                fp_badge_small("lock", p.accent),
                Space::new().into(),
                Space::new().into(),
            ),
            Enroll::Pin { pin, error, create, first } => {
                // (a long PIN's dots close up, so 16 fit)
                let mut dots = row![].spacing(if pin.len() > 8 { 5 } else { 14 }).align_y(Alignment::Center);
                for i in 0..pin.len().max(4) {
                    let on = i < pin.len();
                    let (fill, edge) = if on { (p.text, p.text) } else { (Color::TRANSPARENT, p.text_muted) };
                    dots = dots.push(container(Space::new().width(Length::Fixed(13.0)).height(Length::Fixed(13.0))).style(
                        move |_| container::Style {
                            background: Some(Background::Color(fill)),
                            border: Border { color: edge, width: 1.5, radius: 6.5.into() },
                            ..Default::default()
                        },
                    ));
                }
                let key_bg = mix(p.background, p.text, 0.09);
                let key_pressed = mix(p.background, p.text, 0.22);
                let key = move |label: Element<'static, Message>, msg: Message| -> Element<'static, Message> {
                    container(
                        button(container(label).center_x(Length::Fixed(64.0)).center_y(Length::Fixed(64.0)))
                            .on_press(msg)
                            .padding(0)
                            .style(move |_, st| button::Style {
                                background: Some(Background::Color(if matches!(st, button::Status::Pressed) { key_pressed } else { key_bg })),
                                border: Border { radius: 32.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    )
                    .width(Length::Fill)
                    .center_x(Length::Fill)
                    .into()
                };
                let d = move |c: char| key(text(c.to_string()).size(28.0).color(ink).into(), Message::Fp(FpMsg::PinDigit(c)));
                let pad = column![
                    row![d('1'), d('2'), d('3')].spacing(10),
                    row![d('4'), d('5'), d('6')].spacing(10),
                    row![d('7'), d('8'), d('9')].spacing(10),
                    row![
                        Space::new().width(Length::Fill),
                        d('0'),
                        container(
                            button(container(enz_icon("delete").size(24.0).tint(ink).into_element()).center_x(Length::Fixed(64.0)).center_y(Length::Fixed(64.0)))
                                .on_press(Message::Fp(FpMsg::PinBack))
                                .padding(0)
                                .style(|_, _| button::Style { background: None, ..Default::default() }),
                        )
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                    ]
                    .spacing(10),
                ]
                .spacing(10)
                .padding([0, 24]);
                let below: Element<'static, Message> = match error {
                    Some(err) => text(err.clone()).size(13.5).color(p.danger).into(),
                    None => dots.into(),
                };
                column![
                    page(
                        match (create, first.is_some()) {
                            (false, _) => "Enter your PIN".to_owned(),
                            (true, false) => "Choose a PIN".to_owned(),
                            (true, true) => "Enter it again".to_owned(),
                        },
                        if *create {
                            "Fingerprints need a PIN, and the phone has none yet. It unlocks the phone and is asked for after a restart.".to_owned()
                        } else {
                            "Fingerprints are kept behind your PIN: the one that unlocks the phone.".to_owned()
                        },
                        fp_badge_small("lock", p.accent),
                        below,
                        pad.into(),
                    ),
                    fp_buttons(
                        self.st_button(None, "Cancel", StTone::Normal, Message::Fp(FpMsg::EnrollCancel)),
                        Some(self.st_button(None, "Continue", StTone::Accent, Message::Fp(FpMsg::PinSubmit))),
                    ),
                ]
                .into()
            }
            Enroll::Scanning { total, hint, .. } if *total == 0 => {
                let t = a.since.map_or(0.0, |s| s.elapsed().as_secs_f32());
                // under the screen: the mark sits on the sensor itself (`fp_enroll_mark`)
                let picture: Element<'static, Message> = if self.udfps().is_some() {
                    Space::new().into()
                } else {
                    canvas(SensorHint { t, body: mix(p.background, p.text, 0.16), edge: mix(p.background, p.text, 0.42), accent: p.accent })
                        .width(Length::Fixed(240.0))
                        .height(Length::Fixed(250.0))
                        .into()
                };
                page(
                    "Touch the sensor".to_owned(),
                    self.sensor_place().to_owned(),
                    picture,
                    fp_hint(*hint, &p),
                    if self.udfps().is_some() {
                        Space::new().into()
                    } else {
                        fp_buttons(self.st_button(None, "Cancel", StTone::Normal, Message::Fp(FpMsg::EnrollCancel)), None)
                    },
                )
            }
            Enroll::Scanning { hint, .. } => {
                let v = a.current();
                let edges = v >= 0.55;
                let (title, sub) = if edges {
                    ("Now the edges", "Touch with the sides and the tip of your finger, a little differently each time.")
                } else {
                    ("Lift, then touch again", "Keep lifting and touching to add different parts of your finger.")
                };
                page(
                    title.to_owned(),
                    sub.to_owned(),
                    if self.udfps().is_some() { Space::new().into() } else { fp_picture(v, a.pulse_t(), &p, false) },
                    fp_hint(*hint, &p),
                    if self.udfps().is_some() {
                        Space::new().into()
                    } else {
                        fp_buttons(self.st_button(None, "Cancel", StTone::Normal, Message::Fp(FpMsg::EnrollCancel)), None)
                    },
                )
            }
            Enroll::Done => page(
                "Fingerprint added".to_owned(),
                "Touch the sensor to unlock. Rename it in the list to tell your fingers apart.".to_owned(),
                fp_picture(a.current(), a.pulse_t(), &p, true),
                Space::new().into(),
                fp_buttons(
                    self.st_button(None, "Add another", StTone::Normal, Message::Fp(FpMsg::AddStart)),
                    Some(self.st_button(None, "Done", StTone::Accent, Message::Fp(FpMsg::EnrollClose))),
                ),
            ),
            Enroll::Failed(why, detail) => page(
                why.clone(),
                "Nothing was added. You can try again.".to_owned(),
                fp_badge("x", p.danger),
                text(detail.clone().unwrap_or_default())
                    .size(11.5)
                    .color(p.text_muted)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .into(),
                fp_buttons(
                    self.st_button(None, "Close", StTone::Normal, Message::Fp(FpMsg::EnrollClose)),
                    Some(self.st_button(None, "Try again", StTone::Accent, Message::Fp(FpMsg::AddStart))),
                ),
            ),
        }
    }

    /// Enrolling on a sensor under the screen: its mark on the sensor itself (Pixel), the
    /// progress ring around it, the print filling as parts are added. `top`: where the layer it
    /// goes in starts on the screen (dp)
    pub(crate) fn fp_enroll_mark(&self, top: f32) -> Option<Element<'static, Message>> {
        let u = self.udfps()?;
        let Some(Enroll::Scanning { total, .. }) = &self.fp.enroll else { return None };
        let p = self.palette();
        let a = &self.fp.anim;
        let breathe = (*total == 0).then(|| a.since.map_or(0.0, |s| s.elapsed().as_secs_f32()));
        let mark = self.udfps_mark(
            u,
            top,
            UdfpsMark {
                r: u.r,
                value: if *total == 0 { 0.0 } else { a.current() },
                pulse: a.pulse_t(),
                breathe,
                ring: Some((mix(p.background, p.text, 0.12), p.accent)),
                disc: mix(p.background, p.text, 0.12),
                print: (mix(p.background, p.text, 0.62), p.accent),
                lit: u.light && self.fp.touching,
            },
        );
        // Cancel at the window's foot, below the sensor (the page's words stay on top)
        let cancel = container(fp_buttons(self.st_button(None, "Cancel", StTone::Normal, Message::Fp(FpMsg::EnrollCancel)), None))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(Padding { left: 16.0, right: 16.0, bottom: 20.0, top: 0.0 });
        Some(stack![mark, cancel].width(Length::Fill).height(Length::Fill).into())
    }

    /// A sensor's mark placed on it, taking the finger (down / up go to Android)
    pub(crate) fn udfps_mark(&self, u: Udfps, top: f32, mark: UdfpsMark) -> Element<'static, Message> {
        let side = 2.0 * (u.r + MARK_MARGIN);
        let spot = iced::widget::mouse_area(canvas(mark).width(Length::Fixed(side)).height(Length::Fixed(side)))
            .on_press(Message::Fp(FpMsg::Touch(true)))
            .on_release(Message::Fp(FpMsg::Touch(false)))
            .on_exit(Message::Fp(FpMsg::Touch(false)));
        container(spot)
            .padding(Padding { left: (u.cx - side / 2.0).max(0.0), top: (u.cy - top - side / 2.0).max(0.0), ..Padding::ZERO })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Whether the enrollment picture is moving (frames wanted)
    pub(crate) fn fp_animating(&self) -> bool {
        let a = &self.fp.anim;
        a.tween.is_some()
            || a.pulse.is_some()
            || matches!(self.fp.enroll, Some(Enroll::Scanning { total: 0, .. }))
    }
}

fn fp_icon_btn(icon: &'static str, tint: Color, pressed: Color, msg: Message) -> Element<'static, Message> {
    button(
        container(enz_icon(icon).size(18.0).tint(tint).into_element())
            .width(Length::Fixed(40.0))
            .height(Length::Fixed(40.0))
            .center_x(Length::Fixed(40.0))
            .center_y(Length::Fixed(40.0)),
    )
    .on_press(msg)
    .padding(0)
    .style(move |_, st| button::Style {
        background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
        border: Border { radius: 20.0.into(), ..Default::default() },
        ..Default::default()
    })
    .into()
}


impl FpAnim {
    /// The progress shown now (easing out to the latest)
    pub fn current(&self) -> f32 {
        match self.tween {
            Some((from, to, t0)) => {
                let x = (t0.elapsed().as_secs_f32() / TWEEN.as_secs_f32()).min(1.0);
                from + (to - from) * (1.0 - (1.0 - x).powi(3))
            }
            None => self.shown,
        }
    }

    /// 0..1 through the pulse of the last accepted touch
    fn pulse_t(&self) -> Option<f32> {
        self.pulse.map(|t| (t.elapsed().as_secs_f32() / PULSE.as_secs_f32()).min(1.0))
    }
}

/// Bottom buttons, side by side
fn fp_buttons(a: Element<'static, Message>, b: Option<Element<'static, Message>>) -> Element<'static, Message> {
    match b {
        Some(b) => row![container(a).width(Length::Fill).center_x(Length::Fill), container(b).width(Length::Fill).center_x(Length::Fill)]
            .spacing(10)
            .width(Length::Fill)
            .into(),
        None => container(a).width(Length::Fill).center_x(Length::Fill).into(),
    }
}

/// The sensor's last complaint, as a soft pill (or nothing)
fn fp_hint(hint: Option<&'static str>, p: &Palette) -> Element<'static, Message> {
    let (ink, warn) = (p.text, p.warning);
    match hint {
        Some(h) => container(text(h).size(13.5).color(ink))
            .padding([7, 14])
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: 0.18, ..warn })),
                border: Border { radius: 16.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into(),
        None => Space::new().into(),
    }
}

/// A smaller badge (above the PIN keypad, which needs the room)
fn fp_badge_small(icon: &'static str, tint: Color) -> Element<'static, Message> {
    container(enz_icon(icon).size(30.0).tint(tint).into_element())
        .width(Length::Fixed(68.0))
        .height(Length::Fixed(68.0))
        .center_x(Length::Fixed(68.0))
        .center_y(Length::Fixed(68.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.14, ..tint })),
            border: Border { radius: 34.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

/// A glyph in a soft circle (PIN, failure)
fn fp_badge(icon: &'static str, tint: Color) -> Element<'static, Message> {
    container(enz_icon(icon).size(48.0).tint(tint).into_element())
        .width(Length::Fixed(120.0))
        .height(Length::Fixed(120.0))
        .center_x(Length::Fixed(120.0))
        .center_y(Length::Fixed(120.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.14, ..tint })),
            border: Border { radius: 60.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

const PICTURE: f32 = 240.0;
const PRINT: f32 = 128.0;

/// The print filling from the bottom up inside its progress ring (done: a check takes its place)
fn fp_picture(v: f32, pulse: Option<f32>, p: &Palette, done: bool) -> Element<'static, Message> {
    let success = p.success;
    let ring = canvas(EnrollRing {
        value: v,
        pulse,
        track: mix(p.background, p.text, 0.12),
        fill: if done { p.success } else { p.accent },
        print: (!done).then(|| (mix(p.background, p.text, 0.28), p.accent)),
    })
    .width(Length::Fixed(PICTURE))
    .height(Length::Fixed(PICTURE));
    let centre: Element<'static, Message> = if done {
        container(enz_icon("check").size(64.0).tint(p.success).into_element())
            .width(Length::Fixed(PRINT))
            .height(Length::Fixed(PRINT))
            .center_x(Length::Fixed(PRINT))
            .center_y(Length::Fixed(PRINT))
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: 0.16, ..success })),
                border: Border { radius: (PRINT / 2.0).into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    } else {
        // (the print is drawn by the ring's canvas: muted, the added part lit from the bottom up)
        Space::new().width(Length::Fixed(PRINT)).height(Length::Fixed(PRINT)).into()
    };
    stack![
        ring,
        container(centre)
            .width(Length::Fixed(PICTURE))
            .height(Length::Fixed(PICTURE))
            .center_x(Length::Fixed(PICTURE))
            .center_y(Length::Fixed(PICTURE)),
    ]
    .into()
}

/// The progress ring, and a ring pulsing out after each accepted touch
struct EnrollRing {
    value: f32,
    pulse: Option<f32>,
    track: Color,
    fill: Color,
    /// The print in the middle: (not yet added, added)
    print: Option<(Color, Color)>,
}

fn hex(c: Color) -> String {
    let [r, g, b, _] = c.into_rgba8();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The print (Lucide's fingerprint, thinner lines for this size): muted, with the part already
/// added (`v` of it, from the bottom up) in the accent. Cached per step of 1/100.
fn print_svg(v: f32, muted: Color, lit: Color) -> iced::advanced::svg::Handle {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Mutex<Option<HashMap<(u32, String, String), iced::advanced::svg::Handle>>> = Mutex::new(None);
    let step = (v.clamp(0.0, 1.0) * 100.0).round() as u32;
    let (m, l) = (hex(muted), hex(lit));
    let key = (step, m.clone(), l.clone());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = cache.get_or_insert_with(HashMap::new);
    if let Some(h) = map.get(&key) {
        return h.clone();
    }
    if map.len() > 300 {
        map.clear();
    }
    let src = include_str!("../assets/lucide/fingerprint-pattern.svg");
    let inner = src
        .find('>')
        .and_then(|start| src.rfind("</svg>").map(|end| &src[start + 1..end]))
        .unwrap_or("");
    let y = 24.0 * (1.0 - step as f32 / 100.0);
    let doc = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke-linecap='round' \
         stroke-linejoin='round' stroke-width='1.25'><defs><clipPath id='lit'><rect x='-1' y='{y}' width='26' \
         height='{h}'/></clipPath></defs><g stroke='{m}'>{inner}</g><g stroke='{l}' clip-path='url(#lit)'>{inner}</g></svg>",
        h = 25.0 - y,
    );
    let h = iced::advanced::svg::Handle::from_memory(doc.into_bytes());
    map.insert(key, h.clone());
    h
}

impl<M> iced::widget::canvas::Program<M> for EnrollRing {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{self, Path, Stroke};
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let c = frame.center();
        let w = 7.0;
        let r = bounds.width.min(bounds.height) * 0.5 - 14.0;
        if let Some(t) = self.pulse {
            let pr = r * (0.62 + 0.40 * t);
            let a = (1.0 - t) * 0.35;
            frame.stroke(&Path::circle(c, pr), Stroke::default().with_width(3.0).with_color(Color { a, ..self.fill }));
        }
        frame.stroke(&Path::circle(c, r), Stroke::default().with_width(w).with_color(self.track));
        let v = self.value.clamp(0.0, 1.0);
        if v > 0.002 {
            let start = -std::f32::consts::FRAC_PI_2;
            let arc = Path::new(|b| {
                b.arc(canvas::path::Arc {
                    center: c,
                    radius: r,
                    start_angle: iced::Radians(start),
                    end_angle: iced::Radians(start + v * std::f32::consts::TAU),
                });
            });
            frame.stroke(&arc, Stroke::default().with_width(w).with_color(self.fill).with_line_cap(canvas::LineCap::Round));
        }
        if let Some((muted, lit)) = self.print {
            let side = PRINT;
            let rect = iced::Rectangle { x: c.x - side / 2.0, y: c.y - side / 2.0, width: side, height: side };
            frame.draw_svg(rect, iced::advanced::svg::Svg::new(print_svg(v, muted, lit)));
        }
        vec![frame.into_geometry()]
    }
}

/// Room around an under-display sensor's mark for its ring and pulse
const MARK_MARGIN: f32 = 26.0;

/// An under-display sensor's mark, drawn on the sensor: a soft disc the size of the sensor with
/// the print in it (filled from the bottom up as parts are added), and while enrolling the
/// progress ring around it. `lit`: the bright spot an optical sensor reads by, while a finger
/// is on it (only where its HAL doesn't light it)
pub(crate) struct UdfpsMark {
    pub r: f32,
    pub value: f32,
    pub pulse: Option<f32>,
    /// Seconds since the first-touch screen opened: the mark breathes until a part is added
    pub breathe: Option<f32>,
    /// (track, fill), or no ring (the lock screen)
    pub ring: Option<(Color, Color)>,
    pub disc: Color,
    /// (not yet added, added)
    pub print: (Color, Color),
    pub lit: bool,
}

impl<M> iced::widget::canvas::Program<M> for UdfpsMark {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{self, Path, Stroke};
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let c = frame.center();
        let rr = self.r + 12.0;
        if let Some(t) = self.breathe {
            let k = 0.5 + 0.5 * (t * 2.4).sin();
            frame.fill(&Path::circle(c, self.r + 4.0 + 6.0 * k), Color { a: 0.10 + 0.10 * k, ..self.print.1 });
        }
        if let (Some(t), Some((_, fill))) = (self.pulse, self.ring) {
            frame.stroke(
                &Path::circle(c, rr + 12.0 * t),
                Stroke::default().with_width(3.0).with_color(Color { a: (1.0 - t) * 0.4, ..fill }),
            );
        }
        frame.fill(&Path::circle(c, self.r), if self.lit { Color::WHITE } else { self.disc });
        if let Some((track, fill)) = self.ring {
            frame.stroke(&Path::circle(c, rr), Stroke::default().with_width(5.0).with_color(track));
            let v = self.value.clamp(0.0, 1.0);
            if v > 0.002 {
                let start = -std::f32::consts::FRAC_PI_2;
                let arc = Path::new(|b| {
                    b.arc(canvas::path::Arc {
                        center: c,
                        radius: rr,
                        start_angle: iced::Radians(start),
                        end_angle: iced::Radians(start + v * std::f32::consts::TAU),
                    });
                });
                frame.stroke(&arc, Stroke::default().with_width(5.0).with_color(fill).with_line_cap(canvas::LineCap::Round));
            }
        }
        if !self.lit {
            let side = self.r * 1.35;
            let rect = iced::Rectangle { x: c.x - side / 2.0, y: c.y - side / 2.0, width: side, height: side };
            frame.draw_svg(rect, iced::advanced::svg::Svg::new(print_svg(self.value, self.print.0, self.print.1)));
        }
        vec![frame.into_geometry()]
    }
}

/// The first touch: the phone from the side, its power key (the sensor) glowing, a fingertip
/// coming to rest on it again and again
struct SensorHint {
    /// Seconds since shown
    t: f32,
    body: Color,
    edge: Color,
    accent: Color,
}

impl<M> iced::widget::canvas::Program<M> for SensorHint {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{self, Path, Stroke};
        use iced::{Point, Size};
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        // the phone, slightly left of centre so the finger fits on its right
        let (pw, ph) = (112.0, 220.0);
        let x0 = bounds.width * 0.5 - pw * 0.5 - 18.0;
        let y0 = (bounds.height - ph) * 0.5;
        let body = Path::rounded_rectangle(Point::new(x0, y0), Size::new(pw, ph), 18.0.into());
        frame.fill(&body, self.body);
        frame.stroke(&body, Stroke::default().with_width(2.0).with_color(self.edge));
        let screen = Path::rounded_rectangle(Point::new(x0 + 7.0, y0 + 7.0), Size::new(pw - 14.0, ph - 14.0), 12.0.into());
        frame.stroke(&screen, Stroke::default().with_width(1.0).with_color(Color { a: 0.35, ..self.edge }));
        // the power key: the sensor
        let key_y = y0 + ph * 0.34;
        let key = Path::rounded_rectangle(Point::new(x0 + pw - 1.0, key_y), Size::new(6.0, 40.0), 3.0.into());
        let breathe = 0.55 + 0.45 * (self.t * 3.2).sin().abs();
        frame.fill(&key, Color { a: breathe, ..self.accent });
        // glow around the key
        frame.fill(
            &Path::circle(Point::new(x0 + pw + 3.0, key_y + 20.0), 26.0),
            Color { a: 0.12 * breathe, ..self.accent },
        );
        // the fingertip: comes in, rests, lifts (1.6 s)
        let cycle = (self.t % 1.6) / 1.6;
        let reach = if cycle < 0.35 {
            cycle / 0.35
        } else if cycle < 0.7 {
            1.0
        } else {
            1.0 - (cycle - 0.7) / 0.3
        };
        let ease = 1.0 - (1.0 - reach).powi(2);
        let fx = x0 + pw + 52.0 - 30.0 * ease;
        let tip = Path::rounded_rectangle(Point::new(fx, key_y + 2.0), Size::new(70.0, 36.0), 18.0.into());
        frame.fill(&tip, Color { a: 0.85, ..self.edge });
        if reach > 0.99 {
            frame.stroke(
                &Path::circle(Point::new(x0 + pw + 3.0, key_y + 20.0), 30.0),
                Stroke::default().with_width(2.0).with_color(Color { a: 0.5, ..self.accent }),
            );
        }
        vec![frame.into_geometry()]
    }
}

impl PhoneShell {
    /// Android answered a PIN this page set for enrolling: on to the sensor (`ok`), or say why not
    pub(crate) fn android_pin_set(&mut self, ok: bool) -> Task<Message> {
        let Some(pin) = self.fp.pin_for_enroll.take() else { return Task::none() };
        if !matches!(self.fp.enroll, Some(Enroll::SettingPin)) {
            return Task::none();
        }
        if ok {
            // one PIN: the Lock Screen's too (`pin_sync`)
            self.keep_pin(desktop_apps::hash_pin(&pin), pin.len() as u8);
            self.fp.enroll = Some(Enroll::Scanning { total: 0, remaining: 0, hint: None });
            self.fp.anim = FpAnim { since: Some(Instant::now()), ..Default::default() };
            bridge::send_command(&BridgeCommand::FingerprintEnroll { pin });
        } else {
            self.fp.enroll = Some(Enroll::Failed("The PIN wasn't set".to_owned(), None));
        }
        Task::none()
    }
}
