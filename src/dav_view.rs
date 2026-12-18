//! Contacts and calendars from CalDAV / CardDAV servers: the shell keeps `enzimos-dav`
//! (services/enzimos-dav) running and shows its accounts in Settings → Accounts. The service syncs;
//! a crash there costs syncing only, and the shell starts it again.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::*;
use iced::widget::{column, text_input};

const SERVICE: &str = "/usr/local/bin/enzimos-dav";
const CONTROL: &str = "/tmp/enzimos-dav/control.sock";

static CHILD: Mutex<Option<(std::process::Child, Instant, u32)>> = Mutex::new(None);

/// Keep the service running (the shell's tick)
pub fn ensure() {
    crate::link::supervise(&CHILD, SERVICE, CONTROL, "/tmp/enzimos-dav.log");
}

/// One request; adding an account waits for the server (up to a minute and a half)
fn request(req: Value, wait: u64) -> Result<Value, String> {
    let mut s = UnixStream::connect(CONTROL).map_err(|_| "Syncing isn't running yet".to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(wait))).ok();
    let mut line = req.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).map_err(|_| "No answer from syncing".to_string())?;
    let v: Value = serde_json::from_str(reply.trim()).map_err(|e| e.to_string())?;
    if v["ok"] == true { Ok(v) } else { Err(v["error"].as_str().unwrap_or("That didn't work").to_owned()) }
}

fn call(req: Value, wait: u64, done: fn(Result<Value, String>) -> DavMsg) -> Task<Message> {
    Task::perform(
        async move { tokio::task::spawn_blocking(move || request(req, wait)).await.unwrap_or_else(|e| Err(e.to_string())) },
        move |r| Message::Dav(done(r)),
    )
}

pub fn status_task() -> Task<Message> {
    call(json!({ "cmd": "status" }), 3, |r| DavMsg::Status(r.ok()))
}

#[derive(Debug, Clone)]
pub enum DavMsg {
    Refresh,
    Status(Option<Value>),
    Url(String),
    User(String),
    Password(String),
    Add,
    Added(Result<Value, String>),
    Sync(String),
    Set(String, &'static str, bool),
    /// ask first (Some), then remove; None: not now
    AskRemove(Option<String>),
    Remove(String),
    Done(Result<Value, String>),
}

#[derive(Default)]
pub struct DavState {
    pub status: Option<Value>,
    pub url: String,
    pub user: String,
    pub password: String,
    pub busy: bool,
    pub note: Option<String>,
    pub asking_remove: Option<String>,
}

fn ago(secs: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - secs).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        _ => format!("{} days ago", d / 86_400),
    }
}

impl PhoneShell {
    pub(crate) fn update_dav(&mut self, m: DavMsg) -> Task<Message> {
        let d = &mut self.dav;
        match m {
            DavMsg::Refresh => return status_task(),
            DavMsg::Status(v) => d.status = v,
            DavMsg::Url(s) => d.url = s,
            DavMsg::User(s) => d.user = s,
            DavMsg::Password(s) => d.password = s,
            DavMsg::Add => {
                if d.busy {
                    return Task::none();
                }
                d.busy = true;
                d.note = None;
                let req = json!({ "cmd": "add", "url": d.url.trim(), "user": d.user.trim(), "password": d.password });
                return call(req, 90, DavMsg::Added);
            }
            DavMsg::Added(r) => {
                d.busy = false;
                match r {
                    Ok(v) => {
                        d.password.clear();
                        d.url.clear();
                        d.user.clear();
                        let (b, c) = (v["books"].as_u64().unwrap_or(0), v["calendars"].as_u64().unwrap_or(0));
                        let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
                        d.note = Some(format!(
                            "Added: {} and {}. The first sync is running.",
                            plural(b, "address book", "address books"),
                            plural(c, "calendar", "calendars")
                        ));
                    }
                    Err(e) => d.note = Some(e),
                }
                return status_task();
            }
            DavMsg::Sync(id) => {
                d.note = None;
                return call(json!({ "cmd": "sync", "id": id }), 3, DavMsg::Done);
            }
            DavMsg::Set(id, what, on) => {
                // shown at once; the service confirms on the next status
                if let Some(a) = d.status.as_mut().and_then(|s| s["accounts"].as_array_mut()).and_then(|a| a.iter_mut().find(|a| a["id"] == id.as_str())) {
                    a[what] = json!(on);
                }
                return call(json!({ "cmd": "set", "id": id, what: on }), 3, DavMsg::Done);
            }
            DavMsg::AskRemove(id) => d.asking_remove = id,
            DavMsg::Remove(id) => {
                d.asking_remove = None;
                return call(json!({ "cmd": "remove", "id": id }), 30, DavMsg::Done);
            }
            DavMsg::Done(r) => {
                if let Err(e) = r {
                    d.note = Some(e);
                }
                return status_task();
            }
        }
        Task::none()
    }

