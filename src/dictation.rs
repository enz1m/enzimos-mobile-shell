//! Voice typing (Gboard's mic key; enzimOS desktop's Dictation): the keyboard's microphone records
//! through the phone service (`Microphone.OpenStreamWithMode`, the "voice" processing: noise
//! suppression and automatic gain), the speech is recognised on the phone (nothing leaves it) and
//! the words are typed where the keyboard types.
//!
//! In English, word by word, as on the desktop: the resident streaming recogniser
//! (`enzimos-streaming-speech`, Kroko's streaming Zipformer with Silero's voice detection) gets the
//! microphone itself and sends the words as they are heard, shown in the keyboard's strip. In other
//! languages, or until that recogniser has loaded, the take is recorded and recognised after it
//! ends by enzimOS's local inference service (`enzimos-inference`, whisper.cpp's Whisper base).
//!
//! A take ends with a tap, or by itself after a pause once something was said, or after a minute.
//! Nothing said: nothing is typed. The audio is never written to disk here; the inference service
//! deletes its working copy.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The service's socket (root's runtime folder is /tmp in the shell)
pub const SOCKET: &str = "/tmp/enzimos-inference/service.sock";
const CONFIG_DIR: &str = "/root/.config/enzimos";
const RATE: u32 = 16_000;
const MAX_SECONDS: u64 = 58;
/// The speech model, unless the service has another default
const DEFAULT_MODEL: &str = "whisper-base";
/// The streaming recogniser: its runtime (`launch`, the worker, its libraries and models) and socket
const STREAMING: &str = "/usr/lib/enzimos-inference/streaming-speech";
pub const STREAMING_SOCKET: &str = "/tmp/enzimos-streaming-speech/service.sock";
/// A word-by-word take ends after this much quiet once something was said (the recogniser has
/// all the audio by then: it finishes the last words itself)…
const STREAMING_QUIET: Duration = Duration::from_millis(1200);
/// …or, where it never gets quiet (a noisy room), this long after the words stopped changing
const STREAMING_PAUSE: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Default)]
pub enum State {
    #[default]
    Idle,
    /// recording: its stop switch, how loud it is now (0–1000), since when, and the words heard so
    /// far (word by word: the streaming recogniser)
    Listening(Arc<AtomicBool>, Arc<AtomicU32>, Instant, Arc<Mutex<String>>),
    Transcribing,
}

impl State {
    pub fn busy(&self) -> bool {
        !matches!(self, State::Idle)
    }
}

/// Installed (the runtimes and a speech model): the keyboard shows its microphone
pub fn available() -> bool {
    Path::new("/usr/lib/enzimos-inference/speech/whisper-cli").exists()
        && Path::new("/usr/share/enzimos/models/models.tsv").exists()
        && Path::new("/usr/bin/enzimos-inference").exists()
}

