//! Game details from Steam's public store API (`store.steampowered.com/api/appdetails`), cached on
//! disk for a week. When the network fails, an older cached copy is used.

use ludrift_core::text::plain_from_html;
use ludrift_core::{GameDetails, Trailer};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, SystemTime};

const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub fn details(id: &str, cache_dir: &Path) -> Result<Option<GameDetails>, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let file = cache_dir.join(format!("{id}.json"));
    let cached = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < FRESH_FOR);
    if let (true, Some(data)) = (fresh, &cached) {
        return Ok(parse(data));
    }
    match fetch(id) {
        Ok(data) => {
            let _ = std::fs::create_dir_all(cache_dir);
            let _ = std::fs::write(&file, data.to_string());
            Ok(parse(&data))
        }
        Err(e) => match cached {
            Some(data) => Ok(parse(&data)),
            None => Err(e),
        },
    }
}

/// The app's entry of the API's answer: `{"success": true, "data": {…}}`.
fn fetch(id: &str) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let body = agent
        .get(format!(
            "https://store.steampowered.com/api/appdetails?appids={id}&l=english"
        ))
        .call()
        .map_err(|e| format!("Steam's store didn't answer: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Steam's store sent an unreadable answer: {e}"))?;
    let mut all: Value =
        serde_json::from_str(&body).map_err(|e| format!("Steam's store sent bad JSON: {e}"))?;
    Ok(all.get_mut(id).map(Value::take).unwrap_or(Value::Null))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(plain_from_html).filter(|s| !s.is_empty())
}

/// A requirements list without the heading Steam puts in it ("Minimum:"): the page shows its own.
fn requirement(v: &Value, heading: &str) -> Option<String> {
    let text = text(v)?;
    let rest = text.strip_prefix(heading).unwrap_or(&text).trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

/// Turns the API's entry into [`GameDetails`]. `None` when Steam has no store page for it.
pub fn parse(entry: &Value) -> Option<GameDetails> {
    if entry.get("success").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let d = entry.get("data")?;
    let requirements = &d["pc_requirements"];
    Some(GameDetails {
        kind: d["type"].as_str().map(str::to_string),
        description: text(&d["about_the_game"]).or_else(|| text(&d["short_description"])),
        developers: strings(&d["developers"]),
        publishers: strings(&d["publishers"]),
        release_date: d["release_date"]["date"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        genres: d["genres"]
            .as_array()
            .map(|g| {
                g.iter()
                    .filter_map(|x| x["description"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        requirements_minimum: requirement(&requirements["minimum"], "Minimum:"),
        requirements_recommended: requirement(&requirements["recommended"], "Recommended:"),
        screenshots: d["screenshots"]
            .as_array()
            .map(|s| {
                s.iter()
                    .filter_map(|x| x["path_full"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        trailers: d["movies"]
            .as_array()
            .map(|m| {
                m.iter()
                    .filter_map(|x| {
                        let stream = x["hls_h264"].as_str().or_else(|| x["dash_h264"].as_str())?;
                        Some(Trailer {
                            name: x["name"].as_str().unwrap_or("Trailer").to_string(),
                            stream: stream.to_string(),
                            thumbnail: x["thumbnail"].as_str().map(str::to_string),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        website: d["website"]
            .as_str()
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({"success": true, "data": {
            "type": "game", "name": "Syberia",
            "about_the_game": "<p>Kate Walker &amp; the trains.</p>",
            "developers": ["Microids"], "publishers": ["Microids"],
            "release_date": {"coming_soon": false, "date": "19 May, 2011"},
            "genres": [{"id": "25", "description": "Adventure"}],
            "pc_requirements": {"minimum": "<strong>Minimum:</strong><br><ul><li>OS: Windows XP</li></ul>"},
            "screenshots": [{"id": 0, "path_full": "https://example.com/1.jpg"}],
            "movies": [{"id": 1, "name": "Trailer", "thumbnail": "https://example.com/t.jpg", "hls_h264": "https://example.com/m.m3u8"}],
            "website": "javascript:alert(1)"
        }})
    }

    #[test]
    fn parses_the_store_answer() {
        let d = parse(&sample()).unwrap();
        assert_eq!(d.kind.as_deref(), Some("game"));
        assert_eq!(d.description.as_deref(), Some("Kate Walker & the trains."));
        assert_eq!(d.developers, ["Microids"]);
        assert_eq!(d.release_date.as_deref(), Some("19 May, 2011"));
        assert_eq!(d.genres, ["Adventure"]);
        assert_eq!(d.requirements_minimum.as_deref(), Some("• OS: Windows XP"));
        assert_eq!(d.requirements_recommended, None);
        assert_eq!(d.trailers[0].stream, "https://example.com/m.m3u8");
        assert_eq!(d.website, None, "only web links");
        assert!(parse(&json!({"success": false})).is_none());
    }

    #[test]
    fn a_fresh_cache_is_used_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("46500.json"), sample().to_string()).unwrap();
        let d = details("46500", dir.path()).unwrap().unwrap();
        assert_eq!(d.publishers, ["Microids"]);
        assert!(details("../x", dir.path()).is_err());
    }
}
