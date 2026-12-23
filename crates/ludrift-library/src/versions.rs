//! A game's other versions: what there is, putting another one in place, and the two things the user
//! can hold: the version a game stays on, and its files, which then aren't checked.
//!
//! The stores do the work ([`ludrift_core::versions::Versions`]); a change stands in the line of
//! downloads like any other ([`crate::care`]). Every build a refresh finds is remembered, so the one
//! before an update can be asked for again.

use crate::care::{self, Work};
use crate::model::{Copy, GameInfo};
use crate::{changed, db, failed, launch, queries, with_game};
use ludrift_core::beside::{self, Beside};
use ludrift_core::versions::{
    self as known, Build, Listed, Plan, Record, Target, Versions, Wanted, pasted,
};
use ludrift_core::{ActionError, Context, Registrar, Safety, Store, StoreGame, action};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy, for a game owned on several stores.
    store: Option<String>,
    /// GOG: a branch's password, to see its builds too. It isn't kept.
    password: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GameInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy, for a game owned on several stores.
    store: Option<String>,
}

/// Which version. One of newest, branch, build, manifest and kept.
#[derive(Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SwitchInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy, for a game owned on several stores.
    #[serde(skip_serializing_if = "Option::is_none")]
    store: Option<String>,
    /// The newest version of the branch the game is on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    newest: bool,
    /// A branch, at its newest version ("public": the one everybody gets).
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    /// A build from versions.list, by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<String>,
    /// Steam: a manifest's number, SteamDB's address of one, or a `download_depot` line; one a line,
    /// for a build with several depots. Depots not named stay as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
    /// The depot of a manifest given as a number only.
    #[serde(skip_serializing_if = "Option::is_none")]
    depot: Option<u64>,
    /// A version kept beside the game, by its name in versions.list.
    #[serde(skip_serializing_if = "Option::is_none")]
    kept: Option<String>,
    /// The branch's password, for one that needs it. It isn't kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<String>,
    /// Keep the version that's there now, to go back to it at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HoldInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy, for a game owned on several stores.
    store: Option<String>,
    /// It stays on the version it has: nothing updates it, and it still starts.
    stay: Option<bool>,
    /// Its files are neither checked nor put right.
    unchecked: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy, for a game owned on several stores.
    store: Option<String>,
    /// The kept version, by its name in versions.list. Left out: what an unfinished change left.
    kept: Option<String>,
}

/// A version kept beside a game, as it's shown.
#[derive(Debug, PartialEq, Serialize)]
struct Kept {
    name: String,
    build: Build,
    bytes: u64,
    at: u64,
    folder: PathBuf,
}

/// Everything about a game's versions.
#[derive(Debug, Default, Serialize)]
struct Shown {
    game: String,
    store: Option<String>,
    /// Why there are no versions to choose from: "own" (one of the user's own games), "away" (it isn't
    /// installed), or the store's id.
    unsupported: Option<String>,
    /// It stays on the version it has.
    stay: bool,
    /// Its files aren't checked.
    unchecked: bool,
    kept: Vec<Kept>,
    /// What an unfinished change left, in bytes.
    left: Option<u64>,
    #[serde(flatten)]
    listed: Listed,
}

/// What a hold is now.
#[derive(Debug, PartialEq, Serialize)]
struct Held {
    stay: bool,
    unchecked: bool,
}

/// What is wanted, from what was asked. (`Err`: it doesn't say one thing.)
fn target(i: &SwitchInput) -> Result<Target, String> {
    let mut all = Vec::new();
    if i.newest {
        all.push(Target::Newest);
    }
    if let Some(b) = &i.branch {
        let public = b.trim().eq_ignore_ascii_case("public");
        all.push(Target::Branch(match public {
            true => String::new(),
            false => b.trim().to_string(),
        }));
    }
    all.extend(i.build.clone().map(Target::Build));
    all.extend(i.kept.clone().map(Target::Kept));
    if let Some(text) = &i.manifest {
        all.push(Target::Parts(parts(text, i.depot)?));
    }
    match <[Target; 1]>::try_from(all) {
        Ok([one]) => Ok(one),
        Err(_) => Err("Say one of newest, branch, build, manifest or kept.".into()),
    }
}

