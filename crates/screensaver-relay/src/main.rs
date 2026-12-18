//! `enzimos-screensaver-relay -- <command…>`: `org.freedesktop.ScreenSaver` for a program on a
//! session bus of its own (the browser: its private bus can't reach the shell's). Its Inhibit
//! keeps the phone's screen on through the shell's link socket (one connection held open per
//! inhibitor); UnInhibit, or the program and its bus going, lets go.
//!
//! The relay forks: the child serves the bus, the parent becomes `<command…>` (so the launcher's
//! process is the program itself).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

const LINK_SOCKET: &str = "/tmp/enzimos-open-link.sock";

static HOLDS: Mutex<Option<HashMap<u32, UnixStream>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

/// A connection to the shell that keeps the screen on while it stays open
fn keep_on() -> Option<UnixStream> {
    let mut s = UnixStream::connect(LINK_SOCKET).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
    writeln!(s, "keep-screen-on").ok()?;
    let mut reply = String::new();
    BufReader::new(s.try_clone().ok()?).read_line(&mut reply).ok()?;
    (reply.trim() == "ok").then_some(s)
}

struct ScreenSaver;

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl ScreenSaver {
    fn inhibit(&self, _application_name: &str, _reason_for_inhibit: &str) -> u32 {
        let cookie = NEXT.fetch_add(1, Ordering::Relaxed);
        if let Some(stream) = keep_on()
            && let Ok(mut h) = HOLDS.lock()
        {
            h.get_or_insert_with(HashMap::new).insert(cookie, stream);
        }
        cookie
    }

    fn un_inhibit(&self, cookie: u32) {
        if let Ok(mut h) = HOLDS.lock() {
            h.get_or_insert_with(HashMap::new).remove(&cookie);
        }
    }
}

async fn serve() -> zbus::Result<()> {
    let conn = zbus::connection::Builder::session()?
        .name("org.freedesktop.ScreenSaver")?
        .serve_at("/org/freedesktop/ScreenSaver", ScreenSaver)?
        .serve_at("/ScreenSaver", ScreenSaver)?
        .build()
        .await?;
    // until the bus goes (the program quit): its end of the connection closes then
    let proxy = zbus::fdo::DBusProxy::new(&conn).await?;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        if proxy.get_id().await.is_err() {
            return Ok(());
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command: Vec<String> = match args.iter().position(|a| a == "--") {
        Some(i) => args[i + 1..].to_vec(),
        None => args,
    };
    if command.is_empty() {
        eprintln!("usage: enzimos-screensaver-relay -- <command…>");
        std::process::exit(2);
    }
    // SAFETY: fork before any thread exists; the child only runs the relay below
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        if let Ok(rt) = rt {
            let _ = rt.block_on(serve());
        }
        std::process::exit(0);
    }
    // the parent becomes the program
    let err = std::os::unix::process::CommandExt::exec(std::process::Command::new(&command[0]).args(&command[1..]));
    eprintln!("enzimos-screensaver-relay: {}: {err}", command[0]);
    std::process::exit(127);
}
