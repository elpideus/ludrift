# Ludrift: spec

Version 0.4, 11 Dec 2026. Built from the original spec plus your answers in
[round 1](docs/spec-review/answers-round-1.md), [round 2](docs/spec-review/answers-round-2.md) and
[round 3](docs/spec-review/answers-round-3.md). **No open questions left for v1.**

Tags: **v1** = first version. **later** = planned, not in v1. **no** = decided against.

---

## 1. What Ludrift is

- **The one place for gaming on Linux.** Users only ever see Ludrift. The exception is a rare popup a
  launcher forces on us (for example Steam's login).
- Inspired by Playnite and Irori. Built **from scratch** for full control over scanning, speed and setup.
  The settings engine comes from GSet (your own project), which Ludrift absorbs.
- **Rust + GPUI.** Linux first. Other systems later: keep the code portable, but don't build them yet.
- **License:** the app is GPLv3. The community profile data is CC BY-SA 4.0.
- Solo project for now. Contributors later, so clean modules and docs matter from day one.

## 2. Principles

1. **One app in charge.** Ludrift installs and runs the launchers, runners and games. No "add to Steam":
   there is no other Steam for users to look at.
   - **Users install only Ludrift.** umu-launcher, Proton and Wine builds, legendary, gogdl and any other
     tool are fetched and kept by Ludrift in its own folder. The setup never asks the user to install
     them; it checks only what needs root (32-bit graphics drivers, controller rules).
   - **Ludrift's launchers are its own.** Ludrift keeps its own Steam (`Launchers/Steam`, its own data
     and sign-in), its own legendary and gogdl (its own Epic and GOG sign-ins). They
     work completely apart from any launcher the user already has: Ludrift never reads or changes the
     user's own Steam, Heroic or others. Existing installs come in only through the setup's one-time
     "move them in" step, which checks files instead of downloading again (confirmed 12 Dec 2026).
   - **Launcher windows stay closed.** Epic and GOG games start through legendary and gogdl, GOG games
     from their own files, the games straight from their makers directly. Ludrift's Steam runs silently,
     only while one of its games runs, and closes afterwards.
   - **No extra tray icons, as few processes as possible.**
2. **Everything in one place.** Launchers, games, prefixes and runtimes live in one Ludrift folder that the
   user can see and understand (section 6).
3. **Simple on the surface, everything one click deeper.** No Simple/Advanced switch. Advanced options
   live in menus, dropdowns and panels, always easy to reach.
4. **Modular, so anything can change.** The spec will keep changing during development, so changing,
   removing or adding a feature must stay cheap. Every feature is a **module** behind a clear interface,
   and every thing a user can do is an **action** in one shared list (section 4). Example: Epic moves
   from legendary to Rust code without touching the rest.
5. **Documented code.** Every crate and public item has rustdoc. `docs/` explains how the pieces fit.
6. **Explain, don't hide.** An option that can't work says why, in plain words.
7. **Never fetch what the user must own.** No games, BIOS, firmware or keys, ever.
8. **Local first.** No telemetry in v1.
9. **Usable from anywhere.** The window, the terminal (also over SSH) and AI assistants through MCP can all
   do everything (sections 18 and 19). The user stays in control of every change an AI makes.

## 3. Words

Ludrift uses GSet's words everywhere: code, docs and interface.

- **Profile:** what the community knows about a game (names, store IDs, notes, which settings apply,
  suggested values with a reason). Profiles never hold anyone's values.
