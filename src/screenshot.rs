//! Screenshots (Android / iOS): the Control Center's Screenshot tile, or volume up + volume down
//! together, has the compositor read its next frame back (`renderer.rs`) into
//! `/androidcache/screenshot.rgba`; on `screenshot_ready` the shell saves it as a PNG in
//! `~/Pictures/Screenshots` (Android's own Screenshots folder: storage sync puts it in the
//! Gallery) and shows it in the corner for a moment (a notification only if it failed).

use std::path::PathBuf;

/// The compositor's raw read-back frame (see `hardware_bridge::SCREENSHOT_PATH`).
const RAW: &str = "/androidcache/screenshot.rgba";
/// Where screenshots go (bind mount of Android's Pictures).
pub fn folder() -> PathBuf {
    crate::paths::in_home("Pictures/Screenshots")
}

/// Notification ids the shell posts itself (no D-Bus sender to answer) start here.
pub const SHELL_NOTIF_BASE: u32 = 0xF000_0000;
pub const SCREENSHOT_NOTIF: u32 = SHELL_NOTIF_BASE + 1;

/// The last saved screenshot's small picture (width, height, RGBA) for the corner preview
static THUMB: std::sync::Mutex<Option<(u32, u32, Vec<u8>)>> = std::sync::Mutex::new(None);

pub fn take_thumbnail() -> Option<(u32, u32, Vec<u8>)> {
    THUMB.lock().ok()?.take()
}

/// Save the read-back frame as a PNG; returns the file name.
pub fn save(utc_offset_sec: i64) -> Result<String, String> {
    let raw = std::fs::read(RAW).map_err(|e| format!("read: {e}"))?;
    let w = u32::from_le_bytes(raw.get(0..4).ok_or("short")?.try_into().map_err(|_| "header")?);
    let h = u32::from_le_bytes(raw.get(4..8).ok_or("short")?.try_into().map_err(|_| "header")?);
    let mut pixels = raw.get(8..).ok_or("short")?.to_vec();
    if w == 0 || h == 0 || pixels.len() != (w as usize) * (h as usize) * 4 {
        return Err("size mismatch".into());
    }
    // the framebuffer's alpha is not the picture's: every pixel shows
    for a in pixels.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    let image = image::RgbaImage::from_raw(w, h, pixels).ok_or("buffer")?;
    // the corner preview's picture (Android / iOS), small: the preview window is 88 dp wide
    let small = image::imageops::thumbnail(&image, 264, 264 * h / w.max(1));
    if let Ok(mut thumb) = THUMB.lock() {
        *thumb = Some((small.width(), small.height(), small.into_raw()));
    }
    std::fs::create_dir_all(folder()).map_err(|e| format!("folder: {e}"))?;
    let t = crate::home::local_now(utc_offset_sec);
    let name = format!(
        "Screenshot_{:04}{:02}{:02}-{:02}{:02}{:02}.png",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    let path = folder().join(&name);
    let tmp = folder().join(format!(".{name}.part"));
    image
        .save_with_format(&tmp, image::ImageFormat::Png)
        .map_err(|e| format!("png: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename: {e}"))?;
    let _ = std::fs::remove_file(RAW);
    Ok(name)
}
