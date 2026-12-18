//! Nearby sharing with LocalSend (an open protocol with apps for Android, iOS, Windows, macOS and
//! Linux): devices announce themselves by multicast on the network, files go over HTTPS. This phone
//! shows the devices it sees, sends files to them and receives files sent to it — each incoming
//! transfer waits for the person to accept it on the phone.
//!
//! Protocol v2: UDP 224.0.0.167:53317 announcements; HTTPS on port 53317 with a self-signed
//! certificate (its SHA-256 is the device's fingerprint): /api/localsend/v2/register,
//! /prepare-upload, /upload, /cancel.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Mutex, oneshot};

use crate::{Shared, hex};

const PORT: u16 = 53317;
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
const API: &str = "/api/localsend/v2";

#[derive(Clone)]
pub struct Peer {
    pub alias: String,
    pub model: String,
    pub kind: String,
    pub fingerprint: String,
    pub ip: String,
    pub port: u16,
    pub https: bool,
    pub seen: Instant,
}

pub struct Incoming {
    pub session: String,
    pub from: String,
    /// (file id, name, size, token)
    pub files: Vec<(String, String, u64, String)>,
    /// asking | receiving | done | declined | failed | cancelled
    pub state: String,
    pub received: u64,
    pub at: Instant,
    answer: Option<oneshot::Sender<bool>>,
}

#[derive(Default)]
pub struct Ls {
    pub peers: HashMap<String, Peer>,
    pub incoming: Option<Incoming>,
    pub fingerprint: String,
    pub running: bool,
}

/// Our certificate (made once, kept with the phone's Phone Link state) and its fingerprint
fn identity() -> Result<(Vec<u8>, Vec<u8>), String> {
    let dir = crate::state::path().parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    let (cp, kp) = (dir.join("localsend-cert.der"), dir.join("localsend-key.der"));
    if let (Ok(c), Ok(k)) = (std::fs::read(&cp), std::fs::read(&kp)) {
        return Ok((c, k));
    }
    let cert = rcgen::generate_simple_self_signed(vec!["localsend".to_owned()]).map_err(|e| e.to_string())?;
    let (c, k) = (cert.cert.der().to_vec(), cert.key_pair.serialize_der());
    let _ = std::fs::create_dir_all(&dir);
    use std::os::unix::fs::OpenOptionsExt;
    let write = |p: &PathBuf, b: &[u8]| {
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(p).and_then(|mut f| std::io::Write::write_all(&mut f, b))
    };
    write(&cp, &c).map_err(|e| e.to_string())?;
    write(&kp, &k).map_err(|e| e.to_string())?;
    Ok((c, k))
}

async fn info(shared: &Shared, announce: Option<bool>) -> Value {
    let alias = shared.state.lock().await.device_name.clone();
    let fp = shared.ls.lock().await.fingerprint.clone();
    let mut v = json!({
        "alias": alias, "version": "2.1", "deviceModel": "enzimOS", "deviceType": "mobile",
        "fingerprint": fp, "port": PORT, "protocol": "https", "download": false,
    });
    if let Some(a) = announce {
        v["announce"] = json!(a);
    }
    v
}

fn peer_from(v: &Value, ip: &str) -> Option<Peer> {
    Some(Peer {
        alias: v["alias"].as_str()?.chars().take(64).collect(),
        model: v["deviceModel"].as_str().unwrap_or("").chars().take(64).collect(),
        kind: v["deviceType"].as_str().unwrap_or("").to_owned(),
        fingerprint: v["fingerprint"].as_str()?.chars().take(128).collect(),
        ip: ip.to_owned(),
        port: v["port"].as_u64().map(|p| p as u16).unwrap_or(PORT),
        https: v["protocol"].as_str() != Some("http"),
        seen: Instant::now(),
    })
}

