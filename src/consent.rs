//! Permission prompts for the phone services (enzimos-phoned asks before an app first uses the
//! camera, location, messages, contacts, calls, notifications or changes system settings).
//! The shell serves `dev.enzim.Shell1` → `dev.enzim.Shell1.Consent.Ask(app_id, app_name,
//! category) → "allow" | "deny" | "later"`; the call waits for the user's answer in a full-screen
//! dialog. Only the shell process (system UI) offers it. `AskAdmin(app_id, app_name, command)`
//! asks before a command runs as root for the ordinary user (`sudo` in Terminal; enzimos-phoned's
//! admin.rs): shown with the command, asked every time.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use iced::Subscription;
use iced::futures::SinkExt;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentRequest {
    pub id: u32,
    /// The app's executable (what the answer is remembered for)
    pub app_id: String,
    /// Name the service could work out (the shell may know a better one)
    pub app_name: String,
    /// settings, camera, location, messages, contacts, calls, notifications; "admin" for a
    /// command run as root
    pub category: String,
    /// The administrator command, as the user reads it
    pub command: Option<String>,
    /// A desktop portal's question (category "portal"), in its own words
    pub portal: Option<PortalPrompt>,
}

/// What an Access portal request says (xdg-desktop-portal: camera, background, …)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalPrompt {
    pub title: String,
    pub body: String,
    pub grant: String,
    pub deny: String,
}

static PENDING: Mutex<Option<HashMap<u32, oneshot::Sender<String>>>> = Mutex::new(None);
/// Where prompts go to the shell's UI (set once the Consent service runs)
static PROMPTS: std::sync::OnceLock<mpsc::UnboundedSender<ConsentRequest>> = std::sync::OnceLock::new();
static NEXT: AtomicU32 = AtomicU32::new(1);

/// The user answered request `id` ("allow" / "deny" / "later")
pub fn answer(id: u32, verdict: &str) {
    if let Ok(mut p) = PENDING.lock()
        && let Some(tx) = p.get_or_insert_with(HashMap::new).remove(&id)
    {
        let _ = tx.send(verdict.to_owned());
    }
}

struct ConsentServer {
    tx: mpsc::UnboundedSender<ConsentRequest>,
}

#[zbus::interface(name = "dev.enzim.Shell1.Consent")]
impl ConsentServer {
    async fn ask(&self, app_id: &str, app_name: &str, category: &str) -> String {
        // ("admin" only with its command, through AskAdmin; "portal" only from the portal)
        let category = if matches!(category, "admin" | "portal") { "" } else { category };
        queue(&self.tx, app_id, app_name, category, None, None).await
    }

    async fn ask_admin(&self, app_id: &str, app_name: &str, command: &str) -> String {
        queue(&self.tx, app_id, app_name, "admin", Some(command.to_owned()), None).await
    }
}

/// A desktop portal's Access question (portal.rs): "allow" | "deny" | "later"
pub async fn ask_portal(app_id: &str, title: &str, body: &str, grant: &str, deny: &str) -> String {
    let Some(tx) = PROMPTS.get() else { return "later".into() };
    let prompt = PortalPrompt { title: title.to_owned(), body: body.to_owned(), grant: grant.to_owned(), deny: deny.to_owned() };
    queue(tx, app_id, app_id, "portal", None, Some(prompt)).await
}

async fn queue(
    tx_ui: &mpsc::UnboundedSender<ConsentRequest>,
    app_id: &str,
    app_name: &str,
    category: &str,
    command: Option<String>,
    portal: Option<PortalPrompt>,
) -> String {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    if let Ok(mut p) = PENDING.lock() {
        p.get_or_insert_with(HashMap::new).insert(id, tx);
    }
    let req = ConsentRequest {
        id,
        app_id: app_id.to_owned(),
        app_name: app_name.to_owned(),
        category: category.to_owned(),
        command,
        portal,
    };
    if tx_ui.send(req).is_err() {
        return "later".into();
    }
    // Unanswered for a while (phone put away): not now, ask again next time
    match tokio::time::timeout(std::time::Duration::from_secs(120), rx).await {
        Ok(Ok(v)) => v,
        _ => {
            if let Ok(mut p) = PENDING.lock() {
                p.get_or_insert_with(HashMap::new).remove(&id);
            }
            "later".into()
        }
    }
}

