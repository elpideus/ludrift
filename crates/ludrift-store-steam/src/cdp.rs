//! Driving Ludrift's own Steam through its interface's debugging port (Chrome DevTools Protocol on
//! localhost:8080), the way Decky Loader does: Steam's interface is a web page with `SteamClient`
//! calls, so Ludrift can install a game into its own folder with no dialog.
//!
//! The port opens only when Steam starts with `.cef-enable-remote-debugging` in its folder, and
//! Ludrift starts Steam that way only inside its private network ([`crate::private_net`]): the
//! port exists nowhere else. These calls run in Ludrift's bridge program, inside that network.

use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

pub const PORT: u16 = 8080;
const FLAG: &str = ".cef-enable-remote-debugging";

/// Makes the next start of the Steam at `root` open the port.
pub fn enable(root: &Path) -> Result<(), String> {
    std::fs::write(root.join(FLAG), b"").map_err(|e| format!("{}: {e}", root.display()))
}

/// The next start won't open it.
pub fn disable(root: &Path) {
    let _ = std::fs::remove_file(root.join(FLAG));
}

/// The pages Steam's interface shows: their websocket addresses.
fn pages() -> Result<Vec<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .into();
    let text = agent
        .get(format!("http://127.0.0.1:{PORT}/json"))
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("Steam's interface didn't answer: {e}"))?;
    let list: Value =
        serde_json::from_str(&text).map_err(|_| "Steam's interface sent no list".to_string())?;
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "page")
        .filter_map(|t| t["webSocketDebuggerUrl"].as_str().map(str::to_string))
        .collect())
}

/// Runs JavaScript in one of Steam's pages and gives its result (promises are awaited).
pub fn eval(page: &str, expression: &str) -> Result<Value, String> {
    use tungstenite::Message;
    let (mut ws, _) = tungstenite::connect(page).map_err(|e| format!("Steam's interface: {e}"))?;
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    }
    let request = json!({
        "id": 1,
        "method": "Runtime.evaluate",
        "params": { "expression": expression, "awaitPromise": true, "returnByValue": true }
    });
    ws.send(Message::Text(request.to_string().into()))
        .map_err(|e| format!("Steam's interface: {e}"))?;
    loop {
        let msg = ws.read().map_err(|e| format!("Steam's interface: {e}"))?;
        let Message::Text(text) = msg else { continue };
        let v: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
        if v["id"] != 1 {
            continue;
        }
        let _ = ws.close(None);
        if let Some(err) = v["result"]["exceptionDetails"]["exception"]["description"].as_str() {
            return Err(format!("Steam's interface: {err}"));
        }
        return Ok(v["result"]["result"]["value"].clone());
    }
}

/// The page that holds `SteamClient` (Steam's shared context), once Steam has started and signed
/// in; waits up to `limit` (Steam may update itself first).
pub fn steam_page(limit: Duration) -> Result<String, String> {
    let started = Instant::now();
    let ready = "(()=>{try{return !!(window.SteamClient&&SteamClient.Installs&&SteamClient.InstallFolder&&window.appStore)}catch(e){return false}})()";
    loop {
        if let Ok(list) = pages() {
            for page in list {
                if eval(&page, ready).ok().and_then(|v| v.as_bool()) == Some(true) {
                    return Ok(page);
                }
            }
        }
        if started.elapsed() > limit {
            return Err("Steam's interface didn't come up.".into());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// The index Steam gives a library folder, for its install wizard.
pub fn folder_index(page: &str, folder: &Path) -> Result<i64, String> {
    let list = eval(
        page,
        "(async()=>{const f=await SteamClient.InstallFolder.GetInstallFolders();return f.map(x=>[x.nFolderIndex,x.strFolderPath]);})()",
    )?;
    index_of(&list, folder)
        .ok_or_else(|| format!("Steam doesn't list {} as a library.", folder.display()))
}

fn index_of(list: &Value, folder: &Path) -> Option<i64> {
    let want = folder.to_string_lossy().trim_end_matches('/').to_string();
    list.as_array().into_iter().flatten().find_map(|pair| {
        let path = pair[1].as_str()?.trim_end_matches('/');
        (path == want).then(|| pair[0].as_i64()).flatten()
    })
}

/// Starts installing a game into a library folder, without Steam's dialog: its install wizard is
/// opened, pointed at the folder and continued. A game that needs a choice Steam can't make by
/// itself (an EULA) stays in Steam's queue.
pub fn install(page: &str, app: u64, folder: i64) -> Result<(), String> {
    let js = install_expression(app, folder)?;
    match eval(page, &js)?.as_str() {
        Some("ok") => Ok(()),
        Some(other) => Err(format!("Steam's install wizard: {other}")),
        None => Err("Steam's install wizard gave no answer.".into()),
    }
}

fn install_expression(app: u64, folder: i64) -> Result<String, String> {
    if app == 0 || app >= 0x8000_0000 || folder < 0 {
        return Err("not a Steam app id".into());
    }
    Ok(format!(
        "(async()=>{{const I=SteamClient.Installs;I.OpenInstallWizard([{app}]);\
         await new Promise(r=>setTimeout(r,1500));\
         try{{I.SetInstallFolder({folder});}}catch(e){{return 'folder: '+e;}}\
         await new Promise(r=>setTimeout(r,300));\
         try{{I.ContinueInstall();}}catch(e){{return 'continue: '+e;}}\
         return 'ok';}})()"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_call_takes_only_numbers() {
        let js = install_expression(268910, 1).unwrap();
        assert!(js.contains("OpenInstallWizard([268910])"));
        assert!(js.contains("SetInstallFolder(1)"));
        assert!(js.contains("ContinueInstall()"));
        assert!(install_expression(0, 1).is_err());
        assert!(install_expression(268910, -1).is_err());
    }

    #[test]
    fn library_folders_are_found_by_path() {
        let list = json!([
            [0, "/home/u/Steam"],
            [1, "/home/u/Games/Ludrift/PC_Games/Steam/"]
        ]);
        assert_eq!(
            index_of(&list, Path::new("/home/u/Games/Ludrift/PC_Games/Steam")),
            Some(1)
        );
        assert_eq!(index_of(&list, Path::new("/elsewhere")), None);
    }

    #[test]
    fn the_flag_comes_and_goes() {
        let d = tempfile::tempdir().unwrap();
        enable(d.path()).unwrap();
        assert!(d.path().join(FLAG).exists());
        disable(d.path());
        assert!(!d.path().join(FLAG).exists());
    }
}
