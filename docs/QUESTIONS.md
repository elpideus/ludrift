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
