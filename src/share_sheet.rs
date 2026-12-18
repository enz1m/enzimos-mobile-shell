//! The share sheet (Android's Sharesheet / iOS's share sheet): a screenshot, a recording, a file or a
//! piece of text, from the shell (its notifications' Share) or from an Android app's share menu
//! ("enzimOS": EnzOpen in the app), goes to
//! - a person: the contacts and the people texted lately; a picture message (the files) or a text,
//!   with a line of your own, sent from here
//! - a Linux app that opens its type (its desktop entry's MimeType): the file opens there, as a
//!   drop of the file onto the app does on the desktop
//! - an Android app that takes it (Android's share menu for the type): the files handed over by a
//!   per-file grant, the app opened in the shell's frame (EnzShare in the app)
//! - Copy: the text or the files' paths on the clipboard
//!
//! It fills the App Library's panel (the drawer window) while it shows.

use std::path::{Path, PathBuf};

use super::*;
use iced::widget::{Space, button, column, container, row, scrollable, text, text_input};

/// What is shared
#[derive(Debug, Clone, Default)]
pub struct Shared {
    pub files: Vec<PathBuf>,
    pub text: String,
    pub subject: String,
    /// The files' type: one type, its family ("image/*") when they differ in it, else "*/*"
    pub mime: String,
}

impl Shared {
    pub fn files(files: Vec<PathBuf>) -> Shared {
        let mime = common_mime(&files);
        Shared { files, mime, ..Default::default() }
    }
    pub fn text(text: String) -> Shared {
        Shared { text, mime: "text/plain".into(), ..Default::default() }
    }
    /// An Android app's share (EnzOpen's share.json)
    pub fn from_android(manifest: &Path) -> Option<Shared> {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(manifest).ok()?).ok()?;
        let files: Vec<PathBuf> = v["files"]
            .as_array()?
            .iter()
            .filter_map(|f| f.as_str())
            .map(PathBuf::from)
            .filter(|p| crate::web_downloads::android_target_allowed(&p.to_string_lossy(), true))
            .collect();
        let text = v["text"].as_str().unwrap_or("").chars().take(64 * 1024).collect::<String>();
        if files.is_empty() && text.is_empty() {
            return None;
        }
        let mut s = if files.is_empty() { Shared::text(text) } else { Shared { text, ..Shared::files(files) } };
        s.subject = v["subject"].as_str().unwrap_or("").chars().take(500).collect();
        Some(s)
    }
    fn is_text(&self) -> bool {
        self.files.is_empty()
    }
    /// One line saying what it is: "Screenshot_….png", "3 photos", "“Hello there…”"
    pub fn title(&self) -> String {
        match self.files.len() {
            0 => {
                let t: String = self.text.chars().take(80).collect();
                format!("“{}{}”", t.replace('\n', " "), if self.text.chars().count() > 80 { "…" } else { "" })
            }
            1 => file_name(&self.files[0]),
            n => {
                let what = match self.mime.split('/').next() {
                    Some("image") => "photos",
                    Some("video") => "videos",
                    Some("audio") => "audio files",
                    _ => "files",
                };
                format!("{n} {what}")
            }
        }
    }
}

/// A web link alone (what a browser opens)
fn is_link(t: &str) -> bool {
    let t = t.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && !t.chars().any(char::is_whitespace) && t.len() < 8192
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A file's type by its extension (what the share sheet needs: images, video, audio, documents)
pub fn mime_of(p: &Path) -> &'static str {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" | "heif" => "image/heic",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "3gp" => "video/3gpp",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "m4a" | "aac" => "audio/mp4",
        "flac" => "audio/flac",
        "wav" => "audio/x-wav",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "vcf" => "text/vcard",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "epub" => "application/epub+zip",
        "odt" => "application/vnd.oasis.opendocument.text",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    }
}

fn common_mime(files: &[PathBuf]) -> String {
    let mut types = files.iter().map(|f| mime_of(f));
    let Some(first) = types.next() else { return "*/*".into() };
    let family = first.split('/').next().unwrap_or("*");
    let mut same = true;
    for t in types {
        if t != first {
            same = false;
            if t.split('/').next() != Some(family) {
                return "*/*".into();
            }
        }
    }
    if same { first.into() } else { format!("{family}/*") }
}

