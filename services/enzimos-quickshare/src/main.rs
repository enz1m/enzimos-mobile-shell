//! enzimos-quickshare: Quick Share (Android's nearby sharing, Pixel and others with Google's
//! services) on the phone's network, with rquickshare's protocol library (rqs_lib, GPL-3.0; this
//! service is GPL-3.0 too, a program of its own). Android phones nearby see this one in their share
//! sheet and send to it (each transfer waits for Accept on the phone, its PIN shown); this phone
//! sends to Android phones it sees.
//!
//! Control socket `/tmp/enzimos-quickshare/control.sock`, a JSON line each way:
//!   {"cmd":"status"}                       devices seen, transfers (with their PIN and state)
//!   {"cmd":"answer","id","accept"}         accept / decline an incoming transfer
//!   {"cmd":"send","to","paths":[…]}        files to a device seen
//!   {"cmd":"discover","on"}                look for devices (while the share sheet is open)
//!   {"cmd":"quit"}                         end (Quick Share turned off)

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rqs_lib::channel::{ChannelAction, ChannelDirection, ChannelMessage, TransferType};
use rqs_lib::{EndpointInfo, OutboundPayload, SendInfo, State, Visibility, RQS};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::{broadcast, mpsc, Mutex};

const CONTROL: &str = "/tmp/enzimos-quickshare/control.sock";

#[derive(Default)]
struct Status {
    peers: HashMap<String, (EndpointInfo, Instant)>,
    transfers: HashMap<String, (ChannelMessage, Instant)>,
}

/// The name Android shows: Quick Share takes it from the host name, so this process gets a host
/// name of its own (a UTS namespace: nothing else on the phone sees it)
fn take_name() {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let name = std::fs::read(format!("{home}/.local/state/enzimos-mobile/link.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["device_name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "enzimOS phone".into());
    // (a DNS label: no spaces or dots)
    let label: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).take(40).collect();
    // SAFETY: a new UTS namespace for this process, then its host name (root may do both)
    unsafe {
        if libc::unshare(libc::CLONE_NEWUTS) == 0 {
            libc::sethostname(label.as_ptr().cast(), label.len());
        }
    }
}

fn main() {
    // (before any thread starts: a namespace belongs to the thread that made it and those it starts)
    take_name();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    match rt {
        Ok(rt) => rt.block_on(run()),
        Err(e) => eprintln!("enzimos-quickshare: {e}"),
    }
}

async fn run() {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let mut rqs = RQS::new(Visibility::Visible, None, Some(format!("{home}/Downloads").into()));
    let (send_tx, _ble) = match rqs.run().await {
        Ok(x) => x,
        Err(e) => {
            eprintln!("enzimos-quickshare: {e}");
            std::process::exit(1);
        }
    };
    let status = Arc::new(Mutex::new(Status::default()));
    // transfers as the library reports them
    {
        let status = status.clone();
        let mut rx = rqs.message_sender.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(m) if m.direction == ChannelDirection::LibToFront => {
                        let mut s = status.lock().await;
                        s.transfers.insert(m.id.clone(), (m, Instant::now()));
                        s.transfers.retain(|_, t| t.1.elapsed() < Duration::from_secs(600));
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
        });
    }
    let (disc_tx, _) = broadcast::channel::<EndpointInfo>(32);
    {
        let status = status.clone();
        let mut rx = disc_tx.subscribe();
        tokio::spawn(async move {
            while let Ok(e) = rx.recv().await {
                let mut s = status.lock().await;
                if e.present == Some(false) {
                    s.peers.remove(&e.id);
                } else {
                    s.peers.insert(e.id.clone(), (e, Instant::now()));
                }
            }
        });
    }
    let rqs = Arc::new(Mutex::new(rqs));
    if let Err(e) = control(rqs, status, send_tx, disc_tx).await {
        eprintln!("enzimos-quickshare: control socket: {e}");
        std::process::exit(1);
    }
}

