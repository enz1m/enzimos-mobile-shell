//! Fonts: the bundled faces (all SIL OFL 1.1, `assets/fonts/*-OFL.txt`; variable fonts, so every
//! weight comes from one file), the user's UI font (Settings → Appearance → Font) and Lock Screen
//! clock font (Lock Screen style), and the clock as glyph outlines so it can be filled with liquid
//! glass (`enz_adaptive_glass`) — each digit its own lens.
//!
//! Fredoka ("Rounded") is also the shell's own rounded face: the keypad, Home Screen widgets'
//! numerals (`font`). A face is loaded into iced's font system the first time it is used.

use std::borrow::Cow;
use std::fmt::Write;
use std::sync::{Arc, Mutex, OnceLock};

use enzui_widgets::adaptive_glass::GlassSilhouette;
use iced::advanced::graphics::text::{cosmic_text, font_system};

/// A bundled face
pub struct Face {
    /// Settings key (`ui_font`, `lock_clock_font`)
    pub key: &'static str,
    /// Its name in Settings
    pub label: &'static str,
    /// Its family name in the font database
    pub family: &'static str,
    bytes: &'static [u8],
    /// The Lock Screen clock's size in this face, relative to the default (a condensed face
    /// stands taller, a monospace one runs wider)
    pub clock_scale: f32,
}

/// "Default": the shell's own sans-serif (enzUI's pick of the installed faces), or for the clock
/// the UI font
pub const SYSTEM: &str = "system";
pub const ROUNDED: &str = "rounded";

static FACES: [Face; 8] = [
    Face { key: "inter", label: "Inter", family: "Inter", bytes: include_bytes!("../assets/Inter.ttf"), clock_scale: 1.0 },
    Face { key: "roboto", label: "Roboto", family: "Roboto", bytes: include_bytes!("../assets/Roboto.ttf"), clock_scale: 1.04 },
    Face { key: "plex", label: "Plex", family: "IBM Plex Sans", bytes: include_bytes!("../assets/IBMPlexSans.ttf"), clock_scale: 1.0 },
    Face {
        key: "legible",
        label: "Legible",
        family: "Atkinson Hyperlegible Next",
        bytes: include_bytes!("../assets/AtkinsonHyperlegibleNext.ttf"),
        clock_scale: 0.96,
    },
    Face { key: ROUNDED, label: "Rounded", family: "Fredoka", bytes: include_bytes!("../assets/Fredoka.ttf"), clock_scale: 1.0 },
    Face {
        key: "serif",
        label: "Serif",
        family: "Bodoni Moda",
        bytes: include_bytes!("../assets/BodoniModa.ttf"),
        clock_scale: 1.0,
    },
    Face { key: "condensed", label: "Condensed", family: "Oswald", bytes: include_bytes!("../assets/Oswald.ttf"), clock_scale: 1.2 },
    Face { key: "mono", label: "Mono", family: "JetBrains Mono", bytes: include_bytes!("../assets/JetBrainsMono.ttf"), clock_scale: 0.9 },
];

/// The UI fonts offered, in order (text faces: long labels stay readable in each)
pub const UI_FONTS: [&str; 6] = [SYSTEM, "inter", "roboto", "plex", "legible", ROUNDED];
/// The clock fonts offered, in order
pub const CLOCK_FONTS: [&str; 8] = [SYSTEM, ROUNDED, "inter", "roboto", "serif", "condensed", "mono", "legible"];

pub fn face(key: &str) -> Option<&'static Face> {
    FACES.iter().find(|f| f.key == key)
}

/// Settings name of a font key
pub fn label(key: &str) -> &'static str {
    face(key).map_or("Default", |f| f.label)
}

/// Make `face` known to the font system (once; a repeat is a no-op there)
fn ensure(face: &Face) {
    if let Ok(mut system) = font_system().write() {
        // (a face that fails to load just falls back to the default font)
        let _ = system.load_font(Cow::Borrowed(face.bytes));
    }
}

/// The font for `key` at `weight` ("system" and unknown keys: the UI font)
pub fn family_font(key: &str, weight: iced::font::Weight) -> iced::Font {
    match face(key) {
        Some(f) => {
            ensure(f);
            iced::Font { family: iced::font::Family::Name(f.family), weight, ..Default::default() }
        }
        None => iced::Font { weight, ..iced::Font::DEFAULT },
    }
}

/// The rounded face (keypad, Home Screen widget numerals, glass clock by default)
pub fn font(weight: iced::font::Weight) -> iced::Font {
    family_font(ROUNDED, weight)
}

/// The system's own sans-serif family (what "Default" means for the UI font), as found before
/// any UI font replaced it
fn system_family(system: &mut iced::advanced::graphics::text::FontSystem) -> &'static str {
    static SYSTEM_SANS: OnceLock<String> = OnceLock::new();
    SYSTEM_SANS.get_or_init(|| system.raw().db().family_name(&cosmic_text::Family::SansSerif).to_owned())
}

/// The font for a UI font choice at `weight`: "system" is the system's own face even while
/// another UI font is in use (Settings' preview of "Default")
pub fn ui_choice_font(key: &str, weight: iced::font::Weight) -> iced::Font {
    if face(key).is_some() {
        return family_font(key, weight);
    }
    enzui_widgets::sans_serif_fallback::ensure_sans_serif_fallback();
    match font_system().write() {
        Ok(mut system) => {
            iced::Font { family: iced::font::Family::Name(system_family(&mut system)), weight, ..Default::default() }
        }
        Err(_) => iced::Font { weight, ..iced::Font::DEFAULT },
    }
}

