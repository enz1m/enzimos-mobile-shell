//! Call screening: the phone answers with the microphone off, greets the caller and shows what
//! they say as they say it; Pick up makes it an ordinary call. Callers not in Contacts can be
//! screened by themselves, and a call nobody answers can leave a message (the answering machine).
//! The transcript stays with the call in Recents, on the phone only; no audio is kept.
//!
//! The call's audio comes from the Android app (`calls.screen_*`, EnzCallScreen: Android's call
//! audio interception) through a pipe in the shared folder; the words from the voice typing
//! recogniser (dictation.rs). Whatever fails here, the call goes on as any call: the worst case is
//! a call answered with the microphone off, which Pick up (or the Mute button) turns on.

use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{BridgeCommand, Message, PhoneShell, Task, bridge};

/// The caller's audio: the Android app writes, the shell reads
const RX_FIFO: &str = "/androidcache/call_rx.fifo";
/// Your side of a recorded call
const TX_FIFO: &str = "/androidcache/call_tx.fifo";
/// Longest screening (then the call is left to the person, still muted) and longest message
const SCREEN_MAX: Duration = Duration::from_secs(180);
const MESSAGE_MAX: Duration = Duration::from_secs(90);

/// The phone's voice: (name, what it says, 16 kHz mono s16 PCM); the greetings first
pub const CLIPS: &[(&str, &str, &[u8])] = &[
    ("greeting", "Please say your name and why you're calling.", include_bytes!("../assets/screening/greeting.pcm")),
    ("machine", "Please leave a message after the tone.", include_bytes!("../assets/screening/machine.pcm")),
    ("more", "Could you tell me a bit more?", include_bytes!("../assets/screening/more.pcm")),
    ("text_me", "Could you send a text instead?", include_bytes!("../assets/screening/text_me.pcm")),
    ("call_back", "They'll call you back soon.", include_bytes!("../assets/screening/call_back.pcm")),
    ("cant_talk", "Sorry, they can't talk right now.", include_bytes!("../assets/screening/cant_talk.pcm")),
    ("coming", "Please hold on, they're coming.", include_bytes!("../assets/screening/coming.pcm")),
    ("recording", "This call is being recorded.", include_bytes!("../assets/screening/recording.pcm")),
];

/// The quick answers offered on the call screen (clip names)
pub const REPLIES: &[(&str, &str)] = &[
    ("more", "Tell me more"),
    ("text_me", "Text me"),
    ("call_back", "I'll call back"),
    ("cant_talk", "Can't talk"),
];

#[derive(Debug, Clone)]
pub enum ScreenMsg {
    /// screen the ringing call (`true`: as the answering machine)
    Start(bool),
    PickUp,
    Reply(&'static str),
    /// block the number and hang up
    Spam,
    Tick,
    /// the screening's worker ended (its note, if it failed)
    Done(Option<String>),
    /// a call has rung this long: the answering machine's turn (the ringing call's serial)
    RangLong(u64),
    /// Record the call now (with its transcript), or stop
    Record,
    /// the recording kept (its file), or why not
    Recorded(Result<String, String>),
}

/// What the caller said and how far the screening got, shared with its worker
#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    /// what the caller finished saying, line by line ("↳ …" for the phone's answers)
    pub lines: Mutex<Vec<String>>,
    /// what they're saying now
    pub partial: Mutex<String>,
    pub status: Mutex<String>,
}

pub struct Session {
    pub shared: Arc<Shared>,
    pub number: String,
    pub name: String,
    pub started_ms: u64,
    pub machine: bool,
    pub picked_up: bool,
    pub spam: bool,
    pub running: bool,
    /// a recording of the call (not a screening)
    pub record: bool,
}

