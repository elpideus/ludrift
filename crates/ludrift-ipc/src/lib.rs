//! One engine, many front ends (SPEC.md section 4).
//!
//! The window serves its engine on a local socket, `$XDG_RUNTIME_DIR/ludrift.sock` (only the user can
//! reach it). While it's open, the `ludrift` terminal command and the MCP server send their calls
//! there, so everything shares one live engine: a change from the terminal or an AI shows up in the
//! window at once, and an AI's change can be approved in a dialog. With no window open, they run
//! their own engine, as before.
//!
//! The protocol is one JSON object per line:
//! - call: `{"id": 1, "call": "library.list", "input": {…}, "caller": "terminal"}`
//!   → `{"id": 1, "ok": …}` or `{"id": 1, "error": {"kind": "denied", "message": "…"}}`
//! - events: `{"id": 2, "subscribe": "library."}` → `{"id": 2, "ok": true}`, then
//!   `{"event": {"topic": "library.changed", "data": …}}` lines as things happen.

use ludrift_core::{ActionError, Caller, Engine, Event};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Where the window's socket is: `LUDRIFT_SOCKET`, else `$XDG_RUNTIME_DIR/ludrift.sock`.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("LUDRIFT_SOCKET").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| {
            // no runtime dir: a private folder in /tmp
            let uid = unsafe_uid();
            let dir = PathBuf::from(format!("/tmp/ludrift-{uid}"));
            let _ = std::fs::create_dir_all(&dir);
            dir
        });
    dir.join("ludrift.sock")
}

fn unsafe_uid() -> u32 {
    // the owner of our own /proc entry is us: avoids a libc dependency for getuid
    std::fs::metadata("/proc/self")
        .map(|m| std::os::unix::fs::MetadataExt::uid(&m))
        .unwrap_or(0)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum WireCaller {
    Window,
    Terminal,
    Ai,
}

impl From<Caller> for WireCaller {
    fn from(c: Caller) -> Self {
        match c {
            Caller::Window => WireCaller::Window,
            Caller::Terminal => WireCaller::Terminal,
            Caller::Ai => WireCaller::Ai,
        }
    }
}

impl From<WireCaller> for Caller {
    fn from(c: WireCaller) -> Self {
        match c {
            WireCaller::Window => Caller::Window,
            WireCaller::Terminal => Caller::Terminal,
            WireCaller::Ai => Caller::Ai,
        }
    }
}

#[derive(Deserialize)]
struct Request {
    id: u64,
    call: Option<String>,
    #[serde(default)]
    input: Value,
    caller: Option<WireCaller>,
    subscribe: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct WireError {
    kind: String,
    message: String,
}

fn to_wire(e: &ActionError) -> WireError {
    let (kind, message) = match e {
        ActionError::NotFound(m) => ("not_found", m.clone()),
        ActionError::BadInput(m) => ("bad_input", m.clone()),
        ActionError::Denied(m) => ("denied", m.clone()),
        ActionError::Failed(m) => ("failed", m.clone()),
    };
    WireError {
        kind: kind.into(),
        message,
    }
}

fn from_wire(e: WireError) -> ActionError {
    match e.kind.as_str() {
        "not_found" => ActionError::NotFound(e.message),
        "bad_input" => ActionError::BadInput(e.message),
        "denied" => ActionError::Denied(e.message),
        _ => ActionError::Failed(e.message),
    }
}

// ------------------------------------------------------------------------------------------ server

/// A running server. Dropping it stops listening and removes the socket.
pub struct Server {
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Why the server didn't start.
#[derive(Debug)]
pub enum ServeError {
    /// Another Ludrift already serves on this socket.
    AlreadyRunning,
    Io(std::io::Error),
}

impl std::fmt::Display for ServeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServeError::AlreadyRunning => write!(f, "another Ludrift window is already open"),
            ServeError::Io(e) => write!(f, "can't open Ludrift's socket: {e}"),
        }
    }
}

/// Serves `engine` on the socket from a background thread, one thread per connection.
pub fn serve(engine: Arc<Engine>) -> Result<Server, ServeError> {
    serve_at(engine, &socket_path())
}

/// [`serve`] on a given socket path (tests).
pub fn serve_at(engine: Arc<Engine>, path: &Path) -> Result<Server, ServeError> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(ServeError::AlreadyRunning);
        }
        // left over by a Ludrift that didn't close cleanly
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path).map_err(ServeError::Io)?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let engine = engine.clone();
            std::thread::spawn(move || handle(engine, stream));
        }
    });
    Ok(Server {
        path: path.to_path_buf(),
    })
}