- **Preset:** a named, complete set of **one game's** settings (its Proton build, graphics settings,
  environment variables, arguments), **picked by hand** in that game's settings ("Quality",
  "Performance"). A preset belongs to its game: there is no global preset and no preset shared between
  games. Community profiles offer presets for their game (for example "Steam Deck", "Runs well"), so
  someone new to Linux gets a game running with one click instead of reading guides: a community
  preset may set the Proton build (fetched when it's picked, or before the game starts), safe
  variables and the game's arguments, but never a command or a path. There is no automatic choice
  by screen.
- **Runner:** how a game is started (Steam, umu, native…).

## 4. Architecture

### Modules and actions

The rule that keeps everything changeable:

- **A feature is a module.** Each module is its own crate. It implements one `Module` trait and tells
  Ludrift what it brings: its actions, its settings, its panels, and which events it listens to.
- **Every user-facing operation is an action** with a name, a description, typed input and output, and
  a safety level ("reads", "changes", "never for AI"). Examples: `library.list`, `game.launch`,
  `settings.set`, `logs.read`.
- **Everything calls actions, never module internals.** The window, the Ctrl+K palette, the command
  line and the MCP server (for AI) are just different front ends over the same action list. A new action
  automatically shows up in all four.
- **Nothing depends on the window.** The engine (core plus modules) has no GPUI in it, so everything works
  in a terminal on a machine with no screen.
- **One engine, many front ends.** The first Ludrift program to start runs the engine and opens a local
  socket (`$XDG_RUNTIME_DIR/ludrift.sock`). Others connect to it, so the window, the terminal and an AI
  all see the same live state. When nothing is running, a terminal command runs the engine itself.
- **Modules don't depend on each other.** They talk through traits and events in `ludrift-core`. Swapping
  one (for example Epic through legendary → Epic in Rust) never touches another.
- **Modules are switched on in one place:** one list in the app, plus a Cargo feature per optional
  module. Removing a feature means deleting it from that list and from the workspace.
- `docs/architecture.md` explains, step by step, how to add, change or remove a module.

### Crates

A Cargo workspace. Each crate sits behind a trait, so it can be swapped.

| Crate | Job |
|---|---|
| `ludrift-core` | The module system, actions, events, the game model, the Store and Runner traits |
| `ludrift-cli` | The `ludrift` terminal program: every action as a command. `ludrift mcp` starts the MCP server. With no arguments and a screen available, it opens the window |
| `ludrift-mcp` | The MCP server: turns actions into tools for AI assistants |
| `ludrift-app` | The GPUI window (`ludrift-gui`) |
| `ludrift-settings` | gset-core, moved in: settings, layers, presets, profiles, the launch plan |
| `ludrift-run` | The launch wrapper (`ludrift-run %command%`), from GSet's launcher |
| `ludrift-store-*` | One per store: `steam`, `epic`, `gog`, `direct` (games straight from their makers). Trait `Store` |
| `ludrift-sophon` | HoYoverse's downloads: their lists, pieces and patches |
| `ludrift-runner-*` | How a game starts: `steam`, `umu`, `native`. Trait `Runner` |
| `ludrift-downloads` | The download engine (aria2 over RPC, like adl) |
| `ludrift-media` | Artwork, trailers (GStreamer), the image cache |
| `ludrift-prices` | Price sources: AllKeyShop, CheapShark as the fallback, IsThereAnyDeal later |
| `ludrift-detect` | Hardware detection and game file scanning (smart filtering) |
| `ludrift-clips` | Clips viewer now, recording later |
| `ludrift-verdict` | "Will it run here?": this PC against the requirements, ProtonDB, anti-cheat, Steam Deck |

- **GSet is retired.** Its code moves into `ludrift-settings` and `ludrift-run`. Its profiles repo becomes
  Ludrift's. GSet's per-screen preset choice is dropped. Ludrift does **not** import old GSet files.
- **Storage:** the library in SQLite (fast filters over thousands of games). Settings stay as plain TOML,
  editable by hand, comments kept (as GSet does). The sync folder holds only mergeable user data
  (playtime, statuses, collections, settings), never the live SQLite file.

## 5. First version: build order

Each step ends with something that works and can be released. Order confirmed in round 2.

0. **Skeleton:** the module system and actions, GSet's engine moved in, the `ludrift` terminal program and
   the MCP server listing the actions, and an empty GPUI window with the frame.
1. **Library and launch:** Steam (existing install), Details/Grid/List views, floating panels, playtime,
   statuses, collections, filters. Launch through `ludrift-run` with the GSet engine. All of it usable
   from the terminal, and readable by AI through MCP.
2. **Own launchers:** Ludrift-managed Steam, Epic and GOG (through legendary and gogdl), umu-launcher, the
   Proton/Wine manager, Wine prefix tools, the setup wizard, moving existing games in.
3. **Community profiles:** download and apply, smart filtering, the Submit button. AI can propose
   changes, which the user approves.
4. **Downloads:** the aria2 engine, the downloads panel, torrents.
5. **Store comparison:** comparison card, AllKeyShop, IsThereAnyDeal fallback.
6. **Games straight from their makers, and polish.**

**Not in v1:** emulators, ROMs and recomps. Nothing emulation-related gets built yet.

## 6. Folders: everything in one place

One Ludrift folder holds the launchers, the games and everything they need, so nothing is scattered.

```
~/Games/Ludrift/              the main folder (the wizard suggests this path; the user can change it)
├─ Launchers/                 Steam (the launcher app itself)
├─ PC_Games/                  every game from every store, one subfolder per store
│  ├─ Steam/                  a Steam library folder: Steam forces steamapps/common/<Game> inside
│  ├─ Epic/<Game>
│  ├─ GOG/<Game>
│  ├─ Direct/<Game>        straight from its maker (Twintail/<Game>: from 0.4)
│  └─ Custom/<Game>
├─ Prefixes/<Game>            Wine prefixes of non-Steam Windows games (saves often live here)
├─ Runtimes/                  Proton, Wine, DXVK builds
└─ Clips/<Game>               screenshots and recordings

/mnt/HDD/Ludrift/             a second drive: the same layout, games only
└─ PC_Games/…
```

- **One subfolder per store** inside PC_Games. Steam's extra folders (downloads, shader cache, the Proton
  prefixes of Steam games) stay inside `PC_Games/Steam`. The same game owned on two stores can't clash.