/// Run nearby sharing (discovery, the HTTPS server) for as long as the service runs
pub async fn run(shared: Arc<Shared>) {
    let (cert, key) = match identity() {
        Ok(x) => x,
        Err(e) => return eprintln!("localsend: no certificate: {e}"),
    };
    shared.ls.lock().await.fingerprint = hex(&Sha256::digest(&cert));
    let tls = match server_tls(cert, key) {
        Ok(t) => t,
        Err(e) => return eprintln!("localsend: {e}"),
    };
    let listener = match TcpListener::bind(("0.0.0.0", PORT)).await {
        Ok(l) => l,
        Err(e) => return eprintln!("localsend: port {PORT}: {e}"),
    };
    shared.ls.lock().await.running = true;
    tokio::spawn(discover(shared.clone()));
    loop {
        let Ok((tcp, addr)) = listener.accept().await else { continue };
        let (shared, tls) = (shared.clone(), tls.clone());
        tokio::spawn(async move {
            if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(10), tls.accept(tcp)).await {
                let _ = serve(shared, stream, addr).await;
            }
        });
    }
}

fn server_tls(cert: Vec<u8>, key: Vec<u8>) -> Result<tokio_rustls::TlsAcceptor, String> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(
            vec![rustls::pki_types::CertificateDer::from(cert)],
            rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(key)),
        )
        .map_err(|e| e.to_string())?;
    Ok(tokio_rustls::TlsAcceptor::from(Arc::new(config)))
}

/// Multicast announcements: ours now and then, others' answered with a register
async fn discover(shared: Arc<Shared>) {
    let sock = match bind_multicast() {
        Ok(s) => s,
        Err(e) => return eprintln!("localsend: discovery: {e}"),
    };
    let mut buf = vec![0u8; 4096];
    let mut announce = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = announce.tick() => {
                let v = info(&shared, Some(true)).await;
                let _ = sock.send_to(v.to_string().as_bytes(), (GROUP, PORT)).await;
            }
            r = sock.recv_from(&mut buf) => {
                let Ok((n, from)) = r else { continue };
                let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
                let ip = from.ip().to_string();
                let Some(peer) = peer_from(&v, &ip) else { continue };
                if peer.fingerprint == shared.ls.lock().await.fingerprint {
                    continue; // ourselves
                }
                if v["announce"] == true {
                    // the newcomer learns about us: register with it (else a multicast answer)
                    let shared2 = shared.clone();
                    let p2 = peer.clone();
                    tokio::spawn(async move {
                        let body = info(&shared2, None).await;
                        if request(&p2, "POST", &format!("{API}/register"), &body.to_string()).await.is_err() {
                            if let Ok(s) = UdpSocket::bind("0.0.0.0:0").await {
                                let _ = s.send_to(info(&shared2, Some(false)).await.to_string().as_bytes(), (GROUP, PORT)).await;
                            }
                        }
                    });
                }
                shared.ls.lock().await.peers.insert(peer.fingerprint.clone(), peer);
            }
        }
    }
}

fn bind_multicast() -> std::io::Result<UdpSocket> {
    use std::os::fd::FromRawFd;
    // SAFETY: a new socket, its options and bind with valid arguments
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let one: libc::c_int = 1;
    unsafe {
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, (&one as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as u32);
    }
    let std_sock = unsafe { std::net::UdpSocket::from_raw_fd(fd) };
    let addr: SocketAddr = (Ipv4Addr::UNSPECIFIED, PORT).into();
    let sa = socket2_addr(addr);
    // SAFETY: binding the socket made above
    if unsafe { libc::bind(fd, (&sa as *const libc::sockaddr_in).cast(), std::mem::size_of::<libc::sockaddr_in>() as u32) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    std_sock.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)?;
    let _ = std_sock.set_multicast_loop_v4(false);
    UdpSocket::from_std(std_sock)
}

fn socket2_addr(a: SocketAddr) -> libc::sockaddr_in {
    let SocketAddr::V4(v4) = a else { unreachable!("v4 only") };
    libc::sockaddr_in {
        sin_family: libc::AF_INET as libc::sa_family_t,
        sin_port: v4.port().to_be(),
        sin_addr: libc::in_addr { s_addr: u32::from_ne_bytes(v4.ip().octets()) },
        sin_zero: [0; 8],
    }
}

