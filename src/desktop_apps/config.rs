//! The shell's persisted settings (`ShellConfig`): defaults, loading (with migrations) and saving

use super::*;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellConfig {
    pub wallpaper_id: usize,
    /// Which wallpaper set `wallpaper_id` refers to (`wallpapers::WALLPAPER_SET_VERSION`)
    #[serde(default)]
    pub wallpaper_set: u32,
    pub dark_mode: bool,
    pub home_ids: Vec<String>,
    pub dock_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub lockscreen_enabled: bool,
    #[serde(default = "default_true")]
    pub fingerprint_unlock: bool,
    #[serde(default)]
    pub hide_lockscreen_notifs: bool,
    /// Lock Screen clock: 0 Light (iOS), 1 Bold, 2 Stacked (Pixel two-line)
    #[serde(default)]
    pub lock_clock_style: u8,
    /// Lock Screen clock in the accent colour instead of white (kept in step with
    /// `lock_clock_color` == 1, which replaced it)
    #[serde(default)]
    pub lock_clock_accent: bool,
    /// Lock Screen clock colour (`lockscreen::LOCK_CLOCK_COLORS`): 0 white, 1 accent, then tints
    #[serde(default)]
    pub lock_clock_color: u8,
    /// Lock Screen clock font (`lock_fonts` key; "system" = the UI font)
    #[serde(default = "default_font_key")]
    pub lock_clock_font: String,
    /// The shell's UI font (`lock_fonts` key; "system" = the system's sans-serif)
    #[serde(default = "default_font_key")]
    pub ui_font: String,
    /// Weather + battery capsules under the Lock Screen clock
    #[serde(default = "default_true")]
    pub lock_glance: bool,
    #[serde(default)]
    pub lock_pin_hash: Option<String>,
    /// The PIN's length (4–16; 0: 4, from before PINs could be longer): the lock screen checks
    /// once that many digits are in. The PIN is Android's too (`pin_sync.rs`)
    #[serde(default)]
    pub lock_pin_len: u8,
    /// The Linux side backs itself up weekly while charging (linux_backup.rs)
    #[serde(default = "default_true")]
    pub backup_auto: bool,
    /// Medical ID and emergency contacts (Settings → Security → Medical ID)
    #[serde(default)]
    pub medical_id: crate::medical_id::MedicalId,
    /// Suspend (SIGSTOP) apps this many seconds after they leave the screen (0 = never)
    #[serde(default = "default_suspend_after")]
    pub suspend_after_secs: u64,
    /// App ids allowed to keep running in the background (besides built-in media players)
    #[serde(default)]
    pub background_allowed: Vec<String>,
    /// Hibernate (snapshot + terminate) apps suspended for this long (0 = only on memory pressure)
    #[serde(default = "default_hibernate_after")]
    pub hibernate_after_secs: u64,
    /// Home Screen pages (apps + widgets, flow layout). Empty = migrate from `home_ids`.
    #[serde(default)]
    pub home_pages: Vec<Vec<crate::home::HomeItem>>,
    /// The grid cell each Home Screen item is pinned to (item key → column, row). Empty =
    /// pinned on first layout (from the old flow layout).
    #[serde(default)]
    pub home_cells: crate::home::Cells,
    /// The Home folders: `folder:<n>` (an app item on a page or in the dock) → its name and apps
    #[serde(default)]
    pub home_folders: crate::home::Folders,
    #[serde(default)]
    pub next_widget_uid: u32,
    /// Home Screen icon size in dp (desktop parity: `icon_size`)
    #[serde(default = "default_icon_size")]
    pub icon_size: f32,
    /// Home Screen / dock icon shape (Android 16 QPR2): 0 the apps' own, 1 circle, 2 squircle,
    /// 3 square, 4 arch; the icon sits on a plate of that shape
    #[serde(default)]
    pub icon_shape: u8,
    /// Home grid columns (4 = iOS, 5 = Pixel)
    #[serde(default = "default_columns")]
    pub home_columns: u8,
    #[serde(default = "default_true")]
    pub show_labels: bool,
    /// Panel material, same indices as the desktop's `panel_glass` (0 = Solid)
    #[serde(default = "default_panel_glass")]
    pub panel_glass: u8,
    /// Per-app display scale (Wayland app_id → virtual-size factor; absent = automatic)
    #[serde(default)]
    pub app_scales: HashMap<String, f32>,
    /// Recently launched apps (App Library suggestions)
    #[serde(default)]
    pub recent_apps: Vec<String>,
    /// Clock → World: cities shown (indexes into clock_app's city list)
    #[serde(default)]
    pub world_cities: Vec<usize>,
    /// Unused: texting is enzim Chats (its SMS account) whenever it's installed; kept so older
    /// settings files still load
    #[serde(default)]
    pub messages_app: String,
    /// Navigation bar: back / app-switcher / keyboard buttons (false = gesture pill only)
    #[serde(default = "default_true")]
    pub nav_buttons: bool,
    /// Control Center quick tiles, in order (desktop parity: `controls` layout)
    #[serde(default = "default_cc_tiles")]
    pub cc_tiles: Vec<String>,
    /// Notifications show below the controls in one Control Center page (no second tab)
    #[serde(default)]
    pub cc_notifications_below: bool,
    /// App Library icon size in dp
    #[serde(default = "default_drawer_icon_size")]
    pub drawer_icon_size: f32,
    /// App Library grid columns (3–5)
    #[serde(default = "default_drawer_columns")]
    pub drawer_columns: u8,
    /// Android apps the user made available in the shell: (component, label)
    #[serde(default)]
    pub android_apps: Vec<(String, String)>,
    /// Phone numbers the user entered for SIMs that don't report theirs (key: subscription id)
    #[serde(default)]
    pub sim_numbers: std::collections::BTreeMap<String, String>,
    /// Battery Saver (iOS Low Power Mode / Pixel Battery Saver)
    #[serde(default)]
    pub battery_saver: bool,
    /// The battery's percentage beside its icon in the status bar (Android's Battery percentage)
    #[serde(default)]
    pub status_battery_percent: bool,
    /// The on-screen keyboard's letters: 0 QWERTY, 1 QWERTZ, 2 AZERTY
    #[serde(default)]
    pub keyboard_layout: u8,
    /// The keyboard's languages (osk_layouts.rs codes), in the order the globe key goes through
    #[serde(default = "default_keyboard_languages")]
    pub keyboard_languages: Vec<String>,
    /// The language the keyboard types in now
    #[serde(default = "default_keyboard_language")]
    pub keyboard_language: String,
    /// Word suggestions above the keys, and next-word predictions
    #[serde(default = "default_true")]
    pub keyboard_suggestions: bool,
    /// Correct a mistyped word on space / punctuation (Backspace right after takes it back)
    #[serde(default = "default_true")]
    pub keyboard_autocorrect: bool,
    /// A capital at the start of a sentence
    #[serde(default = "default_true")]
    pub keyboard_auto_caps: bool,
    /// The keyboard's microphone: voice typing, recognised on the phone (dictation.rs)
    #[serde(default = "default_true")]
    pub keyboard_voice: bool,
    /// Callers not in Contacts: 0 ring, 1 screened (the phone answers and shows what they say),
    /// 2 silenced (a missed call)
    #[serde(default)]
    pub unknown_callers: u8,
    /// The answering machine: after this many seconds of ringing the phone takes a message (0: off,
    /// the carrier's voicemail)
    #[serde(default)]
    pub answering_machine_s: u32,
    /// Call recording says "this call is being recorded" into the call
    #[serde(default)]
    pub announce_recording: bool,
    /// Apps that open only after the PIN or fingerprint (app_lock.rs)
    #[serde(default)]
    pub locked_apps: Vec<String>,
    /// The first-start screens were seen (welcome.rs; an existing settings file counts as seen)
    #[serde(default = "default_true")]
    pub welcomed: bool,
    /// Where the language model runs: 0 off, 1 this phone, 2 a provider (ai.rs)
    #[serde(default)]
    pub ai_mode: u8,
    /// The provider: an OpenAI-compatible base URL (…/v1) and the model's name
    #[serde(default)]
    pub ai_url: String,
    #[serde(default)]
    pub ai_model: String,
    /// When Settings asked the keyboard to forget what it learned (seconds; the shell, which holds
    /// the keyboard, clears it when this changes)
    #[serde(default)]
    pub keyboard_reset_at: u64,
    /// The emoji typed last, newest first (the emoji panel's first tab)
    #[serde(default)]
    pub keyboard_recent_emoji: Vec<String>,
    /// The emoji's skin tone (osk_emoji::TONES; 0: none)
    #[serde(default)]
    pub keyboard_emoji_tone: u8,
    /// Desktop ids of apps whose notifications are blocked (App info → Notifications)
    #[serde(default)]
    pub muted_notif_apps: Vec<String>,
    /// Notification categories turned off: "<app key>#<channel>" (an Android app's channel; the
    /// app key as in `muted_notif_apps`, see `PhoneShell::notif_app_key`)
    #[serde(default)]
    pub notif_off_channels: Vec<String>,
    /// Apps whose notifications don't show on the lock screen
    #[serde(default)]
    pub notif_lock_hidden_apps: Vec<String>,
    /// Apps whose notifications come without a banner
    #[serde(default)]
    pub notif_no_banner_apps: Vec<String>,
    /// Apps muted for a while (iOS "Mute for 1 hour / today"): (app key, until unix seconds).
    /// Muted: no banner and not on the lock screen; still listed in the notification center
    #[serde(default)]
    pub notif_muted_until: Vec<(String, u64)>,
    /// Silent notifications (Android's low importance, low-urgency Linux ones) on the lock screen
    /// too (Android's "Show silent notifications", off by default)
    #[serde(default)]
    pub lock_show_silent: bool,
    /// Apps that have sent notifications, with the categories seen (Settings → Notifications lists
    /// them after their notifications are gone)
    #[serde(default)]
    pub notif_seen_apps: Vec<SeenNotifApp>,
    /// Accessibility: Reduce Motion (fades instead of zooms / slides)
    #[serde(default)]
    pub reduce_motion: bool,
    /// Dark theme on a schedule (Android): 0 off, 1 sunset to sunrise, 2 custom (`dark_from` →
    /// `dark_to`, minutes after midnight). Applied when the wanted state changes, so a manual
    /// switch holds until the next turn.
    #[serde(default)]
    pub dark_schedule: u8,
    #[serde(default = "default_sched_from")]
    pub dark_from: u16,
    #[serde(default = "default_sched_to")]
    pub dark_to: u16,
    /// Night Light on a schedule, the same way
    #[serde(default)]
    pub night_schedule: u8,
    #[serde(default = "default_sched_from")]
    pub night_from: u16,
    #[serde(default = "default_sched_to")]
    pub night_to: u16,
    /// Focus modes (focus.rs), and the one last turned on
    #[serde(default)]
    pub focus_modes: Vec<crate::focus::FocusMode>,
    #[serde(default)]
    pub focus_active: Option<usize>,
    /// Focus (Do Not Disturb) on a schedule — bedtime (Android's Bedtime mode / iOS Sleep focus);
    /// before Focus modes: carried into the Sleep mode
    #[serde(default)]
    pub focus_schedule: u8,
    #[serde(default = "default_sched_from")]
    pub focus_from: u16,
    #[serde(default = "default_sched_to")]
    pub focus_to: u16,
    /// Screen off: black closes in from the edges (power key). Experimental, off by default
    #[serde(default)]
    pub screen_off_anim: bool,
    /// Screen on: the picture opens from the middle
    #[serde(default = "default_true")]
    pub screen_on_anim: bool,
    /// Light haptic tick on each on-screen keyboard key (Gboard default)
    #[serde(default = "default_true")]
    pub keyboard_haptics: bool,
    /// Colour scheme, desktop format "<style> <seed>" (e.g. "tinted #bf5af2", "neutral default")
    #[serde(default)]
    pub theme_scheme: String,
    /// Heads-up banners for new notifications
    #[serde(default = "default_true")]
    pub notif_banners: bool,
    /// App Link: the phone's Android apps can be opened in windows on a paired PC
    #[serde(default)]
    pub app_link: bool,
    /// Desktop mode: a monitor on a DisplayLink dock becomes a desktop (on by default)
    #[serde(default = "default_true")]
    pub desktop_mode: bool,
    /// Count badges on app icons with notifications (Home, dock, App Library)
    #[serde(default = "default_true")]
    pub notif_badges: bool,
    /// Stack notifications by app (iOS stacks / Android groups)
    #[serde(default = "default_true")]
    pub notif_group: bool,
    /// Notification cards on the Lock Screen
    #[serde(default = "default_true")]
    pub lock_show_notifs: bool,
    /// Keep a notification history (`notif_history.rs`)
    #[serde(default)]
    pub notif_history: bool,
    #[serde(default = "default_history_limit")]
    pub notif_history_limit: u32,
    #[serde(default = "default_history_days")]
    pub notif_history_days: u32,
    /// Liquid-glass overrides (Settings → Appearance sliders); None = the material's own
    #[serde(default)]
    pub glass_tuning: Option<GlassTuning>,
    /// Control Center / App Library / switcher glass (compositor backdrop); None = from the material
    #[serde(default)]
    pub panel_glass_fx: Option<PanelGlassFx>,
    /// Master switch: liquid glass (refraction, lens, glass numerals). Off = materials keep their
    /// blur / tint but never bend light (Solid stays opaque)
    #[serde(default = "default_true")]
    pub liquid_glass: bool,
    /// Lock Screen clock as glass numerals (rounded font), else solid numerals
    #[serde(default = "default_true")]
    pub glass_clock: bool,
    /// How opaque the glass clock is, 0 (clear) ..= 1 (solid white) (iOS 26.2 slider)
    #[serde(default = "default_glass_clock_opacity")]
    pub glass_clock_opacity: f32,
    /// Lock Screen torch / unlock circles and PIN keys in glass
    #[serde(default = "default_true")]
    pub glass_lock_buttons: bool,
    /// Control Center modules in the clear-glass style (iOS 26)
    #[serde(default = "default_true")]
    pub glass_cc: bool,
    /// Shell style (Classic, Frame) and its options
    #[serde(default)]
    pub style: crate::shell_style::StyleConfig,
}

