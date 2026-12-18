//! One computer: pairing with it, then a lasting connection that mirrors the phone's
//! notifications and battery, shares the clipboard both ways, moves files both ways and answers
//! the computer's Messages (the desktop's signaling protocol, docs/signaling-protocol.md there)

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message as Ws;

use crate::bridge::{self, Notif};
use crate::state::Host;
use crate::{Shared, Transfer, hex};

const CHUNK: usize = 40 * 1024;
/// The desktop app's package on Android: its own (foreground) notifications aren't mirrored
const OWN_PACKAGES: &[&str] = &["dev.enzim.mobile", "com.example.compositorapp", "android"];

type Socket = tokio_tungstenite::WebSocketStream<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>;

/// Connect over TLS (pinned to `fp`, any while pairing) and open the WebSocket: the socket and the
/// certificate's fingerprint
async fn connect(addr: &str, port: u16, fp: &str) -> Result<(Socket, String), String> {
    let (tls, pinned) = crate::tls::connector(fp)?;
    let tcp = tokio::time::timeout(Duration::from_secs(8), tokio::net::TcpStream::connect((addr, port)))
        .await
        .map_err(|_| "the computer didn't answer".to_owned())?
        .map_err(|e| format!("can't reach the computer: {e}"))?;
    let _ = tcp.set_nodelay(true);
    let name = rustls::pki_types::ServerName::try_from("enzremote".to_owned()).map_err(|e| e.to_string())?;
    let stream = tokio::time::timeout(Duration::from_secs(8), tls.connect(name, tcp))
        .await
        .map_err(|_| "the secure connection timed out".to_owned())?
        .map_err(|e| format!("secure connection: {e}"))?;
    let seen = pinned.seen.lock().map(|s| s.clone()).unwrap_or_default();
    let host = if addr.contains(':') { format!("[{addr}]") } else { addr.to_owned() };
    let (ws, _) = tokio::time::timeout(Duration::from_secs(8), tokio_tungstenite::client_async(format!("wss://{host}:{port}/"), stream))
        .await
        .map_err(|_| "the computer didn't answer".to_owned())?
        .map_err(|e| format!("connection: {e}"))?;
    Ok((ws, seen))
}

async fn send(ws: &mut Socket, v: Value) -> Result<(), String> {
    ws.send(Ws::Text(v.to_string().into())).await.map_err(|e| e.to_string())
}

/// The next message from the computer (text frames; pings are answered by the library)
async fn recv(ws: &mut Socket, wait: Duration) -> Result<Value, String> {
    let until = Instant::now() + wait;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Err(_) => return Err("the computer stopped answering".into()),
            Ok(None) => return Err("the computer closed the connection".into()),
            Ok(Some(Err(e))) => return Err(e.to_string()),
            Ok(Some(Ok(Ws::Text(t)))) => return serde_json::from_str(t.as_str()).map_err(|e| e.to_string()),
            Ok(Some(Ok(Ws::Close(_)))) => return Err("the computer closed the connection".into()),
            Ok(Some(Ok(_))) => continue,
        }
    }
}

fn capabilities(share: &crate::state::Share) -> Value {
    json!({ "input": [], "video_codecs": [], "resize": false, "clipboard": share.clipboard, "audio": false })
}

/// Pair with the computer at `addr`: the code to compare shows in the status until the computer
/// approves; then it is remembered and connected
pub async fn pair(shared: Arc<Shared>, addr: String, port: u16, fp_hint: String, token: Option<String>) {
    let result = pair_inner(&shared, &addr, port, &fp_hint, token).await;
    let mut st = shared.status.lock().await;
    if let Some(p) = st.pairing.as_mut() {
        match &result {
            Ok(name) => {
                p.state = "paired".into();
                p.host_name = name.clone();
            }
            Err(e) => {
                p.state = "failed".into();
                p.error = e.clone();
            }
        }
    }
}

