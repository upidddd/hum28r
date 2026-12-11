//! hum28r-tty - get a terminal ready for logging in, then run the next program on it.
//!
//!     hum28r-tty tty2 prog...
//!
//! What a getty does before login:
//!
//! 1. Become a session leader and take /dev/tty2 as our terminal.
//! 2. Give it back to root, mode 600, and hang up everyone else who still has it open
//!    (vhangup), so a program left behind by the last user can't read what the next one types.
//! 3. Put it in a normal mode, on stdin, stdout and stderr, clear it.
//! 4. Run prog.
use hum28r::{die, die_sys, sys, EXIT_SYSTEM, EXIT_USAGE};
use std::path::PathBuf;

const PROG: &str = "hum28r-tty";

/// A process group leader can't start a session: then fork once and wait for the child.
fn new_session() {
    if unsafe { libc::setsid() } >= 0 {
        return;
    }
    match unsafe { libc::fork() } {
        -1 => die_sys(PROG, EXIT_SYSTEM, "fork"),
        0 => {
            if unsafe { libc::setsid() } < 0 {
                die_sys(PROG, EXIT_SYSTEM, "setsid");
            }
        }
        pid => {
            let mut status = 0;
            while unsafe { libc::waitpid(pid, &mut status, 0) } < 0 {
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    die_sys(PROG, EXIT_SYSTEM, "wait");
                }
            }
            std::process::exit(if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { EXIT_SYSTEM });
        }
    }
}

/// Like "stty sane": line editing, echo, ^C and friends, CR to NL.
fn sane(fd: libc::c_int) {
    let mut t = sys::get_termios(fd).unwrap_or_else(|_| die_sys(PROG, EXIT_SYSTEM, "tcgetattr"));
    t.c_iflag = libc::BRKINT | libc::ICRNL | libc::IXON | libc::IMAXBEL | libc::IUTF8;
    t.c_oflag = libc::OPOST | libc::ONLCR;
    t.c_cflag = (t.c_cflag & !(libc::CSIZE | libc::PARENB)) | libc::CS8 | libc::CREAD | libc::HUPCL;
    t.c_lflag = libc::ISIG | libc::ICANON | libc::ECHO | libc::ECHOE | libc::ECHOK | libc::ECHOCTL | libc::ECHOKE | libc::IEXTEN;
    for (i, v) in [(libc::VINTR, 3), (libc::VQUIT, 28), (libc::VERASE, 127), (libc::VKILL, 21), (libc::VEOF, 4), (libc::VSUSP, 26), (libc::VMIN, 1), (libc::VTIME, 0)] {
        t.c_cc[i] = v;
    }
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &t) } < 0 {
        die_sys(PROG, EXIT_SYSTEM, "tcsetattr");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        die(PROG, EXIT_USAGE, "usage: hum28r-tty tty prog...");
    }
    let path = PathBuf::from("/dev").join(&args[0]);

    new_session();
    let fd = sys::take_tty(&path).unwrap_or_else(|e| die(PROG, EXIT_SYSTEM, format!("take {}: {e}", path.display())));
    sys::chown_fd(fd, 0, Some(0), 0o600).unwrap_or_else(|e| die(PROG, EXIT_SYSTEM, format!("chown {}: {e}", path.display())));

    // vhangup() hangs up our own descriptor too: open the terminal again after it
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        libc::vhangup();
        libc::close(fd);
    }
    let fd = sys::take_tty(&path).unwrap_or_else(|e| die(PROG, EXIT_SYSTEM, format!("take {}: {e}", path.display())));
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_DFL) };

    sane(fd);
    for i in 0..3 {
        if fd != i && unsafe { libc::dup2(fd, i) } < 0 {
            die_sys(PROG, EXIT_SYSTEM, "dup2");
        }
    }
    if fd > 2 {
        unsafe { libc::close(fd) };
    }
    {
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x1b[H\x1b[2J"); // clear the screen
        let _ = out.flush();
    }
    if std::env::var_os("TERM").is_none() {
        std::env::set_var("TERM", "linux");
    }
    hum28r::exec(PROG, &args[1..]);
}