/// One HTTP request to a peer (its certificate is self-signed: taken as presented, as LocalSend
/// does): status and body
async fn request(peer: &Peer, method: &str, path: &str, body: &str) -> Result<(u16, String), String> {
    let tcp = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect((peer.ip.as_str(), peer.port)))
        .await
        .map_err(|_| "the device didn't answer".to_owned())?
        .map_err(|e| e.to_string())?;
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        peer.ip,
        peer.port,
        body.len()
    );
    if peer.https {
        let (tls, _) = crate::tls::connector("")?;
        let name = rustls::pki_types::ServerName::try_from("localsend".to_owned()).map_err(|e| e.to_string())?;
        let mut s = tls.connect(name, tcp).await.map_err(|e| e.to_string())?;
        exchange(&mut s, &head, body.as_bytes()).await
    } else {
        let mut s = tcp;
        exchange(&mut s, &head, body.as_bytes()).await
    }
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, head: &str, body: &[u8]) -> Result<(u16, String), String> {
    s.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
    s.write_all(body).await.map_err(|e| e.to_string())?;
    s.flush().await.map_err(|e| e.to_string())?;
    read_response(s).await
}

async fn read_response<S: AsyncRead + Unpin>(s: &mut S) -> Result<(u16, String), String> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let n = tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), s.read(&mut tmp))
            .await
            .map_err(|_| "the device stopped answering".to_owned())?
            .unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.len() > 1 << 20 {
            break;
        }
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut resp = httparse::Response::new(&mut headers);
        if let Ok(httparse::Status::Complete(off)) = resp.parse(&buf) {
            let len = resp.headers.iter().find(|h| h.name.eq_ignore_ascii_case("content-length")).and_then(|h| std::str::from_utf8(h.value).ok()?.trim().parse::<usize>().ok());
            if len.is_some_and(|l| buf.len() >= off + l) || len == Some(0) {
                break;
            }
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut resp = httparse::Response::new(&mut headers);
    match resp.parse(&buf) {
        Ok(httparse::Status::Complete(off)) => Ok((resp.code.unwrap_or(0), String::from_utf8_lossy(&buf[off..]).into_owned())),
        _ => Err("no answer".into()),
    }
}

/// Send one file to a nearby device (its transfer shows in the status)
pub async fn send(shared: Arc<Shared>, fingerprint: String, path: PathBuf) -> Result<(), String> {
    let peer = shared.ls.lock().await.peers.get(&fingerprint).cloned().ok_or("That device isn't nearby any more")?;
    let meta = tokio::fs::metadata(&path).await.map_err(|e| e.to_string())?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_owned();
    let id = hex(&rand::random::<[u8; 8]>());
    let body = json!({
        "info": info(&shared, None).await,
        "files": { id.clone(): { "id": id, "fileName": name, "size": meta.len(), "fileType": "application/octet-stream" } },
    });
    let tid = format!("ls-{id}");
    crate::host::note(&shared, &tid, &name, "out", meta.len(), 0, "asking").await;
    let (code, reply) = request(&peer, "POST", &format!("{API}/prepare-upload"), &body.to_string()).await?;
    match code {
        200 => {}
        204 => return Ok(()),
        403 => {
            crate::host::note(&shared, &tid, &name, "out", meta.len(), 0, "declined").await;
            return Err(format!("{} declined", peer.alias));
        }
        409 => return Err(format!("{} is busy with another transfer", peer.alias)),
        c => return Err(format!("{} said {c}", peer.alias)),
    }
    let v: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    let session = v["sessionId"].as_str().ok_or("no session")?.to_owned();
    let token = v["files"][&id].as_str().ok_or("no token")?.to_owned();
    crate::host::note(&shared, &tid, &name, "out", meta.len(), 0, "sending").await;
    let path_q = format!("{API}/upload?sessionId={session}&fileId={id}&token={token}");
    let head = format!(
        "POST {path_q} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        peer.ip,
        peer.port,
        meta.len()
    );
    let tcp = TcpStream::connect((peer.ip.as_str(), peer.port)).await.map_err(|e| e.to_string())?;
    let result = if peer.https {
        let (tls, _) = crate::tls::connector("")?;
        let sname = rustls::pki_types::ServerName::try_from("localsend".to_owned()).map_err(|e| e.to_string())?;
        let mut s = tls.connect(sname, tcp).await.map_err(|e| e.to_string())?;
        upload(&shared, &mut s, &head, &path, &tid, &name, meta.len()).await
    } else {
        let mut s = tcp;
        upload(&shared, &mut s, &head, &path, &tid, &name, meta.len()).await
    };
    let ok = matches!(result, Ok(200));
    crate::host::note(&shared, &tid, &name, "out", meta.len(), if ok { meta.len() } else { 0 }, if ok { "done" } else { "failed" }).await;
    result.and_then(|c| if c == 200 { Ok(()) } else { Err(format!("{} said {c}", peer.alias)) })
}

