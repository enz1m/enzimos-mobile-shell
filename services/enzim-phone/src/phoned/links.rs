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

    /// The Android apps that take something shared (Android's share menu), as JSON: [{component,
    /// package, label, app, icon}] (icon: a PNG under /androidcache/share-icons)
    async fn share_targets(&self, mime: &str, multiple: bool) -> fdo::Result<String> {
        if mime.len() > 200 || mime.chars().any(char::is_control) {
            return Err(fdo::Error::InvalidArgs("not a type".into()));
        }
        let v = android::svc("share.targets", json!({ "mime": mime, "multiple": multiple }), Duration::from_secs(12))
            .await
            .map_err(err)?;
        Ok(v["targets"].to_string())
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

    /// Call back in the Android app a call was in (the Phone app's Recents): the contact's own
    /// call entry in that app (WhatsApp's "Voice call"), else the app. False when it isn't installed.
    async fn call_back(&self, package: &str, number: &str, name: &str) -> fdo::Result<bool> {
        let package_ok = !package.is_empty()
            && package.len() <= 200
            && package.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        if !package_ok || number.len() > 64 || name.len() > 200 {
            return Err(fdo::Error::InvalidArgs("not an app call".into()));
        }
        let req = json!({ "package": package, "number": number, "name": name });
        let Ok(v) = android::svc("calls.app_callback", req, Duration::from_secs(12)).await else {
            return Ok(false);
        };
        let component = v["component"].as_str().unwrap_or("");
        if component.is_empty() {
            return Ok(false);
        }
        let uri = match v["uri"].as_str().unwrap_or("") {
            "" => format!("intent:#Intent;package={package};end"),
            u => u.to_owned(),
        };
        android::system_command(json!({ "cmd": "open_android_link", "component": component, "uri": uri }))
            .await
            .map_err(err)?;
        Ok(true)
    }
}
