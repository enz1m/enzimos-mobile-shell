//! Active Linux cards only. Android supplies its own list, and optional notification
//! history has a separate lifetime. Only the shell process owns this file.
use crate::notifications::{self, LinuxNotification, NotifReply};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;
use tokio::sync::watch;

const LIMIT: usize = 24;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Snapshot {
    cards: Vec<LinuxNotification>,
    announced: String,
    next_id: u32,
    next_browser_id: u32,
    web_download_count: u32,
}

#[derive(Default)]
pub struct Active {
    cards: Vec<LinuxNotification>,
    dirty: bool,
    announced: String,
    writer: Option<watch::Sender<Option<Snapshot>>>,
}

impl std::ops::Deref for Active {
    type Target = [LinuxNotification];
    fn deref(&self) -> &Self::Target {
        &self.cards
    }
}

impl Active {
    pub fn load() -> (Self, String, u32) {
        if crate::settings_app::settings_mode() || notifications::demo_mode() {
            return Default::default();
        }
        Self::load_from(crate::paths::state_dir().join("notifications.json"))
    }

    fn load_from(path: std::path::PathBuf) -> (Self, String, u32) {
        let mut saved: Snapshot = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|e| {
                log::warn!("Cannot read active notifications: {e}");
                Snapshot::default()
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Snapshot::default(),
            Err(e) => {
                log::warn!("Cannot open active notifications: {e}");
                Snapshot::default()
            }
        };
        notifications::resume_ids(saved.next_id, saved.next_browser_id, &saved.cards);
        let before = saved.cards.len();
        let now = notifications::now_ms();
        saved.cards.retain(|n| !n.transient && !n.expired(now));
        saved.cards.truncate(LIMIT);
        for n in &mut saved.cards {
            n.restored = true;
        }
        let (tx, mut rx) = watch::channel::<Option<Snapshot>>(None);
        let writer = std::thread::Builder::new()
            .name("notification-store".into())
            .spawn(move || {
                while futures::executor::block_on(rx.changed()).is_ok() {
                    // Coalesce bursts, but keep saving during a continuous stream of replacements.
                    std::thread::sleep(Duration::from_millis(150));
                    let snapshot = rx.borrow_and_update().clone();
                    if let Some(snapshot) = snapshot
                        && let Err(e) = write(&path, &snapshot)
                    {
                        log::warn!("Cannot save active notifications: {e}");
                    }
                }
            });
        let active = Self {
            dirty: before != saved.cards.len(),
            cards: saved.cards,
            announced: saved.announced.clone(),
            writer: match writer {
                Ok(_) => Some(tx),
                Err(e) => {
                    log::warn!("Cannot start notification writer: {e}");
                    None
                }
            },
        };
        (active, saved.announced, saved.web_download_count)
    }

    pub fn post(&mut self, n: LinuxNotification) {
        self.cards.retain(|old| old.id != n.id);
        self.cards.insert(0, n);
        self.cards.truncate(LIMIT);
        self.dirty = true;
    }

    pub fn retain(&mut self, keep: impl FnMut(&LinuxNotification) -> bool) {
        let before = self.cards.len();
        self.cards.retain(keep);
        self.dirty |= before != self.cards.len();
    }

    pub fn reconnect(&mut self, bus: &str, names: &[String]) {
        for n in &mut self.cards {
            if n.sender
                .as_ref()
                .is_some_and(|(guid, name)| guid == bus && names.contains(name))
            {
                n.restored = false;
            }
        }
    }

    pub fn expire(&mut self) {
        let now = notifications::now_ms();
        self.retain(|n| {
            if n.expired(now) {
                notifications::reply(NotifReply::Closed(n.id, 1));
                return false;
            }
            true
        });
    }

    pub fn sync(&mut self, announced: &str, web_download_count: u32) {
        if !self.dirty && self.announced == announced {
            return;
        }
        self.dirty = false;
        self.announced = announced.to_owned();
        if let Some(tx) = &self.writer {
            let (next_id, next_browser_id) = notifications::next_ids();
            let _ = tx.send(Some(Snapshot {
                cards: self
                    .cards
                    .iter()
                    .filter(|n| !n.transient)
                    .cloned()
                    .collect(),
                announced: self.announced.clone(),
                next_id,
                next_browser_id,
                web_download_count,
            }));
        }
    }
}

