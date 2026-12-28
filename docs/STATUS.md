# Where development stands

15 Dec 2026. **Milestones 1 and 2 are done (own launchers, own sign-ins, moving games in), game installs, store comparison and the Clips page are in; parts of 3 and 6 are in.** Today's work, from your third review of 15 December: game pages that fit every window, from small to ultrawide (one column, two, or three), media as a low mosaic, the price history by month, 6 months, year or since release, YouTube videos played inside Ludrift, every score out of 100, scores, players and videos on the library page too, reviews redone, each game's DLC (owned or not), and a ProtonDB button that looks like one. See
[SPEC.md](../SPEC.md) section 5 for the plan, and [QUESTIONS.md](QUESTIONS.md) for what waits on you
(nothing blocks: each question has a default).

## What works today

- **The round of 25 Dec 2026** (your list of that day; in the changelog under 0.5.0):
  - **Reload** (`library.refresh` with `anew`; the button over the library's list, F5, Ctrl+K): asks each store what
    the account has now. Steam's own files don't tell of a new game, so Ludrift's Steam starts out of sight for about
    half a minute, is asked, and closes (`ludrift-store-steam/src/owned.rs`); a Steam game that starts comes first.
    A store that can't be asked is told apart from the others.
  - **"Latest" and auto-update** (`runtimes.latest`, `runtimes.keep-new`, `runtimes.update-kept`): a source's id in
    place of a build's name is its newest build, looked up at each start. An automatic update runs while no game does,
    then removes the source's older builds, but only ones Ludrift fetched, that nothing names (a game, a preset, the
    default, a prepared prefix) and only when all of that could be read. A build of the system's packages is kept by
    its folder's name, so a package update doesn't lose it.
  - **Pictures** (`art.look`, `art.clear`, `art.elsewhere`, `art.logo-place`, `art.name-with-logo`): where
    logos sit, the name beside a centred one, what a store lacks looked for on Steam and then SteamGridDB, and a
    picture cleared for one game.
  - **Advice** (`ludrift-settings/src/advice.rs`): rules over what the PC has (the screens' rate, variable refresh and
    HDR from KDE, GNOME, Hyprland or the kernel; the cards) and what's set, each one line with its one-click fix.
    What isn't known gives no advice.
  - **Menus, search, filters, sorting** through the window, from shared parts: `menus.rs`, `sift.rs`, `finding.rs`
    (names compared without accents, initials), `game_menu.rs` (one menu for a game wherever it shows).
