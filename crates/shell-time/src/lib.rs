//! Calendar and clock arithmetic for Home's widgets: civil dates, local time, sunrise / sunset

pub const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const WEEKDAYS_LONG: [&str; 7] =
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
pub const MONTHS_LONG: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

/// Days since 1970-01-01 for a civil date (Howard Hinnant)
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// (year, month 1-12, day) for days since epoch
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 0 = Monday … 6 = Sunday
pub fn weekday_index(days: i64) -> usize {
    (((days % 7) + 7 + 3) % 7) as usize
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    let next = if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) };
    (next - days_from_civil(y, m, 1)) as u32
}

/// Local wall-clock now, given a UTC offset in seconds
#[derive(Debug, Clone, Copy)]
pub struct LocalNow {
    pub days: i64,
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub weekday: usize,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn local_now(utc_offset_sec: i64) -> LocalNow {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + utc_offset_sec;
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    let (year, month, day) = civil_from_days(days);
    LocalNow {
        days,
        year,
        month,
        day,
        weekday: weekday_index(days),
        hour: (sod / 3600) as u32,
        minute: ((sod / 60) % 60) as u32,
        second: (sod % 60) as u32,
    }
}

/// Sunrise and sunset at (`lat`, `lon`) on the UTC day `utc_days` (days since 1970-01-01), in
/// local minutes after midnight (NOAA's sunrise equation; a minute or two of accuracy). `None`
/// in polar day or night.
pub fn sun_times(lat: f64, lon: f64, utc_days: i64, utc_offset_sec: i64) -> Option<(i32, i32)> {
    let n = (utc_days as f64 + 2440587.5 - 2451545.0 + 0.0008).ceil();
    let j_star = n - lon / 360.0;
    let m = (357.5291 + 0.98560028 * j_star).rem_euclid(360.0);
    let mr = m.to_radians();
    let c = 1.9148 * mr.sin() + 0.02 * (2.0 * mr).sin() + 0.0003 * (3.0 * mr).sin();
    let lambda = (m + c + 180.0 + 102.9372).rem_euclid(360.0).to_radians();
    let transit = 2451545.0 + j_star + 0.0053 * mr.sin() - 0.0069 * (2.0 * lambda).sin();
    let decl = (lambda.sin() * 23.4397f64.to_radians().sin()).asin();
    let latr = lat.to_radians();
    let cos_w = ((-0.833f64).to_radians().sin() - latr.sin() * decl.sin()) / (latr.cos() * decl.cos());
    if !(-1.0..=1.0).contains(&cos_w) {
        return None;
    }
    let w = cos_w.acos().to_degrees() / 360.0;
    let local = |julian: f64| {
        let unix = (julian - 2440587.5) * 86400.0 + utc_offset_sec as f64;
        (unix.rem_euclid(86400.0) / 60.0) as i32
    };
    Some((local(transit - w), local(transit + w)))
}

pub fn fmt_time(h: u32, m: u32, h24: bool) -> String {
    if h24 {
        format!("{h:02}:{m:02}")
    } else {
        let hh = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{hh}:{m:02}")
    }
}

// ───────────────────────────── System stats ─────────────────────────────
