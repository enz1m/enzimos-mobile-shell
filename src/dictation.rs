//! Voice typing (Gboard's mic key; enzimOS desktop's Dictation): the keyboard's microphone records
//! through the phone service (`Microphone.OpenStreamWithMode`, the "voice" processing: noise
//! suppression and automatic gain), the speech is recognised on the phone by enzimOS's local
//! inference service (`enzimos-inference`, whisper.cpp's Whisper base by default; nothing leaves
//! the phone) and the words are typed where the keyboard types.
//!
//! A take ends with a tap, or by itself a second and a half after the speaking stops (the
//! desktop's hands-free take), or after a minute (the service's limit). Nothing said: nothing is
//! sent. The audio is never written to disk here; the service deletes its working copy.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The service's socket (root's runtime folder is /tmp in the shell)
pub const SOCKET: &str = "/tmp/enzimos-inference/service.sock";
const CONFIG_DIR: &str = "/root/.config/enzimos";
const RATE: u32 = 16_000;
const MAX_SECONDS: u64 = 58;
/// The speech model, unless the service has another default
const DEFAULT_MODEL: &str = "whisper-base";

#[derive(Debug, Clone, Default)]
pub enum State {
    #[default]
    Idle,
    /// recording: its stop switch and how loud it is now (0–1000)
    Listening(Arc<AtomicBool>, Arc<AtomicU32>, Instant),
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
pub async fn take(stop: Arc<AtomicBool>, level: Arc<AtomicU32>, language: String) -> Result<String, String> {
    let fd = crate::phone_api::open_microphone(RATE, 1, "voice").await?;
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
                    self.dictation = State::Listening(stop.clone(), level.clone(), Instant::now());
                    Task::perform(take(stop, level, self.config.keyboard_language.clone()), Message::DictateDone)
                }
                State::Listening(stop, _, _) => {
                    stop.store(true, Ordering::Relaxed);
                    self.dictation = State::Transcribing;
                    Task::none()
                }
                State::Transcribing => Task::none(),
            },
            Message::DictateCancel => {
                if let State::Listening(stop, _, _) = &self.dictation {
                    stop.store(true, Ordering::Relaxed);
                }
                self.dictation_discard = true;
                self.dictation = State::Idle;
                Task::none()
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
                        self.osk_compose.end_word("");
                        bridge::send_command(&BridgeCommand::InputText { text });
                        self.osk_refresh()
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
            State::Listening(_, level, _) => Some(level.load(Ordering::Relaxed) as f32 / 1000.0),
            _ => None,
        }
    }
}
