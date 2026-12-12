"""Generate guidelines.html: one self-contained page (inline CSS and SVG; the only external
request is the Figtree font from fonts.googleapis.com)."""
import html
import build as B
import geometry as G
import palette as P

FONT = "Figtree"

CSS = r"""
:root { --logo: var(--ld-brand-mint); --radius-island: 18px; --radius-card: 12px; }
[data-theme="light"] { --logo: var(--ld-brand-near-black); }
* { box-sizing: border-box; }
html { background: var(--ld-ground); }
body { margin: 0; background: var(--ld-ground); color: var(--ld-text);
  font: 400 16px/1.6 "Figtree", system-ui, sans-serif; -webkit-font-smoothing: antialiased; }
.wrap { max-width: 1060px; margin: 0 auto; padding: 72px 32px 112px; }
header.top { display: flex; flex-direction: column; gap: 28px; padding: 24px 0 8px; }
header.top .lockup { width: min(440px, 80vw); color: var(--logo); }
.tagline { font-size: 22px; font-weight: 500; margin: 0; }
.meta { color: var(--ld-text-dim); font-size: 14px; margin: 0; }
nav.toc { display: flex; flex-wrap: wrap; gap: 6px 18px; margin-top: 8px; font-size: 14px; }
nav.toc a { color: var(--ld-text-dim); text-decoration: none; }
nav.toc a:hover { color: var(--ld-text); }
section { margin-top: 104px; }
.label { font-size: 13px; font-weight: 600; letter-spacing: .08em; text-transform: uppercase; color: var(--ld-text-dim); margin: 0 0 10px; }
h2 { font-size: 30px; font-weight: 600; line-height: 1.2; margin: 0 0 18px; letter-spacing: -.01em; }
h3 { font-size: 17px; font-weight: 600; margin: 0 0 6px; }
p { margin: 0 0 12px; max-width: 64ch; }
.dim { color: var(--ld-text-dim); }
.small { font-size: 14px; }
code, .mono { font-family: ui-monospace, "SFMono-Regular", "DejaVu Sans Mono", monospace; font-size: .92em; }
.island { background: var(--ld-island); border-radius: var(--radius-island); padding: 28px; }
.card { background: var(--ld-card); border: 1px solid var(--ld-edge); border-radius: var(--radius-card); padding: 22px; }
.grid { display: grid; gap: 16px; }
.g2 { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.g3 { grid-template-columns: repeat(3, minmax(0, 1fr)); }
.g4 { grid-template-columns: repeat(4, minmax(0, 1fr)); }
.span2 { grid-column: span 2; }
@media (max-width: 820px) { .span2 { grid-column: auto; } }
.voice-intro { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 2fr); gap: 36px; }
@media (max-width: 820px) { .voice-intro { grid-template-columns: minmax(0, 1fr); } }
@media (max-width: 820px) { .g2, .g3, .g4 { grid-template-columns: minmax(0, 1fr); } }
.logo { color: var(--logo); display: block; }
.stage { display: flex; align-items: center; justify-content: center; min-height: 180px; padding: 18px 8px; }
.stage svg { max-width: 100%; height: auto; }
.meaning { display: grid; grid-template-columns: 260px minmax(0, 1fr); gap: 40px; align-items: center; }
@media (max-width: 820px) { .meaning { grid-template-columns: minmax(0, 1fr); } }
.construct { color: var(--ld-text-dim); }
.construct .die { fill: var(--logo); }
.construct .guide { stroke: var(--ld-text-dim); stroke-width: .8; stroke-dasharray: 3 3; fill: none; opacity: .8; }
.tile { border-radius: var(--radius-card); border: 1px solid var(--ld-edge); display: flex; align-items: center; justify-content: center; height: 150px; }
.tile svg { width: 72px; height: 72px; }
.tiles-caption { margin-top: 10px; font-size: 14px; }
table { width: 100%; border-collapse: collapse; font-size: 14px; }
th, td { text-align: left; padding: 9px 10px; border-bottom: 1px solid var(--ld-edge); vertical-align: middle; }
th { color: var(--ld-text-dim); font-weight: 600; }
tr:last-child td { border-bottom: 0; }
.sw { width: 28px; height: 28px; border-radius: 8px; border: 1px solid var(--ld-edge); display: inline-block; vertical-align: middle; }
.brand-sw { height: 110px; border-radius: var(--radius-card); border: 1px solid var(--ld-edge); margin-bottom: 12px; }
.pass { color: var(--ld-text); }
.ok { display: inline-block; min-width: 3.4em; }
.voice-rules { counter-reset: r; list-style: none; padding: 0; margin: 0; display: grid; gap: 10px; }
.voice-rules li { counter-increment: r; display: grid; grid-template-columns: 2em minmax(0, 1fr); }
.voice-rules li::before { content: counter(r); color: var(--ld-accent); font-weight: 600; }
.ex { display: grid; gap: 10px; align-content: start; }
.ex .before { color: var(--ld-text-dim); text-decoration: line-through; text-decoration-thickness: 1px; }
.ex .tag { font-size: 12px; font-weight: 600; letter-spacing: .06em; text-transform: uppercase; color: var(--ld-text-dim); }
.msg { background: var(--ld-flyout); border: 1px solid var(--ld-edge); border-radius: 10px; padding: 14px 16px; }
.btns { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
.btn { font: 500 13px/1 "Figtree", system-ui, sans-serif; padding: 8px 12px; border-radius: 8px;
  background: var(--ld-control); color: var(--ld-text); border: 1px solid var(--ld-edge); }
.btn.primary { background: var(--ld-accent); color: var(--ld-on-accent); border-color: transparent; }
.dodont { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; }
@media (max-width: 820px) { .dodont { grid-template-columns: minmax(0, 1fr); } }
.dodont ul { margin: 0; padding-left: 1.1em; display: grid; gap: 6px; }
.misuse { display: grid; grid-template-columns: repeat(6, minmax(0, 1fr)); gap: 12px; margin-top: 16px; }
@media (max-width: 820px) { .misuse { grid-template-columns: repeat(3, minmax(0, 1fr)); } }
.misuse figure { margin: 0; }
.misuse .tile { height: 110px; }
.misuse .tile svg { width: 56px; height: 56px; }
.misuse figcaption { font-size: 13px; margin-top: 8px; color: var(--ld-text-dim); }
.typesample { font-family: "Figtree", system-ui, sans-serif; }
.typesample .big { font-size: 40px; font-weight: 600; line-height: 1.15; letter-spacing: -.015em; }
.typesample .mid { font-size: 20px; font-weight: 500; }
.toggle { position: fixed; top: 18px; right: 18px; z-index: 5; font: 500 13px/1 "Figtree", system-ui, sans-serif;
  padding: 9px 14px; border-radius: 999px; background: var(--ld-control); color: var(--ld-text);
  border: 1px solid var(--ld-edge); cursor: pointer; }
.toggle:hover { background: var(--ld-hover); }
.toggle:focus-visible, a:focus-visible { outline: 2px solid var(--ld-accent); outline-offset: 2px; }
footer { margin-top: 112px; color: var(--ld-text-dim); font-size: 13px; }
@media print { .toggle { display: none; } }
"""

