"""Small geometry kit for building Ludrift logo concepts as clean SVG paths.

Everything is built from primitives with exact arcs (rects, rounded polygons,
annular sectors, rings, circles, thick strokes along line/arc paths). Each
helper returns a Shape: SVG path data plus a bounding box. Positive shapes are
wound clockwise (on screen), holes counter-clockwise, so overlapping
primitives in one <path> (fill-rule nonzero) render as their union.

Angles are in degrees, maths convention: 0 = right, 90 = up (screen y grows
downwards; pt() does the conversion).
"""
import math

def f(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "", "-") else s

def pt(cx, cy, r, a):
    t = math.radians(a)
    return (cx + r * math.cos(t), cy - r * math.sin(t))

class Shape:
    def __init__(self, d, bbox):
        self.d = d
        self.bbox = bbox  # (x0, y0, x1, y1)

    def __add__(self, other):
        return union([self, other])

def bbox_pts(pts):
    xs = [p[0] for p in pts]; ys = [p[1] for p in pts]
    return (min(xs), min(ys), max(xs), max(ys))

def bbox_merge(bbs):
    bbs = [b for b in bbs if b]
    return (min(b[0] for b in bbs), min(b[1] for b in bbs), max(b[2] for b in bbs), max(b[3] for b in bbs))

def union(shapes):
    shapes = [s for s in shapes if s is not None]
    return Shape(" ".join(s.d for s in shapes), bbox_merge([s.bbox for s in shapes]))

def arc_samples(cx, cy, r, a0, a1, n=24):
    return [pt(cx, cy, r, a0 + (a1 - a0) * i / n) for i in range(n + 1)]

# ---------------------------------------------------------------- polygons

def signed_area(pts):
    s = 0
    for i in range(len(pts)):
        x0, y0 = pts[i]; x1, y1 = pts[(i + 1) % len(pts)]
        s += x0 * y1 - x1 * y0
    return s / 2

def polygon(pts, hole=False):
    pts = list(pts)
    cw = signed_area(pts) > 0
    if cw == hole:
        pts = pts[::-1]
    d = "M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts) + " Z"
    return Shape(d, bbox_pts(pts))

def rounded_polygon(pts, r, hole=False):
    """Polygon with circular fillets. r = number or list per vertex."""
    pts = list(pts)
    if (signed_area(pts) > 0) == hole:
        pts = pts[::-1]
        if isinstance(r, (list, tuple)):
            r = list(r)[::-1]
    n = len(pts)
    rs = r if isinstance(r, (list, tuple)) else [r] * n
    segs = []
    allp = []
    for i in range(n):
        p0 = pts[i - 1]; p1 = pts[i]; p2 = pts[(i + 1) % n]
        ux, uy = p1[0] - p0[0], p1[1] - p0[1]; lu = math.hypot(ux, uy); ux /= lu; uy /= lu
        vx, vy = p2[0] - p1[0], p2[1] - p1[1]; lv = math.hypot(vx, vy); vx /= lv; vy /= lv
        rr = rs[i]
        cross = ux * vy - uy * vx
        dot = -(ux * vx + uy * vy)
        ang = math.acos(max(-1, min(1, dot)))  # interior angle
        if rr <= 0 or abs(cross) < 1e-9:
            segs.append(("P", p1)); allp.append(p1); continue
        t = rr / math.tan(ang / 2)
        t = min(t, lu / 2 + 1e-9, lv / 2 + 1e-9) if False else t
        a = (p1[0] - ux * t, p1[1] - uy * t)
        b = (p1[0] + vx * t, p1[1] + vy * t)
        sweep = 1 if cross > 0 else 0
        segs.append(("A", a, b, rr, sweep)); allp += [a, b]
        # sample arc for bbox
        cxn = (-uy, ux) if cross > 0 else (uy, -ux)
        c = (a[0] + cxn[0] * rr, a[1] + cxn[1] * rr)
        a0 = math.atan2(a[1] - c[1], a[0] - c[0]); a1 = math.atan2(b[1] - c[1], b[0] - c[0])
        da = (a1 - a0 + math.pi) % (2 * math.pi) - math.pi
        for k in range(1, 8):
            tt = a0 + da * k / 8
            allp.append((c[0] + rr * math.cos(tt), c[1] + rr * math.sin(tt)))
    d = []
    first = segs[0]
    start = first[2] if first[0] == "A" else first[1]
    d.append(f"M{f(start[0])} {f(start[1])}")
    for s in segs[1:] + [segs[0]]:
        if s[0] == "P":
            d.append(f"L{f(s[1][0])} {f(s[1][1])}")
        else:
            d.append(f"L{f(s[1][0])} {f(s[1][1])} A{f(s[3])} {f(s[3])} 0 0 {s[4]} {f(s[2][0])} {f(s[2][1])}")
    d.append("Z")
    return Shape(" ".join(d), bbox_pts(allp))

