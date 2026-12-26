//! Colour scheme and the chrome's ink, glass and panel tints

use super::*;

impl PhoneShell {
    pub(crate) fn current_scheme(&self) -> theme_palette::Scheme {
        theme_palette::Scheme::from_id_str(&self.config.theme_scheme).unwrap_or_default()
    }

    pub(crate) fn apply_scheme(&mut self, sc: theme_palette::Scheme) -> Task<Message> {
        self.config.theme_scheme = sc.to_id_string();
        desktop_apps::save_config(&self.config);
        if let Err(e) = theme::apply_scheme(sc) {
            self.status_toast = Some(e);
        }
        Task::none()
    }

    /// Ink for the transparent status & nav bars: follows what is *behind* them (iOS):
    /// the wallpaper on Home / Lock / over apps, the theme inside full-screen shell views.
    pub(crate) fn chrome_ink(&self) -> (Color, Color) {
        self.chrome_ink_at(true)
    }

    /// Ink for the status bar (`top`) or the nav bar: dark on light backgrounds
    pub(crate) fn chrome_ink_at(&self, top: bool) -> (Color, Color) {
        let p = self.palette();
        let shell_view = self.builtin_view != BuiltinView::None && !self.locked;
        let over_panel = self.shade_visible || self.drawer_visible || self.home_sheet.is_some();
        let app_edge = self
            .app_bars
            .filter(|_| !self.locked && !self.switcher_visible)
            .map(|(t, b)| if top { t } else { b });
        let framed = self.home_frame().filter(|_| over_panel || (app_edge.is_none() && !shell_view));
        let light_bg = if self.alarm_ringing.is_some() && !over_panel {
            // the ringing screen is always deep blue / violet
            false
        } else if let Some(f) = framed.filter(|_| !self.locked) {
            // a style's frame round Home and its panels
            f.light
        } else if shell_view || over_panel {
            !self.is_dark()
        } else if let Some(light) = app_edge {
            light
        } else {
            wallpapers::wallpaper_spec(self.config.wallpaper_id).light_top
        };
        if light_bg {
            (Color::from_rgb(0.06, 0.06, 0.08), Color::from_rgba(0.06, 0.06, 0.08, 0.62))
        } else {
            let _ = p;
            (Color::WHITE, Color::from_rgba(1.0, 1.0, 1.0, 0.70))
        }
    }

    /// Control Center modules in the clear-glass style (iOS 26 Liquid Glass)
    pub(crate) fn cc_glass(&self) -> bool {
        self.glass_on() && self.config.glass_cc
    }

    /// A clear-glass module face: a light sheen falling from the top, a white rim; tinted with
    /// `active` when on. (background, border)
    pub(crate) fn cc_glass_face(&self, active: Option<Color>, pressed: bool, radius: f32) -> (Background, Border) {
        let dark = self.is_dark();
        let lift = if pressed { 0.10 } else { 0.0 };
        let (top, bottom, rim) = match active {
            Some(c) => (
                Color { a: 0.98, ..mix(c, Color::WHITE, 0.22) },
                Color { a: 0.92, ..c },
                Color::from_rgba(1.0, 1.0, 1.0, 0.38),
            ),
            None => (
                Color::from_rgba(1.0, 1.0, 1.0, if dark { 0.17 } else { 0.58 } + lift),
                Color::from_rgba(1.0, 1.0, 1.0, if dark { 0.07 } else { 0.36 } + lift),
                Color::from_rgba(1.0, 1.0, 1.0, if dark { 0.24 } else { 0.70 }),
            ),
        };
        (
            Background::Gradient(Gradient::Linear(
                Linear::new(Radians(std::f32::consts::PI)).add_stop(0.0, top).add_stop(1.0, bottom),
            )),
            Border { color: rim, width: 1.0, radius: radius.into() },
        )
    }

    /// Fill for Control Center modules: translucent per glass material (opaque when Solid)
    pub(crate) fn cc_fill(&self) -> Color {
        let p = self.palette();
        // On a frame there is no glass: a step away from the frame's own colour
        if let Some(f) = self.home_frame().filter(|f| theme_palette::contrast_ratio(f.color, p.text) >= 4.5) {
            return if f.light { mix(f.color, Color::WHITE, 0.55) } else { mix(f.color, p.text, 0.1) };
        }
        let a = match self.config.panel_glass {
            0 => 1.0,
            2 => 0.38,
            5 => 0.45,
            6 => 0.85,
            _ => 0.62,
        };
        Color { a, ..p.surface }
    }

    /// Background tint for full-screen glass panels (drawer, Control Center) per material
    pub(crate) fn panel_tint(&self) -> Color {
        let p = self.palette();
        let alpha = self.panel_fx().tint;
        // the panels' text is the theme's: a clear material over a wallpaper of the other brightness
        // (dark text on a dark lake) needs enough tint under it to stay readable
        let alpha = if alpha >= 1. {
            1.
        } else if self.is_dark() { (alpha * 0.85).max(0.30) } else { alpha.max(0.50) };
        Color { a: alpha, ..p.background }
    }
}

/// Resolve ink against the actual fill, including accents imported from a
/// different theme than the frame. Use the preferred shade when it passes.
pub(crate) fn legible(fill: Color, preferred: Color) -> Color {
    use theme_palette::contrast_ratio;
    if contrast_ratio(fill, preferred) >= 4.5 {
        preferred
    } else if contrast_ratio(fill, Color::WHITE) > contrast_ratio(fill, Color::BLACK) {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

#[test]
fn ink_survives_light_and_dark_accents() {
    for step in 0..=100 {
        let v = step as f32 / 100.;
        for fill in [Color::from_rgb(v, v, v), Color::from_rgb(v, 0.6, 1.)] {
            assert!(theme_palette::contrast_ratio(fill, legible(fill, Color::WHITE)) >= 4.5);
        }
    }
}
