# SPDX-License-Identifier: AGPL-3.0-only

import sqlite3,collections,re
c=sqlite3.connect('full.ddc'); print([r[1] for r in c.execute('pragma table_info(solid_qty)')])
k=[r[1] for r in c.execute('pragma table_info(solid_qty)') if 'vol' in r[1]][0]
g=collections.defaultdict(lambda:[0,0.0])
for n,v in c.execute(f'select s.name,q.{k} from solid s join solid_qty q on q.solid=s.id'):
    n=re.sub(r' (polygon|revolve|circle|[\d.]+ mm).*','',n); g[n][0]+=1; g[n][1]+=(v or 0)*7.85
for n,(a,b) in sorted(g.items(),key=lambda t:-t[1][1]): print(f'{a:6} {b:10.1f} t  {n}')
print(sum(a for a,b in g.values()))
