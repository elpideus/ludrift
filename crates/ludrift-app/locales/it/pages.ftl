# La pagina Libreria: la colonna della libreria, e i dettagli e le schede del gioco scelto.

## La colonna della libreria
pages-reading-library = Lettura della libreria…
pages-library-unreadable = Libreria illeggibile
pages-no-games = Nessun gioco
pages-no-games-hint = Installane uno in Steam, o esegui: ludrift game add
pages-no-matches = Nessun risultato
pages-games-count = { $count ->
        [one] Un gioco
       *[other] { $count } giochi
    }
pages-games-shown = { $total ->
        [one] { $count } di 1 gioco
       *[other] { $count } di { $total } giochi
    }
pages-hide-library = Nascondi la libreria
pages-show-library = Mostra la libreria
pages-filters = Filtri
pages-installed-only = Solo installati
pages-favourites-only = Solo preferiti
pages-view = Vista
pages-show-as = Mostra come
pages-covers = Copertine
pages-list = Elenco
pages-grid = Griglia (tutta la pagina)
pages-sort-by = Ordina per
pages-names-under-covers = Nomi sotto le copertine

## I dettagli: la barra di Gioca e i suoi menu
pages-loading = Caricamento…
pages-no-game-selected = Nessun gioco selezionato
pages-last-played = Ultima partita { $date }
pages-played-last = { $playtime } · ultima partita { $date }
pages-play = Gioca
pages-install = Installa
pages-stop = Ferma
pages-starting = Avvio…
pages-stopping = Arresto…
pages-closing = Chiusura…
pages-other-ways = Altri modi di avvio
pages-update = Aggiorna
pages-newer-version = C'è una versione più recente: { $version }
pages-dont-start = Non avviare
pages-favourite = Aggiungi ai preferiti
pages-unfavourite = Rimuovi dai preferiti
pages-game-settings = Impostazioni del gioco
pages-didnt-start = Non si è avviato. { $why }
pages-copy-report = Copia il rapporto
pages-copy-report-hint = Da condividere quando chiedi aiuto
pages-more = Altro
pages-open-folder = Apri la cartella
pages-ways-to-start = Modi di avvio…
pages-open-prefix = Apri la cartella del prefisso
pages-steam-store-page = Pagina del negozio Steam
pages-copy-debug-report = Copia il rapporto di debug
pages-repair = Controlla e ripara i file
pages-download-installers = Scarica gli installer…
pages-menu-remove = Rimuovi dal menu delle applicazioni
pages-menu-add = Aggiungi al menu delle applicazioni
pages-move = Sposta…
pages-uninstall = Disinstalla…

## Le schede
pages-media = Galleria
pages-news = Notizie
pages-reviews = Recensioni
pages-reviews-all = Tutte
pages-reviews-positive = Positive
pages-reviews-negative = Negative
pages-reviews-helpful = Più utili
pages-reviews-newest = Più recenti
pages-reviews-hours = 10+ h di gioco
pages-reviews-bombs = Includi il review bombing
# $language: il nome della lingua per Steam ("italian"); $name: il suo nome inglese ("Italian")
pages-reviews-only-language = Solo in { $language ->
        [italian] italiano
        [german] tedesco
        [french] francese
        [spanish] spagnolo
        [latam] spagnolo
        [brazilian] portoghese
        [portuguese] portoghese
        [russian] russo
        [polish] polacco
        [dutch] olandese
        [swedish] svedese
        [finnish] finlandese
        [danish] danese
        [norwegian] norvegese
        [turkish] turco
        [ukrainian] ucraino
        [czech] ceco
        [hungarian] ungherese
        [romanian] rumeno
        [greek] greco
        [japanese] giapponese
        [koreana] coreano
        [tchinese] cinese
        [schinese] cinese
        [thai] thailandese
        [vietnamese] vietnamita
       *[other] { $name }
    }
# $playtime: "41 min"; $helpful: quanti l'hanno trovata utile
pages-review-meta = { $playtime } alla recensione · utile per { $helpful }
pages-no-reviews-match = Nessuna recensione corrisponde.
pages-more-reviews = Altre recensioni
pages-about = Informazioni
pages-loading-description = Caricamento della descrizione…
pages-requirements = Requisiti
pages-minimum = Minimi
pages-recommended = Consigliati
pages-info = Info
pages-status = Stato
pages-not-played = Mai giocato
pages-store = Negozio
pages-store-custom = Personalizzato
pages-size = Dimensione
pages-folder = Cartella
pages-collections = Raccolte
pages-released = Uscita
pages-developer = Sviluppatore
pages-publisher = Editore
pages-genres = Generi
pages-players = Giocatori
pages-rating = { $stars } ★ · { $reviews } recensioni
# $summary: le parole del negozio ("Very Positive")
pages-rating-summary = { $stars } ★ · { $summary } · { $reviews } recensioni
pages-links = Link
pages-website = Sito web

## Funziona qui?
pages-will-it-run = Funziona qui?
pages-checking = Verifica…
pages-verdict-great = Funziona benissimo qui
pages-verdict-should = Dovrebbe funzionare
pages-verdict-struggle = Potrebbe faticare
pages-verdict-wont = Non funziona
pages-details = Dettagli
pages-hide-details = Nascondi i dettagli
pages-this-pc = Questo PC
pages-min = Min.
pages-rec = Cons.
pages-graphics = Grafica
pages-memory = Memoria
pages-native = Versione nativa
pages-through-proton = Tramite Proton
pages-anticheat = Anti-cheat
pages-none-known = Nessuno noto
pages-anticheat-works = funziona
pages-anticheat-blocks = blocca Linux
pages-anticheat-unsettled = incerto
pages-hardware-estimate = Hardware: una stima. I negozi scrivono i requisiti come testo libero.

## Prezzi
pages-prices = Prezzi
pages-loading-prices = Caricamento dei prezzi…
pages-no-offers = Nessuna offerta trovata.
pages-all-sellers = Tutti i { $count } venditori su AllKeyShop
pages-prices-from = Prezzi da AllKeyShop
pages-official-stores = Negozi ufficiali, da { $source }
pages-lowest-ever = Minimo storico: { $price }
pages-prefix-backups = Backup della cartella Windows…
pages-change-pictures = Cambia immagini…
