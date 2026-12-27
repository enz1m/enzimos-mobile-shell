//! Freedesktop `.desktop` application scanner, icon-theme resolver, and persisted Homescreen layout.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use iced::Color;
use serde::{Deserialize, Serialize};

mod config;
pub use config::*;

#[derive(Debug, Clone)]
pub enum AppIconSource {
    Svg(PathBuf),
    Png(PathBuf),
    Fallback {
        lucide: &'static str,
        grad_top: Color,
        grad_bottom: Color,
    },
}

#[derive(Debug, Clone)]
pub struct DesktopApp {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    #[allow(dead_code)]
    pub icon_name: String,
    pub icon: AppIconSource,
    #[allow(dead_code)]
    pub builtin: bool,
    /// iOS App Library folder (from the desktop entry's `Categories=`)
    pub folder: &'static str,
    /// Lower-case search terms: GenericName, Keywords, desktop id and executable name
    pub keywords: String,
    /// The entry's `[Desktop Action …]`s (name, exec): the app shortcuts in its long-press menu
    pub actions: Vec<(String, String)>,
}

pub fn window_app<'a>(apps: &'a [DesktopApp], app_id: &str, title: &str) -> Option<&'a DesktopApp> {
    let aid = app_id.to_lowercase();
    let ttl = title.to_lowercase();
    // enzim apps whose window id differs from their desktop entry (the fuzzy match below
    // would take Chats' "Messages" window for the built-in Messages)
    const ALIASES: &[(&str, &str)] = &[
        ("dev.enzim.messages", "dev.enzim.Messages.desktop"),
        ("dev.enzim.photos", "dev.enzim.Photos.desktop"),
    ];
    if let Some((_, desktop)) = ALIASES.iter().find(|(wid, _)| *wid == aid)
        && let Some(app) = apps.iter().find(|a| a.id == *desktop)
    {
        return Some(app);
    }
    // Built-ins advertise Wayland ids, while their launcher entries use builtin:… .
    if !aid.is_empty()
        && let Some(app) = apps.iter().find(|app| {
            let kind = crate::settings_app::AppKind::from_builtin_id(&app.id);
            let id = kind.map_or_else(|| app.id.trim_end_matches(".desktop"), |k| k.app_id());
            id.eq_ignore_ascii_case(&aid)
        })
    {
        return Some(app);
    }
    if !ttl.is_empty() && let Some(app) = apps.iter().find(|a| a.name.to_lowercase() == ttl) {
        return Some(app);
    }
    apps.iter().find(|a| {
        let id_l = a.id.to_lowercase();
        let name_l = a.name.to_lowercase();
        let exec_l = a.exec.to_lowercase();
        (!aid.is_empty() && (id_l.contains(&aid) || exec_l.contains(&aid) || aid.contains(&name_l)))
            || (!ttl.is_empty() && (ttl.contains(&name_l) || name_l.contains(&ttl)))
    })
}

#[test]
fn window_identity_precedes_shared_words_and_titles() {
    let mut apps = builtin_apps();
    let mut other = apps.iter().find(|a| a.id == "builtin:settings").unwrap().clone();
    other.id = "org.microg.Settings.desktop".into();
    other.name = "microG Settings".into();
    other.builtin = false;
    apps.insert(0, other);
    let resolve = |id, title| &window_app(&apps, id, title).unwrap().id;
    assert_eq!(resolve("dev.enzim.Settings", "microG Settings"), "builtin:settings");
    assert_eq!(resolve("org.microg.Settings", "Settings"), "org.microg.Settings.desktop");
    assert_eq!(resolve("", "Settings"), "builtin:settings");
}

/// Launchers an entry's Exec may start with before the app itself (`enzimos-app-launch`: an enzim app
/// run as the ordinary user, installer/apps.tsv)
const EXEC_WRAPPERS: [&str; 1] = ["enzimos-app-launch"];

impl DesktopApp {
    /// The program the entry runs (see [`exec_program`])
    pub fn program(&self) -> &str {
        exec_program(&self.exec)
    }
}

/// The program an Exec line runs: its first word that isn't `env` or a variable (`env A=b …`),
/// past a launcher like `enzimos-app-launch`
pub fn exec_program(exec: &str) -> &str {
    let mut words = exec.split_whitespace().filter(|w| *w != "env" && !w.contains('='));
    let first = words.next().unwrap_or("");
    if EXEC_WRAPPERS.contains(&first.rsplit('/').next().unwrap_or(first)) {
        return words.next().unwrap_or(first);
    }
    first
}

