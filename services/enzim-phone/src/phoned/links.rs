//! org.enzim.Phone1.AndroidApps: links a Linux app (or the browser) can't open itself, for the
//! Android app that takes them: an OAuth login answering the Android app that started it, an app
//! link, `intent:` and `market:` links. As on Android, a web link goes to an app only when the app
//! is verified (or approved) for its domain (EnzLinks on the Android side decides).

use std::time::Duration;

use serde_json::json;
use zbus::fdo;

use crate::android;

fn err(e: String) -> fdo::Error {
    fdo::Error::Failed(e)
}

/// A link to look up: bounded, no spaces or control characters, a scheme
fn checked(uri: &str) -> fdo::Result<()> {
    let scheme_ok = uri.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    if uri.len() <= 8192 && scheme_ok && !uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        Ok(())
    } else {
        Err(fdo::Error::InvalidArgs("not a link".into()))
    }
}

pub struct AndroidAppsIface;

#[zbus::interface(name = "org.enzim.Phone1.AndroidApps")]
impl AndroidAppsIface {
    /// The name of the Android app that would open `uri` ("" when none would)
    async fn handler_for(&self, uri: &str) -> fdo::Result<String> {
        checked(uri)?;
        Ok(match android::svc("links.app", json!({ "uri": uri }), Duration::from_secs(12)).await {
            Ok(v) => v["label"].as_str().unwrap_or("").to_owned(),
            Err(_) => String::new(),
        })
    }

    /// Open `uri` in the Android app that takes it, in the shell's Android frame. False when no
    /// Android app takes it.
    async fn open(&self, uri: &str) -> fdo::Result<bool> {
        checked(uri)?;
        let Ok(v) = android::svc("links.app", json!({ "uri": uri }), Duration::from_secs(12)).await else {
            return Ok(false);
        };
        let component = v["component"].as_str().unwrap_or("");
        if component.is_empty() {
            return Ok(false);
        }
        android::system_command(json!({ "cmd": "open_android_link", "component": component, "uri": uri }))
            .await
            .map_err(err)?;
        Ok(true)
    }
}
