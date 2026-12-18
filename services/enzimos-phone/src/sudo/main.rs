//! `enzimos-sudo` (installed as `sudo` in /usr/local/bin): runs a command as root for the
//! ordinary user `enzimos`. The real sudo can't work in the chroot (`/data` is `nosuid`), so this
//! asks the phone service (`dev.enzim.Phone1.Admin`, phoned/admin.rs), which asks the user on the
//! phone's screen and then runs the command as root on this terminal. Already root: runs it.
//!
//! `sudo [-E|-H|-k|-n|-S] [-u root] [--] command [args…]` (other options are refused).

use std::ffi::OsString;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;

fn usage() -> ! {
    eprintln!("usage: sudo [-u root] [--] command [args…]\n(enzimOS: the command runs as root once you allow it on the phone's screen)");
    std::process::exit(1);
}

/// The command to run, from sudo's command line
fn command(args: Vec<OsString>) -> Vec<OsString> {
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.peek().and_then(|a| a.to_str()).map(str::to_owned) {
        match a.as_str() {
            "--" => {
                it.next();
                break;
            }
            // accepted for scripts' sake: there is no password, no other environment
            "-E" | "-H" | "-k" | "-n" | "-S" => {
                it.next();
            }
            "-u" => {
                it.next();
                if it.next().and_then(|u| u.into_string().ok()).as_deref() != Some("root") {
                    eprintln!("sudo: only root");
                    std::process::exit(1);
                }
            }
            "-h" | "--help" => usage(),
            _ if a.starts_with('-') => {
                eprintln!("sudo: option {a} isn't supported here");
                usage()
            }
            _ => break,
        }
    }
    it.collect()
}

fn main() {
    let argv = command(std::env::args_os().skip(1).collect());
    if argv.is_empty() {
        usage();
    }
    // SAFETY: geteuid has no preconditions
    if unsafe { libc::geteuid() } == 0 {
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(&argv[0]).args(&argv[1..]).exec();
        eprintln!("sudo: {}: {err}", argv[0].to_string_lossy());
        std::process::exit(127);
    }
    let argv: Vec<String> = argv.into_iter().map(|a| String::from_utf8_lossy(&a.into_vec()).into_owned()).collect();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    std::process::exit(rt.block_on(run(argv)));
}

async fn run(argv: Vec<String>) -> i32 {
    const IFACE: &str = "dev.enzim.Phone1.Admin";
    let conn = match std::env::var_os("DBUS_SESSION_BUS_ADDRESS") {
        Some(_) => zbus::Connection::session().await,
        None => match zbus::connection::Builder::address("unix:path=/tmp/enzimos-mobile-dbus.sock") {
            Ok(b) => b.build().await,
            Err(e) => Err(e),
        },
    };
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sudo: the phone service can't be reached: {e}");
            return 1;
        }
    };
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    let env: Vec<String> = std::env::vars().map(|(k, v)| format!("{k}={v}")).collect();
    let fd = |f: std::os::fd::BorrowedFd<'_>| f.try_clone_to_owned().map(zbus::zvariant::OwnedFd::from);
    let (Ok(i), Ok(o), Ok(e)) = (fd(std::io::stdin().as_fd()), fd(std::io::stdout().as_fd()), fd(std::io::stderr().as_fd())) else {
        eprintln!("sudo: no terminal to pass on");
        return 1;
    };
    eprintln!("sudo: allow it on the phone's screen…");
    let started = conn
        .call_method(Some(enzimos_phone::BUS_NAME), enzimos_phone::OBJECT_PATH, Some(IFACE), "Run", &(&argv, &cwd, &env, i, o, e))
        .await;
    let id: u32 = match started.and_then(|m| m.body().deserialize::<u32>()) {
        Ok(id) => id,
        Err(zbus::Error::MethodError(_, Some(msg), _)) => {
            eprintln!("sudo: {msg}");
            return 1;
        }
        Err(e) => {
            eprintln!("sudo: {e}");
            return 1;
        }
    };
    // Ctrl-C & co. reach this process (the terminal's foreground job), not the command, which
    // runs under the phone service: pass them on
    use tokio::signal::unix::{SignalKind, signal};
    let kinds = [SignalKind::interrupt(), SignalKind::terminate(), SignalKind::hangup(), SignalKind::quit(), SignalKind::window_change()];
    for kind in kinds {
        let Ok(mut s) = signal(kind) else { continue };
        let conn = conn.clone();
        tokio::spawn(async move {
            while s.recv().await.is_some() {
                let _ = conn.call_method(Some(enzimos_phone::BUS_NAME), enzimos_phone::OBJECT_PATH, Some(IFACE), "Signal", &(id, kind.as_raw_value())).await;
            }
        });
    }
    match conn.call_method(Some(enzimos_phone::BUS_NAME), enzimos_phone::OBJECT_PATH, Some(IFACE), "Wait", &(id,)).await {
        Ok(m) => m.body().deserialize::<i32>().unwrap_or(1),
        Err(e) => {
            eprintln!("sudo: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::command;

    fn c(v: &[&str]) -> Vec<String> {
        command(v.iter().map(Into::into).collect()).into_iter().map(|s| s.into_string().unwrap()).collect()
    }

    #[test]
    fn sudo_options_before_the_command_are_dropped() {
        assert_eq!(c(&["pacman", "-Syu"]), ["pacman", "-Syu"]);
        assert_eq!(c(&["-E", "-u", "root", "--", "ls", "-l"]), ["ls", "-l"]);
        assert_eq!(c(&["-n", "id"]), ["id"]);
    }
}
