"""Ludrift logo concepts. Each mark is drawn on a 256 x 256 canvas.

A mark function returns a list of layers: (Shape, evenodd, role). role is
'ink' (the one-colour master) or 'accent' (optional second tone, only used in
variations). Masters use 'ink' only.
"""
import math
from geom import *
from geom import L as Ln, A as Ar
import wordmark as wm

INK = "ink"; ACC = "accent"

def one(shape, evenodd=False):
    return [(shape, evenodd, INK)]

# =========================================================== 01 Two Islands L
def islands_l(gap=20, r=22, stem_w=72, foot_h=72, foot_w=96, h=200, smooth=1.3):
    W = stem_w + gap + foot_w
    x0 = (256 - W) / 2; y0 = (256 - h) / 2
    stem = squircle(x0, y0, stem_w, h, r, smooth)
    foot = squircle(x0 + stem_w + gap, y0 + h - foot_h, foot_w, foot_h, r, smooth)
    return one(union([stem, foot]))

# =========================================================== 02 Lu Ligature
def lu_ligature(w=48, corner=0, top_right=100):
    x0, x1, y0, y1 = 44, 212, 32, 224
    Ro = 84
    c = (x1 - Ro, y1 - Ro)
    Ri = Ro - w
    pen = Pen((x0, y0))
    pen.line((x0 + w, y0))
    pen.line((x0 + w, y1 - w))
    pen.line((c[0], y1 - w))
    pen.arc(c, Ri, 0, True)          # inner quarter: from bottom (270) to right (0/360), ccw
    pen.line((x1 - w, top_right))
    pen.line((x1, top_right))
    pen.line((x1, c[1]))
    pen.arc(c, Ro, 270, False)       # outer quarter back to bottom
    if corner:
        pen.line((x0 + corner, y1))
        pen.arc((x0 + corner, y1 - corner), corner, 180, False)
    else:
        pen.line((x0, y1))
    sh = pen.close()
    return one(sh)

# =========================================================== 03 Folded L
def folded_l(band=64, gap=14, r=12):
    x0, y0, x1, y1 = 48, 32, 224, 224
    k = x0 + y1  # diagonal x + y = k passes outer corner (x0, y1) and inner corner
    o = gap / 2 * math.sqrt(2)
    a = k - o; b = k + o
    stem = rounded_polygon([(x0, y0), (x0 + band, y0), (x0 + band, a - x0 - band), (x0, a - x0)], [r, r, 3, 3])
    foot = rounded_polygon([(b - y1 + band, y1 - band), (x1, y1 - band), (x1, y1), (b - y1, y1)], [3, r, r, 3])
    return one(fit(union([stem, foot])))

# =========================================================== 04 One Pass (ticket)
def ticket(notch=18, tear=164, slots=True, r=22):
    x0, y0, x1, y1 = 28, 66, 228, 190
    pen = Pen((x0 + r, y0))
    pen.line((tear - notch, y0))
    pen.arc((tear, y0), notch, 0, True)          # notch dips down: left->bottom->right is ccw
    pen.line((x1 - r, y0))
    pen.arc((x1 - r, y0 + r), r, 0, False)
    pen.line((x1, y1 - r))
    pen.arc((x1 - r, y1 - r), r, 270, False)
    pen.line((tear + notch, y1))
    pen.arc((tear, y1), notch, 180, True)
    pen.line((x0 + r, y1))
    pen.arc((x0 + r, y1 - r), r, 180, False)
    pen.line((x0, y0 + r))
    pen.arc((x0 + r, y0 + r), r, 90, False)
    body = pen.close()
    layers = [body]
    if slots:
        n = 3; top = y0 + notch + 12; bot = y1 - notch - 12
        L = (bot - top - (n - 1) * 10) / n
        for i in range(n):
            layers.append(rect(tear - 5, top + i * (L + 10), 10, L, r=5, hole=True))
    return one(union(layers))