async fn control(
    rqs: Arc<Mutex<RQS>>,
    status: Arc<Mutex<Status>>,
    send_tx: mpsc::Sender<SendInfo>,
    disc_tx: broadcast::Sender<EndpointInfo>,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // (another path for a second copy, e.g. a test peer on a computer)
    let control = std::env::var("ENZUI_QUICKSHARE_CONTROL").unwrap_or_else(|_| CONTROL.into());
    let dir = std::path::Path::new(&control).parent().unwrap_or(std::path::Path::new("/tmp"));
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let _ = std::fs::remove_file(&control);
    let listener = UnixListener::bind(&control)?;
    loop {
        let (stream, _) = listener.accept().await?;
        let (rqs, status, send_tx, disc_tx) = (rqs.clone(), status.clone(), send_tx.clone(), disc_tx.clone());
        tokio::spawn(async move {
            let (r, mut w) = stream.into_split();
            let mut lines = BufReader::new(r).lines();
            while let Ok(Ok(Some(line))) = tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await {
                let reply = match serde_json::from_str::<Value>(line.trim()) {
                    Ok(req) => handle(&rqs, &status, &send_tx, &disc_tx, req).await,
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

fn state_name(s: &Option<State>) -> &'static str {
    match s {
        Some(State::WaitingForUserConsent) => "asking",
        Some(State::ReceivingFiles) => "receiving",
        Some(State::SendingFiles) => "sending",
        Some(State::Finished) => "done",
        Some(State::Rejected) => "declined",
        Some(State::Cancelled) => "cancelled",
        Some(State::Disconnected) => "failed",
        _ => "connecting",
    }
}

async fn handle(
    rqs: &Arc<Mutex<RQS>>,
    status: &Arc<Mutex<Status>>,
    send_tx: &mpsc::Sender<SendInfo>,
    disc_tx: &broadcast::Sender<EndpointInfo>,
    req: Value,
) -> Value {
    match req["cmd"].as_str().unwrap_or("") {
        "status" => {
            let s = status.lock().await;
            let peers: Vec<Value> = s
                .peers
                .values()
                .filter(|(_, t)| t.elapsed() < Duration::from_secs(300))
                .map(|(e, _)| json!({ "id": e.id, "name": e.name, "ip": e.ip }))
                .collect();
            let transfers: Vec<Value> = s
                .transfers
                .values()
                .map(|(m, at)| {
                    let meta = m.meta.as_ref();
                    json!({
                        "id": m.id,
                        "direction": if m.rtype == Some(TransferType::Outbound) { "out" } else { "in" },
                        "state": state_name(&m.state),
                        "from": meta.and_then(|x| x.source.as_ref()).map(|s| s.name.clone()),
                        "pin": meta.and_then(|x| x.pin_code.clone()),
                        "files": meta.and_then(|x| x.files.clone()).unwrap_or_default(),
                        "text": meta.and_then(|x| x.text_description.clone()),
                        "total": meta.map(|x| x.total_bytes),
                        "done": meta.map(|x| x.ack_bytes),
                        "secs_ago": at.elapsed().as_secs(),
                    })
                })
                .collect();
            json!({ "ok": true, "peers": peers, "transfers": transfers })
        }
        "answer" => {
            let id = req["id"].as_str().unwrap_or("").to_owned();
            let action = if req["accept"] == true { ChannelAction::AcceptTransfer } else { ChannelAction::RejectTransfer };
            let msg = ChannelMessage { id, direction: ChannelDirection::FrontToLib, action: Some(action), ..Default::default() };
            let _ = rqs.lock().await.message_sender.send(msg);
            json!({ "ok": true })
        }
        "discover" => {
            let mut r = rqs.lock().await;
            if req["on"] == true {
                match r.discovery(disc_tx.clone()) {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                }
            } else {
                r.stop_discovery();
                json!({ "ok": true })
            }
        }
        "send" => {
            let to = req["to"].as_str().unwrap_or("");
            let paths: Vec<String> = req["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_owned)).collect()).unwrap_or_default();
            let peer = status.lock().await.peers.get(to).map(|p| p.0.clone());
            let Some(peer) = peer else { return json!({ "ok": false, "error": "That device isn't nearby any more" }) };
            let (Some(ip), Some(port)) = (peer.ip.clone(), peer.port.clone()) else { return json!({ "ok": false, "error": "no address" }) };
            let info = SendInfo { id: peer.id.clone(), name: peer.name.clone().unwrap_or_default(), addr: format!("{ip}:{port}"), ob: OutboundPayload::Files(paths) };
            match send_tx.send(info).await {
                Ok(()) => json!({ "ok": true }),
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            }
        }
        // (Quick Share turned off in Settings)
        "quit" => std::process::exit(0),
        _ => json!({ "ok": false, "error": "Unknown command" }),
    }
}
