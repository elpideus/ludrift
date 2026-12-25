# Ludrift's Settings panel: its sections, rows, buttons and tooltips.
prefs-panel-title = Settings
prefs-panel-close = Close
prefs-panel-not-saved = not saved: { $error }

## Libraries
prefs-panel-libraries = Libraries
prefs-panel-no-games = no games
prefs-panel-games =
    { $count ->
        [one] 1 game
       *[other] { $count } games
    }
prefs-panel-library-free = { $size } free · { $games }
prefs-panel-library-away = Its drive isn't connected.
prefs-panel-library-away-advice = Connect the drive to play the games on it.
prefs-panel-library-main = Main · { $detail }
prefs-panel-library-kept = Move or uninstall its games first
prefs-panel-library-remove = Remove from Ludrift (the folder stays)
prefs-panel-add-library = Add library…
prefs-panel-add-library-tip = A folder for games, on another drive
prefs-panel-add-library-prompt = Add library
prefs-panel-picker-failed = The folder picker didn't open: { $error }
prefs-panel-library-remove-item = Remove from Ludrift…
prefs-panel-remove-library-title = Remove this library?
prefs-panel-remove-library-text = { $folder } leaves Ludrift. The folder and what's in it stay.
prefs-panel-library-remove-yes = Remove
prefs-panel-cancel = Cancel
prefs-panel-libraries-help =
    The folders games install into.
    The main one also holds Ludrift's launchers, runtimes and Windows folders; others hold games only.
    Add one for another drive. It needs a Linux file system: not NTFS or FAT.

## Right-click menus
prefs-panel-reset = Reset to default
prefs-panel-copy-name = Copy name
prefs-panel-copy-version = Copy version

## While a game runs
prefs-panel-while-playing = While a game runs
prefs-panel-pause-downloads = Pause downloads
prefs-panel-pause-downloads-what =
    Downloads, installs, updates and moves wait until the game closes.
    They don't slow the game or its connection. Off: they go on while you play.
prefs-panel-performance = Performance power profile
prefs-panel-performance-what =
    Switches to the performance power profile while a game runs, then back.
    Helps games the processor holds back.
    More power, heat and noise. Not used on battery.
prefs-panel-performance-battery = On battery now: games don't switch the profile.
prefs-panel-performance-why-not = No performance profile here. It needs power-profiles-daemon.
prefs-panel-quiet = Do Not Disturb
prefs-panel-quiet-what =
    Turns on Do Not Disturb while a game runs.
    Other programs' notifications don't pop up over the game. Ludrift's still show.
prefs-panel-quiet-why-not = This desktop can't be kept quiet by a program.
prefs-panel-gamemode-what =
    Asks Feral's GameMode to favour the game while it runs.
    Helps when other programs want the processor.
    Needs GameMode installed.
prefs-panel-gamemode-why-not = Not installed. Your system's package is gamemode.
prefs-panel-while-playing-help =
    What Ludrift does while a game runs, and undoes after it.
    A change counts from the next game started.

## Downloads
prefs-panel-downloads = Downloads

## Application menu
prefs-panel-application-menu = Application menu
prefs-panel-application-menu-help =
    Your desktop's menu of programs.
    Games in it start through Ludrift, with their settings.
prefs-panel-menu-every = Every installed game
prefs-panel-menu-every-on = Your desktop's menu starts them too.
prefs-panel-menu-none = Or add a game in its settings, under General.
prefs-panel-menu-added =
    { $count ->
        [one] 1 game added in its settings.
       *[other] { $count } games added in their settings.
    }

## Launchers
prefs-panel-launchers = Launchers
prefs-panel-not-installed = Not installed.
prefs-panel-installed-signed-out = Installed. Not signed in.
prefs-panel-signed-in = Signed in.
prefs-panel-signed-out = Not signed in.
prefs-panel-sign-in = Sign in
prefs-panel-signing-in = Signing in…
prefs-panel-sign-out = Sign out
prefs-panel-signing-out = Signing out…
prefs-panel-set-up-launchers = Set up launchers…
prefs-panel-set-up-launchers-tip = Install, sign in, move games in
prefs-panel-launchers-help =
    The stores' accounts and programs.
    Ludrift keeps its own Steam, legendary and gogdl, apart from any launchers you have.

