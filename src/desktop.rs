//! Sessions: the .desktop files in the xsessions and wayland-sessions folders, plus "shell".
use crate::config;
use crate::sys;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// More than anyone has; the rest is not read.
const MAX_SESSIONS: usize = 64;
/// Lines read from one .desktop file, so a huge file can't stall the login screen.
const MAX_LINES: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    X11,
    Wayland,
    Tty,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::X11 => "x11",
            Kind::Wayland => "wayland",
            Kind::Tty => "tty",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// file name without .desktop
    pub id: String,
    /// the Name= line, what the screen shows
    pub name: String,
    /// the Exec= line, what runs
    pub exec: String,
    pub kind: Kind,
}

/// Name= and Exec= of a .desktop file; None for hidden entries and ones without both.
pub fn parse(text: impl BufRead) -> Option<(String, String)> {
    let (mut name, mut exec) = (None, None);
    for line in text.lines().take(MAX_LINES) {
        let Ok(line) = line else { continue };  // a line in another encoding is not ours
        let line = line.trim_end_matches('\r');
        if line == "Hidden=true" || line == "NoDisplay=true" {
            return None;
        }
        if let Some(v) = line.strip_prefix("Name=") {
            name.get_or_insert_with(|| v.to_string());
        } else if let Some(v) = line.strip_prefix("Exec=") {
            exec.get_or_insert_with(|| v.to_string());
        }
    }
    let exec = exec.filter(|e| !e.is_empty())?;
    Some((name.filter(|n| !n.is_empty()).unwrap_or_default(), exec))
}

/// Replace control characters, so a name from a user's own .desktop file can't send escape
/// sequences to the console.
pub fn printable(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

fn folder(dir: &str, home: Option<&Path>) -> Option<PathBuf> {
    match dir.strip_prefix("~/") {
        Some(rest) => home.map(|h| h.join(rest)),
        None => Some(PathBuf::from(dir)),
    }
}

/// Add or replace (same id: the later folder wins).
fn add(list: &mut Vec<Session>, s: Session) {
    if let Some(old) = list.iter_mut().find(|x| x.id == s.id) {
        *old = s;
    } else if list.len() < MAX_SESSIONS {
        list.push(s);
    }
}

fn read_folder(list: &mut Vec<Session>, dir: &Path, kind: Kind) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let file = e.file_name();
        let file = file.to_string_lossy();
        let Some(id) = file.strip_suffix(".desktop").filter(|id| !id.is_empty()) else { continue };
        let Some(f) = sys::open_regular(&e.path()) else { continue };
        if let Some((name, exec)) = parse(BufReader::new(f)) {
            let name = printable(if name.is_empty() { id } else { &name });
            add(list, Session { id: id.to_string(), name, exec, kind });
        }
    }
}

/// Every session one user can pick, sorted by name, "shell" last.
pub fn load(home: Option<&Path>) -> Vec<Session> {
    let mut list = vec![];
    for (dirs, kind) in [(config::X11_DIRS, Kind::X11), (config::WAYLAND_DIRS, Kind::Wayland)] {
        for d in dirs {
            if let Some(dir) = folder(d, home) {
                read_folder(&mut list, &dir, kind);
            }
        }
    }
    list.sort_by_key(|s| s.name.to_lowercase());
    if !config::SHELL_SESSION.is_empty() {
        list.truncate(MAX_SESSIONS - 1); // room for the shell session
        add(&mut list, Session { id: config::SHELL_SESSION.into(), name: config::SHELL_SESSION.into(), exec: String::new(), kind: Kind::Tty });
    }
    list
}

/// The id of the session this user picked last time, if any.
pub fn last(home: &Path) -> Option<String> {
    let f = sys::open_regular(&home.join(config::LAST_SESSION))?;
    let line = BufReader::new(f).lines().next()?.ok()?;
    Some(line.trim().to_string()).filter(|l| !l.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_name_and_exec() {
        let t = "[Desktop Entry]\nName=bspwm\nName[de]=x\nExec=bspwm\nExec=ignored\n";
        assert_eq!(parse(t.as_bytes()), Some(("bspwm".into(), "bspwm".into())));
    }

    #[test]
    fn skips_hidden_and_incomplete() {
        assert_eq!(parse("Name=a\nExec=b\nHidden=true\n".as_bytes()), None);
        assert_eq!(parse("Name=a\nNoDisplay=true\nExec=b\n".as_bytes()), None);
        assert_eq!(parse("Name=a\n".as_bytes()), None);
        assert_eq!(parse("Name=a\nExec=\n".as_bytes()), None);
    }

    #[test]
    fn bad_utf8_line_is_skipped() {
        let t = b"Name=a\nName[de]=\xe4\nExec=b\n";
        assert_eq!(parse(&t[..]), Some(("a".into(), "b".into())));
    }

    #[test]
    fn crlf_and_missing_name() {
        assert_eq!(parse("Exec=sway\r\n".as_bytes()), Some((String::new(), "sway".into())));
    }

    #[test]
    fn escapes_are_defused() {
        assert_eq!(printable("\x1b[31mEVIL\x07"), "?[31mEVIL?");
        assert_eq!(printable("Дрова"), "Дрова");
    }

    #[test]
    fn later_folder_wins() {
        let mut l = vec![];
        add(&mut l, Session { id: "a".into(), name: "A".into(), exec: "1".into(), kind: Kind::X11 });
        add(&mut l, Session { id: "a".into(), name: "A".into(), exec: "2".into(), kind: Kind::Wayland });
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].exec, "2");
    }

    #[test]
    fn home_folders() {
        assert_eq!(folder("~/.local/x", Some(Path::new("/home/u"))), Some(PathBuf::from("/home/u/.local/x")));
        assert_eq!(folder("~/.local/x", None), None);
        assert_eq!(folder("/usr/x", None), Some(PathBuf::from("/usr/x")));
    }
}