/// One take: record until `stop` (or the pause after speaking), then recognise. Ok("") when
/// nothing was said.
/// `language`: the keyboard's (its code is Whisper's too): recognising in a known language skips
/// detecting it, a whole pass of the model
pub async fn take(stop: Arc<AtomicBool>, level: Arc<AtomicU32>, heard: Arc<Mutex<String>>, language: String) -> Result<String, String> {
    let fd = crate::phone_api::open_microphone(RATE, 1, "voice").await?;
    if streams(&language) {
        match UnixStream::connect(STREAMING_SOCKET) {
            Ok(socket) => {
                return tokio::task::spawn_blocking(move || stream(socket, fd, &stop, &level, &heard))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            // (still loading, or not started yet: this take goes to Whisper)
            Err(_) => {
                std::thread::spawn(ensure_streaming);
            }
        }
    }
    let pcm = tokio::task::spawn_blocking(move || record(fd, &stop, &level))
        .await
        .map_err(|e| e.to_string())??;
    if pcm.is_empty() {
        return Ok(String::new());
    }
    tokio::task::spawn_blocking(move || transcribe(&pcm, &language)).await.map_err(|e| e.to_string())?
}

/// The microphone's samples until stopped: by `stop`, 1.5 s of quiet after speech, nothing said
/// in 8 s, or the length limit. Empty when nothing was said.
fn record(fd: std::os::fd::OwnedFd, stop: &AtomicBool, level: &AtomicU32) -> Result<Vec<i16>, String> {
    let mut f = std::fs::File::from(fd);
    // (reads that wait at most 100 ms: the stop switch is looked at often)
    unsafe {
        let raw = std::os::fd::AsRawFd::as_raw_fd(&f);
        let flags = libc::fcntl(raw, libc::F_GETFL);
        libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
    let mut pcm: Vec<i16> = Vec::with_capacity((RATE as usize) * 10);
    let mut buf = vec![0u8; 3200];
    let mut carry: Option<u8> = None;
    let started = Instant::now();
    let (mut spoke, mut quiet_since): (bool, Option<Instant>) = (false, None);
    // the room's level, learnt in the first moments: speech is clearly louder
    let mut floor = 0.0f32;
    let mut frames = 0u32;
    loop {
        if stop.load(Ordering::Relaxed) || started.elapsed() > Duration::from_secs(MAX_SECONDS) {
            break;
        }
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let mut bytes: Vec<u8> = carry.take().into_iter().collect();
                bytes.extend_from_slice(&buf[..n]);
                if bytes.len() % 2 == 1 {
                    carry = bytes.pop();
                }
                let chunk: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                let rms = (chunk.iter().map(|s| (*s as f32) * (*s as f32)).sum::<f32>() / chunk.len().max(1) as f32).sqrt();
                level.store(((rms / 3000.0).min(1.0) * 1000.0) as u32, Ordering::Relaxed);
                frames += 1;
                if frames <= 4 {
                    floor = floor.max(rms);
                }
                let loud = rms > (floor * 2.5).max(500.0);
                if loud {
                    spoke = true;
                    quiet_since = None;
                } else if spoke {
                    let since = *quiet_since.get_or_insert_with(Instant::now);
                    if since.elapsed() > Duration::from_millis(1500) {
                        pcm.extend(chunk);
                        break;
                    }
                }
                pcm.extend(chunk);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(e) => return Err(e.to_string()),
        }
        if !spoke && started.elapsed() > Duration::from_secs(8) {
            break;
        }
    }
    level.store(0, Ordering::Relaxed);
    Ok(if spoke { pcm } else { Vec::new() })
}

/// Word by word in this language: the streaming recogniser (English) is installed
fn streams(language: &str) -> bool {
    language.split(['-', '_']).next() == Some("en") && Path::new(STREAMING).join("launch").exists()
}

static STREAMING_WORKER: Mutex<Option<std::process::Child>> = Mutex::new(None);

/// The streaming recogniser running, or starting (it takes a while to load its model: started when
/// the keyboard first opens, so it's ready by the first take). True when it answers now.
pub fn ensure_streaming() -> bool {
    if UnixStream::connect(STREAMING_SOCKET).is_ok() {
        return true;
    }
    let Ok(mut worker) = STREAMING_WORKER.lock() else { return false };
    if let Some(child) = worker.as_mut()
        && matches!(child.try_wait(), Ok(None))
    {
        return false; // loading
    }
    let launch = Path::new(STREAMING).join("launch");
    let ready = std::process::Command::new(&launch).arg("--ready").env("HOME", "/root").status().is_ok_and(|s| s.success());
    if !ready {
        return false;
    }
    let dir = Path::new(STREAMING_SOCKET).parent().unwrap_or(Path::new("/tmp"));
    let _ = std::fs::create_dir_all(dir);
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    // (left by a worker that ended: binding would fail)
    let _ = std::fs::remove_file(STREAMING_SOCKET);
    let log = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/enzimos-streaming-speech.log").ok();
    let mut cmd = std::process::Command::new(&launch);
    cmd.arg(STREAMING_SOCKET)
        .env("HOME", "/root")
        // the phone's fast cores, one best path: real time several times over on a 2020 phone
        .env("ENZ_SPEECH_THREADS", "4")
        .env("ENZ_SPEECH_DECODING", "greedy_search")
        .stdin(std::process::Stdio::null());
    if let Some(l) = log {
        if let Ok(l2) = l.try_clone() {
            cmd.stdout(l2);
        }
        cmd.stderr(l);
    }
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    match cmd.spawn() {
        Ok(child) => *worker = Some(child),
        Err(e) => log::warn!("streaming speech: {e}"),
    }
    false
}

/// One word-by-word take: the microphone goes to the recogniser with the request, the words come
/// back as they are heard (into `heard`), and the take ends with `stop`, a pause once something
/// was said (quiet for 1.2 s, or no new words for 2.5 s), nothing said in 8 s, or a minute. The
/// whole text, recognised to the end.
fn stream(socket: UnixStream, mic: std::os::fd::OwnedFd, stop: &AtomicBool, level: &AtomicU32, heard: &Mutex<String>) -> Result<String, String> {
    use std::os::fd::AsRawFd;
    // the request: manual ('m': the take's end is ours), at most 60 s; the microphone with it
    send_with_fd(&socket, b"m\x3c", mic.as_raw_fd()).map_err(|e| format!("streaming speech: {e}"))?;
    drop(mic);
    let mut socket = socket;
    socket.set_read_timeout(Some(Duration::from_millis(100))).ok();
    let started = Instant::now();
    let mut changed = Instant::now();
    // quiet: well under the loudest the speaking has been
    let (mut loudest, mut quiet_since): (f32, Option<Instant>) = (0.0, None);
    let (mut finishing, mut words, mut pending) = (false, String::new(), Vec::<u8>::new());
    let mut buf = [0u8; 4096];
    let finish = |s: &mut UnixStream, finishing: &mut bool| {
        if !*finishing {
            *finishing = true;
            let _ = s.write_all(b"f");
        }
    };
    let result = loop {
        if stop.load(Ordering::Relaxed)
            || (!words.is_empty() && changed.elapsed() > STREAMING_PAUSE)
            || (!words.is_empty() && quiet_since.is_some_and(|q| q.elapsed() > STREAMING_QUIET))
            || started.elapsed() > Duration::from_secs(59)
        {
            finish(&mut socket, &mut finishing);
        }
        if words.is_empty() && !finishing && started.elapsed() > Duration::from_secs(8) {
            break Ok(String::new()); // nothing said (closing cancels the take)
        }
        if finishing && started.elapsed() > Duration::from_secs(70) {
            break Err("the recogniser didn't finish".into());
        }
        match socket.read(&mut buf) {
            Ok(0) => break if words.is_empty() { Err("the recogniser stopped".into()) } else { Ok(words.clone()) },
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => continue,
            Err(e) => break Err(e.to_string()),
        }
        let mut done = None;
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
            let (kind, text) = line.split_once('\t').unwrap_or((&line, ""));
            match kind {
                // the loudest sample of the last 64 ms
                "level" => {
                    let peak = text.parse::<f32>().unwrap_or(0.0);
                    level.store(((peak / 9000.0).min(1.0) * 1000.0) as u32, Ordering::Relaxed);
                    loudest = loudest.max(peak);
                    if peak > (loudest * 0.2).max(800.0) {
                        quiet_since = None;
                    } else if quiet_since.is_none() {
                        quiet_since = Some(Instant::now());
                    }
                }
                "partial" => {
                    if text != words {
                        words = text.to_owned();
                        changed = Instant::now();
                        if let Ok(mut h) = heard.lock() {
                            *h = words.clone();
                        }
                    }
                }
                "transcribing" => {
                    finishing = true;
                    level.store(0, Ordering::Relaxed);
                }
                "final" => done = Some(Ok(if text.trim().is_empty() { words.clone() } else { text.to_owned() })),
                "error" => done = Some(Err(text.to_owned())),
                _ => {}
            }
        }
        if let Some(d) = done {
            break d;
        }
    };
    level.store(0, Ordering::Relaxed);
    result.map(|t| clean(&t))
}

