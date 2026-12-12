"""Geometry for the Ludrift brand kit: the Pip L symbol, its small cut and the wordmark.

Everything is built from straight lines and circular arcs (plus one cubic per smoothed
corner). Each shape is one closed outline: no overlapping parts. Outer contours run
clockwise on screen and holes run counter-clockwise, so the files render the same under
the non-zero and the even-odd fill rules.

Coordinates are SVG screen coordinates (y grows downwards). Angles are in degrees,
maths convention (0 = right, 90 = up).
"""
import math


def f(v):
    s = f"{v:.3f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "", "-") else s


def pt(c, r, a):
    t = math.radians(a)
    return (c[0] + r * math.cos(t), c[1] - r * math.sin(t))


def ang(c, p):
    return math.degrees(math.atan2(-(p[1] - c[1]), p[0] - c[0]))


class Path:
    """One closed contour built from lines and centre-defined circular arcs."""

    def __init__(self, p):
        self.d = [f"M{f(p[0])} {f(p[1])}"]
        self.cur = p
        self.pts = [p]

    def line(self, p):
        self.d.append(f"L{f(p[0])} {f(p[1])}")
        self.cur = p
        self.pts.append(p)
        return self

    def arc(self, c, r, a_to, ccw):
        a_from = ang(c, self.cur)
        span = ((a_to - a_from) if ccw else (a_from - a_to)) % 360 or 360
        steps = 1 if span < 179 else 2
        for k in range(1, steps + 1):
            a = a_from + span * k / steps * (1 if ccw else -1)
            p = pt(c, r, a)
            self.d.append(f"A{f(r)} {f(r)} 0 0 {0 if ccw else 1} {f(p[0])} {f(p[1])}")
        for k in range(1, 17):
            self.pts.append(pt(c, r, a_from + span * k / 16 * (1 if ccw else -1)))
        self.cur = pt(c, r, a_to)
        return self

    def arc_to(self, c, p, ccw):
        return self.arc(c, math.hypot(p[0] - c[0], p[1] - c[1]), ang(c, p), ccw)

    def close(self):
        return Shape(" ".join(self.d) + " Z", self.pts)


class Shape:
    def __init__(self, d, pts):
        self.d = d
        self.pts = pts

    @property
    def bbox(self):
        xs = [p[0] for p in self.pts]; ys = [p[1] for p in self.pts]
        return (min(xs), min(ys), max(xs), max(ys))

    def moved(self, k=1.0, dx=0.0, dy=0.0):
        return transform(self, k, dx, dy)


def join(shapes):
    pts = []
    for s in shapes:
        pts += s.pts
    return Shape(" ".join(s.d for s in shapes), pts)


def transform(shape, k=1.0, dx=0.0, dy=0.0):
    """Uniform scale then translate. Works on path data made by this module."""
    import re
    toks = re.findall(r"[MLCAZ]|-?\d*\.?\d+(?:e-?\d+)?", shape.d)
    out = []; i = 0; cmd = None
    while i < len(toks):
        t = toks[i]
        if t in "MLCAZ":
            cmd = t; out.append(t); i += 1
            continue
        if cmd in ("M", "L"):
            out.append(f"{f(float(toks[i]) * k + dx)} {f(float(toks[i + 1]) * k + dy)}"); i += 2
        elif cmd == "C":
            out.append(" ".join(f"{f(float(toks[i + j]) * k + (dx if j % 2 == 0 else dy))}" for j in range(6))); i += 6
        elif cmd == "A":
            rx, ry, rot, la, sw = toks[i:i + 5]
            out.append(f"{f(float(rx) * k)} {f(float(ry) * k)} {rot} {la} {sw} "
                       f"{f(float(toks[i + 5]) * k + dx)} {f(float(toks[i + 6]) * k + dy)}"); i += 7
    d = " ".join(out)
    for c in "MLCA":
        d = d.replace(c + " ", c)
    return Shape(d, [(x * k + dx, y * k + dy) for x, y in shape.pts])


def circle(c, r, hole=False):
    sw = 0 if hole else 1
    x, y = c
    d = (f"M{f(x + r)} {f(y)} A{f(r)} {f(r)} 0 1 {sw} {f(x - r)} {f(y)} "
         f"A{f(r)} {f(r)} 0 1 {sw} {f(x + r)} {f(y)} Z")
    return Shape(d, [(x - r, y - r), (x + r, y + r)])


