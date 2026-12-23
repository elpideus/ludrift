//! Whether the graphics card takes the game: a real Vulkan device is made on it before the game
//! starts. A driver can refuse new programs (NVIDIA's does until Discord is quit, for one); games
//! then quietly start on another card or crash. Works for any maker's card.

use crate::{append_log, output_within, tell, which};
use ludrift_settings::Paths;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// A maker of cards: its PCI vendor id, its name, and how its Vulkan drivers' files start.
struct Maker {
    id: &'static str,
    name: &'static str,
    drivers: &'static [&'static str],
}

/// The makers, the one games run on first when a PC has cards of several (its own cards before the
/// ones in processors).
const MAKERS: [Maker; 3] = [
    Maker {
        id: "10de",
        name: "NVIDIA",
        drivers: &["nvidia_icd", "nouveau_icd"],
    },
    Maker {
        id: "1002",
        name: "AMD",
        drivers: &["radeon_icd", "amd_icd"],
    },
    Maker {
        id: "8086",
        name: "Intel",
        drivers: &["intel_icd", "intel_hasvk_icd"],
    },
];

/// The card the game runs on: its maker, and its own id when it was chosen for the game ("10de:2504!",
/// as `MESA_VK_DEVICE_SELECT` has it), else the PC's (`cards`, "10de:2504").
fn card_of(chosen: Option<&str>, cards: &[String]) -> Option<(&'static Maker, Option<String>)> {
    let maker = |card: &str| {
        let id = card.split(':').next().unwrap_or_default();
        MAKERS.iter().find(|m| m.id == id)
    };
    if let Some(card) = chosen {
        let device = card.trim_end_matches('!').split(':').nth(1);
        return maker(card).map(|m| (m, device.map(str::to_string)));
    }
    MAKERS
        .iter()
        .find(|m| cards.iter().any(|c| c.starts_with(m.id)))
        .map(|m| (m, None))
}

/// The maker's Vulkan drivers on this PC.
fn drivers(maker: &Maker, dirs: &[&Path]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten())
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            // the 32-bit drivers don't load in a 64-bit vulkaninfo
            maker.drivers.iter().any(|d| name.starts_with(d)) && !name.contains("i686")
        })
        .collect();
    found.sort();
    found
}

/// Whether `vulkaninfo --summary` made a device of this maker (and this card, when known).
fn answers(summary: &str, maker: &Maker, device: Option<&str>) -> bool {
    let value = |line: &str, key: &str| {
        line.trim()
            .strip_prefix(key)
            .and_then(|r| r.trim_start().strip_prefix('='))
            .map(|v| v.trim().trim_start_matches("0x").to_lowercase())
    };
    let mut right_maker = false;
    for line in summary.lines() {
        if let Some(v) = value(line, "vendorID") {
            right_maker = v == maker.id;
            if right_maker && device.is_none() {
                return true;
            }
        } else if let Some(d) = value(line, "deviceID")
            && right_maker
            && device == Some(d.as_str())
        {
            return true;
        }
    }
    false
}

/// The free video memory of the maker's card, in MiB, from /sys (AMD's driver tells it). None: not
/// told, or the card has less than `least` in all (one in a processor, which borrows the PC's
/// memory): nothing to warn about.
fn free_in_sys(root: &Path, maker: &Maker, device: Option<&str>, least: i64) -> Option<i64> {
    let read = |p: PathBuf| {
        std::fs::read_to_string(p)
            .ok()
            .map(|t| t.trim().to_string())
    };
    std::fs::read_dir(root.join("sys/class/drm"))
        .ok()?
        .flatten()
        .map(|e| e.path().join("device"))
        .filter(|d| {
            let id =
                |what: &str| read(d.join(what)).map(|t| t.trim_start_matches("0x").to_lowercase());
            id("vendor").as_deref() == Some(maker.id)
                && device.is_none_or(|want| id("device").as_deref() == Some(want))
        })
        .filter_map(|d| {
            let mib = |what: &str| Some(read(d.join(what))?.parse::<i64>().ok()? >> 20);
            let total = mib("mem_info_vram_total")?;
            (total >= least).then_some(total - mib("mem_info_vram_used")?)
        })
        .max()
}

