//! API 1.2: Location, Sensors, Camera, CallControl, ContactsEditor, MultimediaMessages.
//!
//! Location and sensors are per-app *requests*: Android tracks only what running apps asked
//! for (the fastest interval among them), an app's request goes away with its D-Bus
//! connection, and a suspended app's (SIGSTOP, see the shell's app lifecycle) request is paused
//! until it runs again. The suspend check runs every 10 s only while any request exists.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use enzimos_phone::{ActiveCall, Attachment, CameraInfo, ContactEntry, LocationFix, Message, SensorInfo};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Notify};
use zbus::fdo;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

use crate::android;
use crate::permissions::gate;

fn err(e: String) -> fdo::Error {
    fdo::Error::Failed(e)
}

const SHORT: Duration = Duration::from_secs(8);
const CAMERA: Duration = Duration::from_secs(15);
const MMS: Duration = Duration::from_secs(30);

// ── requests (location / sensors) ──

#[derive(Default)]
struct Session {
    location: Option<(u32, bool)>,
    sensors: HashMap<String, u32>,
    pid: Option<u32>,
    suspended: bool,
}

#[derive(Default)]
struct Requests {
    sessions: HashMap<String, Session>,
    /// What Android is doing now
    applied_location: Option<(u32, bool)>,
    applied_sensors: HashMap<String, u32>,
}

#[derive(Clone)]
pub struct Tracker {
    inner: Arc<Mutex<Requests>>,
    wake: Arc<Notify>,
}

impl Tracker {
    pub fn new() -> Self {
        Self { inner: Arc::new(Mutex::new(Requests::default())), wake: Arc::new(Notify::new()) }
    }

    async fn edit(&self, conn: &zbus::Connection, sender: &str, f: impl FnOnce(&mut Session)) -> Result<(), String> {
        let mut r = self.inner.lock().await;
        let new = !r.sessions.contains_key(sender);
        let s = r.sessions.entry(sender.to_owned()).or_default();
        f(s);
        if new {
            s.pid = pid_of(conn, sender).await;
            self.wake.notify_one();
            watch_leaving(conn, sender);
        }
        if s.location.is_none() && s.sensors.is_empty() {
            r.sessions.remove(sender);
        }
        apply(&mut r).await
    }

    /// The phone side restarted (it forgot what it was doing): ask again
    pub async fn reapply(&self) {
        let mut r = self.inner.lock().await;
        r.applied_location = None;
        r.applied_sensors.clear();
        if !r.sessions.is_empty() {
            let _ = apply(&mut r).await;
        }
    }

    /// An app left the bus: its requests end
    pub async fn gone(&self, name: &str) {
        let mut r = self.inner.lock().await;
        if r.sessions.remove(name).is_some() {
            let _ = apply(&mut r).await;
        }
    }

    /// While requests exist: every 10 s, pause the ones of suspended apps / resume
    pub async fn watch_suspended(self) {
        loop {
            if self.inner.lock().await.sessions.is_empty() {
                self.wake.notified().await;
                continue;
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
            let mut r = self.inner.lock().await;
            let mut changed = false;
            for s in r.sessions.values_mut() {
                let now = s.pid.is_some_and(stopped);
                if now != s.suspended {
                    s.suspended = now;
                    changed = true;
                }
            }
            if changed {
                let _ = apply(&mut r).await;
            }
        }
    }
}

static TRACKER: std::sync::OnceLock<Tracker> = std::sync::OnceLock::new();

pub fn set_tracker(t: Tracker) {
    let _ = TRACKER.set(t);
}

/// When the app behind `name` leaves the bus, its requests end and a recording it started is
/// saved. A match on just that name (not every client of the session bus)
pub fn watch_leaving(conn: &zbus::Connection, name: &str) {
    let (conn, name) = (conn.clone(), name.to_owned());
    tokio::spawn(async move {
        use futures_lite::StreamExt;
        let Ok(dbus) = fdo::DBusProxy::new(&conn).await else { return };
        let Ok(mut changes) = dbus.receive_name_owner_changed_with_args(&[(0, name.as_str())]).await else { return };
        // already gone before the match was in place?
        let here = match zbus::names::BusName::try_from(name.clone()) {
            Ok(n) => dbus.name_has_owner(n).await.unwrap_or(false),
            Err(_) => false,
        };
        if here {
            while let Some(sig) = changes.next().await {
                if sig.args().is_ok_and(|a| a.new_owner().is_none()) {
                    break;
                }
            }
        }
        if let Some(t) = TRACKER.get() {
            t.gone(&name).await;
        }
        crate::permissions::forget_sender(&name).await;
        crate::admin::owner_gone(&name).await;
        owner_gone(&name).await;
    });
}

/// The process behind a bus name
async fn pid_of(conn: &zbus::Connection, sender: &str) -> Option<u32> {
    let dbus = fdo::DBusProxy::new(conn).await.ok()?;
    let name = zbus::names::BusName::try_from(sender.to_owned()).ok()?;
    dbus.get_connection_unix_process_id(name).await.ok()
}

/// Suspended (SIGSTOP: state "T")
fn stopped(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| s.rsplit_once(')').map(|(_, rest)| rest.trim_start().starts_with('T')))
        .unwrap_or(false)
}

