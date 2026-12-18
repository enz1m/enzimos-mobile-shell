//! MPRIS "Now Playing" source for the Music widget (any player on the session bus:
//! Elisa, vvave, Firefox, mpv with mpris plugin, …), and the browser's: it runs as `enzimweb` on its
//! own bus (`enzim-browser-launch`, which admits root too), where WebKit publishes a page's media
//! (a YouTube video) as an MPRIS player.

use std::collections::HashMap;

use zbus::zvariant::OwnedValue;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    /// D-Bus name of the player (org.mpris.MediaPlayer2.xxx)
    pub bus_name: String,
    /// The bus it is on, when not the shell's session bus (the browser's)
    pub bus_address: Option<String>,
    pub player: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// The process that owns the player (the browser itself for its page media): kept running
    /// in the background while it plays (`AppLifecycle::note_media`)
    pub pid: Option<i32>,
}

#[derive(Debug, Clone, Copy)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Previous,
}

/// The browser process last found (pid, its bus): checked with one read while it lives, so the
/// whole /proc is only searched again once it is gone
static BROWSER: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

static SCREEN_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_screen_off(off: bool) {
    SCREEN_OFF.store(off, std::sync::atomic::Ordering::Relaxed);
}

struct BrowserMiss {
    at: std::time::Instant,
    stamp: i64,
    confirmed: bool,
}

impl BrowserMiss {
    // Only a directory touched just before the scan could still be waiting
    // for exec. An old directory does not warrant a second scan on sleep.
    fn launch_settled(stamp: i64, now: i64) -> bool {
        stamp == 0 || now.saturating_sub(stamp) >= 60_000_000_000
    }

    fn valid(&self, stamp: i64, asleep: bool) -> bool {
        self.stamp == stamp
            && (self.at.elapsed() < std::time::Duration::from_secs(60) || (self.confirmed && asleep))
    }
}

static NO_BROWSER: std::sync::Mutex<Option<BrowserMiss>> = std::sync::Mutex::new(None);

/// The browser's runtime dir (enzim-browser-launch chowns it on every start: a new change time)
fn browser_runtime_stamp() -> i64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/tmp/enzimweb-runtime").map_or(0, |m| m.ctime() * 1_000_000_000 + m.ctime_nsec())
}

/// The sandboxed browser's own session bus, while it runs (read from its environment)
pub(crate) fn browser_bus() -> Option<String> {
    if let Ok(mut known) = BROWSER.lock() {
        if let Some((pid, bus)) = known.as_ref() {
            let alive = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .is_ok_and(|comm| comm.trim_end() == "enzim-browser");
            if alive {
                return Some(bus.clone());
            }
            *known = None;
        }
        // A search reads every process name, about 100 ms of CPU on a busy phone.
        // The launcher touches its runtime directory before exec. Allow a retry
        // after that race, then skip the periodic scan while the display sleeps.
        // A new launch still invalidates the miss immediately.
        let stamp = browser_runtime_stamp();
        let mut miss = NO_BROWSER.lock().ok()?;
        let asleep = SCREEN_OFF.load(std::sync::atomic::Ordering::Relaxed);
        if miss.as_ref().is_some_and(|last| last.valid(stamp, asleep)) {
            return None;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as i64;
        let confirmed = miss.take().is_some_and(|last| last.stamp == stamp)
            || BrowserMiss::launch_settled(stamp, now);
        let found = find_browser_bus();
        if found.is_none() {
            *miss = Some(BrowserMiss { at: std::time::Instant::now(), stamp, confirmed });
        }
        known.clone_from(&found);
        return found.map(|(_, bus)| bus);
    }
    find_browser_bus().map(|(_, bus)| bus)
}

fn find_browser_bus() -> Option<(String, String)> {
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let pid = entry.file_name();
        if !pid.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let dir = entry.path();
        // processes come and go while this reads: one gone is skipped, not the end of the search
        match std::fs::read_to_string(dir.join("comm")) {
            Ok(comm) if comm.trim_end() == "enzim-browser" => {}
            _ => continue,
        }
        let Ok(environ) = std::fs::read(dir.join("environ")) else { continue };
        return environ
            .split(|b| *b == 0)
            .find_map(|var| var.strip_prefix(b"DBUS_SESSION_BUS_ADDRESS="))
            .map(|a| (pid.to_string_lossy().into_owned(), String::from_utf8_lossy(a).into_owned()));
    }
    None
}

async fn connect(address: Option<&str>) -> zbus::Result<zbus::Connection> {
    match address {
        Some(address) => zbus::connection::Builder::address(address)?.build().await,
        None => zbus::Connection::session().await,
    }
}

