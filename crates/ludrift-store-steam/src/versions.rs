//! Other builds of Steam's games: its branches, the builds seen here before, any build by its
//! manifests, and a game that stays on the one it has.
//!
//! **Branches and the newest build** are Steam's own business: it's told the branch, and updates the
//! game. **Any other build** Steam only downloads (see [`crate::depots`]); Ludrift lays it over a copy
//! of the game ([`crate::overlay`]) and puts that in the game's place.
//!
//! **A game that stays on its build.** Steam won't start a game it knows a newer build of: it updates
//! it first, and has no switch against that. What was weighed:
//! - its own setting (`AutoUpdateBehavior`) only says when: at the latest before the game starts;
//! - a write-protected record, or Steam offline, breaks its other games' updates, cloud saves and
//!   playtime;
//! - starting the program without Steam leaves out the games that need Steam, and most do.
//!
//! So Steam is told what it wants to hear: while it's closed, its record of the game (build,
//! manifests) is written as the newest one of the branch, and the truth is kept in Ludrift's own
//! ([`Record::on`]). Steam then has nothing to update, and everything else works as ever. The newest
//! one changes over time, so the record is written anew before each start of that Steam
//! ([`hold_all`]); a build that came out since is known a moment after it's online, and then the start
//! begins again ([`wants_update`]).

use crate::depots;
use crate::instance::Instance;
use crate::overlay::{Get, Overlay, is};
use crate::private_net::Private;
use crate::{SteamStore, app_id, bridge, bridge_with, libraries, stuck};
use ludrift_core::beside::{self, Beside};
use ludrift_core::versions::{
    self, After, Branch, Build, Can, Depot, Kept, Listed, Plan, Record, Target, Update, Versions,
    Wanted,
};
use ludrift_core::{Progress, files};
use ludrift_steam::{AppBuilds, DepotFiles, Installed, Told, depot_files, installed_build};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const STORE: &str = "steam";

/// Steam found a newer build in the moment of the start, and would put it in place first.
pub const MUST_UPDATE: &str = "It stays on its version, but Steam wants to update it before it starts. Nothing was changed. Start it again; if it says the same, only the newest version starts.";

/// An installed game, with Steam's record of it and Ludrift's.
struct Game {
    app: u64,
    apps: PathBuf,
    text: String,
    has: Installed,
    record: Record,
}

impl Game {
    fn of(root: &Path, app: u64) -> Result<Game, String> {
        let apps = libraries::apps_of(root, app).ok_or("It isn't installed.")?;
        let file = file(&apps, app);
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let has = installed_build(&text).ok_or("Steam's record of it can't be read.")?;
        Ok(Game {
            app,
            apps,
            text,
            has,
            record: versions::record(STORE, &app.to_string()),
        })
    }

    fn folder(&self) -> Result<PathBuf, String> {
        let (_, dir) = libraries::named(&self.apps, self.app)?;
        Ok(self.apps.join("common").join(dir))
    }

    /// The build that's really there.
    fn truth(&self) -> Build {
        truth(&self.record, &self.has)
    }

    /// The game must be whole: neither a first download nor a check may be half way.
    fn whole(&self) -> Result<(), String> {
        match self.has.depots.is_empty() || self.has.flags & 4 == 0 {
            true => Err("It has an unfinished download: install or update it first.".into()),
            false => Ok(()),
        }
    }
}

fn file(apps: &Path, app: u64) -> PathBuf {
    apps.join(format!("appmanifest_{app}.acf"))
}

/// Writes Steam's record, whole or not at all.
fn put(file: &Path, text: &str) -> Result<(), String> {
    let tmp = file.with_extension("acf.ludrift-tmp");
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, file))
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// The build that's really in a game's folder: Steam's record, or Ludrift's while Steam still has
/// what it was told. Steam changed the folder itself otherwise. A depot that isn't there has an empty
/// manifest.
fn truth(r: &Record, has: &Installed) -> Build {
    let parts = has.parts();
    let still = |told: &Build| {
        told.parts
            .iter()
            .all(|(d, m)| parts.get(d).is_none_or(|p| p == m))
    };
    match (&r.on, &r.told) {
        (Some(on), Some(told)) if still(told) => {
            let mut on = on.clone();
            // a DLC that came since is what Steam says it is
            for (d, m) in parts {
                on.parts.entry(d).or_insert(m);
            }
            on
        }
        _ => Build {
            id: has.build.clone(),
            branch: has.branch.clone(),
            parts,
            ..Default::default()
        },
    }
}

/// Without the depots that aren't there.
fn shown(mut b: Build) -> Build {
    b.parts.retain(|_, m| !m.is_empty());
    b
}

/// The newest build of a branch, for these depots. `None`: Steam doesn't tell (a branch with a
/// password, or one that's gone).
fn newest(builds: &AppBuilds, branch: &str, depots: &Installed) -> Option<Build> {
    let public = branch.is_empty();
    let b = builds.branch(if public { "public" } else { branch })?;
    let mut parts = BTreeMap::new();
    for d in &depots.depots {
        let Some(on) = builds.depots.get(&d.depot) else {
            // not in Steam's list: it stays as it is
            parts.insert(d.depot, d.manifest.clone());
            continue;
        };
        let named = on.iter().any(|x| x.branch.eq_ignore_ascii_case(&b.name));
        if b.password && !named {
            return None;
        }
        parts.insert(d.depot, builds.depot(d.depot, &b.name)?.manifest.clone());
    }
    Some(Build {
        id: b.build.clone(),
        name: String::new(),
        date: b.date,
        branch: branch.to_string(),
        parts,
    })
}

/// The manifests with their sizes, where Steam's list has them.
fn sized(b: &Build, builds: Option<&AppBuilds>) -> BTreeMap<u64, (String, u64)> {
    let size = |d: u64, m: &str| {
        let on = builds?.depots.get(&d)?;
        on.iter().find(|x| x.manifest == m).map(|x| x.size)
    };
    b.parts
        .iter()
        .map(|(d, m)| (*d, (m.clone(), size(*d, m).unwrap_or(0))))
        .collect()
}

