# Settings: Sync (your library on your other computers) and Pictures (SteamGridDB).
more-settings-sync-title = Sync
more-settings-sync-about =
    Shares your library with your other computers.
    Statuses, notes, ratings, favourites, collections, playtime and games' settings go. Game files and saves don't.
    Pick a folder a sync program keeps the same on each (Syncthing, Nextcloud…). Syncs every five minutes while Ludrift runs.
more-settings-sync-folder = Sync folder
more-settings-sync-advice = Choose a folder that another computer has too. Without one, nothing is shared.
more-settings-sync-missing = That folder isn't there now: nothing syncs until it is.
more-settings-sync-stop-tip = The folder and what's in it stay
more-settings-sync-stop-item = Stop syncing
more-settings-sync-off = Off.
more-settings-choose = Choose…
more-settings-sync-prompt = Sync through this folder
more-settings-sync-stop = Stop
more-settings-sync-alone = No other computer has written there yet.
more-settings-sync-others = { $count ->
    [one] With { $names }.
   *[other] With { $count } computers: { $names }.
}
more-settings-pictures-title = Pictures
more-settings-logo-place = Logo position
more-settings-logo-place-help =
    Where a game's logo sits on its page.
    For one game only: right-click its picture there, or Pictures in its settings.
more-settings-name-with-logo = Name at the bottom left
more-settings-name-with-logo-help =
    Shows a game's name at the bottom left of its page's picture, with the logo in the centre.
    For one game only: right-click its picture there, or Pictures in its settings.
more-settings-elsewhere = Look elsewhere for missing pictures
more-settings-elsewhere-help =
    Finds the pictures none of a game's stores has.
    From Steam, when it has the same game, then from SteamGridDB, with your key. The store's own shows again as soon as there is one.
    Off: only the stores' pictures and the ones you picked. What was found is kept.
more-settings-elsewhere-left = { $count ->
    [one] One game left to look at.
   *[other] { $count } games left to look at.
}
more-settings-elsewhere-key = A SteamGridDB key, which is free, finds more.
more-settings-key = SteamGridDB key
more-settings-key-where =
    Lets Ludrift take pictures from steamgriddb.com.
    Yours is there, under Preferences → API. It's free.
    Only you can read the file it's kept in.
more-settings-key-hint = Paste the key
more-settings-key-save = Save
more-settings-key-kept = Saved.
more-settings-key-forget = Forget
more-settings-first = From SteamGridDB first, then from the stores:
more-settings-first-no-key = With a key, from SteamGridDB first, then from the stores:
more-settings-covers = Covers
more-settings-backgrounds = Backgrounds
more-settings-logos = Logos
more-settings-icons = Icons
more-settings-fetch-now = Fetch them now
more-settings-fetched = Fetched.
more-settings-profiles-title = Game profiles
more-settings-profiles = Community profiles
more-settings-profiles-about =
    Suggestions for a game's settings, each with its reason, from people who play it.
    Downloaded from GitHub and signed; looked for a minute after Ludrift starts, then every 12 hours.
    They never change your values.
more-settings-profiles-title-help =
    What people found works for each game.
    A profile suggests settings and says why; it never sets your values.
more-settings-profiles-count = { $count ->
    [one] One profile. Downloaded { $ago }.
   *[other] { $count } profiles. Downloaded { $ago }.
}
more-settings-profiles-never = Not downloaded yet.
more-settings-profiles-update = Update now
more-settings-profiles-current = Up to date.
more-settings-profiles-got = { $new } new, { $updates } updated.
more-settings-profiles-auto = Take updates automatically
more-settings-profiles-auto-what =
    Takes changed profiles as they come instead of waiting for you.
    They change suggestions and their reasons, never your values.
    Each can be undone for a week, in the game's settings.
more-settings-profiles-just = just now
more-settings-profiles-waiting = Updates wait for you: { $names }. Each game's settings shows what changes.
more-settings-profiles-share = Share yours
more-settings-profiles-share-how =
    Send what works for a game to everyone.
    In the game's settings, Share writes its profile and opens the page to submit it.
more-settings-profiles-open = Open the repository