/// Built-in first-class phone shell apps (always available in Drawer & Home)
fn builtin_apps() -> Vec<DesktopApp> {
    vec![
        DesktopApp {
            id: "builtin:settings".to_owned(),
            name: "Settings".to_owned(),
            comment: "System, Network, Display, Sound & Wallpapers".to_owned(),
            exec: String::new(),
            icon_name: "settings".to_owned(),
            icon: enzim_icon(
                "settings",
                AppIconSource::Fallback {
                    lucide: "sliders-horizontal",
                    grad_top: Color::from_rgb(0.46, 0.52, 0.66),
                    grad_bottom: Color::from_rgb(0.24, 0.28, 0.40),
                },
            ),
            builtin: true,
            folder: "System",
            keywords: "preferences control panel wifi bluetooth display sound".to_owned(),
            actions: Vec::new(),
        },
        DesktopApp {
            id: "builtin:phone".to_owned(),
            name: "Phone".to_owned(),
            comment: "Dialer, Recent Calls & Contacts".to_owned(),
            exec: String::new(),
            icon_name: "phone".to_owned(),
            icon: enzim_icon(
                "phone",
                AppIconSource::Fallback {
                    lucide: "phone",
                    grad_top: Color::from_rgb(0.22, 0.84, 0.48),
                    grad_bottom: Color::from_rgb(0.08, 0.60, 0.32),
                },
            ),
            builtin: true,
            folder: "Social",
            keywords: "dialer call contacts".to_owned(),
            actions: Vec::new(),
        },
        DesktopApp {
            id: "builtin:recorder".to_owned(),
            name: "Recorder".to_owned(),
            comment: "Voice memos, with what was said".to_owned(),
            exec: String::new(),
            icon_name: "mic".to_owned(),
            icon: AppIconSource::Fallback {
                lucide: "mic",
                grad_top: Color::from_rgb(0.98, 0.36, 0.36),
                grad_bottom: Color::from_rgb(0.80, 0.16, 0.20),
            },
            builtin: true,
            folder: "Utilities",
            keywords: "voice memo record recording dictaphone transcript audio".to_owned(),
            actions: Vec::new(),
        },
        DesktopApp {
            id: "builtin:reminders".to_owned(),
            name: "Reminders".to_owned(),
            comment: "Things to do, at a time".to_owned(),
            exec: String::new(),
            icon_name: "list-checks".to_owned(),
            icon: AppIconSource::Fallback {
                lucide: "list-checks",
                grad_top: Color::from_rgb(1.00, 0.62, 0.20),
                grad_bottom: Color::from_rgb(0.92, 0.42, 0.10),
            },
            builtin: true,
            folder: "Productivity",
            keywords: "todo to-do tasks list remind reminder".to_owned(),
            actions: Vec::new(),
        },
        DesktopApp {
            id: "builtin:passwords".to_owned(),
            name: "Passwords".to_owned(),
            comment: "Logins, kept in the phone's keyring".to_owned(),
            exec: String::new(),
            icon_name: "key-round".to_owned(),
            icon: AppIconSource::Fallback {
                lucide: "key-round",
                grad_top: Color::from_rgb(0.36, 0.78, 0.46),
                grad_bottom: Color::from_rgb(0.16, 0.56, 0.30),
            },
            builtin: true,
            folder: "Utilities",
            keywords: "password login keychain keyring credentials autofill".to_owned(),
            actions: Vec::new(),
        },
        DesktopApp {
            id: "builtin:clock".to_owned(),
            name: "Clock".to_owned(),
            comment: "Alarms, World Clock, Timer & Stopwatch".to_owned(),
            exec: String::new(),
            icon_name: "clock".to_owned(),
            icon: enzim_icon(
                "clock",
                AppIconSource::Fallback {
                    lucide: "alarm-clock",
                    grad_top: Color::from_rgb(0.23, 0.26, 0.34),
                    grad_bottom: Color::from_rgb(0.14, 0.16, 0.22),
                },
            ),
            builtin: true,
            folder: "Utilities",
            keywords: "alarm timer stopwatch world time wake".to_owned(),
            actions: Vec::new(),
        },
    ]
}

/// enzim's own icons (deployed to /usr/local/share/enzim-icons), else `fallback`
pub fn enzim_icon(name: &str, fallback: AppIconSource) -> AppIconSource {
    let p = PathBuf::from(format!("{ENZIM_ICONS}/{name}.svg"));
    if p.exists() { AppIconSource::Svg(p) } else { fallback }
}

pub const ENZIM_ICONS: &str = "/usr/local/share/enzim-icons";

