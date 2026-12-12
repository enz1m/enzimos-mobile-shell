//! Android's side of the phone's one PIN: whether Android has a PIN (`EnzUnlockRoot status`, root)
//! and its answers to the PIN pad's set / change / remove (`pin_sync`) and to a PIN Fingerprints
//! sets for enrolling. The compositor's root helper asks Android; PINs go to it on stdin, and
//! Android checks them (with its own throttling).

use super::*;

#[derive(Debug, Clone)]
pub enum AlMsg {
    /// The helper's answer (`android_lock:<line>`): status <kind> | ok | wrongpin <ms> | notpin | err …
    Answer(String),
}

#[derive(Debug, Clone, Default)]
pub struct AlState {
    /// none | pin | pattern | password; None until Android has said
    pub kind: Option<String>,
}

pub(crate) fn status_task() {
    bridge::send_command(&BridgeCommand::AndroidLockStatus);
}

impl PhoneShell {
    pub(crate) fn update_android_lock(&mut self, msg: AlMsg) -> Task<Message> {
        let AlMsg::Answer(answer) = msg;
        let (kind, arg) = answer.split_once(' ').unwrap_or((answer.as_str(), ""));
        // Security → PIN waiting for Android (`pin_sync`)
        if self.pin_pad_answer(false, kind) {
            return Task::none();
        }
        // a PIN Fingerprints set for enrolling: enrolling goes on (or stops) with the answer
        if self.fp.pin_for_enroll.is_some() && kind != "status" {
            let ok = kind == "ok";
            if ok {
                self.android_lock.kind = Some("pin".to_owned());
            }
            return self.android_pin_set(ok);
        }
        match kind {
            "status" => {
                self.android_lock.kind = Some(arg.trim().to_owned());
                // Security → PIN chose its steps before Android said: it has a PIN, so it's that
                // one to enter (`pin_sync`)
                if arg.trim() == "pin" {
                    self.android_pin_known();
                }
            }
            "notpin" | "notnone" => status_task(),
            _ => log::warn!("android lock: {answer}"),
        }
        Task::none()
    }
}