/// The manifests in what someone pasted, one a line. `depot`: the one meant where a line doesn't say.
fn parts(text: &str, depot: Option<u64>) -> Result<BTreeMap<u64, String>, String> {
    let mut out = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let p = pasted(line).ok_or_else(|| {
            let start: String = line.chars().take(80).collect();
            format!("There's no manifest number in “{start}”.")
        })?;
        let depot = p
            .depot
            .or(depot)
            .ok_or("Which depot is that manifest of?")?;
        if out.insert(depot, p.manifest).is_some() {
            return Err(format!("Two manifests for depot {depot}: one is enough."));
        }
    }
    match out.is_empty() {
        true => Err("There's no manifest number in it.".into()),
        false => Ok(out),
    }
}

/// The installed copy that's meant.
fn copy_of(info: &GameInfo, store: Option<&str>) -> Option<Copy> {
    launch::pick_copy(info, store).ok().filter(|c| c.installed)
}

/// Why a store has no versions to choose from.
fn unsupported(copy: Option<&Copy>) -> String {
    match copy.map(|c| c.store.as_str()) {
        None => "away".into(),
        Some("custom") => "own".into(),
        Some(store) => store.into(),
    }
}

/// The game's name, its installed copy and that copy's store, for something about its versions.
fn of(
    cx: &Context,
    game: i64,
    store: Option<&str>,
) -> Result<(String, Copy, Arc<dyn Store>), String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let name = info.summary.name.clone();
    let copy = copy_of(&info, store).ok_or_else(|| format!("{name} isn't installed."))?;
    let s = cx.engine().store(&copy.store).cloned();
    let s = s.filter(|s| s.versions().is_some());
    let s = s.ok_or_else(|| format!("{name} has no other versions to choose from."))?;
    Ok((name, copy, s))
}

fn list(cx: &Context, i: &ListInput) -> Result<Shown, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, queries::find(&conn, &i.game)?)?;
    let copy = copy_of(&info, i.store.as_deref());
    let mut out = Shown {
        game: info.summary.name.clone(),
        store: copy.as_ref().map(|c| c.store.clone()),
        ..Default::default()
    };
    let store = copy.as_ref().and_then(|c| cx.engine().store(&c.store));
    let (Some(copy), Some(v)) = (&copy, store.and_then(|s| s.versions())) else {
        out.unsupported = Some(unsupported(copy.as_ref()));
        return Ok(out);
    };
    let id = &copy.store_id;
    note(&copy.store, id, v);
    out.listed = v.list(id, i.password.as_deref())?;
    let r = known::record(&copy.store, id);
    (out.stay, out.unchecked) = (r.stay, r.unchecked);
    out.left = v.left(id);
    out.kept = r.kept.into_iter().map(shown).collect();
    Ok(out)
}

fn updates(cx: &Context, i: &GameInput) -> Result<Value, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let game = queries::find(&conn, &i.game)?;
    let (name, copy, store) = of(cx, game, i.store.as_deref())?;
    let all = match store.versions() {
        Some(v) => v.updates(&copy.store_id)?,
        None => Vec::new(),
    };
    Ok(json!({ "game": name, "updates": all }))
}

fn shown(k: known::Kept) -> Kept {
    Kept {
        name: k.name,
        build: k.build,
        bytes: k.bytes,
        at: k.at,
        folder: k.folder,
    }
}

/// Remembers the build that's there, when it's another than the last time.
fn note(store: &str, id: &str, v: &dyn Versions) {
    let Some(mut now) = v.now(id) else {
        return;
    };
    let seen = known::record(store, id).seen;
    if seen.first().is_some_and(|b| b.same(&now)) {
        return;
    }
    now.date = v.date(id, &now);
    if let Err(e) = known::change(store, id, |r| r.saw(&now)) {
        eprintln!("ludrift: the versions of {store}:{id}: {e}");
    }
}

/// A store's games were read: their builds are remembered, and one that stays on its version has no
/// update waiting.
pub(crate) fn look(store: &dyn Store, games: &mut [StoreGame]) {
    let Some(v) = store.versions() else {
        return;
    };
    for g in games.iter_mut().filter(|g| g.installed) {
        note(store.id(), &g.id, v);
        if known::record(store.id(), &g.id).stay {
            g.update = None;
        }
    }
}