/// Scan standard XDG & Flatpak `.desktop` directories and resolve real Linux icons.
fn app_dirs(home: &str) -> [PathBuf; 6] {
    [
        PathBuf::from(home).join(".local/share/applications"),
        PathBuf::from(home).join(".local/share/flatpak/exports/share/applications"),
        // the Flatpak apps Store installs (the ordinary user's installation)
        PathBuf::from(crate::paths::APPS_HOME).join(".local/share/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ]
}

/// Cheap change stamp of the application directories (their mtimes change when an app is
/// installed or removed), so new apps show up without restarting the shell (iOS / Android)
pub fn apps_stamp() -> u128 {
    let home = crate::paths::home().to_string_lossy().into_owned();
    app_dirs(&home)
        .iter()
        .filter_map(|d| fs::metadata(d).ok()?.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .fold(0u128, |a, b| a.wrapping_mul(31).wrapping_add(b))
}

/// Apps an enzimOS app replaces: (old desktop id, the replacement). When the replacement is
/// installed the old one is left out of the launcher (it stays installed) and home / dock icons
/// move over to the replacement.
pub const REPLACED_APPS: &[(&str, &str)] = &[
    ("org.gnome.clocks.desktop", "builtin:clock"),
    ("org.kde.dolphin.desktop", "dev.enzim.Files.desktop"),
    ("org.kde.elisa.desktop", "dev.enzim.Music.desktop"),
    ("org.kde.vvave.desktop", "dev.enzim.Music.desktop"),
    ("org.gnome.Loupe.desktop", "dev.enzim.Photos.desktop"),
    ("org.kde.kwrite.desktop", "dev.enzim.Text.desktop"),
    ("org.kde.kate.desktop", "dev.enzim.Text.desktop"),
    ("org.gnome.TextEditor.desktop", "dev.enzim.Text.desktop"),
    ("org.gnome.SystemMonitor.desktop", "dev.enzim.TaskManager.desktop"),
    ("org.gnome.Calculator.desktop", "dev.enzim.Calculator.desktop"),
    ("org.gnome.Calendar.desktop", "dev.enzim.Calendar.desktop"),
    ("org.kde.okular.desktop", "dev.enzim.Reader.desktop"),
    // the desktop build of Terminal installed before it had a phone layout
    ("enzui-terminal.desktop", "dev.enzim.Terminal.desktop"),
    // enzim Chats is the texting app (an old Home / dock Messages icon is Chats)
    ("builtin:messages", "dev.enzim.Messages.desktop"),
];

/// The replacement for `id`, if it has one that is installed
pub fn replacement_for(id: &str) -> Option<&'static str> {
    let (_, new) = REPLACED_APPS.iter().find(|(old, _)| *old == id)?;
    installed(new).then_some(*new)
}

fn installed(id: &str) -> bool {
    if id.starts_with("builtin:") {
        return true;
    }
    let home = crate::paths::home().to_string_lossy().into_owned();
    app_dirs(&home).iter().any(|d| d.join(id).is_file())
}

/// Home pages and dock: icons of replaced apps become their replacement (or go, when the
/// replacement is already there). True when something changed.
fn migrate_replaced(cfg: &mut ShellConfig) -> bool {
    let mut changed = false;
    let mut on_home: HashSet<String> = cfg.home_folders.values().flat_map(|f| f.apps.iter().cloned()).collect();
    for page in &cfg.home_pages {
        for item in page {
            if let crate::home::HomeItem::App { id } = item {
                on_home.insert(id.clone());
            }
        }
    }
    for page in &mut cfg.home_pages {
        page.retain_mut(|item| {
            let crate::home::HomeItem::App { id } = item else { return true };
            let Some(new) = replacement_for(id) else { return true };
            changed = true;
            if on_home.contains(new) {
                return false;
            }
            on_home.insert(new.to_owned());
            // the replacement takes the old icon's cell
            if let Some(cell) = cfg.home_cells.remove(id.as_str()) {
                cfg.home_cells.insert(new.to_owned(), cell);
            }
            *id = new.to_owned();
            true
        });
    }
    for folder in cfg.home_folders.values_mut() {
        folder.apps.retain_mut(|id| {
            let Some(new) = replacement_for(id) else { return true };
            changed = true;
            *id = new.to_owned();
            on_home.insert(id.clone())
        });
    }
    let mut dock: Vec<String> = Vec::new();
    for id in &cfg.dock_ids {
        let id = match replacement_for(id) {
            Some(new) => {
                changed = true;
                new.to_owned()
            }
            None => id.clone(),
        };
        if !dock.contains(&id) {
            dock.push(id);
        }
    }
    cfg.dock_ids = dock;
    changed | crate::home::tidy_folders(&mut cfg.home_folders, &mut cfg.home_pages, &mut cfg.home_cells, &mut cfg.dock_ids)
}

pub fn scan_desktop_apps() -> Vec<DesktopApp> {
    let mut apps = builtin_apps();
    let mut seen: HashSet<String> = apps.iter().map(|a| a.id.clone()).collect();

    let home = crate::paths::home().to_string_lossy().into_owned();
    let dirs = app_dirs(&home);

    // Pre-build a fast icon lookup map so scanning 40+ .desktop files takes < 15ms!
    let icon_index = build_icon_index(&home);

    for dir in &dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|s| s.to_str()).map(|s| s.to_owned()) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            // (an app the user installed from Store shows even where an enzim app replaces the
            // system package of the same name)
            if !dir.to_string_lossy().contains("/flatpak/exports/") && replacement_for(&id).is_some() {
                continue;
            }
            if let Some(app) = parse_desktop_file(&path, &id, &icon_index) {
                seen.insert(id);
                apps.push(app);
            }
        }
    }

    apps.extend(load_config().android_apps.iter().map(|(c, l)| android_app(c, l)));
    mark_android_namesakes(&mut apps);
    // demo mode (screen recordings): apps listed in /androidcache/demo-hide-apps (one name per
    // line) are left out, e.g. ones without an enzimOS icon; the phone's own list is untouched
    if crate::notifications::demo_mode() {
        if let Ok(list) = fs::read_to_string("/androidcache/demo-hide-apps") {
            let hide: HashSet<String> = list.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect();
            apps.retain(|a| !hide.contains(&a.name.to_lowercase()));
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// An Android app may move its launcher entry (an update, a switchable icon): the App Library, Home
/// and dock follow to the one it has now. `now`: (component, label) of what can be launched. True
/// when something changed.
pub fn follow_android_entries(cfg: &mut ShellConfig, now: &[(String, String)]) -> bool {
    let package = |c: &str| c.split('/').next().unwrap_or("").to_owned();
    let same = crate::android_view::same_component;
    let mut moved: Vec<(String, String)> = Vec::new();
    for (component, label) in &mut cfg.android_apps {
        if now.iter().any(|(c, _)| same(c, component)) {
            continue;
        }
        let Some((c, l)) = now.iter().find(|(c, _)| package(c) == package(component)) else { continue };
        moved.push((format!("{ANDROID_PREFIX}{component}"), format!("{ANDROID_PREFIX}{c}")));
        (*component, *label) = (c.clone(), l.clone());
    }
    for (old, new) in &moved {
        for item in cfg.home_pages.iter_mut().flatten() {
            if let crate::home::HomeItem::App { id } = item
                && id == old
            {
                id.clone_from(new);
            }
        }
        if let Some(cell) = cfg.home_cells.remove(old) {
            cfg.home_cells.insert(new.clone(), cell);
        }
        for id in cfg.home_folders.values_mut().flat_map(|f| f.apps.iter_mut()).chain(cfg.dock_ids.iter_mut()) {
            if id == old {
                id.clone_from(new);
            }
        }
    }
    !moved.is_empty()
}

/// An Android app with the name of a Linux one says so: two "Calculator" can't be told apart
fn mark_android_namesakes(apps: &mut [DesktopApp]) {
    let linux: HashSet<String> =
        apps.iter().filter(|a| !a.id.starts_with(ANDROID_PREFIX)).map(|a| a.name.to_lowercase()).collect();
    for a in apps.iter_mut().filter(|a| a.id.starts_with(ANDROID_PREFIX)) {
        if linux.contains(&a.name.to_lowercase()) {
            a.name.push_str(" (Android)");
        }
    }
}

/// App id of an Android app (shown in the shell's Android frame)
pub const ANDROID_PREFIX: &str = "android:";

/// An Android app as an App Library / Home entry (its icon was exported by the compositor app)
pub fn android_app(component: &str, label: &str) -> DesktopApp {
    let pkg = component.split('/').next().unwrap_or(component);
    let icon = PathBuf::from(format!("/androidcache/android-icons/{pkg}.png"));
    DesktopApp {
        id: format!("{ANDROID_PREFIX}{component}"),
        name: label.to_owned(),
        comment: "Android app".to_owned(),
        exec: String::new(),
        icon_name: pkg.to_owned(),
        icon: if icon.exists() {
            AppIconSource::Png(icon)
        } else {
            AppIconSource::Fallback {
                lucide: "smartphone",
                grad_top: Color::from_rgb(0.24, 0.86, 0.52),
                grad_bottom: Color::from_rgb(0.10, 0.58, 0.32),
            }
        },
        builtin: true,
        folder: "Android",
        keywords: format!("android {} {}", label.to_lowercase(), pkg.to_lowercase()),
        actions: Vec::new(),
    }
}

fn parse_desktop_file(
    path: &Path,
    id: &str,
    icon_index: &HashMap<String, PathBuf>,
) -> Option<DesktopApp> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut app_type = String::new();
    let mut name = String::new();
    let mut comment = String::new();
    let mut exec = String::new();
    let mut icon_name = String::new();
    let mut no_display = false;
    let mut hidden = false;
    let mut terminal = false;
    let mut categories = String::new();
    let mut only_show_in = String::new();
    let mut generic = String::new();
    let mut kw = String::new();
    // [Desktop Action …] sections: (name, exec), in file order
    let mut actions: Vec<(String, String)> = Vec::new();
    let mut in_action = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            in_action = line.starts_with("[Desktop Action ");
            if in_action {
                actions.push((String::new(), String::new()));
            }
            continue;
        }
        if in_action {
            if let (Some((k, v)), Some(a)) = (line.split_once('='), actions.last_mut()) {
                match k.trim() {
                    "Name" => a.0 = v.trim().to_owned(),
                    "Exec" => a.1 = v.trim().to_owned(),
                    _ => {}
                }
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "Type" => app_type = v.trim().to_owned(),
            "Name" if name.is_empty() => name = v.trim().to_owned(),
            "Comment" if comment.is_empty() => comment = v.trim().to_owned(),
            "Exec" => exec = v.trim().to_owned(),
            "Icon" => icon_name = v.trim().to_owned(),
            "NoDisplay" => no_display = v.trim().eq_ignore_ascii_case("true"),
            "Hidden" => hidden = v.trim().eq_ignore_ascii_case("true"),
            "Terminal" => terminal = v.trim().eq_ignore_ascii_case("true"),
            "Categories" => categories = v.trim().to_owned(),
            "GenericName" if generic.is_empty() => generic = v.trim().to_owned(),
            "OnlyShowIn" => only_show_in = v.trim().to_owned(),
            "Keywords" if kw.is_empty() => kw = v.trim().replace(';', " "),
            _ => {}
        }
    }

    if app_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }
    // OnlyShowIn: this session counts as GNOME (GNOME apps are the native set) and enzUI; hides
    // desktop-specific duplicates like gnome-system-monitor-kde.desktop (OnlyShowIn=KDE)
    if !only_show_in.is_empty()
        && !only_show_in.split(';').any(|d| matches!(d.trim(), "GNOME" | "enzUI" | "X-enzUI" | "enzimOS" | "enzimOS-mobile"))
    {
        return None;
    }
    // Skip CLI-only terminal apps & noisy internal KDE/Avahi helpers
    if terminal && !id.starts_with("enzui-") {
        return None;
    }
    if id.starts_with("okularApplication_")
        || id.starts_with("kcm_")
        || id.starts_with("avahi-")
        || id == "bssh.desktop"
        || id == "bvnc.desktop"
        || id == "qv4l2.desktop"
        || id == "qvidcap.desktop"
        || id == "lstopo.desktop"
        // vulkan-tools installs two graphics test launchers.
        || matches!(id, "vkcube.desktop" | "vkcubepp.desktop")
        || id.contains("pinentry")
        // Nautilus refuses to run as root (the chroot session is root); Dolphin is the file manager
        || id == "org.gnome.Nautilus.desktop"
        || id.contains("geo-handler")
    {
        return None;
    }

    let icon = resolve_icon(id, &icon_name, icon_index);
    // Executable basename, e.g. "env FOO=1 /usr/bin/pavucontrol %U" → "pavucontrol" (past a launcher)
    let bin = exec_program(&exec);
    let bin = bin.rsplit('/').next().unwrap_or(bin);
    let keywords = format!("{generic} {kw} {} {bin}", id.trim_end_matches(".desktop")).to_lowercase();

    Some(DesktopApp {
        id: id.to_owned(),
        name,
        comment,
        exec,
        icon_name,
        icon,
        builtin: false,
        folder: app_folder(&categories),
        keywords,
        actions: actions.into_iter().filter(|(n, e)| !n.is_empty() && !e.is_empty()).take(4).collect(),
    })
}

