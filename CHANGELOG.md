# Changelog

Each release's section is its notes on GitHub and in Ludrift's update notice.

## 0.7.0 - 2026-12-28

- **Show only the games with a Linux version.** "Native Linux" is in the library's filters and in those of the
  Store's lists. It leaves out games that only run well through Proton. A GOG game with a Linux version counts,
  though Ludrift still installs its Windows one.

## 0.6.2 - 2026-12-28

- **A slower mouse in a game works, and Ludrift does it by itself.** The DPI switch needed another program, never
  found it for Steam games, and didn't look at the DPI you set. Now the mouse goes to that DPI while the game is in
  front, in any game started from Ludrift, and back everywhere else, after a crash too. It takes a Razer mouse and
  OpenRazer's driver; a game's settings say when there is none.
- A Steam game's own script, written as `~/…`, is looked for in your home folder.

## 0.6.1 - 2026-12-27

- **A Steam game another device still holds no longer hangs at the start.** Ludrift names the device and doesn't
  start it; press Play again to play anyway. The same for saves that differ from Steam Cloud, or a failed sync.

## 0.6.0 - 2026-12-26

- **Steam games with a Linux version run it**, without Proton. A game's settings say "Native Linux" under Proton /
  Wine; pick "Default Proton" or a build there to run its Windows version instead. Games Valve itself runs through
  Proton still do, with Native Linux to pick.
- A game you've been playing through the default Proton changes over at its next start: Steam downloads the Linux
  version first. Saves may not carry over between the two; "Default Proton" keeps the Windows version.
- **A Linux game's settings leave out what only Proton uses**, and its frame cap works with MangoHud on.

## 0.5.0 - 2026-12-25

- **Redeem a code.** A Steam code gets you its game without leaving Ludrift; GOG's and Epic Games' open their own
  page with the code filled in. It's on the Store page, in the library's right-click menu and in Ctrl+K.
- **A reload button in the library** (F5 too) asks every store for new games, and says what came or which store
  couldn't be asked.
- **"Latest" for every Proton source**, for a game and as the default: it always means that source's newest build.
- **Proton updates by itself, if you want.** Each source has an Auto-update switch; picking a Latest turns it on.
  Ludrift gets new builds while no game runs, then removes the older ones, except those a game or the default is set
  to by name.
  It checks the free space first, and leaves a build that can't be installed alone for a day.
- **Removing a Proton build is safer.** Removing the default says which build its games will use instead, one a game
  is running on stays, and Update removes only older builds Ludrift got itself.
- **The Proton and Wine page** shows each build's size and the games that use it. "Add a game" picks Proton from the
  same list as a game's settings.
- **Choose where logos sit:** as the game's maker placed them, bottom left or centre, for all games or for one. With
  Centre, a switch shows the game's name at the bottom left.
- **Missing pictures are found elsewhere.** A cover, background, logo or icon the store doesn't have comes from Steam,
  or from SteamGridDB with your key. This can be turned off in Settings.
- **Any picture of a game can be cleared**, and brought back.
- **Advice that fits your PC** in a game's settings, such as a frame cap just under your screen's rate when it has
  G-Sync or FreeSync, or keeping VSync off in the game when Ludrift has it on. One click makes the change, and × hides
  the line.
- **Every setting says what it does**, when to use it and what it costs, and choices say what they mean. The searches
  in Settings and in a game's settings know words like "tearing" and "input lag".
- **The frame cap and fast VSync work again** with current Proton builds, and VSync now reaches DirectX 9 games.
- **Options you gave a game stay.** DXVK, vkd3d-proton and MangoHud options in a game's launch options are kept beside
  Ludrift's, and win over them.
- **With several screens**, Ludrift goes by the desktop's primary one.
- **A Proton from your system's packages stays picked** when the package is updated. When the default Proton isn't on
  this PC any more, the Proton and Wine page says so, and which one games use instead.
- **Right-click a game anywhere** to play it, change its status or rating, open its files and links, or uninstall it.
  Pictures, trailers, news, reviews, DLC, versions, play sessions, backups, downloads, alerts, prices, settings,
  libraries, stores and Proton builds have menus too.
- **Everything reads at a glance.** The library says in words what each game is doing: running, not responding,
  updating or waiting. The same chips, buttons and menus everywhere, with brighter text where it matters, and red
  buttons that are readable in the light theme. A library with too little room for a game says so.