# =========================================================== 05 Carousel
def carousel(gap=16, cw=76, ch=160, sw=48, sh=104):
    W = cw + 2 * (gap + sw); x0 = (256 - W) / 2
    a = squircle(x0, 128 - sh / 2, sw, sh, 14)
    b = squircle(x0 + sw + gap, 128 - ch / 2, cw, ch, 20)
    c = squircle(x0 + sw + gap + cw + gap, 128 - sh / 2, sw, sh, 14)
    return one(union([a, b, c]))

# =========================================================== 06 Pip L (die)
def pip_l(size=196, r=48, pip=21, pitch=52, pips=5, outline=False):
    x0 = (256 - size) / 2
    die = squircle(x0, x0, size, size, r)
    c = 128
    if pips == 5:
        pos = [(c - pitch, c - pitch), (c - pitch, c), (c - pitch, c + pitch), (c, c + pitch), (c + pitch, c + pitch)]
    else:
        pos = [(c - pitch, c - pitch), (c - pitch, c + pitch), (c + pitch, c + pitch)]
    holes = [circle(x, y, pip) for x, y in pos]
    if outline:
        inner = squircle(x0 + 20, x0 + 20, size - 40, size - 40, r - 15)
        return [(union([die, inner]), True, INK), (union(holes), False, INK)]
    return [(union([die] + holes), True, INK)]

# =========================================================== 07 Ramp L
def ramp_l(R=120, rf=10, rc=18, ball=24, ball_gap=18, x0=40, y0=40, s=176, ball_at=45):
    x1, y1 = x0 + s, y0 + s
    C = (x1, y0)
    # fillet where top edge meets the ramp arc
    fx = x1 - math.sqrt((R + rf) ** 2 - rf ** 2)
    f1 = (fx, y0 + rf)
    t1a = (fx, y0)
    t1b = (C[0] + (f1[0] - C[0]) * R / (R + rf), C[1] + (f1[1] - C[1]) * R / (R + rf))
    fy = y0 + math.sqrt((R + rf) ** 2 - rf ** 2)
    f2 = (x1 - rf, fy)
    t2a = (C[0] + (f2[0] - C[0]) * R / (R + rf), C[1] + (f2[1] - C[1]) * R / (R + rf))
    t2b = (x1, fy)
    pen = Pen((x0 + rc, y0))
    pen.line(t1a)
    pen.arc_to(f1, t1b, False)
    pen.arc_to(C, t2a, True)
    pen.arc_to(f2, t2b, False)
    pen.line((x1, y1 - rc))
    pen.arc((x1 - rc, y1 - rc), rc, 270, False)
    pen.line((x0 + rc, y1))
    pen.arc((x0 + rc, y1 - rc), rc, 180, False)
    pen.line((x0, y0 + rc))
    pen.arc((x0 + rc, y0 + rc), rc, 90, False)
    body = pen.close()
    if not ball:
        return one(body)
    d = R - ball_gap - ball
    b = circle(C[0] - d * math.sin(math.radians(ball_at)), C[1] + d * math.cos(math.radians(ball_at)), ball)
    return one(union([body, b]))

# =========================================================== 08 Brackets
def brackets(t=40, arm=112, tile=64, r=20, ri=6, rt=8):
    x0, y0, x1, y1 = 32, 32, 224, 224
    Lb = rounded_polygon([(x0, y1 - arm), (x0 + t, y1 - arm), (x0 + t, y1 - t), (x0 + arm, y1 - t), (x0 + arm, y1), (x0, y1)],
                         [rt, rt, ri, rt, rt, r])
    Tr = tf(Lb, 1, rot=180, about=(128, 128))
    c = squircle(128 - tile / 2, 128 - tile / 2, tile, tile, tile * 0.25)
    return one(union([Lb, Tr, c]))

def play_tri(left, cy, half, r, hole=False):
    """Play triangle with a vertical left edge and edges at exactly +/-30 degrees."""
    return rounded_polygon([(left, cy - half), (left, cy + half), (left + half * math.sqrt(3), cy)], r, hole=hole)

