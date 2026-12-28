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

## 4. Moving your existing games in: answered (12 Dec 2026)

The setup offers a one-time "move them in" step: games your own Steam or Heroic installed come into
Ludrift's folder and Ludrift's launchers, files checked instead of downloaded again. Until then Ludrift
doesn't look at them.

## 5. Ludrift-managed launchers: answered (12 Dec 2026)

Every launcher is Ludrift's own and works apart from yours: its own Steam (in `Launchers/Steam`, its
own sign-in), its own legendary and gogdl (its own Epic and GOG sign-ins), its own Twintail. Ludrift
never reads or changes your Steam or Heroic.

Changed on 24 Dec 2026: no Twintail any more. Ludrift gets those games from their makers itself, and offers
them in the Store, not in "Add a game".

## 6. Community profiles: where they live

Profiles (milestone 3) need a public place to download from and submit to. GSet's tools can already
check and bundle a folder of profiles.

- **A. A GitHub repository** (for example `ludrift-profiles`), bundled by its CI; Ludrift downloads
  the bundle, Submit opens a pull request page. *(my default; needs the repository name)*
- **B. Your own server.**

**Your answer (and the repository or address):** A, a new repository: `elpideus/ludrift-profiles`
(`gset-profiles` stays as it is). Ludrift's code goes public as `elpideus/ludrift`, so the
repository's checks can build the checker from it. *(15 Dec 2026)*

## 7. Store prices: IsThereAnyDeal key

Store comparison works now without any key (12 Dec 2026):

- **AllKeyShop** first: official stores and key resellers, in euros. It has no API; Ludrift reads the
  schema.org data its game pages carry for search engines (sturdier than reading the page layout).
- **CheapShark** when AllKeyShop has no page for a game: official stores only, in dollars, free, no key.

IsThereAnyDeal would add regional prices and price history. Its key belongs to an application, not to
each user: someone registers "Ludrift" on isthereanydeal.com and the key ships inside Ludrift.

- **A. Leave it out for now** *(my default)*.
- **B. You register Ludrift there** and put the key in `docs/QUESTIONS.md`; Ludrift adds it as a third
  source.

**Your answer:**

## 8. Steam: answered (12 Dec 2026)

**A: start Steam only while a Steam game runs, and close it afterwards.** That's what Ludrift does
(`steam play`); a Steam you started yourself stays open.

## 9. The mouse's DPI: other makers' mice

Ludrift sets the DPI of Razer mice itself, through OpenRazer's driver (28 Dec 2026). Logitech, SteelSeries
and others each speak their own language, and there is none of them here to test with.

- **A. Razer only for now** *(my default)*: with another mouse, the setting says so, and Gamescope's
  multiplier works with any mouse.
- **B. Others through libratbag**, a service many distributions have. It writes to the mouse's own memory at
  every change, so at every switch between game and desktop: that wears it.
- **C. Any mouse, by Ludrift slowing its movement itself.** It needs access to the input devices (a rule
  installed as administrator) and adds a little delay.

**Your answer:**
