# The Store page: what a game costs in every store.
store-title = Store
store-search-hint = A game's name…
store-compare = Compare prices
store-compare-text = Type a game's name and press Enter: every store's price, cheapest first.
store-looking = Looking up prices…
store-unread = Prices couldn't be read
store-no-offers = No offers found
store-no-offers-text = No store sells “{ $game }”, or its name is spelled differently.
store-summary =
    { $count ->
        [one] { $count } seller
       *[other] { $count } sellers
    } · from { $price } at { $seller }
