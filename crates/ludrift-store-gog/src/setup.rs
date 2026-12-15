//! What GOG's games want done once in their Windows folder before they start: GOG Galaxy would do it
//! when it installs them. A game's build says what (gogdl keeps that description): a script that
//! GOG's own small program runs ("script interpreter": it copies settings files, writes registry
//! values), or for older builds a setup program the game brings; and the Windows components it needs.
//!
//! Visual C++ and DirectX are in every game's folder already (`ludrift-runtimes`' prepared prefix),
//! .NET is Proton's own. GOG gives the rest (PhysX, XNA, OpenAL…), which is kept in
//! `<Runtimes>/tools/gog` for the next game.

use ludrift_core::{LaunchCommand, files, text};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// GOG's name for its script program, among its components.
const SCRIPTS: &str = "ISI";
/// In a game's folder: where gogdl puts what only the setup needs.
const SUPPORT: &str = "gog-support";
/// In it: touched by a repair, which may put back files the setup changed.
const AGAIN: &str = ".setup-again";

/// gogdl's description of an installed build.
fn manifest(gogdl: &Path, id: &str) -> Option<Value> {
    let file = gogdl.join("heroic_gogdl/manifests").join(id);
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// What tells a setup that was done from one that has to be: the build, and the last repair.
/// `None`: this game needs none (`prepared`: the prefix has Visual C++ and DirectX already).
pub fn key(gogdl: &Path, id: &str, dir: &Path, prepared: bool) -> Option<String> {
    let m = manifest(gogdl, id)?;
    if commands(&m, id, dir, Path::new("")).is_empty() && components(&m, prepared).is_empty() {
        return None;
    }
    let build = super::build_of(dir, id.parse().ok()?)
        .or_else(|| Some(m["product"]["timestamp"].as_u64()?.to_string()))
        .unwrap_or_default();
    let repaired = std::fs::metadata(dir.join(SUPPORT).join(AGAIN))
        .and_then(|f| f.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!("gog {id} {build} {repaired}"))
}

/// After a repair: the setup has to run again.
pub fn again(dir: &Path) {
    let support = dir.join(SUPPORT);
    if support.is_dir() {
        let _ = std::fs::write(support.join(AGAIN), "");
    }
}

/// Downloads some of GOG's components into a folder.
pub type Fetch<'a> = &'a dyn Fn(&[String], &Path) -> Result<(), String>;

/// The steps of a game's setup; what they need is downloaded first. `prepared`: the prefix has
/// Visual C++ and DirectX already.
pub fn steps(
    gogdl_dir: &Path,
    id: &str,
    dir: &Path,
    tools: &Path,
    prepared: bool,
    fetch: Fetch,
) -> Result<Vec<LaunchCommand>, String> {
    let m = manifest(gogdl_dir, id).ok_or("There's no record of its install.")?;
    let there = tools.join("gog");
    let mut want = components(&m, prepared);
    if m["scriptInterpreter"] == true {
        want.push(SCRIPTS.into());
    }
    if !want.is_empty() {
        fetch(&want, &there)?;
    }
    let list: Value = std::fs::read_to_string(there.join(".gogdl-redist-manifest"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let mut out: Vec<LaunchCommand> = want
        .iter()
        .filter(|w| *w != SCRIPTS)
        .filter_map(|w| component(&list, w, &there))
        .collect();
    let scripts = there.join("__redist/ISI/scriptinterpreter.exe");
    out.extend(commands(&m, id, dir, &scripts));
    Ok(out)
}

/// A path as Windows programs see it: Wine shows the whole drive as Z:.
fn windows(path: &Path) -> String {
    format!("Z:{}", path.display().to_string().replace('/', "\\"))
}

/// The setup programs of a build: one for the game, one for each DLC that's here.
fn commands(m: &Value, id: &str, dir: &Path, scripts: &Path) -> Vec<LaunchCommand> {
    let language = m["HGLInstallLanguage"].as_str().unwrap_or("en-US");
    let named = english_name(language);
    let support = dir.join(SUPPORT);
    let step = |program: PathBuf, product: &str, named: &str, more: &[String]| {
        let build = product
            .parse()
            .ok()
            .and_then(|p| super::build_of(dir, p))
            .or_else(|| m["buildId"].as_str().map(str::to_string))
            .or_else(|| Some(m["product"]["timestamp"].as_u64()?.to_string()))
            .unwrap_or_default();
        let mut cmd = LaunchCommand::new(program);
        cmd.args = vec![
            "/VERYSILENT".into(),
            format!("/DIR={}", windows(dir)),
            format!("/Language={named}"),
            format!("/LANG={named}"),
            format!("/ProductId={product}"),
            "/galaxyclient".into(),
            format!("/buildId={build}"),
            "/versionName=1".into(),
            format!("/lang-code={language}"),
        ];
        cmd.args.extend(more.iter().cloned());
        // the first is how GOG's programs spell it
        cmd.args
            .extend(["/nodesktopshorctut".into(), "/nodesktopshortcut".into()]);
        cmd.working_dir = Some(dir.to_path_buf());
        cmd
    };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    // builds of the first kind
    let mut out: Vec<LaunchCommand> = list(&m["product"]["support_commands"])
        .iter()
        .filter(|c| {
            list(&c["languages"])
                .iter()
                .any(|l| l == "Neutral" || l == named)
        })
        .filter_map(|c| {
            let product = c["gameID"].as_str()?;
            let program = files::find(&support.join(product), c["executable"].as_str()?)?;
            Some(step(program, product, &named.to_lowercase(), &[]))
        })
        .collect();
    for p in list(&m["products"]) {
        let Some(product) = p["productId"].as_str() else {
            continue;
        };
        // a DLC that isn't installed has no description here
        if product != id && !dir.join(format!("goggame-{product}.info")).is_file() {
            continue;
        }
        if m["scriptInterpreter"] == true {
            if dir.join(format!("goggame-{product}.script")).is_file() {
                let from = format!("/supportDir={}", windows(&support));
                out.push(step(scripts.to_path_buf(), product, named, &[from]));
            }
        } else if let Some(program) = p["temp_executable"]
            .as_str()
            .and_then(|e| files::find(&support.join(product), e))
        {
            out.push(step(program, product, &named.to_lowercase(), &[]));
        }
    }
    out
}

/// A language as GOG's programs name it.
fn english_name(code: &str) -> &'static str {
    match code.split('-').next().unwrap_or(code) {
        "de" => "German",
        "es" => "Spanish",
        "fr" => "French",
        "it" => "Italian",
        "ja" => "Japanese",
        "ko" => "Korean",
        "pl" => "Polish",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "zh" => "Chinese",
        _ => "English",
    }
}

/// The components GOG says a game needs that Ludrift installs (`prepared`: Visual C++ and DirectX
/// are in the prefix already).
fn components(m: &Value, prepared: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let second = m["dependencies"].as_array().into_iter().flatten();
    let first = m["product"]["depots"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| &d["redist"]);
    for name in second.chain(first).filter_map(Value::as_str) {
        let here = (prepared
            && ((name.starts_with("MSVC20") && !name.starts_with("MSVC2026"))
                || ["DirectX", "UE4REDIST"].contains(&name)))
            // Proton's own .NET; installing Microsoft's over it breaks more than it helps
            || ["dotNet3", "dotNet4"].iter().any(|n| name.starts_with(n))
            // what GOG puts in the game's folder itself, and a PDF reader
            || ["DOSB", "DOSb", "nGlide", "ScummVM"].iter().any(|n| name.starts_with(n))
            || ["Foxit", "SuspendLauncher", "language_setup"].contains(&name)
            || name == SCRIPTS;
        if !here && !out.iter().any(|o| o == name) {
            out.push(name.into());
        }
    }
    out
}

/// How a component is installed, from GOG's list of them.
fn component(list: &Value, name: &str, there: &Path) -> Option<LaunchCommand> {
    let c = list["depots"]
        .as_array()?
        .iter()
        .find(|d| d["dependencyId"] == name)?;
    let file = files::find(there, c["executable"]["path"].as_str()?)?;
    let mut args = text::words(c["executable"]["arguments"].as_str().unwrap_or_default());
    let mut cmd = if file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("msi"))
    {
        args.splice(0..0, ["/i".to_string(), windows(&file)]);
        // "passive" shows a window
        for a in args.iter_mut().filter(|a| *a == "/passive") {
            *a = "/qn".into();
        }
        LaunchCommand::new("C:\\windows\\system32\\msiexec.exe")
    } else {
        LaunchCommand::new(&file)
    };
    cmd.args = args;
    cmd.working_dir = file.parent().map(Path::to_path_buf);
    Some(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Game {
        d: tempfile::TempDir,
    }

    impl Game {
        fn new(id: &str, manifest: &Value) -> Game {
            let d = tempfile::tempdir().unwrap();
            let m = d.path().join("gogdl/heroic_gogdl/manifests");
            std::fs::create_dir_all(&m).unwrap();
            std::fs::write(m.join(id), manifest.to_string()).unwrap();
            let g = Game { d };
            std::fs::create_dir_all(g.dir().join(SUPPORT)).unwrap();
            g.file(
                &format!("goggame-{id}.info"),
                &json!({"buildId": "520953"}).to_string(),
            );
            g
        }

        fn gogdl(&self) -> PathBuf {
            self.d.path().join("gogdl")
        }

        fn dir(&self) -> PathBuf {
            self.d.path().join("Game")
        }

        fn file(&self, name: &str, text: &str) {
            let f = self.dir().join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
    }

    #[test]
    fn a_scripted_game_runs_gogs_program_for_each_part_that_is_here() {
        let m = json!({"version": 2, "scriptInterpreter": true, "buildId": "1",
            "HGLInstallLanguage": "en-US", "dependencies": ["DOSBox074_2CS", "MSVC2017", "DirectX"],
            "products": [{"productId": "12"}, {"productId": "13"}, {"productId": "14"}]});
        let g = Game::new("12", &m);
        assert_eq!(
            key(&g.gogdl(), "12", &g.dir(), true),
            None,
            "no script, nothing to do"
        );
        // a prefix without Visual C++ and DirectX has their installs to do
        assert!(key(&g.gogdl(), "12", &g.dir(), false).is_some());
        g.file("goggame-12.script", "{}");
        g.file("goggame-13.info", "{}");
        g.file("goggame-13.script", "{}");
        let k = key(&g.gogdl(), "12", &g.dir(), true).unwrap();
        assert_eq!(k, "gog 12 520953 0");
        let tools = g.d.path().join("tools");
        let asked = std::cell::RefCell::new(Vec::new());
        let steps = steps(&g.gogdl(), "12", &g.dir(), &tools, true, &|want, to| {
            asked.borrow_mut().extend(want.to_vec());
            assert_eq!(to, tools.join("gog"));
            Ok(())
        })
        .unwrap();
        assert_eq!(*asked.borrow(), ["ISI"], "the rest is there already");
        assert_eq!(steps.len(), 2, "the game and its one DLC");
        assert!(
            steps[0]
                .program
                .ends_with("__redist/ISI/scriptinterpreter.exe")
        );
        let has = |a: &str| steps[0].args.iter().any(|x| x == a);
        assert!(has("/ProductId=12") && has("/buildId=520953") && has("/Language=English"));
        let dir = g.dir().display().to_string().replace('/', "\\");
        assert!(has(&format!("/DIR=Z:{dir}")));
        assert!(has(&format!("/supportDir=Z:{dir}\\gog-support")));
        assert!(steps[1].args.contains(&"/ProductId=13".to_string()));
        // a repair may undo it
        again(&g.dir());
        assert_ne!(key(&g.gogdl(), "12", &g.dir(), true).unwrap(), k);
    }

    #[test]
    fn older_builds_bring_their_own_setup() {
        let m = json!({"version": 2, "products": [
            {"productId": "7", "temp_executable": "galaxy_nexus_2.3.0.15.exe"}]});
        let g = Game::new("7", &m);
        g.file("gog-support/7/Galaxy_nexus_2.3.0.15.exe", "MZ");
        let c = commands(&m, "7", &g.dir(), Path::new(""));
        assert!(c[0].program.ends_with("7/Galaxy_nexus_2.3.0.15.exe"));
        assert!(c[0].args.contains(&"/LANG=english".to_string()));

        let m = json!({"version": 1, "product": {"timestamp": 99, "depots": [
                {"redist": "DOSBox074"}, {"redist": "PHYSXLEGACY"}],
            "support_commands": [
                {"languages": ["Neutral"], "gameID": "8", "executable": "/galaxy_dark.exe"},
                {"languages": ["French"], "gameID": "8", "executable": "/galaxy_dark.exe"}]}});
        let g = Game::new("8", &m);
        g.file("gog-support/8/galaxy_dark.exe", "MZ");
        let c = commands(&m, "8", &g.dir(), Path::new(""));
        assert_eq!(c.len(), 1);
        assert_eq!(components(&m, true), ["PHYSXLEGACY"]);
        // a prefix without Visual C++ and DirectX gets GOG's
        let m = json!({"dependencies": ["MSVC2015", "DirectX", "PHYSXLEGACY"]});
        assert_eq!(components(&m, true), ["PHYSXLEGACY"]);
        assert_eq!(
            components(&m, false),
            ["MSVC2015", "DirectX", "PHYSXLEGACY"]
        );
    }

    #[test]
    fn components_are_installed_as_gog_says() {
        let d = tempfile::tempdir().unwrap();
        for f in ["PHYSX/PhysX.exe", "XNA/xnafx31_redist.msi"] {
            let f = d.path().join("__redist").join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let list = json!({"depots": [
            {"dependencyId": "PHYSX", "executable": {"path": "__redist/PHYSX/PhysX.exe", "arguments": "-s"}},
            {"dependencyId": "XNA", "executable": {"path": "__redist/XNA/xnafx31_redist.msi", "arguments": "/qn"}},
            {"dependencyId": "gone", "executable": {"path": "", "arguments": ""}}]});
        let c = component(&list, "PHYSX", d.path()).unwrap();
        assert_eq!(c.args, ["-s"]);
        let c = component(&list, "XNA", d.path()).unwrap();
        assert!(c.program.to_string_lossy().ends_with("msiexec.exe"));
        assert_eq!(c.args[0], "/i");
        assert!(c.args[1].starts_with("Z:\\") && c.args[1].ends_with("xnafx31_redist.msi"));
        assert_eq!(c.args[2], "/qn");
        assert!(component(&list, "gone", d.path()).is_none());
        assert!(component(&list, "unknown", d.path()).is_none());
    }
}