## AI assistants
prefs-panel-ai = AI assistants
prefs-panel-ai-off = Off
prefs-panel-ai-off-meaning = No access.
prefs-panel-ai-help =
    What AI programs, such as Claude, may do with Ludrift.
    They connect through MCP, with the command: ludrift mcp
    Logins, payments, and deleting games or their Windows folders are never offered.
prefs-panel-ai-read-only = Read only
prefs-panel-ai-read-only-meaning = Can look. Can't change anything.
prefs-panel-ai-ask = Ask
prefs-panel-ai-ask-meaning = Can look. Each change asks you first, in Ludrift's window.
prefs-panel-ai-allow = Allow
prefs-panel-ai-allow-meaning = Can look and change without asking. Until Ludrift closes.
prefs-panel-ai-allow-advice = Changes happen without asking until Ludrift closes. Then your earlier level returns.
prefs-panel-ai-offered =
    { $count ->
        [one] 1 action offered to AI. Connect with: ludrift mcp
       *[other] { $count } actions offered to AI. Connect with: ludrift mcp
    }

## Compatibility
prefs-panel-compatibility = Compatibility
prefs-panel-source-steam = Ludrift's Steam
prefs-panel-source-steam-system = Steam (system)
prefs-panel-source-system = System
prefs-panel-remove = Remove
prefs-panel-installing = Installing { $name }: { $percent }%
prefs-panel-shared = Shared files
prefs-panel-shared-what = What Windows games have in common is stored once.
prefs-panel-shared-saved = { $size } saved

## Theme
prefs-panel-theme = Theme
prefs-panel-mode = Colours
prefs-panel-mode-dark = Dark, from the desktop.
prefs-panel-mode-light = Light, from the desktop.
prefs-panel-mode-help =
    Dark or light, and the accent colour, as your desktop sets them.
    Change them in the desktop's settings.
prefs-panel-motion = Motion
prefs-panel-like-desktop = Like the desktop
prefs-panel-like-desktop-tip = Follows the desktop's reduce-motion setting
prefs-panel-motion-less = Less
prefs-panel-motion-less-tip = Things appear at once
prefs-panel-motion-full = Full
prefs-panel-motion-full-tip = Always animates

## About
prefs-panel-about = About
prefs-panel-version = Version
prefs-panel-preferences = Preferences file
prefs-panel-version-help =
    The version of Ludrift that runs.
    Give it when you report a problem.
prefs-panel-preferences-help =
    The file Ludrift keeps its own choices in.
    Each game's settings are kept apart.
prefs-panel-density = Density
prefs-panel-comfortable = Comfortable
prefs-panel-comfortable-tip = Larger covers, more room
prefs-panel-compact = Compact
prefs-panel-compact-tip = Smaller covers and lines, more on screen
prefs-panel-pop-out = In a window of its own
prefs-panel-window-title = Ludrift settings

## Tabs and search
prefs-tab-library = Library
prefs-tab-downloads = Downloads
prefs-tab-playing = Playing
prefs-tab-stores = Stores
prefs-tab-compatibility = Proton and Wine
prefs-tab-sync = Sync
prefs-tab-profiles = Game profiles
prefs-tab-appearance = Appearance
prefs-tab-ai = AI assistants
prefs-tab-about = About
prefs-search = Find a setting
prefs-search-clear = Clear search
prefs-search-open-tab = Open { $tab }
prefs-search-game = { $name } is in each game's settings.
prefs-search-game-also = { $name } is also in each game's settings.
prefs-search-game-open = Open { $game }'s settings
prefs-search-language = Ludrift is in English only.
prefs-search-proxy = Ludrift has no proxy setting.

## The tabs' right-click menu
prefs-tab-menu-open = Open
prefs-tab-menu-window = Open in a window of its own
prefs-tab-menu-close = Close Settings

## A game's settings that the search sends to: one a line, its name, then other words for it
prefs-game-graphics =
    VSync | v-sync vertical sync tearing
    Frame cap | fps limit frame rate
    Low latency | reflex anti-lag input lag
    DirectX | graphics api vulkan dx11 dx12
    Graphics card | gpu nvidia amd intel
    DLSS | upscaling preset
    FSR 4 | upscaling
