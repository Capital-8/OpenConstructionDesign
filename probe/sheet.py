# SPDX-License-Identifier: AGPL-3.0-only

# drawing sheet of the joint: every dimension point is read from f4.ddc (the joint laid flat)
import sqlite3, json, subprocess, math, sys
import fitz
D = 'C:/tmp/d2e/showcase/rel212/pkg/OpenConstructionDesign-v2.1.2/ddc.exe'
q = sqlite3.connect('f4.ddc').execute("select s.name,q.x0,q.y0,q.x1,q.y1 from solid s join solid_qty q on q.solid=s.id").fetchall()
cen = lambda key: [((r[1]+r[3])/2, (r[2]+r[4])/2) for r in q if r[0].startswith(key)]
d44, d38, d46 = cen('rivet d22 x 44'), cen('rivet d20 x 38'), cen('rivet d22 x 46')
low, up = [p for p in d44 if p[1] < 0][:6], [p for p in d44 if p[1] > 0][:6]
strut = d38[:5]
g = next(r for r in q if r[0].startswith('gusset'))
row = sorted([p for i, p in enumerate(d46) if i % 2 == 0], key=lambda p: p[1])  # one row on the chord
calls = []
def add(tool, **a): a['title'] = 't%d' % len(calls); calls.append({'tool': tool, 'args': a})
dim = lambda refs, at, mode='linear': add('add_dims', mode=mode, refs=[list(r) for r in refs], at=list(at))
def lead(text, at, to, align): add('add_annotation', kind='leader', at=at, to=list(to), text=text, align=align)
add('set_view_props', view='level:1', scale=15, detail='fine', cut=1.2)
dim([(g[1], g[2]), (g[3], g[2])], (0, -1.20))
dim([(g[3], g[2]), (g[3], g[4])], (.74, 0))
dim([(strut[0][0], .0), (strut[4][0], .0)], (0, .13))
lead('chord 2 L 200x200x16 + PL 450x16', [.36, 1.0], (.20, .93), 'left')
lead('2 rows d22, pitch 80', [.27, .42], row[-3], 'left')
lead('2 L 160x160x15', [-1.12, .60], (-.88, .93), 'right')
lead('6 rivets d22, pitch 75', [-.95, .28], up[4], 'right')
lead('2 L 120x120x12', [-1.35, -.26], (-1.25, -.03), 'left')
lead('gusset PL 14', [-.95, -.42], (g[1] + .01, -.36), 'right')
add('edit_sheets', views=['level:1'], scale=15, paper='fit', name='Shaft joint', hide=['grid'])
json.dump(calls, open('drawing.json', 'w'), indent=1)
r = subprocess.run([D, 'tool', '--batch', 'drawing.json', '--project', 'f4.ddc', '--out', 'drawing.ddc', '--force'], capture_output=True, encoding='utf8')
print((r.stdout + r.stderr)[-900:])
for k in ('pdf', 'svg'): print(subprocess.run([D, 'open', 'drawing.ddc', '--export', k, 'sheet.' + k, '--force'], capture_output=True, encoding='utf8').stdout[-200:])
p = fitz.open('sheet.pdf')[0]
# view title and level mark of the sheet are left outside the crop, the drawing itself is untouched
p.get_pixmap(dpi=300, clip=fitz.Rect(*map(float, sys.argv[1].split(','))) if len(sys.argv) > 1 else p.rect).save('sheet.png')
