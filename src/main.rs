mod about_view;
mod android_prompt;
mod paths;
mod storage_sync;
mod screenshot;
mod screen_record;
mod share_sheet;
mod dictation;
mod call_screen;
mod link;
mod quickshare;
mod dav_view;
mod home_calendar;
mod ocr;
mod bug_report;
mod ai;
mod ai_view;
mod focus;
mod activity;
mod welcome;
mod recorder;
mod reminders;
mod contact_tone;
mod hotspot;
mod passwords;
mod app_lock;
mod web_downloads;
mod web_shortcuts;
mod android_view;
mod app_lifecycle;
mod audio;
mod battery_view;
mod cc_settings;
mod clock_app;
mod consent;
mod portal;
mod link_socket;
mod appearance;
// (the shell's own crates, under their old module names: crate::bridge::… keeps working)
use shell_bridge as bridge;
mod desktop_apps;
mod home;
mod home_view;
mod lockscreen;
use shell_fonts as lock_fonts;
mod fingerprints_view;
mod android_lock_view;
mod numbers;
mod pin_sync;
mod phone_view;
mod sound_view;
mod osk_layouts;
mod osk_compose;
mod osk_predict;
mod screen_inhibit;
mod default_apps;
mod osk_emoji;
mod medical_id;
mod linux_backup;
mod app_link_view;
mod mobile_view;
mod apn;
mod music;
mod phone_api;
mod pill_slider;
mod settings_app;
mod shell_style;
mod settings_apps;
mod settings_ui;
use settings_ui::StTone;
mod active_notifications;
mod notifications;
mod notif_history;
mod notif_prefs;
mod reveal;
mod fade;
mod privacy_view;
mod screen_time;
mod search;
mod theme;
use shell_palette as theme_palette;
mod wallpapers;
mod settings_view;
mod osk_pad;
mod osk_view;
mod key_grid;
mod lock_view;
mod call_view;
mod notifications_view;
mod discard_card;
mod drawer_view;
mod control_center_view;
mod bars_view;
mod switcher_view;
mod menus_view;
mod home_tiles;
mod subscriptions;
mod app_launch;
mod sms_actions;
mod phone_actions;
mod captures;
mod gestures;
mod bridge_events;
mod glass_settings;
mod app_permissions;
mod boot;
mod desktop_notify;
mod desktop_launch;
mod shell_windows;
mod shell_message;
mod desktop_theme;
mod desktop_lock;
mod shell_update;
mod chrome_style;
mod badges;
mod keyring;
mod system_view;
mod screen;
use shell_message::Message;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bridge::{
    BridgeCommand, BridgeEvent, CallLogEntry, ContactEntry, HardwareState,
    WifiNetworkEntry,
};
use desktop_apps::{AppIconSource, DesktopApp, ShellConfig};
use home::{HomeItem, WidgetKind, WidgetSize};
use home_view::{FolderMsg, HomeSheet, WidgetOptMsg};
use enzui_theme::{MaterialStyle, Palette};
use enzui_widgets::badge::{BadgeSize, BadgeTone, enz_badge};
use enzui_widgets::button::{ButtonKind, ButtonSize, enz_button, enz_filter_chip};
use enzui_widgets::divider::enz_divider;
use enzui_widgets::enz_text::{TextSize, TextTone, enz_text};
use enzui_widgets::preferences_group::enz_preferences_group;
use enzui_widgets::preferences_row::{PreferencesRowTokens, enz_preferences_row};
use enzui_widgets::section_header::enz_section_header;
use enzui_widgets::enz_icon;
use enzui_widgets::phone as phone_ui;
use iced::gradient::Linear;
use iced::widget::{
    Space, button, column, container, image, mouse_area, row, scrollable, stack, svg, text,
};
use iced::{
    Alignment, Background, Border, Color, Element, Gradient, Length, Padding, Point, Radians, Shadow,
    Size, Subscription, Task, Vector, window,
};

/// Smart Stack flip slide duration
/// How long a failed launch screen stays (message, then a 300 ms fade)
const SPLASH_FAIL_MS: u64 = 2100;
/// `widget_drag_candidate` key prefix: an App Library icon that turns into a drag onto Home
const DRAWER_DRAG: &str = "drawer-drag:";
/// The notification list's bundle of silent notifications (its group name and header)
const SILENT_GROUP: &str = "Silent";
/// The compositor's launch card grows for this long before the shell draws its launch screen
const SPLASH_CARD_MS: u64 = 240;
const STACK_FLIP_MS: u64 = 340;
/// Notification stack opening / closing
const NOTIF_EXPAND: Duration = Duration::from_millis(320);
/// How long "Call ended" stays before the screen goes back to what was there
const CALL_ENDED_FOR: Duration = Duration::from_millis(1600);

/// A call's length: 03:07, or 1:02:09 past an hour
fn fmt_call_secs(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}
/// The Back swipe's bubble window (must match the compositor's SHELL_BACK_SIZE)
const BACK_BUBBLE: f32 = 56.0;
/// Volume HUD window (must match the compositor's SHELL_HUD_W / SHELL_HUD_H)
const HUD_W: f32 = 84.0;
const HUD_H: f32 = 236.0;
/// The opened-out HUD (must match the compositor's SHELL_HUD_WIDE_W)
const HUD_WIDE_W: f32 = 290.0;
/// Screenshot preview window (must match the compositor's SHELL_PREVIEW_W / SHELL_PREVIEW_H)
const PREVIEW_W: f32 = 88.0;
const PREVIEW_H: f32 = 196.0;
/// An Android app's toast window (compositor: SHELL_TOAST_W / _H)
const TOAST_W: f32 = 340.0;
const TOAST_H: f32 = 72.0;
/// Notification banner window height (must match the compositor's SHELL_BANNER_H)
const BANNER_H: f32 = 100.0;
/// Notification card slide out / back after a swipe
const NOTIF_FLING: Duration = Duration::from_millis(200);
/// A dismissed notification's space closing up
const NOTIF_COLLAPSE: Duration = Duration::from_millis(240);
/// A lock screen notification card arriving
const LOCK_CARD_ARRIVE: Duration = Duration::from_millis(420);
const DEFAULT_STATUS_BAR_H: f32 = 34.0;
const NAV_BAR_H: f32 = 36.0;
const OSK_H: f32 = 214.0;
/// App Library search bar (touch target)
const DRAWER_SEARCH_H: f32 = 52.0;
/// Settings sticky header: how far below the title its veil fades out
const SETTINGS_HEAD_FADE: f32 = 14.0;

/// The keyboard's slide (compositor `anims.osk`: spring 560 / 40, 0..1) replayed in the shell
#[derive(Debug, Clone, Copy, Default)]
struct DrawerKb {
    value: f32,
    velocity: f32,
    target: f32,
    last: Option<Instant>,
}

impl DrawerKb {
    fn moving(&self) -> bool {
        self.value != self.target || self.velocity != 0.0
    }

    fn set(&mut self, target: f32) {
        if self.target != target {
            self.target = target;
            self.last = None;
        }
    }