/// Make `key` the shell's UI font: `Font::DEFAULT` (sans-serif) points at it, and all text shapes
/// again on its next layout. "system" goes back to the system's own sans-serif.
pub fn apply_ui_font(key: &str) {
    // enzUI's widgets pick the process's sans-serif once, on their first text: let that happen
    // now, so it is the "Default" and doesn't replace the choice made here later
    enzui_widgets::sans_serif_fallback::ensure_sans_serif_fallback();
    let Ok(mut system) = font_system().write() else { return };
    let original = system_family(&mut system);
    let family = match face(key) {
        Some(f) => {
            if system.load_font(Cow::Borrowed(f.bytes)).is_err() {
                return;
            }
            f.family
        }
        None => original,
    };
    system.set_sans_serif_family(family);
}

struct Outline(String);
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "M{x} {y}");
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "L{x} {y}");
    }
    fn quad_to(&mut self, x: f32, y: f32, x1: f32, y1: f32) {
        let _ = write!(self.0, "Q{x} {y} {x1} {y1}");
    }
    fn curve_to(&mut self, x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        let _ = write!(self.0, "C{x} {y} {x1} {y1} {x2} {y2}");
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

/// SVG path data of `time` in `bytes` at `weight`, 1000 units to the em: digits sit in fixed
/// cells (the shape doesn't change width with the minute). Lines split on '\n' (stacked clock).
/// (paths, width, height)
fn outlines(bytes: &[u8], weight: f32, time: &str) -> Option<(String, f32, f32)> {
    let mut face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let _ = face.set_variation(ttf_parser::Tag::from_bytes(b"wght"), weight);
    let mut cell = 0.0_f32;
    let mut top = 0_i16;
    let mut bottom = 0_i16;
    for c in '0'..='9' {
        let g = face.glyph_index(c)?;
        cell = cell.max(f32::from(face.glyph_hor_advance(g)?));
        let b = face.glyph_bounding_box(g)?;
        top = top.max(b.y_max);
        bottom = bottom.min(b.y_min);
    }
    let scale = 1000.0 / f32::from(face.units_per_em());
    let line = (f32::from(top) - f32::from(bottom)) * scale;
    let lines: Vec<_> = time.lines().collect();
    let mut paths = String::new();
    let mut width = 0.0_f32;
    for (row, text) in lines.iter().enumerate() {
        let mut x = 16.0;
        for c in text.chars() {
            let glyph = face.glyph_index(c)?;
            let advance = f32::from(face.glyph_hor_advance(glyph)?);
            let step = if c.is_ascii_digit() { cell } else { advance };
            let mut outline = Outline(String::new());
            // a space has no outline
            let _ = face.outline_glyph(glyph, &mut outline);
            let offset = x + (step - advance) * scale * 0.5;
            let y = 16.0 + f32::from(top) * scale + row as f32 * (line + 35.0);
            if !outline.0.is_empty() {
                let _ = write!(
                    paths,
                    "<path transform='translate({offset} {y}) scale({scale} -{scale})' d='{}'/>",
                    outline.0
                );
            }
            x += step * scale;
        }
        width = width.max(x + 16.0);
    }
    let height = line * lines.len() as f32 + 35.0 * lines.len().saturating_sub(1) as f32 + 32.0;
    (width.is_finite() && height > 1.0).then_some((paths, width, height))
}

/// The clock numerals: glass silhouette, the same shape as a white SVG, and its size in ems
/// (`width` × `height` at a 1 px font). Cached for the current string, face and weight.
#[derive(Clone)]
pub struct Numerals {
    pub silhouette: Arc<GlassSilhouette>,
    pub svg: iced::widget::svg::Handle,
    pub width: f32,
    pub height: f32,
}

/// `time` as numerals in the bundled face `key` (Rounded for any other key) at `weight`
pub fn numerals(time: &str, key: &str, weight: u16) -> Option<Numerals> {
    static CACHE: Mutex<Option<((String, &'static str, u16), Numerals)>> = Mutex::new(None);
    let face = face(key).or_else(|| face(ROUNDED))?;
    let id = (time.to_owned(), face.key, weight);
    let mut cache = CACHE.lock().ok()?;
    if let Some((cached, n)) = &*cache
        && *cached == id
    {
        return Some(n.clone());
    }
    let (paths, w, h) = outlines(face.bytes, f32::from(weight), time)?;
    let doc = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {w} {h}'><g fill='white'>{paths}</g></svg>"
    );
    let n = Numerals {
        silhouette: Arc::new(GlassSilhouette::from_svg(&doc, w, h).ok()?),
        svg: iced::widget::svg::Handle::from_memory(doc.into_bytes()),
        width: w / 1000.0,
        height: h / 1000.0,
    };
    *cache = Some((id, n.clone()));
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_face_is_bundled_and_cuts_numerals() {
        for key in UI_FONTS.iter().chain(CLOCK_FONTS.iter()) {
            if *key == SYSTEM {
                continue;
            }
            let f = face(key).unwrap_or_else(|| panic!("{key} is offered but not bundled"));
            for weight in [600, 700] {
                let (_, w, h) = outlines(f.bytes, weight as f32, "12:45\n09").expect(key);
                assert!(w > h * 0.5 && h > 1000.0, "{key}: {w}×{h}");
            }
        }
        assert_eq!(label(SYSTEM), "Default");
    }

    #[test]
    fn heavier_weight_cuts_wider_strokes() {
        // the variable faces really vary: the same digits at 700 cover more than at 300
        let f = face(ROUNDED).unwrap();
        let (light, ..) = outlines(f.bytes, 300.0, "8").unwrap();
        let (bold, ..) = outlines(f.bytes, 700.0, "8").unwrap();
        assert_ne!(light, bold);
    }
}
