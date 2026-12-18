//! Language-model features: writing tools in the keyboard, Ask in search, translating text.
//! Off until the person picks where the model runs (Settings → AI):
//!   - on this phone: the inference service (as for speech) with a downloaded model (Qwen2.5 1.5B,
//!     about 1 GB, verified), private but slow on most phones;
//!   - a provider: any OpenAI-compatible endpoint (a hosted service, or a model server on the
//!     person's computer), its key kept in a root-only file and never on a command line.
//! Each request runs off the UI thread with a time limit; a failure is said and nothing else
//! changes.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

/// The phone's model: what is downloaded and how it's checked
pub const PHONE_MODEL_ID: &str = "qwen2.5-1.5b-instruct";
const PHONE_MODEL_URL: &str = "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf";
const PHONE_MODEL_SHA: &str = "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e";
pub const PHONE_MODEL_BYTES: u64 = 1_117_320_736;

fn dir() -> PathBuf {
    crate::paths::in_home(".config/enzimos-mobile")
}

fn key_path() -> PathBuf {
    dir().join("ai-key")
}

/// The provider's key is set (its value never leaves this module)
pub fn has_key() -> bool {
    std::fs::metadata(key_path()).is_ok_and(|m| m.len() > 0)
}

pub fn set_key(key: &str) -> Result<(), String> {
    let _ = std::fs::create_dir_all(dir());
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(key_path())
        .map_err(|e| e.to_string())?;
    f.write_all(key.trim().as_bytes()).map_err(|e| e.to_string())
}

/// Where the model runs: 0 nowhere (off), 1 this phone, 2 the provider
#[derive(Debug, Clone)]
pub struct Where {
    pub mode: u8,
    pub url: String,
    pub model: String,
}