    /// A frame at `now`. The lift starts when the keyboard is asked for, a frame or two
    /// before the compositor starts its slide (on the keyboard's first frame): the drawer's
    /// own frames reach the screen that much later, so the bar leads and the keyboard slides in
    /// under it, never over it
    fn step(&mut self, now: Instant) {
        // the first frame of the drawer's lift reaches the screen after the keyboard's first:
        // going up, the bar starts a little ahead (it may lead the keyboard, never trail it)
        let elapsed = match self.last {
            None if self.target > 0.5 => 0.025,
            None => {
                self.last = Some(now);
                return;
            }
            Some(last) => {
                // every shell window's redraw is a tick (several per frame, microseconds
                // apart): integrate the real time that passed
                let e = now.saturating_duration_since(last).as_secs_f32();
                if e < 0.004 {
                    return;
                }
                e
            }
        };
        self.last = Some(now);
        let mut left = elapsed.min(0.1);
        while left > 0.0 {
            let dt = left.min(1.0 / 120.0);
            left -= dt;
            let force = -560.0 * (self.value - self.target) - 40.0 * self.velocity;
            self.velocity += force * dt;
            self.value += self.velocity * dt;
        }
        if (self.value - self.target).abs() < 0.002 && self.velocity.abs() < 0.01 {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    /// How far up the bar sits (the keyboard is clamped the same way: no overshoot gap)
    fn lift(&self) -> f32 {
        self.value.clamp(0.0, 1.0) * OSK_H
    }
}
/// Must match compositor `SWITCHER_LABEL_*` constants (label atlas cropped per card)
const SWITCHER_LABEL_W: f32 = 240.0;
const SWITCHER_LABEL_ROW_H: f32 = 36.0;
const SWITCHER_LABEL_ROWS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellWindowKind {
    StatusBar,
    NavBar,
    Home,
    Shade,
    Drawer,
    Osk,
    Switcher,
    SwitcherLabels,
    /// The Settings app's own window (`--settings` mode)
    SettingsApp,
    /// Volume HUD (right edge, above apps; compositor role "hud")
    Hud,
    /// The HUD opened out: every stream's slider (compositor role "hud-wide")
    HudWide,
    /// Screenshot preview (bottom left, above apps; compositor role "preview")
    Preview,
    /// Notification banner over apps (under the status bar; compositor role "banner")
    Banner,
    /// An Android app's toast (bottom centre, above apps, untouchable; compositor role "toast")
    Toast,
    /// An Android app's BiometricPrompt (the whole screen, over everything; compositor role "prompt")
    Prompt,
    /// The Back swipe's bubble at the left / right edge: never shown as a window, the
    /// compositor draws it where the finger is (roles "back-l" / "back-r")
    BackLeft,
    BackRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShadeTab {
    Controls,
    Notifications,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuiltinView {
    None,
    Settings(SettingsPage),
    Phone(PhoneTab),
    /// Clock (alarms, world clock, timer, stopwatch)
    Clock,
    /// Recorder (voice memos with transcripts) and Reminders
    Recorder,
    Reminders,
    /// Passwords (the keyring's logins)
    Passwords,
    /// An Android app in its frame (`android_open`)
    Android,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SettingsPage {
    /// Phone Link with enzimOS computers (link.rs)
    PhoneLink,
    /// Contacts and calendars from CalDAV / CardDAV servers (dav_view.rs)
    Accounts,
    /// Language-model features (ai_view.rs)
    Ai,
    /// SIMs & mobile network
    Mobile,
    /// One SIM (`sim_detail`)
    SimDetail,
    Apns,
    ApnEditor,
    Hub,
    Network,
    Bluetooth,
    Display,
    Appearance,
    Sound,
    Battery,
    Security,
    About,
    Apps,
    AppDetail,
    ControlCenter,
    ScreenTime,
    Android,
    Notifications,
    NotificationHistory,
    /// One app's notifications (`notif_app_page`)
    NotificationApp,
    /// Appearance's sub-pages
    AppearanceTheme,
    AppearanceText,
    AppearanceGlass,
    AppearanceLayout,
    AppearanceHome,
    /// Display → Wallpaper (also from Appearance)
    Wallpaper,
    /// Security → Lock Screen style (also from Appearance)
    LockScreenStyle,
    /// Security → Fingerprints
    Fingerprints,
    /// Security → Medical ID (medical_id.rs)
    MedicalId,
    /// System and its pages (system_view.rs)
    System,
    DateTime,
    Languages,
    Storage,
    Backup,
    Updates,
    Reset,
    Developer,
}

/// One liquid-glass switch (Settings → Appearance)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlassOpt {
    Master,
    Clock,
    LockButtons,
    ControlCenter,
}

/// One panel-glass slider (Settings → Appearance)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelField {
    Blur,
    Tint,
    Refraction,
    Edge,
    Dispersion,
    Depth,
}

/// One liquid-glass slider (Settings → Appearance)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlassField {
    Refraction,
    Depth,
    Bevel,
    Dispersion,
    Blur,
    Tint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhoneTab {
    Keypad,
    Recents,
    Contacts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PressTarget {
    HomeIcon(String),
    /// An app in the Home Screen dock (tap launches, long press picks it up)
    DockIcon(String),
    DrawerIcon(String),
    /// An app in the open Home folder
    FolderIcon(String),
    HomeEmpty,
    QsTile(control_center_view::Tile),
    Widget(u32),
}

#[derive(Debug, Clone)]
enum ContextMenu {
    HomeEmpty,
    AppInfo(String),
    Widget(u32),
}

/// A finger on the space bar: where it went down, the x the cursor last moved at, and whether
/// the slide has made the bar a cursor control
#[derive(Debug, Clone, Copy)]
struct SpaceHold {
    x0: f32,
    last: f32,
    cursor: bool,
}

/// What a schedule switches
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SchedKind {
    Dark,
    Night,
    Focus,
}

/// The keyboard's extra panels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OskExtra {
    Emoji,
    Accents,
    /// The text copied lately (osk_clip_history)
    Clipboard,
    /// Writing tools: the text before the cursor rewritten or translated (ai_view.rs)
    Writing,
    /// Saved logins to type (passwords.rs)
    Passwords,
}

/// The keyboard's second symbols page (iOS's #+=, Gboard's =\<): 10 + 10 + 8 keys
const OSK_SYMBOLS2: &[&str] = &[
    "[", "]", "{", "}", "#", "%", "^", "*", "+", "=",
    "_", "\\", "|", "~", "<", ">", "€", "£", "¥", "•",
    ".", ",", "?", "!", "'", "`", "§", "°",
];

/// Accented letters (Hungarian, German, French, Spanish, Irish, Nordic …) and currency signs
const OSK_ACCENTS: &[&str] = &[
    "á", "é", "í", "ó", "ö", "ő", "ú", "ü", "ű", "ä",
    "à", "è", "ì", "ò", "ù", "â", "ê", "î", "ô", "û",
    "ç", "ñ", "ß", "å", "ø", "æ", "€", "£",
];

/// A byte count as people read it: 980 B, 12.3 MB, 1.4 GB
fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64 / 1000.0;
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if v < 10.0 { format!("{v:.1} {}", UNITS[unit]) } else { format!("{v:.0} {}", UNITS[unit]) }
}

/// A held letter key's alternates (Gboard / iOS): the top row's digit first, then its accents
fn osk_alternates(label: &str) -> &'static [&'static str] {
    match label.to_lowercase().as_str() {
        "q" => &["1"],
        "w" => &["2"],
        "e" => &["3", "é", "è", "ê", "ë", "ę", "€"],
        "r" => &["4"],
        "t" => &["5"],
        "y" => &["6", "ý", "ÿ"],
        "u" => &["7", "ú", "ü", "ű", "ù", "û"],
        "i" => &["8", "í", "ì", "î", "ï"],
        "o" => &["9", "ó", "ö", "ő", "ò", "ô", "õ", "ø"],
        "p" => &["0"],
        "a" => &["á", "à", "â", "ä", "ã", "å", "æ"],
        "s" => &["ß", "ś", "š"],
        "c" => &["ç", "ć", "č"],
        "n" => &["ñ", "ń"],
        "z" => &["ž", "ź", "ż"],
        "l" => &["ł"],
        "d" => &["đ"],
        "g" => &["ğ"],
        "." => &["?", "!", ",", "'", "\"", "-", ":", "@"],
        other => osk_layouts::extra_alternates(other),
    }
}

struct PhoneShell {
    windows: HashMap<window::Id, ShellWindowKind>,
    /// Compositor-rendered app switcher is open
    switcher_visible: bool,
    /// Background app suspension (SIGSTOP/SIGCONT)
    lifecycle: app_lifecycle::AppLifecycle,
    /// Shared enzUI theme file (~/.config/enzui/theme.toml), live-reloaded
    mtheme: theme::MobileTheme,
    // Home Screen pages & widgets
    page_pos: f32,
    page_target: usize,
    page_drag: Option<(Point, f32, bool)>,
    page_anim_tick: Instant,
    /// Bumped as each page slide starts: the slide's glass reuses one blur of the wallpaper
    /// (see `home_backdrop_key`)
    slide_gen: u64,
    /// The static-backdrop key for the glass being built right now (0 = sample live)
    static_glass: std::cell::Cell<u64>,
    /// Page position velocity (pages / s): from the finger while dragging, then the spring's
    page_vel: f32,
    /// The last finger sample of a page drag (time, page position) for its velocity
    page_last: Option<(Instant, f32)>,
    home_sheet: Option<HomeSheet>,
    open_folder: Option<home_view::OpenFolder>,
    weather: home::WeatherCache,
    weather_pending: HashSet<String>,
    /// The weather location search in the widget editor
    place_search: home::PlaceSearch,
    sys: home::SysStats,
    /// Long-pressed widget that turns into a drag if the finger keeps moving
    widget_drag_candidate: Option<(String, Option<Point>)>,
    /// Edit mode: dragging a widget's resize handle (Pixel-style) →
    /// (uid, widget rect on its page, finger origin, finger now)
    widget_resize: Option<(u32, iced::Rectangle, Option<Point>, Point)>,
    edge_hover: Option<(i32, Instant)>,
    /// iOS-style Home Screen edit mode (jiggle, "−" badges, Edit / Done pills)
    home_edit: bool,
    edit_menu_open: bool,
    shade_visible: bool,
    shade_tab: ShadeTab,
    drawer_visible: bool,
    drawer_search: String,
    osk_window: Option<window::Id>,
    /// The keyboard sliding away (closed when the slide ends, taken back if it's asked for again)
    osk_leaving: Option<window::Id>,
    osk_shift: bool,
    osk_symbols: bool,
    /// The second symbols page (brackets, # % ^ * \ | ~ < >, currency …)
    osk_symbols2: bool,
    /// Caps lock (shift tapped twice): shift stays on after a letter
    osk_caps: bool,
    /// When shift was last tapped (a second tap soon after locks it)
    osk_shift_at: Option<Instant>,
    /// When space was last typed (a second space soon after types ". ", as on Android / iOS)
    osk_last_space: Option<Instant>,
    /// The focused field's text around the cursor and kind (from the app's text-input)
    osk_ctx: bridge::TextContext,
    /// Settings → Apps → Default apps: each category's current app and candidates, the open picker
    default_apps: Vec<(&'static str, Option<String>, Vec<default_apps::Candidate>)>,
    default_app_picker: Option<&'static str>,
    /// The word being typed, its context and the last autocorrection
    osk_compose: osk_compose::Composer,
    /// The suggestion strip's three words (and whether space puts the word in)
    osk_strip: Vec<(String, bool)>,
    /// The engine's last answer and the word it was for
    osk_cands: Vec<shell_keyboard::Candidate>,
    osk_cands_for: String,
    /// Bumped per request: an older answer is dropped
    osk_gen: u64,
    /// The tools row (Esc, Tab, arrows) shown instead of the suggestions
    osk_tools: bool,
    /// The emoji panel's tab (osk_emoji::TABS)
    osk_emoji_tab: usize,
    /// An Android notification's reply being written: (its shell key, Android key, action index,
    /// the text)
    notif_reply: Option<(String, String, i32, String)>,
    /// The emoji panel's search (its query), while it's open
    osk_emoji_search: Option<String>,
    /// When the contacts' names were last given to the keyboard
    osk_contacts_at: Option<Instant>,
    /// A strip suggestion pressed (which, since when): held long, it's removed
    osk_strip_down: Option<(usize, Instant)>,
    /// Text copied lately (and when): the strip offers it until a key is typed (osk_clip_offer)
    osk_clip: Option<(String, Instant)>,
    /// The offer is a one-time code from a notification (a key, not the clipboard, in the chip)
    osk_clip_is_code: bool,
    /// The texts copied while the shell runs, newest first (memory only: copies are often
    /// passwords; nothing goes to disk)
    osk_clip_history: Vec<String>,
    /// Shift was turned on by auto capitals (not by the user)
    osk_auto_shift: bool,
    /// Where the finger went down on the letter key being pressed (keyboard pixels)
    osk_tap: Option<(f32, f32)>,
    /// A glide across the letters in progress: its path (keyboard pixels)
    osk_glide: Option<Vec<(f32, f32)>>,
    /// The word the last glide put in (a suggestion tapped next replaces it)
    osk_glided: Option<String>,
    /// What the touch model and the dictionaries were last given
    osk_layout_sent: String,
    osk_langs_sent: Vec<String>,
    /// The emoji or accented-letter panel in place of the letters
    osk_extra: Option<OskExtra>,
    /// Delete is held down since (it repeats)
    osk_delete_held: Option<Instant>,
    /// The space bar under a finger (a slide makes it a cursor control)
    osk_space: Option<SpaceHold>,
    /// The letter key under a finger (shown enlarged above it)
    osk_pressed: Option<String>,
    /// A held letter key showing its alternates (it stays up after the lift until one is chosen)
    osk_alt: Option<String>,
    osk_pressed_at: Option<Instant>,
    /// What the dark theme / Night Light schedules last asked for (they act when it changes)
    sched_dark: Option<bool>,
    sched_night: Option<bool>,
    sched_focus: Option<bool>,
    /// Settings: each page's scroll position (a page gone back up to returns to it)
    settings_scroll: HashMap<SettingsPage, f32>,
    /// Sub-pages opened from another page than their parent, and that page (Back goes there):
    /// (sub-page, opened from), latest last
    settings_return: Vec<(SettingsPage, SettingsPage)>,
    /// The palette while a window that a shell style dresses differently is drawn (see
    /// `shell_style::panel_palette_override`)
    palette_override: std::cell::RefCell<Option<Palette>>,
    hw: HardwareState,
    bridge_connected: bool,
    config: ShellConfig,
    all_apps: Vec<DesktopApp>,
    time_str: String,
    date_str: String,
    last_launched: Option<String>,
    /// `desktop_apps::apps_stamp()` at the last scan
    apps_stamp: u128,
    /// Light/dark last pushed to third-party apps (gsettings)
    apps_dark: Option<bool>,
    /// Frames are driven until then after a finger lift (list flings)
    // Long-press, live drag-to-reorder on Homescreen & grab-from-Drawer
    press_hold: Option<(PressTarget, Instant)>,
    press_origin: Option<Point>,
    last_press_pos: Option<Point>,
    press_slop_exceeded: bool,
    long_press_fired: bool,
    dragging_home_icon: Option<String>,
    drag_pos: Option<Point>,
    /// The Home Screen drag in progress (layout snapshot, hover, drop target)
    home_undo: Option<home_view::Removal>,
    drag_session: Option<home_view::DragSession>,
    /// Home Screen items sliding to a new cell: from where, since when
    home_slide: HashMap<String, (Point, Vector, Instant)>,
    jiggle_phase: f32,
    drag_over_remove: bool,
    grabbed_app: Option<String>,
    context_menu: Option<ContextMenu>,
    /// What the open long-press menu belongs to (screen rect): the popup sits above / below it
    menu_anchor: Option<iced::Rectangle>,
    /// The App Library's own long-press popup: (app id, the pressed tile's rect)
    drawer_menu: Option<(String, iced::Rectangle)>,
    /// `launch_by_id` runs this command line (an app shortcut) instead of the app's own
    pending_action: Option<String>,
    /// Phone: the Recents / Contacts row whose actions are open
    phone_expanded: Option<String>,
    contact_query: String,
    recents_missed_only: bool,
    /// Settings → Sound: each kind's sounds and current default, the open picker, vibrate for calls
    sounds: HashMap<&'static str, sound_view::SoundList>,
    sound_picker: Option<&'static str>,
    /// Settings → System and the Android-backed rows (system_view.rs)
    system: system_view::SysState,
    vibrate_calls: Option<bool>,
    /// Settings → Sound → System sounds: Android's switches as `sound.system_get` returns them
    system_sounds: Option<serde_json::Value>,
    // Smooth jitter-free slider local overrides (prevents Android echo fighting finger!)
    local_brightness: Option<(f32, Instant)>,
    last_brightness_send: Instant,
    pending_brightness_flush: Option<f32>,
    local_volumes: HashMap<&'static str, (i32, Instant)>,
    last_volume_send: Instant,
    // Built-in full-screen shell apps (Settings, Phone, Clock …)
    builtin_view: BuiltinView,
    dial_number: String,
    call_log: Vec<CallLogEntry>,
    contacts: Vec<ContactEntry>,
    wifi_networks: Vec<WifiNetworkEntry>,
    bt_devices: Vec<bridge::BtDeviceEntry>,
    /// The paired list has arrived once (before that, "none" would be a guess)
    bt_loaded: bool,
    /// Android app shown in the Android frame: (component, label)
    android_open: Option<(String, String)>,
    /// Component the compositor was last told to show (None = hidden)
    android_shown: Option<String>,
    /// A desktop session runs (its launch FIFO is open): Android apps open there while the phone is
    /// locked too (the desktop has its own lock, opened with the same PIN)
    desktop_session: bool,
    android_started: Option<Instant>,
    /// Settings → Android apps list
    android_list: Vec<bridge::AndroidAppEntry>,
    /// Settings → Android apps: installed apps, stores, .apk files, last action
    android_manage: android_view::AndroidManage,
    /// The Clock app
    clock: clock_app::ClockState,
    /// Shell: an alarm / timer ringing (its screen covers everything, the lock screen too)
    alarm_ringing: Option<clock_app::AlarmEntry>,
    /// Shell: when the next alarm rings (status-bar alarm icon), and when that was last read
    next_alarm_ms: Option<i64>,
    /// Shell: when the soonest running timer ends (status-bar hourglass)
    timer_end_ms: Option<i64>,
    next_alarm_read: Option<Instant>,
    /// Settings → SIMs & mobile network
    mobile: Option<bridge::MobileInfo>,
    mobile_busy: Option<String>,
    sim_detail: i32,
    apn: apn::State,
    sim_name_draft: String,
    sim_number_draft: String,
    /// Phone app: SIM the next call goes out on
    call_sim: Option<i32>,
    android_loading: bool,
    /// App Library list at its very top (told to the compositor: only then a pull down closes it)
    drawer_at_top: bool,
    /// Control Center content and viewport heights.
    shade_scroll: (f32, f32),
    /// settings.json mtime last seen (the shell and the Settings app both write it)
    config_mtime: Option<std::time::SystemTime>,
    /// Foreground app's edges under the bars: (status bar bg light, nav bar bg light)
    app_bars: Option<(bool, bool)>,
    /// Connected Wi-Fi network details (Some = expanded)
    wifi_details: Option<Vec<bridge::DetailEntry>>,
    status_toast: Option<String>,
    // Unified Notifications (Linux org.freedesktop.Notifications D-Bus + Android) & swipe gestures
    linux_notifications: active_notifications::Active,
    /// "Download complete" notifications (id → the file in ~/Downloads they open)
    web_download_notifs: HashMap<u32, std::path::PathBuf>,
    web_download_count: u32,
    /// "Downloading" notifications by the browser's file name
    web_download_progress: HashMap<String, u32>,
    /// "Add to Home screen" requests from the browser waiting for the person (notification id →
    /// title, address, icon file)
    web_shortcut_asks: HashMap<u32, (String, String, Option<String>)>,
    dismissed_android_notifs: HashSet<String>,
    /// Notification groups (by app) the user expanded in the shade
    expanded_notif_groups: HashSet<String>,
    /// A stack opening (true) / closing: (app, opening, start)
    notif_expand_anim: Option<(String, bool, Instant)>,
    /// When a stack was last opened / closed (the same tap must not also open the PIN pad)
    notif_toggled_at: Option<Instant>,
    /// Android notifications already seen (history records each once)
    seen_android_notifs: HashSet<String>,
    system_notices: std::collections::HashMap<String, (String, String)>,
    /// The first Android notification list after a start has been taken in (later new ones get banners)
    android_notifs_primed: bool,
    /// Settings: notification history, re-read when the file changes
    notif_history_cache: notif_history::HistoryCache,
    /// Night Light warmth being dragged (kelvin), sent coalesced by NightLightFlush
    pending_night_temp: Option<i32>,
    /// This press already flipped a Smart Stack (one flip per swipe)
    stack_flipped: bool,
    /// App Library folder being shown (Categories mode)
    /// Smart Stack flip in flight: (widget uid, previous member index, direction ±1, start)
    stack_anim: Option<(u32, usize, i32, Instant)>,
    screen_time: screen_time::ScreenTime,
    /// iOS launch screen while a freshly launched app starts: (app id, origin rect, started)
    launch_splash: Option<(String, iced::Rectangle, Instant)>,
    /// The launched app's window exists: drop the splash a little later, under its zoom
    splash_done: Option<Instant>,
    /// The app being launched exited with an error: the launch screen says so, then fades
    splash_failed: Option<Instant>,
    /// The compositor grows this launch's card (`BridgeCommand::LaunchCard`); the shell draws its
    /// launch screen only once it is full size…
    splash_card: bool,
    /// App id → notifications newer than its last open (the icon badges; `sync_badges`)
    badge_counts: std::collections::HashMap<String, u32>,
    /// App id → when it was last opened (unix s): older notifications no longer count
    badge_seen: std::collections::HashMap<String, u64>,
    /// …and has told the compositor so (`LaunchCardShown`)
    splash_card_shown: bool,
    /// "Automatic" theme already synced with Android's dark theme once
    android_mode_applied: bool,
    battery_history: battery_view::BatteryHistory,
    heads_up: Option<(String, String, String, String, &'static str, Instant)>,
    /// Notification being swiped: (key, touch origin, dx, axis locked: Some(true) = sideways)
    notif_swipe: Option<(String, Option<Point>, f32, Option<bool>)>,
    /// When the finger went down on the notification `notif_swipe` follows: held still long
    /// enough, it opens the options sheet (`notif_prefs`)
    notif_press_at: Option<Instant>,
    /// The notification options sheet (long press)
    notif_menu: Option<notif_prefs::NotifMenu>,
    /// Settings → Notifications → one app: its key
    notif_app_page: Option<String>,
    /// Card sliding out (dismiss) or back after the finger lifted: (key, from dx, to dx, start)
    notif_fling: Option<(String, f32, f32, Instant)>,
    /// A swiped-off notification whose space is closing (then it is dismissed)
    notif_collapse: Option<(String, Instant, f32)>,
    /// When each lock screen card was first drawn (its arrival); cleared as the screen locks
    lock_cards_seen: std::cell::RefCell<std::collections::HashMap<String, Instant>>,
    /// How many notifications the lock screen last drew (`usize::MAX`: not since it locked). Cards
    /// start arriving as they are drawn, after the subscriptions were last worked out: while this
    /// differs from the count the arrival ticks already run, so the first frames aren't missed
    lock_cards_drawn_for: std::cell::Cell<usize>,
    /// Where the finger is now (the last touch-down or move): a lock screen "tap" that moved is a
    /// scroll, not a tap
    last_motion_pos: Option<Point>,
    recent_swipe: Option<(u32, Option<f32>, f32)>,
    // enzUI Lockscreen, Biometric/PIN Security & Hardware Volume HUD
    locked: bool,
    /// Settings → Apps → selected app (desktop id)
    settings_app: Option<String>,
    /// Settings search query (hub)
    settings_query: String,
    /// MPRIS now-playing state for the Music widget
    now_playing: Option<music::NowPlaying>,
    /// Display is off (Android SCREEN_OFF): periodic timers are paused to save power
    screen_off: bool,
    /// Lock Screen: PIN pad revealed (false = glance with big clock + notifications)
    lock_pad: bool,
    /// The keypad opening / closing: (progress from, to, since); see `lock_pad_progress`
    lock_pad_anim: Option<(f32, f32, Instant)>,
    /// When a tap nudged the lock screen's "Swipe up to unlock" (no PIN: a tap doesn't unlock)
    lock_hint_at: Option<Instant>,
    lock_pin_input: String,
    /// The lock screen's emergency keypad (its number), and whether that number is one
    lock_emergency: Option<String>,
    lock_emergency_ok: bool,
    /// When the weekly automatic backup was last looked at (linux_backup.rs)
    backup_checked: Option<Instant>,
    /// The background update check: when the next one is due, and the updates last announced
    update_checked: Option<Instant>,
    update_announced: String,
    /// The lock screen shows the Medical ID (from the emergency keypad)
    lock_medical: bool,
    lock_error: Option<String>,
    /// The PIN went to Android (`UnlockAndroid`, after a reboot): waiting for its answer
    android_unlock_pending: bool,
    failed_pin_attempts: u8,
    lockout_until: Option<Instant>,
    pin_setup_mode: bool,
    /// What the PIN pad is for (set / confirm / current / adopt Android's) and what Android's
    /// answer is awaited for (`pin_sync.rs`)
    pin_stage: pin_sync::PinStage,
    pin_wait: Option<pin_sync::PinWait>,
    /// The PIN just sent to unlock Android after a reboot: adopted if the shell has none
    android_unlock_adopt: Option<(String, u8)>,
    pin_setup_first: Option<String>,
    pin_setup_draft: String,
    pin_setup_error: Option<String>,
    volume_hud_until: Option<Instant>,
    /// The volume HUD's window while it shows
    hud_window: Option<window::Id>,
    /// The screenshot preview: its window, picture and when it goes
    preview_window: Option<window::Id>,
    preview_image: Option<iced::widget::image::Handle>,
    preview_until: Option<Instant>,
    /// An Android app's toast on screen (its id, text), its window, and when it goes at the latest
    /// (Android says when; this is in case it never does)
    android_toast: Option<(u64, String)>,
    toast_window: Option<window::Id>,
    toast_until: Option<Instant>,
    /// An Android app's BiometricPrompt on screen, and its window
    power_menu: Option<android_prompt::PowerMenu>,
    android_prompt: Option<android_prompt::AndroidPrompt>,
    /// A computer that wants to debug the phone
    adb_ask: Option<android_prompt::AdbAsk>,
    prompt_window: Option<window::Id>,
    /// The last screenshot saved (its notification's Share / Delete)
    last_screenshot: Option<std::path::PathBuf>,
    /// Screen recording: where it is, the options card open in the Control Center, the sound
    /// chosen there, and the last file it made (its notification's actions)
    rec_state: screen_record::State,
    rec_sheet: bool,
    rec_sound: screen_record::Sound,
    last_recording: Option<std::path::PathBuf>,
    /// The share sheet while it shows (in the App Library's panel)
    share: Option<share_sheet::Sheet>,
    /// Voice typing: the take now, whether its result is wanted, whether it's installed
    dictation: dictation::State,
    dictation_discard: bool,
    dictation_ok: bool,
    /// The heads-up banner's own window over apps, while one shows
    banner_window: Option<window::Id>,
    /// Banner press origin and start time. Moving cancels the tap and hold but still allows a flick.
    banner: notifications_view::banner::BannerMotion,
    expanded_card: Option<String>,
    banner_drag: Option<(Point, Option<Instant>)>,
    /// The banner's action button: (notification id, action key, label)
    heads_up_action: Option<(u32, String, String)>,
    /// The banner expires with its Linux notification.
    heads_up_linux: Option<u32>,
    /// Android key of the notification showing in the banner
    heads_up_android: Option<String>,
    // Full-screen enzUI Call Screen state
    call_started_at: Option<Instant>,
    call_keypad_open: bool,
    /// App that was in front when a call started (shown again when it ends)
    call_return_to: Option<u32>,
    /// During a call: the calling app's own screen (Android frame) is in front of the call screen
    call_away: bool,
    /// The app that opened an Android screen (Settings → Pair new device): closing the frame
    /// goes back to it, not Home
    android_return_to: Option<u32>,
    /// "Call ended" shown for a moment after a call (who, how long); the app the call interrupted
    /// comes back after it
    call_ended: Option<(Instant, String, String, Option<u32>)>,
    /// The app the alarm's ringing screen came in front of (back to it when stopped)
    alarm_return_to: Option<u32>,
    alarm_panel: Option<clock_app::InterruptedPanel>,
    /// The app that was open when the screen locked; unlocking goes back to it (iOS / Android)
    lock_return_to: Option<u32>,
    /// A Lock Screen notification tapped while locked: opened once the phone is unlocked
    lock_pending_open: Option<Message>,
    /// Settings → Fingerprints
    fp: fingerprints_view::FpState,
    android_lock: android_lock_view::AlState,
    /// Redraws since `screen_locked`; after a few the lock screen is on the panel → LockFrameReady
    lock_frame_pending: Option<u8>,
    /// App Library search bar lift over the keyboard: the compositor's keyboard slide spring
    /// (0 = down, 1 = above the keyboard), stepped on frames while it moves
    drawer_kb: DrawerKb,
    /// Permission prompts from the phone services, shown one by one
    consent_queue: Vec<consent::ConsentRequest>,
    /// The app in front when a prompt came up (back to it after the answer)
    consent_return_to: Option<u32>,
    /// The app a file chooser (portal) was opened over: in front again when it answers
    chooser_return_to: Option<u32>,
    /// Settings → App permissions
    perms: Vec<enzimos_phone::PermissionEntry>,
    call_dtmf_log: String,
    /// Call screening on the call now (call_screen.rs)
    screening: Option<call_screen::Session>,
    /// Screened calls and messages, for Recents
    screened: Vec<call_screen::Screened>,
    /// Counts ringing calls: the answering machine's timer belongs to one
    ring_serial: u64,
    /// Settings → AI: drafts, the last test, the phone model's state; the keyboard's writing tool
    /// (its name and result); search's question and answer (ai_view.rs)
    ai_url_draft: Option<String>,
    ai_model_draft: Option<String>,
    ai_key_draft: String,
    ai_test: Option<Result<String, String>>,
    ai_busy: bool,
    ai_downloading: bool,
    ai_phone_ready: Option<bool>,
    ai_tool: Option<(String, Result<String, String>)>,
    ai_tool_busy: bool,
    ai_answer: Option<(String, Option<Result<String, String>>)>,
    /// Control Center's notification summary (ai_view.rs)
    ai_summary: Option<Result<String, String>>,
    /// Locked apps opened since the phone last unlocked (app_lock.rs)
    apps_unlocked: std::collections::HashSet<String>,
    /// Passwords (the app and the keyboard's panel)
    passwords: passwords::State,
    /// Settings → Network: the Wi-Fi hotspot (hotspot.rs)
    hotspot: hotspot::Hot,
    /// Phone → Contacts: a person's ringtone being chosen (contact_tone.rs)
    contact_tone: Option<contact_tone::Picker>,
    /// Recorder and Reminders (their apps)
    recorder: recorder::State,
    reminders: reminders::State,
    /// The first-start screen shown (welcome.rs)
    welcome_step: usize,
    /// The apps' work in progress (activity.rs)
    activity: Vec<activity::Job>,
    /// Focus: the scheduled mode on now (focus.rs), the mode whose settings show
    focus_sched: Option<usize>,
    focus_editing: Option<usize>,
    /// Messages: all conversations (0), known people's (1) or unknown senders' (2)
    /// Settings → Battery: health and charging control (EnzBattery)
    battery_care: Option<serde_json::Value>,
    /// Settings → About → Collect logs: running, then where the archive went (or why not)
    logs_busy: bool,
    logs_result: Option<Result<std::path::PathBuf, String>>,
    /// What the App Library's search looks inside (search.rs), built when it opens
    search_index: Option<std::sync::Arc<search::Index>>,
    /// The file of the call recording just kept (call_screen.rs)
    recorded_file: Option<String>,
    /// Phone Link's status (Settings → Phone Link), the address being typed, the last problem
    link_status: Option<serde_json::Value>,
    link_addr: String,
    link_note: Option<String>,
    /// The nearby offer (or its outcome) last told about (link.rs)
    link_offer_seen: Option<String>,
    /// Quick Share's offer shown and outcomes told (quickshare.rs)
    quickshare: quickshare::QsState,
    /// Settings → Accounts: the sync service's status and the account being added (dav_view.rs)
    dav: dav_view::DavState,
    /// Today's events for the Home calendar widget, and when they were read (home_calendar.rs)
    calendar_today: Vec<home_calendar::TodayEvent>,
    calendar_read: Option<Instant>,
    /// Why the last Hold / Swap / Merge didn't work (shown on the call screen until the call changes)
    call_note: Option<String>,
}


impl PhoneShell {

    fn title(&self, id: window::Id) -> String {
        match self.windows.get(&id) {
            Some(ShellWindowKind::StatusBar) => "dev.enzim.MobileShell:status-bar".to_owned(),
            Some(ShellWindowKind::NavBar) => "dev.enzim.MobileShell:nav-bar".to_owned(),
            Some(ShellWindowKind::Home) => "dev.enzim.MobileShell:home".to_owned(),
            Some(ShellWindowKind::Shade) => "dev.enzim.MobileShell:shade".to_owned(),
            Some(ShellWindowKind::Drawer) => "dev.enzim.MobileShell:drawer".to_owned(),
            Some(ShellWindowKind::Osk) => "dev.enzim.MobileShell:osk".to_owned(),
            Some(ShellWindowKind::Switcher) => "dev.enzim.MobileShell:switcher".to_owned(),
            Some(ShellWindowKind::SwitcherLabels) => "dev.enzim.MobileShell:switcher-labels".to_owned(),
            Some(ShellWindowKind::Hud) => "dev.enzim.MobileShell:hud".to_owned(),
            Some(ShellWindowKind::HudWide) => "dev.enzim.MobileShell:hud-wide".to_owned(),
            Some(ShellWindowKind::Preview) => "dev.enzim.MobileShell:preview".to_owned(),
            Some(ShellWindowKind::Banner) => "dev.enzim.MobileShell:banner".to_owned(),
            Some(ShellWindowKind::Toast) => "dev.enzim.MobileShell:toast".to_owned(),
            Some(ShellWindowKind::Prompt) => "dev.enzim.MobileShell:prompt".to_owned(),
            Some(ShellWindowKind::BackLeft) => "dev.enzim.MobileShell:back-l".to_owned(),
            Some(ShellWindowKind::BackRight) => "dev.enzim.MobileShell:back-r".to_owned(),
            Some(ShellWindowKind::SettingsApp) => {
                settings_app::app_kind().map(|k| k.title()).unwrap_or("Settings").to_owned()
            }
            None => "enzimos-mobile".to_owned(),
        }
    }

    /// Height of the navigation buttons' own strip at the bottom (0 with gesture navigation)
    fn nav_inset(&self) -> f32 {
        if self.config.nav_buttons { NAV_BAR_H } else { 0.0 }
    }

    fn palette(&self) -> Palette {
        if let Some(p) = self.palette_override.borrow().as_ref() {
            return p.clone();
        }
        self.mtheme.palette()
    }

    fn is_dark(&self) -> bool {
        // a style's panel palette (see `palette_override`) brings its own mode
        if let Some(p) = self.palette_override.borrow().as_ref() {
            return p.background.r + p.background.g + p.background.b < 1.5;
        }
        self.mtheme.is_dark()
    }

    fn status_bar_h(&self) -> f32 {
        (self.hw.cutout_top as f32).max(DEFAULT_STATUS_BAR_H)
    }

    fn effective_brightness(&self) -> f32 {
        if let Some((val, _)) = self.local_brightness {
            val
        } else {
            self.hw.brightness
        }
    }

    fn effective_volume(&self, stream: &'static str) -> i32 {
        if let Some(&(val, _)) = self.local_volumes.get(stream) {
            return val;
        }
        match stream {
            "ring" => self.hw.ring_volume,
            "alarm" => self.hw.alarm_volume,
            "notification" => self.hw.notification_volume,
            "call" => self.hw.call_volume,
            _ => self.hw.media_volume,
        }
    }

    /// Keep compositor informed whether bare-homescreen swipe gestures should be active.
    /// Disabled inside Settings/Phone/Messages/ContextMenu/IconDrag so scrolling never hijacks!
    fn sync_home_gestures(&self) {
        if settings_app::settings_mode() {
            return;
        }
        let enabled = !self.locked
            && self.hw.call_state == "idle"
            && self.alarm_ringing.is_none()
            && self.builtin_view == BuiltinView::None
            && self.context_menu.is_none()
            && self.home_sheet.is_none()
            && self.open_folder.is_none()
            && !self.home_edit
            && self.grabbed_app.is_none()
            && self.dragging_home_icon.is_none();
        bridge::send_command(&BridgeCommand::SetHomeGestures { enabled });
        // Smart Stacks on the visible page take vertical swipes (not App Library / Control Center)
        let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
        if enabled {
            let g = self.home_grid();
            let page = self.page_target.min(self.config.home_pages.len().saturating_sub(1));
            if let Some(items) = self.config.home_pages.get(page) {
                for pl in self.page_placements(page) {
                    if let Some(HomeItem::Widget(w)) = items.get(pl.index) {
                        if w.kind == WidgetKind::Stack {
                            let r = g.rect(&pl);
                            rects.push((r.x, r.y, r.width, r.height));
                        }
                    }
                }
            }
        }
        bridge::send_command(&BridgeCommand::SetHomeExclusions { rects });
    }

    fn activate_lockscreen(&mut self, trigger_bio: bool) -> Task<Message> {
        // (after a reboot Android's PIN is needed whatever the setting: it unlocks the storage)
        if !self.config.lockscreen_enabled && !self.hw.android_user_locked {
            return Task::none();
        }
        if !self.locked {
            self.lock_return_to =
                self.hw.windows.iter().find(|w| w.active && !w.ghost).map(|w| w.id);
        }
        self.locked = true;
        android_lock_view::status_task();
        // the cards arrive afresh each time the lock screen comes up
        self.lock_cards_seen.borrow_mut().clear();
        self.lock_cards_drawn_for.set(usize::MAX);
        // stacks opened on the lock screen fold back as it locks again (iOS)
        self.expanded_notif_groups.clear();
        self.notif_expand_anim = None;
        // the Clock's stopwatch (its own process) for the lock screen's glance
        self.clock.stopwatch = clock_app::Stopwatch::load();
        self.lock_pad = false;
        self.lock_pad_anim = None;
        self.lock_emergency = None;
        self.lock_emergency_ok = false;
        self.lock_medical = false;
        self.lock_pending_open = None;
        // locked apps ask again
        self.apps_unlocked.clear();
        self.lock_pin_input.clear();
        self.lock_error = None;
        self.context_menu = None;
        self.notif_menu = None;
        self.grabbed_app = None;
        self.abort_home_drag();
        self.close_folder();
        self.sync_home_gestures();
        bridge::send_command(&BridgeCommand::WmHome);
        let t1 = self.close_shade_window();
        let t2 = self.close_drawer();
        let t3 = self.close_osk_window();
        // (asked again after the unlock)
        let t4 = if self.adb_ask.take().is_some() && self.android_prompt.is_none() { self.close_android_prompt() } else { Task::none() };
        if trigger_bio && self.config.fingerprint_unlock && self.hw.biometric_available && !self.hw.android_user_locked {
            bridge::send_command(&BridgeCommand::RequestBiometricAuth);
        }
        Task::batch([t1, t2, t3, t4, lockscreen::lock_cards_to_top()])
    }

    fn push_screen_anim(&self) {
        bridge::send_command(&BridgeCommand::SetScreenAnim {
            off: self.config.screen_off_anim,
            on: self.config.screen_on_anim,
        });
    }

    /// Unlocked: back to the app that was open when the screen locked, if it's still there
    /// Unlocked: open the notification tapped on the Lock Screen, else back to the app it covered
    fn resume_after_unlock(&mut self) -> Task<Message> {
        if let Some(open) = self.lock_pending_open.take() {
            self.lock_return_to = None;
            return self.update(open);
        }
        if let Some(id) = self.lock_return_to.take()
            && self.hw.call_state == "idle"
            && self.hw.windows.iter().any(|w| w.id == id && !w.ghost)
        {
            self.lifecycle.thaw_window(id, &self.hw.windows);
            bridge::send_command(&BridgeCommand::WmFocus { id });
        }
        Task::none()
    }

    fn find_app(&self, id: &str) -> Option<&DesktopApp> {
        // the dock's / home's Messages is Chats while Chats is the texting app (one icon, not two)
        if id == "builtin:messages"
            && let Some(chats) = self.all_apps.iter().find(|a| a.exec.contains("enzim-messages"))
        {
            return Some(chats);
        }
        self.all_apps.iter().find(|a| a.id == id)
    }

    /// End a notification slide: dismiss the card if it slid off, else it's back in place
    fn finish_notif_fling(&mut self) -> Task<Message> {
        match self.notif_fling.take() {
            // the lock screen's cards close the gap first (NotifFlingTick dismisses it after)
            Some((key, _, to, _)) if to != 0.0 && self.locked => {
                let done = self.finish_notif_collapse();
                self.notif_collapse = Some((key, Instant::now(), to));
                done
            }
            Some((key, _, to, _)) if to != 0.0 => self.update(Message::DismissNotification(key)),
            _ => Task::none(),
        }
    }

    /// The closing gap is closed: dismiss its notification
    fn finish_notif_collapse(&mut self) -> Task<Message> {
        match self.notif_collapse.take() {
            Some((key, _, _)) => self.update(Message::DismissNotification(key)),
            None => Task::none(),
        }
    }

    /// Current sideways offset of notification card `key` (finger drag or slide animation)
    fn notif_dx(&self, key: &str) -> f32 {
        if let Some((k, _, dx, Some(true))) = &self.notif_swipe
            && k == key
        {
            return *dx;
        }
        // off the side while its space closes
        if let Some((k, _, off)) = &self.notif_collapse
            && k == key
        {
            return *off;
        }
        if let Some((k, from, to, t0)) = &self.notif_fling
            && k == key
        {
            let t = (t0.elapsed().as_secs_f32() / NOTIF_FLING.as_secs_f32()).clamp(0.0, 1.0);
            let e = 1.0 - (1.0 - t).powi(3);
            return from + (to - from) * e;
        }
        0.0
    }

    /// Pick up installed / removed apps (checked every tick and when the App Library opens)
    fn rescan_apps_if_changed(&mut self) {
        let stamp = desktop_apps::apps_stamp();
        if stamp != self.apps_stamp {
            self.apps_stamp = stamp;
            let t0 = Instant::now();
            self.all_apps = desktop_apps::scan_desktop_apps();
            log::info!("apps changed: rescanned {} apps in {:?}", self.all_apps.len(), t0.elapsed());
        }
    }

    fn android_mode(&self) -> enzui_theme::EnzThemeMode {
        if self.hw.android_dark { enzui_theme::EnzThemeMode::Dark } else { enzui_theme::EnzThemeMode::Light }
    }

    /// Night Light colour range of this panel (kelvin), with sane fallbacks
    fn night_range(&self) -> (i32, i32) {
        let lo = if self.hw.night_light_min > 1000 { self.hw.night_light_min } else { 2596 };
        let hi = if self.hw.night_light_max > lo { self.hw.night_light_max } else { 4082 };
        (lo, hi)
    }

    /// Installed app a Linux notification came from (by app name or desktop id)
    fn app_for_notification(&self, raw_app: &str) -> Option<&DesktopApp> {
        let n = raw_app.trim().to_lowercase();
        if n.is_empty() {
            return None;
        }
        self.all_apps.iter().find(|a| {
            !a.builtin
                && (a.name.to_lowercase() == n
                    || a.id.trim_end_matches(".desktop").to_lowercase() == n
                    || a.id.trim_end_matches(".desktop").to_lowercase().rsplit('.').next() == Some(n.as_str()))
        })
    }

    /// The enzim Chats app, when it's the chosen texting app and installed
    fn chats_app_id(&self) -> Option<String> {
        self.all_apps.iter().find(|a| a.exec.contains("enzim-messages")).map(|a| a.id.clone())
    }

    /// The sun's times today where the weather widget looks (else the first city)
    fn sun_today(&self) -> Option<(i32, i32)> {
        let (lat, lon) = self
            .weather
            .keys()
            .next()
            .and_then(|k| k.split_once(',').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))))
            .unwrap_or_else(|| home::city_coords(0));
        let offset = self.utc_offset_sec();
        let utc_days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64 / 86400)
            .unwrap_or(0);
        home::sun_times(f64::from(lat), f64::from(lon), utc_days, offset)
    }

    /// The schedule rows of a settings card (dark theme or Night Light)
    fn forget_schedule(&mut self, kind: SchedKind) {
        match kind {
            SchedKind::Dark => self.sched_dark = None,
            SchedKind::Night => self.sched_night = None,
            SchedKind::Focus => self.sched_focus = None,
        }
    }

    /// Write the mode to the shared theme file (all enzUI apps follow) and apply it now.
    fn set_theme_mode(&mut self, pref: enzui_core::theme_file::document::ModePreference) -> Task<Message> {
        use enzui_core::theme_file::document::ModePreference as M;
        if let Err(e) = theme::set_mode(pref) {
            log::warn!("theme: {e}");
        }
        self.config.dark_mode = pref == M::Dark;
        desktop_apps::save_config(&self.config);
        // Apply immediately; the file watcher confirms within ~2s
        self.mtheme.set_mode_override(match pref {
            M::Dark => Some(enzui_theme::EnzThemeMode::Dark),
            M::Light => Some(enzui_theme::EnzThemeMode::Light),
            // "Automatic" follows Android's dark theme (no settings portal in the chroot)
            M::System => Some(self.android_mode()),
        });
        Task::none()
    }

    fn view(&self, id: window::Id) -> Element<'_, Message> {
        match self.windows.get(&id) {
            Some(ShellWindowKind::StatusBar) => self.view_status_bar(),
            Some(ShellWindowKind::NavBar) => self.view_nav_bar(),
            Some(kind @ (ShellWindowKind::Shade | ShellWindowKind::Drawer)) => {
                // a style's panels may need their own ink (a dark frame in Light mode)
                *self.palette_override.borrow_mut() = self.panel_palette_override();
                let el = if *kind == ShellWindowKind::Shade {
                    self.view_shade()
                } else if let Some(s) = &self.share {
                    self.view_share_sheet(s)
                } else {
                    let d = self.view_drawer();
                    match &self.drawer_menu {
                        Some((id, r)) => iced::widget::stack![d, self.view_drawer_menu(id, *r)].into(),
                        None => d,
                    }
                };
                *self.palette_override.borrow_mut() = None;
                // a notification's options sheet, opened in the notification center
                if *kind == ShellWindowKind::Shade { self.view_notif_menu_over(el, true) } else { el }
            }
            Some(ShellWindowKind::Osk) => self.view_osk(),
            Some(ShellWindowKind::Switcher) => self.view_switcher(),
            Some(ShellWindowKind::SwitcherLabels) => self.view_switcher_labels(),
            Some(ShellWindowKind::Hud) => self.view_volume_hud(),
            Some(ShellWindowKind::HudWide) => self.view_volume_hud_wide(),
            Some(ShellWindowKind::Preview) => self.view_screenshot_preview(),
            Some(ShellWindowKind::Toast) => self.view_android_toast(),
            Some(ShellWindowKind::Prompt) => self.view_android_prompt(),
            Some(ShellWindowKind::Banner) => {
                *self.palette_override.borrow_mut() = self.panel_palette_override();
                let el = self.view_heads_up_overlay(0.0).unwrap_or_else(|| Space::new().into());
                *self.palette_override.borrow_mut() = None;
                el
            }
            Some(ShellWindowKind::BackLeft) => self.view_back_bubble(true),
            Some(ShellWindowKind::BackRight) => self.view_back_bubble(false),
            Some(ShellWindowKind::SettingsApp) => match self.builtin_view {
                BuiltinView::Settings(page) => self.view_settings(page),
                BuiltinView::Phone(tab) => self.view_phone(tab),
                BuiltinView::Clock => self.view_clock(),
                BuiltinView::Recorder => self.view_recorder(),
                BuiltinView::Reminders => self.view_reminders(),
                BuiltinView::Passwords => self.view_passwords(),
                _ => self.view_settings(SettingsPage::Hub),
            },
            // (the calling app's own screen when opened from here, but on the lock screen the
            // call screen; the lock screen's keypad over it while unlocking to open the app)
            _ if self.hw.call_state != "idle"
                && !(self.call_away && self.builtin_view == BuiltinView::Android && !self.locked)
                && !(self.locked && self.lock_pad && matches!(self.lock_pending_open, Some(Message::CallOpenApp))) =>
            {
                self.view_call_screen()
            }
            _ if self.call_ended.is_some() => self.view_call_ended(),
            _ if self.alarm_ringing.is_some() => self.view_alarm_ringing(self.alarm_ringing.as_ref().unwrap()),
            _ if self.locked => self.view_notif_menu_over(self.view_lockscreen(), false),
            _ if !self.consent_queue.is_empty() => self.view_consent(),
            // first start: the welcome before Home (Settings still opens over it)
            _ if !self.config.welcomed && self.builtin_view == BuiltinView::None => self.view_welcome(),
            _ => match self.builtin_view {
                BuiltinView::None => self.view_notif_menu_over(self.view_homescreen(), false),
                BuiltinView::Settings(page) => self.view_settings(page),
                BuiltinView::Phone(tab) => self.view_phone(tab),
                BuiltinView::Clock => self.view_clock(),
                BuiltinView::Recorder => self.view_recorder(),
                BuiltinView::Reminders => self.view_reminders(),
                BuiltinView::Passwords => self.view_passwords(),
                BuiltinView::Android => self.view_android_frame(),
            },
        }
    }

    // -------------------------------------------------------------------------
    // Shared enzUI Icon Renderer
    // -------------------------------------------------------------------------

    // -------------------------------------------------------------------------
    // 1. 100% Transparent, Cutout-Aware Status Bar
    // -------------------------------------------------------------------------

    // -------------------------------------------------------------------------
    // 2. Transparent Gesture Nav Bar (matches OSK seamlessly when OSK is open)
    // -------------------------------------------------------------------------

    // -------------------------------------------------------------------------
    // 3. enzimOS Mobile Homescreen (Edge-to-Edge Wallpaper + Liquid Glass Dock + Live Drag Reorder!)
    // -------------------------------------------------------------------------

    // -------------------------------------------------------------------------
    // 3a. Full-Screen enzUI Incoming & Active Call Screen (renders above Lockscreen)
    // -------------------------------------------------------------------------

    /// How long the foreground call has been connected: Telecom's connect time (right after a
    /// shell restart, and per call when swapping), else since the shell saw it go active
    fn call_elapsed_secs(&self) -> u64 {
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        if self.hw.call_connected_ms > 0 && now_ms >= self.hw.call_connected_ms {
            ((now_ms - self.hw.call_connected_ms) / 1000) as u64
        } else {
            self.call_started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0)
        }
    }

    // -------------------------------------------------------------------------
    // enzUI Context Menu
    // -------------------------------------------------------------------------

    /// An app's shortcuts (desktop actions) as popup rows, after its header (Pixel)
    fn popup_shortcuts<'a>(&'a self, id: &str) -> Vec<Element<'a, Message>> {
        let p = self.palette();
        let pressed_col = p.overlay_pressed();
        let Some(app) = self.find_app(id) else { return Vec::new() };
        app.actions
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                button(
                    row![
                        enz_icon("arrow-up-right").size(16.0).tint(p.accent).into_element(),
                        text(name.clone()).size(14.0).color(p.text).wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .on_press(Message::LaunchAppAction(id.to_owned(), i))
                .padding([11, 14])
                .width(Length::Fill)
                .style(move |_, st| button::Style {
                    background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed_col)),
                    border: Border { radius: 12.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
            })
            .collect()
    }

    /// The popup's first row: the app's icon and name (and what it is)
    fn popup_header<'a>(&'a self, id: &str) -> iced::widget::Column<'a, Message> {
        let p = self.palette();
        let app = self.find_app(id);
        let title = app.map(|a| a.name.clone()).unwrap_or_else(|| "App".to_owned());
        let desc = app.map(|a| a.comment.clone()).unwrap_or_default();
        let mut names = column![text(title).size(15.0).color(p.text).wrapping(iced::widget::text::Wrapping::WordOrGlyph)]
            .width(Length::Fill)
            .spacing(1);
        if !desc.is_empty() {
            let short: String = if desc.chars().count() > 30 { format!("{}…", desc.chars().take(29).collect::<String>()) } else { desc };
            names = names.push(text(short).size(11.5).color(p.text_muted).wrapping(iced::widget::text::Wrapping::None));
        }
        let mut head = row![].spacing(10).align_y(Alignment::Center);
        if let Some(app) = app {
            head = head.push(self.render_app_badge(app, 30.0, false));
        }
        column![
            container(head.push(names)).padding([6, 8]),
            container(enz_divider().into_element()).padding([2, 6]),
        ]
        .spacing(2)
        .width(Length::Fill)
    }

    // -------------------------------------------------------------------------
    // 4. enzUI App Drawer (dev.enzim.MobileShell:drawer)
    // -------------------------------------------------------------------------

    // -------------------------------------------------------------------------
    // 5. enzUI Control Center, Recents & Notifications (dev.enzim.MobileShell:shade)
    // -------------------------------------------------------------------------

    /// How far open an expanded notification stack is (1 = fully, eased)
    fn notif_group_progress(&self, app: &str) -> f32 {
        match &self.notif_expand_anim {
            Some((a, opening, t0)) if a == app => {
                let x = (t0.elapsed().as_secs_f32() / NOTIF_EXPAND.as_secs_f32()).clamp(0.0, 1.0);
                let e = 1.0 - (1.0 - x).powi(3);
                if *opening { e } else { 1.0 - e }
            }
            _ => 1.0,
        }
    }

    // -------------------------------------------------------------------------
    // 6. enzimOS Mobile Settings App (Authentic enzUI widgets + mobile tokens)
    // -------------------------------------------------------------------------

    /// The Settings title bar over the scrolling page: the page colour fading from nearly solid
    /// at the top to clear `FADE` px below the title (the page shows through, the title stays
    /// apart from it)
    fn settings_sticky_header<'a>(&self, bar: impl Into<Element<'a, Message>>, head_h: f32) -> Element<'a, Message> {
        const FADE: f32 = SETTINGS_HEAD_FADE;
        let bg = self.palette().background;
        let total = head_h + FADE;
        // one smooth gradient: solid down to about the middle of the title, then a smoothstep
        // ease to clear below it (iced keeps at most 8 stops; the GPU interpolates)
        let solid = ((head_h - 24.0) / total).clamp(0.0, 0.95);
        let mut g = Linear::new(Radians(std::f32::consts::PI)).add_stop(0.0, bg).add_stop(solid, bg);
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            let a = 1.0 - t * t * (3.0 - 2.0 * t);
            g = g.add_stop(solid + (1.0 - solid) * t, Color { a, ..bg });
        }
        let veil = container(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(total))
            .style(move |_| container::Style { background: Some(Background::Gradient(Gradient::Linear(g))), ..Default::default() });
        container(stack![veil, bar.into()].width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(head_h + FADE))
            .into()
    }

    // -------------------------------------------------------------------------
    // 7. enzUI Phone App (Non-Destructive)
    // -------------------------------------------------------------------------

    /// A built-in app's page: the title bar every app has, `top_pad` status bar room over it when
    /// the page is in the shell, and `body` under it with the page's own margins
    pub(crate) fn builtin_page<'a>(&self, title: &str, trailing: Vec<Element<'a, Message>>, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let pad = self.builtin_page_padding();
        let in_shell = !settings_app::settings_mode();
        let header = if in_shell {
            phone_ui::enz_page_header(title, Some(Message::CloseBuiltin), trailing)
        } else {
            phone_ui::enz_root_header(title, trailing)
        };
        let body = container(body)
            .padding(Padding { top: 4.0, ..pad })
            .width(Length::Fill)
            .height(Length::Fill);
        let bg = self.palette().background;
        container(phone_ui::enz_phone_frame(Some(header), body.into(), None))
            .padding(Padding { top: if in_shell { self.status_bar_h() } else { 0.0 }, ..Padding::ZERO })
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(bg)), ..Default::default() })
            .into()
    }

    /// Padding of a Phone / Messages page: in the shell it sits under the status bar and above
    /// the nav bar; as its own app the window starts below the status bar already
    pub(crate) fn builtin_page_padding(&self) -> Padding {
        if settings_app::settings_mode() {
            // bars pinned to the bottom (Phone's tabs) keep a small gap
            Padding { top: 10.0, right: 16.0, bottom: 12.0, left: 16.0 }
        } else {
            Padding { top: self.status_bar_h() + 10.0, right: 16.0, bottom: NAV_BAR_H + 8.0, left: 16.0 }
        }
    }

    // -------------------------------------------------------------------------
    // 9. Borderless enzUI On-Screen Keyboard
    // -------------------------------------------------------------------------

    fn theme(&self, _id: window::Id) -> iced::Theme {
        self.mtheme.iced_theme()
    }

}

