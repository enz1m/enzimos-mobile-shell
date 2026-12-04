//! Locked apps (iOS's Require Face ID, Android's app lock): an app chosen in Settings → Security
//! opens only after the phone's PIN or fingerprint, through the lock screen's own pad (unlocked:
//! it opens). Unlocked, it stays open to the person until the phone locks again.

use super::*;
use iced::widget::column;

impl PhoneShell {
    /// Launching `id` must wait for the PIN first (it opens after)
    pub(crate) fn app_lock_gate(&mut self, id: &str) -> Option<Task<Message>> {
        if !self.config.locked_apps.iter().any(|a| a == id)
            || self.apps_unlocked.contains(id)
            || self.config.lock_pin_hash.is_none()
            || settings_app::settings_mode()
        {
            return None;
        }
        let lock = self.activate_lockscreen(true);
        self.lock_pending_open = Some(Message::AppUnlocked(id.to_owned()));
        let pad = self.update(Message::ShowLockPad);
        Some(Task::batch([lock, pad]))
    }

    /// Settings → Security → Locked apps
    pub(crate) fn view_locked_apps(&self) -> Element<'_, Message> {
        let p = self.palette();
        let row_toks = mobile_pref_row_tokens();
        if self.config.lock_pin_hash.is_none() {
            return self.st_note("Set a PIN above first: a locked app asks for it (or your fingerprint) before it opens.");
        }
        let mut apps: Vec<&DesktopApp> = self.all_apps.iter().filter(|a| a.id != "builtin:settings").collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        let mut col = column![].spacing(2);
        for (i, a) in apps.into_iter().enumerate() {
            if i > 0 {
                col = col.push(self.st_divider());
            }
            let on = self.config.locked_apps.iter().any(|x| *x == a.id);
            let id = a.id.clone();
            col = col.push(enz_preferences_row(a.name.clone()).tokens(row_toks).switch(on, move |v| Message::LockApp(id.clone(), v)).into_element());
        }
        column![
            text("A locked app asks for your PIN or fingerprint before it opens.").size(12.5).color(p.text_muted),
            enz_preferences_group(col).bordered(true).into_element(),
        ]
        .spacing(6)
        .into()
    }
}