JS = r"""
(function () {
  var root = document.documentElement, btn = document.getElementById('theme');
  function label() { btn.textContent = root.getAttribute('data-theme') === 'light' ? 'Dark' : 'Light'; }
  btn.addEventListener('click', function () {
    root.setAttribute('data-theme', root.getAttribute('data-theme') === 'light' ? 'dark' : 'light');
    label();
  });
  label();
})();
"""


def esc(s):
    return html.escape(s, quote=True)


def svg(parts, vb, title, cls="logo", style="", fills=None):
    x, y, w, h = vb
    body = ""
    for ident, s in parts.items():
        fill = (fills or {}).get(ident, "currentColor")
        body += f'<path fill="{fill}" d="{s.d}"/>'
    st = f' style="{style}"' if style else ""
    return (f'<svg class="{cls}" viewBox="{G.f(x)} {G.f(y)} {G.f(w)} {G.f(h)}"{st} role="img" '
            f'aria-label="{esc(title)}">{body}</svg>')


def sym():
    parts, vb = B.symbol()
    return parts, vb


# ------------------------------------------------------------------ sections

def header():
    parts, vb = B.horizontal()
    return f"""
<header class="top">
  {svg(parts, vb, "Ludrift", cls="logo lockup")}
  <p class="tagline">All your games, one calm place.</p>
  <p class="meta">Brand guidelines · version 1 · December 2026</p>
  <nav class="toc" aria-label="Sections">
    <a href="#logo">Logo</a><a href="#versions">Versions</a><a href="#space">Clear space and size</a>
    <a href="#colour">Colour</a><a href="#type">Type</a><a href="#voice">Voice</a><a href="#rules">Do and don't</a><a href="#files">Files</a>
  </nav>
</header>"""