async fn upload<S: AsyncRead + AsyncWrite + Unpin>(shared: &Shared, s: &mut S, head: &str, path: &PathBuf, tid: &str, name: &str, size: u64) -> Result<u16, String> {
    s.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut f = tokio::fs::File::open(path).await.map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut sent = 0u64;
    let mut last = Instant::now();
    loop {
        let n = f.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        s.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
        sent += n as u64;
        if last.elapsed() > Duration::from_millis(400) {
            last = Instant::now();
            crate::host::note(shared, tid, name, "out", size, sent, "sending").await;
        }
    }
    s.flush().await.map_err(|e| e.to_string())?;
    read_response(s).await.map(|r| r.0)
}

/// The person's answer to an incoming transfer
pub async fn answer(shared: &Shared, accept: bool) {
    let mut ls = shared.ls.lock().await;
    if let Some(inc) = ls.incoming.as_mut()
        && let Some(tx) = inc.answer.take()
    {
        let _ = tx.send(accept);
        inc.state = if accept { "receiving".into() } else { "declined".into() };
    }
}

/// One HTTPS connection from a peer: its requests until it closes
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(shared: Arc<Shared>, mut s: S, addr: SocketAddr) -> Result<(), String> {
    let mut buf: Vec<u8> = Vec::with_capacity(16384);
    let mut tmp = [0u8; 16384];
    loop {
        // the head
        let (method, path, len, off) = loop {
            let mut headers = [httparse::EMPTY_HEADER; 48];
            let mut req = httparse::Request::new(&mut headers);
            if let Ok(httparse::Status::Complete(off)) = req.parse(&buf) {
                let len = req.headers.iter().find(|h| h.name.eq_ignore_ascii_case("content-length")).and_then(|h| std::str::from_utf8(h.value).ok()?.trim().parse::<u64>().ok()).unwrap_or(0);
                break (req.method.unwrap_or("").to_owned(), req.path.unwrap_or("").to_owned(), len, off);
            }
            if buf.len() > 64 * 1024 {
                return Err("head too large".into());
            }
            let n = tokio::time::timeout(Duration::from_secs(30), s.read(&mut tmp)).await.map_err(|_| "idle".to_owned())?.map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(());
            }
            buf.extend_from_slice(&tmp[..n]);
        };
        let mut rest = buf.split_off(off);
        buf.clear();
        let (route, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
        let q: HashMap<&str, &str> = query.split('&').filter_map(|kv| kv.split_once('=')).collect();
        let (code, reply): (u16, String) = if route == format!("{API}/upload") && method == "POST" {
            receive_file(&shared, &mut s, &mut rest, len, &q).await
        } else {
            // small JSON bodies
            while (rest.len() as u64) < len.min(1 << 20) {
                let n = tokio::time::timeout(Duration::from_secs(30), s.read(&mut tmp)).await.map_err(|_| "idle".to_owned())?.map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                rest.extend_from_slice(&tmp[..n]);
            }
            let body: Value = serde_json::from_slice(&rest[..rest.len().min(len as usize)]).unwrap_or(Value::Null);
            rest.clear();
            let ip = addr.ip().to_string();
            match (method.as_str(), route) {
                ("POST", r) if r == format!("{API}/register") => {
                    if let Some(p) = peer_from(&body, &ip) {
                        shared.ls.lock().await.peers.insert(p.fingerprint.clone(), p);
                    }
                    (200, info(&shared, None).await.to_string())
                }
                ("GET", r) if r == format!("{API}/info") || r == "/api/localsend/v1/info" => (200, info(&shared, None).await.to_string()),
                ("POST", r) if r == format!("{API}/prepare-upload") => prepare(&shared, &body, &ip).await,
                ("POST", r) if r == format!("{API}/cancel") => {
                    let mut ls = shared.ls.lock().await;
                    if let Some(inc) = ls.incoming.as_mut().filter(|i| q.get("sessionId") == Some(&i.session.as_str())) {
                        inc.state = "cancelled".into();
                        if let Some(tx) = inc.answer.take() {
                            let _ = tx.send(false);
                        }
                    }
                    (200, String::new())
                }
                _ => (404, String::new()),
            }
        };
        let resp = format!("HTTP/1.1 {code} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", if code == 200 { "OK" } else { "Error" }, reply.len());
        s.write_all(resp.as_bytes()).await.map_err(|e| e.to_string())?;
        s.flush().await.map_err(|e| e.to_string())?;
        buf = rest;
    }
}

