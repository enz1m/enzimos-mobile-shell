//! API 1.3: SystemSettings (writing settings after the user allowed it) and the camera stream.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde_json::{Value, json};
use zbus::fdo;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

use crate::android::{self, DeviceState};
use crate::permissions::gate;

fn err(e: String) -> fdo::Error {
    fdo::Error::Failed(e)
}

pub struct SystemSettingsIface {
    pub now: DeviceState,
}

async fn set(h: &Header<'_>, cmd: Value) -> fdo::Result<()> {
    gate(h, "settings").await?;
    android::system_command(cmd).await.map_err(err)
}

#[zbus::interface(name = "org.enzim.Phone1.SystemSettings")]
impl SystemSettingsIface {
    async fn request_access(&self, #[zbus(header)] h: Header<'_>) -> bool {
        gate(&h, "settings").await.is_ok()
    }

    async fn set_wifi(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_wifi", "enabled": on })).await
    }
    async fn set_bluetooth(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_bluetooth", "enabled": on })).await
    }
    async fn set_mobile_data(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_mobile_data", "enabled": on })).await
    }
    async fn set_airplane_mode(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_airplane_mode", "enabled": on })).await
    }
    async fn set_brightness(&self, level: f64, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        if !(0.0..=1.0).contains(&level) {
            return Err(fdo::Error::InvalidArgs("brightness is 0.0–1.0".into()));
        }
        set(&h, json!({ "cmd": "set_brightness", "level": level.max(0.02) })).await
    }
    async fn set_auto_brightness(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_auto_brightness", "enabled": on })).await
    }
    async fn set_volume(&self, stream: &str, level: u32, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        if !matches!(stream, "media" | "ring" | "alarm") {
            return Err(fdo::Error::InvalidArgs("stream is media, ring or alarm".into()));
        }
        set(&h, json!({ "cmd": "set_volume", "stream": stream, "level": level.min(100) })).await
    }
    async fn set_ringer_mode(&self, mode: &str, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        if !matches!(mode, "normal" | "vibrate" | "silent") {
            return Err(fdo::Error::InvalidArgs("mode is normal, vibrate or silent".into()));
        }
        set(&h, json!({ "cmd": "set_ringer_mode", "mode": mode })).await
    }
    async fn set_do_not_disturb(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_dnd", "enabled": on })).await
    }
    async fn set_auto_rotate(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_auto_rotate", "enabled": on })).await
    }
    async fn set_night_light(&self, on: bool, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_night_light", "enabled": on, "temperature": null })).await
    }
    async fn set_screen_timeout(&self, seconds: u32, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        set(&h, json!({ "cmd": "set_screen_timeout", "seconds": seconds.clamp(15, 1800) })).await
    }

    #[zbus(property)]
    fn brightness(&self) -> f64 {
        self.now.brightness
    }
    #[zbus(property)]
    fn auto_brightness(&self) -> bool {
        self.now.auto_brightness
    }
    #[zbus(property)]
    fn media_volume(&self) -> u32 {
        self.now.media_volume.clamp(0, 100) as u32
    }
    #[zbus(property)]
    fn ring_volume(&self) -> u32 {
        self.now.ring_volume.clamp(0, 100) as u32
    }
    #[zbus(property)]
    fn alarm_volume(&self) -> u32 {
        self.now.alarm_volume.clamp(0, 100) as u32
    }
    #[zbus(property)]
    fn auto_rotate(&self) -> bool {
        self.now.auto_rotate
    }
    #[zbus(property)]
    fn night_light(&self) -> bool {
        self.now.night_light
    }
    #[zbus(property)]
    fn screen_timeout(&self) -> u32 {
        self.now.screen_timeout.max(0) as u32
    }
}

/// Announce what changed
pub async fn settings_changed(i: &SystemSettingsIface, old: &DeviceState, e: &SignalEmitter<'_>) -> zbus::Result<()> {
    let n = &i.now;
    macro_rules! announce {
        ($($field:ident => $prop:ident),* $(,)?) => {
            $( if old.$field != n.$field { i.$prop(e).await?; } )*
        };
    }
    announce!(
        brightness => brightness_changed,
        auto_brightness => auto_brightness_changed,
        media_volume => media_volume_changed,
        ring_volume => ring_volume_changed,
        alarm_volume => alarm_volume_changed,
        auto_rotate => auto_rotate_changed,
        night_light => night_light_changed,
        screen_timeout => screen_timeout_changed,
    );
    Ok(())
}

/// Connect to the compositor's camera socket and start a stream; the connected socket is the
/// app's (frames flow straight to it; it closes it to stop)
pub fn open_camera_stream(id: &str, width: u32, height: u32, fps: u32, format: &str) -> Result<(OwnedFd, Value), String> {
    let mut s = UnixStream::connect(format!("{}/camera.sock", android::SHARED)).map_err(|e| format!("camera unavailable: {e}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(12)));
    let mut line = json!({ "id": id, "width": width, "height": height, "fps": fps, "format": format }).to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    // the reply line, byte by byte (frames follow right after it)
    let mut reply = Vec::new();
    let mut b = [0u8; 1];
    loop {
        match s.read(&mut b) {
            Ok(1) if b[0] == b'\n' => break,
            Ok(1) => reply.push(b[0]),
            _ => return Err("camera did not answer".into()),
        }
        if reply.len() > 4096 {
            return Err("bad camera reply".into());
        }
    }
    let v: Value = serde_json::from_slice(&reply).map_err(|e| e.to_string())?;
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(v.get("error").and_then(Value::as_str).unwrap_or("camera unavailable").to_owned());
    }
    let _ = s.set_read_timeout(None);
    Ok((OwnedFd::from(s), v))
}