- **Redeeming a code** (`codes.stores`, `codes.redeem`; the window's dialog is `redeem.rs`). An AI assistant can
  never do it. The code's shape picks the store.
  - **Steam:** Ludrift's Steam starts out of sight and is sent the code with the same message as its own window
    (`Store.RegisterCDKey`, `ludrift-store-steam/src/codes.rs`), then its list of games is read again. If its
    Subscriber Agreement changed, the user is asked to accept it first. No answer in time is told as "may have
    worked". Wallet codes go to Steam's page.
  - **GOG, Epic Games:** only their own page takes codes (GOG's checks that a person is there), so it opens in the
    browser with the code in its address.
  - Checked in the real Steam up to the message itself, without sending it. **Not yet done with a real code.**
- **Releases and updates** (since 17 Dec 2026; 0.7.0 is of 28 Dec): GitHub checks every push (format, lints,
  tests) and builds each tagged release for Linux, signed (`docs/releasing.md`). The package's
  `install.sh` installs Ludrift for you alone; an installed Ludrift updates itself from the signed
  releases (Settings → About → Updates: automatic by default, tell me, or off), the new version
  beside the running one, restarting into it in the tray when nothing is going on. A Ludrift built
  from source updates with its source.

- **Ludrift's own launchers, apart from yours** (your answers of 12 Dec 2026). Ludrift never reads or
  changes the Steam, Heroic or other launchers you have:
  - **Steam:** Ludrift's own in `~/Games/Ludrift/Launchers/Steam` with a private home. Install and sign
    in once from the setup. It runs silently only while one of its games runs, then closes. Every game's
    launch options get `ludrift-run` (Ludrift owns this Steam).
  - **Epic Games:** Ludrift's own legendary and sign-in (open the page, paste what it shows). The
    account's games come from legendary; legendary prepares each launch, Ludrift starts the game.
  - **GOG:** Ludrift's own sign-in, the account's games from GOG's API, games started from their own
    files.
  - **Straight from their makers** (`ludrift-store-direct`; its id is still `twintail`): HoYoverse's games,
    with no launcher at all. They start directly with `UMU_USE_STEAM=1` (Proton's `steam.exe` starts the
    game: Genshin closes with "initDriver Failed: Error [4,643,0]" from umu's own starter), and with what the
    game's manifest asks for: its Proton build as the default (`game default-build`), Proton's switches,
    Windows components, the DirectX choice. The manifests are TwintailTeam's (`game-manifests`, MIT), read
    from GitHub. The plan: `docs/direct-games.md`.
  - **umu-launcher, legendary and gogdl** are Ludrift's own copies in `Runtimes`, fetched when first
    needed. umu keeps its files there too, not in the folder other launchers share, and gets the Linux
    runtime Ludrift's Steam already has instead of downloading it (700 MB).
  - **Moving games in:** the setup lists the games your own launchers installed and moves them in only
    when you press "Move them in" (on their own drive: instant, nothing downloaded), then lists each
    to check with Play, then: "Ludrift will take it from here." They go into the library on their
    drive (a new `Ludrift` folder only where there's none), Windows games' prefixes with the others;
    games Ludrift has already aren't listed. Seven of your Steam games were moved in on 23 Dec 2026, by
    hand: the button would have made a second library then.
- **Ludrift's settings reach every game it starts** (Steam games through their launch options, all
  others through `ludrift-run --game=…`), with custom launch options and variables as the fallback.
- **Community game profiles** (your answer of 15 Dec 2026: the GitHub repository
  `elpideus/ludrift-profiles`; Ludrift's own code is public as `elpideus/ludrift`).
  Ludrift downloads the repository's signed bundle a minute after it starts and twice a day (never
  while a game starts), and uses it only when its signature matches the key in its code. A new
  profile goes in at once; a newer version waits in the game's settings with what it changes (Take
  it, then Undo for a week), unless Settings → Game profiles takes updates automatically. Profiles
  now name Epic and GOG games too, say which Proton they were tried with, give suggestions for some
  PCs only (`when = "steam_deck"`, `vram<8`: the PC's facts now include the Steam Deck and video
  memory), and offer presets, picked by hand in the game's settings (the window had no preset choice
  before). A game Ludrift meets for the first time starts with its profile's suggestions; a setting
  whose value is the profile's suggestion says "From the community profile." with its reason (until
  17 Dec 2026 nothing showed it: the suggestion line only shows for another value, with Use). **Share** in a game's settings copies the game's settings as a profile, saves it to a
  file, or opens GitHub with it filled in (a new file, or an issue for a change); only settings
  profiles may suggest go in, nothing that names this PC's paths or programs. Commands: `profiles
  update | list | take | undo | draft | export | automatic`, `presets pick | save | rename | delete`; `ludrift-run
  --sign` and `--new-profiles-key` for the repository's checks. The repository holds GSet's 12
  profiles, the format and a short guide, the CC BY-SA 4.0 license, and the checks (they build the
  checker from Ludrift's code on GitHub, then bundle and sign on `main`). The signing key is in
  `~/.local/share/ludrift-signing/` (only you can read it).
- **The library.** Games from Ludrift's launchers and games you add yourself. Statuses, ratings, notes,
  favourites, hidden games, collections, a random pick, play sessions Ludrift records itself. Web art
  is fetched once into `~/.cache/ludrift/art`. It shows at once when Ludrift opens, as it was last
  saved; the stores are asked for new games in the background meanwhile, with "Checking stores…"
  beside the number of games (until 17 Dec 2026 the window waited for every store first).
- **Game pages.** The store's own description as its page shows it (Steam's detailed description:
  headings, bold, links, lists, its pictures in their shape, its clips playing like the store's GIFs
  while on screen), folded after its start with **Read more**; requirements, developer, publisher,
  genres, release date; the **players' rating** on Ludrift's half-star scale; the **ProtonDB** tier;
  players' **reviews** with filters (positive or negative, most helpful or newest, played 10+ h, review
  bombs in or out, only your language) and "More reviews"; **links** as chips with each site's own
  icon (Steam, PCGamingWiki, ProtonDB, the game's website); **Install** for games not installed yet.
- **Media** (trailers first, then screenshots): the big one takes the picture's own shape (16:9 until
  known), moves on by itself every few seconds unless the pointer rests on it or a trailer plays; a
  click on a picture shows it over the window (← → Esc); a click on a trailer plays it in place
  (Steam's stream, through GStreamer: controls, seek bar, time, sound and volume).
- **News** as cards in columns (each under the shortest): the post's picture, who posted it and when,
  its title and start, **Read more**. Steam's own posts (the developers' announcements) show first;
  filters for each site and All. Read more opens the whole post over the window, with its pictures
  and clips, and a link to the site.
- **Site icons** come from the sites themselves (`art favicon`, kept 30 days), never from an icon
  service. **AVIF** pictures (Steam's store pictures are only that) are kept and drawn as they come.
- **"Will it run here?"** (`game verdict`), always open: the verdict as a coloured badge, this PC
  part by part as ticks (memory, graphics, storage), ProtonDB's medal in its colour, anti-cheat and
  the Steam Deck rating as chips with icons. It weighs this PC against the store's requirements (a
  rough card performance table; labelled an estimate), ProtonDB, a native Linux version, anti-cheat
  (AreWeAntiCheatYet's list) and the Steam Deck rating. The requirements stay in their own card.
- **Grouping** (the library's View menu): installed first (the default; nothing is hidden, unlike a
  filter), favourites first, by store, by status, or none; each group with a heading and its count,
  folding on a click.
- **The "Native Linux" filter** (28 Dec 2026), in the library's filters and those of the Store's lists: only
  games whose store has a Linux version, not ones Proton runs well. Steam's app list tells it of the
  account's games (`common/oslist`), GOG's product pages of theirs; Epic and the direct games have none; one
  of your own counts when its program isn't a Windows one. It's kept with each copy (`entries.linux`) at
  every refresh, and `library list` and smart collections take it as `linux`. In the Store it narrows the
  games a list has, as the other filters there do.
- **Ludrift's Steam is invisible.** It always starts with `-silent` (no main window) and its own
  private D-Bus bus with a stand-in tray watcher (no tray icon, no notifications); games get the
  desktop's bus back through `ludrift-run`. Its only window is the sign-in, and Ludrift closes it
  once signed in. Its library is `PC_Games/Steam` (its own `steamapps` links there); one on another
  drive is that drive's `PC_Games/Steam`.
- **Installing Steam games with no dialog:** Ludrift drives Steam's own installer through its
  interface's debugging port, which exists only in a private network namespace (`unshare` + `pasta`,
  its own resolver forwarded by pasta, no root, no extra capability for Steam). Its install manager
  (found by method names, as Decky Loader does) gets `InstallApp`; desktop Steam would then ask where
  to install, so for Ludrift's install that one question answers "no", as Steam does on a Deck (in
  that Steam's memory only, undone after), and the library chosen in Ludrift is made Steam's default
  one first. Licenses (from Steam's app cache) are shown in Ludrift
  with Accept and Decline first: the agreement's text only, without the page's menus and scripts.
  The accepted ones are recorded once Steam is online, as Steam's own dialog does; if Steam's
  installer still comes to its license step, its window stays shut and Ludrift answers it. For a game
  with none left to accept, Steam's `LoadEula` fails with "No eula for app" (42): that's an empty
  list. How far a download is comes from
  its interface's downloads store, in bytes (`bytes_in_progress`, new each second); its percentage is
  a whole number. **Play** asks the same way about a license you haven't accepted here yet (a game moved in, a newer
  license); what you accepted is in `~/.local/share/ludrift/steam-licenses.json` until Steam has it.
  Steam's interface of December 2026 is ES modules, not webpack: Ludrift finds its install manager
  and notification store through the debugging protocol (a module's variables, via a function's
  `[[Scopes]]`) and keeps them on the page. Uninstall: Ludrift asks, then removes the game while Steam is
  closed. Checked live with Cuphead: installed (4 GB), no Steam window or tray icon appeared.
- **Playing Steam games with nothing of Steam on screen:** the hidden Steam starts in its private
  network (the ports a game opens are forwarded in, never the debugging port); its interface stops
  handling launches and Ludrift answers Steam's routine launch steps, then `RunGame`. Games keep
  Steam's private home (Steamworks needs it) and get the desktop's bus back. Checked live: Cuphead
  played, only its own window showed; Steam closed after it. LAN discovery between PCs doesn't
  reach a game inside.
- **Steam's notifications are Ludrift's.** From the moment Ludrift reaches the hidden Steam's
  interface, Steam shows none of its own (no desktop toast, nothing inside a game, no sound, not the
  overlay's "Shift+Tab" welcome): its notification store hands each one to Ludrift instead, the
  toasts Steam would show and the new entries of its notification list (Steam lists a friend's
  message but makes no toast of it while it thinks a chat or the game has your attention). Its
  notification settings still apply. Ludrift tells them in its own words (a friend's message, an
  achievement, a finished download, a cloud-sync problem, what's waiting on Steam's servers) and
  leaves out Steam's messages about itself (its updates, overlay, controllers, Deck, recordings).
  Ludrift's Steam runs only while one of its games plays or installs, so messages sent at other
  times wait in Steam until then. Each one's fate (kind and time only) goes to
  `~/.local/state/ludrift/steam-notifications.log`. Ludrift asks Steam's shared page first: during
  a game the overlay adds pages, one of which never answered, and every bridge call waited 30 s.
- **Ludrift's own notifications**, drawn by Ludrift as Steam draws its own, never through the
  desktop's notification service (so its Do Not Disturb doesn't hide them, and they look like
  Ludrift): a toast in the screen's bottom-right corner (a Wayland layer-shell surface on the
  overlay layer, above a fullscreen game; a pop-up window on X11), six seconds each, one after
  another, waiting while the pointer is on it; and the Alerts panel in the rail (a dot while
  something is unread), which keeps the last 100 in `~/.local/state/ludrift/notifications.json`.
  Clicking either brings Ludrift forward at the game's page. A friend's messages in a row are one
  notification ("Ana (3 messages)", the newest text). The notifications belong to the program, not
  its window, so they show with the window closed. ludrift-run's own messages (a GPU the driver
  refuses, low video memory) are Ludrift's notifications too. Event `notification.new`; `ludrift
  notification show` (never for AI) shows one by hand. Checked live: Steam's test notifications
  and a friend's real messages were taken; the toast showed above a fullscreen window and left
  after its time; over a running Cuphead, a click on it brought Ludrift forward at Cuphead's page;
  with no Ludrift running, a notification started it windowless and showed.
- **Ludrift lives in the tray** (StatusNotifierItem, via ksni): its icon is there whenever Ludrift
  runs, window open or not. A click brings the window (opening it when it's closed, brought
  forward with the desktop's activation token); its menu has Open Ludrift and Quit Ludrift.
  Closing the window leaves Ludrift in the tray; Quit ends it. A play session (or the terminal)
  whose notification finds no Ludrift starts `ludrift-gui --background` to show it, with its tray
  icon; that one leaves by itself once no game plays (each play session marks itself in
  `$XDG_RUNTIME_DIR/ludrift/playing`), unless its window is opened. Starting Ludrift while it runs
  brings its window back. With no tray on the desktop, closing the window quits Ludrift unless a
  game plays. Checked live: the icon registered with Plasma's tray; with the window closed
  Ludrift stayed; a click on the icon opened the window; Quit ended it and took the icon away; a
  copy started for a notification showed its icon and left after 31 s.
- **A game that looks closed but still runs is told** (`crates/ludrift-library/src/window.rs`): the tracker
  looks at the game's X11 window every 2 s and asks whether it answers (`_NET_WM_PING`, as desktops
  do). The game's page says minimised, not responding (15 s without an answer) or no window (30 s
  without one); a notice comes 15 s later when something else is in front. Nothing is known of
  Wayland windows and of games inside Gamescope. Checked on a private KWin with a real Wine window
  and with a whole play session, hung with SIGSTOP; not yet with a game that hangs by itself.
- **Questions reach you with the window closed** (or behind a game): an AI's change to allow, an
  install's license to accept. The program holds them; a toast tells, its click opens the question.
- **The Play button follows the game:** Play, Starting… (it can be called off: Steam may fetch an
  update first), Running with its time and **Stop** (asks first: unsaved progress is lost), Closing…
  while saves sync, Installing 43%. Every game starts through a small tracker (`game track`) that
  knows this whatever started it; `game playing` and `game stop` do the same from the terminal or
  AI. Steam's games stop through Steam's own Stop; others by asking their processes to close (Wine's
  too), ending them after ten seconds. One Steam game at a time; a second start says what runs.
- **A game that doesn't start says why**, in a toast and on its page, instead of nothing: the store's
  or Ludrift's own reason, else how it ended. Each game's last run is logged in
  `~/.local/state/ludrift/logs`. **Copy debug report** (`game report`): this PC, how the game starts,
  its changed settings and the log's end, without the user's name, sign-in codes or Steam id.
  Checked with Ludrift's Cuphead in an invisible session: running after 12 s, stopped 2 s after
  Stop, all closed 8 s later; a start called off; a Steam that dies while starting, told at once and
  nothing of it left behind.
- **Gamescope in Steam's private network** (23 Dec 2026): X11's folder of displays is root's, root is
  nobody inside the network, and Gamescope 3.17 then makes no display and crashes. Ludrift gives the
  network a folder of its own there, in memory, with the desktop's displays in it. Checked with
  Gamescope's headless backend (a test does it each time), alone and with a program in Steam's
  container; not yet with a real game.
- **Steam games that fail at once** are told from Steam's own log of processes: one that ends within
  20 s with an error shows "didn't start" with its exit code or signal and Gamescope's last error.
  What `ludrift-run` says when it holds a Steam game back comes the same way, once.
- **Installing games** (`game install`): through Ludrift's own Steam (its download, watched until done),
  legendary (Epic) and gogdl (GOG), into `~/Games/Ludrift/PC_Games/<Store>`.
- **Downloads** works as Steam's page does. **One download at a time**: installs, updates and repairs of
  every store and the links stand in one line (`ludrift_core::line`). The one at work is large, over its
  game's picture: network, peak and disk speed, a bar for each second of the last minute and a line for
  the disk, how much there is, the time left, **Pause**. Then **Up next** (drag to reorder, Download now,
  cancel), other work (Proton and Wine builds, Ludrift's tools, moves: these don't stand in the line),
  what failed and why, the games with an update, what's finished (with Play).
  - Pausing the one at work pauses the line, as in Steam; Resume or Download now on any of them goes on.
    A paused one that isn't at work is passed over. The game's page has Pause and Resume too, the
    rail says "Paused". In the terminal: `downloads line`, `downloads pause`, `downloads resume`,
    `downloads place`.
  - The line is kept (`state/line.json`): closing Ludrift stops what downloads, the next start goes on
    with it in the same order, and what was paused stays so.
  - An uninstall doesn't stand in the line: the download of its store gives way for the seconds it takes.
  - What has Ludrift's Steam (`Instance::busy`): a game (Steam's `reaper` runs), a download in its own
    window (its content log), or Ludrift itself (the private bus's name). A Steam that serves nobody,
    its window left open or one whose Ludrift ended, is closed before a start, install or uninstall.
  - A game whose download had damaged files is noted in `state/steam-damaged`, and Steam checks all its
    files before it counts as installed. Not yet seen with a real damaged download.
  - A download Steam pauses by itself (`stuck.rs`: damaged files, a full drive) is asked to go on, up to
    three times, then its reason is told. A Steam left running by a Ludrift that ended is closed first.
    Not yet seen with a real one: found on a game whose record outlived its files.
  - Tests: a pretend store of three games (`ludrift-library/tests/line.rs`), links against a local server
    (`ludrift-downloads/tests/engine.rs`), the page's Pause button and dragging. Not yet paused with a
    real Steam, Epic or GOG download.
- **Store comparison** (`prices compare`): a Prices card on the game page and the Store's game pages:
  the cheapest offer large, then every seller with its site's icon, cheapest first; official stores
  with a badge (and a filter for them alone); each seller's edition, region and code (a click copies
  it; the price counts it). From AllKeyShop (official stores and key resellers, in euros; Ludrift reads
  the offer list its pages carry; shared accounts left out); CheapShark when AllKeyShop has no page
  (official stores, in dollars). Kept 12 hours, the old answer when offline.
- **The Store page:** Steam's shop window. Featured games one at a time (moving on by themselves,
  not while pointed at), categories as chips, rows of top sellers, specials, most played, new
  releases and coming soon (paged, "All n"), a search, each category's games; cards with the
  capsule, price, discount and "In library". A game's page there: its art, screenshots, description
  (with pictures and clips), price, Steam Deck rating, facts, ProtonDB, every store's price, **Open
  in Steam** (its page in Ludrift's own Steam, so a purchase lands in Ludrift's account) and **Show**
  for a game you have. The games Ludrift gets straight from their makers have a row of their own and come
  first in a search; their page has **Get**, which adds the game and asks where to install it. Steam's front page comes from its public store service; it may one day want
  a key.
- **Settings and a game's settings** are tabs down the left with a search over every setting (a
  word anywhere in its name, explanation or tab), and cards of rows. A setting that needs explaining
  says why when the pointer rests on it (a styled tip that goes when the pointer leaves), and its (i)
  pins the tip open until clicked again. A game's settings (since 23 Dec 2026) are three tabs,
  Compatibility, Graphics, and Display and input, each with its settings under headings, and a
  **Changed** tab with only what differs, and a count per tab. Every setting is explained. One that
  needs another (Gamescope's, MangoHud's, the mouse's) shows under it once that one is on, a step in; a
  search for it finds the one to turn on. One only NVIDIA's or AMD's cards have carries the maker's
  logo. A list whose value can be anything (frame cap, render scale, refresh rate, vkd3d-proton's
  options) ends with Custom…, to type it. **Settings → Stores** opens the stores' own windows Ludrift hides:
  Steam's (shown, from the running hidden Steam), and Epic's and GOG's sites.
- **Libraries on other drives.** Settings → Libraries lists the main folder and the others with their
  free space and games, adds one (the desktop's folder picker; a `Ludrift` folder is made there,
  unless the folder is empty or one already) and forgets one that has no games (its files stay).
  Windows drives (NTFS, FAT) are refused, saying why. With more than one library, **Install** asks
  which one, the last used first; with one it asks nothing. All show as one library. **Move…** (its
  settings, under Files) puts a game into another one: on the same drive at once, else copied, checked and only then
  removed from the old place; stopped or failed, it stays where it was. Games on a drive that isn't
  connected show as not installed until it's back; Ludrift never makes folders where it was.
  - Steam's list of libraries follows Ludrift's whenever it starts. Saves stay on the main drive: a
    library's `compatdata` is a link to the main one's. Epic's games are told to legendary; GOG's
    are where their folder is.
  - A game moved in from another launcher on another drive makes that drive's Ludrift folder a library.
  - Checked with real games, file by file, between two drives: a Steam, a GOG and an Epic game
    installed on the second drive, moved to the first, damaged and repaired there, moved back,
    "unplugged" and plugged in again, uninstalled. Ludrift's Cuphead: a move stopped halfway left
    nothing behind; moved, it started from the second drive with its saves; moved back, unchanged.
- **Ludrift's own downloads** (`ludrift-downloads`, aria2 driven as the adl script did): a pasted link, a
  magnet link, a .torrent file (the + in Downloads, or `downloads add`), and a GOG game's **offline
  installers and extras** (its settings, under Files: the user's language and English, checked against
  GOG's checksums, into `Installers/<Game>`). Many connections, fewer for a server that refuses them or
  a slow line they don't help; goes on after a restart, a lost connection, a game. Pause, go on, try
  again, remove; `downloads watch` follows them in the terminal, `downloads change` sets one's
  connections and speed.
  - Made in a hidden folder beside its place and moved there when whole: nothing half done is taken for
    the real thing, and a taken name gets a number.
  - Settings → Downloads: folder, hours (the stores' installs keep them too), speed, connections,
    sending torrents on (off; until as much is sent as was got).
  - Proton and Wine builds download through it too.
  - Checked live: Debian's image by link and by its torrent (its published SHA-512 fits), across a
    killed and reopened Ludrift, outside the hours and while a game ran; a magnet link; sending a
    torrent on; a GOG installer and an extra. A test drives the real aria2 against a local server.
- **While a game runs** (Settings, a switch each, all on): **downloads pause** (installs, updates,
  repairs and moves wait, shown as "Paused 43%", and go on once the game is closed); the
  **performance power profile** (not on battery); **Do Not Disturb** for the desktop's other
  notifications (Ludrift's own still show; needs a desktop with notification inhibitions, like
  Plasma); Feral's **GameMode** when it's installed. `gaming show` and `gaming set` do the same.
  - The process that follows the game holds them through its connections to the message buses, so they
    end with it however it ends; no desktop setting is written. The power service goes back to a
    default rather than to a profile it restored at boot: Ludrift puts back the one there was.
  - A download gives way as if stopped and goes on from what it has, so nothing depends on a
    connection that has to last for hours. So a Steam game starts while another one installs (Steam
    is closed for it first), which was refused before.
  - Checked live: Cuphead started 8 s after a GOG install gave way to it (stopped at 254 MB, finished
    after the game) and 15 s into a Steam one; profile, notifications and GameMode held while it ran
    and let go after it.
- **A slower mouse in a game** (a game's settings → Overlay and mouse): the mouse goes to the DPI you set while a
  window of the game is in front, and back everywhere else; KDE's pointer speed makes up for it in menus.
  Ludrift does it itself (28 Dec 2026; game-mouse isn't used any more), for Razer mice through OpenRazer's
  driver. It comes back when the game ends, when the PC shuts down, and after a crash at Ludrift's next start
  (`mouse restore`).
  - Checked with a pretend mouse and KWin in the tests, KWin's own answers in a private KWin (X11 and Wayland
    windows), and this PC's Basilisk V3 set to what it was at. Not yet in a real game.
- **The graphics card per game** (a game's settings → Graphics, with two or more cards): the one
  chosen is the only one Vulkan shows the game, and the one OpenGL uses. Checked with Cuphead on both
  cards of this PC, in DXVK's own log.
- **Games outside Ludrift.** Settings → Application menu puts every installed game in the desktop's
  menu; or add one in its settings, under General. An entry starts its game through Ludrift with no window (a toast
  says "Starting…", or why it can't), has the game's cover as its icon and "Open in Ludrift" on a
  right click; on the taskbar a Proton game of Steam's shows that icon too. Entries go when a game is
  uninstalled, come back with it, and follow Ludrift when its program moves; only files with
  Ludrift's mark are touched.
  - **Links:** `ludrift://game/steam:268910` opens a game's page, `ludrift://play/steam:268910` asks
    there whether to start it: a link, which can come from any web page, never starts anything by
    itself. `scripts/install-desktop.sh` registers them.
  - Checked live with Cuphead in an invisible session: its entry valid and launched as the desktop
    does, running 8 s later; launched again while it ran, told so; links opened its page and started
    nothing.
