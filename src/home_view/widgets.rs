//! Home Screen widgets: their cards, ink and look, the per-kind dispatch and widget stacks (the kinds are in widgets/)

use super::*;
use iced::widget::column;

mod device;
mod personal;
mod time;

impl PhoneShell {
    pub(crate) fn widget_ink(&self, look: Look) -> Ink {
        let p = self.palette();
        match look {
            Look::Glass => Ink {
                text: p.text,
                muted: p.text_muted,
                accent: p.accent,
                track: Color { a: 0.16, ..p.text },
                coloured: false,
            },
            // on the accent: the theme's readable on-accent colour (dark on a light accent)
            Look::Tinted => {
                let on = p.on_accent();
                Ink { text: on, muted: Color { a: 0.75, ..on }, accent: on, track: Color { a: 0.22, ..on }, coloured: true }
            }
            Look::Sky(..) => Ink {
                text: Color::WHITE,
                muted: Color::from_rgba(1.0, 1.0, 1.0, 0.78),
                accent: Color::WHITE,
                track: Color::from_rgba(1.0, 1.0, 1.0, 0.22),
                coloured: true,
            },
        }
    }

    /// How a widget's card is filled: the glass material, the accent (Tinted), or for Weather the
    /// colours of the sky it reports (iOS / Pixel weather widgets)
    pub(crate) fn widget_look(&self, kind: WidgetKind, o: &WidgetOptions) -> Look {
        if o.tinted {
            return Look::Tinted;
        }
        if kind == WidgetKind::Weather && o.sky {
            let (code, day) = match self.weather.get(&home::widget_place(o).key()).filter(|d| d.fetched.is_some()) {
                Some(d) => (d.code, d.is_day),
                None => (0, (7..19).contains(&self.local().hour)),
            };
            let (a, b) = home::sky_colors(code, day);
            return Look::Sky(a, b);
        }
        Look::Glass
    }