fn free_memory(maker: &Maker, device: Option<&str>, least: i64) -> Option<i64> {
    if maker.id != "10de" {
        return free_in_sys(Path::new("/"), maker, device, least);
    }
    let mut q = Command::new("nvidia-smi");
    q.args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    output_within(q, Duration::from_secs(5))?
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

/// Checks the card before `game` starts, with only its driver and the system's libraries. False: the
/// driver refused, and the game would fail too (said in a notification). Warns when less than
/// `least` MiB of video memory is free.
pub fn check(
    paths: &Paths,
    game: &str,
    chosen: Option<&str>,
    cards: &[String],
    least: i64,
) -> bool {
    let Some((maker, device)) = card_of(chosen, cards) else {
        return true;
    };
    let dirs = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"].map(Path::new);
    let drivers = drivers(maker, &dirs);
    if drivers.is_empty() || which("vulkaninfo").is_none() {
        return true;
    }
    let Ok(files) = std::env::join_paths(&drivers) else {
        return true;
    };
    let mut cmd = Command::new("vulkaninfo");
    cmd.arg("--summary")
        .env_remove("LD_PRELOAD")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("VK_INSTANCE_LAYERS")
        .env("VK_DRIVER_FILES", &files)
        .env("VK_ICD_FILENAMES", &files)
        .env("VK_LOADER_LAYERS_DISABLE", "~implicit~")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let ok = output_within(cmd, Duration::from_secs(15))
        .is_some_and(|out| answers(&out, maker, device.as_deref()));
    if !ok {
        let try_this = if maker.id == "10de" {
            "Quit Discord completely (tray icon → Quit) and launch again; if that doesn't help, close other programs that use the card, or restart."
        } else {
            "Close other programs that use the card and launch again; if that doesn't help, restart."
        };
        tell::cant_start(
            "Graphics card not available",
            &format!(
                "The {} driver refused a new Vulkan device, so {game} would start on another card or not at all. {try_this}",
                maker.name
            ),
        );
        return false;
    }
    if least > 0
        && let Some(free) = free_memory(maker, device.as_deref(), least)
        && free < least
    {
        tell::tell(
            "Low video memory",
            &format!(
                "Only {free} MiB of video memory is free. If {game} fails or stutters, close programs that use the graphics card first."
            ),
        );
        append_log(paths, &format!("  low video memory: {free} MiB free"));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMARY: &str = "\
GPU0:
	apiVersion         = 1.4.357
	vendorID           = 0x10de
	deviceID           = 0x2504
	deviceName         = NVIDIA GeForce RTX 3060
GPU1:
	vendorID           = 0x8086
	deviceID           = 0x4680
	deviceName         = Intel(R) UHD Graphics 770 (ADL-S GT1)
";

    #[test]
    fn the_card_is_the_one_chosen_or_the_pcs_own() {
        let cards = ["8086:4680".to_string(), "1002:73df".to_string()];
        let (maker, device) = card_of(None, &cards).unwrap();
        assert_eq!((maker.name, device), ("AMD", None));
        let (maker, device) = card_of(Some("8086:4680!"), &cards).unwrap();
        assert_eq!((maker.name, device.as_deref()), ("Intel", Some("4680")));
        assert!(card_of(None, &[]).is_none());
    }

    #[test]
    fn a_device_of_that_card_answers() {
        let [nvidia, amd, intel] = &MAKERS;
        assert!(answers(SUMMARY, nvidia, None));
        assert!(answers(SUMMARY, nvidia, Some("2504")));
        assert!(answers(SUMMARY, intel, Some("4680")));
        // the other card's id, or no such maker
        assert!(!answers(SUMMARY, nvidia, Some("4680")));
        assert!(!answers(SUMMARY, amd, None));
        assert!(!answers("", nvidia, None));
    }

    #[test]
    fn drivers_and_free_memory_are_read_for_any_maker() {
        let d = tempfile::tempdir().unwrap();
        let icd = d.path().join("icd.d");
        std::fs::create_dir_all(&icd).unwrap();
        for f in [
            "radeon_icd.x86_64.json",
            "radeon_icd.i686.json",
            "nvidia_icd.json",
        ] {
            std::fs::write(icd.join(f), "{}").unwrap();
        }
        assert_eq!(
            drivers(&MAKERS[1], &[&icd, Path::new("/nonexistent")]),
            [icd.join("radeon_icd.x86_64.json")]
        );
        let card = d.path().join("sys/class/drm/card1/device");
        std::fs::create_dir_all(&card).unwrap();
        for (f, v) in [
            ("vendor", "0x1002"),
            ("device", "0x73df"),
            ("mem_info_vram_total", "12868124672"),
            ("mem_info_vram_used", "10737418240"),
        ] {
            std::fs::write(card.join(f), format!("{v}\n")).unwrap();
        }
        let free = |least| free_in_sys(d.path(), &MAKERS[1], Some("73df"), least);
        assert_eq!(free(3000), Some(2032));
        // less in all than what's asked for: a processor's graphics
        assert_eq!(free(20000), None);
        assert_eq!(free_in_sys(d.path(), &MAKERS[2], None, 0), None);
    }
}
