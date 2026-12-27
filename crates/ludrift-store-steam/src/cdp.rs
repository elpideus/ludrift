//! Driving Ludrift's own Steam through its interface's debugging port (Chrome DevTools Protocol on
//! localhost:8080), the way Decky Loader does: Steam's interface is a web page with `SteamClient`
//! calls, so Ludrift can install a game into its own folder with no dialog.
//!
//! The port opens only when Steam starts with `.cef-enable-remote-debugging` in its folder, and
//! Ludrift starts Steam that way only inside its private network ([`crate::private_net`]): the
//! port exists nowhere else. These calls run in Ludrift's bridge program, inside that network.

use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};
use tungstenite::protocol::WebSocketConfig;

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

/// The pages Steam's interface shows, as `(title, url, websocket address)`.
fn pages() -> Result<Vec<(String, String, String)>, String> {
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
        .filter_map(|t| {
            let text = |k: &str| t[k].as_str().unwrap_or("").to_string();
            t["webSocketDebuggerUrl"]
                .as_str()
                .map(|ws| (text("title"), text("url"), ws.to_string()))
        })
        .collect())
}

/// Steam's shared context first (where `SteamClient` and its stores live): the page titled
/// "SharedJSContext", at Steam's own `index.html`. During a game the overlay adds pages, and some
/// never answer.
fn shared_context_first(mut pages: Vec<(String, String, String)>) -> Vec<(String, String, String)> {
    pages.sort_by_key(|(title, url, _)| {
        !(title == "SharedJSContext" || url.starts_with("https://steamloopback.host/index.html"))
    });
    pages
}

/// How long Steam may take to accept a connection.
const ACCEPTS: Duration = Duration::from_secs(10);

type Socket = tungstenite::WebSocket<TcpStream>;

/// Connects to one of Steam's pages. Steam that just died can still take a connection (a program it
/// started holds its port) and then never says a word: `accepts` is all it gets.
fn connect(page: &str, config: WebSocketConfig, accepts: Duration) -> Result<Socket, String> {
    let host = page.strip_prefix("ws://").and_then(|p| p.split('/').next());
    let at: Option<SocketAddr> = host.and_then(|h| h.parse().ok());
    let at = at.unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], PORT)));
    let failed = |e: String| format!("Steam's interface: {e}");
    let stream = TcpStream::connect_timeout(&at, accepts).map_err(|e| failed(e.to_string()))?;
    stream
        .set_read_timeout(Some(accepts))
        .and_then(|()| stream.set_write_timeout(Some(accepts)))
        .map_err(|e| failed(e.to_string()))?;
    tungstenite::client::client_with_config(page, stream, Some(config))
        .map(|(ws, _)| ws)
        .map_err(|e| failed(e.to_string()))
}

/// Runs JavaScript in one of Steam's pages and gives its result (promises are awaited, up to two
/// minutes: an install waits for Steam's installer).
pub fn eval(page: &str, expression: &str) -> Result<Value, String> {
    eval_within(page, expression, Duration::from_secs(120))
}

fn eval_within(page: &str, expression: &str, limit: Duration) -> Result<Value, String> {
    use tungstenite::Message;
    let mut ws = connect(page, WebSocketConfig::default(), ACCEPTS)?;
    let _ = ws.get_ref().set_read_timeout(Some(limit));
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

/// One debugging session with a Steam page, for calls that build on each other.
struct Session {
    ws: Socket,
    id: u64,
}

impl Session {
    fn open(page: &str, limit: Duration) -> Result<Session, String> {
        // a module's variables come as one large answer
        let config = WebSocketConfig::default()
            .max_message_size(Some(512 << 20))
            .max_frame_size(Some(512 << 20));
        let ws = connect(page, config, ACCEPTS)?;
        let _ = ws.get_ref().set_read_timeout(Some(limit));
        Ok(Session { ws, id: 0 })
    }

    /// One call of the debugging protocol: its result, or the problem.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        use tungstenite::Message;
        self.id += 1;
        let request = json!({ "id": self.id, "method": method, "params": params });
        self.ws
            .send(Message::Text(request.to_string().into()))
            .map_err(|e| format!("Steam's interface: {e}"))?;
        loop {
            let msg = self
                .ws
                .read()
                .map_err(|e| format!("Steam's interface: {e}"))?;
            let Message::Text(text) = msg else { continue };
            let mut v: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
            if v["id"] != self.id {
                continue;
            }
            if let Some(e) = v["error"]["message"].as_str() {
                return Err(format!("Steam's interface: {method}: {e}"));
            }
            if let Some(e) = v["result"]["exceptionDetails"]["exception"]["description"].as_str() {
                return Err(format!("Steam's interface: {e}"));
            }
            return Ok(v["result"].take());
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.ws.close(None);
    }
}

/// The games of the account signed in, as Steam's library lists them: `[[<app id>, "<name>"], …]`.
/// Null while Steam isn't connected yet, or its list hasn't come.
pub fn owned(page: &str) -> Result<Value, String> {
    eval(page, OWNED)
}

const OWNED: &str = r#"(()=>{
const a=window.App, u=a&&a.m_CurrentUser, s=window.appStore;
if(!(a&&a.m_cm&&a.m_cm.BIsConnected()&&u&&u.strAccountName&&!u.bIsOfflineMode)) return null;
if(!s||s.m_bIsInitialized===false) return null;
// what its library shows (1: games), without what isn't the account's or family's any more
return s.allApps.filter(g=>g.app_type===1&&g.subscribed_to&&!g.third_party_mod).map(g=>[g.appid,g.display_name||'']);
})()"#;

/// Which parts are at hand, by their names in `window.__ludriftParts`, where [`find_parts`] keeps
/// them. `webpack`: the manager and the notifications are in webpack's modules (the scripts find
/// them). Steam's notification store is also on `window`.
const HAVE_PARTS: &str = r#"(()=>{
if(window.webpackChunksteamui) return ['webpack'];
const p=window.__ludriftParts||(window.__ludriftParts={});
const n=window.NotificationStore;
try{ if(!p.notifications&&n&&typeof n.DispatchNextToast==='function'&&typeof n.GetNotificationTargets==='function'&&n.m_mapAppOverlayToasts) p.notifications=n; }catch(e){}
return Object.keys(p);
})()"#;

/// One method of each of the interface's stores on `window`: each was written in one of the
/// interface's modules, and leads to its variables.
const STORE_METHODS: &str = r#"(()=>{
const out=[], seen=new Set();
for(const k of Object.getOwnPropertyNames(window)){
  if(!/Store|Manager|App|Cache/.test(k)) continue;
  let v; try{ v=window[k] }catch(e){ continue }
  if(!v||typeof v!=='object') continue;
  const proto=Object.getPrototypeOf(v);
  if(!proto||proto===Object.prototype||seen.has(proto)) continue;
  seen.add(proto);
  for(const m of Object.getOwnPropertyNames(proto)){
    if(m==='constructor') continue;
    let f; try{ f=Object.getOwnPropertyDescriptor(proto,m).value }catch(e){ continue }
    if(typeof f==='function'){ out.push(f); break; }
  }
}
return out;
})()"#;