- **Your own games** (the + above the library, "Add a game" in Ctrl+K, a file dropped on the window, or
  `ludrift-gui Setup.exe`, as a file manager's "Open with" does; `installer look`, `installer run`,
  `game add`): `ludrift-installers` reads what the file is. A program goes in as it is. An installer
  runs in the game's new prefix: Inno Setup, NSIS and Windows Installer packages by themselves
  (language, parts, license and library asked in Ludrift, "Use its own installer" for its window),
  others with their own window and a Continue button (in the dialog, in Downloads, on the game's page).
  A repack (an Inno Setup installer whose script unpacks archives beside it, told by ISDone and unarc
  among its files) runs by itself too, with `/SILENT` on a screen nobody sees (`screen.rs`: Xvfb, else
  Gamescope's headless backend; with neither, only Setup's progress window shows). Every page is
  skipped, whatever it is; languages, parts and tasks are told by name; a checkbox its script draws keeps
  its default. It's done once Setup's own log says so: what it offers after that waits for someone. Three
  minutes of doing nothing is a question nobody sees, and is told; half a minute, once Wine told of a
  crash. FreeArc's unpacker counts the free memory by taking it piece by piece; Proton (every build looked at: it
  leaves out "native views") can answer yes and no in turns for the same size, by where things are in
  memory at that start, and the count never ends: Ludrift tells it by its refusals and starts the
  installer again, up to 12 times. What an earlier install left in the prefix's list of programs goes
  first, once its uninstaller is gone (`prefix::forget_gone`). Parts that only bring Visual C++ or
  DirectX aren't shown: every prefix has them. An install is whole when what the installer's shortcuts
  start is there, and a repack's own list of files. Adding an uninstalled game again brings the same one
  back. An installer's music, and only that, can be muted (`sound.rs`, `installer.mute`: `pactl`, the streams of its
  own processes; without `pactl` there's no button), and the choice is kept. Some Proton builds play
  straight through PipeWire: the stream then names its process only through its client. (Wine's `Graphics=null`
  hangs Inno Setup under dwproton. A real repack of 87 GB installed this way on 2026-12-23: every file
  on its list was there.)
  The game goes to `PC_Games/Custom/<Game>`, or stays in its prefix when its installer has its own
  mind. What starts it is found from the shortcuts it made, its name and its files; with several,
  Ludrift asks, and the game's settings change it (General). An install that fails or is stopped leaves nothing: its
  folder goes, and its prefix when it was made for it. Uninstall deletes the folder the installer
  filled; the prefix, with its saves, stays, and Install brings the game back from the same file, unless
  the question's box took your copy out of the library. Install takes a store's copy before it. A new
  Windows folder keeps a game that lives in the old one. Its size is measured again each time it was
  played, as many update themselves; a program added as it is has none, as there may be more than the
  game beside it.
  - Checked live in scratch folders, in the real window on an invisible screen: an Inno Setup installer
    by itself, stopped halfway, damaged, and through its own window with Continue; MSI packages by
    themselves, with one program and with two; a Linux script; played, stopped, uninstalled, installed
    again. NSIS only by its files, never run; dropping a file and the file picker not tried by hand.
