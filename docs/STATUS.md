# Where development stands

12 Dec 2026. **Step 0 (the skeleton) is done, and milestone 1 is about half done.** See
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
  - the rail (Library, Store, Stats, Clips, Downloads, Settings, Big Picture), with Lucide icons
  - the library column: a cover grid that only builds the rows on screen, search, filters (installed,
    favourites) and a View menu (sort by name, last played or playtime; names under covers)
  - the selected game's page: its hero art fading into the page with the game's logo, a Play bar
    (Play, favourite, playtime, last played), the store's About and Requirements, and an Info card
    with the status menu, store, size, folder, collections, release date, developer, publisher, genres
  - floating panels (Stats, Downloads, Settings) that open over the page; their content comes later
- **One engine, many front ends.** While the window is open it serves its engine on a local socket, so
  the terminal and an AI act on the same live library. Without the window, they use their own engine.
- **The terminal** (`ludrift`): all 33 actions are commands, with shell completion for fish, zsh and
  bash. Works over SSH.
- **AI** (`ludrift mcp`): every action is an MCP tool. Changes ask for approval by default; some
  actions (like recording a play session) are never available to AI.
- **Per-game settings** (GSet's engine): view, set and reset a game's settings from the terminal.
  `steam wrapper` puts `ludrift-run` in a Steam game's launch options (and leaves games that start
  through GSet alone unless told otherwise; see question 1).
- **Logo:** 31 concepts in `branding/logos/`; Pip L refined with nine variations (question 2).

## Checks

92 tests pass, clippy and rustfmt are clean. The render tests draw the window with gpui's headless
renderer and check its pixels; `scripts/bench.sh` opens the real window under a private, invisible
KWin and checks it appears (see [testing.md](testing.md)).

## Next in milestone 1

- the game's settings panel, built from `settings view`
- Ludrift's settings panel (AI access, theme)
- approving AI changes from the window
- Ctrl+K command palette (every action, searchable)
- grid and list views of the library; dragging floating panels
- the window updating by itself after a play session ends
- light mode and the system accent colour (XDG settings portal)
- removing GSet's per-screen preset code

Then milestones 2 to 6: Ludrift-managed Steam, Epic and GOG, Proton management, community profiles,
downloads, store price comparison, Twintail.