def construction_svg():
    holed, _, body = G.pip_l(**G.MASTER)
    off = (256 - G.MASTER["die"]) / 2
    holed = holed.moved(1, -off, -off)
    lines = ""
    for v in (46, 98, 150):
        lines += f'<line class="guide" x1="{v}" y1="-14" x2="{v}" y2="210"/><line class="guide" x1="-14" y1="{v}" x2="210" y2="{v}"/>'
    # pip-diameter marker (x) on the top-left pip
    marker = ('<line x1="25" y1="-22" x2="67" y2="-22" stroke="currentColor" stroke-width="1.2"/>'
              '<line x1="25" y1="-27" x2="25" y2="-17" stroke="currentColor" stroke-width="1.2"/>'
              '<line x1="67" y1="-27" x2="67" y2="-17" stroke="currentColor" stroke-width="1.2"/>'
              '<text x="46" y="-30" font-size="12" text-anchor="middle" fill="currentColor" font-family="Figtree, sans-serif">x</text>')
    return (f'<svg class="construct" viewBox="-24 -44 244 260" width="260" role="img" '
            f'aria-label="Construction: five pips on a three by three grid form an L">'
            f'<path class="die" d="{holed.d}"/>{lines}{marker}</svg>')


def logo_section():
    return f"""
<section id="logo">
  <p class="label">The logo</p>
  <h2>A die whose five pips form an L.</h2>
  <div class="island meaning">
    <div>{construction_svg()}</div>
    <div>
      <p><strong>Ludrift</strong> is <em>ludus</em> (Latin: play) and <em>drift</em> (moving freely, with no lock-in).
         Say it LOO-drift.</p>
      <p>Dice were the Romans' game. Five pips on a true three-by-three die grid spell the L of Ludrift:
         a die you have seen a thousand times, holding a letter you have not noticed before.</p>
      <p>The die is solid and still. Stores, runners and settings come and go around it.
         That is the promise: all your games, one calm place.</p>
      <p class="dim small">Construction: die 196 units with a smoothed 48-unit corner (the same family of shape as the app's islands).
         Pips are 42 units wide (one <strong>x</strong>) on a 52-unit grid, 25 units from the edge.</p>
    </div>
  </div>
</section>"""


