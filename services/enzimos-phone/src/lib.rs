//! # enzim phone services — API v1
//!
//! The stable way for apps on an enzim phone to use the phone's telephony: text messages,
//! calls, contacts, call history and SIMs. Apps talk to the `dev.enzim.Phone1` service on the
//! session D-Bus; they never deal with Android (which actually runs the modem) or with the
//! compositor's private bridge. The service (`enzimos-phoned`) is started on demand by D-Bus the
//! first time an app uses it.
//!
//! Versioning: every interface carries its major version (`dev.enzim.Phone1.*`). Within a
//! version, methods and signals are only ever *added*. A breaking change ships as
//! `dev.enzim.Phone2.*` next to v1, so apps written today keep working. When Android changes
//! underneath, only the service's adapter (`enzimos-phoned`, `android` module) is updated.
//!
//! From Rust, use the typed proxies below ([`MessagesProxy`], [`CallsProxy`], …). From any other
//! language, any D-Bus binding works, e.g.:
//!
//! ```text
//! gdbus call --session --dest dev.enzim.Phone1 --object-path /dev/enzim/Phone1 \
//!     --method dev.enzim.Phone1.Messages.List
//! ```
//!
//! See `README.md` next to this crate for the full reference.

use serde::{Deserialize, Serialize};
use zbus::proxy;
use zbus::zvariant::Type;

/// Well-known bus name of the service
pub const BUS_NAME: &str = "dev.enzim.Phone1";
/// The one object every interface lives on
pub const OBJECT_PATH: &str = "/dev/enzim/Phone1";
/// API major version (the `1` in `dev.enzim.Phone1.*`)
pub const API_VERSION: u32 = 1;
/// Additions within the major version: 0 = 1.0 (Messages, Calls, Contacts, Sims),
/// 1 = 1.1 (Device, Notifications, SimStatus), 2 = 1.2 (Location, Sensors, Camera,
/// CallControl, ContactsEditor, MultimediaMessages), 3 = 1.3 (SystemSettings, Camera.OpenStream,
/// Permissions; access prompts), 4 = 1.4 (Microphone, Camera recording), 5 = 1.5 (camera
/// controls, microphone processing modes), 6 = 1.6 (AndroidApps), 7 = 1.7 (Calls.HistoryDetailed,
/// AndroidApps.CallBack), 8 = 1.8 (Calendars). Check `Revision` before using newer members.
pub const API_REVISION: u32 = 9;

/// Pass as `sim` to use the phone's default SIM for that purpose
pub const DEFAULT_SIM: i32 = -1;

/// One text message
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TextMessage {
    /// The other party's number (or sender name for service messages)
    pub address: String,
    pub body: String,
    /// When it was sent / received, milliseconds since the Unix epoch (0 = unknown)
    pub timestamp_ms: i64,
    /// Received (true) or sent by this phone (false)
    pub incoming: bool,
}

/// One contact phone number (a contact with several numbers appears once per number)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Contact {
    pub name: String,
    pub number: String,
}

/// One entry of the call history
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CallRecord {
    pub number: String,
    /// Contact name if known, else ""
    pub name: String,
    /// "incoming", "outgoing", "missed", "rejected", "blocked", "voicemail" or "unknown"
    pub kind: String,
    /// Milliseconds since the Unix epoch (0 = unknown)
    pub timestamp_ms: i64,
    pub duration_s: u32,
}

/// A call history entry with the Android app it was in (`HistoryDetailed`, 1.7)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CallRecordDetailed {
    pub number: String,
    /// Contact name if known, else ""
    pub name: String,
    /// As `CallRecord::kind`
    pub kind: String,
    pub timestamp_ms: i64,
    pub duration_s: u32,
    /// The Android app the call was in ("WhatsApp"), "" for the phone's own calls
    pub app: String,
    /// That app's package (for `AndroidApps.CallBack`)
    pub app_package: String,
}

impl From<CallRecordDetailed> for CallRecord {
    fn from(r: CallRecordDetailed) -> Self {
        CallRecord { number: r.number, name: r.name, kind: r.kind, timestamp_ms: r.timestamp_ms, duration_s: r.duration_s }
    }
}