/// Keeps the parts among the objects it's given (by their method names) on the page, and names those
/// it has.
const KEEP_PARTS: &str = r#"function(...objects){
const p=window.__ludriftParts||(window.__ludriftParts={});
for(const v of objects){ try{
  if(!p.manager&&typeof v.InstallApp==='function'&&typeof v.OnShowInstallWizard==='function') p.manager=v;
  if(!p.notifications&&typeof v.DispatchNextToast==='function'&&typeof v.GetNotificationTargets==='function'&&v.m_mapAppOverlayToasts) p.notifications=v;
  if(!p.codes&&typeof v.RegisterCDKey==='function') p.codes=v;
}catch(e){} }
return Object.keys(p);
}"#;

/// The parts installs, launches and notifications need.
const USUAL: [&str; 2] = ["manager", "notifications"];

/// Whether the parts `wanted` are among those a page has ([`HAVE_PARTS`], [`KEEP_PARTS`]).
fn has(page: &Value, wanted: &[&str]) -> bool {
    let there = |name: &str| page.as_array().is_some_and(|a| a.iter().any(|p| p == name));
    wanted
        .iter()
        .all(|w| there(w) || (USUAL.contains(w) && there("webpack")))
}

/// Finds the parts of Steam's interface Ludrift drives and keeps them on its page, in
/// `window.__ludriftParts`: `manager` (installs and launches) and `notifications` (Steam's
/// notification store). Done once per run of Steam's interface; safe to call again. Its service for
/// codes (`codes`) is only looked for when one is redeemed ([`redeem`]).
///
/// Until December 2026 the interface was webpack modules, which the scripts look through
/// themselves. Since then it's ES modules, whose variables the page can't reach. The debugging
/// protocol still shows them: a function's `[[Scopes]]` holds its module's variables. Ludrift takes
/// a method of each store the interface puts on `window`, and looks through each such module's
/// objects for the parts, by their method names.
pub fn find_parts(page: &str) -> Result<(), String> {
    match find(page, &USUAL)? {
        true => Ok(()),
        false => Err("Steam changed: its install manager wasn't found".into()),
    }
}

/// Finds these parts; false: they aren't there.
fn find(page: &str, wanted: &[&str]) -> Result<bool, String> {
    let mut s = Session::open(page, Duration::from_secs(60))?;
    let have = s.call(
        "Runtime.evaluate",
        json!({ "expression": HAVE_PARTS, "returnByValue": true }),
    )?;
    if has(&have["result"]["value"], wanted) {
        return Ok(true);
    }
    let found = search_modules(&mut s, wanted);
    let _ = s.call(
        "Runtime.releaseObjectGroup",
        json!({ "objectGroup": "ludrift-parts" }),
    );
    found
}