fn default_sched_from() -> u16 {
    22 * 60
}
fn default_sched_to() -> u16 {
    7 * 60
}
fn default_font_key() -> String {
    crate::lock_fonts::SYSTEM.to_owned()
}

fn default_glass_clock_opacity() -> f32 {
    0.15
}

/// Full-screen panel glass, drawn by the compositor behind the shell's panel windows
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PanelGlassFx {
    /// Backdrop blur strength, 0..=1
    pub blur: f32,
    /// Panel tint the shell paints over it, 0..=0.95
    pub tint: f32,
    /// Lens displacement gain at the rim, 0..=2
    pub refraction: f32,
    /// Lens edge width in dp, 0..=60
    pub edge: f32,
    /// Chromatic dispersion, 0..=0.5
    pub dispersion: f32,
    /// Whole-surface lens: how far the backdrop is pulled toward the centre at the edges, dp
    #[serde(default = "default_panel_depth")]
    pub depth: f32,
}

fn default_panel_depth() -> f32 {
    48.0
}

/// User overrides for the glass material's optical numbers (enzUI `MaterialTokens`)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GlassTuning {
    /// Backdrop blur sigma, 0..=24
    pub blur: f32,
    /// Lens displacement gain, 0..=2
    pub refraction: f32,
    /// Main bend scale, 0..=96
    pub depth: f32,
    /// Rounded-edge (lens rim) width, 0..=80
    pub bevel: f32,
    /// Chromatic dispersion, 0..=0.5
    pub dispersion: f32,
    /// Tint weight, 0..=0.95
    pub tint: f32,
}

