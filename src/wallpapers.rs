//! Wallpapers: nature photos (CC0 / public domain, see assets/wallpapers/CREDITS.md), cropped
//! to the phone's 1080×2400 and embedded in the binary, with small thumbnails for the pickers.
//! The colours are measured from each photo: they seed the "tinted" theme, and `light_top`
//! picks dark status-bar ink over a light sky.

use std::sync::{Mutex, OnceLock};

use iced::widget::image::{self, Image};
use iced::{Color, ContentFit, Element, Length};

#[derive(Debug, Clone, Copy)]
pub struct WallpaperSpec {
    pub name: &'static str,
    /// Average colours of the top / middle / bottom bands
    pub top: Color,
    pub mid: Color,
    pub bottom: Color,
    /// Dominant colours (theme seed)
    pub orb1: Color,
    pub orb2: Color,
    pub orb3: Color,
    /// A light picture overall: choosing it switches to the light theme
    pub is_light: bool,
    /// Light behind the status bar: dark clock and icons over it
    pub light_top: bool,
    pub image: &'static [u8],
    pub thumb: &'static [u8],
}

/// Settings version of `wallpaper_id`s (the photo set replaced the generated wallpapers)
pub const WALLPAPER_SET_VERSION: u32 = 2;

/// Map a wallpaper id from the generated set (version < 2) to the closest photo
pub fn migrate_old_id(old: usize) -> usize {
    match old {
        0 => 7,       // Midnight Aurora -> Milky Way
        8 => 0,       // Alpine Dawn -> Mirror Peaks
        9 => 3,       // Mirror Lake -> Cloud Mirror
        10 | 14 => 4, // Pine Valley / Misty Hills -> Misty Pines
        11 => 6,      // Northern Lights
        12 => 9,      // Desert Dunes -> Sahara Dunes
        13 => 8,      // Ocean Sunset -> Beach Sunset
        _ => 0,
    }
}

