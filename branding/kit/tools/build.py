#!/usr/bin/env python3
"""Build the Ludrift brand kit.

    python3 tools/build.py            # run from branding/kit/

Writes logo/svg, logo/png, icons/hicolor, colors/ and guidelines.html. Needs Python 3 and
rsvg-convert (librsvg) for the PNGs. No network.
"""
import math, os, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
KIT = os.path.dirname(HERE)
sys.path.insert(0, HERE)

import geometry as G
import palette as P

COLOURS = {                       # file suffix -> fill
    "mint": P.BRAND["mint"]["hex"],
    "black": P.BRAND["near_black"]["hex"],
    "white": P.BRAND["white"]["hex"],
    "current": "currentColor",
}
PNG_SIZES = (512, 1024)
ICON_SIZES = (16, 22, 24, 32, 48, 64, 128, 256, 512)

# ------------------------------------------------------------------ layout (die units: die = 196)
DIE = G.MASTER["die"]
X_UNIT = 2 * G.MASTER["pip"]      # clear-space unit x = one pip diameter (42)
WM_SCALE = 0.90                   # wordmark cap height = 90 (0.46 of the die)
GAP_H = 56.0                      # symbol to wordmark, horizontal lockup (4/3 x)
GAP_S = X_UNIT                    # symbol to wordmark top, stacked lockup (1 x)


def svg_doc(paths, vb, title):
    x, y, w, h = vb
    body = "".join(paths)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{G.f(x)} {G.f(y)} {G.f(w)} {G.f(h)}" '
            f'width="{G.f(w)}" height="{G.f(h)}" role="img" aria-labelledby="title">\n'
            f'  <title id="title">{title}</title>\n{body}</svg>\n')


def path_el(shape, fill, ident=None):
    i = f' id="{ident}"' if ident else ""
    return f'  <path{i} fill="{fill}" d="{shape.d}"/>\n'


def ceil_box(x0, y0, x1, y1):
    return (math.floor(x0), math.floor(y0), math.ceil(x1) - math.floor(x0), math.ceil(y1) - math.floor(y0))


# ------------------------------------------------------------------ the five logo forms

def symbol():
    holed, _, _ = G.pip_l(**G.MASTER)
    off = (256 - DIE) / 2
    return {"symbol": holed.moved(1, -off, -off)}, (0, 0, DIE, DIE)


def symbol_small():
    holed, _, _ = G.pip_l(**G.SMALL)
    d = G.SMALL["die"]; off = (256 - d) / 2
    return {"symbol": holed.moved(1, -off, -off)}, (0, 0, d, d)


def word_shape(k):
    wm, adv = G.wordmark()
    return wm.moved(k), adv * k


def horizontal():
    sym, _ = symbol()
    wm, wadv = word_shape(WM_SCALE)
    base = DIE / 2 + 100 * WM_SCALE / 2           # cap block centred on the die
    wm = wm.moved(1, DIE + GAP_H, base)
    x0, y0, x1, y1 = wm.bbox
    return {"symbol": sym["symbol"], "wordmark": wm}, ceil_box(0, 0, max(x1, DIE), DIE)


def stacked():
    sym, _ = symbol()
    wm, wadv = word_shape(WM_SCALE)
    bx0, by0, bx1, by1 = wm.bbox                  # bbox relative to baseline at y = 0
    width = bx1 - bx0
    dx_sym = (width - DIE) / 2
    wm = wm.moved(1, -bx0, DIE + GAP_S - by0)
    s = sym["symbol"].moved(1, dx_sym, 0)
    x0, y0, x1, y1 = wm.bbox
    return {"symbol": s, "wordmark": wm}, ceil_box(0, 0, width, y1)


def wordmark_only():
    wm, _ = word_shape(1.0)
    x0, y0, x1, y1 = wm.bbox
    wm = wm.moved(1, -x0, -y0)
    return {"wordmark": wm}, ceil_box(0, 0, x1 - x0, y1 - y0)


FORMS = {
    "symbol": ("Ludrift symbol", symbol),
    "symbol-small": ("Ludrift symbol, small cut for 16 to 32 px", symbol_small),
    "horizontal": ("Ludrift logo, horizontal", horizontal),
    "stacked": ("Ludrift logo, stacked", stacked),
    "wordmark": ("Ludrift wordmark", wordmark_only),
}


