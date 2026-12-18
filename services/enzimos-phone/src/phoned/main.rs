//! enzimos-phoned: provides `dev.enzim.Phone1` (API v1, see the `enzimos_phone` library) on the
//! session bus, on top of the Android side (`android` module).
//!
//! Started on demand by D-Bus (`dev.enzim.Phone1.service`). Costs nothing while nobody uses
//! it; once running it waits on two sockets (D-Bus, the bridge's "phone" topic) and wakes
//! only for an app's call, a change of call state or a new text. Lists are cached and
//! refreshed only when the phone side says they changed.

mod admin;
mod android;
mod links;
mod mic;
mod permissions;
mod v12;
mod v13;
mod v18;
mod v19;
// iCalendar ↔ Android's event fields: the sync service's own code (one place for the format)
#[path = "../../../enzimos-dav/src/ical.rs"]
mod ical;
#[allow(dead_code)]
#[path = "../../../enzimos-dav/src/lines.rs"]
mod lines;

use std::sync::Arc;
use std::time::{Duration, Instant};

use enzimos_phone::{API_REVISION, API_VERSION, AndroidNotification, BUS_NAME, CallRecord, CallRecordDetailed, Contact, OBJECT_PATH, Sim, SimStatus, TextMessage};
use tokio::sync::{Mutex, mpsc};
use zbus::fdo;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

use crate::permissions::gate;

/// The session bus the shell starts (used when not launched by D-Bus activation)
const SHELL_BUS: &str = "unix:path=/tmp/enzimos-mobile-dbus.sock";
/// Contacts / SIMs change rarely and aren't announced: re-read at most this often
const SLOW_TTL: Duration = Duration::from_secs(300);

fn err(e: String) -> fdo::Error {
    fdo::Error::Failed(e)
}

/// A list kept until the phone side says it changed (or it gets old)
struct Cached<T> {
    value: Option<(Vec<T>, Instant)>,
    ttl: Option<Duration>,
}

impl<T: Clone> Cached<T> {
    const fn new(ttl: Option<Duration>) -> Self {
        Self { value: None, ttl }
    }
    fn get(&self) -> Option<Vec<T>> {
        let (v, at) = self.value.as_ref()?;
        if self.ttl.is_some_and(|t| at.elapsed() > t) {
            return None;
        }
        Some(v.clone())
    }
    fn put(&mut self, v: &[T]) {
        self.value = Some((v.to_vec(), Instant::now()));
    }
    fn clear(&mut self) {
        self.value = None;
    }
}

#[derive(Default)]
struct Caches {
    messages: Option<Cached<TextMessage>>,
    history: Option<Cached<CallRecordDetailed>>,
    contacts: Option<Cached<Contact>>,
    sims: Option<Cached<Sim>>,
}

type Shared = Arc<Mutex<Caches>>;

macro_rules! cached {
    ($caches:expr, $field:ident, $ttl:expr, $load:expr) => {{
        if let Some(v) = $caches.lock().await.$field.as_ref().and_then(|c| c.get()) {
            return Ok(v);
        }
        let v = $load.await.map_err(err)?;
        $caches.lock().await.$field.get_or_insert_with(|| Cached::new($ttl)).put(&v);
        Ok(v)
    }};
}

// ── dev.enzim.Phone1 ──

struct Root {
    available: bool,
}

#[zbus::interface(name = "dev.enzim.Phone1")]
impl Root {
    #[zbus(property)]
    fn version(&self) -> u32 {
        API_VERSION
    }

    #[zbus(property)]
    fn revision(&self) -> u32 {
        API_REVISION
    }

    #[zbus(property)]
    fn available(&self) -> bool {
        self.available
    }
}

// ── dev.enzim.Phone1.Messages ──

struct Messages {
    caches: Shared,
}

#[zbus::interface(name = "dev.enzim.Phone1.Messages")]
impl Messages {
    async fn list(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<TextMessage>> {
        gate(&gate_h, "messages").await?;
        cached!(self.caches, messages, None, android::messages())
    }

    async fn send(&self, address: &str, body: &str, sim: i32, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "messages").await?;
        if address.trim().is_empty() || body.trim().is_empty() {
            return Err(fdo::Error::InvalidArgs("address and body must not be empty".into()));
        }
        android::send_message(address, body, sim).await.map_err(err)
    }

