//! enzimos-dav: contacts and calendars from CalDAV / CardDAV servers (Nextcloud, Fastmail, iCloud
//! with an app password, Radicale, Baïkal…) into the phone's address book and calendar, both
//! ways. Android's stores hold them (under an account of type dev.enzim.dav: Phone, Messages and
//! Android apps see them); the shell keeps this service running and shows it in Settings →
//! Accounts. Passwords stay in the Linux keyring. A failure here costs syncing only.
//!
//! Control socket `/tmp/enzimos-dav/control.sock`, a JSON line each way:
//!   {"cmd":"status"}                          accounts, their last sync and problems
//!   {"cmd":"add","url","user","password"}     find the user's calendars and address books, keep
//!                                             the account, sync it
//!   {"cmd":"remove","id"}                     the account and everything synced from it
//!   {"cmd":"set","id","contacts","calendars"} what an account syncs (off removes it from the phone)
//!   {"cmd":"sync","id"?}                      now (every account without an id)
//!   {"cmd":"quit"}

mod android;
mod dav;
mod ical;
mod lines;
mod sync;
mod vcard;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

const CONTROL: &str = "/tmp/enzimos-dav/control.sock";
/// (between syncs when nothing asks sooner)
const EVERY: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Account {
    /// "user@host": Android's account name too
    id: String,
    url: String,
    user: String,
    #[serde(default = "yes")]
    contacts: bool,
    #[serde(default = "yes")]
    calendars: bool,
    #[serde(default)]
    books: Vec<dav::Collection>,
    #[serde(default)]
    cals: Vec<dav::Collection>,
    /// seconds since 1970 of the last sync that finished
    #[serde(default)]
    last_sync: i64,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    contacts_count: usize,
    #[serde(default)]
    events_count: usize,
}

fn yes() -> bool {
    true
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    accounts: Vec<Account>,
}

struct Shared {
    saved: Saved,
    syncing: Option<String>,
}

type State = Arc<Mutex<Shared>>;

fn path() -> PathBuf {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".local/state/enzimos-mobile/dav.json")
}

fn load() -> Saved {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(s: &Saved) {
    use std::os::unix::fs::OpenOptionsExt;
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let Ok(json) = serde_json::to_vec_pretty(s) else { return };
    let tmp = p.with_extension("tmp");
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(&json));
    if ok.is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---- the password, in the keyring ----

/// secret-tool on the shell's session bus (where the keyring is)
fn secret_tool() -> std::process::Command {
    let mut c = std::process::Command::new("secret-tool");
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_else(|_| "unix:path=/tmp/enzimos-mobile-dbus.sock".into());
    c.env("DBUS_SESSION_BUS_ADDRESS", bus);
    c
}

fn keyring_store(id: &str, password: &str) -> Result<(), String> {
    let mut child = secret_tool()
        .args(["store", "--label", &format!("Contacts and calendars: {id}"), "service", "enzimos-dav", "account", id])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "The keyring isn't available".to_string())?;
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(password.as_bytes());
    }
    match child.wait() {
        Ok(s) if s.success() => Ok(()),
        _ => Err("The keyring didn't keep the password".into()),
    }
}

fn keyring_get(id: &str) -> Option<String> {
    let out = secret_tool()
        .args(["lookup", "service", "enzimos-dav", "account", id])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn keyring_clear(id: &str) {
    let _ = secret_tool().args(["clear", "service", "enzimos-dav", "account", id]).status();
}

// ---- syncing ----

fn phone_zone() -> String {
    android::op("accounts", json!({})).ok().and_then(|v| v["tz"].as_str().map(str::to_owned)).unwrap_or_else(|| "UTC".into())
}

fn sync_one(state: &State, id: &str) {
    let Some(mut acc) = state.lock().unwrap_or_else(PoisonError::into_inner).saved.accounts.iter().find(|a| a.id == id).cloned() else { return };
    state.lock().unwrap_or_else(PoisonError::into_inner).syncing = Some(id.to_owned());
    // (a panic in a sync costs that sync only)
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_sync(&mut acc)));
    let error = match result {
        Ok(Ok(problems)) if problems.is_empty() => None,
        Ok(Ok(problems)) => Some(problems.join("; ")),
        Ok(Err(e)) => Some(e),
        Err(_) => Some("Syncing stopped unexpectedly".into()),
    };
    if error.is_none() {
        acc.last_sync = now();
    }
    acc.last_error = error;
    let mut s = state.lock().unwrap_or_else(PoisonError::into_inner);
    s.syncing = None;
    // (removed meanwhile: stays removed)
    if let Some(slot) = s.saved.accounts.iter_mut().find(|a| a.id == id) {
        *slot = acc;
        save(&s.saved);
    }
}