- **A dialog keeps the Tab key to itself,** and clips behind it pause.
- **The Play bar stays in view** as you scroll down a game's page, and the time played stands out. "Will it run here?"
  shows what this PC has beside what the game needs, and says why when a game won't work.
- **Long lists can be searched and narrowed:** DLC (also sorted by name, price or release date), versions, ProtonDB
  reports, play sessions by month, and the programs found when you add a game.
- **Your own ways to start a game can be edited**, and single backups deleted.
- **"Add a game" says what happens next** at each step, and when a game is already in your library.
- **The library filters** by store, status, rating, collection and more, and sorts by date added, rating and size,
  either way. New games and available updates are marked in every layout.
- **Better searches.** The library's ignores accents and punctuation and knows initials such as "gta". The Store's
  finds and sorts names the same way ("Pokemon" finds "Pokémon"), as you type. Ctrl+K also goes to pages and settings.
- **The Store sorts and filters** a row, a category or search results. Price lists show the cheapest official store
  beside a cheaper key shop.
- **Downloads and Alerts say more.** Each state says what it means, a waiting download why it waits and a failed one
  what to try. The side bar shows "Waiting", "Paused" and how many alerts are new. Alerts are grouped by day and can be
  narrowed.
- **An open menu stays where it is** when the list under it changes.
- **Signing out of Epic Games or GOG asks first.**
- **Clips is switched off** until it's built, like Big Picture.
- **HoYoverse's games come straight from HoYoverse.** Ludrift installs, updates, checks and repairs, moves and
  uninstalls Genshin Impact, Honkai: Star Rail, Zenless Zone Zero, Honkai Impact 3rd and Petit Planet itself, in the
  same line of downloads as every other game.
- **They're in the Store:** a row of their own, "Direct from the makers", and in its search. Get adds a game and asks
  where to install it. "Add a game" points there first.
- **Twintail Launcher is gone.** The games Ludrift's Twintail installed stay where they are, with their prefix, voices,
  settings and playtime; Ludrift takes them over at its first start. The ones that aren't HoYoverse's start, but
  Ludrift can't update or repair them yet. Mods and the FPS unlocker aren't there for now. Ludrift no longer uses its
  `Launchers/Twintail` folder and doesn't delete it: games and prefixes may be in it.
- **Updates take the smaller way.** Each file comes as a patch or in pieces, whichever is less. The game's files
  change only once everything is downloaded and checked, unless the drive is too full for that.
- **Voices you choose.** Before one of these games is installed, and later under Files in its settings.
- **The next version early.** When HoYoverse offers one before its release, the game's page does too. You can play
  meanwhile.
- **These games start with what each one needs:** its Proton options, its DirectX choice, its fonts and Windows
  components.
- **A game can come with its own default Proton build.** Honkai Impact 3rd starts with the Proton-Twintail build it
  needs, Honkai: Star Rail with DW-Proton, which has its own way past the signature check and leaves the game's files
  alone. The build you pick yourself still comes first.
- **Proton-Twintail** is in the list of builds to get.
- **A Proton update keeps the older build a game needs.**

## 0.4.1 - 2026-12-24

- **Genshin Impact starts.** Started directly, it closed after a few seconds: it only runs when Proton's own
  `steam.exe` starts it. Ludrift starts all Twintail games that way now, as Twintail does.
- **A game's settings reach it when you have it in several stores.** The window could change the settings of a
  copy that isn't installed, and the game started without them. It shows the ones of the copy Play starts.
- **Updates of Twintail's games show.** Ludrift looks for a newer version of Genshin Impact and the others itself,
  without Twintail being opened first. Update opens Twintail's window, where the update is done.
- **An outdated Twintail game no longer starts.** Play opens Twintail's window for the update, unless you turned
  that game's updates off there.
- **Twintail closes after the games it starts.** A game with mods, the FPS unlocker or Twintail's patch no longer
  shows as running after you close it.

## 0.4.0 - 2026-12-24

- **One download at a time.** Games from every store and links wait in one line. Drag to change the order,
  or press Download now.
- **Every download can be paused**, in Downloads and on the game's page. Pausing the one that downloads
  pauses the others too. It goes on from where it was.
- **A new Downloads page.** What downloads is shown large, over its game's picture, with the network and disk
  speed and a graph of the last minute. What's finished has a Play button.
