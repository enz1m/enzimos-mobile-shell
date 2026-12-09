//! Settings → Appearance & Home Screen.
//!
//! Theme options (mode / accent / corners) are written to the shared enzUI theme file, so
//! they apply to every enzUI app; shell options (glass material, icon size, grid) go to the
//! shell settings JSON. Mirrors the enzimOS desktop's Appearance panel.

use super::*;
use crate::home::{WidgetInstance, WidgetKind, WidgetOptions, WidgetSize};
use enzui_core::theme_file::document::ModePreference;
use iced::widget::{Space, button, column, container, row, stack};

impl PhoneShell {
    /// Settings → Appearance & Home: a short index of its sub-pages, each one subject you set and
    /// see together (a setting that matters in two places is shown in both)
    pub(crate) fn view_appearance_body(&self) -> Element<'_, Message> {
        use crate::settings_apps::*;
        let go = |pg: SettingsPage| Message::OpenBuiltin(BuiltinView::Settings(pg));
        let c = &self.config;
        let theme_now = self.mtheme.theme();
        let scheme = self.current_scheme();
        let mode = match theme::current_mode_pref() {
            ModePreference::Light => "Light",
            ModePreference::Dark => "Dark",
            ModePreference::System => "Automatic",
        };
        let text_size = theme::TEXT_SCALES
            .iter()
            .find(|(_, v)| (theme::current_text_scale(theme_now) - v).abs() < 0.02)
            .map_or("Custom", |(n, _)| *n);
        let material = theme::PANEL_MATERIALS[c.panel_glass as usize % theme::PANEL_MATERIALS.len()].0;
        let glass = if c.panel_glass == 0 {
            material.to_owned()
        } else if c.liquid_glass {
            format!("{material} · Liquid glass")
        } else {
            format!("{material} · No lens")
        };
        let style = match self.shell_style() {
            crate::shell_style::ShellStyle::Frame => format!(
                "Frame · {}",
                crate::shell_style::FRAME_COLORS.iter().find(|(_, rgb)| *rgb == c.style.frame.color).map_or("Custom", |(n, _)| *n)
            ),
            s => s.label().to_owned(),
        };
        let lock = format!(
            "{} · {} · {}",
            crate::lockscreen::LOCK_CLOCK_STYLES.get(usize::from(c.lock_clock_style)).copied().unwrap_or("Light"),
            crate::lock_fonts::label(&c.lock_clock_font),
            crate::lockscreen::LOCK_CLOCK_COLORS.get(usize::from(c.lock_clock_color)).map_or("White", |x| x.0),
        );
        let look = self.hub_group(vec![
            self.hub_row("Theme", format!("{mode} · {}", scheme.style.label()), "palette", HUB_PURPLE, go(SettingsPage::AppearanceTheme)),
            self.hub_row("Wallpaper", wallpapers::wallpaper_spec(c.wallpaper_id).name.to_owned(), "image", HUB_TEAL, go(SettingsPage::Wallpaper)),
            self.hub_row(
                "Text & font",
                format!("{} · {text_size} text", crate::lock_fonts::label(&c.ui_font)),
                "type",
                HUB_INDIGO,
                go(SettingsPage::AppearanceText),
            ),
            self.hub_row("Materials & glass", glass, "sparkles", HUB_BLUE, go(SettingsPage::AppearanceGlass)),
        ]);
        let layout = self.hub_group(vec![
            self.hub_row("Shell style", style, "smartphone", HUB_SLATE, go(SettingsPage::AppearanceLayout)),
            self.hub_row(
                "Home Screen & App Library",
                format!("{} columns · {:.0} dp icons", c.home_columns, c.icon_size),
                "layout-grid",
                HUB_ORANGE,
                go(SettingsPage::AppearanceHome),
            ),
            self.hub_row("Lock Screen", lock, "lock", HUB_RED, go(SettingsPage::LockScreenStyle)),
        ]);
        let theme_file = theme::theme_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "~/.config/enzui/theme.toml".into());
        column![
            self.hub_section("Look"),
            look,
            self.hub_section("Layout"),
            layout,
            self.st_note(format!("Theme, text and corners are shared with enzUI apps and the enzimOS desktop. Theme file: {theme_file}")),
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    }

    /// Appearance → Theme: mode (and its schedule), colour, style, corners
    pub(crate) fn view_appearance_theme(&self) -> Element<'_, Message> {
        let p = self.palette();
        let theme_now = self.mtheme.theme();
        let floating_nav_now = theme_now.sizing.bottom_nav_floating;
        // ── Mode ──
        let pref = theme::current_mode_pref();
        let phone = |bg: Color, card: Color, line: Color| -> Element<'_, Message> {
            let bar = move |w: f32| {
                container(Space::new()).width(Length::Fixed(w)).height(Length::Fixed(4.0)).style(move |_| container::Style {
                    background: Some(Background::Color(line)),
                    border: Border { radius: 2.0.into(), ..Default::default() },
                    ..Default::default()
                })
            };
            container(
                column![
                    bar(18.0),
                    container(column![bar(20.0), bar(14.0)].spacing(4))
                        .padding(6)
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(card)),
                            border: Border { radius: 6.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    container(Space::new()).width(Length::Fill).height(Length::Fixed(14.0)).style(move |_| container::Style {
                        background: Some(Background::Color(card)),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                ]
                .spacing(6),
            )
            .padding(7)
            .width(Length::Fixed(52.0))
            .height(Length::Fixed(80.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: Color::from_rgba(0.5, 0.5, 0.5, 0.35), width: 1.0, radius: 10.0.into() },
                ..Default::default()
            })
            .into()
        };
        let light = (Color::from_rgb8(0xf2, 0xf2, 0xf7), Color::WHITE, Color::from_rgb8(0xc7, 0xc7, 0xcc));
        let dark = (Color::from_rgb8(0x0b, 0x0b, 0x0f), Color::from_rgb8(0x2c, 0x2c, 0x2e), Color::from_rgb8(0x63, 0x63, 0x66));
        let auto_preview: Element<'_, Message> = row![phone(light.0, light.1, light.2), phone(dark.0, dark.1, dark.2)]
            .spacing(-26.0)
            .into();
        let mode_tiles = self.st_tiles(
            vec![
                (phone(light.0, light.1, light.2), "Light".into(), pref == ModePreference::Light, Message::SetThemeMode(ModePreference::Light)),
                (phone(dark.0, dark.1, dark.2), "Dark".into(), pref == ModePreference::Dark, Message::SetThemeMode(ModePreference::Dark)),
                (auto_preview, "Automatic".into(), pref == ModePreference::System, Message::SetThemeMode(ModePreference::System)),
            ],
            3,
            100.0,
        );

        // ── Colour scheme (desktop generator: style + seed) ──
        use crate::theme_palette::{Seed, Style};
        let scheme = self.current_scheme();
        let mode_now = if self.is_dark() { enzui_theme::EnzThemeMode::Dark } else { enzui_theme::EnzThemeMode::Light };
        let mut style_items: Vec<(Element<'_, Message>, String, bool, Message)> = Vec::new();
        for st in Style::ALL {
            let g = crate::theme_palette::shown(crate::theme_palette::Scheme { style: st, seed: scheme.seed }, mode_now);
            let (bg, card, ink, acc) = (
                g.get("palette.background"),
                g.get("palette.surface_elevated"),
                g.get("palette.text"),
                g.get("palette.button_primary_bg"),
            );
            let line = move |w: f32, c: Color| {
                container(Space::new()).width(Length::Fixed(w)).height(Length::Fixed(5.0)).style(move |_| container::Style {
                    background: Some(Background::Color(c)),
                    border: Border { radius: 2.5.into(), ..Default::default() },
                    ..Default::default()
                })
            };
            let preview: Element<'_, Message> = container(
                container(
                    column![
                        line(34.0, ink),
                        line(22.0, Color { a: 0.5, ..ink }),
                        container(Space::new()).width(Length::Fixed(30.0)).height(Length::Fixed(12.0)).style(move |_| container::Style {
                            background: Some(Background::Color(acc)),
                            border: Border { radius: 6.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    ]
                    .spacing(5),
                )
                .padding(8)
                .style(move |_| container::Style {
                    background: Some(Background::Color(card)),
                    border: Border { radius: 8.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { radius: 14.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into();
            style_items.push((preview, st.label().to_owned(), scheme.style == st, Message::SetSchemeStyle(st)));
        }
        let swatch = |color: Color, selected: bool, msg: Message, wall: bool| -> Element<'_, Message> {
            let ring = if selected { p.text } else { Color::TRANSPARENT };
            let inner: Element<'_, Message> = if wall {
                container(enz_icon("image").size(15.0).tint(Color::WHITE).into_element())
                    .width(Length::Fixed(28.0))
                    .height(Length::Fixed(28.0))
                    .center_x(Length::Fixed(28.0))
                    .center_y(Length::Fixed(28.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(color)),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            } else {
                container(Space::new())
                    .width(Length::Fixed(28.0))
                    .height(Length::Fixed(28.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(color)),
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            button(
                container(inner)
                    .width(Length::Fixed(40.0))
                    .height(Length::Fixed(40.0))
                    .center_x(Length::Fixed(40.0))
                    .center_y(Length::Fixed(40.0))
                    .style(move |_| container::Style {
                        border: Border { color: ring, width: 2.0, radius: 20.0.into() },
                        ..Default::default()
                    }),
            )
            .on_press(msg)
            .padding(0)
            .style(|_, _| button::Style { background: None, ..Default::default() })
            .into()
        };
        let wall_c = theme::wallpaper_seed(self.config.wallpaper_id);
        let mut sw1 = row![].spacing(4);
        let mut sw2 = row![].spacing(4);
        sw1 = sw1.push(swatch(crate::theme_palette::DEFAULT_SEED, matches!(scheme.seed, Seed::Default), Message::SetSchemeSeed(Seed::Default), false));
        sw1 = sw1.push(swatch(wall_c, matches!(scheme.seed, Seed::Wallpaper(_)), Message::SetSchemeSeed(Seed::Wallpaper(wall_c)), true));
        for (i, (_, c)) in theme::ACCENTS.iter().enumerate() {
            let col = Color::from_rgb8((c >> 16) as u8, (c >> 8) as u8, *c as u8);
            let sel = matches!(scheme.seed, Seed::Color(sc) if (sc.r - col.r).abs() < 0.01 && (sc.g - col.g).abs() < 0.01 && (sc.b - col.b).abs() < 0.01);
            let el = swatch(col, sel, Message::SetSchemeSeed(Seed::Color(col)), false);
            if i < 4 { sw1 = sw1.push(el) } else { sw2 = sw2.push(el) }
        }
        let accent_name = match scheme.seed {
            Seed::Default => "enzUI Blue".to_owned(),
            Seed::Wallpaper(_) => "From wallpaper".to_owned(),
            Seed::Color(c) => theme::ACCENTS
                .iter()
                .find(|(_, h)| {
                    let x = Color::from_rgb8((h >> 16) as u8, (h >> 8) as u8, *h as u8);
                    (x.r - c.r).abs() < 0.01 && (x.g - c.g).abs() < 0.01 && (x.b - c.b).abs() < 0.01
                })
                .map(|(n, _)| (*n).to_owned())
                .unwrap_or_else(|| "Custom".into()),
        };
        let _ = theme::current_accent_index(theme_now);

        // ── Corners ──
        let corners_now = theme::current_corners_index(theme_now);
        let mut corner_items: Vec<(Element<'_, Message>, String, bool, Message)> = Vec::new();
        for (i, (name, radii)) in theme::CORNERS.iter().enumerate() {
            let r = radii[4] * 1.1;
            let (fill, edge) = (mix(p.surface_elevated, p.text, 0.08), p.text_muted);
            let preview: Element<'_, Message> = container(Space::new())
                .width(Length::Fixed(64.0))
                .height(Length::Fixed(46.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(fill)),
                    border: Border { color: edge, width: 2.0, radius: r.into() },
                    ..Default::default()
                })
                .into();
            corner_items.push((preview, (*name).to_owned(), corners_now == Some(i), Message::SetCorners(i)));
        }

        let card = self.st_card(
            column![
                self.st_field("Mode", None, mode_tiles),
                self.schedule_rows(crate::SchedKind::Dark),
                self.st_divider(),
                self.st_field("Colour", Some(accent_name), column![sw1, sw2].spacing(8)),
                self.st_divider(),
                self.st_field("Style", None, self.st_tiles(style_items, 4, 64.0)),
                self.st_divider(),
                self.st_field("Corners", None, self.st_tiles(corner_items, 3, 64.0)),
                self.st_divider(),
                // apps' bottom bars (Music, Files, Store, …): solid under the page, or a glass pill
                // floating over it (the page scrolls under; costs a little GPU while it does)
                self.st_field(
                    "Tab bar",
                    None,
                    self.st_segmented(vec![
                        (None, "Solid".to_owned(), floating_nav_now < 0.5, Message::SetFloatingNav(false)),
                        (None, "Floating glass".to_owned(), floating_nav_now >= 0.5, Message::SetFloatingNav(true)),
                    ]),
                ),
            ]
            .spacing(2),
        );
        column![
            card,
            self.st_card(self.st_action_row(
                "image",
                "Wallpaper",
                Some(format!("{} · the colour can follow it", wallpapers::wallpaper_spec(self.config.wallpaper_id).name)),
                StTone::Normal,
                Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::Wallpaper)),
            )),
            self.st_note("Shared with enzUI apps and the enzimOS desktop. GTK apps follow live, Qt apps when they next open."),
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    }

    /// Appearance → Text & font: the UI font, text size and touch targets (all read together)
    pub(crate) fn view_appearance_text(&self) -> Element<'_, Message> {
        let p = self.palette();
        let theme_now = self.mtheme.theme();
        // ── Font: "Aa" in each UI face ──
        let mut font_items: Vec<(Element<'_, Message>, String, bool, Message)> = Vec::new();
        for key in crate::lock_fonts::UI_FONTS {
            let preview = column![
                text("Aa").size(26.0).line_height(1.0).font(crate::lock_fonts::ui_choice_font(key, iced::font::Weight::Medium)).color(p.text),
                text("123").size(11.0).font(crate::lock_fonts::ui_choice_font(key, iced::font::Weight::Normal)).color(p.text_muted),
            ]
            .spacing(2)
            .align_x(Alignment::Center);
            font_items.push((
                preview.into(),
                crate::lock_fonts::label(key).to_owned(),
                self.config.ui_font == key,
                Message::SetUiFont(key),
            ));
        }
        // ── Text size (typography.text_scale) ──
        let ts = theme::current_text_scale(theme_now);
        let text_idx = theme::TEXT_SCALES
            .iter()
            .position(|(_, v)| (ts - v).abs() < 0.02)
            .unwrap_or(1);
        let text_steps = self.st_steps(
            "Text size",
            theme::TEXT_SCALES.iter().map(|(n, _)| (*n).to_owned()).collect(),
            text_idx,
            |i| Message::SetTextScale(theme::TEXT_SCALES[i].1),
        );

        // ── Touch targets (sizing.control_scale + sizing.min_control_height) ──
        let ctrl_idx = theme::current_control_size(theme_now).unwrap_or(theme::DEFAULT_CONTROL_SIZE);
        let ctrl_steps = self.st_steps(
            "Touch targets",
            theme::CONTROL_SIZES.iter().map(|(n, _, _, _)| (*n).to_owned()).collect(),
            ctrl_idx,
            Message::SetControlSize,
        );

        let font_card = self.st_card(container(self.st_tiles(font_items, 3, 64.0)).padding([6, 2]));
        column![
            font_card,
            self.st_note("The shell's text: Home Screen, Settings, Control Center, notifications and the keyboard. Legible is Atkinson Hyperlegible, made for low vision."),
            self.st_card(column![text_steps, self.st_divider(), ctrl_steps].spacing(2)),
            self.st_note("Text size and touch targets are shared with enzUI apps and the enzimOS desktop."),
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    }

    /// Appearance → Materials & glass: pinned over the page, the Home Screen's glass on the
    /// wallpaper, so every slider below shows its effect without scrolling back
    pub(crate) fn appearance_glass_preview(&self) -> Element<'_, Message> {
        let preview_w = WidgetInstance { uid: 0, kind: WidgetKind::Clock, size: WidgetSize::Small, opts: WidgetOptions::default() };
        let preview_b = WidgetInstance { uid: 0, kind: WidgetKind::Battery, size: WidgetSize::Small, opts: WidgetOptions::default() };
        let pv = Size::new(132.0, 132.0);
        container(stack![
            container(wallpapers::wallpaper_view(self.config.wallpaper_id))
                .width(Length::Fill)
                .height(Length::Fixed(160.0))
                .clip(true),
            container(row![self.view_widget(&preview_w, pv), self.view_widget(&preview_b, pv)].spacing(12))
                .width(Length::Fill)
                .height(Length::Fixed(160.0))
                .center_x(Length::Fill)
                .center_y(Length::Fixed(160.0)),
        ])
        .clip(true)
        .style(|_| container::Style {
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    pub(crate) fn view_appearance_glass(&self) -> Element<'_, Message> {
        let p = self.palette();
        // ── Glass material + live preview ──
        let mut mat_items: Vec<(Element<'_, Message>, String, bool, Message)> = Vec::new();
        for (i, (name, style)) in theme::PANEL_MATERIALS.iter().enumerate() {
            let selected = self.config.panel_glass as usize == i;
            let sample: Element<'_, Message> = match style {
                None => {
                    let c = p.surface_elevated;
                    container(Space::new())
                        .width(Length::Fixed(46.0))
                        .height(Length::Fixed(34.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(c)),
                            border: Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        })
                        .into()
                }
                Some(st) => {
                    let toks = if selected { self.glass_tokens(*st) } else { st.tokens() };
                    enzui_widgets::surface::enz_surface(Space::new().width(Length::Fixed(46.0)).height(Length::Fixed(34.0)))
                        .material(*st)
                        .material_tokens(toks)
                        .material_ink(enzui_theme::MaterialInk::Strong)
                        .radius(10.0)
                        .into_element()
                }
            };
            let preview: Element<'_, Message> = stack![
                wallpapers::wallpaper_thumb_view(self.config.wallpaper_id),
                container(sample).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill),
            ]
            .into();
            mat_items.push((preview, (*name).to_owned(), selected, Message::SetPanelGlass(i as u8)));
        }
        // ── Liquid glass sliders (the material's optical numbers) ──
        let mut glass_sliders: Vec<Element<'_, Message>> = Vec::new();
        if let Some(style) = self.panel_material() {
            let t = self.glass_tokens(style);
            let slider = |label: &'static str, value: f32, range: std::ops::RangeInclusive<f32>, shown: String, f: GlassField| {
                self.st_slider(label, shown, range, value, move |v| Message::SetGlassTuning(f, v))
            };
            let mut col = column![].spacing(2);
            if self.config.liquid_glass {
                col = col
                    .push(slider("Refraction", t.refraction, 0.0..=2.0, format!("{:.2}", t.refraction), GlassField::Refraction))
                    .push(slider("Lens depth", t.optical_depth, 0.0..=96.0, format!("{:.0}", t.optical_depth), GlassField::Depth))
                    .push(slider("Edge width", t.bevel_width, 0.0..=80.0, format!("{:.0}", t.bevel_width), GlassField::Bevel))
                    .push(slider("Dispersion", t.dispersion, 0.0..=0.5, format!("{:.2}", t.dispersion), GlassField::Dispersion));
            }
            col = col
                .push(slider("Blur", t.blur_sigma, 0.0..=24.0, format!("{:.1}", t.blur_sigma), GlassField::Blur))
                .push(slider("Tint", t.tint_opacity, 0.0..=0.95, format!("{:.0}%", t.tint_opacity * 100.0), GlassField::Tint));
            if self.config.glass_tuning.is_some() {
                col = col.push(self.st_divider()).push(self.st_action_row(
                    "refresh-cw",
                    "Reset to material defaults",
                    None,
                    StTone::Accent,
                    Message::ResetGlassTuning,
                ));
            }
            glass_sliders.push(self.st_section(if self.config.liquid_glass { "Home Screen glass" } else { "Home Screen material" }));
            glass_sliders.push(self.st_card(col));
            glass_sliders.push(self.st_note(if self.config.liquid_glass {
                "Widgets, dock and Lock Screen cards. Refraction, depth and edge width bend the wallpaper behind them."
            } else {
                "Widgets, dock and Lock Screen cards: frosted blur and tint."
            }));
        }

        // ── Control Center & App Library glass (compositor backdrop + lens) ──
        let mut panel_sliders: Vec<Element<'_, Message>> = Vec::new();
        if self.config.panel_glass != 0 {
            let fx = self.panel_fx();
            let slider = |label: &'static str, value: f32, range: std::ops::RangeInclusive<f32>, shown: String, f: PanelField| {
                self.st_slider(label, shown, range, value, move |v| Message::SetPanelFx(f, v))
            };
            let mut col = column![
                slider("Blur", fx.blur, 0.05..=1.0, format!("{:.0}%", fx.blur * 100.0), PanelField::Blur),
                slider("Tint", fx.tint, 0.0..=0.95, format!("{:.0}%", fx.tint * 100.0), PanelField::Tint),
            ]
            .spacing(2);
            if self.config.liquid_glass {
                col = col
                    .push(slider("Refraction", fx.refraction, 0.0..=2.0, format!("{:.2}", fx.refraction), PanelField::Refraction))
                    .push(slider("Lens depth", fx.depth, 0.0..=120.0, format!("{:.0}", fx.depth), PanelField::Depth))
                    .push(slider("Edge width", fx.edge, 0.0..=60.0, format!("{:.0}", fx.edge), PanelField::Edge))
                    .push(slider("Dispersion", fx.dispersion, 0.0..=0.5, format!("{:.2}", fx.dispersion), PanelField::Dispersion));
            }
            if self.config.panel_glass_fx.is_some() {
                col = col.push(self.st_divider()).push(self.st_action_row(
                    "refresh-cw",
                    "Reset to material defaults",
                    None,
                    StTone::Accent,
                    Message::ResetPanelFx,
                ));
            }
            panel_sliders.push(self.st_section("Control Center & App Library"));
            panel_sliders.push(self.st_card(col));
            panel_sliders.push(self.st_note(if self.config.liquid_glass {
                "The glass behind these full-screen panels. Lens depth sets how much it magnifies, edge width how steep the rim is."
            } else {
                "Blur and tint behind these full-screen panels."
            }));
        }

        // ── Liquid glass switches ──
        let toks = mobile_pref_row_tokens();
        let c = &self.config;
        let solid = c.panel_glass == 0;
        let mut glass_rows = column![
            enz_preferences_row("Liquid glass")
                .subtitle(if solid {
                    "Pick a glass material above to use it. Solid is opaque."
                } else if c.liquid_glass {
                    "Glass bends the light behind it. Off: the material keeps its blur and tint only."
                } else {
                    "Off: surfaces keep their blur and tint, nothing bends light."
                })
                .icon("sparkles")
                .tokens(toks)
                .switch(c.liquid_glass, |on| Message::SetGlassOption(GlassOpt::Master, on))
                .into_element(),
        ]
        .spacing(2);
        if c.liquid_glass && !solid {
            for (label, sub, icon, on, opt) in [
                ("Glass Control Center", "Clear glass modules and sliders", "sliders-horizontal", c.glass_cc, GlassOpt::ControlCenter),
            ] {
                glass_rows = glass_rows.push(self.st_divider()).push(
                    enz_preferences_row(label)
                        .subtitle(sub)
                        .icon(icon)
                        .tokens(toks)
                        .switch(on, move |v| Message::SetGlassOption(opt, v))
                        .into_element(),
                );
            }
        }
        if c.liquid_glass && !solid {
            // the Lock Screen's glass (clock, buttons) is set where it shows, with its preview
            glass_rows = glass_rows.push(self.st_divider()).push(self.st_action_row(
                "lock",
                "Lock Screen glass",
                Some("Glass clock, its opacity and the buttons".to_owned()),
                StTone::Normal,
                Message::OpenBuiltin(BuiltinView::Settings(SettingsPage::LockScreenStyle)),
            ));
        }
        let glass_group = enz_preferences_group(glass_rows).bordered(true).into_element();

        let mut page = column![
            self.st_card(self.st_field("Material", None, self.st_tiles(mat_items, 4, 64.0))),
            self.st_note("Used by widgets, the dock, Control Center, App Library and the app switcher."),
            self.st_section("Liquid glass"),
            glass_group,
        ];
        for e in glass_sliders.into_iter().chain(panel_sliders) {
            page = page.push(e);
        }
        page.spacing(8).width(Length::Fill).into()
    }

    /// Appearance → Shell style: Classic / Frame (and the frame's options), navigation
    pub(crate) fn view_appearance_layout(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        column![
            self.view_style_settings(),
            self.st_section("Navigation"),
            enz_preferences_group(
                enz_preferences_row("Navigation buttons")
                    .subtitle("Back, app switcher and keyboard buttons. Off: swipe gestures only")
                    .icon("navigation")
                    .tokens(toks)
                    .switch(self.config.nav_buttons, |_| Message::ToggleNavButtons)
                    .into_element(),
            )
            .bordered(true)
            .into_element(),
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    }

    /// Appearance → Home Screen & App Library: pinned over the page, the dock's icons at the
    /// chosen size
    pub(crate) fn appearance_home_preview(&self) -> Element<'_, Message> {
        let icon = self.config.icon_size;
        let mut icons_row = row![].spacing(10).align_y(Alignment::End);
        for id in self.config.dock_ids.iter().take(4) {
            if let Some(app) = self.find_app(id) {
                icons_row = icons_row.push(self.render_app_badge(app, icon.min(62.0), false));
            }
        }
        let p = self.palette();
        container(icons_row)
            .width(Length::Fill)
            .center_x(Length::Fill)
            .height(Length::Fixed(84.0))
            .center_y(Length::Fixed(84.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(p.surface_elevated)),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    pub(crate) fn view_appearance_home(&self) -> Element<'_, Message> {
        let p = self.palette();
        let icon = self.config.icon_size;
        let toks = mobile_pref_row_tokens();
        let dots = |cols: usize| -> Element<'_, Message> {
            let c = p.text_muted;
            let mut g = column![].spacing(4);
            for _ in 0..4 {
                let mut r = row![].spacing(4);
                for _ in 0..cols {
                    r = r.push(container(Space::new()).width(Length::Fixed(8.0)).height(Length::Fixed(8.0)).style(move |_| container::Style {
                        background: Some(Background::Color(c)),
                        border: Border { radius: 2.5.into(), ..Default::default() },
                        ..Default::default()
                    }));
                }
                g = g.push(r);
            }
            g.into()
        };
        let grid_tiles = |choices: &[u8], now: u8, msg: fn(u8) -> Message| {
            self.st_tiles(
                choices.iter().map(|&n| (dots(n as usize), format!("{n} columns"), now == n, msg(n))).collect(),
                choices.len(),
                64.0,
            )
        };

        let home_card = self.st_card(
            column![
                self.st_slider("Icon size", format!("{:.0} dp", icon), 40.0..=76.0, icon, Message::SetIconSize),
                self.st_divider(),
                self.st_field("Grid", None, grid_tiles(&[4, 5], self.config.home_columns, Message::SetHomeColumns)),
                self.st_divider(),
                enz_preferences_row("Show app names")
                    .subtitle("Names under the icons; off, the icons are a little larger")
                    .icon("type")
                    .tokens(toks)
                    .switch(self.config.show_labels, |_| Message::ToggleHomeLabels)
                    .into_element(),
            ]
            .spacing(2),
        );
        let drawer_card = self.st_card(
            column![
                self.st_slider(
                    "Icon size",
                    format!("{:.0} dp", self.config.drawer_icon_size),
                    40.0..=72.0,
                    self.config.drawer_icon_size,
                    Message::SetDrawerIconSize,
                ),
                self.st_divider(),
                self.st_field("Grid", None, grid_tiles(&[3, 4, 5], self.config.drawer_columns, Message::SetDrawerColumns)),
            ]
            .spacing(2),
        );
        column![
            self.st_section("Home Screen"),
            home_card,
            self.st_card(self.st_action_row("plus", "Add a widget", Some("Clock, weather, music, battery and more".to_owned()), StTone::Accent, Message::OpenWidgetGallery)),
            self.st_section("App Library"),
            drawer_card,
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    }
}