- **More drives:** each drive gets its own Ludrift folder with the same layout. Launchers, runtimes,
  prefixes and clips stay on the main drive. The user picks the drive when installing. Ludrift shows
  every drive as one library.
- **Prefixes are separate from games,** so uninstalling a game keeps its saves. "Uninstall and delete the
  prefix" is a separate, clear choice. Sharing between prefixes: see section 10.
- **Ludrift's own files** (settings, library database, image cache) go in the standard hidden folders:
  `~/.config/ludrift`, `~/.local/share/ludrift`, `~/.cache/ludrift`. Ludrift starts even when a games
  drive isn't mounted.
- **Moving games in:** by default a game moves into the Ludrift library **on the same drive**, which is
  instant (a rename, no copying). The user can pick another drive instead, for example to move games off
  an external drive. That's a real copy, so Ludrift shows the time and space needed first.
- **Folder names have no spaces** (`PC_Games`). Some scripts and Wine tools trip on spaces. Game folder
  names come from the stores and stay as they are.
- **Emulator folders** (Nintendo/GameBoyAdvance/…) will follow the same idea once emulators are designed.

## 7. Interface

### The frame
- **Rail (left):** Library, Store, Stats, Clips at the top. Downloads, Settings, Big Picture at the bottom.
  - **Pages** (replace the main area): Library, Store, Clips.
  - **Panels** (float over the page): Stats, Downloads, Settings.
  - Big Picture is greyed out until controller mode exists.