/// The running browser's pid, when it was found already (no search)
pub(crate) fn browser_pid() -> Option<i32> {
    BROWSER.lock().ok()?.as_ref().and_then(|(pid, _)| pid.parse().ok())
}

async fn query_inner(skip_browser: bool) -> zbus::Result<Option<NowPlaying>> {
    let session = query_bus(None).await?;
    if session.as_ref().is_some_and(|np| np.playing) {
        return Ok(session);
    }
    // the browser's page media: shown when it plays, or when the session bus has nothing
    // (not while the browser is suspended: its bus would only answer at the timeout)
    let browser = match browser_bus().filter(|_| !skip_browser) {
        Some(address) => query_bus(Some(address)).await.ok().flatten(),
        None => None,
    };
    Ok(match (session, browser) {
        (_, Some(b)) if b.playing => Some(b),
        (Some(s), _) => Some(s),
        (None, b) => b,
    })
}

async fn query_bus(address: Option<String>) -> zbus::Result<Option<NowPlaying>> {
    let conn = connect(address.as_deref()).await?;
    let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
    let names = dbus.list_names().await?;
    let mut best: Option<NowPlaying> = None;
    for name in names {
        let n = name.as_str();
        if !n.starts_with("org.mpris.MediaPlayer2.") {
            continue;
        }
        let proxy = zbus::Proxy::new(
            &conn,
            n.to_owned(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await?;
        let status: String = proxy.get_property("PlaybackStatus").await.unwrap_or_default();
        let md: HashMap<String, OwnedValue> = proxy.get_property("Metadata").await.unwrap_or_default();
        let s = |k: &str| -> String {
            md.get(k)
                .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default()
        };
        let artist = md
            .get("xesam:artist")
            .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
            .map(|v| v.join(", "))
            .unwrap_or_default();
        let np = NowPlaying {
            bus_name: n.to_owned(),
            bus_address: address.clone(),
            player: if address.is_some() {
                "Browser".to_owned()
            } else {
                n.trim_start_matches("org.mpris.MediaPlayer2.")
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .to_owned()
            },
            title: s("xesam:title"),
            artist,
            album: s("xesam:album"),
            playing: status == "Playing",
            pid: None,
        };
        // A player with nothing loaded (an app's idle MPRIS service: enzim Music publishes one
        // with no track) isn't "Now Playing"
        if !np.playing && np.title.is_empty() && np.artist.is_empty() && np.album.is_empty() {
            continue;
        }
        // Prefer a playing player
        if np.playing || best.is_none() {
            let playing = np.playing;
            let pid = if address.is_some() {
                browser_pid()
            } else {
                let name = zbus::names::BusName::try_from(n).ok();
                match name {
                    Some(name) => dbus.get_connection_unix_process_id(name).await.ok().map(|p| p as i32),
                    None => None,
                }
            };
            best = Some(NowPlaying { pid, ..np });
            if playing {
                break;
            }
        }
    }
    Ok(best)
}

/// `skip_browser`: the browser is suspended (its page media is left out)
pub async fn query(skip_browser: bool) -> Option<NowPlaying> {
    match tokio::time::timeout(std::time::Duration::from_secs(2), query_inner(skip_browser)).await {
        Ok(Ok(np)) => np,
        _ => None,
    }
}

pub async fn command(bus_name: String, bus_address: Option<String>, cmd: MediaCmd) {
    let run = async move {
        let conn = connect(bus_address.as_deref()).await?;
        let proxy = zbus::Proxy::new(
            &conn,
            bus_name,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await?;
        let method = match cmd {
            MediaCmd::PlayPause => "PlayPause",
            MediaCmd::Next => "Next",
            MediaCmd::Previous => "Previous",
        };
        proxy.call_method(method, &()).await?;
        zbus::Result::Ok(())
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), run).await;
}

#[cfg(test)]
mod tests {
    use super::BrowserMiss;
    use std::time::{Duration, Instant};

    #[test]
    fn sleeping_browser_discovery_retries_launch_races_and_observes_restarts() {
        assert!(BrowserMiss::launch_settled(0, 0));
        assert!(BrowserMiss::launch_settled(1, 60_000_000_001));
        assert!(!BrowserMiss::launch_settled(10, 11));
        assert!(!BrowserMiss::launch_settled(10, 9));
        let mut miss = BrowserMiss { at: Instant::now() - Duration::from_secs(61), stamp: 10, confirmed: false };
        assert!(!miss.valid(10, true));
        miss.confirmed = true;
        assert!(miss.valid(10, true));
        assert!(!miss.valid(11, true));
        assert!(!miss.valid(10, false));
    }
}
