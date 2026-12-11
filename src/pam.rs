//! Linux-PAM, the few calls a login needs, behind a safe handle.
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

pub const SUCCESS: c_int = 0;
pub const BUF_ERR: c_int = 5;
pub const AUTH_ERR: c_int = 7;
const PROMPT_ECHO_OFF: c_int = 1;
const PROMPT_ECHO_ON: c_int = 2;
const ITEM_TTY: c_int = 3;
const ESTABLISH_CRED: c_int = 0x2;
const DELETE_CRED: c_int = 0x4;

#[repr(C)]
struct Message {
    style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct Response {
    resp: *mut c_char,
    retcode: c_int,
}

#[repr(C)]
struct Conv {
    conv: extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int,
    appdata: *mut c_void,
}

#[repr(C)]
struct RawHandle {
    _private: [u8; 0],
}

#[link(name = "pam")]
extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const Conv, h: *mut *mut RawHandle) -> c_int;
    fn pam_end(h: *mut RawHandle, status: c_int) -> c_int;
    fn pam_set_item(h: *mut RawHandle, item: c_int, value: *const c_void) -> c_int;
    fn pam_authenticate(h: *mut RawHandle, flags: c_int) -> c_int;
    fn pam_acct_mgmt(h: *mut RawHandle, flags: c_int) -> c_int;
    fn pam_setcred(h: *mut RawHandle, flags: c_int) -> c_int;
    fn pam_open_session(h: *mut RawHandle, flags: c_int) -> c_int;
    fn pam_close_session(h: *mut RawHandle, flags: c_int) -> c_int;
    fn pam_putenv(h: *mut RawHandle, nv: *const c_char) -> c_int;
    fn pam_getenvlist(h: *mut RawHandle) -> *mut *mut c_char;
    fn pam_strerror(h: *mut RawHandle, err: c_int) -> *const c_char;
}

/// PAM asks its questions through this; every question gets the password. The answers must be
/// malloc'd: PAM frees them.
extern "C" fn answer(n: c_int, msg: *mut *const Message, resp: *mut *mut Response, data: *mut c_void) -> c_int {
    if n <= 0 || msg.is_null() || resp.is_null() || data.is_null() {
        return BUF_ERR;
    }
    let n = n as usize;
    let out = unsafe { libc::calloc(n, std::mem::size_of::<Response>()) } as *mut Response;
    if out.is_null() {
        return BUF_ERR;
    }
    let password = data as *const c_char;
    for i in 0..n {
        let m = unsafe { *msg.add(i) };
        if m.is_null() {
            continue;
        }
        let style = unsafe { (*m).style };
        if style == PROMPT_ECHO_OFF || style == PROMPT_ECHO_ON {
            unsafe { (*out.add(i)).resp = libc::strdup(password) };
        }
    }
    unsafe { *resp = out };
    SUCCESS
}

/// An error code with PAM's own words for it.
#[derive(Debug)]
pub struct Error {
    pub code: c_int,
    pub text: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// A PAM transaction for one user. Ends (pam_end) when dropped.
pub struct Pam {
    h: *mut RawHandle,
    // both must stay put while PAM holds pointers to them
    _conv: Box<Conv>,
    password: Box<CString>,
    status: c_int,
}

impl Pam {
    pub fn start(service: &str, user: &str, password: &[u8]) -> Result<Pam, Error> {
        let bad = |t: &str| Error { code: BUF_ERR, text: t.into() };
        let service = CString::new(service).map_err(|_| bad("bad service name"))?;
        let user = CString::new(user).map_err(|_| bad("bad user name"))?;
        let password = Box::new(CString::new(password).map_err(|_| bad("bad password"))?);
        let conv = Box::new(Conv { conv: answer, appdata: password.as_ptr() as *mut c_void });
        let mut h = std::ptr::null_mut();
        let r = unsafe { pam_start(service.as_ptr(), user.as_ptr(), &*conv, &mut h) };
        if r != SUCCESS || h.is_null() {
            return Err(Error { code: r, text: format!("pam_start failed ({r})") });
        }
        Ok(Pam { h, _conv: conv, password, status: SUCCESS })
    }

    fn check(&mut self, r: c_int) -> Result<(), Error> {
        self.status = r;
        if r == SUCCESS {
            return Ok(());
        }
        let p = unsafe { pam_strerror(self.h, r) };
        let text = if p.is_null() { format!("error {r}") } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
        Err(Error { code: r, text })
    }

    pub fn set_tty(&mut self, tty: &str) -> Result<(), Error> {
        let t = CString::new(tty).unwrap_or_default();
        let r = unsafe { pam_set_item(self.h, ITEM_TTY, t.as_ptr().cast()) };
        self.check(r)
    }

    pub fn authenticate(&mut self) -> Result<(), Error> {
        let r = unsafe { pam_authenticate(self.h, 0) };
        self.check(r)
    }

    pub fn account(&mut self) -> Result<(), Error> {
        let r = unsafe { pam_acct_mgmt(self.h, 0) };
        self.check(r)
    }

    /// The password is not needed after authentication: overwrite it.
    pub fn forget_password(&mut self) {
        let bytes = self.password.as_bytes().len();
        let p = self.password.as_ptr() as *mut u8;
        crate::sys::wipe(unsafe { std::slice::from_raw_parts_mut(p, bytes) });
    }

    pub fn putenv(&mut self, key: &str, value: &str) {
        if let Ok(kv) = CString::new(format!("{key}={value}")) {
            unsafe { pam_putenv(self.h, kv.as_ptr()) };
        }
    }

    /// Credentials, then the session. Undone in that order's reverse by `close`.
    pub fn open(&mut self) -> Result<(), Error> {
        let r = unsafe { pam_setcred(self.h, ESTABLISH_CRED) };
        self.check(r)?;
        let r = unsafe { pam_open_session(self.h, 0) };
        if let Err(e) = self.check(r) {
            unsafe { pam_setcred(self.h, DELETE_CRED) };
            return Err(e);
        }
        Ok(())
    }

    pub fn close(&mut self) {
        unsafe {
            pam_close_session(self.h, 0);
            pam_setcred(self.h, DELETE_CRED);
        }
        self.status = SUCCESS;
    }

    /// The environment PAM set up ("KEY=value"), e.g. XDG_RUNTIME_DIR from elogind.
    pub fn env(&self) -> Vec<String> {
        let list = unsafe { pam_getenvlist(self.h) };
        let mut out = vec![];
        if list.is_null() {
            return out;
        }
        let mut i = 0;
        loop {
            let p = unsafe { *list.add(i) };
            if p.is_null() {
                break;
            }
            out.push(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned());
            unsafe { libc::free(p.cast()) };
            i += 1;
        }
        unsafe { libc::free(list.cast()) };
        out
    }
}

impl Drop for Pam {
    fn drop(&mut self) {
        self.forget_password();
        unsafe { pam_end(self.h, self.status) };
    }
}
