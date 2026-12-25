//! What Wayland compositors tell about their screens: every one its modes and names (`wl_output`);
//! KDE and those that speak wlroots' protocol also what they can do.

use super::{More, Screen, hz};
use wayland_client::backend::ObjectId;
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, event_created_child};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_head_v1::{self as wlr_head, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self as wlr_manager, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self as wlr_mode, ZwlrOutputModeV1},
};

/// KDE's protocol, made from its file: no crate has it in the shape Plasma 6 speaks now.
#[allow(
    dead_code,
    missing_docs,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    unused_imports,
    unused_unsafe,
    unused_variables,
    clippy::all
)]
mod kde {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("./protocols/kde-output-device-v2.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("./protocols/kde-output-device-v2.xml");
}
use kde::kde_output_device_mode_v2::{self as kde_mode, KdeOutputDeviceModeV2};
use kde::kde_output_device_registry_v2::{self as kde_registry, KdeOutputDeviceRegistryV2};
use kde::kde_output_device_v2::{self as kde_device, KdeOutputDeviceV2};

/// The version of KDE's protocol in our file. Below 21, a screen is a global of its own; from 21 on,
/// a registry lists them.
const KDE: u32 = 26;
const KDE_REGISTRY_FROM: u32 = 21;

#[derive(Default)]
struct Output {
    name: String,
    description: String,
    width: i32,
    height: i32,
    refresh_mhz: i32,
}

#[derive(Default)]
struct State {
    outputs: Vec<Output>,
    /// Ask what the screens can do too.
    more: bool,
    told: Vec<(ObjectId, More)>,
    /// Which screen a mode is of, and what it is: width, height, thousandths of a Hz.
    modes: Vec<(ObjectId, ObjectId, (i32, i32, i32))>,
}

impl State {
    fn screen(&mut self, id: ObjectId) -> &mut More {
        let at = self.told.iter().position(|(i, _)| *i == id);
        let at = at.unwrap_or_else(|| {
            self.told.push((id, More::default()));
            self.told.len() - 1
        });
        &mut self.told[at].1
    }

    fn mode(&mut self, id: &ObjectId) -> Option<&mut (i32, i32, i32)> {
        let mode = self.modes.iter_mut().find(|(i, _, _)| i == id)?;
        Some(&mut mode.2)
    }
}

/// The screens that are on; with `more`, also what their desktop tells of them, by their names.
pub fn ask(more: bool) -> Option<(Vec<Screen>, Vec<More>)> {
    let conn = Connection::connect_to_env().ok()?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = State {
        more,
        ..Default::default()
    };
    queue.roundtrip(&mut state).ok()?; // the globals: binds the outputs
    queue.roundtrip(&mut state).ok()?; // the outputs' modes and names
    if more {
        queue.roundtrip(&mut state).ok()?; // those of the screens a registry listed
    }
    let screens = state
        .outputs
        .into_iter()
        .filter(|o| o.width > 0 && o.height > 0)
        .map(|o| Screen {
            name: o.name,
            description: o.description,
            width: o.width as u32,
            height: o.height as u32,
            refresh: hz(o.refresh_mhz),
            ..Default::default()
        })
        .collect();
    for (_, of, mode) in state.modes {
        if let Some((_, screen)) = state.told.iter_mut().find(|(id, _)| *id == of) {
            screen.modes.push(mode);
        }
    }
    Some((screens, state.told.into_iter().map(|(_, m)| m).collect()))
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_output" => {
                let index = state.outputs.len();
                registry.bind::<wl_output::WlOutput, _, _>(name, version.min(4), qh, index);
                state.outputs.push(Output::default());
            }
            "kde_output_device_registry_v2" if state.more && version >= KDE_REGISTRY_FROM => {
                registry.bind::<KdeOutputDeviceRegistryV2, _, _>(name, version.min(KDE), qh, ());
            }
            "kde_output_device_v2" if state.more => {
                registry.bind::<KdeOutputDeviceV2, _, _>(name, version.min(KDE), qh, ());
            }
            "zwlr_output_manager_v1" if state.more => {
                registry.bind::<ZwlrOutputManagerV1, _, _>(name, version.min(4), qh, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(out) = state.outputs.get_mut(*index) else {
            return;
        };
        match event {
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                refresh,
            } if flags.contains(wl_output::Mode::Current) => {
                out.width = width;
                out.height = height;
                out.refresh_mhz = refresh;
            }
            wl_output::Event::Name { name } => out.name = name,
            wl_output::Event::Description { description } => out.description = description,
            _ => {}
        }
    }
}

