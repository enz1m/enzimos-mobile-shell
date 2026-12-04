//! Text in pictures: Tesseract on the phone (`tesseract`, `tesseract-data-eng`), for the share
//! sheet's "Text in picture". Nothing leaves the phone.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TESSERACT: &str = "/usr/bin/tesseract";

/// Text recognition is installed
pub fn available() -> bool {
    Path::new(TESSERACT).exists() && Path::new("/usr/share/tessdata/eng.traineddata").exists()
}

/// The text in the picture at `path` ("" when there is none); at most a minute
pub fn read_text(path: &Path) -> Result<String, String> {
    let mut child = Command::new(TESSERACT)
        .arg(path)
        .args(["stdout", "-l", "eng", "--psm", "3"])
        // (two threads: the phone stays responsive)
        .env("OMP_THREAD_LIMIT", "2")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("text recognition: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = o.read_to_string(&mut out);
                }
                if !status.success() {
                    return Err("Couldn't read the picture".into());
                }
                return Ok(tidy(&out));
            }
            Ok(None) if started.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Reading the picture took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Lines as recognised, without the blank runs and stray form feeds
fn tidy(s: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for l in s.lines().map(str::trim_end) {
        let l = l.trim_matches('\u{c}');
        if l.trim().is_empty() && out.last().is_none_or(|p| p.trim().is_empty()) {
            continue;
        }
        out.push(l);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn tidies() {
        assert_eq!(super::tidy("\n\nHello\n\n\nworld\n\u{c}"), "Hello\n\nworld");
    }
}