/// What Steam's record is to say, for a game that is `now`: its text, and what Ludrift remembers
/// ([`Record::on`], [`Record::told`]).
fn claimed(
    text: &str,
    now: &Build,
    stay: bool,
    was_told: Option<&Build>,
    builds: Option<&AppBuilds>,
) -> Option<(String, Option<Build>, Option<Build>)> {
    let has = installed_build(text)?;
    let head = builds.and_then(|b| newest(b, &now.branch, &has));
    let with = |b: &Build, told: Told| {
        ludrift_steam::with_build(text, &b.id, &now.branch, &sized(b, builds), told)
    };
    let is_newest = |h: &Build| h.parts.iter().all(|(d, m)| now.parts.get(d) == Some(m));
    if !stay {
        let told = match &head {
            Some(h) if !is_newest(h) => Told::Behind,
            // not known: Steam looks for itself
            None => Told::Behind,
            _ => Told::Newest,
        };
        return Some((with(now, told), None, None));
    }
    // with no list, what it was told last is the best guess
    let told = head
        .or_else(|| was_told.cloned())
        .unwrap_or_else(|| now.clone());
    let text = with(&told, Told::Held);
    Some(match is_newest(&told) {
        true => (text, None, None),
        false => (text, Some(now.clone()), Some(told)),
    })
}

/// Whether a game stays on its build.
pub fn held(app: u64) -> bool {
    versions::record(STORE, &app.to_string()).stay
}

/// Whether the user doesn't want a game's files checked.
pub fn unchecked(app: u64) -> bool {
    versions::record(STORE, &app.to_string()).unchecked
}

/// Before Ludrift's Steam starts: the record of every game that stays on its build says it's the
/// newest. One that doesn't stay any more says what it is again. Steam must be closed.
pub fn hold_all(steam: &Instance) {
    let root = steam.root();
    for id in versions::known(STORE) {
        // a change of version that was cut off is ended first: Steam sees only whole ones
        if let Ok(app) = app_id(&id)
            && let Err(e) = mend(&root, app).and_then(|()| hold(&root, app))
        {
            eprintln!("ludrift: a held Steam game ({app}): {e}");
        }
    }
}

/// Ends a change of version that was cut off. Steam must be closed.
fn mend(root: &Path, app: u64) -> Result<(), String> {
    // it isn't installed: there's nothing to end
    let Ok(g) = Game::of(root, app) else {
        return Ok(());
    };
    Beside::of(&g.folder()?)?.mend(&|then| write_down(root, app, then))
}

fn hold(root: &Path, app: u64) -> Result<(), String> {
    let r = versions::record(STORE, &app.to_string());
    if !r.stay && r.on.is_none() || libraries::apps_of(root, app).is_none() {
        return Ok(());
    }
    let g = Game::of(root, app)?;
    let builds = ludrift_steam::app_builds(root, app);
    let truth = g.truth();
    let Some((text, on, told)) = claimed(
        &g.text,
        &truth,
        g.record.stay,
        g.record.told.as_ref(),
        builds.as_ref(),
    ) else {
        return Ok(());
    };
    // noted first: cut off between the two, Steam's record isn't what it was told, and is believed
    versions::change(STORE, &app.to_string(), |r| (r.on, r.told) = (on, told))?;
    match text == g.text {
        true => Ok(()),
        false => put(&file(&g.apps, app), &text),
    }
}

/// Whether Steam, now that it's online, means to update a game that stays on its build.
pub fn wants_update(private: &Private, root: &Path, app: u64) -> bool {
    let says = bridge(private, &["wants-update", &app.to_string()]).unwrap_or_default();
    says == "yes" || Game::of(root, app).is_ok_and(|g| g.has.wants_update())
}

/// Steam (closed again) began to update a game that stays: what it has of that goes, and its record
/// is written for the build it found.
pub fn call_off(steam: &Instance, app: u64) -> Result<(), String> {
    let root = steam.root();
    if let Some(apps) = libraries::apps_of(&root, app) {
        libraries::remove_download(&apps, app);
    }
    hold(&root, app)
}

/// How a version gets into its place.
#[derive(Debug, PartialEq)]
enum Way {
    /// It's there.
    There,
    /// Steam does it: the branch to join, when it's another one.
    Steam { join: Option<String> },
    /// It's laid over a copy of the game.
    Lay,
    /// It's kept beside the game.
    Back(Box<Kept>),
}

/// How to get to a version, and which build it is (`None`: Steam will tell).
fn way(
    g: &Game,
    builds: Option<&AppBuilds>,
    wanted: &Wanted,
) -> Result<(Way, Option<Build>), String> {
    let now = shown(g.truth());
    let head = |branch: &str| builds.and_then(|b| newest(b, branch, &g.has));
    let kept = |b: &Build| g.record.kept.iter().find(|k| k.build.same(b)).cloned();
    // one that's kept is there at once
    let or_back = |to: Build, else_: Way| match kept(&to) {
        Some(k) => (Way::Back(Box::new(k)), Some(to)),
        None => (else_, Some(to)),
    };
    let steam = |join: Option<String>, to: Option<Build>| match to {
        Some(to) if join.is_none() && to.same(&now) => (Way::There, Some(to)),
        Some(to) => match kept(&to) {
            // the same files, now as this branch's
            Some(mut k) => {
                k.build.branch.clone_from(&to.branch);
                (Way::Back(Box::new(k)), Some(to))
            }
            None => (Way::Steam { join }, Some(to)),
        },
        None => (Way::Steam { join }, None),
    };
    Ok(match &wanted.to {
        Target::Newest => steam(None, head(&g.has.branch)),
        Target::Branch(name) => {
            let name = match name.trim() {
                n if n.eq_ignore_ascii_case("public") => "",
                n => n,
            };
            let on = g.has.branch.eq_ignore_ascii_case(name);
            if wanted.password.is_none() && !on {
                let at = if name.is_empty() { "public" } else { name };
                match builds.and_then(|b| b.branch(at)) {
                    Some(b) if b.password => {
                        return Err(format!("“{name}” needs its password."));
                    }
                    None if builds.is_some() => return Err(format!("There's no branch “{name}”.")),
                    _ => {}
                }
            }
            steam((!on).then(|| name.to_string()), head(name))
        }
        Target::Build(id) => {
            if now.id == *id && !id.is_empty() {
                return Ok((Way::There, Some(now)));
            }
            if head(&g.has.branch).is_some_and(|h| h.id == *id) {
                return way(g, builds, &newest_of(wanted));
            }
            let seen = g.record.seen.iter().find(|b| b.id == *id).cloned();
            let branch = || {
                let b = builds?.branches.iter().find(|b| b.build == *id)?;
                let name = if b.name == "public" { "" } else { &b.name };
                head(name)
            };
            let kept = g.record.kept.iter().find(|k| k.build.id == *id);
            let to = kept.map(|k| k.build.clone()).or(seen).or_else(branch);
            let to = to.ok_or_else(|| {
                format!("Build {id} isn't in the list: give its manifests' numbers instead.")
            })?;
            or_back(to, Way::Lay)
        }
        Target::Parts(parts) => {
            let mut to = now.clone();
            for (d, m) in parts {
                let there = to.parts.get_mut(d).ok_or_else(|| {
                    format!("Depot {d} isn't part of the game as it's installed here.")
                })?;
                there.clone_from(m);
            }
            if to.parts == now.parts {
                return Ok((Way::There, Some(now)));
            }
            if head(&g.has.branch).is_some_and(|h| h.parts == to.parts) {
                return way(g, builds, &newest_of(wanted));
            }
            // one the game had here, or a branch has now, has a name
            let on_branch = || {
                let named = builds?.branches.iter().map(|b| b.name.as_str());
                let named = named.map(|n| if n == "public" { "" } else { n });
                named.filter_map(head).find(|b| b.parts == to.parts)
            };
            let seen = g.record.seen.iter().find(|b| b.parts == to.parts);
            let named = seen.filter(|b| !b.id.is_empty()).cloned();
            let named = named.or_else(on_branch).or_else(|| seen.cloned());
            to = named.unwrap_or(Build {
                id: String::new(),
                name: String::new(),
                date: 0,
                ..to
            });
            or_back(to, Way::Lay)
        }
        Target::Kept(name) => {
            let k = g.record.kept.iter().find(|k| k.name == *name);
            let k = k.cloned().ok_or("That version isn't there any more.")?;
            let build = k.build.clone();
            (Way::Back(Box::new(k)), Some(build))
        }
    })
}

