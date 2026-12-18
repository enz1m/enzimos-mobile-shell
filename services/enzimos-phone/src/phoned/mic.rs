//! The microphone (API 1.4). Linux apps record from PulseAudio's "android_mic" source, fed by
//! Android's microphone through mic.fifo. We follow PulseAudio's events (`pactl subscribe`, no
//! polling): when a recording on that source starts, its app is checked (the permission
//! prompt), then Android's microphone turns on; when the last recording ends, it turns off. A
//! refused app's recording is cut off. `OpenStream` is a `parec` of that source whose output
//! pipe goes to the app.

use std::os::fd::OwnedFd;
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Mutex;
use zbus::fdo;
use zbus::message::Header;
use zbus::object_server::InterfaceRef;

use crate::android;
use crate::permissions::{gate, gate_app, identify_pid};

const PULSE: &str = "unix:/tmp/pulse/native";
/// (PulseAudio source, the FIFO Android writes, processing mode)
const SOURCES: [(&str, &str, &str); 3] = [
    ("android_mic", "mic", "default"),
    ("android_mic_voice", "mic_voice", "voice"),
    ("android_mic_raw", "mic_raw", "raw"),
];

#[derive(Default)]
struct State {
    /// Allowed recordings on a microphone source: source-output index → source name
    recording: std::collections::HashMap<u64, &'static str>,
    /// What Android does now: (mode, FIFOs written); None = off
    running: Option<(&'static str, Vec<&'static str>)>,
}

/// Mode and FIFOs for the recordings now: calls processing wins, then normal, then raw
fn wanted(rec: &std::collections::HashMap<u64, &'static str>) -> Option<(&'static str, Vec<&'static str>)> {
    if rec.is_empty() {
        return None;
    }
    let mut fifos: Vec<&'static str> = Vec::new();
    let mut modes: Vec<&'static str> = Vec::new();
    for src in rec.values() {
        if let Some((_, fifo, mode)) = SOURCES.iter().find(|(n, _, _)| n == src) {
            if !fifos.contains(fifo) {
                fifos.push(fifo);
            }
            modes.push(mode);
        }
    }
    fifos.sort();
    let mode = ["voice", "default", "raw"].into_iter().find(|m| modes.contains(m)).unwrap_or("default");
    Some((mode, fifos))
}

static STATE: OnceLock<Arc<Mutex<State>>> = OnceLock::new();
static IFACE: OnceLock<InterfaceRef<MicrophoneIface>> = OnceLock::new();

/// ENZ_DEBUG=1: trace microphone decisions on stderr
fn debug(msg: impl FnOnce() -> String) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("ENZ_DEBUG").is_some()) {
        eprintln!("enzimos-phoned mic: {}", msg());
    }
}

fn state() -> Arc<Mutex<State>> {
    STATE.get_or_init(|| Arc::new(Mutex::new(State::default()))).clone()
}

fn pactl(args: &[&str]) -> std::process::Command {
    let mut c = std::process::Command::new("pactl");
    c.args(args).env("PULSE_SERVER", PULSE).stdin(Stdio::null()).stderr(Stdio::null());
    c
}

