//! How many people play a game: Steam's count right now (its public Web API, no key), and the
//! history SteamCharts keeps (steamcharts.com). Its page's table has each month's average and peak
//! and the all-time peak. Its chart data (`chart-data.json`) has each month's peak (not the
//! average), then the last months day by day, then the last 30 days hour by hour: the hours give
//! each recent day's average and peak.

use crate::{DAY, Get, days_from_civil, fetch, kept};
use ludrift_core::{PlayerPoint, Players};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// Steam's count is kept for a few minutes.
const NOW_FOR: Duration = Duration::from_secs(5 * 60);
/// Days of `recent` points.
const RECENT_DAYS: i64 = 31;
/// Chart points this close together are Steam's counts by the hour.
const HOURLY: i64 = 3 * 60 * 60;

/// How many play the Steam game `steam_id`.
pub fn players(steam_id: &str, cache_dir: &Path) -> Result<Players, String> {
    players_with(steam_id, cache_dir, &fetch)
}

pub(crate) fn players_with(
    steam_id: &str,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Players, String> {
    let id = steam_id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id."));
    }
    let now = kept(
        &cache_dir.join(format!("players-now-{id}.json")),
        NOW_FOR,
        || now_playing(id, get),
    );
    let charted = kept(
        &cache_dir.join(format!("players-history-{id}.json")),
        DAY,
        || charted(id, get),
    );
    if let (Err(a), Err(b)) = (&now, &charted) {
        return Err(if a == b {
            a.clone()
        } else {
            format!("{a} {b}")
        });
    }
    let charted = charted.unwrap_or_default();
    Ok(Players {
        steam_id: Some(id.to_string()),
        now: now.ok().flatten(),
        peak_24h: charted.peak_24h,
        all_time_peak: charted
            .all_time_peak
            .or_else(|| charted.history.iter().filter_map(|p| p.peak).max()),
        source_url: charted
            .found
            .then(|| format!("https://steamcharts.com/app/{id}")),
        history: charted.history,
        recent: charted.recent,
    })
}

/// Playing now, as Steam counts them; None for an app Steam has no count of.
fn now_playing(id: &str, get: &Get<'_>) -> Result<Option<u64>, String> {
    let url = format!(
        "https://api.steampowered.com/ISteamUserStats/GetNumberOfCurrentPlayers/v1/?appid={id}"
    );
    match get(&url)? {
        Some(text) => parse_now(&text),
        None => Ok(None),
    }
}

pub(crate) fn parse_now(text: &str) -> Result<Option<u64>, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|_| "Steam sent no player count.".to_string())?;
    let r = &v["response"];
    Ok(if r["result"] == 1 {
        r["player_count"].as_u64()
    } else {
        None
    })
}

/// What SteamCharts has of a game, as kept in the cache.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Charted {
    /// SteamCharts follows the game.
    found: bool,
    peak_24h: Option<u64>,
    all_time_peak: Option<u64>,
    history: Vec<PlayerPoint>,
    recent: Vec<PlayerPoint>,
}

fn charted(id: &str, get: &Get<'_>) -> Result<Charted, String> {
    let page = get(&format!("https://steamcharts.com/app/{id}"))?;
    let chart = match &page {
        Some(_) => get(&format!("https://steamcharts.com/app/{id}/chart-data.json"))?,
        None => None,
    };
    Ok(parse_charted(page.as_deref(), chart.as_deref()))
}

/// The page's figures and months; the recent days from the chart data's hours.
pub(crate) fn parse_charted(page: Option<&str>, chart: Option<&str>) -> Charted {
    let mut out = Charted {
        found: page.is_some(),
        ..Default::default()
    };
    if let Some(html) = page {
        for (label, n) in stats(html) {
            match label.as_str() {
                "24-hour peak" => out.peak_24h = Some(n),
                "all-time peak" => out.all_time_peak = Some(n),
                _ => {}
            }
        }
        out.history = months(html);
    }
    let points = chart.map(chart_points).unwrap_or_default();
    out.recent = days(&hourly(&points));
    out
}

