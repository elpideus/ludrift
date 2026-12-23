# Ludrift

All your games, one calm place. One launcher for your stores, runners and games on Linux, with
per-game settings (Gamescope, MangoHud, Proton options and more) and community profiles, so games
work well without manual setup.

> **Status:** early development, milestone 1 of the plan. Your Steam library, game pages, per-game
> settings, playtime and the window work; other stores come next.
> The full plan is in [SPEC.md](SPEC.md); where development stands is in [docs/STATUS.md](docs/STATUS.md).

## Use it from anywhere

Everything Ludrift can do works from three places:

- **The window** (`ludrift-gui`). Ctrl+K searches commands and games. While it's open, the
  terminal and AI assistants act on the same live library, and AI changes wait for your approval
  there.
- **Your own games:** the + above the library, or a program or Windows installer dropped on the window
  (`ludrift installer run ~/Downloads/Setup.exe` in a terminal). Ludrift makes the game's prefix,
  installs it and finds what starts it.
- **The terminal**, locally or over SSH: every feature is a command.
  ```
  ludrift actions              every command there is
  ludrift system info          this PC: system, desktop, CPU, memory, graphics cards
  ludrift library refresh      read every store
  ludrift library list sort=playtime
  ludrift game info syberia    one game: copies, playtime, status, notes
  ludrift game status syberia playing
  ludrift game launch syberia
  ludrift collections create Co-op
  ludrift library list --json
  ```
  Shell completion (including your game names): `ludrift completions fish > ~/.config/fish/completions/ludrift.fish`
  (also `zsh` and `bash`).
- **Your desktop:** a game's own entry in the application menu (Settings → Application menu, or the
  game's own settings), and links: `ludrift://game/steam:268910` opens a game's page,
  `ludrift://play/steam:268910` asks there whether to start it.
- **AI assistants**, through MCP: `ludrift mcp` offers the same features as tools, so an assistant can
  help debug and configure your games. Changes need your approval.

  For Claude Code: `claude mcp add ludrift -- ludrift mcp`. For other apps, use `ludrift mcp` as the
  server's command.

## Installing

Download `ludrift-<version>-linux-x86_64.tar.gz` from the
[latest release](https://github.com/elpideus/ludrift/releases/latest), unpack it, and run its
`install.sh`:

```
tar -xzf ludrift-*-linux-x86_64.tar.gz
ludrift-*/install.sh            # --remove takes it out again
```

It installs for you alone, no root: the programs in `~/.local/share/ludrift/app`, the `ludrift`
command in `~/.local/bin`, and Ludrift in your application menu. Ludrift needs the system's
GStreamer, dav1d and WebKitGTK 4.1 libraries, which most desktops have.

**Updates:** an installed Ludrift updates itself from GitHub's releases (Settings → About →
Updates: automatic, tell me, or off). Each release is signed; one that doesn't verify is never
installed. A new version waits beside the running one and starts the next time Ludrift does, or
when Ludrift restarts by itself in the tray with nothing going on. To go back a version, run the
older one's `install.sh` in `~/.local/share/ludrift/app/versions/`. From a terminal:
`ludrift update check`, `ludrift update install`.

## Building

You need Rust (edition 2024) and, for the window, the usual libraries for Wayland/X11 and Vulkan.

```
cargo build                   # the engine, the `ludrift` command and the `ludrift-run` wrapper
cargo build -p ludrift-app    # the window (`ludrift-gui`); its first build takes a few minutes
cargo test
```

A plain `cargo build` leaves the window out, so the terminal parts also build on machines without a
screen.

To put Ludrift in your application menu (icons and a desktop entry, in your own folders only):

```
cargo build --release -p ludrift-app
scripts/install-desktop.sh            # --remove takes it out again
```

A release is built by GitHub (`.github/workflows/release.yml`): see [docs/releasing.md](docs/releasing.md).

The logo, icons, colours and voice are in [branding/kit](branding/kit) (`guidelines.html`).

## How it's put together

Every feature is a **module**, and everything a user can do is an **action** in one shared list. The
window, the terminal and the MCP server are just front ends over that list, so features can be added,
changed or removed without touching the rest. See [docs/architecture.md](docs/architecture.md).

| Crate | What it is |
|---|---|
| `ludrift-core` | The engine: modules, actions, events, the AI rules, the Store trait |
| `ludrift-modules` | The one list of modules built in |
| `ludrift-installers` | What a file a game comes in is: a program, or an installer and what it lets one choose |
| `ludrift-library` | Every store's games in one list: statuses, ratings, notes, collections, playtime |
| `ludrift-store-steam` | Steam as a store: installed games, playtime, artwork, store details, launching |
| `ludrift-steam` | Reads Steam's files (shared by the Steam store and the settings engine) |
| `ludrift-settings` | Per-game settings, presets and community profiles (from GSet) |
| `ludrift-run` | The launch wrapper: `ludrift-run %command%` in Steam's launch options |
| `ludrift-detect` | Hardware and system detection |
| `ludrift-cli` | The `ludrift` terminal command |
| `ludrift-mcp` | The MCP server for AI assistants |
| `ludrift-update` | Ludrift's own updates: the signed releases on GitHub |
| `ludrift-app` | The window (GPUI) |

`ludrift-settings` and `ludrift-run` come from [GSet](https://github.com/elpideus/gset), with their
history.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). The community's game profiles live in
[ludrift-profiles](https://github.com/elpideus/ludrift-profiles), under CC BY-SA 4.0.
