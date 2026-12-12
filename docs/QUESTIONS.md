# Questions for you

Things only you can decide. Each one has my default, which is what Ludrift does until you answer.
Nothing here blocks the work: I carry on with the default.

## 1. Switching your games from GSet to Ludrift: answered (12 Dec 2026)

GSet and the old launch wrappers are retired; Ludrift handles everything. A Steam game's GSet wrapper
is replaced by `ludrift-run` (the rest of its launch options stays): automatically when Ludrift starts
Steam for that game, or for every game at once with `ludrift steam wrap-all` (Steam closed). Ludrift's
own settings then reach it; GSet's settings files aren't imported.

## 2. The logo and the brand: answered (12 Dec 2026)

Your answers are in `docs/brand-review/answers.md`. Pip L's refined master is the logo, the solid die
the app icon, the small cut for 16 to 32 px, and the logo follows the accent colour. The brand kit is
being built in `branding/kit/`.

## 3. Brand kit: three things to check

The kit is in `branding/kit/`. Its guidelines page: https://claude.ai/artifact/XcaUmA2RykmfK7MU3Rejg2

- **App icon pips are filled near-black, not cut out.** On dark panels it looks the same as the
  logo. Cut-out pips would show the panel through them (white on a light panel). *(default: filled)*
- **The light palette and the deep-mint accent (#267046) for light mode** were my proposal. They pass
  WCAG AA contrast. *(default: use them; the window already does)*
- **Minimum sizes:** symbol 33 px, small cut 16 px, horizontal lockup 24 px high. *(default: these)*

**Your answer:**

## 4. Moving your existing games into the Ludrift folder

SPEC.md wants existing games moved into `~/Games/Ludrift/PC_Games/<Store>/`. Your games are on
`/mnt/Storage/Games` (Steam, Rocket League). Moving a Steam library means closing Steam, moving the
folder and changing Steam's `libraryfolders.vdf`.

- **A. Don't move anything yet.** Ludrift reads games where they are. *(my default)*
- **B. Make `/mnt/Storage/Ludrift` the second drive's folder** (SPEC section 6) and move games there
  on the same drive (instant: a rename), Steam closed first, with a backup of Steam's file.
- **C. Leave Steam's libraries where they are forever;** only new installs go in the Ludrift folder.

**Your answer:**

## 5. Ludrift-managed launchers (setup wizard)

"Let Ludrift manage a fresh one" means Ludrift installs its own Steam and its own legendary/gogdl.
Signing in to Epic and GOG then happens in Ludrift (a browser page; you type your password there,
never me). Until you choose, Ludrift uses your existing Steam and Heroic.

- **A. Keep using the existing Steam and Heroic** for v1. *(my default)*
- **B. Ludrift-managed Epic and GOG** (its own legendary and gogdl, you sign in once), existing Steam.
- **C. Everything Ludrift-managed,** Steam included (a fresh Steam in `Launchers/`).

**Your answer:**

## 6. Community profiles: where they live

Profiles (milestone 3) need a public place to download from and submit to. GSet's tools can already
check and bundle a folder of profiles.

- **A. A GitHub repository** (for example `ludrift-profiles`), bundled by its CI; Ludrift downloads
  the bundle, Submit opens a pull request page. *(my default; needs the repository name)*
- **B. Your own server.**

**Your answer (and the repository or address):**

## 7. Store prices: IsThereAnyDeal key

Store comparison (milestone 5) reads prices from AllKeyShop and IsThereAnyDeal. IsThereAnyDeal needs a
free API key tied to an account. Default: AllKeyShop only until you add a key in Settings.

**Your answer:**

## 8. Steam: answered (12 Dec 2026)

**A: start Steam only while a Steam game runs, and close it afterwards.** That's what Ludrift does
(`steam play`); a Steam you started yourself stays open.