async fn pair_inner(shared: &Arc<Shared>, addr: &str, port: u16, fp_hint: &str, token: Option<String>) -> Result<String, String> {
    let (mut ws, fp) = connect(addr, port, fp_hint).await?;
    let (device_id, device_name) = {
        let s = shared.state.lock().await;
        (s.device_id.clone(), s.device_name.clone())
    };
    let nonce = hex(&rand::random::<[u8; 16]>());
    let mut req = json!({ "type": "pair_request", "v": 1, "device_id": device_id, "device_name": device_name, "client_nonce": nonce });
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        req["pairing_token"] = json!(t);
    }
    send(&mut ws, req).await?;
    let mut host_name = String::new();
    let device_token = loop {
        let m = recv(&mut ws, Duration::from_secs(130)).await?;
        if shared.status.lock().await.pairing.as_ref().is_none_or(|p| p.state == "cancelled") {
            return Err("cancelled".into());
        }
        match m["type"].as_str() {
            Some("pair_pending") => {
                host_name = m["host_name"].as_str().unwrap_or("").to_owned();
                let code = crate::tls::pairing_code(&fp, &nonce, m["host_nonce"].as_str().unwrap_or(""));
                if let Some(p) = shared.status.lock().await.pairing.as_mut() {
                    p.code = code;
                    p.host_name = host_name.clone();
                    p.state = "waiting".into();
                }
            }
            Some("pair_result") => {
                if m["accepted"] == true {
                    break m["device_token"].as_str().unwrap_or("").to_owned();
                }
                return Err(m["reason"].as_str().unwrap_or("the computer declined").to_owned());
            }
            Some("error") => return Err(m["message"].as_str().or(m["error"].as_str()).unwrap_or("refused").to_owned()),
            _ => {}
        }
    };
    if device_token.is_empty() {
        return Err("the computer sent no credential".into());
    }
    // the same connection carries on with hello: the computer's id and name
    let share = crate::state::Share::default();
    send(&mut ws, json!({ "type": "hello", "v": 1, "device_id": device_id, "token": device_token, "capabilities": capabilities(&share) })).await?;
    let ack = recv(&mut ws, Duration::from_secs(10)).await?;
    if ack["type"] != "hello_ack" {
        return Err(ack["message"].as_str().unwrap_or("the computer didn't accept the phone").to_owned());
    }
    let host_id = ack["host_id"].as_str().unwrap_or("").to_owned();
    if host_id.is_empty() {
        return Err("the computer has no id".into());
    }
    if let Some(n) = ack["host_name"].as_str().filter(|n| !n.is_empty()) {
        host_name = n.to_owned();
    }
    let _ = ws.close(None).await;
    let host = Host { host_id: host_id.clone(), name: host_name.clone(), fp, addr: addr.to_owned(), port, token: device_token, share };
    {
        let mut s = shared.state.lock().await;
        s.hosts.retain(|h| h.host_id != host_id);
        s.hosts.push(host);
        crate::state::save(&s);
    }
    tokio::spawn(run(shared.clone(), host_id));
    Ok(host_name)
}

/// What the connection is asked to do from outside
pub enum Out {
    SendFile(PathBuf),
    Unpair,
    /// what's shared changed: the computer is told on a new connection
    Reconnect,
}

/// A file going to the computer
struct Outgoing {
    id: String,
    file: std::fs::File,
    size: u64,
    sent: u64,
    acked: u64,
    hash: Sha256,
    accepted: bool,
    completed: bool,
}

/// A file coming from the computer
struct Incoming {
    id: String,
    name: String,
    size: u64,
    sha: String,
    part: PathBuf,
    file: std::fs::File,
    /// the next offset to ask for, and the asked ones not here yet
    next: u64,
    waiting: std::collections::BTreeSet<u64>,
    received: u64,
    /// when a piece last arrived (a stall asks again)
    last: Instant,
}

/// Pieces asked for at once
const WINDOW: usize = 4;

/// Ask for pieces until `WINDOW` are on their way
async fn pull_more(ws: &mut Socket, t: &mut Incoming) -> Result<(), String> {
    while t.waiting.len() < WINDOW && t.next < t.size {
        send(ws, json!({ "type": "file_pull", "v": 1, "transfer_id": t.id, "offset": t.next })).await?;
        t.waiting.insert(t.next);
        t.next += CHUNK as u64;
    }
    Ok(())
}

pub(crate) fn downloads() -> PathBuf {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join("Downloads")
}

/// A plain file name, never over an existing file ("name (1).ext")
pub(crate) fn free_name(dir: &Path, name: &str) -> PathBuf {
    let base: String = Path::new(name).file_name().and_then(|n| n.to_str()).unwrap_or("file").chars().filter(|c| *c != '/' && *c != '\0').collect();
    let base = if base.trim_matches('.').is_empty() { "file".to_owned() } else { base };
    let p = dir.join(&base);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (base.clone(), String::new()),
    };
    (1..1000).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

