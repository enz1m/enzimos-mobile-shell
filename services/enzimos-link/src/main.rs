//! enzimos-link: Phone Link for enzimOS Mobile, the phone's side of the enzimOS desktop's Phone Link
//! (the computer hosts it: enzimos-phone-link). Pairs with computers on the network, then mirrors
//! the phone's notifications and battery, shares the clipboard, moves files both ways and lets the
//! computer's Messages read and send texts — each only as the person allows per computer.
//!
//! A service of its own (the shell starts it and talks to it on a control socket): whatever goes
//! wrong in it, the shell and the phone go on. It reads the phone through the compositor's bridge,
//! as the shell does.
//!
//! Control socket (`/tmp/enzimos-link/control.sock`, root only), a JSON line each way:
//!   {"cmd":"status"}                                   computers, discovered ones, pairing, transfers
//!   {"cmd":"pair","addr","port"?,"fp"?,"token"?}        pair (the code to compare shows in status)
//!   {"cmd":"pair_payload","text"}                      pair from a computer's QR payload (JSON)
//!   {"cmd":"pair_cancel"}
//!   {"cmd":"unpair","host_id"}
//!   {"cmd":"share","host_id","what","on"}              notifications | clipboard | sms | files
//!   {"cmd":"send_file","path","host_id"?}
//!   {"cmd":"rename","name"}                            the phone's name on computers

mod bridge;
mod host;
mod localsend;
mod state;
mod tls;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::{Mutex, broadcast, mpsc};

const CONTROL: &str = "/tmp/enzimos-link/control.sock";

/// The control socket (`ENZUI_LINK_CONTROL` for tests)
fn control_path() -> String {
    std::env::var("ENZUI_LINK_CONTROL").ok().filter(|p| p.starts_with('/')).unwrap_or_else(|| CONTROL.to_owned())
}
const PORT: u16 = 9470;

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Default, Clone)]
pub struct Pairing {
    pub addr: String,
    pub host_name: String,
    pub code: String,
    /// connecting | waiting | paired | failed | cancelled
    pub state: String,
    pub error: String,
}

#[derive(Default, Clone)]
pub struct Link {
    pub connected: bool,
    pub error: String,
}

#[derive(Clone)]
pub struct Transfer {
    pub name: String,
    pub direction: String,
    pub size: u64,
    pub done: u64,
    pub state: String,
    pub at: Instant,
}

impl Default for Transfer {
    fn default() -> Self {
        Transfer { name: String::new(), direction: String::new(), size: 0, done: 0, state: String::new(), at: Instant::now() }
    }
}

/// A computer seen on the network (mDNS)
#[derive(Clone)]
pub struct Found {
    pub host_id: String,
    pub name: String,
    pub addr: String,
    pub port: u16,
    pub fp: String,
    pub seen: Instant,
}

#[derive(Default)]
pub struct Status {
    pub pairing: Option<Pairing>,
    pub links: HashMap<String, Link>,
    pub transfers: HashMap<String, Transfer>,
    pub found: HashMap<String, Found>,
}

pub struct Shared {
    pub state: Mutex<state::State>,
    pub status: Mutex<Status>,
    pub events: broadcast::Sender<bridge::Event>,
    /// the latest phone state, for a connection that starts now
    pub last: Mutex<Option<bridge::Event>>,
    pub outbox: Mutex<HashMap<String, mpsc::Sender<host::Out>>>,
    /// Nearby sharing (LocalSend)
    pub ls: localsend::LsShared,
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let (tx, _) = broadcast::channel(64);
    let shared = Arc::new(Shared {
        state: Mutex::new(state::load()),
        status: Mutex::new(Status::default()),
        events: tx.clone(),
        last: Mutex::new(None),
        outbox: Mutex::new(HashMap::new()),
        ls: Mutex::new(localsend::Ls::default()),
    });
    state::save(&*shared.state.lock().await);
    tokio::spawn(bridge::follow(tx.clone()));
    // the latest state (not the clipboard) for connections made later
    {
        let shared = shared.clone();
        let mut rx = tx.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(e @ bridge::Event::State { .. }) => *shared.last.lock().await = Some(e),
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
        });
    }
    let ids: Vec<String> = shared.state.lock().await.hosts.iter().map(|h| h.host_id.clone()).collect();
    for id in ids {
        tokio::spawn(host::run(shared.clone(), id));
    }
    std::thread::spawn({
        let shared = shared.clone();
        let rt = tokio::runtime::Handle::current();
        move || discover(shared, rt)
    });
    tokio::spawn(localsend::run(shared.clone()));
    if let Err(e) = control(shared).await {
        eprintln!("enzimos-link: control socket: {e}");
        std::process::exit(1);
    }
}