def render_png(svg_path, png_path, size, square=False):
    """Long side = size, transparent background."""
    import re
    vb = re.search(r'viewBox="([^"]+)"', open(svg_path).read()).group(1).split()
    w, h = float(vb[2]), float(vb[3])
    if square or w == h:
        args = ["-w", str(size), "-h", str(size)]
    elif w >= h:
        args = ["-w", str(size)]
    else:
        args = ["-h", str(size)]
    subprocess.run(["rsvg-convert", *args, svg_path, "-o", png_path], check=True)


def build_logos():
    svgdir = os.path.join(KIT, "logo", "svg"); pngdir = os.path.join(KIT, "logo", "png")
    for d in (svgdir, pngdir):
        shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
    written = []
    for name, (title, fn) in FORMS.items():
        parts, vb = fn()
        for cname, fill in COLOURS.items():
            paths = [path_el(s, fill, ident) for ident, s in parts.items()]
            t = f"{title} ({'follows the current colour' if cname == 'current' else cname})"
            p = os.path.join(svgdir, f"ludrift-{name}-{cname}.svg")
            open(p, "w").write(svg_doc(paths, vb, t))
            written.append(p)
            if cname != "current":
                for size in PNG_SIZES:
                    render_png(p, os.path.join(pngdir, f"ludrift-{name}-{cname}-{size}.png"), size)
    return written


# ------------------------------------------------------------------ desktop icons

ICON_DIE = 216.0                  # the master die, enlarged to 216/256 for the app-icon grid


def icon_master_svg():
    """App icon (48 px and up): the solid mint die with near-black pips. Pips are drawn on the die
    rather than cut out, so the icon looks the same on light and dark desktops."""
    k = ICON_DIE / DIE
    _, pips, body = G.pip_l(**G.MASTER)
    body = body.moved(k, 128 * (1 - k), 128 * (1 - k))
    pips = pips.moved(k, 128 * (1 - k), 128 * (1 - k))
    paths = [path_el(body, COLOURS["mint"], "die"), path_el(pips, COLOURS["black"], "pips")]
    return svg_doc(paths, (0, 0, 256, 256), "Ludrift")


def icon_pixel_svg(n):
    """16-32 px: the small cut, snapped to the pixel grid."""
    _, pips, body = G.pip_l_pixel(n)
    paths = [path_el(body, COLOURS["mint"], "die"), path_el(pips, COLOURS["black"], "pips")]
    return svg_doc(paths, (0, 0, n, n), "Ludrift")


def icon_symbolic_svg():
    """Single-colour 16 x 16 symbolic icon: the pixel-snapped small cut with real holes."""
    holed, _, _ = G.pip_l_pixel(16)
    return svg_doc([path_el(holed, "#2e3436")], (0, 0, 16, 16), "Ludrift")


def build_icons():
    root = os.path.join(KIT, "icons", "hicolor")
    shutil.rmtree(root, ignore_errors=True)
    src = os.path.join(KIT, "icons", "source")
    shutil.rmtree(src, ignore_errors=True); os.makedirs(src)
    master = os.path.join(src, "ludrift-icon.svg")
    open(master, "w").write(icon_master_svg())
    for n in (16, 22, 24, 32):
        open(os.path.join(src, f"ludrift-icon-{n}.svg"), "w").write(icon_pixel_svg(n))
    for n in ICON_SIZES:
        d = os.path.join(root, f"{n}x{n}", "apps"); os.makedirs(d)
        s = os.path.join(src, f"ludrift-icon-{n}.svg") if n <= 32 else master
        render_png(s, os.path.join(d, "ludrift.png"), n, square=True)
    d = os.path.join(root, "scalable", "apps"); os.makedirs(d)
    shutil.copy(master, os.path.join(d, "ludrift.svg"))
    d = os.path.join(root, "symbolic", "apps"); os.makedirs(d)
    open(os.path.join(d, "ludrift-symbolic.svg"), "w").write(icon_symbolic_svg())


def main():
    build_logos()
    build_icons()
    P.write(os.path.join(KIT, "colors"))
    import guidelines
    guidelines.write(os.path.join(KIT, "guidelines.html"))
    print("kit built in", KIT)


if __name__ == "__main__":
    main()