/// An active SIM
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Sim {
    /// Id to pass as `sim` to `Send` / `Dial`
    pub id: i32,
    /// Physical slot, 0-based
    pub slot: i32,
    /// Name shown to the user (carrier or the user's label)
    pub name: String,
    /// This SIM sends texts by default
    pub default_for_messages: bool,
}

/// Root interface: what the service offers
#[proxy(
    interface = "dev.enzim.Phone1",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Phone {
    /// API major version, 1
    #[zbus(property)]
    fn version(&self) -> zbus::Result<u32>;

    /// Additions within the version (see [`API_REVISION`]); added in 1.1, absent means 0
    #[zbus(property)]
    fn revision(&self) -> zbus::Result<u32>;

    /// The phone side is reachable (false briefly while the system restarts)
    #[zbus(property)]
    fn available(&self) -> zbus::Result<bool>;
}

/// Text messages (SMS)
#[proxy(
    interface = "dev.enzim.Phone1.Messages",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Messages {
    /// Recent messages, newest first
    fn list(&self) -> zbus::Result<Vec<TextMessage>>;

    /// Send a text. `sim`: a [`Sim::id`] or [`DEFAULT_SIM`]
    fn send(&self, address: &str, body: &str, sim: i32) -> zbus::Result<()>;

    /// Mark every message from `address` as read
    fn mark_read(&self, address: &str) -> zbus::Result<()>;

    /// Show the conversation with `address` in the Messages app ("" = a new message).
    /// Added in 1.1.
    fn open(&self, address: &str) -> zbus::Result<()>;

    /// A message arrived or was sent: call `List` again
    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

/// Phone calls
#[proxy(
    interface = "dev.enzim.Phone1.Calls",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Calls {
    /// Call `number`. `sim`: a [`Sim::id`] or [`DEFAULT_SIM`]. The system shows its call screen.
    fn dial(&self, number: &str, sim: i32) -> zbus::Result<()>;

    /// Answer the ringing call
    fn answer(&self) -> zbus::Result<()>;

    /// End (or decline) the current call
    fn hang_up(&self) -> zbus::Result<()>;

    fn set_muted(&self, muted: bool) -> zbus::Result<()>;

    fn set_speaker(&self, speaker: bool) -> zbus::Result<()>;

    /// Send touch tones during a call ("0"-"9", "*", "#")
    fn send_dtmf(&self, digits: &str) -> zbus::Result<()>;

    /// Recent calls, newest first
    fn history(&self) -> zbus::Result<Vec<CallRecord>>;
    /// `History` with the Android app each call was in (1.7)
    fn history_detailed(&self) -> zbus::Result<Vec<CallRecordDetailed>>;

    /// "idle", "ringing" (incoming), "dialing" or "active"
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;

    /// The other party's number ("" when idle)
    #[zbus(property)]
    fn number(&self) -> zbus::Result<String>;

    /// The other party's contact name if known
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn muted(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn speaker(&self) -> zbus::Result<bool>;
}

/// The address book
#[proxy(
    interface = "dev.enzim.Phone1.Contacts",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Contacts {
    /// Contacts with a phone number, by name
    fn list(&self) -> zbus::Result<Vec<Contact>>;

    /// The contact name for a phone number ("" if unknown), matching the way phones do
    /// (ignores spaces, dashes and the country prefix). Added in 1.1.
    fn lookup(&self, number: &str) -> zbus::Result<String>;
}

/// SIM cards
#[proxy(
    interface = "dev.enzim.Phone1.Sims",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Sims {
    /// Active SIMs, by slot
    fn list(&self) -> zbus::Result<Vec<Sim>>;
}

/// Live state of one SIM's connection
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SimStatus {
    /// [`Sim::id`]
    pub id: i32,
    /// Network operator name
    pub carrier: String,
    /// "5G", "4G", "3G", "2G" or "" (no service)
    pub network: String,
    /// 0–4 bars, -1 unknown
    pub signal: i32,
    pub roaming: bool,
    /// The SIM's own number if known, else ""
    pub number: String,
}

/// A notification shown by an Android app (Linux apps post theirs with the standard
/// org.freedesktop.Notifications)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AndroidNotification {
    /// Pass to `Dismiss`
    pub key: String,
    /// App name
    pub app: String,
    pub title: String,
    pub text: String,
    /// Milliseconds since the Unix epoch (0 = unknown)
    pub timestamp_ms: i64,
    /// The user can dismiss it (ongoing ones, e.g. music or navigation, can't)
    pub clearable: bool,
}

/// SIM connection status (added in 1.1)
#[proxy(
    interface = "dev.enzim.Phone1.SimStatus",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait SimStatusInfo {
    /// Carrier, network type, signal and roaming of each active SIM, by slot
    fn status(&self) -> zbus::Result<Vec<SimStatus>>;
}

/// Device status (added in 1.1): battery, connectivity, sound mode (read-only), and the few
/// hardware actions apps need (vibration, torch). Every property announces its changes through
/// PropertiesChanged; nothing here needs polling.
#[proxy(
    interface = "dev.enzim.Phone1.Device",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Device {
    /// Vibrate for `ms` milliseconds (1–1000)
    fn vibrate(&self, ms: u32) -> zbus::Result<()>;

    /// Turn the torch (camera flash) on or off
    fn set_torch(&self, on: bool) -> zbus::Result<()>;

    /// 0–100
    #[zbus(property)]
    fn battery_level(&self) -> zbus::Result<i32>;
    #[zbus(property)]
    fn charging(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn wifi_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn wifi_connected(&self) -> zbus::Result<bool>;
    /// Network name (SSID) when connected
    #[zbus(property)]
    fn wifi_name(&self) -> zbus::Result<String>;
    /// 0–4 bars, -1 when not connected
    #[zbus(property)]
    fn wifi_signal(&self) -> zbus::Result<i32>;
    /// Mobile data switched on
    #[zbus(property)]
    fn mobile_data(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn airplane_mode(&self) -> zbus::Result<bool>;
    /// Wi-Fi or mobile data can currently reach the internet (best guess: a connection is up)
    #[zbus(property)]
    fn online(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn bluetooth_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn bluetooth_connected(&self) -> zbus::Result<bool>;
    /// Name of the connected Bluetooth device, else ""
    #[zbus(property)]
    fn bluetooth_device(&self) -> zbus::Result<String>;

    /// "normal", "vibrate" or "silent"
    #[zbus(property)]
    fn ringer_mode(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn do_not_disturb(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn torch(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn torch_available(&self) -> zbus::Result<bool>;

    /// The system uses its dark appearance
    #[zbus(property)]
    fn dark_mode(&self) -> zbus::Result<bool>;

    /// Hardware model, e.g. "M2007J3SG"
    #[zbus(property)]
    fn model(&self) -> zbus::Result<String>;
    /// Version of the Android underneath, e.g. "15"
    #[zbus(property)]
    fn android_version(&self) -> zbus::Result<String>;
}

/// The Notifications client in its own module (its `Changed` signal types would clash with
/// Messages'); `NotificationsProxy` is re-exported at the top level
pub mod notifications {
    use super::*;

    /// Notifications from Android apps (added in 1.1)
    #[proxy(
        interface = "dev.enzim.Phone1.Notifications",
        default_service = "dev.enzim.Phone1",
        default_path = "/dev/enzim/Phone1"
    )]
    pub trait Notifications {
        /// What Android apps are showing now, newest first
        fn list(&self) -> zbus::Result<Vec<AndroidNotification>>;

        /// Dismiss one (no effect on ones that aren't clearable)
        fn dismiss(&self, key: &str) -> zbus::Result<()>;

        /// Dismiss every clearable one
        fn dismiss_all(&self) -> zbus::Result<()>;

        /// The list changed: call `List` again
        #[zbus(signal)]
        fn changed(&self) -> zbus::Result<()>;
    }
}
pub use notifications::NotificationsProxy;

// ── API 1.2: location, sensors, camera, more calls, contact editing, picture messages ──

/// One position fix
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct LocationFix {
    pub latitude: f64,
    pub longitude: f64,
    /// Metres above sea level; NaN when unknown
    pub altitude: f64,
    /// Radius of 68 % confidence, metres; -1 unknown
    pub accuracy: f64,
    /// m/s; -1 unknown
    pub speed: f64,
    /// Degrees from north; -1 unknown
    pub bearing: f64,
    pub timestamp_ms: i64,
    /// "gps", "network", "fused", …
    pub provider: String,
}

/// Location (added in 1.2). Tracking runs only while at least one app has called `Start`
/// and is running (a suspended app's request is paused), and stops when the app exits.
#[proxy(
    interface = "dev.enzim.Phone1.Location",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Location {
    /// Location is turned on and allowed: (enabled, permitted)
    fn status(&self) -> zbus::Result<(bool, bool)>;

    /// Start receiving `Updated` about every `interval_ms` (≥ 500). `precise`: GPS-grade,
    /// else network (cheaper). Calling again changes your request.
    fn start(&self, interval_ms: u32, precise: bool) -> zbus::Result<()>;

    fn stop(&self) -> zbus::Result<()>;

    /// The newest fix the phone knows, without tracking: (have one, fix)
    fn last(&self) -> zbus::Result<(bool, LocationFix)>;

    #[zbus(signal)]
    fn updated(&self, fix: LocationFix) -> zbus::Result<()>;
}

/// A sensor this phone has
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SensorInfo {
    /// accelerometer, gyroscope, magnetometer, gravity, linear_acceleration, orientation,
    /// light, proximity, pressure or steps
    pub kind: String,
    pub name: String,
    pub vendor: String,
}

/// Motion and environment sensors (added in 1.2). Same rules as Location: on only while an
/// app that asked is running; additionally paused while the screen is off.
///
/// Values: accelerometer / gravity / linear_acceleration m/s² (x, y, z); gyroscope rad/s;
/// magnetometer µT; orientation degrees (azimuth 0–360 from north, pitch, roll); light lux;
/// proximity cm; pressure hPa; steps since boot.
#[proxy(
    interface = "dev.enzim.Phone1.Sensors",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Sensors {
    fn list(&self) -> zbus::Result<Vec<SensorInfo>>;

    /// Start `Reading` signals for `kind`, at most every `interval_ms` (≥ 20)
    fn start(&self, kind: &str, interval_ms: u32) -> zbus::Result<()>;

    fn stop(&self, kind: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    fn reading(&self, kind: String, values: Vec<f64>, timestamp_ms: i64) -> zbus::Result<()>;
}

/// A camera of this phone
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CameraInfo {
    pub id: String,
    /// "back", "front" or "external"
    pub facing: String,
    /// Largest photo size
    pub width: u32,
    pub height: u32,
}

/// Still photos (added in 1.2). The camera is opened only for the shot (~1 s).
#[proxy(
    interface = "dev.enzim.Phone1.Camera",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Camera {
    fn list(&self) -> zbus::Result<Vec<CameraInfo>>;

    /// Take a JPEG with camera `id` ("" = the back camera) and save it at `path`
    /// ("" = ~/Pictures/IMG_<time>.jpg). Returns the saved path.
    fn take_photo(&self, id: &str, path: &str) -> zbus::Result<String>;

    /// Live frames (added in 1.3): a connected socket that delivers frames until you close it
    /// (the camera turns off then). `format` "i420" (raw) or "jpeg". Returns the socket and what
    /// you actually get: (fd, width, height, format, fps). Frame layout: see [`FRAME_MAGIC`].
    fn open_stream(
        &self,
        id: &str,
        width: u32,
        height: u32,
        fps: u32,
        format: &str,
    ) -> zbus::Result<(zbus::zvariant::OwnedFd, u32, u32, String, u32)>;

    /// Record video (added in 1.4): H.264 in an MP4, with sound (AAC) if `with_sound`, from
    /// camera `id` ("" = back) at about width×height and `fps` (10–30). Saved at `path`
    /// ("" = ~/Videos/VID_<time>.mp4) when you call `StopRecording` — or when your app exits.
    /// You can have a stream open at the same time (a preview). Returns the size recorded.
    fn start_recording(&self, id: &str, width: u32, height: u32, fps: u32, with_sound: bool, path: &str) -> zbus::Result<(u32, u32)>;

    /// Stop and save; returns the file
    fn stop_recording(&self) -> zbus::Result<String>;

    /// A recording is running (any app's)
    #[zbus(property)]
    fn recording(&self) -> zbus::Result<bool>;

    /// Added in 1.5. What the camera that's on (or the back one) can do:
    /// (min zoom, max zoom, torch, tap to focus, exposure min, max, step in EV)
    fn controls(&self) -> zbus::Result<(f64, f64, bool, bool, f64, f64, f64)>;

    /// While streaming / recording (1.5): zoom ratio (clamped); returns the ratio in use
    fn set_zoom(&self, ratio: f64) -> zbus::Result<f64>;

    /// While streaming / recording (1.5): the light next to the lens, for filming
    fn set_torch(&self, on: bool) -> zbus::Result<()>;

    /// While streaming / recording (1.5): focus and meter at (x, y), 0.0–1.0 in the frame
    /// (frames as delivered); it holds until `AutoFocus`
    fn focus_at(&self, x: f64, y: f64) -> zbus::Result<()>;

    /// Back to continuous autofocus (1.5)
    fn auto_focus(&self) -> zbus::Result<()>;

    /// Exposure compensation in EV (1.5), clamped to the camera's range; returns what is used
    fn set_exposure(&self, ev: f64) -> zbus::Result<f64>;
}

/// Every camera stream frame starts with a 16-byte header: u32 LE `FRAME_MAGIC` ("ENZF"),
/// u32 LE payload length, u64 LE timestamp (µs). A zero-length frame is a keep-alive. The
/// payload is I420 (Y plane width×height, then U and V planes at half size, tightly packed) or
/// one JPEG. Frames you don't read in time are dropped (you always get recent ones).
pub const FRAME_MAGIC: u32 = 0x465A_4E45;

/// One call while calls are going on
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, zbus::zvariant::Value, zbus::zvariant::OwnedValue)]
pub struct ActiveCall {
    pub id: i32,
    pub number: String,
    pub name: String,
    /// "ringing", "dialing", "active", "held", "ended"
    pub state: String,
    /// A conference (merged calls); `members` people
    pub conference: bool,
    pub members: i32,
    pub can_hold: bool,
    pub can_merge: bool,
}

/// Several calls at once (added in 1.2): hold, swap, conference
#[proxy(
    interface = "dev.enzim.Phone1.CallControl",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait CallControl {
    /// Put the live call on hold
    fn hold(&self) -> zbus::Result<()>;
    /// Take the held call off hold
    fn resume(&self) -> zbus::Result<()>;
    /// Switch between the live and the held call
    fn swap(&self) -> zbus::Result<()>;
    /// Join the live and the held call into a conference
    fn merge(&self) -> zbus::Result<()>;

    /// Every call now (empty when idle); announced through PropertiesChanged
    #[zbus(property)]
    fn calls(&self) -> zbus::Result<Vec<ActiveCall>>;
}

/// An address book entry that can be edited
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactEntry {
    pub id: i64,
    pub name: String,
    pub number: String,
    /// "mobile", "home", "work", "other" or a custom label
    pub label: String,
}

/// Editing the address book (added in 1.2)
#[proxy(
    interface = "dev.enzim.Phone1.ContactsEditor",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait ContactsEditor {
    /// Every number with its contact id
    fn entries(&self) -> zbus::Result<Vec<ContactEntry>>;
    /// Save a new contact to the phone; returns its id. `label`: mobile / home / work / other
    fn add(&self, name: &str, number: &str, label: &str) -> zbus::Result<i64>;
    /// Change the name and / or number ("" leaves it)
    fn update(&self, id: i64, name: &str, number: &str) -> zbus::Result<()>;
    fn delete(&self, id: i64) -> zbus::Result<()>;
}

/// One of the phone's calendars (synced accounts' and Android apps')
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PhoneCalendar {
    pub id: i64,
    pub name: String,
    /// the account it belongs to ("" for none)
    pub account: String,
    /// "#RRGGBB"
    pub color: String,
    pub writable: bool,
}

/// An event of a phone calendar, as iCalendar (a VCALENDAR with one VEVENT: a series with its
/// RRULE, or a single event)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PhoneEvent {
    pub id: i64,
    pub calendar: i64,
    pub ics: String,
}

/// The phone's calendars (added in 1.8): the ones synced from servers (Settings → Contacts &
/// calendars) and Android apps' own. Changes go to the account's server on its next sync, which a
/// change starts. Events are iCalendar both ways; a series is edited as a whole.
#[proxy(
    interface = "dev.enzim.Phone1.Calendars",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Calendars {
    fn list(&self) -> zbus::Result<Vec<PhoneCalendar>>;
    /// The events with a time between `from_ms` and `to_ms` (ms since 1970, UTC)
    fn events(&self, from_ms: i64, to_ms: i64) -> zbus::Result<Vec<PhoneEvent>>;
    /// A new event (the first VEVENT of `ics`) in a calendar; returns its id
    fn add(&self, calendar: i64, ics: &str) -> zbus::Result<i64>;
    /// Replace an event (a series: all of it)
    fn update(&self, id: i64, ics: &str) -> zbus::Result<()>;
    fn delete(&self, id: i64) -> zbus::Result<()>;
}

/// An attachment of a picture message
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Attachment {
    /// Pass to `SaveAttachment`
    pub part_id: i64,
    pub mime: String,
    pub name: String,
}

/// A text or picture message
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Message {
    /// "sms" or "mms"
    pub kind: String,
    pub address: String,
    pub body: String,
    pub subject: String,
    pub timestamp_ms: i64,
    pub incoming: bool,
    /// "" (done), "sending" or "failed"
    pub status: String,
    pub attachments: Vec<Attachment>,
}

/// Picture and group messages (added in 1.2)
#[proxy(
    interface = "dev.enzim.Phone1.MultimediaMessages",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait MultimediaMessages {
    /// Texts and picture messages together, newest first (`Messages.Changed` announces changes)
    fn list_all(&self) -> zbus::Result<Vec<Message>>;

    /// Save an attachment at `path` ("" = ~/Downloads/<name>); returns the saved path
    fn save_attachment(&self, part_id: i64, path: &str) -> zbus::Result<String>;

    /// Send a picture / group message: `to` one or more numbers, optional text and subject,
    /// `files` paths of pictures (shrunk to the carrier's size limit), video, audio, vCards
    fn send(&self, to: Vec<&str>, body: &str, subject: &str, files: Vec<&str>, sim: i32) -> zbus::Result<()>;
}

/// Android apps, for links and sharing (added in 1.6)
#[proxy(
    interface = "dev.enzim.Phone1.AndroidApps",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait AndroidApps {
    /// The name of the Android app that would open `uri` ("" when none would)
    fn handler_for(&self, uri: &str) -> zbus::Result<String>;

    /// The Android apps that take something shared of type `mime` (Android's share menu), as JSON:
    /// [{component, package, label, app, icon}]
    fn share_targets(&self, mime: &str, multiple: bool) -> zbus::Result<String>;
}

// ── API 1.3: system settings, permissions ──

/// Change system settings (added in 1.3). The first call of an app asks the user (a system
/// prompt); the answer is remembered and can be changed in Settings → Security & Lockscreen.
/// The current values are properties (PropertiesChanged when they change), readable without
/// asking.
#[proxy(
    interface = "dev.enzim.Phone1.SystemSettings",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait SystemSettings {
    /// Ask now (e.g. from a "Grant access" button) instead of on the first change: true if allowed
    fn request_access(&self) -> zbus::Result<bool>;

    fn set_wifi(&self, on: bool) -> zbus::Result<()>;
    fn set_bluetooth(&self, on: bool) -> zbus::Result<()>;
    fn set_mobile_data(&self, on: bool) -> zbus::Result<()>;
    fn set_airplane_mode(&self, on: bool) -> zbus::Result<()>;
    /// 0.0–1.0
    fn set_brightness(&self, level: f64) -> zbus::Result<()>;
    fn set_auto_brightness(&self, on: bool) -> zbus::Result<()>;
    /// `stream` "media", "ring" or "alarm"; `level` 0–100
    fn set_volume(&self, stream: &str, level: u32) -> zbus::Result<()>;
    /// "normal", "vibrate" or "silent"
    fn set_ringer_mode(&self, mode: &str) -> zbus::Result<()>;
    fn set_do_not_disturb(&self, on: bool) -> zbus::Result<()>;
    fn set_auto_rotate(&self, on: bool) -> zbus::Result<()>;
    fn set_night_light(&self, on: bool) -> zbus::Result<()>;
    /// 15–1800
    fn set_screen_timeout(&self, seconds: u32) -> zbus::Result<()>;

    /// 0.0–1.0
    #[zbus(property)]
    fn brightness(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn auto_brightness(&self) -> zbus::Result<bool>;
    /// 0–100
    #[zbus(property)]
    fn media_volume(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn ring_volume(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn alarm_volume(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn auto_rotate(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn night_light(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn screen_timeout(&self) -> zbus::Result<u32>;
}

/// One remembered answer
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PermissionEntry {
    /// The app's executable
    pub app_id: String,
    pub app_name: String,
    /// settings, camera, location, messages, contacts, calls, notifications
    pub category: String,
    pub allowed: bool,
}

/// What apps may do (added in 1.3). For the system UI (Settings) only; other callers get
/// AccessDenied. Apps are asked the first time they use a protected interface.
#[proxy(
    interface = "dev.enzim.Phone1.Permissions",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Permissions {
    fn list(&self) -> zbus::Result<Vec<PermissionEntry>>;
    fn set(&self, app_id: &str, category: &str, allowed: bool) -> zbus::Result<()>;
    /// Forget the answer: the app is asked again next time
    fn forget(&self, app_id: &str, category: &str) -> zbus::Result<()>;
}

// ── API 1.4: microphone ──

/// The microphone (added in 1.4). Linux apps can also simply record from PulseAudio's default
/// source ("android_mic", "Microphone"): the same permission prompt applies, and the phone's
/// microphone runs only while someone records.
#[proxy(
    interface = "dev.enzim.Phone1.Microphone",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Microphone {
    /// Raw sound: a pipe delivering s16le PCM at `rate` (8000–48000) with `channels` (1 or 2)
    /// until you close it. Returns (fd, rate, channels, "s16le").
    fn open_stream(&self, rate: u32, channels: u32) -> zbus::Result<(zbus::zvariant::OwnedFd, u32, u32, String)>;

    /// The microphone is recording for some app right now
    #[zbus(property)]
    fn active(&self) -> zbus::Result<bool>;

    /// Like `OpenStream`, with sound processing (added in 1.5): "default" (the phone's normal
    /// processing), "voice" (for calls: echo cancelling, noise suppression, automatic gain) or
    /// "raw" (unprocessed). PulseAudio has the same three as sources: android_mic,
    /// android_mic_voice, android_mic_raw.
    fn open_stream_with_mode(&self, rate: u32, channels: u32, mode: &str) -> zbus::Result<(zbus::zvariant::OwnedFd, u32, u32, String)>;

    /// What the phone has (1.5): (echo cancelling, noise suppression, automatic gain, truly
    /// unprocessed input)
    fn processing(&self) -> zbus::Result<(bool, bool, bool, bool)>;

    /// The processing running now (1.5): "" (off), "default", "voice" or "raw". With several
    /// recordings at once: voice wins, then default, then raw (one microphone).
    #[zbus(property)]
    fn mode(&self) -> zbus::Result<String>;
}

/// A text waiting to be sent (added in 1.9)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ScheduledText {
    pub id: i64,
    pub address: String,
    pub body: String,
    /// When it goes, ms since 1970
    pub at_ms: i64,
}

/// Texts sent later (added in 1.9): the phone sends each at its time (an exact alarm), whether or
/// not the app that scheduled it still runs. Needs the "messages" permission.
#[proxy(
    interface = "dev.enzim.Phone1.TextsLater",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait TextsLater {
    /// Send `body` to `address` at `at_ms` (from `sim`, [`DEFAULT_SIM`] for the default); its id
    fn schedule(&self, address: &str, body: &str, sim: i32, at_ms: i64) -> zbus::Result<i64>;
    /// The texts still waiting, soonest first
    fn list(&self) -> zbus::Result<Vec<ScheduledText>>;
    fn cancel(&self, id: i64) -> zbus::Result<()>;
}

/// Blocking a number (added in 1.9): Android's blocked numbers, no more calls or texts from it.
/// Needs the "messages" permission.
#[proxy(
    interface = "dev.enzim.Phone1.Blocking",
    default_service = "dev.enzim.Phone1",
    default_path = "/dev/enzim/Phone1"
)]
pub trait Blocking {
    fn block(&self, number: &str) -> zbus::Result<()>;
}