/// The same wish, for the newest build.
fn newest_of(w: &Wanted) -> Wanted {
    Wanted {
        to: Target::Newest,
        ..w.clone()
    }
}

/// A depot that changes: what it is, and what it's to be (`None`: it goes).
#[derive(Clone, Debug, PartialEq)]
struct Change {
    depot: u64,
    from: String,
    to: Option<String>,
}

/// The depots that differ between what's there and what's wanted.
fn changes(has: &Installed, now: &Build, to: &Build) -> Vec<Change> {
    has.depots
        .iter()
        .filter_map(|d| {
            let from = now.parts.get(&d.depot).cloned().unwrap_or_default();
            let want = to.parts.get(&d.depot).cloned();
            let to = match want {
                // a DLC that came since stays
                None if d.dlc.is_some() || from.is_empty() => return None,
                want => want.filter(|m| !m.is_empty()),
            };
            (to.as_deref().unwrap_or("") != from).then_some(Change {
                depot: d.depot,
                from,
                to,
            })
        })
        .collect()
}

/// The lists of files of what changes: as it is, and as it's wanted. `None`: Steam hasn't got one of
/// them.
fn lists(root: &Path, changes: &[Change]) -> Option<(Vec<DepotFiles>, Vec<DepotFiles>)> {
    let mut out = (Vec::new(), Vec::new());
    for c in changes {
        if !c.from.is_empty() {
            out.0.push(depot_files(root, c.depot, &c.from)?);
        }
        if let Some(to) = &c.to {
            out.1.push(depot_files(root, c.depot, to)?);
        }
    }
    Some(out)
}

/// When a build came out: Steam's own date for one its list has, else its newest manifest's (made some
/// days before or after it).
fn date_of(root: &Path, builds: Option<&AppBuilds>, b: &Build) -> u64 {
    let listed = builds.and_then(|l| l.branches.iter().find(|x| x.build == b.id));
    if let Some(on) = listed.filter(|x| !b.id.is_empty() && x.date > 0) {
        return on.date;
    }
    b.parts
        .iter()
        .filter_map(|(d, m)| depot_files(root, *d, m))
        .map(|f| f.date)
        .max()
        .unwrap_or(0)
}

impl Versions for SteamStore {
    fn now(&self, id: &str) -> Option<Build> {
        Some(shown(Game::of(&self.root, app_id(id).ok()?).ok()?.truth()))
            .filter(|b| !b.parts.is_empty())
    }

    fn date(&self, id: &str, build: &Build) -> u64 {
        let builds = app_id(id).ok();
        let builds = builds.and_then(|app| ludrift_steam::app_builds(&self.root, app));
        date_of(&self.root, builds.as_ref(), build)
    }

    /// From Steam's app cache: Steam brings it up to date each time it runs.
    fn list(&self, id: &str, _password: Option<&str>) -> Result<Listed, String> {
        let app = app_id(id)?;
        let g = Game::of(&self.root, app)?;
        let builds = ludrift_steam::app_builds(&self.root, app);
        let mut now = shown(g.truth());
        let newest = builds
            .as_ref()
            .and_then(|b| newest(b, &g.has.branch, &g.has));
        let mut seen = g.record.seen.clone();
        for b in std::iter::once(&mut now).chain(&mut seen) {
            if b.date == 0 {
                b.date = date_of(&self.root, builds.as_ref(), b);
            }
        }
        let depots = g.has.depots.iter().map(|d| Depot {
            id: d.depot,
            manifest: now.parts.get(&d.depot).cloned().unwrap_or_default(),
            bytes: d.size,
            dlc: d.dlc,
            page: format!("https://steamdb.info/depot/{}/manifests/", d.depot),
        });
        let as_of = ludrift_steam::app_cache_at(&self.root)
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        Ok(Listed {
            depots: depots.collect(),
            now: Some(now),
            newest,
            branches: branches(builds.as_ref()),
            builds: seen,
            can: Can {
                branches: true,
                passwords: true,
                builds: true,
                lists: false,
                manifests: true,
            },
            as_of,
            notes: format!("https://steamdb.info/app/{app}/patchnotes/"),
            hidden: false,
            since: false,
            problem: builds
                .is_none()
                .then(|| "Steam hasn't told this game's builds yet.".to_string()),
        })
    }

