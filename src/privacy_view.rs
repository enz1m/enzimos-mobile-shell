//! Privacy indicators (camera / microphone / location in use by an Android app).
//!
//! Android's own dots are off (the compositor turns SystemUI's indicators off and watches
//! app ops instead); the shell shows them iOS-style: a green dot for the camera, an orange
//! dot for the microphone and a location arrow in the status bar, and who is using what at the
//! top of Control Center.

use super::*;
use iced::widget::{column, container, row, text};

pub(crate) const CAMERA_GREEN: Color = Color { r: 0.204, g: 0.780, b: 0.349, a: 1.0 };
pub(crate) const MIC_ORANGE: Color = Color { r: 1.0, g: 0.584, b: 0.0, a: 1.0 };
pub(crate) const LOCATION_BLUE: Color = Color { r: 0.039, g: 0.518, b: 1.0, a: 1.0 };

fn dot(c: Color, d: f32) -> Element<'static, Message> {
    container(iced::widget::Space::new())
        .width(Length::Fixed(d))
        .height(Length::Fixed(d))
        .style(move |_| container::Style {
            background: Some(Background::Color(c)),
            border: Border { radius: (d / 2.0).into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

impl PhoneShell {
    fn privacy_has(&self, kind: &str) -> bool {
        self.hw.privacy.iter().any(|u| u.kind == kind)
    }

    /// Status bar: location arrow, then one dot (camera beats microphone, as on iOS)
    pub(crate) fn view_privacy_status(&self) -> Option<Element<'_, Message>> {
        if self.hw.privacy.is_empty() {
            return None;
        }
        let mut r = row![].spacing(5).align_y(Alignment::Center);
        if self.privacy_has("location") {
            r = r.push(enz_icon("navigation").size(11.0).tint(LOCATION_BLUE).into_element());
        }
        if self.privacy_has("camera") {
            r = r.push(dot(CAMERA_GREEN, 7.0));
        } else if self.privacy_has("mic") {
            r = r.push(dot(MIC_ORANGE, 7.0));
        }
        Some(r.into())
    }

    /// Control Center: "Camera · Firefox" lines for everything in use
    pub(crate) fn view_privacy_cc(&self) -> Option<Element<'_, Message>> {
        if self.hw.privacy.is_empty() {
            return None;
        }
        let p = self.palette();
        let mut col = column![].spacing(6);
        for kind in ["camera", "mic", "location"] {
            let apps: Vec<&str> = self
                .hw
                .privacy
                .iter()
                .filter(|u| u.kind == kind)
                .map(|u| u.app.as_str())
                .collect();
            if apps.is_empty() {
                continue;
            }
            let (icon, name, color) = match kind {
                "camera" => ("camera", "Camera", CAMERA_GREEN),
                "mic" => ("mic", "Microphone", MIC_ORANGE),
                _ => ("navigation", "Location", LOCATION_BLUE),
            };
            col = col.push(
                row![
                    enz_icon(icon).size(13.0).tint(color).into_element(),
                    text(name).size(13.0).color(color),
                    text("·").size(13.0).color(p.text_muted),
                    text(apps.join(", ")).size(13.0).color(p.text),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        let border = p.border;
        let bg = p.surface;
        Some(
            container(col)
                .padding([9, 14])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.55, ..bg })),
                    border: Border { color: border, width: 1.0, radius: 14.0.into() },
                    ..Default::default()
                })
                .into(),
        )
    }
}