- **Floating panels inside the window:** drag and resize, no snapping, one panel per type, optional
  pop-out into a real window (Wayland won't remember where it was). **v1**
- **Command palette** (Ctrl+K): games, actions, settings. **v1**
- **Theming:** dark/light, accent colour (synced with the system accent through the XDG portal), density.
  No theme files. **v1**
- **Reduce motion** setting that follows the system setting. **v1** **Full keyboard control.** **v1**
  Screen readers **later**. Words through Fluent **v1**, English only at first; **translations later**.

### Library column
- Search bar, a **Filters** button, and a **View** button (Grid/List/Details, sorting, density).
- **A share of the window** (26 %), so a big window shows more covers per row and a small one fewer; the
  game's page keeps the rest. **Resizable** by dragging its border: Ludrift remembers the share. Covers
  grow or shrink a little to fill the row. A button folds it away. **v1**
- **Game names under covers are always visible by default.** A toggle switches to "names only on hover,
  on the selected game, and when a game has no art".
- **Views:** Details (default: covers left, details right), List (text rows left, details right), Grid
  (covers only, full width). Clicking a game in Grid switches to Details with that game selected.
  Sortable table view **later**.

### The details page (Details view)
- **Background:** a 16:9 image from SteamGridDB first, then the store's hero (cropped), then a screenshot.
  It blurs from the bottom into the page. A colour from the bottom of the image tints the **page
  background only**. Buttons keep the user's accent colour. Ludrift caps the tint's brightness so text
  stays readable. **v1**
- **Header:** the game's **logo** big over the background. The name as text only when there's no logo. No
  cover and no icon in the header.
- **Play bar**, which **sticks to the top** as a slim bar when scrolling: **v1**
  - Main button follows the game's state: Install (size) → Downloading % → Update → Play → Running
    (time) · Stop. Its arrow lists the Play actions.
  - **Gear** button: opens the game's settings panel, with everything about the game: ways to start,
    play times, pictures, versions, files and prefix, then its settings. **⋯** menu: only the quick
    things (folder, store page, debug report, uninstall).
  - **Playtime.** The HowLongToBeat bar with its "you are here" triangle comes **later**.
  - **"Will it run here?" verdict** (Runs great here / Should run / Might struggle / Won't work:
    anti-cheat). Clicking it shows the details: your hardware next to the minimum and recommended
    requirements, plus ProtonDB, anti-cheat and Steam Deck status. The hardware part is labelled as an
    estimate, since store requirements are free text.
- **Bento below the Play bar:**
  - **Media:** the main trailer or picture plus more thumbnails. Trailers are **streamed, never saved**,
    and played through **GStreamer** inside Ludrift.
  - **Description:** text styles, headings, lists, links, images and GIFs inline. Videos show as a
    thumbnail that plays in the media viewer. (Ludrift turns store HTML into its own simple format,
    because GPUI can't show HTML.)
  - **Info column:** install size and folder; the store, and the choice when owned twice; Proton or runner
    in use; playtime and last played; release date; developer and publisher; genres and tags; ProtonDB,
    Steam Deck and anti-cheat badges; links (store page, PCGamingWiki, ProtonDB); completion status and
    ratings (below).
  - **Ratings,** all on one scale of **0 to 5 stars in half-star steps** (11 values, 0 included):
    - **Player rating:** aggregated from Steam (percent positive), GOG (stars) and IGDB's user rating when
      the user added IGDB keys. Weighted by how many reviews each source has, so a store with 12 reviews
      can't outweigh one with 40,000. Example: 87% positive becomes 4.5 stars.
    - **Critic rating,** shown separately: IGDB's critic score, only when IGDB keys exist.
    - **Your own rating,** set by you, out of 100, among the game's Scores.
  - **News carousel**, shown only when the game has news (Steam's news feed).
  - **Reviews list** in the big bottom section, Steam-style, more loading as you scroll. Sources: Steam and
    GOG (Epic has no written reviews). Filters: positive/negative, language, most helpful or newest,
    leave out review bombs, store, reviewer's playtime. **v1**
  - **Friends strip** ("2 friends play this · 1 playing now"). **later**

### Clips page
- **Switched off for now** (25 Dec 2026, the user's choice): shown dimmed like Big Picture. The viewer is built and
  stays in the code.
- **v1: viewer.** Screenshots and recordings per game, from Ludrift and other tools.
- **later: recording** (section 13).

## 8. Setup wizard

- Lists the launchers. (Emulators join the wizard later.)
- **Every launcher is Ludrift's own** (confirmed 12 Dec 2026): Ludrift installs its own Steam and
  fetches its own legendary and gogdl; the user signs in to each once, inside Ludrift. Launchers the user
  already has are left alone and never read.
- **Moving existing games in** (Steam libraries, Heroic/legendary installs) into the Ludrift folder,
  checking the files instead of downloading again. Same drive by default (instant), or a drive the user
  picks (section 6). **v1**
- **After moving games in,** Ludrift asks the user to check that everything works (each moved game
  listed, with Play), then says the old launchers can be uninstalled: "Ludrift will take it from here."
- **System check:** 32-bit Vulkan/GL drivers and controller udev rules are present. (Uninstalling a
  distro's Steam package can remove them.)
- Detecting and importing external tools (ProtonPlus, existing Proton builds) stays a separate import
  function, outside the wizard.

## 9. Stores and launchers

- **v1:** Steam, Epic Games, GOG, games straight from their makers (HoYoverse's first).
- **later:** Amazon, itch.io, EA app, Ubisoft Connect, Battle.net, Rockstar, Humble and other DRM-free
  downloads. Imports from Heroic, Lutris, Bottles, Faugus and Playnite.
- **Hidden launchers:** hidden when possible, minimized otherwise, shown only when the launcher needs the
  user. When one appears, Ludrift says why ("Steam needs you to log in").
  - **Epic and GOG:** through legendary and gogdl (external tools, fully hidden) in v1. Swapped for
    Rust code later, touching only their store modules.
  - **Steam:** the Steam client runs silently. Some popups can't be blocked (login, Steam Guard, EULA,
    cloud conflicts). A Ludrift-managed Steam is the official bootstrap with its own home folder.
  - **Straight from their makers:** no launcher at all. HoYoverse's games are installed, updated, repaired,
    their voices, and the next version before its release, from HoYoverse's servers (`ludrift-sophon`). The
    other publishers' follow, then mods and the FPS unlocker, off by default. They're found in the Store: a
    row of their own and its search; Get installs one. The plan: `docs/direct-games.md`.
- **Heroic and Lutris are not installed.** Ludrift uses the same engines they use underneath.
- **A game owned on several stores:** one library entry. The first time it's opened or installed, Ludrift
  asks which store to use. The answer is saved and can be changed in the game's settings. The question
  preselects the installed copy, then the store priority list.
- **Updates, DLC, verify/repair, move to another drive, disk usage** for the stores Ludrift controls. **v1**

## 10. Running games

- **umu-launcher** for every non-Steam Windows game. **v1**
- **Proton/Wine manager:** GE-Proton, UMU-Proton, DW-Proton, Proton-CachyOS, Proton-EM, Proton-Twintail, Proton-Sarek
  (and its async build), Proton-RTSP, Proton Experimental, Wine builds; each source's newest build
  offered as an update (Update removes the older builds Ludrift got that no game names; builds the user
  put there stay). "Latest" of a source can be
  picked for a game or as the default: it's the source's newest build at each start. A source can be
  updated by itself (picking its Latest turns that on): the newest build comes, and the older ones go,
  except those a game or the default names. It downloads only what fits on the drive; a build that
  can't be installed is told once and left alone for a day. A build of the system's packages is kept by its folder's
  name, so it stays picked when the package is updated. A default that isn't on the PC any more is
  told on the page, with the build games use instead. Any build Ludrift owns can
  be removed, unless a game runs with it; the games naming it are asked to move to a newer one or the
  default first, and removing the default says what its games will use. Pin a
  version per game, roll back, remember the last version that worked. Official and custom versions in
  one list. Lives in the **Settings panel, "Proton and Wine" section**. The version for one game is picked
  in that game's settings panel. **v1**
- **Wine prefix tools:** open the folder, run an .exe inside, winetricks components, reset, size, backup. **v1**
- **Share everything that can be shared between prefixes** (your round 3 note). Each game keeps its own
  prefix (so one game can't break another), but:
  - **Wine's own files are never copied.** Proton and umu already link a prefix's Wine/DXVK files to the
    Runtimes build instead of copying them.
  - **A base prefix per Proton version,** prepared once with the common pieces games need (Visual C++
    runtimes, fonts, DirectX parts, XAudio). New prefixes start as a copy of it.
  - **Free copies on btrfs, XFS and bcachefs:** those copies are reflinks. Files are stored once and only
    take extra space when a game changes them. On ext4, Ludrift falls back to normal copies, because
    sharing files there would let one game's change leak into the others.
  - **Deduplicate older prefixes** on those filesystems: a background task that finds identical files
    across prefixes (for example the same Visual C++ install in 40 prefixes) and stores them once.
  - **One download cache** for installers (redistributables, winetricks downloads), so nothing is
    downloaded twice.
  - Steam's own prefixes (inside `PC_Games/Steam`) are made by Steam. Deduplication can still shrink them.
- **Several Play actions per game.** **v1**
- **Gaming mode while a game runs:** pause downloads, Do Not Disturb, Performance power profile, GameMode.
  Undone on exit. **v1**
- **GPU per game** on machines with two GPUs. **v1**
- **Anti-cheat warnings** and **ProtonDB / Steam Deck badges.** **v1**
- **Launch from outside Ludrift:** a .desktop file per game, `ludrift://` links (ask before launching), a
  command line. **v1**
- **Logs and "Copy debug report"**, with a suggested fix when a launch fails. **v1**
- **Custom games:** your own executables and scripts for games no store knows. **v1**
- **Custom games from a Windows installer:** the file is chosen or dropped on the window, and Ludrift
  makes the game's prefix, installs it and finds the program that starts it. Installers that can be run
  without their window (Inno Setup, NSIS, Windows Installer) are: their language, parts and license are
  asked in Ludrift. The others open their own window, and "Continue" goes on from there. **v1**
- **later:** scanning folders for games, save backups through Ludusavi, pausing a running game, Sunshine.
- **no:** adding games to Steam.

## 11. Per-game settings (the GSet engine)

- **One wrapper:** each Steam game gets the launch option `ludrift-run %command%` once. At launch it reads
  Ludrift's current settings, so settings change without restarting Steam. Non-Steam games are started
  by Ludrift with the same engine.
- **Layers**, each overriding the one before: Ludrift's defaults (change nothing) → your defaults → the
  game's values: those of its preset in use, else its own. While a preset is picked, changes go into it. A **Changed** view lists what differs, with reset buttons. **v1**
- **Settings carried over from GSet:** Gamescope (output, render scale or fixed render size, upscaler,
  refresh rate, adaptive sync, fullscreen, clipboard, extra args), game start resolution, VSync, frame
  cap, MangoHud (and starting it hidden), OBS capture hook, graphics API, DLSS preset, low latency,
  NVIDIA-only DXVK/VKD3D, VKD3D_CONFIG, GPU check and low-VRAM warning, mouse (DPI or Gamescope
  multiplier), commands before launch, game arguments, env variables, dropping wrappers other launchers
  add, mouse side-button remapping (through Input Remapper).
- **From your original spec:** windowed / borderless / fullscreen, frame generation, NVIDIA Reflex,
  OptiScaler, ReShade, per-game mouse DPI, pre-launch and post-exit scripts.
- **Added in round 1:** GameMode, NTSync, Proton's native Wayland mode, HDR, FSR4/DLSS/XeSS upgrades,
  LSFG-VK, vkBasalt, DXVK/VKD3D version per game, shader cache, Proton logs, CPU core pinning, WineD3D
  fallback.
- **DLSS preset:** through OptiScaler (marked experimental) or DXVK-NVAPI variables. The user picks which.
- **Mouse:** DPI, set by Ludrift itself through the mouse's driver (OpenRazer's for Razer mice; other
  makers' later), or Gamescope's sensitivity multiplier. The old value always comes back on exit and
  after a crash.
- **Smart filtering:** scan the game folder (DLSS/XeSS/FSR files, DirectX version, engine, anti-cheat) and
  the hardware (GPU brand and model, driver, GPU count, HDR/VRR). Unavailable options are greyed out
  and say why. **v1**
- **Undo:** every settings change (yours or an AI's) is logged and can be undone. **v1**
- **later:** browsing the full settings history, and A/B benchmarks with MangoHud logs.

## 12. Community profiles

Built on GSet's profiles, moved over from gset-profiles.

- **Profiles are data.** They can't run commands: only an allowed set of env variables, game arguments
  and Ludrift's built-in fixes. A profile that needs a script shows it, and the user must approve it.
- **Suggestions, not overrides.** A profile suggests values with a reason and never changes the user's
  values.
- **Signed bundle,** downloaded when the window opens, never during a launch.
- **Extensions for Ludrift:** game IDs for every store (Steam, GOG, Epic…), and hardware conditions (GPU
  brand, VRAM, Steam Deck, tested Proton version), and named presets (for example "Steam Deck").
- **Sharing:** export to clipboard or file, plus a **Submit** button that opens a pre-filled GitHub issue or
  pull request in the browser. **v1**
- **Contribution docs:** a short, step-by-step guide in the profiles repo.
- **later:** votes and "works for me" reports with hardware.
- **License:** CC BY-SA 4.0.

## 13. Clips

- **v1: the Clips page as a viewer.** Screenshots and recordings grouped per game.
- **later: recording and instant replay.**
  - **Instant replay** runs automatically while a game is open and stops when it closes. There's a global
    off switch and a per-game switch.
  - **Recording presets** for non-technical users: **Light** (720p, small files), **Balanced** (1080p),
    **Best** (the screen's full resolution, high bitrate). Each comes in **30 fps and 60 fps**. The best
    fit for the GPU is picked automatically. Advanced settings (encoder, bitrate, codec, audio tracks)
    sit one click deeper.
- **Research notes on GPU Screen Recorder** (the base to learn from):
  - It keeps the whole pipeline on the GPU: capture goes straight to the GPU's video encoder (NVENC on
    NVIDIA, VAAPI on AMD and Intel). That's why it barely costs any performance.
  - Instant replay keeps the last N seconds, already encoded, in RAM (or on disk). The process saves it
    when it receives a signal (SIGUSR1). Constant bitrate is recommended for replay.
  - On Wayland, what it can capture depends on the desktop's portal.
  - License: GPL-3.0-only. Run it as a separate program rather than linking it into Ludrift.
- **Where Ludrift can do better:**
  - **Replay only while a game runs.** Ludrift knows when games start and stop, so the buffer costs
    nothing the rest of the time.
  - **Capture just the game.** For games in Gamescope, record Gamescope's own output stream: no screen
    capture, no portal prompt, no notifications or overlays in the clip.
  - **Presets picked from the hardware:** encoder, bitrate and resolution chosen from the detected GPU.

## 14. Downloads

- **Engine:** aria2 over RPC, as in adl. Defaults from adl: 16 connections per server, 16 splits, 1 MB
  minimum split, falloc, 64 MB disk cache, endless retries, resume.
- **Connections adjust themselves:** fewer for a server that complains, and fewer on a slow connection
  (where many connections don't help). Always editable by the user.
- **Configurable** globally and per download: connections, bandwidth, parallel on/off.
- **What it downloads:** Proton/Wine/DXVK builds, DRM-free installers (GOG offline, Humble, itch), mods,
  any pasted link, torrents (magnet and .torrent). (Emulators and recomps later.)
- **Torrents:** seeding stops when the download finishes, by default. A setting turns seeding on.
- **Pauses while a game runs.** Optional night schedule. **v1**
- **One downloads panel:** Ludrift's downloads and store downloads together. Steam's are shown read-only.
- Store downloads stay with their stores. The engine never touches them.

## 15. Store and prices

- **No embedded store pages.** A comparison card per game: price, discount, DRM and rating for every
  store. "Buy on X" opens that store.
- **Prices:** AllKeyShop integrated (primary), one list sorted by price, no labels. CheapShark (official
  stores, no key) when AllKeyShop has no page; IsThereAnyDeal once a key can be set.
- **later:** one wishlist with price alerts, free game alerts, DRM and ownership badges.

## 16. Library

- **v1:** playtime tracking (also importing store totals), completion status, your rating and notes,
  manual and smart collections, filters / sorting / grouping / saved filters, favorites and hidden
  games, "pick something for me".
- **later:** achievements, HowLongToBeat, statistics (the Stats panel).
- **Sync between computers:** a sync folder (Syncthing, Nextcloud…).
- **No public plugins.** Everything is built in, with modular internals.

## 17. Artwork and metadata

- **Media:** cover, background/hero, logo, icon, screenshots, animated covers. Trailers and videos are
  streamed, never saved.
- **Sources:** official store art by default. SteamGridDB with the user's own API key, optionally as the
  main source with the stores as fallback. **Source per image type.** **v1**
- **IGDB:** users can add their own keys (optional). Store data works without them.
- **Games no store has a page for** (added by hand, straight from their makers, Epic's): looked up by name on Steam, then the App
  Store with PCGamingWiki, then Wikipedia. No keys. The user can correct the name or turn it off per game.
  Their official trailers come from YouTube.
- **Lock images picked by hand** so bulk updates never replace them. **v1**
- **Update all media:** a background task with a short notice. Progress, pause/cancel, resume after
  restart, slows down for rate limits, fetches only missing images by default.

## 18. Command line

Everything Ludrift can do works from a terminal, locally or over SSH. **v1**

- **Every action is a command:** `ludrift <group> <action> [arguments]`. The commands come straight from
  the action list, so a new feature is usable from the terminal the moment it exists. Examples:
  - `ludrift library list --installed`
  - `ludrift game info "Elden Ring"`
  - `ludrift game launch "Elden Ring"`
  - `ludrift settings set "Elden Ring" gamescope=on render_scale=75`
  - `ludrift settings changed "Elden Ring"` (only what differs from the defaults)
  - `ludrift logs show "Elden Ring" --last`
  - `ludrift runtimes install GE-Proton10-25`
  - `ludrift actions` (every command there is)
- **Games by name:** a game is found by its name (forgiving about case and small typos) or its id. When
  several match, Ludrift lists them and asks.
- **Readable by default, scriptable on request:** plain text for people, `--json` for scripts, proper exit
  codes. `--yes` answers questions in advance for scripts.
- **Shell completion** for fish, zsh and bash, generated from the action list (game names included).
- **Over SSH:** commands talk to the Ludrift running in your desktop session (through the local socket),
  so `ludrift game launch` over SSH starts the game on the PC's screen. When no desktop session is
  running, everything that doesn't need a screen still works, and launching says clearly why it can't.
- **Long tasks** (downloads, installs) show progress in the terminal. `--detach` leaves them running in the
  background, and `ludrift downloads watch` shows them again.
- `ludrift` with no arguments opens the window when a screen is available, and shows help otherwise.
- **later (maybe):** a full-screen terminal interface (TUI) for browsing the library over SSH.

## 19. AI assistants (MCP)

AI assistants (Claude, and anything else that speaks MCP) can help users debug and configure their games.
**v1**

- **`ludrift mcp`** starts an MCP server. AI apps run it themselves (Claude Desktop, Claude Code and other
  MCP clients). Over SSH, an AI on another computer can use `ssh my-pc ludrift mcp`. The Settings panel
  has a "Connect an AI assistant" section with a snippet to copy.
- **Tools come from the action list automatically.** Each action's safety level decides what an AI gets:
  - **Reads** are always available (when AI access is on).
  - **Changes** need the user's approval.
  - **Never for AI:** login tokens, passwords, the keyring, payments, deleting games or prefixes.
- **What an AI can see:** the library, game details, the exact launch command (a dry run), settings and
  their layers, launch logs and debug reports, hardware and drivers, Proton/Wine versions, community
  profiles and their suggestions, ProtonDB and anti-cheat status.
- **What an AI can do, with approval:** change settings, apply a profile's suggestions, switch the Proton
  version, install runtimes, launch a game to test it, collect a fresh log.
- **Approval:** Ludrift shows the exact change (before → after) and asks. In the window it's a dialog; when
  only the terminal is in use, it's a terminal prompt. Every change an AI makes goes into the settings
  history, so it can be undone.
- **AI access setting:** Off / Read only / **Ask before changes** (default) / Allow changes without asking
  (for the current session only).
- **Ready-made prompts** the AI app can offer: "Debug this game" and "Optimize this game for my PC". Logs
  and debug reports are also offered as MCP resources.

## 20. Emulators and recomps (later, not designed yet)

Nothing here gets built until it's designed. Decisions so far:
- Ludrift will download and manage the official emulator builds.
- Recomps hand-picked and done well: Bloodborne (bbport, or shadPS4) and Savage Wind Recomp.
- User-supplied files only. Never games, BIOS, firmware or keys.
- Auto-optimize through community presets per hardware tier.
- Later still: RetroAchievements, one controller setup for every emulator.

## 21. Packaging and system

- **Native packages first:** AppImage, AUR, .deb, .rpm. Flatpak later.
- **Dependencies:** 32-bit Vulkan/GL drivers, controller udev rules, aria2, GStreamer (with its common
  plugins), umu-launcher. Gamescope and MangoHud optional.
- **Logins** in the system keyring (KWallet / GNOME Keyring), asked only when needed. An encrypted file
  when there's no keyring.
- **Telemetry:** none in v1. Opt-in usage stats later, only if cheap to run.

## 22. Known risks we accept

- **AllKeyShop has no official API.** Ludrift reads its site, which breaks when the site changes. The price
  module is isolated, and IsThereAnyDeal takes over when AllKeyShop fails.
- **Torrents** in a launcher can raise questions (press, a future Flathub review). Keep the wording
  focused on legal uses.
- **Some Steam popups can't be hidden.**
- **Wayland** won't let Ludrift place separate windows. Panels inside the main window are the default.
- **GPUI is young.** Video (GStreamer) and the store-HTML converter are custom work.
- **legendary and gogdl are Python,** so there's a Python dependency until the Rust swap.
- **HoYoverse/Kuro games** may need anti-cheat workarounds. Show a clear warning.

## 23. Open questions

None for v1. Emulators, recomps and recording get their own design rounds when their turn comes.
