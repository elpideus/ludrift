//! HoYoverse's own servers: a few small files of each game, in a temporary folder, from the version
//! before to the newest. Run by hand: `cargo test -p ludrift-sophon live -- --ignored --nocapture`.

use super::*;
use crate::web::Internet;
use crate::wire::Fields;
use serde_json::Value;

const MANIFESTS: &str = "https://raw.githubusercontent.com/TwintailTeam/game-manifests/main";

/// The internet, but for the lists put in front of it.
struct Shorter {
    lists: Mutex<HashMap<String, Vec<u8>>>,
    asked: Mutex<Vec<String>>,
}

impl Web for Shorter {
    fn bytes(
        &self,
        url: &str,
        at: u64,
        len: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), Trouble> {
        lock(&self.asked).push(url.into());
        if let Some(list) = lock(&self.lists).get(url) {
            take(list);
            return Ok(());
        }
        Internet::default().bytes(url, at, len, take)
    }
}

fn whole(url: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let take = &mut |b: &[u8]| {
        out.extend(b);
        true
    };
    Internet::default().bytes(url, 0, LIST, take).unwrap();
    out
}

fn part(v: &Value) -> Part {
    let t = |k: &str| v[k].as_str().unwrap().to_string();
    Part {
        list: t("file_url"),
        sum: t("file_hash"),
        folder: t("file_path"),
    }
}

/// The part with the game's program: nearly all of its files.
fn biggest(v: &Value) -> Part {
    let size = |p: &&Value| {
        p["decompressed_size"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    part(v.as_array().unwrap().iter().max_by_key(size).unwrap())
}

impl Shorter {
    /// The part with only some of its files, and the list as it was.
    fn only(&self, p: &Part, wanted: &dyn Fn(&str) -> bool) -> Part {
        let open = zstd::decode_all(&whole(&p.list)[..]).unwrap();
        assert_eq!(Some(sum(&open)), sum_from(&p.sum), "{}", p.list);
        let mut out = Vec::new();
        for f in Fields(&open) {
            let (1, f) = f.unwrap() else { continue };
            let name = Fields(f.bytes()).next().unwrap().unwrap().1;
            if wanted(name.text().unwrap()) {
                out.push(1 << 3 | 2);
                let mut n = f.bytes().len();
                while n > 0x7f {
                    out.push(n as u8 | 0x80);
                    n >>= 7;
                }
                out.push(n as u8);
                out.extend(f.bytes());
            }
        }
        let sum = sum(&out).iter().map(|b| format!("{b:02x}")).collect();
        let list = format!("{}?short", p.list);
        lock(&self.lists).insert(list.clone(), zstd::encode_all(&out[..], 1).unwrap());
        Part {
            list,
            sum,
            folder: p.folder.clone(),
        }
    }
}

fn open(p: &Part) -> Vec<u8> {
    zstd::decode_all(&whole(&p.list)[..]).unwrap()
}

fn real(game: &str) {
    let m = whole(&format!("{MANIFESTS}/{game}.json"));
    let m: Value = serde_json::from_slice(&m).unwrap();
    let versions = m["game_versions"].as_array().unwrap();
    let newest = &versions[0]["game"];
    let diffs = newest["diff"].as_array().unwrap();
    let from = diffs[0]["original_version"].as_str().unwrap();
    let old = versions.iter().find(|v| v["metadata"]["version"] == from);
    let old = biggest(&old.unwrap()["game"]["full"]);
    let new = biggest(&newest["full"]);
    let mut patched = Vec::new();
    for d in diffs.iter().filter(|d| d["original_version"] == from) {
        let d = part(d);
        for (name, p) in lists::patches(&open(&d), from).unwrap() {
            patched.push((p.len, p.from.map(|f| f.0), name, d.clone()));
        }
    }
    patched.sort_by_key(|p| p.0);
    let sizes: HashMap<String, u64> = lists::files(&open(&new))
        .unwrap()
        .into_iter()
        .map(|f| (f.name, f.size))
        .collect();
    // the smallest patches of old files that are clearly worth it, and the smallest that hold a new one
    let small = |old: bool| {
        let sizes = &sizes;
        patched
            .iter()
            .filter(move |p| {
                let size = sizes.get(&p.2).copied().unwrap_or(u64::MAX);
                p.1.is_some() == old
                    && size < 40 << 20
                    && (!old || size > p.0 * 6 && size > 1 << 20)
            })
            .take(4)
    };
    let of_old = small(true).count();
    let chosen: Vec<_> = small(true).chain(small(false)).collect();
    let names: Vec<&str> = chosen.iter().map(|p| p.2.as_str()).collect();
    // a patched file may get another name
    let olds: Vec<&str> = chosen.iter().filter_map(|p| p.1.as_deref()).collect();
    println!("{game}: from {from}, {of_old} patches of old files, {names:#?}");
    assert!(!names.is_empty());

    let web = Shorter {
        lists: Mutex::default(),
        asked: Mutex::default(),
    };
    let had = Had {
        version: from.into(),
        parts: vec![web.only(&old, &|n| names.contains(&n) || olds.contains(&n))],
        patches: chosen.iter().map(|p| p.3.clone()).collect(),
    };
    let new = [web.only(&new, &|n| names.contains(&n))];
    let d = tempfile::tempdir().unwrap();
    let nothing = |_, _| ();
    let progress = Progress::new(&nothing, &|| false);
    let work = |parts| Work {
        dir: d.path(),
        parts,
        web: &web,
        progress: &progress,
    };
    work(&had.parts).install(&|| Ok(())).unwrap();
    assert_eq!(work(&had.parts).repair().unwrap(), Vec::<String>::new());
    lock(&web.asked).clear();
    work(&new).update(Some(&had), &|| Ok(())).unwrap();
    let asked = lock(&web.asked);
    let (diffs, pieces): (Vec<_>, Vec<_>) = asked
        .iter()
        .filter(|u| !u.contains("manifest"))
        .partition(|u| u.contains("/diffs/"));
    println!("{} patches, {} pieces", diffs.len(), pieces.len());
    // each patch of an old file was used
    assert!(diffs.len() >= of_old && !diffs.is_empty(), "{of_old}");
    drop(asked);
    // it is what the new version's list says
    assert_eq!(work(&new).repair().unwrap(), Vec::<String>::new());
}

#[test]
#[ignore = "asks HoYoverse's servers"]
fn live_genshin() {
    real("hk4e_global");
}

#[test]
#[ignore = "asks HoYoverse's servers"]
fn live_star_rail() {
    real("hkrpg_global");
}

#[test]
#[ignore = "asks HoYoverse's servers"]
fn live_zenless() {
    real("nap_global");
}