- **Downloads go on when Ludrift opens again**, in the same order. What was paused stays paused.
- The "At the same time" setting is gone: it's always one.
- **An uninstall no longer waits for a download.** The download gives way for a moment, then goes on.
- **A Steam download that Steam paused goes on.** When it found damaged files, Ludrift showed the game as
  installed and waited for ever. It has Steam repair them now, and says what's wrong when that fails.
- **All files are checked after a damaged Steam download**, before the game counts as installed. Some damaged
  files looked whole, and the game closed right after its start.
- **Steam's own window no longer keeps games from starting.** Closed, that Steam stayed in the background, and
  Play said it was busy. Ludrift closes it now, unless a game runs in it or it's downloading one: then it
  says which.
- **A game that looks closed but still runs is told.** Some hang while they close: the window goes, the game
  stays, and Ludrift only said "Running". Its page now says when a running game is minimised, isn't
  responding or has no window, and a notice comes when it hangs unseen. Stop ends it.
- **Deleting what a stopped Steam install downloaded deletes all of it.** Steam's record of it stayed, and the
  next install of that game failed at the end.
- **Install takes a game from its store** when you also added it with your own installer.
- **Uninstalling your own game can remove it from the library too**, with a box to tick.
- **Steam games with no license to accept install again.** Ludrift took Steam's "no license" for a failure.
  One you accepted before isn't asked again either.
- **A Steam download shows its real speed.** It jumped by whole percents: a big game's speed was at nothing
  most of the time, then far too high.
- **Repacks no longer stop at 0 %.** With Proton, their unpacker can crash at the start, by chance. Ludrift
  notices within seconds and starts it again by itself.
- **An installer that crashed or stopped going on is told**, also while its music plays.
- **Mute works with every Proton build.** With some, an installer's music played on.
- **A game you uninstalled isn't taken for installed** by its installer any more.
- **Stopping your own installer asks nothing**, also for a game you have in a store.
- **Other versions of a game**, in its settings under Versions: a beta or another branch, a build it had before,
  or on Steam any build by its number from SteamDB, with the game's past updates listed by date. GOG's older
  builds too. Your saves and added files stay, and the version you leave can be kept.
- **A game can stay on its version.** Nothing updates it then, and it still starts. Another switch leaves its
  files unchecked, for files you changed yourself.
- **A game's settings hold everything about it**: how it starts, its pictures, versions, folder, Windows folder,
  backups, status, notes and collections. The ⋯ menu keeps what's needed quickly.
- **Play time can be edited**: the total, the times launched, the first and last launch, and each session. What
  was recorded is kept, so an edit can be undone.
- **You can rate a game**: Your Rating, out of 100, a slider in its Scores. In the terminal, `game rate` takes
  0 to 100 now, no longer 0 to 10; what you rated with it is carried over.
- **A game's pictures can be filtered** by style, size, language, still or animated; sorted; and seen larger.
- **The other ways to start a game are inside the Play button**, behind its arrow.
- **The games' sidebar opens again** after it was folded.
- **"Will it run here?" counts the free space of every library**, not just the first one's drive.
- **Pages fill in softly.** Shapes stand where pictures and text will be, then fade into them, and pictures load
  as they come into view.
- **Long texts end in "…"** and show whole when pointed at. A game's folder opens with a click, and the pointer
  is a hand on everything that can be clicked.
- **A game ends in Ludrift when its Steam crashed.** It could show as running for many minutes more.

## 0.3.2 - 2026-12-23

- **Repacks install by themselves.** Ludrift shows the languages and parts each one offers, then
  installs it with nothing on screen and shows how far it is. "Use its own installer" still opens its
  window. The programs it offers at the end (a check of the files, a website) aren't started.
- **An installer's music can be muted**, in its window and in Downloads. The next ones stay muted.
- **A game counts as installed only when it's there.** An installer that stops early is told, with its
  error, and what it left is deleted.
- **What starts a game is what its installer says**, never the tools that come with it.
- **A game you uninstalled can be added again** under its name. It keeps its playtime and settings.

## 0.3.1 - 2026-12-23

- **Uninstall and Remove can delete a game's Windows folder too**, with the saves in it: a checkbox, off,
  tells how much it takes. One that another game uses always stays.
- **An installer's parts show in one language**, the one picked. Those with a list for each language showed
  all of them at once.
- **An installer's parts are ticked as it has them**, and just what's ticked is installed. Some showed as off,
  and were installed all the same.