/// One stretch of speech from `audio` (a pipe of 16 kHz mono s16), for call screening: word by
/// word into `heard` when the streaming recogniser is up (English), else Whisper after the pause.
/// The text, "" when nothing was said.
pub fn listen_once(audio: std::os::fd::OwnedFd, stop: &AtomicBool, heard: &Mutex<String>) -> Result<String, String> {
    let level = AtomicU32::new(0);
    if let Ok(socket) = UnixStream::connect(STREAMING_SOCKET) {
        return stream(socket, audio, stop, &level, heard);
    }
    let pcm = record(audio, stop, &level)?;
    if pcm.is_empty() {
        return Ok(String::new());
    }
    transcribe(&pcm, "en")
}

/// A request to the inference service (its socket): status and body
pub fn service_request(method: &str, path: &str, body: &str, timeout: Duration) -> Result<(u16, String), String> {
    request(method, path, body, timeout)
}

/// The streaming recogniser is running (started now if it wasn't; up to `wait` for its model)
pub fn streaming_ready(wait: Duration) -> bool {
    if !Path::new(STREAMING).join("launch").exists() {
        return false;
    }
    let until = Instant::now() + wait;
    loop {
        if ensure_streaming() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// `data` with a file descriptor passed along (SCM_RIGHTS)
fn send_with_fd(socket: &UnixStream, data: &[u8], fd: std::os::fd::RawFd) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_ptr() as *mut libc::c_void, iov_len: data.len() };
        let space = libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as usize;
        let mut control = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = space as _;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<libc::c_int>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(cmsg) as *mut libc::c_int, fd);
        let sent = libc::sendmsg(socket.as_raw_fd(), &msg, libc::MSG_NOSIGNAL);
        if sent < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if (sent as usize) < data.len() {
            // (the descriptor went with the first bytes)
            let mut s = socket;
            s.write_all(&data[sent as usize..])?;
        }
    }
    Ok(())
}

