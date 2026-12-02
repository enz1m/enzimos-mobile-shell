//! Home's glass: the material styles and tokens, glass surfaces (and their static-backdrop key while the pages slide), the compositor's panel glass

use super::*;

impl PhoneShell {
    /// enzUI glass material recipe for surfaces on the Home Screen (same window as the
    /// wallpaper): tint + specular rim + top sheen + shadow, per `panel_glass` setting.
    pub(crate) fn material_style(&self, radius: f32) -> container::Style {
        let p = self.palette();
        let dark = self.is_dark();
        let white = |a: f32| Color { a, ..Color::WHITE };
        let surf = |a: f32| Color { a, ..p.surface };
        // (top fill, bottom fill, rim, shadow alpha)
        let (top, bottom, rim, shadow) = match self.config.panel_glass {
            0 => (surf(1.0), surf(1.0), p.border, 0.20),
            1 => (surf(if dark { 0.42 } else { 0.50 }), surf(if dark { 0.34 } else { 0.42 }), white(if dark { 0.14 } else { 0.40 }), 0.10),
            2 => (white(if dark { 0.13 } else { 0.22 }), white(if dark { 0.04 } else { 0.10 }), white(0.34), 0.16),
            3 => (white(if dark { 0.22 } else { 0.62 }), white(if dark { 0.14 } else { 0.50 }), white(0.22), 0.12),
            4 => (surf(0.62), surf(0.52), white(if dark { 0.12 } else { 0.35 }), 0.22),
            5 => (white(if dark { 0.18 } else { 0.30 }), surf(0.16), white(0.42), 0.20),
            _ => (surf(0.86), surf(0.82), white(if dark { 0.08 } else { 0.30 }), 0.14),
        };
        container::Style {
            background: Some(Background::Gradient(Gradient::Linear(
                Linear::new(Radians(std::f32::consts::PI)).add_stop(0.0, top).add_stop(1.0, bottom),
            ))),
            border: Border { color: rim, width: 1.0, radius: radius.into() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, shadow),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        }
    }

