//! iCalendar events ↔ the phone's calendar fields (EnzDav's JSON). The series (the event without
//! a RECURRENCE-ID) is what the phone shows; writing starts from the server's own text, so
//! attendees, exceptions and the rest stay as they were.

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{Value, json};

use crate::lines::{self, Prop, escape, fold, unescape};

/// What the phone keeps in the series (the rest stays as the server had it)
const MANAGED: &[&str] = &["SUMMARY", "DESCRIPTION", "LOCATION", "DTSTART", "DTEND", "DURATION", "RRULE", "EXDATE", "DTSTAMP"];

fn zone(name: &str) -> Option<Tz> {
    name.parse::<Tz>().ok()
}

/// A date or date-time property → (UTC ms, all-day, the zone it is in)
fn when(p: &Prop, fallback: &str) -> Option<(i64, bool, String)> {
    let v = p.value.trim();
    if p.param("VALUE").is_some_and(|x| x.eq_ignore_ascii_case("DATE")) || (v.len() == 8 && !v.contains('T')) {
        let d = NaiveDate::parse_from_str(&v[..8.min(v.len())], "%Y%m%d").ok()?;
        return Some((d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis(), true, "UTC".into()));
    }
    if let Some(u) = v.strip_suffix('Z') {
        let t = NaiveDateTime::parse_from_str(u, "%Y%m%dT%H%M%S").ok()?;
        return Some((t.and_utc().timestamp_millis(), false, "UTC".into()));
    }
    let t = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    // in its zone; one the phone doesn't know (Outlook's Windows names…) and floating times: the
    // phone's own
    let name = p.param("TZID").map(|z| z.trim_start_matches('/').to_owned()).filter(|z| zone(z).is_some()).unwrap_or_else(|| fallback.to_owned());
    let tz = zone(&name).unwrap_or(Tz::UTC);
    let at = tz.from_local_datetime(&t).earliest()?;
    Some((at.with_timezone(&Utc).timestamp_millis(), false, name))
}

/// An iCalendar duration ("-PT15M", "P1D", "PT1H30M", "P1W") in seconds
pub fn duration_secs(v: &str) -> Option<i64> {
    let (neg, rest) = match v.trim().strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, v.trim().trim_start_matches('+')),
    };
    let rest = rest.strip_prefix('P')?;
    let mut total = 0i64;
    let mut num = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' => num.push(c),
            'T' => {}
            'W' | 'D' | 'H' | 'M' | 'S' => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match c {
                    'W' => 604_800,
                    'D' => 86_400,
                    'H' => 3600,
                    'M' => 60,
                    _ => 1,
                };
            }
            _ => return None,
        }
    }
    Some(if neg { -total } else { total })
}

struct Block {
    props: Vec<Prop>,
    alarms: Vec<Vec<Prop>>,
}

/// The VEVENTs of a calendar object (each with its alarms)
fn vevents(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut cur: Option<Block> = None;
    let mut alarm: Option<Vec<Prop>> = None;
    for l in lines::unfold(text) {
        let Some(p) = lines::parse(&l) else { continue };
        let v = p.value.to_ascii_uppercase();
        match (p.name.as_str(), v.as_str()) {
            ("BEGIN", "VEVENT") => cur = Some(Block { props: Vec::new(), alarms: Vec::new() }),
            ("END", "VEVENT") => out.extend(cur.take()),
            ("BEGIN", "VALARM") if cur.is_some() => alarm = Some(Vec::new()),
            ("END", "VALARM") => {
                if let (Some(a), Some(c)) = (alarm.take(), cur.as_mut()) {
                    c.alarms.push(a);
                }
            }
            _ => {
                if let Some(a) = alarm.as_mut() {
                    a.push(p);
                } else if let Some(c) = cur.as_mut() {
                    c.props.push(p);
                }
            }
        }
    }
    out
}

