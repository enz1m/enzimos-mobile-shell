//! The compositor's hardware bridge (the shell's own source of phone state): Android's
//! notifications, the battery and the clipboard come from its broadcasts; notification buttons,
//! the clipboard and texts go through its commands

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::broadcast;

const SOCKET: &str = "/androidcache/android-bridge.sock";

/// What the phone has now, as the bridge broadcasts it
#[derive(Debug, Clone)]
pub enum Event {
    /// Android's notifications (key, package, app name, title, text, buttons [(index, title, reply)],
    /// ongoing) and the battery (level, charging)
    State { notifications: Vec<Notif>, battery: (u8, bool) },
    /// Text copied on the phone
    Clipboard(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notif {
    pub key: String,
    pub package: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub actions: Vec<(i32, String, bool)>,
    pub clearable: bool,
}

fn notif(v: &Value) -> Option<Notif> {
    let key = v["key"].as_str()?.to_owned();
    if key.is_empty() {
        return None;
    }
    let package = v["pkg"].as_str().filter(|p| !p.is_empty()).map(str::to_owned).unwrap_or_else(|| key.split('|').nth(1).unwrap_or("").to_owned());
    let app = v["app_label"].as_str().filter(|a| !a.is_empty()).or(v["app"].as_str()).unwrap_or(&package).to_owned();
    let actions = v["actions"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| Some((x["index"].as_i64()? as i32, x["title"].as_str()?.to_owned(), x["reply"].as_bool().unwrap_or(false))))
                .collect()
        })
        .unwrap_or_default();
    Some(Notif {
        key,
        package,
        app,
        title: v["title"].as_str().unwrap_or("").to_owned(),
        text: v["text"].as_str().unwrap_or("").to_owned(),
        actions,
        clearable: v["clearable"].as_bool().unwrap_or(true),
    })
}

/// Follow the bridge's broadcasts for as long as the service runs (reconnecting)
pub async fn follow(tx: broadcast::Sender<Event>) {
    loop {
        if let Ok(mut s) = UnixStream::connect(SOCKET).await
            && s.write_all(b"{\"cmd\":\"subscribe\"}\n").await.is_ok()
        {
            let mut lines = BufReader::new(s).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
                match v["type"].as_str() {
                    Some("state") => {
                        let notifications = v["notifications"].as_array().map(|a| a.iter().filter_map(notif).collect()).unwrap_or_default();
                        let level = v["battery_level"].as_i64().unwrap_or(0).clamp(0, 100) as u8;
                        let charging = v["battery_charging"].as_bool().unwrap_or(false);
                        let _ = tx.send(Event::State { notifications, battery: (level, charging) });
                    }
                    Some("clipboard") => {
                        if let Some(t) = v["text"].as_str() {
                            let _ = tx.send(Event::Clipboard(t.to_owned()));
                        }
                    }
                    _ => {}
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// One request, its first reply line
pub async fn request(cmd: Value, wait: Duration) -> Option<Value> {
    let fut = async {
        let mut s = UnixStream::connect(SOCKET).await.ok()?;
        let mut line = serde_json::to_vec(&cmd).ok()?;
        line.push(b'\n');
        s.write_all(&line).await.ok()?;
        let mut lines = BufReader::new(s).lines();
        // (the first lines may be broadcasts; the reply is data or an ack)
        for _ in 0..8 {
            let l = lines.next_line().await.ok()??;
            if let Ok(v) = serde_json::from_str::<Value>(l.trim())
                && (v["type"] == "data" || v.get("ok").is_some())
            {
                return Some(v);
            }
        }
        None
    };
    tokio::time::timeout(wait, fut).await.ok().flatten()
}

/// A command that gets no reply
pub async fn send(cmd: Value) {
    if let Ok(Ok(mut s)) = tokio::time::timeout(Duration::from_secs(2), UnixStream::connect(SOCKET)).await
        && let Ok(mut line) = serde_json::to_vec(&cmd)
    {
        line.push(b'\n');
        let _ = s.write_all(&line).await;
    }
}

pub async fn set_clipboard(text: &str) {
    send(json!({ "cmd": "set_clipboard", "text": text })).await;
}

pub async fn dismiss(key: &str) {
    send(json!({ "cmd": "dismiss_android_notification", "key": key })).await;
}

/// A notification's button (with typed text for a reply)
pub async fn notif_action(key: &str, index: i32, text: Option<&str>) -> Result<(), String> {
    let mut req = json!({ "op": "notif.action", "key": key, "index": index });
    if let Some(t) = text {
        req["text"] = json!(t);
    }
    match request(json!({ "cmd": "service", "request": req }), Duration::from_secs(5)).await {
        Some(v) if v["items"][0]["ok"] == true => Ok(()),
        Some(v) => Err(v["items"][0]["error"].as_str().unwrap_or("failed").to_owned()),
        None => Err("the phone didn't answer".into()),
    }
}

/// Android's texts: (address, body, date ms, incoming), newest first
pub async fn sms_list() -> Result<Vec<(String, String, i64, bool)>, String> {
    let v = request(json!({ "cmd": "get_sms_list" }), Duration::from_secs(10)).await.ok_or("the phone didn't answer")?;
    let rows = v["items"].as_array().ok_or("no texts")?;
    let mut out: Vec<(String, String, i64, bool)> = rows
        .iter()
        .filter_map(|r| {
            Some((
                r["address"].as_str()?.to_owned(),
                r["body"].as_str().unwrap_or("").to_owned(),
                r["date"].as_str().and_then(|d| d.trim().parse().ok()).or(r["date"].as_i64()).unwrap_or(0),
                r["incoming"].as_bool().unwrap_or(false),
            ))
        })
        .collect();
    out.sort_by(|a, b| b.2.cmp(&a.2));
    Ok(out)
}

/// Contacts' names by number
pub async fn contacts() -> Vec<(String, String)> {
    let Some(v) = request(json!({ "cmd": "get_contacts" }), Duration::from_secs(8)).await else { return Vec::new() };
    v["items"]
        .as_array()
        .map(|a| a.iter().filter_map(|c| Some((c["number"].as_str()?.to_owned(), c["name"].as_str()?.to_owned()))).collect())
        .unwrap_or_default()
}

pub async fn send_sms(address: &str, body: &str) -> Result<(), String> {
    match request(json!({ "cmd": "send_sms", "number": address, "body": body, "sub_id": Value::Null }), Duration::from_secs(10)).await {
        Some(v) if v["ok"] == true => Ok(()),
        Some(v) => Err(v["error"].as_str().unwrap_or("not sent").to_owned()),
        None => Err("the phone didn't answer".into()),
    }
}
