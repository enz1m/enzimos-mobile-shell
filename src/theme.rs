//! Framework-native theming for the mobile shell.
//!
//! Exactly like the enzimOS desktop, the *look* lives in the shared enzUI theme file
//! (`$XDG_CONFIG_HOME/enzui/theme.toml`, else `~/.config/enzui/theme.toml`), read and
//! live-reloaded through `enzui_core::theme_file::integration::ThemeIntegration`. Every
//! enzUI app on the phone (terminal, …) follows the same file, so changing the
//! accent or mode in mobile Settings re-themes the whole system.
//!
//! Shell-only preferences (glass material, icon size, grid) stay in the shell's own
//! settings JSON (`desktop_apps::ShellConfig`), mirroring the desktop's `settings.json`.

use std::path::PathBuf;

use enzui_core::theme_file::document::{ModePreference, ThemeDocument};
use enzui_core::theme_file::integration::{ThemeEvent, ThemeIntegration};
use enzui_core::theme_file::registry::TokenValue;
use enzui_core::theme_file::{ThemePaths, save_theme_atomic};
use enzui_theme::{EnzTheme, EnzThemeMode, MaterialStyle, Palette};
use iced::{Color, Subscription, Task};

/// The ten enzimOS desktop accent presets (`theme_palette.rs`), same order & names.
pub const ACCENTS: &[(&str, u32)] = &[
    ("Blue", 0x0a84ff),
    ("Indigo", 0x5e5ce6),
    ("Purple", 0xbf5af2),
    ("Pink", 0xff375f),
    ("Red", 0xff453a),
    ("Orange", 0xff9f0a),
    ("Amber", 0xffd60a),
    ("Green", 0x30d158),
    ("Teal", 0x40c8e0),
    ("Slate", 0x8e8e93),
];

/// Corner presets matching the desktop's Sharp / Rounded / Soft (`theme_presets.rs`):
/// radius.xs..xxl values.
pub const CORNERS: &[(&str, [f32; 6])] = &[
    ("Sharp", [1.0, 2.0, 3.0, 4.0, 6.0, 8.0]),
    ("Rounded", [3.0, 5.0, 6.0, 10.0, 12.0, 20.0]),
    ("Soft", [6.0, 9.0, 12.0, 16.0, 22.0, 30.0]),
];

const RADIUS_KEYS: [&str; 6] = [
    "radius.xs", "radius.sm", "radius.md", "radius.lg", "radius.xl", "radius.xxl",
];

/// Panel materials, identical indices to the desktop's `panel_glass` setting
/// (`reveal::PANEL_MATERIALS`).
pub const PANEL_MATERIALS: &[(&str, Option<MaterialStyle>)] = &[
    ("Solid", None),
    ("Glass", Some(MaterialStyle::FlatFrosted)),
    ("Clear", Some(MaterialStyle::Clear)),
    ("Frosted", Some(MaterialStyle::Frosted)),
    ("Regular", Some(MaterialStyle::Regular)),
    ("Lens", Some(MaterialStyle::Lens)),
    ("Subtle", Some(MaterialStyle::Subtle)),
];

/// The panel lens each material starts with (refraction, edge dp, dispersion, whole-surface depth dp)
pub fn material_lens(index: u8) -> (f32, f32, f32, f32) {
    match index {
        0 => (0.0, 0.0, 0.0, 0.0),    // Solid
        1 => (0.6, 24.0, 0.2, 48.0),  // Glass
        2 => (0.8, 28.0, 0.1, 56.0),  // Clear
        3 => (0.5, 24.0, 0.05, 40.0), // Frosted
        4 => (0.7, 24.0, 0.05, 48.0), // Regular
        5 => (1.2, 40.0, 0.2, 80.0),  // Lens
        6 => (0.4, 20.0, 0.0, 32.0),  // Subtle
        _ => (0.6, 24.0, 0.2, 48.0),
    }
}

/// How a glass material translates to the compositor backdrop + the panel tint opacity
/// the shell paints over it. (blur strength 0..1, tint alpha)
pub fn material_params(index: u8) -> (f32, f32) {
    match index {
        0 => (0.0, 0.97), // Solid: no blur, opaque surface
        1 => (1.0, 0.55), // Glass (flat frosted)
        2 => (0.6, 0.18), // Clear: light blur, mostly see-through
        3 => (1.0, 0.70), // Frosted: heavy, milky
        4 => (0.85, 0.48), // Regular
        5 => (0.6, 0.30),  // Lens
        6 => (0.9, 0.82),  // Subtle: barely translucent
        _ => (1.0, 0.55),
    }
}

pub struct MobileTheme {
    integration: ThemeIntegration,
}

impl MobileTheme {
    pub fn boot() -> (Self, Task<ThemeEvent>) {
        let (integration, task) = ThemeIntegration::boot();
        (Self { integration }, task)
    }

    pub fn update(&mut self, event: ThemeEvent) -> Task<ThemeEvent> {
        self.integration.update(event)
    }

    pub fn subscription(&self) -> Subscription<ThemeEvent> {
        self.integration.subscription()
    }

    pub fn theme(&self) -> &EnzTheme {
        self.integration.theme()
    }

