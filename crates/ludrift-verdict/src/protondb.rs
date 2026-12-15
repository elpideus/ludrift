//! What Linux players report on ProtonDB for one Steam game (`protondb.reports`).
//!
//! ProtonDB has no API for its reports. Its site reads each page of a game's reports, 40 to a
//! page, newest first, from `/data/reports/all-devices/app/<file>.json`, where `<file>` is a hash
//! its JavaScript computes from the app id, the site's counts (`/data/counts.json`: `reports` and
//! `timestamp`, which change each time ProtonDB rebuilds its data) and the page; [`page_file`] is
//! that function in Rust. The rating comes from its public `/api/v1/reports/summaries/<id>.json`.
//! Only the app id goes out.
//!
//! Answers are kept a day; an older copy is used when ProtonDB can't be reached.

use ludrift_core::{ProtonFault, ProtonNote, ProtonReport, ProtonReports, ProtonSummary};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, SystemTime};

const SITE: &str = "https://www.protondb.com";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Reports to a page, when the page doesn't say.
const PER_PAGE: u64 = 40;

/// The name (without `.json`) of the file holding one page (from 1) of a game's reports.
/// ProtonDB's own function, from its site's JavaScript: a 32-bit string hash of
/// `p{reports}p{app·(reports mod timestamp)}*vRT{app}p{page·(app mod timestamp)}undefined`.
pub fn page_file(app: u64, reports: u64, timestamp: u64, page: u64) -> u32 {
    // `${t}p${e * (t % n)}`; a remainder by 0 is NaN there
    let part = |e: u64, t: u64, n: u64| match t.checked_rem(n) {
        Some(r) => format!("{t}p{}", e.wrapping_mul(r)),
        None => format!("{t}pNaN"),
    };
    // the site calls a function of five arguments with four: the fifth is `undefined`
    let text = format!(
        "p{}*vRT{}undefined",
        part(app, reports, timestamp),
        part(page, app, timestamp)
    );
    let hash = text
        .encode_utf16()
        .chain("m".encode_utf16())
        .fold(0i32, |h, c| {
            h.wrapping_shl(5).wrapping_sub(h).wrapping_add(i32::from(c))
        });
    hash.unsigned_abs()
}

/// The address of one page (from 1) of a game's reports, from the site's counts.
pub fn page_url(app: u64, counts: &Value, page: u64) -> Option<String> {
    let reports = counts["reports"].as_u64()?;
    let timestamp = counts["timestamp"].as_u64()?;
    Some(format!(
        "{SITE}/data/reports/all-devices/app/{}.json",
        page_file(app, reports, timestamp, page)
    ))
}

/// ProtonDB's rating from its summary.
pub fn summary_in(v: &Value) -> Option<ProtonSummary> {
    let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Some(ProtonSummary {
        tier: v["tier"].as_str()?.to_string(),
        trending_tier: text("trendingTier"),
        best_tier: text("bestReportedTier"),
        confidence: text("confidence"),
        score: v["score"].as_f64().unwrap_or(0.0),
        total: v["total"].as_u64().unwrap_or(0) as u32,
    })
}

/// A page of reports as the site reads it: its reports, newest first, and whether a later page
/// has more.
pub fn page_in(v: &Value) -> (Vec<ProtonReport>, bool) {
    let mut reports: Vec<ProtonReport> = v["reports"]
        .as_array()
        .into_iter()
        .flatten()
        .map(report_in)
        .collect();
    reports.sort_by_key(|r| std::cmp::Reverse(r.at));
    let page = v["page"].as_u64().unwrap_or(1);
    let per_page = v["perPage"].as_u64().unwrap_or(PER_PAGE);
    let more = v["total"]
        .as_u64()
        .is_some_and(|total| page * per_page < total);
    (reports, more)
}

/// The fault questions, with their topics. A "yes" is a problem.
const FAULTS: [(&str, &str); 8] = [
    ("audioFaults", "Audio"),
    ("graphicalFaults", "Graphics"),
    ("windowingFaults", "Windowing"),
    ("inputFaults", "Input"),
    ("saveGameFaults", "Save games"),
    ("performanceFaults", "Performance"),
    ("stabilityFaults", "Stability"),
    ("significantBugs", "Bugs"),
];