## 0.3.0 - 2026-12-23

- **Settings, a game's settings, Downloads, Alerts and Stats open in a window in the middle of Ludrift.**
  Move it by its title, resize it by any edge, make it large with its button: it comes back where it was
  and as big as it was. It never covers all of Ludrift.
- **Downloads shows what's happening**: the speed now and the fastest, a graph of the last minute, the
  time left, what waits, what has an update and what's finished. The rail shows the speed too.
- **A new Proton picker**: builds grouped by where they come from, with their logos and a search. A mark
  shows where a newer build is out, and a button goes to Settings, where builds are fetched and updated.
- **A game's settings are three tabs**: Compatibility, Graphics, Display and input. Every setting is
  explained. One that needs another shows once that one is on.
- **Descriptor heap is a switch of its own**, on. vkd3d-proton's other options are in a list, and any
  other can be typed; a frame cap, render scale and refresh rate too.
- **FSR 4 upgrade** for AMD cards. A setting for one maker's cards has its logo: NVIDIA's green, AMD's
  red. The check before a game starts works with any card.
- **Steam games start with Gamescope on.** It crashed before the game: it couldn't make its display
  inside the private network Ludrift's Steam runs in.
- **A Steam game that crashes as it starts says so**, with its exit code and Gamescope's last error. It
  looked like a game you had closed.

## 0.2.6 - 2026-12-23

- **Play asks about a game's license** when you haven't accepted it in Ludrift yet: a game moved in from
  another Steam, or one whose license is new. Such games didn't start before ("asks to accept a license").
- **Moving games in uses the library you have on that drive.** It made a second Ludrift folder there
  before. Games Ludrift already has are left out.
- **Moves are instant on a drive mounted in two places**, between your libraries too: nothing is copied.

## 0.2.5 - 2026-12-23

- **Epic games get their info**: description, pictures, trailers, requirements, reviews and news, found
  by name on Steam, else on the App Store, PCGamingWiki and Wikipedia. Epic itself tells Ludrift little
  more than the title. ⋯ → Game info… sets another name or a link, or turns it off.
- **Games Steam no longer sells are found too**, such as Rocket League.

## 0.2.4 - 2026-12-23

- **Games installed from their own installer keep the right size**: Ludrift measures them again each
  time you stop playing, as many update themselves.

## 0.2.3 - 2026-12-22

- **Games you add yourself show their official trailers** in Media, first, and play them there. From
  YouTube: the game's or its makers' own channel. Twintail's games too.

## 0.2.2 - 2026-12-22

- **Games you add yourself get their info**: description, pictures, requirements and links, found by
  name on Steam, the App Store, PCGamingWiki and Wikipedia. Twintail's games too. ⋯ → Game info… sets
  another name or a link, or turns it off.
- **"No anti-cheat known"** replaces "No anti-cheat": it only means AreWeAntiCheatYet lists none.
- **DLSS and XeSS are found in more games**: Unreal games that keep them deep in their plugins, and
  games installed inside a launcher's folder, no longer show those settings as unavailable.

## 0.2.0 - 2026-12-22

- **Add your own games** with the + above the library, or by dropping a file on the window: a program,
  or a Windows installer. Ludrift makes the game's prefix, installs it and finds what starts it. Most
  installers run without their window, their choices asked in Ludrift; the others open their own.
- **The library column keeps its share of the window**: a bigger window shows more covers per row.
  Dragged to another width, it stays that way.

## 0.1.0 - 2026-12-17

The first release.

- **One library** for Steam, Epic Games, GOG and games you add yourself, through Ludrift's own
  launchers (its own hidden Steam, legendary and gogdl), kept apart from any you already have.
- **Installs, updates, repairs and moves** in one Downloads panel, with live progress; Steam's
  installs need no Steam window, licenses included.
- **Game pages**: the store's description, media, news, scores, ProtonDB and "Will it run here?".
- **Per-game settings** that reach every game Ludrift starts: Proton builds, Gamescope, upscaling,
  MangoHud, environment and launch options; presets and signed community profiles.
- **Playing**: Steam's overlay kept, nothing else of Steam on screen; Ludrift's own notifications
  over games; playtime, statuses, notes and collections.
- **Everywhere**: every feature is also a `ludrift` terminal command and an MCP tool for AI
  assistants (changes wait for your approval).
- **Updates**: Ludrift installed from a release updates itself (Settings → About → Updates).
