"""Custom geometric letterforms for the 'Ludrift' wordmark (drawn, not a font).

Units: cap height C = 100, baseline at y = 0, up is negative y (screen coords).
Every glyph is a list of Shapes; set() places them with hand-tuned spacing.
"""
import math
from geom import rect, circle, ring, sector, union, tf, Shape, stroke, L as Ln, A as Ar, squircle

class Spec:
    def __init__(self, **kw):
        self.C = 100.0      # cap height
        self.X = 72.0       # x-height
        self.ASC = 103.0    # ascender (l d f)
        self.TH = 91.0      # t height
        self.W = 15.5       # stem
        self.H = 14.0       # horizontal bars
        self.OS = 1.6       # overshoot of round forms
        self.tittle = "round"   # round | tile
        self.ft_lig = False
        self.__dict__.update(kw)

# ------------------------------------------------------------------ lowercase + L

def g_L(s, W=None):
    W = W or s.W
    w = 51.0
    return [rect(0, -s.C, W, s.C), rect(0, -s.H * W / s.W, w, s.H * W / s.W)], w

def g_l(s, W=None):
    W = W or s.W
    return [rect(0, -s.ASC, W, s.ASC)], W

def g_u(s, W=None):
    W = W or s.W
    wu = 59.0 + max(0.0, W - 15.5) * 1.6
    R = wu / 2
    cy = -R + s.OS
    return [rect(0, -s.X, W, s.X + cy), sector(R, cy, R, R - W, 180, 360), rect(wu - W, -s.X, W, s.X)], wu

def g_d(s, W=None, Wstem=None):
    W = W or s.W
    Ws = Wstem or W
    R = s.X / 2 + s.OS
    w = 2 * R
    return [ring(R, -s.X / 2, R, R - W), rect(w - Ws, -s.ASC, Ws, s.ASC)], w

def g_r(s, W=None):
    W = W or s.W
    R = 30.0
    cy = -s.X - s.OS + R
    end = 50
    w = R + R * math.cos(math.radians(end))
    return [rect(0, -s.X, W, s.X), sector(R, cy, R, R - W * 0.96, end, 180)], w

def g_i(s, W=None, tittle=None):
    W = W or s.W
    t = tittle or s.tittle
    parts = [rect(0, -s.X, W, s.X)]
    gap = 9.0
    if t == "round":
        rd = W * 0.6
        parts.append(circle(W / 2, -s.X - gap - rd, rd))
    elif t == "tile":
        side = W * 1.3
        parts.append(squircle(W / 2 - side / 2, -s.X - gap - side, side, side, side * 0.28))
    return parts, W

def g_f(s, W=None, bar_right=22.0):
    W = W or s.W
    R = 26.0
    cy = -s.ASC - s.OS + R
    end = 42
    hook = R + R * math.cos(math.radians(end))
    parts = [rect(0, cy, W, -cy), sector(R, cy, R, R - W, end, 180),
             rect(-15.0, -s.X, 15.0 + W + bar_right, s.H)]
    return parts, max(hook, W + bar_right)

def g_t(s, W=None, bar_left=15.0):
    W = W or s.W
    return [rect(0, -s.TH, W, s.TH), rect(-bar_left, -s.X, bar_left + W + 21.0, s.H)], W + 21.0

def set_ludrift(s=None, capital=True, weights=None):
    """Return (Shape, width, cap_top, baseline) of the wordmark in font units."""
    s = s or Spec()
    wts = weights or {}
    parts = []
    x = 0.0
    def put(glyph_parts, at):
        for p in glyph_parts:
            parts.append(tf(p, 1, tx=at))
    W = s.W
    # L / l
    if capital:
        g, w = g_L(s, wts.get("L"))
        put(g, x); x += w + 5.5
    else:
        g, w = g_l(s, wts.get("L"))
        put(g, x); x += w + 13.0
    g, w = g_u(s, wts.get("u")); put(g, x); x += w + 12.0
    g, w = g_d(s, wts.get("d"), wts.get("dstem")); put(g, x); x += w + 13.5
    g, w = g_r(s, wts.get("r")); rx = x; put(g, x)
    x = rx + w + 4.5
    g, w = g_i(s, wts.get("i")); put(g, x); x += (wts.get("i") or W) + 5.0 + 15.0
    if s.ft_lig:
        g, w = g_f(s, wts.get("f"), bar_right=0); fx = x; put(g, x)
        tx = fx + 52.0
        # one continuous crossbar from f to t
        bar = rect(fx + (wts.get("f") or W) - 1, -s.X, tx - fx - (wts.get("f") or W) + 2, s.H)
        parts.append(bar)
        g, w = g_t(s, wts.get("t"), bar_left=0); put(g, tx); x = tx + w
    else:
        g, w = g_f(s, wts.get("f")); fx = x; put(g, x)
        x = fx + 37.5 + 6.0 + 15.0
        g, w = g_t(s, wts.get("t")); put(g, x); x += w
    sh = union(parts)
    return sh, x

