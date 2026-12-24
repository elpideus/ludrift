## Settings → Compatibility: the Proton builds Windows games run with
proton-builds-default = Default build
proton-builds-default-help = Windows games that don't pick a build of their own run with this one.
proton-builds-newest-ge = Newest GE-Proton
proton-builds-update = Update
proton-builds-update-detail = Newer { $source }, after { $old } · { $size }
proton-builds-update-tip = Gets { $name }. Older { $source } builds no game uses are removed.
proton-builds-updated = { $name } is here.
proton-builds-removed = Removed { $names }.
proton-builds-kept = Kept { $name }: { $games } use it.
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
proton-builds-give-default = The default build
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
proton-builds-get-title = Get a build
proton-builds-from = From { $site }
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
proton-builds-about-proton-twintail = Twintail's own Proton, for the games it installs. Honkai Impact 3rd needs one.
proton-builds-about-proton-sarek = For older PCs and graphics cards without newer Vulkan.
proton-builds-about-proton-sarek-async = Proton-Sarek with shaders built in the background: less stutter.
proton-builds-about-proton-rtsp = For VRChat: plays its worlds' live streams.