async fn pactl_json(args: &'static [&'static str]) -> Option<Value> {
    let out = tokio::task::spawn_blocking(move || pactl(args).output()).await.ok()?.ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// Android's microphone on / off / mode to match the recordings
async fn apply() {
    let st = state();
    let mut s = st.lock().await;
    let want = wanted(&s.recording);
    if want == s.running {
        return;
    }
    let res = match &want {
        Some((mode, fifos)) => android::svc("mic.start", json!({ "mode": mode, "targets": fifos }), Duration::from_secs(5)).await,
        None => android::svc("mic.stop", json!({}), Duration::from_secs(5)).await,
    };
    match res {
        Ok(_) => {
            let changed_on = want.is_some() != s.running.is_some();
            let changed_mode = want.as_ref().map(|w| w.0) != s.running.as_ref().map(|r| r.0);
            s.running = want;
            drop(s);
            if let Some(i) = IFACE.get() {
                let g = i.get().await;
                if changed_on {
                    let _ = g.active_changed(i.signal_emitter()).await;
                }
                if changed_mode {
                    let _ = g.mode_changed(i.signal_emitter()).await;
                }
            }
        }
        Err(e) => eprintln!("enzimos-phoned: microphone: {e}"),
    }
}

/// The parent of `pid` (ours: a stream we opened)
fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// A recording appeared: is it on the microphone, and may its app record?
async fn new_recording(index: u64) {
    let (Some(outs), Some(sources)) = (
        pactl_json(&["-f", "json", "list", "source-outputs"]).await,
        pactl_json(&["-f", "json", "list", "sources"]).await,
    ) else {
        debug(|| format!("#{index}: pactl lists unavailable"));
        return;
    };
    // which of our microphone sources (if any) it records from
    let src_index = |name: &str| sources.as_array().and_then(|a| a.iter().find(|s| s["name"] == name)).and_then(|s| s["index"].as_u64());
    let Some(o) = outs.as_array().and_then(|a| a.iter().find(|o| o["index"].as_u64() == Some(index))) else {
        debug(|| format!("#{index}: gone already"));
        return;
    };
    let Some(source) = SOURCES.iter().map(|(n, _, _)| *n).find(|n| src_index(n).is_some() && o["source"].as_u64() == src_index(n)) else {
        return;
    };
    debug(|| format!("#{index}: on {source}, pid {:?}", o["properties"]["application.process.id"]));
    let pid: Option<u32> = o["properties"]["application.process.id"].as_str().and_then(|p| p.parse().ok());
    let allowed = match pid {
        Some(p) if parent_of(p) == Some(std::process::id()) => true,
        Some(p) => match identify_pid(p) {
            Some((app, name)) => gate_app(&app, &name, "microphone").await.is_ok(),
            None => false,
        },
        None => false,
    };
    debug(|| format!("#{index}: allowed {allowed}"));
    // still there? (it may have ended while its app was being asked)
    let still = pactl_json(&["-f", "json", "list", "source-outputs"])
        .await
        .and_then(|v| v.as_array().map(|a| a.iter().any(|o| o["index"].as_u64() == Some(index))))
        .unwrap_or(false);
    if allowed && still {
        state().lock().await.recording.insert(index, source);
        apply().await;
    } else if !allowed {
        let i = index.to_string();
        eprintln!("enzimos-phoned: recording #{i} refused");
        let _ = tokio::task::spawn_blocking(move || pactl(&["kill-source-output", &i]).status()).await;
    }
}

async fn recording_gone(index: u64) {
    state().lock().await.recording.remove(&index);
    apply().await;
}

/// Follow PulseAudio for as long as we run (restarting `pactl subscribe` if PulseAudio does)
pub async fn watch(iface: InterfaceRef<MicrophoneIface>) {
    let _ = IFACE.set(iface);
    let mut pause = Duration::from_secs(2);
    loop {
        // line-buffered: pactl's stdout is a pipe, events would otherwise wait for 4 KB
        let mut cmd = tokio::process::Command::new("stdbuf");
        cmd.args(["-oL", "pactl", "subscribe"]).env("PULSE_SERVER", PULSE).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        // the watcher dies with us
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        if let Ok(mut child) = cmd.spawn()
            && let Some(out) = child.stdout.take()
        {
            pause = Duration::from_secs(2);
            // recordings that started before us
            if let Some(outs) = pactl_json(&["-f", "json", "list", "source-outputs"]).await {
                for o in outs.as_array().into_iter().flatten() {
                    if let Some(i) = o["index"].as_u64() {
                        tokio::spawn(new_recording(i));
                    }
                }
            }
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                // Event 'new' on source-output #12
                debug(|| l.clone());
                let Some(rest) = l.strip_prefix("Event '") else { continue };
                let Some((kind, target)) = rest.split_once("' on ") else { continue };
                let Some(idx) = target.strip_prefix("source-output #").and_then(|n| n.trim().parse::<u64>().ok()) else { continue };
                match kind {
                    "new" => {
                        tokio::spawn(new_recording(idx));
                    }
                    "remove" => {
                        tokio::spawn(recording_gone(idx));
                    }
                    _ => {}
                }
            }
            let _ = child.kill().await;
            // PulseAudio went away: whatever recorded is gone too
            state().lock().await.recording.clear();
            apply().await;
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(60));
    }
}

pub struct MicrophoneIface;

#[zbus::interface(name = "dev.enzim.Phone1.Microphone")]
impl MicrophoneIface {
    async fn open_stream(
        &self,
        rate: u32,
        channels: u32,
        #[zbus(header)] h: Header<'_>,
    ) -> fdo::Result<(zbus::zvariant::OwnedFd, u32, u32, String)> {
        open_with(h, rate, channels, "default").await
    }

    async fn open_stream_with_mode(
        &self,
        rate: u32,
        channels: u32,
        mode: &str,
        #[zbus(header)] h: Header<'_>,
    ) -> fdo::Result<(zbus::zvariant::OwnedFd, u32, u32, String)> {
        open_with(h, rate, channels, mode).await
    }

    /// What this phone can do: (echo cancelling, noise suppression, auto gain, unprocessed)
    async fn processing(&self) -> fdo::Result<(bool, bool, bool, bool)> {
        let v = android::svc("mic.caps", json!({}), Duration::from_secs(5)).await.map_err(fdo::Error::Failed)?;
        let b = |k: &str| v[k].as_bool().unwrap_or(false);
        Ok((b("echo_cancel"), b("noise_suppression"), b("auto_gain"), b("unprocessed")))
    }

    /// "" (off), "default", "voice" or "raw"
    #[zbus(property)]
    async fn mode(&self) -> String {
        state().lock().await.running.as_ref().map(|r| r.0.to_owned()).unwrap_or_default()
    }

    #[zbus(property)]
    async fn active(&self) -> bool {
        state().lock().await.running.is_some()
    }
}

async fn open_with(h: Header<'_>, rate: u32, channels: u32, mode: &str) -> fdo::Result<(zbus::zvariant::OwnedFd, u32, u32, String)> {
    {
        let Some((device, _, _)) = SOURCES.iter().find(|(_, _, m)| *m == mode) else {
            return Err(fdo::Error::InvalidArgs("mode is default, voice or raw".into()));
        };
        gate(&h, "microphone").await?;
        let rate = rate.clamp(8000, 48000);
        let channels = channels.clamp(1, 2);
        let mut child = std::process::Command::new("parec")
            .args([
                "--raw",
                "--format=s16le",
                &format!("--rate={rate}"),
                &format!("--channels={channels}"),
                &format!("--device={device}"),
                "--latency-msec=40",
                "--client-name=enzimos-phoned",
            ])
            .env("PULSE_SERVER", PULSE)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| fdo::Error::Failed(format!("sound system unavailable: {e}")))?;
        let out = child.stdout.take().ok_or_else(|| fdo::Error::Failed("no stream".into()))?;
        // parec ends when the app closes the pipe (and the microphone with it)
        tokio::task::spawn_blocking(move || {
            let _ = child.wait();
        });
        Ok((zbus::zvariant::OwnedFd::from(OwnedFd::from(out)), rate, channels, "s16le".into()))
    }
}
