//! Recorder (voice memos): records from the microphone into Documents → Recordings (Opus), then
//! writes its transcript beside it (Whisper on the phone, the keyboard's language). Nothing leaves
//! the phone.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use iced::widget::column;

const RATE: u32 = 48_000;

#[derive(Debug, Default)]
pub struct State {
    /// recording now: stop switch, level (0–1000), started
    pub live: Option<(Arc<AtomicBool>, Arc<AtomicU32>, Instant)>,
    /// the recordings, newest first: (file, seconds)
    pub list: Vec<(PathBuf, u64)>,
    /// transcribing now
    pub busy: Vec<PathBuf>,
    pub open: Option<PathBuf>,
    pub note: Option<String>,
    /// tapped Delete once (a second tap deletes)
    pub confirm_delete: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum RecMsg {
    Load,
    Loaded(Vec<(PathBuf, u64)>),
    Start,
    Started(Result<(), String>),
    Stop,
    Saved(Result<PathBuf, String>),
    Transcribe(PathBuf),
    Transcribed(PathBuf, Result<String, String>),
    Open(Option<PathBuf>),
    Delete(PathBuf),
    Tick,
}

pub fn folder() -> PathBuf {
    crate::paths::in_home("Documents/Recordings")
}

fn transcript_of(p: &Path) -> PathBuf {
    p.with_extension("txt")
}

/// The recordings with their lengths (ffprobe), newest first
fn scan() -> Vec<(PathBuf, u64)> {
    let Ok(rd) = std::fs::read_dir(folder()) else { return Vec::new() };
    let mut v: Vec<(PathBuf, u64)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "ogg"))
        .map(|p| {
            let secs = std::process::Command::new("ffprobe")
                .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
                .arg(&p)
                .output()
                .ok()
                .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok())
                .unwrap_or(0.0) as u64;
            (p, secs)
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// Record (a thread): the microphone's sound into a raw file until `stop`
fn record(fd: std::os::fd::OwnedFd, stop: Arc<AtomicBool>, level: Arc<AtomicU32>, raw: PathBuf) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::File::from(fd);
    // SAFETY: making our own descriptor non-blocking
    unsafe {
        let fdn = std::os::fd::AsRawFd::as_raw_fd(&f);
        libc::fcntl(fdn, libc::F_SETFL, libc::fcntl(fdn, libc::F_GETFL) | libc::O_NONBLOCK);
    }
    let mut out = std::fs::File::create(&raw).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 9600];
    let started = Instant::now();
    while !stop.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(4 * 3600) {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let peak = buf[..n & !1].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0);
                level.store((u32::from(peak) * 1000 / 12000).min(1000), Ordering::Relaxed);
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

