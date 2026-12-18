//! Desktop mode: the desktop's lock screen opens with the phone's PIN. The desktop session runs as
//! the chroot's user `alarm`, whose own password is nobody's (and whose shadow check needs a setuid
//! helper the phone's nosuid /data can't run); the phone's PIN is what the phone's owner knows. Its
//! hash stays with the phone shell (root): the desktop's lock (`enzui-lock`, PAM service
//! `enzui-lock` → `pam_exec` → `/opt/displaylink/phone-pin-check`) asks here over a socket only
//! the desktop's user can open, and the phone's lock-out applies (5 wrong PINs: 15 s, as the phone).
//!
//! Protocol: one line, the PIN; one line back: `ok`, `no` or `wait` (locked out).
//!
//! Locking the phone locks its desktop too (`lock_desktop`): desktop mode keeps the phone's screen
//! on, so its screen goes off there only by the power key or Lock now.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

/// In the phone's shared desktop-mode dir (outside the session's private runtime)
pub const SOCKET: &str = "/androidcache/hypr-run/phone-pin.sock";
/// The desktop session's user (alarm)
const DESKTOP_UID: u32 = 1000;
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(15);

/// The desktop session's runtime dir (desktop-session.sh `XC`) and compositor control
const DESKTOP_RUNTIME: &str = "/androidcache/hypr-run/x";
/// (the compositor's control tool; the second, a compositor installed before it took its enzimos- name)
const HYPRCTLS: [&str; 2] = ["/opt/enzimos-hyprland/bin/enzimos-hyprctl", "/opt/enz-hyprland/bin/enz-hyprctl"];

fn hyprctl() -> &'static str {
    HYPRCTLS.into_iter().find(|p| std::path::Path::new(p).exists()).unwrap_or(HYPRCTLS[0])
}

/// Lock the desktop as its own lock shortcut does (the desktop shell's supervised lock screen);
/// nothing without a desktop session. Off the UI thread.
pub fn lock_desktop() {
    if !std::path::Path::new(crate::desktop_launch::FIFO).exists() || !crate::desktop_launch::session_alive() {
        return;
    }
    let _ = std::thread::Builder::new().name("desktop-lock-now".into()).spawn(|| {
        let Some(instance) = std::fs::read_dir(format!("{DESKTOP_RUNTIME}/hypr"))
            .ok()
            .and_then(|mut dir| dir.next())
            .and_then(|entry| entry.ok())
            .map(|entry| entry.file_name())
        else {
            return;
        };
        let status = std::process::Command::new("/usr/bin/runuser")
            .args(["-u", "alarm", "--", hyprctl(), "eval"])
            .arg(r#"hl.dispatch(hl.dsp.event("enzimos-command:lock"))"#)
            .env_clear()
            .env("PATH", "/usr/bin")
            .env("HOME", "/home/alarm")
            .env("XDG_RUNTIME_DIR", DESKTOP_RUNTIME)
            .env("HYPRLAND_INSTANCE_SIGNATURE", instance)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if !status.is_ok_and(|s| s.success()) {
            log::warn!("desktop lock: the desktop didn't take the lock command");
        }
    });
}

/// Serve PIN checks while desktop sessions come and go (each one recreates the shared dir)
pub fn spawn() {
    let _ = std::thread::Builder::new().name("desktop-lock".into()).spawn(serve);
}

fn serve() {
    let mut failures = 0u32;
    let mut locked_until: Option<Instant> = None;
    loop {
        // a session's dir (its FIFO says a session runs)
        if !std::path::Path::new(crate::desktop_launch::FIFO).exists() || !crate::desktop_launch::session_alive() {
            crate::desktop_launch::wait_for_session();
            continue;
        }
        let _ = std::fs::remove_file(SOCKET);
        let Ok(listener) = UnixListener::bind(SOCKET) else {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        };
        let _ = std::os::unix::fs::chown(SOCKET, Some(DESKTOP_UID), Some(DESKTOP_UID));
        let _ = std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o600));
        let ino = std::fs::metadata(SOCKET).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).ok();
        let _ = listener.set_nonblocking(true);
        loop {
            // the session went (its dir was wiped): bind again for the next one
            if std::fs::metadata(SOCKET).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).ok() != ino {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut line = String::new();
                    let mut reader = BufReader::new(&stream);
                    if reader.by_ref().take(64).read_line(&mut line).is_err() {
                        continue;
                    }
                    let reply = check(line.trim_end_matches(['\n', '\r', '\0']), &mut failures, &mut locked_until);
                    let mut stream = &stream;
                    let _ = stream.write_all(reply.as_bytes());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }
}

fn check(pin: &str, failures: &mut u32, locked_until: &mut Option<Instant>) -> &'static str {
    if locked_until.is_some_and(|until| Instant::now() < until) {
        return "wait\n";
    }
    let Some(expected) = crate::desktop_apps::load_config().lock_pin_hash else {
        // no PIN on the phone: none on its desktop either
        return "ok\n";
    };
    if crate::desktop_apps::hash_pin(pin) == expected {
        *failures = 0;
        *locked_until = None;
        "ok\n"
    } else {
        *failures += 1;
        if *failures >= MAX_FAILURES {
            *failures = 0;
            *locked_until = Some(Instant::now() + LOCKOUT);
        }
        log::warn!("desktop lock: wrong PIN");
        "no\n"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn refuses_every_pin_while_locked_out() {
        let mut failures = 0;
        let mut until = Some(std::time::Instant::now() + super::LOCKOUT);
        assert_eq!(super::check("1234", &mut failures, &mut until), "wait\n");
    }
}