# =========================================================== 12 Bento Play
def bento_play(gap=16, r=20, rt=12):
    x0, y0, x1, y1 = 34, 36, 222, 220
    lw = 72
    left = squircle(x0, y0, lw, y1 - y0, r)
    tx = x0 + lw + gap
    top = squircle(tx, y0, x1 - tx, 80, r)
    ty = y0 + 80 + gap
    half = (y1 - ty) / 2
    tri = play_tri(tx + 6, (ty + y1) / 2, half, rt)
    return one(union([left, top, tri]))

# =========================================================== 13 Confluence
def s_curve(p0, p1, sign):
    """Two equal arcs joining p0 -> p1 with horizontal tangents at both ends."""
    Wd = p1[0] - p0[0]; h = abs(p1[1] - p0[1])
    r = (Wd * Wd + h * h) / (4 * h)
    phi = math.degrees(math.asin((Wd / 2) / r))
    if sign > 0:   # going down (screen) while moving right
        c1 = (p0[0], p0[1] + r); c2 = (p1[0], p1[1] - r)
        return [Ar(c1, r, 90, 90 - phi), Ar(c2, r, 270 - phi, 270)]
    c1 = (p0[0], p0[1] - r); c2 = (p1[0], p1[1] + r)
    return [Ar(c1, r, 270, 270 + phi), Ar(c2, r, 90 + phi, 90)]


# =========================================================== 14 Drift Stack
def drift_stack(h=44, gap=18, L=148, step=26):
    W = L + 2 * step; x0 = (256 - W) / 2
    H = 3 * h + 2 * gap; y0 = (256 - H) / 2
    pills = [rect(x0 + i * step, y0 + i * (h + gap), L, h, r=h / 2) for i in range(3)]
    return one(union(pills))


# =========================================================== 16 Merge
def merge(r1=74, r2=38, D=100, rf=36, tilt=18):
    t = math.radians(tilt)
    B = (128 + D * 0.32 * math.cos(t), 128 - D * 0.32 * math.sin(t))
    S = (B[0] - D * math.cos(t), B[1] + D * math.sin(t))
    fcT, tS_T, tB_T = circle_fillet(S, r2, B, r1, rf, side=-1)
    fcB, tS_B, tB_B = circle_fillet(S, r2, B, r1, rf, side=1)
    pen = Pen(tB_T)
    pen.arc_to(B, tB_B, False)
    pen.arc_to(fcB, tS_B, True)
    pen.arc_to(S, tS_T, False)
    pen.arc_to(fcT, tB_T, True)
    sh = pen.close()
    return one(fit(sh))

# =========================================================== 17 Rolling Play (Reuleaux)
def reuleaux(s=192, rf=14, hole=0):
    Rc = s / math.sqrt(3)
    cx = 128 - 0.077 * s
    V = [pt(cx, 128, Rc, a) for a in (0, 120, 240)]
    fil = []
    for i in range(3):
        v = V[i]; a = V[(i + 1) % 3]; b = V[(i + 2) % 3]
        # fillet centre on the axis from v towards the centroid, at distance s-rf from a and b
        ux, uy = (cx - v[0]) / Rc, (128 - v[1]) / Rc
        # solve |v + t*u - a| = s - rf
        dx, dy = v[0] - a[0], v[1] - a[1]
        B2 = 2 * (dx * ux + dy * uy); C2 = dx * dx + dy * dy - (s - rf) ** 2
        t = (-B2 + math.sqrt(B2 * B2 - 4 * C2)) / 2
        if t < 0 or t > Rc:
            t = (-B2 - math.sqrt(B2 * B2 - 4 * C2)) / 2
        F = (v[0] + ux * t, v[1] + uy * t)
        ta = (a[0] + (F[0] - a[0]) * s / (s - rf), a[1] + (F[1] - a[1]) * s / (s - rf))
        tb = (b[0] + (F[0] - b[0]) * s / (s - rf), b[1] + (F[1] - b[1]) * s / (s - rf))
        fil.append((F, ta, tb))
    # traverse clockwise: vertex0 (right) -> vertex2 (bottom-left... ) order on screen
    order = [0, 2, 1]
    pen = None
    for k, i in enumerate(order):
        F, ta, tb = fil[i]
        # for clockwise travel decide which tangent comes first
        j = order[(k + 1) % 3]
        # arc between vertex i and vertex j is centred at the remaining vertex
        m = 3 - i - j
        first, second = (ta, tb)
        # the tangent point lying on the arc centred at m is the exit point
        def on(pnt, cidx):
            c = V[cidx]; return abs(math.hypot(pnt[0] - c[0], pnt[1] - c[1]) - s) < 0.01
        exit_pt = ta if on(ta, m) else tb
        enter_pt = tb if exit_pt is ta else ta
        if pen is None:
            pen = Pen(enter_pt); start = enter_pt
        else:
            pen.line(enter_pt) if math.hypot(enter_pt[0] - pen.cur[0], enter_pt[1] - pen.cur[1]) > 0.05 else None
        pen.arc_to(F, exit_pt, False)
        Fj, taj, tbj = fil[j]
        nxt = taj if on(taj, m) else tbj
        pen.arc_to(V[m], nxt, False)
    sh = pen.close()
    if hole:
        sh = union([sh, circle(cx + 0, 128, hole, hole=True)])
    return one(sh)