/// [`find`]'s search: true once the parts are on the page.
fn search_modules(s: &mut Session, wanted: &[&str]) -> Result<bool, String> {
    let ids = |v: &Value| -> Vec<(String, Value)> {
        v["result"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p["name"].as_str()?.to_string(), p["value"].clone())))
            .collect()
    };
    let list = s.call(
        "Runtime.evaluate",
        json!({ "expression": STORE_METHODS, "returnByValue": false, "objectGroup": "ludrift-parts" }),
    )?;
    let list = list["result"]["objectId"]
        .as_str()
        .ok_or("Steam's interface: no stores")?
        .to_string();
    let methods = s.call(
        "Runtime.getProperties",
        json!({ "objectId": list, "ownProperties": true }),
    )?;
    let methods: Vec<String> = ids(&methods)
        .into_iter()
        .filter(|(name, _)| name.parse::<usize>().is_ok())
        .filter_map(|(_, v)| v["objectId"].as_str().map(str::to_string))
        .collect();
    let mut modules = std::collections::HashSet::new();
    for method in &methods {
        let inner = s.call(
            "Runtime.getProperties",
            json!({ "objectId": method, "ownProperties": true }),
        )?;
        let inner = inner["internalProperties"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let internal = |name: &str| {
            inner
                .iter()
                .find(|p| p["name"] == name)
                .map(|p| &p["value"])
        };
        // each module once: several stores come from the same one
        let script = internal("[[FunctionLocation]]").and_then(|l| l["value"]["scriptId"].as_str());
        if script.is_some_and(|id| !modules.insert(id.to_string())) {
            continue;
        }
        let Some(scopes) = internal("[[Scopes]]").and_then(|v| v["objectId"].as_str()) else {
            continue;
        };
        let scopes = s.call(
            "Runtime.getProperties",
            json!({ "objectId": scopes, "ownProperties": true }),
        )?;
        for (_, scope) in ids(&scopes) {
            let Some(scope) = scope["objectId"]
                .as_str()
                .filter(|_| scope["description"] == "Module")
            else {
                continue;
            };
            let vars = s.call(
                "Runtime.getProperties",
                json!({ "objectId": scope, "ownProperties": true }),
            )?;
            let objects: Vec<Value> = ids(&vars)
                .into_iter()
                .filter(|(_, v)| v["type"] == "object" && v["subtype"].is_null())
                .filter_map(|(_, v)| Some(json!({ "objectId": v["objectId"].as_str()? })))
                .collect();
            for some in objects.chunks(500) {
                let kept = s.call(
                    "Runtime.callFunctionOn",
                    json!({ "objectId": method, "functionDeclaration": KEEP_PARTS,
                        "arguments": some, "returnByValue": true }),
                )?;
                if has(&kept["result"]["value"], wanted) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// The page that holds `SteamClient` (Steam's shared context), once Steam's interface is up; waits
/// up to `limit` (Steam may update itself first). Steam may still be connecting then: see
/// [`wait_online`].
pub fn steam_page(limit: Duration) -> Result<String, String> {
    let started = Instant::now();
    let ready = "(()=>{try{return !!(window.SteamClient&&SteamClient.Installs&&SteamClient.InstallFolder&&window.appStore)}catch(e){return false}})()";
    loop {
        if let Ok(list) = pages() {
            for (_, _, page) in shared_context_first(list) {
                // a page that doesn't answer at once isn't the one
                if eval_within(&page, ready, Duration::from_secs(3))
                    .ok()
                    .and_then(|v| v.as_bool())
                    == Some(true)
                {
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

/// Waits until Steam is connected to its servers and signed in, up to `limit`. Its interface is up a
/// second or two before that, and Steam's installer asked in between fails with "no connection".
pub fn wait_online(page: &str, limit: Duration) -> Result<(), String> {
    let started = Instant::now();
    let online = "(()=>{try{const a=window.App,u=a&&a.m_CurrentUser;return !!(a&&a.m_cm&&a.m_cm.BIsConnected()&&u&&u.strAccountName&&!u.bIsOfflineMode)}catch(e){return false}})()";
    loop {
        if eval(page, online).ok().and_then(|v| v.as_bool()) == Some(true) {
            return Ok(());
        }
        if started.elapsed() > limit {
            return Err(
                "Steam couldn't connect to its servers: check the internet connection.".into(),
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Installs a game the way Steam's own interface does when you press Install: through its
/// install manager's `InstallApp`, so the interface knows the install was asked for and starts it
/// without its dialog when there's nothing to ask (enough space, licenses accepted). `folder` is the
/// library it goes to, as Steam names it: Steam's default one from then on, which its installer
/// takes.
/// The manager is found in the interface's loaded modules by its method names (`InstallApp`,
/// `OnShowInstallWizard`), as Decky Loader finds Steam's parts. When Steam would need to ask
/// (where to install, a key, a password), that step is cancelled and the reason given: no dialog
/// is left open.
///
/// `accepted`: the licenses (id, version) the user accepted in Ludrift. Once Steam is online they're
/// recorded as Steam's own license dialog does (`LoadEula`, then `MarkEulaAccepted` with Steam's
/// values); if Steam's installer still comes to its license step, its dialog stays hidden and the
/// same is done there, then the install goes on (`ContinueInstall`). A license the user wasn't
/// shown is never accepted: the install stops with its name.
pub fn install(
    page: &str,
    app: u64,
    folder: &str,
    accepted: &[(String, String)],
) -> Result<(), String> {
    check_app(app)?;
    find_parts(page)?;
    wait_online(page, Duration::from_secs(90))?;
    match eval(page, &install_script(app, folder, accepted)?)?.as_str() {
        Some("ok") => Ok(()),
        Some(why) => Err(format!("Steam's installer: {why}")),
        None => Err("Steam's installer gave no answer.".into()),
    }
}

/// What [`install`] has Steam's interface do: `ok`, or why not.
fn install_script(app: u64, folder: &str, accepted: &[(String, String)]) -> Result<String, String> {
    // as JSON: nothing else gets into the call
    let folder = serde_json::to_string(folder).map_err(|e| e.to_string())?;
    let accepted = serde_json::to_string(accepted).map_err(|e| e.to_string())?;
    Ok(format!(
        r#"(async()=>{{
{FIND_MANAGER}
{LICENSES}
if(typeof mgr.BShowDiskSettingsForInstall!=='function'||typeof mgr.GetEulaWorkflow!=='function') return 'Steam changed: no silent install';
const I=SteamClient.Installs, F=SteamClient.InstallFolder;
// the licenses the user accepted in Ludrift, recorded with Steam's own ids and versions
const accepted={accepted};
const number=v=>parseInt(v,10)||0;
const licenses=async()=>{{
  let list; try{{ list=await toAccept({app}); }}catch(e){{ return 'its licenses: '+told(e); }}
  for(const e of list){{
    if(!accepted.some(([id,v])=>id===e.id&&number(v)===number(e.version)))
      return 'asks for a license Ludrift did not show ('+(e.name||e.id)+')';
    await SteamClient.Apps.MarkEulaAccepted({app},e.id,e.version);
  }}
  return '';
}};
let err=await licenses(); if(err) return err;
const library=async()=>(await F.GetInstallFolders()).find(f=>f.strFolderPath==={folder});
let to=await library();
if(!to) return "it doesn't have this library";
if(!to.bIsDefaultFolder){{
  F.SetDefaultInstallFolder(to.nFolderIndex);
  for(let i=0;i<20&&!to.bIsDefaultFolder;i++){{ await new Promise(r=>setTimeout(r,250)); to=await library(); }}
  if(!to.bIsDefaultFolder) return "it didn't take this library";
}}
// Desktop Steam always asks where to install; in its controller mode (a Steam Deck) it doesn't
// when there's one library. For this one install, into the library chosen in Ludrift, the folder
// question answers no, as there; the change lives in this Steam's memory only and is undone below.
const ask=mgr.BShowDiskSettingsForInstall;
mgr.BShowDiskSettingsForInstall=function(N){{
  const ours=this.m_unAppIDExpectedInstall==={app}&&(N.rgApps||[]).some(a=>a.nAppID==={app});
  const fits=N.nDiskSpaceRequired<N.nDiskSpaceAvailable&&N.iUnmountedFolder===-1;
  return ours&&fits&&N.iInstallFolder===to.nFolderIndex?false:ask.call(this,N);
}};
// at the installer's license step Steam's window has no dialog to show for this game: it stays shut
const workflow=mgr.GetEulaWorkflow;
mgr.GetEulaWorkflow=function(){{
  const w=workflow.call(this);
  const m=typeof this.GetInstallManager==='function'?this.GetInstallManager():this.m_InstallManager;
  return m&&m.currentAppID==={app}&&m.eInstallState===8?null:w;
}};
const undo=()=>{{ mgr.BShowDiskSettingsForInstall=ask; mgr.GetEulaWorkflow=workflow; }};
// "0": this PC (Steam's local client id)
const start=()=>{{ try{{ mgr.InstallApp({app},"0"); return ''; }}catch(e){{ return 'InstallApp: '+told(e); }} }};
err=start(); if(err){{ undo(); return err; }}
let seen=false, inConfig=0, retries=0, licensed=false;
const asks={{4:'a product key',6:'a password',11:'another disc',12:'a product key',13:'a sign-up'}};
// Steam's reasons (EAppError), in Ludrift's words
const why={{5:"this account doesn't own it",6:"no connection to Steam's servers",7:'it timed out',10:"a disk couldn't be read",11:"a disk couldn't be written",12:'not enough disk space',15:"the games folder can't be used",16:'the game is running',20:'Steam is busy',21:'no download server answered'}};
const done=r=>{{ undo(); return r; }};
for(let i=0;i<200;i++){{
  await new Promise(r=>setTimeout(r,250));
  const s=await I.GetInstallManagerInfo(); const st=s.eInstallState;
  if(s.currentAppID==={app}||(s.rgApps||[]).some(a=>a.nAppID==={app})) seen=true;
  if(st===14||(seen&&st===0)) return done('ok');
  // just signed in, Steam may still answer "no connection" (its licenses arrive after): again
  if(st===15&&s.eAppError===6&&retries<4){{
    retries++; seen=false; await new Promise(r=>setTimeout(r,3000));
    err=start(); if(err) return done(err); continue;
  }}
  if(st===15) return done('failed: '+(s.errorDetail||why[s.eAppError]||('error '+s.eAppError)));
  if(st===16) return done('cancelled');
  // its license step (k_EInstallMgrStateShowEULAs): once, as Steam's dialog does on Accept
  if(st===8&&s.currentAppID==={app}){{
    if(licensed){{ await I.CancelInstall(); return done('asks for a license again'); }}
    licensed=true; err=await licenses();
    if(err){{ await I.CancelInstall(); return done(err); }}
    I.ContinueInstall();
    // it leaves the step in a moment; still there after that, it asks again
    for(let j=0;j<20&&(await I.GetInstallManagerInfo()).eInstallState===8;j++) await new Promise(r=>setTimeout(r,250));
    continue;
  }}
  if(st===8||asks[st]){{ await I.CancelInstall(); return done('asks for '+(asks[st]||'a license')); }}
  if(st===7){{ inConfig++; if(inConfig>12){{ await I.CancelInstall();
    return done(s.nDiskSpaceRequired>=s.nDiskSpaceAvailable?'not enough space':'asks where to install'); }} }}
}}
const s=await I.GetInstallManagerInfo();
return done(seen?'ok':'no answer (state '+s.eInstallState+')');
}})()"#
    ))
}

/// `toAccept(app)`: the licenses a game still asks to accept. For one with none, or none left, Steam
/// answers with an error (`{result: 42, message: "No eula for app"}`, EResult NoMatch): an empty list.
/// `told(e)`: what an error of Steam's says, which is an object.
const LICENSES: &str = r#"const told=e=>e&&typeof e==='object'?String(e.message||('error '+(e.result??'unknown'))):String(e);
const toAccept=async app=>{
  try{ return await SteamClient.Apps.LoadEula(app)||[]; }
  catch(e){ if(e&&(e.result===42||/^no eula/i.test(e.message||''))) return []; throw e; }
};"#;

/// The JavaScript that finds Steam's interface manager for installs and launches into `mgr`: kept
/// on the page by [`find_parts`], or (Steam before December 2026) in the interface's webpack
/// modules, by its method names. Returns early when it isn't there.
const FIND_MANAGER: &str = r#"let mgr=(window.__ludriftParts||{}).manager||null;
const ch=window.webpackChunksteamui;
if(!mgr&&ch){
  let req; ch.push([[Math.random()],{},r=>{req=r}]);
  const exportsOf=id=>{ try{ return req.c&&req.c[id]?req.c[id].exports:req(id) }catch(e){ return null } };
  for(const id of Object.keys((req&&req.m)||{})){
    const ex=exportsOf(id); if(!ex||typeof ex!=='object') continue;
    for(const k of Object.keys(ex)){ let v; try{v=ex[k]}catch(e){continue}
      if(v&&typeof v.InstallApp==='function'&&typeof v.OnShowInstallWizard==='function'){mgr=v;break} }
    if(mgr) break;
  }
}
if(!mgr) return 'no launch manager';"#;

/// Starts a game the way Steam does, with nothing of Steam on screen. The interface stops handling
/// game launches (in desktop mode it shows a "Starting game" window and its shader step); Ludrift
/// answers Steam's routine launch steps itself, as the interface's default does, and keeps launch
/// errors in `window.__ludriftLaunchError`. Then `SteamClient.Apps.RunGame`.
///
/// `accepted`: the licenses (id, version) the user accepted in Ludrift, recorded first as for
/// [`install`]; Steam decides whether that's all it asks for.
///
/// `way` is which of the game's launch options to take, by its description and its type's number
/// (none: the first): Steam numbers what it offers on this PC, and asks for that number.
pub fn play(
    page: &str,
    app: u64,
    accepted: &[(String, String)],
    way: Option<(&str, u8)>,
    anyway: bool,
) -> Result<(), String> {
    check_app(app)?;
    find_parts(page)?;
    let (said, kind) = way.unwrap_or_default();
    let wanted = way.is_some();
    // as a JSON string: nothing else gets into the call
    let said = serde_json::to_string(said).map_err(|e| e.to_string())?;
    let accepted = serde_json::to_string(accepted).map_err(|e| e.to_string())?;
    let js = format!(
        r#"(async()=>{{
{FIND_MANAGER}
{LICENSES}
if(typeof mgr.BShouldHandleGameActions!=='function') return 'Steam changed: no silent launch';
// signed in first (its cloud saves): a little while, else it starts offline as Steam would
for(let i=0;i<60;i++){{
  try{{ const a=window.App,u=a&&a.m_CurrentUser; if(a&&a.m_cm&&a.m_cm.BIsConnected()&&u&&u.strAccountName) break; }}catch(e){{}}
  await new Promise(r=>setTimeout(r,500));
}}
// the licenses the user accepted in Ludrift
const accepted={accepted}, number=v=>parseInt(v,10)||0;
if(accepted.length) try{{
  for(const e of await toAccept({app}))
    if(accepted.some(([id,v])=>id===e.id&&number(v)===number(e.version))) await SteamClient.Apps.MarkEulaAccepted({app},e.id,e.version);
}}catch(e){{}}
// this Steam's interface leaves launches to Ludrift (in its memory only, for this run of Steam)
mgr.BShouldHandleGameActions=()=>false;
if(!window.__ludriftLaunches){{
  window.__ludriftLaunches=true;
  SteamClient.Apps.RegisterForGameActionUserRequest((id,gameid,action,request,details)=>{{
    if(request==='ShowEula'){{ window.__ludriftLaunchError='asks to accept a license'; SteamClient.Apps.CancelGameAction(id); return; }}
    // its cloud saves: "play anyway" only when the user said so ([`crate::cloud`])
    if(request==='SynchronizingCloud'){{
      if(!window.__ludriftAnyway){{ window.__ludriftLaunchError='cloud:'+details; SteamClient.Apps.CancelGameAction(id); return; }}
      SteamClient.Apps.ContinueGameAction(id, details==='pendingcloudsessions'?'IgnorePendingCloudSessions':'IgnoreCloud'); return;
    }}
    // a game with several ways to start: the one that was chosen
    SteamClient.Apps.ContinueGameAction(id, request==='ShowLaunchOption'?window.__ludriftWay:request);
  }});
  SteamClient.Apps.RegisterForGameActionShowError((id,gameid,action,error,details)=>{{
    window.__ludriftLaunchError=String(error)+(details?': '+details:'');
  }});
}}
window.__ludriftLaunchError='';
window.__ludriftWay='0';
window.__ludriftAnyway={anyway};
if({wanted}){{
  const all=await SteamClient.Apps.GetLaunchOptionsForApp({app})||[], said={said}, kind={kind};
  // the words come as they are, or in the name's place where Steam has words of its own
  const it=(said&&all.find(o=>o.strDescription===said||o.strGameName===said))
    ||(kind>1&&all.find(o=>o.eType===kind))||(!said&&kind<2&&all[0]);
  if(!it) return "it doesn't offer this way to start it now";
  window.__ludriftWay=String(it.nIndex);
}}
SteamClient.Apps.RunGame(String({app}),'',-1,100);
return 'ok';
}})()"#
    );
    match eval(page, &js)?.as_str() {
        Some("ok") => Ok(()),
        Some(why) => Err(format!("Steam's launcher: {why}")),
        None => Err("Steam's launcher gave no answer.".into()),
    }
}

/// Closes a running game as Steam's own Stop button does (`SteamClient.Apps.TerminateApp`).
pub fn stop(page: &str, app: u64) -> Result<(), String> {
    check_app(app)?;
    eval(
        page,
        &format!("(()=>{{SteamClient.Apps.TerminateApp(String({app}),false);return 'ok'}})()"),
    )
    .map(|_| ())
}

/// Has Steam check an installed game's files (`SteamClient.Apps.VerifyApp`, "Verify integrity"); it
/// downloads the damaged ones afterwards by itself. [`verify_state`] follows it.
pub fn verify(page: &str, app: u64) -> Result<(), String> {
    check_app(app)?;
    find_parts(page)?;
    wait_online(page, Duration::from_secs(90))?;
    let js = format!(
        r#"(async()=>{{
{FIND_MANAGER}
// nothing of it on screen, as for a launch
if(typeof mgr.BShouldHandleGameActions==='function') mgr.BShouldHandleGameActions=()=>false;
const v=window.__ludriftVerify={{id:null,done:0,total:0,task:''}};
SteamClient.Apps.RegisterForGameActionTaskChange((id,app,action,task)=>{{
  if(v.id!==null&&String(id)===String(v.id)&&(task==='Completed'||task==='Failed')) v.task=task;
}});
const k=await SteamClient.Apps.VerifyApp({app});
if(!k||!k.nGameActionID) return 'no answer';
v.id=k.nGameActionID;
return 'ok';
}})()"#
    );
    match eval(page, &js)?.as_str() {
        Some("ok") => Ok(()),
        Some(why) => Err(format!("Steam's check: {why}")),
        None => Err("Steam's check gave no answer.".into()),
    }
}

/// How far the check is: `{"done", "total", "task"}`, files checked and "Completed" or "Failed" at
/// the end.
pub fn verify_state(page: &str) -> Result<Value, String> {
    eval(
        page,
        r#"(async()=>{const v=window.__ludriftVerify; if(!v) return null;
if(v.id!==null&&!v.task) await new Promise(r=>{
  setTimeout(r,2000);
  SteamClient.Apps.GetGameActionDetails(v.id,d=>{
    if(d){ v.done=parseInt(d.strNumDone)||v.done; v.total=parseInt(d.strNumTotal)||v.total; }
    r();
  });
});
return {done:v.done,total:v.total,task:v.task};})()"#,
    )
}

/// Has Steam fetch a game's update now (`SteamClient.Downloads.QueueAppUpdate`).
pub fn update(page: &str, app: u64) -> Result<(), String> {
    check_app(app)?;
    wait_online(page, Duration::from_secs(90))?;
    // "0": this PC, as for an install
    eval(
        page,
        &format!("(()=>{{SteamClient.Downloads.QueueAppUpdate({app},\"0\");return 'ok'}})()"),
    )
    .map(|_| ())
}

/// Has Steam go on with a download it paused, as the button in its Downloads does.
pub fn resume(page: &str, app: u64) -> Result<(), String> {
    check_app(app)?;
    wait_online(page, Duration::from_secs(90))?;
    eval(
        page,
        &format!("(()=>{{SteamClient.Downloads.ResumeAppUpdate({app},\"0\");return 'ok'}})()"),
    )
    .map(|_| ())
}

/// Puts a game on one of its branches (empty: the one everybody gets), as "Betas" in its properties
/// does. Steam writes it into the game's record, and wants to update it then.
pub fn join(page: &str, app: u64, branch: &str) -> Result<(), String> {
    check_app(app)?;
    wait_online(page, Duration::from_secs(90))?;
    // as JSON: nothing else gets into the call
    let branch = serde_json::to_string(branch).map_err(|e| e.to_string())?;
    let js = format!(
        r#"(async()=>{{
{LICENSES}
if(typeof SteamClient.Apps.JoinAppContentBeta!=='function') return 'Steam changed: it has no way to join a branch';
try{{ await SteamClient.Apps.JoinAppContentBeta({app},{branch}); }}catch(e){{ return told(e); }}
return 'ok';
}})()"#
    );
    match eval(page, &js)?.as_str() {
        Some("ok") => Ok(()),
        Some(why) => Err(format!("Steam's branches: {why}")),
        None => Err("Steam's branches: no answer.".into()),
    }
}