fn handle(engine: Arc<Engine>, stream: UnixStream) {
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let writer = Arc::new(Mutex::new(writer));
    let send = {
        let writer = writer.clone();
        move |v: Value| -> bool {
            let mut w = writer.lock().unwrap_or_else(|e| e.into_inner());
            writeln!(w, "{v}").and_then(|_| w.flush()).is_ok()
        }
    };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                send(
                    serde_json::json!({ "id": 0, "error": { "kind": "bad_input", "message": e.to_string() } }),
                );
                continue;
            }
        };
        if let Some(topic) = req.subscribe {
            let events = writer.clone();
            engine.subscribe(&topic, move |event: &Event| {
                let mut w = events.lock().unwrap_or_else(|e| e.into_inner());
                // a closed connection just stops hearing events
                let _ = writeln!(w, "{}", serde_json::json!({ "event": event }))
                    .and_then(|_| w.flush());
            });
            send(serde_json::json!({ "id": req.id, "ok": true }));
            continue;
        }
        let Some(name) = req.call else {
            send(
                serde_json::json!({ "id": req.id, "error": { "kind": "bad_input", "message": "say what to call" } }),
            );
            continue;
        };
        let caller: Caller = req.caller.unwrap_or(WireCaller::Terminal).into();
        let reply = match engine.call(caller, &name, req.input) {
            Ok(v) => serde_json::json!({ "id": req.id, "ok": v }),
            Err(e) => serde_json::json!({ "id": req.id, "error": to_wire(&e) }),
        };
        if !send(reply) {
            break;
        }
    }
}

// ------------------------------------------------------------------------------------------ client

/// A connection to the window's engine.
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next: u64,
}

impl Client {
    /// Connects when a window is serving; `None` otherwise.
    pub fn connect() -> Option<Client> {
        Client::connect_at(&socket_path())
    }

    /// [`Client::connect`] at a given socket path (tests).
    pub fn connect_at(path: &Path) -> Option<Client> {
        let stream = UnixStream::connect(path).ok()?;
        Some(Client {
            writer: stream.try_clone().ok()?,
            reader: BufReader::new(stream),
            next: 1,
        })
    }

    /// Calls an action on the window's engine.
    pub fn call(
        &mut self,
        caller: Caller,
        action: &str,
        input: Value,
    ) -> Result<Value, ActionError> {
        let id = self.next;
        self.next += 1;
        let req = serde_json::json!({
            "id": id,
            "call": action,
            "input": input,
            "caller": WireCaller::from(caller),
        });
        let lost = |e: std::io::Error| ActionError::failed(format!("lost the Ludrift window: {e}"));
        writeln!(self.writer, "{req}").map_err(lost)?;
        loop {
            let mut line = String::new();
            if self.reader.read_line(&mut line).map_err(lost)? == 0 {
                return Err(ActionError::failed("the Ludrift window closed"));
            }
            let reply: Value = serde_json::from_str(&line).map_err(|e| {
                ActionError::failed(format!("the Ludrift window sent bad JSON: {e}"))
            })?;
            if reply.get("id").and_then(Value::as_u64) != Some(id) {
                continue; // an event, or an old reply
            }
            if let Some(err) = reply.get("error") {
                let err: WireError = serde_json::from_value(err.clone()).unwrap_or(WireError {
                    kind: "failed".into(),
                    message: err.to_string(),
                });
                return Err(from_wire(err));
            }
            return Ok(reply.get("ok").cloned().unwrap_or(Value::Null));
        }
    }
}

/// Passes every event of a separate engine (one started with `--local`, like the play-session
/// tracker) on to the window's engine, when a window is open at that moment. So the window hears
/// that a session ended even though another process recorded it.
pub fn forward_events(engine: &Engine) {
    forward(engine, socket_path(), true);
}

/// [`forward_events`] to a given socket path (tests).
pub fn forward_events_to(engine: &Engine, path: PathBuf) {
    forward(engine, path, false);
}

/// Passes every event on to the window's engine. With `start_window`, a notification that finds no
/// window starts Ludrift's window program windowless (`ludrift-gui --background`) to show it: a
/// game's notifications show even with Ludrift's window closed.
fn forward(engine: &Engine, path: PathBuf, start_window: bool) {
    engine.subscribe("", move |event| {
        let input = serde_json::json!({ "topic": event.topic, "data": event.data });
        let mut client = Client::connect_at(&path);
        if client.is_none() && start_window && event.topic == ludrift_core::Notification::TOPIC {
            client = start_windowless(&path);
        }
        if let Some(mut client) = client {
            client.call(Caller::Terminal, "events.emit", input).ok();
        }
    });
}