fn default_history_limit() -> u32 {
    250
}

fn default_history_days() -> u32 {
    7
}

fn default_drawer_icon_size() -> f32 {
    52.0
}

fn default_drawer_columns() -> u8 {
    4
}

pub fn default_cc_tiles() -> Vec<String> {
    ["torch", "rotate", "flight", "dark", "dnd", "saver", "shot", "rec"].iter().map(|s| s.to_string()).collect()
}

fn default_icon_size() -> f32 {
    58.0
}
fn default_columns() -> u8 {
    4
}
fn default_panel_glass() -> u8 {
    1
}

fn default_hibernate_after() -> u64 {
    15 * 60
}

fn default_suspend_after() -> u64 {
    10
}

/// Salted deterministic hash for the local enzUI Lockscreen PIN (Phase 1).
/// On the dedicated LineageOS priv-app build, credential verification delegates to LockPatternUtils.
pub fn hash_pin(pin: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in b"enzui-mobile-pin-v1:".iter().chain(pin.as_bytes()) {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            wallpaper_id: 0,
            wallpaper_set: crate::wallpapers::WALLPAPER_SET_VERSION,
            dark_mode: true,
            home_ids: vec![
                "enzui-terminal.desktop".to_owned(),
                "builtin:clock".to_owned(),
                "org.gnome.Weather.desktop".to_owned(),
                "org.gnome.Calculator.desktop".to_owned(),
                "org.gnome.Calendar.desktop".to_owned(),
                "dev.enzim.Text.desktop".to_owned(),
                "builtin:settings".to_owned(),
            ],
            dock_ids: vec![
                "builtin:phone".to_owned(),
                "builtin:messages".to_owned(),
                "firefox.desktop".to_owned(),
                "enzui-terminal.desktop".to_owned(),
            ],
            lockscreen_enabled: true,
            fingerprint_unlock: true,
            hide_lockscreen_notifs: false,
            lock_clock_style: 0,
            lock_clock_accent: false,
            lock_clock_color: 0,
            lock_clock_font: default_font_key(),
            ui_font: default_font_key(),
            lock_glance: true,
            lock_pin_hash: None,
            lock_pin_len: 0,
            medical_id: Default::default(),
            backup_auto: true,
            suspend_after_secs: default_suspend_after(),
            background_allowed: Vec::new(),
            hibernate_after_secs: default_hibernate_after(),
            home_pages: Vec::new(),
            home_cells: Default::default(),
            home_folders: Default::default(),
            next_widget_uid: 0,
            icon_size: default_icon_size(),
            icon_shape: 0,
            home_columns: default_columns(),
            show_labels: true,
            panel_glass: default_panel_glass(),
            app_scales: HashMap::new(),
            recent_apps: Vec::new(),
            world_cities: Vec::new(),
            messages_app: String::new(),
            nav_buttons: true,
            cc_tiles: default_cc_tiles(),
            cc_notifications_below: false,
            drawer_icon_size: default_drawer_icon_size(),
            drawer_columns: default_drawer_columns(),
            android_apps: Vec::new(),
            sim_numbers: Default::default(),
            battery_saver: false,
            status_battery_percent: false,
            keyboard_layout: 0,
            keyboard_languages: default_keyboard_languages(),
            keyboard_language: default_keyboard_language(),
            keyboard_suggestions: true,
            keyboard_autocorrect: true,
            keyboard_auto_caps: true,
            keyboard_voice: true,
            unknown_callers: 0,
            answering_machine_s: 0,
            announce_recording: false,
            ai_mode: 0,
            welcomed: false,
            locked_apps: Vec::new(),
            focus_modes: Vec::new(),
            focus_active: None,
            ai_url: String::new(),
            ai_model: String::new(),
            keyboard_recent_emoji: Vec::new(),
            keyboard_reset_at: 0,
            keyboard_emoji_tone: 0,
            muted_notif_apps: Vec::new(),
            notif_off_channels: Vec::new(),
            notif_lock_hidden_apps: Vec::new(),
            notif_no_banner_apps: Vec::new(),
            notif_muted_until: Vec::new(),
            lock_show_silent: false,
            notif_seen_apps: Vec::new(),
            reduce_motion: false,
            dark_schedule: 0,
            dark_from: default_sched_from(),
            dark_to: default_sched_to(),
            night_schedule: 0,
            night_from: default_sched_from(),
            night_to: default_sched_to(),
            focus_schedule: 0,
            focus_from: default_sched_from(),
            focus_to: default_sched_to(),
            style: Default::default(),
            screen_off_anim: false,
            screen_on_anim: true,
            keyboard_haptics: true,
            theme_scheme: String::new(),
            notif_banners: true,
            notif_badges: true,
            app_link: false,
            desktop_mode: true,
            notif_group: true,
            lock_show_notifs: true,
            notif_history: false,
            notif_history_limit: default_history_limit(),
            notif_history_days: default_history_days(),
            glass_tuning: None,
            panel_glass_fx: None,
            liquid_glass: true,
            glass_clock: true,
            glass_clock_opacity: default_glass_clock_opacity(),
            glass_lock_buttons: true,
            glass_cc: true,
        }
    }
}