/// One answer from the model (blocking: call from a thread)
pub fn chat(at: &Where, system: &str, user: &str, max_tokens: u32) -> Result<String, String> {
    let body = |model: &str| {
        json!({
            "model": model,
            "messages": [ { "role": "system", "content": system }, { "role": "user", "content": user } ],
            "max_tokens": max_tokens,
            "temperature": 0.3,
            "stream": false,
        })
    };
    let reply: Value = match at.mode {
        1 => {
            crate::dictation::ensure_service()?;
            let (status, text) = crate::dictation::service_request("POST", "/v1/chat/completions", &body(PHONE_MODEL_ID).to_string(), Duration::from_secs(120))?;
            if status != 200 {
                return Err(error_text(&text).unwrap_or_else(|| format!("the phone's model said {status}")));
            }
            serde_json::from_str(&text).map_err(|e| e.to_string())?
        }
        2 => {
            let base = at.url.trim().trim_end_matches('/');
            if !(base.starts_with("https://") || base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost") || base.starts_with("http://192.168.") || base.starts_with("http://10.")) {
                return Err("The provider's address must start with https:// (or be on your own network)".into());
            }
            let model = if at.model.trim().is_empty() { "default" } else { at.model.trim() };
            // the key as a header file (curl reads it; `ps` never shows it)
            let hdr = std::env::temp_dir().join(format!("enzui-ai-{}.hdr", std::process::id()));
            if has_key() {
                let key = std::fs::read_to_string(key_path()).map_err(|e| e.to_string())?;
                let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&hdr).map_err(|e| e.to_string())?;
                let _ = writeln!(f, "Authorization: Bearer {}", key.trim());
            } else {
                let _ = std::fs::write(&hdr, "");
            }
            let mut child = Command::new("curl")
                .args(["-sS", "--max-time", "90", "-X", "POST", "-H", "Content-Type: application/json", "-H"])
                .arg(format!("@{}", hdr.display()))
                .args(["--data-binary", "@-", "-w", "\n%{http_code}"])
                .arg(format!("{base}/chat/completions"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("curl: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(body(model).to_string().as_bytes());
            }
            let out = child.wait_with_output().map_err(|e| e.to_string());
            let _ = std::fs::remove_file(&hdr);
            let out = out?;
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let (json_text, code) = text.rsplit_once('\n').unwrap_or((&text, "0"));
            if code.trim() != "200" {
                let why = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err(error_text(json_text).unwrap_or(if why.is_empty() { format!("the provider said {}", code.trim()) } else { why }));
            }
            serde_json::from_str(json_text).map_err(|e| e.to_string())?
        }
        _ => return Err("AI is off (Settings → AI)".into()),
    };
    let text = reply["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_owned();
    if text.is_empty() {
        return Err("The model gave no answer".into());
    }
    Ok(plain(&strip_thinking(&text)))
}

/// Markdown the model may use, as plain text (the shell shows text): no bold markers or
/// heading signs, bullets as •
fn plain(t: &str) -> String {
    t.lines()
        .map(|l| {
            let l = l.replace("**", "").replace("__", "");
            let trimmed = l.trim_start();
            let indent = &l[..l.len() - trimmed.len()];
            if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                format!("{indent}• {rest}")
            } else {
                format!("{indent}{}", trimmed.trim_start_matches('#').trim_start())
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// An error message in an OpenAI-style error reply
fn error_text(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v["error"]["message"].as_str().or(v["error"].as_str()).map(str::to_owned)
}

/// Some models think aloud first (`<think>…</think>`): only the answer
fn strip_thinking(t: &str) -> String {
    match t.find("</think>") {
        Some(i) => t[i + 8..].trim().to_owned(),
        None => t.to_owned(),
    }
}

/// A writing tool's instruction (the text goes as the user's message)
pub fn tool_prompt(tool: &str, language: &str) -> String {
    let only = "Reply with the new text only: no quotes, no explanations.";
    match tool {
        "proofread" => format!("Correct spelling, grammar and punctuation in the user's text. Keep its words, tone and language otherwise. {only}"),
        "friendly" => format!("Rewrite the user's text to sound warmer and friendlier, in the same language, about as long. {only}"),
        "professional" => format!("Rewrite the user's text to sound clear and professional, in the same language. {only}"),
        "shorter" => format!("Make the user's text shorter and simpler, in the same language, keeping what it says. {only}"),
        _ => format!("Translate the user's text into {language}. {only}"),
    }
}

/// The phone's model is downloaded and registered
pub fn phone_model_ready() -> bool {
    Command::new("enzimos-inference-models")
        .arg("list")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.starts_with(PHONE_MODEL_ID)))
        .unwrap_or(false)
}

/// Where the download goes while it runs (its size is the progress)
pub fn download_part() -> PathBuf {
    crate::paths::in_home(".cache/enzui-ai/model.gguf.part")
}

/// Download, check and register the phone's model (blocking, minutes)
pub fn download_phone_model() -> Result<(), String> {
    let part = download_part();
    if let Some(d) = part.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let ok = Command::new("curl")
        .args(["-sS", "-L", "--fail", "--retry", "3", "-C", "-", "-o"])
        .arg(&part)
        .arg(PHONE_MODEL_URL)
        .stdin(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return Err("The download didn't finish (it continues where it stopped next time)".into());
    }
    let sum = Command::new("sha256sum").arg(&part).output().map(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap_or("").to_owned()).unwrap_or_default();
    if sum != PHONE_MODEL_SHA {
        let _ = std::fs::remove_file(&part);
        return Err("The download was damaged: try again".into());
    }
    let dest = crate::paths::in_home(".cache/enzui-ai/qwen2.5-1.5b-instruct-q4_k_m.gguf");
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    let out = Command::new("enzimos-inference-models")
        .arg("add")
        .arg(&dest)
        .args(["--id", PHONE_MODEL_ID, "--sha256", PHONE_MODEL_SHA, "--default"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    // the registry keeps its own copy (named by its checksum): this one goes
    if crate::paths::in_home(&format!(".local/share/enzimos/models/{PHONE_MODEL_SHA}.gguf")).exists() {
        let _ = std::fs::remove_file(&dest);
    }
    Ok(())
}

/// Remove the phone's model and its file (the registry leaves the file)
pub fn remove_phone_model() -> Result<(), String> {
    let out = Command::new("enzimos-inference-models").args(["remove", PHONE_MODEL_ID]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(crate::paths::in_home(&format!(".local/share/enzimos/models/{PHONE_MODEL_SHA}.gguf")));
    let _ = std::fs::remove_dir_all(crate::paths::in_home(".cache/enzui-ai"));
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn markdown_goes() {
        assert_eq!(super::plain("- **Call**: x\n## Head"), "• Call: x\nHead");
    }

    #[test]
    fn thinking_goes() {
        assert_eq!(super::strip_thinking("<think>hm</think>\nHello"), "Hello");
        assert_eq!(super::strip_thinking("Hi"), "Hi");
    }
}
