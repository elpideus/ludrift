"""Variations of the ten strongest concepts. Importing this registers them in build.py."""
import math
import build as B
import concepts as C
from geom import *
from geom import L as Ln, A as Ar

INK, ACC = C.INK, C.ACC
one = C.one

# ---------------------------------------------------------------- 01 Two Islands L
def v01_bold():
    return C.islands_l(gap=18, r=28, stem_w=84, foot_h=84, foot_w=94, h=196)

def v01_sharp():
    return C.islands_l(r=7)

def v01_split_under(gap=20, r=22, w=192, h=200, stem_w=72, foot_h=72):
    x0 = (256 - w) / 2 + 6; y0 = (256 - h) / 2
    stem = squircle(x0, y0, stem_w, h - foot_h - gap, r)
    foot = squircle(x0, y0 + h - foot_h, w - 12, foot_h, r)
    return one(fit(union([stem, foot])))

# ---------------------------------------------------------------- 02 Lu Ligature
def v02_soft(w=48, rt=9, rc=18):
    x0, x1, y0, y1 = 44, 212, 32, 224
    Ro = 84; c = (x1 - Ro, y1 - Ro); top = 100
    Lp = rounded_polygon([(x0, y0), (x0 + w, y0), (x0 + w, y1 - w), (c[0], y1 - w), (c[0], y1), (x0, y1)],
                         [rt, rt, 10, 0, 0, rc])
    ringq = sector(c[0], c[1], Ro, Ro - w, 270, 360)
    rs = rounded_polygon([(x1 - w, top), (x1, top), (x1, c[1]), (x1 - w, c[1])], [rt, rt, 0, 0])
    return one(union([Lp, ringq, rs]))

def v02_light():
    return C.lu_ligature(w=36)

def v02_spur(w=48):
    x1, y1 = 212, 224
    Ro = 84; c = (x1 - Ro, y1 - Ro); Ri = Ro - w
    base = C.lu_ligature(w=w)[0][0]
    pen = Pen((c[0] + Ri, c[1]))
    pen.line((x1, c[1])); pen.line((x1, y1)); pen.line((c[0], y1)); pen.line((c[0], c[1] + Ri))
    pen.arc_to(c, (c[0] + Ri, c[1]), True)
    return one(union([base, pen.close()]))

# ---------------------------------------------------------------- 06 Pip L
# refined master: die 196, corner radius 48 (smoothed), pips r 21 on a 52 grid (gap 10, edge margin 25)
PIP = dict(size=196, r=48, pip=21, pitch=52)
ISLAND = "#171717"

def pip_positions(c=128, pitch=52, n=5):
    if n == 5:
        return [(c - pitch, c - pitch), (c - pitch, c), (c - pitch, c + pitch), (c, c + pitch), (c + pitch, c + pitch)]
    return [(c - pitch, c - pitch), (c - pitch, c + pitch), (c + pitch, c + pitch)]

def v06_three():
    return C.pip_l(pips=3, size=196, r=48, pip=25, pitch=52)

def v06_outline():
    return C.pip_l(outline=True, size=196, r=48, pip=19, pitch=50)

def v06_square_pips(size=196, r=48, side=38, pitch=52):
    x0 = (256 - size) / 2
    die = squircle(x0, x0, size, size, r)
    holes = [squircle(x - side / 2, y - side / 2, side, side, side * 0.3) for x, y in pip_positions(128, pitch)]
    return [(union([die] + holes), True, INK)]

def v06_accent_pip(size=196, r=48, pip=21, pitch=52):
    """One-colour die; the corner pip (where the L turns) is the accent."""
    x0 = (256 - size) / 2
    die = squircle(x0, x0, size, size, r)
    pos = pip_positions(128, pitch)
    corner = pos[2]
    holes = [circle(x, y, pip) for (x, y) in pos if (x, y) != corner]
    return [(union([die] + holes), True, INK), (circle(corner[0], corner[1], pip), False, ACC)]

def v06_island(size=196, r=48, pip=21, pitch=52):
    """The die as an app island: #171717 tile, mint pips (fixed colours, for dark UIs and the app icon)."""
    x0 = (256 - size) / 2
    tile = squircle(x0, x0, size, size, r)
    pips = union([circle(x, y, pip) for x, y in pip_positions(128, pitch)])
    return [(tile, False, ISLAND), (pips, False, ACC)]

def v06_small_cut(size=240, r=56, pip=29, pitch=66):
    """For 16-32 px: the die fills the canvas and the pips nearly touch, so the L reads as one stroke."""
    x0 = (256 - size) / 2
    die = squircle(x0, x0, size, size, r)
    holes = [circle(x, y, pip) for x, y in pip_positions(128, pitch)]
    return [(union([die] + holes), True, INK)]

