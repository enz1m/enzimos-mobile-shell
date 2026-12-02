//! Weather for Home's widget: cities, Open-Meteo fetches, icons, sky colours

use super::*;

pub const CITIES: &[(&str, f32, f32)] = &[
    ("Budapest", 47.50, 19.04),
    ("Dublin", 53.35, -6.26),
    ("London", 51.51, -0.13),
    ("Berlin", 52.52, 13.40),
    ("Paris", 48.86, 2.35),
    ("New York", 40.71, -74.01),
    ("San Francisco", 37.77, -122.42),
    ("Tokyo", 35.68, 139.69),
    ("Sydney", -33.87, 151.21),
];

/// A weather city's coordinates (CITIES: the quick picks, and older widgets' cities)
pub fn city_coords(city: usize) -> (f32, f32) {
    let (_, lat, lon) = CITIES.get(city).copied().unwrap_or(CITIES[0]);
    (lat, lon)
}

/// A place a weather widget shows: any town, found by name (`search_places`)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    /// "Leinster, Ireland": what tells two Dublins apart
    #[serde(default)]
    pub region: String,
    pub lat: f32,
    pub lon: f32,
}

impl Place {
    /// One of the quick picks
    pub fn from_city(city: usize) -> Place {
        let (name, lat, lon) = CITIES.get(city).copied().unwrap_or(CITIES[0]);
        Place { name: name.to_owned(), region: String::new(), lat, lon }
    }

    /// The weather cache's key (places this close share a forecast)
    pub fn key(&self) -> String {
        format!("{:.2},{:.2}", self.lat, self.lon)
    }
}

/// The place a weather widget shows: its chosen one, else its (older) list city
pub fn widget_place(o: &WidgetOptions) -> Place {
    // demo mode (screen recordings): a fixed city, never the phone's own place
    if crate::notifications::demo_mode() {
        return Place { name: "London".to_owned(), region: String::new(), lat: 51.51, lon: -0.13 };
    }
    o.place.clone().unwrap_or_else(|| Place::from_city(o.city))
}

/// Towns matching `query` (Open-Meteo's geocoding, no key). Blocking: run off the UI thread.
pub fn search_places(query: &str) -> Result<Vec<Place>, String> {
    let q: String = query
        .trim()
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            b' ' => "+".to_owned(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={q}&count=8&language=en&format=json");
    let out = std::process::Command::new("curl")
        .args(["-s", "--max-time", "10", &url])
        .output()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| "No answer from the search".to_owned())?;
    let list = v["results"].as_array().cloned().unwrap_or_default();
    Ok(list
        .iter()
        .filter_map(|r| {
            let name = r["name"].as_str()?.to_owned();
            let region = [r["admin1"].as_str(), r["country"].as_str()]
                .into_iter()
                .flatten()
                .filter(|x| !x.is_empty() && *x != name)
                .collect::<Vec<_>>()
                .join(", ");
            Some(Place { name, region, lat: r["latitude"].as_f64()? as f32, lon: r["longitude"].as_f64()? as f32 })
        })
        .collect())
}

/// UTC offsets (hours, standard time) for the world clock; good enough without a tz db
pub const CITY_UTC_OFFSET: &[f32] = &[1.0, 0.0, 0.0, 1.0, 1.0, -5.0, -8.0, 9.0, 11.0];

#[derive(Debug, Clone, Default)]
pub struct WeatherData {
    pub temp_c: f32,
    pub code: i32,
    pub is_day: bool,
    pub hi_c: f32,
    pub lo_c: f32,
    /// next hours: (hour label, temp, code)
    pub hourly: Vec<(String, f32, i32)>,
    /// next days: (weekday, hi, lo, code)
    pub daily: Vec<(String, f32, f32, i32)>,
    pub fetched: Option<Instant>,
}