impl PhoneShell {
    /// The Settings app: bridge, theme, its page socket, Back, and the timers its pages use
    fn settings_app_subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            iced::event::listen_with(|ev, _, _| match ev {
                iced::Event::Touch(iced::touch::Event::FingerPressed { position, .. }) => {
                    Some(Message::PointerDown(position))
                }
                iced::Event::Touch(iced::touch::Event::FingerLifted { .. }) => Some(Message::TouchLifted),
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
                    if modifiers.alt()
                        && key == iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowLeft) =>
                {
                    Some(Message::SettingsKeyBack)
                }
                _ => None,
            }),
            bridge::subscription().map(Message::Bridge),
            settings_app::page_requests(),
            self.mtheme.subscription().map(Message::Theme),
            iced::time::every(Duration::from_secs(5)).map(|_| Message::Tick),
            self.clock_subscription(),
        ];
        if self.pending_night_temp.is_some() {
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::NightLightFlush));
        }
        // the pages and apps that change while they show: Phone Link's status, the AI model's
        // download, a recording's clock
        if self.builtin_view == BuiltinView::Settings(SettingsPage::PhoneLink) {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Link(crate::link::LinkMsg::Refresh)));
        }
        if self.builtin_view == BuiltinView::Settings(SettingsPage::Accounts) {
            subs.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::Dav(crate::dav_view::DavMsg::Refresh)));
        }
        if self.ai_downloading {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Ai(crate::ai_view::AiMsg::Progress)));
        }
        if self.recorder.live.is_some() {
            subs.push(iced::time::every(Duration::from_millis(150)).map(|_| Message::Recorder(crate::recorder::RecMsg::Tick)));
        }
        // Settings → System update: the update's progress while it runs
        if self.system.update_run.as_ref().is_some_and(|r| r.state == "running") {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Sys(crate::system_view::SysMsg::PollUpdate)));
        }
        // Settings → Fingerprints: the enrollment picture moving
        if self.fp_animating() {
            subs.push(iced::window::frames().map(|_| Message::Fp(fingerprints_view::FpMsg::Frame)));
        }
        if self.local_brightness.is_some() || !self.local_volumes.is_empty() {
            subs.push(iced::time::every(Duration::from_millis(90)).map(|_| Message::SliderSettleTick));
        }
        Subscription::batch(subs)
    }
}

