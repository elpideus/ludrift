# Ludrift logo concepts

First round of logo exploration for Ludrift: 31 concepts, the 10 strongest with 3 variations each
(Pip L, which the user liked, has 9 and a refined master; see below).
Nothing here is final. It is a longlist to react to and pick a direction from.

## What is where

- `concepts/NN-slug/mark.svg`: the symbol, on a 256 x 256 canvas, in one colour (`#0e0e0e`).
- `concepts/NN-slug/lockup.svg`: the symbol next to the "Ludrift" wordmark (height 256).
- `concepts/NN-slug/wordmark.svg`: only for the wordmark-led concepts (09, 10, 11, 30).
- `concepts/NN-slug/variations/`: only for the top 10, as `a-…`, `b-…` and `c-…`, each with a `-mark.svg` and a `-lockup.svg`.
- `concepts.json`: id, slug, name, mark type, the idea in plain words, `top10`, and every file with a label.
- `sheets/`: PNG review sheets:
  - `all-dark.png`: every concept on the app's dark ground (symbol in the mint accent, lockup in text grey)
  - `all-light.png`: every concept on light, one colour
  - `small-sizes.png`: true 16 px and 32 px renders on dark and light, plus the 16 px render magnified
  - `accent-hues.png`: every symbol in single hues, because the app can follow the system accent
  - `top10-overview.png`: the ten picks side by side, greyscale (made with the logo-design skill's `concept_sheet.py`)
  - `top10/NN-slug.png`: one sheet per top-10 concept with its variations
  - `pip-l-icon-sizes.png`: Pip L and its best cuts at 16, 24, 32, 48, 64, 128 and 256 px on dark and light
  - `pip-l-lockups.png`: every Pip L lockup side by side
- `tools/`: the Python that draws everything (see below).

## Process

1. **Brief.** Ludrift is one calm place for every store, runner and tool on Linux. Name: ludus (play) + drift
   (moving smoothly; everything drifting into one place). Adjectives: calm, clean, unified, modular, open.
   Look: the "Islands" interface (rounded panels on a dark ground) with a pastel mint accent.
2. **Clichés to avoid.** Controllers and D-pads drawn literally, aggressive angles, RGB gradients, pixel art,
   penguins, terminal `>_` icons, shields and lightning. Also stay clear of other brands: Steam, Epic, GOG,
   Lutris, Heroic, Playnite, Bottles, Tux, Arch, CachyOS, Xbox, PlayStation shapes (triangle/circle/cross/square
   set), Nintendo, the Microsoft four squares, Google Photos' pinwheel, Ubuntu's ring, and Linux Mint's
   letters knocked out of a green rounded square.
3. **Longlist.** About 50 one-line ideas across lettermarks, wordmarks, abstract and geometric symbols, islands and
   bento tiles, play ideas in abstract form, drift and flow, and "many into one". The 31 most distinct were built.
   Ideas that read as something else (a three-comma swirl, a pinwheel, a cursive loop that read as "dL", a comet
   with an unfortunate reading, a cradle that read as a person icon) were dropped.
4. **Build.** Every mark is drawn from exact primitives (rectangles, rounded and smoothed corners, circular arcs,
   annular sectors, constant-width strokes along lines and arcs), with clean angles (0/30/45/60/90 degrees).
   No fonts, no raster, no filters, no masks. The "Ludrift" wordmark is a custom geometric sans drawn in
   `tools/wordmark.py`: stems 15.5, x-height 0.72, overshoots on round letters.
5. **Test and refine.** Each round was rendered and looked at; then the files were checked with the logo-design
   skill's `svg_audit.py`. The final set scores 91 to 100 and has no warnings or failures (near-miss angles
   were snapped, two off-centre marks recentred). Small sizes, one colour, reversed and accent hues are on the
   sheets.

## Pip L (06): refined, with extra variations

The user liked Pip L, so it got a refinement pass and six more variations (`d` to `i`, next to the original
`a` to `c`).

**Refinement of the master** (`concepts/06-pip-l/mark.svg`): six pip size, gap and corner settings were
compared at true 16 / 24 / 32 / 64 px. The chosen spec is a 196-unit die with a 48-unit smoothed corner radius
(about 25 %, a tile shape like the app's islands but still clearly a die), pips of radius 21 on an exact 52-unit
grid. That gives 10-unit gaps between pips and a 25-unit margin to the die edge (the same margin at the rounded
corners). The pips sit on a true 3 x 3 die grid, so it stays a believable die; they are bigger than in the first
draft, so the L holds as a dotted stroke at 24 px and up. Below that, use the small-size cut.

**Variations** (`concepts/06-pip-l/variations/`): a three large pips, b outlined die, c square pips,
d accent corner pip (two-tone), e island tile (#171717 tile with mint pips), f small-size cut for 16-32 px,
g tilted 15 degrees (mid-roll), h stencil cut (one bridged L slot, no loose islands, for cutting and engraving),
i pips only. Sheets: `sheets/pip-l-icon-sizes.png` (16 to 256 px on dark and light),
`sheets/pip-l-lockups.png`, `sheets/top10/06-pip-l.png`.

**Recommendation.** Make the refined master the primary mark. It is one colour, so it follows any system
accent, reverses cleanly, and the pips are real holes, so it sits on any background. Pair it with two companions
instead of choosing a different primary:
- **f, the small-size cut**, for favicons and anything at 32 px or below: the die fills the canvas and the pips
  nearly touch, so at 16 px the L reads as one stroke.
- **e, the island tile**, as the app icon: the die becomes one of the app's own panels with the mint pips, which
  is the product's look in one square.

The accent pip (d) is a nice detail for marketing, but it needs two colours and the accent has to change between
dark and light grounds (mint on the dark die, deep green on the light die), so it is weaker as the primary. One
production note: on dark grounds the dark pip holes look slightly smaller (irradiation), so a dark-mode master
could open the pips by about 1 unit.

## Regenerate

From `branding/logos/` (needs Python 3, Pillow and `rsvg-convert` from librsvg):

```sh
python3 tools/build.py        # all SVGs and concepts.json
python3 tools/sheets.py       # all PNG sheets except the top-10 overview
```

`python3 tools/build.py 07 12` rebuilds only those concepts (concepts.json is left alone);
`python3 tools/sheets.py dark small` renders only some sheets (`dark`, `light`, `small`, `hues`, `top10`, `pip`).

Optional, with the logo-design skill installed (`SKILL=<path to the skill folder>`):

```sh
python3 $SKILL/scripts/svg_audit.py $(find concepts -name '*.svg')
python3 $SKILL/scripts/concept_sheet.py <ten mark.svg> --lockups <ten lockup.svg> \
    --names … --notes … --recommend 1 --greyscale -o sheets/top10-overview.png
```

## Notes for production (later, for the chosen direction only)

- Shapes in one `<path>` overlap and rely on the default non-zero fill rule to render as one silhouette (knockouts
  use `fill-rule="evenodd"`). This renders correctly everywhere, but before delivery run a boolean union in a
  vector editor so the master has one clean outline.
- One master colour (`#0e0e0e`); the two-tone variations (06d, 23c) use `#8fd9a8` for the accent, and the
  Pip L island tile (06e) uses `#171717` for the tile. Colour, a
  thinned reversed version, small-size cuts and the icon set belong to the kit for the chosen direction.
- This is not trademark clearance. Before adopting a mark, do a trademark search and a reverse image search.