- **Info for games no store has a page for** (`lookup find`, `game known-as`): your own games,
  the ones from their makers and Epic's get their description, pictures, facts, requirements and links by name. (Epic
  tells Ludrift a line about some games and only the title of most: that line shows when nothing is
  found.) Steam when it has the game, also one it doesn't sell any more, which its search leaves out:
  PCGamingWiki knows its page; else the App Store and PCGamingWiki together, with Wikipedia's description when the App
  Store has none. No keys. Only the whole name counts, so a game it isn't sure of stays empty; an App
  Store page counts only when PCGamingWiki names the same maker or 500 people rated it (copycats).
  About says where the text is from. Its settings (General) look it up by another name or a Steam or App
  Store link, or not at all. "Will it run here?", scores, videos and prices use what was found.
  Answers are kept a week, "nothing found" a day.
  - Checked with real lookups in a throwaway library, off-screen: Silver Palace (added as
    "SilverPalace"), Genshin Impact, League of Legends, Minecraft, osu!; Hollow Knight and Arknights:
    Endfield through Steam; a made-up name finds nothing. Of 32 of your Epic games, 28 are found on
    Steam, Rocket League too (its page seen off-screen), Fortnite elsewhere, and three test versions and
    add-ons nowhere. Epic's not yet seen in the installed Ludrift.
