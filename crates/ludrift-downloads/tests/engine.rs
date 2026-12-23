//! The engine with the real aria2, against a small web server on this PC. Skipped, with a note,
//! where aria2 isn't installed. One test: the list is one per process.

use ludrift_core::{ActionError, Caller, Engine, Module, ModuleInfo, Registrar, Safety, action};
use ludrift_downloads::{DownloadsModule, aria2::Aria2};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: usize = 24 << 20;

fn bytes() -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    (0..SIZE)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

/// What the server saw.
#[derive(Default)]
struct Seen {
    now: AtomicUsize,
    most: AtomicUsize,
    /// Connections of /fussy it turned away.
    refused: AtomicUsize,
}

/// Serves `/file` (with another name in its answer), `/slow` (about 1 MB/s each connection) and
/// `/fussy` (two connections at most), with ranges.
fn serve(listener: TcpListener, data: Arc<Vec<u8>>, seen: Arc<Seen>) {
    for stream in listener.incoming().flatten() {
        let (data, seen) = (data.clone(), seen.clone());
        std::thread::spawn(move || answer(stream, &data, &seen));
    }
}

fn answer(mut stream: TcpStream, data: &[u8], seen: &Seen) -> Option<()> {
    let mut lines = BufReader::new(stream.try_clone().ok()?).lines();
    loop {
        let request = lines.next()?.ok()?;
        let path = request.split(' ').nth(1)?.to_string();
        let mut range = None;
        loop {
            let l = lines.next()?.ok()?;
            if l.is_empty() {
                break;
            }
            if let Some(r) = l.to_lowercase().strip_prefix("range: bytes=") {
                let (a, b) = r.split_once('-')?;
                range = Some((
                    a.parse::<usize>().ok()?,
                    b.parse::<usize>().unwrap_or(data.len() - 1),
                ));
            }
        }
        if path == "/none" {
            stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .ok()?;
            continue;
        }
        let here = seen.now.fetch_add(1, Ordering::SeqCst) + 1;
        if path == "/fussy" && here > 2 {
            seen.now.fetch_sub(1, Ordering::SeqCst);
            seen.refused.fetch_add(1, Ordering::SeqCst);
            stream
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .ok()?;
            return None;
        }
        seen.most.fetch_max(here, Ordering::SeqCst);
        let (a, b) = range.unwrap_or((0, data.len() - 1));
        let name = match path.as_str() {
            "/file" => "Content-Disposition: attachment; filename=\"Real Name.bin\"\r\n",
            _ => "",
        };
        let status = match range {
            Some(_) => format!(
                "206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}",
                data.len()
            ),
            None => "200 OK".into(),
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\n{name}Content-Length: {}\r\n\r\n",
            b - a + 1
        );
        let mut ok = stream.write_all(head.as_bytes()).is_ok();
        for part in data[a..=b].chunks(64 << 10) {
            ok = ok && stream.write_all(part).is_ok();
            if !ok {
                break;
            }
            match path.split('?').next().unwrap_or_default() {
                "/slow" => std::thread::sleep(Duration::from_millis(64)),
                "/fussy" => std::thread::sleep(Duration::from_millis(8)),
                _ => {}
            }
        }
        seen.now.fetch_sub(1, Ordering::SeqCst);
        if !ok {
            return None;
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct LinkInput {
    link: String,
}

/// A store: its addresses are the local server's.
struct Store(u16);

impl Module for Store {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "gog",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        let port = self.0;
        r.action(action(
            "gog.link",
            "Gives an address.",
            Safety::Reads,
            move |_, i: LinkInput| {
                let damaged = i.link.contains("damaged");
                if i.link.contains("gone") {
                    return Err(ActionError::failed("It isn't yours."));
                }
                Ok(json!({
                    "url": format!("http://127.0.0.1:{port}/file"),
                    "name": "../setup (1.0).exe",
                    "md5": if damaged { "0".repeat(32) } else { md5() },
                }))
            },
        ));
    }
}

fn md5() -> String {
    static MD5: Mutex<Option<String>> = Mutex::new(None);
    let mut known = MD5.lock().unwrap();
    known
        .get_or_insert_with(|| {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("x"), bytes()).unwrap();
            let out = std::process::Command::new("md5sum")
                .arg(d.path().join("x"))
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout)[..32].to_string()
        })
        .clone()
}

struct Desk {
    engine: Arc<Engine>,
    told: Arc<Mutex<Vec<String>>>,
}

impl Desk {
    fn open(port: u16) -> Desk {
        let engine = Engine::builder()
            .boxed(Box::new(DownloadsModule))
            .boxed(Box::new(Store(port)))
            .build()
            .unwrap();
        let told = Arc::new(Mutex::new(Vec::new()));
        let to = told.clone();
        engine.subscribe("notification.new", move |e| {
            let text = format!(
                "{}: {}",
                e.data["title"].as_str().unwrap(),
                e.data["body"].as_str().unwrap()
            );
            to.lock().unwrap().push(text);
        });
        Desk {
            engine: Arc::new(engine),
            told,
        }
    }

