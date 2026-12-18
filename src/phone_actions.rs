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
                    // (through the compositor: a Wayland copy needs keyboard focus, which the
                    // shell's windows don't always hold)
                    bridge::send_command(&BridgeCommand::SetClipboard { text: n });
                    Task::none()
                }
                Message::CallBackInApp(package, number, name) => {
                    // the phone service finds the contact's call entry in the app (else the app
                    // just opens) and has its frame open here
                    self.phone_expanded = None;
                    Task::perform(
                        async move {
                            let Ok(conn) = zbus::Connection::session().await else { return false };
                            conn.call_method(
                                Some("dev.enzim.Phone1"),
                                "/dev/enzim/Phone1",
                                Some("dev.enzim.Phone1.AndroidApps"),
                                "CallBack",
                                &(package.as_str(), number.as_str(), name.as_str()),
                            )
                            .await
                            .ok()
                            .and_then(|r| r.body().deserialize::<bool>().ok())
                            .unwrap_or(false)
                        },
                        |ok| if ok { Message::Noop } else { Message::Toast("The app isn't installed".to_owned()) },
                    )
                }
                Message::Toast(t) => {
                    self.status_toast = Some(t);
                    Task::none()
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