/// The figures at the top of the page: (`playing`, n), (`24-hour peak`, n), (`all-time peak`, n).
fn stats(html: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("class=\"app-stat\"") {
        rest = &rest[at..];
        let end = rest.find("</div>").unwrap_or(rest.len());
        let block = &rest[..end];
        let number = block
            .find("class=\"num\">")
            .map(|i| &block[i + "class=\"num\">".len()..])
            .and_then(|s| s.split('<').next())
            .and_then(count);
        let label = block
            .find("<br>")
            .map(|i| tags_out(&block[i + 4..]))
            .unwrap_or_default();
        if let Some(n) = number {
            out.push((label.to_lowercase(), n));
        }
        rest = &rest[end..];
    }
    out
}

/// The table's months, oldest first: "Last 30 Days" is not a month and is left out.
fn months(html: &str) -> Vec<PlayerPoint> {
    let Some(at) = html.find("class=\"common-table\"") else {
        return Vec::new();
    };
    let table = &html[at..];
    let table = &table[..table.find("</table>").unwrap_or(table.len())];
    let mut list: Vec<PlayerPoint> = table
        .split("<tr")
        .skip(1)
        .filter_map(|row| {
            let cells = cells(row);
            if cells.len() < 5 {
                return None;
            }
            Some(PlayerPoint {
                at: month_start(&cells[0])?,
                average: cells[1].replace(',', "").parse::<f64>().ok()?.round() as u64,
                peak: count(&cells[4]),
            })
        })
        .collect();
    list.sort_by_key(|p| p.at);
    list.dedup_by_key(|p| p.at);
    list
}

/// The text of each `<td>` in a row.
fn cells(row: &str) -> Vec<String> {
    row.split("<td")
        .skip(1)
        .filter_map(|cell| {
            let open = cell.find('>')?;
            let close = cell.find("</td>").unwrap_or(cell.len());
            (open < close).then(|| tags_out(&cell[open + 1..close]))
        })
        .collect()
}

/// Text without its tags, its spaces made one.
fn tags_out(html: &str) -> String {
    let mut text = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => text.push(c),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `4,980` → 4980.
fn count(text: &str) -> Option<u64> {
    text.trim().replace(',', "").parse().ok()
}

/// `November 2026` → the first of November 2026 (Unix seconds, UTC).
fn month_start(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let (name, year) = text.trim().split_once(' ')?;
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(name))? as u32 + 1;
    let year: i64 = year.trim().parse().ok()?;
    Some(days_from_civil(year, month, 1) * 86_400)
}

/// The chart data: `[[milliseconds, players], …]` as (seconds, players), oldest first.
fn chart_points(text: &str) -> Vec<(i64, f64)> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut points: Vec<(i64, f64)> = list
        .iter()
        .filter_map(|p| Some((p[0].as_i64()? / 1000, p[1].as_f64()?)))
        .collect();
    points.sort_by_key(|p| p.0);
    points
}

/// The chart's points counted by the hour (its last 30 days); the older ones are a month's or a
/// day's peak.
fn hourly(points: &[(i64, f64)]) -> Vec<(i64, f64)> {
    let close = |a: Option<&(i64, f64)>, b: Option<&(i64, f64)>| match (a, b) {
        (Some(a), Some(b)) => (b.0 - a.0).abs() < HOURLY,
        _ => false,
    };
    points
        .iter()
        .enumerate()
        .filter(|&(i, p)| {
            close(i.checked_sub(1).and_then(|j| points.get(j)), Some(p))
                || close(Some(p), points.get(i + 1))
        })
        .map(|(_, &p)| p)
        .collect()
}

