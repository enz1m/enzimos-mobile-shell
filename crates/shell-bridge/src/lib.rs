//! Client for the Android Hardware, Settings & Telephony Bridge (`/androidcache/android-bridge.sock`).

use std::io::{BufRead, BufReader as StdBufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use iced::Subscription;
use iced::futures::SinkExt;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UnixStream as AsyncUnixStream;

pub const DEFAULT_BRIDGE_PATH: &str = "/androidcache/android-bridge.sock";

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
    pub app_id: String,
    pub active: bool,
    #[serde(default)]
    pub pid: i32,
    /// On the desktop (desktop mode): in use even with the phone locked, never suspended
    #[serde(default)]
    pub on_desktop: bool,
    /// Hibernated app shown only as a snapshot card in the switcher
    #[serde(default)]
    pub ghost: bool,
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default)]
    pub scale_auto: bool,
    /// First frame drawn (older compositors don't send it: assume yes)
    #[serde(default = "default_true_drawn")]
    pub drawn: bool,
}

impl WindowInfo {
    /// Hibernated: only a picture is left. (The open Android app's card has no window either,
    /// but the app runs.)
    pub fn asleep(&self) -> bool {
        self.ghost && !self.app_id.starts_with("android:")
    }
}

fn default_one() -> f32 {
    1.0
}

fn default_true_drawn() -> bool {
    true
}

fn default_true_intent() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct NotificationItem {
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// Post time (unix seconds), 0 = unknown
    #[serde(default)]
    pub when: u64,
    /// Android notification key ("" when unknown)
    #[serde(default)]
    pub key: String,
    /// Dismissable on Android (ongoing ones aren't)
    #[serde(default)]
    pub clearable: bool,
    /// The Android package ("" from older compositors: see `NotificationItem::package`)
    #[serde(default)]
    pub pkg: String,
    /// The app's label as Android names it ("" from older compositors)
    #[serde(default)]
    pub app_label: String,
    /// Its channel (Android's category for it) and the channel's name
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub channel_name: String,
    /// Android's importance: 1 min, 2 low (silent), 3 default, 4 high; 0 unknown
    #[serde(default)]
    pub importance: i32,
    #[serde(default)]
    pub progress: Option<u8>,
    /// A tap has something to open (its content intent)
    #[serde(default = "default_true_intent")]
    pub has_intent: bool,
    /// Its buttons (Reply, Mark as read …)
    #[serde(default)]
    pub actions: Vec<AndroidNotifAction>,
}

/// One of an Android notification's buttons; `reply` ones take text (RemoteInput)
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AndroidNotifAction {
    pub index: i32,
    pub title: String,
    #[serde(default)]
    pub reply: bool,
}

impl NotificationItem {
    /// The shell's id for this notification ("a:<app>|<title>|<text>|<android key>"): two with
    /// the same text (e.g. two "Missed call · Unknown") must stay apart, or swiping one away
    /// dismisses both. The app stays the first field (`OpenNotificationApp` reads it).
    pub fn shell_key(&self) -> String {
        let id = if self.key.is_empty() { self.when.to_string() } else { self.key.clone() };
        format!("a:{}|{}|{}|{}", self.app, self.title, self.text, id)
    }