def versions_section():
    forms = [
        ("Horizontal lockup", B.horizontal, "The default. Website header, README, About dialog, anywhere with width."),
        ("Stacked lockup", B.stacked, "Square or tall spaces: splash screens, social posts, a page footer."),
        ("Symbol", B.symbol, "App icon, avatars, the title bar. From 33 px up. Use alone when the name is already visible."),
        ("Small cut", B.symbol_small, "16 to 32 px only: favicons, tray and panel icons, small toolbars. The pips nearly touch, so the L reads as one stroke."),
        ("Wordmark", B.wordmark_only, "When the symbol is already on screen nearby, or in text-heavy places. Never retype it."),
    ]
    cards = ""
    for idx, (name, fn, use) in enumerate(forms):
        parts, vb = fn()
        w = 300 if vb[2] > vb[3] * 1.5 else (150 if vb[2] > vb[3] * 0.9 and name != "Stacked lockup" else 170)
        cards += f"""
    <div class="card{' span2' if idx == 0 else ''}"><div class="stage">{svg(parts, vb, name, style=f"width:{w + (80 if idx == 0 else 0)}px")}</div>
      <h3>{name}</h3><p class="dim small">{use}</p></div>"""
    s_parts, s_vb = B.symbol()
    tiles = [
        ("Mint", "On dark grounds, outside the app: the website, README, store pages.",
         "background:#0e0e0e", "#8fd9a8"),
        ("Near-black #0e0e0e", "On light grounds: print, light pages, documents.",
         "background:#f5f5f5;border:1px solid var(--ld-edge)", "#0e0e0e"),
        ("White", "On photos and colour fields where mint would fight the image.",
         "background:linear-gradient(135deg,#3d5a78,#6b4f6e)", "#ffffff"),
        ("currentColor", "Inside the app. It takes the system accent; mint is the fallback.",
         "background:#171717", None),
    ]
    tcells = ""
    for name, use, bg, fill in tiles:
        if fill:
            inner = svg(s_parts, s_vb, name, cls="", fills={"symbol": fill})
        else:
            inner = "".join(svg(s_parts, s_vb, f"Symbol in {c}", cls="", fills={"symbol": c}, style="width:46px;height:46px;margin:0 5px")
                            for c in ("#8fd9a8", "#7ab8f5", "#f2b866"))
        tcells += f"""
    <div><div class="tile" style="{bg}">{inner}</div>
      <p class="tiles-caption"><strong>{name}</strong><br><span class="dim">{use}</span></p></div>"""
    return f"""
<section id="versions">
  <p class="label">Versions</p>
  <h2>Five forms, four colours.</h2>
  <div class="grid g3">{cards}
  </div>
  <h3 style="margin-top:40px">Colour versions</h3>
  <p class="dim">Every form comes in all four. Pick by the ground it sits on, not by taste.</p>
  <div class="grid g4" style="margin-top:14px">{tcells}
  </div>
</section>"""