/// The hourly counts as one point per day over the last `RECENT_DAYS`: the day's average and peak.
fn days(hourly: &[(i64, f64)]) -> Vec<PlayerPoint> {
    let Some(&(last, _)) = hourly.last() else {
        return Vec::new();
    };
    let from = last - RECENT_DAYS * 86_400;
    let mut by_day: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for &(at, n) in hourly.iter().filter(|p| p.0 > from) {
        by_day
            .entry(at - at.rem_euclid(86_400))
            .or_default()
            .push(n);
    }
    by_day
        .into_iter()
        .map(|(at, counts)| PlayerPoint {
            at,
            average: (counts.iter().sum::<f64>() / counts.len() as f64).round() as u64,
            peak: Some(counts.iter().copied().fold(0.0, f64::max).round() as u64),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    #[test]
    fn steam_counts_who_plays_now() {
        assert_eq!(
            parse_now(&fixture("steam-players-1062090.json")),
            Ok(Some(3133))
        );
        // an app Steam has no count of
        assert_eq!(parse_now(&fixture("steam-players-unknown.json")), Ok(None));
        assert!(parse_now("<html>").is_err());
    }

    #[test]
    fn steamcharts_page_gives_the_peaks_and_each_month() {
        let c = parse_charted(
            Some(&fixture("steamcharts-1062090.html")),
            Some(&fixture("steamcharts-1062090-chart.json")),
        );
        assert!(c.found);
        assert_eq!(c.peak_24h, Some(3522));
        assert_eq!(c.all_time_peak, Some(25084));
        // oldest first, "Last 30 Days" left out
        let first = &c.history[0];
        let last = c.history.last().unwrap();
        assert_eq!(
            (first.at, first.average, first.peak),
            (days_from_civil(2021, 9, 1) * 86_400, 7732, Some(12354))
        );
        assert_eq!(
            (last.at, last.average, last.peak),
            (days_from_civil(2026, 11, 1) * 86_400, 3215, Some(6183))
        );
        assert!(c.history.windows(2).all(|w| w[0].at < w[1].at));
        assert_eq!(c.history.len(), 5);
    }

    #[test]
    fn chart_data_hours_give_the_recent_days() {
        let c = parse_charted(
            Some(&fixture("steamcharts-1062090.html")),
            Some(&fixture("steamcharts-1062090-chart.json")),
        );
        // the fixture's last 30 hours: two days; the monthly and daily peaks before them are not
        // days of their own
        let at: Vec<i64> = c.recent.iter().map(|p| p.at).collect();
        assert_eq!(
            at,
            [
                days_from_civil(2026, 12, 14) * 86_400,
                days_from_civil(2026, 12, 15) * 86_400
            ]
        );
        for day in &c.recent {
            let peak = day.peak.unwrap();
            assert!(peak >= day.average && day.average > 1000, "{day:?}");
        }
    }

    #[test]
    fn without_the_table_there_are_no_months() {
        let c = parse_charted(
            Some("<html>no table</html>"),
            Some(&fixture("steamcharts-1062090-chart.json")),
        );
        assert!(c.history.is_empty());
        assert_eq!(c.recent.len(), 2);
    }

    #[test]
    fn a_game_steamcharts_doesnt_follow() {
        let dir = tempfile::tempdir().unwrap();
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(url
                .contains("GetNumberOfCurrentPlayers")
                .then(|| r#"{"response":{"player_count":12,"result":1}}"#.to_string()))
        };
        let p = players_with("4242", dir.path(), &get).unwrap();
        assert_eq!(p.now, Some(12));
        assert!(p.history.is_empty());
        assert_eq!(p.source_url, None);
    }

    #[test]
    fn whole_answer_from_both_sources() {
        let dir = tempfile::tempdir().unwrap();
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(Some(match url {
                u if u.contains("GetNumberOfCurrentPlayers") => {
                    fixture("steam-players-1062090.json")
                }
                u if u.ends_with("chart-data.json") => fixture("steamcharts-1062090-chart.json"),
                u if u.ends_with("/app/1062090") => fixture("steamcharts-1062090.html"),
                other => panic!("unexpected request: {other}"),
            }))
        };
        let p = players_with("1062090", dir.path(), &get).unwrap();
        assert_eq!(p.steam_id.as_deref(), Some("1062090"));
        assert_eq!(p.now, Some(3133));
        assert_eq!(p.all_time_peak, Some(25084));
        assert_eq!(
            p.source_url.as_deref(),
            Some("https://steamcharts.com/app/1062090")
        );
        // offline: the kept answers
        let offline = |_: &str| -> Result<Option<String>, String> { Err("offline".into()) };
        let again = players_with("1062090", dir.path(), &offline).unwrap();
        assert_eq!(again, p);
        assert!(players_with("1", dir.path(), &offline).is_err());
        assert!(players_with("12a", dir.path(), &offline).is_err());
    }
}