/// App Library folder for a freedesktop `Categories=` list (most specific match first)
pub fn app_folder(categories: &str) -> &'static str {
    let has = |c: &str| categories.split(';').any(|x| x.eq_ignore_ascii_case(c));
    if has("Game") {
        "Games"
    } else if has("WebBrowser") || has("Email") || has("Chat") || has("InstantMessaging") || has("Network") {
        "Internet"
    } else if has("Development") || has("IDE") {
        "Developer"
    } else if has("AudioVideo") || has("Audio") || has("Video") || has("Graphics") || has("Photography") || has("Player") {
        "Media"
    } else if has("Office") || has("TextEditor") || has("WordProcessor") || has("Viewer") || has("Calendar") || has("Education") {
        "Productivity"
    } else if has("TerminalEmulator") || has("System") || has("Settings") || has("Monitor") || has("FileManager") {
        "System"
    } else if has("Utility") || has("Accessories") || has("Calculator") || has("Clock") {
        "Utilities"
    } else {
        "Other"
    }
}

fn build_icon_index(home: &str) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    // Priority order: the enzim icon theme first (as the desktop draws apps it has an icon for),
    // then higher-res & scalable icons
    let search_dirs = [
        PathBuf::from("/usr/share/icons/enzim/scalable/apps"),
        PathBuf::from(home).join(".local/share/flatpak/exports/share/icons/hicolor/scalable/apps"),
        PathBuf::from(crate::paths::APPS_HOME).join(".local/share/flatpak/exports/share/icons/hicolor/scalable/apps"),
        PathBuf::from(crate::paths::APPS_HOME).join(".local/share/flatpak/exports/share/icons/hicolor/128x128/apps"),
        PathBuf::from("/var/lib/flatpak/exports/share/icons/hicolor/scalable/apps"),
        PathBuf::from("/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps"),
        PathBuf::from("/usr/share/icons/hicolor/scalable/apps"),
        PathBuf::from("/usr/share/icons/hicolor/256x256/apps"),
        PathBuf::from("/usr/share/icons/hicolor/128x128/apps"),
        PathBuf::from("/usr/share/icons/hicolor/64x64/apps"),
        PathBuf::from("/usr/share/icons/hicolor/48x48/apps"),
        PathBuf::from("/usr/share/icons/Adwaita/scalable/apps"),
        PathBuf::from("/usr/share/icons/breeze-dark/apps/48"),
        PathBuf::from("/usr/share/icons/breeze/apps/48"),
        PathBuf::from("/usr/share/pixmaps"),
    ];

    for dir in &search_dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                continue;
            };
            if ext != "svg" && ext != "png" {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            map.entry(stem.to_owned()).or_insert(path);
        }
    }
    map
}

