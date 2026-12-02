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
        let key_btn = move |label: String, keycode: u32, force_shift: bool| -> Element<'_, Message> {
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
            iced::widget::mouse_area(face)
                .on_press(Message::OskKeyDown(label))
                .on_release(Message::OskKeyTap(keycode, force_shift))
                .into()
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
        let aux_row = row![
            accent_toggle,
            aux_btn("Esc", 1, false),
            aux_btn("Tab", 15, false),
            aux_btn("/", 53, false),
            aux_btn("-", 12, false),
            aux_btn("|", 43, true),
            aux_btn("←", 105, false),
            aux_btn("↓", 108, false),
            aux_btn("↑", 103, false),
            aux_btn("→", 106, false),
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
        ]
        .spacing(4)
        .width(Length::Fill);

        let make_row = |keys: &[(&str, u32, bool)]| -> Element<'_, Message> {
            let mut r = row![].spacing(4).width(Length::Fill);
            for &(lbl, code, fshift) in keys {
                let text_lbl = if !self.osk_symbols && self.osk_shift {
                    lbl.to_uppercase()
                } else {
                    lbl.to_owned()
                };
                r = r.push(key_btn(text_lbl, code, fshift));
            }
            r.into()
        };

        // Settings → Languages & input: QWERTY, QWERTZ or AZERTY
        let layout = (self.config.keyboard_layout as usize).min(OSK_LETTERS.len() - 1);
        let row1: Element<'_, Message> = if self.osk_symbols {
            make_row(&[
                ("1", 2, false), ("2", 3, false), ("3", 4, false), ("4", 5, false), ("5", 6, false),
                ("6", 7, false), ("7", 8, false), ("8", 9, false), ("9", 10, false), ("0", 11, false),
            ])
        } else {
            make_row(OSK_LETTERS[layout].0)
        };

        let row2_inner: Element<'_, Message> = if self.osk_symbols {
            make_row(&[
                ("-", 12, false), ("/", 53, false), (":", 39, true), (";", 39, false), ("(", 10, true),
                (")", 11, true), ("$", 5, true), ("&", 8, true), ("@", 3, true),
            ])
        } else {
            make_row(OSK_LETTERS[layout].1)
        };
        // nine keys sit half a key in from the edges; AZERTY's ten fill the row
        let inset = if self.osk_symbols || OSK_LETTERS[layout].1.len() < 10 { 14 } else { 0 };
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
            Some(OskExtra::Emoji) => Some(OSK_EMOJI),
            Some(OskExtra::Accents) => Some(OSK_ACCENTS),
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

        let shift_active = self.osk_shift;
        let shift_btn = button(
            container(
                enz_icon(if self.osk_caps { "arrow-big-up-dash" } else { "arrow-big-up" })
                    .size(16.0)
                    .tint(if shift_active { Color::WHITE } else { fg })
                    .into_element(),
            )
            .width(Length::Fixed(42.0))
            .center_x(Length::Fixed(42.0)),
        )
        .on_press(Message::OskToggleShift)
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
        let r3_keys: &[(&str, u32, bool)] = if extra_keys.is_some() {
            &[]
        } else if self.osk_symbols {
            &[
                ("?", 53, true), ("!", 2, true), ("'", 40, false), ("\"", 40, true),
                ("_", 12, true), ("=", 13, false), ("+", 13, true),
            ]
        } else {
            OSK_LETTERS[layout].2
        };
        for &(lbl, code, fshift) in r3_keys {
            let text_lbl = if !self.osk_symbols && self.osk_shift {
                lbl.to_uppercase()
            } else {
                lbl.to_owned()
            };
            row3 = row3.push(key_btn(text_lbl, code, fshift));
        }
        row3 = row3.push(del_btn);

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
                text(if cursoring { "◀  cursor  ▶" } else { "space" })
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
        let period: Element<'_, Message> = container(key_btn(".".to_owned(), 52, false)).width(Length::Fixed(32.0)).into();
        let comma: Element<'_, Message> = container(key_btn(",".to_owned(), 51, false)).width(Length::Fixed(32.0)).into();
        let row4 = row![sym_btn, emoji_btn, comma, space_btn, period, ret_btn]
            .spacing(5)
            .width(Length::Fill);

        container(
            column![aux_row, row1, row2, row3, row4]
                .spacing(6)
                .width(Length::Fill),
        )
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
        .into()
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
                    if double_space {
                        // ". " for two spaces in a row (Android / iOS): back over the first space
                        for (code, shift) in [(14, false), (52, false), (SPACE, false)] {
                            bridge::send_command(&BridgeCommand::InputKey { keycode: code, shift });
                        }
                        self.osk_last_space = None;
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
                    Task::none()
                }
                Message::OskText(text) => {
                    let text = if self.osk_shift { text.to_uppercase() } else { text };
                    bridge::send_command(&BridgeCommand::InputText { text });
                    self.osk_last_space = None;
                    if self.osk_shift && !self.osk_caps {
                        self.osk_shift = false;
                    }
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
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
                    // a hold showed the alternates: the lift leaves them up to choose from
                    if self.osk_alt.is_some() {
                        return Task::none();
                    }
                    self.update(Message::OskKey(code, shift))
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
                    bridge::send_command(&BridgeCommand::InputKey { keycode: 14, shift: false });
                    if self.config.keyboard_haptics {
                        bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                    }
                    self.osk_last_space = None;
                    let since = Instant::now();
                    self.osk_delete_held = Some(since);
                    Task::perform(
                        async { tokio::time::sleep(Duration::from_millis(450)).await },
                        move |()| Message::OskDeleteRepeat(since),
                    )
                }
                Message::OskDeleteRepeat(chain) => {
                    // a lost lift never deletes for ever
                    match self.osk_delete_held {
                        Some(since) if since == chain && since.elapsed() < Duration::from_secs(10) => {
                            bridge::send_command(&BridgeCommand::InputKey { keycode: 14, shift: false });
                            Task::perform(
                                async { tokio::time::sleep(Duration::from_millis(70)).await },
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
                Message::OskToggleSymbols => {
                    self.osk_symbols = !self.osk_symbols;
                    self.osk_extra = None;
                    self.osk_shift = false;
                    self.osk_caps = false;
                    Task::none()
                }
            _ => Task::none(),
        }
    }
}

type OskRow = &'static [(&'static str, u32, bool)];

