//! Phone Link with enzimOS computers: the shell keeps `enzimos-link` (services/enzimos-link) running and
//! shows it in Settings → Phone Link. The service does the work (pairing, notifications, clipboard,
//! files, texts); a crash there costs Phone Link only, and the shell starts it again.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use iced::widget::{column, text_input};

const SERVICE: &str = "/usr/local/bin/enzimos-link";
const CONTROL: &str = "/tmp/enzimos-link/control.sock";

/// The service the shell started, and when (restarts are spaced out when it keeps failing)
static CHILD: Mutex<Option<(std::process::Child, Instant, u32)>> = Mutex::new(None);

/// Keep the service running (cheap when it runs: a look at the child)
pub fn ensure() {
    supervise(&CHILD, SERVICE, CONTROL, "/tmp/enzimos-link.log");
}

/// A service the shell keeps running: started again when it ends, spaced out when it keeps
/// failing; one an earlier shell started is left alone while its control socket answers
pub(crate) fn supervise(slot: &Mutex<Option<(std::process::Child, Instant, u32)>>, service: &str, control: &str, log: &str) {
    if !Path::new(service).exists() {
        return;
    }
    let mut child = slot.lock().unwrap_or_else(PoisonError::into_inner);
    let mut failures = 0;
    if let Some((c, started, f)) = child.as_mut() {
        match c.try_wait() {
            Ok(None) => return,
            _ => {
                // ended: a quick end counts as a failure; again soon, later after several
                failures = if started.elapsed() < Duration::from_secs(60) { *f + 1 } else { 0 };
                let wait = Duration::from_secs(if failures > 4 { 600 } else { 10 });
                if started.elapsed() < wait {
                    return;
                }
            }
        }
    }
    if child.is_none() && UnixStream::connect(control).is_ok() {
        return;
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(log);
    let mut cmd = std::process::Command::new(service);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    if let Ok(l) = log {
        cmd.stderr(l);
    }
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    match cmd.spawn() {
        Ok(c) => *child = Some((c, Instant::now(), failures)),
        Err(e) => log::warn!("{service}: {e}"),
    }
}

/// One request to a service's control socket (a JSON line each way; None: it isn't running)
pub(crate) fn request_at(control: &str, req: Value) -> Option<Value> {
    let mut s = UnixStream::connect(control).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut line = req.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).ok()?;
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).ok()?;
    serde_json::from_str(reply.trim()).ok()
}

/// One request to the service (None: it isn't running)
pub fn request(req: Value) -> Option<Value> {
    request_at(CONTROL, req)
}

/// The shell's notification for a nearby device offering files (Accept / Decline)
pub const NEARBY_NOTIF: u32 = crate::screenshot::SHELL_NOTIF_BASE + 10;

/// The service answers (started by this shell or an earlier one)
pub fn running() -> bool {
    UnixStream::connect(CONTROL).is_ok()
}

#[derive(Debug, Clone)]
pub enum LinkMsg {
    Refresh,
    Status(Option<Value>),
    AddrDraft(String),
    PairAddr,
    PairFound(String, u16, String),
    Cancel,
    Unpair(String),
    Share(String, &'static str, bool),
    Done(Option<String>),
    /// the shell's look at nearby sharing (an offer to answer)
    Nearby(Option<Value>),
    /// accept / decline the offer
    Answer(bool),
    /// let nearby devices offer files
    Receive(bool),
}

/// The devices nearby (LocalSend): (fingerprint, name)
pub fn nearby(status: &Option<Value>) -> Vec<(String, String)> {
    status
        .as_ref()
        .and_then(|s| s["nearby"]["peers"].as_array())
        .map(|a| a.iter().filter_map(|p| Some((p["fingerprint"].as_str()?.to_owned(), p["alias"].as_str()?.to_owned()))).collect())
        .unwrap_or_default()
}

/// Send a file to a nearby device
pub fn send_nearby(path: String, fingerprint: String) -> Task<Message> {
    call(json!({ "cmd": "ls_send", "path": path, "fingerprint": fingerprint }))
}

/// The shell's regular look (its 5 s tick): an offer from a nearby device to answer
pub fn nearby_task() -> Task<Message> {
    if !running() {
        return Task::none();
    }
    Task::perform(
        async { tokio::task::spawn_blocking(|| request(json!({ "cmd": "status" }))).await.ok().flatten() },
        |v| Message::Link(LinkMsg::Nearby(v)),
    )
}

fn call(req: Value) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || match request(req) {
                Some(v) if v["ok"] == true => None,
                Some(v) => Some(v["error"].as_str().unwrap_or("Phone Link said no").to_owned()),
                None => Some("Phone Link isn't running".to_owned()),
            })
            .await
            .unwrap_or(None)
        },
        |e| Message::Link(LinkMsg::Done(e)),
    )
}

