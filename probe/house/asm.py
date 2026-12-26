# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""House clip: cursor and click ring drawn at the scripted positions, stage pill, animated webp."""
import json, sys
from PIL import Image, ImageDraw, ImageFont, ImageChops
W = int(sys.argv[1]) if len(sys.argv) > 1 else 1200; Q = int(sys.argv[2]) if len(sys.argv) > 2 else 80
F = json.load(open('clip.json')); k = W/1600; ims = []; slow = [f['ms'] for f in F if f['ms'] >= 500]; fast = (14.8e3-.8*sum(slow))/sum(f['ms'] for f in F if f['ms'] < 500); du = []; prev = None
A = [(0, 0), (0, 21), (5, 16.5), (8.6, 24.5), (12, 23), (8.5, 15.2), (15.2, 15.2)]
for f in F:
    m = Image.open(f'out/clip/{f["f"]}.png').convert('RGB'); x, y = f['x'], f['y']
    s = 3; o = Image.new('RGBA', (90*s, 90*s), (0, 0, 0, 0)); d = ImageDraw.Draw(o); c = 45*s
    if f['click']: d.ellipse([c-20*s, c-20*s, c+20*s, c+20*s], outline=(232, 89, 12, 230), width=3*s, fill=(232, 89, 12, 50))
    p = [(c+a*1.35*s, c+b*1.35*s) for a, b in A]; d.polygon(p, fill='black'); d.line(p+[p[0]], fill='white', width=2*s, joint='curve')
    o = o.resize((90, 90), 3); m.paste(o, (round(x)-45, round(y)-45), o)
    ims.append(m.resize((W, round(1000*k)), 3)); du.append(max(40, round(f['ms']*(fast if f['ms'] < 500 else .8))))
print(len(ims), sum(du)/1000, 's')
ims[0].save('house.webp', save_all=True, append_images=ims[1:], duration=du, loop=0, quality=Q, method=4, minimize_size=False, kmin=9, kmax=40)
import os; print(os.path.getsize('house.webp'))
