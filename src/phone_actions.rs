//! The Phone app's actions (lists, dialer)

use super::*;

impl PhoneShell {
    /// The Phone app's list and copy actions
    pub(crate) fn update_phone_view(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::PhoneExpand(key) => {
                    self.phone_expanded = key;
                    Task::none()
                }
                Message::ContactQuery(q) => {
                    self.contact_query = q;
                    self.phone_expanded = None;
                    Task::none()
                }
                Message::RecentsMissedOnly(on) => {
                    self.recents_missed_only = on;
                    self.phone_expanded = None;
                    Task::none()
                }
                Message::CopyNumber(n) => {
                    self.phone_expanded = None;
                    self.status_toast = Some("Number copied".to_owned());
                    iced::clipboard::write(n).map(|_| Message::Noop)
                }
            _ => Task::none(),
        }
    }

    /// The dialer and contacts
    pub(crate) fn update_dialer(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::DialDigit(d) => {
                    if self.dial_number.len() < 20 {
                        self.dial_number.push_str(d);
                    }
                    Task::none()
                }
                Message::DialBackspace => {
                    self.dial_number.pop();
                    Task::none()
                }
                Message::PeopleLoaded(contacts, log) => {
                    self.contacts = contacts;
                    self.call_log = log;
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
