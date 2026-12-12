//! Ludrift's bridge to its own Steam's interface. Ludrift runs it inside Steam's private network
//! (`nsenter`), the only place where Steam's debugging port exists.
//!
//!     ludrift-steam-bridge install <app id> <library folder>
//!     ludrift-steam-bridge probe <library folder>
//!
//! Waits for Steam's interface (up to five minutes: Steam may update itself first), then starts
//! installing the game into that library folder without Steam's dialog. Prints "ok", or the
//! problem on stderr with exit code 1.

use ludrift_store_steam::cdp;
use std::path::Path;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["install", app, folder] => app
            .parse::<u64>()
            .map_err(|_| format!("“{app}” isn't a Steam app id"))
            .and_then(|app| {
                let page = cdp::steam_page(Duration::from_secs(300))?;
                let index = cdp::folder_index(&page, Path::new(folder))?;
                cdp::install(&page, app, index)
            }),
        // checks the way in: Steam's interface answers and lists the folder
        ["probe", folder] => cdp::steam_page(Duration::from_secs(300)).and_then(|page| {
            let index = cdp::folder_index(&page, Path::new(folder))?;
            println!("library {folder}: index {index}");
            Ok(())
        }),
        _ => Err(
            "usage: ludrift-steam-bridge install <app id> <library folder> | probe <library folder>"
                .to_string(),
        ),
    };
    match result {
        Ok(()) => println!("ok"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
