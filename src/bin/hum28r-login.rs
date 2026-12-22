//! hum28r-login - check the password and run the session as that user.
//!
//!     hum28r-login prog...
//!
//! 1. Read "user\0password\0" from fd 3 (the login screen wrote it).
//! 2. Ask PAM if the password is right. If not: print "login incorrect", exit 1. The answer is
//!    the same for a wrong password and for no such user, so names can't be guessed.
//! 3. Open a PAM session. This is where elogind registers the login.
//! 4. Start prog as the user, with a clean environment: HOME, USER, LOGNAME, SHELL, TERM, PATH,
//!    the HUM28_* variables and whatever PAM adds (XDG_RUNTIME_DIR and so on).
//! 5. Wait for prog to end, then close the PAM session. If init stops us (SIGTERM, SIGHUP), the
//!    session is hung up first, so nothing is left running and PAM is always closed.
use hum28r::pam::{self, Pam};
use hum28r::{config, die, die_sys, sys, EXIT_BAD_PASSWORD, EXIT_SYSTEM, EXIT_USAGE};
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicI32, Ordering};

const PROG: &str = "hum28r-login";

/// The session's pid, for the signal handler; 0 until it runs.
static CHILD: AtomicI32 = AtomicI32::new(0);

extern "C" fn stop_session(_sig: libc::c_int) {
    let pid = CHILD.load(Ordering::SeqCst);
    if pid > 0 {
        unsafe { libc::kill(pid, libc::SIGHUP) };
    }
}

/// user, password from fd 3
fn read_input() -> (String, Vec<u8>) {
    let mut f = unsafe { std::fs::File::from_raw_fd(3) };
    let mut buf = Vec::with_capacity(512);
    if Read::by_ref(&mut f).take(511).read_to_end(&mut buf).is_err() {
        die_sys(PROG, EXIT_SYSTEM, "read fd 3");
    }
    drop(f);
    let mut parts = buf.splitn(3, |b| *b == 0);
    let (Some(user), Some(pass), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        sys::wipe(&mut buf);
        die(PROG, EXIT_USAGE, "expected user\\0password\\0 on fd 3")
    };
    let out = (String::from_utf8_lossy(user).into_owned(), pass.to_vec());
    sys::wipe(&mut buf);
    out
}

