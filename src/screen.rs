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
    pub panel_h: u32,
}

/// The compositor's file (None: an older compositor, always 3×)
pub fn scale_state() -> Option<Scale> {
    parse_scale(&std::fs::read_to_string("/androidcache/display-scale").ok()?)
}

fn parse_scale(s: &str) -> Option<Scale> {
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')?.trim().parse::<u8>().ok());
    let (panel_w, panel_h) = s.lines().find_map(|line| {
        let (w, h) = line.strip_prefix("panel=")?.split_once('x')?;
        Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
    }).unwrap_or_default();
    Some(Scale { choice: get("choice").unwrap_or(0), auto: get("auto")?, scale: get("scale")?, panel_w, panel_h })
}

/// "1080 × 2400 · 3×": the panel as the shell is laid out on it
pub fn display_fact() -> String {
    match scale_state() {
        Some(s) if s.panel_w > 0 && s.panel_h > 0 => format!("{} × {} · {}×", s.panel_w, s.panel_h, s.scale),
        Some(s) => format!("{}× scale", s.scale),
        None => "Unknown".into(),
    }
}

/// What the shell's renderer really runs on, as it reports it (set once the Home window is open)
static RUNNING_GPU: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_running_gpu(g: &iced::system::Graphics) {
    let fact = running_gpu_fact(&g.adapter, &g.backend, &g.driver);
    eprintln!("graphics: {fact} ({}, {})", g.adapter, g.backend);
    let _ = RUNNING_GPU.set(fact);
}

/// "Mali-G78 · MaliSX2 0.7.0": the GPU and the driver the shell draws with: what its renderer
/// reports, so a driver that was configured but didn't load shows as what took over (software).
/// Before that is known: the GPU (KGSL's model) and the driver the installer picked
/// (`/opt/enzimos-mobile/gpu.env`, installer/gpu/select-driver.sh)
pub fn gpu_fact() -> String {
    if let Some(f) = RUNNING_GPU.get() {
        return f.clone();
    }
    let model = std::fs::read_to_string("/sys/class/kgsl/kgsl-3d0/gpu_model").ok();
    let env = std::fs::read_to_string("/opt/enzimos-mobile/gpu.env").unwrap_or_default();
    let driver = env.lines().find_map(|l| l.strip_prefix("ENZ_GPU_DRIVER=")).map(str::trim);
    gpu_fact_from(model.as_deref(), driver)
}

/// From the renderer's report: adapter ("Mali-G78", "Virtio-GPU Venus (Mali-G78)", "Turnip Adreno
/// (TM) 650", "llvmpipe (LLVM …)", "CPU"), backend ("Vulkan", "tiny-skia") and driver details
/// ("vendor=…;device=…;type=…;driver=…;driver_info=…")
fn running_gpu_fact(adapter: &str, backend: &str, driver: &str) -> String {
    let field = |k: &str| {
        driver.split(';').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap_or("").trim().to_owned()
    };
    let info = field("driver_info");
    if backend == "tiny-skia" || adapter == "CPU" {
        return "Software (CPU)".to_owned();
    }
    if adapter.starts_with("llvmpipe") {
        return "Software (Lavapipe)".to_owned();
    }
    if let Some(inner) = adapter.strip_prefix("Virtio-GPU Venus (").and_then(|a| a.strip_suffix(')')) {
        return format!("{inner} · Android driver (Venus)");
    }
    if let Some(pos) = info.find("malisx2.") {
        let ver: String = info[pos + "malisx2.".len()..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let ver = ver.trim_end_matches('.');
        return if ver.is_empty() { format!("{adapter} · MaliSX2") } else { format!("{adapter} · MaliSX2 {ver}") };
    }
    if adapter.contains("Turnip") {
        let digits: String = adapter.chars().filter(char::is_ascii_digit).collect();
        let gpu = if digits.is_empty() { "Adreno".to_owned() } else { format!("Adreno {digits}") };
        return format!("{gpu} · Mesa Turnip");
    }
    let name = field("driver");
    if name.is_empty() { format!("{adapter} · {backend}") } else { format!("{adapter} · {name}") }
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
        "malisx2" => "MaliSX2".to_owned(),
        d if d.starts_with("lavapipe") || d == "llvmpipe" => "Software (Lavapipe)".to_owned(),
        d => d.to_owned(),
    };
    format!("{gpu} · {driver}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn running_gpu() {
        use super::running_gpu_fact as f;
        assert_eq!(f("Mali-G78", "Vulkan", "vendor=0x13b5;device=0x0;type=IntegratedGpu;driver=malisx2;driver_info=v1.r44p1-malisx2.0.7.0.s564adafc16b0"), "Mali-G78 · MaliSX2 0.7.0");
        assert_eq!(f("Virtio-GPU Venus (Mali-G78)", "Vulkan", "driver=venus;driver_info=Mesa 26.3.1"), "Mali-G78 · Android driver (Venus)");
        assert_eq!(f("Turnip Adreno (TM) 650", "Vulkan", "driver=turnip Mesa driver;driver_info=Mesa 26"), "Adreno 650 · Mesa Turnip");
        assert_eq!(f("llvmpipe (LLVM 23.1.5, 128 bits)", "Vulkan", ""), "Software (Lavapipe)");
        assert_eq!(f("CPU", "tiny-skia", "software rasterizer"), "Software (CPU)");
    }

    #[test]
    fn scale_file() {
        let s = super::parse_scale("choice=0\nauto=3\nscale=3\ndensity=440\n").unwrap();
        assert_eq!((s.choice, s.auto, s.scale), (0, 3, 3));
        assert_eq!(super::parse_scale("choice=2\nauto=3\nscale=2\npanel=1080x2400\n").unwrap().panel_w, 1080);
        assert_eq!(super::parse_scale("auto=3\nscale=3\npanel=1080x2412").unwrap().panel_h, 2412);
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
        assert_eq!(gpu_fact_from(None, Some("lavapipe")), "GPU · Software (Lavapipe)");
        assert_eq!(gpu_fact_from(Some("Adreno650v3\n"), Some("venus")), "Adreno 650 · Android driver (Venus)");
    }
}