fn wav(pcm: &[i16]) -> Vec<u8> {
    let data = (pcm.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// The service running (started on first use: its registry set up from the models the system
/// installed, then the service itself, in the background)
pub fn ensure_service() -> Result<(), String> {
    if UnixStream::connect(SOCKET).is_ok() {
        return Ok(());
    }
    let env = [("HOME", "/root"), ("XDG_CONFIG_HOME", "/root/.config"), ("XDG_RUNTIME_DIR", "/tmp"), ("XDG_STATE_HOME", "/root/.local/state")];
    let config = Path::new(CONFIG_DIR).join("inference.json");
    if !config.exists() {
        let _ = std::fs::create_dir_all(CONFIG_DIR);
        let out = std::process::Command::new("/usr/bin/enzimos-inference-models")
            .arg("setup")
            .envs(env)
            .output()
            .map_err(|e| format!("setup: {e}"))?;
        if !config.exists() {
            return Err(format!("no speech model set up: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
    }
    let dir = Path::new(SOCKET).parent().unwrap_or(Path::new("/tmp"));
    let _ = std::fs::create_dir_all(dir);
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    // (both private: the service refuses folders others can read)
    let state = Path::new("/root/.local/state/enzimos-inference");
    let _ = std::fs::create_dir_all(state);
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(state, std::fs::Permissions::from_mode(0o700));
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/enzimos-inference.log").ok();
    let mut cmd = std::process::Command::new("/usr/bin/enzimos-inference");
    cmd.args(["--config", &config.to_string_lossy(), "--preferences", "/root/.local/state/enzimos-inference/preferences.json", "--socket", SOCKET])
        .envs(env)
        .stdin(std::process::Stdio::null());
    if let Some(l) = log {
        if let Ok(l2) = l.try_clone() {
            cmd.stdout(l2);
        }
        cmd.stderr(l);
    }
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| format!("enzimos-inference: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    for _ in 0..50 {
        if UnixStream::connect(SOCKET).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("the speech service didn't start".into())
}

/// One request to the service: (status, body)
fn request(method: &str, path: &str, body: &str, timeout: Duration) -> Result<(u16, String), String> {
    let mut s = UnixStream::connect(SOCKET).map_err(|e| format!("speech service: {e}"))?;
    s.set_read_timeout(Some(timeout)).ok();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, rest) = text.split_once("\r\n\r\n").ok_or("bad reply")?;
    let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or("bad reply")?;
    let body = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") { dechunk(rest) } else { rest.to_owned() };
    Ok((status, body))
}

fn dechunk(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = s.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else { break };
        if n == 0 || rest.len() < n {
            break;
        }
        out.push_str(&rest[..n]);
        s = rest[n..].trim_start_matches("\r\n");
    }
    out
}

/// The service's default speech model, else Whisper base
fn speech_model() -> String {
    request("GET", "/v1/models", "", Duration::from_secs(5))
        .ok()
        .and_then(|(_, b)| serde_json::from_str::<serde_json::Value>(&b).ok())
        .and_then(|v| {
            v["data"].as_array()?.iter().find(|m| m["kind"] == "speech" && m["default"] == true).and_then(|m| m["id"].as_str().map(str::to_owned))
        })
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned())
}

fn transcribe(pcm: &[i16], language: &str) -> Result<String, String> {
    ensure_service()?;
    let body = serde_json::json!({ "model": speech_model(), "wav_base64": base64(&wav(pcm)), "language": whisper_language(language) }).to_string();
    let (status, reply) = request("POST", "/v1/audio/transcriptions", &body, Duration::from_secs(130))?;
    let v: serde_json::Value = serde_json::from_str(&reply).map_err(|_| format!("speech service: {status}"))?;
    if status != 200 {
        return Err(v["error"].as_str().unwrap_or("the speech service failed").to_owned());
    }
    Ok(clean(v["text"].as_str().unwrap_or("")))
}

/// The speech in an audio or video file (its first minute: the service's limit), recognised on
/// the phone; the language is detected. ffmpeg makes the 16 kHz mono samples.
pub fn transcribe_file(path: &Path) -> Result<String, String> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-t", &MAX_SECONDS.to_string(), "-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    if !out.status.success() || out.stdout.len() < 3200 {
        return Err("no sound in it".into());
    }
    let pcm: Vec<i16> = out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    transcribe(&pcm, "auto")
}

/// A whole recording as text (Whisper, a minute at a time; `language` a keyboard code or "auto"):
/// the voice recorder's transcripts. Long ones take a while: call from a thread.
pub fn transcribe_long(path: &Path, language: &str) -> Result<String, String> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    if !out.status.success() || out.stdout.len() < 3200 {
        return Err("no sound in it".into());
    }
    let pcm: Vec<i16> = out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let chunk = (RATE as usize) * 55;
    let mut text = String::new();
    for part in pcm.chunks(chunk) {
        // (a last scrap under a second has no words)
        if part.len() < RATE as usize {
            continue;
        }
        let t = transcribe(part, language)?;
        let t = clean(&t);
        if !t.trim().is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(t.trim());
        }
    }
    Ok(text)
}

