//! An Android app's BiometricPrompt, drawn by the shell (Android's SystemUI, which drew it, is
//! left out): the app's title and words, the fingerprint (its mark on an under-display sensor,
//! where a finger goes to Android for the prompt's request), the app's own button, and the PIN
//! instead when the app allows it. The compositor brings the prompt's events (`android_prompt`)
//! and takes the answers back to Android (`AndroidPromptAnswer`).

use super::*;
use iced::widget::column;
use iced::border::Radius;

#[derive(Debug, Clone)]
pub(crate) enum PromptMsg {
    Power(PowerMenu),
    /// A computer that wants to debug the phone: "once", "always" or "deny"
    Adb(&'static str),
    /// The app's own button (Cancel, "Use password"…)
    Negative,
    /// Outside the sheet / Back: the prompt is cancelled
    Cancel,
    /// A match the app asked to confirm
    Confirm,
    /// The PIN instead of a finger
    UsePin,
    Digit(&'static str),
    Delete,
    Enter,
}

/// A computer asks to debug this phone (the compositor's DebugConsent holds the request)
#[derive(Debug, Clone)]
pub(crate) struct AdbAsk {
    id: i64,
    title: &'static str,
    body: String,
    /// The key's fingerprint, or the network
    detail: String,
    shown: Instant,
}

impl AdbAsk {
    fn new(v: &serde_json::Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        let (title, body, detail) = if v["wifi"].as_bool()? {
            ("Allow wireless debugging?", "Paired computers will be able to control this phone on this network.".to_owned(), format!("{}\n{}", s("ssid"), s("bssid")))
        } else {
            let who = match s("computer") {
                c if c.is_empty() => "A computer".to_owned(),
                c => format!("A computer calling itself “{c}”"),
            };
            ("Allow USB debugging?", format!("{who} will be able to control this phone and read its data."), format!("Key fingerprint\n{}", s("fingerprint")))
        };
        Some(Self { id: v["id"].as_i64()?, title, body, detail, shown: Instant::now() })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PowerMenu {
    Main, Lock, Emergency, Restart, Off, ShuttingDown, Restarting,
}

/// The prompt on screen
#[derive(Debug, Clone, Default)]
pub(crate) struct AndroidPrompt {
    sim: Option<SimEntry>,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub negative: String,
    /// A fingerprint sensor reads for it
    pub biometric: bool,
    /// The PIN may be used instead
    pub pin_allowed: bool,
    /// A match is confirmed with a tap
    pub confirm: bool,
    /// The PIN pad is up
    pub pin_mode: bool,
    pub pin: String,
    /// A line under the title: a hint, an error, the match
    pub status: Option<(String, bool)>,
    /// The finger matched
    pub matched: bool,
    /// A PIN is being checked
    pub checking: bool,
}

#[derive(Clone, Default)]
struct SimEntry {
    slot: i64,
    sub: i64,
    mode: i64,
    puk: String,
    new_pin: String,
}

impl std::fmt::Debug for SimEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SIM")
    }
}

impl SimEntry {
    fn hint(&self) -> &'static str {
        match (self.mode, self.puk.is_empty(), self.new_pin.is_empty()) {
            (3, true, _) => "Enter the 8-digit PUK from your carrier",
            (3, false, true) => "Choose a new SIM PIN (4–8 digits)",
            (3, false, false) => "Repeat the new SIM PIN",
            _ => "Enter your SIM PIN (4–8 digits)",
        }
    }

    fn enter(&mut self, digits: String) -> Result<Option<String>, &'static str> {
        if self.mode == 3 && self.puk.is_empty() {
            if digits.len() != 8 { return Err("The PUK must have 8 digits"); }
            self.puk = digits;
            return Ok(None);
        }
        if !(4..=8).contains(&digits.len()) { return Err("A SIM PIN has 4–8 digits"); }
        let prefix = format!("sim {} {} {}", self.slot, self.sub, self.mode);
        if self.mode == 2 { return Ok(Some(format!("{prefix} {digits}"))); }
        if self.new_pin.is_empty() {
            self.new_pin = digits;
            return Ok(None);
        }
        if std::mem::take(&mut self.new_pin) != digits { return Err("PINs differ. Choose a new SIM PIN"); }
        Ok(Some(format!("{prefix} {} {digits}", std::mem::take(&mut self.puk))))
    }
}

