//! What the hum28r programs share: the config, errors, a few libc calls and PAM.
//!
//! The login is four programs, each running the next:
//!
//! ```text
//! hum28r-tty tty2 hum28r hum28r-login hum28r-session
//! ```
//!
//! Exit codes: 100 wrong usage, 111 system error, 1 wrong password.
pub mod config;
pub mod desktop;
pub mod keys;
pub mod pam;
pub mod sys;

use std::fmt::Display;

pub const EXIT_USAGE: i32 = 100;
pub const EXIT_SYSTEM: i32 = 111;
pub const EXIT_BAD_PASSWORD: i32 = 1;

/// The session the login screen picked, handed down the chain in the environment.
pub const ENV_SESSION: &str = "HUM28_SESSION";
pub const ENV_TYPE: &str = "HUM28_TYPE";
pub const ENV_EXEC: &str = "HUM28_EXEC";

/// Print "prog: fatal: message" and exit.
pub fn die(prog: &str, code: i32, msg: impl Display) -> ! {
    eprintln!("{prog}: fatal: {msg}");
    std::process::exit(code)
}

/// The same, with the reason of the last failed system call.
pub fn die_sys(prog: &str, code: i32, msg: impl Display) -> ! {
    let e = std::io::Error::last_os_error();
    die(prog, code, format!("{msg}: {e}"))
}

/// Rust ignores SIGPIPE in its own programs, and an ignored signal stays ignored across exec:
/// put it back before handing over, or `yes | head` would misbehave in the user's shell.
pub fn restore_sigpipe() {
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
}

/// Run the rest of the command line in place of this process. Only returns on failure.
pub fn exec(prog: &str, argv: &[String]) -> ! {
    use std::os::unix::process::CommandExt;
    let Some((cmd, args)) = argv.split_first() else { die(prog, EXIT_USAGE, "nothing to run") };
    restore_sigpipe();
    let e = std::process::Command::new(cmd).args(args).exec();
    die(prog, EXIT_SYSTEM, format!("exec {cmd}: {e}"))
}
