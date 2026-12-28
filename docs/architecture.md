# How Ludrift is put together

Ludrift will keep changing while it's built: features get added, reshaped and removed. The design
below exists to keep that cheap. If a change seems to need edits in many places, something here is
being bypassed.

## The three rules

1. **A feature is a module.** One crate, one type implementing `ludrift_core::Module`.
2. **Everything a user can do is an action.** A name (`settings.show`), a one-sentence summary, a typed
   input, and a safety level.
3. **Front ends only call actions.** The window, the Ctrl+K palette, the `ludrift` terminal command and
   the MCP server all go through `Engine::call`. None of them know any module's code.

So a new action appears in the window's palette, as a terminal command and as an AI tool, with no
change to any of them.

```
          window        terminal (ludrift)     AI (ludrift mcp)
             \                 |                    /
              \                |                   /
               +------- Engine::call(caller, name, input) -------+
               |      AI rules · input checks · events           |
               +----------+-------------+-------------+-----------+
                          |             |             |
                      settings       system         (next
                      module         module         modules)
```

## Actions

An action is made from a plain function:

```rust
use ludrift_core::{ActionError, Safety, action};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct GameRef {
    /// The game: its key or its name.   <- becomes the help text in the terminal and for AI
    game: String,
}

r.action(action(
    "settings.show",                       // group.verb
    "Shows the values set for one game.",  // one plain sentence
    Safety::Reads,                         // see below
    |cx, input: GameRef| {
        // … do the work, return anything Serialize …
        Ok(values)
    },
));
```

- **Names:** `group.verb`, lowercase letters, digits and `-`, joined by dots. No underscores: MCP shows
  the dots as underscores (`settings_show`), so they must map back. The terminal shows the dots as
  spaces (`ludrift settings show`).
- **Input:** a struct with `Deserialize` and `JsonSchema`. Doc comments on its fields become the help
  text (`ludrift settings show --help`) and the descriptions an AI sees. Use `NoInput` when there is
  none.
- **Output:** anything `Serialize`. The terminal prints it as readable text (or JSON with `--json`);
  MCP gives it to the AI.
- **Errors:** `ActionError::failed("what went wrong, in plain words")`.
- **Blocking is fine:** actions are plain functions. Front ends run them off their UI or async
  threads. Long jobs (downloads, installs) will become background tasks with progress events.

### Safety levels

| Level | Meaning | AI assistants |
|---|---|---|
| `Reads` | Only looks | Allowed when AI access is on |
| `Changes` | Changes something: settings, installs, launching | Only with the user's approval |
| `NeverForAi` | Logins, tokens, payments, deleting games or prefixes | Never offered |

The engine enforces this, not the front ends. The user's AI access setting is Off / Read only /
**Ask** (default: each change needs approval) / Allow. `ai.access` shows it and `ai.set-access`
(never for AI) changes it; Off, Read only and Ask are saved in `~/.config/ludrift/ludrift.toml`
(`ludrift_core::prefs`), Allow lasts until Ludrift closes.

Approvals go through an `Approver`. The window is the approver while it's open
(`ludrift-app/src/approvals.rs`): an AI change arriving over the socket waits on the socket's thread
while the window shows a dialog, for up to five minutes. Without the window there is no approver, and
AI changes are refused with a message saying to open it.

## Events

Modules react to each other through events, never through each other's code:

```rust
cx.emit(Event::new("game.started", json!({ "game": key })));   // in an action
r.on("game.started", |event| { /* … */ });                     // in another module's register()
r.on("game.", |event| { /* every game.* event */ });
```

A module can also call another module's action by name with `cx.call("settings.show", input)`. If that
module is removed, the call fails cleanly instead of breaking the build.

