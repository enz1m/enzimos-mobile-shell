//! Administrator commands for the ordinary user (`dev.enzim.Phone1.Admin`). The apps, Terminal
//! included, run as `enzimos` (enzimos-app-launch); `sudo` can't work in the chroot (`/data` is
//! mounted `nosuid`), so `enzimos-sudo` (installed as `sudo`) asks here instead: the user sees the
//! command and who asks in the system UI's prompt, every time (never remembered; never while
//! locked or in a call), and only then it runs as root with the caller's terminal (its stdin,
//! stdout and stderr, passed as file descriptors).
//!
//! `Run` → a job id once it has started; `Wait(id)` → its exit status; `Signal(id, sig)` passes
//! on Ctrl-C & co. Only the connection that started a job may wait for it or signal it; when that
//! connection leaves the bus, the job gets SIGHUP.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::sync::{Mutex, watch};
use zbus::fdo;
use zbus::message::Header;
use zbus::zvariant::OwnedFd;

struct Job {
    owner: String,
    /// its process group (the command and what it starts)
    pgid: i32,
    status: watch::Receiver<Option<i32>>,
}

static JOBS: OnceLock<Mutex<HashMap<u32, Job>>> = OnceLock::new();
static NEXT: AtomicU32 = AtomicU32::new(1);

fn jobs() -> &'static Mutex<HashMap<u32, Job>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The environment a command keeps from its caller (the rest is root's own)
const KEPT_ENV: &[&str] = &["TERM", "COLORTERM", "LANG", "LANGUAGE", "COLUMNS", "LINES", "NO_COLOR"];

/// What a job's environment may take from the caller
fn kept(var: &str) -> bool {
    KEPT_ENV.contains(&var) || var.starts_with("LC_")
}

/// The parent of `pid` (`/proc/<pid>/stat`, after the command name)
fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// Programs between an app and the command (the terminal's shell, sudo itself)
fn go_between(exe: &str) -> bool {
    let base = exe.rsplit('/').next().unwrap_or(exe);
    matches!(
        base,
        "enzimos-sudo" | "sudo" | "env" | "setpriv" | "timeout" | "nohup" | "script" | "sh" | "bash" | "dash" | "zsh" | "fish" | "ash" | "busybox"
    )
}

/// The app that asks: the first of the caller and its parents that isn't a shell or sudo
/// (Terminal, for `sudo` typed in it). (executable, name)
fn requester(pid: u32) -> Option<(String, String)> {
    let mut cur = pid;
    let mut first = None;
    for _ in 0..8 {
        let Some((exe, name)) = crate::permissions::identify_pid(cur) else { break };
        // (a script's interpreter is named with its script: the program itself decides)
        let program = exe.split(' ').next().unwrap_or(&exe).to_owned();
        if go_between(&program) {
            // a shell or sudo: named by its program, never by its command line
            let base = program.rsplit('/').next().unwrap_or(&program).to_owned();
            first.get_or_insert((program, base));
        } else {
            return Some((exe, name));
        }
        // (a parent that is gone: the caller itself is named)
        let Some(p) = parent(cur).filter(|p| *p > 1) else { break };
        cur = p;
    }
    first
}

