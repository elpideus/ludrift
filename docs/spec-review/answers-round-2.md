# Ludrift review: round 2 answers

Answered 11 Dec 2026 in the round 2 page. Format: card id, card title, chosen option(s), then your notes in quotes.

## Your own tools
- f-gset: **Move gset-core into Ludrift and retire GSet.**
- f-terms: **Use GSet's words** (profile = community knowledge about a game, preset = a named set of values).
- f-screens, presets picked by the screen that's on: **No.**
- f-adl: **adl's settings as defaults, lowered automatically when a server complains.** "It should also be lowered based on user's connection speed, other than being customly editable."

## Your UI drawing
- ui-rail: **Library and Store are pages; Stats, Clips, Downloads, Settings are panels.** "Clips is also a page."
- ui-blank: "Nothing, I added the squares by copy pasting a bunch of times without counting."
- ui-views: **Clicking a game in Grid view switches to the Details view with that game selected.**
- ui-search: **Filters, plus view and sorting.**
- ui-identity: **Big logo over the background; text name only when there's no logo.**
- ui-names: **No names by default, shown on hover/selected/no art.** "This, but the default should be names always visible, with a toggle to make it behave as you described."
- ui-split, resizable library column: **Yes, first version.**
- ui-play, settings button + changing main button: **Yes, first version.**
- ui-hltb: **Keep HowLongToBeat for later; show only playtime until then.**
- ui-run: **Merge: verdict in the Play bar, details on click.**
- ui-desc: **Text, images and GIFs inline; videos as a thumbnail that plays in the media viewer.**
- ui-video: **GStreamer.**
- ui-news: **Show only when there's news.**
- ui-social: **Later, as a slim strip.** "The big section can be turned into the reviews list, with more reviews loading as user scrolls, Steam-style. It should have some filtering system too."
- ui-tint: **Background only; buttons keep your accent colour.**
- ui-hero: **SteamGridDB 16:9 first, then the store hero, then a screenshot.**
- ui-sticky: **Yes, first version.**
- ui-info: **All ten** (size/folder, store and owned-twice choice, runner, playtime/last played, release date, developer/publisher, genres/tags, ProtonDB/Deck/anti-cheat badges, links, completion status and your rating). "Also a 5 star rating, with 10 options (half stars), based on aggregated ratings."
- ui-clips: **Viewer in v1, instant replay later.** "I need a clipping system, that records the games and allows users to take clips. You should look into GPU Screen Recorder for how to make it optimized, and if you can optimize it even more then so be it. There should be recording settings available too, with some presets for non-technical users."

## Follow-ups from round 1
- f-emu: **Emulators and ROMs later, together.**
- f-order: **Build order sounds good.**
- f-epicgog: **External tools first (legendary, gogdl), swapped for Rust later.**
- f-twintail: **v1 calls Twintail like GSet does; later Ludrift does its job itself.**
- f-steam: **Ludrift's packages depend on 32-bit drivers and controller rules, and the wizard checks them.**
- f-migrate, move games into Ludrift: **Yes, first version.** "I want everything to be contained in one place. Emulator(s) + games should be in the same place, Launchers + Games should be in the same place, everything should be together to whatever makes it work. For example, there should be a folder containing Steam, Itch.io, and a PC_Games folder containing the games from both. This way all games are in a single place. For emulators there should be folders like Nintendo, which could contain folders like GameBoyAdvance and 3DS. And in GameBoyAdvance there could be an mGBA folder as well as a Games folder with all the mGBA games, maybe even a Patches folder with patches for the game, and even a Cheats folder....I think you got it."
- f-akshop: **One list by price, no labels.**
- f-seed: **Stop seeding when done by default, with a setting to seed.**
- f-cover: **Covers are in.**
- f-igdb: **Users can add their own IGDB keys (optional); store data works without them.**

## Anything else
- x-other: (not answered)