pub fn status_task() -> Task<Message> {
    Task::perform(
        async { tokio::task::spawn_blocking(|| request(json!({ "cmd": "status" }))).await.ok().flatten() },
        |v| Message::Link(LinkMsg::Status(v)),
    )
}

/// The connected computers' (id, name), for "Send to …"
pub fn connected(status: &Option<Value>) -> Vec<(String, String)> {
    status
        .as_ref()
        .and_then(|s| s["hosts"].as_array())
        .map(|a| {
            a.iter()
                .filter(|h| h["connected"] == true && h["share"]["files"] == true)
                .filter_map(|h| Some((h["host_id"].as_str()?.to_owned(), h["name"].as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// Send a file to a connected computer
pub fn send_file(path: String, host_id: String) -> Task<Message> {
    call(json!({ "cmd": "send_file", "path": path, "host_id": host_id }))
}

impl PhoneShell {
    pub(crate) fn update_link(&mut self, msg: LinkMsg) -> Task<Message> {
        match msg {
            LinkMsg::Refresh => status_task(),
            LinkMsg::Status(v) => {
                self.link_status = v;
                Task::none()
            }
            LinkMsg::AddrDraft(s) => {
                self.link_addr = s;
                Task::none()
            }
            LinkMsg::PairAddr => {
                let text = self.link_addr.trim().to_owned();
                if text.is_empty() {
                    return Task::none();
                }
                self.link_note = None;
                // a pairing code pasted from the computer, or its address (host or host:port)
                let req = if text.starts_with('{') {
                    json!({ "cmd": "pair_payload", "text": text })
                } else {
                    let (addr, port) = match text.rsplit_once(':') {
                        Some((a, p)) if !a.contains(':') => (a.to_owned(), p.parse::<u16>().unwrap_or(9470)),
                        _ => (text.clone(), 9470),
                    };
                    json!({ "cmd": "pair", "addr": addr, "port": port })
                };
                Task::batch([call(req), status_task()])
            }
            LinkMsg::PairFound(addr, port, fp) => {
                self.link_note = None;
                Task::batch([call(json!({ "cmd": "pair", "addr": addr, "port": port, "fp": fp })), status_task()])
            }
            LinkMsg::Cancel => Task::batch([call(json!({ "cmd": "pair_cancel" })), status_task()]),
            LinkMsg::Unpair(id) => Task::batch([call(json!({ "cmd": "unpair", "host_id": id })), status_task()]),
            LinkMsg::Share(id, what, on) => {
                // shown at once; the service confirms on the next status
                if let Some(h) = self
                    .link_status
                    .as_mut()
                    .and_then(|s| s["hosts"].as_array_mut())
                    .and_then(|a| a.iter_mut().find(|h| h["host_id"] == id.as_str()))
                {
                    h["share"][what] = json!(on);
                }
                call(json!({ "cmd": "share", "host_id": id, "what": what, "on": on }))
            }
            LinkMsg::Done(note) => {
                self.link_note = note;
                status_task()
            }
            LinkMsg::Nearby(v) => {
                let Some(inc) = v.as_ref().map(|v| v["nearby"]["incoming"].clone()).filter(|i| !i.is_null()) else { return Task::none() };
                let from = inc["from"].as_str().unwrap_or("A nearby device").to_owned();
                let names: Vec<String> = inc["files"].as_array().map(|a| a.iter().filter_map(|f| f["name"].as_str().map(str::to_owned)).collect()).unwrap_or_default();
                let state = inc["state"].as_str().unwrap_or("").to_owned();
                // (each offer and outcome once)
                let key = format!("{from}|{}|{state}", names.join("|"));
                if self.link_offer_seen.as_deref() == Some(key.as_str()) {
                    return Task::none();
                }
                self.link_offer_seen = Some(key);
                let n = names.len();
                let what = if n == 1 { names[0].clone() } else { format!("{n} files") };
                match state.as_str() {
                    "asking" => self.post_shell_notification(
                        NEARBY_NOTIF,
                        "Nearby sharing",
                        "download",
                        format!("{from} wants to send you {}", if n == 1 { "a file" } else { "files" }),
                        what,
                        &[("accept", "Accept"), ("decline", "Decline")],
                    ),
                    "done" => self.post_shell_notification(NEARBY_NOTIF, "Nearby sharing", "download", format!("From {from}"), format!("{what} · saved in Downloads"), &[]),
                    "failed" => self.post_shell_notification(NEARBY_NOTIF, "Nearby sharing", "download", format!("From {from}"), "The transfer didn't finish".into(), &[]),
                    _ => {
                        self.linux_notifications.retain(|n| n.id != NEARBY_NOTIF);
                        Task::none()
                    }
                }
            }
            LinkMsg::Answer(accept) => {
                self.linux_notifications.retain(|n| n.id != NEARBY_NOTIF);
                call(json!({ "cmd": "ls_answer", "accept": accept }))
            }
            LinkMsg::Receive(on) => {
                if let Some(s) = self.link_status.as_mut() {
                    s["localsend_receive"] = json!(on);
                }
                call(json!({ "cmd": "ls_receive", "on": on }))
            }
        }
    }

    /// Settings → Phone Link
    pub(crate) fn view_link_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        let mut col = column![].spacing(8).width(Length::Fill);
        let Some(st) = &self.link_status else {
            return column![
                text("Phone Link isn't running yet.").size(14.0).color(p.text),
                text("It starts with the phone; if it doesn't come up, its log is /tmp/enzimos-link.log.").size(12.0).color(p.text_subtle),
            ]
            .spacing(6)
            .into();
        };
        col = col.push(
            text("Pair this phone with an enzimOS computer on the same network: its notifications, clipboard, files and texts on the computer, as you allow per computer.")
                .size(12.5)
                .color(p.text_muted),
        );
        if let Some(n) = &self.link_note {
            col = col.push(text(n.clone()).size(13.0).color(p.danger));
        }
        // pairing now
        if let Some(pr) = st["pairing"].as_object() {
            let state = pr.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let name = pr.get("host_name").and_then(|v| v.as_str()).filter(|n| !n.is_empty()).unwrap_or("the computer").to_owned();
            let code = pr.get("code").and_then(|v| v.as_str()).unwrap_or("").to_owned();
            let (title, sub): (String, String) = match state {
                "connecting" => ("Connecting…".into(), pr.get("addr").and_then(|v| v.as_str()).unwrap_or("").to_owned()),
                "waiting" => (format!("Code {code}"), format!("Check that {name} shows the same code, then approve it there.")),
                "paired" => (format!("Paired with {name}"), String::new()),
                "failed" => ("Not paired".into(), pr.get("error").and_then(|v| v.as_str()).unwrap_or("").to_owned()),
                _ => (String::new(), String::new()),
            };
            if !title.is_empty() {
                let mut card = column![text(title).size(if state == "waiting" { 26.0 } else { 16.0 }).color(p.text)].spacing(6);
                if !sub.is_empty() {
                    card = card.push(text(sub).size(13.0).color(p.text_muted));
                }
                if matches!(state, "connecting" | "waiting") {
                    card = card.push(self.st_button(None, "Cancel", StTone::Normal, Message::Link(LinkMsg::Cancel)));
                }
                col = col.push(self.st_card(card.padding(14)));
            }
        }
        // paired computers
        let hosts = st["hosts"].as_array().cloned().unwrap_or_default();
        if !hosts.is_empty() {
            col = col.push(self.st_section("Paired computers"));
        }
        for h in hosts {
            let id = h["host_id"].as_str().unwrap_or("").to_owned();
            let name = h["name"].as_str().unwrap_or("Computer").to_owned();
            let sub = if h["connected"] == true {
                format!("Connected · {}", h["addr"].as_str().unwrap_or(""))
            } else {
                let e = h["error"].as_str().unwrap_or("");
                if e.is_empty() { "Not connected".to_owned() } else { format!("Not connected · {e}") }
            };
            let on = |k: &str| h["share"][k] == true;
            let switch = |label: &'static str, sub: &'static str, icon: &'static str, key: &'static str| {
                let id = id.clone();
                enz_preferences_row(label)
                    .subtitle(sub)
                    .icon(icon)
                    .tokens(row_toks)
                    .switch(on(key), move |v| Message::Link(LinkMsg::Share(id.clone(), key, v)))
                    .into_element()
            };
            col = col.push(
                enz_preferences_group(
                    column![
                        enz_preferences_row(name.clone()).subtitle(sub).icon("monitor").tokens(row_toks).into_element(),
                        self.st_divider(),
                        switch("Notifications", "The phone's notifications on the computer, with their buttons", "bell", "notifications"),
                        switch("Clipboard", "Copy on one, paste on the other", "clipboard", "clipboard"),
                        switch("Files", "Send files both ways (they arrive in Downloads)", "folder", "files"),
                        switch("Text messages", "Read and send texts from the computer's Messages", "message-circle", "sms"),
                        self.st_divider(),
                        container(self.st_button(Some("unlink"), "Forget this computer", StTone::Destructive, Message::Link(LinkMsg::Unpair(id.clone())))).padding([8, 12]),
                    ]
                    .spacing(2),
                )
                .bordered(true)
                .into_element(),
            );
        }
        // computers seen on the network
        let found: Vec<Value> = st["found"].as_array().cloned().unwrap_or_default().into_iter().filter(|f| f["paired"] != true).collect();
        col = col.push(self.st_section("Computers nearby"));
        if found.is_empty() {
            col = col.push(text("None found yet. Turn on Phone Link in the computer's Settings, or pair by its address below.").size(12.5).color(p.text_subtle));
        }
        for f in found {
            let addr = f["addr"].as_str().unwrap_or("").to_owned();
            let port = f["port"].as_u64().unwrap_or(9470) as u16;
            let fp = f["fp"].as_str().unwrap_or("").to_owned();
            col = col.push(
                enz_preferences_group(
                    column![
                        enz_preferences_row(f["name"].as_str().unwrap_or("Computer").to_owned())
                            .subtitle(addr.clone())
                            .icon("monitor")
                            .tokens(row_toks)
                            .into_element(),
                        container(self.st_button(Some("link"), "Pair", StTone::Accent, Message::Link(LinkMsg::PairFound(addr, port, fp)))).padding([6, 12]),
                    ]
                    .spacing(2),
                )
                .bordered(true)
                .into_element(),
            );
        }
        // by address, or the computer's pairing code pasted
        col = col.push(self.st_section("Pair by address"));
        col = col.push(
            row![
                text_input("Address or pairing code", &self.link_addr)
                    .on_input(|s| Message::Link(LinkMsg::AddrDraft(s)))
                    .on_submit(Message::Link(LinkMsg::PairAddr))
                    .padding([13, 14])
                    .size(14.0)
                    .width(Length::FillPortion(3))
                    .style(self.st_input_style()),
                container(self.st_button(None, "Pair", StTone::Accent, Message::Link(LinkMsg::PairAddr))).width(Length::FillPortion(1)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        // nearby sharing (LocalSend)
        col = col.push(self.st_section("Nearby sharing"));
        let peers = nearby(&self.link_status);
        let mut near = column![
            enz_preferences_row("Let nearby devices offer files")
                .subtitle("LocalSend on phones and computers on this network; you accept each one")
                .icon("radar")
                .tokens(row_toks)
                .switch(st["localsend_receive"] != false, |v| Message::Link(LinkMsg::Receive(v)))
                .into_element(),
        ]
        .spacing(2);
        if !peers.is_empty() {
            near = near.push(self.st_divider());
            near = near.push(
                container(text(format!("Seen now: {}", peers.iter().map(|p| p.1.clone()).collect::<Vec<_>>().join(", "))).size(12.5).color(p.text_muted)).padding([8, 14]),
            );
        }
        // Quick Share with Android phones (quickshare.rs)
        near = near.push(self.st_divider());
        near = near.push(
            enz_preferences_row("Quick Share with Android phones")
                .subtitle("Android phones on this network can send to this phone, and the share sheet sends to them; you accept each one")
                .icon("smartphone")
                .tokens(row_toks)
                .switch(crate::quickshare::enabled(), |v| Message::QuickShare(crate::quickshare::QsMsg::Enable(v)))
                .into_element(),
        );
        col = col.push(enz_preferences_group(near).bordered(true).into_element());
        // the last transfers
        let transfers = st["transfers"].as_array().cloned().unwrap_or_default();
        if !transfers.is_empty() {
            col = col.push(self.st_section("Files"));
            let mut list = column![].spacing(6);
            for t in transfers {
                let name = t["name"].as_str().unwrap_or("").to_owned();
                let arrow = if t["direction"] == "in" { "From the computer" } else { "To the computer" };
                let size = t["size"].as_u64().unwrap_or(0).max(1);
                let done = t["done"].as_u64().unwrap_or(0);
                let state = match t["state"].as_str().unwrap_or("") {
                    "done" if t["direction"] == "in" => "Saved in Downloads".to_owned(),
                    "done" => "Sent".to_owned(),
                    "failed" => "Didn't go through".to_owned(),
                    _ => format!("{}%", done * 100 / size),
                };
                list = list.push(
                    column![
                        text(name).size(14.0).color(p.text),
                        text(format!("{arrow} · {state}")).size(12.0).color(p.text_muted),
                    ]
                    .spacing(2),
                );
            }
            col = col.push(self.st_card(list.padding(12)));
        }
        col.push(text(format!("This phone shows as \"{}\" on computers.", st["device_name"].as_str().unwrap_or("enzimOS phone"))).size(12.0).color(p.text_subtle))
            .into()
    }
}
