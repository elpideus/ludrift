//! The aria2 program, run hidden and driven over its JSON-RPC, as the user's adl does. It listens on
//! this PC only, behind a secret made for each run and kept out of its command line.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// What aria2 always runs with (adl's settings, but for what each download sets).
const ALWAYS: &[(&str, &str)] = &[
    ("enable-rpc", "true"),
    // a big torrent's file goes in one request
    ("rpc-max-request-size", "64M"),
    ("rpc-listen-all", "false"),
    ("quiet", "true"),
    ("min-split-size", "1M"),
    ("piece-length", "1M"),
    ("disk-cache", "64M"),
    ("continue", "true"),
    // a server that can't go on from what's there: from the start, not a failure
    ("always-resume", "false"),
    ("auto-file-renaming", "false"),
    ("allow-overwrite", "false"),
    ("max-tries", "5"),
    ("retry-wait", "3"),
    ("timeout", "30"),
    ("connect-timeout", "15"),
    ("auto-save-interval", "10"),
    ("check-certificate", "true"),
    ("user-agent", "Ludrift/0.1 (Linux game launcher)"),
    // the list is Ludrift's: aria2 asks nobody's
    ("follow-metalink", "false"),
    ("follow-torrent", "false"),
    // what's added here is kept here
    ("rpc-save-upload-metadata", "false"),
    // torrents: their data's description is kept by Ludrift, the rest is added paused
    ("pause-metadata", "true"),
    ("bt-save-metadata", "true"),
    ("bt-remove-unselected-file", "true"),
    ("max-overall-upload-limit", "1M"),
];

pub struct Aria2 {
    child: Child,
    address: String,
    secret: String,
    agent: ureq::Agent,
    conf: PathBuf,
}

/// An error aria2 answered with (or its silence).
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError(pub String);

impl Aria2 {
    /// Whether the program is here.
    pub fn installed() -> Option<PathBuf> {
        std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("aria2c"))
                .find(|f| f.is_file())
        })
    }

    /// Starts it, with these global options besides its usual ones.
    pub fn start(options: &[(&str, String)]) -> Result<Aria2, String> {
        let program =
            Aria2::installed().ok_or("Downloads need aria2: install it with your system.")?;
        // another program may take the free port in between: then once more
        let mut last = String::new();
        for _ in 0..3 {
            match Aria2::start_once(&program, options) {
                Ok(a) => return Ok(a),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn start_once(program: &Path, options: &[(&str, String)]) -> Result<Aria2, String> {
        use std::os::unix::fs::OpenOptionsExt as _;
        use std::os::unix::process::CommandExt as _;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("aria2: {e}"))?
            .port();
        let secret = secret()?;
        let dir = ludrift_core::dirs::runtime();
        let told = |e: std::io::Error| format!("{}: {e}", dir.display());
        std::fs::create_dir_all(&dir).map_err(told)?;
        let conf = dir.join(format!("aria2-{}-{port}.conf", std::process::id()));
        let cache = ludrift_core::dirs::cache().join("downloads");
        let _ = std::fs::create_dir_all(&cache);
        let mut text: String = ALWAYS.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        for (k, v) in options {
            text.push_str(&format!("{k}={v}\n"));
        }
        text.push_str(&format!(
            "rpc-listen-port={port}\nrpc-secret={secret}\nstop-with-process={}\ndht-file-path={}\n",
            std::process::id(),
            cache.join("dht.dat").display(),
        ));
        // only the user can read it: the secret is in there
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&conf)
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            .map_err(told)?;
        let child = Command::new(program)
            .arg(format!("--conf-path={}", conf.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Ctrl+C in a terminal is Ludrift's to handle
            .process_group(0)
            .spawn()
            .map_err(|e| format!("aria2 didn't start: {e}"))?;
        let mut aria = Aria2 {
            child,
            address: format!("http://127.0.0.1:{port}/jsonrpc"),
            secret,
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(10)))
                .http_status_as_error(false)
                .build()
                .new_agent(),
            conf,
        };
        let started = Instant::now();
        loop {
            if aria.call("aria2.getVersion", vec![]).is_ok() {
                return Ok(aria);
            }
            if !aria.alive() || started.elapsed() > Duration::from_secs(10) {
                return Err("aria2 didn't start.".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn call(&self, method: &str, mut params: Vec<Value>) -> Result<Value, RpcError> {
        params.insert(0, json!(format!("token:{}", self.secret)));
        let body = json!({ "jsonrpc": "2.0", "id": "ludrift", "method": method, "params": params });
        let text = self
            .agent
            .post(&self.address)
            .header("Content-Type", "application/json")
            // aria2 doesn't end while a connection to it is open
            .header("Connection", "close")
            .send(body.to_string())
            .and_then(|mut r| r.body_mut().read_to_string())
            .map_err(|e| RpcError(format!("aria2 doesn't answer: {e}")))?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| RpcError("aria2 sent something else than JSON".into()))?;
        match v["error"]["message"].as_str() {
            Some(e) => Err(RpcError(e.to_string())),
            None => Ok(v["result"].clone()),
        }
    }
}

impl Drop for Aria2 {
    /// Ends it. It writes down how far each download is, but doesn't say goodbye to every tracker.
    fn drop(&mut self) {
        // its first signal ends it well, its second one sooner (asked over RPC it takes its time)
        for wait in [1500, 3000] {
            if !self.alive() {
                break;
            }
            // SAFETY: kill only sends a signal; the process is ours and not waited for yet
            unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
            let asked = Instant::now();
            while self.alive() && asked.elapsed() < Duration::from_millis(wait) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.conf);
    }
}

/// Ends what a Ludrift that was killed left running: it would write the same files as a new one.
/// (It ends by itself too, a little later.) Their settings' files name them.
pub fn end_orphans() {
    let Ok(entries) = std::fs::read_dir(ludrift_core::dirs::runtime()) else {
        return;
    };
    for conf in entries.flatten().map(|e| e.path()) {
        let Some(owner) = conf
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| {
                n.strip_prefix("aria2-")?
                    .strip_suffix(".conf")?
                    .split('-')
                    .next()
            })
            .and_then(|pid| pid.parse::<i32>().ok())
        else {
            continue;
        };
        if owner == std::process::id() as i32 || Path::new(&format!("/proc/{owner}")).exists() {
            continue;
        }
        let asked = Instant::now();
        while let Some(pid) = runs_with(&conf) {
            // SAFETY: kill only sends a signal; the process carries this file of Ludrift's
            unsafe { libc::kill(pid, libc::SIGTERM) };
            if asked.elapsed() > Duration::from_secs(5) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = std::fs::remove_file(&conf);
    }
}

/// The aria2 started with this settings' file.
fn runs_with(conf: &Path) -> Option<i32> {
    let wanted = format!("--conf-path={}", conf.display());
    std::fs::read_dir("/proc")
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .find(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| {
                let mut words = c.split(|b| *b == 0);
                words.next().is_some_and(|p| p.ends_with(b"aria2c"))
                    && words.any(|w| w == wanted.as_bytes())
            })
        })
}

/// 32 hexadecimal digits from the system's randomness.
fn secret() -> Result<String, String> {
    use std::io::Read as _;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("/dev/urandom: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
