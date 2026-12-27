//! Ludrift's bridge to its own Steam's interface. Ludrift runs it inside Steam's private network
//! (`nsenter`), the only place where Steam's debugging port exists.
//!
//!     ludrift-steam-bridge install <app id> <library folder> [<licenses>]
//!                                                               installs it there, no dialog;
//!                                                               the licenses the user accepted,
//!                                                               JSON: [["<id>", "<version>"], …]
//!     ludrift-steam-bridge play <app id> <licenses> [<words> <type>]
//!                                                               starts it, no Steam window (in one
//!                                                               of its launch options)
//!     ludrift-steam-bridge stop <app id>                        closes it, as Steam's Stop does
//!     ludrift-steam-bridge verify <app id>                      checks its files, no dialog
//!     ludrift-steam-bridge verify-state                         how far that is (JSON)
//!     ludrift-steam-bridge progress <app id>                    how far its download is now
//!                                                               (JSON, null when none)
//!     ludrift-steam-bridge update <app id>                      fetches its update now
//!     ludrift-steam-bridge wants-update <app id>                whether Steam would update it before
//!                                                               it starts (yes, no)
//!     ludrift-steam-bridge join <app id> <branch>               puts it on a branch (empty: the
//!                                                               public one)
//!     ludrift-steam-bridge join-with-password <app id>          the same, for the password it reads;
//!                                                               prints the branch
//!     ludrift-steam-bridge owned                                the account's games (JSON, null
//!                                                               until Steam knows them)
//!     ludrift-steam-bridge agreed                               whether the account accepted Steam's
//!                                                               agreement as it is now (yes, no)
//!     ludrift-steam-bridge agree                                accepts it: the user has
//!     ludrift-steam-bridge find-codes                           whether codes can be redeemed in this
//!                                                               Steam (yes, no)
//!     ludrift-steam-bridge redeem                               redeems the code it reads; what Steam
//!                                                               answered (JSON)
//!     ludrift-steam-bridge console <command>                    gives Steam's console a command
//!     ludrift-steam-bridge launch-error                         what Steam reported, if anything
//!     ludrift-steam-bridge probe                                Steam's interface answers; its
//!                                                               notifications come to Ludrift
//!     ludrift-steam-bridge notes                                those since the last call (JSON)
//!     ludrift-steam-bridge eval <javascript>                    diagnostics
//!
//! Each waits for Steam's interface first (up to five minutes: Steam may update itself). Prints
//! the answer, or the problem on stderr with exit code 1.

use ludrift_store_steam::cdp;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let page = || cdp::steam_page(Duration::from_secs(300));
    let app = |a: &str| {
        a.parse::<u64>()
            .map_err(|_| format!("“{a}” isn't a Steam app id"))
    };
    let licenses = |accepted: &str| {
        serde_json::from_str::<Vec<(String, String)>>(accepted)
            .map_err(|e| format!("accepted licenses: {e}"))
    };
    let result: Result<String, String> = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["install", a, folder] => {
            app(a).and_then(|a| cdp::install(&page()?, a, folder, &[]).map(|_| "ok".to_string()))
        }
        ["install", a, folder, accepted] => app(a).and_then(|a| {
            cdp::install(&page()?, a, folder, &licenses(accepted)?).map(|_| "ok".to_string())
        }),
        [verb @ ("play" | "play-anyway"), a, accepted] => app(a).and_then(|a| {
            let anyway = *verb == "play-anyway";
            cdp::play(&page()?, a, &licenses(accepted)?, None, anyway).map(|_| "ok".to_string())
        }),
        [verb @ ("play" | "play-anyway"), a, accepted, said, kind] => app(a).and_then(|a| {
            let anyway = *verb == "play-anyway";
            let way = Some((*said, kind.parse().unwrap_or(0)));
            cdp::play(&page()?, a, &licenses(accepted)?, way, anyway).map(|_| "ok".to_string())
        }),
        ["verify", a] => app(a).and_then(|a| cdp::verify(&page()?, a).map(|_| "ok".to_string())),
        ["progress", a] => app(a)
            .and_then(|a| cdp::progress(&page()?, a))
            .map(|v| v.to_string()),
        ["verify-state"] => page()
            .and_then(|p| cdp::verify_state(&p))
            .map(|v| v.to_string()),
        ["update", a] => app(a).and_then(|a| cdp::update(&page()?, a).map(|_| "ok".to_string())),
        ["wants-update", a] => app(a)
            .and_then(|a| cdp::wants_update(&page()?, a))
            .map(|r| if r { "yes" } else { "no" }.to_string()),
        ["join", a, branch] => {
            app(a).and_then(|a| cdp::join(&page()?, a, branch).map(|_| "ok".to_string()))
        }
        ["join-with-password", a] => app(a).and_then(|a| {
            let password = std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
            cdp::join_with_password(&page()?, a, &password)
        }),
        ["owned"] => page().and_then(|p| cdp::owned(&p)).map(|v| v.to_string()),
        ["agreed"] => page()
            .and_then(|p| cdp::agreed(&p))
            .map(|r| if r { "yes" } else { "no" }.to_string()),
        ["agree"] => page()
            .and_then(|p| cdp::agree(&p))
            .map(|_| "ok".to_string()),
        ["find-codes"] => page()
            .and_then(|p| cdp::takes_codes(&p))
            .map(|r| if r { "yes" } else { "no" }.to_string()),
        ["redeem"] => page().and_then(|p| {
            let code = std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
            cdp::redeem(&p, code.trim()).map(|v| v.to_string())
        }),
        ["console", command] => page()
            .and_then(|p| cdp::console(&p, command))
            .map(|_| "ok".to_string()),
        ["resume", a] => app(a).and_then(|a| cdp::resume(&page()?, a).map(|_| "ok".to_string())),
        ["stop", a] => app(a).and_then(|a| cdp::stop(&page()?, a).map(|_| "ok".to_string())),
        ["running", a] => app(a)
            .and_then(|a| cdp::running(&page()?, a))
            .map(|r| if r { "yes" } else { "no" }.to_string()),
        ["launch-error"] => page()
            .and_then(|p| cdp::launch_error(&p))
            .map(|e| e.unwrap_or_default()),
        // from the first moment Ludrift reaches it, Steam shows no notification of its own
        ["probe"] => page()
            .and_then(|p| cdp::take_notifications(&p))
            .map(|_| "ok".to_string()),
        // the same, waiting only this many seconds
        ["probe", secs] => cdp::steam_page(Duration::from_secs(secs.parse().unwrap_or(3)))
            .and_then(|p| cdp::take_notifications(&p))
            .map(|_| "ok".to_string()),
        ["notes"] => page()
            .and_then(|p| cdp::notifications(&p))
            .map(|n| serde_json::Value::Array(n).to_string()),
        ["eval", js] => page()
            .and_then(|p| cdp::eval(&p, js))
            .map(|v| v.to_string()),
        _ => Err(
            "usage: ludrift-steam-bridge install <app> <folder> [<accepted licenses, JSON>] | play <app> <accepted licenses, JSON> [<words> <type>] | stop <app> | verify <app> | verify-state | progress <app> | update <app> | running <app> | wants-update <app> | join <app> <branch> | join-with-password <app> | owned | agreed | agree | find-codes | redeem | console <command> | launch-error | probe | notes | eval <js>"
                .to_string(),
        ),
    };
    match result {
        Ok(out) => println!("{out}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
