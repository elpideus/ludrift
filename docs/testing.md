# Testing Ludrift

Several kinds of checks. All of them run without touching the screen, so they're safe while someone uses
the PC.

| What | Command | Checks |
|---|---|---|
| Unit tests | `cargo test` | The engine, modules, the terminal's argument parsing, MCP |
| Render tests | `cargo test -p ludrift-app` | Every page and panel renders; key pixels have the theme's colours |
| Video tests | `cargo test -p ludrift-video` | Clips made on the spot play, pause, seek, loop and end; always without sound |
| Window video tests | `cargo test -p ludrift-app --test video` | The window's video view: a clip fills its place, a trailer shows its still and plays on a click, the seek bar moves it, a missing file says so; always without sound |
| Video probe | `cargo run -p ludrift-video --example probe -- URL [seconds] [--loop] [--width N] [--seek S]` | A real trailer or clip, without sound: first frame time, size, frames, errors |
| YouTube check | `cargo test -p ludrift-video --test youtube -- --ignored` | Uses the network: a real YouTube video found by Ludrift's own yt-dlp (fetched into a temporary folder) plays and seeks, without sound |
| Screenshots | `cargo run -p ludrift-app --example shot -- out.png [library\|store\|clips] [stats\|downloads\|settings\|game\|none] [empty] [palette] [ai]` | A picture of the window, to look at |
| Compositor check | `scripts/bench.sh` | The window really opens under a real Wayland compositor |
| Style | `cargo clippy --workspace --all-targets` and `cargo fmt --all -- --check` | Lints and formatting |

## Render tests and screenshots

The shot tool reads the real library; point `LUDRIFT_LIBRARY` at a scratch database and
`LUDRIFT_CONFIG_DIR` at a scratch folder to keep your own files out of it. `game` opens the selected
game's settings panel (with `pretend`, the selected pretend game is an Epic game, so it opens there
too), `palette` the Ctrl+K palette, `ai` an AI request waiting for approval. `SHOT_TAB=files` opens
those settings at a tab (`general`, `pictures`, `versions`, `files`, `compat`, `graphics`, `display`,
`changed`); `own` makes the pretend game one of your own, `leftover` one that isn't installed.
`SHOT_POPPED=game` (or `settings`, `downloads`, `alerts`) draws the panel in a window of its own, and
`SHOT_LOADING=1` leaves what the game's page and settings ask for on its way.
`SHOT_WAIT=seconds` lets the network answer longer before the picture (the Store, a game's news and
prices), and again after `SHOT_DRAG` (a click) or `SHOT_KEYS`; `SHOT_SCROLL` scrolls before the click,
`SHOT_THEN_SCROLL` after it, and `SHOT_THEN_CLICK=x,y` clicks again once the first click has had its
answer (`SHOT_LAST_CLICK=x,y` once more: on an item of the menu that opened, or in the panel's own
window with `SHOT_POPPED`). `SHOT_RIGHT=x,y` clicks the right button (the menu it opens shows, and
`SHOT_THEN_CLICK` picks from it). `speeds` pretends a
minute of a game's download, for the graph in Downloads. The windows over the page (Settings, a game's
settings, Downloads, Alerts, Stats) open where `window.toml` in `LUDRIFT_CONFIG_DIR` keeps them, so a
picture of a small or maximized one starts with writing that:
`[windows.game]`, `width`, `height`, `x`, `y` (-1 to 1 from the middle), `maximized`. `SHOT_GAME="a game"` opens that game, `SHOT_COMPARE="a game"` its Store page, and
`SHOT_SIZE=WxH` draws a window of that size. `SHOT_HOVER=x,y` rests the pointer there before the
click (for what shows on hover, as the media's arrows); `media` (with `pretend`) gives the selected
pretend game three pictures, and `leftover` makes it a game that isn't installed, with 21 GB a
stopped install left; `cancelling` asks "Stop installing?" for it. `SHOT_DIALOG=pictures` opens the
Pictures tab of a game's settings: with `pretend`, on painted ones that need no network and no
key (`pictures-loading`, `-none`, `-no-key` and `-failed` draw what stands for them), else on the
selected game's own. A bar that sticks once scrolled (Play, Buy) doesn't show
in a picture: the tool doesn't draw again after scrolling.
The shot tool sets `LUDRIFT_SILENT`, which makes every video silent: a trailer clicked in a picture
plays without sound.

They use gpui's headless app with its real GPU renderer (wgpu, drawing into memory) and the real
Linux text system, so text and colours are exactly what the window shows. They draw at 2× scale. On a
machine without a usable GPU the render tests are skipped with a note instead of failing.
GitHub draws them with DejaVu Sans, wider than most desktops' fonts: a line can take two there and move
what's under it. To see that here, run the test's program in `bwrap` with only that font in
`/usr/share/fonts` (and `~/.config/fontconfig`, `~/.local/share/fonts` empty). Its machine has no GStreamer plugins
either, so no video plays there: `GST_PLUGIN_SYSTEM_PATH_1_0` at an empty folder and `GST_REGISTRY_1_0` at a
new file do the same.

## The compositor check

`scripts/bench.sh` starts a private KDE session with no visible screen (`kwin_wayland --virtual`),
runs `ludrift-gui` in it, and asks KWin whether a Ludrift window opened. It catches what headless
rendering can't: a build without Wayland support (gpui then runs headless and shows nothing), or a
window the compositor refuses.

The private session gets its own runtime folder and a D-Bus that can't start services, so it can't
disturb the real desktop's portals. The script checks afterwards that `/run/user/1000/doc` is still
mounted. KWin's screenshots of a virtual session come out black on this NVIDIA system, which is why
pictures come from the headless renderer instead.

`BENCH_THEN` runs a command while the window is open, inside the private session, so `ludrift`
reaches the window's socket. For example:

```
BENCH_THEN="target/debug/ludrift ai access" scripts/bench.sh
```

## Terminal and MCP by hand

```
target/debug/ludrift actions
target/debug/ludrift system info --json
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}' | target/debug/ludrift mcp
```
