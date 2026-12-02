//! The screen's size in dp, as the compositor gives it to the shell's full-screen Home window
//! (the panel's pixels ÷ the scale: 1080 × 2400 at 3× is 360 × 800, 1080 × 2340 is 360 × 780).
//! Layout follows it, so a phone with another screen gets its dock, edges and pages where they
//! belong. 360 × 800 until the first configure arrives.

use std::sync::atomic::{AtomicU32, Ordering};

static W: AtomicU32 = AtomicU32::new(0x43B4_0000); // 360.0
static H: AtomicU32 = AtomicU32::new(0x4448_0000); // 800.0

/// The screen's width in dp
pub fn w() -> f32 {
    f32::from_bits(W.load(Ordering::Relaxed))
}

/// The screen's height in dp
pub fn h() -> f32 {
    f32::from_bits(H.load(Ordering::Relaxed))
}

/// The Home window's size (full screen); true when it changed. Sizes no phone has (a window not
/// yet configured, a desktop-mode monitor) are ignored.
pub fn set(size: iced::Size) -> bool {
    if !(240.0..=1200.0).contains(&size.width) || !(400.0..=2400.0).contains(&size.height) {
        return false;
    }
    let changed = (size.width - w()).abs() > 0.5 || (size.height - h()).abs() > 0.5;
    W.store(size.width.to_bits(), Ordering::Relaxed);
    H.store(size.height.to_bits(), Ordering::Relaxed);
    changed
}

/// The compositor's output scale (dp → panel pixels) as it keeps it in the shared folder
/// (android/src/main/rust/src/display_scale.rs): what Settings → Display picked (0 Auto), what
/// Auto gives (Android's density), what is in use
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    pub choice: u8,
    pub auto: u8,
    pub scale: u8,
    /// The panel's width in pixels (0: not known)
    pub panel_w: u32,
}

/// The compositor's file (None: an older compositor, always 3×)
pub fn scale_state() -> Option<Scale> {
    parse_scale(&std::fs::read_to_string("/androidcache/display-scale").ok()?)
}

fn parse_scale(s: &str) -> Option<Scale> {
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')?.trim().parse::<u8>().ok());
    let panel_w = s
        .lines()
        .find_map(|l| l.strip_prefix("panel=")?.split('x').next()?.trim().parse().ok())
        .unwrap_or(0);
    Some(Scale { choice: get("choice").unwrap_or(0), auto: get("auto")?, scale: get("scale")?, panel_w })
}

/// "1080 × 2400 · 3×": the panel as the shell is laid out on it
pub fn display_fact() -> String {
    let k = scale_state().map_or(3.0, |s| s.scale as f32);
    format!("{} × {} · {}×", (w() * k).round(), (h() * k).round(), k)
}

/// "Adreno 650 · Mesa Turnip": the GPU (KGSL's model) and the Vulkan driver the installer picked
/// (`/opt/enzui/gpu.env`, installer/gpu/select-driver.sh); read once
pub fn gpu_fact() -> &'static str {
    static FACT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FACT.get_or_init(|| {
        let model = std::fs::read_to_string("/sys/class/kgsl/kgsl-3d0/gpu_model").ok();
        let env = std::fs::read_to_string("/opt/enzui/gpu.env").unwrap_or_default();
        let driver = env.lines().find_map(|l| l.strip_prefix("ENZ_GPU_DRIVER=")).map(str::trim);
        gpu_fact_from(model.as_deref(), driver)
    })
}

fn gpu_fact_from(model: Option<&str>, driver: Option<&str>) -> String {
    // "Adreno650v3" → "Adreno 650"
    let gpu = match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) if m.starts_with("Adreno") => {
            let digits: String = m["Adreno".len()..].chars().take_while(char::is_ascii_digit).collect();
            if digits.is_empty() { m.to_owned() } else { format!("Adreno {digits}") }
        }
        Some(m) => m.to_owned(),
        None => "GPU".to_owned(),
    };
    let driver = match driver.unwrap_or("") {
        "" => return gpu,
        d if d.starts_with("turnip") => "Mesa Turnip".to_owned(),
        "venus" => "Android driver (Venus)".to_owned(),
        d if d.starts_with("lavapipe") || d == "llvmpipe" => "software (Lavapipe)".to_owned(),
        d => d.to_owned(),
    };
    format!("{gpu} · {driver}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn scale_file() {
        let s = super::parse_scale("choice=0\nauto=3\nscale=3\ndensity=440\n").unwrap();
        assert_eq!((s.choice, s.auto, s.scale), (0, 3, 3));
        assert_eq!(super::parse_scale("choice=2\nauto=3\nscale=2\npanel=1080x2400\n").unwrap().panel_w, 1080);
        assert!(super::parse_scale("").is_none());
    }

    use super::*;

    #[test]
    fn follows_the_home_window_and_ignores_odd_sizes() {
        assert_eq!((w(), h()), (360.0, 800.0));
        assert!(set(iced::Size::new(360.0, 780.0)));
        assert_eq!((w(), h()), (360.0, 780.0));
        assert!(!set(iced::Size::new(360.0, 780.0)));
        assert!(!set(iced::Size::new(1.0, 1.0)));
        assert!(!set(iced::Size::new(2560.0, 1440.0)));
        assert_eq!((w(), h()), (360.0, 780.0));
        set(iced::Size::new(360.0, 800.0));
    }

    #[test]
    fn device_facts_read_like_settings() {
        assert_eq!(gpu_fact_from(Some("Adreno650v3\n"), Some("turnip-git")), "Adreno 650 · Mesa Turnip");
        assert_eq!(gpu_fact_from(Some("Adreno740v2"), None), "Adreno 740");
        assert_eq!(gpu_fact_from(None, Some("lavapipe")), "GPU · software (Lavapipe)");
        assert_eq!(gpu_fact_from(Some("Adreno650v3\n"), Some("venus")), "Adreno 650 · Android driver (Venus)");
    }
}