/// Invisible 1×1 canvas with frame interest. enzim-iced only commits a scrollable's
/// hit-test translation on a RedrawRequested that reaches it, and routes those only to
/// subtrees with frame interest; without this, taps after a *touch* scroll land on the
/// unscrolled positions. Putting this probe in the content keeps the route alive.
struct FrameProbe;

impl<M> iced::widget::canvas::Program<M> for FrameProbe {
    type State = ();
    fn draw(
        &self,
        _state: &(),
        _renderer: &iced::Renderer,
        _theme: &iced::Theme,
        _bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        Vec::new()
    }
}

fn mobile_scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> scrollable::Scrollable<'a, Message> {
    let content = column![
        content.into(),
        iced::widget::canvas(FrameProbe).width(Length::Fixed(1.0)).height(Length::Fixed(1.0)),
    ];
    scrollable(content).direction(scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(0)
            .scroller_width(0)
            .margin(0),
    ))
}

fn open_shell_window(
    kind: ShellWindowKind,
    size: Size,
    transparent: bool,
) -> (window::Id, Task<Message>) {
    let (id, task) = window::open(window::Settings {
        size,
        decorations: false,
        transparent,
        ..Default::default()
    });
    (id, task.map(move |opened_id| Message::WindowOpened(opened_id, kind)))
}