- **Their official trailers** (`game trailers`) lead the media, up to 4, and play in place like a
  store's. They come from YouTube: from the game's or its makers' verified channel and the consoles'
  own, else a small game's unverified channel, else the press's copy of an "official trailer". Ones
  about the whole game come before a character's or an update's; sequels, films, regional channels and
  fans' are left out. A game found on Steam has Steam's. They join the page a moment after it opens;
  the picture you're looking at stays.
  - Checked with real searches (Silver Palace, Genshin Impact, League of Legends, Minecraft, Punishing:
    Gray Raven, Valorant, Roblox…; a made-up name finds none) and off-screen: Silver Palace's page, a
    trailer playing in it, and YouTube out of reach. Not yet seen in the installed Ludrift.
- **Several ways to start a game** (`ways`): an arrow inside Play when a game has more than one, and Ways to
  start in its settings, which picks the one Play takes and adds your own: another program (a mod's starter, a
  tool), other arguments, or both, in the same prefix and with the game's settings.
  - From the stores: Steam's launch options (the ones that fit this PC and are on the drive; Ludrift
    answers Steam's question itself), GOG's tasks (the game, its settings program, its editor).
  - Checked in an invisible session: Ludrift's Cuphead with arguments of its own, and another program in
    its place; Timberborn (installed for the test, then removed) in Steam's Safe Mode and plainly; a GOG
    game (Alone in the Dark) and its graphics setup program.
- **Windows games share what they have in common** (Settings → Compatibility says how much that saves):
  - **A prepared Windows folder per Proton build** (`Prefixes/.base`): every Visual C++ runtime since
    2005 and DirectX's extra parts with XAudio, by Microsoft's own installers (checksums verified) as
    Steam does for its games; the fonts are Proton's own. A new game outside Steam starts from a copy of
    it: on btrfs 0.1 s and 4 MB instead of 660 MB. It's made after the first install, or at the first
    start ("Preparing 45%"), in about half a minute, once per Proton prefix version. An installer
    Microsoft no longer serves leaves out only itself (that one is tried again a day later); a prefix
    made without (all of) it is made again from a whole one at a later start, with what's the user's
    and the game's kept, and GOG's setup puts in GOG's own Visual C++ and DirectX meanwhile. After a
    failure the next try waits an hour. Checked live in scratch folders: made, copied, a prefix marked
    as made without it made again with its save, ProgramData file and registry key kept.
  - **What's the same is stored once** on btrfs, XFS and bcachefs: the prefixes of Ludrift's games and
    of its Steam's, Proton and Wine builds, Linux runtimes. The file system compares the bytes itself
    before it joins two files. At most once a day, when something new came, at the lowest priority,
    never while a game runs; a game's user folder (saves) is left alone. `prefix share` does it now.
  - One download cache for all of it, winetricks included.
  - Checked on full copies of Ludrift's four Steam prefixes and two Proton builds: 4.4 GB became 2.4 GB
    in 13 s, and all 39,205 files, links, times and modes were as before. Then on Ludrift's own folders:
    1.2 GB freed in 4 s, all 152,197 entries as before.
- **GOG games get their setup** (what Galaxy does when it installs one), once, in their own prefix: GOG's
  script program or the setup the game brings (settings files, registry values), and the components it
  needs that aren't there yet (PhysX, XNA, OpenAL…). Without it, old games started and closed at once.
  Again after an update or a repair. Windows programs never add to the application menu. Checked with
  Alone in the Dark: installed, set up in the background (its settings files and registry values), then
  played; before, it closed at once. An Epic game too (Astro Duel 2): installed, its Windows folder made
  from the prepared one, started through umu with legendary's sign-in, stopped, uninstalled.
- **Looking after installed games.** Ludrift asks the stores when it starts and every six hours:
  a game with a newer version gets **Update** on its page, and the Downloads panel lists them with
  **Update all** (one game at a time). **Check and repair** (its settings, under Files) checks every
  file and downloads the damaged and missing ones. **Uninstall** works for Epic and GOG too. Any
  install, update or repair can be **stopped**; what was downloaded stays, and doing it again goes
  on from there. A game isn't started or changed while something is done to it, or changed while
  it's played. How it ended is told in a toast. Quitting Ludrift stops its downloads first.
  - Epic through legendary, judged by its result (it can fail and still end well); GOG through
    gogdl, with its records in Ludrift's own folder (left alone it shares Heroic's); Steam through
    its own "Verify integrity", out of sight. Steam's games update by themselves when they start,
    and show it ("Updating 43%") without the ten-minute limit on starting.
  - Checked with real games, file by file: a GOG game repaired, uninstalled, updated from GOG's
    older build, stopped halfway and finished; an Epic game installed, repaired, updated (from a
    pretended older version) and uninstalled; Ludrift's Cuphead repaired twice.
