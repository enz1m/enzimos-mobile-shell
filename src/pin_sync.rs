//! One PIN: the Lock Screen's and Android's are the same. Setting it anywhere (Security → PIN,
//! Security → Android screen lock, Fingerprints → Add) sets both; removing it anywhere asks for it
//! and removes both. The shell keeps only a hash (and the length) to check it on the Lock Screen;
//! Android checks its own (and wants it after a restart, to unlock the phone's storage).
//!
//! Android acts through the Android app's lock helper (`SetAndroidPin`, `ClearAndroidPin`,
//! `UnlockAndroid`: a check that works at any time); its answers come back as `android_lock:` /
//! `android_unlock:` lines, and a PIN-pad step here waits for them (`PinWait`).

use super::*;

/// What the Security page's PIN pad asks for
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinStage {
    /// A new PIN (`old`: the current one, when changing: Android changes it in place, which keeps
    /// the fingerprints)
    New { old: Option<String> },
    /// It again (the first entry)
    Confirm { first: String, old: Option<String> },
    /// The current PIN, before changing (`change`) or removing it
    Current { change: bool },
    /// Android has a PIN and the Lock Screen none: Android's, which becomes the Lock Screen's
    Adopt,
}

/// Android's answer awaited for
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinWait {
    /// a new PIN set in Android: then the shell keeps (hash, length)
    Set(String, u8),
    /// Android's PIN removed
    Cleared,
    /// Android's PIN changed in place (then the shell keeps (hash, length))
    Changed(String, u8),
    /// Android's PIN checked: then it's the Lock Screen's too
    Adopt(String, u8),
}

/// The Lock Screen's PIN length (`lock_pin_len`; 0 from before: 4)
pub(crate) fn pin_len(c: &desktop_apps::ShellConfig) -> usize {
    if c.lock_pin_len == 0 { 4 } else { c.lock_pin_len as usize }
}

impl PhoneShell {
    /// Android has a PIN (as last heard)
    fn android_has_pin(&self) -> bool {
        self.android_lock.kind.as_deref() == Some("pin")
    }

    pub(crate) fn keep_pin(&mut self, hash: String, len: u8) {
        self.config.lock_pin_hash = Some(hash);
        self.config.lock_pin_len = len;
        self.config.lockscreen_enabled = true;
        desktop_apps::save_config(&self.config);
    }

    pub(crate) fn forget_pin(&mut self) {
        self.config.lock_pin_hash = None;
        self.config.lock_pin_len = 0;
        desktop_apps::save_config(&self.config);
    }

    fn pin_pad_done(&mut self) {
        self.pin_setup_mode = false;
        self.pin_stage = PinStage::New { old: None };
        self.pin_wait = None;
        self.pin_setup_first = None;
        self.pin_setup_draft.clear();
        self.pin_setup_error = None;
    }

    fn pin_pad_error(&mut self, e: &str) {
        self.pin_setup_draft.clear();
        self.pin_setup_error = Some(e.to_owned());
        bridge::send_command(&BridgeCommand::Haptic { ms: 45 });
    }

    /// Security → PIN: set / change (`remove` false) or remove
    pub(crate) fn begin_pin_pad(&mut self, remove: bool) {
        self.pin_setup_mode = true;
        self.pin_wait = None;
        self.pin_setup_first = None;
        self.pin_setup_draft.clear();
        self.pin_setup_error = None;
        self.pin_stage = if self.config.lock_pin_hash.is_some() {
            PinStage::Current { change: !remove }
        } else if self.android_has_pin() {
            // the two had drifted apart: Android's is the one
            PinStage::Adopt
        } else {
            PinStage::New { old: None }
        };
        // what Android has now (the steps above go by it)
        android_lock_view::status_task();
    }

    /// Android said it has a PIN: a pad still at its first step for a new one (the Lock Screen
    /// has none) asks for Android's instead
    pub(crate) fn android_pin_known(&mut self) {
        if self.pin_setup_mode
            && self.pin_wait.is_none()
            && self.config.lock_pin_hash.is_none()
            && matches!(self.pin_stage, PinStage::New { old: None } | PinStage::Confirm { old: None, .. })
        {
            self.pin_stage = PinStage::Adopt;
            self.pin_setup_draft.clear();
            self.pin_setup_error = None;
        }
    }