/// The same for a branch with a password: it says which one that opens.
pub fn join_with_password(page: &str, app: u64, password: &str) -> Result<String, String> {
    check_app(app)?;
    wait_online(page, Duration::from_secs(90))?;
    let password = serde_json::to_string(password.trim()).map_err(|e| e.to_string())?;
    let js = format!(
        r#"(async()=>{{
{LICENSES}
if(typeof SteamClient.Apps.JoinAppContentBetaByPassword!=='function') return {{why:'Steam changed: it has no way to join a branch with a password'}};
try{{
  const r=await SteamClient.Apps.JoinAppContentBetaByPassword({app},{password});
  return {{name:String(r&&r.strName||'')}};
}}catch(e){{ return {{why:told(e)}}; }}
}})()"#
    );
    let v = eval(page, &js)?;
    match (v["name"].as_str(), v["why"].as_str()) {
        (Some(""), _) => Err("The password opens no branch of this game.".into()),
        (Some(name), _) => Ok(name.to_string()),
        (_, Some(why)) => Err(format!("Steam's branches: {why}")),
        _ => Err("Steam's branches: no answer.".into()),
    }
}

/// When Steam's Subscriber Agreement last changed and when the account last accepted it (Unix
/// seconds). Steam's own window for codes doesn't open before the newest is accepted.
const AGREEMENT: &str = r#"(async()=>{
const s=window.subscriberAgreementStore;
if(!s||typeof s.LoadSubscriberAgreementInfo!=='function'||typeof s.AcceptSSA!=='function') return null;
const i=await s.LoadSubscriberAgreementInfo()||{};
return {accepted:Number(i.time_ssa_accepted||0),updated:Number(i.time_ssa_updated||0)};
})()"#;

