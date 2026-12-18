//! Settings → Connected Devices → App Link: this phone's Android apps in windows on a PC on the
//! same Wi-Fi (the phone's `AppStream` server, the PC's `enzim-applink` client; tools/applink).

use super::*;
use iced::widget::{column, container};

/// The phone's address on the LAN (no packet is sent: the route the system would pick)
fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

/// The pairing code the server made (it appears a moment after App Link is first turned on)
fn pairing_code() -> Option<String> {
    let t = std::fs::read_to_string("/androidcache/applink.token").ok()?;
    let t = t.trim().to_owned();
    (t.len() >= 6).then_some(t)
}

impl PhoneShell {
    /// Desktop mode: a monitor on a DisplayLink dock shows a full desktop (the enzimOS desktop
    /// shell in a nested compositor) and this phone's open apps as its windows
    pub(crate) fn desktop_mode_group(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        let row = enz_preferences_row("Desktop mode")
            .subtitle("Use a monitor on a DisplayLink dock as a desktop")
            .icon("monitor")
            .tokens(toks)
            .switch(self.config.desktop_mode, |_| Message::ToggleDesktopMode)
            .into_element();
        column![
            self.st_section("Desktop"),
            enz_preferences_group(column![row]).bordered(true).into_element(),
            container(
                enz_text("Plug in the dock with a monitor, keyboard and mouse: the screen dims, the monitor shows a desktop and your open apps become its windows.")
                    .size(TextSize::Caption)
                    .tone(TextTone::Muted)
                    .into_element(),
            )
            .padding([0, 8]),
        ]
        .spacing(8)
        .into()
    }

    pub(crate) fn app_link_group(&self) -> Element<'_, Message> {
        let toks = mobile_pref_row_tokens();
        let on = self.config.app_link;
        let mut col = column![
            enz_preferences_row("Apps on your computer")
                .subtitle("Open this phone's Android apps in windows on a PC on the same Wi-Fi")
                .icon("monitor-smartphone")
                .tokens(toks)
                .switch(on, |_| Message::ToggleAppLink)
                .into_element(),
        ]
        .spacing(2);
        if on {
            let ip = lan_ip().unwrap_or_else(|| "Not on Wi-Fi".to_owned());
            let code = pairing_code().unwrap_or_else(|| "…".to_owned());
            col = col
                .push(self.st_divider())
                .push(enz_preferences_row("Address").subtitle(ip).icon("wifi").tokens(toks).into_element())
                .push(self.st_divider())
                .push(
                    enz_preferences_row("Pairing code")
                        .subtitle(code)
                        .icon("key-round")
                        .tokens(toks)
                        .action("New code", Message::AppLinkNewCode)
                        .into_element(),
                );
        }
        let mut page = column![self.st_section("App Link"), enz_preferences_group(col).bordered(true).into_element()].spacing(8);
        if on {
            page = page.push(
                container(
                    enz_text("On the PC open App Link (enzim-applink), then enter this address and code once. Each app opens in its own window; resize it and the app follows.")
                        .size(TextSize::Caption)
                        .tone(TextTone::Muted)
                        .into_element(),
                )
                .padding([0, 8]),
            );
        }
        page.into()
    }
}