pub fn weather_icon(code: i32, is_day: bool) -> &'static str {
    match code {
        0 => {
            if is_day {
                "sun"
            } else {
                "moon"
            }
        }
        1 | 2 => "cloud-sun",
        3 => "cloud",
        45 | 48 => "cloud-fog",
        51..=57 => "cloud-drizzle",
        61..=67 | 80..=82 => "cloud-rain",
        71..=77 | 85 | 86 => "cloud-snow",
        95..=99 => "cloud-lightning",
        _ => "cloud",
    }
}

/// Rough day/night for an hourly label ("Now" counts as day only between 07–18h local)
pub fn hour_is_day(label: &str) -> bool {
    match label.parse::<u32>() {
        Ok(h) => (7..18).contains(&h),
        Err(_) => {
            let now = local_now(0);
            (7..18).contains(&now.hour)
        }
    }
}

pub fn weather_text(code: i32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly Clear",
        2 => "Partly Cloudy",
        3 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=65 => "Rain",
        66 | 67 => "Freezing Rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow Showers",
        95..=99 => "Thunderstorm",
        _ => "—",
    }
}

pub fn fmt_temp(c: f32, fahrenheit: bool) -> String {
    let v = if fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c }.round();
    // -0.4 rounds to -0: show "0°", never "-0°"
    format!("{:.0}°", if v == 0.0 { 0.0 } else { v })
}

/// Weather widget background: (top, bottom) of the sky for a WMO code, by day or night
pub fn sky_colors(code: i32, day: bool) -> (Color, Color) {
    let c = |r: u8, g: u8, b: u8| Color::from_rgb8(r, g, b);
    match (code, day) {
        // clear / mostly clear
        (0 | 1, true) => (c(0x2A, 0x76, 0xD2), c(0x5C, 0xA8, 0xEC)),
        (0 | 1, false) => (c(0x0B, 0x16, 0x34), c(0x24, 0x34, 0x5E)),
        // partly cloudy / overcast
        (2 | 3, true) => (c(0x47, 0x7A, 0xB2), c(0x86, 0xA8, 0xCA)),
        (2 | 3, false) => (c(0x1A, 0x22, 0x3A), c(0x3A, 0x46, 0x5E)),
        // fog
        (45 | 48, true) => (c(0x6F, 0x7C, 0x8A), c(0xA0, 0xAA, 0xB4)),
        (45 | 48, false) => (c(0x2E, 0x34, 0x3C), c(0x52, 0x5A, 0x64)),
        // snow
        (71..=77 | 85 | 86, true) => (c(0x6C, 0x84, 0xA2), c(0xAE, 0xC0, 0xD4)),
        (71..=77 | 85 | 86, false) => (c(0x24, 0x2E, 0x42), c(0x48, 0x56, 0x6E)),
        // thunder
        (95..=99, _) => (c(0x26, 0x23, 0x3E), c(0x4A, 0x45, 0x66)),
        // drizzle / rain / showers
        (_, true) => (c(0x45, 0x58, 0x6E), c(0x6E, 0x82, 0x98)),
        (_, false) => (c(0x18, 0x20, 0x2C), c(0x33, 0x40, 0x50)),
    }
}

/// Colour of a temperature on the forecast range bars: icy blue → green → yellow → orange
pub fn temp_color(c: f32) -> Color {
    const STOPS: [(f32, [f32; 3]); 5] = [
        (-10.0, [0.36, 0.62, 1.0]),
        (0.0, [0.35, 0.82, 0.98]),
        (12.0, [0.55, 0.86, 0.45]),
        (22.0, [1.0, 0.84, 0.04]),
        (32.0, [1.0, 0.55, 0.12]),
    ];
    if c <= STOPS[0].0 {
        let [r, g, b] = STOPS[0].1;
        return Color::from_rgb(r, g, b);
    }
    for w in STOPS.windows(2) {
        let ((t0, a), (t1, b)) = (w[0], w[1]);
        if c <= t1 {
            let k = (c - t0) / (t1 - t0);
            return Color::from_rgb(a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k);
        }
    }
    let [r, g, b] = STOPS[4].1;
    Color::from_rgb(r, g, b)
}

