#!/usr/bin/env python3
"""Render review sheets (PNG) for the Ludrift logo concepts.

    python3 tools/sheets.py          # from branding/logos/, after tools/build.py

Needs rsvg-convert (librsvg) and Python Pillow. Writes into sheets/:
  all-dark.png      every concept on the app's dark ground (mark in the mint accent, lockup in text grey)
  all-light.png     every concept on light (#f5f5f5), one colour
  small-sizes.png   true 16 px and 32 px renders on dark and light, plus the 16 px render magnified 4x
  accent-hues.png   every symbol in one colour of several system-accent hues
  top10/NN-slug.png one sheet per top-10 concept with its variations
  pip-l-icon-sizes.png  Pip L (and its best variations) at 16-256 px on dark and light
  pip-l-lockups.png     every Pip L lockup side by side
"""
import json, os, re, subprocess, sys, tempfile, hashlib
from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SHEETS = os.path.join(ROOT, "sheets")
INK = "#0e0e0e"

GROUND, ISLAND, CARD, TEXT, MUTED = "#0e0e0e", "#171717", "#1c1c1c", "#ebebeb", "#8a8a8a"
LIGHT_GROUND, LIGHT_CARD, LIGHT_MUTED = "#f5f5f5", "#ffffff", "#6b6b6b"
MINT = "#8fd9a8"
ISLAND = "#171717"
HUES = [("mint", MINT), ("blue", "#7ab8f5"), ("amber", "#f2b866"), ("rose", "#f08fb0"), ("violet", "#b49cf2")]

def font(size, bold=False):
    for f in ("/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
              "/usr/share/fonts/noto/NotoSans-Regular.ttf",
              "/usr/share/fonts/TTF/DejaVuSans.ttf"):
        if os.path.exists(f):
            return ImageFont.truetype(f, size)
    return ImageFont.load_default()

TMP = tempfile.mkdtemp(prefix="ludrift-sheets-")
_cache = {}

def render(svg_path, color, w=None, h=None):
    """Render an SVG recoloured to one colour; returns a PIL RGBA image."""
    key = (svg_path, color, w, h)
    if key in _cache:
        return _cache[key]
    src = open(svg_path).read()
    src = src.replace(INK, color).replace("#8fd9a8", color if color != INK else "#8fd9a8")
    tag = hashlib.md5(repr(key).encode()).hexdigest()[:12]
    s = os.path.join(TMP, tag + ".svg"); p = os.path.join(TMP, tag + ".png")
    open(s, "w").write(src)
    cmd = ["rsvg-convert", s, "-o", p]
    if w: cmd[1:1] = ["-w", str(w)]
    if h: cmd[1:1] = ["-h", str(h)]
    subprocess.run(cmd, check=True)
    im = Image.open(p).convert("RGBA")
    _cache[key] = im
    return im

def render_keep(svg_path, w=None, h=None):
    """Render without recolouring (two-tone variations keep their accent)."""
    key = (svg_path, "keep", w, h)
    if key in _cache:
        return _cache[key]
    tag = hashlib.md5(repr(key).encode()).hexdigest()[:12]
    p = os.path.join(TMP, tag + ".png")
    cmd = ["rsvg-convert", svg_path, "-o", p]
    if w: cmd[1:1] = ["-w", str(w)]
    if h: cmd[1:1] = ["-h", str(h)]
    subprocess.run(cmd, check=True)
    im = Image.open(p).convert("RGBA"); _cache[key] = im
    return im

def recolor_keep_accent(svg_path, ink, accent):
    src = open(svg_path).read().replace(INK, ink).replace("#8fd9a8", accent)
    tag = hashlib.md5((svg_path + ink + accent).encode()).hexdigest()[:12]
    s = os.path.join(TMP, tag + "-k.svg"); open(s, "w").write(src)
    return s

def rounded(draw, box, r, fill):
    draw.rounded_rectangle(box, r, fill=fill)

def paste_center(canvas, im, cx, cy):
    canvas.alpha_composite(im, (int(cx - im.width / 2), int(cy - im.height / 2)))

