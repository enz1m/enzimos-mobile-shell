//! Reminders: things to do, with an optional time. A reminder with a time is an exact Android alarm
//! (EnzReminders) that wakes the phone and posts its notification; the list is a file of the
//! shell's (both the app and the shell read it).

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::*;
use iced::widget::{column, text_input};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Reminder {
    pub id: u32,
    pub title: String,
    /// when it's due (unix seconds), if it has a time
    #[serde(default)]
    pub due: Option<i64>,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Default)]
pub struct State {
    pub list: Vec<Reminder>,
    pub draft: String,
    pub discard: bool,
    /// the time picked for the next one: None, or (label, unix seconds)
    pub when: Option<(String, i64)>,
    pub show_done: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub enum RemMsg {
    Draft(String),
    Discard,
    When(Option<(String, i64)>),
    Add,
    Toggle(u32),
    Delete(u32),
    ShowDone(bool),
    Scheduled(Option<String>),
}

fn path() -> PathBuf {
    crate::paths::in_home(".local/state/enzimos-mobile/reminders.json")
}

pub fn load() -> Vec<Reminder> {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(list: &[Reminder]) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(json) = serde_json::to_vec_pretty(list) {
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The Android alarm for a reminder (set when it has a time ahead and isn't done; else cancelled)
fn sync_alarm(r: &Reminder) -> Task<Message> {
    let req = match r.due {
        Some(t) if !r.done && t > now_secs() => serde_json::json!({ "op": "reminder.set", "id": r.id, "at": t * 1000, "title": r.title }),
        _ => serde_json::json!({ "op": "reminder.cancel", "id": r.id }),
    };
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || match bridge::service(req, Duration::from_secs(5)) {
                Some(v) if v["ok"] == true => None,
                Some(v) => Some(v["error"].as_str().unwrap_or("The reminder's alarm wasn't set").to_owned()),
                None => Some("The phone didn't answer: the reminder has no alarm".to_owned()),
            })
            .await
            .unwrap_or(None)
        },
        |e| Message::Reminders(RemMsg::Scheduled(e)),
    )
}

impl PhoneShell {
    pub(crate) fn update_reminders(&mut self, m: RemMsg) -> Task<Message> {
        let st = &mut self.reminders;
        match m {
            RemMsg::Discard => {
                st.draft.clear();
                st.when = None;
                st.discard = false;
            }
            RemMsg::Draft(s) => st.draft = s,
            RemMsg::When(w) => st.when = w,
            RemMsg::Add => {
                let title = st.draft.trim().to_owned();
                if title.is_empty() {
                    return Task::none();
                }
                let id = st.list.iter().map(|r| r.id).max().unwrap_or(0) + 1;
                let r = Reminder { id, title, due: st.when.as_ref().map(|w| w.1), done: false };
                st.list.insert(0, r.clone());
                st.draft.clear();
                st.when = None;
                save(&st.list);
                return sync_alarm(&r);
            }
            RemMsg::Toggle(id) => {
                if let Some(r) = st.list.iter_mut().find(|r| r.id == id) {
                    r.done = !r.done;
                    let r = r.clone();
                    save(&st.list);
                    return sync_alarm(&r);
                }
            }
            RemMsg::Delete(id) => {
                if let Some(i) = st.list.iter().position(|r| r.id == id) {
                    let mut r = st.list.remove(i);
                    save(&st.list);
                    r.done = true;
                    return sync_alarm(&r);
                }
            }
            RemMsg::ShowDone(v) => st.show_done = v,
            RemMsg::Scheduled(e) => st.note = e,
        }
        Task::none()
    }

    /// The time choices for a new reminder: later today, this evening, tomorrow morning
    fn reminder_times(&self) -> Vec<(String, i64)> {
        let off = self.utc_offset_sec();
        let now = now_secs();
        let t = crate::home::local_now(off);
        let midnight = now - i64::from(t.hour) * 3600 - i64::from(t.minute) * 60 - i64::from(t.second);
        let mut v = vec![("In an hour".to_owned(), now + 3600)];
        if t.hour < 18 {
            v.push(("This evening".to_owned(), midnight + 18 * 3600));
        }
        v.push(("Tomorrow morning".to_owned(), midnight + 24 * 3600 + 9 * 3600));
        v
    }

    fn reminder_when(&self, due: i64) -> String {
        let off = self.utc_offset_sec();
        let now = now_secs();
        let day = |t: i64| (t + off).div_euclid(86400);
        let mins = (due + off).rem_euclid(86400) / 60;
        let time = home::fmt_time((mins / 60) as u32, (mins % 60) as u32, self.hw.time_24h);
        match day(due) - day(now) {
            0 => format!("Today {time}"),
            1 => format!("Tomorrow {time}"),
            -1 => format!("Yesterday {time}"),
            _ => {
                let (_, m, d) = crate::home::civil_from_days((due + off).div_euclid(86400));
                const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                format!("{d} {} {time}", MONTHS[(m as usize).saturating_sub(1).min(11)])
            }
        }
    }