/// Blocking fetch from Open-Meteo (no API key) via the chroot's curl. Run off the UI thread.
pub fn fetch_weather(lat: f32, lon: f32) -> Result<WeatherData, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
         &current=temperature_2m,weather_code,is_day\
         &hourly=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min,weather_code\
         &forecast_days=6&timezone=auto"
    );
    let out = std::process::Command::new("curl")
        .args(["-s", "--max-time", "12", &url])
        .output()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("bad weather json: {e}"))?;
    let cur = &v["current"];
    let mut data = WeatherData {
        temp_c: cur["temperature_2m"].as_f64().unwrap_or(0.0) as f32,
        code: cur["weather_code"].as_i64().unwrap_or(0) as i32,
        is_day: cur["is_day"].as_i64().unwrap_or(1) == 1,
        fetched: Some(Instant::now()),
        ..Default::default()
    };
    let cur_time = cur["time"].as_str().unwrap_or("").to_owned(); // "2026-11-21T02:45"
    let d = &v["daily"];
    if let (Some(hi), Some(lo), Some(codes), Some(times)) = (
        d["temperature_2m_max"].as_array(),
        d["temperature_2m_min"].as_array(),
        d["weather_code"].as_array(),
        d["time"].as_array(),
    ) {
        data.hi_c = hi.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
        data.lo_c = lo.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
        for i in 0..times.len().min(6) {
            let date = times[i].as_str().unwrap_or("");
            let label = if i == 0 { "Today".to_owned() } else { weekday_of_iso(date) };
            data.daily.push((
                label,
                hi[i].as_f64().unwrap_or(0.0) as f32,
                lo[i].as_f64().unwrap_or(0.0) as f32,
                codes[i].as_i64().unwrap_or(0) as i32,
            ));
        }
    }
    let h = &v["hourly"];
    if let (Some(times), Some(temps), Some(codes)) = (
        h["time"].as_array(),
        h["temperature_2m"].as_array(),
        h["weather_code"].as_array(),
    ) {
        let cur_hour = cur_time.get(..13).unwrap_or("");
        let start = times
            .iter()
            .position(|t| t.as_str().map(|s| s.starts_with(cur_hour)).unwrap_or(false))
            .unwrap_or(0);
        for i in start..(start + 6).min(times.len()) {
            let t = times[i].as_str().unwrap_or("");
            let label = if i == start { "Now".to_owned() } else { t.get(11..13).unwrap_or("").to_owned() };
            data.hourly.push((
                label,
                temps[i].as_f64().unwrap_or(0.0) as f32,
                codes[i].as_i64().unwrap_or(0) as i32,
            ));
        }
    }
    Ok(data)
}

fn weekday_of_iso(date: &str) -> String {
    // date = YYYY-MM-DD
    let mut it = date.split('-').filter_map(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (it.next(), it.next(), it.next()) else {
        return String::new();
    };
    let days = days_from_civil(y, m as u32, d as u32);
    WEEKDAYS_SHORT[weekday_index(days)].to_owned()
}

// ───────────────────────────── Calendar math ─────────────────────────────


/// Weather cache, keyed by `Place::key`
pub type WeatherCache = HashMap<String, WeatherData>;


/// The widget editor's location search: what's typed, what came back
#[derive(Debug, Clone, Default)]
pub struct PlaceSearch {
    pub query: String,
    pub results: Vec<Place>,
    pub loading: bool,
    pub error: Option<String>,
    /// The latest search's number (older answers are dropped)
    pub seq: u64,
    /// The editor shows the location view (search on top, results under it, above the keyboard)
    pub open: bool,
}

/// The latest search asked for (a search waits a moment and is skipped if typing went on)
pub static PLACE_SEARCH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
