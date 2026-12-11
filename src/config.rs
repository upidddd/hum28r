//! ```text
//!           .d#b.    .d#b.
//!   _.d#b,  d######._######b
//! `#######b################,
//!      ]##d################b
//!      ]####################b
//!       `################# `#   ##  ##                  d##b   d##b
//!        `#####""""""#####  `   ##  ##                 '   ## ##  ##
//!         ####[      ####,      ###### ##  ## #######b   d#P   >##<
//!         `#[##      ]#"#[      ##  ## ##  ## ## ## ## d#P    ##  ##
//!          ' ##      #' #'      ##  ## `##### ## ## ## ######  `##'
//! ```
//!
//! Camel: Twemoji 1f42b (https://github.com/jdecked/twemoji), CC-BY 4.0,
//! redrawn as ASCII art.
//!
//! hum28r config. Change what you like, then: make && make install

/// Where login screen sessions come from. Every *.desktop file in these folders is one session;
/// the file name is its id. Folders that start with "~/" are inside the home of the user being
/// logged in. When two folders have the same file, the later one wins.
pub const X11_DIRS: &[&str] = &["/usr/share/xsessions", "/usr/local/share/xsessions", "~/.local/share/xsessions"];
pub const WAYLAND_DIRS: &[&str] = &["/usr/share/wayland-sessions", "/usr/local/share/wayland-sessions", "~/.local/share/wayland-sessions"];

/// Extra session that just opens the user's login shell. "" to drop it.
pub const SHELL_SESSION: &str = "shell";

/// Last session of each user, inside their home. Written by hum28r-session, read by the login
/// screen to preselect it.
pub const LAST_SESSION: &str = ".local/state/hum28r/last";

/// Where graphical sessions write their output, inside the home.
pub const SESSION_LOG: &str = ".cache/hum28r.log";

/// PAM service: /etc/pam.d/hum28r if it exists, else this one.
pub const PAM_FALLBACK: &str = "login";

/// PATH for the session, unless PAM (e.g. /etc/environment) sets one.
pub const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";
