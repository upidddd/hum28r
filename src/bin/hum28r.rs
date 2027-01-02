//! hum28r - the login screen.
//!
//!     hum28r prog...
//!
//! Three lines in the middle of the screen:
//!
//!        login  upid
//!     password  ****
//!      session  < bspwm >
//!
//! Type the user name and the password. Left and right change the session from any line. Tab,
//! up and down move between lines. Enter goes to the next line, and on the last ones logs in.
//!
//! hum28r checks nothing itself. On login it runs prog with "user\0password\0" on fd 3 (like
//! checkpassword) and the chosen session in HUM28_SESSION, HUM28_TYPE and HUM28_EXEC.
use hum28r::desktop::{self, Session};
use hum28r::keys::{self, Key};
use hum28r::{die, die_sys, sys, ENV_EXEC, ENV_SESSION, ENV_TYPE, EXIT_SYSTEM, EXIT_USAGE};
use std::io::Write;

const PROG: &str = "hum28r";
const MAX_USER: usize = 63;
const MAX_PASS: usize = 255;

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Login,
    Password,
    Session,
}

impl Field {
    fn row(self) -> u16 {
        self as u16
    }
    fn next(self) -> Field {
        match self {
            Field::Login => Field::Password,
            Field::Password => Field::Session,
            Field::Session => Field::Login,
        }
    }
    fn prev(self) -> Field {
        self.next().next()
    }
}

/// Characters in UTF-8 bytes: the bytes that are not continuation bytes.
fn chars(b: &[u8]) -> usize {
    b.iter().filter(|&&c| c & 0xC0 != 0x80).count()
}

struct Screen {
    field: Field,
    user: String,
    pass: Vec<u8>,
    sessions: Vec<Session>,
    current: usize,
    /// the user the session list was loaded for
    sessions_for: Option<String>,
    saved: libc::termios,
    /// where hum28r-login prints "login incorrect"
    message_at: (u16, u16),
}

impl Screen {
    /// Sessions of the typed user (their own ones too), their last one selected.
    fn load_sessions(&mut self) {
        if self.sessions_for.as_deref() == Some(self.user.as_str()) {
            return;
        }
        self.sessions_for = Some(self.user.clone());
        let home = if self.user.is_empty() { None } else { sys::user(&self.user).map(|u| u.home) };
        self.sessions = desktop::load(home.as_deref());
        let last = home.as_deref().and_then(desktop::last);
        self.current = last.and_then(|l| self.sessions.iter().position(|s| s.id == l)).unwrap_or(0);
    }

    fn draw(&mut self) {
        let (rows, cols) = sys::window_size();
        let top = (rows / 2).saturating_sub(1).max(1);
        let left = (cols / 2).saturating_sub(14).max(1);
        let session = self.sessions.get(self.current).map_or("-", |s| s.name.as_str());
        let mut s = String::from("\x1b[H\x1b[2J");
        s += &format!("\x1b[{top};{left}H   login  {}", self.user);
        s += &format!("\x1b[{};{left}Hpassword  {}", top + 1, "*".repeat(chars(&self.pass).min(32)));
        s += &format!("\x1b[{};{left}H session  < {session} >", top + 2);
        self.message_at = (top + 4, left + 10);
        if self.sessions.is_empty() {
            s += &format!("\x1b[{};{}Hno sessions, see config.rs", top + 4, left + 10);
        }
        // the cursor goes where typing goes
        let typed = match self.field {
            Field::Login => self.user.chars().count(),
            Field::Password => chars(&self.pass).min(32),
            Field::Session => 0,
        };
        s += &format!("\x1b[{};{}H", top + self.field.row(), left + 10 + typed as u16);
        let mut out = std::io::stdout();
        let _ = out.write_all(s.as_bytes());
        let _ = out.flush();
    }

    fn go_to(&mut self, f: Field) {
        if self.field == Field::Login && f != Field::Login {
            self.load_sessions(); // the user may have changed
        }
        self.field = f;
    }

