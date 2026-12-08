//! Phone numbers: the same number in its different spellings, and the contact it belongs to

use super::*;

impl PhoneShell {
    pub(crate) fn contact_name(&self, number: &str) -> Option<String> {
        let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
        let n = digits(number);
        if n.len() < 5 {
            return None;
        }
        self.contacts
            .iter()
            .find(|c| {
                let d = digits(&c.number);
                !d.is_empty() && (d.ends_with(&n[n.len().saturating_sub(8)..]) || n.ends_with(&d))
            })
            .map(|c| c.name.clone())
    }

    /// Who the newest card of an Android texting app (`app`, lower case) is from: a contact's
    /// number, or the number it shows
    pub(crate) fn texter_of(&self, app: &str) -> Option<String> {
        let n = self
            .hw
            .notifications
            .iter()
            .filter(|n| n.app.trim().to_lowercase() == app || n.app_label.trim().to_lowercase() == app)
            .max_by_key(|n| n.when)?;
        let title = n.title.trim();
        if let Some(c) = self.contacts.iter().find(|c| c.name == title) {
            return Some(c.number.clone());
        }
        (title.chars().filter(char::is_ascii_digit).count() >= 5).then(|| title.to_owned())
    }

    /// Texts with `number` (none: the texting app's list) in Chats, the texting app
    pub(crate) fn open_texts(&mut self, number: Option<&str>) -> Task<Message> {
        let Some(chats) = self.chats_app_id() else {
            self.status_toast = Some("Install Chats to send texts".to_owned());
            return Task::none();
        };
        let number: String = number.unwrap_or("").chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
        if number.is_empty() {
            return self.launch_by_id(&chats);
        }
        // (a running Chats gets the link from the launch: it opens that conversation)
        self.update(Message::OpenFromAndroid(format!("sms:{number}"), Some(chats)))
    }
}

/// The same phone number in different spellings: "0899529202", "+353899529202", "089 952 9202"
/// (Android stores whatever the network / sender used). Compares the last 9 digits; a sender name
/// ("Sky") only matches itself.
pub(crate) fn same_number(a: &str, b: &str) -> bool {
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let (da, db) = (digits(a), digits(b));
    if da.len() < 7 || db.len() < 7 {
        return a.trim() == b.trim();
    }
    let tail = |d: &String| d[d.len().saturating_sub(9)..].to_owned();
    tail(&da) == tail(&db)
}

#[cfg(test)]
mod tests {
    use super::same_number;

    #[test]
    fn spellings() {
        assert!(same_number("0851234567", "+353851234567"));
        assert!(same_number("085 123 4567", "+353 85 123 4567"));
        assert!(!same_number("0851234567", "+353857654321"));
        assert!(same_number("Sky", "Sky"));
        assert!(!same_number("Sky", "Vodafone"));
    }
}