/// Mobile-ergonomic token preset for `enz_preferences_row`: keeps authentic enzUI
/// surface/focus/hover/switch styling while bumping row height and switch size for thumb taps.
fn mobile_pref_row_tokens() -> PreferencesRowTokens {
    let mut t = PreferencesRowTokens::default();
    t.row_height = 48.0;
    t.row_height_with_subtitle = 58.0;
    t.row_radius = 10.0;
    t.padding_x = 12.0;
    t.gap = 12.0;
    t.icon_size = 18.0;
    t.icon_slot = 24.0;
    t.chevron_size = 14.0;
    t.title_size = enzui_theme::text_scale::ui_px(14.0);
    t.subtitle_size = enzui_theme::text_scale::ui_px(12.0);
    t.value_size = enzui_theme::text_scale::ui_px(13.0);
    t.switch_width = 44.0;
    t.switch_height = 26.0;
    t.switch_thumb = 22.0;
    t
}

/// Run a bridge data query on the blocking pool and map the items to a message
fn fetch_items<T>(cmd: BridgeCommand, to_msg: fn(Vec<T>) -> Message) -> Task<Message>
where
    T: for<'de> serde::Deserialize<'de> + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || bridge::query_items::<T>(&cmd))
                .await
                .unwrap_or_default()
        },
        to_msg,
    )
}