/// An offer of files: the person is asked (a minute at most), then tokens for the accepted files
async fn prepare(shared: &Arc<Shared>, body: &Value, ip: &str) -> (u16, String) {
    if !shared.state.lock().await.localsend_receive {
        return (403, String::new());
    }
    let from = body["info"]["alias"].as_str().unwrap_or("A nearby device").chars().take(64).collect::<String>();
    let mut files = Vec::new();
    if let Some(map) = body["files"].as_object() {
        for (id, f) in map.iter().take(500) {
            let name = f["fileName"].as_str().unwrap_or("file").to_owned();
            files.push((id.clone(), name, f["size"].as_u64().unwrap_or(0), hex(&rand::random::<[u8; 12]>())));
        }
    }
    if files.is_empty() {
        return (204, String::new());
    }
    if let Some(p) = peer_from(&body["info"], ip) {
        shared.ls.lock().await.peers.insert(p.fingerprint.clone(), p);
    }
    let (tx, rx) = oneshot::channel();
    let session = hex(&rand::random::<[u8; 12]>());
    {
        let mut ls = shared.ls.lock().await;
        if ls.incoming.as_ref().is_some_and(|i| matches!(i.state.as_str(), "asking" | "receiving") && i.at.elapsed() < Duration::from_secs(600)) {
            return (409, String::new());
        }
        ls.incoming = Some(Incoming { session: session.clone(), from, files: files.clone(), state: "asking".into(), received: 0, at: Instant::now(), answer: Some(tx) });
    }
    let accepted = matches!(tokio::time::timeout(Duration::from_secs(60), rx).await, Ok(Ok(true)));
    if !accepted {
        let mut ls = shared.ls.lock().await;
        if let Some(i) = ls.incoming.as_mut().filter(|i| i.session == session) {
            if i.state == "asking" {
                i.state = "declined".into();
            }
        }
        return (403, String::new());
    }
    let tokens: serde_json::Map<String, Value> = files.iter().map(|(id, _, _, t)| (id.clone(), json!(t))).collect();
    (200, json!({ "sessionId": session, "files": tokens }).to_string())
}

