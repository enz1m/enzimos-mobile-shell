//! Settings → Battery & Hardware (Pixel "Battery usage" / iOS Battery): level history chart
//! recorded by the shell, CPU usage by app (from /proc), hardware facts, background apps.

use super::*;
use iced::mouse;
use iced::widget::canvas::{self, Frame, Path, Stroke};
use iced::widget::{Space, canvas as canvas_w, column, container, row, text};
use std::path::PathBuf;

const KEEP_SECS: u64 = 48 * 3600;
const WINDOW_SECS: u64 = 24 * 3600;

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn history_path() -> PathBuf {
    let home = crate::paths::home().to_string_lossy().into_owned();
    let base = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|v| v.starts_with('/'))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&home).join(".local/state"));
    base.join("enzui-mobile/battery.json")
}

/// (unix seconds, level %, charging)
#[derive(Debug, Default, Clone)]
pub struct BatteryHistory {
    pub samples: Vec<(u64, u8, bool)>,
}

impl BatteryHistory {
    pub fn load() -> Self {
        let samples = std::fs::read_to_string(history_path())
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<(u64, u8, bool)>>(&t).ok())
            .unwrap_or_default();
        Self { samples }
    }

    /// Append when the level or charging state changed (or the last sample is >15 min old)
    pub fn record(&mut self, level: i32, charging: bool) {
        if !(0..=100).contains(&level) {
            return;
        }
        let now = now_secs();
        let lvl = level as u8;
        if let Some(&(t, l, c)) = self.samples.last() {
            if l == lvl && c == charging && now.saturating_sub(t) < 15 * 60 {
                return;
            }
        }
        self.samples.push((now, lvl, charging));
        self.samples.retain(|(t, _, _)| now.saturating_sub(*t) <= KEEP_SECS);
        let path = history_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string(&self.samples) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }
}

/// Step chart of the last 24 h: accent area, charging stretches in green, 0/50/100 grid
struct BatteryChart {
    samples: Vec<(u64, u8, bool)>,
    now: u64,
    line: Color,
    charge: Color,
    grid: Color,
}

