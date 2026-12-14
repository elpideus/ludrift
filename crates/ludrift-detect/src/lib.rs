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
            "Checks what games need from the system that only root can install: 32-bit graphics drivers, controller rules, Python 3.",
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

/// Checks the system under `root` (`/`, or a test folder): only what needs root to install. Ludrift
/// fetches everything else itself (umu-launcher, Proton, legendary…), so it's never listed here.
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
            check: "aria2",
            ok: on_path("aria2c"),
            fix: Some("Install aria2. Ludrift downloads links and torrents with it."),
        },
        Check {
            check: "Python 3",
            ok: on_path("python3"),
            fix: Some("Install Python 3. Ludrift's umu-launcher runs on it."),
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
    /// its name: from the NVIDIA driver, else the system's PCI name list ("GeForce RTX 3060",
    /// "Radeon RX 6700/6700 XT/6750 XT")
    pub name: Option<String>,
    /// its own video memory in MiB (none for integrated graphics)
    pub vram_mib: Option<u64>,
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
    let ids = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
        .iter()
        .find_map(|p| fs::read_to_string(p).ok())
        .unwrap_or_default();
    let mut list: Vec<(Gpu, Option<String>)> = cards
        .into_iter()
        .filter_map(|card| {
            let dev = drm.join(&card).join("device");
            let vendor_id = read_trim(dev.join("vendor"))?;
            let device_id = read_trim(dev.join("device")).unwrap_or_default();
            let driver = fs::read_link(dev.join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            // the card's PCI address (0000:01:00.0), to find it in nvidia-smi's list
            let address = fs::canonicalize(&dev)
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let vram_mib = read_trim(dev.join("mem_info_vram_total"))
                .and_then(|b| b.parse::<u64>().ok())
                .map(|b| b / (1024 * 1024))
                .filter(|m| *m > 0);
            Some((
                Gpu {
                    vendor: vendor_name(&vendor_id),
                    name: pci_name(&vendor_id, &device_id, &ids),
                    device_id,
                    driver,
                    card,
                    vram_mib,
                },
                address,
            ))
        })
        .collect();
    if list
        .iter()
        .any(|(g, _)| g.driver.as_deref() == Some("nvidia"))
    {
        let smi = nvidia_smi();
        for (g, address) in &mut list {
            let Some(addr) = address.as_deref() else {
                continue;
            };
            if let Some((name, vram)) = smi
                .iter()
                .find(|(bus, _, _)| bus.to_lowercase().ends_with(&addr.to_lowercase()[4..]))
                .map(|(_, n, v)| (n.clone(), *v))
            {
                g.name = Some(name.trim_start_matches("NVIDIA ").to_string());
                g.vram_mib = vram.or(g.vram_mib);
            }
        }
    }
    list.into_iter().map(|(g, _)| g).collect()
}

/// A card's name in the PCI name list: the part in brackets when there is one
/// ("GA106 [GeForce RTX 3060 Lite Hash Rate]" → "GeForce RTX 3060 Lite Hash Rate").
fn pci_name(vendor_id: &str, device_id: &str, ids: &str) -> Option<String> {
    let vendor = vendor_id.trim_start_matches("0x").to_lowercase();
    let device = device_id.trim_start_matches("0x").to_lowercase();
    let mut in_vendor = false;
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            in_vendor = line.split_whitespace().next() == Some(vendor.as_str());
            continue;
        }
        if !in_vendor || line.starts_with("\t\t") {
            continue;
        }
        let entry = line.trim_start();
        let Some((id, name)) = entry.split_once(char::is_whitespace) else {
            continue;
        };
        if id == device {
            let name = name.trim();
            let inner = name
                .split_once('[')
                .and_then(|(_, rest)| rest.rsplit_once(']'))
                .map(|(inside, _)| inside.trim());
            return Some(inner.unwrap_or(name).to_string());
        }
    }
    None
}

/// NVIDIA's cards as its driver names them: (PCI bus id, name, video memory in MiB).
fn nvidia_smi() -> Vec<(String, String, Option<u64>)> {
    let Ok(mut child) = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=pci.bus_id,name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < std::time::Duration::from_secs(5) => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Vec::new();
            }
        }
    }
    let mut out = String::new();
    if let Some(mut s) = child.stdout.take() {
        use std::io::Read as _;
        let _ = s.read_to_string(&mut out);
    }
    out.lines()
        .filter_map(|l| {
            let mut parts = l.split(',').map(str::trim);
            let bus = parts.next()?.to_string();
            let name = parts.next()?.to_string();
            let vram = parts.next().and_then(|v| v.parse().ok());
            Some((bus, name, vram))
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
    fn card_names_come_from_the_pci_list() {
        let ids = "# comment\n10de  NVIDIA Corporation\n\t2504  GA106 [GeForce RTX 3060 Lite Hash Rate]\n\t\t1043 8889  Sub\n\t1b80  GP104 [GeForce GTX 1080]\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t73df  Navi 22 [Radeon RX 6700/6700 XT/6750 XT / 6800M/6850M XT]\n\t1234  Plain Name\n";
        assert_eq!(
            pci_name("0x10de", "0x2504", ids).as_deref(),
            Some("GeForce RTX 3060 Lite Hash Rate")
        );
        assert_eq!(
            pci_name("0x1002", "0x73df", ids).as_deref(),
            Some("Radeon RX 6700/6700 XT/6750 XT / 6800M/6850M XT")
        );
        assert_eq!(
            pci_name("0x1002", "0x1234", ids).as_deref(),
            Some("Plain Name")
        );
        assert_eq!(pci_name("0x1002", "0x2504", ids), None);
    }

    #[test]
    fn reads_without_panicking() {
        let info = system_info();
        assert!(info.cpu_threads > 0);
    }
}
