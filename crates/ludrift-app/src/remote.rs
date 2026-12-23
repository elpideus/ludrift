//! Pictures and site icons from the web, kept for the whole program: a view asks for one while it
//! draws, gets its local file once fetched (`art.fetch`, `art.favicon`), and is drawn again when it
//! arrives (views call [`follow`] once).

use gpui_kit::{App, AppContext as _, Context, Entity, Global};
use ludrift_core::{Caller, Engine};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// A fetched picture: its file and its size in pixels (unknown for an SVG).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub path: String,
    pub size: Option<(u32, u32)>,
}

impl Picture {
    /// Width over height, when known.
    pub fn ratio(&self) -> Option<f32> {
        self.size
            .filter(|(w, h)| *w > 0 && *h > 0)
            .map(|(w, h)| w as f32 / h as f32)
    }
}

/// How far a picture from the web is.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Coming,
    Here(Picture),
    /// It couldn't be fetched (not asked again until Ludrift starts again).
    Failed,
}

pub struct Remote {
    engine: Arc<Engine>,
    /// By URL.
    pictures: HashMap<String, Stage>,
    /// Site icons by host.
    icons: HashMap<String, Option<String>>,
}

struct Shared(Entity<Remote>);
impl Global for Shared {}

/// Makes the cache, once for the program.
pub fn init(engine: Arc<Engine>, cx: &mut App) {
    if cx.try_global::<Shared>().is_none() {
        let remote = cx.new(|_| Remote {
            engine,
            pictures: HashMap::new(),
            icons: HashMap::new(),
        });
        cx.set_global(Shared(remote));
    }
}

/// Draws the view again whenever a picture or an icon arrives.
pub fn follow<V: 'static>(cx: &mut Context<V>) {
    if let Some(remote) = cx.try_global::<Shared>().map(|s| s.0.clone()) {
        cx.observe(&remote, |_, _, cx| cx.notify()).detach();
    }
}

/// A picture's local file and size, once here (asks for it the first time). A local path is
/// given back as it is.
pub fn picture(url: &str, cx: &mut App) -> Option<Picture> {
    if !url.starts_with("http") {
        return Some(Picture {
            path: url.to_string(),
            size: None,
        });
    }
    match fetch(url, cx) {
        Stage::Here(p) => Some(p),
        _ => None,
    }
}

/// How far a web picture is (asks for it the first time).
pub fn fetch(url: &str, cx: &mut App) -> Stage {
    match cx.try_global::<Shared>().map(|s| s.0.clone()) {
        Some(remote) => remote.update(cx, |r, cx| r.picture(url, cx)),
        None => Stage::Failed,
    }
}

/// A web picture that was fetched before. Doesn't ask for it.
pub fn known(url: &str, cx: &App) -> Option<Picture> {
    let remote = cx.try_global::<Shared>()?.0.read(cx);
    match remote.pictures.get(url)? {
        Stage::Here(p) => Some(p.clone()),
        _ => None,
    }
}

/// Its file ([`known`]).
pub fn here(url: &str, cx: &App) -> Option<String> {
    known(url, cx).map(|p| p.path)
}

/// The icon of the site an address belongs to, once here (asks for it the first time).
pub fn favicon(url: &str, cx: &mut App) -> Option<String> {
    let host = host(url)?;
    let remote = cx.try_global::<Shared>()?.0.clone();
    remote.update(cx, |r, cx| r.favicon(host, cx))
}

impl Remote {
    fn picture(&mut self, url: &str, cx: &mut Context<Self>) -> Stage {
        if let Some(p) = self.pictures.get(url) {
            return p.clone();
        }
        self.pictures.insert(url.to_string(), Stage::Coming);
        // only https is fetched
        let https = match url.strip_prefix("http://") {
            Some(rest) => format!("https://{rest}"),
            None => url.to_string(),
        };
        let (engine, key) = (self.engine.clone(), url.to_string());
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let v = engine
                        .call(Caller::Window, "art.fetch", json!({ "url": https }))
                        .ok()?;
                    let path = v["path"].as_str()?.to_string();
                    let size = image::ImageReader::open(&path)
                        .ok()
                        .and_then(|r| r.with_guessed_format().ok())
                        .and_then(|r| r.into_dimensions().ok());
                    Some(Picture { path, size })
                })
                .await;
            this.update(cx, |r, cx| {
                r.pictures
                    .insert(key, found.map_or(Stage::Failed, Stage::Here));
                cx.notify();
            })
            .ok();
        })
        .detach();
        Stage::Coming
    }

    fn favicon(&mut self, host: String, cx: &mut Context<Self>) -> Option<String> {
        if let Some(p) = self.icons.get(&host) {
            return p.clone();
        }
        self.icons.insert(host.clone(), None);
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let site = format!("https://{host}/");
            let found = cx
                .background_executor()
                .spawn(async move {
                    let v = engine
                        .call(Caller::Window, "art.favicon", json!({ "url": site }))
                        .ok()?;
                    v["path"].as_str().map(String::from)
                })
                .await;
            this.update(cx, |r, cx| {
                if found.is_some() {
                    r.icons.insert(host, found);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        None
    }
}

/// The host of a web address, lower case: "https://www.GOG.com/en/game" is "www.gog.com".
pub fn host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty() && host.contains('.')).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::host;

    #[test]
    fn hosts_are_plain() {
        assert_eq!(
            host("https://www.GOG.com/en/game?x=1").as_deref(),
            Some("www.gog.com")
        );
        assert_eq!(
            host("http://store.steampowered.com").as_deref(),
            Some("store.steampowered.com")
        );
        assert_eq!(host("https://localhost/a"), None);
        assert_eq!(host("ftp://x.org"), None);
    }
}
