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

## 2. The logo and the brand

You said you like **Pip L** (a die whose five pips form an L). It's refined now, with nine variations
(sheets in `branding/logos/sheets/`, start with `pip-l-icon-sizes.png`).

**Answer here:** https://claude.ai/artifact/Neh2CXKDcsVLtmQB4fg4dj (12 short questions: which version,
the app icon, the colour, and what Ludrift stands for). Each has my pick; skip any you don't care about.

**My defaults until you answer:** the refined master as the main logo, the dark "island tile" as the
app icon, a special small cut for 16 to 32 px, and the logo following the system accent colour (mint
outside the app). The brand kit waits for your answers on the philosophy questions.