/// The event (the series) in a calendar object; `fallback`: the phone's zone
pub fn parse(text: &str, fallback: &str) -> Option<Value> {
    let events = vevents(text);
    let master = events.iter().find(|b| !b.props.iter().any(|p| p.name == "RECURRENCE-ID")).or(events.first())?;
    let get = |n: &str| master.props.iter().find(|p| p.name == n);
    let (start, all_day, tz) = when(get("DTSTART")?, fallback)?;
    let end = match (get("DTEND"), get("DURATION")) {
        (Some(e), _) => when(e, fallback).map(|w| w.0),
        (None, Some(d)) => duration_secs(&d.value).map(|s| start + s * 1000),
        _ => None,
    }
    .filter(|e| *e >= start)
    .unwrap_or(if all_day { start + 86_400_000 } else { start });
    let rrule = get("RRULE").map(|p| p.value.clone()).unwrap_or_default();
    let duration = if all_day { format!("P{}D", ((end - start) / 86_400_000).max(1)) } else { format!("PT{}S", (end - start) / 1000) };
    // excluded dates, in UTC (Android's form)
    let mut ex = Vec::new();
    for p in master.props.iter().filter(|p| p.name == "EXDATE") {
        for v in p.value.split(',') {
            let one = Prop { value: v.to_owned(), ..p.clone() };
            if let Some((ms, _, _)) = when(&one, fallback) {
                ex.push(DateTime::from_timestamp_millis(ms)?.format("%Y%m%dT%H%M%SZ").to_string());
            }
        }
    }
    // alarms before the start, in minutes
    let mut reminders = Vec::new();
    for a in &master.alarms {
        let Some(t) = a.iter().find(|p| p.name == "TRIGGER") else { continue };
        if t.param("RELATED").is_some_and(|r| r.eq_ignore_ascii_case("END")) {
            continue;
        }
        let secs = if t.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME")) {
            when(t, fallback).map(|w| (w.0 - start) / 1000)
        } else {
            duration_secs(&t.value)
        };
        if let Some(s) = secs.filter(|s| *s <= 0) {
            reminders.push(-s / 60);
        }
    }
    let text_of = |n: &str| get(n).map(|p| unescape(&p.value)).unwrap_or_default();
    Some(json!({
        "title": text_of("SUMMARY"),
        "description": text_of("DESCRIPTION"),
        "location": text_of("LOCATION"),
        "start": start,
        "end": end,
        "duration": duration,
        "all_day": all_day,
        "tz": tz,
        "rrule": rrule,
        "exdate": ex.join(","),
        "uid": text_of("UID"),
        "reminders": reminders,
    }))
}

fn utc(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms).unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string()
}

/// The phone's fields as VEVENT lines (without BEGIN / END)
fn event_lines(e: &Value) -> String {
    let s = |f: &str| e[f].as_str().unwrap_or("").to_owned();
    let start = e["start"].as_i64().unwrap_or(0);
    let all_day = e["all_day"].as_bool().unwrap_or(false);
    let rrule = s("rrule");
    let end = match e["end"].as_i64() {
        Some(x) if x >= start => x,
        _ => start + duration_secs(&s("duration")).unwrap_or(if all_day { 86_400 } else { 0 }) * 1000,
    };
    let mut out = String::new();
    out.push_str(&fold(&format!("DTSTAMP:{}", utc(Utc::now().timestamp_millis()))));
    if all_day {
        let day = |ms: i64| DateTime::from_timestamp_millis(ms).unwrap_or_default().format("%Y%m%d").to_string();
        out.push_str(&fold(&format!("DTSTART;VALUE=DATE:{}", day(start))));
        out.push_str(&fold(&format!("DTEND;VALUE=DATE:{}", day(end.max(start + 86_400_000)))));
    } else if let Some(tz) = zone(&s("tz")).filter(|_| !rrule.is_empty() && s("tz") != "UTC") {
        // a series keeps its zone (its times follow daylight saving)
        let local = |ms: i64| DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&tz).format("%Y%m%dT%H%M%S").to_string();
        out.push_str(&fold(&format!("DTSTART;TZID={}:{}", s("tz"), local(start))));
        out.push_str(&fold(&format!("DTEND;TZID={}:{}", s("tz"), local(end))));
    } else {
        out.push_str(&fold(&format!("DTSTART:{}", utc(start))));
        out.push_str(&fold(&format!("DTEND:{}", utc(end))));
    }
    if !rrule.is_empty() {
        out.push_str(&fold(&format!("RRULE:{rrule}")));
    }
    if !s("exdate").is_empty() {
        out.push_str(&fold(&format!("EXDATE:{}", s("exdate"))));
    }
    out.push_str(&fold(&format!("SUMMARY:{}", escape(&s("title")))));
    if !s("location").is_empty() {
        out.push_str(&fold(&format!("LOCATION:{}", escape(&s("location")))));
    }
    if !s("description").is_empty() {
        out.push_str(&fold(&format!("DESCRIPTION:{}", escape(&s("description")))));
    }
    for m in e["reminders"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
        out.push_str(&format!(
            "BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:{}\r\nTRIGGER:-PT{}M\r\nEND:VALARM\r\n",
            escape(&s("title")),
            m.max(0)
        ));
    }
    out
}

