# A game's settings, the Versions tab: the build it's on, the others there are, and what is held.

# There are none to choose from, and why.
versions-none-away = The game isn't installed.
versions-none-own = Your own games have one version: the one you added.
versions-none-direct = It only runs on its newest version.
versions-none-store = { $store } has no other versions to choose from.

versions-now = Installed now
versions-newest-button = Go to the newest
versions-stay = Stay on this version
versions-stay-take = Stay on it
versions-newer-advice = A newer version is out, and the next update installs it. To keep this one, stay on it.
versions-stay-help = Nothing updates the game: neither Ludrift nor its store, not before a start either. It still starts. An online game may refuse an older version.
versions-unchecked = Don't check its files
versions-unchecked-help = Ludrift neither checks nor repairs the game's files, not after a damaged download either. For files you changed yourself.
versions-left = A change that wasn't finished left { $size }. Doing it again goes on from there.
versions-delete = Delete
versions-working = Its version is being changed. Downloads shows how far it is.
versions-working-other = Its files are being worked on. Downloads shows how far that is.
versions-stop = Stop
versions-stop-hint = Stop (it stays on its version)

# A build.
versions-build = Build { $id }
versions-build-unnamed = A build without a number
versions-date-here = Here since { $date }
versions-tag-now = On now
versions-tag-branch = Its branch
versions-tag-newest = Newest
versions-tag-older = Older
versions-tag-kept = Kept here
versions-tag-password = Password
versions-kept-delete = Delete this version
versions-kept-ask = Delete { $build }? It can't be undone.
versions-cancel = Cancel
versions-switch = Switch

versions-branches = Branches
versions-branches-about = Separate versions the maker keeps beside the public one: betas, older builds.
versions-branch-any = All branches
versions-branch-public = Public
versions-branch-public-about = What everybody gets
versions-as-of = Steam's list is from { $date }. It's brought up to date when Ludrift's Steam runs.
versions-hidden = Branches with a password
versions-hidden-detail = GOG lists them once the password is given.
versions-hidden-show = Show
versions-hidden-wrong = That password opens no branch of this game.
versions-password = Password

versions-builds = Builds
versions-builds-seen = Builds it had here
versions-builds-none = No older one yet. Ludrift remembers each build the game gets from now on.
versions-builds-epic = Epic lists no older versions. These are the ones the game had here: Ludrift keeps the list of files of each. Epic may not have the files of old ones any more.
versions-all = Show all { $count }
versions-search = Search versions
versions-search-none = No version matches “{ $query }”.
versions-branch-search-none = No build on { $branch } matches “{ $query }”.
versions-branch-none = No builds on { $branch }.
versions-search-clear = Clear search
versions-copy-number = Copy build number
versions-copy-name = Copy version name
versions-copy-branch = Copy branch name
versions-copy-depot = Copy depot number
versions-copy-manifest = Copy manifest number

versions-other = Another build
versions-other-about = A game's files come in depots, and a manifest says which files a depot had at one time. Steam keeps old ones but doesn't list them. SteamDB does, by date: open a depot's page and paste a manifest number, its link, or the download_depot line. A depot left empty stays as it is.
versions-other-notes = Dates and patches on SteamDB
versions-depot = Depot { $id }
versions-depot-dlc = DLC { $id }
versions-depot-page = Its manifests on SteamDB
versions-manifest = Manifest number or link
versions-manifest-none = Depot { $id }: there's no manifest number in that.

versions-updates = Past updates
versions-updates-about = From SteamDB. Each one's page there has the manifest numbers to paste above.

# What a change comes to, before it's begun.
versions-ask = Switch to { $build }
versions-ask-same = That's the build it has.
versions-ask-download = { $files ->
    [one] Downloads { $size } for 1 file.
   *[other] Downloads { $size } for { $files } files.
}
versions-ask-download-plain = Downloads { $size }.
versions-ask-download-most = Downloads { $size } at most.
versions-ask-download-none = Downloads nothing.
versions-ask-download-unknown = How much it downloads shows once it starts.
versions-ask-free = { $size } free on its drive.
versions-ask-saves = Saves and files you added stay.
versions-ask-holds = The game then stays on that version until you let it update again.
versions-ask-password = This branch needs its password. Ludrift doesn't keep it.
versions-keep = Keep the version that's there now
versions-keep-size = It takes { $size }. Going back to it downloads nothing.
versions-keep-detail = Going back to it downloads nothing.
