//! Today's events for the Home calendar widget: the phone's calendar store (synced accounts and
//! Android apps' calendars, the same events Calendar shows), read every five minutes.

use std::time::{Duration, Instant};

use serde_json::json;

use super::*;

/// One of today's events: (start, end in UTC ms, all day, title)
#[derive(Debug, Clone, PartialEq)]
pub struct TodayEvent {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
}

impl PhoneShell {
    /// The shell's tick: today's events again after five minutes
    pub(crate) fn calendar_today_task(&mut self) -> Task<Message> {
        if self.calendar_read.is_some_and(|t| t.elapsed() < Duration::from_secs(300)) {
            return Task::none();
        }
        self.calendar_read = Some(Instant::now());
        let offset = self.utc_offset_sec() * 1000;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        // today, midnight to midnight where the phone is
        let from = (now + offset).div_euclid(86_400_000) * 86_400_000 - offset;
        let to = from + 86_400_000;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || bridge::service(json!({ "op": "calendar.instances", "from": from, "to": to }), Duration::from_secs(8)))
                    .await
                    .ok()
                    .flatten()
            },
            |v| {
                let mut list: Vec<TodayEvent> = v
                    .and_then(|v| v["items"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .map(|e| TodayEvent {
                        start: e["begin"].as_i64().unwrap_or(0),
                        end: e["end"].as_i64().unwrap_or(0),
                        all_day: e["all_day"].as_bool().unwrap_or(false),
                        title: e["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Event").to_owned(),
                    })
                    .collect();
                list.sort_by_key(|e| (!e.all_day, e.start));
                Message::CalendarToday(list)
            },
        )
    }

    /// The widget's line: the next of today's events (and how many more), or "No events"
    pub(crate) fn calendar_today_line(&self) -> String {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        let left: Vec<&TodayEvent> = self.calendar_today.iter().filter(|e| e.all_day || e.end > now).collect();
        let Some(first) = left.first() else { return "No events today".into() };
        let at = if first.all_day {
            String::new()
        } else {
            let local = (first.start / 1000 + self.utc_offset_sec()).rem_euclid(86_400);
            format!("{} ", crate::home::fmt_time((local / 3600) as u32, (local / 60 % 60) as u32, self.hw.time_24h))
        };
        let more = if left.len() > 1 { format!(" +{}", left.len() - 1) } else { String::new() };
        format!("{at}{}{more}", first.title)
    }
}
