//! What ludrift-run has to tell the user, as Ludrift's own notifications (its toasts and Alerts),
//! never the desktop's.

use ludrift_core::{Notification, playing};

/// Under Ludrift's Steam, whose home and network are its own.
fn in_steam() -> bool {
    std::env::var_os("LUDRIFT_REAL_HOME").is_some()
}

/// Shows it in Ludrift. Outside Steam, Ludrift starts windowless for it when it isn't running.
pub fn tell(title: &str, text: &str) {
    let n = Notification {
        title: title.into(),
        body: text.into(),
        ..Default::default()
    };
    ludrift_ipc::tell(&n, !in_steam());
}

/// The game can't start, and why. The play session that started it tells the user, from this line
/// in its log; Steam's games aren't under one that reads it.
pub fn cant_start(title: &str, text: &str) {
    eprintln!("ludrift-run: can't start: {title}: {text}");
    if in_steam() || std::env::var_os(playing::ENV).is_none() {
        tell(title, text);
    }
}
