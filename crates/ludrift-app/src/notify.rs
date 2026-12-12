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

const SERVICE: &str = "org.freedesktop.Notifications";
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
    /// Shown and not closed yet: the game each one is about.
    shown: Arc<Mutex<HashMap<u32, Option<String>>>>,
    icon: String,
}

impl Desktop {
    fn connect(clicked: Sender<Opened>) -> Result<Desktop, String> {
        let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
        let proxy =
            zbus::blocking::Proxy::new(&conn, SERVICE, PATH, SERVICE).map_err(|e| e.to_string())?;
        let shown: Arc<Mutex<HashMap<u32, Option<String>>>> = Arc::default();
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
        let hints: HashMap<&str, Value> = HashMap::new();
        // the click on the notification itself ("default"): open Ludrift
        let actions = vec!["default", "Open in Ludrift"];
        let id: u32 = self
            .proxy
            .call(
                "Notify",
                &(
                    "Ludrift",
                    0u32,
                    self.icon.as_str(),
                    note.title.as_str(),
                    note.body.as_str(),
                    actions,
                    hints,
                    -1i32,
                ),
            )
            .map_err(|e| e.to_string())?;
        if let Ok(mut s) = self.shown.lock() {
            s.insert(id, note.game.clone());
        }
        Ok(())
    }
}

/// Follows the notification service's signals: a click on one of Ludrift's (with the token the
/// desktop sends just before it) goes to the window; closed ones are forgotten.
fn listen(
    signals: zbus::blocking::MessageIterator,
    shown: &Mutex<HashMap<u32, Option<String>>>,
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
                let Some(game) = shown.lock().ok().and_then(|s| s.get(&id).cloned()) else {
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