def v06_tilted(angle=-15):
    """The die caught mid-roll, turned 15 degrees."""
    die = C.pip_l(**PIP)[0][0]
    return [(fit(tf(die, 1, rot=angle, about=(128, 128)), max_size=216), True, INK)]

def v06_stencil(size=196, r=48, h=21, pitch=52, bridge=10):
    """Stencil cut: the L is one slot bridged into five segments (no loose islands, good for cutting and engraving)."""
    x0 = (256 - size) / 2
    die = squircle(x0, x0, size, size, r)
    c = [128 - pitch, 128, 128 + pitch]
    b = bridge / 2
    seg = [(c[0] - h, (c[0] + c[1]) / 2 - b), ((c[0] + c[1]) / 2 + b, (c[1] + c[2]) / 2 - b), ((c[1] + c[2]) / 2 + b, c[2] + h)]
    sx = (c[0] - h, c[0] + h)          # vertical slot cross-range
    sy = (c[2] - h, c[2] + h)          # horizontal slot cross-range
    k = 5                               # small radius on cut corners
    holes = [
        rounded_polygon([(sx[0], seg[0][0]), (sx[1], seg[0][0]), (sx[1], seg[0][1]), (sx[0], seg[0][1])], [h, h, k, k]),
        rounded_polygon([(sx[0], seg[1][0]), (sx[1], seg[1][0]), (sx[1], seg[1][1]), (sx[0], seg[1][1])], k),
        rounded_polygon([(sx[0], sy[0]), (sx[1], sy[0]), (sx[1], sy[1]), (sx[0], sy[1])], [k, k, k, h]),
        rounded_polygon([(seg[1][0], sy[0]), (seg[1][1], sy[0]), (seg[1][1], sy[1]), (seg[1][0], sy[1])], k),
        rounded_polygon([(seg[2][0], sy[0]), (seg[2][1], sy[0]), (seg[2][1], sy[1]), (seg[2][0], sy[1])], [k, h, h, k]),
    ]
    return [(union([die] + holes), True, INK)]

def v06_pips_only(pip=30, pitch=70):
    """Just the five pips: the die is implied. For patterns, embroidery and very quiet uses."""
    return one(union([circle(x, y, pip) for x, y in pip_positions(128, pitch)]))

# ---------------------------------------------------------------- 07 Ramp L
def v07_no_ball():
    return C.ramp_l(ball=0)

def v07_rolling_out():
    return C.ramp_l(ball=22, ball_at=18, ball_gap=16)

def v07_slim():
    return C.ramp_l(R=134, rc=14, rf=8, ball=22, ball_gap=16)

# ---------------------------------------------------------------- 12 Bento Play
def v12_knockout(gap=16, r=20):
    x0, y0, x1, y1 = 34, 36, 222, 220
    lw = 72
    left = squircle(x0, y0, lw, y1 - y0, r)
    tx = x0 + lw + gap
    top = squircle(tx, y0, x1 - tx, 80, r)
    ty = y0 + 80 + gap
    tile = squircle(tx, ty, x1 - tx, y1 - ty, r)
    cx, cy = (tx + x1) / 2 + 4, (ty + y1) / 2
    tri = C.play_tri(cx - 17, cy, 22, 5)
    return [(union([left, top]), False, INK), (union([tile, tri]), True, INK)]

def v12_wide_top(gap=16, r=20, rt=12):
    x0, y0, x1, y1 = 34, 34, 222, 222
    top = squircle(x0, y0, x1 - x0, 72, r)
    by = y0 + 72 + gap
    sq = squircle(x0, by, (x1 - x0 - gap) / 2, y1 - by, r)
    tx = x0 + (x1 - x0 - gap) / 2 + gap
    tri = C.play_tri(tx + 4, (by + y1) / 2, 46, rt)
    return one(union([top, sq, tri]))

def v12_soft():
    return C.bento_play(gap=12, r=30, rt=16)

# ---------------------------------------------------------------- 17 Rolling Play
def v17_rotor():
    return C.reuleaux(hole=30)

def v17_true():
    return C.reuleaux(rf=0.6)

def v17_tile(size=196, rr=52):
    x0 = (256 - size) / 2
    play = fit(C.reuleaux()[0][0], 128 + 5, 128, max_size=112)
    return [(union([squircle(x0, x0, size, size, rr), play]), True, INK)]

# ---------------------------------------------------------------- 18 Drift Seam
def v18_steeper():
    return C.drift_seam(yl=162, yr=94)

def v18_pebble():
    return C.drift_seam(r=72, yl=146, yr=112)