/// The prompts, as they come in (the shell shows them one by one)
pub fn requests() -> Subscription<ConsentRequest> {
    Subscription::run(|| {
        iced::stream::channel(8, |mut out: iced::futures::channel::mpsc::Sender<ConsentRequest>| async move {
            crate::notifications::ensure_session_dbus();
            let (tx, mut rx) = mpsc::unbounded_channel();
            let _ = PROMPTS.set(tx.clone());
            let _conn = loop {
                let built = match zbus::connection::Builder::session() {
                    Ok(b) => match b.name("dev.enzim.Shell1").and_then(|b| b.serve_at("/dev/enzim/Shell1", ConsentServer { tx: tx.clone() })) {
                        Ok(b) => b.build().await.ok(),
                        Err(_) => None,
                    },
                    Err(_) => None,
                };
                if let Some(c) = built {
                    break c;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            };
            while let Some(req) = rx.recv().await {
                if out.send(req).await.is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await;
        })
    })
}

/// What the dialog says the app wants
pub fn describe(category: &str) -> (&'static str, &'static str, &'static str) {
    // (icon, title end, detail)
    match category {
        "settings" => ("sliders-horizontal", "change system settings", "Wi-Fi, Bluetooth, mobile data, brightness, volume, sound mode and screen timeout"),
        "camera" => ("camera", "use the camera", "Take photos and video"),
        "microphone" => ("mic", "use the microphone", "Record sound, while the app is open or recording"),
        "location" => ("map-pin", "use your location", "Where this phone is, while the app is open"),
        "messages" => ("message-square", "use your messages", "Read and send texts and picture messages"),
        "contacts" => ("users", "use your contacts", "Read and change your address book"),
        "calls" => ("phone", "make and manage calls", "Place calls, see call history, control calls in progress"),
        "notifications" => ("bell", "see your notifications", "Read and dismiss notifications from Android apps"),
        "calendar" => ("calendar", "use your calendars", "Read and change the phone's calendars and their events"),
        "admin" => ("shield", "run this as administrator", "With full control of the phone's Linux system. Only allow a command you just typed or expected."),
        _ => ("shield", "access your phone", ""),
    }
}

/// Label for Settings
pub fn category_label(category: &str) -> &'static str {
    match category {
        "settings" => "Change system settings",
        "camera" => "Camera",
        "microphone" => "Microphone",
        "location" => "Location",
        "messages" => "Messages",
        "contacts" => "Contacts",
        "calls" => "Phone calls",
        "notifications" => "Notifications",
        "calendar" => "Calendars",
        _ => "Phone access",
    }
}

use crate::*;
use iced::widget::{Space, column, container, row, text};

impl PhoneShell {
    /// The installed app an executable belongs to (by its Exec line)
    pub(crate) fn app_for_exe(&self, app_id: &str) -> Option<&DesktopApp> {
        let exe = app_id.split(' ').next().unwrap_or(app_id);
        let base = exe.rsplit('/').next().unwrap_or(exe);
        if base.is_empty() {
            return None;
        }
        self.all_apps.iter().find(|a| {
            let first = a.program();
            first == exe || first.rsplit('/').next() == Some(base)
        })
    }

    /// Full-screen permission prompt (in front of everything, like iOS / Android)
    pub(crate) fn view_consent(&self) -> Element<'_, Message> {
        let p = self.palette();
        let Some(req) = self.consent_queue.first() else {
            return Space::new().into();
        };
        let app = self.app_for_exe(&req.app_id);
        let name = app.map(|a| a.name.clone()).unwrap_or_else(|| req.app_name.clone());
        let (icon, wants, detail) = describe(&req.category);
        let badge: Element<'_, Message> = match app {
            Some(a) => self.render_app_badge(a, 64.0, false),
            None => container(enz_icon(icon).size(30.0).tint(Color::WHITE).into_element())
                .width(Length::Fixed(64.0))
                .height(Length::Fixed(64.0))
                .center_x(Length::Fixed(64.0))
                .center_y(Length::Fixed(64.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.accent)),
                    border: Border { radius: 18.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into(),
        };
        let id = req.id;
        let title = container(
            text(format!("Allow {name} to {wants}?")).size(21.0).color(p.text).align_x(iced::alignment::Horizontal::Center),
        )
        .center_x(Length::Fill);
        let what = container(text(detail).size(14.0).color(p.text_muted).align_x(iced::alignment::Horizontal::Center))
            .center_x(Length::Fill);
        let card_body = if let Some(prompt) = req.portal.as_ref() {
            // a desktop portal's question (an app wants the camera, to run in the background…):
            // its own words and buttons, answered for this once
            let heading = if prompt.title.trim().is_empty() { format!("Allow {name}?") } else { prompt.title.clone() };
            column![
                container(badge).center_x(Length::Fill),
                container(text(heading).size(21.0).color(p.text).align_x(iced::alignment::Horizontal::Center))
                    .center_x(Length::Fill),
                container(
                    text(prompt.body.clone()).size(14.0).color(p.text_muted).align_x(iced::alignment::Horizontal::Center),
                )
                .center_x(Length::Fill),
                Space::new().height(Length::Fixed(6.0)),
                self.st_button(Some("check"), &prompt.grant, StTone::Accent, Message::ConsentAnswer(id, "allow")),
                self.st_button(Some("x"), &prompt.deny, StTone::Normal, Message::ConsentAnswer(id, "deny")),
            ]
            .spacing(12)
        } else if let Some(command) = req.command.as_ref().filter(|_| req.category == "admin") {
            // an administrator command: the command itself, asked every time
            column![
                container(badge).center_x(Length::Fill),
                title,
                container(text(command.clone()).size(15.0).color(p.text).font(iced::Font::MONOSPACE))
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(p.surface)),
                        border: Border { radius: 12.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                what,
                Space::new().height(Length::Fixed(6.0)),
                self.st_button(Some("shield"), "Run as administrator", StTone::Accent, Message::ConsentAnswer(id, "allow")),
                self.st_button(Some("x"), "Cancel", StTone::Normal, Message::ConsentAnswer(id, "deny")),
                container(
                    text("Asked every time. Nothing is remembered.")
                        .size(12.0)
                        .color(p.text_subtle)
                        .align_x(iced::alignment::Horizontal::Center),
                )
                .center_x(Length::Fill),
            ]
            .spacing(12)
        } else {
            column![
                container(badge).center_x(Length::Fill),
                title,
                what,
                container(
                    text(req.app_id.clone()).size(11.5).color(p.text_subtle).align_x(iced::alignment::Horizontal::Center),
                )
                .center_x(Length::Fill),
                Space::new().height(Length::Fixed(6.0)),
                self.st_button(Some("check"), "Allow", StTone::Accent, Message::ConsentAnswer(id, "allow")),
                self.st_button(Some("x"), "Don't allow", StTone::Normal, Message::ConsentAnswer(id, "deny")),
                container(
                    iced::widget::button(text("Not now").size(14.0).color(p.text_muted))
                        .on_press(Message::ConsentAnswer(id, "later"))
                        .padding([12, 24])
                        .style(|_, _| iced::widget::button::Style { background: None, ..Default::default() }),
                )
                .center_x(Length::Fill),
                container(
                    text("You can change this later in Settings → Security & Lockscreen.")
                        .size(12.0)
                        .color(p.text_subtle)
                        .align_x(iced::alignment::Horizontal::Center),
                )
                .center_x(Length::Fill),
            ]
            .spacing(12)
        };
        let card = container(card_body)
        .padding([26, 22])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            border: Border { radius: 28.0.into(), ..Default::default() },
            ..Default::default()
        });
        let scrim = Color { a: 0.55, ..Color::BLACK };
        iced::widget::stack![
            container(wallpapers::wallpaper_view(self.config.wallpaper_id)).width(Length::Fill).height(Length::Fill),
            container(row![card].padding([0, 18]))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(move |_| container::Style { background: Some(Background::Color(scrim)), ..Default::default() }),
        ]
        .into()
    }

    /// Settings → Security & Lockscreen → App permissions
    pub(crate) fn view_app_permissions(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        let mut col = column![self.st_section("App permissions")];
        if self.perms.is_empty() {
            return col
                .push(self.st_note("No app has asked yet. Apps ask the first time they want your messages, contacts, calls, location, camera, notifications or to change settings."))
                .spacing(8)
                .into();
        }
        let mut entries = self.perms.clone();
        entries.sort_by(|a, b| (a.app_name.to_lowercase(), &a.category).cmp(&(b.app_name.to_lowercase(), &b.category)));
        let mut rows = column![].spacing(2);
        for (i, e) in entries.into_iter().enumerate() {
            if i > 0 {
                rows = rows.push(self.st_divider());
            }
            let name = self.app_for_exe(&e.app_id).map(|a| a.name.clone()).unwrap_or(e.app_name.clone());
            let (icon, _, _) = describe(&e.category);
            let (app, cat) = (e.app_id.clone(), e.category.clone());
            rows = rows.push(
                enz_preferences_row(name)
                    .subtitle(format!("{} · {}", category_label(&e.category), if e.allowed { "allowed" } else { "not allowed" }))
                    .icon(icon)
                    .tokens(toks)
                    .switch(e.allowed, move |on| Message::PermSet(app.clone(), cat.clone(), on))
                    .into_element(),
            );
        }
        col = col
            .push(self.st_card(rows))
            .push(self.st_note("Turn one off and the app can't use it any more; turn it on to allow it again."));
        col.spacing(8).into()
    }
}
