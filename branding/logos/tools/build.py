#!/usr/bin/env python3
"""Build every Ludrift logo concept: mark.svg, lockup.svg, variations/ and concepts.json.

    python3 tools/build.py            # from branding/logos/
"""
import json, os, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from geom import *
import concepts as C
import wordmark as wm

ROOT = os.path.dirname(HERE)
OUT = os.path.join(ROOT, "concepts")
INKC = "#0e0e0e"
ACCENT = "#8fd9a8"

# lockup proportions (viewBox height 256)
MARK_H = 140.0     # drawn height of the symbol in the lockup
CAP_H = 64.0       # cap height of the wordmark
GAP_K = 0.30       # gap between symbol and wordmark, as a fraction of MARK_H
PAD = 40.0

def layers_bbox(layers):
    return bbox_merge([s.bbox for s, _, _ in layers])

def mark_svg(layers, title, accent=False):
    body = ""
    for s, eo, role in layers:
        body += path_el(s, fill_for(role, accent), eo)
    return svg_doc(body, (0, 0, 256, 256), title)

def fill_for(role, accent):
    if role.startswith("#"):
        return role                      # fixed colour (e.g. the island tile)
    return ACCENT if (accent and role == "accent") else INKC

def lockup_svg(layers, word, title, accent=False, mark_h=MARK_H, cap_h=CAP_H):
    shape, wwidth = word[0], word[1]
    cap_units = word[2] if len(word) > 2 else 100.0
    x0, y0, x1, y1 = layers_bbox(layers)
    k = mark_h / (y1 - y0)
    if (x1 - x0) * k > mark_h * 1.3:
        k = mark_h * 1.3 / (x1 - x0)
    mw = (x1 - x0) * k
    body = '  <g id="symbol">\n'
    for s, eo, role in layers:
        t = tf(s, k, tx=PAD - x0 * k, ty=128 - (y0 + y1) / 2 * k)
        body += "  " + path_el(t, fill_for(role, accent), eo)
    body += "  </g>\n"
    kw = cap_h / 100.0
    wx = PAD + mw + GAP_K * mark_h
    base = 128 + cap_units * kw / 2
    wsh = tf(shape, kw, tx=wx, ty=base)
    body += path_el(wsh, INKC, ident="wordmark")
    width = wx + wwidth * kw + PAD
    return svg_doc(body, (0, 0, round(width, 1), 256), title)

def wordmark_only_svg(word, title):
    shape, wwidth = word[0], word[1]
    cap_units = word[2] if len(word) > 2 else 100.0
    kw = 1.0
    sh = tf(shape, kw, tx=PAD, ty=128 + cap_units / 2)
    return svg_doc(path_el(sh, INKC, ident="wordmark"), (0, 0, round(wwidth + 2 * PAD, 1), 256), title)

# ------------------------------------------------------------------ registry
DEF = wm.wm_default

