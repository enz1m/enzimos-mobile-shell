//! The number pad: the keyboard's page for fields that hold numbers. The digits keep one place
//! in every field; what stands beside them follows what the field takes.

use super::*;

/// What a number field takes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pad {
    /// A calculation: digits, the decimal sign and the four operators
    Expression,
    /// A number with a sign and decimals
    Amount,
    /// Digits only: a port, a quantity, a code
    Digits,
    Phone,
    Date,
    Time,
    DateTime,
}

/// A key: what it shows and what it types
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadKey {
    /// A key of the US keymap (with shift)
    Code(&'static str, u32, bool),
    /// Text put in as it is
    Text(&'static str),
    /// The region's decimal sign
    Decimal,
}

impl Pad {
    /// The pad for a field (text-input's content purpose); none: the letters
    pub(crate) fn of(purpose: u32, app_id: &str) -> Option<Pad> {
        Some(match purpose {
            2 | 9 => Pad::Digits,
            // text-input has no purpose for a calculation: the calculator's fields all take one
            3 if is_calculator(app_id) => Pad::Expression,
            3 => Pad::Amount,
            4 => Pad::Phone,
            10 => Pad::Date,
            11 => Pad::Time,
            12 => Pad::DateTime,
            _ => return None,
        })
    }

    /// The column beside the digits, top to bottom
    pub(crate) fn side(self) -> Option<[PadKey; 4]> {
        use PadKey::*;
        match self {
            Pad::Expression => Some([Text("÷"), Text("×"), Code("−", 12, false), Code("+", 13, true)]),
            Pad::Phone => Some([Code("+", 13, true), Code("*", 9, true), Code("#", 4, true), Code("-", 12, false)]),
            Pad::DateTime => Some([Code("/", 53, false), Code(":", 39, true), Code("-", 12, false), Code("␣", 57, false)]),
            _ => None,
        }
    }

    /// The keys left and right of the 0 (it takes the room of a missing one)
    pub(crate) fn around_zero(self) -> (Option<PadKey>, Option<PadKey>) {
        use PadKey::*;
        match self {
            Pad::Expression => (None, Some(Decimal)),
            Pad::Amount => (Some(Code("−", 12, false)), Some(Decimal)),
            Pad::Digits => (None, None),
            Pad::Phone => (None, Some(Code(",", 51, false))),
            Pad::Date => (Some(Code("-", 12, false)), Some(Code("/", 53, false))),
            Pad::Time => (None, Some(Code(":", 39, true))),
            Pad::DateTime => (None, Some(Code(".", 52, false))),
        }
    }
}

fn is_calculator(app_id: &str) -> bool {
    app_id.to_lowercase().contains("calculator")
}

/// The region's decimal sign ("." or ",")
fn decimal_sign() -> &'static str {
    use enzui_core::localization::{self, LocaleCategory};
    let locale = localization::current().locale_for(LocaleCategory::Numeric);
    let comma = "1.5".parse().ok().and_then(|n| locale.format_decimal(&n).ok()).is_some_and(|s| s.contains(','));
    if comma { "," } else { "." }
}

impl PhoneShell {
    /// The focused field's number pad, if it has one
    pub(crate) fn osk_pad(&self) -> Option<Pad> {
        if !self.osk_ctx.active {
            return None;
        }
        let app = self.hw.windows.iter().find(|w| w.active && !w.ghost).map_or("", |w| w.app_id.as_str());
        Pad::of(self.osk_ctx.purpose, app)
    }

    /// The number pad is what shows (not the letters or a panel)
    pub(crate) fn osk_pad_shown(&self) -> Option<Pad> {
        self.osk_pad().filter(|_| self.osk_symbols && self.osk_extra.is_none())
    }

    /// Four rows of `row_h`: the digits, what the field takes beside them, and the rail with
    /// Delete, hide, the letters and Return
    pub(crate) fn view_osk_pad(&self, pad: Pad, row_h: f32) -> Element<'_, Message> {
        const GAP: f32 = 6.0;
        const RAIL: f32 = 60.0;
        let p = self.palette();
        let scale = |px: f32| enzui_theme::text_scale::ui_px(px).clamp(px, px * 1.3);
        let columns = if pad.side().is_some() { 4.0 } else { 3.0 };
        let digits_w = crate::screen::w() - 12.0 - RAIL - GAP;
        let key_w = (digits_w - GAP * (columns - 1.0)) / columns;
        let shadow = Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if self.is_dark() { 0.35 } else { 0.14 }),
            offset: Vector::new(0.0, 1.5),
            blur_radius: 1.0,
        };
        let cap = move |face: Element<'static, Message>, w: f32, fill: Color| {
            container(face).center_x(Length::Fixed(w)).center_y(Length::Fixed(row_h)).style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border { radius: 8.0.into(), ..Default::default() },
                shadow,
                ..Default::default()
            })
        };
        // the operators: the modifiers' surface with a breath of the accent
        let mix = |a: Color, b: Color, t: f32| Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t);
        let operator_bg = mix(p.surface, p.accent, 0.1);
        let decimal = decimal_sign();
        let key = |k: PadKey, w: f32, fill: Color, ink: Color| -> Element<'static, Message> {
            let (label, tap) = match k {
                PadKey::Code(l, code, shift) => (l, Message::OskKeyTap(code, shift)),
                PadKey::Text(l) => (l, Message::OskTextTap(l.to_owned())),
                PadKey::Decimal => (decimal, Message::OskKeyTap(if decimal == "," { 51 } else { 52 }, false)),
            };
            // (a name of its own: a letter key's held alternates don't apply here)
            let id = format!("pad {label}");
            let fill = if self.osk_pressed.as_deref() == Some(id.as_str()) { p.surface_selected } else { fill };
            let face = text(label)
                .size(scale(23.0))
                .color(ink)
                .font(iced::Font { weight: iced::font::Weight::Medium, ..iced::Font::DEFAULT });
            iced::widget::mouse_area(cap(face.into(), w, fill))
                .on_press(Message::OskKeyDown(id))
                .on_release(tap)
                .on_exit(Message::OskKeyUp)
                .into()
        };
        let digit = |d: u32, w: f32| {
            const LABELS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
            key(PadKey::Code(LABELS[d as usize], if d == 0 { 11 } else { d + 1 }, false), w, p.surface_elevated, p.text)
        };
        let accent_ink = p.on_accent();
        let rail = |row: usize| -> Element<'static, Message> {
            let icon = |name: &'static str, ink: Color| enz_icon(name).size(22.0).tint(ink).into_element::<Message>();
            let press = |id: &'static str, face: Element<'static, Message>, msg: Message, fill: Color, held: Color| -> Element<'static, Message> {
                let fill = if self.osk_pressed.as_deref() == Some(id) { held } else { fill };
                iced::widget::mouse_area(cap(face, RAIL, fill))
                    .on_press(Message::OskKeyDown(id.to_owned()))
                    .on_release(msg)
                    .on_exit(Message::OskKeyUp)
                    .into()
            };
            match row {
                0 => {
                    let fill = if self.osk_delete_held.is_some() { p.surface_selected } else { p.surface };
                    iced::widget::mouse_area(cap(icon("delete", p.text), RAIL, fill))
                        .on_press(Message::OskDeleteDown)
                        .on_release(Message::OskDeleteUp)
                        .on_exit(Message::OskDeleteUp)
                        .into()
                }
                1 => press("pad hide", icon("chevron-down", p.text), Message::CloseOsk, p.surface, p.surface_selected),
                2 => press(
                    "pad letters",
                    text("ABC").size(scale(14.0)).color(p.text).into(),
                    Message::OskToggleSymbols,
                    p.surface,
                    p.surface_selected,
                ),
                _ => press("pad return", icon("corner-down-left", accent_ink), Message::OskKeyTap(28, false), p.accent, p.accent_pressed),
            }
        };
        let mut rows = iced::widget::column![].spacing(GAP).width(Length::Fill);
        for r in 0..4usize {
            let mut line = row![].spacing(GAP);
            if r < 3 {
                for c in 1..=3 {
                    line = line.push(digit(r as u32 * 3 + c, key_w));
                }
            } else {
                let (left, right) = pad.around_zero();
                let free = [left, right].iter().filter(|k| k.is_none()).count() as f32;
                if let Some(k) = left {
                    line = line.push(key(k, key_w, p.surface, p.text));
                }
                line = line.push(digit(0, key_w + free * (key_w + GAP)));
                if let Some(k) = right {
                    line = line.push(key(k, key_w, p.surface_elevated, p.text));
                }
            }
            if let Some(side) = pad.side() {
                let (fill, ink) = if pad == Pad::Expression {
                    (operator_bg, crate::chrome_style::legible(operator_bg, p.accent))
                } else {
                    (p.surface, p.text)
                };
                line = line.push(key(side[r], key_w, fill, ink));
            }
            rows = rows.push(line.push(rail(r)));
        }
        rows.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_get_their_pad() {
        assert_eq!(Pad::of(2, ""), Some(Pad::Digits));
        assert_eq!(Pad::of(9, ""), Some(Pad::Digits));
        assert_eq!(Pad::of(3, "org.example.Budget"), Some(Pad::Amount));
        assert_eq!(Pad::of(3, "dev.enzim.Calculator"), Some(Pad::Expression));
        assert_eq!(Pad::of(4, ""), Some(Pad::Phone));
        // text, passwords, addresses and terminals keep the letters, in the calculator too
        for purpose in [0, 1, 5, 6, 7, 8, 13] {
            assert_eq!(Pad::of(purpose, "dev.enzim.Calculator"), None);
        }
    }

    #[test]
    fn only_what_the_field_takes() {
        // a port or a code: no sign, no decimals, no operators
        assert_eq!(Pad::Digits.around_zero(), (None, None));
        assert_eq!(Pad::Digits.side(), None);
        assert_eq!(Pad::Amount.side(), None);
        assert_eq!(Pad::Amount.around_zero().1, Some(PadKey::Decimal));
        assert!(Pad::Expression.side().is_some());
    }
}