/// In the child: become the user and start prog. Never returns.
fn start_as_user(u: &sys::User, pam_env: &[String], argv: &[String]) -> ! {
    unsafe {
        for s in [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(s, libc::SIG_DFL);
        }
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
        // files PAM modules left open are none of the session's business
        for fd in 3..1024 {
            libc::close(fd);
        }
    }
    hum28r::restore_sigpipe();
    let fail = |what: &str| -> ! {
        let e = std::io::Error::last_os_error();
        let _ = writeln!(std::io::stderr(), "{PROG}: fatal: {what}: {e}");
        unsafe { libc::_exit(EXIT_SYSTEM) }
    };
    if sys::become_user(u).is_err() {
        fail("become the user");
    }
    let home = sys::cstring(&u.home).unwrap_or_default();
    if unsafe { libc::chdir(home.as_ptr()) } < 0 && unsafe { libc::chdir(c"/".as_ptr()) } < 0 {
        fail("chdir");
    }

    // ours first, then PAM's, then a default PATH: the first one of a name counts
    let shell = if u.shell.is_empty() { "/bin/sh" } else { &u.shell };
    let mut env: Vec<String> = vec![
        format!("HOME={}", u.home.display()),
        format!("USER={}", u.name),
        format!("LOGNAME={}", u.name),
        format!("SHELL={shell}"),
        format!("TERM={}", std::env::var("TERM").unwrap_or_else(|_| "linux".into())),
    ];
    env.extend(std::env::vars().filter(|(k, _)| k.starts_with("HUM28_")).map(|(k, v)| format!("{k}={v}")));
    env.extend(pam_env.iter().filter(|kv| !env.iter().any(|e| e.split('=').next() == kv.split('=').next())).cloned().collect::<Vec<_>>());
    if !env.iter().any(|e| e.starts_with("PATH=")) {
        env.push(format!("PATH={}", config::DEFAULT_PATH));
    }

    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]).env_clear();
    for kv in &env {
        if let Some((k, v)) = kv.split_once('=') {
            cmd.env(k, v);
        }
    }
    let e = cmd.exec();
    let _ = writeln!(std::io::stderr(), "{PROG}: fatal: exec {}: {e}", argv[0]);
    unsafe { libc::_exit(EXIT_SYSTEM) }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        die(PROG, EXIT_USAGE, "usage: hum28r-login prog...");
    }
    let (user, mut password) = read_input();
    let tty = sys::tty_name(0).unwrap_or_else(|| die(PROG, EXIT_USAGE, "stdin is not a terminal"));
    let vt = sys::vt_number(&tty);

    // check the password
    let service = if std::path::Path::new("/etc/pam.d/hum28r").exists() { "hum28r" } else { config::PAM_FALLBACK };
    let mut pam = Pam::start(service, &user, &password).unwrap_or_else(|e| die(PROG, EXIT_SYSTEM, e));
    sys::wipe(&mut password);
    let checked = pam.set_tty(&tty).and_then(|_| pam.authenticate().map_err(|_| pam::Error { code: pam::AUTH_ERR, text: "login incorrect".into() })).and_then(|_| pam.account());
    pam.forget_password();
    if let Err(e) = checked {
        println!("{}", if e.code == pam::AUTH_ERR { "login incorrect" } else { e.text.as_str() });
        let _ = std::io::stdout().flush();
        drop(pam);
        std::thread::sleep(std::time::Duration::from_secs(2)); // time to read it before the screen resets
        std::process::exit(EXIT_BAD_PASSWORD);
    }
    let u = sys::user(&user).unwrap_or_else(|| die(PROG, EXIT_SYSTEM, format!("no such user: {user}")));

    // open the session; elogind reads these
    pam.putenv("XDG_SESSION_TYPE", "tty");
    pam.putenv("XDG_SESSION_CLASS", "user");
    if let Some(vt) = vt {
        pam.putenv("XDG_SEAT", "seat0");
        pam.putenv("XDG_VTNR", &vt.to_string());
    }
    pam.open().unwrap_or_else(|e| die(PROG, EXIT_SYSTEM, format!("pam: {e}")));
    let pam_env = pam.env();

    // the terminal belongs to the user while logged in, as with login(1)
    if let Err(e) = sys::chown_fd(0, u.uid, None, 0o620) {
        pam.close();
        die(PROG, EXIT_SYSTEM, format!("chown {tty}: {e}"));
    }

    // run the session in a child; we stay to close the PAM session
    let pid = unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
        libc::signal(libc::SIGTSTP, libc::SIG_IGN);
        libc::signal(libc::SIGTERM, stop_session as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, stop_session as *const () as libc::sighandler_t);
        // hold SIGTERM and SIGHUP until the child's pid is known
        let mut stop: libc::sigset_t = std::mem::zeroed();
        let mut old: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut stop);
        libc::sigaddset(&mut stop, libc::SIGTERM);
        libc::sigaddset(&mut stop, libc::SIGHUP);
        libc::sigprocmask(libc::SIG_BLOCK, &stop, &mut old);
        let pid = libc::fork();
        if pid == 0 {
            start_as_user(&u, &pam_env, &args);
        }
        if pid > 0 {
            CHILD.store(pid, Ordering::SeqCst);
        }
        libc::sigprocmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
        pid
    };
    if pid < 0 {
        pam.close();
        let _ = sys::chown_fd(0, 0, None, 0o600);
        die_sys(PROG, EXIT_SYSTEM, "fork");
    }
    let mut status = 0;
    while unsafe { libc::waitpid(pid, &mut status, 0) } < 0 {
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }

    pam.close();
    drop(pam);
    let _ = sys::chown_fd(0, 0, None, 0o600);
    std::process::exit(if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { EXIT_SYSTEM });
}
