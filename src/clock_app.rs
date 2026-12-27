//! Clock: alarms, world clock, timer, stopwatch (a built-in app, `enzimos-mobile --clock`), and the
//! ringing screen (in the shell, over the lock screen).
//!
//! Alarms and timers live on the Android side (EnzAlarms, EnzServices `alarm.*`): AlarmManager
//! wakes the phone at the exact time from deep sleep, with nothing kept awake in between, and Android
//! plays the alarm sound (alarm stream: rings in silent mode too). No Android UI shows: Android tells
//! the shell (`alarm_ring:<id>`) and the shell shows its own ringing screen. The stopwatch is local.

use super::*;

mod views;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockTab {
    #[default]
    Alarms,
    World,
    Timer,
    Stopwatch,
}

impl ClockTab {
    pub fn from_request(r: &str) -> Option<ClockTab> {
        Some(match r {
            "alarms" => ClockTab::Alarms,
            "world" => ClockTab::World,
            "timer" => ClockTab::Timer,
            "stopwatch" => ClockTab::Stopwatch,
            _ => return None,
        })
    }
}

/// An alarm or timer (EnzAlarms)
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, PartialEq)]
pub struct AlarmEntry {
    #[serde(default)]
    pub id: i64,
    #[serde(default = "seven")]
    pub hour: u32,
    #[serde(default)]
    pub minute: u32,
    /// bit 0 = Monday … bit 6 = Sunday; 0 = once
    #[serde(default)]
    pub days: u8,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    /// "alarm" | "timer"
    #[serde(default = "alarm_kind")]
    pub kind: String,
    /// timers: when it rings (ms since the epoch)
    #[serde(default)]
    pub at: i64,
    /// timers: how long it was set for (s)
    #[serde(default)]
    pub length_s: i64,
    #[serde(default, skip_serializing)]
    pub next_ms: i64,
    #[serde(default, skip_serializing)]
    pub snooze_ms: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub test: bool,
}

fn seven() -> u32 {
    7
}
fn alarm_kind() -> String {
    "alarm".to_owned()
}

impl AlarmEntry {
    fn new_alarm(hour: u32, minute: u32) -> Self {
        AlarmEntry { id: 0, hour, minute, days: 0, label: String::new(), enabled: true, kind: alarm_kind(), at: 0, length_s: 0, next_ms: 0, snooze_ms: 0, test: false }
    }
    pub fn is_timer(&self) -> bool {
        self.kind == "timer"
    }
}

/// World clock cities: (name, standard UTC offset in hours, daylight saving rule)
#[derive(Clone, Copy, PartialEq)]
enum Dst {
    None,
    Eu,
    Us,
    /// southern hemisphere (Sydney): first Sunday of October → first Sunday of April
    Au,
}

const WORLD: &[(&str, f32, Dst)] = &[
    ("London", 0.0, Dst::Eu),
    ("Dublin", 0.0, Dst::Eu),
    ("Lisbon", 0.0, Dst::Eu),
    ("Paris", 1.0, Dst::Eu),
    ("Berlin", 1.0, Dst::Eu),
    ("Budapest", 1.0, Dst::Eu),
    ("Rome", 1.0, Dst::Eu),
    ("Athens", 2.0, Dst::Eu),
    ("Istanbul", 3.0, Dst::None),
    ("Dubai", 4.0, Dst::None),
    ("Mumbai", 5.5, Dst::None),
    ("Singapore", 8.0, Dst::None),
    ("Hong Kong", 8.0, Dst::None),
    ("Tokyo", 9.0, Dst::None),
    ("Sydney", 10.0, Dst::Au),
    ("Auckland", 12.0, Dst::None),
    ("Honolulu", -10.0, Dst::None),
    ("Los Angeles", -8.0, Dst::Us),
    ("Denver", -7.0, Dst::Us),
    ("Chicago", -6.0, Dst::Us),
    ("New York", -5.0, Dst::Us),
    ("São Paulo", -3.0, Dst::None),
];