    /// The pad's Next / Save
    pub(crate) fn submit_pin_pad(&mut self) {
        let pin = self.pin_setup_draft.clone();
        if pin.len() < 4 || self.pin_wait.is_some() {
            return;
        }
        let hash = desktop_apps::hash_pin(&pin);
        let len = pin.len() as u8;
        match self.pin_stage.clone() {
            PinStage::New { old } => {
                self.pin_stage = PinStage::Confirm { first: pin, old };
                self.pin_setup_draft.clear();
                self.pin_setup_error = None;
            }
            PinStage::Confirm { first, old } if first != pin => {
                self.pin_stage = PinStage::New { old };
                self.pin_pad_error("The PINs didn't match. Choose one again.");
            }
            PinStage::Confirm { old: Some(old), .. } if self.android_has_pin() => {
                // a change: Android puts the new PIN in place of the old (fingerprints stay)
                self.pin_wait = Some(PinWait::Changed(hash, len));
                self.pin_setup_error = None;
                bridge::send_command(&BridgeCommand::ChangeAndroidPin { old, new: pin });
            }
            PinStage::Confirm { .. } => {
                if self.android_has_pin() {
                    // (Android has one after all: it would refuse a second)
                    self.pin_stage = PinStage::Adopt;
                    self.pin_pad_error("Android already has a PIN: enter that one");
                    return;
                }
                self.pin_wait = Some(PinWait::Set(hash, len));
                self.pin_setup_error = None;
                bridge::send_command(&BridgeCommand::SetAndroidPin { pin });
            }
            PinStage::Current { change } => {
                if self.config.lock_pin_hash.as_ref().is_some_and(|h| *h != hash) {
                    self.pin_pad_error("Wrong PIN");
                    return;
                }
                if change {
                    // on to the new one (Android checks the current one again when it changes)
                    self.pin_stage = PinStage::New { old: Some(pin) };
                    self.pin_setup_draft.clear();
                    self.pin_setup_error = None;
                } else if self.android_has_pin() {
                    self.pin_wait = Some(PinWait::Cleared);
                    self.pin_setup_error = None;
                    bridge::send_command(&BridgeCommand::ClearAndroidPin { pin });
                } else {
                    self.pin_removed();
                }
            }
            PinStage::Adopt => {
                self.pin_wait = Some(PinWait::Adopt(hash, len));
                self.pin_setup_error = None;
                bridge::send_command(&BridgeCommand::UnlockAndroid { pin });
            }
        }
    }

    /// The PIN is gone from both
    fn pin_removed(&mut self) {
        self.forget_pin();
        self.android_lock.kind = Some("none".to_owned());
        self.pin_pad_done();
        bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
    }

    /// An `android_lock:` / `android_unlock:` answer the PIN pad waits for (`unlock`: the
    /// latter); false when it waits for none
    pub(crate) fn pin_pad_answer(&mut self, unlock: bool, kind: &str) -> bool {
        let Some(wait) = self.pin_wait.clone() else { return false };
        if kind == "status" {
            return false;
        }
        match (wait, unlock) {
            (PinWait::Adopt(hash, len), true) => {
                self.pin_wait = None;
                if kind == "ok" {
                    self.keep_pin(hash, len);
                    self.pin_pad_done();
                    bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                } else {
                    self.pin_pad_error(if kind == "wrongpin" { "That isn't Android's PIN" } else { "Android didn't answer. Try again." });
                }
                true
            }
            (PinWait::Changed(hash, len), false) => {
                self.pin_wait = None;
                match kind {
                    "ok" => {
                        self.keep_pin(hash, len);
                        self.pin_pad_done();
                        bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                    }
                    "wrongpin" => {
                        // the current PIN the Lock Screen took isn't Android's: from the start
                        self.pin_stage = PinStage::Current { change: true };
                        self.pin_pad_error("That current PIN isn't Android's. Enter Android's.");
                    }
                    "notpin" => {
                        // Android had none after all: it gets the new one
                        self.android_lock.kind = Some("none".to_owned());
                        self.pin_stage = PinStage::New { old: None };
                        self.pin_pad_error("Android had no PIN: choose the new one again");
                    }
                    _ => self.pin_pad_error("Android didn't change it. Try again."),
                }
                true
            }
            (PinWait::Set(hash, len), false) => {
                self.pin_wait = None;
                if kind == "ok" {
                    self.android_lock.kind = Some("pin".to_owned());
                    self.keep_pin(hash, len);
                    self.pin_pad_done();
                    bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                } else if kind == "notnone" {
                    // Android had a PIN after all: that one becomes the Lock Screen's
                    self.android_lock.kind = Some("pin".to_owned());
                    self.pin_stage = PinStage::Adopt;
                    self.pin_pad_error("Android already has a PIN: enter that one");
                } else {
                    self.pin_stage = PinStage::New { old: None };
                    self.pin_pad_error("Android didn't take the PIN. Try again.");
                }
                true
            }
            (PinWait::Cleared, false) => {
                self.pin_wait = None;
                match kind {
                    // (notpin: Android had none after all)
                    "ok" | "notpin" => self.pin_removed(),
                    "wrongpin" => self.pin_pad_error("Wrong PIN"),
                    _ => self.pin_pad_error("Android didn't remove it. Try again."),
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn length_of_older_pins_is_four() {
        let mut c = crate::desktop_apps::ShellConfig::default();
        assert_eq!(super::pin_len(&c), 4);
        c.lock_pin_len = 9;
        assert_eq!(super::pin_len(&c), 9);
    }
}
