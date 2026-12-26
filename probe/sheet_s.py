# SPDX-License-Identifier: AGPL-3.0-only

# the same joint drawing with its main dimensions only, for a small tile
s=open('sheet.py',encoding='utf8').read()
import re,sys
s='\n'.join(l for l in s.split('\n') if not l.startswith("lead("))
s=s.replace('scale=15','scale=40').replace("(.74, 0))","(.48, 0))").replace("(0, -1.20))","(0, -1.28))").replace("(0, .13))","(0, .17))").replace('drawing.','small.').replace("'sheet.'","'small.'").replace("sheet.","small.")
s='\n'.join(l for l in s.split('\n') if 'strut[0][0]' not in l)
sys.argv=['x']; exec(s)