/// The calendar object for an event: the server's text (if any) with the series' fields replaced
pub fn write(e: &Value, orig: &str, uid: &str) -> String {
    let ours = event_lines(e);
    if orig.trim().is_empty() || vevents(orig).is_empty() {
        return format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//enzimOS//enzimos-dav//EN\r\nBEGIN:VEVENT\r\n{}{}END:VEVENT\r\nEND:VCALENDAR\r\n",
            fold(&format!("UID:{}", escape(uid))),
            ours
        );
    }
    // the series' block rewritten (its alarms are the phone's), everything else as it was
    let mut out = String::new();
    let mut held: Option<Vec<String>> = None;
    for l in lines::unfold(orig) {
        let p = lines::parse(&l);
        let (name, value) = p.as_ref().map(|p| (p.name.clone(), p.value.to_ascii_uppercase())).unwrap_or_default();
        match (name.as_str(), value.as_str(), held.as_mut()) {
            ("BEGIN", "VEVENT", None) => held = Some(vec![l]),
            ("END", "VEVENT", Some(h)) => {
                let master = !h.iter().any(|x| lines::parse(x).is_some_and(|p| p.name == "RECURRENCE-ID"));
                let mut in_alarm = false;
                for x in h.iter() {
                    let xp = lines::parse(x);
                    let (n, v) = xp.as_ref().map(|p| (p.name.as_str(), p.value.to_ascii_uppercase())).unwrap_or(("", String::new()));
                    if master {
                        if n == "BEGIN" && v == "VALARM" {
                            in_alarm = true;
                        }
                        let skip = in_alarm || MANAGED.contains(&n);
                        if n == "END" && v == "VALARM" {
                            in_alarm = false;
                        }
                        if skip {
                            continue;
                        }
                    }
                    out.push_str(&fold(x));
                }
                if master {
                    out.push_str(&ours);
                }
                out.push_str("END:VEVENT\r\n");
                held = None;
            }
            (_, _, Some(h)) => h.push(l),
            _ => out.push_str(&fold(&l)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EV: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//EN\r\nBEGIN:VEVENT\r\nUID:zz-ev-1\r\nDTSTAMP:20261204T120000Z\r\n\
DTSTART;TZID=Europe/Dublin:20260708T100000\r\nDTEND;TZID=Europe/Dublin:20260708T110000\r\nSUMMARY:Standup\r\nLOCATION:Room 1\r\n\
ATTENDEE:mailto:a@example.com\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\nEXDATE;TZID=Europe/Dublin:20260715T100000\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nDESCRIPTION:r\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn reads_a_series() {
        let e = parse(EV, "UTC").unwrap();
        assert_eq!(e["title"], "Standup");
        // 10:00 Irish summer time = 09:00 UTC
        assert_eq!(e["start"], NaiveDate::from_ymd_opt(2026, 7, 8).unwrap().and_hms_opt(9, 0, 0).unwrap().and_utc().timestamp_millis());
        assert_eq!(e["duration"], "PT3600S");
        assert_eq!(e["tz"], "Europe/Dublin");
        assert_eq!(e["exdate"], "20260715T090000Z");
        assert_eq!(e["reminders"], json!([15]));
    }

    #[test]
    fn all_day_and_durations() {
        let e = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261210\nSUMMARY:x\nEND:VEVENT\n", "Europe/Dublin").unwrap();
        assert_eq!(e["all_day"], true);
        assert_eq!(e["duration"], "P1D");
        assert_eq!(duration_secs("-PT1H30M"), Some(-5400));
        assert_eq!(duration_secs("P1W"), Some(604_800));
    }

    #[test]
    fn writes_back_keeping_attendees() {
        let mut e = parse(EV, "UTC").unwrap();
        e["title"] = json!("Standup, moved");
        e["reminders"] = json!([5]);
        let out = write(&e, EV, "ignored");
        assert!(out.contains("ATTENDEE:mailto:a@example.com"));
        assert!(out.contains("UID:zz-ev-1"));
        assert!(out.contains("SUMMARY:Standup\\, moved"));
        assert_eq!(out.matches("BEGIN:VALARM").count(), 1);
        assert!(out.contains("TRIGGER:-PT5M"));
        let again = parse(&out, "UTC").unwrap();
        assert_eq!(again["start"], e["start"]);
        assert_eq!(again["rrule"], "FREQ=WEEKLY;COUNT=4");
        assert_eq!(again["exdate"], e["exdate"]);
    }

    #[test]
    fn new_event() {
        let e = json!({"title": "New", "start": 1_797_000_000_000i64, "end": 1_797_003_600_000i64, "tz": "Europe/Dublin", "reminders": []});
        let out = write(&e, "", "uid-9");
        let back = parse(&out, "UTC").unwrap();
        assert_eq!(back["start"], 1_797_000_000_000i64);
        assert_eq!(back["end"], 1_797_003_600_000i64);
        assert_eq!(back["uid"], "uid-9");
    }
}