/// Shows a notification in the running Ludrift; with `start`, one that isn't running starts
/// windowless for it. Gives whether Ludrift took it.
pub fn tell(n: &ludrift_core::Notification, start: bool) -> bool {
    let path = socket_path();
    let client =
        Client::connect_at(&path).or_else(|| start.then(|| start_windowless(&path)).flatten());
    let Some(mut client) = client else {
        return false;
    };
    let event = n.event();
    let input = serde_json::json!({ "topic": event.topic, "data": event.data });
    client.call(Caller::Terminal, "events.emit", input).is_ok()
}

/// Starts `ludrift-gui --background` (not again within a few seconds) and waits for its socket.
fn start_windowless(path: &Path) -> Option<Client> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
    let has_screen = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    let gui = ludrift_core::runner::ludrift_gui().filter(|_| has_screen)?;
    {
        let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
        if started.is_none_or(|t| t.elapsed() > Duration::from_secs(15)) {
            let spawned = std::process::Command::new(gui)
                .arg("--background")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            if let Ok(mut child) = spawned {
                // reaped when it quits, so it isn't left a zombie of this process
                std::thread::spawn(move || child.wait());
                *started = Some(Instant::now());
            }
        }
    }
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until {
        if let Some(client) = Client::connect_at(path) {
            return Some(client);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// Calls an action on the window's engine when a window is open, else on `local`.
pub fn call(
    local: &Engine,
    caller: Caller,
    action: &str,
    input: Value,
) -> Result<Value, ActionError> {
    match Client::connect() {
        Some(mut client) => client.call(caller, action, input),
        None => local.call(caller, action, input),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::{Module, ModuleInfo, NoInput, Registrar, Safety, action};

    struct Counter;
    impl Module for Counter {
        fn info(&self) -> ModuleInfo {
            ModuleInfo {
                id: "counter",
                name: "Counter",
                summary: "",
            }
        }
        fn register(&self, r: &mut Registrar) {
            r.action(action(
                "counter.bump",
                "Bumps.",
                Safety::Changes,
                |cx, _: NoInput| {
                    cx.emit(Event::new("counter.bumped", Value::Null));
                    Ok("bumped")
                },
            ));
        }
    }

    #[test]
    fn a_separate_engine_tells_the_window_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.sock");
        let window = Arc::new(Engine::builder().build().unwrap());
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let h = heard.clone();
        window.subscribe("game.", move |e| h.lock().unwrap().push(e.topic.clone()));
        let _server = serve_at(window, &path).unwrap();

        // the play-session tracker's own engine
        let tracker = Engine::builder().module(Counter).build().unwrap();
        forward_events_to(&tracker, path);
        tracker.emit(&Event::new(
            "game.stopped",
            serde_json::json!({ "game": 7 }),
        ));
        assert_eq!(*heard.lock().unwrap(), ["game.stopped"]);
    }

    #[test]
    fn calls_and_events_cross_the_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("l.sock");
        let engine = Arc::new(Engine::builder().module(Counter).build().unwrap());
        let server = serve_at(engine.clone(), &path).unwrap();

        let mut c = Client::connect_at(&path).unwrap();
        assert_eq!(
            c.call(Caller::Terminal, "counter.bump", Value::Null)
                .unwrap(),
            "bumped"
        );
        assert!(matches!(
            c.call(Caller::Terminal, "nope.nope", Value::Null),
            Err(ActionError::NotFound(_))
        ));
        // the AI rules apply on the serving engine: no approver there, so a change is refused
        assert!(matches!(
            c.call(Caller::Ai, "counter.bump", Value::Null),
            Err(ActionError::Denied(_))
        ));

        // events reach a subscriber
        let mut sub = UnixStream::connect(&path).unwrap();
        writeln!(sub, r#"{{"id": 9, "subscribe": "counter."}}"#).unwrap();
        let mut lines = BufReader::new(sub.try_clone().unwrap()).lines();
        assert!(lines.next().unwrap().unwrap().contains("\"ok\":true"));
        c.call(Caller::Terminal, "counter.bump", Value::Null)
            .unwrap();
        let event = lines.next().unwrap().unwrap();
        assert!(event.contains("counter.bumped"), "{event}");

        // a second server on the same socket is refused; after dropping, the socket goes away
        assert!(matches!(
            serve_at(engine, &path),
            Err(ServeError::AlreadyRunning)
        ));
        drop(server);
        assert!(!path.exists());
    }

    #[test]
    fn no_window_no_client() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Client::connect_at(&dir.path().join("none.sock")).is_none());
    }
}