fn run_sync(acc: &mut Account) -> Result<Vec<String>, String> {
    let password = keyring_get(&acc.id).ok_or("The password isn't in the keyring: remove the account and add it again")?;
    let client = dav::Client::new(&acc.user, &password);
    let base = Url::parse(&acc.url).map_err(|e| e.to_string())?;
    // the collections again (new calendars show up; the last list when the server can't say)
    match client.discover(&base) {
        Ok(found) => {
            acc.books = found.books;
            acc.cals = found.calendars;
        }
        Err(e) if acc.books.is_empty() && acc.cals.is_empty() => return Err(e),
        Err(_) => {}
    }
    android::op("account_add", json!({ "account": acc.id }))?;
    let mut n = sync::Counts::default();
    if acc.contacts {
        if let Err(e) = sync::contacts(&client, &acc.id, &acc.books, &mut n) {
            n.problems.push(format!("Contacts: {e}"));
        }
    } else {
        for it in android::items("contacts", json!({ "account": acc.id }))? {
            android::op("contact_delete", json!({ "account": acc.id, "id": it["id"] }))?;
        }
    }
    if acc.calendars {
        let tz = phone_zone();
        if let Err(e) = sync::calendars(&client, &acc.id, &acc.cals, &tz, &mut n) {
            n.problems.push(format!("Calendars: {e}"));
        }
    } else {
        for c in android::items("calendars", json!({ "account": acc.id }))? {
            android::op("calendar_delete", json!({ "account": acc.id, "id": c["id"] }))?;
        }
    }
    acc.contacts_count = if acc.contacts { n.contacts } else { 0 };
    acc.events_count = if acc.calendars { n.events } else { 0 };
    eprintln!("enzimos-dav: {} synced: {} up, {} down, {} problem(s)", acc.id, n.up, n.down, n.problems.len());
    Ok(n.problems)
}

fn worker(state: State, rx: mpsc::Receiver<Option<String>>) {
    loop {
        let ask = match rx.recv_timeout(EVERY) {
            Ok(a) => a,
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let ids: Vec<String> = match ask {
            Some(id) => vec![id],
            None => state.lock().unwrap_or_else(PoisonError::into_inner).saved.accounts.iter().map(|a| a.id.clone()).collect(),
        };
        for id in ids {
            sync_one(&state, &id);
        }
    }
}

// ---- the control socket ----

fn normalize(url: &str) -> Result<Url, String> {
    let url = url.trim();
    let with_scheme = if url.contains("://") { url.to_owned() } else { format!("https://{url}") };
    let u = Url::parse(&with_scheme).map_err(|_| "That isn't a server address".to_string())?;
    // plain HTTP only to this phone itself (a password over the network in the clear: no)
    if u.scheme() == "http" && !matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "::1")) {
        return Err("Use the server's https:// address".into());
    }
    if !matches!(u.scheme(), "http" | "https") {
        return Err("That isn't a server address".into());
    }
    Ok(u)
}

