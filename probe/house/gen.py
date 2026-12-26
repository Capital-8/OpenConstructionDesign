# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""House clip: writes clip.txt (steps for render_local) and clip.json (frame, cursor, click, ms). Plan view 6,3 at 40 px/m."""
import json
S = ['size 1600x1000', 'lang en', 'quiet', 'level Level 1', 'view 6,3,40']; F = []; cur = [900, 600]; n = 0; stage = ''
def P(x, y): return (794+(x-6)*40, 584-(y-3)*40)
def shot(ms, click=False):
    global n; S.append(f'shot f{n:03d}.png'); F.append(dict(f=f'f{n:03d}', x=cur[0], y=cur[1], click=click, ms=ms, stage=stage)); n += 1
def move(x, y, steps=1, ms=70):
    x0, y0 = cur
    for k in range(1, steps+1):
        t = k/(steps+1); cur[:] = [x0+(x-x0)*t, y0+(y-y0)*t]; S.append(f'point {cur[0]:.0f},{cur[1]:.0f}'); shot(ms)
    cur[:] = [x, y]; S.append(f'point {x:.0f},{y:.0f}')
def tap(x, y, steps=1, ms=180): move(x, y, steps); S.append(f'tap {x:.0f},{y:.0f}'); S.append('frames 3'); S.append('quiet'); shot(ms, True)
def at(x, y, steps=1, ms=130): move(*P(x, y), steps); S.append(f'at {x},{y}'); shot(ms, True)
def typed(x, y, t, ms=260): move(*P(x, y), 1); S.append(f'hover {x},{y}'); S.append(f'type {t}'); shot(ms); S.append('key enter'); shot(90)
def do(*a): S.extend(a)
def esc(): do(*['key escape']*4)
def menu(b, i): tap(*b, 1, 150); tap(*i, 0, 150)
WALL, DOOR, WIN, ARROW, ROOF, STAIR, ROOM, LVL = (56, 88), (56, 112), (60, 136), (110, 88), (394, 120), (490, 120), (566, 120), (782, 120)
def wtype(y): tap(480, 172, 1, 150); tap(520, y, 0, 150)
stage = 'Ground floor'; shot(500)
menu(LVL, (800, 168)); do('key enter', 'frames 2', 'level Level 1', 'view 6,3,40', 'quiet'); shot(150)
tap(*WALL); wtype(231); at(7, 0)
typed(3, 0, 7000); typed(0, 5, 9000); typed(6, 9, 12000); typed(12, 4, 9000); esc(); do('quiet')
tap(*WALL, 0); wtype(202); at(7, 0, 0); typed(7, 5, 9000); esc()
tap(*ARROW, 1, 150); tap(150, 177, 0, 150); at(7, 0); at(12, 0); esc(); do('quiet')
tap(*DOOR); at(3.5, 0); at(7, 3); esc()
tap(*WIN)
for p in ((1.6, 0), (5.4, 0), (12, 2.5), (12, 6.5), (9.5, 9), (3.5, 9), (0, 7.8), (0, 1)): at(*p, 0, 110)
esc(); do('quiet'); menu(STAIR, (496, 170)); tap(820, 243, 1, 150); tap(820, 331, 0, 150); at(1.3, 2, 0); move(*P(1.3, 4), 0); do('hover 1.3,4'); shot(110); move(*P(1.3, 6), 0); do('hover 1.3,6', 'type 4000<90'); shot(260); do('key enter'); shot(120); esc()
menu(ROOF, (420, 413))
for p in ((0, 0), (12, 0), (12, 9), (0, 9)): at(*p, 0, 110)
do('key enter')
for p in ((7, -3), (12, -3), (12, 0), (7, 0)): at(*p, 0, 110)
do('key enter'); esc(); do('quiet'); menu(ROOM, (653, 254)); do('key escape', 'quiet')
tap(356, 57, 1, 150); tap(95, 90, 0, 150); at(0, 5); at(7, 5); at(3.5, 10.4, 1, 150); at(7, 5, 0); at(12, 5, 0); at(9.5, 10.4, 0, 150); dims = n-1; esc(); do('quiet')
move(980, 760); shot(1300); tap(58, 57, 1, 120)
stage = 'Upper floor'; do('level Level 2', 'view 6,3,40'); shot(400)
menu(ROOF, (420, 413))
for p in ((0, 0), (12, 0), (12, 9), (0, 9), (0, 6.5)): at(*p, 0, 110)
typed(1.3, 6.5, '1300<0'); typed(1.3, 3, '4500<270'); typed(.3, 2, '1300<180')
do('key enter'); esc(); do('quiet'); menu((130, 88), (170, 121)); wtype(231)
at(7, 0, 0); typed(3, 0, 7000); typed(0, 5, 9000); typed(3, 9, '7000<0')
esc(); tap(*ARROW, 1, 150); tap(150, 177, 0, 150); at(7, 9); at(7, 0); esc(); do('quiet')
tap(*WIN)
for p in ((2, 0), (5, 0), (0, 2.5), (0, 6.5), (3.5, 9)): at(*p, 0, 110)
esc(); menu(STAIR, (496, 198))
for p in ((7, 0), (12, 0), (12, 9), (7, 9)): at(*p, 0, 110)
do('key enter'); at(0, 2, 0, 110); typed(1.3, 2, '1300<0'); typed(1.3, 5, '4500<90'); do('key enter'); shot(300); esc(); do('quiet'); menu(ROOF, (420, 189))
for p in ((0, 0), (7, 0), (7, 9), (0, 9)): at(*p, 0, 130)
do('key enter', 'quiet'); shot(900); esc()
do('save C:/tmp/d2e/covers/house/house.ddc', 'level Level 1', 'quiet')
plan_end = n-1; stage = '3D'; tap(1382, 20, 1, 200); do('frames 8'); move(1000, 420); shot(600)
R = 'render reset preset=final focal=30 vertical=on softness=2 ssr=on sun=150/35'
do('run view.gfx_quality'); tap(422, 256, 0, 200); do('sky noon'); move(1000, 420, 0)
import math
for k in range(8):
    t = k/7; t = t*t*(3-2*t); a = math.radians(-100+50*t); r = 21.5-2.5*t
    if k == 7: view3d = n
    do(f'cam {6.2+r*math.cos(a):.2f},{3.2+r*math.sin(a):.2f},{7.5-3*t:.2f} 6.2,3.2,3', R, 'frames 24'); shot(110 if k else 500)