def polygon(pts):
    a = sum(pts[i][0] * pts[(i + 1) % len(pts)][1] - pts[(i + 1) % len(pts)][0] * pts[i][1] for i in range(len(pts)))
    if a < 0:
        pts = pts[::-1]
    return Shape("M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts) + " Z", list(pts))


def squircle(x, y, w, h, r, smooth=1.3):
    """Rounded square whose corners are single cubics that start smooth*r from the corner
    (smoother than a circular corner, same 45-degree point). Clockwise."""
    p = smooth * r
    q = (2.343 * r - p) / 3.0
    x1, y1 = x + w, y + h
    d = (f"M{f(x + p)} {f(y)} L{f(x1 - p)} {f(y)} "
         f"C{f(x1 - q)} {f(y)} {f(x1)} {f(y + q)} {f(x1)} {f(y + p)} L{f(x1)} {f(y1 - p)} "
         f"C{f(x1)} {f(y1 - q)} {f(x1 - q)} {f(y1)} {f(x1 - p)} {f(y1)} L{f(x + p)} {f(y1)} "
         f"C{f(x + q)} {f(y1)} {f(x)} {f(y1 - q)} {f(x)} {f(y1 - p)} L{f(x)} {f(y + p)} "
         f"C{f(x)} {f(y + q)} {f(x + q)} {f(y)} {f(x + p)} {f(y)} Z")
    return Shape(d, [(x, y), (x1, y1)])


# ======================================================================= Pip L

# Refined master, on a 256 canvas: die 196 with a 48 smoothed corner; pips r 21 on a 52 grid.
MASTER = dict(die=196.0, radius=48.0, pip=21.0, pitch=52.0)
# Small cut (16-32 px): the die fills more of the canvas and the pips nearly touch.
SMALL = dict(die=240.0, radius=56.0, pip=29.0, pitch=66.0)


def pip_centres(c, pitch):
    """Left column top to bottom, then the bottom row: the L."""
    return [(c - pitch, c - pitch), (c - pitch, c), (c - pitch, c + pitch), (c, c + pitch), (c + pitch, c + pitch)]


def pip_l(die, radius, pip, pitch, canvas=256.0, holes=True):
    """Return (die_with_holes, pips). die_with_holes is one path: the die outline plus five
    counter-clockwise pip holes. pips is the five pips as solid discs (for two-colour icons)."""
    x0 = (canvas - die) / 2
    c = canvas / 2
    body = squircle(x0, x0, die, die, radius)
    cs = pip_centres(c, pitch)
    holed = join([body] + [circle(p, pip, hole=True) for p in cs])
    pips = join([circle(p, pip) for p in cs])
    return holed, pips, body


def pip_l_pixel(n):
    """Small cut snapped to an n x n pixel grid (viewBox 0 0 n n) so 16-32 px icons render crisp:
    die edges on whole pixels, pip edges on whole pixels, pips touching or with whole-pixel gaps."""
    spec = {
        16: dict(a=0, r=3.5, p=4, d=4),
        22: dict(a=0, r=4.5, p=6, d=6),
        24: dict(a=1, r=4.5, p=6, d=6),
        32: dict(a=1, r=6.5, p=8, d=6),
    }[n]
    a, r, p, d = spec["a"], spec["r"], spec["p"], spec["d"]
    c = n / 2
    body = squircle(a, a, n - 2 * a, n - 2 * a, r)
    cs = pip_centres(c, p)
    holed = join([body] + [circle(q, d / 2, hole=True) for q in cs])
    pips = join([circle(q, d / 2) for q in cs])
    return holed, pips, body


# ======================================================================= wordmark
# Custom geometric letters (drawn, not a font). Cap height 100, baseline y = 0, up is -y.

C, X, ASC, TH = 100.0, 72.0, 103.0, 91.0     # cap, x-height, ascender (l d f), t height
W, H, OS = 15.5, 14.0, 1.6                   # stem, horizontal bar, overshoot


def g_L(x):
    return polygon([(x, -C), (x + W, -C), (x + W, -H), (x + 51, -H), (x + 51, 0), (x, 0)]), 51.0


def g_u(x):
    wu = 59.0; R = wu / 2; cy = -R + OS; Ri = R - W
    c = (x + R, cy)
    yP = cy + math.sqrt(R * R - (wu - W - R) ** 2)          # outer bowl meets the right stem
    p = Path((x, -X))
    p.line((x + W, -X)).line((x + W, cy))
    p.arc(c, Ri, 0, True)                                   # inner bowl, through the bottom
    p.line((x + wu - W, -X)).line((x + wu, -X)).line((x + wu, 0)).line((x + wu - W, 0))
    p.line((x + wu - W, yP))
    p.arc(c, R, 180, False)                                 # outer bowl back to the left stem
    p.line((x, -X))
    return p.close(), wu


def g_d(x):
    R = X / 2 + OS; c = (x + R, -X / 2); Ri = R - W
    sx = x + 2 * R - W                                      # stem's left edge
    dy = math.sqrt(R * R - (R - W) ** 2)
    yU, yL = -X / 2 - dy, -X / 2 + dy
    p = Path((sx, -ASC))
    p.line((x + 2 * R, -ASC)).line((x + 2 * R, 0)).line((sx, 0)).line((sx, yL))
    p.arc_to(c, (sx, yU), False)                            # outer bowl, the long way round
    p.line((sx, -ASC))
    outline = p.close()
    return join([outline, circle(c, Ri, hole=True)]), 2 * R


def g_r(x):
    R = 30.0; cy = -X - OS + R; c = (x + R, cy); Ri = R - W * 0.96; end = 50.0
    yo = cy - math.sqrt(R * R - (W - R) ** 2)               # outer arc meets the stem's right edge
    yi = cy - math.sqrt(Ri * Ri - (W - R) ** 2)             # inner arc meets it
    p = Path((x, 0))
    p.line((x, -X)).line((x + W, -X)).line((x + W, yo))
    p.arc(c, R, end, False)
    p.line(pt(c, Ri, end))
    p.arc_to(c, (x + W, yi), True)
    p.line((x + W, 0))
    return p.close(), R + R * math.cos(math.radians(end))


def g_i(x):
    rd = W * 0.6; gap = 9.0
    stem = polygon([(x, -X), (x + W, -X), (x + W, 0), (x, 0)])
    return join([stem, circle((x + W / 2, -X - gap - rd), rd)]), W


def g_f(x):
    R = 26.0; cy = -ASC - OS + R; c = (x + R, cy); Ri = R - W; end = 42.0
    bl, br = 15.0, 22.0
    p = Path((x, 0))
    p.line((x, -X + H)).line((x - bl, -X + H)).line((x - bl, -X)).line((x, -X)).line((x, cy))
    p.arc(c, R, end, False)
    p.line(pt(c, Ri, end))
    p.arc(c, Ri, 180, True)                                 # ends on the stem's right edge
    p.line((x + W, -X)).line((x + W + br, -X)).line((x + W + br, -X + H)).line((x + W, -X + H)).line((x + W, 0))
    return p.close(), W + br


def g_t(x):
    bl, br = 15.0, 21.0
    return polygon([(x, -TH), (x + W, -TH), (x + W, -X), (x + W + br, -X), (x + W + br, -X + H), (x + W, -X + H),
                    (x + W, 0), (x, 0), (x, -X + H), (x - bl, -X + H), (x - bl, -X), (x, -X)]), W + br


def wordmark():
    """'Ludrift' as one compound path. Returns (Shape, advance width). Spacing matches the concepts."""
    parts = []
    x = 0.0
    s, w = g_L(x); parts.append(s); x += w + 5.5
    s, w = g_u(x); parts.append(s); x += w + 12.0
    s, w = g_d(x); parts.append(s); x += w + 13.5
    s, w = g_r(x); parts.append(s); x += w + 4.5
    s, w = g_i(x); parts.append(s); x += W + 5.0 + 15.0
    fx = x
    s, w = g_f(x); parts.append(s)
    x = fx + 37.5 + 6.0 + 15.0
    s, w = g_t(x); parts.append(s); x += w
    return join(parts), x
