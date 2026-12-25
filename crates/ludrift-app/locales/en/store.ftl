# The Store page: Steam's shop window, each game's page, what it costs in every store.
store-title = Store
store-search-hint = Find a game…
store-back = Back
store-unread-home = The shop window couldn't be read
store-unread = The list couldn't be read
store-nothing = Nothing here.
store-featured = FEATURED
store-categories = Categories
# games Ludrift downloads from their makers' own servers
store-direct = Direct from the makers
store-see-all = All { $count }
store-results = “{ $term }”
store-free = Free to play
store-soon = Coming soon
store-comes-out = Out { $when }
store-in-library = In library
store-installed = Installed
store-open-in-steam = Open in Steam
store-open-in-steam-tip = Its page in Ludrift's Steam: buy, wishlist, install
store-compare = Every store's price
store-prices-unread = Prices couldn't be read: { $error }
store-no-offers = No store sells it under this name.

## Right-click on a game's card
store-menu-open = Open
store-menu-show = Show in library
store-menu-compare = Compare prices
store-menu-copy-name = Copy name

## Tips
store-home-tip = The Store's front page.
store-row-previous = Previous games
store-row-next = Next games
store-featured-previous = Previous featured game
store-featured-next = Next featured game
store-see-all-tip = All of them on one page, to sort and filter.
store-installed-tip = In your library, installed.
store-in-library-tip = In your library, not installed.
store-direct-help =
    From their makers' own servers.
    Ludrift installs, updates and repairs them.
    No other launcher is needed.
store-sale-was = { $percent }% off. Was { $price }.
store-sale-ends = The sale ends { $when }.

## A list: its count, what it's made of, its order and filters
store-count-games = { $count ->
    [one] 1 game
   *[other] { $count } games
}
store-count-results = { $count ->
    [one] 1 result
   *[other] { $count } results
}
store-count-shown = { $shown } of { $count }
store-of-row =
    This row of Steam's front page: { $count } games.
    Sorting and filters apply to these only.
store-of-category =
    Steam's { $count } most popular games here.
    Sorting and filters apply to these only.
store-of-search =
    Steam's closest matches, and makers' games.
    Sorting and filters apply to these only.
store-sort = Sort: { $order }
store-sort-tip = The order of this list.
store-order-featured = Featured
store-order-relevance = Relevance
store-order-name = Name
store-order-price = Price
store-order-discount = Discount
store-order-released = Release date
store-filter = Filter
store-filter-tip = Leave games out of this list.
store-filter-hide-owned = Hide games in the library
store-filter-not-owned = Not in library
store-filter-sale = On sale
store-filter-free = Free
store-filter-price = Price
store-filter-any-price = Any price
store-filter-up-to = Up to { $price }
store-filtered-out = No game here passes these filters.
store-filters-clear = Clear filters

## Search, and what couldn't be read
store-searching = Searching…
store-nothing-found = Nothing found for “{ $term }”.
store-nothing-found-try = Check the spelling, or type fewer words. Steam's store and the makers' games were searched.
store-search-clear = Clear search
store-unread-search = Steam's store couldn't be searched
store-search-partial = Steam's store couldn't be searched: { $error } Only the makers' games are shown.
store-again = Try again
store-dismiss = Dismiss
store-busy-adding = Adding it to your library…
store-busy-steam = Opening in Steam…
