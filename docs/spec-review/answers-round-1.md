# Ludrift spec review: round 1 answers

Answered 11 Dec 2026 in the spec review page. Format: card id, card title, chosen option(s), then your notes in quotes.

## Start here
- s-irori, Irori overlap: **Build Ludrift from zero.** "I want to build it from scratch in order to have control over how things get scanned, improve performance even more, set things up as I want (for example Irori does not use self-contained launchers, but the launchers the user must install and manage separately)"
- s-gset, What is GSet: "GSet is a tool on this PC, that I use to easily set my games' settings before launch instead of managing ENV variables and command arguments by hand in Steam Properties. /mnt/Storage/Development/GSet/"
- s-who, Who it's for: **Both.** "Not via an Advanced switch though, but just organize the program in such a way that advanced features are always easily accessible, but in settings menus, dropdowns and the likes."
- s-mvp, First version: **Library and launching (Steam, Epic, GOG); Per-game settings; Community presets; Download manager; Store comparison and prices.**
- s-team: **Solo now, want contributors later.**

## Tech and packaging
- t-ui: **GPUI.**
- t-os: **Linux first, others later.**
- t-pkg: **Native packages first (AppImage, AUR, .deb, .rpm), Flatpak later.**
- t-desk, launch from outside: **Yes, first version.**
- t-keys, keyring: **Yes, first version.**
- t-tele: **Opt-in usage stats.** "Opt-in usage stats, disabled by default, asked to the user during setup, possibility to enable later in settings. But only if not too hard to implement. Otherwise just Nothing at all is fine."

## Layout and navigation
- u-nav: **Main screen + floating panels.** "There is no need for snapping functionality"
- u-wayland: **Panels inside the window by default.**
- u-panels: **One panel per type.**
- u-palette, Ctrl+K: **Yes, first version.**
- u-sheet, game settings: **A floating panel.**
- u-table: **Yes, later.**
- u-tv, controller mode: **Yes, later.**
- u-theme: **Dark/light + accent + density.**
- u-backdrop: **Yes, first version.**
- u-motion: **Yes, first version.**
- u-a11y: **Full keyboard control is enough for now.**
- u-i18n: **Yes, first version.**

## Launchers and running games
- l-headless: **Hidden when possible, minimized otherwise, shown only when it needs you.**
- l-heroic: **Use their engines directly; only import Heroic/Lutris libraries.**
- l-isolate: **Wizard asks per launcher: use existing, or Ludrift-managed.** "Users should be told to uninstall their launchers. If they want to switch they need to do it well. If a user has terabytes of games, then they can just move the files to the new Ludrift games folder."
- l-stores, first version: **Steam, Epic Games, GOG, Twintail Launcher games.**
- l-umu: **Yes, first version.**
- l-proton, pinning + rollback: **Yes, first version.**
- l-prefix: **Yes, first version.**
- l-actions, multiple Play actions: **Yes, first version.**
- l-scan, folder scan: **Yes, later.**
- l-steam, add to Steam: **No.**
- l-saves, Ludusavi: **Yes, later.**
- l-ac, anti-cheat warnings: **Yes, first version.**
- l-pdb, ProtonDB badges: **Yes, first version.**
- l-gpu, GPU per game: **Yes, first version.**
- l-upd, updates/DLC/repair/move: **Yes, first version.**
- l-session, gaming mode actions: **Yes, first version.**
- l-pause: **Yes, later.**
- l-stream, Sunshine: **Yes, later.**

## Emulators and recomps
- e-names: **Yes, those** (bbport / shadPS4 for Bloodborne, Savage Wind Recomp).
- e-cat: **Hand-pick a few and do them really well.**
- e-legal: **Agreed: user-supplied files only.**
- e-src: **Ludrift downloads official builds and manages them.**
- e-roms: **Yes, first version.**
- e-ra, RetroAchievements: **Yes, later.**
- e-pads, one controller setup for all emulators: **Yes, later.**
- e-auto: **Community presets per hardware tier.**

## Downloads
- d-adl: "a program on my pc, check adl in terminal"
- d-what: **Proton/Wine/DXVK builds; Emulators; Recomps and fan ports; DRM-free installers; Mods; Any link the user pastes.**
- d-torrent: **Torrents as a normal feature.**
- d-engine: **Use aria2 as the engine.**
- d-play, pause while playing: **Yes, first version.**
- d-queue: **Everything in one place (Steam shown read-only).**

## Store, prices, duplicates
- p-embed: **Comparison card, then 'Buy on X' opens the store.** "I also need integrated support for AllKeyShop"
- p-prices: **AllKeyShop, as in my spec.** "IsThereAnyDeal as a fallback only"
- p-dedup: **Installed copy first, then store priority list.** "It should be asked per-game when opening/installing a game owned on multiple platforms, and the choice should be saved and change-able in the game's settings"
- p-wish: **Yes, later.**
- p-free: **Yes, later.**
- p-drm: **Yes, later.**

## Library features
- b-time, playtime: **Yes, first version.**
- b-status, completion/rating/notes: **Yes, first version.**
- b-coll, collections: **Yes, first version.**
- b-filter: **Yes, first version.**
- b-hide, favorites/hidden: **Yes, first version.**
- b-random: **Yes, first version.**
- b-ach, achievements: **Yes, later.**
- b-hltb: **Yes, later.**
- b-stats: **Yes, later.**
- b-sync: **A sync folder.**
- b-plugins: **No public plugins. Build things in, keep the code modular inside.**

## Artwork and metadata
- m-types: **Background/hero, Logo, Icon, Screenshots, Animated covers.** "Trailers and videos should be streamed, not saved."
- m-prio, source per image type: **Yes, first version.**
- m-bulk: **Background task with a short notice.**
- m-lock: **Yes, first version.**
- m-igdb: (not answered)

## Game settings and presets
- g-scripts: **Presets are settings only. Scripts need the user's approval.**
- g-wrapper: **Wrapper (ludrift-run %command%).**
- g-format: **Sounds good** (TOML, one file per game, named presets with conditions).
- g-trust, votes/reports: **Yes, later.**
- g-submit: **Yes, first version.**
- g-license, preset data: **CC BY-SA 4.0.**
- g-detect, smart filtering by scanning: **Yes, first version.**
- g-layers: **Yes, first version.**
- g-history: **Yes, later.**
- g-more: **All twelve:** GameMode, NTSync, Proton native Wayland, HDR, FSR4/DLSS/XeSS upgrades, LSFG-VK, vkBasalt, DXVK/VKD3D per game, shader cache, Proton logs, CPU core pinning, OpenGL fallback.
- g-dpi: **libratbag/OpenRazer, hidden for other mice.** "Gamescope offers sensibility changing too"
- g-dlss: **Through OptiScaler, marked experimental.** "Also through DXVK-NVAPI variables, user chooses."
- g-logs, debug report: **Yes, first version.**
- g-mods: "Yes, mod support is planned (similar to Irori), but later down the road."

## Anything else
- x-other: "I want to make sure you understand that Ludrift will be the one-stop place for gamers on linux. No need for features like 'Add to steam', because Ludrift is the only thing users will see (except for the once-in-a-while popup from steam like the login one), there will be no steam to add the shortcut to. The system should be modular but well integrated. Switching, removing or changing a feature should be a piece of cake. Code should be well documented too."