/// Computers announcing Phone Link on the network (`_enzremote._tcp`); a paired one that moved
/// address is followed
fn discover(shared: Arc<Shared>, rt: tokio::runtime::Handle) {
    let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
        eprintln!("enzimos-link: no network discovery (add a computer by its address)");
        return;
    };
    let Ok(rx) = daemon.browse("_enzremote._tcp.local.") else { return };
    while let Ok(ev) = rx.recv() {
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = ev {
            let txt = |k: &str| info.get_property_val_str(k).unwrap_or("").to_owned();
            let host_id = txt("id");
            if host_id.is_empty() || txt("tls") != "1" {
                continue;
            }
            let addrs = info.get_addresses();
            let Some(addr) = addrs.iter().find(|a| a.is_ipv4()).or(addrs.iter().next()).map(|a| a.to_string()) else { continue };
            let found = Found { host_id: host_id.clone(), name: txt("name"), addr: addr.clone(), port: info.get_port(), fp: txt("fp").to_ascii_lowercase(), seen: Instant::now() };
            let shared = shared.clone();
            rt.spawn(async move {
                let mut s = shared.state.lock().await;
                let mut changed = false;
                for h in s.hosts.iter_mut().filter(|h| h.host_id == found.host_id && (h.addr != found.addr || h.port != found.port)) {
                    // (the same certificate: the same computer, at a new address)
                    if h.fp == found.fp {
                        h.addr = found.addr.clone();
                        h.port = found.port;
                        changed = true;
                    }
                }
                if changed {
                    state::save(&s);
                }
                drop(s);
                shared.status.lock().await.found.insert(found.host_id.clone(), found);
            });
        }
    }
}

