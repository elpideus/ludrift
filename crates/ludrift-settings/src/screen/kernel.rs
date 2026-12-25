//! What the kernel knows of a screen, whatever the desktop: the `vrr_capable` property of its
//! connector, which every driver sets from what the screen says and what the card can do. It isn't in
//! /sys, so the card is asked as `modetest` does. That only reads: no rights over the screen are taken.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;

/// drm_mode.h's `drm_mode_obj_get_properties`.
#[repr(C)]
#[derive(Default)]
struct Properties {
    ids: u64,
    values: u64,
    count: u32,
    object: u32,
    kind: u32,
}

/// drm_mode.h's `drm_mode_get_property`.
#[repr(C)]
#[derive(Default)]
struct Property {
    values: u64,
    enums: u64,
    id: u32,
    flags: u32,
    name: [u8; 32],
    count_values: u32,
    count_enums: u32,
}

const CONNECTOR: u32 = 0xc0c0_c0c0;

/// `DRM_IOWR(number, T)`: both ways, the size of its struct, DRM's letter.
const fn request<T>(number: u64) -> u64 {
    (3 << 30) | ((std::mem::size_of::<T>() as u64) << 16) | ((b'd' as u64) << 8) | number
}

/// Asks the card. False: refused.
fn ask<T>(card: &File, number: u64, with: &mut T) -> bool {
    // SAFETY: `with` is the struct the request's number and size are of, and what its pointers point
    // to is as long as its counts say (see the callers)
    unsafe { libc::ioctl(card.as_raw_fd(), request::<T>(number) as _, with as *mut T) == 0 }
}

/// Whether the screen on a connector ("DP-2") can vary its refresh rate; None: the kernel doesn't say.
pub fn vrr_capable(connector: &str) -> Option<bool> {
    let (card, id) = connector_of(Path::new("/sys/class/drm"), connector)?;
    let card = File::open(Path::new("/dev/dri").join(card)).ok()?;
    let mut ask_for = Properties {
        object: id,
        kind: CONNECTOR,
        ..Default::default()
    };
    // how many there are, then as many
    if !ask(&card, 0xb9, &mut ask_for) {
        return None;
    }
    let mut ids = vec![0u32; ask_for.count as usize];
    let mut values = vec![0u64; ask_for.count as usize];
    ask_for.ids = ids.as_mut_ptr() as u64;
    ask_for.values = values.as_mut_ptr() as u64;
    if !ask(&card, 0xb9, &mut ask_for) {
        return None;
    }
    ids.iter().zip(values).find_map(|(id, value)| {
        let mut property = Property {
            id: *id,
            ..Default::default()
        };
        let named = ask(&card, 0xaa, &mut property) && property.name.starts_with(b"vrr_capable\0");
        named.then_some(value != 0)
    })
}

/// The card a connector is on (`card1`) and the connector's number there.
fn connector_of(drm: &Path, connector: &str) -> Option<(String, u32)> {
    std::fs::read_dir(drm).ok()?.flatten().find_map(|e| {
        let name = e.file_name().to_string_lossy().to_string();
        let (card, of) = name.split_once('-')?;
        if of != connector {
            return None;
        }
        let id = std::fs::read_to_string(e.path().join("connector_id")).ok()?;
        Some((card.to_string(), id.trim().parse().ok()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_structs_are_the_kernels() {
        assert_eq!(request::<Properties>(0xb9), 0xc020_64b9);
        assert_eq!(request::<Property>(0xaa), 0xc040_64aa);
    }

    #[test]
    fn a_connector_is_found_on_its_card() {
        let d = tempfile::tempdir().unwrap();
        for (name, id) in [("card0-DP-1", "101\n"), ("card1-HDMI-A-1", "786\n")] {
            std::fs::create_dir_all(d.path().join(name)).unwrap();
            std::fs::write(d.path().join(name).join("connector_id"), id).unwrap();
        }
        std::fs::create_dir_all(d.path().join("card1")).unwrap();
        assert_eq!(
            connector_of(d.path(), "HDMI-A-1"),
            Some(("card1".into(), 786))
        );
        assert_eq!(connector_of(d.path(), "DP-2"), None);
    }
}