/// Days since the epoch of the `n`-th (1-based; 0 = last) Sunday of `month` in `year`
fn nth_sunday(year: i64, month: u32, n: u32) -> i64 {
    let first = home::days_from_civil(year, month, 1);
    // 1970-01-01 was a Thursday: weekday (0 = Monday) = (days + 3) mod 7
    let wd_first = (first + 3).rem_euclid(7);
    let first_sun = first + (6 - wd_first).rem_euclid(7);
    if n == 0 {
        let next_month = if month == 12 { home::days_from_civil(year + 1, 1, 1) } else { home::days_from_civil(year, month + 1, 1) };
        let mut d = first_sun;
        while d + 7 < next_month {
            d += 7;
        }
        d
    } else {
        first_sun + 7 * (n as i64 - 1)
    }
}

/// UTC offset (s) of a world city right now, with its daylight saving
fn city_offset(i: usize) -> i64 {
    let (_, std_h, dst) = WORLD[i];
    let std_s = (std_h * 3600.0) as i64;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let year = home::local_now(0).year;
    let at = |days: i64, h_utc: i64| days * 86400 + h_utc * 3600;
    let on = match dst {
        Dst::None => false,
        // last Sunday of March 01:00 UTC → last Sunday of October 01:00 UTC
        Dst::Eu => now >= at(nth_sunday(year, 3, 0), 1) && now < at(nth_sunday(year, 10, 0), 1),
        // second Sunday of March 02:00 local → first Sunday of November 02:00 local (daylight)
        Dst::Us => now >= at(nth_sunday(year, 3, 2), 2) - std_s && now < at(nth_sunday(year, 11, 1), 2) - std_s - 3600,
        // first Sunday of October 02:00 local → first Sunday of April 03:00 local (daylight)
        Dst::Au => now >= at(nth_sunday(year, 10, 1), 2) - std_s || now < at(nth_sunday(year, 4, 1), 3) - std_s - 3600,
    };
    std_s + if on { 3600 } else { 0 }
}

/// Stopwatch: running since, time banked before, laps (split times). Wall-clock time: `Instant`
/// (CLOCK_MONOTONIC) stops while the phone sleeps, and a stopwatch must keep counting then.
#[derive(Debug, Default)]
pub struct Stopwatch {
    pub since: Option<std::time::SystemTime>,
    pub banked: Duration,
    pub laps: Vec<Duration>,
}

impl Stopwatch {
    pub fn elapsed(&self) -> Duration {
        self.banked + self.since.map(|s| s.elapsed().unwrap_or_default()).unwrap_or_default()
    }

    /// The Clock runs as its own process (`enzimos-mobile --clock`): its stopwatch is kept in a
    /// file, so the lock screen can show it running and a restarted Clock picks it up again.
    const FILE: &'static str = "/tmp/enzimos-stopwatch.json";

    pub fn load() -> Stopwatch {
        let ms = |v: &serde_json::Value| Duration::from_millis(v.as_u64().unwrap_or(0));
        let Some(v) = std::fs::read(Self::FILE).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            return Stopwatch::default();
        };
        Stopwatch {
            since: v["since_ms"].as_u64().map(|t| std::time::UNIX_EPOCH + Duration::from_millis(t)),
            banked: ms(&v["banked_ms"]),
            laps: v["laps_ms"].as_array().map(|a| a.iter().map(ms).collect()).unwrap_or_default(),
        }
    }

    fn save(&self) {
        let since = self.since.and_then(|s| s.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
        let v = serde_json::json!({
            "since_ms": since,
            "banked_ms": self.banked.as_millis() as u64,
            "laps_ms": self.laps.iter().map(|l| l.as_millis() as u64).collect::<Vec<_>>(),
        });
        let tmp = format!("{}.tmp", Self::FILE);
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, Self::FILE);
        }
    }
}

/// The alarm editor's quick picker: tap the hour or the minutes to choose from a grid
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Hour,
    Minute,
}

/// A light tick for each value a turning number passes
fn tick() {
    crate::bridge::send_command(&crate::bridge::BridgeCommand::Haptic { ms: 8 });
}