/// The Steam Deck and multiplayer questions where a "yes" is a problem too.
const MORE_FAULTS: [(&str, &str); 3] = [
    ("readability", "Readability"),
    ("secondaryLauncher", "Second launcher"),
    ("isImpactedByAntiCheat", "Anti-cheat"),
];

/// A game that didn't start: how far it got.
const BORKED: [(&str, &str); 3] = [
    ("installs", "Installing"),
    ("opens", "Opening"),
    ("startsPlay", "Playing"),
];

/// ProtonDB's launch flags and the variables they stand for.
const LAUNCH_FLAGS: [(&str, &str); 16] = [
    ("disableD3d10", "PROTON_NO_D3D10"),
    ("disableD3d11", "PROTON_NO_D3D11"),
    ("disableEsync", "PROTON_NO_ESYNC"),
    ("disableFsync", "PROTON_NO_FSYNC"),
    ("enableNvapi", "PROTON_ENABLE_NVAPI"),
    (
        "fullscreenIntegerScaling",
        "WINE_FULLSCREEN_INTEGER_SCALING",
    ),
    ("gameDrive", "PROTON_SET_GAME_DRIVE"),
    ("heapDelayFree", "PROTON_HEAP_DELAY_FREE"),
    ("hideNvidia", "PROTON_HIDE_NVIDIA_GPU"),
    ("largeAddressAware", "PROTON_FORCE_LARGE_ADDRESS_AWARE"),
    ("noWriteWatch", "PROTON_NO_WRITE_WATCH"),
    ("noXim", "PROTON_NO_XIM"),
    ("oldGlString", "PROTON_OLD_GL_STRING"),
    ("useSeccomp", "PROTON_USE_SECCOMP"),
    ("useWineD3d11", "PROTON_USE_WINED3D"),
    ("useWineD9vk", "PROTON_USE_D9VK"),
];