/// The command as the user reads it (shell quoting where needed)
fn shown(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c)) {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The system UI's prompt; "allow" only from the real one (`permissions::ask_admin`)
async fn ask(app: &str, name: &str, command: &str) -> bool {
    crate::permissions::ask_admin(app, name, command).await == "allow"
}

/// Exit status as a shell reports it
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// SIGHUP to a job whose caller left the bus
pub async fn owner_gone(sender: &str) {
    let list = jobs().lock().await;
    for job in list.values().filter(|j| j.owner == sender && j.status.borrow().is_none()) {
        // SAFETY: plain syscall on a process group we started
        unsafe { libc::kill(-job.pgid, libc::SIGHUP) };
    }
}

pub struct AdminIface;

#[zbus::interface(name = "dev.enzim.Phone1.Admin")]
impl AdminIface {
    /// Run `argv` as root in `cwd` with the caller's stdin / stdout / stderr, after the user
    /// allows it. `env`: "NAME=value" (only the terminal's: TERM, LANG, LC_*…). → job id
    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        argv: Vec<String>,
        cwd: String,
        env: Vec<String>,
        stdin: OwnedFd,
        stdout: OwnedFd,
        stderr: OwnedFd,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<u32> {
        let Some(program) = argv.first().filter(|p| !p.is_empty()) else {
            return Err(fdo::Error::InvalidArgs("no command".into()));
        };
        let sender = h.sender().map(|s| s.to_string()).ok_or_else(|| fdo::Error::AccessDenied("unknown caller".into()))?;
        let dbus = fdo::DBusProxy::new(conn).await?;
        let bus_name = zbus::names::BusName::try_from(sender.clone()).map_err(|e| fdo::Error::Failed(e.to_string()))?;
        let pid = dbus.get_connection_unix_process_id(bus_name).await?;
        let (app, name) = requester(pid).ok_or_else(|| fdo::Error::AccessDenied("unknown caller".into()))?;
        let command = shown(&argv);
        if !ask(&app, &name, &command).await {
            return Err(fdo::Error::AccessDenied(format!("not allowed: {command}")));
        }
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(&argv[1..])
            .env_clear()
            .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin")
            .env("HOME", "/root")
            .env("USER", "root")
            .env("LOGNAME", "root")
            .env("SUDO_USER", "enzimos")
            .stdin(std::process::Stdio::from(std::os::fd::OwnedFd::from(stdin)))
            .stdout(std::process::Stdio::from(std::os::fd::OwnedFd::from(stdout)))
            .stderr(std::process::Stdio::from(std::os::fd::OwnedFd::from(stderr)))
            // its own process group: Signal reaches what it starts too
            .process_group(0)
            .kill_on_drop(false);
        for (k, v) in env.iter().filter_map(|e| e.split_once('=')).filter(|(k, _)| kept(k)) {
            cmd.env(k, v);
        }
        if std::path::Path::new(&cwd).is_dir() {
            cmd.current_dir(&cwd);
        }
        let mut child = cmd.spawn().map_err(|e| fdo::Error::Failed(format!("{program}: {e}")))?;
        let pgid = child.id().map_or(0, |p| p as i32);
        eprintln!("phoned: admin command for {name} ({app}), allowed by the user: {command}");
        let (tx, rx) = watch::channel(None);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        jobs().lock().await.insert(id, Job { owner: sender.clone(), pgid, status: rx });
        crate::v12::watch_leaving(conn, &sender);
        tokio::spawn(async move {
            let code = child.wait().await.map_or(1, exit_code);
            let _ = tx.send(Some(code));
        });
        Ok(id)
    }

    /// The exit status of job `id` (waits for it to end)
    async fn wait(&self, id: u32, #[zbus(header)] h: Header<'_>) -> fdo::Result<i32> {
        let sender = h.sender().map(|s| s.to_string()).unwrap_or_default();
        let mut rx = {
            let list = jobs().lock().await;
            let job = list.get(&id).filter(|j| j.owner == sender).ok_or_else(|| fdo::Error::AccessDenied("not your job".into()))?;
            job.status.clone()
        };
        let code = loop {
            if let Some(c) = *rx.borrow() {
                break c;
            }
            if rx.changed().await.is_err() {
                break 1;
            }
        };
        jobs().lock().await.remove(&id);
        Ok(code)
    }

    /// Send `signal` (SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP/SIGCONT, SIGWINCH) to job `id`
    async fn signal(&self, id: u32, signal: i32, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        const ALLOWED: &[i32] = &[libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT, libc::SIGTSTP, libc::SIGCONT, libc::SIGWINCH];
        if !ALLOWED.contains(&signal) {
            return Err(fdo::Error::InvalidArgs("signal not passed on".into()));
        }
        let sender = h.sender().map(|s| s.to_string()).unwrap_or_default();
        let list = jobs().lock().await;
        let job = list.get(&id).filter(|j| j.owner == sender).ok_or_else(|| fdo::Error::AccessDenied("not your job".into()))?;
        if job.status.borrow().is_none() && job.pgid > 0 {
            // SAFETY: plain syscall on a process group we started
            unsafe { libc::kill(-job.pgid, signal) };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_shown_quoted() {
        let argv = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(shown(&argv(&["pacman", "-Syu"])), "pacman -Syu");
        assert_eq!(shown(&argv(&["sh", "-c", "echo hi; id"])), "sh -c 'echo hi; id'");
        assert_eq!(shown(&argv(&["echo", "it's"])), "echo 'it'\\''s'");
        assert_eq!(shown(&argv(&["touch", ""])), "touch ''");
    }

    #[test]
    fn only_the_terminals_environment_is_kept() {
        assert!(kept("TERM") && kept("LC_ALL") && kept("LANG"));
        assert!(!kept("LD_PRELOAD") && !kept("PATH") && !kept("HOME") && !kept("PYTHONPATH"));
    }

    #[test]
    fn shells_and_sudo_are_go_betweens() {
        assert!(go_between("/usr/bin/bash") && go_between("/usr/local/bin/enzimos-sudo") && go_between("/usr/bin/zsh"));
        assert!(!go_between("/usr/local/bin/enzim-terminal"));
    }
}
