//! The apps' Secret Service: oo7, as on desktop enzimOS (Mail, Chats and the others keep their
//! passwords there). `enzimos-secrets start` (root, `tools/dev/enzimos-secrets.sh`) runs it as `enzimos`
//! on the shell's bus, unlocked with a random password kept in Android's credential-encrypted
//! storage, which Android opens only once its PIN has been entered after a reboot. So it is started
//! while Android's user is unlocked; asked again while it runs, the helper returns at once, which
//! also brings back one that stopped.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const HELPER: &str = "/usr/local/bin/enzimos-secrets";
/// How often a stopped service is looked for
const EVERY: Duration = Duration::from_secs(60);

static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// The last failure logged (the same one isn't logged again every minute)
static LAST_ERR: Mutex<String> = Mutex::new(String::new());

/// Start the Secret Service unless it runs (checked at most once a minute). Only while Android's
/// user is unlocked: before that its storage, and with it the keyring's password, is closed.
pub fn ensure() {
    {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|t| t.elapsed() < EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    if !Path::new(HELPER).exists() {
        return;
    }
    let _ = std::thread::Builder::new().name("keyring".into()).spawn(|| {
        let err = match std::process::Command::new(HELPER)
            .arg("start")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .output()
        {
            Ok(out) if out.status.success() => String::new(),
            Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            Err(e) => format!("{HELPER}: {e}"),
        };
        let mut last = LAST_ERR.lock().unwrap_or_else(PoisonError::into_inner);
        if !err.is_empty() && *last != err {
            log::warn!("keyring: {err}");
        }
        *last = err;
    });
}