def space_section():
    parts, vb = B.horizontal()
    x = B.X_UNIT
    X0, Y0, W, H = vb
    pad = x
    marker = (f'<rect x="{-pad}" y="{-pad}" width="{W + 2 * pad}" height="{H + 2 * pad}" fill="none" '
              f'stroke="var(--ld-text-dim)" stroke-dasharray="6 6" stroke-width="1.5"/>'
              f'<circle cx="{-pad / 2}" cy="{-pad / 2}" r="{x / 2}" fill="none" stroke="var(--ld-accent)" stroke-width="2"/>'
              f'<text x="{-pad / 2}" y="{-pad / 2 + 6}" font-size="18" text-anchor="middle" fill="var(--ld-accent)" '
              f'font-family="Figtree, sans-serif">x</text>')
    body = "".join(f'<path fill="currentColor" d="{s.d}"/>' for s in parts.values())
    diagram = (f'<svg class="logo" viewBox="{-pad - 6} {-pad - 6} {W + 2 * pad + 12} {H + 2 * pad + 12}" '
               f'style="width:min(560px,100%)" role="img" aria-label="Clear space: one pip diameter on every side">'
               f'{marker}{body}</svg>')
    sp, svb = B.symbol(); smp, smvb = B.symbol_small(); hp, hvb = B.horizontal()
    actual = (f'<div style="display:flex;align-items:flex-end;gap:28px;flex-wrap:wrap;margin-top:8px">'
              f'<div>{svg(smp, smvb, "Small cut at 16 px", style="width:16px;height:16px")}<div class="small dim">16 px</div></div>'
              f'<div>{svg(sp, svb, "Symbol at 33 px", style="width:33px;height:33px")}<div class="small dim">33 px</div></div>'
              f'<div>{svg(hp, hvb, "Horizontal lockup at 24 px high", style="height:24px;width:auto")}<div class="small dim">24 px high</div></div>'
              f'</div>')
    rows = [
        ("Small cut", "16 px", "5 mm", "Only up to 32 px."),
        ("Symbol", "33 px", "8 mm", "Below 33 px, use the small cut."),
        ("Horizontal lockup", "24 px high (75 px wide)", "6 mm high", "The wordmark's capitals are then 11 px."),
        ("Stacked lockup", "48 px high", "12 mm high", ""),
        ("Wordmark", "14 px high", "4 mm high", ""),
    ]
    tr = "".join(f"<tr><td>{a}</td><td>{b}</td><td>{c}</td><td class='dim'>{d}</td></tr>" for a, b, c, d in rows)
    return f"""
<section id="space">
  <p class="label">Clear space and minimum size</p>
  <h2>Leave one pip of air.</h2>
  <div class="grid g2">
    <div class="island"><div class="stage">{diagram}</div>
      <p class="dim small">Clear space is <strong>x</strong> on every side, where x is the width of one pip. It scales with the logo.
      Nothing else enters this zone: no text, no edges, no other marks.</p>
      <p class="label" style="margin-top:22px">Minimum sizes, at actual size</p>{actual}</div>
    <div class="island">
      <table><thead><tr><th>Form</th><th>Screen</th><th>Print</th><th></th></tr></thead><tbody>{tr}</tbody></table>
    </div>
  </div>
</section>"""


def palette_table():
    rows = ""
    for k in P.DARK:
        d, l = P.DARK[k], P.LIGHT[k]
        rows += (f'<tr><td><code>{k}</code></td><td class="dim">{P.ROLES[k]}</td>'
                 f'<td><span class="sw" style="background:{d}"></span> <code>{d}</code></td>'
                 f'<td><span class="sw" style="background:{l}"></span> <code>{l}</code></td></tr>')
    return (f'<table><thead><tr><th>Token</th><th>Use</th><th>Dark (default)</th><th>Light</th></tr></thead>'
            f'<tbody>{rows}</tbody></table>')


def contrast_summary():
    rows = ""
    for fg, label in (("text", "Text"), ("text_dim", "Dim text"), ("accent", "Accent as text")):
        dk = P.checks(P.DARK)[fg]; lt = P.checks(P.LIGHT)[fg]
        rows += (f"<tr><td>{label}</td><td>{min(dk.values()):.1f} to {max(dk.values()):.1f}</td>"
                 f"<td>{min(lt.values()):.1f} to {max(lt.values()):.1f}</td></tr>")
    rows += (f"<tr><td>On accent</td><td>{P.checks(P.DARK)['on_accent']['accent']:.1f}</td>"
             f"<td>{P.checks(P.LIGHT)['on_accent']['accent']:.1f}</td></tr>")
    rows += "<tr><td>Edge</td><td>about 1.3</td><td>about 1.3</td></tr>"
    return (f'<table><thead><tr><th>Against every surface</th><th>Dark</th><th>Light</th></tr></thead>'
            f'<tbody>{rows}</tbody></table>')


