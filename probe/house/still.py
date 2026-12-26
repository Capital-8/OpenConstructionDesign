# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Phone still: four stages of the same run, stacked, with short captions. 750 px wide = 375 px at 2x."""
import json, os
from PIL import Image, ImageDraw, ImageFont
F = json.load(open('clip.json')); W = 750; K = json.load(open('marks.json'))
def ft(s): return ImageFont.truetype('C:/Windows/Fonts/segoeuib.ttf', s)
# frame, crop box in the 1600x1000 window, caption
S = [(K['A'], (510, 258, 1080, 840), '1  Ground floor: walls, openings, stair, rooms, dimensions'),
     (K['B'], (510, 310, 1080, 730), '2  Upper floor, glazing, railing and roof'),
     (K['C'], (400, 230, 1180, 850), '3  The same model in 3D'),
     ('still', (410, 269, 1220, 798), '4  Cut open with a section box')]
rows = []
for f, b, t in S:
    m = Image.open(f'out/clip/{f}.png').convert('RGB').crop(b); h = round(m.height*W/m.width); rows.append((m.resize((W, h), 3), t))
H = sum(m.height+70 for m, _ in rows)+18*3; o = Image.new('RGB', (W, H), 'white'); d = ImageDraw.Draw(o); y = 0
for m, t in rows:
    d.text((4, y+16), t, fill=(28, 34, 44), font=ft(26)); y += 70; o.paste(m, (0, y)); d.rectangle([0, y, W-1, y+m.height-1], outline=(208, 213, 221), width=2); y += m.height+18
o.save('house-phone.webp', quality=82, method=6); o.save('phone.jpg', quality=85); print(o.size, os.path.getsize('house-phone.webp'))
