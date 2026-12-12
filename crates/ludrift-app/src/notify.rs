//! Ludrift's notifications on the desktop (event `notification.new`, such as Steam's, told as
//! Ludrift's): from Ludrift, with its icon, on the desktop's notification service. Clicking one
//! brings Ludrift's window forward, at the game's page when it's about a game.

use gpui_kit::Window;
use ludrift_core::Notification;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

/// A click on one of Ludrift's notifications.
pub struct Opened {
    /// The game it was about (a store's reference, `steam:268910`).
    pub game: Option<String>,
    /// The desktop's token for bringing the window forward (Wayland), when it gave one.
    pub token: Option<String>,
}

/// One of Ludrift's notifications still on the desktop.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    game: Option<String>,
    group: Option<String>,
    /// How many it stands for (a friend's messages, updated in place).
    count: u32,
}

type ShownMap = Arc<Mutex<HashMap<u32, Shown>>>;

/// How to show `note`: the notification it updates (0: none), how many it then stands for, and its
/// title. A conversation's new message updates the one still shown ("Ana (3 messages)", the newest
/// text): the desktop refuses many similar notifications in a row, and one per message is noise.
fn placement(shown: &HashMap<u32, Shown>, note: &Notification) -> (u32, u32, String) {
    let open = note.group.as_ref().and_then(|g| {
        shown
            .iter()
            .find(|(_, s)| s.group.as_ref() == Some(g))
            .map(|(id, s)| (*id, s.count + 1))
    });
    match open {
        Some((id, count)) => (id, count, format!("{} ({count} messages)", note.title)),
        None => (0, 1, note.title.clone()),
    }
}

const SERVICE: &str = "org.freedesktop.Notifications";
/// Ludrift's desktop entry id, as the window's Wayland app id.
const DESKTOP_ENTRY: &str = "ludrift";
const PATH: &str = "/org/freedesktop/Notifications";

/// Shows each notification sent to `notes`; clicks come back on the receiver it returns. Nothing
/// talks to the desktop until the first notification.
pub fn start(notes: Receiver<Notification>) -> Receiver<Opened> {
    let (clicked, clicks) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("ludrift-notify".into())
        .spawn(move || {
            let mut desktop: Option<Desktop> = None;
            for note in notes {
                if desktop.is_none() {
                    desktop = Desktop::connect(clicked.clone())
                        .map_err(|e| log::warn!("desktop notifications: {e}"))
                        .ok();
                }
                if let Some(d) = &desktop
                    && let Err(e) = d.show(&note)
                {
                    log::warn!("desktop notification: {e}");
                }
            }
        });
    clicks
}

/// The session bus's notification service, and what Ludrift showed on it.
struct Desktop {
    proxy: zbus::blocking::Proxy<'static>,
    /// Shown and not closed yet.
    shown: ShownMap,
    icon: String,
}

impl Desktop {
    fn connect(clicked: Sender<Opened>) -> Result<Desktop, String> {
        let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
        let proxy =
            zbus::blocking::Proxy::new(&conn, SERVICE, PATH, SERVICE).map_err(|e| e.to_string())?;
        let shown: ShownMap = Arc::default();
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(SERVICE)
            .and_then(|r| r.path(PATH))
            .map_err(|e| e.to_string())?
            .build();
        let signals = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None)
            .map_err(|e| e.to_string())?;
        let mine = shown.clone();
        let _ = std::thread::Builder::new()
            .name("ludrift-notify-clicks".into())
            .spawn(move || listen(signals, &mine, &clicked));
        Ok(Desktop {
            proxy,
            shown,
            icon: icon(),
        })
    }

    fn show(&self, note: &Notification) -> Result<(), String> {
        use zbus::zvariant::Value;
        // Ludrift's desktop entry (packaging/linux/ludrift.desktop): the desktop knows the
        // notification is Ludrift's, and its per-app settings apply (Plasma's "Show in Do Not
        // Disturb mode": Ludrift's notifications over a fullscreen game, no other app's)
        let mut hints: HashMap<&str, Value> = HashMap::new();
        hints.insert("desktop-entry", Value::from(DESKTOP_ENTRY));
        // the click on the notification itself ("default"): open Ludrift
        let actions = vec!["default", "Open in Ludrift"];
        let (replaces, count, title) =
            self.shown
                .lock()
                .map(|s| placement(&s, note))
                .unwrap_or((0, 1, note.title.clone()));
        let id: u32 = self
            .proxy
            .call(
                "Notify",
                &(
                    "Ludrift",
                    replaces,
                    self.icon.as_str(),
                    title.as_str(),
                    note.body.as_str(),
                    actions,
                    hints,
                    -1i32,
                ),
            )
            .map_err(|e| e.to_string())?;
        if let Ok(mut s) = self.shown.lock() {
            if replaces != 0 {
                s.remove(&replaces);
            }
            s.insert(
                id,
                Shown {
                    game: note.game.clone(),
                    group: note.group.clone(),
                    count,
                },
            );
        }
        Ok(())
    }
}