def colour_section():
    brand = ""
    for k, v in P.BRAND.items():
        cm = P.cmyk(v["hex"]); r = P.rgb(v["hex"])
        brand += f"""
    <div><div class="brand-sw" style="background:{v['hex']}"></div>
      <h3>{k.replace('_', ' ').capitalize()}</h3>
      <p class="small"><code>{v['hex']}</code> · RGB {r[0]} {r[1]} {r[2]} · CMYK {cm[0]} {cm[1]} {cm[2]} {cm[3]}</p>
      <p class="dim small">{v['use']}</p></div>"""
    pairs = [
        ("Mint on ground #0e0e0e", P.contrast("#8fd9a8", "#0e0e0e"), "Use."),
        ("Mint on island #171717", P.contrast("#8fd9a8", "#171717"), "Use."),
        ("Near-black on #f5f5f5", P.contrast("#0e0e0e", "#f5f5f5"), "Use."),
        ("White on #0e0e0e", P.contrast("#ffffff", "#0e0e0e"), "Use."),
        ("Mint on #f5f5f5", P.contrast("#8fd9a8", "#f5f5f5"), "Avoid: too faint. Use near-black."),
    ]
    pr = "".join(f"<tr><td>{a}</td><td>{b:.1f} : 1</td><td class='dim'>{c}</td></tr>" for a, b, c in pairs)
    return f"""
<section id="colour">
  <p class="label">Colour</p>
  <h2>Neutral greys, one mint.</h2>
  <p class="dim">The interface is quiet neutral grey; the accent carries all the colour. Greys are pure (R = G = B), never tinted.
     Inside the app the accent follows the system accent; mint is the fallback and the brand colour outside the app.</p>
  <div class="grid g4" style="margin-top:18px">{brand}
  </div>
  <div class="island" style="margin-top:28px"><h3>App palette</h3>{palette_table()}</div>
  <div class="grid g2" style="margin-top:16px">
    <div class="island"><h3>Contrast (WCAG 2.x)</h3>{contrast_summary()}</div>
    <div class="island"><h3>Logo on grounds</h3>
      <table><thead><tr><th>Pair</th><th>Contrast</th><th></th></tr></thead><tbody>{pr}</tbody></table></div>
  </div>
  <p class="dim small" style="margin-top:14px">Contrast is WCAG 2.x. In both themes, text, dim text and accent pass AA (4.5:1) on every surface.
     Edges are hairlines for decoration: a control must also differ by fill or label, never by its border alone.
     CMYK values are a plain conversion; proof before printing.</p>
</section>"""


def type_section():
    return f"""
<section id="type">
  <p class="label">Type</p>
  <h2>The desktop's font in the app, Figtree on the web.</h2>
  <div class="grid g3">
    <div class="card"><h3>Wordmark</h3>
      <p class="dim small">Drawn by hand, not a font. Use the files; never type the name in its place.</p></div>
    <div class="card"><h3>In the app</h3>
      <p class="dim small">The desktop's sans-serif, from fontconfig. Ludrift looks like part of the user's system, not a guest in it.</p></div>
    <div class="card"><h3>Website and docs: Figtree</h3>
      <p class="dim small">Geometric like the wordmark but softer and more open at small sizes: calm and sturdy, friendly without being cute.
      Google Fonts, SIL Open Font License. 400 for text, 500 for interface, 600 for headings. Code: the system monospace.</p></div>
  </div>
  <div class="island typesample" style="margin-top:16px">
    <p class="big">All your games, one calm place.</p>
    <p class="mid">Steam, Epic, GOG and your own runners, in one library.</p>
    <p class="dim">Every setting is one click deeper. Nothing is hidden, and nothing changes without you.</p>
    <p class="mono dim small">~/.local/share/Steam/steamapps/common/Hades II</p>
  </div>
</section>"""