REG = [
 ("01", "islands-l", "Two Islands L", "lettermark", C.islands_l, DEF,
  "An L built from two rounded panels with a gap between them, exactly like the floating islands of Ludrift's interface. Two separate pieces that clearly belong together: everything in one place."),
 ("02", "lu-ligature", "Lu Ligature", "monogram", C.lu_ligature, DEF,
  "The square corner of an L flows into the round bowl of a u, so the first two letters become one stroke: play (ludus) that starts to drift."),
 ("03", "folded-l", "Folded L", "lettermark (dimensional)", C.folded_l, DEF,
  "One band folds 90 degrees into an L, the crease shown by a clean diagonal gap: a single path that changes direction smoothly, the way Ludrift turns many sources into one flow."),
 ("04", "one-pass", "One Pass", "pictorial", C.ticket, DEF,
  "A ticket stub with notches: one admission for every store and runner. Friendly, and it reads instantly at small sizes."),
 ("05", "carousel", "Carousel", "abstract (islands)", C.carousel, DEF,
  "Three islands with the middle one in focus, like game covers being browsed: the moment of picking what to play next."),
 ("06", "pip-l", "Pip L", "lettermark / symbol", C.pip_l, DEF,
  "A die whose five pips are arranged as an L. Ludus is Latin for play, and dice were the Romans' favourite game."),
 ("07", "ramp-l", "Ramp L", "lettermark (play)", C.ramp_l, DEF,
  "A solid L whose inside corner is a smooth quarter-pipe with a ball rolling in it: play and effortless motion inside one letter."),
 ("08", "brackets", "Brackets", "abstract / lettermark", C.brackets, DEF,
  "Two L-shaped corners hold a tile between them: the L frames the game. A quiet 'everything in one place' gesture that also feels like a focus frame."),
 ("09", "tile-tittle", "Tile Tittle", "wordmark", C.mark_tittle_L, wm.wm_tile_tittle,
  "A custom lowercase wordmark whose i-dot is a small rounded tile, the same shape as the app's islands (it can take the accent colour). The symbol pairs the L with that tile."),
 ("10", "caret-caps", "Caret Caps", "wordmark", C.mark_caret_L, None,
  "Wide, calm capitals where the I is a text caret running past the cap line and baseline: Ludrift also lives in the keyboard and the terminal. The symbol is L plus caret."),
 ("11", "two-weights", "Two Weights", "wordmark", C.mark_shared_d, wm.wm_two_weights,
  "'lu' is heavy and 'drift' is light, and the d carries both weights (heavy bowl, light stem) because ludus and drift share it: the name explains itself. The symbol is that d."),
 ("12", "bento-play", "Bento Play", "abstract (islands + play)", C.bento_play, DEF,
  "Three islands in a bento layout, one of them shaped as a play button: Ludrift's interface and its purpose in one symbol."),
 ("13", "confluence", "Confluence", "abstract (many into one)", C.confluence, DEF,
  "Three streams bend and flow into one pool: every store, runner and tool drifting into one place."),
 ("14", "drift-stack", "Drift Stack", "abstract (drift)", C.drift_stack, DEF,
  "Three rounded rows stepping sideways, like layers settling into place or a list of games sliding in: calm, directional, modular."),
 ("15", "harbour", "Harbour", "abstract (many into one)", C.harbour, DEF,
  "A ring with an opening and a dot safe inside: a harbour where everything drifts in and stays together."),
 ("16", "merge", "Merge", "abstract (flow)", C.merge, DEF,
  "A small drop merging into a large one, like two beads of liquid becoming one: things drift together and join smoothly."),
 ("17", "rolling-play", "Rolling Play", "geometric symbol (play)", C.reuleaux, DEF,
  "A play button drawn as a Reuleaux triangle, a shape of constant width that rolls as smoothly as a wheel: play that drifts."),
 ("18", "drift-seam", "Drift Seam", "abstract (islands + drift)", C.drift_seam, DEF,
  "One island split by a gentle wave, like two continents that drifted apart and still fit together: calm, modular, quietly about drift."),
 ("19", "echo", "Echo", "abstract (islands + drift)", C.echo, DEF,
  "An island arriving with two fading echoes behind it: something gliding smoothly into place."),
 ("20", "kite", "Kite", "pictorial", C.kite, DEF,
  "A kite on a curved string: a toy that plays with the wind and drifts on it."),
 ("21", "sail-l", "Sail L", "pictorial / lettermark", C.sail_l, DEF,
  "A quarter-circle sail on a small hull. Mast and boom form the L; the curve is the wind that makes it drift."),
 ("22", "shelf", "Shelf", "pictorial", C.shelf, DEF,
  "Game spines on a shelf, the last one leaning: your library, relaxed and all in one place."),
 ("23", "kit-of-parts", "Kit of Parts", "geometric symbol (modular)", C.quarters, DEF,
  "Four different shapes (quarter, circle, square, quarter) snapped into one grid: different modules, interchangeable, living together in one place."),
 ("24", "float", "Float", "abstract (islands)", C.float_island, DEF,
  "An island tilting as it floats above its own shadow: the Islands interface as a mark, light and drifting."),
 ("25", "home", "Home ~", "symbol", C.home_tilde, DEF,
  "A tilde on a tile. On Linux ~ means your home folder, and it is also a wave: Ludrift is the home everything drifts to."),
 ("26", "socket", "Socket", "abstract (modular)", C.socket, DEF,
  "An island with a round socket and a module docked in it: features are modules that click into place."),
 ("27", "slip", "Slip", "abstract (drift)", C.slip, DEF,
  "A disc cut into three bands with the middle one slipped sideways: motion and drift in their simplest geometric form."),
 ("28", "inward", "Inward", "abstract (many into one)", C.inward, DEF,
  "A rounded-square spiral that winds in to a single dot: from many places, inward to one."),
 ("29", "tumble", "Tumble", "abstract (play)", C.tumble, DEF,
  "Three tiles turning as they rise, like dice in mid-throw: play in motion."),
 ("30", "carrier-l", "Carrier L", "wordmark / combination", C.mark_carrier_L, wm.wm_carrier,
  "The L's foot runs under the whole word and carries 'udrift' on it: everything in one place, literally inside the L. The symbol nests a u in the L."),
 ("31", "wake", "Wake", "abstract", C.wake, DEF,
  "A dot gliding forward with its wake opening behind it; the wake is also a forward arrow and a terminal prompt '>': drift, play and the command line in one gesture."),
]

