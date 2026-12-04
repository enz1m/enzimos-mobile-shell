//! First start: a few screens before Home on a phone just installed (an earlier install, whose
//! settings exist already, never sees them): Wi-Fi, light or dark, Phone Link and AI, the
//! gestures. Each step can be skipped; everything is in Settings afterwards.

use super::*;
use iced::widget::column;
use enzui_core::theme_file::document::ModePreference;

#[derive(Debug, Clone)]
pub enum WelcomeMsg {
    Next,
    Back,
    Done,
    Open(SettingsPage),
}

const STEPS: usize = 5;

impl PhoneShell {
    pub(crate) fn update_welcome(&mut self, m: WelcomeMsg) -> Task<Message> {
        match m {
            WelcomeMsg::Next => self.welcome_step = (self.welcome_step + 1).min(STEPS - 1),
            WelcomeMsg::Back => self.welcome_step = self.welcome_step.saturating_sub(1),
            WelcomeMsg::Done => {
                self.config.welcomed = true;
                desktop_apps::save_config(&self.config);
            }
            // (Settings opens as its app; the welcome waits where it was)
            WelcomeMsg::Open(page) => return self.update(Message::OpenBuiltin(BuiltinView::Settings(page))),
        }
        Task::none()
    }

    pub(crate) fn view_welcome(&self) -> Element<'_, Message> {
        let p = self.palette();
        let step = self.welcome_step.min(STEPS - 1);
        let title = |t: &str| text(t.to_owned()).size(28.0).color(p.text);
        let body = |t: &str| text(t.to_owned()).size(15.0).color(p.text_muted);
        let content: Element<'_, Message> = match step {
            0 => column![
                self.enzimos_mark(96.0),
                title("Welcome to enzimOS"),
                body("Linux apps and your Android apps, side by side, on this phone. A few things to set up: each can wait for later."),
            ]
            .spacing(16)
            .align_x(Alignment::Center)
            .into(),
            1 => column![
                title("Wi-Fi"),
                body(&if let Some(ssid) = self.hw.wifi_ssid.as_ref().filter(|s| self.hw.wifi_enabled && !s.is_empty()) {
                    format!("Connected to {ssid}.")
                } else {
                    "Connect to a network for updates, the Store and Phone Link.".to_owned()
                }),
                self.st_button(Some("wifi"), "Choose a network", StTone::Normal, Message::Welcome(WelcomeMsg::Open(SettingsPage::Network))),
            ]
            .spacing(16)
            .into(),
            2 => column![
                title("Light or dark"),
                body("Change it any time in Settings → Appearance, or on a schedule."),
                self.st_segmented(vec![
                    (Some("sun"), "Light".to_owned(), !self.is_dark(), Message::SetThemeMode(ModePreference::Light)),
                    (Some("moon"), "Dark".to_owned(), self.is_dark(), Message::SetThemeMode(ModePreference::Dark)),
                ]),
            ]
            .spacing(16)
            .into(),
            3 => column![
                title("Your computer and AI"),
                body("Phone Link pairs this phone with an enzimOS computer: notifications, clipboard, files and texts there. AI adds writing tools and Ask, on the phone or a provider you choose. Both are off until you turn them on."),
                self.st_button(Some("monitor-smartphone"), "Phone Link", StTone::Normal, Message::Welcome(WelcomeMsg::Open(SettingsPage::PhoneLink))),
                self.st_button(Some("sparkles"), "AI", StTone::Normal, Message::Welcome(WelcomeMsg::Open(SettingsPage::Ai))),
            ]
            .spacing(16)
            .into(),
            _ => column![
                title("Getting around"),
                body("Swipe up from the bottom edge: Home. Swipe up and hold: your open apps."),
                body("Swipe down from the top right: Control Center and notifications."),
                body("Swipe up on Home, or tap Search: every app, and search inside the phone."),
            ]
            .spacing(14)
            .into(),
        };
        let dots = row((0..STEPS).map(|i| {
            let on = i == step;
            let c = if on { p.accent } else { Color { a: 0.25, ..p.text } };
            container(Space::new())
                .width(Length::Fixed(if on { 18.0 } else { 7.0 }))
                .height(Length::Fixed(7.0))
                .style(move |_| container::Style { background: Some(Background::Color(c)), border: Border { radius: 4.0.into(), ..Default::default() }, ..Default::default() })
                .into()
        }))
        .spacing(6);
        let last = step == STEPS - 1;
        let mut buttons = row![].spacing(10).align_y(Alignment::Center);
        if step > 0 {
            buttons = buttons.push(self.st_button(None, "Back", StTone::Normal, Message::Welcome(WelcomeMsg::Back)));
        } else {
            buttons = buttons.push(self.st_button(None, "Skip", StTone::Normal, Message::Welcome(WelcomeMsg::Done)));
        }
        buttons = buttons.push(self.st_button(
            None,
            if last { "Start" } else if step == 0 { "Get started" } else { "Next" },
            StTone::Accent,
            Message::Welcome(if last { WelcomeMsg::Done } else { WelcomeMsg::Next }),
        ));
        container(
            column![
                Space::new().height(Length::Fixed(self.status_bar_h() + 40.0)),
                container(content).width(Length::Fill).height(Length::Fill),
                dots,
                buttons,
                Space::new().height(Length::Fixed(NAV_BAR_H + 24.0)),
            ]
            .spacing(22)
            .align_x(Alignment::Center),
        )
        .padding([0, 28])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style { background: Some(Background::Color(p.background)), ..Default::default() })
        .into()
    }
}
