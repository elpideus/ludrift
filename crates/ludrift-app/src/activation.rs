//! Bringing Ludrift's window forward with the desktop's activation token (a click on Ludrift's tray
//! icon brings one). On Wayland a window comes forward only with such a token; GPUI asks for one of
//! its own, which the compositor honours only right after a click inside Ludrift, so the desktop's
//! token goes to the compositor here (xdg-activation over the window's own Wayland connection).

use gpui_kit::Window;

/// Brings the window forward: with the desktop's `token` when there is one, else as GPUI asks.
pub fn bring_forward(window: &Window, token: Option<&str>) {
    if let Some(token) = token {
        match wayland::activate(window, token) {
            Ok(()) => return,
            Err(e) => log::debug!("activation with the desktop's token: {e}"),
        }
    }
    window.activate_window();
}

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
