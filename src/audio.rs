//! Linux app sound: a PulseAudio daemon whose only output is a pipe sink feeding the FIFO the
//! Android app reads (`AudioBridge.java` → AudioTrack on the media stream). Without a sound
//! server, Firefox & co. had no audio at all (and YouTube errored).

use std::path::PathBuf;

const SOCKET: &str = "/tmp/pulse/native";
const CONFIG: &str = "\
# Written by enzimos-mobile (audio.rs) — Linux sound → Android
load-module module-pipe-sink file=/androidcache/audio.fifo sink_name=android format=s16le rate=48000 channels=2 use_system_clock_for_timing=yes sink_properties=device.description=Phone
load-module module-native-protocol-unix auth-anonymous=1
load-module module-pipe-source file=/androidcache/mic.fifo source_name=android_mic format=s16le rate=48000 channels=1 source_properties=device.description=Microphone
load-module module-pipe-source file=/androidcache/mic_voice.fifo source_name=android_mic_voice format=s16le rate=48000 channels=1 source_properties=\"device.description='Microphone (calls: echo and noise cancelling)'\"
load-module module-pipe-source file=/androidcache/mic_raw.fifo source_name=android_mic_raw format=s16le rate=48000 channels=1 source_properties=\"device.description='Microphone (unprocessed)'\"
load-module module-suspend-on-idle timeout=3
set-default-sink android
set-default-source android_mic
";

/// The microphone sources (Android's mic through a FIFO each, written only while an app
/// records; see enzimos-phoned): normal, for calls (echo / noise cancelling), unprocessed
const MIC_SOURCES: [(&str, &str, &str); 3] = [
    ("android_mic", "/androidcache/mic.fifo", "Microphone"),
    ("android_mic_voice", "/androidcache/mic_voice.fifo", "Microphone (calls: echo and noise cancelling)"),
    ("android_mic_raw", "/androidcache/mic_raw.fifo", "Microphone (unprocessed)"),
];

/// Start PulseAudio unless it is already running (it outlives shell restarts)
pub fn ensure_pulseaudio() {
    let _ = std::thread::Builder::new().name("pulseaudio".into()).spawn(|| {
        if std::os::unix::net::UnixStream::connect(SOCKET).is_ok() {
            add_mic_source();
            return;
        }
        let home = crate::paths::home().to_string_lossy().into_owned();
        let path = PathBuf::from(home).join(".config/enzimos-mobile/pulse.pa");
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::write(&path, CONFIG).is_err() {
            return;
        }
        // the microphone FIFOs of a PulseAudio that was stopped: its pipe source won't start on
        // one that exists (the whole daemon failed: no sound at all), it makes them itself
        for (_, fifo, _) in MIC_SOURCES {
            use std::os::unix::fs::FileTypeExt;
            if std::fs::symlink_metadata(fifo).is_ok_and(|m| m.file_type().is_fifo()) {
                let _ = std::fs::remove_file(fifo);
            }
        }
        let status = std::process::Command::new("pulseaudio")
            .args(["-n", "-F"])
            .arg(&path)
            // no shared memory: there is no /dev/shm here, and a client's memfd handover
            // aborted the daemon (all Linux sound gone)
            .args(["--exit-idle-time=-1", "--daemonize=yes", "--disable-shm=yes", "--log-target=file:/tmp/pulse.log"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        log::info!("pulseaudio started: {status:?}");
        adopt_mic_fifo();
    });
}

/// Load the microphone sources a running PulseAudio doesn't have yet
fn add_mic_source() {
    let pactl = |args: &[&str]| {
        std::process::Command::new("pactl")
            .args(args)
            .env("PULSE_SERVER", format!("unix:{SOCKET}"))
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
    };
    let Ok(out) = pactl(&["list", "sources", "short"]) else { return };
    let have = String::from_utf8_lossy(&out.stdout).into_owned();
    for (name, fifo, desc) in MIC_SOURCES {
        if have.split_whitespace().any(|w| w == name) {
            continue;
        }
        let file = format!("file={fifo}");
        let src = format!("source_name={name}");
        let props = format!("source_properties=\"device.description='{desc}'\"");
        let _ = pactl(&["load-module", "module-pipe-source", &file, &src, "format=s16le", "rate=48000", "channels=1", &props]);
    }
    if !have.contains("android_mic") {
        let _ = pactl(&["set-default-source", "android_mic"]);
    }
    adopt_mic_fifo();
}

/// PulseAudio creates the microphone FIFOs (its pipe source insists on making them) as root:
/// give them to the Android app — owner and SELinux label of the app's cache folder — so the
/// app can write the microphone into them
fn adopt_mic_fifo() {
    for (_, fifo, _) in MIC_SOURCES {
        // the app writes, PulseAudio (root) reads: nobody else (the browser's user, other
        // unprivileged processes) may listen in
        give_to_android(fifo, 0o600);
    }
}

/// A file or FIFO in the shared folder (/androidcache) for the Android app: its owner, `mode`,
/// and the folder's SELinux label (without it the app may not open what root made)
pub fn give_to_android(path: &str, mode: u32) {
    use std::ffi::CString;
    use std::os::unix::fs::MetadataExt;
    let Ok(dir) = std::fs::metadata("/androidcache") else { return };
    let (Ok(parent), Ok(attr), Ok(path)) = (CString::new("/androidcache"), CString::new("security.selinux"), CString::new(path)) else {
        return;
    };
    let mut ctx = [0u8; 256];
    // SAFETY: valid C strings and a buffer of the given length
    unsafe {
        let n = libc::getxattr(parent.as_ptr(), attr.as_ptr(), ctx.as_mut_ptr().cast(), ctx.len());
        libc::chown(path.as_ptr(), dir.uid(), dir.gid());
        libc::chmod(path.as_ptr(), mode as libc::mode_t);
        if n > 0 {
            libc::setxattr(path.as_ptr(), attr.as_ptr(), ctx.as_ptr().cast(), n as usize, 0);
        }
    }
}