    fn handle(&mut self, key: Key, next: &[String]) {
        match key {
            Key::Up | Key::BackTab => self.go_to(self.field.prev()),
            Key::Down | Key::Tab => self.go_to(self.field.next()),
            Key::Right | Key::Left => {
                self.load_sessions(); // else leaving the login line resets the choice
                let n = self.sessions.len();
                if n > 0 {
                    self.current = (self.current + if key == Key::Right { 1 } else { n - 1 }) % n;
                }
            }
            Key::Enter if self.field == Field::Login => self.go_to(Field::Password),
            Key::Enter => self.log_in(next),
            Key::Backspace => match self.field {
                Field::Login => {
                    self.user.pop();
                }
                Field::Password => {
                    // one character: its continuation bytes and the byte before them
                    while let Some(b) = self.pass.last_mut() {
                        let lead = *b & 0xC0 != 0x80;
                        *b = 0;
                        self.pass.pop();
                        if lead {
                            break;
                        }
                    }
                }
                Field::Session => {}
            },
            Key::ClearLine => match self.field {
                Field::Login => self.user.clear(),
                Field::Password => {
                    sys::wipe(&mut self.pass);
                    self.pass.clear();
                }
                Field::Session => {}
            },
            // user names are plain ASCII; passwords can be anything
            Key::Char(c) if self.field == Field::Login && c.is_ascii_graphic() && self.user.len() < MAX_USER => self.user.push(c as char),
            Key::Char(c) if self.field == Field::Password && self.pass.len() < MAX_PASS => self.pass.push(c),
            _ => {}
        }
    }

    /// Hand over: "user\0password\0" on fd 3, the session in the environment, then exec.
    fn log_in(&mut self, next: &[String]) {
        self.load_sessions();
        let Some(s) = self.sessions.get(self.current).cloned() else { return };
        if self.user.is_empty() {
            self.field = Field::Login;
            return;
        }
        let mut fds = [0; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } < 0 {
            die_sys(PROG, EXIT_SYSTEM, "pipe");
        }
        let mut data = Vec::with_capacity(self.user.len() + self.pass.len() + 2);
        data.extend_from_slice(self.user.as_bytes());
        data.push(0);
        data.extend_from_slice(&self.pass);
        data.push(0);
        // under PIPE_BUF (4 KB), so one write, never blocks
        let wrote = unsafe { libc::write(fds[1], data.as_ptr().cast(), data.len()) };
        sys::wipe(&mut data);
        sys::wipe(&mut self.pass);
        if wrote != data.len() as isize {
            die_sys(PROG, EXIT_SYSTEM, "write");
        }
        unsafe { libc::close(fds[1]) };
        if fds[0] != 3 && (unsafe { libc::dup2(fds[0], 3) } < 0 || unsafe { libc::close(fds[0]) } < 0) {
            die_sys(PROG, EXIT_SYSTEM, "dup2");
        }
        std::env::set_var(ENV_SESSION, &s.id);
        std::env::set_var(ENV_TYPE, s.kind.as_str());
        std::env::set_var(ENV_EXEC, &s.exec);

        // a normal terminal again, the cursor on the message line
        let _ = sys::set_termios(0, &self.saved);
        let mut out = std::io::stdout();
        let _ = write!(out, "\x1b[{};{}H", self.message_at.0, self.message_at.1);
        let _ = out.flush();
        hum28r::exec(PROG, next);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        die(PROG, EXIT_USAGE, "usage: hum28r prog...");
    }
    let saved = sys::get_termios(0).unwrap_or_else(|_| die(PROG, EXIT_USAGE, "stdin is not a terminal"));
    let mut sc = Screen { field: Field::Login, user: String::new(), pass: Vec::with_capacity(MAX_PASS + 1), sessions: vec![], current: 0, sessions_for: None, saved, message_at: (1, 1) };
    sc.load_sessions();

    let mut raw = saved;
    raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
    raw.c_iflag &= !(libc::IXON | libc::ICRNL);
    raw.c_cc[libc::VMIN] = 1;
    raw.c_cc[libc::VTIME] = 0;
    if sys::set_termios(0, &raw).is_err() {
        die_sys(PROG, EXIT_SYSTEM, "tcsetattr");
    }

    // read(2) straight into our own buffer: std's stdin would keep password bytes in its buffer
    let mut buf = [0u8; 64];
    loop {
        sc.draw();
        let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 {
            // the terminal went away (hangup): leave it as it was
            let _ = sys::set_termios(0, &saved);
            return;
        }
        let n = n as usize;
        for key in keys::parse(&buf[..n]) {
            sc.handle(key, &args);
        }
        sys::wipe(&mut buf);
    }
}
