//! Settings → Apps → Default apps: which Linux app opens web links, mail, folders, pictures,
//! videos, music, PDFs and text. The choice goes into `mimeapps.list` (`[Default Applications]`)
//! of both the shell's user and the apps' user (enzimos), so the shell's hand-overs and the apps'
//! own `xdg-open` agree.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// (key, title, icon, the types it covers; the first decides what's shown as current)
pub(crate) const CATEGORIES: &[(&str, &str, &str, &[&str])] = &[
    ("browser", "Web browser", "globe", &["x-scheme-handler/http", "x-scheme-handler/https", "text/html", "application/xhtml+xml"]),
    ("mail", "Mail", "mail", &["x-scheme-handler/mailto"]),
    ("files", "Folders", "folder", &["inode/directory"]),
    ("images", "Pictures", "image", &["image/jpeg", "image/png", "image/gif", "image/webp", "image/heic", "image/avif", "image/bmp", "image/tiff"]),
    ("videos", "Videos", "film", &["video/mp4", "video/webm", "video/x-matroska", "video/quicktime", "video/x-msvideo", "video/mpeg"]),
    ("music", "Music", "music", &["audio/mpeg", "audio/flac", "audio/ogg", "audio/x-wav", "audio/aac", "audio/mp4", "audio/opus"]),
    ("pdf", "PDF documents", "file-text", &["application/pdf"]),
    ("text", "Text files", "file-pen-line", &["text/plain", "text/markdown"]),
];

/// An app that can open a category: desktop id and name
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub id: String,
    pub name: String,
}

fn app_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for home in [crate::paths::home(), PathBuf::from(crate::paths::APPS_HOME)] {
        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));
    dirs
}

/// Every visible desktop entry's (name, MimeType list) by desktop id (the first dir wins)
pub(crate) fn entries() -> BTreeMap<String, (String, Vec<String>)> {
    let mut out = BTreeMap::new();
    for dir in app_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
            if out.contains_key(&id) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let (mut name, mut mimes, mut hidden, mut in_entry) = (String::new(), Vec::new(), false, false);
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_entry = line == "[Desktop Entry]";
                    continue;
                }
                if !in_entry {
                    continue;
                }
                if let Some(v) = line.strip_prefix("Name=") {
                    name = v.to_owned();
                } else if let Some(v) = line.strip_prefix("MimeType=") {
                    mimes = v.split(';').filter(|m| !m.is_empty()).map(str::to_owned).collect();
                } else if line == "NoDisplay=true" || line == "Hidden=true" {
                    hidden = true;
                }
            }
            if !hidden && !name.is_empty() && !mimes.is_empty() {
                out.insert(id, (name, mimes));
            }
        }
    }
    out
}

/// The apps that open a category (any of its types), by name
pub(crate) fn candidates(key: &str) -> Vec<Candidate> {
    let Some((_, _, _, types)) = CATEGORIES.iter().find(|c| c.0 == key) else { return Vec::new() };
    let mut out: Vec<Candidate> = entries()
        .into_iter()
        .filter(|(_, (_, mimes))| mimes.iter().any(|m| types.contains(&m.as_str())))
        .map(|(id, (name, _))| Candidate { id, name })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn mimeapps(home: &Path) -> PathBuf {
    home.join(".config/mimeapps.list")
}

/// `XDG_DATA_DIRS` including Flatpak's exported `.desktop` entries so `xdg-mime` sees them
/// even when the shell started outside a login shell.
fn xdg_data_dirs() -> String {
    let base = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut parts: Vec<String> = Vec::new();
    for extra in [
        format!("{}/.local/share/flatpak/exports/share", crate::paths::APPS_HOME),
        "/var/lib/flatpak/exports/share".to_owned(),
    ] {
        if !base.split(':').any(|p| p == extra) {
            parts.push(extra);
        }
    }
    parts.push(base);
    parts.join(":")
}

fn user_default(homes: &[&Path], mime: &str) -> Option<String> {
    homes.iter().find_map(|home| {
        std::fs::read_to_string(mimeapps(home))
            .ok()
            .and_then(|t| defaults_in(&t).get(mime).cloned())
    })
}

/// The current default for a category (the user's choice of its first type), if any
pub(crate) fn current(key: &str) -> Option<String> {
    let (_, _, _, types) = CATEGORIES.iter().find(|c| c.0 == key)?;
    let shell_home = crate::paths::home();
    let apps_home = PathBuf::from(crate::paths::APPS_HOME);
    let own = user_default(&[&apps_home, &shell_home], types[0]);
    // (no choice of the user's: the system's, as xdg-open resolves it)
    own.or_else(|| {
        let out = std::process::Command::new("xdg-mime")
            .args(["query", "default", types[0]])
            .env("XDG_DATA_DIRS", xdg_data_dirs())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!id.is_empty() && !id.contains(char::is_whitespace)).then_some(id)
    })
}

