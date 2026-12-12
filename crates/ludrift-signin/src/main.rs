//! Ludrift's sign-in window: a small browser (the system's WebKit) that opens a store's login page
//! and watches where it goes. When the login reaches the address Ludrift waits for, the window
//! hands the result to Ludrift on its standard output and closes. Nothing to copy or paste.
//!
//!     ludrift-signin --title "Sign in to GOG" --url <login page> --until <part of an address> [--read url|page]
//!
//! - `--read url` (default): the address that was reached ("…on_login_success?code=…"). Ludrift
//!   doesn't load it.
//! - `--read page`: the text of the page at that address (Epic shows its code as JSON there).
//!
//! Prints `{"url": …, "text": …}` and exits 0. Exits 1 when the window is closed first, 2 when it
//! can't open. Nothing is kept: the browser is private (no cookies or history on disk), and only
//! the finishing address or page is read, never the login form.

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebViewBuilder};

#[derive(Debug)]
enum Note {
    /// The page at the waited-for address finished loading: read its text.
    Loaded(String),
    /// Done: the address and what was read.
    Done(String, String),
}

struct Args {
    title: String,
    url: String,
    until: String,
    read_page: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        title: "Sign in".into(),
        url: String::new(),
        until: String::new(),
        read_page: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--title" => a.title = value()?,
            "--url" => a.url = value()?,
            "--until" => a.until = value()?,
            "--read" => {
                a.read_page = match value()?.as_str() {
                    "url" => false,
                    "page" => true,
                    other => return Err(format!("--read: “{other}” isn't url or page")),
                }
            }
            "-h" | "--help" => {
                println!(
                    "ludrift-signin --title TITLE --url LOGIN_PAGE --until PART_OF_ADDRESS [--read url|page]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument “{other}”")),
        }
    }
    // only web pages: no files, no scripts
    if !a.url.starts_with("https://") && std::env::var_os("LUDRIFT_SIGNIN_TEST").is_none() {
        return Err("--url must be an https:// address".into());
    }
    if a.until.is_empty() {
        return Err("--until is needed".into());
    }
    Ok(a)
}

fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("ludrift-signin: {e}");
            std::process::exit(2);
        }
    };
    let event_loop = EventLoopBuilder::<Note>::with_user_event().build();
    let window = match WindowBuilder::new()
        .with_title(&a.title)
        .with_inner_size(tao::dpi::LogicalSize::new(520.0, 760.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ludrift-signin: the window didn't open: {e}");
            std::process::exit(2);
        }
    };

    let until = a.until.clone();
    let read_page = a.read_page;
    let on_nav = event_loop.create_proxy();
    let on_load = event_loop.create_proxy();
    let until_load = a.until.clone();
    let builder = WebViewBuilder::new()
        .with_url(&a.url)
        .with_incognito(true)
        .with_navigation_handler(move |url: String| {
            if !url.contains(&until) {
                return true;
            }
            if read_page {
                // let it load; its text is read once it has
                return true;
            }
            let _ = on_nav.send_event(Note::Done(url, String::new()));
            // the address is all Ludrift needs: it isn't loaded
            false
        })
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, PageLoadEvent::Finished) && read_page && url.contains(&until_load) {
                let _ = on_load.send_event(Note::Loaded(url));
            }
        });

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let Some(vbox) = window.default_vbox() else {
            eprintln!("ludrift-signin: no window to put the page in");
            std::process::exit(2);
        };
        builder.build_gtk(vbox)
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window);
    let webview = match webview {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ludrift-signin: the browser didn't start (WebKitGTK 4.1 is needed): {e}");
            std::process::exit(2);
        }
    };

    let reader = event_loop.create_proxy();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(1),
            Event::UserEvent(Note::Loaded(url)) => {
                let proxy = reader.clone();
                let read = webview.evaluate_script_with_callback(
                    "document.body ? document.body.innerText : ''",
                    move |json| {
                        // the result comes as a JSON string
                        let text = serde_json::from_str::<String>(&json).unwrap_or(json);
                        let _ = proxy.send_event(Note::Done(url.clone(), text));
                    },
                );
                if let Err(e) = read {
                    eprintln!("ludrift-signin: the page couldn't be read: {e}");
                    std::process::exit(2);
                }
            }
            Event::UserEvent(Note::Done(url, text)) => {
                println!("{}", serde_json::json!({ "url": url, "text": text }));
                std::process::exit(0);
            }
            _ => {}
        }
    });
}
