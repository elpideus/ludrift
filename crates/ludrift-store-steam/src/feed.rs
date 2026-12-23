//! A game's past updates, from SteamDB's feed of them (`/api/PatchnotesRSS`): Steam itself only tells
//! the newest build of each branch. The feed is made for programs, unlike SteamDB's pages, and has
//! each build's number and date; its manifests are on the build's page, for people.
//!
//! It's asked at most once a day for a game; without an answer, the last one stands.

use ludrift_core::versions::Update;
use std::path::Path;
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// No feed is longer.
const LONGEST: u64 = 2 << 20;

/// The updates of `app`, the newest first; `folder`: where the answers are kept.
pub fn updates(app: u64, folder: &Path) -> Result<Vec<Update>, String> {
    let file = folder.join(format!("{app}.xml"));
    let age = std::fs::metadata(&file).and_then(|m| m.modified());
    let fresh = age.is_ok_and(|t| t.elapsed().is_ok_and(|age| age < DAY));
    let kept = || std::fs::read_to_string(&file).ok();
    if let Some(text) = kept().filter(|_| fresh) {
        return Ok(read(&text));
    }
    match ask(app) {
        Ok(text) => {
            let _ = std::fs::create_dir_all(folder);
            let _ = std::fs::write(&file, &text);
            Ok(read(&text))
        }
        Err(e) => kept().map(|text| read(&text)).ok_or(e),
    }
}

fn ask(app: u64) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("Ludrift/0.1 (Linux game launcher)")
        .build()
        .into();
    let text = agent
        .get(format!(
            "https://steamdb.info/api/PatchnotesRSS/?appid={app}"
        ))
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(LONGEST).read_to_string())
        .map_err(|e| format!("SteamDB didn't answer: {e}"))?;
    // (a page that asks whether it's a person isn't kept)
    match text.contains("<rss") {
        true => Ok(text),
        false => Err("SteamDB answered with a web page, not its feed.".into()),
    }
}

/// The feed's builds.
fn read(text: &str) -> Vec<Update> {
    let mut all: Vec<Update> = Vec::new();
    for item in text.split("<item>").skip(1) {
        let id = tag(item, "guid").and_then(|g| g.rsplit_once('#').map(|(_, id)| id.to_string()));
        let Some(id) = id.filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit())) else {
            continue;
        };
        if all.iter().any(|u| u.id == id) {
            continue;
        }
        all.push(Update {
            date: tag(item, "pubDate").and_then(|d| day(&d)).unwrap_or(0),
            page: format!("https://steamdb.info/patchnotes/{id}/"),
            id,
        });
    }
    all.sort_by_key(|u| std::cmp::Reverse(u.date));
    all
}

/// What's in an element, the first of its name.
fn tag(text: &str, name: &str) -> Option<String> {
    let (_, rest) = text.split_once(&format!("<{name}"))?;
    let (inside, _) = rest.split_once('>')?.1.split_once("</")?;
    Some(inside.trim().to_string())
}

/// The Unix time of a feed's date: "Mon, 07 Dec 2026 12:58:10 +0000".
fn day(text: &str) -> Option<u64> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let words: Vec<&str> = text.split_once(',')?.1.split_whitespace().collect();
    let [day, month, year, time, ..] = words[..] else {
        return None;
    };
    let month = MONTHS.find(month).filter(|_| month.len() == 3)? as i64 / 3 + 1;
    let (day, year): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let mut clock = time.split(':').map(|n| n.parse::<i64>().ok());
    let (h, m, s) = (clock.next()??, clock.next()??, clock.next()??);
    // days since 1970, by the calendar that starts its years in March
    let (y, m0) = match month > 2 {
        true => (year, month - 3),
        false => (year - 1, month + 9),
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m0 * 153 + 2) / 5 + day - 1 - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + m * 60 + s).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>SteamDB Builds for A &amp; B</title><pubDate>Mon, 07 Dec 2026 12:58:10 +0000</pubDate><item><guid isPermaLink="false">build#17371042</guid><title>A update for 25 February 2025</title><link>https://steamdb.info/patchnotes/17371042/?utm_source=rss&amp;utm_medium=rss</link><pubDate>Tue, 25 Feb 2025 08:59:41 +0000</pubDate></item><item><guid isPermaLink="false">build#27067632</guid><title>A update for 7 December 2026</title><pubDate>Mon, 07 Dec 2026 12:58:10 +0000</pubDate></item><item><guid isPermaLink="false">build#27067632</guid><pubDate>Mon, 07 Dec 2026 12:58:10 +0000</pubDate></item><item><guid isPermaLink="false">news#../x</guid></item><item><guid>build#5</guid></item></channel></rss>"#;

    #[test]
    fn a_feed_gives_each_build_once_the_newest_first() {
        let all = read(FEED);
        let short: Vec<(&str, u64)> = all.iter().map(|u| (u.id.as_str(), u.date)).collect();
        assert_eq!(
            short,
            [("27067632", 1796648290), ("17371042", 1740473981), ("5", 0)]
        );
        assert_eq!(all[1].page, "https://steamdb.info/patchnotes/17371042/");
        assert!(read("<html>Just a moment…</html>").is_empty());
    }

    #[test]
    fn a_feeds_dates_are_read() {
        assert_eq!(day("Thu, 01 Jan 1970 00:00:00 +0000"), Some(0));
        assert_eq!(day("Thu, 29 Feb 2024 23:59:59 +0000"), Some(1709251199));
        assert_eq!(day("Fri, 01 Mar 2024 00:00:00 +0000"), Some(1709251200));
        for no in ["", "yesterday", "Mon, 07 Foo 2026 12:58:10 +0000", "Mon, 7"] {
            assert_eq!(day(no), None, "{no}");
        }
    }

    #[test]
    fn a_fresh_answer_is_used_again() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("7.xml"), FEED).unwrap();
        assert_eq!(updates(7, d.path()).unwrap().len(), 3);
    }
}
