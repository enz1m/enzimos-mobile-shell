//! Screen Time (iOS Screen Time / Android Digital Wellbeing; enzimOS desktop `screen_time`):
//! foreground time per app per day, from the compositor's active window while the phone is
//! unlocked and the screen is on. Kept for 7 days in `~/.local/state/enzimos-mobile/screentime.json`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use super::*;
use iced::widget::{Space, column, container, row, text};

const KEEP_DAYS: i64 = 7;

fn store_path() -> PathBuf {
    let home = crate::paths::home().to_string_lossy().into_owned();
    let base = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|v| v.starts_with('/'))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&home).join(".local/state"));
    base.join("enzimos-mobile/screentime.json")
}

#[derive(Debug, Default)]
pub struct ScreenTime {
    /// local day number → app key → seconds
    pub days: BTreeMap<i64, BTreeMap<String, u64>>,
    current: Option<(String, i64, Instant)>,
}

impl ScreenTime {
    pub fn load() -> Self {
        let days = std::fs::read_to_string(store_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self { days, current: None }
    }

    fn save(&mut self, today: i64) {
        self.days.retain(|d, _| today - *d < KEEP_DAYS);
        let path = store_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string(&self.days) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }

    /// Note which app is in the foreground now (None = Home / locked / screen off)
    pub fn observe(&mut self, app: Option<String>, today: i64) {
        let same = match (&self.current, &app) {
            (Some((a, d, _)), Some(b)) => a == b && *d == today,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some((a, d, t0)) = self.current.take() {
            let secs = t0.elapsed().as_secs();
            if secs > 0 {
                *self.days.entry(d).or_default().entry(a).or_default() += secs;
                self.save(today);
            }
        }
        self.current = app.map(|a| (a, today, Instant::now()));
    }

    /// Seconds per app for `day`, including the interval in progress
    pub fn day_totals(&self, day: i64) -> Vec<(String, u64)> {
        let mut m = self.days.get(&day).cloned().unwrap_or_default();
        if let Some((a, d, t0)) = &self.current {
            if *d == day {
                *m.entry(a.clone()).or_default() += t0.elapsed().as_secs();
            }
        }
        let mut v: Vec<(String, u64)> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }
}

pub fn fmt_dur(secs: u64) -> String {
    let (h, m) = (secs / 3600, (secs % 3600) / 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m")
    } else {
        format!("{secs}s")
    }
}

impl PhoneShell {
    /// Foreground app key for Screen Time (desktop entry id, else app_id)
    pub(crate) fn screen_time_current(&self) -> Option<String> {
        if self.locked || self.screen_off {
            return None;
        }
        let w = self.hw.windows.iter().find(|w| w.active && !w.ghost)?;
        Some(
            self.find_app_for_window(&w.app_id, &w.title)
                .map(|a| a.id.clone())
                .unwrap_or_else(|| w.app_id.clone()),
        )
    }

    pub(crate) fn observe_screen_time(&mut self) {
        let today = home::local_now(self.utc_offset_sec()).days;
        let cur = self.screen_time_current();
        self.screen_time.observe(cur, today);
    }

    /// Settings → Screen Time
    pub(crate) fn view_screen_time(&self) -> Element<'_, Message> {
        let p = self.palette();
        let today = home::local_now(self.utc_offset_sec()).days;
        let totals = self.screen_time.day_totals(today);
        let total: u64 = totals.iter().map(|t| t.1).sum();

        // 7-day bars
        let week: Vec<(i64, u64)> = (0..7)
            .rev()
            .map(|i| {
                let d = today - i;
                (d, self.screen_time.day_totals(d).iter().map(|t| t.1).sum())
            })
            .collect();
        let max = week.iter().map(|w| w.1).max().unwrap_or(1).max(60) as f32;
        let names = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
        let mut bars = row![].spacing(8).align_y(Alignment::End).height(Length::Fixed(110.0));
        for (d, secs) in &week {
            let h = (*secs as f32 / max * 86.0).max(3.0);
            let is_today = *d == today;
            let c = if is_today { p.accent } else { Color { a: 0.45, ..p.accent } };
            // 1970-01-01 was a Thursday (index 3)
            let wd = ((d.rem_euclid(7) + 3) % 7) as usize;
            bars = bars.push(
                column![
                    container(Space::new())
                        .width(Length::Fill)
                        .height(Length::Fixed(h))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(c)),
                            border: Border { radius: 4.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    text(names[wd]).size(11.0).color(if is_today { p.text } else { p.text_subtle }),
                ]
                .spacing(4)
                .align_x(Alignment::Center)
                .width(Length::Fill),
            );
        }
        let hero = container(
            column![
                text("Today").size(13.0).color(p.text_muted),
                text(fmt_dur(total)).size(34.0).color(p.text),
                bars,
            ]
            .spacing(8),
        )
        .padding([16, 16])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        });

        let mut list = column![].spacing(12).width(Length::Fill);
        let top = totals.first().map(|t| t.1).unwrap_or(1).max(1) as f32;
        if totals.is_empty() {
            list = list.push(text("No app use recorded today").size(13.0).color(p.text_muted));
        }
        for (key, secs) in totals.iter().take(8) {
            let (name, badge): (String, Element<'_, Message>) = match self.find_app(key) {
                Some(app) => (app.name.clone(), self.render_app_badge(app, 30.0, false)),
                None => (key.clone(), enz_icon("app-window").size(22.0).tint(p.text_muted).into_element()),
            };
            let frac = (*secs as f32 / top).clamp(0.02, 1.0);
            let bar_c = p.accent;
            let track = Color { a: 0.10, ..p.text };
            list = list.push(
                row![
                    badge,
                    column![
                        row![
                            text(name).size(14.0).color(p.text),
                            Space::new().width(Length::Fill),
                            text(fmt_dur(*secs)).size(12.5).color(p.text_muted),
                        ],
                        container(row![
                            container(Space::new())
                                .width(Length::FillPortion((frac * 1000.0) as u16))
                                .height(Length::Fixed(5.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(bar_c)),
                                    border: Border { radius: 3.0.into(), ..Default::default() },
                                    ..Default::default()
                                }),
                            Space::new().width(Length::FillPortion(((1.0 - frac) * 1000.0).max(1.0) as u16)),
                        ])
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(track)),
                            border: Border { radius: 3.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    ]
                    .spacing(5)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        let apps_card = container(list)
            .padding([14, 16])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.surface_elevated)),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            });

        column![
            hero,
            self.st_section("Most used today"),
            apps_card,
            text("Counts time an app is on screen while the phone is unlocked. Kept on this phone for 7 days.")
                .size(11.5)
                .color(p.text_subtle),
        ]
        .spacing(8)
        .into()
    }
}