/// `$XDG_CONFIG_HOME/enzimos-mobile/settings.json` (desktop parity: `enzimos-shell/settings.json`)
fn default_keyboard_languages() -> Vec<String> {
    vec!["en".to_owned()]
}

fn default_keyboard_language() -> String {
    "en".to_owned()
}

pub fn config_path() -> PathBuf {
    let home = crate::paths::home().to_string_lossy().into_owned();
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| v.starts_with('/'))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&home).join(".config"));
    base.join("enzimos-mobile/settings.json")
}

/// Pre-XDG location, read once for migration
fn legacy_config_path() -> PathBuf {
    let home = crate::paths::home().to_string_lossy().into_owned();
    PathBuf::from(home).join(".config/enzimos-mobile/state.json")
}

pub fn load_config() -> ShellConfig {
    let path = config_path();
    let mut cfg = fs::read_to_string(&path)
        .or_else(|_| fs::read_to_string(legacy_config_path()))
        .ok()
        .and_then(|raw| serde_json::from_str::<ShellConfig>(&raw).ok())
        .unwrap_or_default();
    if cfg.home_pages.is_empty() {
        let mut uid = cfg.next_widget_uid;
        cfg.home_pages = crate::home::default_pages(&cfg.home_ids, &mut uid);
        cfg.next_widget_uid = uid;
    }
    // Wallpaper ids from the old generated set → the closest photo
    if cfg.wallpaper_set < crate::wallpapers::WALLPAPER_SET_VERSION {
        cfg.wallpaper_id = crate::wallpapers::migrate_old_id(cfg.wallpaper_id);
        cfg.wallpaper_set = crate::wallpapers::WALLPAPER_SET_VERSION;
    }
    // a weather city that isn't in the list (a build briefly had a "Weather app" one): the first
    for it in cfg.home_pages.iter_mut().flatten() {
        if let crate::home::HomeItem::Widget(w) = it
            && w.opts.city >= crate::home::CITIES.len()
        {
            w.opts.city = 0;
        }
    }
    // the accent switch became the clock's colour choice
    if cfg.lock_clock_accent && cfg.lock_clock_color == 0 {
        cfg.lock_clock_color = 1;
    }
    // Focus modes: the defaults, Sleep with the bedtime schedule set before modes existed
    let mut changed = false;
    if cfg.focus_modes.is_empty() {
        let bedtime = (cfg.focus_schedule == 2).then_some((cfg.focus_from, cfg.focus_to));
        cfg.focus_modes = crate::focus::defaults(bedtime);
        cfg.focus_schedule = 0;
        changed = true;
    }
    if migrate_replaced(&mut cfg) || changed {
        save_config(&cfg);
    }
    cfg
}

pub fn save_config(cfg: &ShellConfig) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, json);
    }
}

/// An app that has sent notifications (Settings → Notifications)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeenNotifApp {
    /// Its key (`PhoneShell::notif_app_key`)
    pub key: String,
    pub name: String,
    /// Android: its package (its icon, and blocking it in Android itself)
    #[serde(default)]
    pub package: String,
    /// Categories seen: (channel id, name)
    #[serde(default)]
    pub channels: Vec<(String, String)>,
}