    pub fn palette(&self) -> Palette {
        self.integration.theme().palette.clone()
    }

    pub fn is_dark(&self) -> bool {
        self.integration.theme().mode() == EnzThemeMode::Dark
    }

    pub fn iced_theme(&self) -> iced::Theme {
        self.integration.iced_theme()
    }

    /// Force light/dark at runtime (for the "Auto" schedule); `None` follows the file.
    pub fn set_mode_override(&mut self, mode: Option<EnzThemeMode>) -> bool {
        self.integration.set_mode_override(mode)
    }
}

/// The user theme file every enzUI app reads.
pub fn theme_path() -> Option<PathBuf> {
    ThemePaths::from_env().user_path()
}

/// Read-modify-write the user theme file, keeping every key we don't manage (and
/// comments). Refuses to overwrite a file that exists but cannot be parsed.
pub fn edit_theme(f: impl FnOnce(&mut ThemeDocument)) -> Result<(), String> {
    let path = theme_path().ok_or("no user config dir")?;
    let mut doc = match std::fs::read_to_string(&path) {
        Ok(text) => ThemeDocument::parse(&text)
            .map_err(|e| format!("theme file unreadable, not overwriting: {e:?}"))?,
        Err(_) => ThemeDocument::empty(),
    };
    f(&mut doc);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    save_theme_atomic(&path, &doc.to_toml()).map_err(|e| e.to_string())?;
    // the desktop's theme follows the phone's
    crate::desktop_theme::sync();
    Ok(())
}

pub fn read_document() -> Option<ThemeDocument> {
    let text = std::fs::read_to_string(theme_path()?).ok()?;
    ThemeDocument::parse(&text).ok()
}

pub fn current_mode_pref() -> ModePreference {
    read_document()
        .map(|d| d.mode_preference())
        .unwrap_or(ModePreference::System)
}

pub fn set_mode(pref: ModePreference) -> Result<(), String> {
    edit_theme(|doc| match pref {
        ModePreference::System => doc.clear_mode_preference(),
        other => doc.set_mode_preference(other),
    })
}

