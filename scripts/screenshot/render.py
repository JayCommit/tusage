# Draws plain terminal output onto a PNG that looks like a terminal window.
# Usage: render.py <summary.txt> <out.png>
import sys
from PIL import Image, ImageDraw, ImageFont
src, dst = sys.argv[1], sys.argv[2]
text = open(src, encoding="utf-8").read().rstrip("\n").split("\n")
lines = ["$ tusage summary"] + text
font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 26)
bold = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf", 26)
cw = font.getlength("M"); lh = 34
cols = max(len(l) for l in lines)
pad = 36; bar = 52
W = int(cols * cw + pad * 2); H = int(len(lines) * lh + pad * 2 + bar)
img = Image.new("RGB", (W, H), (24, 26, 33))
d = ImageDraw.Draw(img)
d.rectangle([0, 0, W, bar], fill=(40, 43, 54))
for i, c in enumerate([(255, 95, 86), (255, 189, 46), (39, 201, 63)]):
    x = 28 + i * 34
    d.ellipse([x - 9, bar / 2 - 9, x + 9, bar / 2 + 9], fill=c)
fg = (215, 218, 224); dim = (120, 126, 140); green = (120, 220, 140); accent = (130, 190, 255); bar_c = (110, 200, 160)
for row, line in enumerate(lines):
    y = bar + pad + row * lh
    is_title = "◆" in line or line.strip().startswith("Usage Summary")
    for col, ch in enumerate(line):
        if ch == " ":
            continue
        f = bold if is_title else font
        if row == 0:
            color = green if col == 0 else fg
        elif ch in "╭╮╰╯─│┆╞╪╡═├┼┤╌┬┴":
            color = dim
        elif ch in "█":
            color = bar_c
        elif ch == "░":
            color = dim
        elif is_title:
            color = accent
        else:
            color = fg
        d.text((pad + col * cw, y), ch, font=f, fill=color)
img.save(dst, optimize=True)
print(W, H)
