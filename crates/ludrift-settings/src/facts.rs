//! Facts about the game and the PC that settings can depend on (smart filtering, SPEC.md section
//! 11): what the game's folder holds (DLSS, FSR, XeSS, anti-cheat) and the graphics cards. They join
//! the values `when` conditions read, on the settings page only: scanning a folder takes too long for
//! every launch.
//!
//! - `dlss`, `fsr`, `xess`: the game ships that upscaler (true when the folder isn't known, so
//!   nothing is greyed out by mistake)
//! - `anticheat`: eac, battleye, or empty
//! - `gpu_nvidia`, `gpu_amd`, `gpu_intel`: a card of that brand is in the PC; `gpus`: how many
//! - `native`: it starts as a Linux game, without Proton
//! - `vram`: the most video memory one card has, in GiB (0 when unknown)
//! - `steam_deck`: the PC is a Steam Deck

use crate::value::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The facts' names, which `when` conditions may use besides the settings' own keys.
pub const KEYS: &[&str] = &[
    "dlss",
    "fsr",
    "xess",
    "anticheat",
    "gpu_nvidia",
    "gpu_amd",
    "gpu_intel",
    "gpus",
    "native",
    "vram",
    "steam_deck",
];

/// What the PC is, as facts need it.
#[derive(Clone, Debug, Default)]
pub struct Pc {
    pub gpus: Vec<&'static str>,
    /// GiB, the most one card has (0: unknown)
    pub vram: i64,
    pub steam_deck: bool,
}

impl Pc {
    /// This PC, read once: cards and boards don't change while Ludrift runs.
    pub fn here() -> &'static Pc {
        static PC: std::sync::OnceLock<Pc> = std::sync::OnceLock::new();
        PC.get_or_init(|| {
            let root = Path::new("/");
            let gpus = gpus(root);
            let mut vram = vram_mib(root);
            if vram == 0 && gpus.contains(&"nvidia") {
                vram = nvidia_vram_mib();
            }
            Pc {
                gpus,
                vram: (vram as f64 / 1024.).round() as i64,
                steam_deck: steam_deck(root),
            }
        })
    }
}

/// The most video memory one card says it has, in MiB (AMD and Intel cards tell /sys; 0 when none
/// does).
pub fn vram_mib(root: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(root.join("sys/class/drm")) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("card") && !name.contains('-')
        })
        .filter_map(|e| {
            std::fs::read_to_string(e.path().join("device/mem_info_vram_total"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()
        })
        .max()
        .map_or(0, |bytes| bytes / (1024 * 1024))
}

/// An NVIDIA card's video memory, in MiB, from its driver's nvidia-smi (0 without it).
fn nvidia_vram_mib() -> u64 {
    std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.trim().parse::<u64>().ok())
                .max()
        })
        .unwrap_or(0)
}

/// Whether the PC is a Steam Deck, as its firmware names the machine.
pub fn steam_deck(root: &Path) -> bool {
    let read = |f: &str| {
        std::fs::read_to_string(root.join("sys/class/dmi/id").join(f)).unwrap_or_default()
    };
    read("sys_vendor").trim() == "Valve"
        && matches!(read("product_name").trim(), "Jupiter" | "Galileo")
}

/// The brands of the graphics cards, from `/sys/class/drm` (`root` is `/`, or a test folder).
pub fn gpus(root: &Path) -> Vec<&'static str> {
    let Ok(entries) = std::fs::read_dir(root.join("sys/class/drm")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        // card0, card1…: not their outputs (card0-DP-1)
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let vendor = std::fs::read_to_string(e.path().join("device/vendor")).unwrap_or_default();
        out.push(match vendor.trim() {
            "0x10de" => "nvidia",
            "0x1002" => "amd",
            "0x8086" => "intel",
            _ => "other",
        });
    }
    out
}

/// The graphics cards as settings name them, `10de:2504`: their PCI vendor and device ids, which stay
/// the same when cards are counted in another order.
pub fn cards(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join("sys/class/drm")) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("card") && !name.contains('-')
        })
        .filter_map(|e| {
            let id = |what: &str| {
                let text = std::fs::read_to_string(e.path().join("device").join(what)).ok()?;
                Some(text.trim().trim_start_matches("0x").to_lowercase())
            };
            Some(format!("{}:{}", id("vendor")?, id("device")?))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether a game is a Linux one: its folder has programs or libraries for Linux, and none for
/// Windows. False also where it can't be told: both are there (a game made with .NET, an installer for
/// Windows left in it), or there is more than a quick look goes through.
pub fn native(dir: &Path) -> bool {
    const DEPTH: u32 = 10;
    const ENTRIES: usize = 20_000;
    let mut linux = false;
    let mut seen = 0;
    let mut queue = std::collections::VecDeque::from([(dir.to_path_buf(), DEPTH)]);
    while let Some((dir, depth)) = queue.pop_front() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if seen > ENTRIES || name.ends_with(".exe") {
                return false;
            }
            linux |= name.contains(".so.")
                || [".so", ".sh", ".x86_64", ".x86", ".appimage"]
                    .iter()
                    .any(|end| name.ends_with(end));
            if depth > 1 && e.file_type().is_ok_and(|t| t.is_dir()) {
                queue.push_back((e.path(), depth - 1));
            }
        }
    }
    linux
}

