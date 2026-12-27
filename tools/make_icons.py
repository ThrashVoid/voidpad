"""Draws VoidPad's icon at every size Windows asks for.

The logo is pixel art: a little window with a blue title bar, a touch ripple and
a pointer. Scaling pixel art blurs it, so each size gets its own drawing on its
own pixel grid. 64, 128 and 256 share one drawing at whole-number scales, and so
do 48 and 96.

    python3 tools/make_icons.py res

writes voidpad.ico (app and tray), voidpad-off.ico (tray, while VoidPad is
turned off) and voidpad-256.png (installer art and README).
"""
import io, math, struct, sys
from PIL import Image

INK = (12, 16, 34)          # outline
HIGHLIGHT = (169, 214, 250) # light catching the top left edge
BLUE = (8, 103, 246)        # title bar, VoidPad's brand blue
BLUE_LOW = (6, 78, 214)     # last row of the title bar, and button shadows
BUTTON = (74, 134, 241)
BUTTON_EDGE = (168, 201, 255)
RED = (232, 67, 43)
RED_EDGE = (255, 164, 143)
WHITE = (255, 255, 255)
BEVEL = (61, 117, 214)      # shaded right and bottom edge
BEVEL_LIGHT = (96, 148, 236)
BODY_TOP, BODY_LOW = (203, 214, 248), (188, 202, 245)
RIPPLE = (164, 176, 238)
HALO = (216, 224, 251)

# Pointer drawings: K outline, W fill, "." see-through. The tip is the top left cell.
POINTER = {
    "l": """
KK.............
KWK............
KWWKK..........
.KWWWK.........
.KWWWWKK.......
.KWWWWWWK......
.KWWWWWWWKK....
..KWWWWWWWWK...
..KWWWWWWWWWKK.
..KWWWWWWWWWWWK
..KWWWWWWWKKKK.
...KWWWWWWK....
...KWWKKWWWK...
...KWK..KWWK...
...KK....KWWK..
.........KKK...
""",
    "m": """
KK.........
KWK........
KWWKK......
.KWWWK.....
.KWWWWKK...
.KWWWWWWK..
..KWWWWWWKK
..KWWWWWKK.
..KWWKWWK..
..KWK.KWWK.
...K...KK..
""",
    "s": """
KK......
KWK.....
KWWKK...
KWWWWK..
.KWWWWK.
.KWWWWWK
.KWWWKK.
.KWKWWK.
..K.KKK.
""",
    "xs": """
KK....
KWK...
KWWK..
KWWWK.
KWWWWK
KWWKK.
KKKWK.
...KK.
""",
}

# One entry per drawing: canvas, icon size, outline, how far each row steps in at
# the corners, title bar rows, button size, ripple arcs (inner, outer radius),
# halo reach, pointer drawing, and where the pointer's tip sits.
DRAWINGS = {
    16: dict(w=16, h=13, line=1, corner=[1], title=3, button=2, arcs=[], halo=0, pointer="xs", tip=(5, 5)),
    20: dict(w=20, h=16, line=1, corner=[1], title=4, button=3, arcs=[(2.9, 4.2)], halo=0, pointer="xs", tip=(8, 7)),
    24: dict(w=24, h=19, line=1, corner=[2, 1], title=5, button=3, arcs=[(3.0, 4.3)], halo=0, pointer="s", tip=(10, 9)),
    28: dict(w=28, h=22, line=1, corner=[2, 1], title=6, button=4, arcs=[(3.1, 4.6)], halo=1.2, pointer="s", tip=(12, 11)),
    30: dict(w=30, h=23, line=1, corner=[2, 1], title=6, button=4, arcs=[(1.5, 2.6), (4.1, 5.3)], halo=1.2, pointer="s", tip=(13, 12)),
    32: dict(w=32, h=25, line=1, corner=[3, 1, 1], title=6, button=4, arcs=[(1.5, 2.6), (4.1, 5.3)], halo=1.2, pointer="s", tip=(14, 13)),
    36: dict(w=36, h=28, line=1, corner=[3, 1, 1], title=7, button=5, arcs=[(1.6, 2.8), (4.4, 5.8)], halo=1.2, pointer="m", tip=(16, 14)),
    40: dict(w=40, h=31, line=1, corner=[3, 2, 1], title=7, button=5, arcs=[(1.6, 2.8), (4.6, 6.1)], halo=1.4, pointer="m", tip=(18, 16)),
    48: dict(w=46, h=35, line=1, corner=[4, 2, 1, 1], title=8, button=6, arcs=[(1.8, 3.2), (5.6, 7.2)], halo=1.6, pointer="m", tip=(21, 19)),
    64: dict(w=60, h=46, line=2, corner=[5, 3, 2, 1, 1], title=10, button=8, arcs=[(2.4, 4.5), (7.4, 9.5)], halo=2.0, pointer="l", tip=(28, 26)),
}
SCALED = {80: (40, 2), 96: (48, 2), 128: (64, 2), 256: (64, 4)}


