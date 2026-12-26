# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
# the joint drawing with short leaders at 1:40, readable in a README tile
s=open('sheet.py',encoding='utf8').read(); import sys
L='''lead('2 L 160x160x15', [-.62, 1.20], (-.80, .93), 'left')
lead('2 L 200x200x16', [.42, .90], (.16, .84), 'left')
lead('6 d22, pitch 75', [-.98, .50], up[4], 'right')
lead('5 d20, pitch 70', [-.98, .24], strut[0], 'right')
lead('2 L 120x120x12', [-1.48, -.24], (-1.25, -.03), 'left')
lead('PL 14', [-.98, -.45], (g[1] + .01, -.36), 'right')'''.split('\n')
o=[];d=0
for l in s.split('\n'):
    if l.startswith('lead('):
        if not d: o+=L; d=1
        continue
    o.append(l)
s='\n'.join(l for l in o if 'strut[4][0]' not in l).replace('scale=15','scale=40').replace("(.74, 0))","(.62, 0))").replace("(0, -1.20))","(0, -1.28))").replace('drawing.','mid.').replace("'sheet.'","'mid.'").replace("sheet.","mid.")
sys.argv=['x']; exec(s)