impl PhoneShell {
    pub(crate) fn update_recorder(&mut self, m: RecMsg) -> Task<Message> {
        match m {
            RecMsg::Load => {
                return Task::perform(async { tokio::task::spawn_blocking(scan).await.unwrap_or_default() }, |v| Message::Recorder(RecMsg::Loaded(v)));
            }
            RecMsg::Loaded(v) => self.recorder.list = v,
            RecMsg::Start => {
                if self.recorder.live.is_some() {
                    return Task::none();
                }
                let stop = Arc::new(AtomicBool::new(false));
                let level = Arc::new(AtomicU32::new(0));
                self.recorder.live = Some((stop.clone(), level.clone(), Instant::now()));
                self.recorder.note = None;
                let raw = std::env::temp_dir().join("enzimos-recording.raw");
                return Task::perform(
                    async move {
                        let fd = crate::phone_api::open_microphone(RATE, 1, "default").await?;
                        tokio::task::spawn_blocking(move || record(fd, stop, level, raw)).await.map_err(|e| e.to_string())?
                    },
                    |r| Message::Recorder(RecMsg::Started(r)),
                );
            }
            // (the recording thread ended: stopped, or the microphone failed)
            RecMsg::Started(r) => {
                let started = self.recorder.live.take().map(|l| l.2);
                if let Err(e) = r {
                    self.recorder.note = Some(format!("Couldn't record: {e}"));
                    return Task::none();
                }
                let t = crate::home::local_now(self.utc_offset_sec());
                let name = format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}.ogg", t.year, t.month, t.day, t.hour, t.minute, t.second);
                let _ = started;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let raw = std::env::temp_dir().join("enzimos-recording.raw");
                            std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
                            let out = folder().join(name);
                            let ok = std::process::Command::new("ffmpeg")
                                .args(["-nostdin", "-v", "error", "-y", "-f", "s16le", "-ar", "48000", "-ac", "1", "-i"])
                                .arg(&raw)
                                .args(["-c:a", "libopus", "-b:a", "48k"])
                                .arg(&out)
                                .status()
                                .map(|s| s.success())
                                .unwrap_or(false);
                            let _ = std::fs::remove_file(&raw);
                            if !ok {
                                return Err("The recording couldn't be saved".to_owned());
                            }
                            // (Files and the other apps read Documents too)
                            let _ = std::fs::set_permissions(&out, std::os::unix::fs::PermissionsExt::from_mode(0o644));
                            Ok(out)
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Recorder(RecMsg::Saved(r)),
                );
            }
            RecMsg::Stop => {
                if let Some((stop, _, _)) = &self.recorder.live {
                    stop.store(true, Ordering::Relaxed);
                }
            }
            RecMsg::Saved(r) => match r {
                Ok(path) => {
                    self.recorder.open = Some(path.clone());
                    return Task::batch([self.update_recorder(RecMsg::Load), self.update_recorder(RecMsg::Transcribe(path))]);
                }
                Err(e) => self.recorder.note = Some(e),
            },
            RecMsg::Transcribe(path) => {
                if self.recorder.busy.contains(&path) || !crate::dictation::available() {
                    return Task::none();
                }
                self.recorder.busy.push(path.clone());
                let lang = self.config.keyboard_language.clone();
                return Task::perform(
                    async move {
                        let p2 = path.clone();
                        let r = tokio::task::spawn_blocking(move || {
                            let _ = crate::dictation::ensure_service();
                            let t = crate::dictation::transcribe_long(&p2, &lang)?;
                            let _ = std::fs::write(transcript_of(&p2), &t);
                            Ok(t)
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()));
                        (path, r)
                    },
                    |(p, r)| Message::Recorder(RecMsg::Transcribed(p, r)),
                );
            }
            RecMsg::Transcribed(p, r) => {
                self.recorder.busy.retain(|b| *b != p);
                if let Err(e) = r {
                    self.recorder.note = Some(format!("No transcript: {e}"));
                }
            }
            RecMsg::Open(p) => {
                self.recorder.open = p;
                self.recorder.confirm_delete = None;
            }
            RecMsg::Delete(p) => {
                if self.recorder.confirm_delete.as_ref() == Some(&p) {
                    let _ = std::fs::remove_file(&p);
                    let _ = std::fs::remove_file(transcript_of(&p));
                    self.recorder.confirm_delete = None;
                    self.recorder.open = None;
                    return self.update_recorder(RecMsg::Load);
                }
                self.recorder.confirm_delete = Some(p);
            }
            RecMsg::Tick => {}
        }
        Task::none()
    }

    pub(crate) fn view_recorder(&self) -> Element<'_, Message> {
        let p = self.palette();
        let st = &self.recorder;
        let fmt = |s: u64| format!("{}:{:02}", s / 60, s % 60);
        let (big, label) = match &st.live {
            Some((_, level, started)) => {
                let lvl = level.load(Ordering::Relaxed) as f32 / 1000.0;
                let accent = p.danger;
                let meter = container(Space::new())
                    .width(Length::Fixed(20.0 + 220.0 * lvl))
                    .height(Length::Fixed(6.0))
                    .style(move |_| container::Style { background: Some(Background::Color(accent)), border: Border { radius: 3.0.into(), ..Default::default() }, ..Default::default() });
                (
                    column![text(fmt(started.elapsed().as_secs())).size(44.0).color(p.text), meter].spacing(12).align_x(Alignment::Center),
                    "Stop",
                )
            }
            None => (column![text("0:00").size(44.0).color(p.text_subtle)].align_x(Alignment::Center), "Record"),
        };
        let recording = st.live.is_some();
        let red = Color::from_rgb8(0xE5, 0x39, 0x35);
        let rec_btn = button(
            container(
                container(Space::new())
                    .width(Length::Fixed(if recording { 28.0 } else { 56.0 }))
                    .height(Length::Fixed(if recording { 28.0 } else { 56.0 }))
                    .style(move |_| container::Style { background: Some(Background::Color(red)), border: Border { radius: (if recording { 6.0 } else { 28.0 }).into(), ..Default::default() }, ..Default::default() }),
            )
            .width(Length::Fixed(76.0))
            .height(Length::Fixed(76.0))
            .center_x(Length::Fixed(76.0))
            .center_y(Length::Fixed(76.0))
            .style(move |_| container::Style { border: Border { radius: 38.0.into(), width: 3.0, color: p.text_subtle }, ..Default::default() }),
        )
        .on_press(Message::Recorder(if recording { RecMsg::Stop } else { RecMsg::Start }))
        .padding(0)
        .style(|_, _| button::Style::default());
        let top = column![big, rec_btn, text(label).size(13.0).color(p.text_muted)].spacing(14).align_x(Alignment::Center).width(Length::Fill);
        let mut list = column![].spacing(2);
        for (path, secs) in &st.list {
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_owned();
            let open = st.open.as_ref() == Some(path);
            let mut cell = column![
                button(
                    row![
                        column![text(name).size(15.0).color(p.text), text(fmt(*secs)).size(12.5).color(p.text_muted)].spacing(2).width(Length::Fill),
                        enz_icon(if open { "chevron-up" } else { "chevron-down" }).size(14.0).tint(p.text_subtle).into_element(),
                    ]
                    .align_y(Alignment::Center),
                )
                .on_press(Message::Recorder(RecMsg::Open(if open { None } else { Some(path.clone()) })))
                .padding([10, 8])
                .width(Length::Fill)
                .style(|_, _| button::Style::default()),
            ];
            if open {
                let transcript = std::fs::read_to_string(transcript_of(path)).ok();
                let body: Element<'_, Message> = if st.busy.contains(path) {
                    text("Writing the transcript…").size(13.5).color(p.text_muted).into()
                } else if let Some(t) = transcript {
                    text(if t.trim().is_empty() { "No words in it.".to_owned() } else { t }).size(14.0).color(p.text).into()
                } else {
                    enz_button("Transcribe", Message::Recorder(RecMsg::Transcribe(path.clone()))).kind(ButtonKind::Secondary).icon("audio-lines").into_element()
                };
                let file = crate::paths::for_apps(path).to_string_lossy().into_owned();
                let deleting = st.confirm_delete.as_ref() == Some(path);
                cell = cell.push(
                    column![
                        body,
                        row![
                            enz_button("Play", Message::OpenFromAndroid(file.clone(), None)).kind(ButtonKind::Accent).icon("play").into_element(),
                            enz_button(if deleting { "Delete?" } else { "Delete" }, Message::Recorder(RecMsg::Delete(path.clone()))).kind(ButtonKind::Secondary).icon("trash-2").into_element(),
                        ]
                        .spacing(8),
                    ]
                    .spacing(10)
                    .padding(Padding { left: 8.0, right: 8.0, bottom: 12.0, top: 0.0 }),
                );
            }
            list = list.push(cell);
        }
        if st.list.is_empty() {
            list = list.push(container(text("Your recordings appear here, with what was said.").size(14.0).color(p.text_muted).width(Length::Fill).align_x(iced::alignment::Horizontal::Center)).padding(20).width(Length::Fill));
        }
        let mut body = column![enz_text("Recorder").size(TextSize::Title1).into_element(), top].spacing(18);
        if let Some(n) = &st.note {
            body = body.push(text(n.clone()).size(13.0).color(p.danger));
        }
        body = body.push(mobile_scroll(list).height(Length::Fill));
        container(body)
            .padding(self.builtin_page_padding())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(p.background)), ..Default::default() })
            .into()
    }
}