/// The lasting connection to a paired computer (until it is unpaired)
pub async fn run(shared: Arc<Shared>, host_id: String) {
    let (tx, mut rx) = mpsc::channel::<Out>(16);
    shared.outbox.lock().await.insert(host_id.clone(), tx);
    let mut backoff = 3u64;
    loop {
        let Some(host) = shared.state.lock().await.hosts.iter().find(|h| h.host_id == host_id).cloned() else { break };
        let started = Instant::now();
        let end = session(&shared, &host, &mut rx).await;
        set_connected(&shared, &host_id, false, end.as_ref().err().cloned()).await;
        match end {
            Ok(true) => break, // unpaired
            Ok(false) => continue, // asked to reconnect: at once
            Err(_) => {}
        }
        if started.elapsed() > Duration::from_secs(60) {
            backoff = 3;
        }
        // (the phone may have moved networks: woken early by a discovery of the computer)
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(60);
    }
    shared.outbox.lock().await.remove(&host_id);
}

async fn set_connected(shared: &Shared, host_id: &str, on: bool, error: Option<String>) {
    let mut st = shared.status.lock().await;
    let e = st.links.entry(host_id.to_owned()).or_default();
    e.connected = on;
    if let Some(err) = error {
        e.error = err;
    } else if on {
        e.error.clear();
    }
}

