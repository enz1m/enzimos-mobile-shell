//! Focus modes (iOS Focus, Android's Modes): Do Not Disturb, Sleep, Work, Personal. Each says who
//! may call or text through (Android's Do Not Disturb policy), which apps' notifications still
//! show as banners, and when it turns on by itself. One mode at a time; Android's Do Not Disturb
//! is on while one is.

use serde::{Deserialize, Serialize};

use super::*;
use iced::widget::column;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FocusMode {
    pub name: String,
    pub icon: String,
    /// Who rings and texts through: -1 nobody, 0 anyone, 1 contacts, 2 favourites
    pub senders: i8,
    /// Someone calling twice within 15 minutes rings through
    #[serde(default = "yes")]
    pub repeat: bool,
    /// Apps whose notifications still show as banners (the shell's notification app keys)
    #[serde(default)]
    pub apps: Vec<String>,
    /// On by itself between `from` and `to` (minutes after midnight)
    #[serde(default)]
    pub scheduled: bool,
    #[serde(default)]
    pub from: u16,
    #[serde(default)]
    pub to: u16,
}

fn yes() -> bool {
    true
}

/// The modes a phone starts with (Sleep takes the bedtime schedule set before modes existed)
pub fn defaults(bedtime: Option<(u16, u16)>) -> Vec<FocusMode> {
    let m = |name: &str, icon: &str, senders: i8| FocusMode {
        name: name.into(),
        icon: icon.into(),
        senders,
        repeat: true,
        apps: Vec::new(),
        scheduled: false,
        from: 22 * 60,
        to: 7 * 60,
    };
    let mut sleep = m("Sleep", "moon", 2);
    if let Some((from, to)) = bedtime {
        sleep.scheduled = true;
        sleep.from = from;
        sleep.to = to;
    }
    let mut work = m("Work", "briefcase", 1);
    work.from = 9 * 60;
    work.to = 17 * 60;
    vec![m("Do Not Disturb", "bell-off", 2), sleep, work, m("Personal", "user", 1)]
}

#[derive(Debug, Clone)]
pub enum FocusMsg {
    /// turn a mode on (None: off)
    Set(Option<usize>),
    /// open a mode's settings (None: back to the list)
    Edit(Option<usize>),
    Senders(usize, i8),
    Repeat(usize, bool),
    App(usize, String, bool),
    Scheduled(usize, bool),
    From(usize, u16),
    To(usize, u16),
}

/// Minutes now inside [from, to) (wrapping past midnight)
fn within(minute: i32, from: u16, to: u16) -> bool {
    let (from, to) = (i32::from(from), i32::from(to));
    if from <= to { minute >= from && minute < to } else { minute >= from || minute < to }
}

impl PhoneShell {
    /// The mode on now, if any (Do Not Disturb turned on elsewhere counts as the first)
    pub(crate) fn focus_on(&self) -> Option<usize> {
        if !self.hw.dnd_enabled {
            return None;
        }
        Some(self.config.focus_active.unwrap_or(0).min(self.config.focus_modes.len().saturating_sub(1)))
    }

    /// A notification from this app still shows as a banner in the mode on now
    pub(crate) fn focus_allows(&self, app_key: &str) -> bool {
        match self.focus_on() {
            None => true,
            Some(i) => self.config.focus_modes.get(i).is_some_and(|m| m.apps.iter().any(|a| a == app_key)),
        }
    }

    /// Turn a mode on (its policy first, then Do Not Disturb) or all off
    pub(crate) fn apply_focus(&mut self, mode: Option<usize>) {
        match mode.and_then(|i| self.config.focus_modes.get(i).cloned().map(|m| (i, m))) {
            Some((i, m)) => {
                let req = serde_json::json!({ "op": "notif.policy", "senders": m.senders, "repeat": m.repeat });
                std::thread::spawn(move || {
                    let _ = bridge::service(req, Duration::from_secs(5));
                    bridge::send_command(&BridgeCommand::SetDnd { enabled: true });
                });
                self.config.focus_active = Some(i);
                self.hw.dnd_enabled = true;
            }
            None => {
                bridge::send_command(&BridgeCommand::SetDnd { enabled: false });
                self.hw.dnd_enabled = false;
            }
        }
        desktop_apps::save_config(&self.config);
    }