/// Does a desktop entry's MimeType list take `mime` (exact, its family's wildcard, or for a
/// family share any type of the family)
fn takes(types: &[String], mime: &str) -> bool {
    let family = mime.split('/').next().unwrap_or("");
    types.iter().any(|t| {
        t == mime
            || t.strip_suffix("/*").is_some_and(|f| f == family)
            || (mime.ends_with("/*") && t.split('/').next() == Some(family))
    })
}

/// An Android app that takes it (EnzShare share.targets)
#[derive(Debug, Clone)]
pub struct AndroidTarget {
    pub component: String,
    pub package: String,
    pub label: String,
    pub icon: Option<PathBuf>,
}

pub fn parse_android_targets(json: &str) -> Vec<AndroidTarget> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    list.iter()
        .filter_map(|t| {
            let component = t["component"].as_str()?.to_owned();
            let package = t["package"].as_str()?.to_owned();
            let label = t["label"].as_str().unwrap_or(&package).to_owned();
            let app = t["app"].as_str().unwrap_or("");
            // "WhatsApp" for its one target; "Drive · Copy link" where an app has several
            let label = if app.is_empty() || app == label { label } else { format!("{app} · {label}") };
            let icon = t["icon"].as_str().map(PathBuf::from).filter(|p| p.starts_with("/androidcache/share-icons/"));
            Some(AndroidTarget { component, package, label, icon })
        })
        .collect()
}

/// A person to send it to
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub number: String,
}