fn resolve_icon(
    id: &str,
    icon_name: &str,
    icon_index: &HashMap<String, PathBuf>,
) -> AppIconSource {
    // Custom vibrant icons for our native enzUI apps
    if id == "enzui-terminal.desktop" {
        return AppIconSource::Fallback {
            lucide: "terminal",
            grad_top: Color::from_rgb(0.16, 0.80, 0.56),
            grad_bottom: Color::from_rgb(0.06, 0.54, 0.42),
        };
    }

    // 1. Direct path
    let direct = Path::new(icon_name);
    if direct.is_absolute() && direct.exists() {
        return match direct.extension().and_then(|s| s.to_str()) {
            Some("svg") => AppIconSource::Svg(direct.to_path_buf()),
            _ => AppIconSource::Png(direct.to_path_buf()),
        };
    }

    // 2. Indexed icon theme match
    if let Some(found) = icon_index.get(icon_name) {
        return match found.extension().and_then(|s| s.to_str()) {
            Some("svg") => AppIconSource::Svg(found.clone()),
            _ => AppIconSource::Png(found.clone()),
        };
    }

    // 3. Deterministic attractive fallback gradient
    let hash: usize = id.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    let palettes = [
        (Color::from_rgb(0.32, 0.62, 1.00), Color::from_rgb(0.14, 0.36, 0.92)),
        (Color::from_rgb(0.68, 0.44, 1.00), Color::from_rgb(0.44, 0.22, 0.88)),
        (Color::from_rgb(1.00, 0.56, 0.24), Color::from_rgb(0.90, 0.30, 0.22)),
        (Color::from_rgb(0.24, 0.78, 0.98), Color::from_rgb(0.08, 0.50, 0.84)),
        (Color::from_rgb(0.96, 0.34, 0.64), Color::from_rgb(0.72, 0.14, 0.46)),
        (Color::from_rgb(0.16, 0.80, 0.56), Color::from_rgb(0.06, 0.54, 0.42)),
    ];
    let (grad_top, grad_bottom) = palettes[hash % palettes.len()];
    AppIconSource::Fallback {
        lucide: "box",
        grad_top,
        grad_bottom,
    }
}

