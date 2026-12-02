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
}