# ------------------------------------------------------------------ caps (for the caps wordmark)

def set_caps(W=12.0, track=14.0, caret=True):
    C = 100.0; OS = 1.4
    parts = []
    x = 0.0
    def put(ps, at):
        for p in ps:
            parts.append(tf(p, 1, tx=at))
    # L
    put([rect(0, -C, W, C), rect(0, -W, 54, W)], x); x += 54 + track - 2
    # U
    wu = 70.0; R = wu / 2; cy = -R + OS
    put([rect(0, -C, W, C + cy), rect(wu - W, -C, W, C + cy), sector(R, cy, R, R - W, 180, 360)], x); x += wu + track
    # D
    R = C / 2 + OS * 0.5; wd = 76.0
    put([rect(0, -C, W, C), rect(0, -C - OS * 0.5, wd - R + 0.5, W), rect(0, -W + OS * 0.5, wd - R + 0.5, W),
         sector(wd - R, -C / 2, R, R - W, -90, 90)], x); x += wd + track
    # R
    Rb = 29.0; wr = 66.0; top = -C
    bowl_cy = top + Rb
    leg_x0 = W + 14;
    shapes = [rect(0, -C, W, C), rect(0, top, wr - Rb + 0.5, W), rect(0, top + 2 * Rb - W, wr - Rb + 0.5, W),
              sector(wr - Rb, bowl_cy, Rb, Rb - W, -90, 90)]
    # leg: from bowl bottom (x ~ wr-Rb-6) down to baseline right
    lx0, ly0 = wr - Rb - 10, top + 2 * Rb - W / 2
    lx1, ly1 = wr + 2, 0
    ang = math.atan2(ly1 - ly0, lx1 - lx0)
    # parallelogram leg with horizontal cuts
    dx = W / math.sin(ang) / 2
    leg = [(lx0 - dx, ly0), (lx0 + dx, ly0), (lx1 + dx, ly1), (lx1 - dx, ly1)]
    from geom import polygon
    shapes.append(polygon(leg))
    put(shapes, x); x += wr + 2 + dx + track
    # I (caret: a slim pill that runs past the cap height and baseline)
    if caret:
        ext = 12.0
        put([rect(0, -C - ext, W, C + 2 * ext, r=W / 2)], x)
    else:
        put([rect(0, -C, W, C)], x)
    x += W + track
    # F
    put([rect(0, -C, W, C), rect(0, -C, 52, W), rect(0, -C / 2 - W / 2 + 4, 44, W)], x); x += 52 + track - 6
    # T
    put([rect(0, -C, 64, W), rect(32 - W / 2, -C, W, C)], x); x += 64
    return union(parts), x

def place(shape, height_cap, x, baseline, cap=100.0):
    """Scale a font-unit shape so cap height = height_cap, put baseline at (x, baseline)."""
    k = height_cap / cap
    return tf(shape, k, tx=x, ty=baseline)

# ------------------------------------------------------------------ concept wordmarks

def wm_default():
    return set_ludrift(Spec(), capital=True)

def wm_tile_tittle():
    s = Spec(tittle="tile")
    return set_ludrift(s, capital=False)

def wm_two_weights(heavy=21.0, light=11.0):
    s = Spec(H=13.0)
    w = {"L": heavy, "u": heavy, "d": heavy, "dstem": light, "r": light, "i": light, "f": light, "t": light}
    return set_ludrift(s, capital=False, weights=w)

def wm_carrier(gap=10.0):
    """Capital L whose foot runs under the rest of the word."""
    s = Spec()
    sh, x = set_ludrift(s, capital=True)
    # rebuild: letters 'udrift' raised onto the foot
    parts = []
    lift = s.H + gap
    W = s.W
    body, end = set_ludrift(s, capital=True)
    # take everything except the L (first two shapes) by re-setting without L
    s2 = Spec()
    letters = []
    xx = 0.0
    def put(g, at, dy):
        for p in g:
            letters.append(tf(p, 1, tx=at, ty=dy))
    LW = W * 1.75; LH = s.H * 1.75
    lift = LH + gap
    stem_top = -(s.ASC + lift + 6)
    L = [rect(0, stem_top, LW, -stem_top), None]
    xx = LW + 11.0
    dy = -lift
    g, w = g_u(s); put(g, xx, dy); xx += w + 12.0
    g, w = g_d(s); put(g, xx, dy); xx += w + 13.5
    g, w = g_r(s); rx = xx; put(g, xx, dy); xx = rx + w + 4.5
    g, w = g_i(s); put(g, xx, dy); xx += W + 20.0
    g, w = g_f(s); fx = xx; put(g, xx, dy); xx = fx + 55.5
    g, w = g_t(s); put(g, xx, dy); xx += w
    foot = rect(0, -LH, xx + 4, LH)
    return union([L[0], foot] + letters), xx + 4, -stem_top