def rect(x, y, w, h, r=0, hole=False):
    pts = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
    if r:
        return rounded_polygon(pts, r, hole)
    return polygon(pts, hole)

def rrect(x, y, w, h, r):
    return rect(x, y, w, h, r)

def squircle(x, y, w, h, r, smooth=1.3, hole=False):
    """Rounded rect with smoothed (continuous-curvature-ish) corners: each corner is one cubic
    that starts smooth*r from the corner, keeping the circle's 45-degree point."""
    p = smooth * r
    q = (2.343 * r - p) / 3.0
    x1, y1 = x + w, y + h
    d = [f"M{f(x + p)} {f(y)}", f"L{f(x1 - p)} {f(y)}",
         f"C{f(x1 - q)} {f(y)} {f(x1)} {f(y + q)} {f(x1)} {f(y + p)}",
         f"L{f(x1)} {f(y1 - p)}",
         f"C{f(x1)} {f(y1 - q)} {f(x1 - q)} {f(y1)} {f(x1 - p)} {f(y1)}",
         f"L{f(x + p)} {f(y1)}",
         f"C{f(x + q)} {f(y1)} {f(x)} {f(y1 - q)} {f(x)} {f(y1 - p)}",
         f"L{f(x)} {f(y + p)}",
         f"C{f(x)} {f(y + q)} {f(x + q)} {f(y)} {f(x + p)} {f(y)}", "Z"]
    s = " ".join(d)
    if hole:
        s = reverse_simple(s)
    return Shape(s, (x, y, x1, y1))

def reverse_simple(d):
    raise NotImplementedError("use fill-rule evenodd for squircle holes")

# ---------------------------------------------------------------- circles, rings, sectors

def circle(cx, cy, r, hole=False):
    sw = 0 if hole else 1
    d = (f"M{f(cx + r)} {f(cy)} A{f(r)} {f(r)} 0 1 {sw} {f(cx - r)} {f(cy)} "
         f"A{f(r)} {f(r)} 0 1 {sw} {f(cx + r)} {f(cy)} Z")
    return Shape(d, (cx - r, cy - r, cx + r, cy + r))

def ring(cx, cy, ro, ri):
    return Shape(circle(cx, cy, ro).d + " " + circle(cx, cy, ri, hole=True).d, (cx - ro, cy - ro, cx + ro, cy + ro))

def sector(cx, cy, ro, ri, a0, a1):
    """Annular sector from angle a0 to a1 (a1 > a0, maths CCW). ri may be 0 (pie slice)."""
    if a1 < a0:
        a0, a1 = a1, a0
    large = 1 if (a1 - a0) > 180 else 0
    o1 = pt(cx, cy, ro, a1); o0 = pt(cx, cy, ro, a0)
    d = [f"M{f(o1[0])} {f(o1[1])}", f"A{f(ro)} {f(ro)} 0 {large} 1 {f(o0[0])} {f(o0[1])}"]
    if ri > 0:
        i0 = pt(cx, cy, ri, a0); i1 = pt(cx, cy, ri, a1)
        d += [f"L{f(i0[0])} {f(i0[1])}", f"A{f(ri)} {f(ri)} 0 {large} 0 {f(i1[0])} {f(i1[1])}"]
    else:
        d += [f"L{f(cx)} {f(cy)}"]
    d.append("Z")
    pts = arc_samples(cx, cy, ro, a0, a1) + (arc_samples(cx, cy, ri, a0, a1) if ri > 0 else [(cx, cy)])
    return Shape(" ".join(d), bbox_pts(pts))

# ---------------------------------------------------------------- thick strokes

class L:  # line segment
    def __init__(self, p0, p1):
        self.p0, self.p1 = p0, p1

class A:  # circular arc, from angle a0 to a1 (either direction)
    def __init__(self, c, r, a0, a1):
        self.c, self.r, self.a0, self.a1 = c, r, a0, a1
    @property
    def p0(self): return pt(self.c[0], self.c[1], self.r, self.a0)
    @property
    def p1(self): return pt(self.c[0], self.c[1], self.r, self.a1)

def _offset(seg, d):
    """Offset to the left of travel direction by d (screen 'left')."""
    if isinstance(seg, L):
        (x0, y0), (x1, y1) = seg.p0, seg.p1
        ln = math.hypot(x1 - x0, y1 - y0)
        nx, ny = (y1 - y0) / ln, -(x1 - x0) / ln
        return ("L", (x0 + nx * d, y0 + ny * d), (x1 + nx * d, y1 + ny * d))
    ccw = seg.a1 > seg.a0
    r = seg.r - d if ccw else seg.r + d
    return ("A", seg.c, r, seg.a0, seg.a1)