    /// Scheduled modes: on as their time starts, off as it ends (a mode turned off by hand stays
    /// off until its next start)
    pub(crate) fn focus_tick(&mut self, minute: i32) {
        let want = self.config.focus_modes.iter().position(|m| m.scheduled && within(minute, m.from, m.to));
        if want == self.focus_sched {
            return;
        }
        let was = self.focus_sched;
        self.focus_sched = want;
        match want {
            Some(i) => {
                if self.focus_on() != Some(i) {
                    self.apply_focus(Some(i));
                }
            }
            None => {
                // (only the mode the schedule turned on goes off)
                if was.is_some() && self.focus_on() == was {
                    self.apply_focus(None);
                }
            }
        }
    }

    pub(crate) fn update_focus(&mut self, msg: FocusMsg) -> Task<Message> {
        let save = |s: &mut Self| desktop_apps::save_config(&s.config);
        match msg {
            FocusMsg::Set(m) => self.apply_focus(m),
            FocusMsg::Edit(i) => self.focus_editing = i,
            FocusMsg::Senders(i, v) => {
                if let Some(m) = self.config.focus_modes.get_mut(i) {
                    m.senders = v;
                }
                save(self);
                if self.focus_on() == Some(i) {
                    self.apply_focus(Some(i));
                }
            }
            FocusMsg::Repeat(i, v) => {
                if let Some(m) = self.config.focus_modes.get_mut(i) {
                    m.repeat = v;
                }
                save(self);
                if self.focus_on() == Some(i) {
                    self.apply_focus(Some(i));
                }
            }
            FocusMsg::App(i, app, on) => {
                if let Some(m) = self.config.focus_modes.get_mut(i) {
                    m.apps.retain(|a| *a != app);
                    if on {
                        m.apps.push(app);
                    }
                }
                save(self);
            }
            FocusMsg::Scheduled(i, v) => {
                if let Some(m) = self.config.focus_modes.get_mut(i) {
                    m.scheduled = v;
                }
                save(self);
            }
            FocusMsg::From(i, v) => {
                if let Some(m) = self.config.focus_modes.get_mut(i) {
                    m.from = v;
                }
                save(self);
            }
            FocusMsg::To(i, v) => {
                if let Some(m) = self.config.focus_modes.get_mut(i) {
                    m.to = v;
                }
                save(self);
            }
        }
        Task::none()
    }

    fn focus_time(&self, m: u16) -> String {
        home::fmt_time(u32::from(m / 60), u32::from(m % 60), self.hw.time_24h)
    }