/// The keyboard's language as Whisper names it ("auto": detected)
fn whisper_language(code: &str) -> &str {
    match code {
        "nb" | "nn" => "no",
        c if (2..=3).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_lowercase()) => c,
        _ => "auto",
    }
}

/// Whisper's text as typed words: one line, no "[BLANK_AUDIO]" or "(music)" markers
pub fn clean(t: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in t.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_go() {
        assert_eq!(clean(" Hello there. [BLANK_AUDIO]"), "Hello there.");
        assert_eq!(clean("(music) Meet at seven\n"), "Meet at seven");
    }

    #[test]
    fn base64_matches() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn wav_header() {
        let w = wav(&[0, 1, -1]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), 16_000);
    }

    #[test]
    fn chunked() {
        assert_eq!(dechunk("5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"), "hello world");
    }
}

use super::{BridgeCommand, Message, PhoneShell, Task, bridge};

impl PhoneShell {
    /// The keyboard's microphone (dictation): start, stop, the result
    pub(crate) fn update_dictation(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::DictateToggle => match &self.dictation {
                State::Idle => {
                    if self.osk_ctx.sensitive() {
                        return Task::none();
                    }
                    let stop = Arc::new(AtomicBool::new(false));
                    let level = Arc::new(AtomicU32::new(0));
                    let heard = Arc::new(Mutex::new(String::new()));
                    self.dictation = State::Listening(stop.clone(), level.clone(), Instant::now(), heard.clone());
                    Task::perform(take(stop, level, heard, self.config.keyboard_language.clone()), Message::DictateDone)
                }
                State::Listening(stop, ..) => {
                    stop.store(true, Ordering::Relaxed);
                    self.dictation = State::Transcribing;
                    Task::none()
                }
                State::Transcribing => Task::none(),
            },
            Message::DictateCancel => {
                if let State::Listening(stop, ..) = &self.dictation {
                    stop.store(true, Ordering::Relaxed);
                }
                self.dictation_discard = true;
                self.dictation = State::Idle;
                Task::none()
            }
            Message::DictateType(text) => {
                self.osk_compose.end_word("");
                // the shell's own fields take the words straight: its windows share one Wayland
                // text-input, which the keyboard's window (redrawn all through the take) leaves
                // off, so text committed through the compositor would be dropped
                let join = |cur: &str, t: &str| {
                    let t = t.trim_start();
                    if cur.is_empty() || cur.ends_with(char::is_whitespace) { format!("{cur}{t}") } else { format!("{cur} {t}") }
                };
                if let Some(sheet) = self.share.as_ref() {
                    return if sheet.to.is_some() {
                        let note = join(&sheet.note, &text);
                        self.update(Message::Share(crate::share_sheet::ShareMsg::Note(note)))
                    } else {
                        let q = join(&sheet.people_query, &text);
                        self.update(Message::Share(crate::share_sheet::ShareMsg::PeopleQuery(q)))
                    };
                }
                if let Some((_, _, _, reply)) = self.notif_reply.as_ref() {
                    let r = join(reply, &text);
                    return self.update(Message::NotifReplyText(r));
                }
                if self.drawer_visible {
                    let q = join(&self.drawer_search, &text);
                    return self.update(Message::DrawerSearchChanged(q));
                }
                bridge::send_command(&BridgeCommand::InputText { text });
                self.osk_refresh()
            }
            Message::DictateTick => {
                // (the take ended by itself: the pause after speaking)
                Task::none()
            }
            Message::DictateDone(result) => {
                let discard = std::mem::take(&mut self.dictation_discard);
                self.dictation = State::Idle;
                match result {
                    Ok(t) if !t.is_empty() && !discard => {
                        // a space before it when it would run into a word
                        let before = self.osk_ctx.before.chars().last();
                        let text = if before.is_some_and(|c| !c.is_whitespace()) { format!(" {t}") } else { t };
                        // (a moment later: the field the words go to has its text-input on again
                        // once the strip is redrawn; text committed meanwhile is dropped)
                        Task::perform(async move { tokio::time::sleep(Duration::from_millis(250)).await; text }, Message::DictateType)
                    }
                    Ok(_) => Task::none(),
                    Err(e) => {
                        log::warn!("dictation: {e}");
                        self.status_toast = Some("Voice typing didn't work. Try again.".into());
                        Task::none()
                    }
                }
            }
            _ => Task::none(),
        }
    }

    /// While listening: is it still? (the take may have ended on its own in the pause)
    pub(crate) fn dictation_level(&self) -> Option<f32> {
        match &self.dictation {
            State::Listening(_, level, ..) => Some(level.load(Ordering::Relaxed) as f32 / 1000.0),
            _ => None,
        }
    }

    /// While listening word by word: the words heard so far
    pub(crate) fn dictation_heard(&self) -> Option<String> {
        match &self.dictation {
            State::Listening(.., heard) => heard.lock().ok().map(|h| h.clone()).filter(|h| !h.is_empty()),
            _ => None,
        }
    }
}
