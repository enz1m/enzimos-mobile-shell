//! dev.enzim.Phone1.Calendars (1.8): the phone's calendars (Android's calendar store: the accounts
//! synced by enzimos-dav, Android apps' own) for Linux apps, as iCalendar. A change is marked for
//! its account's sync on the Android side, and the sync is started at once.

use std::time::Duration;

use enzimos_phone::{PhoneCalendar, PhoneEvent};
use serde_json::{Value, json};
use zbus::fdo;
use zbus::message::Header;

use crate::permissions::gate;
use crate::{android, ical};

const WAIT: Duration = Duration::from_secs(20);
/// (an app asking for years of events at once gets this much)
const MAX_RANGE_MS: i64 = 3 * 366 * 86_400_000;

fn err(e: String) -> fdo::Error {
    fdo::Error::Failed(e)
}

/// The phone's time zone (floating times are in it)
async fn zone() -> String {
    android::svc("dav.accounts", json!({}), Duration::from_secs(5))
        .await
        .ok()
        .and_then(|v| v["tz"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "UTC".into())
}

/// The event's fields from an app's iCalendar
async fn fields(ics: &str) -> fdo::Result<Value> {
    if ics.len() > 1 << 20 {
        return Err(fdo::Error::InvalidArgs("event too large".into()));
    }
    ical::parse(ics, &zone().await).ok_or_else(|| fdo::Error::InvalidArgs("no VEVENT with a start in it".into()))
}

/// Ask the sync service to sync now (if it runs; quietly otherwise)
fn sync_soon() {
    tokio::spawn(async {
        if let Ok(mut s) = tokio::net::UnixStream::connect("/tmp/enzimos-dav/control.sock").await {
            use tokio::io::AsyncWriteExt;
            let _ = s.write_all(b"{\"cmd\":\"sync\"}\n").await;
        }
    });
}

pub struct CalendarsIface;

#[zbus::interface(name = "dev.enzim.Phone1.Calendars")]
impl CalendarsIface {
    async fn list(&self, #[zbus(header)] h: Header<'_>) -> fdo::Result<Vec<PhoneCalendar>> {
        gate(&h, "calendar").await?;
        let v = android::svc("calendar.list", json!({}), WAIT).await.map_err(err)?;
        Ok(v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| PhoneCalendar {
                id: c["id"].as_i64().unwrap_or(-1),
                name: c["name"].as_str().unwrap_or("").to_owned(),
                account: c["account"].as_str().unwrap_or("").to_owned(),
                color: c["color"].as_str().unwrap_or("#2E7CE4").to_owned(),
                writable: c["writable"].as_bool().unwrap_or(false),
            })
            .collect())
    }

    async fn events(&self, from_ms: i64, to_ms: i64, #[zbus(header)] h: Header<'_>) -> fdo::Result<Vec<PhoneEvent>> {
        gate(&h, "calendar").await?;
        if to_ms <= from_ms {
            return Ok(Vec::new());
        }
        let to_ms = to_ms.min(from_ms.saturating_add(MAX_RANGE_MS));
        let v = android::svc("calendar.events", json!({ "from": from_ms, "to": to_ms }), WAIT).await.map_err(err)?;
        let mut items: Vec<Value> = v["items"].as_array().cloned().unwrap_or_default();
        // an exception to a series (one meeting moved): left out of the series, shown on its own
        let moved: Vec<(i64, i64)> = items.iter().filter_map(|e| Some((e["original_id"].as_i64()?, e["original_time"].as_i64()?))).collect();
        for (series, at) in moved {
            if let Some(s) = items.iter_mut().find(|e| e["id"].as_i64() == Some(series)) {
                let stamp = chrono::DateTime::from_timestamp_millis(at).map(|d| d.format("%Y%m%dT%H%M%SZ").to_string()).unwrap_or_default();
                let ex = s["exdate"].as_str().unwrap_or("").to_owned();
                s["exdate"] = json!(if ex.is_empty() { stamp } else { format!("{ex},{stamp}") });
            }
        }
        Ok(items
            .into_iter()
            .map(|e| {
                let id = e["id"].as_i64().unwrap_or(-1);
                let uid = match e["uid"].as_str().filter(|u| !u.is_empty()) {
                    Some(u) if e["original_id"].is_null() => u.to_owned(),
                    Some(u) => format!("{u}-{id}"),
                    None => format!("android-event-{id}@enzimos"),
                };
                PhoneEvent { id, calendar: e["calendar"].as_i64().unwrap_or(-1), ics: ical::write(&e, "", &uid) }
            })
            .collect())
    }

    async fn add(&self, calendar: i64, ics: &str, #[zbus(header)] h: Header<'_>) -> fdo::Result<i64> {
        gate(&h, "calendar").await?;
        let e = fields(ics).await?;
        let v = android::svc("calendar.add", json!({ "calendar": calendar, "event": e }), WAIT).await.map_err(err)?;
        sync_soon();
        Ok(v["id"].as_i64().unwrap_or(-1))
    }

    async fn update(&self, id: i64, ics: &str, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "calendar").await?;
        let e = fields(ics).await?;
        android::svc("calendar.update", json!({ "id": id, "event": e }), WAIT).await.map_err(err)?;
        sync_soon();
        Ok(())
    }

    async fn delete(&self, id: i64, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "calendar").await?;
        android::svc("calendar.delete", json!({ "id": id }), WAIT).await.map_err(err)?;
        sync_soon();
        Ok(())
    }
}