/// One connection: Ok(true) when the phone was unpaired (stop), else it ended (reconnect)
async fn session(shared: &Arc<Shared>, host: &Host, rx: &mut mpsc::Receiver<Out>) -> Result<bool, String> {
    let (mut ws, _) = connect(&host.addr, host.port, &host.fp).await?;
    let device_id = shared.state.lock().await.device_id.clone();
    send(&mut ws, json!({ "type": "hello", "v": 1, "device_id": device_id, "token": host.token, "capabilities": capabilities(&host.share) })).await?;
    let ack = recv(&mut ws, Duration::from_secs(10)).await?;
    match ack["type"].as_str() {
        Some("hello_ack") => {}
        Some("hello_reject") if ack["code"] == "not_paired" => {
            forget(shared, &host.host_id).await;
            return Err("The computer no longer knows this phone: pair again".into());
        }
        _ => return Err(ack["message"].as_str().or(ack["reason"].as_str()).unwrap_or("the computer refused the phone").to_owned()),
    }
    set_connected(shared, &host.host_id, true, None).await;
    let mut events = shared.events.subscribe();
    let mut sh = share_of(shared, &host.host_id).await;
    if sh.clipboard {
        send(&mut ws, json!({ "type": "clipboard_sync", "v": 1, "enabled": true })).await?;
    }
    send(&mut ws, json!({ "type": "sms_status", "v": 1, "enabled": sh.sms, "changed": false })).await?;
    // what was mirrored to this computer: key → (title, text)
    let mut mirrored: HashMap<String, (String, String)> = HashMap::new();
    let mut battery: Option<(u8, bool)> = None;
    let mut last_from_computer = String::new();
    let mut outgoing: Option<Outgoing> = None;
    // files waiting their turn (one goes at a time)
    let mut queue: std::collections::VecDeque<PathBuf> = Default::default();
    let mut incoming: HashMap<String, Incoming> = HashMap::new();
    let mut ping = tokio::time::interval(Duration::from_secs(60));
    ping.tick().await;
    let mut stall = tokio::time::interval(Duration::from_secs(1));
    // the phone's state as it is now (the bridge broadcasts on every change)
    if let Some(last) = shared.last.lock().await.clone() {
        apply(&mut ws, &sh, last, &mut mirrored, &mut battery, &mut last_from_computer).await?;
    }
    loop {
        tokio::select! {
            m = ws.next() => {
                let m = match m {
                    None => return Err("the computer closed the connection".into()),
                    Some(Err(e)) => return Err(e.to_string()),
                    Some(Ok(Ws::Text(t))) => match serde_json::from_str::<Value>(t.as_str()) { Ok(v) => v, Err(_) => continue },
                    Some(Ok(Ws::Close(_))) => return Err("the computer closed the connection".into()),
                    Some(Ok(_)) => continue,
                };
                sh = share_of(shared, &host.host_id).await;
                if std::env::var_os("ENZUI_LINK_TRACE").is_some() {
                    eprintln!("<- {} {}", m["type"], m["offset"]);
                }
                match m["type"].as_str().unwrap_or("") {
                    "clipboard" if sh.clipboard => {
                        let text = m["text"].as_str().unwrap_or("").to_owned();
                        if !text.is_empty() {
                            last_from_computer = text.clone();
                            bridge::set_clipboard(&text).await;
                        }
                    }
                    "notification_action" => {
                        let key = m["key"].as_str().unwrap_or("").to_owned();
                        let index: i32 = m["action_id"].as_str().and_then(|a| a.parse().ok()).unwrap_or(-1);
                        let text = m["text"].as_str().map(str::to_owned);
                        tokio::spawn(async move {
                            let _ = bridge::notif_action(&key, index, text.as_deref()).await;
                        });
                    }
                    "notification_dismiss" => {
                        let key = m["key"].as_str().unwrap_or("").to_owned();
                        tokio::spawn(async move { bridge::dismiss(&key).await });
                    }
                    "sms_request" => {
                        let id = m["request_id"].as_str().unwrap_or("").to_owned();
                        let result = if sh.sms { sms(&m["request"]).await } else { json!({ "ok": false, "error": "Text messages are turned off on the phone" }) };
                        send(&mut ws, json!({ "type": "sms_result", "v": 1, "request_id": id, "result": result })).await?;
                    }
                    "file_offer" => {
                        let id = m["transfer_id"].as_str().unwrap_or("").to_owned();
                        let size = m["size"].as_u64().unwrap_or(0);
                        let name = m["name"].as_str().unwrap_or("file").to_owned();
                        if !sh.files {
                            send(&mut ws, json!({ "type": "file_cancel", "v": 1, "transfer_id": id, "reason": "The phone doesn't take files from this computer" })).await?;
                            continue;
                        }
                        let dir = downloads();
                        let _ = std::fs::create_dir_all(&dir);
                        let part = dir.join(format!(".{}.part", id.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()));
                        match std::fs::File::create(&part) {
                            Ok(file) => {
                                let mut t = Incoming {
                                    id: id.clone(), name: name.clone(), size, sha: m["sha256"].as_str().unwrap_or("").to_ascii_lowercase(), part, file,
                                    next: 0, waiting: Default::default(), received: 0, last: Instant::now(),
                                };
                                note_transfer(shared, &id, &name, "in", size, 0, "receiving").await;
                                pull_more(&mut ws, &mut t).await?;
                                if size == 0 {
                                    finish_incoming(&mut ws, shared, t).await?;
                                } else {
                                    incoming.insert(id, t);
                                }
                            }
                            Err(e) => {
                                send(&mut ws, json!({ "type": "file_cancel", "v": 1, "transfer_id": id, "reason": e.to_string() })).await?;
                            }
                        }
                    }
                    "file_data" => {
                        let id = m["transfer_id"].as_str().unwrap_or("").to_owned();
                        let Some(mut t) = incoming.remove(&id) else { continue };
                        let offset = m["offset"].as_u64().unwrap_or(0);
                        if !t.waiting.remove(&offset) {
                            // (a piece asked for twice: already here)
                            incoming.insert(id, t);
                            continue;
                        }
                        t.last = Instant::now();
                        let data = base64::engine::general_purpose::STANDARD.decode(m["data"].as_str().unwrap_or("")).unwrap_or_default();
                        let ok = t.file.seek(SeekFrom::Start(offset)).and_then(|_| t.file.write_all(&data)).is_ok();
                        if !ok {
                            let _ = std::fs::remove_file(&t.part);
                            note_transfer(shared, &id, &t.name, "in", t.size, t.received, "failed").await;
                            send(&mut ws, json!({ "type": "file_cancel", "v": 1, "transfer_id": id, "reason": "The phone couldn't save it" })).await?;
                            continue;
                        }
                        t.received += data.len() as u64;
                        note_transfer(shared, &id, &t.name, "in", t.size, t.received, "receiving").await;
                        if t.received >= t.size {
                            finish_incoming(&mut ws, shared, t).await?;
                        } else {
                            pull_more(&mut ws, &mut t).await?;
                            incoming.insert(id, t);
                        }
                    }
                    "file_cancelled" | "file_error" => {
                        let id = m["transfer_id"].as_str().unwrap_or("").to_owned();
                        if let Some(t) = incoming.remove(&id) {
                            let _ = std::fs::remove_file(&t.part);
                            note_transfer(shared, &id, &t.name, "in", t.size, t.received, "failed").await;
                        }
                        if outgoing.as_ref().is_some_and(|o| o.id == id) {
                            let o = outgoing.take();
                            if let Some(o) = o {
                                note_transfer(shared, &id, "", "out", o.size, o.acked, "failed").await;
                            }
                        }
                    }
                    "file_accepted" | "file_progress" => {
                        if let Some(o) = outgoing.as_mut().filter(|o| m["transfer_id"] == o.id.as_str()) {
                            o.accepted = true;
                            if let Some(r) = m["received"].as_u64() {
                                o.acked = r;
                            }
                            note_transfer(shared, &o.id, "", "out", o.size, o.acked, "sending").await;
                            pump(&mut ws, o).await?;
                        }
                    }
                    "file_saved" => {
                        if let Some(o) = outgoing.take() {
                            note_transfer(shared, &o.id, m["name"].as_str().unwrap_or(""), "out", o.size, o.size, "done").await;
                        }
                    }
                    "unpaired" => {
                        forget(shared, &host.host_id).await;
                        return Ok(true);
                    }
                    "hello_reject" => {
                        forget(shared, &host.host_id).await;
                        return Ok(true);
                    }
                    _ => {}
                }
            }
            e = events.recv() => {
                match e {
                    Ok(ev) => {
                        sh = share_of(shared, &host.host_id).await;
                        apply(&mut ws, &sh, ev, &mut mirrored, &mut battery, &mut last_from_computer).await?;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return Err("stopped".into()),
                }
            }
            o = rx.recv() => {
                match o {
                    Some(Out::Unpair) => {
                        let _ = send(&mut ws, json!({ "type": "unpair", "v": 1 })).await;
                        let _ = recv(&mut ws, Duration::from_secs(3)).await;
                        forget(shared, &host.host_id).await;
                        return Ok(true);
                    }
                    Some(Out::Reconnect) => {
                        let _ = ws.close(None).await;
                        return Ok(false);
                    }
                    Some(Out::SendFile(path)) => {
                        if queue.len() < 64 {
                            queue.push_back(path);
                        }
                    }
                    None => return Err("stopped".into()),
                }
            }
            _ = stall.tick() => {
                // the next file, when none is going
                while outgoing.is_none() && let Some(path) = queue.pop_front() {
                    let Ok(file) = std::fs::File::open(&path) else { continue };
                    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
                    let id = hex(&rand::random::<[u8; 12]>());
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_owned();
                    note_transfer(shared, &id, &name, "out", size, 0, "offered").await;
                    send(&mut ws, json!({ "type": "file_offer", "v": 1, "transfer_id": id, "name": name, "size": size })).await?;
                    outgoing = Some(Outgoing { id, file, size, sent: 0, acked: 0, hash: Sha256::new(), accepted: false, completed: false });
                }
                // pieces that didn't come: asked again
                for t in incoming.values_mut().filter(|t| !t.waiting.is_empty() && t.last.elapsed() > Duration::from_secs(3)) {
                    t.last = Instant::now();
                    for off in t.waiting.clone() {
                        send(&mut ws, json!({ "type": "file_pull", "v": 1, "transfer_id": t.id, "offset": off })).await?;
                    }
                }
            }
            _ = ping.tick() => {
                let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
                send(&mut ws, json!({ "type": "ping", "v": 1, "timestamp_ms": ms })).await?;
            }
        }
    }
}

async fn share_of(shared: &Shared, id: &str) -> crate::state::Share {
    shared.state.lock().await.hosts.iter().find(|h| h.host_id == id).map(|h| h.share.clone()).unwrap_or_default()
}

/// Send pieces of the outgoing file while fewer than eight wait for the computer; then complete
async fn pump(ws: &mut Socket, o: &mut Outgoing) -> Result<(), String> {
    while o.accepted && o.sent < o.size && o.sent < o.acked + (8 * CHUNK) as u64 {
        let mut buf = vec![0u8; CHUNK.min((o.size - o.sent) as usize)];
        if o.file.read_exact(&mut buf).is_err() {
            return send(ws, json!({ "type": "file_cancel", "v": 1, "transfer_id": o.id, "reason": "The phone couldn't read the file" })).await;
        }
        o.hash.update(&buf);
        let data = base64::engine::general_purpose::STANDARD.encode(&buf);
        send(ws, json!({ "type": "file_chunk", "v": 1, "transfer_id": o.id, "offset": o.sent, "data": data })).await?;
        o.sent += buf.len() as u64;
    }
    if o.accepted && o.sent >= o.size && !o.completed {
        o.completed = true;
        let sha = hex(&o.hash.clone().finalize());
        send(ws, json!({ "type": "file_complete", "v": 1, "transfer_id": o.id, "sha256": sha })).await?;
    }
    Ok(())
}

async fn finish_incoming(ws: &mut Socket, shared: &Shared, mut t: Incoming) -> Result<(), String> {
    let _ = t.file.flush();
    let good = std::fs::File::open(&t.part)
        .and_then(|mut f| {
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(hex(&h.finalize()))
        })
        .map(|sum| t.sha.is_empty() || sum == t.sha)
        .unwrap_or(false);
    if !good {
        let _ = std::fs::remove_file(&t.part);
        note_transfer(shared, &t.id, &t.name, "in", t.size, t.received, "failed").await;
        return send(ws, json!({ "type": "file_cancel", "v": 1, "transfer_id": t.id, "reason": "The file arrived damaged" })).await;
    }
    let dest = free_name(&downloads(), &t.name);
    if std::fs::rename(&t.part, &dest).is_err() {
        let _ = std::fs::remove_file(&t.part);
        note_transfer(shared, &t.id, &t.name, "in", t.size, t.received, "failed").await;
        return send(ws, json!({ "type": "file_cancel", "v": 1, "transfer_id": t.id, "reason": "The phone couldn't save it" })).await;
    }
    // (the enzim apps' user reads Downloads too)
    let _ = std::fs::set_permissions(&dest, std::os::unix::fs::PermissionsExt::from_mode(0o644));
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
    note_transfer(shared, &t.id, &name, "in", t.size, t.size, "done").await;
    send(ws, json!({ "type": "file_received", "v": 1, "transfer_id": t.id })).await
}

/// A transfer's progress in the status (also LocalSend's)
pub(crate) async fn note(shared: &Shared, id: &str, name: &str, dir: &str, size: u64, done: u64, state: &str) {
    note_transfer(shared, id, name, dir, size, done, state).await
}

async fn note_transfer(shared: &Shared, id: &str, name: &str, dir: &str, size: u64, done: u64, state: &str) {
    let mut st = shared.status.lock().await;
    let t = st.transfers.entry(id.to_owned()).or_insert_with(|| Transfer { name: name.to_owned(), direction: dir.to_owned(), size, ..Default::default() });
    if !name.is_empty() {
        t.name = name.to_owned();
    }
    t.done = done;
    t.state = state.to_owned();
    t.at = Instant::now();
    // (the last few only)
    if st.transfers.len() > 12 {
        let oldest = st.transfers.iter().min_by_key(|(_, t)| t.at).map(|(k, _)| k.clone());
        if let Some(k) = oldest {
            st.transfers.remove(&k);
        }
    }
}

/// The phone's state into the connection: notifications mirrored (added, changed, gone), the
/// battery, text copied on the phone
async fn apply(
    ws: &mut Socket,
    share: &crate::state::Share,
    ev: bridge::Event,
    mirrored: &mut HashMap<String, (String, String)>,
    battery: &mut Option<(u8, bool)>,
    last_from_computer: &mut String,
) -> Result<(), String> {
    match ev {
        bridge::Event::State { notifications, battery: b } => {
            if *battery != Some(b) && b.0 > 0 {
                *battery = Some(b);
                send(ws, json!({ "type": "phone_status", "v": 1, "battery": b.0, "charging": b.1 })).await?;
            }
            if !share.notifications {
                for key in std::mem::take(mirrored).into_keys() {
                    send(ws, json!({ "type": "phone_notification_removed", "v": 1, "key": key })).await?;
                }
                return Ok(());
            }
            let shown: Vec<&Notif> = notifications.iter().filter(|n| n.clearable && !OWN_PACKAGES.contains(&n.package.as_str())).take(40).collect();
            for n in &shown {
                let now = (n.title.clone(), n.text.clone());
                if mirrored.get(&n.key) == Some(&now) {
                    continue;
                }
                let actions: Vec<Value> = n.actions.iter().map(|(i, t, r)| json!({ "id": i.to_string(), "title": t, "reply": r })).collect();
                send(
                    ws,
                    json!({ "type": "phone_notification", "v": 1, "key": n.key, "app": n.package, "app_name": n.app, "title": n.title, "text": n.text, "actions": actions }),
                )
                .await?;
                mirrored.insert(n.key.clone(), now);
            }
            let gone: Vec<String> = mirrored.keys().filter(|k| !shown.iter().any(|n| &n.key == *k)).cloned().collect();
            for key in gone {
                mirrored.remove(&key);
                send(ws, json!({ "type": "phone_notification_removed", "v": 1, "key": key })).await?;
            }
        }
        bridge::Event::Clipboard(text) => {
            if share.clipboard && !text.is_empty() && text != *last_from_computer && text.len() <= 48 * 1024 {
                send(ws, json!({ "type": "clipboard", "v": 1, "text": text })).await?;
            }
        }
    }
    Ok(())
}

/// A conversation's id: the other party's number, digits only, as a number the desktop keeps
fn thread_id(address: &str) -> i64 {
    let digits: String = address.chars().filter(|c| c.is_ascii_digit()).collect();
    let key = if digits.len() >= 7 { digits[digits.len() - 9.min(digits.len())..].to_owned() } else { address.to_lowercase() };
    let h = Sha256::digest(key.as_bytes());
    (u64::from_be_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]]) >> 12) as i64
}

