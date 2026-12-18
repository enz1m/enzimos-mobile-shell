//! What the phone remembers: its own identity and the computers it is paired with

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What a paired computer may have from the phone
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Share {
    #[serde(default = "yes")]
    pub notifications: bool,
    #[serde(default = "yes")]
    pub clipboard: bool,
    /// Text messages (read and send from the computer): off until asked for
    #[serde(default)]
    pub sms: bool,
    #[serde(default = "yes")]
    pub files: bool,
}

fn yes() -> bool {
    true
}

impl Default for Share {
    fn default() -> Self {
        Share { notifications: true, clipboard: true, sms: false, files: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Host {
    pub host_id: String,
    pub name: String,
    /// SHA-256 of the computer's certificate (lowercase hex): the connection must present it
    pub fp: String,
    pub addr: String,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub share: Share,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    pub device_id: String,
    pub device_name: String,
    #[serde(default)]
    pub hosts: Vec<Host>,
    /// Nearby devices (LocalSend) may offer files (each one still asks)
    #[serde(default = "yes")]
    pub localsend_receive: bool,
}

impl Default for State {
    fn default() -> Self {
        State { device_id: String::new(), device_name: String::new(), hosts: Vec::new(), localsend_receive: true }
    }
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".local/state/enzimos-mobile/link.json")
}

pub fn load() -> State {
    let mut s: State = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if s.device_id.is_empty() {
        s.device_id = format!("enzimos-{}", crate::hex(&rand::random::<[u8; 6]>()));
    }
    if s.device_name.is_empty() {
        s.device_name = "enzimOS phone".into();
    }
    s
}

pub fn save(s: &State) {
    use std::os::unix::fs::OpenOptionsExt;
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(json) = serde_json::to_vec_pretty(s) else { return };
    let tmp = p.with_extension("tmp");
    // (credentials: the owner only)
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, &json));
    if written.is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}
