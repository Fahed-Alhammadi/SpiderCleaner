#!/usr/bin/env python3
"""Build the proposed SpiderCleaner icon masters from the icon master.

Image processing only: measure, crop, re-centre, scale (Lanczos), mask, clean.
Nothing is redrawn, regenerated or recoloured.

Usage:
    python build_icons.py MASTER.png OUT_DIR

MASTER.png is the raw icon master. It is not part of the repository, so this script is here to
show how the published icon files were made, not to be run from a clone.

Needs Pillow, NumPy and SciPy. The published files were made with Python 3.9.6, Pillow 11.3.0,
NumPy 2.0.2 and SciPy 1.13.1.
"""
import sys

import numpy as np
from PIL import Image, ImageCms, ImageDraw, ImageFilter, ImageFont
from scipy import ndimage

CANVAS = 1024
GRID = 824            # Apple icon grid: shape 824 x 824 on a 1024 canvas
RADIUS_RATIO = 0.225  # Apple icon grid: corner radius 185.4 on 824
SAFETY = 9            # master pixels kept between the new edge and the old one:
                      # 4 left parts of the bevel in the corners, 14 cut more art
SS = 8                # supersampling of the mask
SIZES = (16, 24, 32, 48, 64, 128, 256)
SRGB = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()


# ---------------------------------------------------------------- shapes

def _bezier(p0, p1, p2, p3, n=32):
    t = np.linspace(0, 1, n)[:, None]
    return ((1 - t) ** 3) * p0 + 3 * ((1 - t) ** 2) * t * p1 \
        + 3 * (1 - t) * t * t * p2 + t ** 3 * p3


def _corner(r):
    """Continuous ("squircle") corner, as (distance from the vertical edge,
    distance from the horizontal edge). The numbers are the well-known
    measurements of Apple's continuous rounded rectangle."""
    def p(a, b):
        return np.array([a * r, b * r], float)
    segs = [
        (p(1.528665, 0), p(1.08849296, 0), p(0.86840694, 0), p(0.63149399, 0.07491100)),
        (p(0.63149399, 0.07491100), p(0.37282392, 0.16905899),
         p(0.16905899, 0.37282392), p(0.07491100, 0.63149399)),
        (p(0.07491100, 0.63149399), p(0, 0.86840701), p(0, 1.08849299), p(0, 1.52866495)),
    ]
    return np.vstack([_bezier(*s) for s in segs])


def squircle_mask(size, x0, y0, side, radius):
    """Anti-aliased continuous-corner square as an 'L' image."""
    c = _corner(radius)
    x1, y1 = x0 + side, y0 + side
    poly = np.vstack([
        np.c_[x1 - c[:, 0], y0 + c[:, 1]],              # top right
        np.c_[x1 - c[::-1, 0], y1 - c[::-1, 1]],        # bottom right
        np.c_[x0 + c[:, 0], y1 - c[:, 1]],              # bottom left
        np.c_[x0 + c[::-1, 0], y0 + c[::-1, 1]],        # top left
    ])
    big = Image.new("L", (size * SS, size * SS), 0)
    # Pillow fills the outline pixels too, so map the shape onto the
    # inclusive pixel range [0, n - 1] of the supersampled square
    n = side * SS
    lo = np.array([x0, y0], float) * SS
    pts = lo + (poly * SS - lo) * (n - 1) / n
    ImageDraw.Draw(big).polygon([tuple(q) for q in pts], fill=255)
    return big.resize((size, size), Image.BOX)


# ---------------------------------------------------------------- measuring

