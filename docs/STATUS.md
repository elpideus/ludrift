# Where development stands

12 Dec 2026. **Step 0 (the skeleton) is done; milestone 1 is mostly done.** See
[SPEC.md](../SPEC.md) section 5 for the plan, and [QUESTIONS.md](QUESTIONS.md) for what waits on you
(nothing blocks: each question has a default).

## What works today

- **The library.** Ludrift reads your Steam libraries (every library folder, installed games, playtime
  and last played from your Steam account, art from Steam's cache) into its own SQLite library. Games
  you add yourself sit beside them. Statuses, ratings, notes, favourites, hidden games, collections,
  a random pick, and play sessions that Ludrift records itself.
- **Store details.** A game's description, developer, publisher, genres, release date and system
  requirements come from Steam's store and are cached for a week.
- **Launching.** `game launch` starts a game through its store and records the session.
- **The window** (`ludrift-gui`):
  - the rail, starting with the Pip L logo in the accent colour
  - the library column: covers or a list, search, filters (installed, favourites), sort (name, last
    played, playtime), names under covers on or off; only what's on screen is built
  - the selected game's page: hero art with the game's logo, a Play bar (Play, favourite, settings,
    playtime, last played), About, Requirements, and an Info card with the status menu
  - **game settings** in a floating panel, built from the same data the terminal and AI see:
    switches, menus, numbers, text, where each value comes from, reset, community suggestions
  - **Ludrift's settings** panel: what AI assistants may do (off, read only, ask, allow)
  - **AI approvals**: an AI change waits in a dialog (Approve, Reject) while the window is open
  - **Ctrl+K**: a command palette over commands and every game
  - floating panels move by their header
  - **dark or light** as the desktop says, with the **desktop's accent colour** (mint when it has
    none); `LUDRIFT_THEME=dark|light` sets it by hand
  - it updates by itself when the library changes elsewhere: an AI or the terminal through its
    socket, or a play session ending in another process
  - text in the brand's voice: short and quiet
- **One engine, many front ends.** While the window is open it serves its engine on a local socket, so
  the terminal and an AI act on the same live library. Without the window, they use their own engine
  (and AI changes are refused: there is no one to approve them).
- **The terminal** (`ludrift`): every action is a command, with shell completion for fish, zsh and
  bash. Works over SSH.
- **AI** (`ludrift mcp`): every action is an MCP tool. Changes ask for approval by default; some
  actions (like recording a play session or changing AI access) are never available to AI. The AI
  access level is saved in `~/.config/ludrift/ludrift.toml`.
- **Per-game settings** (GSet's engine): view, set and reset from the window, the terminal or AI.
  Presets are picked by hand only (per game, or a global quick switch); GSet's screen rules are gone.
  `steam wrapper` puts `ludrift-run` in a Steam game's launch options (and leaves games that start
  through GSet alone unless told otherwise; see question 1).
- **Brand:** Pip L is the logo. The brand kit in `branding/kit/` has the logo files, the desktop icon
  set, both colour palettes, the voice, and `guidelines.html`. `scripts/install-desktop.sh` puts
  Ludrift in the application menu.

## Checks

99 tests pass, clippy and rustfmt are clean. The render tests draw the window with gpui's headless
renderer and check its pixels (dark and light, the palette, the AI dialog, dragging a panel with real
mouse events); `scripts/bench.sh` opens the real window under a private, invisible KWin and can run
commands against it over the socket (see [testing.md](testing.md)).

## Left in milestone 1

- background tasks with progress (for long actions like a library refresh)
- a quick way to switch the global preset from the window
- screenshots and trailers on the game page

Then milestones 2 to 6: Ludrift-managed Steam, Epic and GOG, Proton management, community profiles,
downloads, store price comparison, Twintail.