/// Make Android do what the running apps asked for (and nothing more)
async fn apply(r: &mut Requests) -> Result<(), String> {
    let live = r.sessions.values().filter(|s| !s.suspended);
    let mut want_loc: Option<(u32, bool)> = None;
    let mut want_sensors: HashMap<String, u32> = HashMap::new();
    for s in live {
        if let Some((i, p)) = s.location {
            want_loc = Some(match want_loc {
                Some((wi, wp)) => (wi.min(i), wp || p),
                None => (i, p),
            });
        }
        for (k, i) in &s.sensors {
            let e = want_sensors.entry(k.clone()).or_insert(*i);
            *e = (*e).min(*i);
        }
    }
    let mut first_err = None;
    if want_loc != r.applied_location {
        let res = match want_loc {
            Some((i, p)) => android::svc("location.start", json!({ "interval_ms": i, "precise": p }), SHORT).await,
            None => android::svc("location.stop", json!({}), SHORT).await,
        };
        match res {
            Ok(_) => r.applied_location = want_loc,
            Err(e) => first_err = Some(e),
        }
    }
    let running: Vec<String> = r.applied_sensors.keys().cloned().collect();
    for k in running {
        if !want_sensors.contains_key(&k) && android::svc("sensors.stop", json!({ "kind": k }), SHORT).await.is_ok() {
            r.applied_sensors.remove(&k);
        }
    }
    for (k, i) in want_sensors {
        if r.applied_sensors.get(&k) != Some(&i) {
            match android::svc("sensors.start", json!({ "kind": k, "interval_ms": i }), SHORT).await {
                Ok(_) => {
                    r.applied_sensors.insert(k, i);
                }
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}

fn sender_of(h: &Header<'_>) -> fdo::Result<String> {
    h.sender().map(|s| s.to_string()).ok_or_else(|| fdo::Error::Failed("no sender".into()))
}

// ── dev.enzim.Phone1.Location ──

pub struct LocationIface {
    pub tracker: Tracker,
}

#[zbus::interface(name = "dev.enzim.Phone1.Location")]
impl LocationIface {
    async fn status(&self) -> fdo::Result<(bool, bool)> {
        let v = android::svc("location.status", json!({}), SHORT).await.map_err(err)?;
        Ok((v["enabled"].as_bool().unwrap_or(false), v["permitted"].as_bool().unwrap_or(false)))
    }

    async fn start(
        &self,
        interval_ms: u32,
        precise: bool,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<()> {
        gate(&h, "location").await?;
        let who = sender_of(&h)?;
        self.tracker
            .edit(conn, &who, |s| s.location = Some((interval_ms.max(500), precise)))
            .await
            .map_err(err)
    }

    async fn stop(&self, #[zbus(header)] h: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> fdo::Result<()> {
        let who = sender_of(&h)?;
        self.tracker.edit(conn, &who, |s| s.location = None).await.map_err(err)
    }

    async fn last(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<(bool, LocationFix)> {
        gate(&gate_h, "location").await?;
        let v = android::svc("location.last", json!({}), SHORT).await.map_err(err)?;
        Ok(match v.get("fix") {
            Some(f) => (true, android::fix_from(f)),
            None => (false, android::fix_from(&Value::Null)),
        })
    }

    #[zbus(signal)]
    pub async fn updated(emitter: &SignalEmitter<'_>, fix: LocationFix) -> zbus::Result<()>;
}

// ── dev.enzim.Phone1.Sensors ──

pub struct SensorsIface {
    pub tracker: Tracker,
}

const SENSOR_KINDS: [&str; 10] = [
    "accelerometer", "gyroscope", "magnetometer", "gravity", "linear_acceleration",
    "orientation", "light", "proximity", "pressure", "steps",
];

#[zbus::interface(name = "dev.enzim.Phone1.Sensors")]
impl SensorsIface {
    async fn list(&self) -> fdo::Result<Vec<SensorInfo>> {
        let v = android::svc("sensors.list", json!({}), SHORT).await.map_err(err)?;
        Ok(v["sensors"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|s| SensorInfo {
                        kind: s["kind"].as_str().unwrap_or("").to_owned(),
                        name: s["name"].as_str().unwrap_or("").to_owned(),
                        vendor: s["vendor"].as_str().unwrap_or("").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn start(
        &self,
        kind: &str,
        interval_ms: u32,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<()> {
        if !SENSOR_KINDS.contains(&kind) {
            return Err(fdo::Error::InvalidArgs(format!("unknown sensor {kind}")));
        }
        let who = sender_of(&h)?;
        let k = kind.to_owned();
        self.tracker
            .edit(conn, &who, |s| {
                s.sensors.insert(k, interval_ms.max(20));
            })
            .await
            .map_err(err)
    }

    async fn stop(&self, kind: &str, #[zbus(header)] h: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> fdo::Result<()> {
        let who = sender_of(&h)?;
        self.tracker
            .edit(conn, &who, |s| {
                s.sensors.remove(kind);
            })
            .await
            .map_err(err)
    }

    #[zbus(signal)]
    pub async fn reading(emitter: &SignalEmitter<'_>, kind: String, values: Vec<f64>, timestamp_ms: i64) -> zbus::Result<()>;
}

// ── files between Android and the chroot ──

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/root".into()))
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// Move a file Android left in the shared cache to `dest` (its folder is created)
fn take_from_shared(rel: &str, dest: &Path) -> Result<(), String> {
    if rel.contains("..") {
        return Err("bad file from the phone side".into());
    }
    let src = Path::new(android::SHARED).join(rel);
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if std::fs::rename(&src, dest).is_err() {
        std::fs::copy(&src, dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let _ = std::fs::remove_file(&src);
    }
    Ok(())
}

// ── dev.enzim.Phone1.Camera ──

pub struct CameraIface;

#[zbus::interface(name = "dev.enzim.Phone1.Camera")]
impl CameraIface {
    async fn list(&self) -> fdo::Result<Vec<CameraInfo>> {
        let v = android::svc("camera.list", json!({}), SHORT).await.map_err(err)?;
        Ok(v["cameras"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| CameraInfo {
                        id: c["id"].as_str().unwrap_or("").to_owned(),
                        facing: c["facing"].as_str().unwrap_or("").to_owned(),
                        width: c["width"].as_u64().unwrap_or(0) as u32,
                        height: c["height"].as_u64().unwrap_or(0) as u32,
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn take_photo(&self, id: &str, path: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<String> {
        gate(&gate_h, "camera").await?;
        let v = android::svc("camera.take", json!({ "id": id }), CAMERA).await.map_err(err)?;
        let rel = v["file"].as_str().ok_or_else(|| err("no picture".into()))?;
        let dest = if path.is_empty() {
            home().join("Pictures").join(format!("IMG_{}.jpg", now_ms()))
        } else {
            PathBuf::from(path)
        };
        take_from_shared(rel, &dest).map_err(err)?;
        Ok(dest.display().to_string())
    }

    async fn start_recording(
        &self,
        id: &str,
        width: u32,
        height: u32,
        fps: u32,
        with_sound: bool,
        path: &str,
        #[zbus(header)] h: Header<'_>,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<(u32, u32)> {
        gate(&h, "camera").await?;
        if with_sound {
            gate(&h, "microphone").await?;
        }
        let owner = sender_of(&h)?;
        let mut rec = RECORDING.lock().await;
        watch_leaving(conn, &owner);
        if rec.is_some() {
            return Err(fdo::Error::Failed("already recording".into()));
        }
        let v = android::svc(
            "camera.record_start",
            json!({ "id": id, "width": width, "height": height, "fps": fps, "audio": with_sound }),
            CAMERA,
        )
        .await
        .map_err(err)?;
        let dest = if path.is_empty() {
            home().join("Videos").join(format!("VID_{}.mp4", now_ms()))
        } else {
            PathBuf::from(path)
        };
        *rec = Some(Recording { owner, dest });
        drop(rec);
        let _ = self.recording_changed(&e).await;
        Ok((v["width"].as_u64().unwrap_or(0) as u32, v["height"].as_u64().unwrap_or(0) as u32))
    }

    async fn stop_recording(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) -> fdo::Result<String> {
        let r = finish_recording().await;
        let _ = self.recording_changed(&e).await;
        r
    }

    #[zbus(property)]
    async fn recording(&self) -> bool {
        RECORDING.lock().await.is_some()
    }

    /// (min zoom, max zoom, torch, tap to focus, ev min, ev max, ev step) of the camera on now
    /// (or the back camera)
    async fn controls(&self) -> fdo::Result<(f64, f64, bool, bool, f64, f64, f64)> {
        let v = android::svc("camera.controls", json!({}), SHORT).await.map_err(err)?;
        let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let b = |k: &str| v[k].as_bool().unwrap_or(false);
        Ok((f("min_zoom"), f("max_zoom"), b("torch"), b("focus"), f("ev_min"), f("ev_max"), f("ev_step")))
    }

    async fn set_zoom(&self, ratio: f64, #[zbus(header)] h: Header<'_>) -> fdo::Result<f64> {
        gate(&h, "camera").await?;
        let v = android::svc("camera.set", json!({ "zoom": ratio }), SHORT).await.map_err(err)?;
        Ok(v["zoom"].as_f64().unwrap_or(1.0))
    }

    async fn set_torch(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "camera").await?;
        android::svc("camera.set", json!({ "torch": on }), SHORT).await.map(|_| ()).map_err(err)
    }

    async fn focus_at(&self, x: f64, y: f64, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "camera").await?;
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return Err(fdo::Error::InvalidArgs("x and y are 0.0–1.0 in the frame".into()));
        }
        android::svc("camera.set", json!({ "focus_x": x, "focus_y": y }), SHORT).await.map(|_| ()).map_err(err)
    }

    async fn auto_focus(&self, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "camera").await?;
        android::svc("camera.set", json!({ "focus_x": -1.0 }), SHORT).await.map(|_| ()).map_err(err)
    }

    async fn set_exposure(&self, ev: f64, #[zbus(header)] h: Header<'_>) -> fdo::Result<f64> {
        gate(&h, "camera").await?;
        let v = android::svc("camera.set", json!({ "ev": ev }), SHORT).await.map_err(err)?;
        Ok(v["ev"].as_f64().unwrap_or(0.0))
    }

    async fn open_stream(
        &self,
        id: &str,
        width: u32,
        height: u32,
        fps: u32,
        format: &str,
        #[zbus(header)] h: Header<'_>,
    ) -> fdo::Result<(zbus::zvariant::OwnedFd, u32, u32, String, u32)> {
        gate(&h, "camera").await?;
        if !matches!(format, "i420" | "jpeg") {
            return Err(fdo::Error::InvalidArgs("format is i420 or jpeg".into()));
        }
        let (id, format) = (id.to_owned(), format.to_owned());
        let (fd, v) = tokio::task::spawn_blocking(move || crate::v13::open_camera_stream(&id, width, height, fps, &format))
            .await
            .map_err(|e| err(e.to_string()))?
            .map_err(err)?;
        Ok((
            zbus::zvariant::OwnedFd::from(fd),
            v["width"].as_u64().unwrap_or(0) as u32,
            v["height"].as_u64().unwrap_or(0) as u32,
            v["format"].as_str().unwrap_or("").to_owned(),
            v["fps"].as_u64().unwrap_or(0) as u32,
        ))
    }
}

struct Recording {
    /// The app that started it (its exit stops and saves it)
    owner: String,
    dest: PathBuf,
}

static RECORDING: Mutex<Option<Recording>> = Mutex::const_new(None);

/// Stop the recording and move it where its app wanted it
async fn finish_recording() -> fdo::Result<String> {
    let Some(r) = RECORDING.lock().await.take() else {
        return Err(fdo::Error::Failed("not recording".into()));
    };
    let v = android::svc("camera.record_stop", json!({}), CAMERA).await.map_err(err)?;
    let rel = v["file"].as_str().ok_or_else(|| err("no recording".into()))?;
    take_from_shared(rel, &r.dest).map_err(err)?;
    Ok(r.dest.display().to_string())
}

/// An app left the bus: a recording it started is saved
pub async fn owner_gone(name: &str) {
    let mine = RECORDING.lock().await.as_ref().is_some_and(|r| r.owner == name);
    if mine {
        match finish_recording().await {
            Ok(p) => eprintln!("enzimos-phoned: recording saved at {p} (its app left)"),
            Err(e) => eprintln!("enzimos-phoned: recording of a closed app: {e}"),
        }
    }
}

// ── dev.enzim.Phone1.CallControl ──

pub struct CallControlIface {
    pub calls: Vec<ActiveCall>,
}

#[zbus::interface(name = "dev.enzim.Phone1.CallControl")]
impl CallControlIface {
    async fn hold(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::svc("calls.hold", json!({ "hold": true }), SHORT).await.map(|_| ()).map_err(err)
    }

    async fn resume(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::svc("calls.hold", json!({ "hold": false }), SHORT).await.map(|_| ()).map_err(err)
    }

    async fn swap(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::svc("calls.swap", json!({}), SHORT).await.map(|_| ()).map_err(err)
    }

    async fn merge(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::svc("calls.merge", json!({}), SHORT).await.map(|_| ()).map_err(err)
    }

    #[zbus(property)]
    fn calls(&self) -> Vec<ActiveCall> {
        self.calls.clone()
    }
}

// ── dev.enzim.Phone1.ContactsEditor ──

pub struct ContactsEditorIface {
    /// Called after a change (the Contacts.List cache)
    pub changed: Arc<Notify>,
}

#[zbus::interface(name = "dev.enzim.Phone1.ContactsEditor")]
impl ContactsEditorIface {
    async fn entries(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<ContactEntry>> {
        gate(&gate_h, "contacts").await?;
        let v = android::svc("contacts.entries", json!({}), SHORT).await.map_err(err)?;
        Ok(v["entries"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| ContactEntry {
                        id: c["id"].as_i64().unwrap_or(-1),
                        name: c["name"].as_str().unwrap_or("").to_owned(),
                        number: c["number"].as_str().unwrap_or("").to_owned(),
                        label: c["label"].as_str().unwrap_or("").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn add(&self, name: &str, number: &str, label: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<i64> {
        gate(&gate_h, "contacts").await?;
        let v = android::svc("contacts.add", json!({ "name": name, "number": number, "label": label }), SHORT)
            .await
            .map_err(err)?;
        self.changed.notify_one();
        Ok(v["id"].as_i64().unwrap_or(-1))
    }

    async fn update(&self, id: i64, name: &str, number: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "contacts").await?;
        android::svc("contacts.update", json!({ "id": id, "name": name, "number": number }), SHORT)
            .await
            .map_err(err)?;
        self.changed.notify_one();
        Ok(())
    }

    async fn delete(&self, id: i64, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "contacts").await?;
        android::svc("contacts.delete", json!({ "id": id }), SHORT).await.map_err(err)?;
        self.changed.notify_one();
        Ok(())
    }
}

// ── dev.enzim.Phone1.MultimediaMessages ──

pub struct MultimediaIface {
    pub cache: Arc<Mutex<Option<Vec<Message>>>>,
}

#[zbus::interface(name = "dev.enzim.Phone1.MultimediaMessages")]
impl MultimediaIface {
    async fn list_all(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<Message>> {
        gate(&gate_h, "messages").await?;
        if let Some(v) = self.cache.lock().await.clone() {
            return Ok(v);
        }
        let (sms, mms) = tokio::join!(android::messages(), android::svc("mms.list", json!({}), SHORT));
        let mut all: Vec<Message> = sms
            .map_err(err)?
            .into_iter()
            .map(|m| Message {
                kind: "sms".into(),
                address: m.address,
                body: m.body,
                subject: String::new(),
                timestamp_ms: m.timestamp_ms,
                incoming: m.incoming,
                status: String::new(),
                attachments: Vec::new(),
            })
            .collect();
        // a phone without picture messages (or MMS not readable yet) still lists its texts
        if let Ok(v) = mms {
            for m in v["messages"].as_array().into_iter().flatten() {
                all.push(Message {
                    kind: "mms".into(),
                    address: m["address"].as_str().unwrap_or("").to_owned(),
                    body: m["body"].as_str().unwrap_or("").to_owned(),
                    subject: m["subject"].as_str().unwrap_or("").to_owned(),
                    timestamp_ms: m["date_ms"].as_i64().unwrap_or(0),
                    incoming: m["incoming"].as_bool().unwrap_or(false),
                    status: m["status"].as_str().unwrap_or("").to_owned(),
                    attachments: m["attachments"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|a| Attachment {
                            part_id: a["part_id"].as_i64().unwrap_or(-1),
                            mime: a["mime"].as_str().unwrap_or("").to_owned(),
                            name: a["name"].as_str().unwrap_or("").to_owned(),
                        })
                        .collect(),
                });
            }
        }
        all.sort_by(|a, b| b.timestamp_ms.cmp(&a.timestamp_ms));
        *self.cache.lock().await = Some(all.clone());
        Ok(all)
    }

    async fn save_attachment(&self, part_id: i64, path: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<String> {
        gate(&gate_h, "messages").await?;
        let v = android::svc("mms.save_part", json!({ "part_id": part_id }), SHORT).await.map_err(err)?;
        let rel = v["file"].as_str().ok_or_else(|| err("no data".into()))?;
        let dest = if path.is_empty() {
            let name = Path::new(rel).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            home().join("Downloads").join(name)
        } else {
            PathBuf::from(path)
        };
        take_from_shared(rel, &dest).map_err(err)?;
        Ok(dest.display().to_string())
    }

    async fn send(&self, to: Vec<String>, body: &str, subject: &str, files: Vec<String>, sim: i32, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "messages").await?;
        if to.iter().all(|t| t.trim().is_empty()) {
            return Err(fdo::Error::InvalidArgs("no recipient".into()));
        }
        // Hand the files to Android through the shared cache
        let out = Path::new(android::SHARED).join("mms-out");
        let mut rels = Vec::new();
        let mut copies = Vec::new();
        if !files.is_empty() {
            std::fs::create_dir_all(&out).map_err(|e| err(format!("{}: {e}", out.display())))?;
            set_mode(&out, 0o755);
        }
        for (i, f) in files.iter().enumerate() {
            let src = Path::new(f);
            let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("file{i}"));
            let dst = out.join(format!("{}_{i}_{name}", now_ms()));
            std::fs::copy(src, &dst).map_err(|e| err(format!("{f}: {e}")))?;
            set_mode(&dst, 0o644);
            rels.push(format!("mms-out/{}", dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            copies.push(dst);
        }
        let res = android::svc(
            "mms.send",
            json!({ "to": to, "body": body, "subject": subject, "files": rels, "sub_id": sim }),
            MMS,
        )
        .await;
        for c in copies {
            let _ = std::fs::remove_file(c);
        }
        *self.cache.lock().await = None;
        res.map(|_| ()).map_err(err)
    }
}

fn set_mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
}
