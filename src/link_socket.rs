//! Links the browser hands on (`/tmp/enzimos-open-link.sock`).
//!
//! The browser runs as its own user on a private session bus (its keyring), apart from the shell's
//! bus and the phone services. This socket is the one thing it can ask the system for: "open this
//! link". One line in (the link), one line out (`ok` / `no`). Only the apps' users (and root) may
//! ask. Calls, texts, mail and web links go to the shell's Phone, Messages and the default apps; any
//! other link to the Android app that takes it (phone service `dev.enzim.Phone1.AndroidApps`).
//! The line `keep-screen-on` instead keeps the screen on for as long as that connection stays open
//! (the browser's ScreenSaver relay, while a video plays; closed, or the browser gone, it ends).
//! The line `share-text <text>` opens the share sheet with that text (the browser's Share page:
//! its address).

use std::os::unix::fs::PermissionsExt;

use iced::Subscription;
use iced::futures::SinkExt;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::portal::PortalNote;

pub const SOCKET: &str = "/tmp/enzimos-open-link.sock";
/// Users that may hand links on: the apps' user and the browser's
const USERS: [&str; 2] = ["enzimos", "enzimweb"];

/// Schemes the shell's own apps answer (through PortalNote::OpenUri)
const SHELL_SCHEMES: [&str; 6] = ["tel", "sms", "smsto", "mailto", "http", "https"];

/// A link to hand on: bounded, no spaces or control characters, a well-formed scheme
pub fn link_ok(uri: &str) -> bool {
    uri.len() <= 8192
        && !uri.chars().any(|c| c.is_control() || c.is_whitespace())
        && uri.split_once(':').is_some_and(|(s, rest)| {
            !rest.is_empty()
                && s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

fn scheme(uri: &str) -> String {
    uri.split(':').next().unwrap_or_default().to_ascii_lowercase()
}

fn allowed_uids() -> Vec<u32> {
    let mut uids = vec![0];
    for name in USERS {
        let Ok(c) = std::ffi::CString::new(name) else { continue };
        // SAFETY: getpwnam with a valid C string; the result is read at once (single caller)
        let pw = unsafe { libc::getpwnam(c.as_ptr()) };
        if !pw.is_null() {
            // SAFETY: non-null passwd entry from getpwnam
            uids.push(unsafe { (*pw).pw_uid });
        }
    }
    uids
}

/// An Android app for the link, through the phone service
async fn open_in_android_app(uri: &str) -> bool {
    let Ok(conn) = zbus::Connection::session().await else { return false };
    let reply = conn
        .call_method(
            Some("dev.enzim.Phone1"),
            "/dev/enzim/Phone1",
            Some("dev.enzim.Phone1.AndroidApps"),
            "Open",
            &(uri,),
        )
        .await;
    reply.ok().and_then(|r| r.body().deserialize::<bool>().ok()).unwrap_or(false)
}

/// The socket for the shell's lifetime; links for the shell's apps come out
pub fn subscription() -> Subscription<PortalNote> {
    Subscription::run(|| {
        iced::stream::channel(8, |mut out: iced::futures::channel::mpsc::Sender<PortalNote>| async move {
            let _ = std::fs::remove_file(SOCKET);
            let listener = match tokio::net::UnixListener::bind(SOCKET) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[links] no socket: {e}");
                    std::future::pending::<()>().await;
                    unreachable!()
                }
            };
            // (anyone in the chroot may connect; who may ask is checked per connection)
            let _ = std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o666));
            let uids = allowed_uids();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PortalNote>();
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else { continue };
                    let allowed = stream.peer_cred().is_ok_and(|c| uids.contains(&c.uid()));
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        let (read, mut write) = stream.into_split();
                        let mut line = String::new();
                        let mut reader = BufReader::new(read.take(8200));
                        if !allowed || reader.read_line(&mut line).await.is_err() {
                            let _ = write.write_all(b"no\n").await;
                            return;
                        }
                        let uri = line.trim_end_matches(['\n', '\r']);
                        if uri == "keep-screen-on" {
                            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
                            let key = format!("link:{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
                            crate::screen_inhibit::hold(key.clone(), "the browser".into());
                            let _ = write.write_all(b"ok\n").await;
                            // held until the other end closes
                            let mut rest = reader.into_inner().into_inner();
                            let mut buf = [0u8; 64];
                            while let Ok(n) = rest.read(&mut buf).await {
                                if n == 0 {
                                    break;
                                }
                            }
                            crate::screen_inhibit::release(&key);
                            return;
                        }
                        if let Some(text) = uri.strip_prefix("share-text ") {
                            let text: String = text.chars().filter(|c| !c.is_control()).collect();
                            let ok = !text.trim().is_empty() && tx.send(PortalNote::Share(Vec::new(), text)).is_ok();
                            let _ = write.write_all(if ok { b"ok\n" } else { b"no\n" }).await;
                            return;
                        }
                        let handled = if !link_ok(uri) {
                            false
                        } else if SHELL_SCHEMES.contains(&scheme(uri).as_str()) {
                            tx.send(PortalNote::OpenUri(uri.to_owned())).is_ok()
                        } else {
                            open_in_android_app(uri).await
                        };
                        let _ = write.write_all(if handled { b"ok\n" } else { b"no\n" }).await;
                    });
                }
            });
            while let Some(note) = rx.recv().await {
                if out.send(note).await.is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await;
        })
    })
}

#[cfg(test)]
mod tests {
    use super::link_ok;

    #[test]
    fn links() {
        assert!(link_ok("com.example.app:/oauth2redirect?code=1"));
        assert!(link_ok("intent://x#Intent;package=a.b;end"));
        assert!(!link_ok("no scheme"));
        assert!(!link_ok("app:"));
        assert!(!link_ok("app:x\ny"));
        assert!(!link_ok("1app:x"));
    }
}
