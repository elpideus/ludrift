# Ludrift brand kit

The final logo (Pip L: a die whose five pips form an L), the desktop icons, the colours and the
guidelines. Open `guidelines.html` first: it shows how everything is meant to be used.

## Files

```
guidelines.html                   One self-contained page: logo, versions, clear space, colour, type, voice, do and don't.
README.md                         This file.

logo/svg/                         20 files: 5 forms x 4 colours.
  ludrift-symbol-<colour>.svg         The symbol (the refined master die). Use from 33 px up.
  ludrift-symbol-small-<colour>.svg   The small cut. Use at 16 to 32 px only.
  ludrift-horizontal-<colour>.svg     Symbol + wordmark side by side. The default lockup.
  ludrift-stacked-<colour>.svg        Symbol above the wordmark.
  ludrift-wordmark-<colour>.svg       The hand-drawn "Ludrift" on its own.
    <colour> = mint (#8fd9a8) | black (#0e0e0e) | white (#ffffff) | current (fill="currentColor", for the app to tint)
logo/png/                         30 files: every mint, black and white SVG at 512 and 1024 px on the long side, transparent.
                                  (No PNG for "current": a PNG cannot follow a colour.)

icons/hicolor/<n>x<n>/apps/ludrift.png    n = 16, 22, 24, 32, 48, 64, 128, 256, 512. Desktop-entry icon.
icons/hicolor/scalable/apps/ludrift.svg   The same icon as SVG.
icons/hicolor/symbolic/apps/ludrift-symbolic.svg   Single colour, 16 x 16, for symbolic icon themes.
icons/source/                     The SVGs the PNGs are rendered from (ludrift-icon.svg for 48 px and up,
                                  ludrift-icon-16/22/24/32.svg for the small sizes).

colors/colors.json                Brand colours (with RGB and approximate CMYK), the dark and light app palettes,
                                  the role of each token and the computed contrast ratios.
colors/colors.css                 The same as CSS variables: --ld-ground, --ld-island, … and --ld-brand-mint, ….
                                  Dark by default; light with data-theme="light" or when the system prefers light.

tools/build.py                    Builds everything above.
tools/geometry.py                 The symbol, the small cut, the pixel-snapped icon cuts and the wordmark letters.
tools/palette.py                  Colours, contrast checks (it refuses to build if a text colour fails AA), JSON and CSS.
tools/guidelines.py               Writes guidelines.html.
```

## Regenerate

From `branding/kit/`:

```sh
python3 tools/build.py
```

Needs Python 3 and `rsvg-convert` (librsvg). No network: the guidelines page loads the Figtree font from
fonts.googleapis.com when it is viewed, not when it is built. The geometry lives only in `tools/`; the
exploration files in `branding/logos/` are not read.

To check the result with the logo-design skill (optional):

```sh
python3 <skill>/scripts/svg_audit.py $(find . -name '*.svg')
```

## Decisions worth knowing

- **One outline per shape.** The die is one path with five holes wound the other way; every wordmark letter is
  one outline drawn from lines and arcs, with no overlapping parts. The files render the same under the
  non-zero and the even-odd fill rules, so cutting, embroidery and icon tools get clean shapes. The merged
  wordmark was checked pixel for pixel against the earlier version.
- **Logo files are cropped tight.** There is no padding in the viewBox; the clear space (one pip, x = 42 units
  on the 196-unit die) is a layout rule, described in the guidelines.
- **App icon.** It is the solid mint die of the master. On the icon the pips are drawn in near-black on the die
  instead of being cut out, so it looks the same on dark and light desktops (cut-out pips would turn white on
  a light panel). The die is enlarged to 216/256 of the canvas to sit well among other app icons.
- **16 to 32 px icons** use the small cut redrawn on each size's pixel grid: die edges and pip edges land on
  whole pixels. At 16, 22 and 24 px the pips touch, so the L reads as one stroke; at 32 px the pips are 6 px
  with 2 px gaps, the same pip size as at 24 px.
- **Symbolic icon** is in `hicolor/symbolic/apps/`, the location GNOME uses. The hicolor theme also searches
  `scalable/apps/`, so moving it there would work too. Its colour (#2e3436) is replaced by the theme.
- **Light palette** (proposed): ground #eeeeee, flyout #fafafa, island #f6f6f6, card #fbfbfb, control #ffffff,
  hover #efefef, edge #d4d4d4, text #1b1b1b, text_dim #5c5c5c, accent #267046 (deep mint), on_accent #ffffff.
  In light themes the ground is the darkest surface and hover darkens. Text, dim text and accent pass WCAG AA on
  every surface in both themes; edges are about 1.3:1 in both, as decoration only.
- **Type.** The app uses the desktop's sans-serif. For the website and docs: **Figtree** (Google Fonts, SIL OFL),
  geometric like the wordmark but softer and more open at small sizes: calm and sturdy, friendly without being cute.
- **Not done here:** trademark search, print proofs (the CMYK values are a plain conversion, no Pantone match),
  PDF masters, a web favicon/PWA set (the skill's `export_variants.py --web-icons` can make one from
  `logo/svg/ludrift-symbol-mint.svg` with `--favicon-source logo/svg/ludrift-symbol-small-mint.svg`).