EXAMPLES = [
    ("A runner is missing",
     "Oops! Something went wrong while launching your game. Please try again later!",
     "Elden Ring needs Proton 9.0. It is not installed.", [("Install Proton 9.0", True), ("Choose another runner", False)]),
    ("A game failed to start",
     "Uh-oh, the game crashed :( Don't worry, these things happen sometimes!",
     "Hades II did not start. The process exited with code 1 after 2 s.", [("Show log", False), ("Try again", True)]),
    ("Library refresh",
     "Hang tight! We're fetching all your awesome games...",
     "Refreshing library. Steam done. GOG 214 of 380.<br>Then: Library refreshed. 12 games added, 1 removed.", []),
    ("An AI change waits for approval",
     "Great news! Your AI assistant has some suggestions to make your games even better!",
     "An assistant wants to change 2 settings for Cyberpunk 2077: Gamescope on, frame limit 60. Nothing changes until you approve.",
     [("Review", False), ("Reject", False), ("Approve", True)]),
    ("Empty search",
     "Hmm, we couldn't find anything! Maybe try a different search?",
     "No games in your library match “halo”.", [("Search the stores", False)]),
    ("Not enough disk space",
     "Whoa, looks like you're running out of space!",
     "Not enough space on /home. Baldur's Gate 3 needs 122 GB; 87 GB is free.", [("Choose another drive", True)]),
    ("Store sign-in expired",
     "We had trouble connecting to your Epic account. Please try again.",
     "Epic Games sign-in expired. Installed games still start; downloads and updates are paused.", [("Sign in", True)]),
    ("Buttons",
     "Let's play! · Click here to continue · Are you sure? Yes / No",
     "Play · Continue · Delete 3 saves? Delete / Keep", []),
]


def voice_section():
    cards = ""
    for title, before, after, btns in EXAMPLES:
        b = "".join(f'<span class="btn{" primary" if prim else ""}">{esc(t)}</span>' for t, prim in btns)
        cards += f"""
    <div class="card ex">
      <h3>{esc(title)}</h3>
      <div><div class="tag">Before</div><div class="before small">{esc(before)}</div></div>
      <div><div class="tag">After</div><div class="msg small">{after}{f'<div class="btns">{b}</div>' if b else ''}</div></div>
    </div>"""
    return f"""
<section id="voice">
  <p class="label">Voice</p>
  <h2>Short and quiet. Like an aircraft manual.</h2>
  <div class="island voice-intro">
    <div>
      <ol class="voice-rules">
        <li>Say exactly what is wrong. Then the fix, if there is one.</li>
        <li>Names and numbers, not adjectives: which game, which runner, how many, how long.</li>
        <li>No exclamation marks, emoji, jokes or apologies.</li>
        <li>Buttons are verbs that say what happens: Install, Play, Approve. No Yes / No.</li>
        <li>One word for one thing. A runner is always a runner.</li>
        <li>Never blame the user. Never hide the cause: the log is one click deeper.</li>
        <li>No ads, no upsells, no "new" badges. Ludrift does not sell in its own interface.</li>
      </ol>
    </div>
    <div>
      <p>Ludrift talks to people who tinker. They want the cause, the number and the next step, in that order.
         A message that is short is easier to trust.</p>
      <p class="dim">Sentence case everywhere. Full stops on sentences, none on buttons or labels.
         Units with a space: 122 GB, 2 s. Product names as their owners write them.</p>
    </div>
  </div>
  <div class="grid g2" style="margin-top:16px">{cards}
  </div>
</section>"""


def misuse_tiles():
    holed, pips, body = G.pip_l(**G.MASTER)
    off = (256 - G.MASTER["die"]) / 2
    holed = holed.moved(1, -off, -off); pips = pips.moved(1, -off, -off); body = body.moved(1, -off, -off)
    vb = "0 0 196 196"
    t = []
    t.append(("Rotated", "background:#171717",
              f'<svg viewBox="-20 -20 236 236"><g transform="rotate(15 98 98)"><path fill="#8fd9a8" d="{holed.d}"/></g></svg>'))
    t.append(("Stretched", "background:#171717",
              f'<svg viewBox="{vb}" preserveAspectRatio="none" style="width:84px;height:48px"><path fill="#8fd9a8" d="{holed.d}"/></svg>'))
    t.append(("Recoloured pips", "background:#171717",
              f'<svg viewBox="{vb}"><path fill="#8fd9a8" d="{body.d}"/><path fill="#f2b866" d="{pips.d}"/></svg>'))
    five = G.join([body] + [G.circle(c, 21, hole=True) for c in ((46, 46), (150, 46), (98, 98), (46, 150), (150, 150))])
    t.append(("Pips rearranged", "background:#171717",
              f'<svg viewBox="{vb}"><path fill="#8fd9a8" d="{five.d}"/></svg>'))
    t.append(("Mint on light", "background:#f5f5f5;border:1px solid var(--ld-edge)",
              f'<svg viewBox="{vb}"><path fill="#8fd9a8" d="{holed.d}"/></svg>'))
    t.append(("Name typed in a font", "background:#171717",
              '<span style="font:700 26px Figtree, sans-serif;color:#8fd9a8;letter-spacing:.02em">Ludrift</span>'))
    return "".join(f'<figure><div class="tile" style="{bg}">{s}</div><figcaption>{c}</figcaption></figure>' for c, bg, s in t)