def measure(master):
    a = np.array(master)
    alpha = a[..., 3]
    labels, n = ndimage.label(alpha > 0)
    sizes = ndimage.sum(alpha > 0, labels, range(1, n + 1))
    main = labels == (int(np.argmax(sizes)) + 1)
    stray = (alpha > 0) & ~main
    # the inside of the master is alpha 250..254, not 255: count 250 as full
    cov = np.where(main, np.clip(alpha / 250.0, 0, 1), 0.0)
    h, w = alpha.shape
    ys, xs = np.where(main & (alpha >= 128))
    bx0, by0, bx1, by1 = xs.min(), ys.min(), xs.max(), ys.max()
    # sub-pixel edges from the coverage of the straight middle part of each side
    mid_y = slice(by0 + (by1 - by0) // 3, by1 - (by1 - by0) // 3)
    mid_x = slice(bx0 + (bx1 - bx0) // 3, bx1 - (bx1 - bx0) // 3)
    cx_i, cy_i = (bx0 + bx1) // 2, (by0 + by1) // 2
    left = cx_i - cov[mid_y, :cx_i].sum(1).mean()
    right = cx_i + cov[mid_y, cx_i:].sum(1).mean()
    top = cy_i - cov[:cy_i, mid_x].sum(0).mean()
    bottom = cy_i + cov[cy_i:, mid_x].sum(0).mean()
    info = {
        "canvas": (w, h),
        "components": n,
        "stray_pixels": int(stray.sum()),
        "stray_max_alpha": int(alpha[stray].max()) if stray.any() else 0,
        "opaque_255": int((alpha == 255).sum()),
        "inside_min_alpha": int(alpha[ndimage.binary_erosion(main & (alpha >= 128), iterations=6)].min()),
        "bbox_alpha_ge_128": (int(bx0), int(by0), int(bx1), int(by1)),
        "edges": (left, top, right, bottom),
        "size": (right - left, bottom - top),
        "centre": ((left + right) / 2, (top + bottom) / 2),
        "margins_LTRB": (left, top, w - right, h - bottom),
    }
    return info, main, alpha


def fit_scale(main, alpha, centre):
    """Smallest uniform scale at which the 824 continuous-corner square,
    grown by SAFETY master pixels, lies fully inside the opaque artwork.
    Horizontal centre is the artwork's own centre. The vertical position is
    the middle of the range that fits."""
    solid = ndimage.binary_fill_holes(main & (alpha >= 128)) & (alpha >= 240)
    solid = ndimage.binary_erosion(solid, iterations=SAFETY)
    cx = centre[0]
    best = None
    for side in range(980, 880, -1):            # side of the square in master pixels
        m = np.array(squircle_mask(side, 0, 0, side, RADIUS_RATIO * side)) > 0
        x0 = int(round(cx - side / 2))
        ok = []
        for y0 in range(100, 200):
            if y0 + side > solid.shape[0]:
                break
            if solid[y0:y0 + side, x0:x0 + side][m].all():
                ok.append(y0)
        if ok:
            best = (side, x0, ok[0], ok[-1])
            break
    if best is None:
        raise SystemExit("no fit found")
    side, x0, y_lo, y_hi = best
    y0 = (y_lo + y_hi) / 2
    return side, float(x0), y0, (y_lo, y_hi)


# ---------------------------------------------------------------- building

def save(img, path):
    img.save(path, optimize=True, icc_profile=SRGB)


def masked(master_rgb, box, art_px, canvas, with_shadow):
    """Scale the square `box` of the master to art_px, put the continuous
    corner mask on it and centre it on a transparent canvas."""
    art = master_rgb.resize((art_px, art_px), Image.LANCZOS, box=box)
    off = (canvas - art_px) // 2
    mask = squircle_mask(canvas, off, off, art_px, RADIUS_RATIO * art_px)
    rgb = Image.new("RGB", (canvas, canvas), (0, 0, 0))
    rgb.paste(art, (off, off))
    # edge pixels outside the art square stay black but have alpha 0
    icon = Image.merge("RGBA", (*rgb.split(), mask))
    if not with_shadow:
        return icon
    # Apple template shadow: black, 30 %, 10 px down, 10 px blur
    sh = Image.new("L", (canvas, canvas), 0)
    sh.paste(mask.point(lambda v: int(v * 0.30)), (0, 10))
    sh = sh.filter(ImageFilter.GaussianBlur(5))
    out = Image.merge("RGBA", (*Image.new("RGB", (canvas, canvas), (0, 0, 0)).split(), sh))
    out.alpha_composite(icon)
    return out


def own_shape(master, main, alpha, info):
    """Alternative: the master's own outline and bevel, cleaned and centred,
    fitted into the 824 box by its height."""
    a = np.array(master)
    filled = ndimage.binary_fill_holes(main & (alpha >= 128))
    near = ndimage.binary_dilation(filled, iterations=2)
    clean = np.where(near & main & (alpha >= 8), alpha, 0).astype(np.uint8)
    clean[filled & (alpha >= 240)] = 255
    a[..., 3] = clean
    a[clean == 0, :3] = 0
    img = Image.fromarray(a)
    w, h = info["size"]
    cx, cy = info["centre"]
    s = GRID / max(w, h)
    half = CANVAS / 2 / s
    box = (cx - half, cy - half, cx + half, cy + half)
    return img.resize((CANVAS, CANVAS), Image.LANCZOS, box=box), s


def alpha_bbox(img, thr=128):
    a = np.array(img)[..., 3]
    ys, xs = np.where(a >= thr)
    return int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())


# ---------------------------------------------------------------- preview

def contact_sheet(rows, path):
    """rows: list of (label, RGBA image). Two halves: light and dark."""
    try:
        font = ImageFont.load_default(15)
    except TypeError:
        font = ImageFont.load_default()
    pad, label_w, row_h = 18, 250, 256 + 2 * 18
    zoom = (16, 32)
    cols_w = sum(s + pad for s in SIZES) + sum(s * 4 + pad for s in zoom)
    half_w = label_w + cols_w + pad
    head = 40
    sheet = Image.new("RGB", (half_w * 2, head + row_h * len(rows)), (0, 0, 0))
    draw = ImageDraw.Draw(sheet)
    for half, (bg, fg) in enumerate((((244, 244, 246), (20, 20, 20)), ((24, 26, 30), (235, 235, 235)))):
        ox = half * half_w
        draw.rectangle([ox, 0, ox + half_w - 1, sheet.height], fill=bg)
        x = ox + label_w
        for s in SIZES:
            draw.text((x, 12), str(s), fill=fg, font=font)
            x += s + pad
        for s in zoom:
            draw.text((x, 12), "%d at 4x" % s, fill=fg, font=font)
            x += s * 4 + pad
        for r, (label, img) in enumerate(rows):
            oy = head + r * row_h
            for i, line in enumerate(label.split("\n")):
                draw.text((ox + pad, oy + pad + i * 20), line, fill=fg, font=font)
            x = ox + label_w
            small = {s: img.resize((s, s), Image.LANCZOS) for s in SIZES}
            for s in SIZES:
                sheet.paste(small[s], (x, oy + pad + (256 - s)), small[s])
                x += s + pad
            for s in zoom:
                z = small[s].resize((s * 4, s * 4), Image.NEAREST)
                sheet.paste(z, (x, oy + pad + (256 - s * 4)), z)
                x += s * 4 + pad
    sheet.save(path, optimize=True)


# ---------------------------------------------------------------- main

def main():
    master_path, out = sys.argv[1], sys.argv[2].rstrip("/")
    master = Image.open(master_path).convert("RGBA")
    info, main_comp, alpha = measure(master)
    print("MASTER")
    for k, v in info.items():
        print("  %-20s %s" % (k, v))

    side, x0, y0, y_range = fit_scale(main_comp, alpha, info["centre"])
    box = (x0, y0, x0 + side, y0 + side)
    print("FIT")
    print("  square taken from master: side %d px, box %s" % (side, (box,)))
    print("  vertical range that fits: y0 %d..%d" % y_range)
    print("  scale to 824: %.4f   scale to 1024: %.4f" % (GRID / side, CANVAS / side))
    l, t, r, b = info["edges"]
    print("  cut from the master shape L/T/R/B: %.1f %.1f %.1f %.1f master px"
          % (box[0] - l, box[1] - t, r - box[2], b - box[3]))

    rgb = master.convert("RGB")
    mac = masked(rgb, box, GRID, CANVAS, with_shadow=True)
    mac_flat = masked(rgb, box, GRID, CANVAS, with_shadow=False)
    full = masked(rgb, box, CANVAS, CANVAS, with_shadow=False)
    own, own_scale = own_shape(master, main_comp, alpha, info)
    print("  own-shape alternative scale: %.4f" % own_scale)

    save(mac, out + "/macos-1024.png")
    save(mac_flat, out + "/macos-1024-no-shadow.png")
    save(full, out + "/full-1024.png")
    save(own, out + "/macos-1024-own-shape.png")

    print("RESULT (alpha >= 128 bounding boxes, inclusive)")
    for name, img in (("macos-1024-no-shadow", mac_flat), ("full-1024", full),
                      ("macos-1024-own-shape", own)):
        bb = alpha_bbox(img)
        a = np.array(img)[..., 3]
        print("  %-22s bbox %s  size %dx%d  alpha 0: %d  alpha 255: %d  partial: %d"
              % (name, bb, bb[2] - bb[0] + 1, bb[3] - bb[1] + 1,
                 (a == 0).sum(), (a == 255).sum(), ((a > 0) & (a < 255)).sum()))

    contact_sheet([
        ("Original master\n(as delivered, 1254 px)", master),
        ("macos-1024.png\n(grid 824, new mask,\nshadow)", mac),
        ("macos-1024-own-shape.png\n(alternative: own outline\nand bevel)", own),
        ("full-1024.png\n(Windows and Linux,\nedge to edge)", full),
    ], out + "/preview.png")


if __name__ == "__main__":
    main()
