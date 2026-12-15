//! Steam's package cache (`appcache/packageinfo.vdf`): the packages Steam holds licenses for, and
//! the apps in each. Steam asks for the info of every package in the signed-in account's licenses,
//! its own and what its family shares, and keeps it here; so an app in one of these packages is one
//! the account has.
//!
//! What it doesn't tell: a license that has since gone (a refund, a free weekend's end, a family
//! member who left) stays until Steam forgets the package, and the packages of another account that
//! signed in to the same Steam stay too. It changes only while Steam runs.
//!
//! The file: magic, universe, then one entry per package (id, SHA-1, change number, from v28 an
//! access token), each a binary key-value tree with its keys written out:
//! `<id> { packageid, billingtype, licensetype, status, extended {…}, appids { 0 <app> … },
//! depotids {…}, … }`. The package id 0xFFFFFFFF ends the list.

use crate::appinfo::Reader;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const V27: u32 = 0x0656_5527;
const V28: u32 = 0x0656_5528;

/// Every app in every package Steam holds: what the account has (see the module's notes).
pub fn licensed_apps(steam_root: &Path) -> Result<HashSet<u64>, String> {
    let file = steam_root.join("appcache/packageinfo.vdf");
    let data = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(parse(&data)?.into_values().flatten().collect())
}

/// Package id → its apps.
pub fn parse(data: &[u8]) -> Result<BTreeMap<u32, Vec<u64>>, String> {
    let mut r = Reader { data, at: 0 };
    let magic = r.u32().ok_or("packageinfo.vdf is empty")?;
    if magic != V27 && magic != V28 {
        return Err(format!("packageinfo.vdf: unknown format {magic:#x}"));
    }
    let _universe = r.u32();
    let mut packages = BTreeMap::new();
    loop {
        let id = r.u32().ok_or("packageinfo.vdf: cut short")?;
        if id == u32::MAX {
            break;
        }
        // SHA-1, change number, and from v28 the access token
        let skip = 20 + 4 + if magic == V28 { 8 } else { 0 };
        r.take(skip).ok_or("packageinfo.vdf: cut short")?;
        let apps = apps_of(&mut r).ok_or("packageinfo.vdf: a package can't be read")?;
        packages.insert(id, apps);
    }
    Ok(packages)
}

/// The values of `<id>/appids/*` in one package's tree; the reader ends after it.
fn apps_of(r: &mut Reader) -> Option<Vec<u64>> {
    let mut path: Vec<&str> = Vec::new();
    let mut apps = Vec::new();
    loop {
        let kind = r.u8()?;
        if kind == 0x08 {
            // the end of a map; the root's own end ends the package
            if path.pop().is_none() {
                return Some(apps);
            }
            continue;
        }
        let key = r.cstr()?;
        match kind {
            0x00 => path.push(key),
            0x01 => {
                let value = r.cstr()?;
                if path.len() == 2 && path[1] == "appids" {
                    apps.extend(value.trim().parse::<u64>().ok());
                }
            }
            0x02 | 0x03 | 0x04 | 0x06 => {
                let raw = r.take(4)?;
                let n = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                if kind == 0x02 && path.len() == 2 && path[1] == "appids" {
                    apps.push(u64::from(n));
                }
            }
            0x07 | 0x0a => {
                r.take(8)?;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(k: &str, v: u32) -> Vec<u8> {
        [&[2u8][..], k.as_bytes(), &[0], &v.to_le_bytes()].concat()
    }

    fn map(k: &str, inside: Vec<Vec<u8>>) -> Vec<u8> {
        [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
    }

    /// A package's entry: header, then its tree.
    fn package(id: u32, apps: &[u32], v28: bool) -> Vec<u8> {
        let tree = map(
            &id.to_string(),
            vec![
                number("packageid", id),
                number("billingtype", 10),
                map(
                    "extended",
                    vec![number("allowcrossregiontradingandgifting", 0)],
                ),
                map(
                    "appids",
                    apps.iter()
                        .enumerate()
                        .map(|(i, a)| number(&i.to_string(), *a))
                        .collect(),
                ),
                map("depotids", vec![number("0", 268911)]),
                // a big number, then a text one
                [&[7u8][..], b"token", &[0], &7u64.to_le_bytes()].concat(),
                [&[1u8][..], b"name", &[0], b"Cuphead", &[0]].concat(),
            ],
        );
        let token = if v28 { 8 } else { 0 };
        [
            id.to_le_bytes().to_vec(),
            vec![0; 24 + token],
            tree,
            vec![8],
        ]
        .concat()
    }

    fn file(magic: u32, packages: &[Vec<u8>]) -> Vec<u8> {
        [
            magic.to_le_bytes().to_vec(),
            1u32.to_le_bytes().to_vec(),
            packages.concat(),
            u32::MAX.to_le_bytes().to_vec(),
        ]
        .concat()
    }

    #[test]
    fn packages_and_their_apps_are_read() {
        let data = file(
            V28,
            &[
                package(0, &[7], true),
                package(35659, &[268910], true),
                package(400, &[268910, 1117850], true),
            ],
        );
        let p = parse(&data).unwrap();
        assert_eq!(p[&35659], [268910]);
        assert_eq!(p[&400], [268910, 1117850]);
        assert_eq!(p.len(), 3);
        // v27 has no token
        let old = file(V27, &[package(400, &[1117850], false)]);
        assert_eq!(parse(&old).unwrap()[&400], [1117850]);
        assert!(parse(b"nope").is_err());
        assert!(parse(&data[..data.len() - 10]).is_err(), "cut short");
    }

    #[test]
    fn the_apps_of_every_package_are_the_accounts() {
        let d = tempfile::tempdir().unwrap();
        assert!(licensed_apps(d.path()).is_err(), "no file");
        std::fs::create_dir_all(d.path().join("appcache")).unwrap();
        std::fs::write(
            d.path().join("appcache/packageinfo.vdf"),
            file(
                V28,
                &[package(1, &[620, 621], true), package(2, &[620], true)],
            ),
        )
        .unwrap();
        let apps = licensed_apps(d.path()).unwrap();
        assert_eq!(apps, HashSet::from([620, 621]));
    }
}

#[cfg(test)]
mod real {
    /// LUDRIFT_STEAM_ROOT=… cargo test -p ludrift-steam real_packages -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_packages() {
        let root = std::path::PathBuf::from(std::env::var("LUDRIFT_STEAM_ROOT").unwrap());
        let data = std::fs::read(root.join("appcache/packageinfo.vdf")).unwrap();
        let packages = super::parse(&data).unwrap();
        let apps = super::licensed_apps(&root).unwrap();
        println!("packages: {}, apps in them: {}", packages.len(), apps.len());
    }
}
