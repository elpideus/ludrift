# Questions for you

Things only you can decide. Each one has my default, which is what Ludrift does until you answer.
Nothing here blocks the work: I carry on with the default.

## 1. Switching your games from GSet to Ludrift

**What I found:** your Steam games start through GSet (`/home/elpideus/.local/bin/gset %command%` in
their launch options). Ludrift's per-game settings reach a Steam game only when it starts through
`ludrift-run` instead.

**Why it matters:** you decided Ludrift won't import GSet's files. So when a game switches from GSet
to `ludrift-run`, the settings you made in GSet stop applying to it, until you set them again in
Ludrift.

**Options:**
- **A. Leave GSet games alone** until you switch each one yourself (Ludrift's game page shows a
  "Settings don't reach this game: it starts through GSet. Switch to Ludrift" button). *(my default)*
- **B. Switch all of them at once** when you're ready, with one command (`ludrift steam wrapper …
  replace_gset=true` for each game, or a "switch all" button).
- **C. Import GSet's settings after all** while switching, so nothing is lost. (You said no import in
  round 3; this is only worth reconsidering because your games use GSet today.)

**Your answer:**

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

## 8. Steam: the one launcher Ludrift can't skip

You said Ludrift should handle everything without firing the store launchers. That works for Epic, GOG
and Twintail. Most Steam games, though, refuse to start unless the Steam client is running (their DRM and
Steam's game features need it). Steam always runs as its own program, and shows a tray icon while it
runs.

- **A. Start Steam only while a Steam game runs.** Ludrift starts it in the background (no window),
  starts the game, and closes Steam a few seconds after the game quits. *(my default)*
- **B. Keep Steam running** once it was started (faster next launch, but it stays in the tray).
- **C. Try each game without Steam first** and fall back to A when it refuses. (Only DRM-free Steam games
  start this way; Ludrift remembers which ones.)

I'll also try to keep Steam's tray icon from showing while Ludrift runs it.

**Your answer:**