TOP10 = set()
VARIATIONS = {}   # id -> [(label, file-slug, fn)]

def caps_word():
    sh, w = wm.set_caps()
    return sh, w, 100.0

def build(only=None):
    data = []
    for cid, slug, name, typ, fn, wfn, idea in REG:
        if only and cid not in only:
            continue
        d = os.path.join(OUT, f"{cid}-{slug}")
        os.makedirs(d, exist_ok=True)
        layers = fn()
        title = f"Ludrift concept {cid}: {name}"
        open(os.path.join(d, "mark.svg"), "w").write(mark_svg(layers, title + " (symbol)"))
        word = caps_word() if cid == "10" else (wfn or DEF)()
        open(os.path.join(d, "lockup.svg"), "w").write(lockup_svg(layers, word, title + " (horizontal lockup)"))
        files = [{"label": "symbol", "path": f"concepts/{cid}-{slug}/mark.svg"},
                 {"label": "horizontal lockup", "path": f"concepts/{cid}-{slug}/lockup.svg"}]
        if wfn not in (None, DEF) or cid == "10":
            open(os.path.join(d, "wordmark.svg"), "w").write(wordmark_only_svg(word, title + " (wordmark)"))
            files.append({"label": "wordmark only", "path": f"concepts/{cid}-{slug}/wordmark.svg"})
        for label, vslug, vfn in VARIATIONS.get(cid, []):
            vd = os.path.join(d, "variations"); os.makedirs(vd, exist_ok=True)
            vl = vfn()
            accent = any(r == "accent" or r.startswith("#") for _, _, r in vl)
            vt = f"{title}, variation: {label}"
            open(os.path.join(vd, f"{vslug}-mark.svg"), "w").write(mark_svg(vl, vt + " (symbol)", accent))
            open(os.path.join(vd, f"{vslug}-lockup.svg"), "w").write(lockup_svg(vl, word, vt + " (horizontal lockup)", accent))
            files.append({"label": f"variation: {label} (symbol)", "path": f"concepts/{cid}-{slug}/variations/{vslug}-mark.svg"})
            files.append({"label": f"variation: {label} (lockup)", "path": f"concepts/{cid}-{slug}/variations/{vslug}-lockup.svg"})
        data.append({"id": cid, "slug": slug, "name": name, "type": typ, "idea": idea,
                     "top10": cid in TOP10, "files": files})
    if not only:
        with open(os.path.join(ROOT, "concepts.json"), "w") as fh:
            json.dump(data, fh, indent=2, ensure_ascii=False)
            fh.write("\n")
    return data

if __name__ == "__main__":
    import build as B          # use one module instance for the registry
    import variations          # registers B.TOP10 and B.VARIATIONS
    B.build(sys.argv[1:] or None)
    print("built", len(B.REG), "concepts,", sum(len(v) for v in B.VARIATIONS.values()), "variations")
