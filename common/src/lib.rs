//! Code shared by `iwdtray` and `iwdtray-gui`. It depends only on `gio`, so the
//! tray can use it without loading GTK.

/// Like `eprintln!`, with the local time first, so a log can be lined up
/// with iwd's and the kernel's.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("{} {}", $crate::local_time(), format_args!($($arg)*))
    };
}

pub mod config;
pub mod iwd;

/// The local time as `HH:MM:SS`, for `log!`; empty if GLib can't tell it.
#[doc(hidden)]
#[must_use]
pub fn local_time() -> String {
    gio::glib::DateTime::now_local()
        .and_then(|t| t.format("%T"))
        .map(|t| t.to_string())
        .unwrap_or_default()
}
