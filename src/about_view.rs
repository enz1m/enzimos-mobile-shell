//! Settings → About Phone (iOS "About" / Pixel "About phone"): header card + grouped facts
//! with values right-aligned. Everything is read from /proc or statvfs (no process spawns).

use super::*;
use iced::widget::{column, container, row, text};

fn meminfo_kb(key: &str) -> Option<u64> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    t.lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
}

fn gb(bytes: f64) -> String {
    format!("{:.1} GB", bytes / 1_073_741_824.0)
}

fn storage(path: &str) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(path).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let total = st.f_blocks as u64 * st.f_frsize as u64;
    let free = st.f_bavail as u64 * st.f_frsize as u64;
    Some((total, free))
}

fn uptime() -> String {
    let secs = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .unwrap_or(0.0) as u64;
    let (d, h, m) = (secs / 86400, (secs % 86400) / 3600, (secs % 3600) / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else {
        format!("{h}h {m}m")
    }
}

impl PhoneShell {
    pub(crate) fn fact_row<'a>(&self, label: &'a str, value: String) -> Element<'a, Message> {
        let p = self.palette();
        use enzui_widgets::text_measure::{MeasureTypography, enz_text_measure_width};
        let label_size = enzui_theme::text_scale::ui_px(14.5);
        let value_size = enzui_theme::text_scale::ui_px(14.0);
        let width = |s: &str, px| enz_text_measure_width(s, MeasureTypography::new(TextSize::Body)
            .pin_size_px(px).font_family(iced::Font::DEFAULT.family));
        // Outer page inset, group padding and the row's own padding.
        let stack = width(label, label_size) + width(&value, value_size) + 12.0 > screen::w() - 2.0 * (16.0 + 12.0 + 14.0);
        let label = text(label).size(label_size).color(p.text);
        let value = text(value).size(value_size).color(p.text_muted);
        if stack {
            column![label, value.width(Length::Fill)].spacing(4).padding([11, 14]).into()
        } else {
            row![label.width(Length::Fill), value].spacing(12).align_y(Alignment::Center)
                .padding([11, 14]).into()
        }
    }

    /// The enzimOS mark (the particle sphere), ink for the current theme
    pub(crate) fn enzimos_mark<'a>(&self, size: f32) -> Element<'a, Message> {
        image(brand_handle(!self.is_dark(), Brand::Mark))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into()
    }

    pub(crate) fn view_about<'a>(&'a self) -> Element<'a, Message> {
        let p = self.palette();
        let model = if self.hw.device_model.is_empty() { "Phone".to_owned() } else { self.hw.device_model.clone() };
        let header = container(
            column![
                self.enzimos_mark(84.0),
                Space::new().height(Length::Fixed(4.0)),
                image(brand_handle(!self.is_dark(), Brand::Lockup)).width(Length::Fixed(150.0)),
                text("Mobile").size(enzui_theme::text_scale::ui_px(14.0)).color(p.text_muted),
                Space::new().height(Length::Fixed(6.0)),
                text(format!("{model} · Android {}", self.hw.android_version)).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text_muted),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding([24, 16])
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            border: Border { radius: 20.0.into(), ..Default::default() },
            ..Default::default()
        });

        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| "—".into());
        let mem_total = meminfo_kb("MemTotal:").unwrap_or(0) as f64 * 1024.0;
        let mem_avail = meminfo_kb("MemAvailable:").unwrap_or(0) as f64 * 1024.0;
        let (st_total, st_free) = storage("/").unwrap_or((0, 0));
        let apps = self.all_apps.iter().filter(|a| !a.builtin).count();

        let group = |rows: Vec<Element<'a, Message>>| -> Element<'a, Message> {
            let mut col = column![].spacing(0);
            for (i, r) in rows.into_iter().enumerate() {
                if i > 0 {
                    col = col.push(self.st_divider());
                }
                col = col.push(r);
            }
            enz_preferences_group(col).bordered(true).into_element()
        };

        column![
            header,
            self.st_section("Device"),
            group(vec![
                self.fact_row("Model", model.clone()),
                self.fact_row("Android", self.hw.android_version.clone()),
                self.fact_row("Display", crate::screen::display_fact()),
                self.fact_row("Graphics", crate::screen::gpu_fact().to_owned()),
            ]),
            self.st_section("Linux"),
            group(vec![
                self.fact_row("System", "Arch Linux ARM (aarch64)".into()),
                self.fact_row("Kernel", kernel),
                self.fact_row("Shell", "enzimOS Mobile".into()),
                self.fact_row("Apps installed", apps.to_string()),
            ]),
            self.st_section("Resources"),
            group(vec![
                self.fact_row("Memory", format!("{} free of {}", gb(mem_avail), gb(mem_total))),
                self.fact_row("Storage", format!("{} free of {}", gb(st_free as f64), gb(st_total as f64))),
                self.fact_row("Up time", uptime()),
            ]),
            self.st_section("Problems"),
            {
                let mut c = column![
                    text("For a bug report: the logs of Android's side and the Linux side, in one file. Logs can hold personal details (notification titles, Wi-Fi names): look through it before you send it.")
                        .size(12.5)
                        .color(p.text_muted),
                    self.st_button(Some("file-archive"), if self.logs_busy { "Collecting…" } else { "Collect logs" }, StTone::Normal, Message::CollectLogs),
                ]
                .spacing(8);
                match &self.logs_result {
                    Some(Ok(path)) => {
                        let shown = crate::paths::for_apps(path);
                        let folder = shown.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                        c = c.push(text(format!("Saved: Documents › enzimOS logs › {}", path.file_name().and_then(|n| n.to_str()).unwrap_or(""))).size(enzui_theme::text_scale::ui_px(13.0)).color(p.text));
                        c = c.push(self.st_button(Some("folder-open"), "Show in Files", StTone::Normal, Message::OpenFromAndroid(folder, None)));
                    }
                    Some(Err(e)) => c = c.push(text(e.clone()).size(enzui_theme::text_scale::ui_px(13.0)).color(p.danger)),
                    None => {}
                }
                Element::<Message>::from(c)
            },
        ]
        .spacing(8)
        .into()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Brand {
    Mark,
    Lockup,
}

/// enzimOS brand art (enzim_icons/brand/png), decoded once: `dark_ink` for light backgrounds
pub(crate) fn brand_handle(dark_ink: bool, which: Brand) -> image::Handle {
    use std::sync::OnceLock;
    static H: OnceLock<[image::Handle; 4]> = OnceLock::new();
    let h = H.get_or_init(|| {
        [
            image::Handle::from_bytes(&include_bytes!("../assets/brand/enzimos-mark-512.png")[..]),
            image::Handle::from_bytes(&include_bytes!("../assets/brand/enzimos-mark-white-512.png")[..]),
            image::Handle::from_bytes(&include_bytes!("../assets/brand/enzimos-wordmark.png")[..]),
            image::Handle::from_bytes(&include_bytes!("../assets/brand/enzimos-wordmark-white.png")[..]),
        ]
    });
    let i = match which {
        Brand::Mark => 0,
        Brand::Lockup => 2,
    } + if dark_ink { 0 } else { 1 };
    h[i].clone()
}
