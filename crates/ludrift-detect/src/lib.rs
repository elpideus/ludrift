//! Hardware and system detection: what Ludrift (and an AI helping you) needs to know about the PC.
//!
//! Everything is read from files the kernel and the desktop already provide (`/proc`, `/sys`,
//! `/etc/os-release`, environment variables), so it's fast and needs no extra tools. Later this
//! crate also scans game folders for smart filtering (DLSS/XeSS/FSR files, DirectX version, engine,
//! anti-cheat).

use ludrift_core::{Module, ModuleInfo, NoInput, Registrar, Safety, action};
use serde::Serialize;
use std::fs;
use std::path::Path;

/// The detection module.
pub struct DetectModule;

impl Module for DetectModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "system",
            name: "System",
            summary: "What this PC is: system, desktop, CPU, memory and graphics cards.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "system.info",
            "Shows the system, desktop session, CPU, memory and graphics cards with their drivers.",
            Safety::Reads,
            |_, _: NoInput| Ok(system_info()),
        ));
        r.action(action(
            "system.check",
            "Checks what games need from the system: 32-bit graphics drivers, controller rules, umu-launcher, Steam.",
            Safety::Reads,
            |_, _: NoInput| Ok(check(Path::new("/"))),
        ));
    }
}

/// One thing games need from the system.
#[derive(Debug, Serialize)]
pub struct Check {
    pub check: &'static str,
    pub ok: bool,
    /// What to do when it isn't.
    pub fix: Option<&'static str>,
}

/// Checks the system under `root` (`/`, or a test folder).
pub fn check(root: &Path) -> Vec<Check> {
    let any = |paths: &[&str]| {
        paths
            .iter()
            .any(|p| root.join(p.trim_start_matches('/')).exists())
    };
    let gpus = system_info().gpus;
    let vendor = |v: &str| gpus.iter().any(|g| g.vendor == v);
    // the 32-bit Vulkan driver of each card in the PC (32-bit games and many launchers need it)
    let mut drivers: Vec<bool> = Vec::new();
    if vendor("NVIDIA") {
        drivers.push(any(&["/usr/lib32/libGLX_nvidia.so.0"]));
    }
    if vendor("AMD") {
        drivers.push(any(&["/usr/lib32/libvulkan_radeon.so"]));
    }
    if vendor("Intel") {
        drivers.push(any(&["/usr/lib32/libvulkan_intel.so"]));
    }
    let on_path = |name: &str| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(name).is_file()))
    };
    vec![
        Check {
            check: "32-bit Vulkan loader",
            ok: any(&["/usr/lib32/libvulkan.so.1"]),
            fix: Some("Install the 32-bit Vulkan loader (lib32-vulkan-icd-loader)."),
        },
        Check {
            check: "32-bit graphics driver",
            ok: !drivers.is_empty() && drivers.iter().all(|d| *d),
            fix: Some("Install the 32-bit driver of each graphics card (lib32-nvidia-utils, lib32-vulkan-radeon, lib32-vulkan-intel)."),
        },
        Check {
            check: "Controller rules",
            ok: any(&[
                "/usr/lib/udev/rules.d/60-steam-input.rules",
                "/etc/udev/rules.d/60-steam-input.rules",
            ]),
            fix: Some("Install Steam's udev rules (steam-devices, or the steam package)."),
        },
        Check {
            check: "umu-launcher",
            ok: on_path("umu-run"),
            fix: Some("Install umu-launcher. It starts Windows games outside Steam."),
        },
        Check {
            check: "Steam",
            ok: on_path("steam"),
            fix: Some("Install Steam, or let Ludrift manage one (setup)."),
        },
    ]
    .into_iter()
    .map(|c| Check {
        fix: if c.ok { None } else { c.fix },
        ..c
    })
    .collect()
}

/// A summary of the PC.
#[derive(Debug, Serialize)]
pub struct SystemInfo {
    /// the distribution's name, from /etc/os-release
    pub system: Option<String>,
    pub kernel: Option<String>,
    /// KDE, GNOME, Hyprland… (XDG_CURRENT_DESKTOP)
    pub desktop: Option<String>,
    /// wayland, x11 or tty (XDG_SESSION_TYPE)
    pub session: Option<String>,
    pub cpu: Option<String>,
    pub cpu_threads: usize,
    pub memory_gib: Option<f64>,
    pub gpus: Vec<Gpu>,
}

/// A graphics card, as the kernel sees it.
#[derive(Debug, Serialize)]
pub struct Gpu {
    /// NVIDIA, AMD, Intel, or the PCI vendor id when unknown
    pub vendor: String,
    /// the PCI device id, for example 0x2684
    pub device_id: String,
    /// the kernel driver: nvidia, amdgpu, i915, xe, nouveau…
    pub driver: Option<String>,
    /// the DRM card: card0, card1…
    pub card: String,
}

/// Reads the summary of the PC.
pub fn system_info() -> SystemInfo {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    SystemInfo {
        system: os_release_name(),
        kernel: read_trim("/proc/sys/kernel/osrelease"),
        desktop: var("XDG_CURRENT_DESKTOP"),
        session: var("XDG_SESSION_TYPE"),
        cpu: cpu_model(),
        cpu_threads: std::thread::available_parallelism().map_or(0, |n| n.get()),
        memory_gib: memory_gib(),
        gpus: gpus(Path::new("/sys/class/drm")),
    }
}

fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn os_release_name() -> Option<String> {
    let text = fs::read_to_string("/etc/os-release").ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches('"').to_string())
}

fn cpu_model() -> Option<String> {
    let text = fs::read_to_string("/proc/cpuinfo").ok()?;
    text.lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
}

fn memory_gib() -> Option<f64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let kib: f64 = text
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some((kib / 1024.0 / 1024.0 * 10.0).round() / 10.0)
}

/// The graphics cards under /sys/class/drm (card0, card1…; not their outputs like card0-DP-1).
fn gpus(drm: &Path) -> Vec<Gpu> {
    let Ok(entries) = fs::read_dir(drm) else {
        return Vec::new();
    };
    let mut cards: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            n.strip_prefix("card")
                .is_some_and(|r| r.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    cards.sort();
    cards
        .into_iter()
        .filter_map(|card| {
            let dev = drm.join(&card).join("device");
            let vendor_id = read_trim(dev.join("vendor"))?;
            let driver = fs::read_link(dev.join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            Some(Gpu {
                vendor: vendor_name(&vendor_id),
                device_id: read_trim(dev.join("device")).unwrap_or_default(),
                driver,
                card,
            })
        })
        .collect()
}

fn vendor_name(id: &str) -> String {
    match id {
        "0x10de" => "NVIDIA".into(),
        "0x1002" => "AMD".into(),
        "0x8086" => "Intel".into(),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors() {
        assert_eq!(vendor_name("0x10de"), "NVIDIA");
        assert_eq!(vendor_name("0x1234"), "0x1234");
    }

    #[test]
    fn reads_without_panicking() {
        let info = system_info();
        assert!(info.cpu_threads > 0);
    }
}