impl Dispatch<KdeOutputDeviceRegistryV2, ()> for State {
    fn event(
        _: &mut Self,
        _: &KdeOutputDeviceRegistryV2,
        _: kde_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(State, KdeOutputDeviceRegistryV2, [
        kde_registry::EVT_OUTPUT_OPCODE => (KdeOutputDeviceV2, ()),
    ]);
}

impl Dispatch<KdeOutputDeviceV2, ()> for State {
    fn event(
        state: &mut Self,
        device: &KdeOutputDeviceV2,
        event: kde_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use kde_device::{Capability, Event, VrrPolicy};
        match event {
            Event::Name { name } => state.screen(device.id()).name = name,
            Event::Mode { mode } => state.modes.push((mode.id(), device.id(), (0, 0, 0))),
            Event::Capabilities { flags } => {
                // (capabilities newer than our file come as a number, the ones we know still in it)
                let bits = match flags {
                    WEnum::Value(known) => known.bits(),
                    WEnum::Unknown(bits) => bits,
                };
                let has = |c: Capability| Some(bits & c.bits() != 0);
                let screen = state.screen(device.id());
                screen.vrr = has(Capability::Vrr);
                screen.hdr = has(Capability::HighDynamicRange);
            }
            Event::VrrPolicy { vrr_policy } => {
                state.screen(device.id()).vrr_on = match vrr_policy {
                    WEnum::Value(VrrPolicy::Never) => Some(false),
                    // automatic: for what fills the screen
                    WEnum::Value(VrrPolicy::Always | VrrPolicy::Automatic) => Some(true),
                    _ => None,
                };
            }
            Event::HighDynamicRange { hdr_enabled } => {
                state.screen(device.id()).hdr_on = Some(hdr_enabled != 0);
            }
            _ => {}
        }
    }

    event_created_child!(State, KdeOutputDeviceV2, [
        kde_device::EVT_MODE_OPCODE => (KdeOutputDeviceModeV2, ()),
    ]);
}

impl Dispatch<KdeOutputDeviceModeV2, ()> for State {
    fn event(
        state: &mut Self,
        mode: &KdeOutputDeviceModeV2,
        event: kde_mode::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(known) = state.mode(&mode.id()) else {
            return;
        };
        match event {
            kde_mode::Event::Size { width, height } => (known.0, known.1) = (width, height),
            kde_mode::Event::Refresh { refresh } => known.2 = refresh,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputManagerV1,
        _: wlr_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(State, ZwlrOutputManagerV1, [
        wlr_manager::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    fn event(
        state: &mut Self,
        head: &ZwlrOutputHeadV1,
        event: wlr_head::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wlr_head::{AdaptiveSyncState, Event};
        match event {
            Event::Name { name } => state.screen(head.id()).name = name,
            Event::Mode { mode } => state.modes.push((mode.id(), head.id(), (0, 0, 0))),
            Event::AdaptiveSync { state: now } => {
                state.screen(head.id()).vrr_on = match now {
                    WEnum::Value(now) => Some(now == AdaptiveSyncState::Enabled),
                    WEnum::Unknown(_) => None,
                };
            }
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputHeadV1, [
        wlr_head::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(
        state: &mut Self,
        mode: &ZwlrOutputModeV1,
        event: wlr_mode::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(known) = state.mode(&mode.id()) else {
            return;
        };
        match event {
            wlr_mode::Event::Size { width, height } => (known.0, known.1) = (width, height),
            wlr_mode::Event::Refresh { refresh } => known.2 = refresh,
            _ => {}
        }
    }
}
