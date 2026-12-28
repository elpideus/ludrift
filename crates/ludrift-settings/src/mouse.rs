//! The mice whose DPI Ludrift can set: Razer's, through the files of OpenRazer's driver. Its daemon
//! isn't needed, and isn't told.

use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the driver has a folder for each part of each mouse, `0003:1532:0099.0003` (bus, vendor,
/// product, number). One of a mouse's parts has the `dpi` file.
pub const DRIVER: &str = "/sys/bus/hid/drivers/razermouse";

/// What a mouse can be at. The driver says 0 when the mouse didn't answer.
const SENSIBLE: std::ops::RangeInclusive<u16> = 100..=45_000;

/// Across and up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dpi(pub u16, pub u16);

#[derive(Clone, Debug, PartialEq)]
pub struct Mouse {
    pub vendor: u32,
    pub product: u32,
    file: PathBuf,
}

/// The mice there are now.
pub fn mice(driver: &Path) -> Vec<Mouse> {
    let parts = std::fs::read_dir(driver).into_iter().flatten().flatten();
    let mut all: Vec<Mouse> = parts
        .filter_map(|part| {
            let name = part.file_name();
            let mut ids = name.to_str()?.split(':').skip(1);
            let id = |hex: &str| u32::from_str_radix(hex, 16).ok();
            let file = part.path().join("dpi");
            Some(Mouse {
                vendor: id(ids.next()?)?,
                product: id(ids.next()?.split('.').next()?)?,
                file: file.exists().then_some(file)?,
            })
        })
        .collect();
    all.sort_by(|a, b| a.file.cmp(&b.file));
    all
}

impl Mouse {
    /// What it's at now. Some mice leave one question in three unanswered: it's asked again.
    pub fn dpi(&self) -> Option<Dpi> {
        (0..8).find_map(|again| {
            if again > 0 {
                std::thread::sleep(Duration::from_millis(50));
            }
            let text = std::fs::read_to_string(&self.file).ok()?;
            let (x, y) = text.trim().split_once(':')?;
            let dpi = Dpi(x.parse().ok()?, y.parse().ok()?);
            (SENSIBLE.contains(&dpi.0) && SENSIBLE.contains(&dpi.1)).then_some(dpi)
        })
    }

    pub fn set(&self, Dpi(x, y): Dpi) -> std::io::Result<()> {
        let [a, b] = x.to_be_bytes();
        let [c, d] = y.to_be_bytes();
        // the driver takes it in one piece
        self.writable()?.write_all(&[a, b, c, d])
    }

    fn writable(&self) -> std::io::Result<std::fs::File> {
        OpenOptions::new().write(true).open(&self.file)
    }
}

/// Whether Ludrift can set a mouse's DPI on this PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Yes,
    /// There is one, and the driver's files are closed to this user.
    Locked,
    /// No mouse with the driver.
    No,
}

pub fn reach(driver: &Path) -> Reach {
    let all = mice(driver);
    if all.is_empty() {
        Reach::No
    } else if all.iter().any(|m| m.writable().is_ok()) {
        Reach::Yes
    } else {
        Reach::Locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_is_found_read_and_set() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(reach(d.path()), Reach::No);
        assert_eq!(reach(&d.path().join("none")), Reach::No);
        // a mouse is several parts, one of them with its DPI; the driver's own files stand beside
        for part in ["0003:1532:0099.0003", "0003:1532:0099.0004", "module"] {
            std::fs::create_dir(d.path().join(part)).unwrap();
        }
        std::fs::write(d.path().join("bind"), "").unwrap();
        let file = d.path().join("0003:1532:0099.0003/dpi");
        std::fs::write(&file, "9000:8000\n").unwrap();
        let all = mice(d.path());
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].vendor, all[0].product), (0x1532, 0x99));
        assert_eq!(all[0].dpi(), Some(Dpi(9000, 8000)));
        assert_eq!(reach(d.path()), Reach::Yes);

        // as the driver wants it: two numbers of two bytes, the big end first
        all[0].set(Dpi(1800, 400)).unwrap();
        assert_eq!(std::fs::read(&file).unwrap()[..4], [7, 8, 1, 144]);

        // it didn't answer
        std::fs::write(&file, "0:0\n").unwrap();
        assert_eq!(all[0].dpi(), None);
    }

    #[test]
    fn a_mouse_that_answers_late_is_asked_again() {
        let d = tempfile::tempdir().unwrap();
        let part = d.path().join("0003:1532:0099.0003");
        std::fs::create_dir(&part).unwrap();
        std::fs::write(part.join("dpi"), "0:0\n").unwrap();
        let mouse = mice(d.path()).remove(0);
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            std::fs::write(part.join("dpi"), "1800:1800\n").unwrap();
        });
        assert_eq!(mouse.dpi(), Some(Dpi(1800, 1800)));
        later.join().unwrap();
    }

    /// Sets this PC's mice to what they're at.
    #[test]
    #[ignore = "for a real mouse"]
    fn dev_same() {
        println!("{:?}", reach(DRIVER.as_ref()));
        for m in mice(DRIVER.as_ref()) {
            let at = m.dpi();
            println!("{m:?} {at:?}");
            m.set(at.unwrap()).unwrap();
            assert_eq!(m.dpi(), at);
        }
    }
}