/// A screened call or a message, kept for Recents
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Screened {
    pub number: String,
    pub name: String,
    /// when it started (ms since the epoch: Android's call log uses the same)
    pub when_ms: u64,
    pub lines: Vec<String>,
    /// an answering machine message (else a screened call)
    #[serde(default)]
    pub message: bool,
    #[serde(default)]
    pub picked_up: bool,
    #[serde(default)]
    pub spam: bool,
    /// the call's recording (an Opus file), when it was recorded
    #[serde(default)]
    pub recording: String,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn store_path() -> PathBuf {
    let home = crate::paths::home();
    let base = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|v| v.starts_with('/'))
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/state"));
    base.join("enzimos-mobile/screened_calls.json")
}

pub fn load() -> Vec<Screened> {
    std::fs::read(store_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(list: &[Screened]) {
    let path = store_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec(list) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// The screened call that goes with a call in Android's call log (same number, started within a
/// minute and a half of it)
pub fn find<'a>(list: &'a [Screened], number: &str, date_ms: &str) -> Option<&'a Screened> {
    let date: u64 = date_ms.parse().ok()?;
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let n = digits(number);
    list.iter().find(|s| {
        let m = digits(&s.number);
        let same = n == m || (n.len() >= 7 && m.len() >= 7 && (n.ends_with(&m[m.len() - 7..]) && m.ends_with(&n[n.len() - 7..])));
        same && s.when_ms.abs_diff(date) < 90_000
    })
}

fn service(op: &str, extra: serde_json::Value) -> Result<serde_json::Value, String> {
    let mut req = serde_json::json!({ "op": op });
    if let (Some(r), Some(e)) = (req.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            r.insert(k.clone(), v.clone());
        }
    }
    match bridge::service(req, Duration::from_secs(6)) {
        Some(v) if v["ok"].as_bool() == Some(true) => Ok(v),
        Some(v) => Err(v["error"].as_str().unwrap_or("the phone said no").to_owned()),
        None => Err("the phone didn't answer".to_owned()),
    }
}

/// A clip into the shared folder for the Android app (once; a changed clip is replaced)
fn clip_file(name: &str) -> Option<String> {
    let (_, _, pcm) = CLIPS.iter().find(|c| c.0 == name)?;
    let file = format!("screen_{name}.pcm");
    let path = format!("/androidcache/{file}");
    if std::fs::metadata(&path).map(|m| m.len() as usize) .ok() != Some(pcm.len()) {
        std::fs::write(&path, pcm).ok()?;
        crate::audio::give_to_android(&path, 0o644);
    }
    Some(file)
}

/// Say a clip into the call: how long it takes
fn say(name: &str) -> Result<Duration, String> {
    let file = clip_file(name).ok_or("the phone's voice is missing")?;
    let v = service("calls.screen_say", serde_json::json!({ "file": file }))?;
    Ok(Duration::from_millis(v["ms"].as_u64().unwrap_or(3000)))
}

fn set_status(s: &Shared, text: &str) {
    if let Ok(mut st) = s.status.lock() {
        *st = text.to_owned();
    }
}

fn open_rx() -> Result<OwnedFd, String> {
    open_fifo(RX_FIFO)
}

/// A call audio pipe, made for the Android app and opened for reading
fn open_fifo(path: &str) -> Result<OwnedFd, String> {
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    let is_fifo = std::fs::metadata(path).map(|m| m.file_type().is_fifo()).unwrap_or(false);
    if !is_fifo {
        let _ = std::fs::remove_file(path);
        let c = std::ffi::CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: a valid C string
        if unsafe { libc::mkfifo(c.as_ptr(), 0o600) } != 0 {
            return Err(format!("call pipe: {}", std::io::Error::last_os_error()));
        }
    }
    // the app writes it, only root reads
    crate::audio::give_to_android(path, 0o600);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| format!("call pipe: {e}"))?;
    // throw away what an earlier screening left
    let mut junk = [0u8; 8192];
    // SAFETY: reading into a buffer of its size from an open descriptor
    while unsafe { libc::read(f.as_raw_fd(), junk.as_mut_ptr().cast(), junk.len()) } > 0 {}
    Ok(OwnedFd::from(f))
}

