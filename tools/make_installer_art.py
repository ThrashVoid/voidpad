"""Draws the picture on the installer's first and last page (res/installer-side.bmp, 164x314)
from the logo image res/brand.webp, the icon and the wordmark in src/wordmark.rs."""
import os
import re

from PIL import Image, ImageDraw

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
W, H = 164, 314
INK, BLUE, WHITE = (28, 33, 56), (8, 103, 246), (255, 255, 255)


def outline(name):
    """The points of one part of the wordmark, one list per closed shape."""
    source = open(os.path.join(ROOT, "src", "wordmark.rs"), encoding="utf-8").read()
    path = "".join(re.findall(r'"([^"]*)"', re.search(rf"const {name}: &str = (.*?);", source, re.S)[1]))
    shapes, numbers = [], lambda s: [float(n) for n in re.findall(r"-?[\d.]+", s)]
    for command, rest in re.findall(r"([MLC])([^MLC]*)", path):
        n = numbers(rest)
        p = list(zip(n[::2], n[1::2]))
        if command == "M":
            shapes.append(p)
        elif command == "L":
            shapes[-1] += p
        else:
            for i in range(0, len(p), 3):
                a, (b, c, d) = shapes[-1][-1], p[i:i + 3]
                for t in (k / 12 for k in range(1, 13)):
                    s = 1 - t
                    shapes[-1].append(tuple(s**3 * a[j] + 3 * s * s * t * b[j] + 3 * s * t * t * c[j] + t**3 * d[j] for j in (0, 1)))
    return shapes


def area(p):
    return sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(p, p[1:] + p[:1]))


def draw_word(img, x, y, width):
    k, s = width / 5535, 8
    size = (width + 2, round(1233 * k) + 2)
    for name, color in (("VOID", INK), ("TILE", BLUE), ("PAD", WHITE)):
        mask = Image.new("L", (size[0] * s, size[1] * s))
        d = ImageDraw.Draw(mask)
        shapes = outline(name)
        way = area(max(shapes, key=lambda p: abs(area(p)))) > 0
        for p in sorted(shapes, key=lambda p: (area(p) > 0) != way):  # holes last
            d.polygon([(px * k * s, py * k * s) for px, py in p], fill=255 if (area(p) > 0) == way else 0)
        img.paste(Image.new("RGB", size, color), (x, y), mask.resize(size, Image.LANCZOS))


brand = Image.open(os.path.join(ROOT, "res", "brand.webp")).convert("RGB")
hill = brand.crop((900, 740, 900 + 2 * W, 1024)).resize((W, 142), Image.LANCZOS)
img = Image.new("RGB", (W, H))
top = brand.crop((0, 0, 1536, 40)).resize((1, 1), Image.BOX).getpixel((0, 0))
for x in range(W):
    low = hill.getpixel((x, 0))
    for y in range(H):
        t = min(y / (H - 142), 1)
        img.putpixel((x, y), tuple(round(a + (b - a) * t) for a, b in zip(top, low)))
img.paste(hill, (0, H - 142))
icon = Image.open(os.path.join(ROOT, "res", "voidpad.ico"))
icon.size = (80, 80)
icon = icon.convert("RGBA")
img.paste(icon, ((W - 80) // 2, 42), icon)
draw_word(img, (W - 116) // 2, 128, 116)
img.save(os.path.join(ROOT, "res", "installer-side.bmp"))