    fn call(&self, name: &str, input: Value) -> Result<Value, String> {
        self.engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    }

    /// As Ludrift's window program does.
    fn host(&self) -> std::thread::JoinHandle<()> {
        let engine = self.engine.clone();
        let t = std::thread::spawn(move || {
            engine
                .call(Caller::Window, "downloads.host", Value::Null)
                .unwrap();
        });
        while !ludrift_downloads::manager::hosting() {
            std::thread::sleep(Duration::from_millis(10));
        }
        t
    }

    fn item(&self, id: &Value) -> Value {
        let list = self.call("downloads.list", Value::Null).unwrap();
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == *id)
            .cloned()
            .unwrap_or_default()
    }

    fn until(&self, id: &Value, what: impl Fn(&Value) -> bool) -> Value {
        let from = Instant::now();
        loop {
            let i = self.item(id);
            if what(&i) {
                return i;
            }
            assert!(from.elapsed() < Duration::from_secs(60), "stuck at {i}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn same(file: &str, data: &[u8]) {
    assert!(std::fs::read(file).unwrap() == data, "{file} differs");
}

#[test]
fn the_engine() {
    if Aria2::installed().is_none() {
        eprintln!("skipped: aria2 isn't installed");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("to");
    // SAFETY: the only test of this program, before any other thread starts
    unsafe {
        for (k, p) in [
            ("LUDRIFT_CONFIG_DIR", "config"),
            ("LUDRIFT_STATE_DIR", "state"),
            ("LUDRIFT_CACHE_DIR", "cache"),
            ("LUDRIFT_RUNTIME_DIR", "run"),
        ] {
            std::env::set_var(k, d.path().join(p));
        }
    }
    let data = Arc::new(bytes());
    let seen = Arc::new(Seen::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn({
        let (data, seen) = (data.clone(), seen.clone());
        move || serve(listener, data, seen)
    });
    let url = |p: &str| format!("http://127.0.0.1:{port}/{p}");
    let desk = Desk::open(port);
    let add = |link: String| desk.call("downloads.add", json!({ "link": link, "folder": to }));
    let left = || -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(&to)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        all.sort();
        all
    };

    // in the terminal, with no Ludrift open: followed to its end, under the name the server gives
    let done = add(url("file")).unwrap();
    assert_eq!(
        (&done["state"], &done["name"]),
        (&json!("done"), &json!("Real Name.bin"))
    );
    same(done["file"].as_str().unwrap(), &data);
    assert!(
        add(url("none"))
            .unwrap_err()
            .contains("doesn't have this file")
    );

    // with Ludrift open: the same name again, and only that: nothing half done in sight
    let open = desk.host();
    let again = add(url("file")).unwrap();
    let again = desk.until(&again["id"], |i| i["state"] == "done");
    assert_eq!(again["name"], "Real Name (2).bin");
    assert_eq!(left(), ["Real Name (2).bin", "Real Name.bin"]);
    assert!(add("file:///etc/passwd".into()).is_err());

    // paused, Ludrift closed and opened again, gone on
    let slow = add(url("slow")).unwrap()["id"].clone();
    let half = |i: &Value| i["done"].as_u64().unwrap_or(0) > 4 << 20;
    desk.until(&slow, half);
    assert!(
        add(url("slow"))
            .unwrap_err()
            .contains("in the list already")
    );
    desk.call("downloads.pause", json!({ "id": slow })).unwrap();
    let paused = desk.until(&slow, |i| i["state"] == "paused")["done"]
        .as_u64()
        .unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(left().len(), 3, "its hidden folder is there");
    desk.call("downloads.leave", Value::Null).unwrap();
    open.join().unwrap();
    let open = desk.host();
    assert_eq!(desk.item(&slow)["state"], "paused");
    seen.most.store(0, Ordering::SeqCst);
    desk.call("downloads.resume", json!({ "id": slow }))
        .unwrap();
    let on = desk.until(&slow, |i| {
        i["state"] != "waiting" && i["speed"].as_u64() > Some(0)
    });
    assert!(
        on["done"].as_u64().unwrap() + (2 << 20) >= paused,
        "from where it was: {on}"
    );
    let slow = desk.until(&slow, |i| i["state"] == "done");
    same(slow["file"].as_str().unwrap(), &data);
    assert!(seen.most.load(Ordering::SeqCst) > 4, "many connections");

    // one at a time: the second waits for its turn, and gets it when it's asked for
    let one = add(url("slow?1")).unwrap()["id"].clone();
    let two = add(url("slow?2")).unwrap()["id"].clone();
    let works = |i: &Value| i["speed"].as_u64() > Some(0);
    desk.until(&one, works);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(desk.item(&two)["state"], "waiting");
    let line = || desk.call("downloads.line", Value::Null).unwrap();
    assert_eq!(line()["now"], format!("link:{one}"));
    desk.call("downloads.resume", json!({ "item": format!("link:{two}") }))
        .unwrap();
    desk.until(&two, works);
    assert_eq!(desk.item(&one)["state"], "waiting");
    // paused, the first doesn't go on in its place
    desk.call("downloads.pause", json!({ "id": two })).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(desk.item(&one)["state"], "waiting");
    assert_eq!(
        (&line()["held"], &line()["now"]),
        (&json!(true), &Value::Null)
    );
    // taken out, the line isn't held for one that's gone, but the user's pause stays
    for id in [&two, &one] {
        desk.call("downloads.remove", json!({ "id": id })).unwrap();
    }
    let from = Instant::now();
    while line()["items"] != json!([]) || left().len() > 3 {
        assert!(from.elapsed() < Duration::from_secs(10), "{}", line());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(line()["held"], false);

    // a game stands in the same line: the link waits until it's done
    let game = ludrift_core::line::Item::Game(1);
    ludrift_core::line::join(ludrift_core::line::Place {
        item: game,
        name: "Syberia".into(),
        paused: false,
        again: None,
    });
    let working = ludrift_core::line::take(game).unwrap();
    let link = add(url("slow?3")).unwrap()["id"].clone();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(desk.item(&link)["state"], "waiting");
    ludrift_core::line::leave(game);
    // (it has its turn, and waits until the game has stopped)
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(desk.item(&link)["state"], "waiting");
    drop(working);
    desk.until(&link, works);
    desk.call("downloads.remove", json!({ "id": link }))
        .unwrap();

    // a server that won't have many connections still gives its file
    let fussy = add(url("fussy")).unwrap()["id"].clone();
    let fussy = desk.until(&fussy, |i| i["state"] == "done" || i["state"] == "failed");
    assert_eq!(fussy["state"], "done", "{fussy}");
    same(fussy["file"].as_str().unwrap(), &data);

    // a store's file: its own address each time, its name made safe, its checksum looked at
    let setup = add("gog://1/installer/en1installer0".into()).unwrap()["id"].clone();
    let setup = desk.until(&setup, |i| i["state"] == "done");
    assert_eq!(setup["name"], "_setup (1.0).exe");
    let bad = add("gog://1/installer/damaged".into()).unwrap()["id"].clone();
    let bad = desk.until(&bad, |i| i["state"] == "failed");
    assert!(bad["why"].as_str().unwrap().contains("damaged"), "{bad}");
    let gone = add("gog://1/installer/gone".into()).unwrap()["id"].clone();
    assert!(
        desk.until(&gone, |i| i["state"] == "failed")["why"]
            .as_str()
            .unwrap()
            .contains("isn't yours")
    );

    // taken out: what there was of it goes, a finished one's file stays
    let there = left();
    let away = add(url("slow")).unwrap()["id"].clone();
    desk.until(&away, half);
    assert_eq!(left().len(), there.len() + 1);
    desk.call("downloads.remove", json!({ "id": away }))
        .unwrap();
    let from = Instant::now();
    while left() != there {
        assert!(from.elapsed() < Duration::from_secs(10), "{:?}", left());
        std::thread::sleep(Duration::from_millis(50));
    }
    desk.call("downloads.remove", json!({ "id": setup["id"] }))
        .unwrap();
    assert!(Path::new(setup["file"].as_str().unwrap()).exists());

    desk.call("downloads.leave", Value::Null).unwrap();
    open.join().unwrap();

    // one that a killed Ludrift left behind is ended before the next one starts
    let conf = d.path().join("run/aria2-999999999-1.conf");
    std::fs::write(&conf, "enable-rpc=true\nquiet=true\n").unwrap();
    let mut orphan = std::process::Command::new(Aria2::installed().unwrap())
        .arg(format!("--conf-path={}", conf.display()))
        .arg("--rpc-listen-port=47611")
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(orphan.try_wait().unwrap().is_none(), "it runs");
    // (reaped meanwhile: this process is its parent, as Ludrift wouldn't be)
    let reaper = std::thread::spawn(move || orphan.wait().unwrap());
    ludrift_downloads::aria2::end_orphans();
    reaper.join().unwrap();
    assert!(!conf.exists());

    let told = desk.told.lock().unwrap().clone();
    assert!(
        told.contains(&"Real Name (2).bin: Download complete.".to_string()),
        "{told:?}"
    );
    assert!(
        told.iter()
            .any(|t| t.contains("isn't downloaded: The file arrived damaged")),
        "{told:?}"
    );
}
