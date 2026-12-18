//! 1.9: texts sent later (`dev.enzim.Phone1.TextsLater`: an exact Android alarm sends each one,
//! also while nothing on the Linux side runs) and blocking a number (`dev.enzim.Phone1.Blocking`:
//! Android's blocked numbers, no more calls or texts from it).

use std::time::Duration;

use enzimos_phone::ScheduledText;
use serde_json::json;
use zbus::fdo;
use zbus::message::Header;

use crate::android;
use crate::permissions::gate;

const WAIT: Duration = Duration::from_secs(8);

fn err(e: String) -> fdo::Error {
    fdo::Error::Failed(e)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct TextsLaterIface;

#[zbus::interface(name = "dev.enzim.Phone1.TextsLater")]
impl TextsLaterIface {
    async fn schedule(&self, address: &str, body: &str, sim: i32, at_ms: i64, #[zbus(header)] h: Header<'_>) -> fdo::Result<i64> {
        gate(&h, "messages").await?;
        if address.trim().is_empty() || body.trim().is_empty() {
            return Err(fdo::Error::InvalidArgs("address and body must not be empty".into()));
        }
        if at_ms <= now_ms() {
            return Err(fdo::Error::InvalidArgs("that time has passed".into()));
        }
        // (Android keeps them by an int id)
        let id = (now_ms() / 1000) & 0x0fff_ffff;
        android::svc("smslater.set", json!({ "id": id, "at": at_ms, "number": address.trim(), "body": body, "sub": sim }), WAIT)
            .await
            .map_err(err)?;
        Ok(id)
    }

    async fn list(&self, #[zbus(header)] h: Header<'_>) -> fdo::Result<Vec<ScheduledText>> {
        gate(&h, "messages").await?;
        let v = android::svc("smslater.list", json!({}), WAIT).await.map_err(err)?;
        let mut out: Vec<ScheduledText> = v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| ScheduledText {
                id: t["id"].as_i64().unwrap_or(-1),
                address: t["number"].as_str().unwrap_or("").to_owned(),
                body: t["body"].as_str().unwrap_or("").to_owned(),
                at_ms: t["at"].as_i64().unwrap_or(0),
            })
            .collect();
        out.sort_by_key(|t| t.at_ms);
        Ok(out)
    }

    async fn cancel(&self, id: i64, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "messages").await?;
        android::svc("smslater.cancel", json!({ "id": id }), WAIT).await.map_err(err)?;
        Ok(())
    }
}

pub struct BlockingIface;

#[zbus::interface(name = "dev.enzim.Phone1.Blocking")]
impl BlockingIface {
    async fn block(&self, number: &str, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        gate(&h, "messages").await?;
        if number.trim().is_empty() {
            return Err(fdo::Error::InvalidArgs("no number".into()));
        }
        android::svc("calls.screen_block", json!({ "number": number.trim() }), WAIT).await.map_err(err)?;
        Ok(())
    }
}