/// The letter rows of each layout: (label, evdev key code, shifted). A letter keeps its own key
/// code wherever it sits (the compositor's keymap is US), so only the places change
const OSK_LETTERS: [(OskRow, OskRow, OskRow); 3] = [
    (
        &[("q", 16, false), ("w", 17, false), ("e", 18, false), ("r", 19, false), ("t", 20, false), ("y", 21, false), ("u", 22, false), ("i", 23, false), ("o", 24, false), ("p", 25, false)],
        &[("a", 30, false), ("s", 31, false), ("d", 32, false), ("f", 33, false), ("g", 34, false), ("h", 35, false), ("j", 36, false), ("k", 37, false), ("l", 38, false)],
        &[("z", 44, false), ("x", 45, false), ("c", 46, false), ("v", 47, false), ("b", 48, false), ("n", 49, false), ("m", 50, false)],
    ),
    (
        &[("q", 16, false), ("w", 17, false), ("e", 18, false), ("r", 19, false), ("t", 20, false), ("z", 44, false), ("u", 22, false), ("i", 23, false), ("o", 24, false), ("p", 25, false)],
        &[("a", 30, false), ("s", 31, false), ("d", 32, false), ("f", 33, false), ("g", 34, false), ("h", 35, false), ("j", 36, false), ("k", 37, false), ("l", 38, false)],
        &[("y", 21, false), ("x", 45, false), ("c", 46, false), ("v", 47, false), ("b", 48, false), ("n", 49, false), ("m", 50, false)],
    ),
    (
        &[("a", 30, false), ("z", 44, false), ("e", 18, false), ("r", 19, false), ("t", 20, false), ("y", 21, false), ("u", 22, false), ("i", 23, false), ("o", 24, false), ("p", 25, false)],
        &[("q", 16, false), ("s", 31, false), ("d", 32, false), ("f", 33, false), ("g", 34, false), ("h", 35, false), ("j", 36, false), ("k", 37, false), ("l", 38, false), ("m", 50, false)],
        &[("w", 17, false), ("x", 45, false), ("c", 46, false), ("v", 47, false), ("b", 48, false), ("n", 49, false)],
    ),
];

#[cfg(test)]
mod layout_tests {
    use super::OSK_LETTERS;

    #[test]
    fn every_layout_has_each_letter_once_with_its_own_code() {
        let us: std::collections::HashMap<&str, u32> =
            [OSK_LETTERS[0].0, OSK_LETTERS[0].1, OSK_LETTERS[0].2].concat().iter().map(|k| (k.0, k.1)).collect();
        assert_eq!(us.len(), 26);
        for l in OSK_LETTERS {
            let keys = [l.0, l.1, l.2].concat();
            assert_eq!(keys.len(), 26);
            for (label, code, _) in keys {
                assert_eq!(us[label], code, "{label}");
            }
        }
    }
}
