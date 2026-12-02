//! Liquid glass tuning: panel material, effects, clock glass

use super::*;

impl PhoneShell {
    /// Liquid glass tuning (Settings → Appearance)
    pub(crate) fn update_glass(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::SetGlassTuning(field, v) => {
                    let Some(style) = self.panel_material() else { return Task::none() };
                    let t = self.glass_tokens(style);
                    let mut g = self.config.glass_tuning.unwrap_or(desktop_apps::GlassTuning {
                        blur: t.blur_sigma,
                        refraction: t.refraction,
                        depth: t.optical_depth,
                        bevel: t.bevel_width,
                        dispersion: t.dispersion,
                        tint: t.tint_opacity,
                    });
                    match field {
                        GlassField::Refraction => g.refraction = v.clamp(0.0, 2.0),
                        GlassField::Depth => g.depth = v.clamp(0.0, 96.0),
                        GlassField::Bevel => g.bevel = v.clamp(0.0, 80.0),
                        GlassField::Dispersion => g.dispersion = v.clamp(0.0, 0.5),
                        GlassField::Blur => g.blur = v.clamp(0.0, 24.0),
                        GlassField::Tint => g.tint = v.clamp(0.0, 0.95),
                    }
                    self.config.glass_tuning = Some(g);
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::SetPanelFx(field, v) => {
                    let mut fx = self.panel_fx();
                    match field {
                        PanelField::Blur => fx.blur = v.clamp(0.0, 1.0),
                        PanelField::Tint => fx.tint = v.clamp(0.0, 0.95),
                        PanelField::Refraction => fx.refraction = v.clamp(0.0, 2.0),
                        PanelField::Edge => fx.edge = v.clamp(0.0, 60.0),
                        PanelField::Dispersion => fx.dispersion = v.clamp(0.0, 0.5),
                        PanelField::Depth => fx.depth = v.clamp(0.0, 120.0),
                    }
                    self.config.panel_glass_fx = Some(fx);
                    desktop_apps::save_config(&self.config);
                    self.push_glass_to_compositor();
                    Task::none()
                }
                Message::SetGlassOption(opt, on) => {
                    match opt {
                        GlassOpt::Master => self.config.liquid_glass = on,
                        GlassOpt::Clock => self.config.glass_clock = on,
                        GlassOpt::LockButtons => self.config.glass_lock_buttons = on,
                        GlassOpt::ControlCenter => self.config.glass_cc = on,
                    }
                    desktop_apps::save_config(&self.config);
                    self.push_glass_to_compositor();
                    Task::none()
                }
                Message::SetGlassClockOpacity(v) => {
                    self.config.glass_clock_opacity = v.clamp(0.0, 1.0);
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::ResetPanelFx => {
                    self.config.panel_glass_fx = None;
                    desktop_apps::save_config(&self.config);
                    self.push_glass_to_compositor();
                    Task::none()
                }
                Message::ResetGlassTuning => {
                    self.config.glass_tuning = None;
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}
