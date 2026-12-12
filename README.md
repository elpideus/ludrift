# Ludrift

The one place for gaming on Linux: one launcher for your stores, runners and games, with
per-game settings (Gamescope, MangoHud, Proton options and more) and community profiles, so games
work well without manual setup.

> **Status:** early development, step 0 of the plan (the skeleton). Nothing to play with yet.
> The full plan is in [SPEC.md](SPEC.md); where development stands is in [docs/STATUS.md](docs/STATUS.md).

## Use it from anywhere

Everything Ludrift can do works from three places:

- **The window** (`ludrift`, or `ludrift-gui`).
- **The terminal**, locally or over SSH: every feature is a command.
  ```
  ludrift actions              every command there is
  ludrift system info          this PC: system, desktop, CPU, memory, graphics cards
  ludrift settings games       the games that have settings
  ludrift settings show nte    one game's settings
  ludrift settings games --json
  ```
- **AI assistants**, through MCP: `ludrift mcp` offers the same features as tools, so an assistant can
  help debug and configure your games. Changes need your approval.

  For Claude Code: `claude mcp add ludrift -- ludrift mcp`. For other apps, use `ludrift mcp` as the
  server's command.

## Building

You need Rust (edition 2024) and, for the window, the usual libraries for Wayland/X11 and Vulkan.

```
cargo build                   # the engine, the `ludrift` command and the `ludrift-run` wrapper
cargo build -p ludrift-app    # the window (`ludrift-gui`); its first build takes a few minutes
cargo test
```

A plain `cargo build` leaves the window out, so the terminal parts also build on machines without a
screen.

## How it's put together

Every feature is a **module**, and everything a user can do is an **action** in one shared list. The
window, the terminal and the MCP server are just front ends over that list, so features can be added,
changed or removed without touching the rest. See [docs/architecture.md](docs/architecture.md).

| Crate | What it is |
|---|---|
| `ludrift-core` | The engine: modules, actions, events, the AI rules |
| `ludrift-modules` | The one list of modules built in |
| `ludrift-settings` | Per-game settings, presets and community profiles (from GSet) |
| `ludrift-run` | The launch wrapper: `ludrift-run %command%` in Steam's launch options |
| `ludrift-detect` | Hardware and system detection |
| `ludrift-cli` | The `ludrift` terminal command |
| `ludrift-mcp` | The MCP server for AI assistants |
| `ludrift-app` | The window (GPUI) |

`ludrift-settings` and `ludrift-run` come from [GSet](https://github.com/elpideus/gset), with their
history.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). Community profile data will be CC BY-SA 4.0.