/// The Clock app's state
#[derive(Debug, Default)]
pub struct ClockState {
    /// The editor's open hour / minute grid
    pub picker: Option<Picker>,
    pub tab: ClockTab,
    pub alarms: Vec<AlarmEntry>,
    pub loaded: bool,
    /// The alarm being edited (id 0: a new one)
    pub edit: Option<AlarmEntry>,
    pub original: Option<AlarmEntry>,
    pub discard: bool,
    pub stopwatch: Stopwatch,
    /// Timer being set: (minutes, seconds)
    pub timer_set: (u32, u32),
    /// World clock: indexes into WORLD
    pub cities: Vec<usize>,
    pub adding_city: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ClockMsg {
    Tab(ClockTab),
    Loaded(Result<Vec<AlarmEntry>, String>),
    New,
    Edit(AlarmEntry),
    CloseEdit,
    Hour(i32),
    Minute(i32),
    /// A number turned under the finger by this many steps (the timer's seconds go by 5)
    Turn(Picker, i32),
    TimerTurn(Picker, i32),
    SetMinute(u32),
    SetHour(u32),
    Pick(Option<Picker>),
    Day(u8),
    Days(u8),
    Label(String),
    Save,
    Delete(i64),
    Enable(i64, bool),
    Saved(Result<(), String>),
    TimerAdjust(i32, i32),
    TimerPreset(u32),
    TimerStart,
    TimerCancel(i64),
    SwStartStop,
    SwLap,
    SwReset,
    AddCity(Option<usize>),
    RemoveCity(usize),
    /// Shell: alarm `id` rings / stopped
    Ring(i64),
    RingLoaded(Option<AlarmEntry>),
    RingStopped(i64),
    /// Shell: when the next enabled alarm rings (the status-bar icon)
    NextAlarm(Option<i64>, Option<i64>, Option<i64>),
    Stop,
    Snooze,
    Tick,
}

fn svc(req: serde_json::Value) -> Result<serde_json::Value, String> {
    match bridge::service(req, Duration::from_secs(10)) {
        Some(v) if v.get("ok").and_then(|o| o.as_bool()) == Some(true) => Ok(v),
        Some(v) => Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("failed").to_owned()),
        None => Err("the phone side didn't answer".to_owned()),
    }
}

fn list_task() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(|| {
                let v = svc(serde_json::json!({ "op": "alarm.list" }))?;
                serde_json::from_value::<Vec<AlarmEntry>>(v.get("alarms").cloned().unwrap_or_default()).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        |r| Message::Clock(ClockMsg::Loaded(r)),
    )
}

fn op_task(req: serde_json::Value) -> Task<Message> {
    Task::perform(
        async move { tokio::task::spawn_blocking(move || svc(req).map(|_| ())).await.unwrap_or_else(|e| Err(e.to_string())) },
        |r| Message::Clock(ClockMsg::Saved(r)),
    )
}

pub(crate) fn load_task() -> Task<Message> {
    list_task()
}

/// Shell: read when the next enabled alarm (not timer) rings, and whether one is ringing right now
/// (a shell started while an alarm rings — after a crash — must still show its Stop button)
pub(crate) fn next_alarm_task() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(|| {
                let v = svc(serde_json::json!({ "op": "alarm.list" })).ok()?;
                let ringing = v.get("ringing").and_then(|r| r.as_i64()).filter(|r| *r > 0);
                let l: Vec<AlarmEntry> = serde_json::from_value(v.get("alarms")?.clone()).ok()?;
                let next = l.iter().filter(|a| a.enabled && !a.is_timer() && a.next_ms > 0).map(|a| a.next_ms).min();
                let timer = l.iter().filter(|a| a.enabled && a.is_timer() && a.next_ms > 0).map(|a| a.next_ms).min();
                Some((next, timer, ringing))
            })
            .await
            .ok()
            .flatten()
        },
        |r| match r {
            Some((next, timer, ringing)) => Message::Clock(ClockMsg::NextAlarm(next, timer, ringing)),
            None => Message::Noop,
        },
    )
}

const DAY_LETTERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const DAY_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn days_text(days: u8) -> String {
    match days {
        0 => "Once".to_owned(),
        0x7f => "Every day".to_owned(),
        0x1f => "Weekdays".to_owned(),
        0x60 => "Weekends".to_owned(),
        d => (0..7).filter(|i| d & (1 << i) != 0).map(|i| DAY_SHORT[i]).collect::<Vec<_>>().join(" "),
    }
}