    /// The Android package: sent by the listener, else read from the key ("0|pkg|id|tag|uid")
    pub fn package(&self) -> String {
        if !self.pkg.is_empty() {
            return self.pkg.clone();
        }
        self.key.split('|').nth(1).unwrap_or("").to_owned()
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct CallLogEntry {
    pub number: String,
    pub name: String,
    pub call_type: String,
    pub date: String,
    pub duration: String,
    /// Android's number presentation: 1 allowed, 2 withheld, 3 unknown, 4 payphone (no number)
    #[serde(default = "presentation_allowed")]
    pub presentation: i32,
    /// An Android app's call (WhatsApp…): the app's name and package, "" for the phone's own
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub app_package: String,
}

fn presentation_allowed() -> i32 {
    1
}

/// Settings → SIMs & mobile network (from Android telephony, see EnzPhone)
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct MobileInfo {
    pub sims: Vec<SimInfo>,
    pub default_data: i32,
    /// -1: ask every time
    pub default_voice: i32,
    pub default_sms: i32,
    pub data_enabled: bool,
    /// enzUI is the default SMS app
    pub sms_app: bool,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SimInfo {
    pub sub_id: i32,
    pub slot: i32,
    pub name: String,
    pub carrier: String,
    pub number: String,
    pub enabled: bool,
    pub roaming_allowed: bool,
    pub roaming_now: bool,
    /// 0..4 bars (-1 unknown)
    pub signal: Option<i32>,
    /// "5G" / "4G" / "3G" / "2G" / ""
    pub network: String,
    pub has_5g: bool,
    /// "5g" / "4g" / "3g" / "2g"
    pub pref_network: String,
    pub volte_available: bool,
    pub volte: bool,
    pub wfc_available: bool,
    pub wfc: bool,
    /// bytes this month
    pub data_used: Option<u64>,
}

/// An active SIM (Messages: which one sends)
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct SimEntry {
    pub sub_id: i32,
    pub name: String,
    pub slot: i32,
    pub default_sms: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct SmsEntry {
    pub address: String,
    pub body: String,
    pub date: String,
    pub incoming: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ContactEntry {
    pub name: String,
    pub number: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct DetailEntry {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct PrivacyUse {
    /// "camera" | "mic" | "location"
    pub kind: String,
    #[allow(dead_code)]
    pub package: String,
    pub app: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct BtDeviceEntry {
    pub name: String,
    pub kind: String,
    pub connected: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct WifiNetworkEntry {
    pub ssid: String,
    pub rssi: i32,
    pub secured: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct HardwareState {
    #[serde(default)]
    pub battery_level: i32,
    #[serde(default)]
    pub battery_charging: bool,
    #[serde(default)]
    pub wifi_enabled: bool,
    #[serde(default)]
    pub wifi_connected: bool,
    #[serde(default)]
    pub wifi_ssid: Option<String>,
    #[serde(default)]
    pub wifi_rssi: Option<i32>,
    #[serde(default)]
    pub bluetooth_enabled: bool,
    #[serde(default)]
    pub bluetooth_connected: bool,
    #[serde(default)]
    pub bluetooth_device: Option<String>,
    #[serde(default)]
    pub flashlight_on: bool,
    #[serde(default = "default_true")]
    pub flashlight_available: bool,
    #[serde(default)]
    pub auto_rotate: bool,
    #[serde(default)]
    pub airplane_mode: bool,
    #[serde(default = "default_brightness")]
    pub brightness: f32,
    #[serde(default)]
    pub auto_brightness: bool,
    #[serde(default)]
    pub cutout_top: i32,
    #[serde(default)]
    pub cutout_rect: [i32; 4],
    #[serde(default = "default_vol")]
    pub media_volume: i32,
    #[serde(default = "default_vol")]
    pub ring_volume: i32,
    #[serde(default = "default_vol")]
    pub alarm_volume: i32,
    #[serde(default = "default_vol")]
    pub notification_volume: i32,
    /// The voice call's volume (in a call)
    #[serde(default = "default_vol")]
    pub call_volume: i32,
    /// The stream the volume keys changed last ("media", "ring", "call", "silenced"): the HUD's
    #[serde(default = "default_media")]
    pub volume_stream: String,
    #[serde(default = "default_normal")]
    pub ringer_mode: String,
    #[serde(default)]
    pub dnd_enabled: bool,
    #[serde(default)]
    pub night_light: bool,
    #[serde(default)]
    pub night_light_temp: i32,
    #[serde(default)]
    pub night_light_min: i32,
    #[serde(default)]
    pub night_light_max: i32,
    #[serde(default = "default_true_b")]
    pub android_dark: bool,
    #[serde(default = "default_true")]
    pub mobile_data_enabled: bool,
    #[serde(default = "default_timeout")]
    pub screen_timeout_sec: i32,
    #[serde(default)]
    pub android_version: String,
    #[serde(default)]
    pub device_model: String,
    #[serde(default = "default_idle")]
    pub call_state: String,
    #[serde(default)]
    pub call_number: String,
    #[serde(default)]
    pub call_name: String,
    #[serde(default)]
    pub call_muted: bool,
    #[serde(default)]
    pub call_speaker: bool,
    /// The foreground call is on hold; hold / merge offered; audio on a Bluetooth headset
    #[serde(default)]
    pub call_held: bool,
    #[serde(default)]
    pub call_can_hold: bool,
    #[serde(default)]
    pub call_can_merge: bool,
    #[serde(default)]
    pub call_bluetooth: bool,
    /// An Android app's call (not the phone's): the app's name and package, its launcher
    /// component (its frame), how it rings ("telecom_app": through Telecom, self-managed;
    /// "notification": a call notification only) and that notification's key
    #[serde(default)]
    pub call_app: String,
    #[serde(default)]
    pub call_app_package: String,
    #[serde(default)]
    pub call_app_component: String,
    #[serde(default)]
    pub call_kind: String,
    #[serde(default)]
    pub call_notif_key: String,
    /// The other call (held, or waiting): its name / number and state ("held", "ringing"…; "" = none)
    #[serde(default)]
    pub call_other: String,
    #[serde(default)]
    pub call_other_state: String,
    /// When the foreground call connected (Unix ms; 0 = not yet / unknown)
    #[serde(default)]
    pub call_connected_ms: i64,
    /// The number's type for a contact ("Mobile", "Work"…) and the SIM it's on (dual SIM only)
    #[serde(default)]
    pub call_label: String,
    #[serde(default)]
    pub call_sim: String,
    #[serde(default)]
    pub notifications: Vec<NotificationItem>,
    #[serde(default)]
    pub windows: Vec<WindowInfo>,
    #[serde(default)]
    pub biometric_available: bool,
    /// Android's user is still locked after a reboot (its encrypted storage closed): the lock
    /// screen asks for Android's PIN and unlocks it ([`BridgeCommand::UnlockAndroid`])
    #[serde(default)]
    pub android_user_locked: bool,
    /// Android apps using the camera / microphone / location right now
    #[serde(default)]
    pub privacy: Vec<PrivacyUse>,
    /// Android's current UTC offset (seconds, DST-aware) and zone id
    #[serde(default)]
    pub utc_offset_sec: i32,
    #[serde(default)]
    pub timezone: String,
    /// Android's locale ("en-IE"): Settings → Languages & input
    #[serde(default)]
    pub locale: String,
    /// Android 24-hour clock preference
    #[serde(default = "default_true")]
    pub time_24h: bool,
}

fn default_true() -> bool {
    true
}
fn default_brightness() -> f32 {
    0.5
}
fn default_vol() -> i32 {
    60
}
fn default_normal() -> String {
    "normal".to_owned()
}
fn default_media() -> String {
    "media".to_owned()
}
fn default_timeout() -> i32 {
    60
}
fn default_idle() -> String {
    "idle".to_owned()
}

impl Default for HardwareState {
    fn default() -> Self {
        Self {
            battery_level: 0,
            battery_charging: false,
            wifi_enabled: false,
            wifi_connected: false,
            wifi_ssid: None,
            wifi_rssi: None,
            bluetooth_enabled: false,
            bluetooth_connected: false,
            bluetooth_device: None,
            flashlight_on: false,
            flashlight_available: true,
            auto_rotate: false,
            airplane_mode: false,
            brightness: 0.5,
            auto_brightness: false,
            cutout_top: 0,
            cutout_rect: [0, 0, 0, 0],
            media_volume: 60,
            ring_volume: 70,
            alarm_volume: 80,
            notification_volume: 70,
            call_volume: default_vol(),
            volume_stream: default_media(),
            ringer_mode: "normal".to_owned(),
            dnd_enabled: false,
            night_light: false,
            night_light_temp: 2850,
            night_light_min: 2596,
            night_light_max: 4082,
            android_dark: true,
            mobile_data_enabled: true,
            screen_timeout_sec: 60,
            android_version: "15".to_owned(),
            device_model: String::new(),
            call_state: "idle".to_owned(),
            call_number: String::new(),
            call_name: String::new(),
            call_muted: false,
            call_speaker: false,
            call_held: false,
            call_can_hold: false,
            call_can_merge: false,
            call_bluetooth: false,
            call_app: String::new(),
            call_app_package: String::new(),
            call_app_component: String::new(),
            call_kind: String::new(),
            call_notif_key: String::new(),
            call_other: String::new(),
            call_other_state: String::new(),
            call_connected_ms: 0,
            call_label: String::new(),
            call_sim: String::new(),
            notifications: Vec::new(),
            windows: Vec::new(),
            biometric_available: false,
            android_user_locked: false,
            privacy: Vec::new(),
            utc_offset_sec: 0,
            timezone: String::new(),
            locale: String::new(),
            time_24h: true,
        }
    }
}

/// The system UI's private channel to the compositor and Android. Apps don't use this: texts,
/// calls, contacts and SIMs go through the phone service API (`phone_api`, dev.enzim.Phone1).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum BridgeCommand {
    /// Phone services request for Android (EnzServices, e.g. `media.scan`); answered on the same
    /// connection — send it with `query_items`, not `send_command` (its reply would pile up unread)
    Service { request: serde_json::Value },
    /// A tapped Android notification (its Android key): the compositor opens it on the app's
    /// display once the Android frame for that app is up
    AndroidNotifOpen { key: String },
    /// A link for the Android app whose frame is opening (`open_android_link:` from the phone
    /// service): the compositor hands it to the app on its display once that is up
    AndroidOpenUri { package: String, uri: String },
    /// Something shared with the Android app whose frame is opening (the share sheet): EnzShare's
    /// share.send request as JSON (component, files in the shared folder's share-out/, text,
    /// subject, mime); the compositor adds the app's display once that is up
    AndroidShare { package: String, request: String },
    #[allow(dead_code)]
    Subscribe,
    SetWifi { enabled: bool },
    SetBluetooth { enabled: bool },
    SetFlashlight { enabled: bool },
    SetAutoRotate { enabled: bool },
    SetAirplaneMode { enabled: bool },
    SetBrightness { level: f32 },
    SetAutoBrightness { enabled: bool },
    SetVolume { stream: String, level: i32 },
    SetRingerMode { mode: String },
    SetDnd { enabled: bool },
    SetNightLight { enabled: bool, temperature: Option<i32> },
    SetMobileData { enabled: bool },
    SetScreenTimeout { seconds: i32 },
    /// Android's time format (`time_12_24`): 24-hour or 12-hour; the clocks follow `time_24h`
    SetTime24h { enabled: bool },
    /// Settings: the Android settings its pages show (answered as data items; `query_items`)
    GetAndroidSettings,
    /// Settings: change one of them ("table/name"; the compositor checks it against its list)
    SetAndroidSetting { key: String, value: String },
    /// Settings: nfc / data_saver (on|off), auto_time / auto_time_zone (true|false), time_zone
    AndroidSystemAction { action: String, value: String },
    Haptic { ms: i32 },
    GetMobileInfo,
    SetSimSetting { sub_id: i32, key: String, value: String },
    GetWifiNetworks,
    GetBluetoothDevices,
    GetWifiDetails,
    /// Lock screen drawn after `screen_locked` (lifts the compositor's black veil)
    LockFrameReady,
    /// Whether Android should report the shell keyguard as showing.
    Keyguard { locked: bool },
    /// Slide the keyboard window away / back (it closes after sliding away)
    OskSlide { up: bool },
    /// Put text on the clipboard (the compositor's, as an app's copy would)
    SetClipboard { text: String },
    WmHome,
    WmBack,
    /// Read the next frame back for a screenshot (answered by the `screenshot_ready` gesture)
    Screenshot,
    WmFocus { id: u32 },
    WmClose { id: u32 },
    InputKey { keycode: u32, shift: bool },
    /// Type text the key codes cannot (emoji, accented letters) into the focused field
    InputText { text: String },
    /// Replace the `delete` characters before the cursor with `text` (autocorrect, suggestions)
    InputReplace { delete: u32, text: String },
    /// The keyboard opened: the compositor sends the focused field's context now
    RequestTextContext,
    /// Keep the screen on (an app inhibits the screen saver), or let it time out again
    KeepScreenOn { on: bool },
    ShadeOpen,
    ShadeClose,
    DrawerOpen,
    DrawerClose,
    SetHomeGestures { enabled: bool },
    BannerGeometry { x: i32, y: i32, height: i32 },
    /// A drag up closing the shade must start below this y (logical px)
    SetShadeDismissFrom { y: f32, tabs: bool },
    SetHomeExclusions { rects: Vec<(f32, f32, f32, f32)> },
    DismissAndroidNotification { key: String },
    ClearAndroidNotifications,
    SwitcherOpen,
    SwitcherClose,
    SwitcherToggle,
    HibernateApp { id: u32, key: String },
    /// Save a (just suspended) window's last screen so its switcher card survives a restart
    PersistSnapshot { id: u32, key: String },
    SetBatterySaver { enabled: bool },
    SetReduceMotion { enabled: bool },
    /// The shell style and the Frame style's bands (logical px)
    SetShellStyle { style: String, top: f32, side: f32, bottom: f32, radius: f32 },
    /// Screen off / on iris animations
    SetScreenAnim { off: bool, on: bool },
    SetGlass { blur: f32, refraction: f32, edge: f32, dispersion: f32, depth: f32 },
    SetAppScale { app_id: String, scale: f32 },
    /// The phone's output scale: 0 Auto (Android's density), 2–4 (Settings → Display)
    SetDisplayScale { scale: i32 },
    LaunchOrigin { x: f32, y: f32, w: f32, h: f32 },
    /// A cold start: the compositor grows a launch screen of this colour out of the icon (on the
    /// GPU, at display rate) until the shell's own full-size one is on screen
    LaunchCard { x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32 },
    /// The shell's launch screen is drawn (or was dropped): the compositor's card can go
    LaunchCardShown,
    /// App Link on / off (the phone's app streaming server); `reset` makes a new pairing code
    SetAppLink { enabled: bool, reset: bool },
    /// Desktop mode on DisplayLink docks on / off (the compositor remembers it)
    SetDesktopMode { enabled: bool },
    RequestBiometricAuth,
    /// Stop listening for a fingerprint (unlocked by PIN; an Android app may want the sensor)
    CancelBiometricAuth,
    OpenBiometricEnroll,
    /// Settings → Fingerprints (the compositor's root helper; see its fingerprint.rs)
    GetFingerprints,
    /// The fingerprint sensor's type and place (data reply: none or one `FingerprintSensor`)
    GetFingerprintSensor,
    /// A finger on (`down`) or off an under-display sensor, in the panel's pixels
    FingerprintTouch { down: bool, x: f32, y: f32, size: f32 },
    /// The answer to an Android app's BiometricPrompt: cancel | negative | confirm | usepin |
    /// pin <digits>
    AndroidPromptAnswer { answer: String },
    FingerprintRename { id: i32, name: String },
    FingerprintRemove { id: i32 },
    /// `pin`: Android's own lock PIN (it guards enrollment); progress as `fp_enroll:*` gestures
    FingerprintEnroll { pin: String },
    FingerprintEnrollCancel,
    /// Unlock Android's user with its PIN (after a reboot); answered by an
    /// `android_unlock:<ok | wrongpin <ms> | err …>` gesture
    UnlockAndroid { pin: String },
    /// Settings → Security: Android's screen lock, answered by an
    /// `android_lock:status <none | pin | pattern | password>` gesture
    AndroidLockStatus,
    /// Remove Android's screen-lock PIN (checked first); answered by an
    /// `android_lock:<ok | wrongpin <ms> | notpin | err …>` gesture
    ClearAndroidPin { pin: String },
    /// Settings → Wi-Fi: a random MAC or the device's own on this saved network
    SetWifiMacRandom { ssid: String, random: bool },
    /// Set Android's screen-lock PIN (only while it has none); answered by an
    /// `android_lock:<ok | notnone | err …>` gesture
    SetAndroidPin { pin: String },
    /// Change Android's screen-lock PIN in place (the current one checked first; fingerprints
    /// stay); answered by an `android_lock:<ok | wrongpin <ms> | notpin | err …>` gesture
    ChangeAndroidPin { old: String, new: String },
    CallAnswer,
    CallHangup,
    CallSetMute { muted: bool },
    CallSetSpeaker { speaker: bool },
    CallDtmf { digit: String },
    SimulateIncomingCall { number: String, name: String },
    /// Android launcher apps (data reply kind "android_apps")
    GetAndroidApps,
    /// App Library list scrolled to its very top (only then a pull down closes it)
    SetDrawerAtTop { at_top: bool },
    /// Apps stop above the nav bar (3-button navigation) or run to the bottom edge (gestures)
    SetNavReserved { reserved: bool },
    /// Settings app → shell (relayed by the compositor as gesture `shell_action:<action>`)
    ShellAction { action: String },
    /// Show an Android app in the frame's content rect (Home-local dp); starts it if needed
    AndroidOpen { component: String, x: f32, y: f32, w: f32, h: f32 },
    AndroidHide,
    AndroidStop,
    AndroidKey { code: i32 },
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AndroidAppEntry {
    pub label: String,
    pub component: String,
    #[allow(dead_code)]
    pub icon: String,
}

#[derive(Debug, Clone)]
pub enum BridgeEvent {
    Connected,
    Disconnected,
    State(HardwareState),
    Gesture(String),
    /// The focused text field changed (the on-screen keyboard's context)
    TextContext(TextContext),
    /// Text just copied (any app): the keyboard offers it for pasting
    Clipboard(String),
    /// An Android app's toast (the shell is Android's status bar): shown until its hide
    AndroidToast { id: u64, text: String, long: bool },
    /// That toast's time is up
    AndroidToastHide(u64),
    /// An Android app's BiometricPrompt: shown, a match, a hint, an error, a PIN's check, gone
    /// (the compositor's `android_prompt` message, as it came)
    AndroidPrompt(serde_json::Value),
}

/// The focused text field, from the app's text-input (the compositor's `text_context` message).
/// Password / PIN / sensitive fields come without their text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TextContext {
    /// A text field is focused (with text-input)
    pub active: bool,
    /// Text right before and after the cursor (a few hundred bytes at most)
    pub before: String,
    pub after: String,
    /// Some text is selected
    pub selection: bool,
    /// The app sent its text (else `before` / `after` are unknown, not empty)
    pub has_text: bool,
    /// `zwp_text_input_v3` content purpose and hint bits
    pub purpose: u32,
    pub hint: u32,
}

impl TextContext {
    /// A password, PIN or other sensitive field: no suggestions, nothing learned
    pub fn sensitive(&self) -> bool {
        matches!(self.purpose, 8 | 9) || self.hint & 0x80 != 0 || self.hint & 0x40 != 0
    }
}

pub fn bridge_socket_path() -> String {
    std::env::var("ANDROID_BRIDGE_SOCKET").unwrap_or_else(|_| DEFAULT_BRIDGE_PATH.to_owned())
}

/// Persistent command connection (protocol v2). Acks are drained by a reader thread that
/// logs failures, so commands never pay a connect + compositor thread spawn each.
static CMD_STREAM: std::sync::Mutex<Option<UnixStream>> = std::sync::Mutex::new(None);

fn connect_command_stream() -> Option<UnixStream> {
    let path = bridge_socket_path();
    let stream = UnixStream::connect(&path).ok()?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    if let Ok(reader) = stream.try_clone() {
        std::thread::Builder::new()
            .name("bridge-acks".into())
            .spawn(move || {
                for line in StdBufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    if line.contains("\"ok\":false") {
                        log::warn!("bridge command failed: {line}");
                    }
                }
            })
            .ok();
    }
    Some(stream)
}

/// Send a command to the Android hardware bridge over the persistent connection
/// (reconnecting once if the compositor restarted).
pub fn send_command(cmd: &BridgeCommand) {
    let Ok(mut json) = serde_json::to_string(cmd) else {
        return;
    };
    json.push('\n');
    let Ok(mut guard) = CMD_STREAM.lock() else {
        return;
    };
    for _attempt in 0..2 {
        if guard.is_none() {
            *guard = connect_command_stream();
        }
        let Some(stream) = guard.as_mut() else {
            log::warn!("Could not connect to hardware bridge at {}", bridge_socket_path());
            return;
        };
        if stream.write_all(json.as_bytes()).is_ok() {
            return;
        }
        *guard = None;
    }
}

/// Send an on-demand query command (`GetCallLog`, `GetSmsList`, `GetContacts`, `GetWifiNetworks`)
/// and deserialize the returned `items` list.
pub fn query_items<T: for<'de> Deserialize<'de>>(cmd: &BridgeCommand) -> Vec<T> {
    let path = bridge_socket_path();
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return Vec::new();
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let Ok(mut json) = serde_json::to_string(cmd) else {
        return Vec::new();
    };
    json.push('\n');
    if stream.write_all(json.as_bytes()).is_err() {
        return Vec::new();
    }
    let reader = StdBufReader::new(stream);
    for line in reader.lines().take(6).flatten() {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim())
            && val.get("type").and_then(|v| v.as_str()) == Some("data")
            && let Some(items) = val.get("items")
            && let Ok(parsed) = serde_json::from_value::<Vec<T>>(items.clone())
        {
            return parsed;
        }
    }
    Vec::new()
}

/// A command answered on its own connection: Ok, or the bridge's error
pub fn command_ack(cmd: &BridgeCommand, timeout: Duration) -> Result<(), String> {
    let mut stream = UnixStream::connect(bridge_socket_path()).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(timeout));
    let mut json = serde_json::to_string(cmd).map_err(|e| e.to_string())?;
    json.push('\n');
    stream.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    for line in StdBufReader::new(stream).lines().take(6).map_while(Result::ok) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim())
            && val.get("type").and_then(|v| v.as_str()) == Some("ack")
        {
            return if val.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                Ok(())
            } else {
                Err(val.get("error").and_then(|v| v.as_str()).unwrap_or("failed").to_owned())
            };
        }
    }
    Err("no answer".to_owned())
}

/// One enrolled fingerprint (Settings → Fingerprints)
#[derive(Debug, Clone, Deserialize)]
pub struct FingerprintEntry {
    pub id: i32,
    pub name: String,
}

/// The fingerprint sensor as Android describes it: `kind` 1 rear, 2 / 3 under the screen
/// (ultrasonic / optical), 4 power key, 5 home key; under the screen, its centre and radius in the
/// panel's pixels, and whether its HAL lights it (else an optical one needs a bright spot drawn)
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct FingerprintSensor {
    pub kind: i32,
    pub x: f32,
    pub y: f32,
    pub r: f32,
    #[serde(default = "yes")]
    pub hal_light: bool,
}

fn yes() -> bool {
    true
}

/// A phone services request (EnzServices `op`, e.g. `apps.install`) answered within `timeout`:
/// its reply object (`ok`, `error`, …), or None when the bridge didn't answer
pub fn service(request: serde_json::Value, timeout: Duration) -> Option<serde_json::Value> {
    let path = bridge_socket_path();
    let mut stream = UnixStream::connect(&path).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let mut json = serde_json::to_string(&BridgeCommand::Service { request }).ok()?;
    json.push('\n');
    stream.write_all(json.as_bytes()).ok()?;
    let reader = StdBufReader::new(stream);
    for line in reader.lines().take(6).map_while(Result::ok) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim())
            && val.get("type").and_then(|v| v.as_str()) == Some("data")
        {
            return val.get("items").and_then(|i| i.get(0)).cloned();
        }
    }
    None
}

/// Iced subscription that maintains a persistent connection to the hardware bridge
/// and emits `BridgeEvent::State` / `BridgeEvent::Gesture` updates in real time.
pub fn subscription() -> Subscription<BridgeEvent> {
    Subscription::run(|| {
        iced::stream::channel(
            32,
            |mut output: iced::futures::channel::mpsc::Sender<BridgeEvent>| async move {
                let path = bridge_socket_path();
                loop {
                    match AsyncUnixStream::connect(&path).await {
                        Ok(mut stream) => {
                            use tokio::io::AsyncWriteExt;
                            // Protocol v2: opt in to state + gesture broadcasts
                            if stream.write_all(b"{\"cmd\":\"subscribe\"}\n").await.is_err() {
                                tokio::time::sleep(Duration::from_secs(1)).await;
                                continue;
                            }
                            let _ = output.send(BridgeEvent::Connected).await;
                            let mut reader = BufReader::new(stream).lines();
                            while let Ok(Some(line)) = reader.next_line().await {
                                let trimmed = line.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
                                {
                                    match val.get("type").and_then(|v| v.as_str()) {
                                        Some("state") => {
                                            if let Ok(hw) =
                                                serde_json::from_value::<HardwareState>(val)
                                            {
                                                let _ =
                                                    output.send(BridgeEvent::State(hw)).await;
                                            }
                                        }
                                        Some("text_context") => {
                                            if let Ok(ctx) = serde_json::from_value::<TextContext>(val) {
                                                let _ = output.send(BridgeEvent::TextContext(ctx)).await;
                                            }
                                        }
                                        Some("android_toast") => {
                                            let id = val.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                                            let text = val.get("text").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                                            let long = val.get("long").and_then(|v| v.as_bool()).unwrap_or(false);
                                            let _ = output.send(BridgeEvent::AndroidToast { id, text, long }).await;
                                        }
                                        Some("android_prompt") => {
                                            let _ = output.send(BridgeEvent::AndroidPrompt(val)).await;
                                        }
                                        Some("android_toast_hide") => {
                                            if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                                                let _ = output.send(BridgeEvent::AndroidToastHide(id)).await;
                                            }
                                        }
                                        Some("clipboard") => {
                                            if let Some(t) = val.get("text").and_then(|v| v.as_str()) {
                                                let _ = output.send(BridgeEvent::Clipboard(t.to_owned())).await;
                                            }
                                        }
                                        Some("gesture") => {
                                            if let Some(g) =
                                                val.get("gesture").and_then(|v| v.as_str())
                                            {
                                                let _ = output
                                                    .send(BridgeEvent::Gesture(g.to_owned()))
                                                    .await;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            let _ = output.send(BridgeEvent::Disconnected).await;
                        }
                        Err(_) => {
                            let _ = output.send(BridgeEvent::Disconnected).await;
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            },
        )
    })
}

fn default_true_b() -> bool {
    true
}
