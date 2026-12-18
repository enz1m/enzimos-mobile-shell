//! Logs for a bug report (Settings → About → Collect logs): Android's side gathered as root by
//! the app (`system.logs`), the Linux side's logs and versions added here, packed into
//! Documents → enzimOS logs. The person reads and shares it; nothing is sent by itself.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::*;

/// The Linux side's logs (whichever exist)
const LINUX_LOGS: &[&str] = &[
    "/tmp/enzimos-link.log",
    "/tmp/enzimos-streaming-speech.log",
    "/tmp/enzimos-inference.log",
    "/tmp/browser.log",
];

/// Collect and pack (blocking): the archive's path
pub fn collect(utc_offset: i64) -> Result<PathBuf, String> {
    match bridge::service(serde_json::json!({ "op": "system.logs" }), Duration::from_secs(40)) {
        Some(v) if v["ok"] == true => {}
        Some(v) => return Err(v["error"].as_str().unwrap_or("Android's logs couldn't be collected").to_owned()),
        None => return Err("The phone didn't answer".into()),
    }
    let t = crate::home::local_now(utc_offset);
    let stamp = format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second);
    let work = PathBuf::from(format!("/tmp/enzimos-logs-{stamp}"));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("linux")).map_err(|e| e.to_string())?;
    let _ = Command::new("cp").arg("-r").arg("/androidcache/logs").arg(work.join("android")).status();
    for f in LINUX_LOGS {
        let p = std::path::Path::new(f);
        if let (true, Some(name)) = (p.exists(), p.file_name()) {
            let _ = std::fs::copy(p, work.join("linux").join(name));
        }
    }
    // versions of what's installed (enzUI's packages), free memory and the shell's processes
    let run = |args: &[&str]| {
        Command::new(args[0]).args(&args[1..]).stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    let pkgs: String = run(&["pacman", "-Q"]).lines().filter(|l| l.starts_with("enz")).collect::<Vec<_>>().join("\n");
    let info = format!(
        "collected: {stamp}\n\npackages:\n{pkgs}\n\nmemory:\n{}\nprocesses:\n{}",
        run(&["free", "-h"]),
        run(&["ps", "-eo", "pid,etime,rss,args"]).lines().filter(|l| l.contains("enz") || l.contains("enzimos-mobile")).collect::<Vec<_>>().join("\n"),
    );
    let _ = std::fs::write(work.join("linux/versions.txt"), info);
    let dir = crate::paths::in_home("Documents/enzimOS logs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join(format!("logs-{stamp}.tar.gz"));
    let ok = Command::new("tar")
        .arg("-C")
        .arg("/tmp")
        .arg("-czf")
        .arg(&out)
        .arg(format!("enzimos-logs-{stamp}"))
        .stdin(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let _ = std::fs::remove_dir_all(&work);
    if !ok {
        return Err("The logs couldn't be packed".into());
    }
    // (readable by the apps, Files among them)
    let _ = std::fs::set_permissions(&out, std::os::unix::fs::PermissionsExt::from_mode(0o644));
    Ok(out)
}
