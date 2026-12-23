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
prefs-panel-library-main = Main · { $detail }
prefs-panel-library-kept = Move or uninstall its games first
prefs-panel-library-remove = Remove from Ludrift (the folder stays)
prefs-panel-add-library = Add library…
prefs-panel-add-library-tip = A folder for games, on another drive
prefs-panel-add-library-prompt = Add library
prefs-panel-picker-failed = The folder picker didn't open: { $error }

## While a game runs
prefs-panel-while-playing = While a game runs
prefs-panel-pause-downloads = Pause downloads
prefs-panel-pause-downloads-what = Installs and updates go on when it's closed.
prefs-panel-performance = Performance power profile
prefs-panel-performance-what = Not on battery.
prefs-panel-performance-why-not = This PC has no such profile.
prefs-panel-quiet = Do Not Disturb
prefs-panel-quiet-what = Other programs stay quiet. Ludrift's notifications still show.
prefs-panel-quiet-why-not = This desktop can't be kept quiet by a program.
prefs-panel-gamemode-what = Puts the game before other programs.
prefs-panel-gamemode-why-not = It isn't installed (gamemode).

## Downloads
prefs-panel-downloads = Downloads

## Application menu
prefs-panel-application-menu = Application menu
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
prefs-panel-installed = Installed
prefs-panel-installed-signed-out = Installed. Not signed in.
prefs-panel-signed-in = Signed in.
prefs-panel-signed-out = Not signed in.
prefs-panel-sign-in = Sign in
prefs-panel-signing-in = Signing in…
prefs-panel-sign-out = Sign out
prefs-panel-signing-out = Signing out…
prefs-panel-update = Update
prefs-panel-update-to = Update to { $version }
prefs-panel-updating = Updating…
prefs-panel-up-to-date = up to date
prefs-panel-set-up-launchers = Set up launchers…
prefs-panel-set-up-launchers-tip = Install, sign in, move games in

## AI assistants
prefs-panel-ai = AI assistants
prefs-panel-ai-off = Off
prefs-panel-ai-off-meaning = No access.
prefs-panel-ai-read-only = Read only
prefs-panel-ai-read-only-meaning = Can look. Can't change anything.
prefs-panel-ai-ask = Ask
prefs-panel-ai-ask-meaning = Can look. Each change needs your approval.
prefs-panel-ai-allow = Allow
prefs-panel-ai-allow-meaning = Can look and change. Until Ludrift closes.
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
prefs-panel-mode = Mode
prefs-panel-mode-value = Follows the desktop: dark or light, and its accent colour.
prefs-panel-motion = Motion
prefs-panel-like-desktop = Like the desktop
prefs-panel-motion-less = Less
prefs-panel-motion-full = Full

## About
prefs-panel-about = About
prefs-panel-version = Version
prefs-panel-preferences = Preferences
prefs-panel-density = Density
prefs-panel-comfortable = Comfortable
prefs-panel-compact = Compact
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
prefs-no-match = No setting matches “{ $query }”.
# Extra words a search finds each group by (never shown).
prefs-find-libraries = folders drives disks space free storage add remove
prefs-find-menu = desktop shortcuts launcher start menu applications
prefs-find-pictures = art covers images steamgriddb backgrounds logos icons api key
prefs-find-downloads = speed limit bandwidth hours schedule torrents seed connections aria2 folder
prefs-find-playing = game mode power performance notifications quiet focus pause
prefs-find-stores = launchers accounts sign in log in sign out steam epic gog twintail window show
prefs-find-compatibility = runtimes compatibility layers proton wine ge-proton builds versions prefixes
prefs-find-sync = sync syncthing nextcloud other computers backup saves notes playtime
prefs-find-profiles = community profiles suggestions updates share github
prefs-find-appearance = theme dark light colours accent motion animations reduce density compact
prefs-find-ai = ai assistants mcp access permissions claude agents
prefs-find-about = version preferences file config

## Explanations (tips and the (i))
prefs-panel-menu-every-help = Puts every installed game in your desktop's application menu, so it starts them too. Off: only the games you add in their settings, under General.
prefs-panel-motion-help = How much the window animates. Like the desktop follows its reduce-motion setting.
prefs-panel-density-help = Compact puts covers and lines closer together, and smaller.
prefs-panel-steam-help = Ludrift's own Steam, kept out of sight. Open shows its window: its store, its settings, its downloads.
prefs-panel-epic-help = Epic games come through legendary, which has no window. The site holds your account.
prefs-panel-gog-help = GOG games come through gogdl, which has no window. The site holds your account.
prefs-panel-twintail-help = Twintail installs and updates its games in its own window.
prefs-panel-open = Open
prefs-panel-open-steam-tip = Show Ludrift's Steam window
prefs-panel-open-twintail-tip = Show Twintail's window
prefs-panel-open-site = Open the store's site
prefs-panel-copy-path = Copy the path
prefs-panel-updates = Updates
prefs-panel-updates-label = Ludrift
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
prefs-panel-updates-automatic-meaning = New versions download and install by themselves. Each starts when Ludrift restarts.
prefs-panel-updates-notify = Tell me
prefs-panel-updates-notify-meaning = Ludrift says when there is a new version. You install it.
prefs-panel-updates-off = Off
prefs-panel-updates-off-meaning = Ludrift never looks for a new version.
prefs-find-updates = update updates new version release automatic restart github