def wave_band_pieces(x0, y0, s, r, seams, gap):
    """Rounded square cut by parallel waves; seams = [(yl, yr), ...] from top to bottom."""
    x1, y1 = x0 + s, y0 + s
    g = gap / 2
    def wave(yl, yr):
        Wd = x1 - x0; h = abs(yl - yr)
        R = (Wd * Wd + h * h) / (4 * h)
        c1 = (x0, yl - R); c2 = (x1, yr + R)
        mid = ((x0 + x1) / 2, (yl + yr) / 2)
        return R, c1, c2, mid
    pieces = []
    # top piece
    yl, yr = seams[0]; R, c1, c2, mid = wave(yl, yr)
    pen = Pen((x0, yl - g))
    pen.line((x0, y0 + r)); pen.arc((x0 + r, y0 + r), r, 90, False)
    pen.line((x1 - r, y0)); pen.arc((x1 - r, y0 + r), r, 0, False)
    pen.line((x1, yr - g))
    pen.arc_to(c2, pt(c2[0], c2[1], R + g, ang(c2, mid)), True)
    pen.arc_to(c1, (x0, yl - g), False)
    pieces.append(pen.close())
    # middle pieces
    for (ya, yb), (yc, yd) in zip(seams[:-1], seams[1:]):
        Ra, a1, a2, ma = wave(ya, yb)
        Rb, b1, b2, mb = wave(yc, yd)
        pen = Pen((x0, ya + g))
        pen.arc_to(a1, pt(a1[0], a1[1], Ra + g, ang(a1, ma)), True)
        pen.arc_to(a2, (x1, yb + g), False)
        pen.line((x1, yd - g))
        pen.arc_to(b2, pt(b2[0], b2[1], Rb + g, ang(b2, mb)), True)
        pen.arc_to(b1, (x0, yc - g), False)
        pieces.append(pen.close())
    # bottom piece
    yl, yr = seams[-1]; R, c1, c2, mid = wave(yl, yr)
    pen = Pen((x1, yr + g))
    pen.line((x1, y1 - r)); pen.arc((x1 - r, y1 - r), r, 270, False)
    pen.line((x0 + r, y1)); pen.arc((x0 + r, y1 - r), r, 180, False)
    pen.line((x0, yl + g))
    pen.arc_to(c1, pt(c1[0], c1[1], R + g, ang(c1, mid)), True)
    pen.arc_to(c2, (x1, yr + g), False)
    pieces.append(pen.close())
    return union(pieces)

def v18_three_plates():
    return one(wave_band_pieces(32, 32, 192, 44, [(112, 84), (180, 152)], 15))

# ---------------------------------------------------------------- 21 Sail L
def sail_shape(cx, cy, R, rf=0, rc=0):
    if not rf:
        pen = Pen((cx, cy - R)); pen.arc((cx, cy), R, 0, False); pen.line((cx, cy)); return pen.close()
    C0 = (cx, cy)
    dy = math.sqrt((R - rf) ** 2 - rf ** 2)
    F1 = (cx + rf, cy - dy)                     # top fillet (mast meets arc)
    T1a = (cx, cy - dy); T1b = (C0[0] + (F1[0] - cx) * R / (R - rf), C0[1] + (F1[1] - cy) * R / (R - rf))
    F2 = (cx + dy, cy - rf)                     # right fillet (arc meets boom)
    T2a = (C0[0] + (F2[0] - cx) * R / (R - rf), C0[1] + (F2[1] - cy) * R / (R - rf)); T2b = (cx + dy, cy)
    pen = Pen(T1a)
    pen.arc_to(F1, T1b, False)
    pen.arc_to(C0, T2a, False)
    pen.arc_to(F2, T2b, False)
    pen.line((cx + rc, cy)); pen.arc((cx + rc, cy - rc), rc, 180, False)
    return pen.close()

def v21_wave():
    cx, cy, R = 74, 168, 136
    sail = sail_shape(cx, cy, R)
    wave = C.tilde_path(cx + R / 2, cy + 56, 44, 50, 28)
    return one(fit(union([sail, wave])))

def v21_soft():
    cx, cy, R = 74, 172, 136
    sail = sail_shape(cx, cy, R, rf=12, rc=8)
    hy = cy + 16
    hull = rounded_polygon([(36, hy), (228, hy), (194, hy + 34), (70, hy + 34)], [17, 17, 17, 17])
    return one(fit(union([sail, hull])))

def v21_badge():
    sail = sail_shape(80, 160, 104)
    hull = rounded_polygon([(52, 174), (204, 174), (180, 198), (76, 198)], [6, 6, 10, 10])
    inner = fit(union([sail, hull]), 128, 128, dy=2)
    return [(union([circle(128, 128, 106), inner]), True, INK)]

