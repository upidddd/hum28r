//! The few libc calls std has no word for, wrapped so the programs stay free of `unsafe`.
use std::ffi::{CStr, CString, OsStr};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub fn cstring(s: impl AsRef<OsStr>) -> io::Result<CString> {
    CString::new(s.as_ref().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a NUL byte in a name"))
}

fn check(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

// ---------------------------------------------------------------- users
/// An entry of /etc/passwd, copied out of libc's buffers.
#[derive(Clone, Debug)]
pub struct User {
    pub name: String,
    pub uid: libc::uid_t,
    pub gid: libc::gid_t,
    pub home: PathBuf,
    pub shell: String,
}

/// Look a user up by name (getpwnam_r: safe to call from anywhere).
pub fn user(name: &str) -> Option<User> {
    let cname = cstring(name).ok()?;
    let mut buf = vec![0u8; 16384];
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut out: *mut libc::passwd = std::ptr::null_mut();
    let r = unsafe { libc::getpwnam_r(cname.as_ptr(), &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut out) };
    if r != 0 || out.is_null() {
        return None;
    }
    let text = |p: *const libc::c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    Some(User { name: text(pw.pw_name), uid: pw.pw_uid, gid: pw.pw_gid, home: PathBuf::from(text(pw.pw_dir)), shell: text(pw.pw_shell) })
}

/// Become this user for good: supplementary groups, group, then user.
pub fn become_user(u: &User) -> io::Result<()> {
    let name = cstring(&u.name)?;
    unsafe {
        check(libc::initgroups(name.as_ptr(), u.gid as _))?;
        check(libc::setgid(u.gid))?;
        check(libc::setuid(u.uid))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- terminals
/// The name of the terminal on a descriptor, without "/dev/": "tty2", "pts/3".
pub fn tty_name(fd: libc::c_int) -> Option<String> {
    let mut buf = [0 as libc::c_char; 256];
    if unsafe { libc::ttyname_r(fd, buf.as_mut_ptr(), buf.len()) } != 0 {
        return None;
    }
    let name = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    Some(name.strip_prefix("/dev/").unwrap_or(&name).to_string())
}

/// The virtual console number of a terminal name: tty2 is 2; ttyS0 and pts/1 are None.
pub fn vt_number(tty: &str) -> Option<u32> {
    let n = tty.strip_prefix("tty")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
}

pub fn is_tty(fd: libc::c_int) -> bool {
    unsafe { libc::isatty(fd) == 1 }
}

pub fn get_termios(fd: libc::c_int) -> io::Result<libc::termios> {
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    check(unsafe { libc::tcgetattr(fd, &mut t) })?;
    Ok(t)
}

pub fn set_termios(fd: libc::c_int, t: &libc::termios) -> io::Result<()> {
    check(unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, t) }).map(|_| ())
}

/// Rows and columns of the terminal on stdout (24 by 80 when it won't say).
pub fn window_size() -> (u16, u16) {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) };
    (if ws.ws_row > 0 { ws.ws_row } else { 24 }, if ws.ws_col > 0 { ws.ws_col } else { 80 })
}

/// Open a terminal and make it our controlling terminal (we must be a session leader).
pub fn take_tty(path: &Path) -> io::Result<libc::c_int> {
    let c = cstring(path)?;
    let fd = check(unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) })?;
    if !is_tty(fd) {
        unsafe { libc::close(fd) };
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a terminal"));
    }
    if let Err(e) = check(unsafe { libc::ioctl(fd, libc::TIOCSCTTY, 1) }) {
        unsafe { libc::close(fd) };
        return Err(e);
    }
    Ok(fd)
}

pub fn chown_fd(fd: libc::c_int, uid: libc::uid_t, gid: Option<libc::gid_t>, mode: libc::mode_t) -> io::Result<()> {
    unsafe {
        check(libc::fchown(fd, uid, gid.unwrap_or(libc::gid_t::MAX)))?;
        check(libc::fchmod(fd, mode))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- files
/// Open a file for reading, but only if it is a plain file. Some of the files we read are in a
/// user's home and we are root: a FIFO there would hang the login screen forever.
pub fn open_regular(path: &Path) -> Option<File> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    f.metadata().ok()?.is_file().then_some(f)
}

/// Overwrite a secret before the memory is let go (the compiler may not drop these writes).
pub fn wipe(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vt_numbers() {
        assert_eq!(vt_number("tty2"), Some(2));
        assert_eq!(vt_number("tty12"), Some(12));
        assert_eq!(vt_number("ttyS0"), None);
        assert_eq!(vt_number("pts/1"), None);
        assert_eq!(vt_number("tty"), None);
    }

    #[test]
    fn root_exists() {
        let r = user("root").expect("root in /etc/passwd");
        assert_eq!(r.uid, 0);
    }

    #[test]
    fn wipe_zeroes() {
        let mut s = *b"secret";
        wipe(&mut s);
        assert_eq!(s, [0; 6]);
    }
}
