//! Desktop mode: the desktop's own theme. The phone's theme (`~/.config/enzui/theme.toml`) is touch
//! sized (bigger controls, smaller text) and its apps show no window buttons; on a monitor they
//! should look as on a PC. From the phone's theme (its palette, mode and shapes) this writes:
//!
//! * `~/.config/enzui/theme-desktop.toml`: what the phone's apps read while their window is on the
//!   desktop (enzUI fork: `theme_file::DESKTOP_THEME_FILE`), with the default sizing and text scale
//!   and minimize / maximize / close buttons;
//! * the desktop shell's own `theme.toml` (it runs as the chroot's user `alarm`, another home), the
//!   same, so the desktop's bar and panels match the phone's colours.
//!
//! Rewritten whenever the phone's theme changes (`sync`, from the shell's theme edits and at start).

use enzui_core::theme_file::document::ThemeDocument;
use enzui_core::theme_file::registry::TokenValue;
use enzui_core::theme_file::{DESKTOP_THEME_FILE, save_theme_atomic};
use enzui_theme::EnzThemeMode;

/// The desktop session's home (its user `alarm`, uid / gid 1000)
const DESKTOP_HOME_THEME: &str = "/home/alarm/.config/enzui/theme.toml";
const DESKTOP_UID: u32 = 1000;

/// The phone's theme made a desktop one; None if the phone's file can't be read
fn desktop_document() -> Option<ThemeDocument> {
    let path = crate::theme::theme_path()?;
    let mut doc = match std::fs::read_to_string(&path) {
        Ok(text) => ThemeDocument::parse(&text).ok()?,
        Err(_) => ThemeDocument::empty(),
    };
    let mode = EnzThemeMode::Dark;
    // the phone's touch sizing and its text scale go: the built-in desktop defaults instead
    for path in ["sizing.control_scale", "sizing.min_control_height", "sizing.min_control_visual_height", "sizing.bottom_nav_floating", "typography.text_scale"] {
        doc.clear(path, mode);
    }
    doc.set("window.buttons", mode, TokenValue::Enum("all".to_owned()));
    Some(doc)
}

fn write(path: &std::path::Path, text: &str, owner: Option<u32>) {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
        if let Some(uid) = owner {
            let _ = std::os::unix::fs::chown(dir, Some(uid), Some(uid));
        }
    }
    if let Err(e) = save_theme_atomic(path, text) {
        log::warn!("desktop theme: {}: {e}", path.display());
        return;
    }
    if let Some(uid) = owner {
        let _ = std::os::unix::fs::chown(path, Some(uid), Some(uid));
    }
}

/// Bring the desktop's theme files in line with the phone's theme (off the UI thread)
pub fn sync() {
    let _ = std::thread::Builder::new().name("desktop-theme".into()).spawn(|| {
        let Some(doc) = desktop_document() else { return };
        let text = format!(
            "# The desktop's theme in desktop mode, made by the phone shell from the phone's theme\n\
             # (desktop sizing, window buttons): edits here are replaced; change the phone's theme.\n{}",
            doc.to_toml()
        );
        if let Some(dir) = crate::theme::theme_path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            write(&dir.join(DESKTOP_THEME_FILE), &text, None);
        }
        // only where the desktop session's home exists (desktop mode installed)
        if std::path::Path::new("/home/alarm").is_dir() {
            write(std::path::Path::new(DESKTOP_HOME_THEME), &text, Some(DESKTOP_UID));
        }
    });
}
