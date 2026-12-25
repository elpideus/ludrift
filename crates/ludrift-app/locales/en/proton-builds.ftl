## Settings → Proton and Wine: the Proton builds Windows games run with
proton-builds-default = Default build
proton-builds-default-help = Windows games that don't pick a build of their own run with this one.
proton-builds-newest-ge = Newest GE-Proton
proton-builds-missing = { $source } isn't on this PC yet
proton-builds-missing-detail = The first game that needs it waits for the download.
proton-builds-missing-valve = Steam brings it with a game that runs with it. Until then, pick another build.
proton-builds-get-now = Get it now
proton-builds-gone = { $name } isn't on this PC.
proton-builds-gone-now = Games use { $name } instead.
proton-builds-gone-umu = Games use UMU-Proton instead.
proton-builds-pick = Pick a build
proton-builds-auto-is-on = Auto-update is on
proton-builds-auto-is-off = Auto-update is off
proton-builds-moved-by-steam = Steam updates it
proton-builds-moved-by-system = The system updates it
proton-builds-update = Update
proton-builds-update-detail = { $size } · Newer { $source }, after { $old }
proton-builds-by-itself = comes by itself
proton-builds-update-tip = Gets { $name }. The older { $source } builds Ludrift got are removed, except any in use.
proton-builds-updated = { $name } is here.
proton-builds-removed = Removed { $names }.
proton-builds-default-moved = It's the default build now.
proton-builds-kept-games = { $count ->
    [one] Kept { $name }: { $games } uses it.
   *[other] Kept { $name }: { $games } use it.
}
proton-builds-kept-default = Kept { $name }: it's the default build.
proton-builds-kept-running = Kept { $name }: it's in use.
proton-builds-kept-preparing = Kept { $name }: Ludrift is preparing Windows files with it.
proton-builds-kept-new = Kept { $name }: it came less than a day ago.
proton-builds-kept-unsure = Kept { $name }: Ludrift can't tell whether a game uses it.
proton-builds-used-by = { $count ->
    [one] Used by { $games }
   *[other] Used by { $count } games: { $games }
}
proton-builds-remove-ask = { $count ->
    [one] { $games } uses { $name }. Remove it, and give it:
   *[other] { $games } use { $name }. Remove it, and give them:
}
proton-builds-give-newest = { $name } (newest)
proton-builds-give-newest-get = { $name } (newest, { $size } to get)
proton-builds-give-default = The default build ({ $name })
proton-builds-remove-default = Games that follow the default use { $name }. They will use { $then } instead.
proton-builds-remove-default-too = It's also the default: games that follow it get the same build.
proton-builds-remove-followed-too = Games that follow the default use it too. They will use { $then }.
proton-builds-cancel = Cancel
proton-builds-removed-one = Removed { $name }.
proton-builds-moved = { $count ->
    [one] { $games } now uses { $to }.
   *[other] { $games } now use { $to }.
}
proton-builds-moved-default = { $count ->
    [one] { $games } now uses the default build.
   *[other] { $games } now use the default build.
}
proton-builds-on-this-pc = On this PC
proton-builds-total = { $size } for Ludrift's own
proton-builds-is-default = Default
proton-builds-set-default = Set as default
proton-builds-copy-name = Copy name

## Where builds come from
proton-builds-get-title = Get a build
proton-builds-auto = Auto-update
proton-builds-auto-detail = The newest build replaces the older ones. Picking Latest turns it on.
proton-builds-auto-help =
    When a source you have builds of has a newer one, Ludrift gets it while no game runs.
    The older ones then go, except any that a game or the default is set to by name, that's in use, or that you added yourself.
    Off, Latest is the newest build already here.
proton-builds-auto-turn-on = Turn on auto-update
proton-builds-auto-turn-off = Turn off auto-update
proton-builds-fold-out = Show builds
proton-builds-fold-in = Hide builds
proton-builds-all-on = All builds on { $site }
proton-builds-get = Get
proton-builds-here = Here
proton-builds-here-count = { $count } here
proton-builds-newest = Newest
proton-builds-none = No builds listed.

## What each source's builds are for
proton-builds-about-ge-proton = Valve's Proton with extra fixes and media codecs. A good first choice.
proton-builds-about-umu-proton = Valve's Proton as umu-launcher ships it, with umu's game fixes.
proton-builds-about-dw-proton = For anime games and their anti-cheats: Star Rail, Wuthering Waves, Endfield.
proton-builds-about-proton-cachyos = CachyOS's Proton: newer Wine and performance patches.
proton-builds-about-proton-em = FSR 4 on older AMD cards (RDNA 2 and 3), and Wine's Wayland mode.
proton-builds-about-proton-twintail = TwintailTeam's Proton, for HoYoverse's games. Honkai Impact 3rd needs one.
proton-builds-about-proton-sarek = For older PCs and graphics cards without newer Vulkan.
proton-builds-about-proton-sarek-async = Proton-Sarek with shaders built in the background: less stutter.
proton-builds-about-proton-rtsp = For VRChat: plays its worlds' live streams.