    async fn mark_read(&self, address: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "messages").await?;
        android::mark_read(address).await.map_err(err)
    }

    async fn open(&self, address: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "messages").await?;
        android::open_messages(address).await.map_err(err)
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

// ── dev.enzim.Phone1.Calls ──

struct Calls {
    caches: Shared,
    now: android::CallState,
}

impl Calls {
    /// The call history, kept until a call starts or ends
    async fn history_all(&self) -> fdo::Result<Vec<CallRecordDetailed>> {
        cached!(self.caches, history, None, android::call_history())
    }
}

#[zbus::interface(name = "dev.enzim.Phone1.Calls")]
impl Calls {
    async fn dial(&self, number: &str, sim: i32, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        if !number.chars().any(|c| c.is_ascii_digit()) {
            return Err(fdo::Error::InvalidArgs("not a phone number".into()));
        }
        android::dial(number, sim).await.map_err(err)
    }

    async fn answer(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::answer().await.map_err(err)
    }

    async fn hang_up(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::hang_up().await.map_err(err)
    }

    async fn set_muted(&self, muted: bool, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::set_muted(muted).await.map_err(err)
    }

    async fn set_speaker(&self, speaker: bool, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::set_speaker(speaker).await.map_err(err)
    }

    async fn send_dtmf(&self, digits: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "calls").await?;
        android::send_dtmf(digits).await.map_err(err)
    }

    async fn history(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<CallRecord>> {
        gate(&gate_h, "calls").await?;
        Ok(self.history_all().await?.into_iter().map(CallRecord::from).collect())
    }

    /// `History` with the Android app each call was in (1.7)
    async fn history_detailed(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<CallRecordDetailed>> {
        gate(&gate_h, "calls").await?;
        self.history_all().await
    }

    #[zbus(property)]
    fn state(&self) -> String {
        self.now.state.clone()
    }

    #[zbus(property)]
    fn number(&self) -> String {
        self.now.number.clone()
    }

    #[zbus(property)]
    fn name(&self) -> String {
        self.now.name.clone()
    }

    #[zbus(property)]
    fn muted(&self) -> bool {
        self.now.muted
    }

    #[zbus(property)]
    fn speaker(&self) -> bool {
        self.now.speaker
    }
}

// ── dev.enzim.Phone1.Contacts / Sims ──

struct Contacts {
    caches: Shared,
}

#[zbus::interface(name = "dev.enzim.Phone1.Contacts")]
impl Contacts {
    async fn list(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<Contact>> {
        gate(&gate_h, "contacts").await?;
        cached!(self.caches, contacts, Some(SLOW_TTL), android::contacts())
    }

    async fn lookup(&self, number: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<String> {
        gate(&gate_h, "contacts").await?;
        let want = digits_tail(number);
        if want.len() < 4 {
            return Ok(String::new());
        }
        let all: Vec<Contact> = async {
            let r: fdo::Result<Vec<Contact>> = cached!(self.caches, contacts, Some(SLOW_TTL), android::contacts());
            r
        }
        .await?;
        Ok(all.into_iter().find(|c| digits_tail(&c.number) == want).map(|c| c.name).unwrap_or_default())
    }
}

struct Sims {
    caches: Shared,
}

#[zbus::interface(name = "dev.enzim.Phone1.Sims")]
impl Sims {
    async fn list(&self) -> fdo::Result<Vec<Sim>> {
        cached!(self.caches, sims, Some(SLOW_TTL), android::sims())
    }
}

// ── dev.enzim.Phone1.SimStatus ──

struct SimStatusIface;

#[zbus::interface(name = "dev.enzim.Phone1.SimStatus")]
impl SimStatusIface {
    /// Live (signal changes constantly): asked for, not cached
    async fn status(&self) -> fdo::Result<Vec<SimStatus>> {
        android::sim_status().await.map_err(err)
    }
}

// ── dev.enzim.Phone1.Device ──

struct Device {
    now: android::DeviceState,
}

#[zbus::interface(name = "dev.enzim.Phone1.Device")]
impl Device {
    async fn vibrate(&self, ms: u32) -> fdo::Result<()> {
        android::vibrate(ms).await.map_err(err)
    }

    async fn set_torch(&self, on: bool) -> fdo::Result<()> {
        if on && !self.now.torch_available {
            return Err(fdo::Error::NotSupported("no torch available right now".into()));
        }
        android::set_torch(on).await.map_err(err)
    }

    #[zbus(property)]
    fn battery_level(&self) -> i32 {
        self.now.battery_level
    }
    #[zbus(property)]
    fn charging(&self) -> bool {
        self.now.battery_charging
    }
    #[zbus(property)]
    fn wifi_enabled(&self) -> bool {
        self.now.wifi_enabled
    }
    #[zbus(property)]
    fn wifi_connected(&self) -> bool {
        self.now.wifi_connected
    }
    #[zbus(property)]
    fn wifi_name(&self) -> String {
        if self.now.wifi_connected { self.now.wifi_ssid.clone() } else { String::new() }
    }
    #[zbus(property)]
    fn wifi_signal(&self) -> i32 {
        self.now.wifi_signal
    }
    #[zbus(property)]
    fn mobile_data(&self) -> bool {
        self.now.mobile_data
    }
    #[zbus(property)]
    fn airplane_mode(&self) -> bool {
        self.now.airplane
    }
    #[zbus(property)]
    fn online(&self) -> bool {
        online(&self.now)
    }
    #[zbus(property)]
    fn bluetooth_enabled(&self) -> bool {
        self.now.bluetooth_enabled
    }
    #[zbus(property)]
    fn bluetooth_connected(&self) -> bool {
        self.now.bluetooth_connected
    }
    #[zbus(property)]
    fn bluetooth_device(&self) -> String {
        if self.now.bluetooth_connected { self.now.bluetooth_device.clone() } else { String::new() }
    }
    #[zbus(property)]
    fn ringer_mode(&self) -> String {
        self.now.ringer_mode.clone()
    }
    #[zbus(property)]
    fn do_not_disturb(&self) -> bool {
        self.now.dnd
    }
    #[zbus(property)]
    fn torch(&self) -> bool {
        self.now.torch
    }
    #[zbus(property)]
    fn torch_available(&self) -> bool {
        self.now.torch_available
    }
    #[zbus(property)]
    fn dark_mode(&self) -> bool {
        self.now.dark
    }
    #[zbus(property)]
    fn model(&self) -> String {
        self.now.model.clone()
    }
    #[zbus(property)]
    fn android_version(&self) -> String {
        self.now.android_version.clone()
    }
}

/// The last 9 digits of a number: "+353 89 123 4567" and "089 1234567" match
fn digits_tail(n: &str) -> String {
    let d: Vec<char> = n.chars().filter(|c| c.is_ascii_digit()).collect();
    d[d.len().saturating_sub(9)..].iter().collect()
}

fn online(d: &android::DeviceState) -> bool {
    !d.airplane && (d.wifi_connected || d.mobile_data)
}

// ── dev.enzim.Phone1.Notifications ──

struct NotificationsIface {
    now: Vec<AndroidNotification>,
}

#[zbus::interface(name = "dev.enzim.Phone1.Notifications")]
impl NotificationsIface {
    async fn list(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<Vec<AndroidNotification>> {
        gate(&gate_h, "notifications").await?;
        Ok(self.now.clone())
    }

    async fn dismiss(&self, key: &str, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "notifications").await?;
        if !self.now.iter().any(|n| n.key == key && n.clearable) {
            return Err(fdo::Error::InvalidArgs("no clearable notification with that key".into()));
        }
        android::dismiss_notification(key).await.map_err(err)
    }

    async fn dismiss_all(&self, #[zbus(header)] gate_h: Header<'_>) -> fdo::Result<()> {
        gate(&gate_h, "notifications").await?;
        android::dismiss_all_notifications().await.map_err(err)
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Announce what changed between two device states
async fn device_changed(d: &Device, old: &android::DeviceState, e: &SignalEmitter<'_>) -> zbus::Result<()> {
    let n = &d.now;
    macro_rules! announce {
        ($($field:ident => $prop:ident),* $(,)?) => {
            $( if old.$field != n.$field { d.$prop(e).await?; } )*
        };
    }
    announce!(
        battery_level => battery_level_changed,
        battery_charging => charging_changed,
        wifi_enabled => wifi_enabled_changed,
        wifi_connected => wifi_connected_changed,
        wifi_signal => wifi_signal_changed,
        mobile_data => mobile_data_changed,
        airplane => airplane_mode_changed,
        bluetooth_enabled => bluetooth_enabled_changed,
        bluetooth_connected => bluetooth_connected_changed,
        ringer_mode => ringer_mode_changed,
        dnd => do_not_disturb_changed,
        torch => torch_changed,
        torch_available => torch_available_changed,
        dark => dark_mode_changed,
        model => model_changed,
        android_version => android_version_changed,
    );
    if old.wifi_ssid != n.wifi_ssid || old.wifi_connected != n.wifi_connected {
        d.wifi_name_changed(e).await?;
    }
    if old.bluetooth_device != n.bluetooth_device || old.bluetooth_connected != n.bluetooth_connected {
        d.bluetooth_device_changed(e).await?;
    }
    if online(old) != online(n) {
        d.online_changed(e).await?;
    }
    Ok(())
}

async fn run() -> zbus::Result<()> {
    let caches: Shared = Arc::new(Mutex::new(Caches::default()));
    let tracker = v12::Tracker::new();
    let contacts_changed = Arc::new(tokio::sync::Notify::new());
    let mm_cache: Arc<Mutex<Option<Vec<enzimos_phone::Message>>>> = Arc::new(Mutex::new(None));
    let builder = if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
        zbus::connection::Builder::session()?
    } else {
        zbus::connection::Builder::address(SHELL_BUS)?
    };
    let conn = builder
        .serve_at(OBJECT_PATH, Root { available: false })?
        .serve_at(OBJECT_PATH, Messages { caches: caches.clone() })?
        .serve_at(OBJECT_PATH, Calls { caches: caches.clone(), now: android::CallState { state: "idle".into(), ..Default::default() } })?
        .serve_at(OBJECT_PATH, Contacts { caches: caches.clone() })?
        .serve_at(OBJECT_PATH, Sims { caches: caches.clone() })?
        .serve_at(OBJECT_PATH, SimStatusIface)?
        .serve_at(OBJECT_PATH, Device { now: android::DeviceState::default() })?
        .serve_at(OBJECT_PATH, NotificationsIface { now: Vec::new() })?
        .serve_at(OBJECT_PATH, v12::LocationIface { tracker: tracker.clone() })?
        .serve_at(OBJECT_PATH, v12::SensorsIface { tracker: tracker.clone() })?
        .serve_at(OBJECT_PATH, v12::CameraIface)?
        .serve_at(OBJECT_PATH, v12::CallControlIface { calls: Vec::new() })?
        .serve_at(OBJECT_PATH, v12::ContactsEditorIface { changed: contacts_changed.clone() })?
        .serve_at(OBJECT_PATH, v12::MultimediaIface { cache: mm_cache.clone() })?
        .serve_at(OBJECT_PATH, v13::SystemSettingsIface { now: android::DeviceState::default() })?
        .serve_at(OBJECT_PATH, permissions::PermissionsIface)?
        .serve_at(OBJECT_PATH, mic::MicrophoneIface)?
        .serve_at(OBJECT_PATH, admin::AdminIface)?
        .serve_at(OBJECT_PATH, links::AndroidAppsIface)?
        .serve_at(OBJECT_PATH, v18::CalendarsIface)?
        .serve_at(OBJECT_PATH, v19::TextsLaterIface)?
        .serve_at(OBJECT_PATH, v19::BlockingIface)?
        .build()
        .await?;
    // Everything set up first; then the name (D-Bus holds early calls until we have it)
    permissions::init(conn.clone());

    let (tx, mut rx) = mpsc::channel(16);
    tokio::spawn(android::follow(tx));

    let server = conn.object_server();
    let root = server.interface::<_, Root>(OBJECT_PATH).await?;
    let messages = server.interface::<_, Messages>(OBJECT_PATH).await?;
    let calls = server.interface::<_, Calls>(OBJECT_PATH).await?;
    let device = server.interface::<_, Device>(OBJECT_PATH).await?;
    let notifs = server.interface::<_, NotificationsIface>(OBJECT_PATH).await?;
    let location = server.interface::<_, v12::LocationIface>(OBJECT_PATH).await?;
    let sensors = server.interface::<_, v12::SensorsIface>(OBJECT_PATH).await?;
    let call_control = server.interface::<_, v12::CallControlIface>(OBJECT_PATH).await?;
    let sys_settings = server.interface::<_, v13::SystemSettingsIface>(OBJECT_PATH).await?;
    // Linux apps recording from PulseAudio: the microphone follows them (and asks first)
    tokio::spawn(mic::watch(server.interface::<_, mic::MicrophoneIface>(OBJECT_PATH).await?));

    // Requests of apps that suspend are paused (checked only while requests exist)
    tokio::spawn(tracker.clone().watch_suspended());
    // Apps that leave the bus: watched one by one (v12::watch_leaving), only while they hold
    // a request — a bus-wide watch woke us for every client of the session bus
    v12::set_tracker(tracker.clone());
    // An edited address book: Contacts.List / Lookup read it again
    {
        let caches = caches.clone();
        let changed = contacts_changed.clone();
        tokio::spawn(async move {
            loop {
                changed.notified().await;
                caches.lock().await.contacts = None;
            }
        });
    }

    conn.request_name(BUS_NAME).await?;

    while let Some(ev) = rx.recv().await {
        match ev {
            android::Event::Connected(up) => {
                let mut r = root.get_mut().await;
                if r.available != up {
                    r.available = up;
                    r.available_changed(root.signal_emitter()).await?;
                }
                if up {
                    // Whatever happened while away
                    {
                        let mut c = caches.lock().await;
                        c.messages = None;
                        c.history = None;
                    }
                    *mm_cache.lock().await = None;
                    tracker.reapply().await;
                }
            }
            android::Event::Device(now) => {
                {
                    let mut ss = sys_settings.get_mut().await;
                    let old = std::mem::replace(&mut ss.now, now.clone());
                    v13::settings_changed(&ss, &old, sys_settings.signal_emitter()).await?;
                }
                let mut d = device.get_mut().await;
                let old = std::mem::replace(&mut d.now, now);
                device_changed(&d, &old, device.signal_emitter()).await?;
            }
            android::Event::Notifications(now) => {
                let mut n = notifs.get_mut().await;
                if n.now != now {
                    n.now = now;
                    NotificationsIface::changed(notifs.signal_emitter()).await?;
                }
            }
            android::Event::Location(fix) => {
                v12::LocationIface::updated(location.signal_emitter(), fix).await?;
            }
            android::Event::Sensor(kind, values, ts) => {
                v12::SensorsIface::reading(sensors.signal_emitter(), kind, values, ts).await?;
            }
            android::Event::Calls(now) => {
                let mut c = call_control.get_mut().await;
                if c.calls != now {
                    c.calls = now;
                    c.calls_changed(call_control.signal_emitter()).await?;
                }
            }
            android::Event::MessagesChanged => {
                if let Some(c) = caches.lock().await.messages.as_mut() {
                    c.clear();
                }
                *mm_cache.lock().await = None;
                Messages::changed(messages.signal_emitter()).await?;
            }
            android::Event::Call(now) => {
                let mut c = calls.get_mut().await;
                let old = std::mem::replace(&mut c.now, now);
                let e = calls.signal_emitter();
                if old.state != c.now.state {
                    c.state_changed(e).await?;
                    // a call ended or started: the history has a new entry
                    if let Some(h) = caches.lock().await.history.as_mut() {
                        h.clear();
                    }
                }
                if old.number != c.now.number {
                    c.number_changed(e).await?;
                }
                if old.name != c.now.name {
                    c.name_changed(e).await?;
                }
                if old.muted != c.now.muted {
                    c.muted_changed(e).await?;
                }
                if old.speaker != c.now.speaker {
                    c.speaker_changed(e).await?;
                }
            }
        }
    }
    Ok(())
}

fn main() {
    // One thread: everything here is waiting on sockets
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("enzimos-phoned: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = rt.block_on(run()) {
        eprintln!("enzimos-phoned: {e}");
        std::process::exit(1);
    }
}