# =========================================================== 18 Drift Seam
def drift_seam(gap=16, r=44, yl=146, yr=110, x0=32, y0=32, s=192):
    x1, y1 = x0 + s, y0 + s
    Wd = x1 - x0; h = abs(yl - yr)
    R = (Wd * Wd + h * h) / (4 * h)
    c1 = (x0, yl - R)            # first arc centre above (wave rises to the right)
    c2 = (x1, yr + R)            # second arc centre below
    mid = ((x0 + x1) / 2, (yl + yr) / 2)
    g = gap / 2
    def pt_at(c, rr, towards):
        a = ang(c, towards); return pt(c[0], c[1], rr, a)
    # top piece: its lower edge is the wave offset upwards
    pen = Pen((x0, yl - g))
    pen.line((x0, y0 + r)); pen.arc((x0 + r, y0 + r), r, 90, False)
    pen.line((x1 - r, y0)); pen.arc((x1 - r, y0 + r), r, 0, False)
    pen.line((x1, yr - g))
    m_up2 = pt_at(c2, R + g, mid)
    pen.arc_to(c2, m_up2, True)
    pen.arc_to(c1, (x0, yl - g), False)
    top = pen.close()
    pen = Pen((x1, yr + g))
    pen.line((x1, y1 - r)); pen.arc((x1 - r, y1 - r), r, 270, False)
    pen.line((x0 + r, y1)); pen.arc((x0 + r, y1 - r), r, 180, False)
    pen.line((x0, yl + g))
    m_dn1 = pt_at(c1, R + g, mid)
    pen.arc_to(c1, m_dn1, True)
    pen.arc_to(c2, (x1, yr + g), False)
    bot = pen.close()
    return one(union([top, bot]))

# =========================================================== 19 Echo
def echo(front=124, gap=16, e1=22, e2=16, r=30):
    W = e2 + gap + e1 + gap + front; x0 = (256 - W) / 2
    y0 = 128 - front / 2
    a = rect(x0, 128 - 32, e2, 64, r=e2 / 2)
    b = rect(x0 + e2 + gap, 128 - 48, e1, 96, r=e1 / 2)
    c = squircle(x0 + e2 + gap + e1 + gap, y0, front, front, r)
    return one(union([a, b, c]))


# =========================================================== 21 Sail L
def sail_l(R=136, gap=16, hull_h=34, rc=6):
    cx, cy = 74, 172
    sail = Pen((cx + rc, cy))
    sail = Pen((cx, cy - R))
    sail.arc((cx, cy), R, 0, False)
    sail.line((cx + rc, cy)); sail.arc((cx + rc, cy - rc), rc, 180, False) if False else sail.line((cx, cy))
    sail = sail.close()
    hy = cy + gap
    hull = rounded_polygon([(36, hy), (228, hy), (228 - hull_h, hy + hull_h), (36 + hull_h, hy + hull_h)], [8, 8, 14, 14])
    return one(fit(union([sail, hull])))

