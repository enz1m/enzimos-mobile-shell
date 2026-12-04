//! App permission prompts: asking, answering, the stored permissions

use super::*;

impl PhoneShell {
    /// App permission prompts (consent) and the stored answers
    pub(crate) fn update_permissions(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ConsentAsk(req) => {
                    // locked / in a call: not now (the app may ask again later)
                    if self.locked || self.hw.call_state != "idle" {
                        consent::answer(req.id, "later");
                        return Task::none();
                    }
                    if self.consent_queue.is_empty() {
                        self.consent_return_to = self.hw.windows.iter().find(|w| w.active && !w.ghost).map(|w| w.id);
                        if self.consent_return_to.is_some() {
                            // the prompt is the system's: in front of the app that asked
                            bridge::send_command(&BridgeCommand::WmHome);
                        }
                    }
                    self.consent_queue.push(req);
                    let t1 = self.close_shade_window();
                    let t2 = self.close_drawer();
                    Task::batch([t1, t2])
                }
                Message::ConsentAnswer(id, verdict) => {
                    consent::answer(id, verdict);
                    self.consent_queue.retain(|r| r.id != id);
                    if self.consent_queue.is_empty()
                        && let Some(w) = self.consent_return_to.take()
                        && self.hw.windows.iter().any(|x| x.id == w && !x.ghost)
                    {
                        bridge::send_command(&BridgeCommand::WmFocus { id: w });
                    }
                    Task::none()
                }
                Message::PermsLoaded(list) => {
                    self.perms = list;
                    Task::none()
                }
                Message::PermSet(app, cat, allowed) => {
                    if let Some(e) = self.perms.iter_mut().find(|e| e.app_id == app && e.category == cat) {
                        e.allowed = allowed;
                    }
                    Task::perform(phone_api::set_permission(app, cat, allowed), |_| Message::Noop)
                }
                Message::PermForget(app, cat) => {
                    self.perms.retain(|e| !(e.app_id == app && e.category == cat));
                    Task::perform(phone_api::forget_permission(app, cat), |_| Message::Noop)
                }
            _ => Task::none(),
        }
    }

    /// The desktop portal's requests for the UI (portal.rs)
    pub(crate) fn update_portal(&mut self, note: portal::PortalNote) -> Task<Message> {
        match note {
            portal::PortalNote::ChooserStarted => {
                // the chooser opens over the app that asked: back to it afterwards
                self.chooser_return_to = self.hw.windows.iter().find(|w| w.active && !w.ghost).map(|w| w.id);
                self.tell_portal_appearance();
                Task::none()
            }
            portal::PortalNote::ChooserDone => {
                if let Some(w) = self.chooser_return_to.take()
                    && self.hw.windows.iter().any(|x| x.id == w && !x.ghost)
                {
                    self.lifecycle.thaw_window(w, &self.hw.windows);
                    bridge::send_command(&BridgeCommand::WmFocus { id: w });
                }
                Task::none()
            }
            portal::PortalNote::Share(files, text) => {
                let shared = if files.is_empty() {
                    crate::share_sheet::Shared::text(text)
                } else {
                    crate::share_sheet::Shared { text, ..crate::share_sheet::Shared::files(files) }
                };
                self.update(Message::Share(crate::share_sheet::ShareMsg::Open(shared)))
            }
            portal::PortalNote::OpenUri(uri) => {
                // calls and texts: the shell's Phone keypad (never a call by itself) and Messages
                let lower = uri.to_ascii_lowercase();
                let number = |rest: &str| -> String {
                    rest.split(['?', ';']).next().unwrap_or_default().chars().filter(|c| c.is_ascii_digit() || matches!(c, '+' | '*' | '#')).take(32).collect()
                };
                if let Some(rest) = lower.strip_prefix("tel:") {
                    let n = number(rest);
                    let req = if n.is_empty() { "keypad".to_owned() } else { format!("dial:{n}") };
                    return self.launch_builtin_app(settings_app::AppKind::Phone, Some(req));
                }
                if let Some(rest) = lower.strip_prefix("smsto:").or_else(|| lower.strip_prefix("sms:")) {
                    let n = number(rest);
                    if let Some(chats) = self.chats_app_id() {
                        return self.launch_by_id(&chats);
                    }
                    let req = if n.is_empty() { "new".to_owned() } else { format!("thread:{n}") };
                    return self.launch_builtin_app(settings_app::AppKind::Messages, Some(req));
                }
                if !crate::web_downloads::android_target_allowed(&uri, false) {
                    return Task::none();
                }
                Task::perform(
                    async move {
                        let t = uri.clone();
                        let app = tokio::task::spawn_blocking(move || crate::web_downloads::android_target_app(&t, false))
                            .await
                            .ok()
                            .flatten();
                        (uri, app)
                    },
                    |(uri, app)| Message::OpenFromAndroid(uri, app),
                )
            }
        }
    }

    /// Light / dark and the accent, for apps following the Settings portal
    pub(crate) fn tell_portal_appearance(&self) {
        let a = self.palette().accent;
        portal::set_appearance(self.is_dark(), (a.r as f64, a.g as f64, a.b as f64));
    }
}