/// The sheet while it shows
#[derive(Debug, Default)]
pub struct Sheet {
    pub shared: Shared,
    /// Linux apps that open it: (desktop id, name)
    pub linux: Vec<(String, String)>,
    pub android: Vec<AndroidTarget>,
    pub people: Vec<Person>,
    /// The person picked: the message card shows
    pub to: Option<Person>,
    pub note: String,
    pub sending: bool,
    pub error: Option<String>,
    /// Transcribe (audio and video, on the phone): running, then the text or why not
    pub transcribing: bool,
    pub transcript: Option<Result<String, String>>,
    /// Every Android target shown (the first eight otherwise)
    pub all_android: bool,
    /// Finding a person by name or number
    pub people_query: String,
    /// Computers connected through Phone Link that take files: (id, name)
    pub computers: Vec<(String, String)>,
    /// Devices nearby (LocalSend): (fingerprint, name)
    pub nearby: Vec<(String, String)>,
    /// Android phones nearby (Quick Share): (id, name)
    pub android_nearby: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub enum ShareMsg {
    Open(Shared),
    /// An Android app shared something with enzUI (its share.json)
    FromAndroid(PathBuf),
    AndroidTargets(Vec<AndroidTarget>),
    People(Vec<Person>),
    PickPerson(usize),
    Unpick,
    Note(String),
    Send,
    Sent(Result<(), String>),
    ToLinux(String),
    ToAndroid(usize),
    Copy,
    Close,
    /// The speech in it as text (dictation.rs), and the result
    Transcribe,
    Transcribed(Result<String, String>),
    /// The transcript: to the clipboard, or shared on as text
    CopyTranscript,
    ShareTranscript,
    /// The Android targets past the first eight
    MoreAndroid,
    /// The people search
    PeopleQuery(String),
    /// Phone Link's connected computers, and sending the files to one
    Computers(Vec<(String, String)>, Vec<(String, String)>),
    /// Shared text in another language (AI), and the result (into the transcript card)
    Translate(String),
    ToComputer(usize),
    ToNearby(usize),
    /// to an Android phone nearby (Quick Share)
    ToAndroidNearby(usize),
}

/// The people the sheet offers: the ones texted lately first, then the contacts (each number once)
fn people(recent: Vec<bridge::SmsEntry>, contacts: Vec<bridge::ContactEntry>) -> Vec<Person> {
    let digits = |n: &str| n.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let tail = |n: &str| {
        let d = digits(n);
        d[d.len().saturating_sub(9)..].to_owned()
    };
    let name_of = |n: &str| contacts.iter().find(|c| !c.number.is_empty() && tail(&c.number) == tail(n)).map(|c| c.name.clone());
    let mut out: Vec<Person> = Vec::new();
    for m in recent {
        if digits(&m.address).len() < 3 || out.iter().any(|p| tail(&p.number) == tail(&m.address)) {
            continue;
        }
        let name = name_of(&m.address).unwrap_or_else(|| m.address.clone());
        out.push(Person { name, number: m.address });
        if out.len() >= 8 {
            break;
        }
    }
    let mut rest: Vec<Person> = contacts
        .iter()
        .filter(|c| digits(&c.number).len() >= 3)
        .filter(|c| !out.iter().any(|p| tail(&p.number) == tail(&c.number)))
        .map(|c| Person { name: c.name.clone(), number: c.number.clone() })
        .collect();
    rest.sort_by_key(|p| p.name.to_lowercase());
    rest.dedup_by(|a, b| tail(&a.number) == tail(&b.number));
    out.extend(rest);
    out
}

/// The files as the apps' user can open them (the shell's own paths under root's home are binds
/// of the same folders in the apps' home)
fn for_apps(p: &Path) -> PathBuf {
    crate::paths::for_apps(p)
}

impl PhoneShell {
    pub(crate) fn update_share(&mut self, msg: ShareMsg) -> Task<Message> {
        match msg {
            ShareMsg::Open(shared) => {
                let entries = crate::default_apps::entries();
                let link = shared.is_text() && is_link(&shared.text);
                let mut linux: Vec<(String, String)> = if link {
                    // a link: the apps that open web links (the browsers)
                    entries
                        .into_iter()
                        .filter(|(_, (_, types))| types.iter().any(|t| t == "x-scheme-handler/https"))
                        .map(|(id, (name, _))| (id, name))
                        .collect()
                } else if shared.is_text() {
                    Vec::new()
                } else {
                    entries
                        .into_iter()
                        .filter(|(_, (_, types))| takes(types, &shared.mime))
                        .map(|(id, (name, _))| (id, name))
                        .collect()
                };
                linux.sort_by_key(|(_, n)| n.to_lowercase());
                let (mime, multiple) = (shared.mime.clone(), shared.files.len() > 1);
                self.share = Some(Sheet { shared, linux, ..Default::default() });
                let open = self.open_drawer();
                Task::batch([
                    open,
                    Task::perform(phone_api::android_share_targets(mime, multiple), |j| {
                        Message::Share(ShareMsg::AndroidTargets(parse_android_targets(&j)))
                    }),
                    Task::perform(
                        async { (phone_api::messages().await, phone_api::contacts().await) },
                        |(m, c)| Message::Share(ShareMsg::People(people(m, c))),
                    ),
                    Task::perform(
                        async { tokio::task::spawn_blocking(|| crate::link::request(serde_json::json!({ "cmd": "status" }))).await.ok().flatten() },
                        |v| Message::Share(ShareMsg::Computers(crate::link::connected(&v), crate::link::nearby(&v))),
                    ),
                    // Android phones nearby (Quick Share): look now, and again once they had time to answer
                    self.quickshare_tick(),
                    Task::perform(async { tokio::time::sleep(Duration::from_secs(4)).await }, |_| Message::QuickShare(crate::quickshare::QsMsg::Refresh)),
                ])
            }
            ShareMsg::FromAndroid(manifest) => match Shared::from_android(&manifest) {
                Some(s) => self.update_share(ShareMsg::Open(s)),
                None => Task::none(),
            },
            ShareMsg::AndroidTargets(t) => {
                if let Some(s) = self.share.as_mut() {
                    s.android = t;
                }
                Task::none()
            }
            ShareMsg::Computers(c, n) => {
                if let Some(s) = self.share.as_mut() {
                    s.computers = c;
                    s.nearby = n;
                }
                Task::none()
            }
            ShareMsg::Translate(language) => {
                let Some(s) = self.share.as_mut() else { return Task::none() };
                if s.transcribing {
                    return Task::none();
                }
                s.transcribing = true;
                s.transcript = None;
                let text = s.shared.text.clone();
                let at = self.ai_where();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || crate::ai::chat(&at, &crate::ai::tool_prompt("translate", &language), &text, 800))
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Share(ShareMsg::Transcribed(r)),
                )
            }
            ShareMsg::ToNearby(i) => {
                let Some(s) = self.share.as_ref() else { return Task::none() };
                let Some((fp, name)) = s.nearby.get(i).cloned() else { return Task::none() };
                let sends: Vec<Task<Message>> = s.shared.files.iter().map(|f| crate::link::send_nearby(f.to_string_lossy().into_owned(), fp.clone())).collect();
                self.status_toast = Some(format!("Sending to {name}: it asks there"));
                let close = self.close_share();
                Task::batch(sends.into_iter().chain(std::iter::once(close)))
            }
            ShareMsg::ToAndroidNearby(i) => {
                let Some(s) = self.share.as_ref() else { return Task::none() };
                let Some((id, name)) = s.android_nearby.get(i).cloned() else { return Task::none() };
                let paths: Vec<String> = s.shared.files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
                self.status_toast = Some(format!("Sending to {name}: accept it there"));
                let send = crate::quickshare::send(id, paths);
                let close = self.close_share();
                Task::batch([send, close])
            }
            ShareMsg::ToComputer(i) => {
                let Some(s) = self.share.as_ref() else { return Task::none() };
                let Some((id, name)) = s.computers.get(i).cloned() else { return Task::none() };
                let sends: Vec<Task<Message>> =
                    s.shared.files.iter().map(|f| crate::link::send_file(f.to_string_lossy().into_owned(), id.clone())).collect();
                self.status_toast = Some(format!("Sending to {name}"));
                let close = self.close_share();
                Task::batch(sends.into_iter().chain(std::iter::once(close)))
            }
            ShareMsg::People(p) => {
                if let Some(s) = self.share.as_mut() {
                    s.people = p;
                }
                Task::none()
            }
            ShareMsg::PickPerson(i) => {
                if let Some(s) = self.share.as_mut() {
                    s.to = s.people.get(i).cloned();
                    s.error = None;
                }
                Task::none()
            }
            ShareMsg::Unpick => {
                if let Some(s) = self.share.as_mut() {
                    s.to = None;
                    s.error = None;
                }
                Task::none()
            }
            ShareMsg::Note(t) => {
                if let Some(s) = self.share.as_mut() {
                    s.note = t;
                }
                Task::none()
            }
            ShareMsg::Send => {
                let Some(s) = self.share.as_mut() else { return Task::none() };
                let Some(to) = s.to.clone() else { return Task::none() };
                if s.sending {
                    return Task::none();
                }
                s.sending = true;
                s.error = None;
                // (Android's SIM for texts)
                let sim = None;
                if s.shared.is_text() {
                    let body = if s.note.trim().is_empty() { s.shared.text.clone() } else { format!("{}\n{}", s.note.trim(), s.shared.text) };
                    Task::perform(phone_api::send_text(to.number, body, sim), |r| Message::Share(ShareMsg::Sent(r)))
                } else {
                    let files = s.shared.files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
                    let body = [s.note.trim(), s.shared.text.trim()].iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join("\n");
                    Task::perform(phone_api::send_picture_message(to.number, body, files, sim), |r| {
                        Message::Share(ShareMsg::Sent(r))
                    })
                }
            }
            ShareMsg::Sent(Ok(())) => {
                let who = self.share.as_ref().and_then(|s| s.to.as_ref()).map(|p| p.name.clone()).unwrap_or_default();
                self.status_toast = Some(format!("Sent to {who}"));
                self.close_share()
            }
            ShareMsg::Sent(Err(e)) => {
                log::warn!("share: send: {e}");
                if let Some(s) = self.share.as_mut() {
                    s.sending = false;
                    s.error = Some("Not sent. Check the number and the phone's signal, then try again.".into());
                }
                Task::none()
            }
            ShareMsg::ToLinux(id) => {
                let Some(s) = self.share.as_ref() else { return Task::none() };
                // (one app start per file: the apps open one file from their command line; a link
                // opens as itself)
                let targets: Vec<String> = if s.shared.is_text() {
                    vec![s.shared.text.trim().to_owned()]
                } else {
                    s.shared.files.iter().map(|f| for_apps(f).to_string_lossy().into_owned()).collect()
                };
                let close = self.close_share();
                let opens = targets
                    .into_iter()
                    .take(8)
                    .map(|t| self.update(Message::OpenFromAndroid(t, Some(id.clone()))))
                    .collect::<Vec<_>>();
                Task::batch(std::iter::once(close).chain(opens))
            }
            ShareMsg::ToAndroid(i) => {
                let Some(s) = self.share.as_ref() else { return Task::none() };
                let Some(t) = s.android.get(i).cloned() else { return Task::none() };
                // the files into the shared folder's share-out/ (Android reads them there)
                let out = Path::new("/androidcache/share-out");
                let _ = std::fs::remove_dir_all(out);
                let _ = std::fs::create_dir_all(out);
                set_mode(out, 0o755);
                let mut files = Vec::new();
                for (k, f) in s.shared.files.iter().enumerate() {
                    let name = format!("{}_{k}_{}", std::process::id(), file_name(f));
                    if std::fs::copy(f, out.join(&name)).is_ok() {
                        set_mode(&out.join(&name), 0o644);
                        files.push(name);
                    }
                }
                let request = serde_json::json!({
                    "component": t.component,
                    "files": files,
                    "text": s.shared.text,
                    "subject": s.shared.subject,
                    "mime": s.shared.mime,
                })
                .to_string();
                let close = self.close_share();
                let open = self.open_android_app(&t.component);
                bridge::send_command(&BridgeCommand::AndroidShare { package: t.package, request });
                Task::batch([close, open])
            }
            ShareMsg::Copy => {
                let Some(s) = self.share.as_ref() else { return Task::none() };
                let what = if s.shared.is_text() {
                    s.shared.text.clone()
                } else {
                    s.shared.files.iter().map(|f| for_apps(f).to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n")
                };
                // (through the compositor: the sheet's panel holds no keyboard focus, which a
                // Wayland copy needs)
                bridge::send_command(&BridgeCommand::SetClipboard { text: what });
                self.status_toast = Some("Copied".into());
                self.close_share()
            }
            ShareMsg::Close => self.close_share(),
            ShareMsg::Transcribe => {
                let Some(s) = self.share.as_mut() else { return Task::none() };
                let Some(f) = s.shared.files.first().cloned() else { return Task::none() };
                if s.transcribing {
                    return Task::none();
                }
                s.transcribing = true;
                s.transcript = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if mime_of(&f).starts_with("image/") { crate::ocr::read_text(&f) } else { crate::dictation::transcribe_file(&f) }
                        })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Share(ShareMsg::Transcribed(r)),
                )
            }
            ShareMsg::Transcribed(r) => {
                if let Some(s) = self.share.as_mut() {
                    s.transcribing = false;
                    let picture = s.shared.files.first().is_some_and(|f| mime_of(f).starts_with("image/"));
                    s.transcript = Some(match r {
                        Ok(t) if t.is_empty() => Err(if picture { "No text found in the picture".into() } else { "No speech found".into() }),
                        Err(e) if picture || s.shared.is_text() => Err(e),
                        Ok(t) => Ok(t),
                        Err(e) => {
                            log::warn!("transcribe: {e}");
                            Err("Couldn't transcribe it".into())
                        }
                    });
                }
                Task::none()
            }
            ShareMsg::CopyTranscript => {
                if let Some(Some(Ok(t))) = self.share.as_ref().map(|s| s.transcript.clone()) {
                    bridge::send_command(&BridgeCommand::SetClipboard { text: t });
                    self.status_toast = Some("Copied".into());
                }
                Task::none()
            }
            ShareMsg::PeopleQuery(q) => {
                if let Some(s) = self.share.as_mut() {
                    s.people_query = q.chars().take(64).collect();
                }
                Task::none()
            }
            ShareMsg::MoreAndroid => {
                if let Some(s) = self.share.as_mut() {
                    s.all_android = true;
                }
                Task::none()
            }
            ShareMsg::ShareTranscript => {
                if let Some(Some(Ok(t))) = self.share.as_ref().map(|s| s.transcript.clone()) {
                    self.share = None;
                    return self.update_share(ShareMsg::Open(Shared::text(t)));
                }
                Task::none()
            }
        }
    }

    pub(crate) fn close_share(&mut self) -> Task<Message> {
        if self.share.take().is_some() {
            return self.close_drawer();
        }
        Task::none()
    }

    pub(crate) fn view_share_sheet<'a>(&'a self, s: &'a Sheet) -> Element<'a, Message> {
        let p = self.palette();
        let (surface, border, surface_hover, accent_soft) = (p.surface, p.border, p.surface_hover, p.accent_soft);
        let card = |content: Element<'a, Message>| -> Element<'a, Message> {
            container(content)
                .padding(14)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(surface)),
                    border: Border { color: Color { a: 0.10, ..border }, width: 1.0, radius: 20.0.into() },
                    ..Default::default()
                })
                .into()
        };
        let heading = |t: &'a str| text(t).size(13.0).color(p.text_muted);

        // what is shared: a picture's preview, else its kind's icon, and its name
        let preview: Element<'a, Message> = match s.shared.files.first() {
            Some(f) if mime_of(f).starts_with("image/") => container(
                iced::widget::image(iced::widget::image::Handle::from_path(f))
                    .width(Length::Fixed(64.0))
                    .height(Length::Fixed(64.0))
                    .content_fit(iced::ContentFit::Cover)
                    .border_radius(12.0),
            )
            .into(),
            Some(f) => {
                let icon = match mime_of(f).split('/').next() {
                    Some("video") => "video",
                    Some("audio") => "music",
                    _ => "file",
                };
                container(enz_icon(icon).size(28.0).tint(p.accent).into_element())
                    .width(Length::Fixed(64.0))
                    .height(Length::Fixed(64.0))
                    .center_x(Length::Fixed(64.0))
                    .center_y(Length::Fixed(64.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(accent_soft)),
                        border: Border { radius: 12.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            }
            None => container(enz_icon("quote").size(28.0).tint(p.accent).into_element())
                .width(Length::Fixed(64.0))
                .height(Length::Fixed(64.0))
                .center_x(Length::Fixed(64.0))
                .center_y(Length::Fixed(64.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(accent_soft)),
                    border: Border { radius: 12.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into(),
        };
        let header = row![
            preview,
            column![
                text("Share").size(20.0).color(p.text),
                text(s.shared.title()).size(13.0).color(p.text_muted).wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .width(Length::Fill),
            button(container(enz_icon("x").size(18.0).tint(p.text).into_element()).center_x(Length::Fixed(40.0)).center_y(Length::Fixed(40.0)))
                .on_press(Message::Share(ShareMsg::Close))
                .padding(0)
                .width(Length::Fixed(40.0))
                .height(Length::Fixed(40.0))
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(surface_hover)),
                    border: Border { radius: 20.0.into(), ..Default::default() },
                    ..Default::default()
                }),
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        let mut col = column![header].spacing(14).width(Length::Fill);

        // a person picked: the message to them
        if let Some(to) = &s.to {
            let what = if s.shared.is_text() { "text" } else { "picture message" };
            let mut send = enz_button(if s.sending { "Sending…" } else { "Send" }, Message::Share(ShareMsg::Send)).kind(ButtonKind::Accent);
            if s.sending {
                send = send.enabled(false);
            }
            let mut body = column![
                row![
                    avatar(&to.name, p.accent),
                    column![
                        text(to.name.clone()).size(15.0).color(p.text),
                        text(format!("{} · as a {what}", to.number)).size(12.0).color(p.text_muted),
                    ]
                    .spacing(1)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                text_input("Add a message", &s.note)
                    .on_input(|t| Message::Share(ShareMsg::Note(t)))
                    .on_submit(Message::Share(ShareMsg::Send))
                    .padding(12)
                    .size(14.0),
            ]
            .spacing(12);
            if let Some(e) = &s.error {
                body = body.push(text(e.clone()).size(12.5).color(p.danger));
            }
            body = body.push(
                row![
                    Space::new().width(Length::Fill),
                    enz_button("Back", Message::Share(ShareMsg::Unpick)).kind(ButtonKind::Secondary).into_element(),
                    send.into_element(),
                ]
                .spacing(10),
            );
            col = col.push(card(body.into()));
            return backdrop(container(scrollable(col).height(Length::Fill)).padding([60, 16]).into(), p.background);
        }

        // people: round initials, scrolling sideways; a search finds anyone else
        if !s.people.is_empty() {
            let q = s.people_query.trim().to_lowercase();
            let digits: String = q.chars().filter(char::is_ascii_digit).collect();
            let matches = |p: &Person| {
                q.is_empty()
                    || p.name.to_lowercase().contains(&q)
                    || (digits.len() >= 2 && p.number.chars().filter(char::is_ascii_digit).collect::<String>().contains(&digits))
            };
            let mut r = row![].spacing(14);
            for (i, person) in s.people.iter().enumerate().filter(|(_, p)| matches(p)).take(24) {
                let first = person.name.split_whitespace().next().unwrap_or(&person.name).to_owned();
                r = r.push(
                    button(
                        column![
                            avatar(&person.name, p.accent),
                            text(first).size(11.5).color(p.text).wrapping(iced::widget::text::Wrapping::None),
                        ]
                        .spacing(6)
                        .align_x(Alignment::Center)
                        .width(Length::Fixed(64.0)),
                    )
                    .on_press(Message::Share(ShareMsg::PickPerson(i)))
                    .padding(0)
                    .style(|_, _| button::Style::default()),
                );
            }
            let search: Element<'a, Message> = if s.people.len() > 6 {
                text_input("Search people", &s.people_query)
                    .on_input(|t| Message::Share(ShareMsg::PeopleQuery(t)))
                    .padding(10)
                    .size(14.0)
                    .into()
            } else {
                Space::new().height(Length::Fixed(0.0)).into()
            };
            col = col.push(card(
                column![
                    heading("Send to"),
                    search,
                    scrollable(r).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(0).scroller_width(0))),
                ]
                .spacing(10)
                .into(),
            ));
        }

        // apps: the Linux ones, then Android's
        let tile = |icon: Element<'a, Message>, label: String, msg: Message| -> Element<'a, Message> {
            button(
                column![
                    icon,
                    text(label)
                        .size(11.5)
                        .color(p.text)
                        .align_x(iced::alignment::Horizontal::Center)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(6)
                .align_x(Alignment::Center)
                .width(Length::Fill),
            )
            .on_press(msg)
            .padding([6, 2])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(surface_hover)),
                border: Border { radius: 14.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        };
        let grid = |tiles: Vec<Element<'a, Message>>| -> Element<'a, Message> {
            let mut g = column![].spacing(8);
            let mut it = tiles.into_iter().peekable();
            while it.peek().is_some() {
                let mut r = row![].spacing(6);
                for _ in 0..4 {
                    r = r.push(it.next().unwrap_or_else(|| Space::new().width(Length::Fill).into()));
                }
                g = g.push(r);
            }
            g.into()
        };
        if !s.linux.is_empty() {
            let tiles = s
                .linux
                .iter()
                .map(|(id, name)| {
                    let icon = self
                        .find_app(id)
                        .map(|a| self.home_icon(a, 48.0))
                        .unwrap_or_else(|| enz_icon("app-window").size(30.0).tint(p.text_muted).into_element());
                    tile(icon, name.clone(), Message::Share(ShareMsg::ToLinux(id.clone())))
                })
                .collect();
            col = col.push(card(column![heading("Open in"), grid(tiles)].spacing(10).into()));
        }
        if !s.android.is_empty() {
            // (eight, then More: with Android's own apps there may be dozens)
            let shown = if s.all_android || s.android.len() <= 8 { s.android.len() } else { 7 };
            let mut tiles: Vec<Element<'a, Message>> = s
                .android
                .iter()
                .enumerate()
                .take(shown)
                .map(|(i, t)| {
                    let icon: Element<'a, Message> = match &t.icon {
                        Some(path) => iced::widget::image(iced::widget::image::Handle::from_path(path))
                            .width(Length::Fixed(48.0))
                            .height(Length::Fixed(48.0))
                            .into(),
                        None => enz_icon("smartphone").size(30.0).tint(p.text_muted).into_element(),
                    };
                    tile(icon, t.label.clone(), Message::Share(ShareMsg::ToAndroid(i)))
                })
                .collect();
            if shown < s.android.len() {
                tiles.push(tile(
                    enz_icon("ellipsis").size(30.0).tint(p.text_muted).into_element(),
                    format!("{} more", s.android.len() - shown),
                    Message::Share(ShareMsg::MoreAndroid),
                ));
            }
            col = col.push(card(column![heading("Android apps"), grid(tiles)].spacing(10).into()));
        }
        // speech in a recording or a voice message: its words (on the phone)
        let media = s.shared.files.len() == 1
            && matches!(mime_of(&s.shared.files[0]).split('/').next(), Some("audio" | "video"))
            && crate::dictation::available();
        // a picture's text (Tesseract, on the phone)
        let picture = s.shared.files.len() == 1 && mime_of(&s.shared.files[0]).starts_with("image/") && crate::ocr::available();
        if let Some(t) = &s.transcript {
            let body: Element<'a, Message> = match t {
                Ok(t) => column![
                    heading(if picture { "Text in the picture" } else if s.shared.is_text() { "Translation" } else { "Transcript" }),
                    text(t.clone()).size(14.5).color(p.text),
                    row![
                        enz_button("Copy", Message::Share(ShareMsg::CopyTranscript)).kind(ButtonKind::Secondary).into_element(),
                        enz_button("Share text", Message::Share(ShareMsg::ShareTranscript)).kind(ButtonKind::Secondary).into_element(),
                    ]
                    .spacing(10),
                ]
                .spacing(10)
                .into(),
                Err(e) => text(e.clone()).size(13.5).color(p.text_muted).into(),
            };
            col = col.push(card(body));
        }
        let mut actions = row![
            enz_button(if s.shared.is_text() { "Copy text" } else { "Copy location" }, Message::Share(ShareMsg::Copy))
                .kind(ButtonKind::Secondary)
                .into_element(),
        ]
        .spacing(10);
        // files to a computer through Phone Link
        if !s.shared.is_text() {
            for (i, (_, name)) in s.computers.iter().enumerate() {
                actions = actions.push(
                    enz_button(format!("To {name}"), Message::Share(ShareMsg::ToComputer(i))).kind(ButtonKind::Secondary).icon("monitor").into_element(),
                );
            }
            for (i, (_, name)) in s.nearby.iter().enumerate() {
                actions = actions.push(enz_button(format!("To {name}"), Message::Share(ShareMsg::ToNearby(i))).kind(ButtonKind::Secondary).icon("radar").into_element());
            }
            for (i, (_, name)) in s.android_nearby.iter().enumerate() {
                actions = actions
                    .push(enz_button(format!("To {name}"), Message::Share(ShareMsg::ToAndroidNearby(i))).kind(ButtonKind::Secondary).icon("smartphone").into_element());
            }
        }
        // text in another language (where AI is set up): the keyboard's languages
        if s.shared.is_text() && self.ai_on() && s.transcript.is_none() {
            for lang in self.config.keyboard_languages.iter().take(3) {
                let name = crate::osk_layouts::lang(lang).english;
                actions = actions.push(
                    enz_button(if s.transcribing { "Translating…".to_owned() } else { format!("Into {name}") }, Message::Share(ShareMsg::Translate(name.to_owned())))
                        .kind(ButtonKind::Secondary)
                        .icon("languages")
                        .enabled(!s.transcribing)
                        .into_element(),
                );
            }
        }
        if picture && s.transcript.is_none() {
            actions = actions.push(
                enz_button(if s.transcribing { "Reading…" } else { "Text in picture" }, Message::Share(ShareMsg::Transcribe))
                    .kind(ButtonKind::Secondary)
                    .icon("scan-text")
                    .enabled(!s.transcribing)
                    .into_element(),
            );
        }
        if media && s.transcript.is_none() {
            actions = actions.push(
                enz_button(if s.transcribing { "Transcribing…" } else { "Transcribe" }, Message::Share(ShareMsg::Transcribe))
                    .kind(ButtonKind::Secondary)
                    .icon("audio-lines")
                    .enabled(!s.transcribing)
                    .into_element(),
            );
        }
        // (several actions wrap onto more lines)
        col = col.push(card(actions.wrap().vertical_spacing(10.0).into()));
        backdrop(container(scrollable(col.padding([0, 2])).height(Length::Fill)).padding([60, 16]).into(), p.background)
    }
}

