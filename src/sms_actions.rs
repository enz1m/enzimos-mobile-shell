//! Messages (SMS) actions: loading, composing, sending, threads

use super::*;

impl PhoneShell {
    /// Messages: SIMs, contacts, sending, threads
    pub(crate) fn update_sms(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::SmsLoaded(list) => {
                    let mut mark_task = Task::none();
                    // keep a just-sent text shown until the provider has it
                    let pending: Vec<bridge::SmsEntry> = self
                        .sms_list
                        .iter()
                        .filter(|m| m.date == "now" && !list.iter().any(|n| !n.incoming && messages_view::same_number(&n.address, &m.address) && n.body == m.body))
                        .cloned()
                        .collect();
                    // a text arriving in the open conversation is read right away
                    if let Some(ref t) = self.sms_thread {
                        let new_in = list.iter().any(|n| {
                            n.incoming
                                && messages_view::same_number(&n.address, t)
                                && !self.sms_list.iter().any(|o| o == n)
                        });
                        let mark = new_in.then(|| Task::perform(phone_api::mark_read(t.clone()), |_| Message::Noop));
                        if let Some(m) = mark {
                            mark_task = m;
                        }
                    }
                    self.sms_list = list;
                    if pending.is_empty() && self.status_toast.as_deref() == Some("Sending…") {
                        self.status_toast = Some("Sent".to_owned());
                    }
                    for m in pending.into_iter().rev() {
                        self.sms_list.insert(0, m);
                    }
                    mark_task
                }
                Message::SimsLoaded(list) => {
                    if self.sms_sim.is_none() {
                        self.sms_sim = list.iter().find(|s| s.default_sms).or(list.first()).map(|s| s.sub_id);
                    }
                    self.sims = list;
                    Task::none()
                }
                Message::CycleSmsSim => {
                    if !self.sims.is_empty() {
                        let i = self.sims.iter().position(|s| Some(s.sub_id) == self.sms_sim).map(|i| i + 1).unwrap_or(0);
                        self.sms_sim = Some(self.sims[i % self.sims.len()].sub_id);
                    }
                    Task::none()
                }
                Message::ContactTap(num, message) => {
                    use settings_app::AppKind;
                    let kind = settings_app::app_kind();
                    if message && kind != Some(AppKind::Messages) {
                        // the conversation, in the Messages app
                        self.launch_builtin_app(AppKind::Messages, Some(format!("thread:{num}")))
                    } else if !message && kind != Some(AppKind::Phone) {
                        // straight to the call (the shell's call screen comes up)
                        self.update(Message::PlaceCall(num))
                    } else if message {
                        let t = self.open_builtin_view(BuiltinView::Messages);
                        self.sms_to = num.clone();
                        self.sms_thread = Some(num);
                        self.sms_new = false;
                        t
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
                Message::SmsToChanged(s) => {
                    self.sms_to = s;
                    Task::none()
                }
                Message::SmsBodyChanged(s) => {
                    self.sms_body = s;
                    Task::none()
                }
                Message::SendSmsNow => {
                    if !self.sms_to.trim().is_empty() && !self.sms_body.trim().is_empty() {
                        let send = Task::perform(
                            phone_api::send_message(self.sms_to.clone(), self.sms_body.clone(), self.sms_sim),
                            |_| Message::Noop,
                        );
                        self.status_toast = Some("Sending…".to_owned());
                        // Show it in the thread right away; the provider refresh confirms it
                        self.sms_list.insert(
                            0,
                            bridge::SmsEntry {
                                address: self.sms_to.clone(),
                                body: self.sms_body.clone(),
                                date: "now".into(),
                                incoming: false,
                            },
                        );
                        self.sms_thread = Some(self.sms_to.clone());
                        self.sms_new = false;
                        self.sms_body.clear();
                        // the list reloads on the service's Changed signal once Android stored it;
                        // a late refresh is the safety net
                        return Task::batch([
                            send,
                            Task::perform(
                                async { tokio::time::sleep(Duration::from_millis(2500)).await },
                                |_| Message::AppRequest("refresh".into()),
                            ),
                        ]);
                    }
                    Task::none()
                }
                Message::OpenSmsThread(addr) => {
                    self.sms_to = addr.clone();
                    self.sms_thread = Some(addr.clone());
                    self.sms_new = false;
                    self.status_toast = None;
                    self.sms_later_picker = false;
                    // (its scheduled texts too)
                    let later = self.update_sms_later(crate::sms_later::LaterMsg::Load);
                    Task::batch([Task::perform(phone_api::mark_read(addr), |_| Message::Noop), later])
                }
                Message::NewSms => {
                    self.sms_new = true;
                    self.sms_thread = None;
                    self.sms_to.clear();
                    self.sms_body.clear();
                    Task::none()
                }
                Message::CloseSmsThread => {
                    self.sms_thread = None;
                    self.sms_new = false;
                    self.status_toast = None;
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
