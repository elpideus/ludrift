# The Library page: the library column, and the selected game's details and cards.

## The library column
pages-library-unreadable = Library unreadable
pages-no-games = No games
pages-no-games-hint = Sign in to a store in Settings, or add your own.
pages-add-game = Add a game
pages-choose-program = Choose its program
pages-continue = Continue
pages-continue-hint = Its installer is open. Press Continue when you're done with it.
pages-remove = Remove from library…
pages-no-matches = No matches
pages-no-matches-search = No game is called “{ $typed }”.
pages-no-matches-filters = No game passes these filters.
pages-no-matches-both = { $count ->
        [one] The filters hide the one game found.
       *[other] The filters hide the { $count } games found.
    }
pages-clear-filters = Clear filters
pages-clear-search = Clear search
pages-reload = Reload games
pages-reload-tip = Ask every store for new games
pages-reloading = Checking stores…
pages-reloading-tip = Asking every store for new games. Steam takes about half a minute.
pages-reload-nothing = No new games
pages-reload-games = { $count ->
        [one] 1 new game
       *[other] { $count } new games
    }
pages-reload-games-tip = Show only the new games.
# a game the library had, now in one more store
pages-reload-copies = { $count ->
        [one] 1 more copy
       *[other] { $count } more copies
    }
pages-reload-copies-tip = Games you had already, now in another store too.
pages-reload-signed-out = { $store }: signed out.
pages-reload-failed = { $store }: { $why }
pages-reload-put-away = Dismiss
pages-games-count = { $count ->
        [one] One game
       *[other] { $count } games
    }
pages-games-shown = { $total ->
        [one] { $count } of 1 game
       *[other] { $count } of { $total } games
    }
# the same in a narrow column
pages-games-shown-short = { $count } of { $total }
pages-new-tip = Added in the last week
pages-update-tip = Update available: { $version }
pages-hide-library = Hide library
pages-show-library = Show library
pages-search-library = Search library
pages-filters = Filters
pages-collection = Collection
pages-view = View
pages-show-as = Show as
pages-covers = Covers
pages-list = List
pages-grid = Grid (whole page)
pages-sort-by = Sort by
pages-sorted-by = Sorted by { $order }, { $way }
pages-group-by = Group by
pages-fold = Fold
pages-unfold = Unfold
pages-fold-all = Fold all
pages-unfold-all = Unfold all
pages-names-under-covers = Names under covers

## The details: Play bar and its menus
pages-no-game-selected = No game selected
pages-time-played = Time played
pages-last-played = Last played
pages-play = Play
pages-install = Install
pages-stop = Stop
pages-starting = Starting…
pages-stopping = Stopping…
pages-closing = Closing…
pages-other-ways = Other ways to start it
pages-update = Update
pages-newer-version = There's a newer version: { $version }
pages-ahead = Get { $version } early
pages-ahead-hint = It isn't released yet. Downloaded now, it only has to be put in place then.
pages-dont-start = Don't start
pages-left-over = { $size } downloaded before. Install goes on from there.
pages-left-over-open = Show
pages-left-over-delete = Delete
pages-favourite = Favourite
pages-unfavourite = Unfavourite
pages-game-settings = Game settings
pages-didnt-start = It didn't start. { $why }
pages-didnt-start-next = What to try:
pages-didnt-start-build = another Proton build
pages-didnt-start-reports = what other players changed
pages-first-start = Its Windows folder is being made, with the parts Windows games ask for (Visual C++, DirectX). This happens once.
pages-waits-its-turn = Others in Downloads come first. It starts after them.
pages-ahead-coming-hint =
    The next version, downloaded before its release.
    The game can be played meanwhile.
pages-minimised-tip = Its window is minimised.
pages-stuck-tip =
    Its window hasn't answered for a while.
    Stop ends the game.
pages-gone-tip =
    Its window is gone, and the game still runs.
    Stop ends it.
pages-copy-report = Copy report
pages-copy-report-hint = What to share when asking for help
pages-more = More
pages-open-this = Open { $folder }
pages-ways-to-start = Ways to start…
pages-settings = Settings…
pages-uninstall = Uninstall…

## The cards
pages-media = Media
pages-news = News
pages-reviews = Reviews
pages-reviews-all = All
pages-reviews-positive = Positive
pages-reviews-negative = Negative
pages-reviews-helpful = Most helpful
pages-reviews-newest = Newest
pages-reviews-hours = Played 10+ h
pages-reviews-bombs = Include review bombs
# $language: Steam's name for the language ("italian"); $name: its English name ("Italian")
pages-reviews-only-language = Only { $language ->
       *[other] { $name }
    }
pages-reviews-all-time = All time
pages-reviews-recent = Last 30 days
pages-review-recommended = Recommended
pages-review-not-recommended = Not recommended
# $playtime: "41 min", how long they had played when they wrote it
pages-review-played = { $playtime } played
# $helpful: how many found it helpful
pages-review-helpful = { $helpful } found it helpful
pages-review-less = Show less
pages-no-reviews-match = No reviews match.
pages-reviews-clear = Clear the filters
pages-reviews-hours-tip = Only from players with 10 hours or more.
pages-reviews-bombs-tip =
    Reviews from a sudden wave about something else.
    Steam leaves them out.