impl PhoneShell {
    pub(crate) fn android_prompt_event(&mut self, v: serde_json::Value) -> Task<Message> {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_owned();
        let b = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
        match v.get("event").and_then(|e| e.as_str()).unwrap_or("") {
            "powerhide" if self.power_menu.is_some() => self.update_android_prompt(PromptMsg::Cancel),
            "power" | "shutdown" | "restarting" if !settings_app::settings_mode() => {
                self.power_menu = Some(match s("event").as_str() {
                    "shutdown" => PowerMenu::ShuttingDown,
                    "restarting" => PowerMenu::Restarting,
                    _ => {
                        bridge::send_command(&BridgeCommand::AndroidPromptAnswer { answer: "power shown".into() });
                        PowerMenu::Main
                    }
                });
                self.open_prompt()
            }
            // (while locked it waits: the compositor sends it again after the unlock)
            "adb" if !self.locked && !settings_app::settings_mode() => {
                let Some(ask) = AdbAsk::new(&v) else { return Task::none() };
                if self.adb_ask.as_ref().is_none_or(|a| a.id != ask.id) {
                    self.adb_ask = Some(ask);
                }
                self.open_prompt()
            }
            "adbend" => {
                self.adb_ask = None;
                if self.android_prompt.is_none() { self.close_android_prompt() } else { Task::none() }
            }
            "simend" | "simerror" if self.android_prompt.as_ref().is_some_and(|p| p.sim.is_some()) => {
                if s("event") == "simend" { return self.close_android_prompt(); }
                if let Some(p) = self.android_prompt.as_mut() {
                    p.checking = false;
                    p.status = Some(("SIM unavailable. Try again later".into(), true));
                }
                Task::none()
            }
            "sim" if self.android_prompt.as_ref().is_none_or(|p| p.sim.is_some()) => {
                let n = |k: &str| v[k].as_i64().unwrap_or(-1);
                let sim = SimEntry { slot: n("slot"), sub: n("sub"), mode: n("mode"), ..Default::default() };
                let attempts = n("attempts");
                self.android_prompt = Some(AndroidPrompt {
                    title: format!("Unlock SIM {}", sim.slot + 1),
                    subtitle: match attempts {
                        -2 => "SIM unavailable. Try again later".into(),
                        -1 => String::new(),
                        0 => "No attempts left. Contact your carrier".into(),
                        1 => "Incorrect code. One attempt left".into(),
                        n => format!("Incorrect code. {n} attempts left"),
                    },
                    checking: attempts == 0,
                    negative: "Later".into(),
                    sim: Some(sim),
                    pin_mode: true,
                    ..Default::default()
                });
                self.open_prompt()
            }
            "show" => {
                let biometric = b("biometric");
                self.android_prompt = Some(AndroidPrompt {
                    title: s("title"),
                    subtitle: s("subtitle"),
                    description: s("description"),
                    negative: s("negative"),
                    biometric,
                    pin_allowed: b("pin"),
                    confirm: b("confirm"),
                    // only the PIN asked for: straight to the keypad
                    pin_mode: !biometric,
                    ..Default::default()
                });
                self.open_prompt()
            }
            _ if self.android_prompt.as_ref().is_some_and(|p| p.sim.is_some()) => Task::none(),
            "ok" => {
                if let Some(p) = self.android_prompt.as_mut() {
                    p.matched = true;
                    p.status = Some((if p.confirm { "Fingerprint recognised. Tap Confirm" } else { "Fingerprint recognised" }.to_owned(), false));
                }
                Task::none()
            }
            "help" => {
                let t = s("text");
                if let Some(p) = self.android_prompt.as_mut()
                    && !t.is_empty()
                    && !p.matched
                {
                    p.status = Some((t, true));
                }
                Task::none()
            }
            "error" => {
                let code = v.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
                if let Some(p) = self.android_prompt.as_mut() {
                    // (5: cancelled, which the switch to the PIN also is)
                    if code == 5 && p.pin_mode {
                        return Task::none();
                    }
                    p.status = Some((prompt_error_text(code).to_owned(), true));
                }
                Task::none()
            }
            "pin" => {
                if let Some(p) = self.android_prompt.as_mut() {
                    p.checking = false;
                    if !b("ok") {
                        p.pin.clear();
                        let wait = v.get("wait_ms").and_then(|w| w.as_i64()).unwrap_or(0);
                        p.status = Some((
                            if wait > 0 { format!("Wrong PIN. Try again in {} s", (wait + 999) / 1000) } else { "Wrong PIN".to_owned() },
                            true,
                        ));
                    }
                }
                Task::none()
            }
            "end" => self.close_android_prompt(),
            _ => Task::none(),
        }
    }

