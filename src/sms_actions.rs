//! A contact's Message / Call and placing a call (the texts themselves are in Chats)

use super::*;

impl PhoneShell {
    /// A contact's Message / Call, placing a call
    pub(crate) fn update_sms(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ContactTap(num, message) => {
                    use settings_app::AppKind;
                    let kind = settings_app::app_kind();
                    if message {
                        // the conversation, in Chats
                        self.open_texts(Some(&num))
                    } else if kind != Some(AppKind::Phone) {
                        // straight to the call (the shell's call screen comes up)
                        self.update(Message::PlaceCall(num))
                    } else {
                        let t = self.open_builtin_view(BuiltinView::Phone(PhoneTab::Keypad));
                        self.dial_number = num.clone();
                        Task::batch([t, self.update(Message::PlaceCall(num))])
                    }
                }
                Message::PlaceCall(num) => {
                    if !num.trim().is_empty() {
                        // From the SIM picked on the keypad (two SIMs), else Android's default
                        let sub_id = self.call_sim.filter(|_| self.enabled_sims().len() > 1);
                        self.status_toast = Some(format!("Calling {num}…"));
                        return Task::perform(phone_api::dial(num, sub_id), |_| Message::Noop);
                    }
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
