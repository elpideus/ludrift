//! A screen nobody sees, for an installer that needs its window and no one to go through it: a
//! virtual display (Xvfb), else Gamescope without a window. It's there until it's dropped.

use std::io::{BufRead as _, BufReader};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

pub struct Screen {
    server: Child,
    display: String,
}

impl Screen {
    /// None: neither program is there, or it doesn't start.
    pub fn new() -> Option<Screen> {
        let mut xvfb = Command::new("Xvfb");
        // it takes the first free number, and tells which
        xvfb.args(["-displayfd", "1", "-screen", "0", "1280x800x24"])
            .args(["-nolisten", "tcp"]);
        let mut gamescope = Command::new("gamescope");
        gamescope
            .args(["--backend", "headless", "-W", "1280", "-H", "800", "--"])
            .args(["sh", "-c", "echo \"ludrift$DISPLAY\"; exec sleep infinity"]);
        Screen::from(xvfb, "").or_else(|| Screen::from(gamescope, "ludrift:"))
    }

    /// Starts a display server, which prints its number behind `before`.
    fn from(mut server: Command, before: &str) -> Option<Screen> {
        server
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0);
        // SAFETY: prctl is safe between fork and exec. It ends with Ludrift, however that ends.
        unsafe {
            server.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut server = server.spawn().ok()?;
        let out = server.stdout.take()?;
        let mut screen = Screen {
            server,
            display: String::new(),
        };
        let (tx, number) = mpsc::channel();
        let before = before.to_string();
        std::thread::spawn(move || {
            // read to its end: a full pipe would hold the server up
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let n = line
                    .strip_prefix(&before)
                    .and_then(|n| n.parse::<u32>().ok());
                if let Some(n) = n {
                    let _ = tx.send(n);
                }
            }
        });
        let n = number.recv_timeout(Duration::from_secs(10)).ok()?;
        screen.display = format!(":{n}");
        Some(screen)
    }

    /// Has a program open its windows there.
    pub fn show(&self, program: &mut Command) {
        program
            .env("DISPLAY", &self.display)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XAUTHORITY")
            .env_remove("PROTON_ENABLE_WAYLAND");
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // its group: Gamescope starts others
        // SAFETY: kill only sends a signal, to the group this one was started in
        unsafe { libc::kill(-(self.server.id() as i32), libc::SIGTERM) };
        let _ = self.server.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_says_its_number_and_ends_when_its_dropped() {
        let sh = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            c
        };
        assert!(Screen::from(Command::new("/nowhere/Xvfb"), "").is_none());
        // it ends without a number
        assert!(Screen::from(sh("echo no display"), "").is_none());
        let s = Screen::from(
            sh("echo hello; echo 'ludrift:7'; exec sleep 60"),
            "ludrift:",
        );
        let s = s.unwrap();
        assert_eq!(s.display, ":7");
        let mut c = Command::new("true");
        s.show(&mut c);
        let set: Vec<_> = c.get_envs().filter_map(|(k, v)| Some((k, v?))).collect();
        assert_eq!(set, [("DISPLAY".as_ref(), ":7".as_ref())]);
        let pid = s.server.id();
        drop(s);
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
    }
}