    fn open_prompt(&mut self) -> Task<Message> {
        if self.prompt_window.is_some() || settings_app::settings_mode() {
            return Task::none();
        }
        let (id, task) = open_shell_window(ShellWindowKind::Prompt, Size::new(screen::w(), screen::h()), true);
        self.windows.insert(id, ShellWindowKind::Prompt);
        self.prompt_window = Some(id);
        task
    }

    pub(crate) fn close_android_prompt(&mut self) -> Task<Message> {
        self.android_prompt = None;
        if self.power_menu.is_some() || self.adb_ask.is_some() { return Task::none(); }
        if let Some(id) = self.prompt_window.take() {
            self.windows.remove(&id);
            return window::close(id);
        }
        Task::none()
    }

    pub(crate) fn update_android_prompt(&mut self, m: PromptMsg) -> Task<Message> {
        if let Some(menu) = self.power_menu {
            use PowerMenu::*;
            let action = match m {
                PromptMsg::Power(action) => action,
                PromptMsg::Cancel => Main,
                _ => return Task::none(),
            };
            if matches!(menu, Restarting | ShuttingDown) { return Task::none(); }
            if matches!(action, Restart | Off) && action != menu {
                self.power_menu = Some(action);
                return Task::none();
            }
            let command = match action { Restart => "restart", Off => "off", _ => "hide" };
            bridge::send_command(&BridgeCommand::AndroidPromptAnswer { answer: format!("power {command}") });
            self.power_menu = None;
            let close = if self.android_prompt.is_none() { self.close_android_prompt() } else { Task::none() };
            if matches!(action, Lock | Emergency) {
                let lock = self.activate_lockscreen(false);
                if action == Emergency && self.locked {
                    return Task::batch([close, lock, self.update(Message::LockEmergency(true))]);
                }
                return Task::batch([close, lock]);
            }
            return close;
        }
        if self.android_prompt.is_none()
            && let Some(ask) = &self.adb_ask
        {
            let verdict = match m {
                PromptMsg::Adb(v) => v,
                PromptMsg::Cancel => "deny",
                _ => return Task::none(),
            };
            // (a tap meant for what was on screen before never allows a computer)
            if ask.shown.elapsed() < Duration::from_millis(800) { return Task::none(); }
            bridge::send_command(&BridgeCommand::AndroidPromptAnswer { answer: format!("adb {} {verdict}", ask.id) });
            self.adb_ask = None;
            return self.close_android_prompt();
        }
        let Some(p) = self.android_prompt.as_mut() else { return Task::none() };
        let send = |a: String| bridge::send_command(&BridgeCommand::AndroidPromptAnswer { answer: a });
        if let Some(sim) = p.sim.as_mut() {
            match m {
                PromptMsg::Negative | PromptMsg::Cancel => {
                    send(format!("sim {} {} later", sim.slot, sim.sub));
                    return self.close_android_prompt();
                }
                PromptMsg::Enter if !p.checking => {
                    match sim.enter(std::mem::take(&mut p.pin)) {
                        Ok(Some(answer)) => { p.checking = true; send(answer); }
                        Ok(None) => p.status = None,
                        Err(e) => p.status = Some((e.into(), true)),
                    }
                    return Task::none();
                }
                PromptMsg::Digit(_) if p.pin.len() < 8 => {}
                PromptMsg::Delete => {}
                _ => return Task::none(),
            }
        }
        match m {
            PromptMsg::Power(_) | PromptMsg::Adb(_) => {}
            // (no button of the app's own: the shell's Cancel is a plain cancel)
            PromptMsg::Negative => send(if p.negative.is_empty() { "cancel" } else { "negative" }.into()),
            PromptMsg::Cancel => send("cancel".into()),
            PromptMsg::Confirm => send("confirm".into()),
            PromptMsg::UsePin => {
                p.pin_mode = true;
                p.status = None;
                send("usepin".into());
            }
            PromptMsg::Digit(d) => {
                if p.pin.len() < 16 && !p.checking {
                    p.pin.push_str(d);
                    p.status = None;
                }
            }
            PromptMsg::Delete => {
                p.pin.pop();
            }
            PromptMsg::Enter => {
                if p.pin.len() >= 4 && !p.checking {
                    p.checking = true;
                    let pin = std::mem::take(&mut p.pin);
                    send(format!("pin {pin}"));
                }
            }
        }
        Task::none()
    }