/// Track launched Linux app process groups so we can freeze them on display sleep
/// (0% background CPU from Firefox/Electron/GTK apps) and thaw them instantly on wake!
static LAUNCHED_PGIDS: std::sync::OnceLock<std::sync::Mutex<Vec<u32>>> = std::sync::OnceLock::new();

/// Apps whose process exited with an error soon after launch (consumed by the launch screen)
static LAUNCH_FAILURES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// True (once) if `app_id`'s last launch failed: its process exited non-zero / by a signal
/// within 30 s. A clean exit 0 isn't a failure (single-instance apps hand off and exit).
pub fn take_launch_failure(app_id: &str) -> bool {
    let Ok(mut v) = LAUNCH_FAILURES.lock() else { return false };
    let before = v.len();
    v.retain(|x| x != app_id);
    v.len() != before
}

fn pgid_store() -> &'static std::sync::Mutex<Vec<u32>> {
    LAUNCHED_PGIDS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn send_signal_to_group(sig: &str, pgid: u32) -> bool {
    Command::new("kill")
        .args([sig, &format!("-{pgid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Freeze all launched Linux app process groups (SIGSTOP) for deep-sleep battery savings.
pub fn freeze_linux_apps() -> usize {
    let Ok(mut pgids) = pgid_store().lock() else {
        return 0;
    };
    pgids.retain(|&pgid| Path::new(&format!("/proc/{pgid}")).exists());
    let mut count = 0;
    for &pgid in pgids.iter() {
        if send_signal_to_group("-STOP", pgid) {
            count += 1;
        }
    }
    log::info!("Sleep freezer: froze {count} Linux app process group(s)");
    count
}

/// Thaw all launched Linux app process groups (SIGCONT) for instant 0ms resume on wake.
pub fn thaw_linux_apps() -> usize {
    let Ok(mut pgids) = pgid_store().lock() else {
        return 0;
    };
    pgids.retain(|&pgid| Path::new(&format!("/proc/{pgid}")).exists());
    let mut count = 0;
    for &pgid in pgids.iter() {
        if send_signal_to_group("-CONT", pgid) {
            count += 1;
        }
    }
    if count > 0 {
        log::info!("Sleep freezer: thawed {count} Linux app process group(s)");
    }
    count
}

/// GNOME / GTK window buttons for the apps that follow them (GTK, Qt): none on the phone (an app
/// there is left with the gesture), minimize / maximize / close while a desktop session runs
/// (desktop mode: `desktop_launch` sees its FIFO come and go)
pub const BUTTONS_PHONE: &str = ":";
pub const BUTTONS_DESKTOP: &str = "appmenu:minimize,maximize,close";

pub fn hide_app_window_buttons() {
    set_app_window_buttons(BUTTONS_PHONE);
}

pub fn set_app_window_buttons(layout: &'static str) {
    crate::portal::set_button_layout(layout);
    std::thread::Builder::new()
        .name("app-window-buttons".into())
        .spawn(move || {
            let _ = Command::new("gsettings")
                .args(["set", "org.gnome.desktop.wm.preferences", "button-layout", layout])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let home = crate::paths::home().to_string_lossy().into_owned();
            for v in ["gtk-3.0", "gtk-4.0"] {
                let dir = std::path::Path::new(&home).join(".config").join(v);
                let path = dir.join("settings.ini");
                let old = std::fs::read_to_string(&path).unwrap_or_default();
                if let Some(new) = with_decoration_layout(&old, layout) {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::fs::write(&path, new);
                }
            }
        })
        .ok();
}

/// settings.ini text with `gtk-decoration-layout=:` under [Settings] (None: already so)
fn with_decoration_layout(ini: &str, layout: &str) -> Option<String> {
    let line = format!("gtk-decoration-layout={layout}");
    let line = line.as_str();
    let mut out = Vec::new();
    let mut in_settings = false;
    let mut done = false;
    for l in ini.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            if in_settings && !done {
                out.push(line.to_owned());
                done = true;
            }
            in_settings = t.eq_ignore_ascii_case("[settings]");
        } else if in_settings && t.split('=').next().map(str::trim) == Some("gtk-decoration-layout") {
            if t.replace(' ', "") == line {
                return None;
            }
            if !done {
                out.push(line.to_owned());
                done = true;
            }
            continue;
        }
        out.push(l.to_owned());
    }
    if !done {
        if !in_settings {
            out.push("[Settings]".to_owned());
        }
        out.push(line.to_owned());
    }
    Some(out.join("\n") + "\n")
}

#[cfg(test)]
mod exec_program_tests {
    use super::exec_program;
    #[test]
    fn skips_env_variables_and_the_app_launcher() {
        assert_eq!(exec_program("/usr/local/bin/enzim-files %U"), "/usr/local/bin/enzim-files");
        assert_eq!(exec_program("env FOO=1 /usr/bin/pavucontrol %U"), "/usr/bin/pavucontrol");
        assert_eq!(
            exec_program("/usr/local/bin/enzimos-app-launch /usr/local/bin/enzim-photos %f"),
            "/usr/local/bin/enzim-photos"
        );
        assert_eq!(exec_program("/usr/local/bin/enzim-browser-launch"), "/usr/local/bin/enzim-browser-launch");
        assert_eq!(exec_program(""), "");
    }
}

#[cfg(test)]
mod decoration_layout_tests {
    fn f(ini: &str) -> Option<String> {
        super::with_decoration_layout(ini, super::BUTTONS_PHONE)
    }
    #[test]
    fn adds_and_replaces() {
        assert_eq!(f("").unwrap(), "[Settings]\ngtk-decoration-layout=:\n");
        assert_eq!(f("[Settings]\na=1\n").unwrap(), "[Settings]\na=1\ngtk-decoration-layout=:\n");
        assert_eq!(
            f("[Settings]\ngtk-decoration-layout=menu:close\n[X]\nb=2").unwrap(),
            "[Settings]\ngtk-decoration-layout=:\n[X]\nb=2\n"
        );
        assert!(f("[Settings]\ngtk-decoration-layout = :\n").is_none());
        assert_eq!(f("[X]\nb=2\n").unwrap(), "[X]\nb=2\n[Settings]\ngtk-decoration-layout=:\n");
        assert_eq!(
            super::with_decoration_layout("[Settings]\ngtk-decoration-layout=:\n", super::BUTTONS_DESKTOP).unwrap(),
            "[Settings]\ngtk-decoration-layout=appmenu:minimize,maximize,close\n"
        );
    }
}

/// The next launches are for the desktop (desktop mode's menus): Qt apps draw their own title bar
/// there. (enzUI apps follow their window by themselves: layout and theme switch between the phone's
/// and the desktop's as the window moves, so they are phone apps wherever they start.)
pub static FOR_DESKTOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Launch a `.desktop` application cleanly with Wayland + Turnip Vulkan environment.
pub fn launch_desktop_app(app: &DesktopApp) {
    use std::os::unix::process::CommandExt;
    if app.exec.is_empty() {
        return;
    }
    // Strip standard freedesktop field codes (%u, %U, %f, %F, %i, %c, %k, etc.)
    let cleaned: Vec<String> = shell_split(&app.exec)
        .into_iter()
        .filter(|tok| !(tok.len() == 2 && tok.starts_with('%')))
        .collect();
    let Some((prog, args)) = cleaned.split_first() else {
        return;
    };

    // Flatpak apps run as the ordinary user, from its installation (Store installs there), through
    // the apps' launcher (its environment, and the right to use the setuid bubblewrap)
    let flatpak = Path::new(prog).file_name().is_some_and(|n| n == "flatpak");
    let demo = crate::notifications::demo_mode();
    // Store manages the user's Flatpak installation: demo mode leaves it as the user too
    let store = args.first().is_some_and(|a| Path::new(a).file_name().is_some_and(|n| n == "enzim-store"));
    let mut cmd = if flatpak {
        let mut c = Command::new("/usr/local/bin/enzimos-app-launch");
        c.arg(prog);
        c
    } else {
        Command::new(prog)
    };
    // Demo mode: a Flatpak app (and Store) still runs as the user (the scratch home below would run
    // it as root, which has no Flatpak apps); its data, state and cache are a scratch folder in its
    // own (`demo`, removed with demo mode), and Mail's demo inbox is passed into the sandbox
    match args.split_first() {
        Some((run, rest)) if flatpak && demo && run == "run" => {
            cmd.arg(run).arg("--env=MAIL_APP_DEMO=1");
            let command = rest.iter().find_map(|a| a.strip_prefix("--command="));
            match (command, rest.iter().position(|a| !a.starts_with('-'))) {
                // Flatpak sets XDG_*_HOME itself, over --env: the app starts through env
                (Some(command), Some(at)) => {
                    let id = &rest[at];
                    let demo = format!("{}/.var/app/{id}/demo", crate::paths::APPS_HOME);
                    cmd.args(rest[..at].iter().filter(|a| !a.starts_with("--command=")))
                        .arg("--command=env")
                        .arg(id);
                    for (var, dir) in [("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache")] {
                        cmd.arg(format!("{var}={demo}/{dir}"));
                    }
                    cmd.arg(command).args(&rest[at + 1..]);
                }
                _ => {
                    cmd.args(rest);
                }
            }
        }
        _ => {
            cmd.args(args);
        }
    }
    cmd
        .env("MOZ_ENABLE_WAYLAND", "1")
        .env("GSK_RENDERER", "vulkan")
        .env("QT_QPA_PLATFORM", "wayland")
        // Qt apps take light/dark (and file dialogs) from the Settings portal like GTK apps
        .env("QT_QPA_PLATFORMTHEME", "xdgdesktopportal")
        // Qt text fields raise the on-screen keyboard through text-input-v3 like GTK / Firefox
        .env("QT_IM_MODULE", "wayland")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    // enzUI apps: a phone app (bottom navigation, pages with back, the phone's theme) in a phone
    // window, a desktop one in a wide desktop window (enzUI fork: `is_phone()`), live
    cmd.env("ENZ_FORM_FACTOR", "phone");
    cmd.env("ENZ_COLOR_SCHEME", crate::portal::color_scheme());
    // Demo mode (screen recordings): apps keep their config (the theme) but start from a scratch
    // data / state / cache (~/.cache/enzimos-demo), so nothing cached from the real phone shows (and nothing real is
    // overwritten); calls, texts and contacts come made up from the compositor
    if demo && !flatpak && !store {
        let demo = crate::paths::in_home(".cache/enzimos-demo").to_string_lossy().into_owned();
        for (var, dir) in [("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache")] {
            // (under HOME, private: a browser refuses a profile in world-writable /tmp)
            let path = format!("{demo}/{dir}");
            let _ = std::fs::create_dir_all(&path);
            use std::os::unix::fs::PermissionsExt;
            for d in [demo.as_str(), path.as_str()] {
                let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
            }
            cmd.env(var, path);
        }
        // a demo home (sample photos and documents, demo.sh): Files / Photos show no real files;
        // config stays the real one (the theme)
        cmd.env("XDG_CONFIG_HOME", crate::paths::in_home(".config"));
        cmd.env("HOME", format!("{demo}/home"));
        // Mail's own demo inbox (kept in memory, nothing written)
        cmd.env("MAIL_APP_DEMO", "1");
    }
    // No Qt-drawn title bar / window buttons on the phone (apps are full screen, closed by gesture)
    if !FOR_DESKTOP.load(std::sync::atomic::Ordering::Relaxed) {
        cmd.env("QT_WAYLAND_DISABLE_WINDOWDECORATION", "1");
    }

    match cmd.spawn() {
        Ok(mut child) => {
            let pid = child.id();
            if let Ok(mut pgids) = pgid_store().lock() {
                pgids.push(pid);
            }
            // Reap the app when it exits so hibernated/closed apps never linger as zombies
            let app_id = app.id.clone();
            let t0 = std::time::Instant::now();
            std::thread::Builder::new()
                .name(format!("reap-{pid}"))
                .spawn(move || {
                    if let Ok(status) = child.wait() {
                        if !status.success() && t0.elapsed() < std::time::Duration::from_secs(30) {
                            log::warn!("{app_id} exited early ({status})");
                            if let Ok(mut v) = LAUNCH_FAILURES.lock() {
                                v.push(app_id);
                            }
                        }
                    }
                })
                .ok();
        }
        Err(e) => {
            log::error!("Failed to launch {} ({}): {}", app.name, prog, e);
        }
    }
}

fn shell_split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    for ch in s.chars() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}


#[cfg(test)]
mod android_entry_tests {
    use super::*;

    #[test]
    fn a_moved_launcher_entry_is_followed() {
        let mut cfg = ShellConfig::default();
        cfg.android_apps = vec![("org.x/org.x.Old".into(), "Disguise".into()), ("org.y/.Gone".into(), "Y".into())];
        cfg.dock_ids = vec!["android:org.x/org.x.Old".into()];
        let now = [("org.x/org.x.Main".to_owned(), "X".to_owned())];
        assert!(follow_android_entries(&mut cfg, &now));
        assert_eq!(cfg.android_apps[0], now[0]);
        assert_eq!(cfg.android_apps[1].1, "Y");
        assert_eq!(cfg.dock_ids, ["android:org.x/org.x.Main"]);
        assert!(!follow_android_entries(&mut cfg, &now));
    }

    #[test]
    fn only_a_clashing_android_app_is_marked() {
        let mut linux = android_app("a.b/.C", "Calculator");
        linux.id = "calculator.desktop".to_owned();
        let mut apps = vec![linux, android_app("com.x/.Main", "calculator"), android_app("com.y/.Main", "Maps")];
        mark_android_namesakes(&mut apps);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Calculator", "calculator (Android)", "Maps"]);
    }
}