# =========================================================== 22 Shelf
def shelf(w=30, gap=12, r=9, lean=15):
    base = 214
    xs = [28, 28 + w + gap, 28 + 2 * (w + gap)]
    hs = [140, 168, 128]
    parts = [rect(x, base - h, w, h, r=r) for x, h in zip(xs, hs)]
    x4 = xs[2] + w + gap
    sp = rect(x4, base - 150, w, 150, r=r)
    parts.append(tf(sp, 1, rot=-lean, about=(x4 + w, base)))
    return one(fit(union(parts)))


# =========================================================== 25 Home (~)
def tilde_path(cx, cy, r, theta, w):
    t = math.radians(theta)
    # arc1 (hump) centre c1, arc2 (dip) centre c2; centre the whole tilde on (cx, cy)
    width = 4 * r * math.sin(t)
    c1 = (cx - width / 4 * 2 + r * math.sin(t), 0)
    # build relative then shift
    c1 = (0.0, 0.0)
    P = pt(c1[0], c1[1], r, 90 - theta)
    c2 = (c1[0] + 2 * (P[0] - c1[0]), c1[1] + 2 * (P[1] - c1[1]))
    segs = [Ar(c1, r, 90 + theta, 90 - theta), Ar(c2, r, 270 - theta, 270 + theta)]
    s = stroke(segs, w)
    return fit(s, cx, cy)


# =========================================================== 27 Slip
def slip(R=98, gap=14, shift=18):
    c = 128
    g = gap / 2
    band = (2 * R - 2 * gap) / 3
    ya = c - R + band; yb = ya + gap + band
    def dx(y): return math.sqrt(R * R - (y - c) ** 2)
    # top cap
    t1 = ya
    pen = Pen((c - dx(t1), t1)); pen.arc_to((c, c), (c + dx(t1), t1), False); top = pen.close()
    b1 = yb + gap
    pen = Pen((c + dx(b1), b1)); pen.arc_to((c, c), (c - dx(b1), b1), False); bot = pen.close()
    m0, m1 = ya + gap, yb
    cc = (c + shift, c)
    pen = Pen((cc[0] - dx(m0), m0)); pen.line((cc[0] + dx(m0), m0))
    pen.arc_to(cc, (cc[0] + dx(m1), m1), False); pen.line((cc[0] - dx(m1), m1))
    pen.arc_to(cc, (cc[0] - dx(m0), m0), False)
    mid = pen.close()
    return one(fit(union([top, mid, bot])))


# =========================================================== wordmark-led concepts: marks
def mark_tittle_L():
    s = wm.Spec()
    g, w = wm.g_L(s, 24)
    k = 1.9
    parts = [tf(p, k, tx=72, ty=212) for p in g]
    side = 24 * 1.3 * k
    parts.append(squircle(72 + 24 * k + 18, 212 - 100 * k + 0, side, side, side * 0.28))
    return one(fit(union(parts)))

def mark_caret_L():
    W = 30.0
    L = union([rect(52, 44, W, 168), rect(52, 212 - W, 100, W)])
    caret = rect(176, 24, W, 208, r=W / 2)
    return one(fit(union([L, caret])))


def mark_carrier_L(W=42):
    # heavy L whose foot carries a small 'u'
    L = union([rect(40, 30, W, 196), rect(40, 226 - W, 176, W)])
    s = wm.Spec()
    g, w = wm.g_u(s, 19)
    k = 1.42
    u = union([tf(p, k, tx=40 + W + 22, ty=226 - W - 14) for p in g])
    return one(fit(union([L, u])))

CONCEPTS = {}


def confluence(w=22, spread=58, x_join=168, dot=40, x0=34, run=34):
    y = 128
    xs = x0 + run
    top = [Ln((x0, y - spread), (xs, y - spread))] + s_curve((xs, y - spread), (x_join, y), 1)
    bot = [Ln((x0, y + spread), (xs, y + spread))] + s_curve((xs, y + spread), (x_join, y), -1)
    mid = [Ln((x0, y), (x_join + 8, y))]
    parts = [stroke(top, w, cap_end="butt"), stroke(bot, w, cap_end="butt"), stroke(mid, w, cap_end="butt"),
             circle(x_join + dot - 6, y, dot)]
    return one(fit(union(parts)))