    pub(crate) fn view_android_prompt(&self) -> Element<'_, Message> {
        if let Some(menu) = self.power_menu {
            use PowerMenu::*;
            let pal = self.palette();
            let title = match menu {
                Restart => "Restart this phone?",
                Off => "Power off this phone?",
                Restarting => "Restarting…",
                ShuttingDown => "Powering off…",
                _ => "Power",
            };
            let mut sheet = column![text(title).size(22).color(pal.text)].spacing(14).align_x(Alignment::Center);
            if !matches!(menu, ShuttingDown | Restarting) {
                for (action, label) in [(Off, "Power off"), (Restart, "Restart"), (Lock, "Lock"), (Emergency, "Emergency")] {
                    if menu != Main && menu != action { continue; }
                    if matches!(action, Lock | Emergency) && !self.config.lockscreen_enabled && !self.hw.android_user_locked { continue; }
                    sheet = sheet.push(self.st_button(None, label, StTone::Accent, Message::Prompt(PromptMsg::Power(action))));
                }
                sheet = sheet.push(self.st_button(None, "Cancel", StTone::Normal, Message::Prompt(PromptMsg::Cancel)));
            }
            return iced::widget::mouse_area(container(container(sheet).padding(24).width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.surface)),
                    border: Border { radius: 24.0.into(), ..Default::default() },
                    ..Default::default()
                })).width(Length::Fill).height(Length::Fill).align_bottom(Length::Fill)
                .style(|_| container::Style { background: Some(Background::Color(Color::from_rgba(0.,0.,0.,0.55))), ..Default::default() }))
                .on_release(Message::Prompt(PromptMsg::Cancel)).into();
        }
        let Some(pr) = self.android_prompt.as_ref() else {
            return self.adb_ask.as_ref().map_or_else(|| Space::new().into(), |a| self.view_adb_ask(a));
        };
        let pal = self.palette();
        let mut sheet = column![].spacing(PROMPT_GAP).width(Length::Fill).align_x(Alignment::Center);
        if !pr.title.is_empty() {
            sheet = sheet.push(text(pr.title.clone()).size(20.0).color(pal.text).align_x(iced::alignment::Horizontal::Center));
        }
        if !pr.subtitle.is_empty() {
            sheet = sheet.push(text(pr.subtitle.clone()).size(14.0).color(pal.text_muted).align_x(iced::alignment::Horizontal::Center));
        }
        if !pr.description.is_empty() {
            sheet = sheet.push(text(pr.description.clone()).size(13.0).color(pal.text_muted).align_x(iced::alignment::Horizontal::Center));
        }
        let status = pr.status.clone().unwrap_or_else(|| {
            (
                if let Some(sim) = &pr.sim {
                    sim.hint().to_owned()
                } else if pr.pin_mode {
                    "Enter your PIN".to_owned()
                } else if self.udfps().is_some() {
                    "Touch the fingerprint sensor".to_owned()
                } else {
                    "Touch the fingerprint sensor".to_owned()
                },
                false,
            )
        });
        let status_color = if status.1 { pal.danger } else if pr.matched { pal.accent } else { pal.text_muted };
        // the under-display sensor's mark lies over the sheet's foot, where the sensor is: room for it
        let udfps = self.udfps().filter(|_| pr.biometric && !pr.pin_mode);
        if pr.pin_mode {
            sheet = sheet.push(text(status.0).size(13.0).color(status_color));
            sheet = sheet.push(self.prompt_pin_pad(pr));
        } else {
            if udfps.is_none() && pr.biometric {
                sheet = sheet.push(
                    container(enz_icon("fingerprint").size(44.0).tint(if pr.matched { pal.accent } else { pal.text }).into_element())
                        .padding(8),
                );
            }
            sheet = sheet.push(text(status.0).size(13.0).color(status_color));
        }
        // buttons: the app's own, the PIN, Confirm
        let mut buttons = row![].spacing(10);
        let negative = if pr.negative.is_empty() { "Cancel".to_owned() } else { pr.negative.clone() };
        buttons = buttons.push(self.st_button(None, &negative, StTone::Normal, Message::Prompt(PromptMsg::Negative)));
        if pr.pin_allowed && !pr.pin_mode && !pr.matched {
            buttons = buttons.push(self.st_button(None, "Use PIN", StTone::Normal, Message::Prompt(PromptMsg::UsePin)));
        }
        if pr.confirm && pr.matched {
            buttons = buttons.push(self.st_button(None, "Confirm", StTone::Accent, Message::Prompt(PromptMsg::Confirm)));
        }
        // an under-display sensor: room for its mark between the words and the buttons, the buttons
        // under it at the sheet's foot (the mark is drawn where the sensor is)
        if let Some(u) = udfps {
            let foot = PROMPT_BOTTOM_PAD + PROMPT_BUTTON_H + PROMPT_GAP;
            let room = (2.0 * (screen::h() - foot - u.cy)).max(2.0 * (u.r + 16.0));
            sheet = sheet.push(Space::new().height(Length::Fixed(room)));
        } else {
            sheet = sheet.push(Space::new().height(Length::Fixed(6.0)));
        }
        sheet = sheet.push(buttons);
        let card = container(sheet)
            .padding(Padding { top: 22.0, bottom: PROMPT_BOTTOM_PAD, left: 22.0, right: 22.0 })
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.surface)),
                border: Border { radius: Radius { top_left: 26.0, top_right: 26.0, bottom_left: 0.0, bottom_right: 0.0 }, ..Default::default() },
                ..Default::default()
            });
        // A mouse area's release can also reach the layer below it. Keep the cancel
        // target entirely above the sheet so lifting off the sensor cannot dismiss it.
        let backdrop = iced::widget::mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_release(Message::Prompt(PromptMsg::Cancel));
        let sheet_layer = container(column![backdrop, card].height(Length::Fill))
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.45))),
                ..Default::default()
            });
        let mut layers = iced::widget::stack![sheet_layer].width(Length::Fill).height(Length::Fill);
        if let Some(u) = udfps {
            layers = layers.push(self.udfps_mark(
                u,
                0.0,
                crate::fingerprints_view::UdfpsMark {
                    r: u.r,
                    value: 0.0,
                    pulse: None,
                    breathe: None,
                    ring: None,
                    disc: mix(pal.background, pal.text, 0.12),
                    print: if pr.matched { (pal.accent, pal.accent) } else { (mix(pal.background, pal.text, 0.7), mix(pal.background, pal.text, 0.7)) },
                    lit: u.light && self.fp.touching,
                },
            ));
        }
        layers.into()
    }

    fn view_adb_ask(&self, ask: &AdbAsk) -> Element<'_, Message> {
        let pal = self.palette();
        let line = |t: String, size: f32, color: Color| {
            text(t).size(size).color(color).width(Length::Fill).align_x(iced::alignment::Horizontal::Center)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        };
        let answer = |label: &'static str, tone, v| self.st_button(None, label, tone, Message::Prompt(PromptMsg::Adb(v)));
        let sheet = column![
            line(ask.title.to_owned(), 20.0, pal.text),
            line(ask.body.clone(), 14.0, pal.text_muted),
            line(ask.detail.clone(), 13.0, pal.text_muted),
            Space::new().height(Length::Fixed(6.0)),
            answer("Allow once", StTone::Accent, "once"),
            answer("Always allow", StTone::Normal, "always"),
            answer("Don't allow", StTone::Normal, "deny"),
        ]
        .spacing(PROMPT_GAP)
        .align_x(Alignment::Center);
        let card = container(sheet)
            .padding(Padding { top: 22.0, bottom: PROMPT_BOTTOM_PAD, left: 22.0, right: 22.0 })
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.surface)),
                border: Border { radius: Radius { top_left: 26.0, top_right: 26.0, bottom_left: 0.0, bottom_right: 0.0 }, ..Default::default() },
                ..Default::default()
            });
        // (a button: a whole tap, never the end of a touch that began elsewhere)
        let backdrop = button(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(Message::Prompt(PromptMsg::Cancel))
            .padding(0)
            .style(|_, _| button::Style { background: None, ..Default::default() });
        container(column![backdrop, card].height(Length::Fill))
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.45))),
                ..Default::default()
            })
            .into()
    }

    fn prompt_pin_pad(&self, pr: &AndroidPrompt) -> Element<'_, Message> {
        let pal = self.palette();
        let mut dots = row![].spacing(10).align_y(Alignment::Center);
        let shown = pr.pin.len().max(4);
        for i in 0..shown {
            let filled = i < pr.pin.len();
            dots = dots.push(container(Space::new()).width(Length::Fixed(12.0)).height(Length::Fixed(12.0)).style(move |_| container::Style {
                background: Some(Background::Color(if filled { pal.text } else { mix(pal.background, pal.text, 0.2) })),
                border: Border { radius: 6.0.into(), ..Default::default() },
                ..Default::default()
            }));
        }
        let key = |label: &'static str, msg: Message| -> Element<'_, Message> {
            button(container(text(label).size(22.0).color(pal.text)).center_x(Length::Fixed(62.0)).center_y(Length::Fixed(54.0)))
                .on_press(msg)
                .padding(0)
                .style(move |_, st| button::Style {
                    background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pal.accent_soft } else { mix(pal.surface, pal.text, 0.06) })),
                    border: Border { radius: 27.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let digit = |d: &'static str| key(d, Message::Prompt(PromptMsg::Digit(d)));
        let grid = column![
            row![digit("1"), digit("2"), digit("3")].spacing(14),
            row![digit("4"), digit("5"), digit("6")].spacing(14),
            row![digit("7"), digit("8"), digit("9")].spacing(14),
            row![key("⌫", Message::Prompt(PromptMsg::Delete)), digit("0"), key("OK", Message::Prompt(PromptMsg::Enter))].spacing(14),
        ]
        .spacing(10)
        .align_x(Alignment::Center);
        column![dots, grid].spacing(14).align_x(Alignment::Center).into()
    }
}

