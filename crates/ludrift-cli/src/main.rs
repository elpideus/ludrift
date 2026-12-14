//! `ludrift`: Ludrift from the terminal, locally or over SSH.
//!
//! There is (nearly) no list of commands in this file: every action of every module is a command, found by
//! its name (`ludrift settings show` runs `settings.show`). A new action is a new command, with
//! nothing to change here.

mod complete;
mod input;
mod progress;
mod render;

use ludrift_core::{ActionError, ActionInfo, Caller, Engine};
use std::collections::BTreeSet;
use std::process::ExitCode;
use std::sync::Arc;

const HELP: &str = "\
ludrift: Ludrift from the terminal

  ludrift                        open the window (when there's a screen)
  ludrift actions                every command there is
  ludrift GROUP VERB [ARGS…]     run a command, for example: ludrift settings show \"Elden Ring\"
  ludrift GROUP VERB --help      what a command does, and what it takes
  ludrift downloads watch        how far the downloads are, until they're done
  ludrift mcp                    the MCP server for AI assistants (your AI app starts it)
  ludrift completions SHELL      shell completion (fish, zsh, bash); see its first line for where it goes

Arguments go in order (ludrift settings show \"Elden Ring\") or by name (game=\"Elden Ring\").
  --json                         print the result as JSON, for scripts
  --local                        don't hand the command to an open Ludrift window
  --input=JSON                   give the whole input as one JSON object
  --version
";

/// Exit codes: 0 done, 1 the command failed, 2 the command line was wrong.
const FAILED: u8 = 1;
const USAGE: u8 = 2;

struct Flags {
    json: bool,
    /// Run on this program's own engine, even when a window is open.
    local: bool,
    help: bool,
    version: bool,
    input: Option<String>,
}

fn main() -> ExitCode {
    let engine = match ludrift_modules::engine() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ludrift: {e}");
            return ExitCode::from(FAILED);
        }
    };
    let (flags, words) = split_flags(std::env::args().skip(1));
    run(engine, flags, words)
}

fn split_flags(args: impl Iterator<Item = String>) -> (Flags, Vec<String>) {
    let mut flags = Flags {
        json: false,
        local: false,
        help: false,
        version: false,
        input: None,
    };
    let mut words = Vec::new();
    for a in args {
        match a.as_str() {
            "--json" => flags.json = true,
            "--local" => flags.local = true,
            "--help" | "-h" => flags.help = true,
            "--version" | "-V" => flags.version = true,
            s if s.starts_with("--input=") => flags.input = Some(s["--input=".len()..].to_string()),
            _ => words.push(a),
        }
    }
    (flags, words)
}

fn run(engine: Engine, flags: Flags, words: Vec<String>) -> ExitCode {
    if flags.version {
        println!("ludrift {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match words.first().map(String::as_str) {
        None if flags.help => help(&engine),
        None => open_window_or_help(&engine),
        Some("help") => help(&engine),
        Some("completions") => match words.get(1).and_then(|s| complete::script(s)) {
            Some(script) => {
                print!("{script}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("ludrift completions: pick a shell: fish, zsh or bash");
                ExitCode::from(USAGE)
            }
        },
        Some("__complete") => {
            for c in complete::candidates(&engine, &words[1..]) {
                println!("{c}");
            }
            ExitCode::SUCCESS
        }
        Some("actions") => {
            let all: Vec<&ActionInfo> = engine.actions().collect();
            if flags.json {
                render::print_json(&serde_json::to_value(&all).unwrap_or_default());
            } else {
                render::print_actions(&all);
            }
            ExitCode::SUCCESS
        }
        Some("mcp") => match ludrift_mcp::run_stdio(Arc::new(engine)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("ludrift mcp: {e}");
                ExitCode::from(FAILED)
            }
        },
        Some("downloads") if words.get(1).is_some_and(|w| w == "watch") && !flags.help => {
            let list = || {
                let name = "downloads.list";
                match flags.local {
                    true => engine.call(Caller::Terminal, name, serde_json::Value::Null),
                    false => {
                        ludrift_ipc::call(&engine, Caller::Terminal, name, serde_json::Value::Null)
                    }
                }
                .map_err(|e| e.to_string())
            };
            match progress::watch(list) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("ludrift downloads watch: {e}");
                    ExitCode::from(FAILED)
                }
            }
        }
        Some(_) => command(&engine, &flags, &words),
    }
}