/// The computer's Messages: conversations, one conversation, send
async fn sms(req: &Value) -> Value {
    match req["op"].as_str() {
        Some("conversations") => {
            let limit = req["limit"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
            let list = match bridge::sms_list().await {
                Ok(l) => l,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let names: HashMap<i64, String> = bridge::contacts().await.into_iter().map(|(n, name)| (thread_id(&n), name)).collect();
            let mut seen: Vec<i64> = Vec::new();
            let mut out = Vec::new();
            for (addr, body, date, incoming) in &list {
                let id = thread_id(addr);
                if seen.contains(&id) {
                    continue;
                }
                seen.push(id);
                if out.len() >= limit {
                    break;
                }
                let mut c = json!({ "thread_id": id, "address": addr, "snippet": body.chars().take(160).collect::<String>(), "date": date, "sent": !incoming, "unread": 0 });
                if let Some(n) = names.get(&id) {
                    c["name"] = json!(n);
                }
                out.push(c);
            }
            json!({ "ok": true, "conversations": out })
        }
        Some("thread") => {
            let Some(id) = req["thread_id"].as_i64() else { return json!({ "ok": false, "error": "thread_id is required" }) };
            let limit = req["limit"].as_u64().unwrap_or(80).clamp(1, 300) as usize;
            let list = match bridge::sms_list().await {
                Ok(l) => l,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let mut size = 0usize;
            let mut rows: Vec<Value> = Vec::new();
            for (i, (addr, body, date, incoming)) in list.iter().enumerate() {
                if thread_id(addr) != id {
                    continue;
                }
                if rows.len() >= limit || size > 90_000 {
                    break;
                }
                let body: String = body.chars().take(4000).collect();
                size += body.len() * 2 + 120;
                rows.push(json!({ "id": i as i64 + 1, "address": addr, "body": body, "date": date, "sent": !incoming, "status": "done" }));
            }
            rows.reverse();
            json!({ "ok": true, "messages": rows })
        }
        Some("send") => {
            let address = req["address"].as_str().unwrap_or("").trim().to_owned();
            let text = req["text"].as_str().unwrap_or("").to_owned();
            if address.is_empty() || address.len() > 64 || text.trim().is_empty() || text.len() > 5000 {
                return json!({ "ok": false, "error": "Give a phone number and a message" });
            }
            match bridge::send_sms(&address, &text).await {
                Ok(()) => json!({ "ok": true }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        _ => json!({ "ok": false, "error": "Unknown request" }),
    }
}

/// The computer is forgotten: its credential, its status
pub async fn forget(shared: &Shared, host_id: &str) {
    let mut s = shared.state.lock().await;
    s.hosts.retain(|h| h.host_id != host_id);
    crate::state::save(&s);
    shared.status.lock().await.links.remove(host_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_number_same_thread() {
        assert_eq!(thread_id("+353 87 555 0194"), thread_id("0875550194"));
        assert_ne!(thread_id("0875550194"), thread_id("0861234567"));
        assert!(thread_id("Vodafone") > 0);
    }

    #[test]
    fn names_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("enzimos-link-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert_eq!(free_name(&dir, "a.txt"), dir.join("a (1).txt"));
        assert_eq!(free_name(&dir, "../../etc/passwd"), dir.join("passwd"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