fn write(path: &Path, snapshot: &Snapshot) -> io::Result<()> {
    use std::io::Write;
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension("tmp");
    // Discard a partial write left by an interrupted shell. Never open an existing file.
    let _ = fs::remove_file(&tmp);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(&serde_json::to_vec(snapshot)?)?;
    file.sync_all()?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: u32) -> LinuxNotification {
        LinuxNotification {
            id,
            ..Default::default()
        }
    }

    #[test]
    fn private_snapshot_restores_live_cards_and_advances_both_counters() {
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("active-notifications-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("notifications.json");
        let browser = notifications::BROWSER_NOTIF_BASE;
        let saved = Snapshot {
            cards: vec![
                LinuxNotification {
                    transient: true,
                    ..card(50)
                },
                LinuxNotification {
                    expires_ms: Some(1),
                    ..card(51)
                },
                LinuxNotification {
                    app_name: "Files".into(),
                    desktop_entry: Some("org.enzim.Files".into()),
                    category: Some("transfer.complete".into()),
                    actions: vec![("default".into(), "Open".into())],
                    ..card(42)
                },
                card(browser + 2),
                card(crate::system_view::UPDATE_NOTIF),
            ],
            announced: "package".into(),
            next_id: 55,
            ..Default::default()
        };
        write(&path, &Snapshot::default()).unwrap();
        write(&path, &saved).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert!(!path.with_extension("tmp").exists());
        let (active, signature, _) = Active::load_from(path.clone());
        assert_eq!(signature, "package");
        assert_eq!(active.len(), 3);
        assert!(active[0].restored);
        assert_eq!(active[0].actions, saved.cards[2].actions);
        assert_eq!(active[0].desktop_entry, saved.cards[2].desktop_entry);
        assert_eq!(active[0].category, saved.cards[2].category);
        assert!(active[2].actions_available());
        assert_eq!(notifications::next_ids(), (55, browser + 3));
        fs::write(&path, b"{").unwrap();
        assert!(Active::load_from(path.clone()).0.is_empty());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn replacement_and_removal_are_saved_without_transients() {
        let (tx, rx) = watch::channel(None);
        let mut active = Active {
            writer: Some(tx),
            ..Default::default()
        };
        for id in 1..=30 {
            active.post(card(id));
        }
        active.post(LinuxNotification {
            summary: "changed".into(),
            ..card(24)
        });
        assert_eq!(active.len(), LIMIT);
        assert_eq!(active[0].summary, "changed");
        assert_eq!(active.iter().filter(|n| n.id == 24).count(), 1);
        active.post(LinuxNotification {
            transient: true,
            ..card(31)
        });
        active.retain(|n| n.id != 30);
        active.sync("packages", 4);
        {
            let saved = rx.borrow();
            let saved = saved.as_ref().unwrap();
            assert_eq!(saved.cards[0].summary, "changed");
            assert!(saved.cards.iter().all(|n| n.id < 30));
            assert_eq!(saved.web_download_count, 4);
        }
        active.retain(|_| false);
        active.sync("packages", 4);
        let saved = rx.borrow();
        let saved = saved.as_ref().unwrap();
        assert!(saved.cards.is_empty());
        assert_eq!(saved.announced, "packages");
    }

    #[test]
    fn restored_actions_require_the_same_bus_and_sender() {
        let mut active = Active::default();
        active.post(LinuxNotification {
            restored: true,
            sender: Some(("bus".into(), ":1.2".into())),
            urgency: Some(0),
            expires_ms: Some(200),
            ..card(1)
        });
        active.reconnect("different", &[":1.2".into()]);
        active.reconnect("bus", &[":1.3".into()]);
        assert!(!active[0].actions_available());
        active.reconnect("bus", &[":1.2".into()]);
        assert!(active[0].actions_available());
        assert!(active[0].is_quiet());
        assert!(!active[0].expired(199));
        assert!(active[0].expired(200));
        active.post(LinuxNotification {
            restored: true,
            ..card(crate::system_view::UPDATE_NOTIF)
        });
        assert!(active[0].actions_available());
    }
}