/// Whether a piece of work may be done to a game: not what the user holds.
pub(crate) fn allows(name: &str, copy: &Copy, store: &dyn Store, work: Work) -> Result<(), String> {
    let Some(v) = store.versions() else {
        return Ok(());
    };
    let r = known::record(&copy.store, &copy.store_id);
    match refusal(name, store.name(), &r, v.checks_held(), work) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Why it isn't done. `checks_held`: see [`Versions::checks_held`].
fn refusal(name: &str, store: &str, r: &Record, checks_held: bool, work: Work) -> Option<String> {
    match work {
        Work::Update if r.stay => Some(format!(
            "{name} stays on its version. To update it, turn that off in its settings, under Versions."
        )),
        Work::Repair if r.unchecked => Some(format!(
            "The files of {name} aren't checked: that's turned off in its settings, under Versions."
        )),
        Work::Repair if !checks_held && (r.stay || r.on.is_some()) => Some(format!(
            "{name} stays on its version, and {store} only checks the newest one: it would put that in its place. Nothing was changed."
        )),
        _ => None,
    }
}

/// Ends a change of version that a crash cut in two. Before anything is done with the game.
pub(crate) fn mend(store: &dyn Store, id: &str) -> Result<(), String> {
    store.versions().map_or(Ok(()), |v| v.mend(id))
}

/// Does a store's work on a game's files, and remembers when it wrote there while other versions are
/// kept: a file of another time is the player's, and goes along with a version that comes back.
pub(crate) fn noting_writes<T>(copy: &Copy, work: Work, f: impl FnOnce() -> T) -> T {
    if !matches!(work, Work::Update | Work::Repair | Work::Switch) {
        return f();
    }
    let from = beside::now();
    let out = f();
    let (store, id) = (&copy.store, &copy.store_id);
    if !known::record(store, id).kept.is_empty()
        && let Err(e) = known::change(store, id, |r| r.written.push((from, beside::now())))
    {
        eprintln!("ludrift: the versions of {store}:{id}: {e}");
    }
    out
}

/// What's beside an installed game goes with it: kept versions, and one that was begun. Its builds
/// stay known.
pub(crate) fn forget(copy: &Copy) {
    let (store, id) = (&copy.store, &copy.store_id);
    let r = known::record(store, id);
    for k in &r.kept {
        if let Err(e) = beside::delete_kept(&k.folder) {
            eprintln!("ludrift: a kept version of {store}:{id}: {e}");
        }
    }
    if let Some(b) = copy.install_dir.as_deref().and_then(|d| Beside::of(d).ok()) {
        b.clear();
    }
    let only_seen = |r: &mut Record| {
        *r = Record {
            seen: std::mem::take(&mut r.seen),
            ..Default::default()
        };
    };
    if r != Record::default()
        && let Err(e) = known::change(store, id, only_seen)
    {
        eprintln!("ludrift: the versions of {store}:{id}: {e}");
    }
}

/// A game is somewhere else now: a version begun beside its old place is of no use. Kept ones stay
/// there, and still come back.
pub(crate) fn moved(copy: &Copy) {
    if let Some(b) = copy.install_dir.as_deref().and_then(|d| Beside::of(d).ok()) {
        b.drop_next();
    }
}

/// What a finished change came to, in a sentence, and whether the game stays there.
pub(crate) fn arrived(copy: &Copy) -> (String, bool) {
    let r = known::record(&copy.store, &copy.store_id);
    let on = r.seen.first().cloned().unwrap_or_default().called();
    let more = if r.stay { " It stays on it." } else { "" };
    (format!("Now on {on}.{more}"), r.stay)
}

/// What a switch is asked to do, and what asks for it again after Ludrift was closed.
pub(crate) struct Switch {
    pub wanted: Wanted,
    /// Without the password: it's asked for again.
    pub again: Value,
}

fn plan(cx: &Context, i: &SwitchInput) -> Result<Plan, ActionError> {
    let to = target(i).map_err(ActionError::BadInput)?;
    let id = with_game(&i.game, |_, id| Ok(id))?;
    let (_, copy, store) = of(cx, id, i.store.as_deref()).map_err(failed)?;
    let wanted = Wanted {
        to,
        password: i.password.clone(),
        keep: i.keep,
    };
    let v = store
        .versions()
        .ok_or_else(|| failed("no versions".into()))?;
    v.plan(&copy.store_id, &wanted).map_err(failed)
}

fn switch(cx: &Context, i: &SwitchInput) -> Result<care::Done, ActionError> {
    let to = target(i).map_err(ActionError::BadInput)?;
    let id = with_game(&i.game, |_, id| Ok(id))?;
    let (_, copy, _) = of(cx, id, i.store.as_deref()).map_err(failed)?;
    let again = SwitchInput {
        game: format!("#{id}"),
        store: Some(copy.store.clone()),
        password: None,
        ..i.clone()
    };
    let change = Switch {
        wanted: Wanted {
            to,
            password: i.password.clone().filter(|p| !p.is_empty()),
            keep: i.keep,
        },
        again: serde_json::to_value(again).map_err(|e| failed(e.to_string()))?,
    };
    care::switch(cx, id, &copy.store, &change).map_err(failed)
}

fn hold(cx: &Context, i: &HoldInput) -> Result<Held, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let game = queries::find(&conn, &i.game)?;
    let (_, copy, store) = of(cx, game, i.store.as_deref())?;
    let (s, id) = (copy.store.as_str(), copy.store_id.as_str());
    let (was, now) = known::change(s, id, |r| {
        let was = r.stay;
        r.stay = i.stay.unwrap_or(r.stay);
        r.unchecked = i.unchecked.unwrap_or(r.unchecked);
        let (stay, unchecked) = (r.stay, r.unchecked);
        (was, Held { stay, unchecked })
    })?;
    if was == now.stay {
        return Ok(now);
    }
    if let Some(v) = store.versions() {
        v.stays(id);
    }
    if now.stay {
        conn.execute(
            "UPDATE entries SET update_version = NULL WHERE store = ?1 AND store_id = ?2",
            [s, id],
        )
        .map_err(|e| e.to_string())?;
        changed(cx, Some(game));
    } else {
        // whether there's an update only its store can tell
        let _ = cx.call("library.refresh", Value::Null);
    }
    Ok(now)
}

