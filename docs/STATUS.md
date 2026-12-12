# Where development stands

12 Dec 2026. **Step 0 (the skeleton) of [SPEC.md](../SPEC.md) section 5 is done.** Next is milestone 1.

## The skeleton

- **Git repository** with 18 commits: the spec and review rounds, plus gset-core and gset-cli brought
  in **with their GSet history** (`crates/ludrift-settings`, `crates/ludrift-run`).
- **Not committed yet:** everything else listed here (the spec updates, GSet's four uncommitted
  gset-core files copied on top, the gset → Ludrift rename, the new crates, the docs).
- **Crates** (see [architecture.md](architecture.md)):
  - `ludrift-core`: modules, actions with safety levels, events, the AI rules and approvals, draft
    Store/Runner/Game types.
  - `ludrift-settings`: GSet's engine, plus `module.rs` with `settings games`, `settings show`,
    `settings paths`.
  - `ludrift-detect`: `system info`.
  - `ludrift-modules`: the one list of modules, with a Cargo feature each. Programs can be built with
    fewer modules (`--no-default-features --features ludrift-modules/system`).
  - `ludrift-cli`: the `ludrift` terminal command; every action is a command.
  - `ludrift-mcp`: every action as an MCP tool (`ludrift mcp`). Checked end to end over stdio.
  - `ludrift-app`: the window (`ludrift-gui`): rail, Library page (library column + details with the
    Play bar and bento), Store and Clips placeholders, floating panels for Stats, Downloads, Settings.
- **Checks:** 57 tests pass, clippy is clean, rustfmt is clean, the whole workspace builds with no
  warnings. The window opens and shows correctly (checked on screen): `cargo run -p ludrift-app`.
- **Window fixes after the skeleton commit** (on the `skeleton` branch, not committed yet):
  - No window appeared: `gpui_platform` needs its `wayland` and `x11` features named, otherwise gpui
    runs headless without any error. Now named, and `ludrift-gui` refuses to start without a screen.
  - gpui's problems now reach the terminal (env_logger; `RUST_LOG=info` for more).
  - Fonts: gpui's ".SystemUIFont" isn't a real font on Linux, so bold was lost. The window now uses
    the desktop's sans-serif font from fontconfig.
  - The page area could grow past the window's edge; it now shrinks and text wraps (`min_w_0`).
  - Colours: Fluent-style neutral greys in layers (ground, islands, cards, controls, flyouts) and a
    mint accent, matching the desktop palette Ludrift is developed on.
- **Testing without the screen** ([testing.md](testing.md)): render tests and a `shot` tool draw the
  window with gpui's headless GPU renderer; `scripts/bench.sh` checks the window opens under a private,
  invisible KWin.
- **Docs:** [README.md](../README.md), [architecture.md](architecture.md) (how to add, change or
  remove a module), [LICENSE](../LICENSE) (GPL-3.0-or-later).

## Next: milestone 1

From SPEC.md section 5: the library with Steam (existing install), Details/Grid/List views, floating
panels you can drag, playtime, statuses, collections, filters, launching through `ludrift-run`. All of
it usable from the terminal and readable by AI.

Foundation pieces to build along the way:
- the local socket, so the window, the terminal and an AI share one live engine
- background tasks with progress (long actions)
- approvers in the window and the terminal (so AI changes can be approved)
- shell completion (fish, zsh, bash) from the action list
- removing GSet's per-screen preset code (`screen.rs`, `--screens`, the `--preset` help text)
- theming: light mode and the system accent colour (XDG portal)
