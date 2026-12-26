# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
import json,sys; from PIL import Image,ImageDraw
F=json.load(open('clip.json')); st,k0=int(sys.argv[1]),int(sys.argv[2]); S=F[k0::st][:24]; o=Image.new('RGB',(4*480,6*300))
for k,f in enumerate(S):
    m=Image.open(f'out/clip/{f["f"]}.png').convert('RGB'); d=ImageDraw.Draw(m); x,y=f['x'],f['y']; d.ellipse([x-14,y-14,x+14,y+14],outline='red',width=6); d.text((800,20),f['f'],fill='red',font_size=40); o.paste(m.resize((478,298),3),(k%4*480,k//4*300))
o.save('c.jpg',quality=78)
