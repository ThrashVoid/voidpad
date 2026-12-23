"""Draws the installer's welcome/finish sidebar (164x314) in VoidPad's dark style."""
from PIL import Image, ImageDraw, ImageFont, ImageFilter
import os
here = os.path.dirname(os.path.abspath(__file__))
res = os.path.join(here, "..", "res")
S = 3  # supersample
W, H = 164 * S, 314 * S
img = Image.new("RGB", (W, H), (18, 19, 23))
# soft violet/cyan glow behind the logo
glow = Image.new("RGB", (W, H), (0, 0, 0))
g = ImageDraw.Draw(glow)
g.ellipse((W*0.05, H*0.12, W*0.95, H*0.48), fill=(70, 55, 150))
glow = glow.filter(ImageFilter.GaussianBlur(40 * S))
img = Image.blend(img, Image.eval(glow, lambda v: v), 0.35)
logo = Image.open(os.path.join(res, "voidpad-256.png")).convert("RGBA")
ls = int(84 * S)
logo = logo.resize((ls, ls), Image.LANCZOS)
img.paste(logo, ((W - ls) // 2, int(H * 0.2)), logo)
d = ImageDraw.Draw(img)
def font(size, bold=False):
    for f in (["DejaVuSans-Bold.ttf"] if bold else ["DejaVuSans.ttf"]):
        for p in ("/usr/share/fonts/truetype/dejavu/" + f,):
            if os.path.exists(p):
                return ImageFont.truetype(p, size)
    return ImageFont.load_default()
f1 = font(17 * S, True)
t = "VoidPad"
w = d.textlength(t, font=f1)
d.text(((W - w) / 2, H * 0.53), t, font=f1, fill=(240, 240, 245))
f2 = font(9 * S)
for i, line in enumerate(["Your touchpad,", "as music controls."]):
    w = d.textlength(line, font=f2)
    d.text(((W - w) / 2, H * 0.61 + i * 13 * S), line, font=f2, fill=(150, 152, 165))
# accent line
d.rounded_rectangle((W*0.38, H*0.71, W*0.62, H*0.71 + 3*S), radius=2*S, fill=(140, 123, 255))
img = img.resize((164, 314), Image.LANCZOS)
img.save(os.path.join(res, "installer-side.bmp"))
print("ok")