fn hex(c: u32) -> Color {
    Color::from_rgb8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Write an accent family (accent / hover / pressed / soft / focus ring) for both modes,
/// derived the same way enzui derives a desktop accent (`Palette::with_accent`).
pub fn set_accent(rgb: Option<u32>) -> Result<(), String> {
    const KEYS: [&str; 5] = [
        "palette.accent",
        "palette.accent_hover",
        "palette.accent_pressed",
        "palette.accent_soft",
        "palette.focus_ring",
    ];
    edit_theme(|doc| {
        for (mode, base) in [
            (EnzThemeMode::Dark, Palette::dark()),
            (EnzThemeMode::Light, Palette::light()),
        ] {
            match rgb {
                None => {
                    for k in KEYS {
                        doc.clear(k, mode);
                    }
                }
                Some(c) => {
                    let p = base.with_accent(hex(c));
                    for (k, v) in KEYS.iter().zip([
                        p.accent,
                        p.accent_hover,
                        p.accent_pressed,
                        p.accent_soft,
                        p.focus_ring,
                    ]) {
                        doc.set(k, mode, TokenValue::Color(v));
                    }
                }
            }
        }
    })
}

/// Index into `ACCENTS` of the theme file's accent, if it is one of the presets
pub fn current_accent_index(theme: &EnzTheme) -> Option<usize> {
    let a = theme.palette.accent;
    ACCENTS.iter().position(|(_, c)| {
        let h = hex(*c);
        (h.r - a.r).abs() < 0.01 && (h.g - a.g).abs() < 0.01 && (h.b - a.b).abs() < 0.01
    })
}

pub fn set_corners(index: usize) -> Result<(), String> {
    let Some((_, values)) = CORNERS.get(index) else {
        return Err("bad corner preset".into());
    };
    edit_theme(|doc| {
        for (k, v) in RADIUS_KEYS.iter().zip(values) {
            doc.set(k, EnzThemeMode::Dark, TokenValue::Number(*v));
        }
    })
}

pub fn current_corners_index(theme: &EnzTheme) -> Option<usize> {
    let r = &theme.radius;
    CORNERS.iter().position(|(_, v)| (r.lg - v[3]).abs() < 0.5 && (r.xl - v[4]).abs() < 0.5)
}

/// Text size presets written to `typography.text_scale` (every enzUI app follows it)
pub const TEXT_SCALES: &[(&str, f32)] = &[("Small", 0.9), ("Default", 1.0), ("Large", 1.15), ("Larger", 1.3)];

pub fn set_text_scale(v: f32) -> Result<(), String> {
    edit_theme(|doc| {
        if (v - 1.0).abs() < 0.001 {
            doc.clear("typography.text_scale", EnzThemeMode::Dark);
        } else {
            doc.set("typography.text_scale", EnzThemeMode::Dark, TokenValue::Number(v));
        }
    })
}

pub fn current_text_scale(theme: &EnzTheme) -> f32 {
    theme.typography.text_scale
}

/// Touch-target presets: (name, `sizing.control_scale`, `sizing.min_control_height`,
/// `sizing.min_control_visual_height`). Every enzUI app scales its buttons, fields, tabs, menu and
/// list rows by the factor and lifts them to the minimum height (a finger is ~48 px here); a button
/// lifted that way draws its fill at the visual height, centred in its target (Material: a 40 dp
/// button in a 48 dp target). "Desktop" is the framework's own geometry.
pub const CONTROL_SIZES: &[(&str, f32, f32, f32)] = &[
    ("Desktop", 1.0, 0.0, 0.0),
    ("Compact", 1.1, 40.0, 36.0),
    ("Default", 1.15, 48.0, 40.0),
    ("Large", 1.3, 56.0, 48.0),
];
/// The preset a phone starts with
pub const DEFAULT_CONTROL_SIZE: usize = 2;

pub fn set_control_size(i: usize) -> Result<(), String> {
    let Some((_, scale, min, visual)) = CONTROL_SIZES.get(i).copied() else {
        return Err("bad control size".into());
    };
    edit_theme(|doc| {
        doc.set("sizing.control_scale", EnzThemeMode::Dark, TokenValue::Number(scale));
        doc.set("sizing.min_control_height", EnzThemeMode::Dark, TokenValue::Number(min));
        doc.set("sizing.min_control_visual_height", EnzThemeMode::Dark, TokenValue::Number(visual));
    })
}

/// Apps' bottom navigation bars: a floating glass pill over the page or the solid bar under it
/// (`sizing.bottom_nav_floating`, read by every enzUI app live)
pub fn set_floating_nav(on: bool) -> Result<(), String> {
    edit_theme(|doc| {
        doc.set("sizing.bottom_nav_floating", EnzThemeMode::Dark, TokenValue::Number(if on { 1.0 } else { 0.0 }));
    })
}

pub fn current_control_size(theme: &EnzTheme) -> Option<usize> {
    let s = &theme.sizing;
    CONTROL_SIZES
        .iter()
        .position(|(_, k, m, _)| (s.control_scale - k).abs() < 0.02 && (s.min_control_height - m).abs() < 0.5)
}

/// First start on a phone: the theme has no touch sizing yet (the framework default is the
/// desktop geometry), so write the phone preset once. A later choice, Desktop included, is kept.
pub fn ensure_touch_sizing() {
    // the phone's apps get the floating glass tab bar unless a choice was made (Settings → Theme)
    let has_nav = read_document().is_some_and(|d| d.get("sizing.bottom_nav_floating", EnzThemeMode::Dark).is_some());
    if !has_nav {
        if let Err(e) = set_floating_nav(true) {
            eprintln!("[theme] tab bar: {e}");
        }
    }
    let doc = read_document();
    let has = doc.as_ref().is_some_and(|d| d.get("sizing.min_control_height", EnzThemeMode::Dark).is_some());
    if !has {
        if let Err(e) = set_control_size(DEFAULT_CONTROL_SIZE) {
            eprintln!("[theme] touch sizing: {e}");
        }
        return;
    }
    // themes saved without a visual height get the chosen preset's, once (so buttons don't draw
    // as tall as their touch target)
    let has_visual = doc.as_ref().is_some_and(|d| d.get("sizing.min_control_visual_height", EnzThemeMode::Dark).is_some());
    let num = |path: &str| match doc.as_ref().and_then(|d| d.get(path, EnzThemeMode::Dark)) {
        Some(TokenValue::Number(n)) => Some(*n),
        _ => None,
    };
    let preset = match (num("sizing.control_scale"), num("sizing.min_control_height")) {
        (Some(k), Some(m)) => CONTROL_SIZES.iter().position(|(_, pk, pm, _)| (k - pk).abs() < 0.02 && (m - pm).abs() < 0.5),
        _ => None,
    };
    if !has_visual && let Some(i) = preset {
        if let Err(e) = set_control_size(i) {
            eprintln!("[theme] touch sizing: {e}");
        }
    }
}

/// Write a desktop-style colour scheme (style + seed) as the full 27-token palette family for
/// both modes — the same generator the enzimOS desktop uses (`theme_palette.rs`).
pub fn apply_scheme(scheme: crate::theme_palette::Scheme) -> Result<(), String> {
    use crate::theme_palette::{PATHS, generate};
    edit_theme(|doc| {
        for mode in [EnzThemeMode::Dark, EnzThemeMode::Light] {
            if scheme.is_builtin() {
                for p in PATHS {
                    doc.clear(p, mode);
                }
            } else {
                for (p, c) in generate(scheme, mode).tokens() {
                    doc.set(p, mode, TokenValue::Color(*c));
                }
            }
        }
    })
}

/// Seed colour derived from one of the procedural wallpapers (dominant bloom hue)
pub fn wallpaper_seed(id: usize) -> Color {
    let spec = crate::wallpapers::wallpaper_spec(id);
    let px = |c: Color| -> [u8; 3] {
        [(c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8]
    };
    let pixels = [spec.orb1, spec.orb2, spec.orb3, spec.mid, spec.orb1, spec.orb2].map(px);
    crate::theme_palette::picture_seed(pixels.into_iter().cycle().take(60))
}