    fn updates(&self, id: &str) -> Result<Vec<Update>, String> {
        let folder = ludrift_core::dirs::cache().join("steam/updates");
        crate::feed::updates(app_id(id)?, &folder)
    }

    fn plan(&self, id: &str, wanted: &Wanted) -> Result<Plan, String> {
        let app = app_id(id)?;
        let g = Game::of(&self.root, app)?;
        g.whole()?;
        let builds = ludrift_steam::app_builds(&self.root, app);
        let (way, to) = way(&g, builds.as_ref(), wanted)?;
        let mut now = shown(g.truth());
        now.date = date_of(&self.root, builds.as_ref(), &now);
        let folder = g.folder()?;
        let mut plan = Plan {
            from: Some(now.clone()),
            same: way == Way::There,
            free: files::space(&folder).map(|(free, _)| free),
            holds: match &way {
                Way::Lay => true,
                Way::Back(k) => !self.is_newest(&g, builds.as_ref(), &k.build),
                _ => false,
            },
            ..Default::default()
        };
        if let Some(to) = &to {
            let changed = changes(&g.has, &now, to);
            let known = lists(&self.root, &changed);
            if let Some((had, want)) = &known {
                let o = Overlay::new(had, want)?;
                let (n, bytes) = o.size();
                (plan.files, plan.download) = (Some(n), Some(bytes));
                if files::shares_blocks(&folder) {
                    plan.keeping = Some(o.only_had());
                }
            }
            plan.most = most(&changed, builds.as_ref());
        }
        if matches!(way, Way::Back(_) | Way::There) {
            plan.download = Some(0);
        }
        if !files::shares_blocks(&folder) {
            plan.keeping = files::size(&folder).ok();
        }
        plan.to = to.map(shown);
        Ok(plan)
    }

    fn switch(&self, id: &str, wanted: &Wanted, progress: &Progress) -> Result<(), String> {
        let app = app_id(id)?;
        let steam = Instance::ludrift();
        if let Some(busy) = steam.busy() {
            return Err(busy.to_string());
        }
        let g = Game::of(&self.root, app)?;
        g.whole()?;
        let builds = ludrift_steam::app_builds(&self.root, app);
        let beside = Beside::of(&g.folder()?)?;
        match way(&g, builds.as_ref(), wanted)? {
            (Way::There, _) => Ok(()),
            (Way::Steam { join }, _) => self.follow(&g, &beside, join, wanted, progress),
            (Way::Lay, Some(to)) => self.lay(&g, &beside, to, wanted.keep, progress),
            (Way::Back(kept), _) => self.back(&g, &beside, *kept, wanted.keep, builds.as_ref()),
            (Way::Lay, None) => Err("Which build it is isn't known.".into()),
        }
    }

    fn stays(&self, id: &str) {
        let steam = Instance::ludrift();
        // while it runs, its records are its own: the next start does it
        if !steam.running()
            && let Ok(app) = app_id(id)
            && let Err(e) = hold(&self.root, app)
        {
            eprintln!("ludrift: a held Steam game ({app}): {e}");
        }
    }

    fn checks_held(&self) -> bool {
        false
    }

    fn left(&self, id: &str) -> Option<u64> {
        let app = app_id(id).ok()?;
        let folder = Game::of(&self.root, app).ok()?.folder().ok()?;
        let begun = Beside::of(&folder).ok()?.left();
        let got = depots::left(&self.root, app);
        let got = got.iter().filter_map(|f| files::size(f).ok());
        let all = begun.into_iter().chain(got).reduce(|a, b| a + b);
        // (empty folders are nothing to go on from)
        all.filter(|bytes| *bytes > 0)
    }