/// Follows the notification service's signals: a click on one of Ludrift's (with the token the
/// desktop sends just before it) goes to the window; closed ones are forgotten.
fn listen(
    signals: zbus::blocking::MessageIterator,
    shown: &Mutex<HashMap<u32, Shown>>,
    clicked: &Sender<Opened>,
) {
    let mut tokens: HashMap<u32, String> = HashMap::new();
    for msg in signals.flatten() {
        let header = msg.header();
        let Some(member) = header.member() else {
            continue;
        };
        match member.as_str() {
            "ActivationToken" => {
                if let Ok((id, token)) = msg.body().deserialize::<(u32, String)>() {
                    tokens.insert(id, token);
                }
            }
            "ActionInvoked" => {
                let Ok((id, _action)) = msg.body().deserialize::<(u32, String)>() else {
                    continue;
                };
                let Some(game) = shown
                    .lock()
                    .ok()
                    .and_then(|s| s.get(&id).map(|n| n.game.clone()))
                else {
                    continue;
                };
                let token = tokens.remove(&id);
                if clicked.send(Opened { game, token }).is_err() {
                    return;
                }
            }
            "NotificationClosed" => {
                if let Ok((id, _reason)) = msg.body().deserialize::<(u32, u32)>() {
                    tokens.remove(&id);
                    if let Ok(mut s) = shown.lock() {
                        s.remove(&id);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Ludrift's icon for its notifications: the installed one when the desktop has it, else the
/// brand kit's, kept in Ludrift's cache.
fn icon() -> String {
    let installed = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".into())
        .split(':')
        .map(std::path::PathBuf::from)
        // the user's own data folder (~/.local/share), where Ludrift's lives
        .chain(
            ludrift_core::dirs::data()
                .parent()
                .map(std::path::Path::to_path_buf),
        )
        .any(|d| d.join("icons/hicolor/scalable/apps/ludrift.svg").is_file());
    if installed {
        return "ludrift".into();
    }
    const ICON: &[u8] =
        include_bytes!("../../../branding/kit/icons/hicolor/128x128/apps/ludrift.png");
    let path = ludrift_core::dirs::cache().join("ludrift-icon.png");
    if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(ICON.len() as u64) {
        let _ = std::fs::create_dir_all(ludrift_core::dirs::cache());
        let _ = std::fs::write(&path, ICON);
    }
    format!("file://{}", path.display())
}

/// Brings the window forward. With the desktop's token from the click, a Wayland compositor gives
/// it the focus (xdg-activation); otherwise the window asks for it, and the desktop may only mark
/// it as wanting attention.
pub fn bring_forward(window: &Window, token: Option<&str>) {
    if let Some(token) = token {
        match wayland::activate(window, token) {
            Ok(()) => return,
            Err(e) => log::debug!("activation with the desktop's token: {e}"),
        }
    }
    window.activate_window();
}

/// xdg-activation over the window's own Wayland connection: GPUI asks for a token of its own,
/// which a compositor honours only right after a click in the window; the desktop's token from
/// the click on the notification is the one that brings it forward.
mod wayland {
    use gpui_kit::Window;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use wayland_client::backend::{Backend, ObjectId};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{
        self, XdgActivationV1,
    };

    struct State;

    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut State,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<State>,
        ) {
        }
    }

    impl Dispatch<XdgActivationV1, ()> for State {
        fn event(
            _: &mut State,
            _: &XdgActivationV1,
            _: xdg_activation_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<State>,
        ) {
        }
    }

    pub fn activate(window: &Window, token: &str) -> Result<(), String> {
        let display = window.display_handle().map_err(|e| e.to_string())?;
        let RawDisplayHandle::Wayland(display) = display.as_raw() else {
            return Err("not on Wayland".into());
        };
        let handle = HasWindowHandle::window_handle(window).map_err(|e| e.to_string())?;
        let RawWindowHandle::Wayland(handle) = handle.as_raw() else {
            return Err("not on Wayland".into());
        };
        // SAFETY: GPUI's live wl_display (libwayland), used while the window exists; the backend
        // made from it doesn't own it
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let activation: XdgActivationV1 = globals
            .bind(&queue.handle(), 1..=1, ())
            .map_err(|e| e.to_string())?;
        // SAFETY: the window's live wl_surface proxy, from the same connection
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), handle.surface.as_ptr().cast()) }
                .map_err(|e| format!("{e:?}"))?;
        let surface = WlSurface::from_id(&conn, id).map_err(|e| format!("{e:?}"))?;
        activation.activate(token.to_string(), &surface);
        activation.destroy();
        conn.flush().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_updates_its_notification() {
        let note = |group: Option<&str>| Notification {
            title: "Ana".into(),
            body: "hi".into(),
            game: None,
            group: group.map(str::to_string),
        };
        let mut shown = HashMap::new();
        assert_eq!(
            placement(&shown, &note(Some("steam:chat:1"))),
            (0, 1, "Ana".into())
        );
        shown.insert(
            7,
            Shown {
                game: None,
                group: Some("steam:chat:1".into()),
                count: 2,
            },
        );
        assert_eq!(
            placement(&shown, &note(Some("steam:chat:1"))),
            (7, 3, "Ana (3 messages)".into())
        );
        // another friend, or no conversation: a notification of its own
        assert_eq!(placement(&shown, &note(Some("steam:chat:2"))).0, 0);
        assert_eq!(placement(&shown, &note(None)).0, 0);
    }
}