- Not tried end to end yet: a license accepted at Play (Steam's side was tried on a stand-in),
  "Move them in" with real games (tried with made-up ones), the folder picker of Add library. Epic games that other launchers run (EA's)
  can't be installed.
- **Clips** (`clips list`), **switched off in the window** since 25 Dec 2026 (the user's choice: dimmed like Big
  Picture until it's finished; one line in `RailItem::kind` brings it back, and its key in `keys.rs`): the Clips page shows screenshots and recordings per game, newest first,
  from Ludrift's `Clips/<Game>` folders and the screenshots taken in Ludrift's Steam (F12). A
  screenshot opens big (← →, Esc); a recording opens in the desktop's video player. Recording
  thumbnails are made with ffmpeg when it's installed. Recording itself comes later.
- **Proton and Wine** (`runtimes`): the builds Ludrift can use (its own, its Steam's, the system's
  packages); download and install GE-Proton, UMU-Proton, DW-Proton (from dawn.wine's Forgejo, which
  answers as GitHub does), Proton-CachyOS, Proton-EM, Proton-Twintail, Proton-Sarek and its async build, Proton-RTSP
  (VRChat's streams) or Wine Staging into `~/Games/Ludrift/Runtimes` (linked into Ludrift's Steam),
  remove them; a default build for Windows games. Pre-releases aren't offered. Each build notes the
  source it came from and its release (`.ludrift-source`; older ones are told by their folder's name), so
  `runtimes updates` lists each source's newer build and `runtimes update` brings it: the source's
  older builds no game names (own settings or presets: `settings builds`; its store: `game builds`) go with their prepared
  prefixes, the ones games name stay, and the default build follows. Settings → Proton and Wine:
  the default build (newest GE-Proton, or one picked), updates, the builds here with the games that
  use them; then "Get a build": each Proton source on its own row (what its builds are for, its
  site, how many are here) that folds out to its last 30 releases, each with Get, or Here and
  Remove. A source's list is asked for when it first folds out, and kept for an hour. Each source
  shows its project's own picture, on its row and on its builds (`runtimes logos`: fetched from
  its site once a month into the cache; Valve's builds show the Steam logo their Steam ships, Wine
  builds Wine's glass; a coloured tile with a short name stands in until it's here, or offline;
  `LUDRIFT_OFFLINE` asks no site, as the render tests do). Removing a
  build games name (own settings or presets) asks first, under the row clicked, what they get: the
  closest newer build of its source here, its newest (fetched first when it isn't here), or the
  default build (`runtimes replacements`, then `runtimes remove` with `games_to`; `settings
  move-build` rewrites the games); the default build follows. Valve's Proton in Ludrift's Steam can
  be removed too, through that Steam while it's idle (`steam remove-proton`). A file fetched for
  another part of Ludrift keeps its name in the download engine, so its progress reaches that part
  (the bar of a build being fetched stayed at 0 %). Wine builds are left out of games' Proton lists: umu and Steam start games with Proton
  only. `runtimes ensure` fetches the build a game names when it isn't here (a recent release, or
  an older one by its tag), one install at a time between Ludrift's processes.
- **Prefix tools:** where a game's prefix is and its size (Steam's or Ludrift's), run a program or
  winetricks inside Ludrift's prefixes, delete one; **back one up** and **restore** it (`prefix backup`,
  `backups`, `restore`: `Backups/Prefixes/<game>/<date>.tar.zst`, the newest five kept, what's there
  backed up before a restore, the backup put back is never the one that goes); **reset** one
  (`prefix reset`: made new from the prepared prefix, the old one backed up first; kept: the users'
  folders, what games added to ProgramData, and the registry keys games keep in HKEY_CURRENT_USER, such
  as Unity's saves; a reset that can't make the new one puts the old one back). Checked with the GOG test game: a save
  and a broken file; after the reset the save was there and the broken file gone; the restore brought
  the backup back.
- **The Proton picker** (a game's settings, and Settings → Proton and Wine for the default): the builds
  grouped by where they come from, with logos, a search, a "New" mark on a group with a newer build out,
  and "Get or update builds", which opens Settings there.
- **Descriptor heap** is a switch, on by default (23 Dec 2026): DirectX 12 games reach their
  textures through the card's own descriptor heaps, less work for the processor. It goes into `VKD3D_CONFIG`
  with the options picked. vkd3d-proton 3.2 has it on by itself; a few games glitch or crash with it on
  some NVIDIA drivers, and turning it off passes `no_descriptor_heap`. A profile that hides
  `vkd3d_config` hides it too.
- **Proton per game:** each game's settings start with Compatibility → "Proton / Wine": the builds
  Ludrift offers, and for a Steam game also Steam's own tools it doesn't have (every Valve Proton,
  fetched by Steam when first used), each build once (matched by name: "Proton - Experimental" is
  Steam's "Proton Experimental"). Steam games leave out plain Wine. For Steam games Ludrift writes
  Steam's name for the build to its `CompatToolMapping` before Play; other Windows games get it as
  umu's `PROTONPATH` (prefix tools too). Default: Ludrift's default build.
- **Native Linux games** (26 Dec 2026): a Steam game with a Linux version (Steam's app list says so)
  starts that one. "Proton / Wine" then reads "Native Linux" (saved as nothing, or `native`), with
  "Default Proton" (`proton`) and the builds for its Windows version. A game Valve maps to Proton in
  its own list (Hollow Knight) keeps the default build and offers Native Linux. Ludrift clears the
  game's `CompatToolMapping` for the Linux version, so Steam picks the runtime it was made for; before
  an install too (`steam.fit-version`), so the right version comes the first time. When the version on
  this PC isn't the one picked, the settings say Steam downloads the other first. The fact `native`
  hides what only Proton uses (vkd3d-proton, low latency, DLSS and FSR 4 upgrades, DirectX), nothing of
  Proton's goes into the launch, and MangoHud holds the frame cap. A Linux game that closes at once is
  offered its other version. GOG games still download for Windows; Epic has no Linux games.
- **Changed** (a game's settings, beside Undo): only what differs from Ludrift's defaults, each with
  its reset button.
- **Per-game settings** (GSet's engine), in the window's game settings panel, the terminal or AI:
  per-game presets picked by hand (see "Presets" below); **smart filtering** (settings the game
  or the PC can't use aren't shown: DLSS, FSR 4, the graphics card with only one); **undo** and a change
  log of who changed what (window, terminal, AI).
- **The window** (`ludrift-gui`): covers, list or full-page grid; a foldable library column that takes a
  share of the window (26 %; dragged by its edge and remembered), its covers filling each row;
  search, filters, sorting; the game page; windows over the page, moved by their title, resized by any edge
  and kept where they were, never covering all of Ludrift (game settings, Ludrift's settings
  with Libraries, While a game runs, Downloads, Application menu, Launchers (where each stands, sign
  out, the setup again), AI access and Compatibility); AI approvals in a dialog; Ctrl+K palette; dark or light with the
  desktop's accent colour; the Pip L logo; a **first-start setup** (Ludrift's launchers and sign-ins,
  moving games in, main folder, a system check of what needs root only); it updates itself when the library changes elsewhere; text in the short, quiet voice.
- **The game page** takes the colour at the bottom of its background picture: the page behind the cards
  is tinted with it (dark enough, or light enough, to read; the buttons keep the accent), and the
  picture fades into that colour. Scrolled past the picture, the Play bar stays at the top.
- **The window's parts** for syncing (Settings → Sync: a folder, stop, the other computers), pictures
  (Settings → Pictures: a SteamGridDB key, the kinds that come from it first, fetch now; a game's
  settings, under Pictures: SteamGridDB's choices, a file, the store's again) and the Windows folder (its
  settings, under Files: back up, put back, make it new with saves kept). The window syncs every
  five minutes.
- **The window by keyboard alone:** Tab and Shift+Tab go from control to control with a ring on the one
  in focus (Enter or Space presses it); in the games the arrows, Home and End choose one and Enter goes
  to its Play button; Escape closes what's on top (the palette, a dialog, a question, a panel); Ctrl+F
  searches (the Store's own search when it's shown), Ctrl+1 and 2 open the Library and Store, Ctrl+, Settings,
  Ctrl+J Downloads, Ctrl+K the palette (commands, pages, games and settings), F5 asks the stores for new games.
- **English only, for now** (the user's choice, 15 December): every word the window says is in
  Fluent files (`crates/ludrift-app/locales/en/*.ftl`, one file per part of the window), none in the
  code, so other languages can come later as folders beside it. A test checks that every message the
  window asks for exists. The Italian translation made earlier, the language choice and the live
  language switch were taken out (they're in the history, up to `014d6cd`).
- **Density** (Settings → Theme): comfortable, or compact (smaller covers, closer lines).
- **Panels in a window of their own:** the button beside Close puts Settings, a game's settings,
  Downloads or Alerts in a window of its own (Wayland lets the desktop place it).
- **Motion** (Settings → Theme): like the desktop (its "reduce animations" setting, through the XDG
  portal, followed as it changes), less, or full. Kept in `~/.config/ludrift/window.toml`.
- **Your library on several computers** (`sync set folder=…`): through a folder a sync program keeps
  the same on each (Syncthing, Nextcloud…). Each computer writes only its own file there
  (`Ludrift/computers/<id>.json`), so the sync program never sees two versions of one: what you said
  about games and collections, each change with its time (the newest wins), and its own play sessions
  (playtime adds up). Games' settings files follow the newest copy (`Ludrift/settings`). Never the
  database. The first sync notes what's already set: older values elsewhere give way, what only the
  others have comes in; a game one computer doesn't have yet takes what was said about it when it
  comes. Games match by any of their store copies (`steam:268910`, `gog:…`: a computer with only the
  GOG copy syncs with one that has Steam and GOG), your own games by name, in any alphabet. Notes
  written on two computers before they first synced are both kept. A deleted collection made again
  starts empty. Two changes in the same second end up the same everywhere, and a computer whose clock
  is behind still wins with its own new change. Each computer keeps its own preset in use and mouse
  in `settings.toml`; conflict copies and files that don't read stay where they are, and a settings
  file replaced is kept in `.backup` first.
  - Checked with two scratch libraries, from the terminal and in tests: statuses, notes, favourites,
    collections made, filled and deleted, an hour played on each counting as two, a settings file
    changed on either side.
- **Pictures of your own** (`art options`, `art choose`, `art unchoose`): a cover, background, logo or
  icon picked by hand (a SteamGridDB picture or a file) stays, whatever the stores or an update bring.
  With your own SteamGridDB key (`art key`, kept readable only by you), the kinds you say come from it
  first, the stores' after it (`art sources`); `art update` fetches them for every game (progress in
  Downloads), gently. Its answers are kept a day.
  The pictures to choose from can be narrowed (style, size, still or animated, language, and the adult,
  joke and flashing ones left out until asked for), sorted, paged as you scroll and seen larger. Its
  answers were read for real; the language filter, the newest first and later pages only with kept ones.
- **Other versions of a game** (`versions list`, `plan`, `switch`, `hold`, `delete`; the Versions tab of a
  game's settings): Steam's branches, with a password too, and any of its builds by its manifests; GOG's
  builds and branches; the versions an Epic game had here. The new one is built beside the game and
  changes places with it in one step, saves and added files come along, and the one before can be kept.
  A game can stay on its version, and its files can be left unchecked. A Steam that knows a newer build
  is told, while it's closed, that the one here is the newest: else it updates before every start.
  Tested offline, and planned on copies of Steam's real data (Battlefield 1 back to an older build:
  305 files, 4.1 GB of 87). Then on Steam itself with a small game (Just Ignore Them, 24 December): two
  branches, an older build by its manifest twice, back to a kept version, back to the newest (every file as
  before), saves and added files in place; held on the old build it started and stayed old. That showed two
  faults, both mended: a second older build downloaded nothing, and a game went on "running" when its Steam
  had died. **Not tried yet against GOG or Epic themselves**, nor a branch with a password.
  The past updates in the tab are SteamDB's feed (`versions updates`): numbers and days, once a day for a
  game. SteamDB has no way for programs to ask for manifests, so those are pasted from its pages.
- **A game's settings window has everything about it** (General, Pictures, Versions, Files, then its settings
  by group); the ⋯ menu keeps Settings, Open folder, the store page, the debug report and Uninstall.
- **Your Rating** is out of 100, a slider in the page's Scores (`game rate`). A library's older ratings (0 to
  10, half stars) become tens, and so do those a computer with an older Ludrift still syncs.
- **Play records can be edited** (`playtime show`, `set`, `add-session`, `change-session`, `remove-session`,
  `put-back`, `as-recorded`): the total, launches, first and last launch, and sessions. What was recorded is
  kept beside each edit; edits sync. Steam games have no sessions: Steam counts their time itself, and
  doesn't tell how often they were started.
- **One engine, many front ends.** The window serves its engine on a local socket: the terminal and an
  AI act on the same live library (AI changes need the window to approve them).
- **The terminal** (`ludrift`): every action is a command, with completion for fish, zsh and bash.
- **AI** (`ludrift mcp`): every action is an MCP tool; changes ask for approval by default.
- **Brand:** Pip L; the brand kit in `branding/kit/`; `scripts/install-desktop.sh` puts Ludrift in the
  application menu.

- **Game pages at every size** (your third review of 15 Dec 2026): one column on a small window,
  the cards and a column of facts on most, and on an ultrawide screen the media across the top
  with two columns of cards under it (no wider than 3200 pixels). The media is a mosaic: the shown
  item beside a grid of thumbnails, never taller than 400 pixels; wider windows show more
  thumbnails, not a bigger picture. A description's pictures and clips are at most 800 wide.
  On a narrow window the library's list of games gives way so the game's page keeps at least
  420 pixels; elsewhere it stays as dragged. The media's ‹ › only move: on a picture they opened
  it big too, and in the big view they closed it (fixed, with a render test that clicks them).
- **Stopping an install asks** "Stop installing …?": Stop and delete (what it downloaded is
  deleted as it stops, the game still held: `game.cancel` with `discard`), Stop and keep (Install
  goes on from there), or Don't stop. Updates, repairs and moves stop at once, as before; quitting
  Ludrift keeps what was downloaded. The question shows over a Downloads panel in a window of its
  own too. A store that can't delete it (GOG) says so in a notification.
- **What a stopped install left** shows on the game's page: "21 GB downloaded before. Install goes
  on from there.", with Show (its folder) and Delete (asked first: "Delete what was downloaded
  of …?"). Delete removes the folder and the store's own record of it, so the next install starts
  from nothing (`game.leftover`, `game.discard`). Epic: the folder legendary names, with no
  installed game in or around it, and legendary's resume file. Steam: a first download only (never
  fully installed, no depot in place, no build), deleted like an uninstall. GOG can't tell yet: a
  stopped gogdl download leaves a folder that names no game.
- **Presets, per game** (your answer of 17 Dec 2026: a preset is one game's, there's no global
  one): a preset is a named, whole set of a game's settings (its Proton, graphics, variables,
  arguments) in the game's own file (`[presets.<id>]`, the one picked in `[game] preset`). The
  game's settings show "Preset: None" on every game; its menu picks None (the game's own settings),
  one of its presets or one its profile offers (copied into the game's presets on picking, over its
  own settings so its Proton and variables come along), and has "Save these settings as a
  preset…", "Rename …" and "Delete …" (asked first). While a preset is picked, every change goes
  into it; None brings the game's own settings back as they were. `presets pick | save | rename |
  delete`; `ludrift-run --preset=` picks one for a launch. Ludrift's settings have no preset of
  their own, and sync no longer keeps one per computer.
- **Community presets are one-click setups** (your answer of 17 Dec 2026: presets spare people new
  to Linux the settings and the guides): a profile's preset may set the Proton build (`runtime`, by
  the name Ludrift shows or its release tag), variables (`env`, the same safe names as a profile's
  switches; no paths, nothing MangoHud would run or upload) and the game's arguments (`game_args`,
  no `--`). Never `run_before`, Gamescope's options or the graphics card. Picking one fetches its
  Proton build at once (shown with the other jobs); a game that names a build this PC doesn't have
  says so in its settings ("Get it now"), lists it as "(not on this PC)", and gets it before it
  starts (Steam games too); where it can't be fetched, the game starts with the default build. The
  value rule also closes MangoHud's `exec` to profiles' own switches.
- **The versions of the makers' games** (24 Dec 2026) are read from TwintailTeam's manifests on GitHub: when the
  stores are read (at the start, every 6 hours, Refresh) and when the game starts, at most once an hour. The
  answer is kept in Ludrift's cache (`twintail/`). Offline the last answer counts, and a start waits 5 seconds
  for GitHub at most.
- **HoYoverse's games are Ludrift's own work** (24 Dec 2026): Genshin Impact, Star Rail, Zenless, Honkai
  Impact 3rd and Petit Planet are installed, updated, repaired, moved and uninstalled in the one line of
  downloads. `direct.games` lists them, `direct.add` puts one in the library (the Store page's row "Direct from
  the makers", its search and Get do both; "Add a game" points there first); from there it's a game like any
  other. Voices: `game.voices`, `game.choose-voices` (asked with Install, later under Files). A version before its release:
  `game.next-version`, `game.ahead`, a kind of work of its own that leaves the game free to play. `game.info`
  tells for each copy whether Ludrift looks after it (`cared_for`). A game whose update waits doesn't start:
  these only play their newest version. How the downloads work: `crates/ludrift-sophon`.
- **Without Twintail Launcher** (24 Dec 2026): Ludrift no longer has one. The games its own Twintail installed are
  taken over once, at the first start, from that Twintail's list, which is only read. The ones that aren't
  HoYoverse's start, but aren't updated or repaired yet; one that needs another program (Endfield) says so.
  Mods and the FPS unlocker are gone until step 4 of `docs/direct-games.md`. The old `Launchers/Twintail` stays on
  the drive.
- **Both game pages** show what players and critics think (every score out of 100), how many
  play it, videos (the library page starts on Trailers, the Store's on Before you buy) and the
  game's DLC: owned first, then what's still to get with its price, discount or date; owned from
  Ludrift's own Steam (its licence file, read only), Epic's and GOG's own lists.
- **YouTube videos play inside Ludrift**, with sound and controls, over the window: Ludrift's own
  yt-dlp (from its releases, kept current, nothing installed system-wide) says what to play;
  Ludrift's player plays it up to 1080p. "Open on YouTube" stays a click away.
- **Reviews**: what players say overall (all time, last 30 days), filters in groups, each review
  in its own block (long ones open in place), two columns when the card is wide. Changing a
  filter on a Store page now reloads that page's reviews (it reloaded the library's).
- **A Store game's page** (your review of 15 Dec 2026): drawn by the library page's own parts
  (banner with the logo where Steam places it, media with trailers, description, requirements,
  reviews, news, "Will it run here?"), with a buy bar (Buy on Steam, or the library's copy) and what
  helps decide: every store's price, the price history (cheapest official store and cheapest key
  shop over time, lowest ever; from AllKeyShop, else CheapShark), Steam's players' score (all time
  and the last 30 days) and Metacritic's critics and users, players now, today's peak, the record
  and the monthly or daily average (Steam, SteamCharts), and YouTube videos by kind (before you buy
  first, then trailers, gameplay, reviews; a click opens the browser). OpenCritic and HowLongToBeat
  aren't there: OpenCritic needs a paid key, and HowLongToBeat blocks programs.
- **ProtonDB reports** in a window: the game's medal, then each player's report (medal, Proton build,
  launch options to copy, what was changed, what went wrong, their words, their hardware), by device
  or with launch options only, 40 more at a time. Opened from the Proton chip and from a game's
  Compatibility settings ("Doesn't run right? See how other players run it").
- **One click to a setting**: a message that asks for something (a SteamGridDB key, a sign-in, the
  launcher setup, a Proton build) comes with a button that opens Settings there, scrolled to it and
  lit for a moment: in dialogs, a game that didn't start, the Play bar's note, Alerts.
- **Players' reviews read again**: Steam retired the address Ludrift used (it now sends everyone to
  its front page); Ludrift uses Steam's review service instead.
- **Ludrift's Steam leaves no crash reporter behind**: a crash of its web part left
  `steamerrorreporter` waiting for ever (Discord showed it as a game being played); Ludrift now ends
  its own Steam's reporters when it stops it and before it starts it.

## Checks

1038 tests pass (28 Dec 2026), clippy and rustfmt are clean. Render tests draw the window headless and check pixels
(dark and light, the AI dialog, dragging a panel and the column with real mouse events, keys); video
tests play clips made on the spot, always silent; `scripts/bench.sh` opens the real window under a
private KWin and runs commands against its socket. With the graphics card busy, the tests also
pass in software: `VK_DRIVER_FILES` set to Chromium's `vk_swiftshader_icd.json`, and
`GST_PLUGIN_FEATURE_RANK` turning off the card's video decoders. The window now needs GStreamer (and its
development files to build) and the system's dav1d.

## Waiting on your answers (docs/QUESTIONS.md)

- an IsThereAnyDeal key (7)
- the DPI of other makers' mice (9)

## Next

Two things SPEC.md section 21 asks of version 1 aren't in yet:

- **Packages:** AppImage, AUR, .deb and .rpm (today: `packaging/linux/ludrift.desktop` and
  `scripts/install-desktop.sh`, run from the source folder).
- **Sign-ins in the system keyring** (KWallet, GNOME Keyring; an encrypted file without one): today
  they're files only the user can read.

Also: deleting a stopped GOG download, IsThereAnyDeal as a third price source (question 7), moving
games in from a Twintail Launcher of your own.

Community profiles reach everyone (17 Dec 2026): the secret `LUDRIFT_PROFILES_KEY` is set on
`elpideus/ludrift-profiles`, its checks signed the bundle, and Ludrift took its 12 profiles in after
checking the signature.
