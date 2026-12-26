//! Passwords: logins kept in the phone's keyring (oo7, the Secret Service the apps use; encrypted,
//! unlocked with the phone), through `secret-tool`: the Passwords app to add, see, copy and delete
//! them, and the keyboard's key button to type a username or password into the field in front.
//! Secrets go over stdin, never on a command line.

use std::io::Write;
use std::process::{Command, Stdio};

use super::*;
use iced::widget::{column, text_input};

/// The attribute every enzUI login carries (and the ones that find it)
const MARK: &str = "enzimos-password";

#[derive(Debug, Clone, PartialEq)]
pub struct Login {
    pub site: String,
    pub user: String,
    pub secret: String,
}

fn tool() -> Command {
    let mut c = Command::new("secret-tool");
    c.env("DBUS_SESSION_BUS_ADDRESS", BUS);
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

/// The shell's session bus (the keyring serves it)
const BUS: &str = "unix:path=/tmp/enzimos-mobile-dbus.sock";

/// Every login: the Secret Service API (its plain session: the bus is the phone's own)
pub async fn list() -> Result<Vec<Login>, String> {
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
    let e = |e: zbus::Error| format!("keyring: {e}");
    let conn = zbus::connection::Builder::address(BUS).map_err(e)?.build().await.map_err(e)?;
    let svc = zbus::Proxy::new(&conn, "org.freedesktop.secrets", "/org/freedesktop/secrets", "org.freedesktop.Secret.Service").await.map_err(e)?;
    let (_, session): (OwnedValue, OwnedObjectPath) = svc.call("OpenSession", &("plain", Value::from(""))).await.map_err(e)?;
    let mut attrs = HashMap::new();
    attrs.insert(MARK, "1");
    let (mut items, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = svc.call("SearchItems", &(attrs,)).await.map_err(e)?;
    if !locked.is_empty() {
        // (oo7 unlocks with the phone: no prompt to answer)
        let (unlocked, _prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = svc.call("Unlock", &(locked,)).await.map_err(e)?;
        items.extend(unlocked);
    }
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let secrets: HashMap<OwnedObjectPath, (OwnedObjectPath, Vec<u8>, Vec<u8>, String)> = svc.call("GetSecrets", &(items.clone(), &session)).await.map_err(e)?;
    let mut v = Vec::new();
    for path in items {
        let item = zbus::Proxy::new(&conn, "org.freedesktop.secrets", path.clone(), "org.freedesktop.Secret.Item").await.map_err(e)?;
        let a: HashMap<String, String> = item.get_property("Attributes").await.map_err(e)?;
        let secret = secrets.get(&path).map(|s| String::from_utf8_lossy(&s.2).into_owned()).unwrap_or_default();
        v.push(Login { site: a.get("site").cloned().unwrap_or_default(), user: a.get("user").cloned().unwrap_or_default(), secret });
    }
    v.retain(|l| !l.site.is_empty());
    v.sort_by(|a, b| a.site.to_lowercase().cmp(&b.site.to_lowercase()).then(a.user.cmp(&b.user)));
    Ok(v)
}

/// Save a login (an existing one for the same site and user is replaced)
pub fn save(l: &Login) -> Result<(), String> {
    let mut child = tool()
        .args(["store", "--label", &format!("{} ({})", l.site, l.user), MARK, "1", "site", &l.site, "user", &l.user])
        .spawn()
        .map_err(|e| format!("keyring: {e}"))?;
    if let Some(mut i) = child.stdin.take() {
        i.write_all(l.secret.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

pub fn delete(l: &Login) -> Result<(), String> {
    let out = tool().args(["clear", MARK, "1", "site", &l.site, "user", &l.user]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

/// A strong password: 20 characters from letters, digits and a few symbols
pub fn generate() -> String {
    const SET: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789-_.!@#";
    let mut bytes = [0u8; 20];
    // (the kernel's random numbers)
    if std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)).is_err() {
        return String::new();
    }
    bytes.iter().map(|b| SET[*b as usize % SET.len()] as char).collect()
}

#[derive(Debug, Clone)]
pub enum PwMsg {
    Load,
    Loaded(Result<Vec<Login>, String>),
    Query(String),
    Open(Option<usize>),
    Reveal(bool),
    Copy(String),
    Delete(usize),
    New(bool),
    Site(String),
    User(String),
    Secret(String),
    Generate,
    Save,
    Saved(Result<(), String>),
    /// keyboard: type it into the field in front
    Type(String),
}

#[derive(Debug, Default)]
pub struct State {
    pub list: Vec<Login>,
    pub query: String,
    pub open: Option<usize>,
    pub reveal: bool,
    pub draft: Option<Login>,
    pub note: Option<String>,
    pub confirm_delete: Option<usize>,
    pub loaded: bool,
    pub unavailable: bool,
    pub discard: bool,
}

impl PhoneShell {
    pub(crate) fn update_passwords(&mut self, m: PwMsg) -> Task<Message> {
        let st = &mut self.passwords;
        match m {
            PwMsg::Load => {
                st.loaded = false;
                st.unavailable = false;
                st.note = None;
                st.list.clear();
                st.open = None;
                st.reveal = false;
                st.confirm_delete = None;
                return Task::perform(list(), |r| Message::Passwords(PwMsg::Loaded(r)));
            }
            PwMsg::Loaded(r) => {
                st.loaded = r.is_ok();
                st.unavailable = r.is_err();
                st.list = r.unwrap_or_default();
            }
            PwMsg::Query(q) => st.query = q,
            PwMsg::Open(i) => {
                st.open = i;
                st.reveal = false;
                st.confirm_delete = None;
            }
            PwMsg::Reveal(v) => st.reveal = v,
            PwMsg::Copy(t) => {
                bridge::send_command(&BridgeCommand::SetClipboard { text: t });
                self.status_toast = Some("Copied".into());
            }
            PwMsg::Delete(i) => {
                if st.confirm_delete != Some(i) {
                    st.confirm_delete = Some(i);
                    return Task::none();
                }
                let Some(l) = st.list.get(i).cloned() else { return Task::none() };
                st.open = None;
                st.confirm_delete = None;
                return Task::perform(
                    async move { tokio::task::spawn_blocking(move || delete(&l)).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |r| Message::Passwords(PwMsg::Saved(r)),
                );
            }
            PwMsg::New(true) | PwMsg::Save if !st.loaded => return Task::none(),
            PwMsg::New(on) => {
                st.discard = false;
                st.note = None;
                st.draft = on.then(|| Login { site: String::new(), user: String::new(), secret: String::new() });
            }
            PwMsg::Site(s) => {
                if let Some(d) = st.draft.as_mut() {
                    d.site = s;
                }
            }
            PwMsg::User(s) => {
                if let Some(d) = st.draft.as_mut() {
                    d.user = s;
                }
            }
            PwMsg::Secret(s) => {
                if let Some(d) = st.draft.as_mut() {
                    d.secret = s;
                }
            }
            PwMsg::Generate => {
                if let Some(d) = st.draft.as_mut() {
                    d.secret = generate();
                }
            }
            PwMsg::Save => {
                let Some(d) = st.draft.clone() else { return Task::none() };
                if d.site.trim().is_empty() || d.secret.is_empty() {
                    st.note = Some("A site (or app) and a password".into());
                    return Task::none();
                }
                let l = Login { site: d.site.trim().to_owned(), user: d.user.trim().to_owned(), secret: d.secret };
                return Task::perform(
                    async move { tokio::task::spawn_blocking(move || save(&l)).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |r| Message::Passwords(PwMsg::Saved(r)),
                );
            }
            PwMsg::Saved(r) => match r {
                Ok(()) => {
                    st.draft = None;
                    st.note = None;
                    return self.update_passwords(PwMsg::Load);
                }
                Err(_) => {
                    st.loaded = false;
                    st.unavailable = true;
                    st.list.clear();
                    st.note = Some("The change couldn’t be saved.".into());
                }
            },
            PwMsg::Type(t) => {
                self.osk_extra = None;
                // (the shell's own fields take it directly, an app's through text-input: as voice typing)
                return self.update(Message::DictateType(t));
            }
        }
        Task::none()
    }

    fn pw_matches(&self) -> Vec<(usize, &Login)> {
        let q = self.passwords.query.trim().to_lowercase();
        self.passwords.list.iter().enumerate().filter(|(_, l)| q.is_empty() || l.site.to_lowercase().contains(&q) || l.user.to_lowercase().contains(&q)).collect()
    }

    /// The Passwords app
    pub(crate) fn view_passwords(&self) -> Element<'_, Message> {
        let p = self.palette();
        let st = &self.passwords;
        let mut header = row![
            container(enz_text(if st.draft.is_some() { "New login" } else { "Passwords" })
                .size(TextSize::Title1).into_element()).width(Length::Fill),
        ].align_y(Alignment::Center);
        if st.draft.is_none() {
            header = header.push(enz_button("Add", Message::Passwords(PwMsg::New(true)))
                .enabled(st.loaded).kind(ButtonKind::Accent).icon("plus").into_element());
        }
        let mut body = column![header].spacing(12);
        if st.unavailable {
            body = body.push(text("Keyring unavailable. Unlock the phone and try again."))
                .push(enz_button("Retry", Message::Passwords(PwMsg::Load)).into_element());
        } else if !st.loaded {
            body = body.push(text("Opening the keyring…"));
        }
        if let Some(d) = &st.draft {
            body = body.push(
                container(
                    column![
                        text_input("Site or app (example.com)", &d.site).on_input(|s| Message::Passwords(PwMsg::Site(s))).padding([12, 14]).size(15.0).style(self.st_input_style()),
                        text_input("Username or email", &d.user).on_input(|s| Message::Passwords(PwMsg::User(s))).padding([12, 14]).size(15.0).style(self.st_input_style()),
                        row![
                            text_input("Password", &d.secret).on_input(|s| Message::Passwords(PwMsg::Secret(s))).padding([12, 14]).size(15.0).style(self.st_input_style()).width(Length::Fill),
                            enz_button("Strong", Message::Passwords(PwMsg::Generate)).kind(ButtonKind::Secondary).icon("dices").into_element(),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        row![
                            enz_button("Save", Message::Passwords(PwMsg::Save)).enabled(st.loaded).kind(ButtonKind::Accent).into_element(),
                            enz_button("Cancel", Message::Passwords(PwMsg::New(false))).kind(ButtonKind::Secondary).into_element(),
                        ]
                        .spacing(8),
                    ]
                    .spacing(8),
                )
                .padding(12)
                .style(move |_| container::Style { background: Some(Background::Color(p.surface_elevated)), border: Border { radius: 16.0.into(), ..Default::default() }, ..Default::default() }),
            );
        }
        if let Some(n) = &st.note {
            body = body.push(text(n.clone()).size(13.0).color(p.danger));
        }
        if st.draft.is_none() {
            if !st.list.is_empty() {
                body = body.push(text_input("Search", &st.query).on_input(|s| Message::Passwords(PwMsg::Query(s))).padding([12, 14]).size(15.0).style(self.st_input_style()));
            }
            let mut list = column![].spacing(2);
            for (i, l) in self.pw_matches() {
                let open = st.open == Some(i);
                let mut cell = column![
                    button(column![text(l.site.clone()).size(16.0).color(p.text), text(l.user.clone()).size(13.0).color(p.text_muted)].spacing(2))
                        .on_press(Message::Passwords(PwMsg::Open(if open { None } else { Some(i) })))
                        .padding([10, 8])
                        .width(Length::Fill)
                        .style(|_, _| button::Style::default()),
                ];
                if open {
                    let shown = if st.reveal { l.secret.clone() } else { "•".repeat(l.secret.chars().count().min(16)) };
                    cell = cell.push(
                        column![
                            text(shown).size(15.0).color(p.text),
                            row![
                                enz_button(if st.reveal { "Hide" } else { "Show" }, Message::Passwords(PwMsg::Reveal(!st.reveal))).kind(ButtonKind::Secondary).into_element(),
                                enz_button("Copy password", Message::Passwords(PwMsg::Copy(l.secret.clone()))).kind(ButtonKind::Secondary).icon("copy").into_element(),
                            ]
                            .spacing(8),
                            row![
                                enz_button("Copy username", Message::Passwords(PwMsg::Copy(l.user.clone()))).kind(ButtonKind::Secondary).into_element(),
                                enz_button(if st.confirm_delete == Some(i) { "Delete?" } else { "Delete" }, Message::Passwords(PwMsg::Delete(i))).kind(ButtonKind::Secondary).icon("trash-2").into_element(),
                            ]
                            .spacing(8),
                        ]
                        .spacing(8)
                        .padding(Padding { left: 8.0, right: 8.0, bottom: 12.0, top: 0.0 }),
                    );
                }
                list = list.push(cell);
            }
            if st.loaded && st.list.is_empty() {
                list = list.push(container(text("No passwords yet. They're kept encrypted in the phone's keyring, and the keyboard's key button types them.").size(14.0).color(p.text_muted).width(Length::Fill).align_x(iced::alignment::Horizontal::Center)).padding(20).width(Length::Fill));
            }
            body = body.push(mobile_scroll(list).height(Length::Fill));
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
                "Discard this login?",
                "If you leave without saving, what you typed will be lost.",
                &STATE,
                |ev| match ev {
                    enzui_widgets::confirm_dialog::ConfirmDialogEvent::Resolved(enzui_core::modal::DismissCause::DefaultAction) => {
                        Message::Passwords(PwMsg::New(false))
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

    /// The keyboard's passwords panel: a login's username or password typed into the field
    pub(crate) fn view_osk_passwords(&self) -> Element<'_, Message> {
        let p = self.palette();
        let mut col = column![].spacing(6).padding([6, 10]);
        let all = self.pw_matches();
        if all.is_empty() {
            col = col.push(text(if self.passwords.unavailable { "Keyring unavailable" } else if self.passwords.loaded { "No passwords saved: add them in the Passwords app" } else { "Opening the keyring…" }).size(13.0).color(p.text_muted));
        }
        for (_, l) in all.into_iter().take(20) {
            col = col.push(
                row![
                    column![text(l.site.clone()).size(14.0).color(p.text), text(l.user.clone()).size(12.0).color(p.text_muted)].spacing(1).width(Length::Fill),
                    enz_button("Username", Message::Passwords(PwMsg::Type(l.user.clone()))).kind(ButtonKind::Secondary).into_element(),
                    enz_button("Password", Message::Passwords(PwMsg::Type(l.secret.clone()))).kind(ButtonKind::Accent).into_element(),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        iced::widget::scrollable(col).height(Length::Fill).into()
    }
}