    /// Settings → Accounts
    pub(crate) fn view_dav_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let d = &self.dav;
        let mut col = column![].spacing(8).width(Length::Fill);
        col = col.push(
            text("Contacts and calendars from a CalDAV / CardDAV server (Nextcloud, Fastmail, mailbox.org, Radicale, Baïkal and others), kept in step both ways. They show in Phone, Chats and Calendar, and in Android apps.")
                .size(12.5)
                .color(p.text_muted),
        );
        if let Some(n) = &d.note {
            col = col.push(text(n.clone()).size(13.0).color(p.text));
        }
        let Some(st) = &d.status else {
            col = col.push(text("Syncing isn't running yet. Its log is /tmp/enzimos-dav.log.").size(13.0).color(p.text_subtle));
            return col.into();
        };
        let syncing = st["syncing"].as_str().unwrap_or("").to_owned();
        for a in st["accounts"].as_array().cloned().unwrap_or_default() {
            let id = a["id"].as_str().unwrap_or("").to_owned();
            let status = if syncing == id {
                "Syncing…".to_owned()
            } else if let Some(e) = a["last_error"].as_str() {
                format!("Problem: {e}")
            } else if a["last_sync"].as_i64().unwrap_or(0) > 0 {
                format!("Synced {}", ago(a["last_sync"].as_i64().unwrap_or(0)))
            } else {
                "Not synced yet".to_owned()
            };
            let books = a["books"].as_array().map(|b| b.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            let cals = a["cals"].as_array().map(|b| b.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            col = col.push(self.st_section(&id));
            let (i1, i2) = (id.clone(), id.clone());
            let mut g = column![
                enz_preferences_row(status).subtitle(a["url"].as_str().unwrap_or("").to_owned()).icon("refresh-cw").tokens(row_toks).into_element(),
                self.st_divider(),
                enz_preferences_row("Contacts")
                    .subtitle(if books.is_empty() {
                        "No address books".to_owned()
                    } else {
                        let n = a["contacts_count"].as_u64().unwrap_or(0);
                        format!("{n} {} · {books}", if n == 1 { "contact" } else { "contacts" })
                    })
                    .icon("users")
                    .tokens(row_toks)
                    .switch(a["contacts"] != false, move |v| Message::Dav(DavMsg::Set(i1.clone(), "contacts", v)))
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Calendars")
                    .subtitle(if cals.is_empty() { "No calendars".to_owned() } else { {
                        let n = a["events_count"].as_u64().unwrap_or(0);
                        format!("{n} {} · {cals}", if n == 1 { "event" } else { "events" })
                    } })
                    .icon("calendar")
                    .tokens(row_toks)
                    .switch(a["calendars"] != false, move |v| Message::Dav(DavMsg::Set(i2.clone(), "calendars", v)))
                    .into_element(),
            ]
            .spacing(2);
            let buttons = if d.asking_remove.as_deref() == Some(id.as_str()) {
                column![
                    text("Remove the account? Its contacts and calendars leave this phone (the server keeps them).").size(12.5).color(p.text_muted),
                    row![
                        self.st_button(Some("trash-2"), "Remove", StTone::Destructive, Message::Dav(DavMsg::Remove(id.clone()))),
                        self.st_button(None, "Keep", StTone::Normal, Message::Dav(DavMsg::AskRemove(None))),
                    ]
                    .spacing(8),
                ]
                .spacing(8)
            } else {
                column![
                    row![
                        self.st_button(Some("refresh-cw"), "Sync now", StTone::Accent, Message::Dav(DavMsg::Sync(id.clone()))),
                        self.st_button(Some("trash-2"), "Remove", StTone::Normal, Message::Dav(DavMsg::AskRemove(Some(id.clone())))),
                    ]
                    .spacing(8)
                ]
            };
            g = g.push(self.st_divider());
            g = g.push(container(buttons).padding([8, 12]));
            col = col.push(enz_preferences_group(g).bordered(true).into_element());
        }
        // adding one
        col = col.push(self.st_section("Add an account"));
        let field = |hint: &'static str, value: &str, on: fn(String) -> DavMsg| {
            text_input(hint, value).on_input(move |s| Message::Dav(on(s))).padding([12, 14]).size(14.0).width(Length::Fill).style(self.st_input_style())
        };
        let add = column![
            field("Server address (https://cloud.example.com)", &d.url, DavMsg::Url),
            field("User name", &d.user, DavMsg::User),
            field("Password", &d.password, DavMsg::Password).secure(true).on_submit(Message::Dav(DavMsg::Add)),
            self.st_button(Some("plus"), if d.busy { "Looking for calendars and contacts…" } else { "Add" }, StTone::Accent, Message::Dav(DavMsg::Add)),
            text("Use an app password where the service has them. It stays in this phone's keyring. Syncing runs every 15 minutes and when you tap Sync now.").size(12.0).color(p.text_subtle),
        ]
        .spacing(8);
        col = col.push(add);
        col.into()
    }
}