/// Authentic enzUI circular icon chip button (matching top-right X / header controls in
/// Messages, Notes, Photos, Calendar, and Music).
fn enz_circle_icon_btn<'a>(
    icon: &'static str,
    msg: Message,
    p: &Palette,
) -> Element<'a, Message> {
    let rest = p.surface_hover;
    let pressed = p.surface_selected;
    let ink = p.text;
    button(
        container(enz_icon(icon).size(16.0).tint(ink).into_element())
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0)),
    )
    .on_press(msg)
    .padding(0)
    .style(move |_, status| button::Style {
        background: Some(Background::Color(match status {
            button::Status::Pressed => pressed,
            _ => rest,
        })),
        border: Border {
            radius: 17.0.into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}

fn enz_bar_icon_btn<'a>(
    icon: &'static str,
    msg: Message,
    p: &Palette,
) -> Element<'a, Message> {
    // Material's top-app-bar icon button: the bare glyph in a 48 px target, a round wash only
    // while pressed (a filled circle at rest reads as one more button). Back is Android's arrow,
    // the same glyph the apps' page headers use.
    let icon = if icon == "chevron-left" { "arrow-left" } else { icon };
    let pressed = p.surface_selected;
    let ink = p.text;
    button(
        container(enz_icon(icon).size(phone_ui::bar_glyph()).tint(ink).into_element())
            .center_x(Length::Fixed(phone_ui::TOUCH))
            .center_y(Length::Fixed(phone_ui::TOUCH)),
    )
    .on_press(msg)
    .padding(0)
    .style(move |_, status| button::Style {
        background: matches!(status, button::Status::Pressed).then_some(Background::Color(pressed)),
        border: Border {
            radius: (phone_ui::TOUCH / 2.0).into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}

fn current_time_and_date(utc_offset: i64, h24: bool) -> (String, String) {
    let secs = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + utc_offset)
        .max(0) as u64;
    let hour = (secs / 3600) % 24;
    let minute = (secs / 60) % 60;
    let time_str = home::fmt_time(hour as u32, minute as u32, h24);

    let days = (secs / 86400) as i64;
    let dow = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][((days % 7 + 7) % 7) as usize];
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month_idx = if mp < 10 { mp + 3 } else { mp - 9 } as usize;
    let months = [
        "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = months.get(month_idx).copied().unwrap_or("");
    let date_str = format!("{dow}, {month} {day}");

    (time_str, date_str)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // the shell, its Settings and Clock are the phone's UI: the phone's theme, never the desktop's
    // (`desktop_theme`; this process has no ENZ_FORM_FACTOR to say so)
    enzui_core::theme_file::set_desktop_profile(false);
    // `--settings[=page]`: run as the Settings app instead of the shell
    if !settings_app::init_from_args() {
        notifications::ensure_session_dbus();
        audio::ensure_pulseaudio();
        desktop_apps::hide_app_window_buttons();
        theme::ensure_touch_sizing();
        desktop_theme::sync();
        desktop_lock::spawn();
    }
    enzui_widgets::app_setup::run(
        iced::daemon(PhoneShell::new, PhoneShell::update, PhoneShell::view)
            .title(PhoneShell::title)
            .theme(PhoneShell::theme)
            .subscription(PhoneShell::subscription),
    )?;
    Ok(())
}

/// Linear blend of two colours (t = 0 → a, 1 → b)
fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}


/// Status bar battery: an outline with a terminal nub, filled in five stages (the nearest 20 %, full
/// from 90 %; any charge shows at least one) in `color`
fn status_battery<'a>(level: i32, color: Color) -> Element<'a, Message> {
    const W: f32 = 21.0;
    const H: f32 = 10.5;
    const BORDER: f32 = 1.1;
    const PAD: f32 = 1.4;
    let stage = ((level.clamp(0, 100) as f32) / 20.0).round().clamp(1.0, 5.0);
    let inner = W - 2.0 * (BORDER + PAD);
    let fill = container(Space::new())
        .width(Length::Fixed(inner * stage / 5.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border { radius: 1.2.into(), ..Default::default() },
            ..Default::default()
        });
    let outline = Color { a: color.a * 0.55, ..color };
    let body = container(fill)
        .padding(PAD)
        .width(Length::Fixed(W))
        .height(Length::Fixed(H))
        .style(move |_| container::Style {
            border: Border { color: outline, width: BORDER, radius: 3.0.into() },
            ..Default::default()
        });
    let nub = container(Space::new())
        .width(Length::Fixed(1.6))
        .height(Length::Fixed(4.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(outline)),
            border: Border { radius: iced::border::Radius { top_left: 0.0, top_right: 1.0, bottom_right: 1.0, bottom_left: 0.0 }, ..Default::default() },
            ..Default::default()
        });
    row![body, nub].spacing(0.6).align_y(Alignment::Center).into()
}