/// Whether the account accepted Steam's Subscriber Agreement as it is now.
pub fn agreed(page: &str) -> Result<bool, String> {
    wait_online(page, Duration::from_secs(90))?;
    agreement(&eval(page, AGREEMENT)?)
}

fn agreement(told: &Value) -> Result<bool, String> {
    match (told["accepted"].as_u64(), told["updated"].as_u64()) {
        (Some(_), Some(0)) => Err("Steam didn't answer: try again in a moment.".into()),
        (Some(accepted), Some(updated)) => Ok(accepted >= updated),
        _ => Err("Steam changed: Ludrift can't redeem codes in it for now.".into()),
    }
}

/// Accepts the agreement, as Steam's window for codes does: only after the user has.
pub fn agree(page: &str) -> Result<(), String> {
    eval(
        page,
        "(async()=>{await window.subscriberAgreementStore.AcceptSSA(0);return true})()",
    )?;
    match agreed(page)? {
        true => Ok(()),
        false => Err("Steam didn't take the agreement: try again in a moment.".into()),
    }
}

/// Whether the part of Steam's interface that redeems codes is there.
pub fn takes_codes(page: &str) -> Result<bool, String> {
    find(page, &["codes"])
}

/// Redeems a code for the account, as Steam's own window for codes does (`Store.RegisterCDKey`):
/// what Steam answered, for [`crate::codes`]. `{"unsure": "<why>"}`: it was sent, and no answer came.
pub fn redeem(page: &str, code: &str) -> Result<Value, String> {
    wait_online(page, Duration::from_secs(90))?;
    if !takes_codes(page)? {
        return Err("Steam changed: Ludrift can't redeem codes in it for now.".into());
    }
    let answer = eval(page, &redeem_script(code)?);
    Ok(answer.unwrap_or_else(|e| json!({ "unsure": e })))
}