def kite(cx=150, cy=100, hw=80, hh=80, spar=0.40, gap=12, r=12, w=18, spars=True, tail_end=(46, 222), Rs=170):
    T, Rr, B, Lf = (cx, cy - hh), (cx + hw, cy), (cx, cy + hh), (cx - hw, cy)
    parts = []
    g = gap / 2
    def x_on(p, q, y):
        t = (y - p[1]) / (q[1] - p[1]); return p[0] + (q[0] - p[0]) * t
    if spars:
        ys = cy - hh + 2 * hh * spar
        yA, yB = ys - g, ys + g
        k = g * hh / hw          # where the spar gap meets the diamond edge
        parts.append(rounded_polygon([(cx - g, T[1] + k), (cx - g, yA), (x_on(T, Lf, yA), yA)], [r * 0.5, 2, 3]))
        parts.append(rounded_polygon([(cx + g, T[1] + k), (x_on(T, Rr, yA), yA), (cx + g, yA)], [r * 0.5, 3, 2]))
        parts.append(rounded_polygon([(cx - g, yB), (cx - g, B[1] - k), Lf, (x_on(T, Lf, yB), yB)], [2, r * 0.5, r, 3]))
        parts.append(rounded_polygon([(cx + g, yB), (x_on(T, Rr, yB), yB), Rr, (cx + g, B[1] - k)], [2, 3, r, r * 0.5]))
    else:
        parts.append(rounded_polygon([T, Rr, B, Lf], r))
    V = (cx, cy + hh - 6); E = tail_end
    M = ((V[0] + E[0]) / 2, (V[1] + E[1]) / 2)
    chord = math.hypot(E[0] - V[0], E[1] - V[1])
    dx, dy = (E[0] - V[0]) / chord, (E[1] - V[1]) / chord
    dist = math.sqrt(Rs * Rs - (chord / 2) ** 2)
    C = (M[0] + dy * dist, M[1] - dx * dist)
    a0 = ang(C, V); a1 = ang(C, E)
    if a1 > a0 + 180: a1 -= 360
    if a0 > a1 + 180: a0 -= 360
    parts.append(stroke([Ar(C, Rs, a0, a1)], w))
    return one(fit(union(parts)))

def harbour(R=84, w=40, gap_deg=64, gap_at=40, dot=28):
    a0 = gap_at + gap_deg / 2; a1 = gap_at - gap_deg / 2 + 360
    m = (a0 + a1) / 2
    arc = stroke([Ar((128, 128), R, a0, m), Ar((128, 128), R, m, a1)], w)
    return one(union([arc, circle(128, 128, dot)]))

def home_tilde(tile=True, size=192, r=35, theta=60, w=44, rr=50):
    t = tilde_path(128, 128, r, theta, w)
    if not tile:
        return one(fit(tilde_path(128, 128, r * 1.6, theta, w * 1.5)))
    x0 = (256 - size) / 2
    return [(union([squircle(x0, x0, size, size, rr), t]), True, INK)]

def float_island(tw=164, th=124, r=34, sw=96, sh=22, gap=24, tilt=-8):
    H = th + gap + sh; y0 = (256 - H) / 2
    t = squircle(128 - tw / 2, y0, tw, th, r)
    t = tf(t, 1, rot=tilt, about=(128, y0 + th / 2))
    s = rect(128 - sw / 2, y0 + th + gap + 6, sw, sh, r=sh / 2)
    return one(fit(union([t, s])))


