//! App badges: how many notifications each app has, and which ones were seen

use super::*;

impl PhoneShell {
    pub(crate) fn total_notification_count(&self) -> usize {
        let android_visible = self
            .hw
            .notifications
            .iter()
            .filter(|n| {
                let key = n.shell_key();
                !self.dismissed_android_notifs.contains(&key)
            })
            .count();
        self.linux_notifications.len() + android_visible
    }

    /// What the lock screen shows (notif_prefs.rs: not silent ones, muted apps or apps kept off
    /// it), for its bell: hidden ones there aren't counted
    pub(crate) fn lock_notification_count(&self) -> usize {
        let linux = self.linux_notifications.iter().filter(|n| self.notif_on_lock_linux(n)).count();
        let android = self
            .hw
            .notifications
            .iter()
            .filter(|n| self.notif_on_lock_android(n) && !self.dismissed_android_notifs.contains(&n.shell_key()))
            .count();
        linux + android
    }

    /// The app (id) whose icon a Linux notification's badge goes on
    pub(crate) fn badge_app_linux(&self, n: &notifications::LinuxNotification) -> Option<String> {
        if n.id >= screenshot::SHELL_NOTIF_BASE {
            return None; // the shell's own (screenshots, downloads, shortcut prompts)
        }
        if n.id >= notifications::BROWSER_NOTIF_BASE {
            // websites' notifications come from the browser (their app name is the site)
            return self.find_app("org.enzim.Browser.desktop").map(|a| a.id.clone());
        }
        if let Some(e) = n.desktop_entry.as_deref() {
            let want = format!("{e}.desktop").to_lowercase();
            if let Some(a) = self.all_apps.iter().find(|a| a.id.to_lowercase() == want) {
                return Some(a.id.clone());
            }
        }
        self.app_for_notification(&n.app_name)
            .or_else(|| self.find_app_for_window(&n.app_name, &n.app_name))
            .map(|a| a.id.clone())
    }

    /// The app (id) whose icon an Android notification's badge goes on: by package (in its key),
    /// Android's phone / SMS ones on our Phone / Messages, else by label
    pub(crate) fn badge_app_android(&self, n: &bridge::NotificationItem) -> Option<String> {
        let pkg = n.key.split('|').nth(1).unwrap_or("");
        if !pkg.is_empty() {
            if let Some(a) = self
                .all_apps
                .iter()
                .find(|a| a.id.starts_with(desktop_apps::ANDROID_PREFIX) && a.icon_name == pkg)
            {
                return Some(a.id.clone());
            }
        }
        let label = n.app.trim().to_lowercase();
        if label == "phone" || label == "phone calls" || label.contains("dialer") || pkg.contains("dialer") {
            return Some("builtin:phone".to_owned());
        }
        if label.contains("messag") || label.contains("mms") || label == "sms" {
            return Some("builtin:messages".to_owned());
        }
        self.app_for_notification(&n.app).map(|a| a.id.clone())
    }

    /// Opening an app clears its badge (until something new comes in)
    pub(crate) fn mark_badge_seen(&mut self, id: &str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.badge_seen.insert(id.to_owned(), now);
        if id == "builtin:messages" {
            if let Some(chats) = self.chats_app_id() {
                self.badge_seen.insert(chats, now);
            }
        } else if Some(id.to_owned()) == self.chats_app_id() {
            self.badge_seen.insert("builtin:messages".to_owned(), now);
        }
    }
}
