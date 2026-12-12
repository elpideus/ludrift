# Where development stands

12 Dec 2026. **Milestone 1 is done; milestone 2 is mostly done; parts of 3 and 6 are in.** See
[SPEC.md](../SPEC.md) section 5 for the plan, and [QUESTIONS.md](QUESTIONS.md) for what waits on you
(nothing blocks: each question has a default).

## What works today

- **The library.** Steam (every library folder, playtime, art), **Epic Games and GOG** (read from
  Heroic: every game of the account, installed ones, Heroic's playtime) and **Twintail** games (Genshin
  Impact, Honkai…), plus games you add yourself. Statuses, ratings, notes, favourites, hidden games,
  collections, a random pick, and play sessions Ludrift records itself. Web art (Epic's covers) is
  fetched once into `~/.cache/ludrift/art`.
- **Game pages.** Store description, requirements, developer, publisher, genres, release date;
  **screenshots**; the **players' rating** on Ludrift's half-star scale; the **ProtonDB** tier;
  players' **reviews** when the store gives them (Steam currently redirects its reviews address, so the
  rating falls back to SteamSpy's counts).
- **Launching, without the store launchers** (your rule of 12 Dec 2026: users install only Ludrift):
  - **Epic:** Ludrift's own legendary (fetched into `Runtimes/tools`) prepares the launch and exits;
    Ludrift starts the game through umu. Heroic's sign-in, prefix, Proton build and wrapper scripts are
    reused. Falls back to Heroic only when a direct start isn't possible.
  - **GOG:** the game's own `goggame-<id>.info`; no launcher at all.
  - **Twintail:** started directly with Twintail's Proton, prefix and variables; through Twintail only
    for its patch (jadeite), mods, the FPS unlocker, Gamescope, or a waiting update.
  - **Steam:** Steam starts in the background only for the game and closes after (question 8); a Steam
    you started stays.
  - **Your Windows games:** through umu with their own prefix in `~/Games/Ludrift/Prefixes/<Game>`.
  - **umu-launcher** is Ludrift's own copy (`Runtimes/umu`), fetched the first time it's needed.
  - Not tried end to end here (they need downloads and starting games on your screen): the first
    Epic launch through legendary, and a Steam game through the background helper.
- **Proton and Wine** (`runtimes`): every build on the PC (Ludrift's, Steam's, Valve's, Heroic's, the
  system's); download and install GE-Proton, Proton-CachyOS, Proton-EM or Wine Staging into
  `~/Games/Ludrift/Runtimes` (linked into Steam), remove them; a default build for Windows games.
- **Prefix tools:** where a game's prefix is and its size (Steam's or Ludrift's), run a program or
  winetricks inside Ludrift's prefixes, delete one.
- **Per-game settings** (GSet's engine), in the window's game settings panel, the terminal or AI:
  presets picked by hand (per game, or a global quick switch); **smart filtering** (settings the game
  or the PC can't use are greyed out and say why: DLSS, NVIDIA-only, GPU check); **undo** and a change
  log of who changed what (window, terminal, AI).
- **The window** (`ludrift-gui`): covers, list or full-page grid; a resizable, foldable library column;
  search, filters, sorting; the game page; floating panels you drag (game settings, Ludrift's settings
  with AI access and Compatibility); AI approvals in a dialog; Ctrl+K palette; dark or light with the
  desktop's accent colour; the Pip L logo; a **first-start setup** (stores found, main folder, a system
  check of what needs root only); it updates itself when the library changes elsewhere; text in the short, quiet voice.
- **One engine, many front ends.** The window serves its engine on a local socket: the terminal and an
  AI act on the same live library (AI changes need the window to approve them).
- **The terminal** (`ludrift`): every action is a command, with completion for fish, zsh and bash.
- **AI** (`ludrift mcp`): every action is an MCP tool; changes ask for approval by default.
- **Brand:** Pip L; the brand kit in `branding/kit/`; `scripts/install-desktop.sh` puts Ludrift in the
  application menu.

## Checks

122 tests pass, clippy and rustfmt are clean. Render tests draw the window headless and check pixels
(dark and light, the AI dialog, dragging a panel and the column with real mouse events);
`scripts/bench.sh` opens the real window under a private KWin and runs commands against its socket.

## Waiting on your answers (docs/QUESTIONS.md)

- moving existing games into the Ludrift folder (4), Ludrift-managed launchers and sign-in (5)
- where community profiles live (6), an IsThereAnyDeal key (7)
- Steam: closed after each game, or kept running (8)

## Next

- the Clips page (viewer of screenshots and recordings per game)
- the Downloads panel (runtime downloads now, game installs later), aria2
- store price comparison once the provider question is settled
- trailers (streamed through GStreamer), news, the "will it run here?" verdict