impl<Message> canvas::Program<Message> for BatteryChart {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        for frac in [0.0_f32, 0.5, 1.0] {
            let y = h - frac * h;
            frame.stroke(
                &Path::line(Point::new(0.0, y), Point::new(w, y)),
                Stroke::default().with_width(1.0).with_color(self.grid),
            );
        }
        let start = self.now.saturating_sub(WINDOW_SECS);
        let x_of = |t: u64| ((t.max(start) - start) as f32 / WINDOW_SECS as f32) * w;
        let y_of = |l: u8| h - (l as f32 / 100.0) * h;
        // Last sample before the window carries its level into the window's left edge
        let mut pts: Vec<(f32, u8, bool)> = Vec::new();
        if let Some(&(_, l, c)) = self.samples.iter().rev().find(|(t, _, _)| *t < start) {
            pts.push((0.0, l, c));
        }
        for &(t, l, c) in self.samples.iter().filter(|(t, _, _)| *t >= start) {
            pts.push((x_of(t), l, c));
        }
        if pts.is_empty() {
            return vec![frame.into_geometry()];
        }
        let last = *pts.last().unwrap();
        pts.push((x_of(self.now), last.1, last.2));
        // Segments: fill + top line, coloured by charging state
        for win in pts.windows(2) {
            let (x0, l0, c0) = win[0];
            let (x1, _, _) = win[1];
            if x1 <= x0 {
                continue;
            }
            let col = if c0 { self.charge } else { self.line };
            let y = y_of(l0);
            let rect = Path::rectangle(Point::new(x0, y), Size::new(x1 - x0, h - y));
            frame.fill(&rect, Color { a: 0.22, ..col });
            frame.stroke(
                &Path::line(Point::new(x0, y), Point::new(x1, y)),
                Stroke::default().with_width(2.0).with_color(col),
            );
        }
        // Vertical joins between steps
        for win in pts.windows(2) {
            let (_, l0, c0) = win[0];
            let (x1, l1, _) = win[1];
            if l0 != l1 {
                let col = if c0 { self.charge } else { self.line };
                frame.stroke(
                    &Path::line(Point::new(x1, y_of(l0)), Point::new(x1, y_of(l1))),
                    Stroke::default().with_width(2.0).with_color(col),
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

/// CPU seconds a process has used (utime + stime, USER_HZ = 100)
fn cpu_secs(pid: i32) -> Option<f32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let u: f32 = f.get(11)?.parse().ok()?;
    let s: f32 = f.get(12)?.parse().ok()?;
    Some((u + s) / 100.0)
}

/// Parent → children of every process, refreshed at most every 2 s (the page redraws often;
/// /proc has a few hundred entries)
fn children_map() -> std::rc::Rc<std::collections::HashMap<i32, Vec<i32>>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    thread_local! {
        static CACHE: RefCell<Option<(std::time::Instant, Rc<HashMap<i32, Vec<i32>>>)>> = const { RefCell::new(None) };
    }
    CACHE.with(|c| {
        if let Some((at, map)) = c.borrow().as_ref()
            && at.elapsed() < std::time::Duration::from_secs(2)
        {
            return map.clone();
        }
        let mut map: HashMap<i32, Vec<i32>> = HashMap::new();
        if let Ok(dir) = std::fs::read_dir("/proc") {
            for e in dir.flatten() {
                let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else { continue };
                let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
                let Some(rest) = stat.rfind(')').map(|i| &stat[i + 2..]) else { continue };
                if let Some(ppid) = rest.split_whitespace().nth(1).and_then(|p| p.parse::<i32>().ok()) {
                    map.entry(ppid).or_default().push(pid);
                }
            }
        }
        let map = Rc::new(map);
        *c.borrow_mut() = Some((std::time::Instant::now(), map.clone()));
        map
    })
}

/// CPU seconds of an app: its process and everything it started (a browser's web and GPU
/// processes use more than its window's own process)
fn app_cpu_secs(pid: i32) -> Option<f32> {
    let own = cpu_secs(pid)?;
    let map = children_map();
    let mut total = own;
    let mut stack: Vec<i32> = map.get(&pid).cloned().unwrap_or_default();
    let mut seen = 0;
    while let Some(child) = stack.pop() {
        seen += 1;
        if seen > 256 {
            break;
        }
        total += cpu_secs(child).unwrap_or(0.0);
        if let Some(more) = map.get(&child) {
            stack.extend(more);
        }
    }
    Some(total)
}

impl PhoneShell {
    pub(crate) fn view_battery_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let lvl = self.hw.battery_level.clamp(0, 100);
        let charging = self.hw.battery_charging;
        let green = Color::from_rgb8(0x30, 0xd1, 0x58);
        let level_col = if charging {
            green
        } else if lvl <= 20 {
            p.danger
        } else {
            p.accent
        };

        // ── Hero: level + 24 h chart ──
        let chart = canvas_w(BatteryChart {
            samples: self.battery_history.samples.clone(),
            now: now_secs(),
            line: p.accent,
            charge: green,
            grid: Color { a: 0.10, ..p.text },
        })
        .width(Length::Fill)
        .height(Length::Fixed(110.0));
        let span = self
            .battery_history
            .samples
            .first()
            .map(|(t, _, _)| now_secs().saturating_sub(*t))
            .unwrap_or(0);
        let caption = if span < 3600 {
            "History builds up as you use the phone".to_owned()
        } else {
            "Last 24 hours".to_owned()
        };
        let hero = container(
            column![
                row![
                    text(format!("{lvl}%")).size(40.0).color(p.text),
                    column![
                        text(if charging { "Charging" } else { "On battery" }).size(14.0).color(level_col),
                        text(if lvl <= 20 && !charging { "Low — consider charging" } else { "Battery level" })
                            .size(12.0)
                            .color(p.text_muted),
                    ]
                    .spacing(1),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
                chart,
                row![
                    text("24 h ago").size(11.0).color(p.text_subtle),
                    Space::new().width(Length::Fill),
                    text(caption).size(11.0).color(p.text_subtle),
                    Space::new().width(Length::Fill),
                    text("Now").size(11.0).color(p.text_subtle),
                ],
            ]
            .spacing(10),
        )
        .padding([16, 16])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        });

        // ── Usage by app (CPU time of running Linux apps) ──
        let mut usage: Vec<(String, f32, bool)> = Vec::new();
        for w in self.hw.windows.iter().filter(|w| !w.ghost && w.pid > 0) {
            let Some(secs) = app_cpu_secs(w.pid) else { continue };
            let name = self
                .find_app_for_window(&w.app_id, &w.title)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| w.app_id.clone());
            let frozen = self.lifecycle.is_frozen(w.pid);
            match usage.iter_mut().find(|(n, _, _)| *n == name) {
                Some(e) => e.1 = e.1.max(secs),
                None => usage.push((name, secs, frozen)),
            }
        }
        usage.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let max = usage.first().map(|u| u.1).unwrap_or(1.0).max(0.01);
        let mut usage_col = column![].spacing(10).width(Length::Fill);
        if usage.is_empty() {
            usage_col = usage_col.push(text("No Linux apps running").size(13.0).color(p.text_muted));
        }
        for (name, secs, frozen) in usage.into_iter().take(6) {
            let frac = (secs / max).clamp(0.02, 1.0);
            let bar_col = p.accent;
            let track = Color { a: 0.10, ..p.text };
            let bar = container(
                row![
                    container(Space::new())
                        .width(Length::FillPortion((frac * 1000.0) as u16))
                        .height(Length::Fixed(6.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(bar_col)),
                            border: Border { radius: 3.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    Space::new().width(Length::FillPortion(((1.0 - frac) * 1000.0).max(1.0) as u16)),
                ],
            )
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(track)),
                border: Border { radius: 3.0.into(), ..Default::default() },
                ..Default::default()
            });
            let cpu = if secs >= 60.0 {
                format!("{}m {:02}s CPU", (secs / 60.0) as u32, (secs % 60.0) as u32)
            } else {
                format!("{secs:.1}s CPU")
            };
            usage_col = usage_col.push(
                column![
                    row![
                        text(name).size(14.0).color(p.text),
                        Space::new().width(Length::Fill),
                        text(if frozen { format!("{cpu} · asleep") } else { cpu }).size(12.0).color(p.text_muted),
                    ],
                    bar,
                ]
                .spacing(5),
            );
        }
        let usage_card = container(usage_col)
            .padding([14, 16])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.surface_elevated)),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            });

        let hw_group = enz_preferences_group(
            column![
                self.fact_row("Graphics", crate::screen::gpu_fact().to_owned()),
                self.st_divider(),
                self.fact_row("Display", crate::screen::display_fact()),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        let saver = enz_preferences_group(
            column![
                enz_preferences_row("Battery Saver")
                    .subtitle("Apps sleep after 3 s in the background, no glass blur, Android power saving")
                    .icon("battery-low")
                    .tokens(mobile_pref_row_tokens())
                    .switch(self.config.battery_saver, |_| Message::ToggleBatterySaver)
                    .into_element(),
                self.st_divider(),
                enz_preferences_row("Battery percentage")
                    .subtitle("Show it in the status bar")
                    .icon("percent")
                    .tokens(mobile_pref_row_tokens())
                    .switch(self.config.status_battery_percent, |_| Message::ToggleBatteryPercent)
                    .into_element(),
            ]
            .spacing(2),
        )
        .bordered(true)
        .into_element();

        // battery care: the battery's health, and charging that spares it (LineageOS's charging control)
        let care: Element<'_, Message> = match &self.battery_care {
            Some(c) => {
                let row_toks = mobile_pref_row_tokens();
                let mut col = column![].spacing(2);
                if let Some(h) = c["health_pct"].as_u64() {
                    let mut sub = format!("{h}% of its capacity when new");
                    if let Some(n) = c["cycles"].as_u64() {
                        sub.push_str(&format!(" · {n} charge cycles"));
                    }
                    col = col.push(enz_preferences_row("Battery health").subtitle(sub).icon("heart-pulse").tokens(row_toks).into_element());
                }
                if c["supported"] == true {
                    let on = c["enabled"] == true;
                    let mode = c["mode"].as_i64().unwrap_or(1) as i32;
                    let limit = c["limit"].as_i64().unwrap_or(80) as i32;
                    let p = self.palette();
                    let seg = self.st_segmented(vec![
                        (None, "Normal".to_owned(), !on, Message::BatteryCareSet(false, mode, limit)),
                        (None, "Adaptive".to_owned(), on && mode == 1, Message::BatteryCareSet(true, 1, limit)),
                        (None, "Up to 80%".to_owned(), on && mode == 3 && limit == 80, Message::BatteryCareSet(true, 3, 80)),
                        (None, "Up to 90%".to_owned(), on && mode == 3 && limit == 90, Message::BatteryCareSet(true, 3, 90)),
                    ]);
                    let note = if !on {
                        "Charges to full as soon as it can."
                    } else if mode == 1 {
                        "Stops at 80% overnight and finishes by the morning (6:00), so the battery spends less time full."
                    } else {
                        "Stops charging at the limit: the battery ages more slowly."
                    };
                    if c["health_pct"].is_u64() {
                        col = col.push(self.st_divider());
                    }
                    col = col.push(column![text("Charging").size(14.0).color(p.text), seg, text(note).size(12.0).color(p.text_subtle)].spacing(8).padding([12, 14]));
                }
                enz_preferences_group(col).bordered(true).into_element()
            }
            None => Space::new().height(Length::Fixed(0.0)).into(),
        };
        let care_title: Element<'_, Message> = if self.battery_care.is_some() { self.st_section("Battery care") } else { Space::new().height(Length::Fixed(0.0)).into() };

        column![
            hero,
            care_title,
            care,
            self.st_section("Power saving"),
            saver,
            self.st_section("Usage by app"),
            usage_card,
            self.st_note("CPU time since each app started. Apps that are asleep use none."),
            self.st_section("Hardware"),
            hw_group,
            self.view_background_apps_section(),
        ]
        .spacing(8)
        .into()
    }
}