fn fmt_hms(d: Duration, tenths: bool) -> String {
    let t = d.as_millis() as u64;
    let (h, m, s, cs) = (t / 3_600_000, t / 60_000 % 60, t / 1000 % 60, t / 10 % 100);
    match (h, tenths) {
        (0, true) => format!("{m:02}:{s:02}.{cs:02}"),
        (_, true) => format!("{h}:{m:02}:{s:02}.{cs:02}"),
        (0, false) => format!("{m:02}:{s:02}"),
        (_, false) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// Text on the accent colour: dark on a light accent (dark mode), white on a deep one
fn on_accent(p: &Palette) -> Color {
    let a = p.accent;
    if 0.2126 * a.r + 0.7152 * a.g + 0.0722 * a.b > 0.55 { Color::from_rgb(0.06, 0.08, 0.14) } else { Color::WHITE }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl PhoneShell {
    /// "in 7 h 12 min" until the next time an alarm rings
    fn until(&self, next_ms: i64) -> String {
        let mins = ((next_ms - now_ms()) / 60_000).max(0);
        match (mins / 60, mins % 60) {
            (0, 0) => "in less than a minute".to_owned(),
            (0, m) => format!("in {m} min"),
            (h, 0) if h >= 24 => format!("in {} d {} h", h / 24, h % 24),
            (h, m) if h >= 24 => format!("in {} d {} h {m} min", h / 24, h % 24),
            (h, m) => format!("in {h} h {m} min"),
        }
    }

    pub(crate) fn update_clock(&mut self, msg: ClockMsg) -> Task<Message> {
        let c = &mut self.clock;
        match msg {
            ClockMsg::Tab(t) => c.tab = t,
            ClockMsg::Loaded(r) => {
                c.loaded = true;
                match r {
                    Ok(mut l) => {
                        l.sort_by_key(|a| (a.is_timer(), a.hour, a.minute, a.id));
                        c.alarms = l;
                        c.error = None;
                    }
                    Err(e) => c.error = Some(e),
                }
            }
            ClockMsg::New => {
                c.edit = Some(AlarmEntry::new_alarm(7, 0));
                c.original = c.edit.clone();
                c.discard = false;
                c.picker = None;
            }
            ClockMsg::Edit(a) => {
                c.edit = Some(a);
                c.original = c.edit.clone();
                c.discard = false;
                c.picker = None;
            }
            ClockMsg::CloseEdit => {
                c.discard = false;
                c.original = None;
                c.edit = None;
                c.picker = None;
            }
            ClockMsg::Hour(d) => {
                if let Some(e) = c.edit.as_mut() {
                    e.hour = (e.hour as i32 + d).rem_euclid(24) as u32;
                }
            }
            ClockMsg::Minute(d) => {
                if let Some(e) = c.edit.as_mut() {
                    e.minute = (e.minute as i32 + d).rem_euclid(60) as u32;
                }
            }
            ClockMsg::Turn(which, d) => {
                tick();
                return self.update_clock(match which {
                    Picker::Hour => ClockMsg::Hour(d),
                    Picker::Minute => ClockMsg::Minute(d),
                });
            }
            ClockMsg::TimerTurn(which, d) => {
                let before = c.timer_set;
                let adjust = match which {
                    Picker::Hour => ClockMsg::TimerAdjust(d, 0),
                    Picker::Minute => ClockMsg::TimerAdjust(0, d * 5),
                };
                let task = self.update_clock(adjust);
                if self.clock.timer_set != before {
                    tick();
                }
                return task;
            }
            ClockMsg::SetMinute(m) => {
                if let Some(e) = c.edit.as_mut() {
                    e.minute = m % 60;
                }
                if c.picker == Some(Picker::Minute) {
                    c.picker = None;
                }
            }
            ClockMsg::SetHour(h) => {
                if let Some(e) = c.edit.as_mut() {
                    e.hour = h % 24;
                }
                // then the minutes, like a phone's clock dial
                c.picker = Some(Picker::Minute);
            }
            ClockMsg::Pick(p) => c.picker = if c.picker == p { None } else { p },
            ClockMsg::Day(bit) => {
                if let Some(e) = c.edit.as_mut() {
                    e.days ^= 1 << bit;
                }
            }
            ClockMsg::Days(mask) => {
                if let Some(e) = c.edit.as_mut() {
                    e.days = if e.days == mask { 0 } else { mask };
                }
            }
            ClockMsg::Label(l) => {
                if let Some(e) = c.edit.as_mut() {
                    e.label = l.chars().take(40).collect();
                }
            }
            ClockMsg::Save => {
                c.original = None;
                if let Some(mut e) = c.edit.take() {
                    e.enabled = true;
                    return op_task(serde_json::json!({ "op": "alarm.save", "alarm": e }));
                }
            }
            ClockMsg::Delete(id) => {
                c.original = None;
                c.edit = None;
                c.alarms.retain(|a| a.id != id);
                return op_task(serde_json::json!({ "op": "alarm.delete", "id": id }));
            }
            ClockMsg::Enable(id, on) => {
                if let Some(a) = c.alarms.iter_mut().find(|a| a.id == id) {
                    a.enabled = on;
                    let a = a.clone();
                    return op_task(serde_json::json!({ "op": "alarm.save", "alarm": a }));
                }
            }
            ClockMsg::Saved(r) => {
                if let Err(e) = r {
                    c.error = Some(e);
                }
                return list_task();
            }
            ClockMsg::TimerAdjust(dm, ds) => {
                let (m, s) = c.timer_set;
                c.timer_set = (((m as i32 + dm).clamp(0, 599)) as u32, ((s as i32 + ds).rem_euclid(60)) as u32);
            }
            ClockMsg::TimerPreset(secs) => c.timer_set = (secs / 60, secs % 60),
            ClockMsg::TimerStart => {
                let secs = c.timer_set.0 as i64 * 60 + c.timer_set.1 as i64;
                if secs > 0 {
                    let t = AlarmEntry {
                        kind: "timer".to_owned(),
                        at: now_ms() + secs * 1000,
                        length_s: secs,
                        label: "Timer".to_owned(),
                        ..AlarmEntry::new_alarm(0, 0)
                    };
                    return op_task(serde_json::json!({ "op": "alarm.save", "alarm": t }));
                }
            }
            ClockMsg::TimerCancel(id) => {
                c.alarms.retain(|a| a.id != id);
                return op_task(serde_json::json!({ "op": "alarm.delete", "id": id }));
            }
            ClockMsg::SwStartStop => {
                let sw = &mut c.stopwatch;
                match sw.since.take() {
                    Some(s) => sw.banked += s.elapsed().unwrap_or_default(),
                    None => sw.since = Some(std::time::SystemTime::now()),
                }
                sw.save();
            }
            ClockMsg::SwLap => {
                let e = c.stopwatch.elapsed();
                if c.stopwatch.since.is_some() {
                    c.stopwatch.laps.push(e);
                    c.stopwatch.save();
                }
            }
            ClockMsg::SwReset => {
                c.stopwatch = Stopwatch::default();
                c.stopwatch.save();
            }
            ClockMsg::AddCity(i) => {
                match i {
                    Some(i) if !c.cities.contains(&i) => {
                        c.cities.push(i);
                        c.adding_city = false;
                    }
                    Some(_) => c.adding_city = false,
                    None => c.adding_city = !c.adding_city,
                }
                self.config.world_cities = self.clock.cities.clone();
                desktop_apps::save_config(&self.config);
            }
            ClockMsg::RemoveCity(i) => {
                c.cities.retain(|x| *x != i);
                self.config.world_cities = self.clock.cities.clone();
                desktop_apps::save_config(&self.config);
            }
            ClockMsg::Ring(id) => {
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let v = svc(serde_json::json!({ "op": "alarm.list" })).ok()?;
                            let l: Vec<AlarmEntry> = serde_json::from_value(v.get("alarms")?.clone()).ok()?;
                            l.into_iter().find(|a| a.id == id)
                        })
                        .await
                        .ok()
                        .flatten()
                    },
                    move |a| Message::Clock(ClockMsg::RingLoaded(a.or_else(|| Some(AlarmEntry { id, label: "Alarm".into(), ..AlarmEntry::new_alarm(0, 0) })))),
                );
            }
            ClockMsg::RingLoaded(a) => {
                if self.alarm_ringing.is_none() {
                    self.abort_home_drag();
                    self.alarm_panel = if self.locked {
                        None
                    } else if self.drawer_visible {
                        Some(InterruptedPanel::Library(self.drawer_search.clone(), self.osk_window.is_some()))
                    } else if self.shade_visible {
                        Some(InterruptedPanel::Shade(self.shade_tab))
                    } else {
                        None
                    };
                    // the ringing screen is the shell's (Home surface): in front of whatever app is open
                    self.alarm_return_to = self.hw.windows.iter().find(|w| w.active && !w.ghost).map(|w| w.id);
                    if self.alarm_return_to.is_some() {
                        bridge::send_command(&BridgeCommand::WmHome);
                    }
                }
                self.alarm_ringing = a;
                self.sync_home_gestures();
                // over everything: the shade / App Library / keyboard go away
                let t1 = self.close_shade_window();
                let t2 = self.close_drawer();
                let t3 = self.close_osk_window();
                return Task::batch([t1, t2, t3]);
            }
            ClockMsg::NextAlarm(t, timer, ringing) => {
                self.next_alarm_ms = t;
                self.timer_end_ms = timer;
                if let Some(id) = ringing
                    && self.alarm_ringing.is_none()
                {
                    return self.update_clock(ClockMsg::Ring(id));
                }
            }
            ClockMsg::RingStopped(id) => {
                if self.alarm_ringing.as_ref().map(|a| a.id == id).unwrap_or(false) {
                    self.alarm_ringing = None;
                    return self.alarm_dismissed();
                }
                if settings_app::app_kind() == Some(settings_app::AppKind::Clock) {
                    return list_task();
                }
            }
            ClockMsg::Stop | ClockMsg::Snooze => {
                let snooze = matches!(msg, ClockMsg::Snooze);
                if let Some(a) = self.alarm_ringing.take() {
                    let restore = self.alarm_dismissed();
                    let stop = op_task(if snooze {
                        serde_json::json!({ "op": "alarm.snooze", "id": a.id, "minutes": 10 })
                    } else {
                        serde_json::json!({ "op": "alarm.stop", "id": a.id })
                    });
                    return Task::batch([stop, restore]);
                }
            }
            ClockMsg::Tick => {
                // a timer that ran out while the list was open: it rings (Android) and goes away
                if c.alarms.iter().any(|a| a.is_timer() && a.at > 0 && a.at < now_ms() - 2000) {
                    return list_task();
                }
            }
        }
        Task::none()
    }

    /// The ringing screen went away: back to the app it covered (unless the phone is locked)
    fn alarm_dismissed(&mut self) -> Task<Message> {
        self.sync_home_gestures();
        if let Some(id) = self.alarm_return_to.take() {
            if !self.locked && self.hw.call_state == "idle" && self.hw.windows.iter().any(|w| w.id == id && !w.ghost) {
                self.lifecycle.thaw_window(id, &self.hw.windows);
                bridge::send_command(&BridgeCommand::WmFocus { id });
            }
        }
        let panel = self.alarm_panel.take();
        if self.locked || self.hw.call_state != "idle" { return Task::none(); }
        match panel {
            Some(InterruptedPanel::Library(query, keyboard)) => {
                self.drawer_search = query;
                self.update(if keyboard { Message::OpenSearch } else { Message::OpenDrawer })
            }
            Some(InterruptedPanel::Shade(tab)) => self.open_or_switch_shade(tab),
            None => Task::none(),
        }
    }

    /// The app's subscription extras: a fast tick while something counts
    pub(crate) fn clock_subscription(&self) -> Subscription<Message> {
        let c = &self.clock;
        if c.tab == ClockTab::Stopwatch && c.stopwatch.since.is_some() {
            iced::time::every(Duration::from_millis(33)).map(|_| Message::Clock(ClockMsg::Tick))
        } else if c.tab == ClockTab::Timer && c.alarms.iter().any(|a| a.is_timer() && a.enabled) {
            iced::time::every(Duration::from_millis(250)).map(|_| Message::Clock(ClockMsg::Tick))
        } else if c.tab == ClockTab::World {
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Clock(ClockMsg::Tick))
        } else {
            Subscription::none()
        }
    }
}

pub(super) enum InterruptedPanel {
    Library(String, bool),
    Shade(ShadeTab),
}

// Work from the scheduled instant. Truncating the remaining duration loses a second.
pub(super) fn scheduled_time(ms: i64, offset: i64, h24: bool) -> String {
    let minutes = (ms.div_euclid(1000) + offset).rem_euclid(86400) as u32 / 60;
    let mut time = home::fmt_time(minutes / 60, minutes % 60, h24);
    if !h24 {
        time.push_str(if minutes < 720 { " AM" } else { " PM" });
    }
    time
}

#[test]
fn alarm_chip_uses_scheduled_minute() {
    assert_eq!(scheduled_time(1798269120000, 0, true), "07:12");
    assert_eq!(scheduled_time(59999, -3600, false), "11:00 PM");
    assert_eq!(scheduled_time(0, 19800, true), "05:30");
}