/// Runs the action the words name. The longest match wins, so `a b c` can be `a.b.c` or `a.b` with
/// the argument `c`.
fn command(engine: &Engine, flags: &Flags, words: &[String]) -> ExitCode {
    let found = (2..=words.len().min(4)).rev().find_map(|n| {
        let name = words[..n].join(".");
        engine.action(&name).map(|a| (a.clone(), &words[n..]))
    });
    let Some((action, args)) = found else {
        return unknown(engine, words);
    };
    if flags.help {
        render::print_action_help(&action);
        return ExitCode::SUCCESS;
    }
    let input = match input::build(&action, args, flags.input.as_deref()) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ludrift {}: {e}", action.name.replace('.', " "));
            eprintln!("(see: ludrift {} --help)", action.name.replace('.', " "));
            return ExitCode::from(USAGE);
        }
    };
    progress::show(engine);
    // with a window open, its engine runs the command: one live engine for everything
    let result = if flags.local {
        // what this engine changes, an open window still hears about (a play session ending…)
        ludrift_ipc::forward_events(engine);
        engine.call(Caller::Terminal, &action.name, input)
    } else {
        // no window to run it: this engine runs it, and an open (or windowless) Ludrift still hears
        // what it tells (a notification starts Ludrift windowless to show it)
        if ludrift_ipc::Client::connect().is_none() {
            ludrift_ipc::forward_events(engine);
        }
        ludrift_ipc::call(engine, Caller::Terminal, &action.name, input)
    };
    match result {
        Ok(output) => {
            if flags.json {
                render::print_json(&output);
            } else {
                render::print_human(&output);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ludrift {}: {e}", action.name.replace('.', " "));
            ExitCode::from(match e {
                ActionError::BadInput(_) | ActionError::NotFound(_) => USAGE,
                _ => FAILED,
            })
        }
    }
}

/// An unknown command: list the group's commands when the group exists.
fn unknown(engine: &Engine, words: &[String]) -> ExitCode {
    let group = format!("{}.", words[0]);
    let in_group: Vec<&ActionInfo> = engine
        .actions()
        .filter(|a| a.name.starts_with(&group))
        .collect();
    if in_group.is_empty() {
        eprintln!(
            "ludrift: no command “{}” (see: ludrift actions)",
            words.join(" ")
        );
    } else {
        if words.len() > 1 {
            eprintln!(
                "ludrift: no command “{}”. The {} commands are:\n",
                words.join(" "),
                words[0]
            );
        }
        render::print_actions(&in_group);
    }
    ExitCode::from(USAGE)
}

fn help(engine: &Engine) -> ExitCode {
    print!("{HELP}");
    let groups: BTreeSet<&str> = engine
        .actions()
        .filter_map(|a| a.name.split_once('.').map(|(g, _)| g))
        .collect();
    println!(
        "\nGroups: {}",
        groups.into_iter().collect::<Vec<_>>().join(", ")
    );
    ExitCode::SUCCESS
}

/// With no command: the window when there's a screen and it's installed, otherwise the help.
fn open_window_or_help(engine: &Engine) -> ExitCode {
    let has_screen = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if has_screen {
        if let Some(gui) = ludrift_core::runner::ludrift_gui() {
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(&gui).exec();
            eprintln!("ludrift: can't open the window ({}): {err}", gui.display());
            return ExitCode::from(FAILED);
        }
        eprintln!(
            "ludrift: the window (ludrift-gui) isn't installed. Build it with: cargo build -p ludrift-app\n"
        );
    }
    help(engine)
}
