//! Asking HoYoverse's servers.

use std::io::Read;
use std::time::Duration;

/// How long a server may say nothing before it's asked again. A pause waits for it too.
const SILENCE: Duration = Duration::from_secs(15);

/// Why something didn't come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// It isn't there: asking again doesn't help.
    Gone(String),
    /// The network or the server: it may work the next time.
    Now(String),
}

/// Where the lists, pieces and patches come from.
pub trait Web: Sync {
    /// The bytes of a file on the server from `at` on, `len` of them, given to `take` as they come;
    /// `false` from it: no more. It may end early without an error: the caller asks for the rest.
    fn bytes(
        &self,
        url: &str,
        at: u64,
        len: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), Trouble>;
}

/// The internet.
pub struct Internet(ureq::Agent);

impl Default for Internet {
    fn default() -> Self {
        Internet::over(true)
    }
}

impl Internet {
    fn over(https: bool) -> Internet {
        let agent = ureq::Agent::config_builder()
            .https_only(https)
            .user_agent("ludrift")
            .timeout_connect(Some(SILENCE))
            .timeout_per_read(Some(SILENCE))
            .timeout_recv_response(Some(SILENCE * 2))
            .max_idle_connections_per_host(crate::work::WORKERS)
            .build()
            .new_agent();
        Internet(agent)
    }
}

impl Web for Internet {
    fn bytes(
        &self,
        url: &str,
        at: u64,
        len: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), Trouble> {
        if len == 0 {
            return Ok(());
        }
        let last = at.saturating_add(len - 1);
        let answer = self
            .0
            .get(url)
            .header("Range", format!("bytes={at}-{last}"))
            .call();
        let mut answer = answer.map_err(|e| {
            let host = url.split('/').nth(2).unwrap_or(url);
            match e {
                ureq::Error::StatusCode(code @ (400..=407 | 410..=428)) => {
                    Trouble::Gone(format!("{host} doesn't give it (error {code})."))
                }
                e => Trouble::Now(format!("{host}: {e}")),
            }
        })?;
        // one that can't give a part of a file gives all of it: right when it's asked from its start
        if at > 0 && answer.status() != 206 {
            return Err(Trouble::Gone(
                "The server doesn't give parts of its files.".into(),
            ));
        }
        let mut body = answer.body_mut().as_reader().take(len);
        let mut block = [0; 64 << 10];
        loop {
            match body.read(&mut block) {
                Ok(0) => return Ok(()),
                Ok(n) if take(&block[..n]) => {}
                Ok(_) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(Trouble::Now(e.to_string())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A server that answers one request after another, and what it was asked for.
    fn server(answers: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", l.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for a in answers {
                let (mut s, _) = l.accept().unwrap();
                let mut range = String::new();
                for line in BufReader::new(&s).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(r) = line.strip_prefix("range: ") {
                        range = r.into();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                asked.push(range);
                s.write_all(a.as_bytes()).unwrap();
            }
            asked
        });
        (url, asked)
    }

    fn got(web: &Internet, url: &str, at: u64, len: u64) -> (Vec<u8>, Result<(), Trouble>) {
        let mut out = Vec::new();
        let r = web.bytes(url, at, len, &mut |b| {
            out.extend(b);
            true
        });
        (out, r)
    }

    #[test]
    fn it_asks_for_the_bytes_it_needs() {
        let (url, asked) = server(vec![
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nConnection: close\r\n\r\ncde",
            // the whole file, though only its start was asked for
            "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef",
            "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef",
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            // it breaks off
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 9\r\nConnection: close\r\n\r\nab",
        ]);
        let web = Internet::over(false);
        assert_eq!(got(&web, &url, 2, 3), (b"cde".to_vec(), Ok(())));
        assert_eq!(got(&web, &url, 0, 4), (b"abcd".to_vec(), Ok(())));
        assert!(matches!(got(&web, &url, 2, 3).1, Err(Trouble::Gone(_))));
        assert!(matches!(got(&web, &url, 0, 3).1, Err(Trouble::Gone(_))));
        assert!(matches!(got(&web, &url, 0, 3).1, Err(Trouble::Now(_))));
        let (some, why) = got(&web, &url, 0, 9);
        assert_eq!(some, b"ab");
        assert!(matches!(why, Err(Trouble::Now(_))));
        // nothing to ask for
        assert_eq!(got(&web, &url, 5, 0), (Vec::new(), Ok(())));
        assert_eq!(
            asked.join().unwrap(),
            [
                "bytes=2-4",
                "bytes=0-3",
                "bytes=2-4",
                "bytes=0-2",
                "bytes=0-2",
                "bytes=0-8"
            ]
        );
    }

    #[test]
    fn only_https_outside_tests() {
        let r = got(&Internet::default(), "http://127.0.0.1:9/x", 0, 3);
        assert!(matches!(r.1, Err(Trouble::Now(_))));
    }
}