/// ProtonDB's choices in words, as its site shows them.
fn choice(key: &str) -> String {
    let known = match key {
        // audio
        "borked" => "broken",
        "lowQuality" => "low quality",
        "outOfSync" => "out of sync",
        // graphics
        "heavyArtifacts" => "heavy artifacts",
        "minorArtifacts" => "minor artifacts",
        "missingTextures" => "missing textures",
        // windowing
        "activatingFullscreen" => "fullscreen didn't start",
        "fullNotFull" => "fullscreen not full",
        "switching" => "couldn't switch away",
        // input
        "bounding" => "wrong bounds",
        "controllerMapping" => "controller mapping",
        "controllerNotDetected" => "controller not detected",
        "controllerNotResponsive" => "controller not responding",
        // save games
        "errorLoading" => "couldn't load",
        "errorSaving" => "couldn't save",
        // stability, performance
        "frequentCrashes" => "frequent crashes",
        "occasionally" => "occasional crashes",
        "significantSlowdown" => "significant slowdown",
        "slightSlowdown" => "slight slowdown",
        // anti-cheat
        "battleEye" => "BattlEye",
        "easyAntiCheat" => "Easy Anti-Cheat",
        // Steam Deck controls
        "enableGripButtons" => "grip buttons",
        "rightTrackpad" => "right trackpad",
        "gamepadWithJoystick" => "gamepad with joystick trackpad",
        "touchscreenMouseEmulation" => "touchscreen mouse",
        "notListed" => "other",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    // camelCase in words: "keyboardAndMouse" → "keyboard and mouse"
    let mut out = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// ProtonDB's common tinkering methods, as its site names them.
fn customization(key: &str) -> String {
    match key {
        "configChange" => "Changed configuration".into(),
        "customPrefix" => "Custom prefix".into(),
        "lutris" => "Lutris install script".into(),
        "mediaFoundation" => "Media Foundation DLL".into(),
        "notListed" => "Something else".into(),
        // winetricks, protontricks, protonfixes: the tools' own names
        other => choice(other),
    }
}

fn add_note(out: &mut ProtonReport, topic: &str, text: Option<String>) {
    if let Some(text) = text {
        out.notes.push(ProtonNote {
            topic: topic.into(),
            text,
        });
    }
}

/// One report, from ProtonDB's data. Older reports (before late 2019) give a medal; newer ones
/// answer questions, read the way the site reads them.
pub fn report_in(r: &Value) -> ProtonReport {
    let a = &r["responses"];
    let text = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let s = |k: &str| text(&a[k]);
    let yes = |k: &str| a[k].as_str() == Some("yes");
    let notes = &a["notes"];
    let note = |k: &str| text(&notes[k]);

    let device = &r["device"];
    let pc = &device["inferred"]["steam"];
    let chrome = &device["inferred"]["chromeOs"];
    let mut out = ProtonReport {
        id: match &r["id"] {
            Value::Number(n) => n.to_string(),
            v => v.as_str().unwrap_or("").to_string(),
        },
        at: r["timestamp"].as_i64().unwrap_or(0),
        device: match device["hardwareType"].as_str() {
            Some("pc") => Some("pc".into()),
            Some("steamDeck") => Some("steam-deck".into()),
            Some("chromeOs") => Some("chrome-os".into()),
            // the site's own guess for reports from before the field
            None if !a["didChangeControlLayout"].is_null() => Some("steam-deck".into()),
            _ => None,
        },
        gpu: text(&pc["gpu"]),
        driver: text(&pc["gpuDriver"]),
        cpu: text(&pc["cpu"]),
        ram: text(&pc["ram"]),
        os: text(&pc["os"]).or_else(|| text(&chrome["platform"]).map(|p| format!("ChromeOS {p}"))),
        kernel: text(&pc["kernel"]),
        launch_options: s("launchOptions"),
        ..Default::default()
    };
    let proton_version = s("protonVersion").map(|v| {
        if v.starts_with(|c: char| c.is_ascii_digit()) {
            format!("Proton {v}")
        } else {
            v
        }
    });
    // the launch flags, as the variables to set
    let flags = |out: &mut ProtonReport| {
        for (key, on) in a["launchFlagsUsed"].as_object().into_iter().flatten() {
            if on.as_bool() == Some(true) {
                out.tweaks.push(
                    LAUNCH_FLAGS
                        .iter()
                        .find(|(k, _)| k == key)
                        .map_or_else(|| choice(key), |(_, var)| format!("{var}=1")),
                );
            }
        }
    };
    // older reports: the player's medal and a few words
    if let Some(medal) = s("medalRating") {
        out.rating = medal.to_lowercase();
        out.works_out_of_the_box = match out.rating.as_str() {
            "platinum" => Some(true),
            "gold" => Some(false),
            _ => None,
        };
        out.proton = proton_version;
        flags(&mut out);
        add_note(
            &mut out,
            "Summary",
            note("finalVerdict").or(note("verdict")),
        );
        add_note(&mut out, "Tweaks", note("launchFlagsUsed"));
        return out;
    }

    let variant = s("variant");
    let kind = s("type");
    let launcher = s("launcher");
    // a build Steam doesn't offer: its name, wherever the player put it
    let custom_proton = match variant.as_deref() {
        Some("ge") => s("customProtonVersion")
            .or(note("variant"))
            .or(note("protonVersion")),
        Some("notListed") => note("variant").or(s("customProtonVersion")),
        None if a["customizationsUsed"]["customProton"].as_bool() == Some(true) => {
            s("customProtonVersion").or(note("protonVersion"))
        }
        _ => None,
    };
    let customizations: Vec<&String> = a["customizationsUsed"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, on)| on.as_bool() == Some(true) && k.as_str() != "customProton")
        .map(|(k, _)| k)
        .collect();
    // the site's test for a report that needed tinkering
    let steps = variant.is_some()
        && (launcher.as_deref().is_some_and(|l| l != "steam")
            || matches!(
                variant.as_deref(),
                Some("ge" | "older" | "experimental" | "notListed")
            )
            || out.launch_options.is_some()
            || yes("tinkerOverride")
            || !customizations.is_empty());
    let tinker = !(variant.is_none() && kind.as_deref() == Some("steamPlay"))
        && (kind.as_deref() == Some("tinker") || steps);
    let borked = !yes("startsPlay");

    out.recommended = s("verdict").map(|v| v == "yes");
    out.works_out_of_the_box = if tinker {
        yes("triedOob").then(|| yes("verdictOob"))
    } else {
        Some(!borked && out.recommended != Some(false))
    };
    out.proton = match variant.as_deref() {
        Some("native") => Some("Native".into()),
        Some("experimental") => Some("Proton Experimental".into()),
        _ => custom_proton.or(proton_version),
    };

    // what else was changed
    if let Some(l) = launcher.as_deref().filter(|l| *l != "steam") {
        let name = if l == "notListed" {
            note("launcher").unwrap_or_else(|| "other".into())
        } else {
            let mut c = l.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        };
        out.tweaks.push(format!("Launcher: {name}"));
    }
    for key in customizations {
        out.tweaks.push(customization(key));
    }
    flags(&mut out);
    if yes("didChangeControlLayout")
        && let Some(layout) = s("controlLayout")
    {
        let layout = match layout.as_str() {
            "community" => note("controlLayout").unwrap_or_else(|| "community layout".into()),
            other => choice(other),
        };
        out.tweaks.push(format!("Controls: {layout}"));
    }
    if yes("controlLayoutCustomization") {
        let picks = picks(&a["followUp"]["controlLayoutCustomization"]);
        out.tweaks.push(if picks.is_empty() {
            "Controls: customized".into()
        } else {
            format!("Controls: {}", picks.join(", "))
        });
    }
    if yes("batteryPerformance") {
        out.tweaks.push("Battery settings".into());
    }
    if yes("tinkerOverride") && out.tweaks.is_empty() && out.launch_options.is_none() {
        out.tweaks.push("Other changes".into());
    }

    // what went wrong
    let fault_list: Vec<(&str, &str)> = if borked {
        BORKED
            .iter()
            .filter(|(k, _)| a[*k].as_str() == Some("no"))
            .copied()
            .collect()
    } else {
        FAULTS
            .iter()
            .chain(MORE_FAULTS.iter())
            .filter(|(k, _)| yes(k))
            .copied()
            .collect()
    };
    for (key, topic) in &fault_list {
        out.faults.push(ProtonFault {
            topic: (*topic).into(),
            details: picks(&a["followUp"][*key]),
        });
    }
    for (which, topic) in [
        ("online", "Online multiplayer"),
        ("local", "Local multiplayer"),
    ] {
        if yes(&format!("{which}MultiplayerAttempted"))
            && a[format!("{which}MultiplayerPlayed")].as_str() == Some("no")
        {
            out.faults.push(ProtonFault {
                topic: topic.into(),
                details: vec!["didn't work".into()],
            });
        }
    }

    out.rating = if borked {
        "borked"
    } else if out.recommended == Some(false) {
        "bronze"
    } else if !out.faults.is_empty() {
        "silver"
    } else if tinker {
        "gold"
    } else {
        "platinum"
    }
    .into();

    // the player's words, in the site's order
    add_note(&mut out, "Summary", note("verdict"));
    for key in ["tinkerOverride", "customizationsUsed", "launchFlagsUsed"] {
        add_note(&mut out, "Tweaks", note(key));
    }
    add_note(&mut out, "Controls", note("controlLayoutCustomization"));
    add_note(&mut out, "Battery", note("batteryPerformance"));
    for (key, topic) in &fault_list {
        add_note(&mut out, topic, note(key));
    }
    add_note(
        &mut out,
        "Online multiplayer",
        note("onlineMultiplayerAppraisal"),
    );
    add_note(
        &mut out,
        "Local multiplayer",
        note("localMultiplayerAppraisal"),
    );
    for t in [note("extra"), note("concludingNotes"), s("concludingNotes")] {
        add_note(&mut out, "More", t);
    }
    out
}

/// A follow-up's picks: one ("occasionally") or several (`{"crackling": true}`).
fn picks(v: &Value) -> Vec<String> {
    match v {
        Value::String(one) => vec![choice(one)],
        Value::Object(many) => many
            .iter()
            .filter(|(_, on)| on.as_bool() == Some(true))
            .map(|(k, _)| choice(k))
            .collect(),
        _ => Vec::new(),
    }
}

/// What a request for JSON got.
enum Got {
    Data(Value),
    /// The site says there's nothing there (404).
    Missing,
    Failed(String),
}

fn get(url: &str) -> Got {
    let answer = crate::agent().get(url).call();
    match answer {
        Ok(mut r) => match r
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_string()
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            Some(v) => Got::Data(v),
            None => Got::Failed("ProtonDB sent something that isn't data.".into()),
        },
        Err(ureq::Error::StatusCode(404)) => Got::Missing,
        Err(ureq::Error::StatusCode(code)) => Got::Failed(format!("ProtonDB answered {code}.")),
        Err(_) => Got::Failed("ProtonDB can't be reached.".into()),
    }
}