async fn control(shared: Arc<Shared>) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = control_path();
    let dir = std::path::Path::new(&path).parent().unwrap_or(std::path::Path::new("/tmp"));
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    loop {
        let (stream, _) = listener.accept().await?;
        let shared = shared.clone();
        tokio::spawn(async move {
            let (r, mut w) = stream.into_split();
            let mut lines = BufReader::new(r).lines();
            while let Ok(Ok(Some(line))) = tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await {
                let reply = match serde_json::from_str::<Value>(line.trim()) {
                    Ok(req) => handle(&shared, req).await,
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                };
                let mut out = reply.to_string();
                out.push('\n');
                if w.write_all(out.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
    }
}

async fn handle(shared: &Arc<Shared>, req: Value) -> Value {
    let s = |k: &str| req[k].as_str().unwrap_or("").to_owned();
    match req["cmd"].as_str().unwrap_or("") {
        "status" => status(shared).await,
        "pair" => {
            let addr = s("addr").trim().to_owned();
            if addr.is_empty() || addr.len() > 255 || addr.contains(['/', ' ']) {
                return json!({ "ok": false, "error": "Give the computer's address" });
            }
            let port = req["port"].as_u64().map(|p| p as u16).unwrap_or(PORT);
            start_pair(shared, addr, port, s("fp"), Some(s("token"))).await;
            json!({ "ok": true })
        }
        "pair_payload" => {
            // the computer's QR payload: {"v":2,"id","name","host","addrs","port","token","tls","fp"}
            let Ok(p) = serde_json::from_str::<Value>(s("text").trim()) else {
                return json!({ "ok": false, "error": "That isn't a Phone Link pairing code" });
            };
            let addr = p["addrs"].as_array().and_then(|a| a.iter().filter_map(Value::as_str).next()).or(p["host"].as_str()).unwrap_or("").to_owned();
            if addr.is_empty() {
                return json!({ "ok": false, "error": "The pairing code has no address" });
            }
            let port = p["port"].as_u64().map(|p| p as u16).unwrap_or(PORT);
            start_pair(shared, addr, port, p["fp"].as_str().unwrap_or("").to_owned(), p["token"].as_str().map(str::to_owned)).await;
            json!({ "ok": true })
        }
        "pair_cancel" => {
            if let Some(p) = shared.status.lock().await.pairing.as_mut() {
                p.state = "cancelled".into();
            }
            shared.status.lock().await.pairing = None;
            json!({ "ok": true })
        }
        "unpair" => {
            let id = s("host_id");
            let tx = shared.outbox.lock().await.get(&id).cloned();
            match tx {
                Some(tx) if tx.send(host::Out::Unpair).await.is_ok() => {}
                // (not connected: forgotten here; the computer forgets it when it next sees it)
                _ => host::forget(shared, &id).await,
            }
            // (a connection that doesn't answer is forgotten all the same)
            let shared2 = shared.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                host::forget(&shared2, &id).await;
            });
            json!({ "ok": true })
        }
        "share" => {
            let id = s("host_id");
            let on = req["on"].as_bool().unwrap_or(false);
            let mut st = shared.state.lock().await;
            let Some(h) = st.hosts.iter_mut().find(|h| h.host_id == id) else { return json!({ "ok": false, "error": "No such computer" }) };
            match s("what").as_str() {
                "notifications" => h.share.notifications = on,
                "clipboard" => h.share.clipboard = on,
                "sms" => h.share.sms = on,
                "files" => h.share.files = on,
                _ => return json!({ "ok": false, "error": "Unknown setting" }),
            }
            state::save(&st);
            drop(st);
            // (clipboard and texts are declared when connecting: reconnect)
            if let Some(tx) = shared.outbox.lock().await.get(&id).cloned() {
                let _ = tx.send(host::Out::Reconnect).await;
            }
            json!({ "ok": true })
        }
        "send_file" => {
            let path = std::path::PathBuf::from(s("path"));
            if !path.is_file() {
                return json!({ "ok": false, "error": "No such file" });
            }
            let want = s("host_id");
            let targets: Vec<(String, mpsc::Sender<host::Out>)> = {
                let links = shared.status.lock().await.links.clone();
                shared
                    .outbox
                    .lock()
                    .await
                    .iter()
                    .filter(|(id, _)| (want.is_empty() || **id == want) && links.get(*id).is_some_and(|l| l.connected))
                    .map(|(id, tx)| (id.clone(), tx.clone()))
                    .collect()
            };
            let Some((_, tx)) = targets.into_iter().next() else { return json!({ "ok": false, "error": "No computer is connected" }) };
            match tx.send(host::Out::SendFile(path)).await {
                Ok(()) => json!({ "ok": true }),
                Err(_) => json!({ "ok": false, "error": "The connection ended" }),
            }
        }
        "ls_answer" => {
            localsend::answer(shared, req["accept"].as_bool().unwrap_or(false)).await;
            json!({ "ok": true })
        }
        "ls_receive" => {
            let mut st = shared.state.lock().await;
            st.localsend_receive = req["on"].as_bool().unwrap_or(true);
            state::save(&st);
            json!({ "ok": true })
        }
        "ls_send" => {
            let path = std::path::PathBuf::from(s("path"));
            if !path.is_file() {
                return json!({ "ok": false, "error": "No such file" });
            }
            let (shared2, fp) = (shared.clone(), s("fingerprint"));
            tokio::spawn(async move {
                if let Err(e) = localsend::send(shared2, fp, path).await {
                    eprintln!("localsend: {e}");
                }
            });
            json!({ "ok": true })
        }
        "rename" => {
            let name: String = s("name").trim().chars().filter(|c| !c.is_control()).take(64).collect();
            if name.is_empty() {
                return json!({ "ok": false, "error": "Give a name" });
            }
            let mut st = shared.state.lock().await;
            st.device_name = name;
            state::save(&st);
            json!({ "ok": true })
        }
        _ => json!({ "ok": false, "error": "Unknown command" }),
    }
}

async fn start_pair(shared: &Arc<Shared>, addr: String, port: u16, fp: String, token: Option<String>) {
    shared.status.lock().await.pairing = Some(Pairing { addr: addr.clone(), state: "connecting".into(), ..Default::default() });
    let shared = shared.clone();
    tokio::spawn(async move {
        // (the computer waits two minutes for a person to approve)
        if tokio::time::timeout(Duration::from_secs(150), host::pair(shared.clone(), addr, port, fp, token)).await.is_err()
            && let Some(p) = shared.status.lock().await.pairing.as_mut()
        {
            p.state = "failed".into();
            p.error = "The computer didn't approve in time".into();
        }
    });
}

async fn status(shared: &Arc<Shared>) -> Value {
    let st = shared.state.lock().await.clone();
    let status = shared.status.lock().await;
    let hosts: Vec<Value> = st
        .hosts
        .iter()
        .map(|h| {
            let l = status.links.get(&h.host_id).cloned().unwrap_or_default();
            json!({
                "host_id": h.host_id, "name": h.name, "addr": h.addr, "connected": l.connected, "error": l.error,
                "share": { "notifications": h.share.notifications, "clipboard": h.share.clipboard, "sms": h.share.sms, "files": h.share.files },
            })
        })
        .collect();
    let found: Vec<Value> = status
        .found
        .values()
        .filter(|f| f.seen.elapsed() < Duration::from_secs(600))
        .map(|f| json!({ "host_id": f.host_id, "name": f.name, "addr": f.addr, "port": f.port, "fp": f.fp, "paired": st.hosts.iter().any(|h| h.host_id == f.host_id) }))
        .collect();
    let mut transfers: Vec<&Transfer> = status.transfers.values().collect();
    transfers.sort_by_key(|t| std::cmp::Reverse(t.at));
    let transfers: Vec<Value> = transfers
        .iter()
        .take(5)
        .map(|t| json!({ "name": t.name, "direction": t.direction, "size": t.size, "done": t.done, "state": t.state, "secs_ago": t.at.elapsed().as_secs() }))
        .collect();
    let pairing = status
        .pairing
        .as_ref()
        .map(|p| json!({ "addr": p.addr, "host_name": p.host_name, "code": p.code, "state": p.state, "error": p.error }));
    drop(status);
    let nearby = localsend::status(shared).await;
    json!({ "ok": true, "device_name": st.device_name, "hosts": hosts, "found": found, "pairing": pairing, "transfers": transfers, "nearby": nearby, "localsend_receive": st.localsend_receive })
}