fn redeem_script(code: &str) -> Result<String, String> {
    // as JSON: nothing else gets into the call
    let code = serde_json::to_string(code).map_err(|e| e.to_string())?;
    Ok(format!(
        r#"(async()=>{{
{LICENSES}
try{{
  const by=window.subscriberAgreementStore.CMInterface.GetServiceTransport();
  const r=await window.__ludriftParts.codes.RegisterCDKey(by,{{activation_code:{code},is_request_from_client:true}});
  const b=r.Body().toObject(), items=(b.purchase_receipt_info||{{}}).line_items||[];
  return {{result:r.GetEResult(),detail:b.purchase_result_details||0,items:items.map(i=>String(i.line_item_description||''))}};
}}catch(e){{ return {{unsure:told(e)}}; }}
}})()"#
    ))
}

/// Gives Steam's console a command. What it answers is in Steam's console log.
pub fn console(page: &str, command: &str) -> Result<(), String> {
    wait_online(page, Duration::from_secs(90))?;
    let command = serde_json::to_string(command).map_err(|e| e.to_string())?;
    let js = format!(
        "(()=>{{const c=SteamClient.Console; if(!c||typeof c.ExecCommand!=='function') return 'Steam changed: it has no console'; c.ExecCommand({command}); return 'ok'}})()"
    );
    match eval(page, &js)?.as_str() {
        Some("ok") => Ok(()),
        Some(why) => Err(why.to_string()),
        None => Err("Steam's console gave no answer.".into()),
    }
}

/// Whether Steam means to update a game before it starts it. Steam hears of new builds a moment after
/// it's online: it's watched for a few seconds. Offline, it doesn't.
pub fn wants_update(page: &str, app: u64) -> Result<bool, String> {
    check_app(app)?;
    if wait_online(page, Duration::from_secs(30)).is_err() {
        return Ok(false);
    }
    // the states of its interface that are about an update: one is needed, waits, runs or is paused
    let js = format!(
        r#"(async()=>{{
const about=new Set([6,7,18,19,20,21,22,23,24,25,38,39]);
for(let i=0;i<12;i++){{
  try{{
    const a=window.appStore.GetAppOverviewByAppID({app}), l=a&&a.GetPerClientData('local');
    if(l&&about.has(l.display_status)) return true;
  }}catch(e){{}}
  await new Promise(r=>setTimeout(r,500));
}}
return false;
}})()"#
    );
    Ok(eval(page, &js)?.as_bool().unwrap_or(false))
}

/// Whether Steam says the game runs (its interface's list of running apps).
pub fn running(page: &str, app: u64) -> Result<bool, String> {
    check_app(app)?;
    let v = eval(
        page,
        &format!(
            "(()=>{{try{{const r=window.SteamUIStore&&SteamUIStore.RunningApps;return !!(r&&r.some(a=>a.appid=={app}))}}catch(e){{return false}}}})()"
        ),
    )?;
    Ok(v.as_bool().unwrap_or(false))
}

/// Takes over Steam's notifications, in its interface's memory for this run of Steam: Steam shows
/// none (no desktop toast, nothing in a game, no sound) and keeps each one for Ludrift, which
/// collects them with [`notifications`]. Steam's notification store is found in the interface's
/// modules by its method names. Ludrift gets the toasts Steam would show, and the new entries of
/// Steam's notification list (the bell of its hidden window): Steam lists a friend's message, say,
/// but makes no toast of it while it thinks a chat or the game has the user's attention. Either
/// way the user's notification settings in that Steam apply. Its own in-game messages (the
/// overlay's welcome, broadcasts) are dropped. Safe to run again.
pub fn take_notifications(page: &str) -> Result<(), String> {
    find_parts(page)?;
    match eval(page, TAKE_NOTIFICATIONS)?.as_str() {
        Some("ok") => Ok(()),
        Some(why) => Err(format!("Steam's notifications: {why}")),
        None => Err("Steam's notifications: no answer.".into()),
    }
}

