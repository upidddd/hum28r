<img alt="hum28r" src="assets/hum28r.svg" width="360">

```text
hum28r is a console login for Linux, written in Rust. It is hum28
(https://github.com/upidddd/hum28) done again, same design, same
behaviour, no C.

It asks for a user name, a password and a session in the middle of
the screen, checks them with PAM and starts the session: X11, Wayland
or a plain shell.


how it fits together

    hum28r-tty tty2 hum28r hum28r-login hum28r-session

    hum28r-tty       gets the terminal ready
    hum28r           the login screen
    hum28r-login     checks the password, opens the PAM session
    hum28r-session   starts the session as the user

Each program does its part and runs the next one. The only crate is
libc; PAM is called directly.


install

    Needs stable Rust, make and the PAM headers (libpam0g-dev on Debian
    and Devuan). X11 sessions also need startx (xinit).

    make
    sudo make install
    sudo make service TTY=tty2

Works with runit, OpenRC, sysvinit, dinit and s6. Not with systemd.
More in INSTALL. Settings are in src/config.rs.


bugs

    https://github.com/upidddd/hum28r/issues
```
