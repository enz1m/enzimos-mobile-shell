//! The Android adapter: the only code that knows how the phone side is reached today (the
//! compositor's bridge socket, protocol v2, JSON lines) and what its records look like. When
//! Android or the bridge changes, this file changes; the D-Bus API in `lib.rs` does not.

use std::time::Duration;

use enzimos_phone::{ActiveCall, AndroidNotification, CallRecordDetailed, Contact, LocationFix, Sim, SimStatus, TextMessage};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

const DEFAULT_SOCKET: &str = "/androidcache/android-bridge.sock";

fn socket_path() -> String {
    std::env::var("ANDROID_BRIDGE_SOCKET").unwrap_or_else(|_| DEFAULT_SOCKET.to_owned())
}

pub type Result<T> = std::result::Result<T, String>;

/// One request on its own connection, reading lines until `want` says it has the answer
async fn request<T>(line: Value, wait: Duration, want: impl Fn(&Value) -> Option<T>) -> Result<T> {
    let mut stream = UnixStream::connect(socket_path()).await.map_err(|e| format!("phone side unreachable: {e}"))?;
    let mut text = line.to_string();
    text.push('\n');
    stream.write_all(text.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(stream).lines();
    tokio::time::timeout(wait, async {
        while let Ok(Some(l)) = lines.next_line().await {
            if let Ok(v) = serde_json::from_str::<Value>(l.trim())
                && let Some(t) = want(&v)
            {
                return Ok(t);
            }
        }
        Err("phone side closed the connection".to_owned())
    })
    .await
    .map_err(|_| "phone side did not answer in time".to_owned())?
}

/// A data query (`{"cmd":"get_…"}` → `{"type":"data","items":[…]}`)
async fn query<T: for<'de> Deserialize<'de>>(cmd: &str) -> Result<Vec<T>> {
    let items = request(json!({ "cmd": cmd }), Duration::from_secs(8), |v| {
        (v.get("type").and_then(Value::as_str) == Some("data")).then(|| v.get("items").cloned().unwrap_or(Value::Null))
    })
    .await?;
    serde_json::from_value::<Vec<T>>(items).map_err(|e| format!("unexpected reply: {e}"))
}

/// A command, waiting for its ack
async fn command(cmd: Value) -> Result<()> {
    request(cmd, Duration::from_secs(5), |v| {
        v.get("ok").and_then(Value::as_bool).map(|ok| {
            if ok { Ok(()) } else { Err(v.get("error").and_then(Value::as_str).unwrap_or("failed").to_owned()) }
        })
    })
    .await?
}

fn sim_arg(sim: i32) -> Value {
    if sim < 0 { Value::Null } else { json!(sim) }
}

fn ms(s: &str) -> i64 {
    s.trim().parse::<i64>().unwrap_or(0)
}

// ── Records as the bridge sends them ──

#[derive(Deserialize)]
struct SmsRow {
    address: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    incoming: bool,
}

#[derive(Deserialize)]
struct ContactRow {
    #[serde(default)]
    name: String,
    number: String,
}

#[derive(Deserialize)]
struct CallRow {
    number: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    call_type: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    duration: String,
    #[serde(default)]
    app: String,
    #[serde(default)]
    app_package: String,
}

#[derive(Deserialize)]
struct SimRow {
    sub_id: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    slot: i32,
    #[serde(default)]
    default_sms: bool,
}

// ── Queries ──

pub async fn messages() -> Result<Vec<TextMessage>> {
    let rows: Vec<SmsRow> = query("get_sms_list").await?;
    let mut out: Vec<TextMessage> = rows
        .into_iter()
        .map(|r| TextMessage { address: r.address, body: r.body, timestamp_ms: ms(&r.date), incoming: r.incoming })
        .collect();
    out.sort_by(|a, b| b.timestamp_ms.cmp(&a.timestamp_ms));
    Ok(out)
}

pub async fn contacts() -> Result<Vec<Contact>> {
    let rows: Vec<ContactRow> = query("get_contacts").await?;
    let mut out: Vec<Contact> = rows.into_iter().map(|r| Contact { name: r.name, number: r.number }).collect();
    out.sort_by_key(|c| c.name.to_lowercase());
    Ok(out)
}

pub async fn call_history() -> Result<Vec<CallRecordDetailed>> {
    let rows: Vec<CallRow> = query("get_call_log").await?;
    Ok(rows
        .into_iter()
        .map(|r| CallRecordDetailed {
            kind: match r.call_type.to_ascii_lowercase().as_str() {
                "incoming" => "incoming",
                "outgoing" => "outgoing",
                "missed" => "missed",
                "rejected" => "rejected",
                "blocked" => "blocked",
                "voicemail" => "voicemail",
                _ => "unknown",
            }
            .to_owned(),
            number: r.number,
            name: r.name,
            timestamp_ms: ms(&r.date),
            duration_s: r.duration.trim().parse().unwrap_or(0),
            app: r.app,
            app_package: r.app_package,
        })
        .collect())
}

pub async fn sims() -> Result<Vec<Sim>> {
    let rows: Vec<SimRow> = query("get_sims").await?;
    let mut out: Vec<Sim> =
        rows.into_iter().map(|r| Sim { id: r.sub_id, slot: r.slot, name: r.name, default_for_messages: r.default_sms }).collect();
    out.sort_by_key(|s| s.slot);
    Ok(out)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MobileInfoRow {
    sims: Vec<SimInfoRow>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SimInfoRow {
    sub_id: i32,
    slot: i32,
    carrier: String,
    number: String,
    enabled: bool,
    roaming_now: bool,
    signal: Option<i32>,
    network: String,
}

pub async fn sim_status() -> Result<Vec<SimStatus>> {
    let rows: Vec<MobileInfoRow> = query("get_mobile_info").await?;
    let mut sims: Vec<SimInfoRow> = rows.into_iter().flat_map(|r| r.sims).filter(|s| s.enabled).collect();
    sims.sort_by_key(|s| s.slot);
    Ok(sims
        .into_iter()
        .map(|s| SimStatus {
            id: s.sub_id,
            carrier: s.carrier,
            network: s.network,
            signal: s.signal.unwrap_or(-1),
            roaming: s.roaming_now,
            number: s.number,
        })
        .collect())
}

/// Android's half of the newer services (EnzServices on the Java side): `op` + arguments in,
/// the reply object out (an `{"ok": false, "error": …}` reply becomes the error)
pub async fn svc(op: &str, args: Value, wait: Duration) -> Result<Value> {
    let mut req = if args.is_object() { args } else { json!({}) };
    req["op"] = json!(op);
    let reply = request(json!({ "cmd": "service", "request": req }), wait, |v| {
        (v.get("type").and_then(Value::as_str) == Some("data"))
            .then(|| v.get("items").and_then(|i| i.get(0)).cloned().unwrap_or(Value::Null))
    })
    .await?;
    if reply.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(reply)
    } else {
        Err(reply.get("error").and_then(Value::as_str).unwrap_or("failed").to_owned())
    }
}

/// The shared cache as the chroot sees it (Android's app cache dir)
pub const SHARED: &str = "/androidcache";

pub fn fix_from(v: &Value) -> LocationFix {
    let f = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
    LocationFix {
        latitude: f("lat", 0.0),
        longitude: f("lon", 0.0),
        altitude: f("alt", f64::NAN),
        accuracy: f("accuracy", -1.0),
        speed: f("speed", -1.0),
        bearing: f("bearing", -1.0),
        timestamp_ms: v.get("time_ms").and_then(Value::as_i64).unwrap_or(0),
        provider: v.get("provider").and_then(Value::as_str).unwrap_or("").to_owned(),
    }
}

pub fn calls_from(v: &Value) -> Vec<ActiveCall> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|c| {
                    let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
                    let b = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
                    ActiveCall {
                        id: c.get("id").and_then(Value::as_i64).unwrap_or(0) as i32,
                        number: s("number"),
                        name: s("name"),
                        state: s("state"),
                        conference: b("conference"),
                        members: c.get("members").and_then(Value::as_i64).unwrap_or(0) as i32,
                        can_hold: b("can_hold"),
                        can_merge: b("can_merge"),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

// ── Commands ──

pub async fn send_message(address: &str, body: &str, sim: i32) -> Result<()> {
    command(json!({ "cmd": "send_sms", "number": address, "body": body, "sub_id": sim_arg(sim) })).await
}

pub async fn mark_read(address: &str) -> Result<()> {
    command(json!({ "cmd": "mark_sms_read", "address": address })).await
}

pub async fn dial(number: &str, sim: i32) -> Result<()> {
    command(json!({ "cmd": "place_call", "number": number, "sub_id": sim_arg(sim) })).await
}

pub async fn answer() -> Result<()> {
    command(json!({ "cmd": "call_answer" })).await
}

pub async fn hang_up() -> Result<()> {
    command(json!({ "cmd": "call_hangup" })).await
}

pub async fn set_muted(muted: bool) -> Result<()> {
    command(json!({ "cmd": "call_set_mute", "muted": muted })).await
}

pub async fn set_speaker(speaker: bool) -> Result<()> {
    command(json!({ "cmd": "call_set_speaker", "speaker": speaker })).await
}

pub async fn send_dtmf(digits: &str) -> Result<()> {
    for d in digits.chars().filter(|c| c.is_ascii_digit() || matches!(c, '*' | '#')) {
        command(json!({ "cmd": "call_dtmf", "digit": d.to_string() })).await?;
    }
    Ok(())
}

pub async fn open_messages(address: &str) -> Result<()> {
    command(json!({ "cmd": "open_messages", "number": address })).await
}

/// A bridge command the system UI also uses (set_wifi, set_brightness, …)
pub async fn system_command(cmd: Value) -> Result<()> {
    command(cmd).await
}

pub async fn vibrate(ms: u32) -> Result<()> {
    command(json!({ "cmd": "haptic", "ms": ms.clamp(1, 1000) })).await
}

pub async fn set_torch(on: bool) -> Result<()> {
    command(json!({ "cmd": "set_flashlight", "enabled": on })).await
}

pub async fn dismiss_notification(key: &str) -> Result<()> {
    command(json!({ "cmd": "dismiss_android_notification", "key": key })).await
}

pub async fn dismiss_all_notifications() -> Result<()> {
    command(json!({ "cmd": "clear_android_notifications" })).await
}

// ── Events ──

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallState {
    pub state: String,
    pub number: String,
    pub name: String,
    pub muted: bool,
    pub speaker: bool,
}

/// Battery, connectivity, sound mode, torch (the bridge's "device_state")
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DeviceState {
    pub battery_level: i32,
    pub battery_charging: bool,
    pub wifi_enabled: bool,
    pub wifi_connected: bool,
    pub wifi_ssid: String,
    pub wifi_signal: i32,
    pub mobile_data: bool,
    pub airplane: bool,
    pub bluetooth_enabled: bool,
    pub bluetooth_connected: bool,
    pub bluetooth_device: String,
    pub ringer_mode: String,
    pub dnd: bool,
    pub torch: bool,
    pub torch_available: bool,
    pub dark: bool,
    pub model: String,
    pub android_version: String,
    pub brightness: f64,
    pub auto_brightness: bool,
    pub media_volume: i64,
    pub ring_volume: i64,
    pub alarm_volume: i64,
    pub auto_rotate: bool,
    pub night_light: bool,
    pub screen_timeout: i64,
}

#[derive(Deserialize)]
struct NotificationRow {
    #[serde(default)]
    key: String,
    #[serde(default)]
    app: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    when: u64,
    #[serde(default)]
    clearable: bool,
}

#[derive(Debug)]
pub enum Event {
    Location(LocationFix),
    Sensor(String, Vec<f64>, i64),
    Calls(Vec<ActiveCall>),
    Connected(bool),
    Call(CallState),
    Device(DeviceState),
    Notifications(Vec<AndroidNotification>),
    MessagesChanged,
}

/// Follow the phone side: the bridge's "phone" topic only sends the call state when it
/// changes and "messages changed" — nothing per gesture or window, so this task sleeps on its
/// socket while the phone is used or asleep. Reconnects with a growing pause.
pub async fn follow(tx: mpsc::Sender<Event>) {
    let mut pause = Duration::from_secs(1);
    loop {
        if let Ok(mut stream) = UnixStream::connect(socket_path()).await
            && stream.write_all(b"{\"cmd\":\"subscribe\",\"topics\":[\"phone\"]}\n").await.is_ok()
        {
            pause = Duration::from_secs(1);
            let _ = tx.send(Event::Connected(true)).await;
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(l.trim()) else { continue };
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
                let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
                let ev = match v.get("type").and_then(Value::as_str) {
                    Some("phone_state") => Event::Call(CallState {
                        state: if s("call_state").is_empty() { "idle".to_owned() } else { s("call_state") },
                        number: s("call_number"),
                        name: s("call_name"),
                        muted: b("call_muted"),
                        speaker: b("call_speaker"),
                    }),
                    Some("phone_event") if s("event") == "messages_changed" => Event::MessagesChanged,
                    Some("svc_event") => match v.get("kind").and_then(Value::as_str) {
                        Some("location") => Event::Location(fix_from(&v)),
                        Some("sensor") => Event::Sensor(
                            s("sensor"),
                            v.get("values")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                                .unwrap_or_default(),
                            v.get("time_ms").and_then(Value::as_i64).unwrap_or(0),
                        ),
                        Some("calls") => Event::Calls(calls_from(v.get("calls").unwrap_or(&Value::Null))),
                        _ => continue,
                    },
                    Some("device_state") => match serde_json::from_value::<DeviceState>(v.clone()) {
                        Ok(d) => Event::Device(d),
                        Err(_) => continue,
                    },
                    Some("notifications") => {
                        let rows: Vec<NotificationRow> =
                            v.get("items").cloned().and_then(|i| serde_json::from_value(i).ok()).unwrap_or_default();
                        let mut list: Vec<AndroidNotification> = rows
                            .into_iter()
                            .map(|r| AndroidNotification {
                                key: r.key,
                                app: r.app,
                                title: r.title,
                                text: r.text,
                                timestamp_ms: r.when as i64 * 1000,
                                clearable: r.clearable,
                            })
                            .collect();
                        list.sort_by(|a, b| b.timestamp_ms.cmp(&a.timestamp_ms));
                        Event::Notifications(list)
                    }
                    _ => continue,
                };
                if tx.send(ev).await.is_err() {
                    return;
                }
            }
            let _ = tx.send(Event::Connected(false)).await;
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(30));
    }
}
