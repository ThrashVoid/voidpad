"""Draws VoidPad's icon (a dark tile, a glowing ring and a play notch) at
every Windows icon size and writes res/voidpad.ico and res/voidpad-off.ico."""
import math, sys
from PIL import Image, ImageDraw, ImageFilter

def tile(size, gray=False):
    S = 1024  # draw large, then downsample
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    # gradient tile
    grad = Image.new("RGBA", (S, S))
    top, bot = (42, 36, 64), (11, 12, 18)
    px = grad.load()
    for y in range(S):
        for x in range(S):
            t = (x + y) / (2 * S)
            px[x, y] = tuple(int(top[i] + (bot[i] - top[i]) * t) for i in range(3)) + (255,)
    mask = Image.new("L", (S, S), 0)
    r = int(S * 0.24) if size > 24 else int(S * 0.2)
    pad = 0 if size <= 24 else int(S * 0.04)
    ImageDraw.Draw(mask).rounded_rectangle([pad, pad, S - 1 - pad, S - 1 - pad], r, fill=255)
    img.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(img)
    cx = cy = S / 2
    ring_r = S * 0.30
    w = int(S * (0.065 if size > 32 else 0.12))
    # glow
    glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.ellipse([cx - ring_r, cy - ring_r, cx + ring_r, cy + ring_r], outline=(150, 135, 255, 150), width=int(w * 1.6))
    glow = glow.filter(ImageFilter.GaussianBlur(S * 0.03))
    img = Image.alpha_composite(img, Image.composite(glow, Image.new("RGBA", (S, S)), mask))
    d = ImageDraw.Draw(img)
    box = [cx - ring_r, cy - ring_r, cx + ring_r, cy + ring_r]
    d.ellipse(box, outline=(90, 80, 160, 255), width=w)
    d.arc(box, 200, 450, fill=(168, 155, 255, 255), width=w)
    d.arc(box, 60, 150, fill=(110, 231, 242, 255), width=w)
    # play notch
    s = S * 0.26
    px0 = cx + S * 0.02
    d.polygon([(px0 - s * 0.32, cy - s * 0.42), (px0 + s * 0.45, cy), (px0 - s * 0.32, cy + s * 0.42)], fill=(244, 244, 248, 255))
    out = img.resize((size, size), Image.LANCZOS)
    if gray:
        a = out.getchannel("A")
        g = out.convert("L").point(lambda v: int(v * 0.75))
        out = Image.merge("RGBA", (g, g, g, a.point(lambda v: int(v * 0.8))))
    return out

def save(path, gray):
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    imgs = [tile(s, gray) for s in sizes]
    imgs[-1].save(path, format="ICO", sizes=[(s, s) for s in sizes], append_images=imgs[:-1])
    return imgs[-1]

out = sys.argv[1]
big = save(f"{out}/voidpad.ico", False)
save(f"{out}/voidpad-off.ico", True)
big.save(f"{out}/voidpad-256.png")
