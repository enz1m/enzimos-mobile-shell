//! The on-screen keyboard window

use super::*;
use iced::widget::column;

impl PhoneShell {
    pub(crate) fn view_osk(&self) -> Element<'_, Message> {
        let p = self.palette();
        let bg = p.background;
        let key_bg = p.surface_elevated;
        let mod_bg = p.surface;
        let key_pressed = p.surface_selected;
        let fg = p.text;
        let accent = p.accent;
        let key_shadow = Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if self.is_dark() { 0.35 } else { 0.14 }),
            offset: Vector::new(0.0, 1.5),
            blur_radius: 1.0,
        };

        // A letter key: the key under the finger shows itself enlarged above it (Gboard / iOS);
        // it types when the finger lifts
        let pressed_label = self.osk_pressed.clone();
        let alt_label = self.osk_alt.clone();
        let upper = self.osk_shift;
        // keycode: a key of the US keymap; None: a letter committed as text (ü, й …)
        // origin: the key's top left in the letter grid (osk_key_rects), for the touch model
        let key_btn = move |label: String, keycode: Option<u32>, force_shift: bool, origin: Option<(f32, f32)>| -> Element<'_, Message> {
            let held = alt_label.as_deref() == Some(label.as_str());
            let pressed = held || pressed_label.as_deref() == Some(label.as_str());
            let face = container(text(label.clone()).size(15.5).color(fg))
                .width(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Shrink)
                .padding([9, 1])
                .style(move |_| container::Style {
                    background: Some(Background::Color(if pressed { key_pressed } else { key_bg })),
                    border: Border {
                        radius: 7.0.into(),
                        ..Default::default()
                    },
                    shadow: key_shadow,
                    ..Default::default()
                });
            let alternates = osk_alternates(&label);
            let bubble: Option<Element<'_, Message>> = if held {
                // the held key's alternates, each a tap target (shift makes them capitals)
                let mut row = row![].spacing(2);
                for alt in alternates {
                    let shown = if upper { alt.to_uppercase() } else { (*alt).to_owned() };
                    row = row.push(
                        button(container(text(shown).size(22.0).color(fg)).center_x(Length::Fixed(38.0)).center_y(Length::Fixed(48.0)))
                            .on_press(Message::OskAltChosen((*alt).to_owned()))
                            .padding(0)
                            .style(move |_, st| button::Style {
                                background: matches!(st, button::Status::Pressed | button::Status::Hovered)
                                    .then_some(Background::Color(accent)),
                                border: Border { radius: 8.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    );
                }
                Some(container(row).padding(3).into())
            } else {
                pressed.then(|| {
                    container(text(label.clone()).size(28.0).color(fg))
                        .center_x(Length::Fixed(52.0))
                        .center_y(Length::Fixed(56.0))
                        .into()
                })
            };
            let bubble_w = if held { alternates.len() as f32 * 40.0 + 6.0 } else { 52.0 };
            let face = enzui_widgets::popover::enz_popover(face, bubble, || Message::OskKeyUp)
                .side(enzui_core::placement::Side::Top)
                .alignment(enzui_core::placement::Alignment::Center)
                .width(bubble_w)
                .padding(0.0)
                .into_element();
            let tap = match keycode {
                Some(code) => Message::OskKeyTap(code, force_shift),
                None => Message::OskTextTap(label.to_lowercase()),
            };
            let area = iced::widget::mouse_area(face).on_release(tap);
            match origin {
                // a letter: the touch point, and a slide across the letters (glide typing)
                Some((ox, oy)) => area
                    .on_press_at(move |pt| Message::OskKeyDownAt(label.clone(), ox + pt.x, oy + pt.y))
                    .on_drag(move |pt| Message::OskGlide(ox + pt.x, oy + pt.y))
                    .into(),
                None => area.on_press(Message::OskKeyDown(label)).into(),
            }
        };

        let aux_btn = move |label: &'static str, keycode: u32, shift: bool| -> Element<'_, Message> {
            button(
                container(text(label).size(11.5).color(fg))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .on_press(Message::OskKey(keycode, shift))
            .padding([5, 2])
            .width(Length::Fill)
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Pressed => key_pressed,
                    _ => mod_bg,
                })),
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        };

        let accents_on = self.osk_extra == Some(OskExtra::Accents);
        let accent_toggle = button(
            container(text("áé").size(11.5).color(if accents_on { Color::WHITE } else { fg }))
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .on_press(Message::OskExtra((!accents_on).then_some(OskExtra::Accents)))
        .padding([5, 2])
        .width(Length::Fill)
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if accents_on {
                accent
            } else {
                match status {
                    button::Status::Pressed => key_pressed,
                    _ => mod_bg,
                }
            })),
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });
        let clip_on = self.osk_extra == Some(OskExtra::Clipboard);
        let clip_btn = button(
            container(enz_icon("clipboard").size(13.0).tint(if clip_on { Color::WHITE } else { fg }).into_element())
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .on_press(Message::OskExtra((!clip_on).then_some(OskExtra::Clipboard)))
        .padding([5, 2])
        .width(Length::Fill)
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if clip_on {
                accent
            } else {
                match status {
                    button::Status::Pressed => key_pressed,
                    _ => mod_bg,
                }
            })),
            border: Border { radius: 6.0.into(), ..Default::default() },
            ..Default::default()
        });
        // writing tools, where a language model is set up (Settings → AI)
        let ai_btn: Element<'_, Message> = if self.ai_on() && !self.osk_ctx.sensitive() {
            let on = self.osk_extra == Some(OskExtra::Writing);
            button(
                container(enz_icon("wand-sparkles").size(13.0).tint(if on { Color::WHITE } else { fg }).into_element())
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .on_press(Message::OskExtra((!on).then_some(OskExtra::Writing)))
            .padding([5, 2])
            .width(Length::Fill)
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if on {
                    accent
                } else {
                    match status {
                        button::Status::Pressed => key_pressed,
                        _ => mod_bg,
                    }
                })),
                border: Border { radius: 6.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
        } else {
            Space::new().width(Length::Shrink).into()
        };
        // saved logins to type (Passwords)
        let pw_on = self.osk_extra == Some(OskExtra::Passwords);
        let pw_btn = button(
            container(enz_icon("key-round").size(13.0).tint(if pw_on { Color::WHITE } else { fg }).into_element())
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .on_press(Message::OskExtra((!pw_on).then_some(OskExtra::Passwords)))
        .padding([5, 2])
        .width(Length::Fill)
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if pw_on {
                accent
            } else {
                match status {
                    button::Status::Pressed => key_pressed,
                    _ => mod_bg,
                }
            })),
            border: Border { radius: 6.0.into(), ..Default::default() },
            ..Default::default()
        });
        let aux_row = row![
            accent_toggle,
            clip_btn,
            pw_btn,
            ai_btn,
        ]
        .spacing(4)
        .width(Length::Fill);
        // the command keys: in a terminal, where the app says nothing about its field, and where
        // the tools were asked for
        let commands = !self.osk_ctx.active || self.osk_tools || self.osk_field() == shell_keyboard::Field::Terminal;
        let aux_row = if commands {
            aux_row
                .push(aux_btn("Esc", 1, false))
                .push(aux_btn("Tab", 15, false))
                .push(aux_btn("/", 53, false))
                .push(aux_btn("-", 12, false))
                .push(aux_btn("|", 43, true))
                .push(aux_btn("←", 105, false))
                .push(aux_btn("↓", 108, false))
                .push(aux_btn("↑", 103, false))
                .push(aux_btn("→", 106, false))
        } else {
            aux_row
        };
        // voice typing here too (the row the suggestions don't use: a search field's, a terminal's)
        let aux_row = if self.dictation_ok && self.config.keyboard_voice && !self.osk_ctx.sensitive() {
            aux_row.push(
                button(container(enz_icon("mic").size(14.0).tint(fg).into_element()).width(Length::Fill).center_x(Length::Fill))
                    .on_press(Message::DictateToggle)
                    .padding([5, 2])
                    .width(Length::Fill)
                    .style(move |_, status| button::Style {
                        background: Some(Background::Color(match status {
                            button::Status::Pressed => key_pressed,
                            _ => mod_bg,
                        })),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            )
        } else {
            aux_row
        };
        let aux_row = aux_row.push(
            button(
                container(enz_icon("chevron-down").size(14.0).tint(fg).into_element())
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .on_press(Message::CloseOsk)
            .padding([5, 2])
            .width(Length::Fill)
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Pressed => key_pressed,
                    _ => mod_bg,
                })),
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }),
        );

        let make_row = |keys: &[(&str, u32, bool)]| -> Element<'_, Message> {
            let mut r = row![].spacing(4).width(Length::Fill);
            for &(lbl, code, fshift) in keys {
                r = r.push(key_btn(lbl.to_owned(), Some(code), fshift, None));
            }
            r.into()
        };
        // a language's letters (Settings → Languages & input; English: QWERTY / QWERTZ / AZERTY)
        let letters = osk_layouts::rows(&self.config.keyboard_language, self.config.keyboard_layout);
        let rects = self.osk_key_rects();
        let shift = self.osk_shift;
        let letter_row = |row: usize| -> Element<'_, Message> {
            let keys = letters[row];
            let mut r = row![].spacing(osk_row_spacing(keys.len())).width(Length::Fill);
            for (i, lbl) in keys.iter().enumerate() {
                let shown = if shift { lbl.to_uppercase() } else { (*lbl).to_owned() };
                let origin = rects[row].get(i).map(|k| (k.1, k.2));
                r = r.push(key_btn(shown, osk_layouts::keycode(lbl), false, origin));
            }
            r.into()
        };
        let row1: Element<'_, Message> = if self.osk_symbols {
            make_row(&[
                ("1", 2, false), ("2", 3, false), ("3", 4, false), ("4", 5, false), ("5", 6, false),
                ("6", 7, false), ("7", 8, false), ("8", 9, false), ("9", 10, false), ("0", 11, false),
            ])
        } else {
            letter_row(0)
        };

        let row2_inner: Element<'_, Message> = if self.osk_symbols {
            make_row(&[
                ("-", 12, false), ("/", 53, false), (":", 39, true), (";", 39, false), ("(", 10, true),
                (")", 11, true), ("$", 5, true), ("&", 8, true), ("@", 3, true),
            ])
        } else {
            letter_row(1)
        };
        // a shorter second row sits half a key in from the edges; a full one fills the row
        let inset = if self.osk_symbols || letters[1].len() < letters[0].len() { 14 } else { 0 };
        let row2 = container(row2_inner).padding([0, inset]).width(Length::Fill);

        // the emoji / accent panel: keys that type text
        let shifted = self.osk_shift;
        let text_key = move |label: &'static str| -> Element<'_, Message> {
            let shown = if shifted { label.to_uppercase() } else { label.to_owned() };
            button(
                container(text(shown.clone()).size(18.0).color(fg))
                    .width(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Shrink),
            )
            .on_press(Message::OskText(label.to_owned()))
            .padding([7, 0])
            .width(Length::Fill)
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Pressed => key_pressed,
                    _ => key_bg,
                })),
                border: Border {
                    radius: 7.0.into(),
                    ..Default::default()
                },
                shadow: key_shadow,
                ..Default::default()
            })
            .into()
        };
        let extra_keys: Option<&[&str]> = match self.osk_extra {
            // (the emoji panel takes the rows' place, below)
            Some(OskExtra::Emoji) | Some(OskExtra::Clipboard) | Some(OskExtra::Writing) | Some(OskExtra::Passwords) => None,
            Some(OskExtra::Accents) => Some(OSK_ACCENTS),
            None if self.osk_symbols && self.osk_symbols2 => Some(OSK_SYMBOLS2),
            None => None,
        };
        let (row1, row2): (Element<'_, Message>, Element<'_, Message>) = match extra_keys {
            Some(keys) => {
                let line = |from: usize| -> Element<'_, Message> {
                    keys.iter()
                        .skip(from)
                        .take(10)
                        .fold(row![].spacing(4).width(Length::Fill), |r, k| r.push(text_key(k)))
                        .into()
                };
                (line(0), line(10))
            }
            None => (row1, row2.into()),
        };

        let shift_active = self.osk_shift && !self.osk_symbols;
        // (on the symbols: the key to their second page and back)
        let shift_face: Element<'_, Message> = if self.osk_symbols && self.osk_extra.is_none() {
            text(if self.osk_symbols2 { "123" } else { "=\\<" }).size(13.0).color(fg).into()
        } else {
            enz_icon(if self.osk_caps { "arrow-big-up-dash" } else { "arrow-big-up" })
                .size(16.0)
                .tint(if shift_active { Color::WHITE } else { fg })
                .into_element()
        };
        let shift_btn = button(container(shift_face).width(Length::Fixed(42.0)).center_x(Length::Fixed(42.0)))
        .on_press(if self.osk_symbols && self.osk_extra.is_none() { Message::OskToggleSymbols2 } else { Message::OskToggleShift })
        .padding([9, 2])
        .style(move |_, _| button::Style {
            background: Some(Background::Color(if shift_active { accent } else { mod_bg })),
            border: Border {
                radius: 7.0.into(),
                ..Default::default()
            },
            shadow: key_shadow,
            ..Default::default()
        });

        // Delete repeats while held (Android / iOS): it acts on the finger going down, and again
        // every 70 ms after a 450 ms hold, until the finger lifts
        let deleting = self.osk_delete_held.is_some();
        let del_btn = iced::widget::mouse_area(
            container(enz_icon("delete").size(16.0).tint(fg).into_element())
                .width(Length::Fixed(46.0))
                .center_x(Length::Fixed(46.0))
                .padding([9, 2])
                .style(move |_| container::Style {
                    background: Some(Background::Color(if deleting { key_pressed } else { mod_bg })),
                    border: Border {
                        radius: 7.0.into(),
                        ..Default::default()
                    },
                    shadow: key_shadow,
                    ..Default::default()
                }),
        )
        .on_press(Message::OskDeleteDown)
        .on_release(Message::OskDeleteUp);

        let mut row3 = row![shift_btn].spacing(4).width(Length::Fill);
        if let Some(keys) = extra_keys {
            for k in keys.iter().skip(20).take(8) {
                row3 = row3.push(text_key(k));
            }
        }
        if extra_keys.is_none() && self.osk_symbols {
            for &(lbl, code, fshift) in &[
                ("?", 53, true), ("!", 2, true), ("'", 40, false), ("\"", 40, true),
                ("_", 12, true), ("=", 13, false), ("+", 13, true),
            ] {
                row3 = row3.push(key_btn(lbl.to_owned(), Some(code), fshift, None));
            }
        } else if extra_keys.is_none() {
            for (i, lbl) in letters[2].iter().enumerate() {
                let shown = if shift { lbl.to_uppercase() } else { (*lbl).to_owned() };
                let origin = rects[2].get(i).map(|k| (k.1, k.2));
                row3 = row3.push(key_btn(shown, osk_layouts::keycode(lbl), false, origin));
            }
        }
        let emoji_mode = self.osk_extra == Some(OskExtra::Emoji);
        let mut del_btn = Some(del_btn);
        if !emoji_mode && let Some(d) = del_btn.take() {
            row3 = row3.push(d);
        }

        let sym_btn = button(
            container(
                text(if self.osk_symbols || self.osk_extra.is_some() { "ABC" } else { "123" })
                    .size(13.0)
                    .color(fg),
            )
            .width(Length::Fixed(48.0))
            .center_x(Length::Fixed(48.0)),
        )
        .on_press(if self.osk_extra.is_some() {
            Message::OskExtra(None)
        } else {
            Message::OskToggleSymbols
        })
        .padding([10, 2])
        .style(move |_, _| button::Style {
            background: Some(Background::Color(mod_bg)),
            border: Border {
                radius: 7.0.into(),
                ..Default::default()
            },
            shadow: key_shadow,
            ..Default::default()
        });


        // Space: a tap types a space; held and slid sideways it moves the text cursor
        // (Gboard / iOS trackpad), one arrow key per 12 px
        let cursoring = self.osk_space.is_some_and(|h| h.cursor);
        let space_btn = iced::widget::mouse_area(
            container(
                text(if cursoring {
                    "◀  cursor  ▶"
                } else if self.config.keyboard_languages.len() > 1 {
                    // several languages: the space bar says which one types now (Gboard)
                    osk_layouts::lang(&self.config.keyboard_language).native
                } else {
                    "space"
                })
                    .size(13.0)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .color(if cursoring { fg } else { p.text_muted }),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding([10, 4])
            .style(move |_| container::Style {
                background: Some(Background::Color(if cursoring { key_pressed } else { key_bg })),
                border: Border {
                    radius: 7.0.into(),
                    ..Default::default()
                },
                shadow: key_shadow,
                ..Default::default()
            }),
        )
        .on_press_at(|p| Message::OskSpaceDown(p.x))
        .on_drag(|p| Message::OskSpaceDrag(p.x))
        .on_release(Message::OskSpaceUp);

        let ret_btn = button(
            container(
                enz_icon("corner-down-left")
                    .size(16.0)
                    .tint(Color::WHITE)
                    .into_element(),
            )
            .width(Length::Fixed(54.0))
            .center_x(Length::Fixed(54.0)),
        )
        .on_press(Message::OskKey(28, false))
        .padding([9, 2])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Pressed => p.accent_pressed,
                _ => accent,
            })),
            border: Border {
                radius: 7.0.into(),
                ..Default::default()
            },
            shadow: key_shadow,
            ..Default::default()
        });

        let emoji_on = self.osk_extra == Some(OskExtra::Emoji);
        let emoji_btn = button(
            container(
                enz_icon("smile")
                    .size(17.0)
                    .tint(if emoji_on { Color::WHITE } else { fg })
                    .into_element(),
            )
            .width(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0)),
        )
        .on_press(Message::OskExtra((!emoji_on).then_some(OskExtra::Emoji)))
        .padding([9, 2])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if emoji_on {
                accent
            } else {
                match status {
                    button::Status::Pressed => key_pressed,
                    _ => mod_bg,
                }
            })),
            border: Border {
                radius: 7.0.into(),
                ..Default::default()
            },
            shadow: key_shadow,
            ..Default::default()
        });
        // the period holds the common punctuation (Gboard / iOS)
        let period: Element<'_, Message> = container(key_btn(".".to_owned(), Some(52), false, None)).width(Length::Fixed(32.0)).into();
        // the comma's place: what the field needs most ("/" in a web address, "@" in an email one)
        let comma_key = match self.osk_field() {
            shell_keyboard::Field::Url => key_btn("/".to_owned(), Some(53), false, None),
            shell_keyboard::Field::Normal if self.osk_url_like() => key_btn("/".to_owned(), Some(53), false, None),
            shell_keyboard::Field::Email => key_btn("@".to_owned(), Some(3), true, None),
            _ => key_btn(",".to_owned(), Some(51), false, None),
        };
        let comma: Element<'_, Message> = container(comma_key).width(Length::Fixed(32.0)).into();
        let mut row4 = row![sym_btn].spacing(5).width(Length::Fill);
        if self.config.keyboard_languages.len() > 1 {
            // the next language (Settings → Languages & input lists them)
            row4 = row4.push(
                button(
                    container(enz_icon("globe").size(16.0).tint(fg).into_element())
                        .width(Length::Fixed(30.0))
                        .center_x(Length::Fixed(30.0)),
                )
                .on_press(Message::OskNextLanguage)
                .padding([9, 2])
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(match status {
                        button::Status::Pressed => key_pressed,
                        _ => mod_bg,
                    })),
                    border: Border { radius: 7.0.into(), ..Default::default() },
                    shadow: key_shadow,
                    ..Default::default()
                }),
            );
        }
        let row4 = row4.push(emoji_btn).push(comma).push(space_btn).push(period).push(ret_btn);

        let top_row: Element<'_, Message> = if self.dictation.busy() || ((self.osk_strip_on() || self.osk_clip_offer().is_some()) && !self.osk_tools) {
            self.osk_strip_view()
        } else if self.osk_strip_on() {
            // (back to the suggestions)
            row![
                button(container(enz_icon("sparkles").size(13.0).tint(fg).into_element()).width(Length::Fill).center_x(Length::Fill))
                    .on_press(Message::OskToggleTools)
                    .padding([5, 2])
                    .width(Length::Fixed(34.0))
                    .style(move |_, status| button::Style {
                        background: Some(Background::Color(match status {
                            button::Status::Pressed => key_pressed,
                            _ => mod_bg,
                        })),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                aux_row,
            ]
            .spacing(4)
            .into()
        } else {
            aux_row.into()
        };
        // the emoji panel: the strip's and the letter rows' place (the keyboard keeps its height)
        let body = if let Some(pad) = self.osk_pad_shown() {
            // (the letters' height: switching between them moves nothing in the app)
            const ROWS: f32 = OSK_H - 6.0 - 4.0 - 3.0 * 6.0;
            // a code or a copied text to put in, over the digits
            if self.dictation.busy() || self.osk_clip_offer().is_some() {
                let row_h = (ROWS - 25.0 - 6.0) / 4.0;
                column![self.osk_strip_view(), crate::key_grid::grid(self.view_osk_pad(pad, row_h))].spacing(6).width(Length::Fill)
            } else {
                column![crate::key_grid::grid(self.view_osk_pad(pad, ROWS / 4.0))].width(Length::Fill)
            }
        } else if emoji_mode && self.osk_emoji_search.is_some() {
            // the emoji search: what's typed, what matches, and letters of its own
            let q = self.osk_emoji_search.clone().unwrap_or_default();
            let hits = osk_emoji::search(&q, 24);
            let tone = self.config.keyboard_emoji_tone;
            let mut results = row![].spacing(2);
            for &e in &hits {
                let e = osk_emoji::toned(e, tone);
                results = results.push(
                    button(text(e).size(24.0))
                        .on_press(Message::OskEmoji(e.to_owned()))
                        .padding([4, 6])
                        .style(move |_, status| button::Style {
                            background: matches!(status, button::Status::Pressed).then_some(Background::Color(key_pressed)),
                            border: Border { radius: 8.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                );
            }
            let results: Element<'_, Message> = if hits.is_empty() {
                container(text(if q.is_empty() { "Type to search emoji" } else { "No emoji found" }).size(13.0).color(p.text_muted))
                    .height(Length::Fixed(40.0))
                    .center_y(Length::Fixed(40.0))
                    .into()
            } else {
                iced::widget::scrollable(results)
                    .direction(iced::widget::scrollable::Direction::Horizontal(
                        iced::widget::scrollable::Scrollbar::new().width(0).scroller_width(0).margin(0),
                    ))
                    .height(Length::Fixed(40.0))
                    .into()
            };
            let header = row![
                enz_icon("search").size(14.0).tint(p.text_muted).into_element(),
                text(if q.is_empty() { " ".to_owned() } else { q.clone() }).size(15.0).color(fg).width(Length::Fill),
                button(text("Done").size(13.0).color(fg))
                    .on_press(Message::OskEmojiSearch(false))
                    .padding([3, 10])
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(mod_bg)),
                        border: Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            let letters = osk_layouts::rows("en", self.config.keyboard_layout);
            let search_key = move |l: &'static str| -> Element<'_, Message> {
                let c = l.chars().next().unwrap_or(' ');
                button(container(text(l).size(17.0).color(fg)).width(Length::Fill).center_x(Length::Fill))
                    .on_press(Message::OskEmojiSearchKey(c))
                    .padding([8, 0])
                    .width(Length::Fill)
                    .style(move |_, status| button::Style {
                        background: Some(Background::Color(match status {
                            button::Status::Pressed => key_pressed,
                            _ => key_bg,
                        })),
                        border: Border { radius: 7.0.into(), ..Default::default() },
                        shadow: key_shadow,
                        ..Default::default()
                    })
                    .into()
            };
            let line = |keys: &'static [&'static str]| keys.iter().fold(row![].spacing(4).width(Length::Fill), |r, k| r.push(search_key(k)));
            let space_del = row![
                button(container(text("space").size(12.0).color(p.text_muted)).width(Length::Fill).center_x(Length::Fill))
                    .on_press(Message::OskEmojiSearchKey(' '))
                    .padding([10, 0])
                    .width(Length::Fixed(52.0))
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(key_bg)),
                        border: Border { radius: 7.0.into(), ..Default::default() },
                        shadow: key_shadow,
                        ..Default::default()
                    }),
                line(letters[2]),
                button(container(enz_icon("delete").size(16.0).tint(fg).into_element()).center_x(Length::Fixed(46.0)))
                    .on_press(Message::OskEmojiSearchKey('\u{8}'))
                    .padding([10, 0])
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(mod_bg)),
                        border: Border { radius: 7.0.into(), ..Default::default() },
                        shadow: key_shadow,
                        ..Default::default()
                    }),
            ]
            .spacing(5)
            .width(Length::Fill);
            column![
                header,
                results,
                line(letters[0]),
                container(line(letters[1])).padding([0, 14]),
                space_del,
            ]
            .spacing(6)
            .width(Length::Fill)
            .height(Length::Fill)
        } else if self.osk_extra == Some(OskExtra::Passwords) {
            column![self.view_osk_passwords(), row4].spacing(6).width(Length::Fill).height(Length::Fill)
        } else if self.osk_extra == Some(OskExtra::Writing) {
            column![self.view_writing_tools(), row4].spacing(6).width(Length::Fill).height(Length::Fill)
        } else if self.osk_extra == Some(OskExtra::Clipboard) {
            // the clipboard panel: the texts copied lately, newest first (dots in a password field)
            let masked = self.osk_ctx.sensitive();
            let mut list = column![].spacing(4).width(Length::Fill);
            for (i, c) in self.osk_clip_history.iter().enumerate() {
                let one_line = c.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut shown: String = if masked { "••••••••".to_owned() } else { one_line.chars().take(90).collect() };
                if !masked && one_line.chars().count() > 90 {
                    shown.push('…');
                }
                list = list.push(
                    button(text(shown).size(13.5).color(fg).wrapping(iced::widget::text::Wrapping::WordOrGlyph))
                        .on_press(Message::OskClipPaste(i))
                        .padding([8, 10])
                        .width(Length::Fill)
                        .style(move |_, status| button::Style {
                            background: Some(Background::Color(match status {
                                button::Status::Pressed => key_pressed,
                                _ => key_bg,
                            })),
                            border: Border { radius: 8.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                );
            }
            let panel: Element<'_, Message> = if self.osk_clip_history.is_empty() {
                container(text("What you copy shows here (kept in memory only)").size(13.0).color(p.text_muted))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            } else {
                crate::mobile_scroll(list).height(Length::Fill).width(Length::Fill).into()
            };
            let bar = row![
                text("Clipboard").size(13.0).color(p.text_muted).width(Length::Fill),
                button(text("Clear").size(13.0).color(fg))
                    .on_press(Message::OskClipClear)
                    .padding([3, 10])
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(mod_bg)),
                        border: Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            ]
            .align_y(Alignment::Center);
            column![bar, panel, row4].spacing(6).width(Length::Fill).height(Length::Fill)
        } else if emoji_mode {
            let tab = self.osk_emoji_tab.min(osk_emoji::TABS.len() - 1);
            let tone = self.config.keyboard_emoji_tone;
            let list: Vec<&str> = match osk_emoji::TABS[tab].1 {
                Some(g) => osk_emoji::group(g).iter().map(|e| osk_emoji::toned(e, tone)).collect(),
                None => self.config.keyboard_recent_emoji.iter().map(String::as_str).collect(),
            };
            const PER_ROW: usize = 8;
            let mut grid = column![].spacing(2).width(Length::Fill);
            if osk_emoji::TABS[tab].1 == Some(emojis::Group::PeopleAndBody) {
                // the skin tone, for every emoji that has one
                let mut tones = row![].spacing(2).width(Length::Fill);
                for (i, t) in osk_emoji::TONES.iter().enumerate() {
                    let on = i as u8 == tone;
                    tones = tones.push(
                        button(container(text(*t).size(20.0)).width(Length::Fill).center_x(Length::Fill))
                            .on_press(Message::OskEmojiTone(i as u8))
                            .padding([4, 0])
                            .width(Length::FillPortion(1))
                            .style(move |_, _| button::Style {
                                background: on.then_some(Background::Color(mod_bg)),
                                border: Border { radius: 8.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    );
                }
                grid = grid.push(tones);
            }
            for chunk in list.chunks(PER_ROW) {
                let mut line = row![].spacing(2).width(Length::Fill);
                for &e in chunk {
                    line = line.push(
                        button(container(text(e).size(25.0)).width(Length::Fill).center_x(Length::Fill))
                            .on_press(Message::OskEmoji(e.to_owned()))
                            .padding([5, 0])
                            .width(Length::FillPortion(1))
                            .style(move |_, status| button::Style {
                                background: matches!(status, button::Status::Pressed).then_some(Background::Color(key_pressed)),
                                border: Border { radius: 8.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    );
                }
                for _ in chunk.len()..PER_ROW {
                    line = line.push(Space::new().width(Length::FillPortion(1)));
                }
                grid = grid.push(line);
            }
            let grid: Element<'_, Message> = if list.is_empty() {
                container(text("Emoji you use show here").size(13.0).color(p.text_muted))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            } else {
                crate::mobile_scroll(grid)
                    .id(iced::widget::Id::new("osk-emoji"))
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .into()
            };
            let mut tabs = row![
                button(container(enz_icon("search").size(15.0).tint(fg).into_element()).width(Length::Fill).center_x(Length::Fill))
                    .on_press(Message::OskEmojiSearch(true))
                    .padding([6, 0])
                    .width(Length::FillPortion(1))
                    .style(move |_, status| button::Style {
                        background: matches!(status, button::Status::Pressed).then_some(Background::Color(key_pressed)),
                        border: Border { radius: 7.0.into(), ..Default::default() },
                        ..Default::default()
                    })
            ]
            .spacing(2)
            .width(Length::Fill)
            .align_y(Alignment::Center);
            for (i, (icon, _)) in osk_emoji::TABS.iter().enumerate() {
                let on = i == tab;
                tabs = tabs.push(
                    button(container(text(*icon).size(16.0)).width(Length::Fill).center_x(Length::Fill))
                        .on_press(Message::OskEmojiTab(i))
                        .padding([5, 0])
                        .width(Length::FillPortion(1))
                        .style(move |_, status| button::Style {
                            background: if on {
                                Some(Background::Color(mod_bg))
                            } else {
                                matches!(status, button::Status::Pressed).then_some(Background::Color(key_pressed))
                            },
                            border: Border { radius: 7.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                );
            }
            if let Some(d) = del_btn.take() {
                tabs = tabs.push(d);
            }
            column![column![grid, tabs].spacing(4).height(Length::Fill), row4].spacing(6).width(Length::Fill)
        } else {
            let keys = column![row1, row2, row3, row4].spacing(6).width(Length::Fill);
            column![top_row, crate::key_grid::grid(keys)].spacing(6).width(Length::Fill)
        };
        let keyboard: Element<'_, Message> = container(body)
        .padding(Padding {
            top: 6.0,
            right: 6.0,
            bottom: 4.0,
            left: 6.0,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border::default(),
            ..Default::default()
        })
        .into();
        // a glide's trail under the finger (drawn only while gliding; always in the tree, so a
        // glide starting doesn't change the widgets under the finger)
        let points = self.osk_glide.clone().unwrap_or_default();
        let trail = iced::widget::canvas(GlideTrail { points, color: accent }).width(Length::Fill).height(Length::Fill);
        iced::widget::stack![keyboard, trail].into()
    }

    /// The on-screen keyboard's keys and modes
    pub(crate) fn update_osk(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ToggleOsk => {
                    if self.osk_window.is_some() {
                        return self.dismiss_osk_window();
                    }
                    let shade_task = self.close_shade_window();
                    let open_task = self.open_osk_window();
                    Task::batch([shade_task, open_task])
                }
                Message::CloseOsk => self.dismiss_osk_window(),
                Message::OskKey(keycode, force_shift) => {
                    const SPACE: u32 = 57;
                    let double_space = keycode == SPACE
                        && !force_shift
                        && self
                            .osk_last_space
                            .is_some_and(|t| t.elapsed() < Duration::from_millis(700));
                    // the word logic: a letter joins the word, a separator ends it (autocorrect,
                    // learning), other keys (arrows, Esc, Tab) start afresh
                    let shift_now = force_shift || self.osk_shift;
                    let mut handled = false;
                    if !double_space {
                        if let Some(l) = osk_layouts::letter_of(keycode) {
                            let l = if shift_now { l.to_ascii_uppercase() } else { l };
                            self.osk_typed_letter(&l.to_string());
                        } else {
                            match osk_key_char(keycode, shift_now) {
                                Some(c) if osk_compose::word_char(c) => self.osk_typed_letter(&c.to_string()),
                                Some(c) => handled = self.osk_word_end(c),
                                None => self.osk_compose.reset(),
                            }
                        }
                    }
                    if handled {
                        self.osk_last_space = None;
                    } else if double_space {
                        // ". " for two spaces in a row (Android / iOS): back over the first space
                        for (code, shift) in [(14, false), (52, false), (SPACE, false)] {
                            bridge::send_command(&BridgeCommand::InputKey { keycode: code, shift });
                        }
                        self.osk_last_space = None;
                        self.osk_compose.end_sentence();
                        // a sentence starts: the next letter is a capital
                        if !self.osk_symbols {
                            self.osk_shift = true;
                        }
                    } else {
                        let shift = force_shift || self.osk_shift;
                        bridge::send_command(&BridgeCommand::InputKey { keycode, shift });
                        self.osk_last_space = (keycode == SPACE).then(Instant::now);
                        if self.osk_shift && !force_shift && !self.osk_caps && keycode != SPACE {
                            self.osk_shift = false;
                        }
                    }
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_refresh()
                }
                Message::OskText(text) => {
                    let text = if self.osk_shift { text.to_uppercase() } else { text };
                    // a letter (ü, й …) joins the word; an emoji ends it
                    if text.chars().all(osk_compose::word_char) {
                        self.osk_typed_letter(&text);
                    } else {
                        self.osk_compose.end_word("");
                    }
                    bridge::send_command(&BridgeCommand::InputText { text });
                    self.osk_last_space = None;
                    if self.osk_shift && !self.osk_caps {
                        self.osk_shift = false;
                    }
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_refresh()
                }
                Message::OskKeyDownAt(label, x, y) => {
                    self.osk_tap = Some((x, y));
                    self.osk_glide = None;
                    self.update(Message::OskKeyDown(label))
                }
                Message::OskGlide(x, y) => {
                    // a slide of more than half a key turns the press into a glide (in fields
                    // with suggestions: the word comes from them)
                    let Some(start) = self.osk_tap else { return Task::none() };
                    let glides = self.osk_strip_on();
                    match self.osk_glide.as_mut() {
                        Some(path) => {
                            if path.last().is_none_or(|p: &(f32, f32)| (p.0 - x).hypot(p.1 - y) > 4.0) {
                                path.push((x, y));
                            }
                        }
                        None if glides && (start.0 - x).hypot(start.1 - y) > 24.0 => {
                            self.osk_glide = Some(vec![start, (x, y)]);
                            self.osk_pressed = None;
                            self.osk_alt = None;
                        }
                        None => {}
                    }
                    Task::none()
                }
                Message::OskSuggestions(req, cands) => {
                    if req != self.osk_gen {
                        return Task::none();
                    }
                    let bold = self.config.keyboard_autocorrect && self.osk_field().autocorrects();
                    let lang = self.config.keyboard_language.clone();
                    let typed = self.osk_compose.word.clone();
                    self.osk_strip = shell_keyboard::strip(&cands)
                        .iter()
                        .map(|c| {
                            c.map(|c| (c.word.clone(), bold && c.autocorrect && osk_predict::may_correct(&lang, &typed, &c.word)))
                                .unwrap_or_default()
                        })
                        .collect();
                    // the emoji the word names, in the right slot ("pizza" → 🍕)
                    if let Some(e) = osk_emoji::for_word(&self.osk_compose.word)
                        && self.osk_strip.len() == 3
                    {
                        self.osk_strip[2] = (osk_emoji::toned(e, self.config.keyboard_emoji_tone).to_owned(), false);
                    }
                    self.osk_cands_for = self.osk_compose.word.clone();
                    self.osk_cands = cands;
                    Task::none()
                }
                Message::OskPick(i) => {
                    let Some((word, _)) = self.osk_strip.get(i).cloned().filter(|w| !w.0.is_empty()) else { return Task::none() };
                    let typed = self.osk_compose.word.clone();
                    // an emoji: it goes after the word, which stays ("pizza 🍕 ")
                    if !word.chars().any(char::is_alphanumeric) {
                        if self.osk_field().learns() && !typed.is_empty() {
                            let ctx = osk_predict::context(&self.osk_compose.prev, self.osk_sentence_start());
                            osk_predict::learn(ctx, typed.clone());
                        }
                        osk_emoji::remember(&mut self.config.keyboard_recent_emoji, &word);
                        desktop_apps::save_config(&self.config);
                        let lead = if typed.is_empty() { "" } else { " " };
                        bridge::send_command(&BridgeCommand::InputText { text: format!("{lead}{word} ") });
                        self.osk_compose.end_word(&typed);
                        self.osk_compose.end_word("");
                        self.osk_compose.correction = None;
                        self.osk_compose.auto_space = true;
                        self.osk_last_space = None;
                        if self.config.keyboard_haptics {
                            bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                        }
                        return self.osk_refresh();
                    }
                    let text = format!("{word} ");
                    if let Some(glided) = self.osk_glided.take().filter(|_| typed.is_empty()) {
                        // another reading of the glide: it takes the glided word's place
                        bridge::send_command(&BridgeCommand::InputReplace { delete: glided.chars().count() as u32 + 1, text });
                    } else if typed.is_empty() {
                        bridge::send_command(&BridgeCommand::InputText { text });
                    } else {
                        bridge::send_command(&BridgeCommand::InputReplace { delete: typed.chars().count() as u32, text });
                    }
                    if self.osk_field().learns() {
                        let ctx = osk_predict::context(&self.osk_compose.prev, self.osk_sentence_start());
                        osk_predict::learn(ctx, word.clone());
                    }
                    self.osk_compose.end_word(&word);
                    self.osk_compose.correction = None;
                    self.osk_compose.auto_space = true;
                    self.osk_last_space = None;
                    if self.osk_shift && !self.osk_caps {
                        self.osk_shift = false;
                    }
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_refresh()
                }
                Message::OskRefresh => self.osk_refresh(),
                Message::OskStripDown(i) => {
                    self.osk_strip_down = Some((i, Instant::now()));
                    Task::none()
                }
                Message::OskStripUp(i) => {
                    let held = self.osk_strip_down.take().filter(|(j, _)| *j == i).map(|(_, at)| at.elapsed());
                    if i == usize::MAX {
                        return Task::none();
                    }
                    match held {
                        Some(d) if d >= Duration::from_millis(500) => {
                            // held: this suggestion goes (Gboard's "remove suggestion")
                            let Some((word, _)) = self.osk_strip.get(i).cloned().filter(|w| w.0.chars().any(char::is_alphabetic)) else {
                                return Task::none();
                            };
                            osk_predict::block(word.to_lowercase());
                            if word.to_lowercase() != word {
                                osk_predict::block(word);
                            }
                            bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
                            self.osk_refresh()
                        }
                        Some(_) => self.update(Message::OskPick(i)),
                        None => Task::none(),
                    }
                }
                Message::OskPasteClip => {
                    let Some((clip, _)) = self.osk_clip.take() else { return Task::none() };
                    self.osk_compose.end_word("");
                    bridge::send_command(&BridgeCommand::InputText { text: clip });
                    self.osk_last_space = None;
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_refresh()
                }
                Message::OskClipPaste(i) => {
                    let Some(clip) = self.osk_clip_history.get(i).cloned() else { return Task::none() };
                    self.osk_clip = None;
                    self.osk_compose.end_word("");
                    bridge::send_command(&BridgeCommand::InputText { text: clip });
                    self.osk_extra = None;
                    self.osk_last_space = None;
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_refresh()
                }
                Message::OskClipClear => {
                    self.osk_clip_history.clear();
                    self.osk_clip = None;
                    Task::none()
                }
                Message::OskEmojiTab(i) => {
                    self.osk_emoji_tab = i.min(osk_emoji::TABS.len() - 1);
                    iced::widget::operation::snap_to(
                        iced::widget::Id::new("osk-emoji"),
                        iced::widget::operation::RelativeOffset::START,
                        iced::widget::operation::Animation::Instant,
                    )
                }
                Message::OskEmojiSearch(open) => {
                    self.osk_emoji_search = open.then(String::new);
                    Task::none()
                }
                Message::OskEmojiSearchKey(c) => {
                    if let Some(q) = self.osk_emoji_search.as_mut() {
                        if c == '\u{8}' {
                            q.pop();
                        } else if q.chars().count() < 30 {
                            q.push(c);
                        }
                    }
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    Task::none()
                }
                Message::OskEmojiTone(t) => {
                    self.config.keyboard_emoji_tone = t.min(5);
                    desktop_apps::save_config(&self.config);
                    Task::none()
                }
                Message::OskEmoji(e) => {
                    osk_emoji::remember(&mut self.config.keyboard_recent_emoji, &e);
                    desktop_apps::save_config(&self.config);
                    self.osk_compose.end_word("");
                    bridge::send_command(&BridgeCommand::InputText { text: e });
                    self.osk_last_space = None;
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_refresh()
                }
                Message::OskToggleTools => {
                    self.osk_tools = !self.osk_tools;
                    Task::none()
                }
                Message::OskKeyDown(label) => {
                    self.osk_alt = None;
                    self.osk_pressed = Some(label.clone());
                    let at = Instant::now();
                    self.osk_pressed_at = Some(at);
                    if osk_alternates(&label).is_empty() {
                        return Task::none();
                    }
                    Task::perform(
                        async { tokio::time::sleep(Duration::from_millis(420)).await },
                        move |()| Message::OskKeyHold(label.clone(), at),
                    )
                }
                Message::OskKeyHold(label, at) => {
                    if self.osk_pressed.as_deref() == Some(label.as_str()) && self.osk_pressed_at == Some(at) {
                        self.osk_alt = Some(label);
                        if self.config.keyboard_haptics {
                            bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
                        }
                    }
                    Task::none()
                }
                Message::OskKeyTap(code, shift) => {
                    self.osk_pressed = None;
                    if let Some(path) = self.osk_glide.take() {
                        return self.osk_glide_done(path);
                    }
                    // a hold showed the alternates: the lift leaves them up to choose from
                    if self.osk_alt.is_some() {
                        return Task::none();
                    }
                    self.update(Message::OskKey(code, shift))
                }
                Message::OskNextLanguage => {
                    let langs = &self.config.keyboard_languages;
                    if langs.len() > 1 {
                        let i = langs.iter().position(|l| *l == self.config.keyboard_language).unwrap_or(0);
                        self.config.keyboard_language = langs[(i + 1) % langs.len()].clone();
                        desktop_apps::save_config(&self.config);
                        self.osk_symbols = false;
                        self.osk_extra = None;
                        self.osk_compose.reset();
                        self.osk_prepare();
                        // (the new language's predictions; the engine swaps its order in a moment)
                        let refresh = self.osk_refresh();
                        let later = Task::perform(async { tokio::time::sleep(Duration::from_millis(250)).await }, |()| Message::OskRefresh);
                        return Task::batch([refresh, later]);
                    }
                    Task::none()
                }
                Message::OskTextTap(text) => {
                    self.osk_pressed = None;
                    if let Some(path) = self.osk_glide.take() {
                        return self.osk_glide_done(path);
                    }
                    if self.osk_alt.is_some() {
                        return Task::none();
                    }
                    self.update(Message::OskText(text))
                }
                Message::OskKeyUp => {
                    self.osk_pressed = None;
                    self.osk_alt = None;
                    Task::none()
                }
                Message::OskAltChosen(text) => {
                    self.osk_alt = None;
                    self.osk_pressed = None;
                    self.update(Message::OskText(text))
                }
                Message::OskSpaceDown(x) => {
                    self.osk_space = Some(SpaceHold { x0: x, last: x, cursor: false });
                    Task::none()
                }
                Message::OskSpaceDrag(x) => {
                    const SLIDE: f32 = 18.0;
                    const STEP: f32 = 12.0;
                    if let Some(mut hold) = self.osk_space {
                        if !hold.cursor && (x - hold.x0).abs() > SLIDE {
                            hold.cursor = true;
                            // (the cursor moves away from the word)
                            self.osk_compose.reset();
                            hold.last = x;
                            if self.config.keyboard_haptics {
                                bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
                            }
                        }
                        if hold.cursor {
                            while x - hold.last >= STEP {
                                bridge::send_command(&BridgeCommand::InputKey { keycode: 106, shift: false });
                                hold.last += STEP;
                            }
                            while hold.last - x >= STEP {
                                bridge::send_command(&BridgeCommand::InputKey { keycode: 105, shift: false });
                                hold.last -= STEP;
                            }
                        }
                        self.osk_space = Some(hold);
                    }
                    Task::none()
                }
                Message::OskSpaceUp => match self.osk_space.take() {
                    // a tap: the space (and its double-space ". ")
                    Some(hold) if !hold.cursor => self.update(Message::OskKey(57, false)),
                    _ => Task::none(),
                },
                Message::OskDeleteDown => {
                    // right after an autocorrection: what was typed comes back (and stays)
                    let correction = self.osk_compose.correction.clone();
                    if let osk_compose::Back::Revert { delete, text, typed } = self.osk_compose.backspace() {
                        bridge::send_command(&BridgeCommand::InputReplace { delete, text });
                        if let Some(c) = correction {
                            osk_predict::reverted(typed, c.corrected);
                        }
                        if self.config.keyboard_haptics {
                            bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
                        }
                        self.osk_last_space = None;
                        return self.osk_refresh();
                    }
                    bridge::send_command(&BridgeCommand::InputKey { keycode: 14, shift: false });
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_last_space = None;
                    let since = Instant::now();
                    self.osk_delete_held = Some(since);
                    let repeat = Task::perform(
                        async { tokio::time::sleep(Duration::from_millis(450)).await },
                        move |()| Message::OskDeleteRepeat(since),
                    );
                    Task::batch([repeat, self.osk_refresh()])
                }
                Message::OskDeleteRepeat(chain) => {
                    // a lost lift never deletes for ever
                    match self.osk_delete_held {
                        Some(since) if since == chain && since.elapsed() < Duration::from_secs(10) => {
                            // held on: after 1.5 s whole words go (iOS, Gboard), when the field
                            // tells its text
                            let words = since.elapsed() >= Duration::from_millis(1500) && self.osk_ctx.has_text && self.osk_pad_shown().is_none();
                            let n = if words { last_word_len(&self.osk_ctx.before) } else { 1 };
                            for _ in 0..n {
                                bridge::send_command(&BridgeCommand::InputKey { keycode: 14, shift: false });
                                self.osk_compose.backspace();
                            }
                            if words {
                                // (the field's next report catches up; until then, ours)
                                let keep = self.osk_ctx.before.chars().count().saturating_sub(n);
                                self.osk_ctx.before = self.osk_ctx.before.chars().take(keep).collect();
                            }
                            Task::perform(
                                async move { tokio::time::sleep(Duration::from_millis(if words { 220 } else { 70 })).await },
                                move |()| Message::OskDeleteRepeat(chain),
                            )
                        }
                        Some(since) if since == chain => {
                            self.osk_delete_held = None;
                            Task::none()
                        }
                        _ => Task::none(),
                    }
                }
                Message::OskDeleteUp => {
                    self.osk_delete_held = None;
                    Task::none()
                }
                Message::OskExtra(extra) => {
                    self.osk_extra = extra;
                    if extra.is_some() {
                        self.osk_symbols = false;
                    }
                    self.osk_emoji_search = None;
                    if extra == Some(OskExtra::Passwords) {
                        // (fresh each time: the Passwords app may have changed them)
                        return self.update(Message::Passwords(crate::passwords::PwMsg::Load));
                    }
                    if extra == Some(OskExtra::Emoji) {
                        // the recent ones first, once there are some
                        self.osk_emoji_tab = if self.config.keyboard_recent_emoji.is_empty() { 1 } else { 0 };
                        return iced::widget::operation::snap_to(
                            iced::widget::Id::new("osk-emoji"),
                            iced::widget::operation::RelativeOffset::START,
                            iced::widget::operation::Animation::Instant,
                        );
                    }
                    Task::none()
                }
                Message::OskToggleShift => {
                    // a second tap soon after the first locks it (caps lock); a tap on a lock ends it
                    let quick = self
                        .osk_shift_at
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(400));
                    if self.osk_caps {
                        self.osk_caps = false;
                        self.osk_shift = false;
                    } else if self.osk_shift && quick {
                        self.osk_caps = true;
                    } else {
                        self.osk_shift = !self.osk_shift;
                    }
                    self.osk_shift_at = Some(Instant::now());
                    Task::none()
                }
                Message::OskToggleSymbols2 => {
                    self.osk_symbols2 = !self.osk_symbols2;
                    Task::none()
                }
                Message::OskToggleSymbols => {
                    self.osk_symbols = !self.osk_symbols;
                    self.osk_pressed = None;
                    self.osk_symbols2 = false;
                    self.osk_extra = None;
                    self.osk_shift = false;
                    self.osk_caps = false;
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}

/// A glide's path over the keys: a stroke that fades towards its start
struct GlideTrail {
    /// In the letter grid (osk_key_rects), whose top is below the strip
    points: Vec<(f32, f32)>,
    color: Color,
}

impl<M> iced::widget::canvas::Program<M> for GlideTrail {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{Frame, Path, Stroke, LineCap, LineJoin};
        // the grid's top in the window: padding, the strip and the gap under it
        const TOP: f32 = 6.0 + 25.0 + 6.0;
        let n = self.points.len();
        if n < 2 {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        // the last 40 points, older ones fainter and thinner
        let from = n.saturating_sub(40);
        for i in (from + 1)..n {
            let (a, b) = (self.points[i - 1], self.points[i]);
            let t = (i - from) as f32 / (n - from) as f32;
            frame.stroke(
                &Path::line(Point::new(a.0, a.1 + TOP), Point::new(b.0, b.1 + TOP)),
                Stroke::default()
                    .with_width(2.0 + 5.0 * t)
                    .with_color(Color { a: 0.25 + 0.6 * t, ..self.color })
                    .with_line_cap(LineCap::Round)
                    .with_line_join(LineJoin::Round),
            );
        }
        vec![frame.into_geometry()]
    }
}

/// The gap between letter keys (rows of eleven or twelve keys get narrower gaps)
pub(crate) fn osk_row_spacing(keys: usize) -> f32 {
    if keys > 10 { 3.0 } else { 4.0 }
}

/// What a key of the US keymap types (the separators the word logic needs)
fn osk_key_char(code: u32, shift: bool) -> Option<char> {
    Some(match (code, shift) {
        (57, _) => ' ',
        (28, _) => '\n',
        (52, false) => '.',
        (51, false) => ',',
        (53, true) => '?',
        (2, true) => '!',
        (39, true) => ':',
        (39, false) => ';',
        (40, false) => '\'',
        (40, true) => '"',
        (12, false) => '-',
        (c @ 2..=10, false) => char::from(b'1' + (c - 2) as u8),
        (11, false) => '0',
        _ => return None,
    })
}

impl PhoneShell {
    /// The letter keys' rectangles (label, x, y, w, h) in the keyboard's own pixels, as view_osk
    /// lays them out: the touch model's geometry and each tap's origin
    pub(crate) fn osk_key_rects(&self) -> [Vec<(&'static str, f32, f32, f32, f32)>; 3] {
        const PAD: f32 = 6.0;
        const KEY_H: f32 = 38.0;
        const ROW_GAP: f32 = 6.0;
        let w = crate::screen::w() - 2.0 * PAD;
        let rows = osk_layouts::rows(&self.config.keyboard_language, self.config.keyboard_layout);
        let mut out: [Vec<(&'static str, f32, f32, f32, f32)>; 3] = Default::default();
        for (r, keys) in rows.iter().enumerate() {
            let n = keys.len().max(1) as f32;
            let gap = osk_row_spacing(keys.len());
            let (start, avail, gap) = match r {
                1 => {
                    let inset = if rows[1].len() < rows[0].len() { 14.0 } else { 0.0 };
                    (inset, w - 2.0 * inset, gap)
                }
                // between the shift key (46) and Delete (46), 4 apart
                2 => (50.0, w - 46.0 - 46.0 - 8.0, 4.0),
                _ => (0.0, w, gap),
            };
            let kw = (avail - gap * (n - 1.0)) / n;
            let y = r as f32 * (KEY_H + ROW_GAP);
            for (i, k) in keys.iter().enumerate() {
                out[r].push((k, PAD + start + i as f32 * (kw + gap), y, kw, KEY_H));
            }
        }
        out
    }

    /// The touch model gets the letter keys' rectangles (the keyboard opening, a language change)
    pub(crate) fn osk_sync_layout(&mut self) {
        let rects = self.osk_key_rects();
        let sig = format!("{}|{}|{}", self.config.keyboard_language, self.config.keyboard_layout, crate::screen::w());
        if self.osk_layout_sent == sig {
            return;
        }
        let keys: Vec<(char, f32, f32, f32, f32)> = rects
            .iter()
            .flatten()
            .filter_map(|(l, x, y, w, h)| l.chars().next().map(|c| (c, *x, *y, *w, *h)))
            .collect();
        if osk_predict::set_layout_px(keys) {
            self.osk_layout_sent = sig;
        }
    }

    pub(crate) fn reset_osk_press(&mut self) {
        self.osk_pressed = None;
        self.osk_pressed_at = None;
        self.osk_alt = None;
        self.osk_glide = None;
        self.osk_tap = None;
        self.osk_space = None;
        self.osk_delete_held = None;
        self.osk_last_space = None;
    }

    /// The keyboard opens: the engine gets its languages (the current one first) and the keys
    pub(crate) fn osk_prepare(&mut self) {
        self.reset_osk_press();
        self.osk_symbols = self.osk_pad().is_some();
        self.osk_symbols2 = false;
        self.osk_extra = None;
        self.osk_emoji_search = None;
        self.osk_compose.reset();
        self.osk_strip.clear();
        // (the field as it is now: its text isn't resent until it changes)
        bridge::send_command(&BridgeCommand::RequestTextContext);
        let mut langs = vec![self.config.keyboard_language.clone()];
        langs.extend(self.config.keyboard_languages.iter().filter(|l| **l != self.config.keyboard_language).cloned());
        if langs != self.osk_langs_sent && osk_predict::ready() {
            osk_predict::set_languages(langs.clone());
            self.osk_langs_sent = langs;
        }
        self.osk_sync_layout();
    }

    pub(crate) fn osk_field(&self) -> shell_keyboard::Field {
        osk_predict::field(self.osk_ctx.purpose, self.osk_ctx.sensitive())
    }

    /// Suggestions show: the setting on, a field that takes them, and the app telling its text
    /// (not a web address: words are noise there)
    pub(crate) fn osk_strip_on(&self) -> bool {
        self.config.keyboard_suggestions
            && self.osk_ctx.active
            && self.osk_ctx.has_text
            && self.osk_field().suggests()
            && !self.osk_url_like()
    }

    /// The field holds a web address (most apps don't say a field is one: its text tells)
    pub(crate) fn osk_url_like(&self) -> bool {
        if self.osk_field() == shell_keyboard::Field::Url {
            return true;
        }
        let t = format!("{}{}", self.osk_ctx.before, self.osk_ctx.after);
        !t.is_empty() && !t.contains(char::is_whitespace) && (t.contains("://") || t.starts_with("www.") || (t.contains('.') && t.contains('/')))
    }

    /// The three suggestions over the keys (the likeliest in the middle, bold when space will
    /// put it in), each a tap to put it in
    pub(crate) fn osk_strip_view(&self) -> Element<'_, Message> {
        let p = self.palette();
        let fg = p.text;
        let muted = p.text_muted;
        let pressed = p.surface_selected;
        // voice typing: listening (how loud, Cancel, Done) or recognising, in the strip's place
        if self.dictation.busy() {
            let accent = p.accent;
            let listening = self.dictation_level();
            // word by word: the words so far (their end, as much as fits)
            let label = match (listening, self.dictation_heard()) {
                (Some(_), Some(words)) => {
                    let n = words.chars().count();
                    if n > 34 { format!("…{}", words.chars().skip(n - 33).collect::<String>()) } else { words }
                }
                (Some(_), None) => "Listening…".to_owned(),
                _ => "Typing what you said…".to_owned(),
            };
            let meter: Element<'_, Message> = match listening {
                Some(level) => {
                    // five bars, as tall as the voice is loud
                    let mut bars = row![].spacing(3).align_y(Alignment::Center);
                    for i in 0..5 {
                        let h = 4.0 + 14.0 * (level * (1.0 + i as f32 * 0.35)).min(1.0) * if i % 2 == 0 { 1.0 } else { 0.7 };
                        bars = bars.push(container(Space::new()).width(Length::Fixed(3.0)).height(Length::Fixed(h)).style(move |_| container::Style {
                            background: Some(Background::Color(accent)),
                            border: Border { radius: 2.0.into(), ..Default::default() },
                            ..Default::default()
                        }));
                    }
                    bars.into()
                }
                None => enz_icon("loader").size(13.0).tint(muted).into_element(),
            };
            let small = |icon: &'static str, msg: Message, tint: Color| {
                button(container(enz_icon(icon).size(14.0).tint(tint).into_element()).center_x(Length::Fixed(30.0)))
                    .on_press(msg)
                    .padding([5, 2])
                    .style(move |_, st| button::Style {
                        background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    })
            };
            let mut r = row![
                small("x", Message::DictateCancel, muted),
                container(
                    row![enz_icon("mic").size(13.0).tint(accent).into_element(), text(label).size(13.5).color(fg), meter]
                        .spacing(8)
                        .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .center_x(Length::Fill),
            ]
            .spacing(2)
            .height(Length::Fixed(25.0))
            .align_y(Alignment::Center);
            if listening.is_some() {
                r = r.push(small("check", Message::DictateToggle, accent));
            }
            return r.into();
        }
        let mut r = row![].spacing(0).width(Length::Fill).align_y(Alignment::Center);
        let clip = self.osk_clip_offer();
        if let Some(clip) = clip {
            // the copied text, to paste (a password field shows dots)
            let shown: String = if self.osk_ctx.sensitive() {
                "••••••••".to_owned()
            } else {
                let one_line = clip.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut s: String = one_line.chars().take(40).collect();
                if one_line.chars().count() > 40 {
                    s.push('…');
                }
                s
            };
            let chip_bg = Color { a: 0.12, ..fg };
            r = r.push(
                button(
                    row![
                        enz_icon(if self.osk_clip_is_code { "key-round" } else { "clipboard" }).size(12.0).tint(muted).into_element(),
                        text(shown).size(13.5).color(fg).wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .on_press(Message::OskPasteClip)
                .padding([3, 10])
                .style(move |_, st| button::Style {
                    background: Some(Background::Color(if matches!(st, button::Status::Pressed) { pressed } else { chip_bg })),
                    border: Border { radius: 12.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
            r = r.push(Space::new().width(Length::Fill));
        }
        for i in (0..3).filter(|_| clip.is_none()) {
            if i > 0 {
                r = r.push(container(Space::new()).width(Length::Fixed(1.0)).height(Length::Fixed(16.0)).style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.25, ..muted })),
                    ..Default::default()
                }));
            }
            let cell: Element<'_, Message> = match self.osk_strip.get(i).filter(|w| !w.0.is_empty()) {
                Some((word, auto)) => {
                    let t = text(word.clone())
                        .size(14.5)
                        .color(fg)
                        .wrapping(iced::widget::text::Wrapping::None)
                        .font(if *auto { iced::Font { weight: iced::font::Weight::Bold, ..iced::Font::DEFAULT } } else { iced::Font::DEFAULT });
                    // a tap picks it; held for half a second, it's removed
                    let down = self.osk_strip_down.is_some_and(|(j, _)| j == i);
                    iced::widget::mouse_area(
                        container(t)
                            .width(Length::Fill)
                            .center_x(Length::Fill)
                            .clip(true)
                            .padding([4, 2])
                            .style(move |_| container::Style {
                                background: down.then_some(Background::Color(pressed)),
                                border: Border { radius: 6.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                    )
                    .on_press(Message::OskStripDown(i))
                    .on_release(Message::OskStripUp(i))
                    // (dragged off: neither picked nor removed)
                    .on_exit(Message::OskStripUp(usize::MAX))
                    .into()
                }
                None => container(Space::new()).width(Length::Fill).into(),
            };
            r = r.push(cell);
        }
        // the tools row (Esc, Tab, arrows …) instead
        let tools = button(container(enz_icon("chevrons-left-right").size(13.0).tint(muted).into_element()).center_x(Length::Fixed(30.0)))
            .on_press(Message::OskToggleTools)
            .padding([5, 2])
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                border: Border { radius: 6.0.into(), ..Default::default() },
                ..Default::default()
            });
        // the keyboard away
        let hide = button(container(enz_icon("chevron-down").size(14.0).tint(muted).into_element()).center_x(Length::Fixed(30.0)))
            .on_press(Message::CloseOsk)
            .padding([5, 2])
            .style(move |_, st| button::Style {
                background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                border: Border { radius: 6.0.into(), ..Default::default() },
                ..Default::default()
            });
        // voice typing (not in a password field)
        let mut strip = row![tools, r].spacing(2).height(Length::Fixed(25.0)).align_y(Alignment::Center);
        if self.dictation_ok && self.config.keyboard_voice && !self.osk_ctx.sensitive() {
            strip = strip.push(
                button(container(enz_icon("mic").size(14.0).tint(muted).into_element()).center_x(Length::Fixed(30.0)))
                    .on_press(Message::DictateToggle)
                    .padding([5, 2])
                    .style(move |_, st| button::Style {
                        background: matches!(st, button::Status::Pressed).then_some(Background::Color(pressed)),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        strip.push(hide).into()
    }

    /// Text copied within the last minute, offered in the strip while no word is being typed
    pub(crate) fn osk_clip_offer(&self) -> Option<&str> {
        self.osk_clip
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(60))
            .filter(|_| self.osk_compose.word.is_empty())
            .map(|(t, _)| t.as_str())
    }

    /// Ask for suggestions for the word being typed (or the next word), off the UI thread
    pub(crate) fn osk_refresh(&mut self) -> Task<Message> {
        // (typing ends the copied text's offer)
        if !self.osk_compose.word.is_empty() {
            self.osk_clip = None;
        }
        if !self.osk_strip_on() {
            self.osk_strip.clear();
            self.osk_cands.clear();
            return Task::none();
        }
        self.osk_gen = self.osk_gen.wrapping_add(1);
        let req = self.osk_gen;
        let word = self.osk_compose.word.clone();
        let taps = self.osk_compose.taps.clone();
        let start = self.osk_sentence_start();
        let ctx = osk_predict::context(&self.osk_compose.prev, start);
        let field = self.osk_field();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    if word.is_empty() { osk_predict::predict_next(&ctx, field) } else { osk_predict::suggest(&word, &taps, &ctx, field) }
                })
                .await
                .unwrap_or_default()
            },
            move |c| Message::OskSuggestions(req, c),
        )
    }

    /// A sentence starts where the word being typed starts
    fn osk_sentence_start(&self) -> bool {
        if !self.osk_ctx.has_text {
            return self.osk_compose.prev.is_empty();
        }
        let before = &self.osk_ctx.before;
        let cut = before.len().saturating_sub(self.osk_compose.word.len());
        let head = if before.is_char_boundary(cut) && before[cut..] == self.osk_compose.word { &before[..cut] } else { before.as_str() };
        osk_compose::sentence_start(head)
    }

    /// Auto capitals: shift on at a sentence's start (the user's own shift stays as it is)
    fn osk_auto_caps(&mut self) {
        let field_ok = matches!(self.osk_field(), shell_keyboard::Field::Normal | shell_keyboard::Field::Name);
        if !self.config.keyboard_auto_caps || !field_ok || self.osk_caps || self.osk_symbols || !self.osk_compose.word.is_empty() {
            return;
        }
        let start = if self.osk_ctx.has_text { osk_compose::sentence_start(&self.osk_ctx.before) } else { false };
        if start && !self.osk_shift {
            self.osk_shift = true;
            self.osk_auto_shift = true;
        } else if !start && self.osk_auto_shift {
            self.osk_shift = false;
            self.osk_auto_shift = false;
        }
    }

    /// The focused field changed (the app's text-input): its text and kind
    pub(crate) fn osk_context_changed(&mut self, ctx: bridge::TextContext) -> Task<Message> {
        // another kind of field, or none: the word starts afresh (a first report for the field
        // the keyboard opened on keeps what was typed: sync follows it)
        let focus_changed = !ctx.active || (self.osk_ctx.active && ctx.purpose != self.osk_ctx.purpose);
        let new_field = ctx.active && (!self.osk_ctx.active || self.osk_ctx.purpose != ctx.purpose);
        self.osk_ctx = ctx;
        // The context can arrive after the keyboard opens. Do not reset a manual
        // switch to letters on every surrounding-text update.
        if new_field {
            self.osk_symbols = self.osk_pad().is_some();
            self.osk_symbols2 = false;
            self.osk_sync_layout();
        }
        if focus_changed {
            self.reset_osk_press();
            self.osk_compose.reset();
            self.osk_tools = false;
        }
        let (word, prev) = (self.osk_compose.word.clone(), self.osk_compose.prev.clone());
        if self.osk_ctx.has_text {
            self.osk_compose.sync(&self.osk_ctx.before);
        }
        self.osk_auto_caps();
        if focus_changed || word != self.osk_compose.word || prev != self.osk_compose.prev || self.osk_strip.is_empty() {
            return self.osk_refresh();
        }
        Task::none()
    }

    /// A glide ended: its likeliest word goes in (with a space after it, as a picked suggestion),
    /// the other readings wait in the strip
    fn osk_glide_done(&mut self, path: Vec<(f32, f32)>) -> Task<Message> {
        self.osk_tap = None;
        let start = self.osk_sentence_start();
        let ctx = osk_predict::context(&self.osk_compose.prev, start);
        let cands = osk_predict::decode_gesture(&path, &ctx);
        let Some(best) = cands.first() else { return Task::none() };
        let mut word = best.word.clone();
        if self.osk_caps {
            word = word.to_uppercase();
        } else if self.osk_shift {
            let mut cs = word.chars();
            word = cs.next().map(|f| f.to_uppercase().chain(cs).collect()).unwrap_or_default();
        }
        // (after a word typed by taps, a space first)
        let lead = if self.osk_compose.word.is_empty() { "" } else { " " };
        bridge::send_command(&BridgeCommand::InputText { text: format!("{lead}{word} ") });
        if !lead.is_empty() {
            let typed = self.osk_compose.word.clone();
            self.osk_compose.end_word(&typed);
        }
        if self.osk_field().learns() {
            osk_predict::learn(ctx, word.clone());
        }
        self.osk_compose.end_word(&word);
        self.osk_compose.correction = None;
        self.osk_compose.auto_space = true;
        self.osk_glided = Some(word.clone());
        if self.osk_shift && !self.osk_caps {
            self.osk_shift = false;
        }
        self.osk_auto_shift = false;
        // the strip: the other readings (tap one to swap it in)
        self.osk_gen = self.osk_gen.wrapping_add(1);
        self.osk_strip = shell_keyboard::strip(&cands).iter().map(|c| c.map(|c| (c.word.clone(), false)).unwrap_or_default()).collect();
        self.osk_cands.clear();
        self.osk_cands_for.clear();
        if self.config.keyboard_haptics {
            bridge::send_command(&BridgeCommand::Haptic { ms: 8 });
        }
        Task::none()
    }

    /// A letter (or digit) went into the word
    fn osk_typed_letter(&mut self, s: &str) {
        self.osk_glided = None;
        let at = self.osk_tap.take();
        self.osk_compose.letter(s, at);
        self.osk_auto_shift = false;
    }

    /// A space, punctuation or a new line ends the word: autocorrect it (when sure), learn it,
    /// and say whether the separator was typed here already (a picked word's space taken back)
    fn osk_word_end(&mut self, sep: char) -> bool {
        let word = self.osk_compose.word.clone();
        let field = self.osk_field();
        let start = self.osk_sentence_start();
        let ctx = osk_predict::context(&self.osk_compose.prev, start);
        let mut done = false;
        // a picked suggestion's space: punctuation takes its place ("word, ")
        if self.osk_compose.auto_space && word.is_empty() && ",.!?;:".contains(sep) {
            bridge::send_command(&BridgeCommand::InputReplace { delete: 1, text: format!("{sep} ") });
            self.osk_compose.auto_space = false;
            done = true;
        }
        let mut final_word = word.clone();
        if !word.is_empty() && sep != '\'' && sep != '-' {
            if self.config.keyboard_autocorrect && field.autocorrects() && self.osk_strip_on() {
                let cands = if self.osk_cands_for == word { self.osk_cands.clone() } else { osk_predict::suggest(&word, &self.osk_compose.taps, &ctx, field) };
                let lang = self.config.keyboard_language.clone();
                if let Some(best) = cands
                    .first()
                    .filter(|c| c.autocorrect && c.word != word && osk_predict::may_correct(&lang, &word, &c.word))
                {
                    bridge::send_command(&BridgeCommand::InputReplace { delete: word.chars().count() as u32, text: best.word.clone() });
                    final_word = best.word.clone();
                    self.osk_compose.correction = Some(osk_compose::Correction { typed: word.clone(), corrected: final_word.clone(), sep: sep.to_string() });
                }
            }
            if field.learns() && self.osk_strip_on() {
                osk_predict::learn(ctx, final_word.clone());
            }
        }
        if !word.is_empty() || !done {
            if matches!(sep, '.' | '!' | '?' | '\n') {
                let keep = self.osk_compose.correction.take();
                self.osk_compose.end_sentence();
                self.osk_compose.correction = keep;
            } else if sep == ' ' || sep == ',' || sep == ';' || sep == ':' {
                self.osk_compose.end_word(&final_word);
            } else if sep != '\'' && sep != '-' {
                self.osk_compose.end_word("");
            }
        }
        done
    }
}

/// How many characters the last word before the caret takes, with the spaces after it (at least 1)
fn last_word_len(before: &str) -> usize {
    let chars: Vec<char> = before.chars().collect();
    let mut i = chars.len();
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    if i > 0 && !osk_compose::word_char(chars[i - 1]) {
        // punctuation goes on its own
        i -= 1;
    } else {
        while i > 0 && osk_compose::word_char(chars[i - 1]) {
            i -= 1;
        }
    }
    (chars.len() - i).max(1)
}

#[cfg(test)]
mod delete_tests {
    use super::last_word_len;

    #[test]
    fn words() {
        assert_eq!(last_word_len("hello world"), 5);
        assert_eq!(last_word_len("hello world  "), 7);
        assert_eq!(last_word_len("end."), 1);
        assert_eq!(last_word_len("für"), 3);
        assert_eq!(last_word_len(""), 1);
    }
}