    /// A widget card at a fixed size
    pub(crate) fn widget_card<'a>(&self, content: Element<'a, Message>, size: Size, look: Look) -> Element<'a, Message> {
        self.widget_card_padded(content, size, look, WIDGET_PAD)
    }

    pub(crate) fn widget_card_padded<'a>(
        &self,
        content: Element<'a, Message>,
        size: Size,
        look: Look,
        pad: f32,
    ) -> Element<'a, Message> {
        // padded content stays clear of the corners; edge-to-edge content (pad 0) is masked
        self.widget_card_masked(content, size, look, pad, pad <= 0.0)
    }

    /// A widget card whose content is masked to the rounded corners only when `mask` (a layer
    /// and render pass of its own every frame)
    pub(crate) fn widget_card_masked<'a>(
        &self,
        content: Element<'a, Message>,
        size: Size,
        look: Look,
        pad: f32,
        mask: bool,
    ) -> Element<'a, Message> {
        let radius = self.widget_radius();
        let inner = container(content)
            .padding(pad)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height));
        match look {
            Look::Glass if mask => self.glass(inner, [radius; 4], Length::Shrink),
            Look::Glass => self.glass_unclipped(inner, [radius; 4], Length::Shrink),
            Look::Tinted => {
                let p = self.palette();
                filled(inner, p.accent, p.accent_pressed, radius, 2.6).into()
            }
            Look::Sky(top, bottom) => filled(inner, top, bottom, radius, std::f32::consts::PI).into(),
        }
    }

    /// Render a widget's content at `size` (dp, including card padding)
    pub(crate) fn view_widget<'a>(&'a self, w: &WidgetInstance, size: Size) -> Element<'a, Message> {
        if w.kind == WidgetKind::Stack {
            return self.view_stack(w, size);
        }
        let look = self.widget_look(w.kind, &w.opts);
        let inner = Size::new(size.width - 2.0 * WIDGET_PAD, size.height - 2.0 * WIDGET_PAD);
        self.widget_card(self.widget_body(w, inner, look), size, look)
    }

    /// A widget's content without its card, laid out for the card's inner area `inner`
    pub(crate) fn widget_body<'a>(&'a self, w: &WidgetInstance, inner: Size, look: Look) -> Element<'a, Message> {
        let ink = self.widget_ink(look);
        match w.kind {
            WidgetKind::Clock => self.widget_clock(w, inner, ink),
            WidgetKind::Weather => self.widget_weather(w, inner, ink),
            WidgetKind::Calendar => self.widget_calendar(w, inner, ink),
            WidgetKind::Battery => self.widget_battery(w, inner, ink),
            WidgetKind::System => self.widget_system(w, inner, ink),
            WidgetKind::Note => self.widget_note(w, inner, ink),
            WidgetKind::Toggles => self.widget_toggles(w, inner, ink),
            WidgetKind::Music => self.widget_music(w, inner, ink),
            WidgetKind::Contacts => self.widget_contacts(w, inner, ink),
            WidgetKind::Stack => Space::new().into(),
        }
    }

    pub(crate) fn local(&self) -> home::LocalNow {
        home::local_now(self.utc_offset_sec())
    }

    /// Smart Stack: one card; its pages slide through it (iOS Smart Stack), page dots on the trailing
    /// edge. A flip moves the old page out and the new one in as one strip, full size, clipped to the
    /// card (the card itself stays still): no second card, nothing squeezed or re-laid out. A page
    /// with its own colours (Weather's sky) brings its background along.
    pub(crate) fn view_stack<'a>(&'a self, w: &WidgetInstance, size: Size) -> Element<'a, Message> {
        let members = w.opts.stack_members();
        let n = members.len().max(1);
        let cur = w.opts.stack_index % n;
        let radius = self.widget_radius();
        // the page dots live in the trailing padding, so content never runs under them
        let pad = Padding { top: WIDGET_PAD, bottom: WIDGET_PAD, left: WIDGET_PAD, right: WIDGET_PAD + 10.0 };
        let inner = Size::new(size.width - pad.left - pad.right, size.height - pad.top - pad.bottom);
        let page_look = |k: usize| self.widget_look(members[k % n], &w.opts);
        let page = |k: usize| -> Element<'a, Message> {
            let inst = WidgetInstance { uid: w.uid, kind: members[k % n], size: w.size, opts: w.opts.clone() };
            let look = page_look(k);
            let c = container(self.widget_body(&inst, inner, look))
                .padding(pad)
                .width(Length::Fixed(size.width))
                .height(Length::Fixed(size.height));
            match look {
                Look::Sky(a, b) => filled(c, a, b, radius, std::f32::consts::PI).into(),
                _ => c.into(),
            }
        };
        // (previous page, eased progress 0..1, direction) while a flip runs
        let flip = self.stack_anim.and_then(|(uid, prev, dir, t0)| {
            (uid == w.uid).then(|| {
                let t = (t0.elapsed().as_secs_f32() * 1000.0 / STACK_FLIP_MS as f32).clamp(0.0, 1.0);
                // ease-out (cubic): starts at the finger's pace, settles softly
                (prev % n, 1.0 - (1.0 - t).powi(3), dir)
            })
        });
        // only a flip slides pages past the corners (idle pages are padded, a sky page rounds itself)
        let flipping = matches!(flip, Some((_, e, _)) if e < 1.0);
        let content: Element<'a, Message> = match flip {
            Some((prev, e, dir)) if e < 1.0 => {
                let pitch = size.height;
                // swipe up (dir > 0): the old page leaves through the top, the new one follows from
                // below; swipe down: the other way. One pin per page (a pinned two-page strip is laid
                // out in the pin's own bounds, so its second page was never drawn)
                let sign = if dir > 0 { 1.0 } else { -1.0 };
                let at = |el: Element<'a, Message>, y: f32| -> Element<'a, Message> {
                    iced::widget::pin(el)
                        .y(y)
                        .width(Length::Fixed(size.width))
                        .height(Length::Fixed(size.height))
                        .into()
                };
                container(stack![
                    at(page(prev), -sign * e * pitch),
                    at(page(cur), sign * (1.0 - e) * pitch),
                ])
                .width(Length::Fixed(size.width))
                .height(Length::Fixed(size.height))
                .clip(true)
                .into()
            }
            _ => page(cur),
        };
        // the card itself is the stack's own material (accent when tinted, else glass)
        let card_look = if w.opts.tinted { Look::Tinted } else { Look::Glass };
        let card = self.widget_card_masked(content, size, card_look, 0.0, flipping);

        // Page dots: the long "current" dot hands over from the old page to the new one
        let ink = self.widget_ink(page_look(cur));
        let mut dots = column![].spacing(4).align_x(Alignment::Center);
        for i in 0..n {
            let weight = match flip {
                Some((prev, e, _)) if e < 1.0 => {
                    (if i == cur { e } else { 0.0 }) + (if i == prev { 1.0 - e } else { 0.0 })
                }
                _ => {
                    if i == cur { 1.0 } else { 0.0 }
                }
            };
            let c = Color { a: 0.35 + 0.65 * weight, ..ink.text };
            dots = dots.push(
                container(Space::new())
                    .width(Length::Fixed(5.0))
                    .height(Length::Fixed(5.0 + 7.0 * weight))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(c)),
                        border: Border { radius: 3.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        stack![
            card,
            container(dots)
                .width(Length::Fixed(size.width))
                .height(Length::Fixed(size.height))
                .align_right(Length::Fixed(size.width))
                .center_y(Length::Fixed(size.height))
                .padding(Padding { right: 8.0, ..Padding::ZERO }),
        ]
        .into()
    }

}