/// A file's bytes into Downloads (checked against the offer: session, id, token, size)
async fn receive_file<S: AsyncRead + Unpin>(shared: &Arc<Shared>, s: &mut S, rest: &mut Vec<u8>, len: u64, q: &HashMap<&str, &str>) -> (u16, String) {
    let file = {
        let ls = shared.ls.lock().await;
        ls.incoming
            .as_ref()
            .filter(|i| i.state == "receiving" && q.get("sessionId") == Some(&i.session.as_str()))
            .and_then(|i| i.files.iter().find(|f| q.get("fileId") == Some(&f.0.as_str()) && q.get("token") == Some(&f.3.as_str())).cloned())
    };
    let Some((_, name, size, _)) = file else {
        // (the body is drained so the connection stays usable)
        let mut left = len.saturating_sub(rest.len() as u64);
        let mut tmp = [0u8; 16384];
        while left > 0 {
            match s.read(&mut tmp).await {
                Ok(0) | Err(_) => break,
                Ok(n) => left = left.saturating_sub(n as u64),
            }
        }
        rest.clear();
        return (403, String::new());
    };
    if size != 0 && len != size {
        return (400, String::new());
    }
    let dir = crate::host::downloads();
    let _ = tokio::fs::create_dir_all(&dir).await;
    let part = dir.join(format!(".localsend-{}.part", hex(&rand::random::<[u8; 6]>())));
    let Ok(mut out) = tokio::fs::File::create(&part).await else { return (500, String::new()) };
    let mut got: u64 = 0;
    let take = rest.len().min(len as usize);
    if out.write_all(&rest[..take]).await.is_err() {
        return (500, String::new());
    }
    got += take as u64;
    rest.drain(..take);
    let mut tmp = vec![0u8; 64 * 1024];
    while got < len {
        let want = ((len - got) as usize).min(tmp.len());
        let n = match tokio::time::timeout(Duration::from_secs(30), s.read(&mut tmp[..want])).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => break,
        };
        if out.write_all(&tmp[..n]).await.is_err() {
            break;
        }
        got += n as u64;
        if let Some(i) = shared.ls.lock().await.incoming.as_mut() {
            i.received += n as u64;
        }
    }
    let _ = out.flush().await;
    drop(out);
    if got != len {
        let _ = tokio::fs::remove_file(&part).await;
        if let Some(i) = shared.ls.lock().await.incoming.as_mut() {
            i.state = "failed".into();
        }
        return (500, String::new());
    }
    let dest = crate::host::free_name(&dir, &name);
    if tokio::fs::rename(&part, &dest).await.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
        return (500, String::new());
    }
    let _ = std::fs::set_permissions(&dest, std::os::unix::fs::PermissionsExt::from_mode(0o644));
    let mut ls = shared.ls.lock().await;
    if let Some(i) = ls.incoming.as_mut() {
        let saved = dest.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        if let Some(f) = i.files.iter_mut().find(|f| f.1 == name) {
            f.1 = saved;
            f.2 = u64::MAX; // received
        }
        if i.files.iter().all(|f| f.2 == u64::MAX) {
            i.state = "done".into();
        }
    }
    (200, String::new())
}

/// What the shell shows: the devices nearby, an incoming transfer
pub async fn status(shared: &Shared) -> Value {
    let ls = shared.ls.lock().await;
    let peers: Vec<Value> = ls
        .peers
        .values()
        .filter(|p| p.seen.elapsed() < Duration::from_secs(300))
        .map(|p| json!({ "fingerprint": p.fingerprint, "alias": p.alias, "model": p.model, "type": p.kind, "ip": p.ip }))
        .collect();
    let incoming = ls.incoming.as_ref().filter(|i| i.at.elapsed() < Duration::from_secs(600)).map(|i| {
        json!({
            "from": i.from, "state": i.state, "received": i.received,
            "files": i.files.iter().map(|f| json!({ "name": f.1, "size": if f.2 == u64::MAX { Value::Null } else { json!(f.2) } })).collect::<Vec<_>>(),
        })
    });
    json!({ "running": ls.running, "peers": peers, "incoming": incoming })
}

pub type LsShared = Mutex<Ls>;