    fn discard(&self, id: &str) -> Result<(), String> {
        let app = app_id(id)?;
        Beside::of(&Game::of(&self.root, app)?.folder()?)?.drop_next();
        for f in depots::left(&self.root, app) {
            std::fs::remove_dir_all(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        Ok(())
    }

    fn mend(&self, id: &str) -> Result<(), String> {
        mend(&self.root, app_id(id)?)
    }
}

/// The branches, as the window shows them.
fn branches(builds: Option<&AppBuilds>) -> Vec<Branch> {
    let all = builds.map(|b| b.branches.as_slice()).unwrap_or_default();
    all.iter()
        .map(|b| Branch {
            name: match b.name.as_str() {
                "public" => String::new(),
                n => n.to_string(),
            },
            about: b.about.clone(),
            build: b.build.clone(),
            date: b.date,
            password: b.password,
        })
        .collect()
}

/// The most a change can download: every depot that changes, whole. Only when Steam's list has them
/// all.
fn most(changes: &[Change], builds: Option<&AppBuilds>) -> Option<u64> {
    let of = |c: &Change| match &c.to {
        None => Some(0),
        Some(m) => {
            let on = builds?.depots.get(&c.depot)?;
            on.iter()
                .find(|x| x.manifest == *m && x.download > 0)
                .map(|x| x.download)
        }
    };
    changes.iter().map(of).sum()
}

/// Once another build is in place (Steam is closed): Steam's record and Ludrift's say so. Both or
/// none.
fn write_down(root: &Path, app: u64, then: serde_json::Value) -> Result<(), String> {
    let mut after: After = serde_json::from_value(then).map_err(|e| e.to_string())?;
    let g = Game::of(root, app)?;
    let builds = ludrift_steam::app_builds(root, app);
    // without its list, what Steam has now is the newest one known
    let has = truth(&Record::default(), &g.has);
    let (text, on, told) = claimed(&g.text, &after.now, after.stay, Some(&has), builds.as_ref())
        .ok_or("Steam's record of it can't be read.")?;
    (after.on, after.told) = (on, told);
    after.now = shown(after.now);
    let acf = file(&g.apps, app);
    put(&acf, &text)?;
    libraries::remove_download(&g.apps, app);
    versions::change(STORE, &app.to_string(), |r| after.apply(r)).inspect_err(|_| {
        let _ = put(&acf, &g.text);
    })
}

impl SteamStore {
    /// A build with its date, as far as it's known here.
    fn dated(&self, mut b: Build, app: u64) -> Build {
        b.date = date_of(
            &self.root,
            ludrift_steam::app_builds(&self.root, app).as_ref(),
            &b,
        );
        b
    }

    fn is_newest(&self, g: &Game, builds: Option<&AppBuilds>, b: &Build) -> bool {
        builds
            .and_then(|all| newest(all, &b.branch, &g.has))
            .is_some_and(|n| n.same(b))
    }

    /// Another build, laid over a copy of the game. The game stays on what it has from the start:
    /// Steam, open for the download, would use the time to update it.
    fn lay(
        &self,
        g: &Game,
        beside: &Beside,
        to: Build,
        keep: bool,
        progress: &Progress,
    ) -> Result<(), String> {
        let id = g.app.to_string();
        versions::change(STORE, &id, |r| r.stay = true)?;
        let done = self.lay_over(g, beside, to, keep, progress);
        if done.is_err() {
            versions::change(STORE, &id, |r| r.stay = g.record.stay)?;
            self.stays(&id);
        }
        done
    }

    fn lay_over(
        &self,
        g: &Game,
        beside: &Beside,
        mut to: Build,
        keep: bool,
        progress: &Progress,
    ) -> Result<(), String> {
        let now = g.truth();
        let changed = changes(&g.has, &now, &to);
        // depots the build doesn't name stay as they are, or go
        for d in &g.has.depots {
            let gone = changed.iter().any(|c| c.depot == d.depot);
            let is = now.parts.get(&d.depot).filter(|_| !gone);
            to.parts
                .entry(d.depot)
                .or_insert_with(|| is.cloned().unwrap_or_default());
        }
        to.branch.clone_from(&now.branch);
        let shares = files::shares_blocks(beside.game());
        let whole = if keep && !shares {
            files::size(beside.game())?
        } else {
            0
        };
        // what's needed is known before the download when Steam has seen both builds
        if let Some((had, want)) = lists(&self.root, &changed) {
            let (_, new) = Overlay::new(&had, &want)?.size();
            beside::room_for(beside.game(), new + whole)?;
        }
        self.fetch(g, beside, &changed, progress)?;
        // Steam was open: it may have changed the game by itself after all
        let again = Game::of(&self.root, g.app)?;
        if again.truth().parts != now.parts {
            return Err(
                "Steam updated the game meanwhile. Nothing else was changed: try again.".into(),
            );
        }
        let had = known(&self.root, &changed, |c| Some(c.from.clone()));
        let want = known(&self.root, &changed, |c| c.to.clone());
        if want.len() != changed.iter().filter(|c| c.to.is_some()).count() {
            return Err("Steam downloaded it, but not its list of files.".into());
        }
        if to.date == 0 {
            to.date = want.iter().map(|d| d.date).max().unwrap_or(0);
        }
        let since = beside::now();
        let overlay = Overlay::new(&had, &want)?;
        let missing = overlay.missing(beside.game(), progress)?;
        let folders: BTreeMap<u64, PathBuf> = changed
            .iter()
            .filter_map(|c| Some((c.depot, depots::folder(&self.root, g.app, c.depot)?)))
            .collect();
        let got = |get: &Get| {
            let folder = folders.get(&get.depot).cloned().unwrap_or_default();
            depots::file(&folder, &get.file.path)
        };
        for get in &missing {
            let at = got(get);
            if !is(&at, get.file, progress) {
                if progress.stopped() {
                    return Err(ludrift_core::STOPPED.into());
                }
                // so that the next try fetches it again
                let _ = std::fs::remove_file(&at);
                depots::forget(&self.root, g.app, get.depot);
                return Err(format!(
                    "{} didn't come as it should: the game is as it was. Try again.",
                    get.file.path
                ));
            }
        }
        let new: u64 = missing.iter().map(|m| m.file.size).sum();
        beside::room_for(beside.game(), new + whole)?;
        let next = beside.empty()?;
        let laid = overlay
            .lay(beside.game(), &next, &missing, &got, keep, progress)
            .and_then(|()| beside.mark(&format!("build {}", to.id), since))
            .and_then(|()| {
                let bytes = if shares { overlay.only_had() } else { whole };
                let after = After {
                    stay: true,
                    now: to,
                    kept: keep.then(|| kept(beside, self.dated(shown(now), g.app), bytes)),
                    ..Default::default()
                };
                // what was written since the copy was begun
                self.swap(g, beside, after, &|_, when| when > since)
            });
        if laid.is_err() {
            beside.drop_next();
            return laid;
        }
        for c in &changed {
            depots::clean(&self.root, g.app, c.depot);
        }
        Ok(())
    }

    /// Has Steam download what's needed for the changes and isn't here: nothing when every file is.
    fn fetch(
        &self,
        g: &Game,
        beside: &Beside,
        changed: &[Change],
        progress: &Progress,
    ) -> Result<(), String> {
        let mut wanted = Vec::new();
        for c in changed {
            let Some(to) = &c.to else { continue };
            if self.all_here(g, beside, c, to, progress)? {
                continue;
            }
            // without the list of what's here, Steam can't tell what differs: all of it
            let here = Some(c.from.clone())
                .filter(|m| !m.is_empty() && depot_files(&self.root, c.depot, m).is_some());
            wanted.push(depots::Wanted {
                depot: c.depot,
                manifest: to.clone(),
                here,
            });
        }
        if wanted.is_empty() {
            return Ok(());
        }
        self.hidden(g.app, progress, |_, private| {
            for w in &wanted {
                depots::download(private, &self.root, g.app, w, progress)?;
            }
            Ok(())
        })
    }

    /// Whether every file a depot needs is here: in the game as it's wanted, or downloaded before.
    fn all_here(
        &self,
        g: &Game,
        beside: &Beside,
        c: &Change,
        to: &str,
        progress: &Progress,
    ) -> Result<bool, String> {
        let (Some(had), Some(want)) = (
            depot_files(&self.root, c.depot, &c.from),
            depot_files(&self.root, c.depot, to),
        ) else {
            return Ok(false);
        };
        let (had, want) = ([had], [want]);
        let missing = Overlay::new(&had, &want)?.missing(beside.game(), progress)?;
        if missing.is_empty() {
            return Ok(true);
        }
        let Some(folder) = depots::folder(&self.root, g.app, c.depot) else {
            return Ok(false);
        };
        Ok(missing
            .iter()
            .all(|m| is(&depots::file(&folder, &m.file.path), m.file, progress)))
    }

    /// A version that was kept, in the game's place again.
    fn back(
        &self,
        g: &Game,
        beside: &Beside,
        taken: Kept,
        keep: bool,
        builds: Option<&AppBuilds>,
    ) -> Result<(), String> {
        let now = g.truth();
        beside.take_kept(&taken.folder, &taken.name)?;
        let changed = changes(&g.has, &now, &taken.build);
        let known = lists(&self.root, &changed);
        let overlay = known.as_ref().and_then(|(a, b)| Overlay::new(a, b).ok());
        let since = taken.since();
        // the player's: written since it was put aside, and neither build's own
        let mine = |at: &Path, when: u128| {
            g.record.is_players(when, since) && !overlay.as_ref().is_some_and(|o| o.knows(at))
        };
        let stay = !self.is_newest(g, builds, &taken.build);
        let after = After {
            stay,
            now: taken.build,
            kept: keep.then(|| kept(beside, self.dated(shown(now), g.app), beside.own_bytes())),
            taken: Some(taken.name),
            ..Default::default()
        };
        let done = self.swap(g, beside, after, &mine);
        match done {
            Ok(()) => {
                let _ = beside::delete_kept(&taken.folder);
            }
            Err(_) => beside.drop_next(),
        }
        done
    }

    /// Puts what was built in the game's place, and writes it down.
    fn swap(
        &self,
        g: &Game,
        beside: &Beside,
        after: After,
        mine: beside::Mine,
    ) -> Result<(), String> {
        let name = after.kept.as_ref().map(|k| k.name.clone());
        let then = serde_json::to_value(after).map_err(|e| e.to_string())?;
        beside.swap(name.as_deref(), mine, then, &|then| {
            write_down(&self.root, g.app, then)
        })
    }

    /// A branch, or the newest build: Steam updates the game itself, in its place. Where a copy costs
    /// nothing, or the version is to be kept, there's one from before: it's put back when anything
    /// goes wrong. Else Steam's own care has to do: it changes the game only once all is downloaded.
    fn follow(
        &self,
        g: &Game,
        beside: &Beside,
        join: Option<String>,
        wanted: &Wanted,
        progress: &Progress,
    ) -> Result<(), String> {
        let app = g.app;
        let (truth, acf) = (g.truth(), file(&g.apps, app));
        let copied = wanted.keep || files::shares_blocks(beside.game());
        if copied {
            // one left from another time is of no use
            beside.drop_next();
            beside.copy("before", progress)?;
        }
        let ran = std::cell::Cell::new(false);
        let known = |g: &Game| ludrift_steam::app_builds(&self.root, g.app);
        let honest = |_: &Instance| match claimed(&g.text, &truth, false, None, known(g).as_ref()) {
            Some((text, ..)) => put(&acf, &text),
            None => Ok(()),
        };
        let done = self.hidden_after(app, progress, honest, |steam, private| {
            ran.set(true);
            if let Some(branch) = &join {
                self.join(private, app, branch, wanted.password.as_deref(), progress)?;
            }
            bridge(private, &["update", &app.to_string()])?;
            self.until_downloaded(steam, private, app, progress)?;
            if stuck::damaged(app) && !unchecked(app) {
                self.verified(steam, private, app, progress)?;
            }
            Ok(())
        });
        let done = done.and_then(|()| self.arrived(app, &truth, join.is_some()));
        let id = app.to_string();
        match done {
            Ok(now) => {
                let kept = match wanted.keep {
                    true => {
                        let mut k = kept(beside, shown(truth), 0);
                        k.bytes = beside.keep_copy(&k.name)?;
                        Some(k)
                    }
                    false => {
                        beside.drop_next();
                        None
                    }
                };
                let after = After {
                    now,
                    kept,
                    ..Default::default()
                };
                versions::change(STORE, &id, |r| after.apply(r))
            }
            Err(e) => {
                self.undo(g, beside, copied, ran.get())?;
                Err(e)
            }
        }
    }

    /// Joins a branch, and waits until Steam's record says so.
    fn join(
        &self,
        private: &Private,
        app: u64,
        branch: &str,
        password: Option<&str>,
        progress: &Progress,
    ) -> Result<(), String> {
        let id = app.to_string();
        let joined = match password {
            // never in a command line: other programs can read those
            Some(p) => bridge_with(private, &["join-with-password", &id], p)?,
            None => {
                bridge(private, &["join", &id, branch])?;
                branch.to_string()
            }
        };
        for _ in 0..60 {
            let on = Game::of(&self.root, app).map(|g| g.has.branch);
            if on.is_ok_and(|b| b.eq_ignore_ascii_case(&joined)) {
                return Ok(());
            }
            if progress.stopped() {
                return Err(ludrift_core::STOPPED.into());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Err("Steam didn't take the branch.".into())
    }

    /// The build Steam put in place. An error: it's the one from before, though it shouldn't be.
    fn arrived(&self, app: u64, was: &Build, joined: bool) -> Result<Build, String> {
        let g = Game::of(&self.root, app)?;
        let builds = ludrift_steam::app_builds(&self.root, app);
        let now = truth(&Record::default(), &g.has);
        let head = builds.as_ref().and_then(|b| newest(b, &now.branch, &g.has));
        let is_head = head.as_ref().is_none_or(|h| h.same(&now));
        if !joined && now.same(was) && !is_head {
            return Err("Steam didn't change the game.".into());
        }
        Ok(Build {
            date: head.filter(|h| h.same(&now)).map_or(0, |h| h.date),
            ..now
        })
    }

    /// The game as it was before Steam was to change it. Steam is closed.
    fn undo(&self, g: &Game, beside: &Beside, copied: bool, ran: bool) -> Result<(), String> {
        let acf = file(&g.apps, g.app);
        let changed = std::fs::read_to_string(&acf)
            .ok()
            .and_then(|t| installed_build(&t))
            // 4194304: it's putting the files in place
            .is_none_or(|i| i.parts() != shown(g.truth()).parts || i.flags & 4_194_304 != 0);
        if !copied && ran && changed {
            // some files are the new build's: only Steam can finish it
            versions::change(STORE, &g.app.to_string(), |r| {
                (r.stay, r.on, r.told) = (false, None, None);
            })?;
            return Err(
                "Steam was already changing the game's files. Update it: Steam goes on from there."
                    .into(),
            );
        }
        if copied && ran && changed {
            beside.swap(None, &|_, _| false, serde_json::Value::Null, &|_| Ok(()))?;
        } else if copied {
            beside.drop_next();
        }
        libraries::remove_download(&g.apps, g.app);
        put(&acf, &g.text)
    }
}

/// The game's version as it is now, for when it's put aside.
fn kept(beside: &Beside, build: Build, bytes: u64) -> Kept {
    let name = beside.new_name();
    Kept {
        folder: beside.kept(&name),
        name,
        build,
        bytes,
        at: versions::unix_now(),
        record: serde_json::Value::Null,
    }
}

/// The lists of files Steam has of what changes.
fn known(
    root: &Path,
    changes: &[Change],
    which: impl Fn(&Change) -> Option<String>,
) -> Vec<DepotFiles> {
    changes
        .iter()
        .filter_map(|c| depot_files(root, c.depot, &which(c)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_steam::{BranchBuild, DepotBuild};

    /// A game's record as Steam writes it: build 9, two depots of its own and one of a DLC.
    const RECORD: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"1001\"\n\t\"name\"\t\t\"A Game\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"A Game\"\n\t\"buildid\"\t\t\"9\"\n\t\"TargetBuildID\"\t\t\"9\"\n\t\"AutoUpdateBehavior\"\t\t\"0\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"1002\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"29\"\n\t\t\t\"size\"\t\t\"2000\"\n\t\t}\n\t\t\"1003\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"39\"\n\t\t\t\"size\"\t\t\"1000\"\n\t\t}\n\t\t\"1010\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"49\"\n\t\t\t\"size\"\t\t\"10\"\n\t\t\t\"dlcappid\"\t\t\"1010\"\n\t\t}\n\t}\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n}\n";

    fn build(id: &str, parts: &[(u64, &str)]) -> Build {
        Build {
            id: id.into(),
            parts: parts.iter().map(|(d, m)| (*d, m.to_string())).collect(),
            ..Default::default()
        }
    }

    fn nine() -> Build {
        build("9", &[(1002, "29"), (1003, "39"), (1010, "49")])
    }

    fn eight() -> Build {
        build("8", &[(1002, "28"), (1003, "39"), (1010, "49")])
    }

    /// Steam's list: the public branch at a build, a test one, and one with a password.
    fn list(public: &str, manifest: &str) -> AppBuilds {
        let branch = |name: &str, build: &str, password| BranchBuild {
            name: name.into(),
            build: build.into(),
            date: 1_700_000_000,
            about: String::new(),
            password,
        };
        let on = |all: &[(&str, &str)]| {
            all.iter()
                .map(|(branch, m)| DepotBuild {
                    branch: branch.to_string(),
                    manifest: m.to_string(),
                    size: 5000,
                    download: 100,
                })
                .collect()
        };
        AppBuilds {
            branches: vec![
                branch("public", public, false),
                branch("beta", "12", false),
                branch("press", "13", true),
            ],
            depots: BTreeMap::from([
                (1002, on(&[("public", manifest), ("beta", "212")])),
                (1003, on(&[("public", "39")])),
            ]),
        }
    }

    fn game(text: &str, record: Record) -> Game {
        Game {
            app: 1001,
            apps: PathBuf::from("/games/steamapps"),
            text: text.into(),
            has: installed_build(text).unwrap(),
            record,
        }
    }

    fn to(to: Target) -> Wanted {
        Wanted {
            to,
            password: None,
            keep: false,
        }
    }

    #[test]
    fn a_held_game_says_its_the_newest() {
        // on build 8, and it stays; Steam's newest is 9
        let (text, on, told) =
            claimed(RECORD, &eight(), true, None, Some(&list("9", "29"))).unwrap();
        let has = installed_build(&text).unwrap();
        assert_eq!((has.build.as_str(), has.flags), ("9", 4));
        assert_eq!(has.parts(), nine().parts);
        assert_eq!(on, Some(eight()));
        let r = Record {
            stay: true,
            on,
            told,
            ..Default::default()
        };
        // and it's still known what it really is
        assert_eq!(truth(&r, &has), eight());
        // build 10 came out: the record is written anew, the truth is the same
        let (text, on, told) = claimed(
            &text,
            &truth(&r, &has),
            true,
            None,
            Some(&list("10", "210")),
        )
        .unwrap();
        let has = installed_build(&text).unwrap();
        assert_eq!((has.build.as_str(), has.flags), ("10", 4));
        assert!(text.contains("\"AutoUpdateBehavior\"\t\t\"1\""));
        assert_eq!(on, Some(eight()));
        // let go: Steam sees build 8 again, and updates it
        let (text, on, told) = {
            let r = Record {
                on,
                told,
                ..Default::default()
            };
            claimed(
                &text,
                &truth(&r, &has),
                false,
                None,
                Some(&list("10", "210")),
            )
            .unwrap()
        };
        let has = installed_build(&text).unwrap();
        assert_eq!((has.build.as_str(), has.flags), ("8", 6));
        assert_eq!(has.parts(), eight().parts);
        assert_eq!((on, told), (None, None));
    }

    #[test]
    fn a_game_on_the_newest_is_held_with_nothing_to_hide() {
        let newest = list("9", "29");
        let (text, on, told) = claimed(RECORD, &nine(), true, None, Some(&newest)).unwrap();
        assert_eq!((on, told), (None, None));
        assert_eq!(installed_build(&text).unwrap().flags, 4);
        assert!(text.contains("\"AutoUpdateBehavior\"\t\t\"1\""));
        // a build that changes none of its depots: only the number is new
        let (text, on, _) = claimed(RECORD, &nine(), true, None, Some(&list("10", "29"))).unwrap();
        assert_eq!(on, None);
        assert_eq!(installed_build(&text).unwrap().build, "10");
        // no list: what it was told last stays
        let nines = nine();
        let (text, on, told) = claimed(RECORD, &eight(), true, Some(&nines), None).unwrap();
        assert_eq!(installed_build(&text).unwrap().build, "9");
        assert_eq!((on, told), (Some(eight()), Some(nines)));
    }

    #[test]
    fn steam_is_believed_once_it_changed_the_game() {
        let mut r = Record {
            stay: true,
            on: Some(eight()),
            told: Some(nine()),
            ..Default::default()
        };
        let has = installed_build(RECORD).unwrap();
        assert_eq!(truth(&r, &has), eight());
        // it updated the game to build 10 after all
        let ten = RECORD
            .replace("\"29\"", "\"210\"")
            .replace("\"9\"", "\"10\"");
        let has = installed_build(&ten).unwrap();
        assert_eq!(truth(&r, &has).id, "10");
        // a DLC came: the rest is as it was
        r.told.as_mut().unwrap().parts.remove(&1010);
        r.on.as_mut().unwrap().parts.remove(&1010);
        let has = installed_build(RECORD).unwrap();
        assert_eq!(truth(&r, &has), eight());
    }

    #[test]
    fn the_newest_of_a_branch() {
        let has = installed_build(RECORD).unwrap();
        let l = list("10", "210");
        let of = |b: &str| newest(&l, b, &has);
        let ten = of("").unwrap();
        // the DLC isn't in the list: it's as it is
        assert_eq!(
            ten.parts,
            build("", &[(1002, "210"), (1003, "39"), (1010, "49")]).parts
        );
        assert_eq!((ten.id.as_str(), ten.date), ("10", 1_700_000_000));
        // a depot a branch doesn't name is the public one
        assert_eq!(of("beta").unwrap().parts[&1003], "39");
        assert_eq!(of("beta").unwrap().parts[&1002], "212");
        // behind a password, Steam tells nothing
        assert_eq!(of("press"), None);
        assert_eq!(of("gone"), None);
    }

    #[test]
    fn a_build_steam_lists_has_steams_date() {
        let l = list("10", "210");
        let root = Path::new("/nowhere");
        let of = |id: &str| date_of(root, Some(&l), &build(id, &[(1002, "210")]));
        assert_eq!(of("10"), 1_700_000_000);
        // neither listed, nor its manifests here
        assert_eq!((of("8"), of("")), (0, 0));
        assert_eq!(date_of(root, None, &build("10", &[])), 0);
    }

    #[test]
    fn how_to_get_to_a_version() {
        let l = list("9", "29");
        let r = Record {
            seen: vec![nine(), eight()],
            ..Default::default()
        };
        let g = game(RECORD, r.clone());
        let of = |t: Target| way(&g, Some(&l), &to(t));
        assert_eq!(of(Target::Newest).unwrap().0, Way::There);
        assert_eq!(of(Target::Branch("public".into())).unwrap().0, Way::There);
        let join = |b: &str| Way::Steam {
            join: Some(b.into()),
        };
        assert_eq!(of(Target::Branch("beta".into())).unwrap().0, join("beta"));
        assert!(of(Target::Branch("gone".into())).is_err());
        // a password is asked for before Steam starts
        let press = to(Target::Branch("press".into()));
        assert!(way(&g, Some(&l), &press).unwrap_err().contains("password"));
        let with = Wanted {
            password: Some("x".into()),
            ..press
        };
        assert_eq!(way(&g, Some(&l), &with).unwrap(), (join("press"), None));
        // a build seen here
        assert_eq!(
            of(Target::Build("8".into())).unwrap(),
            (Way::Lay, Some(eight()))
        );
        assert_eq!(of(Target::Build("9".into())).unwrap().0, Way::There);
        assert!(of(Target::Build("7".into())).is_err());
        // by its manifests: the same one has its name
        let parts = |d: u64, m: &str| Target::Parts(BTreeMap::from([(d, m.to_string())]));
        assert_eq!(of(parts(1002, "28")).unwrap(), (Way::Lay, Some(eight())));
        let (how, other) = of(parts(1002, "25")).unwrap();
        assert_eq!((how, other.unwrap().id.as_str()), (Way::Lay, ""));
        // or a branch's, though the game never had it here
        let (how, beta) = of(parts(1002, "212")).unwrap();
        assert_eq!((how, beta.unwrap().id.as_str()), (Way::Lay, "12"));
        assert_eq!(of(parts(1002, "29")).unwrap().0, Way::There);
        assert!(of(parts(7, "1")).is_err());
        // one that's kept is taken, whichever way it's named
        let kept = Kept {
            name: "v1".into(),
            build: eight(),
            ..Default::default()
        };
        let back = Way::Back(Box::new(kept.clone()));
        let g = game(
            RECORD,
            Record {
                kept: vec![kept],
                ..r
            },
        );
        for t in [
            Target::Build("8".into()),
            parts(1002, "28"),
            Target::Kept("v1".into()),
        ] {
            assert_eq!(way(&g, Some(&l), &to(t)).unwrap().0, back);
        }
        assert!(way(&g, Some(&l), &to(Target::Kept("v2".into()))).is_err());
        // held on 8, with the newest one known: back to it is Steam's work
        let g = game(
            RECORD,
            Record {
                stay: true,
                on: Some(eight()),
                told: Some(nine()),
                ..Default::default()
            },
        );
        let (how, newest) = way(&g, Some(&l), &to(Target::Newest)).unwrap();
        assert_eq!(how, Way::Steam { join: None });
        assert_eq!(newest.unwrap().id, "9");
        let (how, _) = way(&g, Some(&l), &to(parts(1002, "29"))).unwrap();
        assert_eq!(how, Way::Steam { join: None });
    }

    #[test]
    fn what_changes_between_two_builds() {
        let has = installed_build(RECORD).unwrap();
        let change = |depot: u64, from: &str, to: Option<&str>| Change {
            depot,
            from: from.into(),
            to: to.map(str::to_string),
        };
        assert_eq!(
            changes(&has, &nine(), &eight()),
            [change(1002, "29", Some("28"))]
        );
        // a depot the older build didn't have goes; a DLC's stays
        let seven = build("7", &[(1002, "27")]);
        assert_eq!(
            changes(&has, &nine(), &seven),
            [change(1002, "29", Some("27")), change(1003, "39", None)]
        );
        // and comes back
        let on = build("7", &[(1002, "27"), (1003, ""), (1010, "49")]);
        assert_eq!(
            changes(&has, &on, &nine()),
            [change(1002, "27", Some("29")), change(1003, "", Some("39"))]
        );
        assert!(changes(&has, &on, &seven).is_empty());
        // what it can download at the most, when all of it is in Steam's list
        let l = list("9", "29");
        assert_eq!(most(&changes(&has, &on, &nine()), Some(&l)), Some(200));
        assert_eq!(most(&changes(&has, &nine(), &eight()), Some(&l)), None);
    }
}
