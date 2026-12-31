//! hum28r-session - start the session picked on the login screen. Runs as the user, after
//! hum28r-login. The login screen sets:
//!
//!     HUM28_SESSION  session id (the .desktop file name, or "shell")
//!     HUM28_TYPE     x11, wayland or tty
//!     HUM28_EXEC     the command to run
//!
//! x11 starts X with startx on this terminal, wayland runs the compositor, tty opens the login
//! shell. Set HUM28_DRY=1 to only print what would start (for testing).
use hum28r::{config, die, ENV_EXEC, ENV_SESSION, ENV_TYPE, EXIT_SYSTEM, EXIT_USAGE};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROG: &str = "hum28r-session";

/// What runs inside X: the X profiles, then the session (through /etc/X11/Xsession when the
/// system has one, it sets up the rest of a Debian-style X session).
const X_CLIENT: &str = r#"for f in /etc/xprofile "$HOME/.xprofile"; do [ -f "$f" ] && . "$f"; done
[ -x /etc/X11/Xsession ] && exec /etc/X11/Xsession "$HUM28_EXEC"
exec /bin/sh -c "exec $HUM28_EXEC""#;

fn run(mut cmd: Command) -> ! {
    hum28r::restore_sigpipe();
    let e = cmd.exec();
    die(PROG, EXIT_SYSTEM, format!("exec {:?}: {e}", cmd.get_program()))
}

/// The first display number nobody uses.
fn free_display() -> u32 {
    (0..64).find(|d| !Path::new(&format!("/tmp/.X{d}-lock")).exists() && !Path::new(&format!("/tmp/.X11-unix/X{d}")).exists()).unwrap_or(64)
}

/// Graphical sessions write to a log file instead of the console.
fn log_to_file(home: &Path) {
    let path = home.join(config::SESSION_LOG);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(f) = std::fs::File::create(&path) {
        use std::os::fd::AsRawFd;
        unsafe {
            libc::dup2(f.as_raw_fd(), 1);
            libc::dup2(f.as_raw_fd(), 2);
        }
    }
}

fn main() {
    // the second run, inside X: startx calls us again with --x
    if std::env::args().nth(1).as_deref() == Some("--x") {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", X_CLIENT]);
        run(c);
    }
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let (id, kind, exec) = (var(ENV_SESSION), var(ENV_TYPE), var(ENV_EXEC));
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));

    if std::env::var_os("HUM28_DRY").is_some() {
        println!("would start {kind} session {id}: {exec}");
        return;
    }

    if !matches!(kind.as_str(), "tty" | "x11" | "wayland") {
        die(PROG, EXIT_USAGE, format!("unknown session type: {kind:?}"));
    }

    // remember it, so the login screen picks it next time
    let last = home.join(config::LAST_SESSION);
    if let Some(dir) = last.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&last, format!("{id}\n"));

    match kind.as_str() {
        "tty" => {
            // a login shell: argv[0] starts with "-"
            let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
            let base = shell.rsplit('/').next().unwrap_or("sh").to_string();
            let mut c = Command::new(&shell);
            c.arg0(format!("-{base}"));
            run(c);
        }
        "x11" => {
            log_to_file(&home);
            std::env::set_var("XDG_SESSION_TYPE", "x11");
            let me = std::env::current_exe().unwrap_or_else(|e| die(PROG, EXIT_SYSTEM, format!("where am I: {e}")));
            let mut c = Command::new("startx");
            c.arg(me).arg("--x").arg("--").arg(format!(":{}", free_display()));
            if let Ok(vt) = std::env::var("XDG_VTNR") {
                c.arg(format!("vt{vt}"));
            }
            c.arg("-keeptty");
            run(c);
        }
        "wayland" => {
            log_to_file(&home);
            std::env::set_var("XDG_SESSION_TYPE", "wayland");
            let mut c = Command::new("/bin/sh");
            c.args(["-c", &format!("exec {exec}")]);
            run(c);
        }
        _ => unreachable!(),
    }
}