def fit_lockup(path, color, max_w, max_h):
    im = render(path, color, h=max_h)
    if im.width > max_w:
        im = render(path, color, w=max_w)
    return im

def load():
    return json.load(open(os.path.join(ROOT, "concepts.json")))

def fpath(c, label):
    for f in c["files"]:
        if f["label"] == label:
            return os.path.join(ROOT, f["path"])

# ------------------------------------------------------------------ overview sheets

def overview(dark=True, out="all-dark.png"):
    cs = load()
    cols = 4
    cw, ch = 520, 470
    pad = 28
    head = 150
    rows = (len(cs) + cols - 1) // cols
    W = pad + cols * (cw + pad); H = head + rows * (ch + pad) + pad
    bg = GROUND if dark else LIGHT_GROUND
    card = ISLAND if dark else LIGHT_CARD
    tc = TEXT if dark else INK
    mc = MUTED if dark else LIGHT_MUTED
    canvas = Image.new("RGBA", (W, H), bg)
    d = ImageDraw.Draw(canvas)
    d.text((pad, 40), "Ludrift — logo concepts", font=font(44), fill=tc)
    sub = ("On the app's dark ground: symbol in the mint accent, lockup in text grey. ★ = top 10."
           if dark else "On light (#f5f5f5), one colour (#0e0e0e). ★ = top 10.")
    d.text((pad, 98), sub, font=font(22), fill=mc)
    for i, c in enumerate(cs):
        x = pad + (i % cols) * (cw + pad); y = head + (i // cols) * (ch + pad)
        rounded(d, (x, y, x + cw, y + ch), 26, card)
        markc = MINT if dark else INK
        lockc = TEXT if dark else INK
        m = render(fpath(c, "symbol"), markc, 220, 220)
        paste_center(canvas, m, x + cw / 2, y + 150)
        lk = fit_lockup(fpath(c, "horizontal lockup"), lockc, cw - 40, 100)
        paste_center(canvas, lk, x + cw / 2, y + 322)
        star = "  ★" if c["top10"] else ""
        d.text((x + 24, y + 392), f"{c['id']}  {c['name']}{star}", font=font(24), fill=tc)
        d.text((x + 24, y + 426), c["type"], font=font(18), fill=mc)
    canvas.convert("RGB").save(os.path.join(SHEETS, out))

def small_sizes(out="small-sizes.png"):
    cs = load()
    cols = 4
    cw, ch = 520, 176
    pad = 24; head = 170
    rows = (len(cs) + cols - 1) // cols
    W = pad + cols * (cw + pad); H = head + rows * (ch + pad) + pad
    canvas = Image.new("RGBA", (W, H), "#2a2a2a")
    d = ImageDraw.Draw(canvas)
    d.text((pad, 36), "Ludrift — small-size test", font=font(44), fill=TEXT)
    d.text((pad, 96), "Each cell: true 32 px and 16 px renders on dark (#0e0e0e) and light (#f5f5f5), "
                      "then the same 16 px render magnified 4x (nearest neighbour) so the pixels can be judged.",
           font=font(20), fill="#bdbdbd")
    for i, c in enumerate(cs):
        x = pad + (i % cols) * (cw + pad); y = head + (i // cols) * (ch + pad)
        rounded(d, (x, y, x + cw, y + ch), 18, "#1c1c1c")
        d.text((x + 18, y + 12), f"{c['id']}  {c['name']}", font=font(20), fill=TEXT)
        sym = fpath(c, "symbol")
        # dark panel
        rounded(d, (x + 16, y + 48, x + 250, y + ch - 14), 12, GROUND)
        rounded(d, (x + 266, y + 48, x + cw - 16, y + ch - 14), 12, LIGHT_GROUND)
        cy = y + 48 + (ch - 62) // 2
        for (px, bgc, col) in ((x + 16, GROUND, "#ebebeb"), (x + 266, LIGHT_GROUND, INK)):
            m32 = render(sym, col, 32, 32); m16 = render(sym, col, 16, 16)
            canvas.alpha_composite(m32, (px + 20, cy - 16))
            canvas.alpha_composite(m16, (px + 72, cy - 8))
            big = m16.resize((64, 64), Image.NEAREST)
            tile = Image.new("RGBA", (64, 64), bgc); tile.alpha_composite(big)
            canvas.alpha_composite(tile, (px + 112, cy - 32))
            mint = render(sym, MINT if bgc == GROUND else "#2f7d4f", 16, 16)
            canvas.alpha_composite(mint, (px + 196, cy - 8))
    canvas.convert("RGB").save(os.path.join(SHEETS, out))

def accent_hues(out="accent-hues.png"):
    cs = load()
    cell = 92; pad = 24; head = 150; lab = 300
    W = pad + lab + len(HUES) * cell * 2 + pad
    H = head + len(cs) * cell + pad
    canvas = Image.new("RGBA", (W, H), GROUND)
    d = ImageDraw.Draw(canvas)
    d.text((pad, 36), "One colour, any accent", font=font(44), fill=TEXT)
    d.text((pad, 96), "The app can follow the system accent, so each symbol is shown in single hues on an island (#171717) and on light.",
           font=font(20), fill=MUTED)
    for j, (n, hx) in enumerate(HUES):
        d.text((pad + lab + j * cell * 2 + 8, head - 34), n, font=font(18), fill=MUTED)
    for i, c in enumerate(cs):
        y = head + i * cell
        d.text((pad, y + 30), f"{c['id']}  {c['name']}", font=font(22), fill=TEXT)
        sym = fpath(c, "symbol")
        for j, (n, hx) in enumerate(HUES):
            x = pad + lab + j * cell * 2
            rounded(d, (x, y + 6, x + cell - 10, y + cell - 4), 14, ISLAND)
            paste_center(canvas, render(sym, hx, 60, 60), x + (cell - 10) / 2, y + cell / 2 + 1)
            rounded(d, (x + cell, y + 6, x + 2 * cell - 10, y + cell - 4), 14, LIGHT_GROUND)
            dark_hue = darken(hx)
            paste_center(canvas, render(sym, dark_hue, 60, 60), x + cell + (cell - 10) / 2, y + cell / 2 + 1)
    canvas.convert("RGB").save(os.path.join(SHEETS, out))

def darken(hx, k=0.55):
    r, g, b = int(hx[1:3], 16), int(hx[3:5], 16), int(hx[5:7], 16)
    return "#%02x%02x%02x" % (int(r * k), int(g * k), int(b * k))

# ------------------------------------------------------------------ per top-10 sheets

def themed(path, dark, mono, w=None, h=None):
    """Render a file for a dark or light ground. One-colour files are drawn in `mono`;
    two-tone files keep their accent (deep green on light grounds, and on dark grounds when the
    accent sits on top of the light ink shape); the island version keeps its fixed tile colour."""
    txt = open(path).read()
    island = ISLAND in txt
    two = "#8fd9a8" in txt
    if not (two or island):
        return render(path, mono, w, h)
    if dark:
        ink, acc = TEXT, ("#2f7d4f" if "accent-pip" in path else MINT)
    else:
        ink, acc = INK, (MINT if island else "#2f7d4f")
    return render_keep(recolor_keep_accent(path, ink, acc), w, h)

def fit_themed(path, dark, mono, max_w, max_h):
    im = themed(path, dark, mono, h=max_h)
    if im.width > max_w:
        im = themed(path, dark, mono, w=max_w)
    return im

def items_for(c):
    items = [("original", fpath(c, "symbol"), fpath(c, "horizontal lockup"))]
    for f in c["files"]:
        if f["label"].startswith("variation:") and f["label"].endswith("(symbol)"):
            vl = f["label"][len("variation: "):-len(" (symbol)")]
            lk = os.path.join(ROOT, f["path"].replace("-mark.svg", "-lockup.svg"))
            items.append((vl, os.path.join(ROOT, f["path"]), lk))
    return items

def top10_sheets(per_row=5):
    cs = [c for c in load() if c["top10"]]
    os.makedirs(os.path.join(SHEETS, "top10"), exist_ok=True)
    for c in cs:
        items = items_for(c)
        n = len(items); cols = min(n, per_row); rows = (n + per_row - 1) // per_row
        colw = 560; pad = 30; head = 190
        dh, lh = 570, 420
        blockh = dh + pad + lh
        W = pad + cols * (colw + pad); H = head + rows * (blockh + pad * 2)
        canvas = Image.new("RGBA", (W, H), GROUND)
        d = ImageDraw.Draw(canvas)
        d.text((pad, 34), f"{c['id']}  {c['name']}", font=font(46), fill=TEXT)
        d.text((pad, 98), c["type"], font=font(22), fill=MINT)
        d.text((pad, 136), wrap(c["idea"], 150), font=font(19), fill=MUTED)
        for k, (lab, sym, lk) in enumerate(items):
            x = pad + (k % per_row) * (colw + pad); y = head + (k // per_row) * (blockh + pad * 2)
            island = ISLAND in open(sym).read()
            if island:
                d.rounded_rectangle((x, y, x + colw, y + dh), 26, fill=GROUND, outline="#2c2c2c", width=2)
            else:
                rounded(d, (x, y, x + colw, y + dh), 26, ISLAND)
            paste_center(canvas, themed(sym, True, MINT, 210, 210), x + colw / 2, y + 135)
            paste_center(canvas, fit_themed(lk, True, TEXT, colw - 50, 110), x + colw / 2, y + 350)
            yy = y + 440; sx = x + 40
            for sz in (64, 32, 16):
                im = themed(sym, True, TEXT, sz, sz); canvas.alpha_composite(im, (sx, int(yy + 40 - sz / 2))); sx += sz + 30
            big = themed(sym, True, TEXT, 16, 16).resize((64, 64), Image.NEAREST)
            canvas.alpha_composite(big, (sx + 20, int(yy + 8)))
            y2 = y + dh + pad
            rounded(d, (x, y2, x + colw, y2 + lh), 26, LIGHT_GROUND)
            paste_center(canvas, themed(sym, False, INK, 210, 210), x + colw / 2, y2 + 135)
            paste_center(canvas, fit_themed(lk, False, INK, colw - 50, 110), x + colw / 2, y2 + 340)
            d.text((x + 22, y + 16), lab, font=font(22), fill=TEXT)
        canvas.convert("RGB").save(os.path.join(SHEETS, "top10", f"{c['id']}-{c['slug']}.png"))

# ------------------------------------------------------------------ Pip L focus sheets

def pip_concept():
    return next(c for c in load() if c["id"] == "06")

def pip_icon_sizes(out="pip-l-icon-sizes.png"):
    c = pip_concept()
    by = {lab: sym for lab, sym, lk in items_for(c)}
    rows = [("06 Pip L, refined master", by["original"]),
            ("f  small-size cut (16-32 px)", next(v for k, v in by.items() if k.startswith("small-size cut"))),
            ("e  island tile", next(v for k, v in by.items() if k.startswith("island tile"))),
            ("d  accent corner pip", next(v for k, v in by.items() if k.startswith("two-tone: accent"))),
            ("h  stencil cut", next(v for k, v in by.items() if k.startswith("stencil")))]
    sizes = [16, 24, 32, 48, 64, 128, 256]
    pad = 28; lab = 330; gap = 26
    strip_w = sum(sizes) + gap * (len(sizes) - 1) + 40 + 64 + 40
    strip_h = 256 + 80
    W = pad + lab + strip_w * 2 + pad * 2
    head = 170
    H = head + len(rows) * (strip_h + pad) + pad
    canvas = Image.new("RGBA", (W, H), "#262626")
    d = ImageDraw.Draw(canvas)
    d.text((pad, 34), "Pip L — app-icon sizes", font=font(44), fill=TEXT)
    d.text((pad, 96), "True renders at 16, 24, 32, 48, 64, 128 and 256 px on #0e0e0e (symbol in mint) and #f5f5f5 (symbol in #0e0e0e); "
                      "the last tile is the 16 px render magnified 4x.", font=font(20), fill="#bdbdbd")
    for i, (name, sym) in enumerate(rows):
        y = head + i * (strip_h + pad)
        d.text((pad, y + strip_h / 2 - 14), name, font=font(22), fill=TEXT)
        for j, (bg, dark) in enumerate(((GROUND, True), (LIGHT_GROUND, False))):
            x0 = pad + lab + j * (strip_w + pad)
            rounded(d, (x0, y, x0 + strip_w, y + strip_h), 20, bg)
            x = x0 + 20
            base = y + strip_h - 40
            for sz in sizes:
                im = themed(sym, dark, MINT if dark else INK, sz, sz)
                canvas.alpha_composite(im, (x, base - sz))
                d.text((x, base + 8), f"{sz}", font=font(14), fill=MUTED if dark else LIGHT_MUTED)
                x += sz + gap
            big = themed(sym, dark, MINT if dark else INK, 16, 16).resize((64, 64), Image.NEAREST)
            tile = Image.new("RGBA", (64, 64), bg); tile.alpha_composite(big)
            canvas.alpha_composite(tile, (x + 14, base - 64))
            d.text((x + 14, base + 8), "16 x4", font=font(14), fill=MUTED if dark else LIGHT_MUTED)
    canvas.convert("RGB").save(os.path.join(SHEETS, out))

def pip_lockups(out="pip-l-lockups.png", per_row=2):
    c = pip_concept()
    items = items_for(c)
    pad = 28; head = 160
    cw, ch = 1060, 250
    rows = (len(items) + per_row - 1) // per_row
    W = pad + per_row * 2 * (cw // 2 + pad) + pad
    W = pad + per_row * (cw + pad)
    H = head + rows * (ch * 2 + pad * 2) + pad
    canvas = Image.new("RGBA", (W, H), "#262626")
    d = ImageDraw.Draw(canvas)
    d.text((pad, 34), "Pip L — lockups, side by side", font=font(44), fill=TEXT)
    d.text((pad, 96), "Each variation with the Ludrift wordmark, on #0e0e0e and on #f5f5f5.", font=font(20), fill="#bdbdbd")
    for k, (lab, sym, lk) in enumerate(items):
        x = pad + (k % per_row) * (cw + pad); y = head + (k // per_row) * (ch * 2 + pad * 2)
        rounded(d, (x, y, x + cw, y + ch), 20, GROUND)
        rounded(d, (x, y + ch + 8, x + cw, y + 2 * ch + 8), 20, LIGHT_GROUND)
        paste_center(canvas, fit_themed(lk, True, TEXT, cw - 120, 170), x + cw / 2, y + ch / 2 + 12)
        paste_center(canvas, fit_themed(lk, False, INK, cw - 120, 170), x + cw / 2, y + ch + 8 + ch / 2)
        d.text((x + 20, y + 14), lab if lab != "original" else "refined master", font=font(20), fill=MUTED)
    canvas.convert("RGB").save(os.path.join(SHEETS, out))

def wrap(t, n):
    words = t.split(); lines = []; cur = ""
    for w in words:
        if len(cur) + len(w) + 1 > n:
            lines.append(cur); cur = w
        else:
            cur = (cur + " " + w).strip()
    lines.append(cur)
    return "\n".join(lines)

if __name__ == "__main__":
    os.makedirs(SHEETS, exist_ok=True)
    which = sys.argv[1:] or ["dark", "light", "small", "hues", "top10", "pip"]
    if "dark" in which: overview(True, "all-dark.png")
    if "light" in which: overview(False, "all-light.png")
    if "small" in which: small_sizes()
    if "hues" in which: accent_hues()
    if "top10" in which: top10_sheets()
    if "pip" in which: pip_icon_sizes(); pip_lockups()
    print("sheets written to", SHEETS)
