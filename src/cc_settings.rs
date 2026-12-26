//! Control Center tile layout (desktop parity with the enzimOS `controls` layout; iOS Control
//! Center / Pixel Quick Settings editing): which quick tiles show, and in what order.

use super::*;
use iced::widget::{Space, button, column, container, row, text};

/// (id, icon, label)
pub const CC_TILES: &[(&str, &str, &str)] = &[
    ("torch", "flashlight", "Torch"),
    ("rotate", "rotate-cw", "Rotate"),
    ("flight", "plane", "Flight"),
    ("dark", "moon", "Dark"),
    ("night", "sunset", "Night Light"),
    ("dnd", "bell-off", "Focus"),
    ("data", "signal", "Mobile Data"),
    ("saver", "battery-low", "Battery Saver"),
    ("shot", "camera", "Screenshot"),
    ("rec", "circle-dot", "Screen record"),
];

impl PhoneShell {
    /// One compact Control Center tile by id (None for unknown ids)
    pub(crate) fn cc_tile(&self, id: &str) -> Option<Element<'_, Message>> {
        Some(match id {
            "torch" => self.view_compact_qs_tile(
                "flashlight",
                "Torch",
                self.hw.flashlight_on,
                Color::from_rgb8(0xF5, 0x9E, 0x0B),
                Message::ToggleFlashlight,
            ),
            "rotate" => self.view_compact_qs_tile(
                "rotate-cw",
                "Rotate",
                self.hw.auto_rotate,
                Color::from_rgb8(0x10, 0xB9, 0x81),
                Message::ToggleAutoRotate,
            ),
            "flight" => self.view_compact_qs_tile(
                "plane",
                "Flight",
                self.hw.airplane_mode,
                Color::from_rgb8(0xEA, 0x58, 0x0C),
                Message::ToggleAirplane,
            ),
            "dark" => self.view_compact_qs_tile(
                if self.mtheme.is_dark() { "moon" } else { "sun" },
                if self.mtheme.is_dark() { "Dark" } else { "Light" },
                self.mtheme.is_dark(),
                Color::from_rgb8(0x8B, 0x5C, 0xF6),
                Message::ToggleTheme,
            ),
            "night" => self.view_compact_qs_tile(
                "sunset",
                "Night",
                self.hw.night_light,
                Color::from_rgb8(0xF9, 0x73, 0x16),
                Message::ToggleNightLight,
            ),
            "dnd" => self.view_compact_qs_tile(
                "bell-off",
                "Focus",
                self.hw.dnd_enabled,
                Color::from_rgb8(0x63, 0x66, 0xF1),
                Message::ToggleDnd,
            ),
            "data" => self.view_compact_qs_tile(
                "signal",
                "Data",
                self.hw.mobile_data_enabled,
                Color::from_rgb8(0x22, 0xC5, 0x5E),
                Message::ToggleMobileData,
            ),
            "saver" => self.view_compact_qs_tile(
                "battery-low",
                "Saver",
                self.config.battery_saver,
                Color::from_rgb8(0xFF, 0xD6, 0x0A),
                Message::ToggleBatterySaver,
            ),
            // an action, not a switch: never lit
            "shot" => self.view_compact_qs_tile(
                "camera",
                "Screenshot",
                false,
                Color::from_rgb8(0x0E, 0xA5, 0xE9),
                Message::TakeScreenshot,
            ),
            // lit while it counts down or records; a tap opens its options, or stops
            "rec" => self.view_compact_qs_tile(
                "circle-dot",
                match self.rec_state {
                    screen_record::State::Idle => "Record",
                    screen_record::State::Countdown(_) => "Cancel",
                    screen_record::State::Stopping => "Saving",
                    _ => "Stop",
                },
                self.rec_state.busy() || self.rec_sheet,
                Color::from_rgb8(0xEF, 0x44, 0x44),
                Message::ScreenRecordTile,
            ),
            _ => return None,
        })
    }

    /// Settings → Control Center
    pub(crate) fn view_cc_settings(&self) -> Element<'_, Message> {
        let p = self.palette();
        let toks = mobile_pref_row_tokens();
        let enabled = &self.config.cc_tiles;

        // Included tiles, in order, with reorder arrows
        let mut included = column![].spacing(2).width(Length::Fill);
        for (i, id) in enabled.iter().enumerate() {
            let Some((_, icon, label)) = CC_TILES.iter().find(|(t, _, _)| t == id) else { continue };
            if i > 0 {
                included = included.push(self.st_divider());
            }
            let arrow = |glyph: &'static str, dir: i32, active: bool| -> Element<'_, Message> {
                let mut b = button(
                    container(enz_icon(glyph).size(16.0).tint(if active { p.text } else { p.text_subtle }).into_element())
                        .width(Length::Fixed(44.0))
                        .height(Length::Fixed(44.0))
                        .center_x(Length::Fixed(44.0))
                        .center_y(Length::Fixed(44.0)),
                )
                .padding(0)
                .style(|_, _| button::Style { background: None, ..Default::default() });
                if active {
                    b = b.on_press(Message::MoveCcTile(id.clone(), dir));
                }
                b.into()
            };
            included = included.push(
                row![
                    button(
                        container(enz_icon("circle-minus").size(20.0).tint(p.danger).into_element())
                            .width(Length::Fixed(44.0))
                            .height(Length::Fixed(44.0))
                            .center_x(Length::Fixed(44.0))
                            .center_y(Length::Fixed(44.0)),
                    )
                    .on_press(Message::ToggleCcTile(id.clone()))
                    .padding(0)
                    .style(|_, _| button::Style { background: None, ..Default::default() }),
                    enz_icon(icon).size(17.0).tint(p.text_muted).into_element(),
                    text(*label).size(14.5).color(p.text).width(Length::Fill),
                    arrow("chevron-up", -1, i > 0),
                    arrow("chevron-down", 1, i + 1 < enabled.len()),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .padding([2, 0]),
            );
        }
        if enabled.is_empty() {
            included = included.push(text("No quick controls").size(13.0).color(p.text_muted));
        }

        // Available (not included) tiles
        let mut more = column![].spacing(2).width(Length::Fill);
        let mut any_more = false;
        for (id, icon, label) in CC_TILES.iter().filter(|(t, _, _)| !enabled.iter().any(|e| e == t)) {
            if any_more {
                more = more.push(self.st_divider());
            }
            any_more = true;
            more = more.push(
                enz_preferences_row(*label)
                    .icon(icon)
                    .tokens(toks)
                    .switch(false, move |_| Message::ToggleCcTile((*id).to_owned()))
                    .into_element(),
            );
        }

        let below = self.config.cc_notifications_below;
        let layout = enz_preferences_group(
            enz_preferences_row("Notifications below controls")
                .subtitle(if below {
                    "One page: pull down anywhere for controls and notifications."
                } else {
                    "Two pages: pull down from the top right for notifications, anywhere else for controls."
                })
                .icon("bell")
                .tokens(toks)
                .switch(below, Message::SetCcNotificationsBelow)
                .into_element(),
        )
        .bordered(true)
        .into_element();

        let mut col = column![
            self.st_section("Layout"),
            layout,
            self.st_section("Quick controls"),
            enz_preferences_group(included).bordered(true).into_element(),
            self.st_note("Shown under Wi-Fi and Bluetooth in Control Center, four per row. Use the arrows to reorder."),
        ]
        .spacing(8);
        if any_more {
            col = col
                .push(self.st_section("More controls"))
                .push(enz_preferences_group(more).bordered(true).into_element())
                .push(self.st_note("Turn one on to add it to Control Center."));
        }
        col = col
            .push(Space::new().height(Length::Fixed(8.0)))
            .push(self.st_card(self.st_action_row("refresh-cw", "Reset to default", Some("Torch, Rotate, Flight, Dark, Focus, Saver, Screenshot and Record".to_owned()), StTone::Accent, Message::ResetCcTiles)));
        col.into()
    }
}
