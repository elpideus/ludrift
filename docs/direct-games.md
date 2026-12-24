# Games straight from their makers

The plan for Ludrift installing, updating, repairing and patching the games that came through Twintail
Launcher itself, asked for on 24 Dec 2026. The launcher itself is gone since that evening, and nothing here
changes a game's Steam version.

## Decided

- **Versions come from Twintail's manifests** (`TwintailTeam/game-manifests`, MIT), read from GitHub as
  now. Following twelve games' publishers ourselves would be constant upkeep.
- **Our own downloader, not `fischl`.** Its licence fits (GPL-3.0, ours is GPL-3.0-or-later) and it
  knows every publisher's format, so it's the reference, credited where code is taken. As a dependency
  it doesn't fit: it answers only true or false, so an error has no reason; it has 288 places that end
  the program on an error and one test; two of its parts follow a moving branch. The binary patches
  are applied by a reader of our own too: `hdiffpatch-rs` (MIT) ends the program on a damaged one.
- **Star Rail: DW-Proton instead of Twintail's DLL.** The DLL (`hkrpg_patch.dll`; no source for it found)
  goes into the game's folder, makes Windows' signature check always pass and hooks its network
  connections. DW-Proton has a signature workaround of its own since 11.0-10 (its `wintrust.dll`
  knows `StarRail.exe`) and leaves the game's files alone. It's Star Rail's default build; a player who
  picks another gets that one. Decided by the user on 24 Dec 2026. To check with the game: whether the
  first request must be blocked too.
- **Models:** Opus 5.6 (xhigh) for the formats, patching and anything that writes into a game;
  Sonnet 5.6 (xhigh) for simple code, texts and repeated work. At most 10 agents.

## Steps

1. **Start every game right.** (Done 24 Dec 2026, but for trying each game; see below.)
   - Twintail's Proton builds in the list of Proton builds (`TwintailTeam/proton-twintail`).
   - The build a manifest asks for is the game's default (Honkai Impact 3rd:
     `10.0-20260420-proton-twintail`); the player's own choice wins.
   - What a manifest asks for reaches a direct start: Proton's switches (`noxalia`, `noopwr`,
     `gamedrive`, as `STEAM_COMPAT_CONFIG`), winetricks (`vcrun2022`, `corefonts`, `d3dcompiler_47`,
     once per prefix), the DirectX or Vulkan picked in Twintail.
   - Not taken over: `disable_protonfixes`. umu installs the components through protonfixes, and
     DW-Proton's fixes for these games are there.
   - Wuthering Waves starts with its Steam number, so the Proton builds' fixes for it apply. Twintail's
     `SteamOS=1` isn't set: those fixes take it out again, as it breaks the game's videos.
   - Endfield doesn't start yet, and Ludrift says why: it needs Twintail's `suspend_start.exe` and the
     game's own launcher as its parent.
   - The prefix: Twintail's when it made one, else Ludrift's own.
   - Tried: every game's needs from the real manifests; a component in a throwaway prefix, for real.
     Not tried: Star Rail, Honkai Impact 3rd, Zenless, Punishing: Gray Raven, Wuthering Waves and the
     others themselves.
2. **HoYoverse** (chunk downloads: Genshin, Star Rail, Zenless, Honkai Impact 3rd, Petit Planet).
   (Done 24 Dec 2026, but for playing one that Ludrift installed; see below.)
   - The downloads are `ludrift-sophon`; the store's side is `ludrift-store-direct/src/kept.rs`: install,
     update, repair, voices, move, uninstall, the version before its release. The library and the window
     show it like any other store's games.
   - Tried with Petit Planet (15 GB) in a test folder, with a Ludrift of its own: installed in 4 minutes,
     killed on the way and gone on; two damaged files found and mended in 12 seconds; English voices
     changed for Japanese; brought up from a version nobody has lists of; moved to another library;
     uninstalled, its screenshots kept. After each, every file was compared with HoYoverse's lists by a
     script that shares no code with Ludrift.
   - Tried with a few small real files of Genshin, Star Rail and Zenless: the patches. (Petit Planet has
     had one version so far, so no patches.)
   - Not tried: playing a game Ludrift installed; a whole update by patches of a real game; the download
     before a release (no game offered one that day). All three are tested with made-up servers only, the
     playing not at all.
   - **Without the launcher** (24 Dec 2026): what Ludrift's own Twintail had in its list is taken over once,
     at the first start (`taken.rs`): each game's id, folder, prefix, voices, playtime and DirectX choice go
     into Ludrift's records. That list is only read, so an older Ludrift still finds its games. New games go
     into `PC_Games/Direct`; the ones in `PC_Games/Twintail` stay there. A game that isn't HoYoverse's starts,
     but isn't said to have updates.
   - They're offered in the Store (`Store::offers`, `direct.games`, `direct.add`). A new game there is a line
     in `GAMES` (`kept.rs`) once its maker's downloads are done.
   - The store's id stays `twintail` in the library and in the settings files, so nobody's games lose
     theirs. People see "Direct".
3. **The other publishers.** Arknights (4 GB) and Stella Sora, Seven Deadly Sins and Aether Gazer,
   Endfield, Punishing: Gray Raven, Wuthering Waves without Steam.
   - Wuthering Waves: Twintail changes `KR_ChannelID` 240 to 205 in `KRSDK.bin`, only for a copy that
     was already there. To check: what a fresh download has. Never in the Steam copy.
4. **Mods (XXMI) and the FPS unlocker.** Both change the running game, which its publisher can ban
   for: off by default, and said where they're turned on. Until then there are none.

## Rules for the work

- Tests use made-up servers and temporary folders. No installed game is written to while developing.
- Every download is checked against its hash before it's used, and a file is replaced only once its
  new version is whole: an update that's stopped halfway goes on, and the game is never half-changed.
- It uses the one line of downloads there is: pause, order and speed as for any other store.