/// The sheet over the whole panel (the App Library's own backdrop isn't drawn under it)
fn backdrop<'a>(content: Element<'a, Message>, bg: Color) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style { background: Some(Background::Color(bg)), ..Default::default() })
        .into()
}

/// A person's round initials
fn avatar<'a>(name: &str, accent: Color) -> Element<'a, Message> {
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let initials = if initials.is_empty() { "#".to_owned() } else { initials };
    container(text(initials).size(17.0).color(Color::WHITE))
        .width(Length::Fixed(52.0))
        .height(Length::Fixed(52.0))
        .center_x(Length::Fixed(52.0))
        .center_y(Length::Fixed(52.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(accent)),
            border: Border { radius: 26.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

fn set_mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_families() {
        let f = |v: &[&str]| common_mime(&v.iter().map(PathBuf::from).collect::<Vec<_>>());
        assert_eq!(f(&["a.png"]), "image/png");
        assert_eq!(f(&["a.png", "b.jpg"]), "image/*");
        assert_eq!(f(&["a.png", "b.mp4"]), "*/*");
        assert!(takes(&["image/png".into()], "image/png"));
        assert!(takes(&["image/*".into()], "image/jpeg"));
        assert!(takes(&["image/png".into()], "image/*"));
        assert!(!takes(&["video/mp4".into()], "image/png"));
    }

    #[test]
    fn people_recent_first_once() {
        let sms = |a: &str| bridge::SmsEntry { address: a.into(), body: String::new(), date: String::new(), incoming: true };
        let c = |n: &str, num: &str| bridge::ContactEntry { name: n.into(), number: num.into() };
        let p = people(vec![sms("+353 87 123 4567"), sms("0871234567")], vec![c("Zoe", "087 123 4567"), c("Adam", "0861111111")]);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].name, "Zoe");
        assert_eq!(p[1].name, "Adam");
    }
}