# ---------------------------------------------------------------- 23 Kit of Parts
def v23_rearranged(cell=88, gap=16):
    a = (256 - (2 * cell + gap)) / 2; b = a + cell + gap
    tl = squircle(a, a, cell, cell, 18)
    tr = sector(b, a + cell, cell, 0, 0, 90)            # corner bottom-left, curve top-right
    bl = sector(a + cell, b, cell, 0, 180, 270)         # corner top-right, curve bottom-left
    br = circle(b + cell / 2, b + cell / 2, cell / 2)
    return one(union([tl, tr, bl, br]))

def v23_tile(size=200, rr=52):
    x0 = (256 - size) / 2
    parts = fit(C.quarters()[0][0], max_size=128)
    return [(union([squircle(x0, x0, size, size, rr), parts]), True, INK)]

def v23_accent(cell=88, gap=16):
    a = (256 - (2 * cell + gap)) / 2; b = a + cell + gap
    tl = sector(a, a + cell, cell, 0, 0, 90)
    br = sector(b + cell, b, cell, 0, 180, 270)
    tr = circle(b + cell / 2, a + cell / 2, cell / 2)
    bl = squircle(a, b, cell, cell, 18)
    return [(union([tl, br, bl]), False, INK), (tr, False, ACC)]

# ---------------------------------------------------------------- 25 Home ~
def v25_bare():
    return one(fit(C.tilde_path(128, 128, 50, 60, 64), max_size=208))

def v25_circle():
    t = C.tilde_path(128, 128, 34, 60, 42)
    return [(union([circle(128, 128, 102), t]), True, INK)]

def v25_outline(size=192, rr=50, ring=22):
    x0 = (256 - size) / 2
    outer = squircle(x0, x0, size, size, rr)
    inner = squircle(x0 + ring, x0 + ring, size - 2 * ring, size - 2 * ring, rr - ring * 0.7)
    t = C.tilde_path(128, 128, 30, 60, 36)
    return [(union([outer, inner, t]), True, INK)]

B.TOP10 |= {"01", "02", "06", "07", "12", "17", "18", "21", "23", "25"}
B.VARIATIONS.update({
    "01": [("bold, softer corners", "a-bold", v01_bold), ("sharp corners", "b-sharp", v01_sharp),
           ("split under (stem on a full-width foot)", "c-split-under", v01_split_under)],
    "02": [("soft corners", "a-soft", v02_soft), ("light weight", "b-light", v02_light),
           ("with spur (square outer corner)", "c-spur", v02_spur)],
    "06": [("three large pips", "a-three-pips", v06_three), ("outlined die", "b-outline", v06_outline),
           ("square pips (islands)", "c-square-pips", v06_square_pips),
           ("two-tone: accent corner pip", "d-accent-pip", v06_accent_pip),
           ("island tile (#171717 tile, mint pips)", "e-island", v06_island),
           ("small-size cut (16-32 px)", "f-small-cut", v06_small_cut),
           ("tilted 15 degrees (mid-roll)", "g-tilted", v06_tilted),
           ("stencil cut (bridged L slot)", "h-stencil", v06_stencil),
           ("pips only (die implied)", "i-pips-only", v06_pips_only)],
    "07": [("no ball", "a-no-ball", v07_no_ball), ("ball rolling out", "b-rolling-out", v07_rolling_out),
           ("slim L", "c-slim", v07_slim)],
    "12": [("play knocked out of a tile", "a-knockout", v12_knockout), ("wide top layout", "b-wide-top", v12_wide_top),
           ("softer, tighter gaps", "c-soft", v12_soft)],
    "17": [("with rotor hole", "a-rotor", v17_rotor), ("true Reuleaux (sharp)", "b-sharp", v17_true),
           ("in a tile (knockout)", "c-tile", v17_tile)],
    "18": [("steeper wave", "a-steeper", v18_steeper), ("three plates", "b-three-plates", v18_three_plates),
           ("pebble (rounder corners)", "c-pebble", v18_pebble)],
    "21": [("on a wave instead of a hull", "a-wave", v21_wave), ("soft corners", "b-soft", v21_soft),
           ("round badge (knockout)", "c-badge", v21_badge)],
    "23": [("rearranged", "a-rearranged", v23_rearranged), ("in a tile (knockout)", "b-tile", v23_tile),
           ("two-tone: accent module", "c-accent", v23_accent)],
    "25": [("tilde alone", "a-bare", v25_bare), ("in a circle", "b-circle", v25_circle),
           ("outlined tile", "c-outline", v25_outline)],
})
