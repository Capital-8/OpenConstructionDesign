# SPDX-License-Identifier: AGPL-3.0-only
# Eiffel Tower as a lattice steel model, with one riveted joint of the shaft modelled in full. Geometry demonstration only.
import json,sqlite3,subprocess,collections,sys,re
D,f=sys.argv[1:3]
d=json.loads(subprocess.run([D,'check',f,'--json'],capture_output=True,encoding='utf8').stdout)
n=dict(sqlite3.connect(f).execute('select id,name from solid').fetchall())
def walk(o):
    if isinstance(o,dict):
        if 'elements' in o and 'message' in o: yield o
        for v in o.values(): yield from walk(v)
    elif isinstance(o,list):
        for v in o: yield from walk(v)
c=collections.defaultdict(list)
for x in walk(d):
    i=[int(re.search(r'\d+',e.split(',')[1]).group()) for e in x['elements']]
    c[(x['message'][11:],)+tuple(sorted(n[k] for k in i))].append(i)
for k,v in sorted(c.items(),key=lambda t:-len(t[1])): print(len(v),k,v[0])