def rules_section():
    return f"""
<section id="rules">
  <p class="label">Do and don't</p>
  <h2>Keep it calm.</h2>
  <div class="dodont">
    <div class="island"><h3>Do</h3><ul>
      <li>Use mint on dark grounds and near-black on light ones.</li>
      <li>Keep one pip (x) of clear space on every side.</li>
      <li>Switch to the small cut at 32 px and below.</li>
      <li>Let the app tint the logo with the system accent (<code>currentColor</code>).</li>
      <li>Scale the SVG files; never redraw or trace the logo.</li>
    </ul></div>
    <div class="island"><h3>Don't</h3><ul>
      <li>Put mint on light grounds.</li>
      <li>Recolour single pips, or add outlines, shadows, glows or gradients.</li>
      <li>Rotate, stretch, or move the pips.</li>
      <li>Type "Ludrift" in a font in place of the wordmark.</li>
      <li>Crowd the logo with badges, stickers, ads or taglines inside the clear space.</li>
    </ul></div>
  </div>
  <div class="misuse">{misuse_tiles()}</div>
</section>"""


def files_section():
    rows = [
        ("logo/svg/", "Every form in mint, black (#0e0e0e), white and currentColor. Use these."),
        ("logo/png/", "The same forms at 512 and 1024 px, transparent, for tools that cannot take SVG."),
        ("icons/hicolor/", "Desktop icons: 16 to 512 px PNGs, a scalable SVG and a symbolic icon."),
        ("colors/", "colors.json and colors.css: brand colours and both app palettes."),
        ("tools/", "The Python that builds all of the above. Run python3 tools/build.py."),
    ]
    tr = "".join(f"<tr><td><code>{a}</code></td><td class='dim'>{b}</td></tr>" for a, b in rows)
    return f"""
<section id="files">
  <p class="label">Files</p>
  <h2>Where things are.</h2>
  <div class="island"><table><tbody>{tr}</tbody></table></div>
</section>"""


def page():
    css_vars = open(__import__("os").path.join(B.KIT, "colors", "colors.css")).read()
    return f"""<!DOCTYPE html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Ludrift brand guidelines</title>
<meta name="claude:search" content="Brand guidelines for Ludrift, a Linux game launcher. It shows the logo, a die whose five pips form an L, with its versions, clear space and minimum sizes, the dark and light colour palettes with contrast figures, the type, and the short, quiet voice with before and after message examples. A dark brand book page with a light mode button.">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Figtree:wght@400;500;600;700&amp;display=swap" rel="stylesheet">
<style>
{css_vars}
{CSS}
</style>
</head>
<body>
<button class="toggle" id="theme" type="button" aria-label="Switch between dark and light">Light</button>
<main class="wrap">
{header()}
{logo_section()}
{versions_section()}
{space_section()}
{colour_section()}
{type_section()}
{voice_section()}
{rules_section()}
{files_section()}
<footer>Ludrift brand guidelines. Built by <code>branding/kit/tools/build.py</code>.</footer>
</main>
<script>{JS}</script>
</body>
</html>
"""


def write(path):
    with open(path, "w") as fh:
        fh.write(page())