/// `file`'s answer while it's less than a day old, else `fetch`'s; the old one when fetching
/// fails. None: the site has nothing there (kept as `null`).
fn cached(file: &Path, fetch: impl FnOnce() -> Got) -> Result<Option<Value>, String> {
    let old = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let fresh = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < DAY);
    if let (true, Some(v)) = (fresh, &old) {
        return Ok((!v.is_null()).then(|| v.clone()));
    }
    let keep = |v: &Value| {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, v.to_string());
    };
    match fetch() {
        Got::Data(v) => {
            keep(&v);
            Ok(Some(v))
        }
        Got::Missing => {
            keep(&Value::Null);
            Ok(None)
        }
        Got::Failed(e) => match old {
            Some(v) => Ok((!v.is_null()).then_some(v)),
            None => Err(e),
        },
    }
}

/// One page (from 0) of a Steam game's reports on ProtonDB, with its rating.
pub fn reports(app: u64, page: u32, cache_dir: &Path) -> Result<ProtonReports, String> {
    let summary = cached(&cache_dir.join(format!("protondb-{app}.json")), || {
        get(&format!("{SITE}/api/v1/reports/summaries/{app}.json"))
    })
    .ok()
    .flatten()
    .and_then(|v| summary_in(&v));
    let data = cached(
        &cache_dir.join(format!("protondb-{app}-page-{page}.json")),
        || {
            let site_page = u64::from(page) + 1;
            let counts = || match get(&format!("{SITE}/data/counts.json")) {
                Got::Data(c) => Ok(c),
                Got::Missing => Err(Got::Failed("ProtonDB's counts are missing.".into())),
                Got::Failed(e) => Err(Got::Failed(e)),
            };
            let fetch = |c: &Value| match page_url(app, c, site_page) {
                Some(url) => get(&url),
                None => Got::Failed("ProtonDB's counts have changed form.".into()),
            };
            let first = match counts() {
                Ok(c) => c,
                Err(got) => return got,
            };
            match fetch(&first) {
                // ProtonDB may have rebuilt its data in between: once more with new counts
                Got::Missing => match counts() {
                    Ok(now) if now != first => fetch(&now),
                    _ => Got::Missing,
                },
                got => got,
            }
        },
    )?;
    let (reports, more) = data.as_ref().map(page_in).unwrap_or_default();
    Ok(ProtonReports {
        summary,
        reports,
        page,
        more,
        url: format!("{SITE}/app/{app}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn page_files_match_protondb() {
        // each answered on protondb.com with counts {"reports": 464478, "timestamp": 1797136733}
        let f = |app, page| page_file(app, 464_478, 1_797_136_733, page);
        assert_eq!(f(1062090, 1), 31611611);
        assert_eq!(f(1062090, 7), 1959353948);
        assert_eq!(f(292030, 1), 1408035481);
        assert_eq!(f(292030, 30), 1433873771);
        assert_eq!(f(292030, 48), 788528450);
        let counts = json!({"reports": 464478, "timestamp": 1797136733, "uniqueGames": 41526});
        assert_eq!(
            page_url(1062090, &counts, 1).as_deref(),
            Some("https://www.protondb.com/data/reports/all-devices/app/31611611.json")
        );
        assert_eq!(page_url(1062090, &json!({}), 1), None);
    }

    #[test]
    fn summary() {
        let s = summary_in(
            &json!({"bestReportedTier": "platinum", "confidence": "strong",
            "score": 0.83, "tier": "gold", "total": 278, "trendingTier": "platinum"}),
        )
        .unwrap();
        assert_eq!(
            (
                s.tier.as_str(),
                s.trending_tier.as_str(),
                s.best_tier.as_str()
            ),
            ("gold", "platinum", "platinum")
        );
        assert_eq!((s.confidence.as_str(), s.total), ("strong", 278));
        assert!((s.score - 0.83).abs() < 1e-6);
        assert_eq!(summary_in(&json!({})), None);
    }

    fn fixture() -> (Vec<ProtonReport>, bool) {
        let v: Value =
            serde_json::from_str(include_str!("../tests/fixtures/protondb-reports.json")).unwrap();
        page_in(&v)
    }

    fn by_id<'a>(reports: &'a [ProtonReport], id: &str) -> &'a ProtonReport {
        reports.iter().find(|r| r.id == id).unwrap()
    }

    #[test]
    fn newest_first_and_more_pages() {
        let (reports, more) = fixture();
        assert_eq!(reports.len(), 9);
        assert!(reports.windows(2).all(|w| w[0].at >= w[1].at));
        // page 1 of 278
        assert!(more);
        let last = json!({"page": 7, "perPage": 40, "total": 278, "reports": []});
        assert!(!page_in(&last).1);
    }

    #[test]
    fn a_tinker_report_with_launch_options() {
        let (reports, _) = fixture();
        let r = by_id(&reports, "Ectp-M25KG");
        assert_eq!(r.at, 1774138444);
        assert_eq!(r.proton.as_deref(), Some("Proton Experimental"));
        assert_eq!(
            r.launch_options.as_deref(),
            Some(
                "PROTON_ENABLE_WAYLAND=1 PROTON_ENABLE_HDR=1 DXVK_HDR=1 ENABLE_HDR_WSI=1 %command% PULSE_LATENCY_MSEC=30"
            )
        );
        // tried as it was: not recommended; with tweaks: recommended, with problems
        assert_eq!(r.works_out_of_the_box, Some(false));
        assert_eq!(r.recommended, Some(true));
        assert_eq!(r.rating, "silver");
        assert_eq!(
            r.faults,
            vec![
                ProtonFault {
                    topic: "Graphics".into(),
                    details: vec!["other".into()]
                },
                ProtonFault {
                    topic: "Stability".into(),
                    details: vec!["other".into()]
                },
            ]
        );
        assert_eq!(
            r.notes,
            vec![
                ProtonNote {
                    topic: "Graphics".into(),
                    text: "Starting Intro Video doesent play.".into()
                },
                ProtonNote {
                    topic: "Stability".into(),
                    text: "It freezes for the firs 30 seconds after pressing wait it works.".into()
                },
            ]
        );
        assert_eq!(r.device.as_deref(), Some("pc"));
    }

    #[test]
    fn a_steam_deck_report() {
        let (reports, _) = fixture();
        let r = by_id(&reports, "arUMwTesg_");
        assert_eq!(r.device.as_deref(), Some("steam-deck"));
        assert_eq!(r.os.as_deref(), Some("SteamOS Holo"));
        assert_eq!(r.kernel.as_deref(), Some("5.13.0-valve36-1-neptune"));
        assert_eq!(r.ram.as_deref(), Some("15 GB"));
        assert!(r.gpu.as_deref().unwrap().starts_with("AMD Custom GPU 0405"));
        assert!(r.driver.as_deref().unwrap().contains("Mesa 22.2.0"));
        assert_eq!(r.cpu.as_deref(), Some("AMD Custom APU 0405"));
        assert_eq!(
            r.tweaks,
            vec![
                "Controls: gamepad with mouse trackpad".to_string(),
                "Controls: grip buttons".to_string()
            ]
        );
        assert_eq!(r.works_out_of_the_box, Some(true));
        assert_eq!(r.rating, "silver");
        assert_eq!(r.faults[0].details, vec!["minor artifacts".to_string()]);
        assert_eq!(r.notes[0].topic, "Summary");
        assert_eq!(r.notes.last().unwrap().topic, "More");
        assert_eq!(
            r.notes.last().unwrap().text,
            "This is an exceptional game to play on any platform or device."
        );
    }

    #[test]
    fn a_game_that_didnt_start_is_borked() {
        let (reports, _) = fixture();
        let r = by_id(&reports, "rnq8e8YMCx");
        assert_eq!(r.rating, "borked");
        assert_eq!(r.recommended, Some(false));
        assert_eq!(
            r.faults,
            vec![ProtonFault {
                topic: "Playing".into(),
                details: vec![]
            }]
        );
        assert_eq!(
            r.notes.iter().map(|n| n.topic.as_str()).collect::<Vec<_>>(),
            vec!["Summary", "More"]
        );
    }

    #[test]
    fn launch_flags_become_variables() {
        let (reports, _) = fixture();
        let r = by_id(&reports, "DFktC-H87Z");
        assert_eq!(r.tweaks, vec!["PROTON_USE_WINED3D=1".to_string()]);
        assert_eq!(
            r.launch_options.as_deref(),
            Some("PROTON_USE_WINED3D=1 %command%")
        );
        assert_eq!(r.works_out_of_the_box, Some(false));
        assert_eq!(r.rating, "gold");
    }

    #[test]
    fn custom_proton_builds() {
        let (reports, _) = fixture();
        let cachy = by_id(&reports, "890AIETpiN");
        assert_eq!(cachy.proton.as_deref(), Some("Proton-CachyOS Latest"));
        assert_eq!(cachy.works_out_of_the_box, None);
        assert_eq!(cachy.rating, "gold");
        // 2020: a GE build, with the player's note on it
        let ge = by_id(&reports, "1V4bLjuQPb");
        assert_eq!(ge.proton.as_deref(), Some("5.9-GE-2-MF"));
        assert_eq!(ge.rating, "gold");
        assert_eq!(ge.notes[1].topic, "Tweaks");
        assert!(
            ge.notes[1]
                .text
                .starts_with("5.9-GE-2-MF [GloriousEggroll]")
        );
    }

    #[test]
    fn an_out_of_the_box_report_from_2020() {
        let (reports, _) = fixture();
        let r = by_id(&reports, "8ozUn5aJwU");
        assert_eq!(r.proton.as_deref(), Some("Proton 5.0-9"));
        assert_eq!(r.works_out_of_the_box, Some(true));
        assert_eq!(r.rating, "silver");
        assert_eq!(
            r.faults,
            vec![ProtonFault {
                topic: "Audio".into(),
                details: vec!["crackling".into()]
            }]
        );
        assert_eq!(r.device.as_deref(), Some("pc"));
    }

    #[test]
    fn an_old_report_keeps_its_medal() {
        let (reports, _) = fixture();
        let r = by_id(&reports, "1706347054");
        assert_eq!(r.rating, "silver");
        assert_eq!(r.recommended, None);
        assert_eq!(r.proton.as_deref(), Some("Proton 3.7-4"));
        assert_eq!(r.notes.len(), 1);
        assert_eq!(r.notes[0].topic, "Summary");
        assert!(r.notes[0].text.starts_with("Voiceovers cut off"));
        assert_eq!(r.at, 1536045718);
    }

    #[test]
    fn a_report_that_works_as_it_is_is_platinum() {
        let r = report_in(&json!({
            "id": "x", "timestamp": 1,
            "responses": {"installs": "yes", "opens": "yes", "startsPlay": "yes",
                "audioFaults": "no", "launcher": "steam", "variant": "official",
                "verdict": "yes", "protonVersion": "9.0-4", "notes": {}},
            "device": {"hardwareType": "pc", "inferred": {"steam": {"cpu": "", "gpu": ""}}}
        }));
        assert_eq!(r.rating, "platinum");
        assert_eq!(r.works_out_of_the_box, Some(true));
        assert_eq!(r.proton.as_deref(), Some("Proton 9.0-4"));
        assert_eq!((r.gpu, r.cpu), (None, None));
        assert!(r.tweaks.is_empty() && r.faults.is_empty() && r.notes.is_empty());
    }

    #[test]
    fn the_cache_serves_old_answers_and_remembers_nothing_there() {
        let dir = std::env::temp_dir().join(format!("ludrift-protondb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("a.json");
        // nothing kept, and the site can't be reached
        assert!(cached(&file, || Got::Failed("offline".into())).is_err());
        assert_eq!(
            cached(&file, || Got::Data(json!({"a": 1}))).unwrap(),
            Some(json!({"a": 1}))
        );
        // fresh: not asked again
        assert_eq!(
            cached(&file, || panic!("asked again")).unwrap(),
            Some(json!({"a": 1}))
        );
        // stale and offline: the old answer
        let old = SystemTime::now() - DAY - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(
            cached(&file, || Got::Failed("offline".into())).unwrap(),
            Some(json!({"a": 1}))
        );
        let none = dir.join("b.json");
        assert_eq!(cached(&none, || Got::Missing).unwrap(), None);
        assert_eq!(cached(&none, || panic!("asked again")).unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