def _seg_end(o, start=False):
    if o[0] == "L":
        return o[1] if start else o[2]
    _, c, r, a0, a1 = o
    return pt(c[0], c[1], r, a0 if start else a1)

def _seg_cmd(o, reverse=False):
    if o[0] == "L":
        p = o[1] if reverse else o[2]
        return f"L{f(p[0])} {f(p[1])}"
    _, c, r, a0, a1 = o
    if reverse:
        a0, a1 = a1, a0
    p = pt(c[0], c[1], r, a1)
    large = 1 if abs(a1 - a0) > 180 else 0
    sweep = 0 if a1 > a0 else 1
    return f"A{f(r)} {f(r)} 0 {large} {sweep} {f(p[0])} {f(p[1])}"

def stroke(segs, w, cap="round", cap_start=None, cap_end=None):
    """Outline of a constant-width stroke along tangent-continuous line/arc segments."""
    h = w / 2
    cs = cap_start or cap; ce = cap_end or cap
    left = [_offset(s, h) for s in segs]
    right = [_offset(s, -h) for s in segs]
    d = []
    p = _seg_end(left[0], True)
    d.append(f"M{f(p[0])} {f(p[1])}")
    for o in left:
        q = _seg_end(o, True)
        if math.hypot(q[0] - p[0], q[1] - p[1]) > 0.05:
            d.append(f"L{f(q[0])} {f(q[1])}")
        d.append(_seg_cmd(o)); p = _seg_end(o)
    q = _seg_end(right[-1])
    d.append(f"A{f(h)} {f(h)} 0 0 1 {f(q[0])} {f(q[1])}" if ce == "round" else f"L{f(q[0])} {f(q[1])}")
    p = q
    for o in reversed(right):
        q = _seg_end(o)
        if math.hypot(q[0] - p[0], q[1] - p[1]) > 0.05:
            d.append(f"L{f(q[0])} {f(q[1])}")
        d.append(_seg_cmd(o, reverse=True)); p = _seg_end(o, True)
    q = _seg_end(left[0], True)
    d.append(f"A{f(h)} {f(h)} 0 0 1 {f(q[0])} {f(q[1])}" if cs == "round" else f"L{f(q[0])} {f(q[1])}")
    d.append("Z")
    # bbox by sampling
    pts = []
    for s in segs:
        if isinstance(s, L):
            pts += [s.p0, s.p1]
        else:
            pts += arc_samples(s.c[0], s.c[1], s.r, s.a0, s.a1)
    bb = bbox_pts(pts)
    return Shape(" ".join(d), (bb[0] - h, bb[1] - h, bb[2] + h, bb[3] + h))

# ---------------------------------------------------------------- transforms

import re
_num = re.compile(r"-?\d*\.?\d+(?:e-?\d+)?")

def transform_d(d, fn, scale=1.0):
    """Apply point function fn to absolute path data made by this module (M L C A Z).
    For A commands the radii are multiplied by scale (uniform transforms only)."""
    toks = re.findall(r"[MLCAZHV]|-?\d*\.?\d+(?:e-?\d+)?", d)
    out = []; i = 0; cmd = None
    flip = scale < 0
    s = abs(scale)
    while i < len(toks):
        t = toks[i]
        if t in "MLCAZ":
            cmd = t; out.append(t); i += 1
            if t == "Z":
                continue
        if cmd in ("M", "L"):
            x, y = fn(float(toks[i]), float(toks[i + 1])); out.append(f"{f(x)} {f(y)}"); i += 2
        elif cmd == "C":
            for _ in range(3):
                x, y = fn(float(toks[i]), float(toks[i + 1])); out.append(f"{f(x)} {f(y)}"); i += 2
        elif cmd == "A":
            rx, ry, rot, la, sw = float(toks[i]), float(toks[i + 1]), toks[i + 2], toks[i + 3], int(toks[i + 4])
            x, y = fn(float(toks[i + 5]), float(toks[i + 6]))
            if flip:
                sw = 1 - sw
            out.append(f"{f(rx * s)} {f(ry * s)} {rot} {la} {sw} {f(x)} {f(y)}"); i += 7
    return " ".join(out).replace(" L", " L").replace("M ", "M").replace("L ", "L").replace("C ", "C").replace("A ", "A")

