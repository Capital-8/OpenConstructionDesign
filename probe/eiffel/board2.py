# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Eiffel board: python board2.py. Frames and drawings of one model; labels, ring and line are set afterwards."""
import sys, fitz
from pathlib import Path
from PIL import Image
sys.path.insert(0, 'C:/tmp/d2e/showcase/say'); import board as B
R = Path(__file__).parent; B.OUT = R/'board'
def pdf(name, clip, dpi):
    p = B.OUT/f'_{name}.png'; fitz.open(R/f'{name}.pdf')[0].get_pixmap(dpi=dpi, clip=fitz.Rect(*clip)).save(p); return p, (0, 0)+Image.open(p).size
dr = pdf('mid', (243, 316, 447.5, 508), 500)
s = 72/100; ex, ey0, ey1, k = 804, 154, 1454, 3.94   # points on the elevation sheet read at 100 dpi
el = pdf('elev', ((ex-262)*s, (ey0-14)*s, (ex+262)*s, (ey1+14)*s), 300)
i = Image.open(el[0]).convert('L'); i.point(lambda v: max(0, round(255-(255-v)*1.9))).save(el[0])  # same lines, darker at this size
B.CSS = B.CSS.replace('</style>', '.l{font-size:12.5px;padding:1px 6px;background:#fffffff0}.e{position:absolute;font:500 11.5px M;white-space:nowrap;color:#181c24}</style>')
M = (1363, 1358); TB = (585, 80, 2300, None); JF = R/'loc/out/j5/b.png'
def tower(w, h):
    l, t, r, _ = TB; return B.crop(R/'loc/out/t5/b.png', (l, t, r, t+round((r-l)*h/w)), 'tower')
def joint(w, h, x0=640, x1=2390, cy=1085):
    q = (x1-x0)*h/w/2; return B.crop(JF, (x0, round(cy-q), x1, round(cy+q)), 'joint')
A = dict(diag=(1775, 610), rivet=(1671, 654), strut=(1150, 960), gusset=(1590, 1300), chord=(2090, 1560))
def labels(w, h):
    return [('2 L 160x160x15', w-150, 12, *A['diag'], w-128, 32), ('rivets d22, pitch 75', 8, 46, *A['rivet'], 137, 56),
            ('2 L 120x120x12', 8, h*.60, *A['strut'], 70, h*.60), ('gusset PL 14', 8, h*.60+34, *A['gusset'], 100, h*.60+44),
            ('chord 2 L 200x200x16 + PL 450x16', w-240, h-28, *A['chord'], w-70, h-28)]
def elev(x, y, w, h, x0=5, lab=39):
    kk = min((h-52)/(ey1-ey0+28), (w-x0-lab)/524); iw = 524*kk; top = 42+(h-50-kk*(ey1-ey0+28))/2; o = f'<img src="{el[0].as_uri()}" style="left:{x0}px;top:{top}px;width:{iw:.1f}px">'
    for t, z in (('330 m', 330), ('276.1', 276.1), ('115.7', 115.7), ('57.6', 57.6), ('0', 0)):
        o += f'<div class="e" style="left:{x0+iw-5:.0f}px;background:#fff;padding:0 2px;top:{top+(14+(330-z)*k)*kk-7:.0f}px">{t}</div>'
    return f'<div class="p" style="left:{x}px;top:{y}px;width:{w}px;height:{h}px">{o}<div class=t>Levels</div></div>'
def drawing(x, y, w, h):
    q = min((w-14)/dr[1][2], (h-52)/dr[1][3]); iw, ih = dr[1][2]*q, dr[1][3]*q
    return f'<div class="p" style="left:{x}px;top:{y}px;width:{w}px;height:{h}px"><img src="{dr[0].as_uri()}" style="left:{(w-iw)/2:.1f}px;top:{42+(h-50-ih)/2:.1f}px;width:{iw:.1f}px"><div class=t>Its drawing, mm</div></div>'
def link(W, H, *p):
    if len(p) < 2: return ''
    d = 'M'+'L'.join(f'{a:.1f} {b:.1f}' for a, b in p); c = p[-1]
    return (f'<svg style="position:absolute;left:0;top:0;z-index:9" width="{W}" height="{H}"><path d="{d}" stroke="#fff" stroke-width="5" fill="none"/>'
            f'<path d="{d}" stroke="#e8590c" stroke-width="2" fill="none"/><circle cx="{c[0]}" cy="{c[1]}" r="4" fill="#e8590c" stroke="#fff"/></svg>')
TB = (597, 130, 2287, None); W, g, a, H, JH = 863, 12, 422, 662, 322; c = W-a-g; d = 285; q = a/(TB[2]-TB[0]); m = ((M[0]-TB[0])*q, (M[1]-TB[1])*q)
B.shoot('eiffel', W, H, B.panel(0, 0, a, H, tower(a, H), '', ring=(*M, 12)) + B.panel(a+g, 0, c, JH, joint(c, JH), 'One joint', labels(c, JH))
        + drawing(a+g, JH+g, d, H-JH-g) + elev(a+2*g+d, JH+g, c-d-g, H-JH-g) + link(W, H, (m[0]+12, m[1]-4), (a+g+1, m[1]-60)))
TB = (585, 80, 2300, None); W = a = 375; H = 600; JH = 330; y = H+10; q = a/(TB[2]-TB[0]); m = ((M[0]-TB[0])*q, (M[1]-TB[1])*q)
tag = f'<div class=l style="left:{m[0]+42:.0f}px;top:{m[1]-11:.0f}px;font-size:13px;padding:2px 8px">the joint below</div>'
B.shoot('eiffel-phone', W, y+JH+20+350+300, B.panel(0, 0, a, H, tower(a, H), '', ring=(*M, 12), extra=tag) + B.panel(0, y, a, JH, joint(a, JH, 760, 2390, 1036), 'One joint', labels(a, JH))
        + drawing(0, y+JH+10, a, 350) + elev(0, y+JH+370, a, 290, 105, 60)
        + f'<svg style="position:absolute;left:0;top:0;z-index:9" width="{W}" height="{H}"><path d="M{m[0]+13:.1f} {m[1]:.1f}h29" stroke="#fff" stroke-width="5"/><path d="M{m[0]+13:.1f} {m[1]:.1f}h29" stroke="#e8590c" stroke-width="2"/></svg>')
for n in ('eiffel', 'eiffel-phone'):
    i = Image.open(B.OUT/f'{n}.png'); o = Image.new('RGB', i.size, 'white'); o.paste(i, mask=i.split()[3]); 
    if n == 'eiffel': o = o.resize((1200, i.height*1200//i.width), 3)
    o.save(B.OUT/f'{n}.look.jpg', quality=62)