prefs-game-display =
    Resolution | game 4k 1440p 1080p
    Gamescope | compositor
    Render scale | upscaling
    Upscaler | upscaling fsr nis
    Refresh rate | hertz
    Adaptive sync | vrr g-sync freesync gsync
    Fullscreen | full screen windowed borderless
    MangoHud | overlay fps counter
    OBS game capture | recording streaming
    Mouse | pointer cursor
prefs-game-compat =
    Proton / Wine | proton wine
    Environment | environment variables env
    Arguments | game arguments args launch options command line
    Run before | script command pre-launch
prefs-no-match = No setting matches “{ $query }”.
# Extra words a search finds each group by (never shown).
prefs-find-libraries = folders drives disks space free storage add remove location path directory install where
prefs-find-menu = desktop shortcuts launcher start menu applications entries icons
prefs-find-pictures = art covers images steamgriddb backgrounds logos icons api key
prefs-find-downloads = speed limit bandwidth hours schedule night torrents seed seeding upload connections aria2 folder network internet
prefs-find-playing = game mode gamemode power performance battery laptop notifications do not disturb quiet focus pause
prefs-find-stores = launchers accounts sign in log in login logout sign out steam epic gog legendary gogdl window show
prefs-find-compatibility = runtimes compatibility layers proton wine ge-proton builds versions prefixes
prefs-find-sync = sync syncthing nextcloud dropbox cloud other computers laptop backup saves notes playtime
prefs-find-profiles = community profiles suggestions updates share github
prefs-find-appearance = theme dark light mode colours colors accent motion animations reduce density compact size covers
prefs-find-ai = ai assistants mcp access permissions claude agents approve
prefs-find-about = version preferences file config settings report

## Explanations (tips and the (i))
prefs-panel-menu-every-help =
    Puts every installed game in your desktop's application menu.
    Use it to start games without opening Ludrift's window.
    Off: only the games you add in their settings, under General.
prefs-panel-motion-help =
    How much the window animates.
    Like the desktop: as its reduce-motion setting says.
    Less: things appear at once. Full: always moving.
prefs-panel-density-help =
    How close together things are.
    Comfortable: larger covers and more room.
    Compact: smaller covers and lines, more games on screen.
prefs-panel-steam-help =
    Ludrift's own Steam, kept out of sight.
    Its games start through it. Open shows its window: store, settings, downloads.
prefs-panel-epic-help =
    Your Epic Games account.
    Its games download through legendary, which has no window of its own.
    The site button opens Epic's, for the account itself.
prefs-panel-gog-help =
    Your GOG account.
    Its games download through gogdl, which has no window of its own.
    The site button opens GOG's, for the account itself.
prefs-panel-open = Open
prefs-panel-open-steam-tip = Show Ludrift's Steam window
prefs-panel-open-site = Open the store's site
prefs-panel-copy-path = Copy the path
prefs-panel-updates = Updates
prefs-panel-updates-label = Ludrift
prefs-panel-updates-about =
    Ludrift's own updates.
    Looked for on GitHub a few minutes after it starts, then every six hours.
    One built from source updates with its source.
prefs-panel-updates-restart-tip = Installs in progress stop; what's downloaded stays
prefs-panel-updates-up-to-date = Up to date. Checked { $when }.
prefs-panel-updates-not-checked = Not checked yet.
prefs-panel-updates-checking = Checking…
prefs-panel-updates-installing = Installing Ludrift { $version }…
prefs-panel-updates-out = Ludrift { $version } is out.
prefs-panel-updates-ready = Ludrift { $version } is installed. It starts when Ludrift restarts.
prefs-panel-updates-error = Can't check: { $error }
prefs-panel-updates-check = Check now
prefs-panel-updates-install = Install
prefs-panel-updates-restart = Restart
prefs-panel-updates-notes = What's new
prefs-panel-updates-automatic = Automatic
prefs-panel-updates-automatic-meaning = New versions install by themselves. Ludrift restarts into one once its window is closed and nothing is going on.
prefs-panel-updates-notify = Tell me
prefs-panel-updates-notify-meaning = Ludrift says when there is a new version. You install it.
prefs-panel-updates-off = Off
prefs-panel-updates-off-meaning = Ludrift never looks by itself. Check now still does.
prefs-find-updates = update updates upgrade new version release automatic restart github