/// The notifications Steam had for Ludrift since the last call (oldest first), as Steam described
/// them: `cls` (its type, `CClientNotificationAchievement`), `kind` ("Achievement"), `source` (1:
/// this Steam, 2: Steam's servers), `via` ("toast" or "list"), `data`, and `app`/`app_name`/`who`
/// when Steam knew them.
pub fn notifications(page: &str) -> Result<Vec<Value>, String> {
    let v = eval(
        page,
        // emptied in place: Steam's hook keeps adding to the same list
        "(()=>(window.__ludriftNotes||[]).splice(0))()",
    )?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

const TAKE_NOTIFICATIONS: &str = r#"(()=>{
if(window.__ludriftNotesTaken) return 'ok';
// kept on the page by find_parts, or (Steam before December 2026) in webpack's modules
let nt=(window.__ludriftParts||{}).notifications||null;
const ch=window.webpackChunksteamui;
if(!nt&&ch){
  let req; ch.push([[Math.random()],{},r=>{req=r}]);
  for(const id of Object.keys((req&&req.m)||{})){
    let ex; try{ ex=req(id) }catch(e){ continue } if(!ex||typeof ex!=='object') continue;
    for(const k of Object.keys(ex)){ let v; try{v=ex[k]}catch(e){continue}
      if(v&&typeof v.DispatchNextToast==='function'&&typeof v.GetNotificationTargets==='function'&&v.m_mapAppOverlayToasts){nt=v;break} }
    if(nt) break;
  }
}
if(!nt) return 'no notification store';
const kinds=nt.GetNotificationTargets()||{};
window.__ludriftNotes=window.__ludriftNotes||[];
const appName=id=>{ try{ const a=window.appStore.GetAppOverviewByAppID(Number(id)); return a&&a.display_name||'' }catch(e){ return '' } };
const who=sid=>{ try{ const acct=Number(BigInt(sid)-76561197960265728n);
  const f=(window.friendStore.allFriends||[]).find(f=>f.m_unAccountID===acct);
  return f?(f.m_strNickname||(f.m_persona&&f.m_persona.m_strPlayerName)||''):'' }catch(e){ return '' } };
// each notification once, whichever way it comes; only those newer than this
const seen=window.__ludriftSeen=window.__ludriftSeen||new Set(), since=Math.floor(Date.now()/1000)-5;
const plain=d=>{ try{ return d&&typeof d.toObject==='function'?d.toObject():JSON.parse(JSON.stringify(d,(k,v)=>typeof v==='bigint'?String(v):v)) }catch(e){ return {} } };
const keep=(n,via)=>{ try{
  const key=n.eSource+':'+n.notificationID;
  if(seen.has(key)) return; seen.add(key);
  const data=plain(n.data)||{};
  const item=data.item;
  if(item&&typeof item.body_data==='string'){ try{ item.body=JSON.parse(item.body_data) }catch(e){} }
  const note={id:String(n.notificationID),type:n.eType,kind:(kinds[n.eType]||{}).strTest||'',
    cls:n.data&&typeof n.data.getClassName==='function'?n.data.getClassName():'',source:n.eSource,via,data};
  const app=data.appid||(item&&item.body&&item.body.appid);
  if(app){ note.app=Number(app); note.app_name=appName(app); }
  const sid=data.steamid||data.steamid_sender;
  if(sid) note.who=who(sid);
  const notes=window.__ludriftNotes||(window.__ludriftNotes=[]);
  notes.push(note); if(notes.length>100) notes.shift();
}catch(e){} };
// Steam's toasts (on the desktop, or in a game) wait in this queue: Ludrift takes each one as it
// comes, and Steam's current toast stays empty
nt.DispatchNextToast=function(){ const q=this.m_rgNotificationToasts.splice(0); for(const n of q) keep(n,'toast'); this.m_valueCurrentToast.Set(null); };
// new entries of Steam's notification list from this Steam (Steam's servers' own come as toasts,
// which leave out what the user has already seen)
if(window.__ludriftList&&window.__ludriftList.Unregister) window.__ludriftList.Unregister();
if(nt.m_cbkNotificationTray&&typeof nt.m_cbkNotificationTray.Register==='function')
  window.__ludriftList=nt.m_cbkNotificationTray.Register(groups=>{ try{ for(const g of groups||[]) for(const n of (g&&g.notifications)||[])
    if(n&&n.eSource===1&&(n.rtCreated||0)>=since) keep(n,'list'); }catch(e){} });
// Steam's own in-game messages (the overlay's welcome, broadcasts) have nowhere to go
const overlays=nt.m_mapAppOverlayToasts; overlays.clear(); overlays.set=function(){ return this };
nt.PlayNotificationSound=function(){};
for(const k of Object.values(kinds)) if(k&&k.fnShowModal) k.fnShowModal=undefined;
nt.DispatchNextToast();
window.__ludriftNotesTaken=true;
return 'ok';
})()"#;

/// How far Steam's download of a game is now, from its downloads store (its install record is
/// written only every few minutes while it downloads): `{"done", "percent", "total", "seconds",
/// "paused", "network", "disk"}` (the bytes downloaded, null when it has none to download; the whole,
/// as Steam's own percentage, a whole number; the bytes to download; Steam's estimate of the time
/// left; bytes a second), or null while Steam isn't downloading it.
pub fn progress(page: &str, app: u64) -> Result<Value, String> {
    check_app(app)?;
    eval(
        page,
        &format!(
            r#"(()=>{{
const o=window.downloadsStore&&window.downloadsStore.m_DownloadOverview; if(!o) return null;
// one overview per Steam: this one is "0"
for(const [,v] of (typeof o.entries==='function'?o.entries():Object.entries(o))){{
  if(!v||v.update_appid!=={app}||String(v.remote_client_id)!=='0') continue;
  const steps=v.progress||[], download=steps[2]||{{}};
  const own=Number(download.bytes_total)||0;
  const total=own||Math.max(0,...steps.map(p=>Number(p.bytes_total)||0));
  return {{done:own?Number(download.bytes_in_progress)||0:null,percent:Number(v.overall_percent_complete)||0,total,seconds:Number(v.overall_estimated_time_remaining_sec)||0,paused:!!v.paused,network:Number(v.update_network_bytes_per_second)||0,disk:Number(v.update_disc_bytes_per_second)||0}};
}}
return null;
}})()"#
        ),
    )
}

/// A launch error Steam reported since [`play`], if any.
pub fn launch_error(page: &str) -> Result<Option<String>, String> {
    let v = eval(page, "window.__ludriftLaunchError||''")?;
    Ok(v.as_str().filter(|s| !s.is_empty()).map(str::to_string))
}

