//! Screen recording (Android's / iOS's): the Control Center's Screen record tile opens its options
//! (sound: none, the microphone, or what the phone plays), a 3 s countdown in the status bar,
//! then the whole screen is recorded until the red chip in the status bar, the tile or the
//! ongoing notification stops it. The recording itself is `enzimos-screenrecord` (installer/media):
//! Android's screen mirrored straight into the hardware H.264 encoder, an MP4 in Movies › Screen
//! recordings (~/Videos › Screen recordings here, Android's gallery there).

use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use crate::screenshot::SHELL_NOTIF_BASE;

/// The ongoing "Recording the screen" notification (its action stops)
pub const RECORDING_NOTIF: u32 = SHELL_NOTIF_BASE + 2;
/// "Screen recording saved" (open, share, delete)
pub const SAVED_NOTIF: u32 = SHELL_NOTIF_BASE + 3;

const TOOL: &str = "/usr/local/bin/enzimos-screenrecord";

/// What is recorded with the picture
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sound {
    #[default]
    None,
    Mic,
    Device,
}

impl Sound {
    pub fn arg(self) -> &'static str {
        match self {
            Sound::None => "none",
            Sound::Mic => "mic",
            Sound::Device => "device",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Sound::None => "No sound",
            Sound::Mic => "Microphone",
            Sound::Device => "Phone audio",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Sound::None => "volume-x",
            Sound::Mic => "mic",
            Sound::Device => "volume-2",
        }
    }
    pub const ALL: [Sound; 3] = [Sound::None, Sound::Mic, Sound::Device];
}

#[derive(Debug, Clone, Default)]
pub enum State {
    #[default]
    Idle,
    /// seconds left before it starts
    Countdown(u8),
    Starting,
    Recording(Instant),
    Stopping,
}

impl State {
    pub fn busy(&self) -> bool {
        !matches!(self, State::Idle)
    }
    /// The status bar chip's text: the countdown, or the time recorded
    pub fn chip(&self) -> Option<String> {
        match self {
            State::Idle => None,
            State::Countdown(n) => Some(format!("{n}")),
            State::Starting => Some("0:00".into()),
            State::Recording(since) => {
                let s = since.elapsed().as_secs();
                Some(if s >= 3600 {
                    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                } else {
                    format!("{}:{:02}", s / 60, s % 60)
                })
            }
            State::Stopping => Some("Saving".into()),
        }
    }
}

fn run(args: &[&str]) -> Result<String, String> {
    let out = Command::new(TOOL)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{TOOL}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if err.is_empty() { "the recording didn't start".into() } else { err })
    }
}

/// Starts recording (blocks until it runs, about a second)
pub fn start(sound: Sound) -> Result<(), String> {
    run(&["start", sound.arg()]).map(|_| ())
}

/// Stops; the file it made
pub fn stop() -> Result<PathBuf, String> {
    run(&["stop"]).map(PathBuf::from)
}

/// Recording still (it ends by itself when Android stops it: a restart, the encoder failing)
pub fn recording() -> bool {
    run(&["status"]).is_ok_and(|s| s.contains("\"state\":\"recording\""))
}

/// The file's name, as notifications show it
pub fn shown_name(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_counts_minutes_and_hours() {
        assert_eq!(State::Countdown(3).chip().as_deref(), Some("3"));
        let s = State::Recording(Instant::now() - std::time::Duration::from_secs(75));
        assert_eq!(s.chip().as_deref(), Some("1:15"));
        let s = State::Recording(Instant::now() - std::time::Duration::from_secs(3725));
        assert_eq!(s.chip().as_deref(), Some("1:02:05"));
        assert_eq!(State::Idle.chip(), None);
    }
}