Outside an action (a store's install, a background thread), a module sends events through the handle
`r.events()` gives it in `register()`. Something to tell the user now is a
`ludrift_core::Notification`, sent as `notification.new`: the window draws it as Ludrift's own toast
(not the desktop's notification service) and keeps it in its Alerts panel; a click opens the
game's page.

What opens Ludrift from outside (a second start, a menu entry, a `ludrift://` link) reaches the
running one as `window.show` with a `ludrift_app::open::Open`. A link is untrusted: it may open a page
and put a question there, nothing more.

Front ends listen too: the window subscribes to `library.` and `game.` and lists the games again
when they fire. `library.refresh` sends `library.checking` when it starts asking the stores (`done:
false`) and when it ends (`done: true`); the window lists the games it knows at once and shows the
check while one runs. With `anew` (the window's reload button) it asks the accounts too
(`Store::ask_account`), for a game bought a moment ago, and answers what came and which store
couldn't be asked. A separate process with its own engine (`ludrift --local`, like the play-session
tracker) passes its events on to an open window with `ludrift_ipc::forward_events`, which calls the
window's `events.emit` action, so the window hears about a session that another process recorded.

## Stores

A store module implements `ludrift_core::Store` (`games()`, `details()`, `launch()`; `dlc()` for a
game's DLC, owned or not; `install()`, `update()`, `repair()`, `move_to()`, `uninstall()` when
Ludrift looks after its files; `redeems()` and `redeem()` when it takes codes) and registers
it with `r.store(…)` in its `register()`. The library module reads every registered store through
the engine (`cx.engine().stores()`), so a new store needs no change anywhere else. See
`crates/ludrift-store-steam` for a complete one.

A store with no pages of its own, or only a line about its games, says so with `has_pages()`
(`ludrift-store-direct`'s, Epic's; what it does tell fills in what isn't found). For its games and the user's own, `game.details` asks `lookup.find` (`ludrift-lookup`) by name. What it was found to be goes with the
game: `game.copies` answers `ludrift_core::Subject`, whose `title()` and `steam_id()` are what prices,
scores and the verdict look for. Their trailers are `game.trailers` (`ludrift-buying/src/trailers.rs`:
which of YouTube's are official), asked by the page after the details; a `Trailer` on YouTube has
`youtube` in place of a stream, and `videos.stream` says what to play. The user's correction is `games.known_as` (none: its own name; empty:
not looked up).

A store can also give `ways()` to start a game (and `launch_way()`), and `setup()`: what has to run once
in a Windows game's prefix before it starts there, told apart by `setup_key()` (the game's build). The
library keeps the user's own ways (`ludrift-library/src/ways.rs`) and makes a prefix ready
(`umu::ready`): copied from the prepared one of its Proton build (`ludrift-runtimes/src/base.rs`,
through `prefix.new`), then the store's setup, noted in the prefix.

Games go into **libraries**: the main Ludrift folder and the ones on other drives
(`Prefs::library_folders()`). A store gets the library to install or move into, and keeps its games in
`<library>/PC_Games/<Store>`; it reports games from every library whose drive is there.
`ludrift-library/src/folders.rs` adds, lists and removes them, `ludrift_core::files::move_folder`
moves a folder between drives without ever risking the original.

Work on a game's files gives way to a running game (`care::giving_way`): the store's `install()` hears
`progress.stopped()` as for the user's Stop, ends with `STOPPED`, and is called again after the game.
So a store's work has to go on from what it left. What else a running game changes on the PC is held by
its tracker (`ludrift-library/src/gaming.rs`).

The mouse's DPI in a game is the tracker's too (`ludrift-library/src/mouse.rs`). `ludrift-run` knows the
game's settings and leaves the DPI beside the session's mark (`playing::slow_mouse`); the tracker watches
whose window is in front (`front.rs`: a script in KWin, else X11's active window), and a process that
carries the session's mark is the game's. The mouse itself is `ludrift-settings/src/mouse.rs`. What it was
at stands in `mouse.json` in the state folder while it's changed, so whoever comes next can put it back.

Whether downloads wait now, and why, is `ludrift_core::waiting::now()`: the same answer for the stores'
installs and `ludrift-downloads`. A module that needs a file calls `downloads.fetch` (and downloads it
itself when that isn't there); a store that has files for the user gives them links of its own
(`gog://…`) and an action `<store>.link` that turns one into an address each time it's needed.

**Tests never touch the user's folders.** What saves preferences or drives Ludrift's own Steam belongs
in an action, not in the function a test calls; the render tests run with scratch folders (`draw` in
`crates/ludrift-app/tests/render.rs`).

## Recipes

### Add a module

1. `cargo new --lib crates/ludrift-<name>` and add it to `[workspace.dependencies]` in `Cargo.toml`.
2. Depend on `ludrift-core`, `serde` and `schemars` (all `.workspace = true`).
3. Write a type implementing `Module`: `info()` (id, name, summary) and `register()` (its actions and
   listeners). See `crates/ludrift-detect/src/lib.rs` for a small, complete example.
4. In `crates/ludrift-modules`: add the crate as an optional dependency with a feature of the same
   name (on by default), and one line in `modules()`.
5. `cargo test`: `ludrift-modules` checks that every module registers without name clashes.

### Change a module

Change its crate. As long as action names and inputs stay the same, nothing else is affected. When
renaming an action, search the code for its name: other modules may call it with `cx.call`.

### Swap a module's implementation

For example, Epic through legendary today, Epic in Rust later: write the new crate with the same
action names, then switch the line in `ludrift-modules`. Front ends never notice.

### Remove a module

Delete its line in `ludrift-modules/src/lib.rs`, its feature and dependency in
`ludrift-modules/Cargo.toml`, and its crate. Nothing else refers to it.

### Build without some modules

```
cargo build -p ludrift-cli --no-default-features --features ludrift-modules/system
```

## The window's words

Everything the window shows goes through `ludrift_app::i18n`: `t("pages-play")` for plain words,
`tf("pages-games-count", &[("count", n.into())])` for words with values. Each source file has its
Fluent file in `crates/ludrift-app/locales/en/`, named after it, its ids starting with that name;
`build.rs` builds every file in. Ludrift speaks English for now; another language would be a folder
beside `en/` and a way to pick it (the earlier Italian one is in the history, up to `014d6cd`). Words
that are also keys (a job's kind, a status) keep a key, and are put in words
only where they're shown.

## The crates

| Crate | Depends on | What it is |
|---|---|---|
| `ludrift-core` | (only serde, schemars, toml, libc) | Modules, actions, events, AI rules, stores (`Store`, `StoreGame`, `GameDetails`, `Dlc`), `LaunchCommand`, `dirs`, `prefs`, `files` (free space, moving folders, copies that share blocks, locks), `text`, `rich` (store pages and news as blocks: headings, styled words, pictures, videos), `buying` (players, videos, scores and price history for deciding on a purchase) |
| `ludrift-modules` | core + every module | The one list of modules; `engine()` builds the engine |
| `ludrift-installers` | – | What a file a game comes in is (programs, Inno Setup, NSIS, Windows Installer), the command that installs it without its window, and the programs it left. Reads files only; `ludrift-library/src/own.rs` runs them |
| `ludrift-library` | core | The library (SQLite): games from every registered store, your data about them, collections, play sessions; the `game.*` actions that ask a game's stores (`game.details`, `game.reviews`, `game.news`, `game.dlc`), and `game.known-as` |
| `ludrift-lookup` | core | What's known about a game no store of the user's has a page for: `lookup.find` by its whole name, from Steam (through `storefront.search`), else the App Store with PCGamingWiki, and Wikipedia. No keys; answers kept in the cache |
| `ludrift-store-steam` | core, steam | Ludrift's own Steam (`instance.rs`: private home, install, sign-in, play; `libraries.rs`: its libraries, moving games) as a `Store`; store details, ratings, ProtonDB; Steam's shop window for the Store page (`storefront.rs`); a game's DLC (`dlc.rs`: the store's list and prices, owned from its Steam's package cache, installed from the game's manifest) |
| `ludrift-store-epic` | core, runtimes | Epic Games through Ludrift's own legendary and sign-in; a game's DLC from the account's list as the library last read it (no prices) |
| `ludrift-store-gog` | core, runtimes | GOG with Ludrift's own sign-in; games started from their own files, set up once as Galaxy does (`setup.rs`); a game's DLC from GOG's public product and price APIs, owned from the account's list (`dlc.rs`) |
| `ludrift-store-direct` | core, runtimes, sophon | Games straight from their makers, without a launcher (store id `twintail`, from when they were Twintail's). `kept.rs`: a record of each in `<data>/twintail/<id>.json`, and the work: install, update, repair, voices, move, uninstall; `GAMES` is what the Store offers (`Store::offers`). `newest.rs`: their newest versions from TwintailTeam's manifests on GitHub, at most once an hour, kept in the cache. `needs.rs`: what a manifest asks for at the start. `taken.rs`: the games of the Twintail Launcher Ludrift had, taken over once |
| `ludrift-sophon` | – | HoYoverse's downloads: lists of files and pieces (`lists.rs`), patches (`hdiff.rs`, a reader of our own), and the work itself (`work.rs`: compares, downloads and checks beside the game, then puts it in place; goes on where it stopped). `cargo test -p ludrift-sophon live -- --ignored` tries a few small files of the real servers |
| `ludrift-runtimes` | core, steam | Proton and Wine builds; a source's "Latest" (`latest.rs`: the source's id in place of a build's name, looked up at each start); updating a source, by hand or by itself, and the rules for the older builds that go (`upkeep.rs`); every build's `id`, which settings keep (a system package's is its folder's name, since its listed name changes with each version: `packages.rs`); Ludrift's own umu-launcher, legendary, gogdl and yt-dlp (`umu.rs`, `tools.rs`: yt-dlp checked against its release's sums, and for a newer release once a day); the prepared prefixes (`base.rs`) and files stored once (`share.rs`) |
| `ludrift-migrate` | core, steam, store-steam, library, runtimes | Moving games in from other launchers (the only place they're read) |
| `ludrift-prices` | core | Store comparison: AllKeyShop (the offer list in its pages), CheapShark as the fallback; the sellers' sites and which are official stores; the price over time (`history.rs`: AllKeyShop's own history, CheapShark's lowest price) |
| `ludrift-clips` | core | Screenshots and recordings per game: Ludrift's Clips folder and its Steam's screenshots |
| `ludrift-downloads` | core | Links, torrents, a store's installers, through aria2; the window program hosts the loop (`downloads.host`) |
| `ludrift-shortcuts` | core | Games in the desktop's application menu: an entry each, kept in step with the library |
| `ludrift-verdict` | core, detect | "Will it run here?": this PC against the requirements, ProtonDB, anti-cheat, Steam Deck; `protondb.reports`: the players' ProtonDB reports for a Steam game, 40 to a page (`protondb.rs`: the site has no API, so the page's file name is its own hash of the app id, `/data/counts.json` and the page, ported from its JavaScript; types in `ludrift_core::protondb`) |
| `ludrift-buying` | core, runtimes | Buying help for the Store's game page: how many play a game (Steam, SteamCharts), YouTube videos about it (before you buy, trailers, gameplay, reviews), its official trailers (`trailers.rs`), Steam's and Metacritic's scores. `videos.stream` (`stream.rs`): what Ludrift's player plays for a YouTube video, from Ludrift's own yt-dlp: an HLS playlist of its own, in the cache, naming YouTube's picture streams up to 1080p and the sound apart. Its types are `ludrift_core::buying` |
| `ludrift-steam` | (std only) | Reads Steam's files: libraries, manifests (also a game's DLC depots and the DLC turned off), users, playtime, artwork, shortcuts, the app cache (`appinfo.rs`: the one `appinfo.vdf` or, from Steam of November 2026, its 256 split files; also a game's DLC and which have files), the package cache (`packages.rs`: the apps the account has) |
| `ludrift-settings` | core, steam | GSet's engine; `module.rs` is its Ludrift module; `community.rs` downloads the community's signed profiles and shares yours |
| `ludrift-update` | core | Ludrift's own updates: `release.rs` reads `latest.json`, the manifest every GitHub release carries, signed with the release key (minisign); `install.rs` keeps installed releases side by side (`<data>/app/versions/<version>`, `current` naming the one that starts), unpacks a new one beside the running one, checks it (its `ludrift --version`) and turns `current` to it in one step. The actions `update.status`, `update.check`, `update.install`, `update.mode`; the window looks a few minutes after it starts, then every 6 hours, and restarts into a ready version once it's in the tray with nothing going on (`ludrift-app/src/updates.rs`). Also `ludrift-release`, which the release workflow runs to write and sign the manifest (never shipped). Programs that other programs start (Steam's launch options, menu entries) are found through `current` (`ludrift_core::dirs::programs`), so they outlive an update |
| `ludrift-run` | settings | The `%command%` launch wrapper. Kept small and fast: no window, no async |
| `ludrift-detect` | core | `system.info`; later, game file scanning |
| `ludrift-cli` | modules, mcp | The `ludrift` command. Commands come from the action list |
| `ludrift-mcp` | core | MCP server (rmcp). Tools come from the action list |
| `ludrift-ipc` | core | The local socket: the window serves its engine on it; the terminal and MCP use it when it's there |
| `ludrift-video` | core, GStreamer | Videos inside the window: trailers (HLS, mp4, webm), store clips and YouTube videos (the HLS playlist from `videos.stream`, its sound apart) decoded into BGRA frames. Needs GStreamer's development files; only the window uses it, so a plain `cargo build` leaves it out |
| `ludrift-app` | modules, ipc, video, gpui | The window (`ludrift-gui`). A Store game's page (`store_game.rs`) is drawn by the library page's parts (`pages.rs`) through a stand-in id, the Steam app id below zero, which the engine is given as `steam:ID` (`data::reference`); `goto.rs` takes a message that asks for a setting to its place in Settings; `proton.rs` is the ProtonDB reports window. `proton_picker.rs` picks a Proton build wherever one is picked (a game's settings, the default, Add a game); `proton_updates.rs` runs `runtimes.update-kept` a few times a day and tells the views that builds changed. Both game pages lay their cards out with `layout.rs` (one, two or three columns by the width) and share `game_cards.rs` (scores, players, videos, DLC); `watch.rs` plays a YouTube video over the window. Reads AVIF pictures as they come (Steam's store pictures are only AVIF): the `image` crate's `avif-native`, which reaches gpui's decoder, needs the system's dav1d |

Nothing in the engine depends on the window, so everything works headless and over SSH.

## Still to build in the foundation

- ~~One engine, many front ends~~: done (`$XDG_RUNTIME_DIR/ludrift.sock`, `ludrift-ipc`).
- **Background tasks** with progress, for long actions.
- ~~Approvers~~: done in the window. The terminal has none: `ludrift mcp` without a window refuses AI
  changes, by design.
- ~~Shell completion~~: done (`ludrift completions SHELL`, backed by `ludrift __complete`).