    /// Settings → Sound → Focus: the modes, or one mode's settings
    pub(crate) fn view_focus(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let on = self.focus_on();
        if let Some(i) = self.focus_editing
            && let Some(m) = self.config.focus_modes.get(i)
        {
            let people = self.st_segmented(vec![
                (None, "Anyone".to_owned(), m.senders == 0, Message::Focus(FocusMsg::Senders(i, 0))),
                (None, "Contacts".to_owned(), m.senders == 1, Message::Focus(FocusMsg::Senders(i, 1))),
                (None, "Favourites".to_owned(), m.senders == 2, Message::Focus(FocusMsg::Senders(i, 2))),
                (None, "Nobody".to_owned(), m.senders == -1, Message::Focus(FocusMsg::Senders(i, -1))),
            ]);
            let mut col = column![
                row![
                    self.st_button(Some("chevron-left"), "Focus", StTone::Normal, Message::Focus(FocusMsg::Edit(None))),
                    Space::new().width(Length::Fill),
                ],
                text(m.name.clone()).size(20.0).color(p.text),
                text("Calls and texts that come through").size(13.0).color(p.text_muted),
                people,
                enz_preferences_group(
                    column![
                        enz_preferences_row("Repeated calls")
                            .subtitle("A second call within 15 minutes rings")
                            .tokens(row_toks)
                            .switch(m.repeat, move |v| Message::Focus(FocusMsg::Repeat(i, v)))
                            .into_element(),
                        self.st_divider(),
                        enz_preferences_row("On a schedule")
                            .subtitle(if m.scheduled { format!("{} – {}", self.focus_time(m.from), self.focus_time(m.to)) } else { "Off".to_owned() })
                            .tokens(row_toks)
                            .switch(m.scheduled, move |v| Message::Focus(FocusMsg::Scheduled(i, v)))
                            .into_element(),
                    ]
                    .spacing(2),
                )
                .bordered(true)
                .into_element(),
            ]
            .spacing(10);
            if m.scheduled {
                let step = |v: f32| ((v / 15.0).round() * 15.0).clamp(0.0, 1425.0) as u16;
                col = col
                    .push(self.st_slider("Starts", self.focus_time(m.from), 0.0..=1425.0, f32::from(m.from), move |v| Message::Focus(FocusMsg::From(i, step(v)))))
                    .push(self.st_slider("Ends", self.focus_time(m.to), 0.0..=1425.0, f32::from(m.to), move |v| Message::Focus(FocusMsg::To(i, step(v)))));
            }
            // apps whose notifications still show (the ones that sent notifications lately)
            col = col.push(text("Apps that still show notifications").size(13.0).color(p.text_muted));
            let mut apps = column![].spacing(2);
            let mut seen: Vec<String> = Vec::new();
            for n in &self.hw.notifications {
                let key = self.notif_app_key_android(n);
                if seen.contains(&key) || key.is_empty() {
                    continue;
                }
                seen.push(key.clone());
                let allowed = m.apps.contains(&key);
                let k2 = key.clone();
                apps = apps.push(
                    enz_preferences_row(if n.app_label.is_empty() { n.app.clone() } else { n.app_label.clone() })
                        .tokens(row_toks)
                        .switch(allowed, move |v| Message::Focus(FocusMsg::App(i, k2.clone(), v)))
                        .into_element(),
                );
            }
            for a in &m.apps {
                if !seen.contains(a) {
                    let k2 = a.clone();
                    apps = apps.push(enz_preferences_row(a.clone()).tokens(row_toks).switch(true, move |v| Message::Focus(FocusMsg::App(i, k2.clone(), v))).into_element());
                }
            }
            if seen.is_empty() && m.apps.is_empty() {
                apps = apps.push(text("Apps appear here once they've sent a notification.").size(12.5).color(p.text_subtle));
            }
            col = col.push(enz_preferences_group(apps).bordered(true).into_element());
            return col.into();
        }
        let mut list = column![].spacing(2);
        for (i, m) in self.config.focus_modes.iter().enumerate() {
            let active = on == Some(i);
            let mut sub = match m.senders {
                0 => "Calls from anyone".to_owned(),
                1 => "Calls from contacts".to_owned(),
                2 => "Calls from favourites".to_owned(),
                _ => "No calls".to_owned(),
            };
            if m.scheduled {
                sub.push_str(&format!(" · {} – {}", self.focus_time(m.from), self.focus_time(m.to)));
            }
            if i > 0 {
                list = list.push(self.st_divider());
            }
            list = list.push(
                row![
                    button(enz_preferences_row(m.name.clone()).subtitle(sub).icon(m.icon.as_str()).tokens(row_toks).into_element())
                        .on_press(Message::Focus(FocusMsg::Edit(Some(i))))
                        .padding(0)
                        .width(Length::Fill)
                        .style(|_, _| button::Style::default()),
                    container(self.st_button(None, if active { "Turn off" } else { "Turn on" }, if active { StTone::Accent } else { StTone::Normal }, Message::Focus(FocusMsg::Set(if active { None } else { Some(i) }))))
                        .padding(Padding { right: 10.0, ..Default::default() })
                        .width(Length::Fixed(124.0)),
                ]
                .align_y(Alignment::Center),
            );
        }
        column![
            enz_preferences_group(list).bordered(true).into_element(),
            text("Tap a mode to choose who and which apps get through, and when it turns on by itself.").size(12.0).color(p.text_subtle),
        ]
        .spacing(6)
        .into()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_wrap_midnight() {
        assert!(super::within(23 * 60, 22 * 60, 7 * 60));
        assert!(super::within(60, 22 * 60, 7 * 60));
        assert!(!super::within(12 * 60, 22 * 60, 7 * 60));
        assert!(super::within(10 * 60, 9 * 60, 17 * 60));
    }

    #[test]
    fn sleep_takes_bedtime() {
        let m = super::defaults(Some((23 * 60, 6 * 60)));
        assert!(m[1].scheduled && m[1].from == 23 * 60);
    }
}