pages-more-reviews = More reviews
pages-about = About
pages-about-from = Source: { $site }
pages-requirements = Requirements
pages-minimum = Minimum
pages-recommended = Recommended
pages-info = Info
pages-status = Status
pages-not-played = Not played
pages-store = Store
pages-store-custom = Custom
pages-size = Size
pages-folder = Folder
pages-collections = Collections
pages-released = Released
pages-developer = Developer
pages-publisher = Publisher
pages-genres = Genres
pages-links = Links
pages-website = Website

## Will it run here?
pages-will-it-run = Will it run here?
pages-verdict-great = Runs great here
pages-verdict-should = Should run
pages-verdict-struggle = Might struggle
pages-verdict-wont = Won't work
pages-verdict-great-means = It plays well on Linux, and this PC is enough.
pages-verdict-should-means = Nothing known stops it. How well isn't sure.
pages-verdict-struggle-means = Expect problems: too little PC, or players say so.
pages-verdict-wont-means = By what's known, it doesn't run on Linux.
pages-graphics = Graphics
pages-memory = Memory
pages-video-memory = Video memory
pages-storage = Storage
pages-meets-recommended = Meets the recommended requirement.
pages-meets-minimum = Meets the minimum only.
pages-below-minimum = Below the minimum.
pages-cant-tell = Can't tell.
# What the game asks for, by level: "16 GB"
pages-check-minimum = Minimum: { $need }.
pages-check-recommended = Recommended: { $need }.
pages-check-copied = { $part }: { $have } (needs { $need })
pages-this-pc = This PC
pages-it-needs = It needs
pages-minimum-only = The minimum only
pages-too-little = Below the minimum
pages-not-compared = Not compared
pages-memory-from = As the system tells it.
pages-video-memory-from = As the graphics card's driver tells it.
pages-storage-from = The most free in one of Ludrift's libraries.
pages-graphics-from = By a rough table of how fast cards are.
pages-graphics-unknown = Ludrift's table of cards lacks one of the two.
# one library and its free space, in a list under the line above
pages-library-free = { $folder }: { $free } free
pages-native-linux = Native Linux
pages-native-tip = A native Linux version: no Proton needed.
pages-protondb-tip = ProtonDB: { $tier }. How well it runs through Proton, by players' reports.
pages-protondb-reports = Reports
pages-anticheat = Anti-cheat
pages-anticheat-works = works on Linux
pages-anticheat-blocks = blocks Linux
pages-anticheat-unsettled = not settled on Linux
pages-anticheat-tip = { $names }: { $how }.
pages-no-anticheat = No anti-cheat known
pages-no-anticheat-tip = AreWeAntiCheatYet lists none for it.
pages-deck-tip = Steam Deck: { $rating }.
pages-hardware-estimate = Compared by estimate
pages-hardware-estimate-how =
    What it needs: read from its store page's text.
    Graphics cards: by a rough table of their speed.
    How it really runs: players' reports on ProtonDB.
pages-anticheat-advice = Only the game's makers can change that: no setting or Proton build does.

## Prices
pages-prices = Prices
pages-no-offers = No offers found.
pages-prices-from = Prices from AllKeyShop
pages-official-stores = Official stores, from { $source }
pages-lowest-ever = Lowest ever: { $price }
pages-deck = Deck: { $rating }
pages-close = Close
pages-close-key = Close (Esc)
pages-previous = Previous
pages-next = Next
pages-previous-key = Previous (←)
pages-next-key = Next (→)

# A price list (a game's page, the Store).
offers-cheapest-official = Cheapest at an official store
offers-cheapest-key = Cheapest, at a key shop
offers-every = All { $count }
offers-officials = Official stores { $count }
offers-all = All { $count } sellers
offers-fewer = Fewer
offers-official-tip =
    Official store.
    The publisher's own, or one it authorizes.
offers-code-tip =
    Enter it at the shop; the price counts it.
    Click to copy.
offers-copy-code = Copy code
offers-only-keys = Key shops only
offers-kinds-tip =
    Official: the publisher's own or authorized.
    Key shops resell keys without the publisher.
    A key can be tied to a region, or revoked.
    Refunds are up to the shop.
offers-kinds-aks-tip =
    Shared-account offers are left out.
    Prices count card fees and the code shown.
offers-lowest-tip = The lowest price { $source } has seen for it.

# News on a game's page.
pages-news-steam = Steam { $count }
pages-news-all = All { $count }
pages-news-more = { $count } more
pages-news-fewer = Fewer
pages-news-read = Read more
pages-news-open = Open the post
pages-news-from-steam = Steam
pages-news-site = Open the post
pages-read-more = Read more
