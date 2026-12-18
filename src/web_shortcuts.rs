//! Websites on the Home screen (Chrome / Safari "Add to Home screen"). The sandboxed browser asks
//! over its bus (`notifications::WebShortcuts`); once the person accepts, a launcher entry that
//! opens the site in the browser is written to `~/.local/share/applications` and put on Home.

use std::path::{Path, PathBuf};

fn apps_dir() -> PathBuf {
    crate::paths::in_home(".local/share/applications")
}
fn icons_dir() -> PathBuf {
    crate::paths::in_home(".local/share/icons")
}
/// The browser's favicon cache: the only place an icon may be read from
const FAVICONS: &str = "/home/enzimweb/.cache/enzim-browser/favicons";

/// A stable id for an address (FNV-1a)
fn key(url: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The address as one Exec word: no quoting in the shell's parser, so the few characters that
/// could matter are percent-encoded (whitespace was refused before)
fn exec_word(url: &str) -> String {
    url.chars()
        .map(|c| match c {
            '"' => "%22".to_owned(),
            '\'' => "%27".to_owned(),
            '`' => "%60".to_owned(),
            '$' => "%24".to_owned(),
            '\\' => "%5C".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// Re-encode the site's icon from the browser's favicon cache (never another path, never the
/// bytes as given), drawn on a 192 px tile
fn copy_icon(icon: Option<&str>, to: &Path) -> bool {
    let Some(icon) = icon else { return false };
    let Ok(real) = std::fs::canonicalize(icon) else { return false };
    if !real.starts_with(FAVICONS) || std::fs::metadata(&real).map(|m| m.len() > 1 << 20).unwrap_or(true) {
        return false;
    }
    let Ok(picture) = image::open(&real) else { return false };
    std::fs::create_dir_all(icons_dir()).is_ok() && tile(&picture.to_rgba8()).save_with_format(to, image::ImageFormat::Png).is_ok()
}

/// The site's icon on a white rounded tile (Chrome's shortcut look): a 16–32 px favicon blown up
/// to the whole icon was a blur of big pixels
fn tile(icon: &image::RgbaImage) -> image::RgbaImage {
    const SIZE: u32 = 192;
    const INNER: u32 = 116;
    const RADIUS: f32 = 44.0;
    let mut out = image::RgbaImage::new(SIZE, SIZE);
    for (x, y, px) in out.enumerate_pixels_mut() {
        // rounded square, anti-aliased over one pixel
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let dx = (RADIUS - cx).max(cx - (SIZE as f32 - RADIUS)).max(0.0);
        let dy = (RADIUS - cy).max(cy - (SIZE as f32 - RADIUS)).max(0.0);
        let d = (dx * dx + dy * dy).sqrt() - RADIUS;
        let a = (0.5 - d).clamp(0.0, 1.0);
        *px = image::Rgba([255, 255, 255, (a * 255.0) as u8]);
    }
    let (w, h) = icon.dimensions();
    let scale = INNER as f32 / w.max(h).max(1) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let small = image::imageops::resize(icon, nw, nh, image::imageops::FilterType::CatmullRom);
    image::imageops::overlay(&mut out, &small, i64::from((SIZE - nw) / 2), i64::from((SIZE - nh) / 2));
    out
}

/// Write the launcher entry; returns its desktop id
pub fn create(title: &str, url: &str, icon: Option<&str>) -> Result<String, String> {
    let k = key(url);
    let id = format!("enzim-web-{k}.desktop");
    let icon_path = icons_dir().join(format!("enzim-web-{k}.png"));
    let icon_line = if copy_icon(icon, &icon_path) {
        icon_path.display().to_string()
    } else {
        // no site icon: the browser's own (an unknown icon name drew a generic placeholder)
        "/usr/local/share/enzim-icons/browser.svg".to_owned()
    };
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName={title}\nComment={host}\nExec=/usr/local/bin/enzim-browser-launch {exec}\nIcon={icon_line}\nCategories=Network;\nX-Enzim-Web-Shortcut=true\n",
        host = crate::notifications::web_host(url).unwrap_or_default(),
        exec = exec_word(url),
    );
    std::fs::create_dir_all(apps_dir()).map_err(|e| e.to_string())?;
    let path = apps_dir().join(&id);
    let tmp = apps_dir().join(format!(".{id}.part"));
    std::fs::write(&tmp, entry).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Delete a website shortcut's entry and icon (only `enzim-web-<hex>.desktop` ids)
pub fn remove(id: &str) {
    let Some(k) = shortcut_key(id) else { return };
    let _ = std::fs::remove_file(apps_dir().join(id));
    let _ = std::fs::remove_file(icons_dir().join(format!("enzim-web-{k}.png")));
}

/// The hex key of a website shortcut's desktop id (`enzim-web-<hex>.desktop`), else None: nothing
/// else is ever deleted
fn shortcut_key(id: &str) -> Option<&str> {
    let k = id.strip_prefix("enzim-web-")?.strip_suffix(".desktop")?;
    (!k.is_empty() && k.bytes().all(|b| b.is_ascii_hexdigit())).then_some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shortcut_ids_can_be_removed() {
        assert_eq!(shortcut_key("enzim-web-5761ddd6a21cf67a.desktop"), Some("5761ddd6a21cf67a"));
        assert_eq!(shortcut_key("enzim-web-../../etc/x.desktop"), None);
        assert_eq!(shortcut_key("enzim-web-.desktop"), None);
        assert_eq!(shortcut_key("dev.enzim.Browser.desktop"), None);
        assert_eq!(shortcut_key("enzim-web-abc"), None);
    }

    #[test]
    fn icons_land_centred_on_a_rounded_tile() {
        let icon = image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255]));
        let t = tile(&icon);
        assert_eq!(t.dimensions(), (192, 192));
        assert_eq!(t.get_pixel(96, 96).0, [255, 0, 0, 255]);
        assert_eq!(t.get_pixel(0, 0)[3], 0, "corner is outside the rounding");
        assert_eq!(t.get_pixel(96, 4).0, [255, 255, 255, 255]);
    }

    #[test]
    fn exec_word_has_nothing_to_unquote() {
        assert_eq!(exec_word("https://a.example/?q=\"x\"&y=$z"), "https://a.example/?q=%22x%22&y=%24z");
        assert_eq!(key("https://a.example/"), key("https://a.example/"));
        assert_ne!(key("https://a.example/"), key("https://b.example/"));
    }
}