    pub(crate) fn view_reminders(&self) -> Element<'_, Message> {
        let p = self.palette();
        let st = &self.reminders;
        let mut chips = row![].spacing(8);
        for (label, at) in self.reminder_times() {
            let on = st.when.as_ref().is_some_and(|w| w.1 == at);
            chips = chips.push(
                enz_button(label.clone(), Message::Reminders(RemMsg::When(if on { None } else { Some((label, at)) })))
                    .kind(if on { ButtonKind::Accent } else { ButtonKind::Secondary })
                    .into_element(),
            );
        }
        let add = column![
            row![
                text_input("New reminder", &st.draft)
                    .on_input(|s| Message::Reminders(RemMsg::Draft(s)))
                    .on_submit(Message::Reminders(RemMsg::Add))
                    .padding([12, 14])
                    .size(16.0)
                    .width(Length::Fill)
                    .style(self.st_input_style()),
                enz_button("Add", Message::Reminders(RemMsg::Add)).enabled(!st.draft.trim().is_empty()).kind(ButtonKind::Accent).into_element(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            iced::widget::scrollable(chips).direction(iced::widget::scrollable::Direction::Horizontal(iced::widget::scrollable::Scrollbar::new().width(0).scroller_width(0))),
        ]
        .spacing(10);
        let add = add;
        let now = now_secs();
        let mut list = column![].spacing(2);
        let mut open: Vec<&Reminder> = st.list.iter().filter(|r| !r.done).collect();
        // the timed ones first, soonest first; then the rest, newest first
        open.sort_by_key(|r| (r.due.is_none(), r.due.unwrap_or(0)));
        let shown: Vec<&Reminder> = if st.show_done { open.into_iter().chain(st.list.iter().filter(|r| r.done)).collect() } else { open };
        for r in &shown {
            let late = r.due.is_some_and(|d| d < now) && !r.done;
            let done = r.done;
            let check = button(
                container(if done { enz_icon("check").size(14.0).tint(Color::WHITE).into_element() } else { Space::new().into() })
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(24.0))
                    .center_x(Length::Fixed(24.0))
                    .center_y(Length::Fixed(24.0))
                    .style(move |_| container::Style {
                        background: done.then_some(Background::Color(p.accent)),
                        border: Border { radius: 12.0.into(), width: 1.5, color: if done { p.accent } else { p.text_subtle } },
                        ..Default::default()
                    }),
            )
            .on_press(Message::Reminders(RemMsg::Toggle(r.id)))
            .padding(4)
            .style(|_, _| button::Style::default());
            let mut col = column![text(r.title.clone()).size(16.0).color(if r.done { p.text_subtle } else { p.text })].spacing(2);
            if let Some(d) = r.due {
                col = col.push(text(self.reminder_when(d)).size(12.5).color(if late { p.danger } else { p.text_muted }));
            }
            list = list.push(
                row![
                    check,
                    col.width(Length::Fill),
                    button(enz_icon("x").size(14.0).tint(p.text_subtle).into_element()).on_press(Message::Reminders(RemMsg::Delete(r.id))).padding(8).style(|_, _| button::Style::default()),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding([8, 6]),
            );
        }
        if shown.is_empty() {
            list = list.push(container(text("Nothing to do. Add a reminder above.").size(14.0).color(p.text_muted)).padding(20).center_x(Length::Fill));
        }
        let done_count = st.list.iter().filter(|r| r.done).count();
        let mut body = column![
            enz_text("Reminders").size(TextSize::Title1).into_element(),
            add,
        ]
        .spacing(14);
        if let Some(n) = &st.note {
            body = body.push(text(n.clone()).size(13.0).color(p.danger));
        }
        body = body.push(mobile_scroll(list).height(Length::Fill));
        if done_count > 0 {
            body = body.push(
                enz_button(if st.show_done { "Hide done".to_owned() } else { format!("Show done ({done_count})") }, Message::Reminders(RemMsg::ShowDone(!st.show_done)))
                    .kind(ButtonKind::Quiet)
                    .into_element(),
            );
        }
        let page: Element<'_, Message> = container(body)
            .padding(self.builtin_page_padding())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(p.background)), ..Default::default() })
            .into();
        if st.discard {
            static STATE: std::sync::LazyLock<enzui_core::confirm::ConfirmState> =
                std::sync::LazyLock::new(|| enzui_core::confirm::ConfirmState::new(None));
            enzui_widgets::confirm_dialog::enz_confirm_dialog(
                "Discard this reminder?",
                "If you leave without adding it, what you typed will be lost.",
                &STATE,
                |ev| match ev {
                    enzui_widgets::confirm_dialog::ConfirmDialogEvent::Resolved(enzui_core::modal::DismissCause::DefaultAction) => {
                        Message::Reminders(RemMsg::Discard)
                    }
                    _ => Message::SettingsKeyBack,
                },
            )
            .destructive(true)
            .confirm_label("Discard")
            .cancel_label("Keep editing")
            .into_host(page)
        } else {
            page
        }
    }
}