    /// A real enzUI liquid-glass surface (sampled backdrop: blur, lens refraction at the
    /// rim, dispersion, edge light) in the chosen material, with the Settings overrides.
    /// "Solid" keeps the opaque recipe.
    /// `width`: Fill for full-width sheets / cards, Shrink to wrap the content.
    pub(crate) fn glass<'a>(&self, content: impl Into<Element<'a, Message>>, radii: [f32; 4], width: Length) -> Element<'a, Message> {
        self.glass_surface(content, radii, width, true)
    }

    /// [`glass`](Self::glass) for content inset from the rounded corners (padded cards, the
    /// dock, the Search pill): not masked to the corner arcs. The mask renders the content in a
    /// layer of its own, a render pass per surface per frame: Home's cards cost ~10 passes a
    /// frame while the pages slide.
    pub(crate) fn glass_unclipped<'a>(&self, content: impl Into<Element<'a, Message>>, radii: [f32; 4], width: Length) -> Element<'a, Message> {
        self.glass_surface(content, radii, width, false)
    }

    pub(crate) fn glass_surface<'a>(&self, content: impl Into<Element<'a, Message>>, radii: [f32; 4], width: Length, clip: bool) -> Element<'a, Message> {
        let Some(style) = self.panel_material() else {
            let st = self.material_style(radii[0]);
            let st = container::Style { border: Border { radius: iced::border::Radius { top_left: radii[0], top_right: radii[1], bottom_right: radii[2], bottom_left: radii[3] }, ..st.border }, ..st };
            return container(content).width(width).style(move |_| st).into();
        };
        enzui_widgets::surface::enz_surface(content)
            .width(width)
            .material(style)
            .material_tokens(self.glass_tokens(style))
            .material_ink(enzui_theme::MaterialInk::Strong)
            .radius_corners(radii)
            .clip(clip)
            .static_backdrop(self.static_glass.get())
            .into_element()
    }

    /// Paint order on a Home page: glass widgets (0), other widgets (1), icons and folders (2)
    pub(crate) fn home_paint_rank(&self, item: &HomeItem) -> u8 {
        match item {
            HomeItem::Widget(w) if w.kind == WidgetKind::Stack => if w.opts.tinted { 1 } else { 0 },
            HomeItem::Widget(w) => match self.widget_look(w.kind, &w.opts) {
                Look::Glass => 0,
                _ => 1,
            },
            _ => 2,
        }
    }

    /// While Home's pages slide or bounce (and nothing else is going on there), the glass on
    /// them sits on the wallpaper alone, which doesn't move: a key that lets the renderer blur
    /// it once per slide instead of every frame (the blur was ~7 ms of a ~16 ms frame). 0 (live
    /// sampling) at rest, so a backdrop seen before the wallpaper loaded is never kept.
    pub(crate) fn home_backdrop_key(&self) -> u64 {
        let sliding = matches!(self.page_drag, Some((_, _, true)))
            || (self.page_pos - self.page_target as f32).abs() > 0.001;
        // the leftmost page in view must start with glass: what is drawn before that glass is
        // baked into the blur (an earlier page's icons would ghost through the cards)
        let first = self.page_pos.floor().clamp(0.0, self.config.home_pages.len().saturating_sub(1) as f32) as usize;
        let glass_first = self
            .config
            .home_pages
            .get(first)
            .is_some_and(|items| items.iter().any(|it| self.home_paint_rank(it) == 0));
        if !sliding
            || !glass_first
            || self.home_edit
            || self.home_sheet.is_some()
            || self.dragging_home_icon.is_some()
            || self.builtin_view != BuiltinView::None
        {
            return 0;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.config.wallpaper_id.hash(&mut h);
        format!("{:?}", self.config.style).hash(&mut h);
        self.is_dark().hash(&mut h);
        self.slide_gen.hash(&mut h);
        h.finish() | 1
    }

    /// A small round clear-glass button face (Lock Screen keys / corner buttons): a lens sized
    /// to the circle, light blur, soft edge light. `d` = diameter.
    pub(crate) fn glass_circle<'a>(&self, content: impl Into<Element<'a, Message>>, d: f32) -> Element<'a, Message> {
        let mut t = MaterialStyle::Clear.tokens();
        t.blur_sigma = 2.5;
        t.refraction = 0.9;
        t.bevel_width = d * 0.32;
        t.optical_depth = d * 0.36;
        t.dispersion = 0.06;
        t.tint_opacity = 0.06;
        t.highlight = 0.18;
        t.contrast_protection = 0.0;
        enzui_widgets::surface::enz_surface(content)
            .material(MaterialStyle::Clear)
            .material_tokens(t)
            .material_ink(enzui_theme::MaterialInk::Strong)
            .radius(d / 2.0)
            .into_element()
    }

    /// Lock Screen buttons / keys in glass
    pub(crate) fn glass_lock_buttons(&self) -> bool {
        self.glass_on() && self.config.glass_lock_buttons
    }

    /// The material's own numbers, with the user's slider overrides applied
    pub(crate) fn glass_tokens(&self, style: MaterialStyle) -> enzui_theme::MaterialTokens {
        let mut t = style.tokens();
        // "Glass" (FlatFrosted): the phone's tuned default, a lens that bends the rim
        // (chosen by the user on the device, 2026-11-22) instead of enzUI's flat blur
        if style == MaterialStyle::FlatFrosted {
            t.blur_sigma = 9.85;
            t.refraction = 0.27;
            t.optical_depth = 96.0;
            t.bevel_width = 19.2;
            t.dispersion = 0.5;
            t.tint_opacity = 0.09;
        }
        if let Some(g) = &self.config.glass_tuning {
            t.blur_sigma = g.blur;
            t.refraction = g.refraction;
            t.optical_depth = g.depth;
            t.bevel_width = g.bevel;
            t.dispersion = g.dispersion;
            t.tint_opacity = g.tint;
        }
        if !self.config.liquid_glass {
            // Liquid glass off: the material keeps its blur and tint, nothing bends light. A
            // lens-only material (Clear: no blur, no tint) would leave nothing to see: unless the
            // user set their own numbers, it starts from a frosted surface instead
            if self.config.glass_tuning.is_none() {
                t.blur_sigma = t.blur_sigma.max(5.5);
                t.tint_opacity = t.tint_opacity.max(0.42);
            }
            t.refraction = 0.0;
            t.optical_depth = 0.0;
            t.bevel_width = 0.0;
            t.dispersion = 0.0;
            t.highlight = 0.0;
        }
        t
    }

    /// Liquid glass is on and the material isn't Solid
    pub(crate) fn glass_on(&self) -> bool {
        self.config.liquid_glass && self.config.panel_glass != 0
    }

    pub(crate) fn panel_material(&self) -> Option<MaterialStyle> {
        theme::PANEL_MATERIALS
            .get(self.config.panel_glass as usize)
            .and_then(|(_, m)| *m)
    }

    /// Tell the compositor how strong the live backdrop blur behind shell panels is
    pub(crate) fn push_glass_to_compositor(&self) {
        let fx = self.panel_fx();
        // Battery Saver: no live backdrop blur (panels keep their tint)
        let blur = if self.config.battery_saver { 0.0 } else { fx.blur };
        let lens = if self.config.liquid_glass { 1.0 } else { 0.0 };
        bridge::send_command(&BridgeCommand::SetGlass {
            blur,
            refraction: fx.refraction * lens,
            edge: fx.edge,
            dispersion: fx.dispersion,
            depth: fx.depth,
        });
    }

    /// Control Center / App Library glass: the user's sliders, else the material's own
    pub(crate) fn panel_fx(&self) -> desktop_apps::PanelGlassFx {
        if let Some(fx) = self.config.panel_glass_fx {
            return fx;
        }
        let (blur, tint) = theme::material_params(self.config.panel_glass);
        let (refraction, edge, dispersion, depth) = theme::material_lens(self.config.panel_glass);
        desktop_apps::PanelGlassFx { blur, tint, refraction, edge, dispersion, depth }
    }
}