/// The sheet's foot: its padding under the buttons, a button's height, the gap above them
const PROMPT_BOTTOM_PAD: f32 = 28.0;
const PROMPT_BUTTON_H: f32 = 44.0;
const PROMPT_GAP: f32 = 10.0;

/// Android's BiometricPrompt error codes, in the shell's words
fn prompt_error_text(code: i64) -> &'static str {
    match code {
        1 => "Fingerprint hardware isn't available",
        2 => "Couldn't read the fingerprint. Try again",
        3 => "Took too long. Try again",
        7 => "Too many attempts. Try again later",
        9 => "Too many attempts. Use your PIN",
        11 => "No fingerprints added",
        12 => "This phone has no fingerprint sensor",
        _ => "Fingerprint didn't work",
    }
}

#[test]
fn puk_requires_matching_new_pins() {
    let mut entry = SimEntry { mode: 3, ..Default::default() };
    assert!(entry.enter("1234".into()).is_err());
    assert_eq!(entry.enter("12345678".into()), Ok(None));
    assert_eq!(entry.enter("1234".into()), Ok(None));
    assert!(entry.enter("0000".into()).is_err());
    assert_eq!(entry.enter("5678".into()), Ok(None));
    assert_eq!(entry.enter("5678".into()), Ok(Some("sim 0 0 3 12345678 5678".into())));
}

#[test]
fn debugging_questions_need_their_kind_and_id() {
    let ask = AdbAsk::new(&serde_json::json!({"id": 3, "wifi": false, "fingerprint": "AA:BB", "computer": "me@pc"})).unwrap();
    assert_eq!(ask.id, 3);
    assert!(ask.body.contains("me@pc") && ask.detail.ends_with("AA:BB"));
    assert!(AdbAsk::new(&serde_json::json!({"wifi": false})).is_none());
    assert!(AdbAsk::new(&serde_json::json!({"id": 1})).is_none());
}