fn handle(state: &State, tx: &Sender<Option<String>>, req: Value) -> Value {
    let s = |k: &str| req[k].as_str().unwrap_or("").trim().to_owned();
    match req["cmd"].as_str().unwrap_or("") {
        "status" => {
            let st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let accounts: Vec<Value> = st
                .saved
                .accounts
                .iter()
                .map(|a| {
                    json!({
                        "id": a.id, "url": a.url, "user": a.user, "contacts": a.contacts, "calendars": a.calendars,
                        "books": a.books.iter().map(|b| b.name.clone()).collect::<Vec<_>>(),
                        "cals": a.cals.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
                        "last_sync": a.last_sync, "last_error": a.last_error,
                        "contacts_count": a.contacts_count, "events_count": a.events_count,
                    })
                })
                .collect();
            json!({ "ok": true, "accounts": accounts, "syncing": st.syncing })
        }
        "add" => {
            let (user, password) = (s("user"), req["password"].as_str().unwrap_or("").to_owned());
            if user.is_empty() || password.is_empty() {
                return json!({ "ok": false, "error": "The user name and password are needed" });
            }
            let base = match normalize(&s("url")) {
                Ok(u) => u,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let id = format!("{user}@{}", base.host_str().unwrap_or("server"));
            if state.lock().unwrap_or_else(PoisonError::into_inner).saved.accounts.iter().any(|a| a.id == id) {
                return json!({ "ok": false, "error": "That account is already here" });
            }
            let found = match dav::Client::new(&user, &password).discover(&base) {
                Ok(f) => f,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            if let Err(e) = keyring_store(&id, &password) {
                return json!({ "ok": false, "error": e });
            }
            if let Err(e) = android::op("account_add", json!({ "account": id })) {
                keyring_clear(&id);
                return json!({ "ok": false, "error": e });
            }
            let acc = Account {
                id: id.clone(),
                url: base.to_string(),
                user,
                contacts: true,
                calendars: true,
                books: found.books,
                cals: found.calendars,
                ..Default::default()
            };
            let (books, cals) = (acc.books.len(), acc.cals.len());
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.saved.accounts.push(acc);
                save(&st.saved);
            }
            let _ = tx.send(Some(id.clone()));
            json!({ "ok": true, "id": id, "books": books, "calendars": cals })
        }
        "remove" => {
            let id = s("id");
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let before = st.saved.accounts.len();
            st.saved.accounts.retain(|a| a.id != id);
            if st.saved.accounts.len() == before {
                return json!({ "ok": false, "error": "No such account" });
            }
            save(&st.saved);
            drop(st);
            keyring_clear(&id);
            match android::op("account_remove", json!({ "account": id })) {
                Ok(_) => json!({ "ok": true }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "set" => {
            let id = s("id");
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(a) = st.saved.accounts.iter_mut().find(|a| a.id == id) else { return json!({ "ok": false, "error": "No such account" }) };
            if let Some(v) = req["contacts"].as_bool() {
                a.contacts = v;
            }
            if let Some(v) = req["calendars"].as_bool() {
                a.calendars = v;
            }
            save(&st.saved);
            drop(st);
            let _ = tx.send(Some(id));
            json!({ "ok": true })
        }
        "sync" => {
            let id = s("id");
            let _ = tx.send((!id.is_empty()).then_some(id));
            json!({ "ok": true })
        }
        "quit" => std::process::exit(0),
        _ => json!({ "ok": false, "error": "Unknown command" }),
    }
}

fn client(state: State, tx: Sender<Option<String>>, stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(mut w) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        let reply = match serde_json::from_str::<Value>(line.trim()) {
            Ok(req) => handle(&state, &tx, req),
            Err(e) => json!({ "ok": false, "error": e.to_string() }),
        };
        let mut out = reply.to_string();
        out.push('\n');
        if w.write_all(out.as_bytes()).is_err() {
            break;
        }
    }
}

fn main() {
    use std::os::unix::fs::PermissionsExt;
    let control = std::env::var("ENZUI_DAV_CONTROL").unwrap_or_else(|_| CONTROL.into());
    let dir = std::path::Path::new(&control).parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/tmp"));
    if std::fs::create_dir_all(&dir).is_err() || std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).is_err() {
        eprintln!("enzimos-dav: no control directory");
        std::process::exit(1);
    }
    let _ = std::fs::remove_file(&control);
    let listener = match UnixListener::bind(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("enzimos-dav: {e}");
            std::process::exit(1);
        }
    };
    let state: State = Arc::new(Mutex::new(Shared { saved: load(), syncing: None }));
    let (tx, rx) = mpsc::channel();
    {
        let state = state.clone();
        std::thread::spawn(move || worker(state, rx));
    }
    // a first sync shortly after starting
    let _ = tx.send(None);
    for stream in listener.incoming().flatten() {
        let (state, tx) = (state.clone(), tx.clone());
        std::thread::spawn(move || client(state, tx, stream));
    }
}