fn check_app(app: u64) -> Result<(), String> {
    if app == 0 || app >= 0x8000_0000 {
        return Err("not a Steam app id".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steam_that_takes_a_connection_and_says_nothing_is_given_up() {
        let mute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let page = format!("ws://{}/devtools/page/1", mute.local_addr().unwrap());
        let began = Instant::now();
        let limit = Duration::from_millis(200);
        assert!(connect(&page, WebSocketConfig::default(), limit).is_err());
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn steams_shared_context_is_asked_first() {
        let page = |t: &str, u: &str| (t.to_string(), u.to_string(), format!("ws://{t}"));
        let list = vec![
            page("SP Overlay: 1/2/0", "about:blank?createflags=4354"),
            page("Friends List", "about:blank?createflags=18"),
            page(
                "SharedJSContext",
                "https://steamloopback.host/index.html?LOCAL_HOSTNAME=x",
            ),
        ];
        assert_eq!(shared_context_first(list)[0].0, "SharedJSContext");
    }

    /// Runs the install script in Node.js, on a Steam of its own whose `LoadEula` is `licenses`.
    /// Gives its answer, and what it did.
    fn install_on(licenses: &str, accepted: &[(&str, &str)]) -> (String, String) {
        let accepted: Vec<_> = accepted
            .iter()
            .map(|(id, v)| (id.to_string(), v.to_string()))
            .collect();
        let script = install_script(268910, "/games", &accepted).unwrap();
        let steam = format!(
            r#"let state=0; const did=[];
const folder={{strFolderPath:'/games',bIsDefaultFolder:true,nFolderIndex:0}};
globalThis.window={{__ludriftParts:{{manager:{{
  InstallApp(app){{ did.push('install '+app); state=14; }}, OnShowInstallWizard(){{}},
  BShowDiskSettingsForInstall(){{ return true; }}, GetEulaWorkflow(){{ return null; }} }}}}}};
globalThis.SteamClient={{
  Apps:{{ LoadEula:async()=>{{ {licenses} }}, MarkEulaAccepted:async(app,id,v)=>did.push('accept '+id+' '+v) }},
  InstallFolder:{{ GetInstallFolders:async()=>[folder] }},
  Installs:{{ GetInstallManagerInfo:async()=>({{eInstallState:state,currentAppID:268910}}) }} }};
{script}.then(r=>console.log(r+'\n'+did.join(', ')));"#
        );
        let out = std::process::Command::new("node")
            .args(["-e", &steam])
            .output()
            .expect("Node.js runs Steam's side of this test");
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let (answer, did) = said
            .split_once('\n')
            .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        (answer.to_string(), did.trim().to_string())
    }

    /// Runs [`OWNED`] in Node.js on a Steam of its own: connected or not, with these apps.
    fn owned_on(connected: bool, store: &str) -> Value {
        let steam = format!(
            "globalThis.window={{App:{{m_cm:{{BIsConnected:()=>{connected}}},\
             m_CurrentUser:{{strAccountName:'me',bIsOfflineMode:false}}}},appStore:{store}}};\
             console.log(JSON.stringify({OWNED}))"
        );
        let out = std::process::Command::new("node")
            .args(["-e", &steam])
            .output()
            .expect("Node.js runs Steam's side of this test");
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)))
    }

    #[test]
    fn the_accounts_games_are_what_steams_library_shows() {
        let store = "{m_bIsInitialized:true,allApps:[\
            {appid:46500,display_name:'Syberia',app_type:1,subscribed_to:true},\
            {appid:7,app_type:1,subscribed_to:true},\
            {appid:9,display_name:'Refunded',app_type:1,subscribed_to:false},\
            {appid:10,display_name:'A mod',app_type:1,subscribed_to:true,third_party_mod:true},\
            {appid:228980,display_name:'Steamworks Common Redistributables',app_type:4,subscribed_to:true}]}";
        assert_eq!(owned_on(true, store), json!([[46500, "Syberia"], [7, ""]]));
        // not connected, or its list hasn't come
        assert_eq!(owned_on(false, store), Value::Null);
        assert_eq!(
            owned_on(true, "{m_bIsInitialized:false,allApps:[]}"),
            Value::Null
        );
    }

    #[test]
    fn a_game_with_no_license_left_to_accept_installs() {
        let installed = |did: &str| ("ok".to_string(), did.to_string());
        // as Steam says it, for a game without one and for one accepted before
        let none = "throw {result:42,message:'No eula for app'}";
        let license = [("268910_eula_0", "3")];
        assert_eq!(install_on(none, &[]), installed("install 268910"));
        assert_eq!(install_on(none, &license), installed("install 268910"));
        assert_eq!(install_on("return []", &[]), installed("install 268910"));
        let asks = "return [{id:'268910_eula_0',name:'Terms',version:3}]";
        assert_eq!(
            install_on(asks, &license),
            installed("accept 268910_eula_0 3, install 268910")
        );
    }

    #[test]
    fn a_license_problem_is_told_in_words() {
        let stopped = |why: &str| (why.to_string(), String::new());
        assert_eq!(
            install_on("return [{id:'268910_eula_0',name:'Terms',version:4}]", &[]),
            stopped("asks for a license Ludrift did not show (Terms)")
        );
        assert_eq!(
            install_on("throw {result:3,message:'No connection'}", &[]),
            stopped("its licenses: No connection")
        );
        assert_eq!(
            install_on("throw {result:16}", &[]),
            stopped("its licenses: error 16")
        );
    }

    /// Runs the script for a code in Node.js, on a Steam whose service for codes answers with
    /// `answer`. Gives what it told, and what was sent.
    fn redeem_on(code: &str, answer: &str) -> (Value, Value) {
        let script = redeem_script(code).unwrap();
        let steam = format!(
            r#"let sent=null;
globalThis.window={{
  subscriberAgreementStore:{{CMInterface:{{GetServiceTransport:()=>'steam'}}}},
  __ludriftParts:{{codes:{{RegisterCDKey:async(by,asked)=>{{ sent=[by,asked]; {answer} }}}}}}}};
const says=(result,body)=>({{GetEResult:()=>result,Body:()=>({{toObject:()=>body}})}});
{script}.then(r=>console.log(JSON.stringify([r,sent])));"#
        );
        let out = std::process::Command::new("node")
            .args(["-e", &steam])
            .output()
            .expect("Node.js runs Steam's side of this test");
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)))
    }

    #[test]
    fn a_code_is_sent_as_steams_own_window_sends_it() {
        let gave = "return says(1,{purchase_result_details:0,purchase_receipt_info:\
            {line_items:[{packageid:7,line_item_description:'Syberia'}]}})";
        let (told, sent) = redeem_on("AAAAA-BBBBB-CCCCC", gave);
        assert_eq!(
            told,
            json!({ "result": 1, "detail": 0, "items": ["Syberia"] })
        );
        let asked =
            json!({ "activation_code": "AAAAA-BBBBB-CCCCC", "is_request_from_client": true });
        assert_eq!(sent, json!(["steam", asked]));
        // whatever is in it stays one text
        let odd = "'});process.exit(1);//\"`";
        let (_, sent) = redeem_on(odd, "return says(2,{purchase_result_details:14})");
        assert_eq!(sent[1]["activation_code"], odd);
    }

    #[test]
    fn steam_that_says_little_or_nothing_about_a_code() {
        let (told, _) = redeem_on("A", "return says(2,{purchase_result_details:14})");
        assert_eq!(told, json!({ "result": 2, "detail": 14, "items": [] }));
        let (told, _) = redeem_on("A", "throw {result:3,message:'No connection'}");
        assert_eq!(told, json!({ "unsure": "No connection" }));
    }

    #[test]
    fn steams_agreement_counts_as_it_is_now() {
        let at = |accepted: u64, updated: u64| json!({ "accepted": accepted, "updated": updated });
        assert_eq!(agreement(&at(20, 10)), Ok(true));
        assert_eq!(agreement(&at(10, 20)), Ok(false));
        assert_eq!(agreement(&at(0, 20)), Ok(false));
        // it wasn't heard, or this Steam has none to ask
        assert!(agreement(&at(0, 0)).is_err());
        assert!(agreement(&Value::Null).is_err());
    }

    #[test]
    fn the_part_for_codes_is_looked_for_on_its_own() {
        let usual = json!(["manager", "notifications"]);
        assert!(has(&usual, &USUAL) && !has(&usual, &["codes"]));
        assert!(has(&json!(["codes"]), &["codes"]) && !has(&json!(["codes"]), &USUAL));
        // Steam before December 2026
        assert!(has(&json!(["webpack"]), &USUAL) && !has(&json!(["webpack"]), &["codes"]));
        assert!(!has(&Value::Null, &USUAL));
    }

    #[test]
    fn only_app_ids_go_in() {
        assert!(check_app(0).is_err());
        assert!(check_app(268910).is_ok());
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