def tf(shape, sx=1, sy=None, tx=0, ty=0, rot=0, about=(0, 0)):
    """Uniform scale (sx==sy, or a mirror with sy=-sx / sx=-sy), rotation (deg, maths CCW
    on screen), then translate. Returns a new Shape."""
    sy = sx if sy is None else sy
    ca, sa = math.cos(math.radians(rot)), math.sin(math.radians(rot))
    def fn(x, y):
        x -= about[0]; y -= about[1]
        x, y = x * sx, y * sy
        x, y = x * ca + y * sa, -x * sa + y * ca
        return x + about[0] + tx, y + about[1] + ty
    mirror = (sx * sy) < 0
    d = transform_d(shape.d, fn, scale=(-abs(sx) if mirror else abs(sx)))
    bb = shape.bbox
    corners = [fn(bb[0], bb[1]), fn(bb[2], bb[1]), fn(bb[2], bb[3]), fn(bb[0], bb[3])]
    return Shape(d, bbox_pts(corners))

# ---------------------------------------------------------------- svg output

def svg_doc(body, vb, title, extra=""):
    x, y, w, h = vb
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{f(x)} {f(y)} {f(w)} {f(h)}" '
            f'width="{f(w)}" height="{f(h)}" role="img" aria-labelledby="title">\n'
            f'  <title id="title">{title}</title>\n{extra}{body}</svg>\n')

def path_el(shape, fill="#0e0e0e", evenodd=False, ident=None):
    fr = ' fill-rule="evenodd"' if evenodd else ""
    i = f' id="{ident}"' if ident else ""
    return f'  <path{i} fill="{fill}"{fr} d="{shape.d}"/>\n'

# ---------------------------------------------------------------- pen for custom outlines

def ang(c, p):
    """Maths angle (deg) of point p seen from centre c."""
    return math.degrees(math.atan2(-(p[1] - c[1]), p[0] - c[0]))

class Pen:
    """Build one closed contour from lines and centre-defined arcs.
    arc(c, r, to_angle, ccw) draws from the current point (assumed on the circle)."""
    def __init__(self, p):
        self.d = [f"M{f(p[0])} {f(p[1])}"]
        self.cur = p
        self.pts = [p]

    def line(self, p):
        self.d.append(f"L{f(p[0])} {f(p[1])}"); self.cur = p; self.pts.append(p); return self

    def arc(self, c, r, a_to, ccw):
        a_from = ang(c, self.cur)
        if ccw:
            span = (a_to - a_from) % 360
        else:
            span = (a_from - a_to) % 360
        if span < 1e-6:
            span = 360
        # split arcs >= 180 for robustness
        steps = 1 if span < 179 else 2
        for k in range(1, steps + 1):
            a = a_from + (span * k / steps) * (1 if ccw else -1)
            p = pt(c[0], c[1], r, a)
            self.d.append(f"A{f(r)} {f(r)} 0 0 {0 if ccw else 1} {f(p[0])} {f(p[1])}")
        for k in range(1, 13):
            a = a_from + (span * k / 12) * (1 if ccw else -1)
            self.pts.append(pt(c[0], c[1], r, a))
        self.cur = pt(c[0], c[1], r, a_to)
        return self

    def arc_to(self, c, p, ccw):
        r = math.hypot(p[0] - c[0], p[1] - c[1])
        return self.arc(c, r, ang(c, p), ccw)

    def cubic(self, c1, c2, p):
        self.d.append(f"C{f(c1[0])} {f(c1[1])} {f(c2[0])} {f(c2[1])} {f(p[0])} {f(p[1])}")
        self.cur = p; self.pts += [c1, c2, p]; return self

    def close(self):
        self.d.append("Z")
        return Shape(" ".join(self.d), bbox_pts(self.pts))

def fit(shape, cx=128, cy=128, max_size=None, dy=0):
    """Centre a shape's bbox on (cx, cy+dy); scale down if bigger than max_size."""
    x0, y0, x1, y1 = shape.bbox
    k = 1.0
    if max_size:
        k = min(1.0, max_size / max(x1 - x0, y1 - y0))
    mx, my = (x0 + x1) / 2, (y0 + y1) / 2
    return tf(shape, k, tx=cx - mx * k, ty=cy + dy - my * k)

def circle_fillet(c1, r1, c2, r2, rf, side=1):
    """Fillet circle of radius rf externally tangent to circles (c1,r1) and (c2,r2).
    Returns (centre, tangent point on circle 1, tangent point on circle 2)."""
    a = r1 + rf; b = r2 + rf
    dx, dy = c2[0] - c1[0], c2[1] - c1[1]; D = math.hypot(dx, dy)
    x = (a * a - b * b + D * D) / (2 * D)
    h = math.sqrt(max(0, a * a - x * x))
    ux, uy = dx / D, dy / D
    fc = (c1[0] + ux * x - uy * h * side, c1[1] + uy * x + ux * h * side)
    t1 = (c1[0] + (fc[0] - c1[0]) * r1 / a, c1[1] + (fc[1] - c1[1]) * r1 / a)
    t2 = (c2[0] + (fc[0] - c2[0]) * r2 / b, c2[1] + (fc[1] - c2[1]) * r2 / b)
    return fc, t1, t2