/// `[Default Applications]` of a mimeapps.list: type → first desktop id
fn defaults_in(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut in_defaults = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_defaults = line == "[Default Applications]";
            continue;
        }
        if in_defaults && let Some((k, v)) = line.split_once('=') {
            if let Some(first) = v.split(';').find(|s| !s.is_empty()) {
                out.insert(k.trim().to_owned(), first.trim().to_owned());
            }
        }
    }
    out
}

/// `text` with `types` defaulting to `id` in `[Default Applications]` (other sections and lines kept)
fn with_defaults(text: &str, types: &[&str], id: &str) -> String {
    let mut out = Vec::new();
    let mut in_defaults = false;
    let mut seen_section = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_defaults {
                for ty in types {
                    out.push(format!("{ty}={id};"));
                }
            }
            in_defaults = t == "[Default Applications]";
            seen_section |= in_defaults;
            out.push(line.to_owned());
            continue;
        }
        if in_defaults && t.split_once('=').is_some_and(|(k, _)| types.contains(&k.trim())) {
            continue;
        }
        out.push(line.to_owned());
    }
    if in_defaults {
        for ty in types {
            out.push(format!("{ty}={id};"));
        }
    }
    if !seen_section {
        out.push("[Default Applications]".to_owned());
        for ty in types {
            out.push(format!("{ty}={id};"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Make `id` the default for a category, for the shell's user and the apps' user
pub(crate) fn set(key: &str, id: &str) -> Result<(), String> {
    let (_, _, _, types) = CATEGORIES.iter().find(|c| c.0 == key).ok_or("no such category")?;
    if !entries().contains_key(id) {
        return Err("no such app".into());
    }
    for home in [crate::paths::home(), PathBuf::from(crate::paths::APPS_HOME)] {
        if !home.is_dir() {
            continue;
        }
        let path = mimeapps(&home);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = with_defaults(&old, types, id);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("list.new");
        std::fs::write(&tmp, new).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        // the apps' user owns its own file
        if home == Path::new(crate::paths::APPS_HOME) {
            let _ = std::process::Command::new("chown").args(["enzimos:enzimos", &path.to_string_lossy()]).status();
            if let Some(dir) = path.parent() {
                let _ = std::process::Command::new("chown").args(["enzimos:enzimos", &dir.to_string_lossy()]).status();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_only_its_types() {
        let before = "[Added Associations]\nimage/png=a.desktop;\n\n[Default Applications]\ntext/plain=old.desktop;\nimage/png=old.desktop;\n";
        let after = with_defaults(before, &["image/png", "image/jpeg"], "new.desktop");
        let d = defaults_in(&after);
        assert_eq!(d["image/png"], "new.desktop");
        assert_eq!(d["image/jpeg"], "new.desktop");
        assert_eq!(d["text/plain"], "old.desktop");
        assert!(after.contains("[Added Associations]\nimage/png=a.desktop;"));
        let fresh = with_defaults("", &["text/plain"], "t.desktop");
        assert_eq!(defaults_in(&fresh)["text/plain"], "t.desktop");
    }

    #[test]
    fn xdg_data_dirs_includes_flatpak_exports() {
        let dirs = xdg_data_dirs();
        let parts: Vec<&str> = dirs.split(':').collect();
        assert!(parts.contains(&"/home/enzimos/.local/share/flatpak/exports/share"));
        assert!(parts.contains(&"/var/lib/flatpak/exports/share"));
    }

    #[test]
    fn user_default_prefers_apps_home_choice() {
        let dir = std::env::temp_dir().join(format!("enz_def_{}", std::process::id()));
        let a = dir.join("apps");
        let s = dir.join("shell");
        let _ = std::fs::create_dir_all(a.join(".config"));
        let _ = std::fs::create_dir_all(s.join(".config"));
        std::fs::write(a.join(".config/mimeapps.list"), "[Default Applications]\napplication/pdf=custom.desktop;\n").unwrap();
        std::fs::write(s.join(".config/mimeapps.list"), "[Default Applications]\napplication/pdf=other.desktop;\n").unwrap();
        assert_eq!(user_default(&[&a, &s], "application/pdf").as_deref(), Some("custom.desktop"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ── Settings → Apps → Default apps (the UI) ──

use crate::*;
use iced::widget::column;

#[derive(Debug, Clone)]
pub(crate) enum DefaultAppsMsg {
    /// Each category's current default and candidates (read off the UI thread)
    Loaded(Vec<(&'static str, Option<String>, Vec<Candidate>)>),
    /// A category's picker open / closed
    Open(Option<&'static str>),
    /// The open picker's choice
    Pick(String),
}

/// Read the defaults and candidates (off the UI thread)
pub(crate) fn load_task() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(|| CATEGORIES.iter().map(|(k, ..)| (*k, current(k), candidates(k))).collect::<Vec<_>>())
                .await
                .unwrap_or_default()
        },
        |v| Message::DefaultApps(DefaultAppsMsg::Loaded(v)),
    )
}

impl PhoneShell {
    pub(crate) fn update_default_apps(&mut self, m: DefaultAppsMsg) -> Task<Message> {
        match m {
            DefaultAppsMsg::Loaded(v) => {
                self.default_apps = v;
                Task::none()
            }
            DefaultAppsMsg::Open(k) => {
                self.default_app_picker = k;
                Task::none()
            }
            DefaultAppsMsg::Pick(id) => {
                let Some(key) = self.default_app_picker.take() else { return Task::none() };
                if let Err(e) = set(key, &id) {
                    self.status_toast = Some(format!("Couldn't set it: {e}"));
                }
                load_task()
            }
        }
    }

    fn default_app_name(&self, key: &str) -> String {
        let Some((_, cur, cands)) = self.default_apps.iter().find(|(k, ..)| *k == key) else { return "…".into() };
        match cur {
            Some(id) => cands.iter().find(|c| &c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| id.trim_end_matches(".desktop").to_owned()),
            None if cands.is_empty() => "No registered handler".into(),
            None => "Not set".into(),
        }
    }

    /// The Default apps group (Settings → Apps)
    pub(crate) fn default_apps_rows(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        let mut col = column![].spacing(2);
        for (i, (key, title, icon, _)) in CATEGORIES.iter().enumerate() {
            if i > 0 {
                col = col.push(self.st_divider());
            }
            col = col.push(
                enz_preferences_row(*title)
                    .subtitle(self.default_app_name(key))
                    .icon(*icon)
                    .tokens(toks)
                    .action("", Message::DefaultApps(DefaultAppsMsg::Open(Some(key))))
                    .into_element(),
            );
        }
        enz_preferences_group(col).bordered(true).into_element()
    }

    /// A category's picker: the apps that open it, the current one checked
    pub(crate) fn view_default_app_picker(&self, key: &'static str) -> Element<'_, Message> {
        let p = self.palette();
        let (cur, cands) = self
            .default_apps
            .iter()
            .find(|(k, ..)| *k == key)
            .map(|(_, c, v)| (c.clone(), v.clone()))
            .unwrap_or_default();
        let mut list = column![].spacing(2);
        for (i, c) in cands.iter().enumerate() {
            if i > 0 {
                list = list.push(self.st_divider());
            }
            let on = cur.as_deref() == Some(c.id.as_str());
            let pressed = p.overlay_pressed();
            list = list.push(
                button(
                    row![
                        text(c.name.clone()).size(enzui_theme::text_scale::ui_px(14.5)).color(p.text).width(Length::Fill),
                        if on { enz_icon("check").size(16.0).tint(p.accent).into_element() } else { Space::new().into() },
                    ]
                    .align_y(Alignment::Center),
                )
                .on_press(Message::DefaultApps(DefaultAppsMsg::Pick(c.id.clone())))
                .padding([12, 14])
                .width(Length::Fill)
                .style(move |_, st| button::Style {
                    background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                    border: Border { radius: 10.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }
        let body: Element<'_, Message> = if cands.is_empty() {
            self.st_note("No app has registered to open this type.")
        } else {
            enz_preferences_group(list).bordered(true).into_element()
        };
        column![self.st_section("Opens with"), body]
        .spacing(8)
        .into()
    }
}
