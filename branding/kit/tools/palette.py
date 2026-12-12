"""Ludrift colours: brand colours, the app's dark palette and the matching light palette.

Neutral greys only (R = G = B). Contrast follows WCAG 2.x (relative luminance).
"""
import json

BRAND = {
    "mint":       {"hex": "#8fd9a8", "use": "The logo outside the app, on dark grounds. The app's default accent (dark theme)."},
    "mint_deep":  {"hex": "#267046", "use": "Accent in the light theme: links, filled buttons with white text."},
    "near_black": {"hex": "#0e0e0e", "use": "The logo on light grounds. Same value as the dark ground."},
    "white":      {"hex": "#ffffff", "use": "The logo on photos, colour fields or anything too busy for mint."},
}

# The app's dark palette (crates/ludrift-app/src/theme.rs).
DARK = {
    "ground":    "#0e0e0e",
    "flyout":    "#121212",
    "island":    "#171717",
    "card":      "#1c1c1c",
    "control":   "#252525",
    "hover":     "#2c2c2c",
    "edge":      "#2e2e2e",
    "text":      "#ebebeb",
    "text_dim":  "#a0a0a0",
    "accent":    "#8fd9a8",
    "on_accent": "#0f1f15",
}

# Proposed light palette: same tokens, Fluent-like neutral light greys. In light themes the
# ground is the darkest surface and raised surfaces get lighter; hover darkens instead of lightening.
LIGHT = {
    "ground":    "#eeeeee",
    "flyout":    "#fafafa",
    "island":    "#f6f6f6",
    "card":      "#fbfbfb",
    "control":   "#ffffff",
    "hover":     "#efefef",
    "edge":      "#d4d4d4",
    "text":      "#1b1b1b",
    "text_dim":  "#5c5c5c",
    "accent":    "#267046",
    "on_accent": "#ffffff",
}

ROLES = {
    "ground":    "Window background, behind everything.",
    "flyout":    "Menus, popovers and tooltips.",
    "island":    "The rounded panels that float on the ground.",
    "card":      "Items inside an island (a game, a setting group).",
    "control":   "Buttons, inputs, toggles at rest.",
    "hover":     "Controls under the pointer.",
    "edge":      "Hairline borders and dividers (decoration, not the only cue).",
    "text":      "Primary text and icons.",
    "text_dim":  "Secondary text: paths, sizes, hints.",
    "accent":    "Selection, focus, the primary action. Follows the system accent when available.",
    "on_accent": "Text and icons on an accent fill.",
}

SURFACES = ["ground", "flyout", "island", "card", "control", "hover"]


def _lin(c):
    c /= 255
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def luminance(h):
    h = h.lstrip("#")
    r, g, b = (int(h[i:i + 2], 16) for i in (0, 2, 4))
    return 0.2126 * _lin(r) + 0.7152 * _lin(g) + 0.0722 * _lin(b)


def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def rgb(h):
    h = h.lstrip("#")
    return [int(h[i:i + 2], 16) for i in (0, 2, 4)]


def cmyk(h):
    """Naive RGB to CMYK, whole percentages. A starting point for print, not a proof."""
    r, g, b = (v / 255 for v in rgb(h))
    k = 1 - max(r, g, b)
    if k >= 1:
        return [0, 0, 0, 100]
    c = (1 - r - k) / (1 - k); m = (1 - g - k) / (1 - k); y = (1 - b - k) / (1 - k)
    return [round(c * 100), round(m * 100), round(y * 100), round(k * 100)]


def checks(p):
    """Contrast of text-like tokens on every surface."""
    out = {}
    for fg in ("text", "text_dim", "accent"):
        out[fg] = {s: round(contrast(p[fg], p[s]), 2) for s in SURFACES}
    out["on_accent"] = {"accent": round(contrast(p["on_accent"], p["accent"]), 2)}
    out["edge"] = {s: round(contrast(p["edge"], p[s]), 2) for s in ("ground", "island", "card")}
    return out


def assert_aa(p, name):
    c = checks(p)
    for fg in ("text", "text_dim", "accent"):
        for s, v in c[fg].items():
            assert v >= 4.5, f"{name}: {fg} on {s} is {v}, below AA 4.5"
    assert c["on_accent"]["accent"] >= 4.5, f"{name}: on_accent on accent below AA"
    for k in SURFACES + ["edge", "text", "text_dim"]:
        r, g, b = rgb(p[k])
        assert r == g == b, f"{name}: {k} {p[k]} is not a neutral grey"


def as_json():
    assert_aa(DARK, "dark"); assert_aa(LIGHT, "light")
    brand = {k: dict(v, rgb=rgb(v["hex"]), cmyk_approx=cmyk(v["hex"])) for k, v in BRAND.items()}
    return {
        "name": "Ludrift colours",
        "notes": [
            "Neutral greys only (R = G = B).",
            "Contrast ratios are WCAG 2.x. Text, text_dim and accent pass AA (4.5:1) on every surface in both themes.",
            "edge is decoration (about 1.3:1); never make a border the only way to see a control.",
            "CMYK values are a naive conversion: proof before printing.",
            "Inside the app the accent follows the system accent when one is set; mint is the fallback.",
        ],
        "brand": brand,
        "roles": ROLES,
        "dark": DARK,
        "light": LIGHT,
        "contrast": {"dark": checks(DARK), "light": checks(LIGHT)},
    }


def as_css():
    def block(p):
        return "\n".join(f"  --ld-{k.replace('_', '-')}: {v};" for k, v in p.items())
    brand = "\n".join(f"  --ld-brand-{k.replace('_', '-')}: {v['hex']};" for k, v in BRAND.items())
    return f"""/* Ludrift colours. Dark is the default; light applies with data-theme="light" on an ancestor,
   or automatically when the system prefers light and no data-theme="dark" is set. */

:root {{
{brand}
}}

:root,
[data-theme="dark"] {{
  color-scheme: dark;
{block(DARK)}
}}

[data-theme="light"] {{
  color-scheme: light;
{block(LIGHT)}
}}

@media (prefers-color-scheme: light) {{
  :root:not([data-theme="dark"]) {{
    color-scheme: light;
{chr(10).join('  ' + l for l in block(LIGHT).splitlines())}
  }}
}}
"""


def write(dirpath):
    import os
    os.makedirs(dirpath, exist_ok=True)
    with open(os.path.join(dirpath, "colors.json"), "w") as fh:
        json.dump(as_json(), fh, indent=2)
        fh.write("\n")
    with open(os.path.join(dirpath, "colors.css"), "w") as fh:
        fh.write(as_css())


if __name__ == "__main__":
    print(json.dumps(as_json()["contrast"], indent=1))