#[cfg(test)]
mod human_size_tests {
    #[test]
    fn sizes_read_like_a_phone() {
        assert_eq!(super::human_size(980), "980 B");
        assert_eq!(super::human_size(12_345_678), "12 MB");
        assert_eq!(super::human_size(1_400_000_000), "1.4 GB");
        assert_eq!(super::human_size(2_500), "2.5 KB");
    }
}

#[cfg(test)]
mod osk_alternates_tests {
    #[test]
    fn held_keys_offer_digits_accents_and_punctuation() {
        use super::osk_alternates as alt;
        assert_eq!(alt("q"), ["1"]);
        assert_eq!(alt("O")[0], "9", "a capital key has the same row");
        assert!(alt("o").contains(&"ő") && alt("u").contains(&"ű"), "Hungarian double acute");
        assert!(alt(".").contains(&"?"));
        assert!(alt("x").is_empty());
        // the row must fit a 360 dp screen at 40 dp a choice
        for key in ["a", "e", "i", "o", "u", "s", "c", "n", "z", "y", "."] {
            assert!(alt(key).len() * 40 + 6 <= 360, "{key} row too wide");
        }
    }
}

/// The long-press popup's surface (Pixel: a rounded card floating over Home / the App Library)
fn popup_card_style(p: &Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.surface_elevated)),
        border: Border { color: Color { a: 0.5, ..p.border }, width: 1.0, radius: 24.0.into() },
        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.30), offset: Vector::new(0.0, 6.0), blur_radius: 22.0 },
        ..Default::default()
    }
}