pub const WALLPAPERS: &[WallpaperSpec] = &[
    WallpaperSpec {
        name: "Mirror Peaks",
        top: Color::from_rgb(0.639, 0.759, 0.905),
        mid: Color::from_rgb(0.511, 0.519, 0.522),
        bottom: Color::from_rgb(0.216, 0.313, 0.412),
        orb1: Color::from_rgb(0.647, 0.761, 0.882),
        orb2: Color::from_rgb(0.216, 0.294, 0.369),
        orb3: Color::from_rgb(0.314, 0.392, 0.467),
        is_light: false,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/mirror_peaks.jpg"),
        thumb: include_bytes!("../assets/wallpapers/mirror_peaks_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Lake at Dusk",
        top: Color::from_rgb(0.453, 0.503, 0.539),
        mid: Color::from_rgb(0.174, 0.206, 0.220),
        bottom: Color::from_rgb(0.206, 0.155, 0.140),
        orb1: Color::from_rgb(0.031, 0.082, 0.102),
        orb2: Color::from_rgb(0.914, 0.718, 0.612),
        orb3: Color::from_rgb(0.345, 0.227, 0.192),
        is_light: false,
        light_top: false,
        image: include_bytes!("../assets/wallpapers/lake_at_dusk.jpg"),
        thumb: include_bytes!("../assets/wallpapers/lake_at_dusk_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Glacier Lake",
        top: Color::from_rgb(0.621, 0.724, 0.835),
        mid: Color::from_rgb(0.306, 0.346, 0.381),
        bottom: Color::from_rgb(0.385, 0.396, 0.304),
        orb1: Color::from_rgb(0.439, 0.561, 0.624),
        orb2: Color::from_rgb(0.200, 0.224, 0.231),
        orb3: Color::from_rgb(0.286, 0.325, 0.345),
        is_light: false,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/glacier_lake.jpg"),
        thumb: include_bytes!("../assets/wallpapers/glacier_lake_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Cloud Mirror",
        top: Color::from_rgb(0.683, 0.722, 0.835),
        mid: Color::from_rgb(0.332, 0.367, 0.461),
        bottom: Color::from_rgb(0.551, 0.473, 0.475),
        orb1: Color::from_rgb(0.725, 0.718, 0.796),
        orb2: Color::from_rgb(0.345, 0.337, 0.376),
        orb3: Color::from_rgb(0.663, 0.600, 0.624),
        is_light: true,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/cloud_mirror.jpg"),
        thumb: include_bytes!("../assets/wallpapers/cloud_mirror_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Misty Pines",
        top: Color::from_rgb(0.726, 0.703, 0.719),
        mid: Color::from_rgb(0.367, 0.393, 0.422),
        bottom: Color::from_rgb(0.082, 0.110, 0.120),
        orb1: Color::from_rgb(0.082, 0.110, 0.122),
        orb2: Color::from_rgb(0.737, 0.714, 0.729),
        orb3: Color::from_rgb(0.122, 0.157, 0.180),
        is_light: false,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/misty_pines.jpg"),
        thumb: include_bytes!("../assets/wallpapers/misty_pines_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Lofoten Aurora",
        top: Color::from_rgb(0.159, 0.327, 0.222),
        mid: Color::from_rgb(0.486, 0.573, 0.404),
        bottom: Color::from_rgb(0.153, 0.198, 0.111),
        orb1: Color::from_rgb(0.388, 0.525, 0.325),
        orb2: Color::from_rgb(0.443, 0.612, 0.373),
        orb3: Color::from_rgb(0.180, 0.322, 0.200),
        is_light: false,
        light_top: false,
        image: include_bytes!("../assets/wallpapers/lofoten_aurora.jpg"),
        thumb: include_bytes!("../assets/wallpapers/lofoten_aurora_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Northern Lights",
        top: Color::from_rgb(0.160, 0.050, 0.143),
        mid: Color::from_rgb(0.327, 0.528, 0.437),
        bottom: Color::from_rgb(0.061, 0.068, 0.049),
        orb1: Color::from_rgb(0.376, 0.592, 0.471),
        orb2: Color::from_rgb(0.278, 0.400, 0.357),
        orb3: Color::from_rgb(0.082, 0.031, 0.071),
        is_light: false,
        light_top: false,
        image: include_bytes!("../assets/wallpapers/northern_lights.jpg"),
        thumb: include_bytes!("../assets/wallpapers/northern_lights_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Milky Way",
        top: Color::from_rgb(0.080, 0.204, 0.387),
        mid: Color::from_rgb(0.386, 0.427, 0.531),
        bottom: Color::from_rgb(0.017, 0.030, 0.062),
        orb1: Color::from_rgb(0.133, 0.278, 0.475),
        orb2: Color::from_rgb(0.020, 0.035, 0.063),
        orb3: Color::from_rgb(0.267, 0.404, 0.600),
        is_light: false,
        light_top: false,
        image: include_bytes!("../assets/wallpapers/milky_way.jpg"),
        thumb: include_bytes!("../assets/wallpapers/milky_way_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Beach Sunset",
        top: Color::from_rgb(0.722, 0.629, 0.592),
        mid: Color::from_rgb(0.784, 0.480, 0.303),
        bottom: Color::from_rgb(0.552, 0.444, 0.372),
        orb1: Color::from_rgb(0.898, 0.541, 0.357),
        orb2: Color::from_rgb(0.855, 0.655, 0.533),
        orb3: Color::from_rgb(0.659, 0.486, 0.380),
        is_light: false,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/beach_sunset.jpg"),
        thumb: include_bytes!("../assets/wallpapers/beach_sunset_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Sahara Dunes",
        top: Color::from_rgb(0.388, 0.340, 0.331),
        mid: Color::from_rgb(0.399, 0.305, 0.283),
        bottom: Color::from_rgb(0.582, 0.322, 0.203),
        orb1: Color::from_rgb(0.369, 0.271, 0.251),
        orb2: Color::from_rgb(0.773, 0.478, 0.294),
        orb3: Color::from_rgb(0.627, 0.388, 0.278),
        is_light: false,
        light_top: false,
        image: include_bytes!("../assets/wallpapers/sahara_dunes.jpg"),
        thumb: include_bytes!("../assets/wallpapers/sahara_dunes_thumb.jpg"),
    },
    WallpaperSpec {
        name: "White Sands",
        top: Color::from_rgb(0.864, 0.844, 0.825),
        mid: Color::from_rgb(0.914, 0.939, 0.957),
        bottom: Color::from_rgb(0.514, 0.412, 0.352),
        orb1: Color::from_rgb(0.373, 0.275, 0.231),
        orb2: Color::from_rgb(0.820, 0.827, 0.835),
        orb3: Color::from_rgb(0.882, 0.890, 0.894),
        is_light: true,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/white_sands.jpg"),
        thumb: include_bytes!("../assets/wallpapers/white_sands_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Deep Water",
        top: Color::from_rgb(0.834, 0.715, 0.661),
        mid: Color::from_rgb(0.262, 0.428, 0.488),
        bottom: Color::from_rgb(0.027, 0.086, 0.125),
        orb1: Color::from_rgb(0.016, 0.071, 0.110),
        orb2: Color::from_rgb(0.439, 0.557, 0.604),
        orb3: Color::from_rgb(0.125, 0.318, 0.373),
        is_light: false,
        light_top: true,
        image: include_bytes!("../assets/wallpapers/deep_water.jpg"),
        thumb: include_bytes!("../assets/wallpapers/deep_water_thumb.jpg"),
    },
    WallpaperSpec {
        name: "Autumn Lane",
        top: Color::from_rgb(0.513, 0.446, 0.262),
        mid: Color::from_rgb(0.262, 0.232, 0.134),
        bottom: Color::from_rgb(0.336, 0.167, 0.143),
        orb1: Color::from_rgb(0.424, 0.176, 0.122),
        orb2: Color::from_rgb(0.118, 0.102, 0.067),
        orb3: Color::from_rgb(0.522, 0.443, 0.263),
        is_light: false,
        light_top: false,
        image: include_bytes!("../assets/wallpapers/autumn_lane.jpg"),
        thumb: include_bytes!("../assets/wallpapers/autumn_lane_thumb.jpg"),
    },
];

pub fn wallpaper_spec(id: usize) -> WallpaperSpec {
    WALLPAPERS[id % WALLPAPERS.len()]
}

static CACHE: OnceLock<Mutex<Vec<Option<(image::Handle, image::Handle)>>>> = OnceLock::new();

/// (full, thumbnail) handles; iced decodes each once and keeps it while it is in use
fn handles(id: usize) -> (image::Handle, image::Handle) {
    let idx = id % WALLPAPERS.len();
    let cache = CACHE.get_or_init(|| Mutex::new(vec![None; WALLPAPERS.len()]));
    let mut guard = cache.lock().unwrap();
    if let Some(h) = &guard[idx] {
        return h.clone();
    }
    let spec = WALLPAPERS[idx];
    let h = (image::Handle::from_bytes(spec.image), image::Handle::from_bytes(spec.thumb));
    guard[idx] = Some(h.clone());
    h
}

pub fn wallpaper_thumb_view<'a, Message: 'a>(id: usize) -> Element<'a, Message> {
    Image::new(handles(id).1)
        .width(Length::Fill)
        .height(Length::Fill)
        .content_fit(ContentFit::Cover)
        .into()
}

/// The wallpaper with rounded corners (a shell style's Home window)
pub fn wallpaper_view_rounded<'a, Message: 'a>(id: usize, radius: f32) -> Element<'a, Message> {
    Image::new(handles(id).0)
        .width(Length::Fill)
        .height(Length::Fill)
        .content_fit(ContentFit::Cover)
        .border_radius(radius)
        .into()
}

pub fn wallpaper_view<'a, Message: 'a>(id: usize) -> Element<'a, Message> {
    Image::new(handles(id).0)
        .width(Length::Fill)
        .height(Length::Fill)
        .content_fit(ContentFit::Cover)
        .into()
}