def inward(w=30, pitch=54, x0=36, y0=36, s=184, R=54, Ri=22, dot=22):
    x1, y1 = x0 + s, y0 + s
    a = x0 + pitch
    segs = [Ln((x0, y1 - 30), (x0, y0 + R)),
            Ar((x0 + R, y0 + R), R, 180, 90), Ln((x0 + R, y0), (x1 - R, y0)),
            Ar((x1 - R, y0 + R), R, 90, 0), Ln((x1, y0 + R), (x1, y1 - R)),
            Ar((x1 - R, y1 - R), R, 0, -90), Ln((x1 - R, y1), (a + Ri, y1)),
            Ar((a + Ri, y1 - Ri), Ri, -90, -180), Ln((a, y1 - Ri), (a, y0 + pitch + 12))]
    sp = stroke(segs, w)
    d = circle((a + x1) / 2 + 6, (y0 + pitch + y1) / 2 - 4, dot)
    return one(fit(union([sp, d])))


def wake(w=22, dot=32, spread=34, near=60, far=176, R=260):
    ax, ay = 172, 128
    parts = [circle(ax, ay, dot)]
    for sgn in (1, -1):
        a = math.radians(spread)
        p0 = (ax - near * math.cos(a), ay - sgn * near * math.sin(a))
        p1 = (ax - far * math.cos(a), ay - sgn * far * math.sin(a))
        # gentle outward bow
        M = ((p0[0] + p1[0]) / 2, (p0[1] + p1[1]) / 2)
        chord = math.hypot(p1[0] - p0[0], p1[1] - p0[1])
        dx, dy = (p1[0] - p0[0]) / chord, (p1[1] - p0[1]) / chord
        dist = math.sqrt(R * R - (chord / 2) ** 2)
        C = (M[0] - sgn * dy * dist, M[1] + sgn * dx * dist)
        C2 = (M[0] + sgn * dy * dist, M[1] - sgn * dx * dist)
        Cc = C if math.hypot(C[0] - ax, C[1] - ay) < math.hypot(C2[0] - ax, C2[1] - ay) else C2
        a0, a1 = ang(Cc, p0), ang(Cc, p1)
        if a1 > a0 + 180: a1 -= 360
        if a0 > a1 + 180: a0 -= 360
        parts.append(stroke([Ar(Cc, R, a0, a1)], w))
    return one(fit(union(parts)))

def quarters(cell=88, gap=16, dot_r=None):
    x0 = (256 - (2 * cell + gap)) / 2; a = x0; b = x0 + cell + gap
    tl = sector(a, a + cell, cell, 0, 0, 90)                 # corner bottom-left, curve to top-right
    br = sector(b + cell, b, cell, 0, 180, 270)              # corner top-right, curve to bottom-left
    tr = circle(b + cell / 2, a + cell / 2, dot_r or cell / 2)
    bl = squircle(a, b, cell, cell, 18)
    return one(union([tl, br, tr, bl]))

def mark_shared_d(bowl=24, stem=16):
    s = wm.Spec()
    g, w = wm.g_d(s, bowl, stem)
    return one(fit(union([tf(p, 1.75) for p in g])))


def tumble(sizes=(64, 72, 80), rots=(0, 22.5, 45), r=16):
    cs = [(70, 178), (126, 122), (188, 62)]
    parts = []
    for (x, y), s, ro in zip(cs, sizes, rots):
        parts.append(tf(squircle(x - s / 2, y - s / 2, s, s, r), 1, rot=-ro, about=(x, y)))
    return one(fit(union(parts)))

def socket(size=184, r=46, notch=46, dot=29, gap_dot=0):
    x0 = (256 - size) / 2 - 14; y0 = (256 - size) / 2
    x1, y1 = x0 + size, y0 + size
    cy = (y0 + y1) / 2
    pen = Pen((x0 + r, y0))
    pen.line((x1 - r, y0)); pen.arc((x1 - r, y0 + r), r, 0, False)
    pen.line((x1, cy - notch)); pen.arc((x1, cy), notch, 270, True)
    pen.line((x1, y1 - r)); pen.arc((x1 - r, y1 - r), r, 270, False)
    pen.line((x0 + r, y1)); pen.arc((x0 + r, y1 - r), r, 180, False)
    pen.line((x0, y0 + r)); pen.arc((x0 + r, y0 + r), r, 90, False)
    tile = pen.close()
    d = circle(x1 - 4, cy, dot)
    return one(fit(union([tile, d])))
