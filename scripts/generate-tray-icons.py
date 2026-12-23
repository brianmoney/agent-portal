"""Regenerate tray icons from the current app icon source.

Source of truth: src-tauri/icons/icon.png (the bundled app icon, 512x512,
transparent margins already trimmed by Tauri's icon generator).

Outputs (all 44x44 RGBA, matching the existing assets' size so no Rust code
changes are needed):
  - tray_icon_idle.png / tray_icon.png / tray_icon_active.png : full-colour
    app glyph (idle)
  - tray_icon_1.png .. tray_icon_9.png : glyph shrunk to the top-left ~72%
    with a solid dark badge circle + white numeral in the bottom-right
  - tray_icon_connecting_0/1/2.png : glyph (shrunk like badges) + 1/2/3 big
    blue dots with white halo along the bottom edge, growing left->right
  - tray_icon_*.ico for idle + 1..9 : multi-size ICO wraps of the same PNGs
    (Windows tray prefers ICO; Tauri decodes the embedded PNG at runtime)

Run:  python scripts/generate-tray-icons.py
"""
from __future__ import annotations

import os
import sys

from PIL import Image, ImageDraw, ImageFont

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(REPO, "src-tauri", "icons", "icon.png")
OUT = os.path.join(REPO, "assets", "icons")

SIZE = 44          # existing tray asset size (22pt @2x on macOS)
BADGE_SCALE = 0.74  # glyph scale when a badge/dots occupy the corner
BADGE_R = 8.0       # badge circle radius (px, in 44px canvas)
BADGE_CX = SIZE - BADGE_R - 1.5
BADGE_CY = SIZE - BADGE_R - 1.5
BADGE_FILL = (10, 12, 24, 255)      # near-black navy, matches glyph body
BADGE_RING = (255, 255, 255, 255)
DOT_FILL = (59, 154, 255, 255)      # same blue as the previous connecting dots
DOT_HALO = (255, 255, 255, 255)


def glyph_canvas(scale: float, dx: int = 1, dy: int = 1) -> Image.Image:
    """Full-colour app glyph fitted into a 44x44 transparent canvas."""
    src = Image.open(SRC).convert("RGBA")
    bbox = src.getchannel("A").getbbox()
    if bbox:
        src = src.crop(bbox)  # trim transparent margins, keep aspect
    w, h = src.size
    # Fit inside the (scaled) box with a 1px inset, preserving aspect.
    box = SIZE * scale - 2
    s = min(box / w, box / h)
    nw, nh = max(1, round(w * s)), max(1, round(h * s))
    small = src.resize((nw, nh), Image.LANCZOS)
    canvas = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    canvas.alpha_composite(small, (dx + (SIZE - 2 * dx - nw) // 2,
                                    dy + (SIZE - 2 * dy - nh) // 2))
    return canvas


def _font(size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for name in ("arialbd.ttf", "arial.ttf", "DejaVuSans-Bold.ttf",
                 "DejaVuSans.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default()


def badge_icon(n: int) -> Image.Image:
    img = glyph_canvas(BADGE_SCALE)
    d = ImageDraw.Draw(img)
    ring = 2
    d.ellipse([BADGE_CX - BADGE_R - ring, BADGE_CY - BADGE_R - ring,
               BADGE_CX + BADGE_R + ring, BADGE_CY + BADGE_R + ring],
              fill=BADGE_RING)
    d.ellipse([BADGE_CX - BADGE_R, BADGE_CY - BADGE_R,
               BADGE_CX + BADGE_R, BADGE_CY + BADGE_R], fill=BADGE_FILL)
    txt = str(n)
    font = _font(11)
    d.text((BADGE_CX, BADGE_CY), txt, font=font, fill=(255, 255, 255, 255),
           anchor="mm")
    return img


def connecting_icon(frame: int) -> Image.Image:
    """frame 0/1/2 -> 1/2/3 big blue dots with white halo along the bottom."""
    img = glyph_canvas(BADGE_SCALE, dy=0)
    d = ImageDraw.Draw(img)
    count = frame + 1
    r = 4
    step = 2 * r + 2
    total_w = count * step - 2
    x0 = (SIZE - total_w) // 2
    cy = SIZE - r - 2
    for i in range(count):
        cx = x0 + r + i * step
        d.ellipse([cx - r - 2, cy - r - 2, cx + r + 2, cy + r + 2], fill=DOT_HALO)
        d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=DOT_FILL)
    return img


def save(img: Image.Image, name: str) -> None:
    path = os.path.join(OUT, name)
    img.save(path)
    print("wrote", path)


def save_ico(img: Image.Image, name: str) -> None:
    path = os.path.join(OUT, name)
    img.save(path, format="ICO", sizes=[(16, 16), (20, 20), (24, 24),
                                        (32, 32), (40, 40), (48, 48)])
    print("wrote", path)


def main() -> None:
    if not os.path.exists(SRC):
        sys.exit(f"source icon not found: {SRC}")
    os.makedirs(OUT, exist_ok=True)

    idle = glyph_canvas(1.0)
    save(idle, "tray_icon_idle.png")
    save(idle, "tray_icon.png")
    save(idle, "tray_icon_active.png")
    save_ico(idle, "tray_icon_idle.ico")

    for n in range(1, 10):
        img = badge_icon(n)
        save(img, f"tray_icon_{n}.png")
        save_ico(img, f"tray_icon_{n}.ico")

    for f in range(3):
        save(connecting_icon(f), f"tray_icon_connecting_{f}.png")


if __name__ == "__main__":
    main()