F[-1]['ms'] = 1400
tap(1060, 640, 1, 1300); do('key escape')
stage = 'Section'; tap(1480, 328, 1, 500)
move(520, 832); do('tap 520,832', 'key ctrl+a')
for v in (-1500, 300, 1700, 3200): do('tap 520,832', 'key ctrl+a', f'type {v}', 'key enter', 'frames 8'); shot(200)
move(1150, 880)
for k in range(1, 5):
    r = 19-1.1*k; a = math.radians(-50-3*k)
    do(f'cam {6.2+r*math.cos(a):.2f},{3.2+r*math.sin(a):.2f},{4.5+.35*k:.2f} 6.0,4,3.3', R, 'frames 24'); shot(110)
F[-1]['ms'] = 2800
r *= 1.13; do(f'cam {6.2+r*math.cos(a):.2f},{3.2+r*math.sin(a):.2f},5.6 6.4,4,2.0', R, 'frames 24', 'shot still.png')
do('save C:/tmp/d2e/covers/house/house_end.ddc', 'assert walls 8', 'assert doors 2', 'assert windows 13')
open('clip.txt', 'w').write('\n'.join(S)+'\n'); json.dump(F, open('clip.json', 'w')); print('plan', plan_end, '3d', view3d, n, 'frames', sum(f['ms'] for f in F)/1000, 's')
json.dump(dict(A=f'f{dims:03d}', B=f'f{plan_end:03d}', C=f'f{view3d:03d}'), open('marks.json', 'w'))
