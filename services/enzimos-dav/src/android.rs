//! Android's contacts and calendar stores, through the compositor's bridge (EnzDav in the
//! Android app writes them as their sync adapter)

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde_json::{Value, json};

fn socket() -> String {
    std::env::var("ANDROID_BRIDGE_SOCKET").unwrap_or_else(|_| "/androidcache/android-bridge.sock".into())
}

/// One dav.* operation; Err: why it didn't happen
pub fn op(what: &str, mut req: Value) -> Result<Value, String> {
    req["op"] = json!(format!("dav.{what}"));
    let mut s = UnixStream::connect(socket()).map_err(|_| "Android isn't reachable".to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(60))).ok();
    let mut line = json!({ "cmd": "service", "request": req }).to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    for l in BufReader::new(s).lines().take(8) {
        let l = l.map_err(|_| "Android didn't answer".to_string())?;
        let Ok(v) = serde_json::from_str::<Value>(l.trim()) else { continue };
        if v["type"] == "data" {
            let r = v["items"][0].clone();
            return if r["ok"] == true { Ok(r) } else { Err(r["error"].as_str().unwrap_or("Android said no").to_owned()) };
        }
    }
    Err("Android didn't answer".into())
}

pub fn items(what: &str, req: Value) -> Result<Vec<Value>, String> {
    Ok(op(what, req)?["items"].as_array().cloned().unwrap_or_default())
}