/// The facts for a game whose folder is `dir` (when known).
pub fn facts(dir: Option<&Path>, pc: &Pc) -> BTreeMap<String, Value> {
    let gpus = &pc.gpus;
    let mut f = BTreeMap::new();
    let features = dir.filter(|d| d.is_dir()).map(ludrift_steam::scan);
    let known = features.is_some();
    let features = features.unwrap_or_default();
    f.insert("dlss".into(), Value::Bool(features.dlss || !known));
    f.insert("fsr".into(), Value::Bool(features.fsr || !known));
    f.insert("xess".into(), Value::Bool(features.xess || !known));
    f.insert(
        "anticheat".into(),
        Value::str(features.anticheat.unwrap_or_default()),
    );
    for brand in ["nvidia", "amd", "intel"] {
        f.insert(format!("gpu_{brand}"), Value::Bool(gpus.contains(&brand)));
    }
    f.insert("gpus".into(), Value::Int(gpus.len() as i64));
    f.insert("vram".into(), Value::Int(pc.vram));
    f.insert("steam_deck".into(), Value::Bool(pc.steam_deck));
    f
}

/// The PC's facts alone (no game folder): what a profile's suggestions and presets may depend on.
pub fn of_pc(pc: &Pc) -> BTreeMap<String, Value> {
    facts(None, pc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linux_game_is_told_by_its_folder() {
        let of = |files: &[&str]| {
            let d = tempfile::tempdir().unwrap();
            for f in files {
                let f = d.path().join(f);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, "").unwrap();
            }
            native(d.path())
        };
        assert!(of(&["Game.x86_64", "UnityPlayer.so", "Game_Data/level0"]));
        assert!(of(&["start.sh", "game/lib64/libSDL2-2.0.so.0"]));
        assert!(!of(&["Game.exe", "UnityPlayer.dll"]));
        // made with .NET, or with something for Windows left in it: not certain
        assert!(!of(&[
            "Terraria.exe",
            "Terraria.bin.x86_64",
            "lib64/libFNA3D.so.0"
        ]));
        assert!(!of(&["game.pak", "readme.txt"]), "nothing to tell by");
        assert!(!native(Path::new("/nonexistent")));
    }

    #[test]
    fn reads_cards_and_folders() {
        let d = tempfile::tempdir().unwrap();
        for (card, vendor) in [("card0", "0x10de"), ("card1", "0x8086")] {
            let p = d.path().join("sys/class/drm").join(card).join("device");
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("vendor"), format!("{vendor}\n")).unwrap();
            std::fs::write(p.join("device"), "0x2504\n").unwrap();
        }
        std::fs::create_dir_all(d.path().join("sys/class/drm/card0-DP-1")).unwrap();
        let g = gpus(d.path());
        assert_eq!(g.len(), 2);
        assert_eq!(cards(d.path()), ["10de:2504", "8086:2504"]);
        // an AMD-style card tells its memory; the board says Steam Deck
        std::fs::write(
            d.path()
                .join("sys/class/drm/card1/device/mem_info_vram_total"),
            "17163091968\n",
        )
        .unwrap();
        let dmi = d.path().join("sys/class/dmi/id");
        std::fs::create_dir_all(&dmi).unwrap();
        std::fs::write(dmi.join("sys_vendor"), "Valve\n").unwrap();
        std::fs::write(dmi.join("product_name"), "Galileo\n").unwrap();
        assert_eq!(vram_mib(d.path()), 16368);
        assert!(steam_deck(d.path()));
        let g = Pc {
            gpus: g,
            vram: 16,
            steam_deck: true,
        };
        let f = facts(None, &g);
        assert_eq!(f["vram"], Value::Int(16));
        assert_eq!(f["steam_deck"], Value::Bool(true));
        assert_eq!(
            f["dlss"],
            Value::Bool(true),
            "unknown folder: nothing greyed out"
        );
        assert_eq!(f["gpu_nvidia"], Value::Bool(true));
        assert_eq!(f["gpus"], Value::Int(2));
        let game = d.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        assert_eq!(facts(Some(&game), &g)["dlss"], Value::Bool(false));
    }
}