/// Wait (up to `wait`) for the caller's audio to arrive in the pipe
fn audio_arrives(fd: &OwnedFd, wait: Duration) -> bool {
    let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd
    unsafe { libc::poll(&mut p, 1, wait.as_millis() as i32) > 0 && p.revents & libc::POLLIN != 0 }
}

/// The screening, from the answered call to its end (a thread): greet, then listen in stretches
fn run(s: Arc<Shared>, machine: bool) -> Option<String> {
    let started = Instant::now();
    // the recogniser, loaded meanwhile (it is resident once the keyboard has opened)
    let recogniser = std::thread::spawn(|| crate::dictation::streaming_ready(Duration::from_secs(20)));
    // answered: Telecom says active within a few seconds
    set_status(&s, "Answering…");
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if s.stop.load(Ordering::Relaxed) {
            return None;
        }
        let active = service("calls.list", serde_json::json!({}))
            .ok()
            .and_then(|v| v["calls"].as_array().map(|a| a.iter().any(|c| c["state"] == "active")))
            .unwrap_or(false);
        if active {
            break;
        }
        if Instant::now() > until {
            return Some("The call didn't connect".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let rx = match open_rx() {
        Ok(fd) => fd,
        Err(e) => return Some(e),
    };
    let capture = match service("calls.screen_start", serde_json::json!({})) {
        Ok(v) => v,
        Err(e) => return Some(format!("Can't hear the caller: {e}")),
    };
    let can_speak = capture["speak"].as_bool().unwrap_or(false);
    set_status(&s, "Greeting the caller…");
    match say(if machine { "machine" } else { "greeting" }) {
        // listening starts as the greeting ends (it would hear the phone's own voice)
        Ok(d) => {
            let end = Instant::now() + d;
            while Instant::now() < end && !s.stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Err(e) if can_speak => set_status(&s, &format!("No greeting ({e})")),
        Err(_) => {}
    }
    if !audio_arrives(&rx, Duration::from_secs(5)) {
        let _ = service("calls.screen_stop", serde_json::json!({}));
        return Some("No sound from the call".into());
    }
    let words = recogniser.join().unwrap_or(false);
    set_status(&s, if can_speak { "Listening" } else { "Listening (the caller can't hear a greeting on this phone)" });
    let limit = if machine { MESSAGE_MAX } else { SCREEN_MAX };
    let mut failures = 0;
    let mut note = None;
    while !s.stop.load(Ordering::Relaxed) && started.elapsed() < limit {
        let Ok(take) = rx.try_clone() else { break };
        match crate::dictation::listen_once(take, &s.stop, &s.partial) {
            Ok(text) => {
                failures = 0;
                if let Ok(mut p) = s.partial.lock() {
                    p.clear();
                }
                if !text.trim().is_empty()
                    && let Ok(mut l) = s.lines.lock()
                {
                    l.push(text.trim().to_owned());
                }
            }
            Err(e) => {
                failures += 1;
                if failures >= 3 {
                    note = Some(format!("The transcript stopped: {e}"));
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        if !words {
            // (Whisper: one stretch at a time, after each pause)
            set_status(&s, "Listening");
        }
    }
    let _ = service("calls.screen_stop", serde_json::json!({}));
    if machine && started.elapsed() >= limit {
        // the message is long enough: the call ends as an answering machine's does
        bridge::send_command(&BridgeCommand::CallHangup);
    }
    note
}

/// One side of a recorded call into the transcript, stretch by stretch, until `stop`
fn transcribe_side(s: &Shared, fd: OwnedFd, who: &str, partial: &Mutex<String>) {
    let mut failures = 0;
    while !s.stop.load(Ordering::Relaxed) {
        let Ok(take) = fd.try_clone() else { break };
        match crate::dictation::listen_once(take, &s.stop, partial) {
            Ok(text) => {
                failures = 0;
                if let Ok(mut p) = partial.lock() {
                    p.clear();
                }
                if !text.trim().is_empty()
                    && let Ok(mut l) = s.lines.lock()
                {
                    l.push(format!("{who}: {}", text.trim()));
                }
            }
            Err(_) => {
                failures += 1;
                if failures >= 3 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

/// Record the call (a thread): the announcement if asked for, both sides transcribed, then the file kept as
/// Opus in Documents → Call recordings. The file's path.
fn run_record(s: Arc<Shared>, title: String, utc_offset: i64, announce: bool) -> Result<String, String> {
    let rx = open_fifo(RX_FIFO)?;
    let tx = open_fifo(TX_FIFO)?;
    let words = std::thread::spawn(|| crate::dictation::streaming_ready(Duration::from_secs(20)));
    let v = service("calls.record_start", serde_json::json!({}))?;
    if announce && v["speak"].as_bool().unwrap_or(false) {
        let _ = say("recording");
    }
    let _ = words.join();
    set_status(&s, "Recording");
    let you_partial = Mutex::new(String::new());
    std::thread::scope(|sc| {
        sc.spawn(|| transcribe_side(&s, rx, "Them", &s.partial));
        if v["you"].as_bool().unwrap_or(false) {
            sc.spawn(|| transcribe_side(&s, tx, "You", &you_partial));
        }
    });
    let stopped = service("calls.record_stop", serde_json::json!({}))?;
    if stopped["ms"].as_u64().unwrap_or(0) < 500 {
        return Err("Nothing was recorded".into());
    }
    // kept small (Opus, both sides) where the person keeps documents
    let dir = crate::paths::in_home("Documents/Call recordings");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let clean: String = title.chars().filter(|c| !matches!(c, '/' | '\\' | '\0' | ':')).collect();
    let stamp = {
        let t = crate::home::local_now(utc_offset);
        format!("{:04}-{:02}-{:02} {:02}.{:02}", t.year, t.month, t.day, t.hour, t.minute)
    };
    let out = dir.join(format!("{stamp} {}.ogg", clean.trim()));
    let ok = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-i", "/androidcache/call_rec.wav", "-c:a", "libopus", "-b:a", "32k"])
        .arg(&out)
        .stdin(std::process::Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false);
    let _ = std::fs::remove_file("/androidcache/call_rec.wav");
    if !ok {
        return Err("The recording couldn't be saved".into());
    }
    Ok(out.to_string_lossy().into_owned())
}

impl PhoneShell {
    /// Recents' screened calls, read once
    pub(crate) fn screened_calls(&self) -> &[Screened] {
        &self.screened
    }

    pub(crate) fn update_screen(&mut self, msg: ScreenMsg) -> Task<Message> {
        match msg {
            ScreenMsg::Start(machine) => {
                if self.screening.as_ref().is_some_and(|s| s.running) || self.hw.call_state != "ringing" || !self.hw.call_app.is_empty() {
                    return Task::none();
                }
                let shared = Arc::new(Shared::default());
                set_status(&shared, "Answering…");
                self.screening = Some(Session {
                    shared: shared.clone(),
                    number: self.hw.call_number.clone(),
                    name: self.hw.call_name.clone(),
                    started_ms: now_ms(),
                    machine,
                    picked_up: false,
                    spam: false,
                    running: true,
                    record: false,
                });
                self.call_away = false;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if let Err(e) = service("calls.screen_answer", serde_json::json!({})) {
                                return Some(format!("Couldn't answer: {e}"));
                            }
                            run(shared, machine)
                        })
                        .await
                        .unwrap_or_else(|e| Some(e.to_string()))
                    },
                    |note| Message::Screen(ScreenMsg::Done(note)),
                )
            }
            ScreenMsg::PickUp => {
                let Some(s) = self.screening.as_mut() else { return Task::none() };
                s.picked_up = true;
                s.shared.stop.store(true, Ordering::Relaxed);
                // the phone's voice stops, the microphone comes on: an ordinary call
                std::thread::spawn(|| {
                    let _ = service("calls.screen_hush", serde_json::json!({}));
                });
                self.hw.call_muted = false;
                bridge::send_command(&BridgeCommand::CallSetMute { muted: false });
                bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                Task::none()
            }
            ScreenMsg::Reply(clip) => {
                let Some(s) = self.screening.as_ref() else { return Task::none() };
                if let (Ok(mut l), Some((_, said, _))) = (s.shared.lines.lock(), CLIPS.iter().find(|c| c.0 == clip)) {
                    l.push(format!("↳ {said}"));
                }
                bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                let hang_up = clip == "cant_talk";
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let d = say(clip);
                            if hang_up {
                                std::thread::sleep(d.as_ref().copied().unwrap_or(Duration::from_secs(3)));
                                bridge::send_command(&BridgeCommand::CallHangup);
                            }
                            d.err()
                        })
                        .await
                        .unwrap_or(None)
                    },
                    |e| Message::CallOpDone(e.map(|e| format!("The phone couldn't say it: {e}"))),
                )
            }
            ScreenMsg::Spam => {
                let number = self.hw.call_number.clone();
                if let Some(s) = self.screening.as_mut() {
                    s.spam = true;
                    s.shared.stop.store(true, Ordering::Relaxed);
                }
                bridge::send_command(&BridgeCommand::CallHangup);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if number.trim().is_empty() {
                                return None;
                            }
                            service("calls.screen_block", serde_json::json!({ "number": number })).err()
                        })
                        .await
                        .unwrap_or(None)
                    },
                    |e| Message::CallOpDone(e.map(|e| format!("Couldn't block the number: {e}"))),
                )
            }
            ScreenMsg::Tick => Task::none(),
            ScreenMsg::Record => {
                if let Some(s) = self.screening.as_ref() {
                    // (a recording runs: stop it; a screening isn't recorded)
                    if s.record {
                        s.shared.stop.store(true, Ordering::Relaxed);
                    }
                    return Task::none();
                }
                if self.hw.call_state != "active" || !self.hw.call_app.is_empty() {
                    return Task::none();
                }
                let shared = Arc::new(Shared::default());
                set_status(&shared, "Starting the recording…");
                let title = if self.hw.call_name.trim().is_empty() { self.hw.call_number.clone() } else { self.hw.call_name.clone() };
                self.screening = Some(Session {
                    shared: shared.clone(),
                    number: self.hw.call_number.clone(),
                    name: self.hw.call_name.clone(),
                    started_ms: now_ms(),
                    machine: false,
                    picked_up: false,
                    spam: false,
                    running: true,
                    record: true,
                });
                bridge::send_command(&BridgeCommand::Haptic { ms: 15 });
                let offset = self.utc_offset_sec();
                let announce = self.config.announce_recording;
                Task::perform(
                    async move { tokio::task::spawn_blocking(move || run_record(shared, title, offset, announce)).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |r| Message::Screen(ScreenMsg::Recorded(r)),
                )
            }
            ScreenMsg::Recorded(r) => {
                if let Some(s) = self.screening.as_mut() {
                    s.running = false;
                    match &r {
                        Ok(path) => self.recorded_file = Some(path.clone()),
                        Err(e) => {
                            set_status(&s.shared, e);
                            self.call_note = Some(e.clone());
                        }
                    }
                }
                // the call goes on: the recording is kept now (another can start)
                self.finish_screening();
                Task::none()
            }
            ScreenMsg::Done(note) => {
                // it couldn't even answer: the call rings on as before, with the reason
                if self.hw.call_state == "ringing" && self.screening.as_ref().is_some_and(|s| !s.picked_up) {
                    self.screening = None;
                    self.call_note = note;
                    return Task::none();
                }
                if let Some(s) = self.screening.as_mut() {
                    s.running = false;
                    if let Some(n) = note {
                        set_status(&s.shared, &n);
                    }
                }
                // ended with the call: keep it now
                if self.hw.call_state == "idle" {
                    self.finish_screening();
                }
                Task::none()
            }
            ScreenMsg::RangLong(serial) => {
                if serial == self.ring_serial
                    && self.hw.call_state == "ringing"
                    && self.config.answering_machine_s > 0
                    && self.screening.is_none()
                {
                    return self.update_screen(ScreenMsg::Start(true));
                }
                Task::none()
            }
        }
    }

    /// The call changed state: an unknown caller ringing may be screened, a call over ends its
    /// screening
    pub(crate) fn screening_call_changed(&mut self, prev: &str) -> Task<Message> {
        let now = self.hw.call_state.clone();
        if now == "ringing" && prev != "ringing" {
            self.ring_serial += 1;
            // the phone's own calls only (an app's call has its own audio)
            if !self.hw.call_app.is_empty() {
                return Task::none();
            }
            let unknown = self.hw.call_name.trim().is_empty();
            if unknown && self.config.unknown_callers == 1 {
                return self.update_screen(ScreenMsg::Start(false));
            }
            if unknown && self.config.unknown_callers == 2 {
                // silenced: it rings on without a sound and ends as a missed call
                std::thread::spawn(|| {
                    let _ = service("calls.screen_silence", serde_json::json!({}));
                });
                return Task::none();
            }
            if self.config.answering_machine_s > 0 {
                let serial = self.ring_serial;
                let after = Duration::from_secs(self.config.answering_machine_s as u64);
                return Task::perform(async move { tokio::time::sleep(after).await }, move |_| {
                    Message::Screen(ScreenMsg::RangLong(serial))
                });
            }
        } else if now == "idle" {
            if let Some(s) = self.screening.as_ref() {
                s.shared.stop.store(true, Ordering::Relaxed);
                if !s.running {
                    self.finish_screening();
                }
            }
        }
        Task::none()
    }

    /// A screening over: kept for Recents (when anything was said, or it was a message)
    fn finish_screening(&mut self) {
        let Some(s) = self.screening.take() else { return };
        let mut lines = s.shared.lines.lock().map(|l| l.clone()).unwrap_or_default();
        if let Ok(p) = s.shared.partial.lock()
            && !p.trim().is_empty()
        {
            lines.push(p.trim().to_owned());
        }
        let entry = Screened {
            number: s.number,
            name: s.name,
            when_ms: s.started_ms,
            lines,
            message: s.machine,
            picked_up: s.picked_up,
            spam: s.spam,
            recording: if s.record { self.recorded_file.take().unwrap_or_default() } else { String::new() },
        };
        // (a recording that kept nothing and heard nothing isn't listed)
        if s.record && entry.recording.is_empty() && entry.lines.is_empty() {
            return;
        }
        self.screened.insert(0, entry);
        self.screened.truncate(300);
        save(&self.screened);
    }

    /// The screening on the call screen now: its status, what was said, what's being said
    pub(crate) fn screening_view_state(&self) -> Option<(String, Vec<String>, String, bool)> {
        let s = self.screening.as_ref()?;
        if s.picked_up || (s.record && !s.running) {
            return None;
        }
        let status = s.shared.status.lock().map(|x| x.clone()).unwrap_or_default();
        let lines = s.shared.lines.lock().map(|x| x.clone()).unwrap_or_default();
        let partial = s.shared.partial.lock().map(|x| x.clone()).unwrap_or_default();
        Some((status, lines, partial, s.machine))
    }

    pub(crate) fn screening_active(&self) -> bool {
        self.screening.as_ref().is_some_and(|s| s.running && !s.picked_up)
    }

    /// The call is being recorded now
    pub(crate) fn call_recording(&self) -> bool {
        self.screening.as_ref().is_some_and(|s| s.record && s.running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_call_log() {
        let list = vec![Screened {
            number: "+353 87 555 0194".into(),
            name: String::new(),
            when_ms: 1_000_000,
            lines: vec![],
            message: false,
            picked_up: false,
            spam: false,
            recording: String::new(),
        }];
        assert!(find(&list, "0875550194", "1030000").is_some());
        assert!(find(&list, "0875550194", "1200000").is_none());
        assert!(find(&list, "0861234567", "1000000").is_none());
    }

    #[test]
    fn clips_are_whole_samples() {
        for (name, _, pcm) in CLIPS {
            assert!(pcm.len() % 2 == 0 && pcm.len() > 16000, "{name}");
        }
    }
}