def mix(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def draw(size):
    s = DRAWINGS[size]
    w, h, line, corner, title = s["w"], s["h"], s["line"], s["corner"], s["title"]
    cells = {}

    def inset(y, steps):
        edge = min(y, h - 1 - y)
        return steps[edge] if edge < len(steps) else 0

    def inside(x, y, depth):
        """Inside the window's silhouette, shrunk by `depth` cells."""
        if not (depth <= y < h - depth and depth <= x < w - depth):
            return False
        for dx, dy in ((0, 0), (-depth, 0), (depth, 0), (0, -depth), (0, depth)):
            xx, yy = x + dx, y + dy
            if not (0 <= yy < h):
                return False
            i = inset(yy, corner)
            if not (i <= xx < w - i):
                return False
        return True

    for y in range(h):
        for x in range(w):
            if inside(x, y, 0):
                cells[x, y] = INK
    big = size >= 40
    top = line + (1 if big else 0)            # first row of the title bar
    left = line + (1 if big else 0)
    right = w - line - (1 if big else 0)      # one past the last body column
    bottom = h - line - (2 if size == 64 else 1 if big else 0)
    split = line + (1 if big else 0) + title  # first row of the body
    for y in range(line, h - line):
        for x in range(line, w - line):
            if not inside(x, y, line):
                continue
            if y < split:
                c = BLUE_LOW if y == split - 1 and size >= 24 else BLUE
                if big and (y < top or x < left):
                    c = HIGHLIGHT
                elif big and x >= right:
                    c = BEVEL_LIGHT
            else:
                c = mix(BODY_TOP, BODY_LOW, (y - split) / max(1, h - line - split))
                if big and x < left:
                    c = WHITE
                if big and (x >= right or y >= bottom):
                    c = BEVEL if (x >= right or y >= h - line - 1) else BEVEL_LIGHT
            cells[x, y] = c

    # Touch ripple: arcs around the pointer's tip, open towards the pointer.
    tx, ty = s["tip"]
    cx, cy = tx + 0.5, ty + 0.5
    for (x, y), c in list(cells.items()):
        if c == INK or y < split or x < left or x >= right or y >= bottom:
            continue
        dx, dy = x + 0.5 - cx, y + 0.5 - cy
        r, a = math.hypot(dx, dy), math.degrees(math.atan2(dy, dx)) % 360
        if any(lo <= r < hi for lo, hi in s["arcs"]) and 117 <= a <= 341:
            cells[x, y] = RIPPLE
        elif s["halo"] and s["arcs"][0][0] - s["halo"] <= r < s["arcs"][-1][1] + s["halo"] and 108 <= a <= 350:
            cells[x, y] = HALO

    # Title bar buttons, right to left: close, maximise, minimise.
    b = s["button"]
    gap = 1
    x1 = right - 1
    y0 = top + (title - b) // 2
    for kind in ("close", "max", "min"):
        x0 = x1 - b
        fill, edge = (RED, RED_EDGE) if kind == "close" else (BUTTON, BUTTON_EDGE)
        for y in range(b):
            for x in range(b):
                rim = x in (0, b - 1) or y in (0, b - 1)
                if b >= 6 and x in (0, b - 1) and y in (0, b - 1):
                    continue                 # rounded corner
                c = fill
                if b >= 5 and (y == 0 or x == 0):
                    c = edge
                elif b >= 8 and rim:
                    c = mix(fill, BLUE_LOW, 0.30) if kind != "close" else mix(fill, INK, 0.12)
                cells[x0 + x, y0 + y] = c
        glyph = {
            (8, "min"): ["........", "........", "........", "........", "........", "..WWWW..", "........", "........"],
            (8, "max"): ["........", "........", "..WWWW..", "..W..W..", "..W..W..", "..WWWW..", "........", "........"],
            (8, "close"): ["........", "........", "..W..W..", "...WW...", "...WW...", "..W..W..", "........", "........"],
            (6, "min"): ["......", "......", "......", "......", ".WWWW.", "......"],
            (6, "max"): ["......", ".WWWW.", ".W..W.", ".W..W.", ".WWWW.", "......"],
            (6, "close"): ["......", ".W..W.", "..WW..", "..WW..", ".W..W.", "......"],
            (5, "min"): [".....", ".....", ".....", ".WWW.", "....."],
            (5, "max"): [".....", ".WWW.", ".W.W.", ".WWW.", "....."],
            (5, "close"): [".....", ".W.W.", "..W..", ".W.W.", "....."],
            (4, "min"): ["....", "....", ".WW.", "...."],
            (4, "max"): ["....", ".WW.", ".WW.", "...."],
        }.get((b, kind), [])
        for y, row in enumerate(glyph):
            for x, ch in enumerate(row):
                if ch == "W":
                    cells[x0 + x, y0 + y] = WHITE
        x1 = x0 - gap

    for y, row in enumerate(POINTER[s["pointer"]].strip().splitlines()):
        for x, ch in enumerate(row):
            if ch in "KW":
                cells[tx + x, ty + y] = INK if ch == "K" else WHITE

    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ox, oy = (size - w) // 2, (size - h) // 2
    for (x, y), c in cells.items():
        img.putpixel((ox + x, oy + y), c + (255,))
    return img


def icon(size):
    if size in DRAWINGS:
        return draw(size)
    base, k = SCALED[size]
    return draw(base).resize((size, size), Image.NEAREST)


def off(img):
    """The tray icon while VoidPad is turned off: same drawing, colour drained."""
    out = img.copy()
    px = out.load()
    for y in range(out.height):
        for x in range(out.width):
            r, g, b, a = px[x, y]
            if a:
                v = 0.30 * r + 0.59 * g + 0.11 * b
                v = 62 + v * 0.66 if v > 40 else 52 + v
                px[x, y] = (round(v * 0.97), round(v * 0.985), min(255, round(v * 1.03)), a)
    return out


def write_ico(path, images):
    """Sizes up to 48 as plain bitmaps, larger ones as PNG to keep the exe small."""
    entries, blobs, offset = [], [], 6 + 16 * len(images)
    for img in images:
        n = img.width
        if n > 48:
            buf = io.BytesIO()
            img.save(buf, "PNG", optimize=True)
            blob = buf.getvalue()
        else:
            rows = [img.crop((0, y, n, y + 1)).tobytes("raw", "BGRA") for y in range(n)]
            stride = ((n + 31) // 32) * 4
            mask = bytearray()
            for y in range(n - 1, -1, -1):
                line = bytearray(stride)
                for x in range(n):
                    if img.getpixel((x, y))[3] < 128:
                        line[x // 8] |= 0x80 >> (x % 8)
                mask += line
            blob = struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0) + b"".join(reversed(rows)) + bytes(mask)
        entries.append(struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(blob), offset))
        blobs.append(blob)
        offset += len(blob)
    with open(path, "wb") as f:
        f.write(struct.pack("<HHH", 0, 1, len(images)) + b"".join(entries) + b"".join(blobs))


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else "res"
    images = [icon(s) for s in sorted(list(DRAWINGS) + list(SCALED))]
    write_ico(f"{out}/voidpad.ico", images)
    write_ico(f"{out}/voidpad-off.ico", [off(i) for i in images if i.width <= 64])
    images[-1].save(f"{out}/voidpad-256.png", optimize=True)
