# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Eiffel board: python board.py draft|final. Frames of one model, two crops of its own sheets, labels set afterwards."""
import sys, fitz
from pathlib import Path
sys.path.insert(0, 'C:/tmp/d2e/showcase/say'); import board as B
R = Path(__file__).parent; B.OUT = R/'board'; B.OUT.mkdir(exist_ok=True)
F = {'draft': dict(t=('run1/tower/near.png', (445, 50, 1845, 1385)), p=(445, 50, 1845, 1385), m=(1077, 265),
                   j=('run1/tower/site_up.png', (860, 300, 1985, 1290)),
                   L=dict(diag=(1300, 415), rivet=(1355, 519), strut=(1010, 757), gusset=(1300, 960), chord=(1762, 1180)))}
f = F[sys.argv[1]]; n = 'eiffel-' + sys.argv[1]
def pdf(name, clip, dpi):
    p = B.OUT/f'_{name}.png'; fitz.open(R/f'{name}.pdf')[0].get_pixmap(dpi=dpi, clip=fitz.Rect(*clip)).save(p)
    from PIL import Image
    return p, (0, 0) + Image.open(p).size
sm = pdf('small', (274, 316, 434, 507), 420)
s = 72/100  # elev.png points were read at 100 dpi
ex, ey0, ey1, k = 804, 154, 1454, 3.94
el = pdf('elev', ((ex-262)*s, (ey0-14)*s, (ex+262)*s, (ey1+14)*s), 260)
B.CSS = B.CSS.replace('</style>', '.s .l{font-size:12px;padding:1px 5px}.e{position:absolute;font:500 11px M;white-space:nowrap;color:#181c24}</style>')
def labels(w):
    q = f['L']; return [('2 L 160x160x15', 8, 40, *q['diag'], 105, 49), ('rivets d22, pitch 75', 8, 66, *q['rivet'], 131, 75),
        ('gusset PL 14', 8, 172, *q['gusset'], 90, 181), ('chord 2 L 200x200x16 + PL 450x16', w-222, B.JH-27, *q['chord'], w-60, B.JH-26)]
def elev(x, y, w, h):
    top, bot = 40, 10; kk = (h-top-bot)/(ey1-ey0+28); iw = 524*kk; o = ''
    img = f'<img src="{el[0].as_uri()}" style="left:4px;top:{top}px;width:{iw:.1f}px">'
    for t, z in (('330 m', 330), ('276.1', 276.1), ('115.7', 115.7), ('57.6', 57.6), ('0', 0)):
        o += f'<div class="e" style="left:{iw+8:.0f}px;top:{top+(14+(330-z)*k)*kk-7:.0f}px">{t}</div>'
    return f'<div class="p" style="left:{x}px;top:{y}px;width:{w}px;height:{h}px">{img}{o}<div class=t>Levels</div></div>'
def drawing(x, y, w, h):
    q = min((w-16)/sm[1][2], (h-46)/sm[1][3]); iw = sm[1][2]*q
    return (f'<div class="p" style="left:{x}px;top:{y}px;width:{w}px;height:{h}px"><img src="{sm[0].as_uri()}" style="left:{(w-iw)/2:.1f}px;top:39px;width:{iw:.1f}px"><div class=t>Its drawing, mm</div></div>')
def at(box, src, w, h, p):
    l, t, r, b = box; q = max(w/(r-l), h/(b-t)); return (w-(r-l)*q)/2+(p[0]-l)*q, (h-(b-t)*q)/2+(p[1]-t)*q
def link(W, H, a, c):
    return (f'<svg style="position:absolute;left:0;top:0;z-index:9" width="{W}" height="{H}"><path d="M{a[0]:.1f} {a[1]:.1f}L{c[0]:.1f} {c[1]:.1f}" stroke="#fff" stroke-width="4"/>'
            f'<path d="M{a[0]:.1f} {a[1]:.1f}L{c[0]:.1f} {c[1]:.1f}" stroke="#e8590c" stroke-width="1.8"/><circle cx="{c[0]}" cy="{c[1]}" r="3.5" fill="#e8590c" stroke="#fff"/></svg>')
tw = B.crop(R/f['t'][0], f['t'][1], 'tower'); jo = B.crop(R/f['j'][0], f['j'][1], 'joint')
W, g, a, H = 863, 12, 512, 540; c = W-a-g; B.JH = 292; d = 206
m = at(tw[1], 0, a, H, f['m'])
html = (B.panel(0, 0, a, H, tw, '', ring=(*f['m'], 11)) + '<div class=s>' + B.panel(a+g, 0, c, B.JH, jo, 'One joint', labels(c)) + '</div>'
        + drawing(a+g, B.JH+g, d, H-B.JH-g) + elev(a+2*g+d, B.JH+g, c-d-g, H-B.JH-g)
        + link(W, H, (m[0]+11, m[1]-1), (a+g+1, m[1]-14)))
B.shoot(n, W, H, html)
W, a, H = 375, 375, 400; B.JH = 316; m = at(f['p'], 0, a, H, f['m']); y = H+10; h3 = 262
html = (B.panel(0, 0, a, H, tw, '', ring=(*f['m'], 11)) + '<div class=s>' + B.panel(0, y, a, B.JH, jo, 'One joint', labels(a)) + '</div>'
        + drawing(0, y+B.JH+10, 232, h3) + elev(242, y+B.JH+10, 133, h3)
        + link(W, y+20, (m[0]+4, m[1]+11), (a-40, y+1)))
B.shoot(n+'-phone', W, y+B.JH+10+h3, html)
from PIL import Image
for q, w in ((n, 1200), (n+'-phone', 640)):
    i = Image.open(B.OUT/f'{q}.png'); o = Image.new('RGB', i.size, 'white'); o.paste(i, mask=i.split()[3]); o.thumbnail((w, 3000)); u = 80
    while u > 30:
        o.save(R/f'{q}.jpg', quality=u, optimize=True)
        if (R/f'{q}.jpg').stat().st_size < 94000: break
        u -= 5
    print(q, u, (R/f'{q}.jpg').stat().st_size)