fn delete(cx: &Context, i: &DeleteInput) -> Result<Value, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let game = queries::find(&conn, &i.game)?;
    let (name, copy, store) = of(cx, game, i.store.as_deref())?;
    let _hold = care::Hold::on(game, &name, Work::Switch)?;
    let (s, id) = (copy.store.as_str(), copy.store_id.as_str());
    let Some(kept) = &i.kept else {
        let bytes = store.versions().and_then(|v| v.left(id));
        store.versions().map_or(Ok(()), |v| v.discard(id))?;
        return Ok(json!({ "game": name, "bytes": bytes }));
    };
    let all = known::record(s, id).kept;
    let k = all
        .iter()
        .find(|k| k.name == *kept)
        .ok_or("That version isn't there any more.")?;
    beside::delete_kept(&k.folder)?;
    known::change(s, id, |r| {
        r.kept.retain(|x| x.name != k.name);
        if r.kept.is_empty() {
            r.written.clear();
        }
    })?;
    Ok(json!({ "game": name, "bytes": k.bytes }))
}

pub(crate) fn register(r: &mut Registrar) {
    r.action(action(
        "versions.list",
        "An installed game's versions: the build it has, its branches, older builds, the ones kept beside it, whether it stays on its version, and what its store can do about them (it may use the network).",
        Safety::Reads,
        |cx, i: ListInput| list(cx, &i).map_err(failed),
    ));
    r.action(action(
        "versions.updates",
        "The updates an installed Steam game had, the newest first: each build's number, its day, and the page on SteamDB that has its manifests for versions.switch (it uses the network, once a day for a game).",
        Safety::Reads,
        |cx, i: GameInput| updates(cx, &i).map_err(failed),
    ));
    r.action(action(
        "versions.plan",
        "What changing a game's version comes to, before it's done: the build, how much is downloaded when that's known, and the free space. Changes nothing.",
        Safety::Reads,
        |cx, i: SwitchInput| plan(cx, &i),
    ));
    r.action(action(
        "versions.switch",
        "Puts another version of an installed game in its place: a branch, an older build, the newest, or one kept beside it. It's made beside the game and takes its place once it's whole; saves come along (it may take long; progress shows in Downloads). On an older build the game then stays on its version.",
        Safety::Changes,
        |cx, i: SwitchInput| switch(cx, &i),
    ));
    r.action(action(
        "versions.hold",
        "Has a game stay on the version it has (nothing updates it, and it still starts), or not have its files checked. Left out: as it is.",
        Safety::Changes,
        |cx, i: HoldInput| hold(cx, &i).map_err(failed),
    ));
    r.action(action(
        "versions.delete",
        "Deletes a version kept beside a game, or what an unfinished change of version left. The game itself stays.",
        Safety::Changes,
        |cx, i: DeleteInput| delete(cx, &i).map_err(failed),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "9024089880317800404";
    const TWO: &str = "6522350665639726079";

    fn asks(f: impl FnOnce(&mut SwitchInput)) -> Result<Target, String> {
        let mut i = SwitchInput::default();
        f(&mut i);
        target(&i)
    }

    #[test]
    fn one_version_is_asked_for() {
        assert_eq!(asks(|i| i.newest = true), Ok(Target::Newest));
        let branch = |b: &str| asks(|i| i.branch = Some(b.into()));
        assert_eq!(branch(" beta "), Ok(Target::Branch("beta".into())));
        assert_eq!(branch("Public"), Ok(Target::Branch(String::new())));
        let build = asks(|i| i.build = Some("55".into()));
        assert_eq!(build, Ok(Target::Build("55".into())));
        assert!(asks(|_| ()).is_err());
        let two = asks(|i| (i.newest, i.build) = (true, Some("55".into())));
        assert!(two.is_err());
    }

    #[test]
    fn manifests_as_they_are_pasted() {
        let of = |text: &str, depot| parts(text, depot).map(|p| p.into_iter().collect::<Vec<_>>());
        assert_eq!(of(ONE, Some(1002)), Ok(vec![(1002, ONE.to_string())]));
        assert!(of(ONE, None).is_err());
        let lines = format!(
            "download_depot 1001 1002 {ONE}\n\n https://steamdb.info/depot/1003/history/?changeid=M:{TWO}\n"
        );
        let both = vec![(1002, ONE.to_string()), (1003, TWO.to_string())];
        // the line's own depot counts, not the one that was chosen
        assert_eq!(of(&lines, Some(1005)), Ok(both));
        assert!(of(&format!("{ONE}\n{TWO}"), Some(1002)).is_err());
        assert!(of("the one from May", Some(1002)).is_err());
        assert!(of(" \n", Some(1002)).is_err());
    }

    #[test]
    fn what_asks_again_has_no_password() {
        let i = SwitchInput {
            game: "#1".into(),
            branch: Some("beta".into()),
            keep: true,
            ..Default::default()
        };
        let again = serde_json::to_value(i).unwrap();
        assert_eq!(
            again,
            json!({ "game": "#1", "branch": "beta", "keep": true })
        );
        // and it's understood again
        assert!(serde_json::from_value::<SwitchInput>(again).is_ok());
    }

    #[test]
    fn what_is_held_isnt_done() {
        let of = |r: &Record, checks, work| refusal("Portal", "Steam", r, checks, work).is_some();
        let free = Record::default();
        let stays = Record {
            stay: true,
            ..Default::default()
        };
        let unchecked = Record {
            unchecked: true,
            ..Default::default()
        };
        // let go of its older version, but not updated yet: a check would do that
        let older = Record {
            on: Some(Build::default()),
            ..Default::default()
        };
        for work in [Work::Update, Work::Repair, Work::Move, Work::Uninstall] {
            assert!(!of(&free, false, work), "{work:?}");
        }
        assert!(of(&stays, true, Work::Update));
        assert!(!of(&stays, true, Work::Repair));
        assert!(of(&stays, false, Work::Repair));
        assert!(of(&older, false, Work::Repair));
        assert!(!of(&older, false, Work::Update));
        assert!(of(&unchecked, true, Work::Repair));
        assert!(!of(&unchecked, true, Work::Update));
        for work in [Work::Move, Work::Uninstall, Work::Switch, Work::Install] {
            assert!(!of(&stays, false, work), "{work:?}");
        }
    }

    #[test]
    fn games_without_versions_say_why() {
        let copy = |store: &str| Copy {
            store: store.into(),
            ..Default::default()
        };
        assert_eq!(unsupported(None), "away");
        assert_eq!(unsupported(Some(&copy("custom"))), "own");
        assert_eq!(unsupported(Some(&copy("twintail"))), "twintail");
    }
}
